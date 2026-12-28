//! 一页的题录：题名、作者、日期、网站名和页面自己在 `<meta>` 里标的 DOI、arXiv 号（工具 `pith_library_add` 收网址用）。
//! 只取这几样：不存快照、不进原文层；只在本机取，不走付费后备。

use std::sync::LazyLock;
use std::sync::atomic::AtomicBool;

use engine_web::FetchOptions;
use regex::Regex;
use serde_json::json;

use super::{CallError, Web, bytes_of, call_metered};
use crate::net;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PageMeta {
    /// 跟过跳转以后的网址
    pub url: String,
    pub title: Option<String>,
    pub byline: Option<String>,
    pub published: Option<String>,
    pub site: Option<String>,
    pub lang: Option<String>,
    pub doi: Option<String>,
    pub arxiv: Option<String>,
}

impl PageMeta {
    /// 网页常用零补足月日。这里只给入库层原文，排序键由 edit 另加。
    pub(crate) fn publication_date(&self) -> Option<String> {
        static ISO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([0-9]{4})-([0-9]{2})(?:-([0-9]{2}))?(?:[Tt ]|$)").unwrap());
        let raw = self.published.as_deref()?.trim();
        let Some(parts) = ISO.captures(raw) else { return Some(raw.to_string()) };
        if &parts[1] == "0000" { return None; }
        let len = if &parts[2] == "00" { 4 } else if parts.get(3).is_none_or(|d| d.as_str() == "00") { 7 } else { 10 };
        Some(raw[..len].to_string())
    }
}

/// 抓一次。对话那份只取这段对话里出现过的网址，网址的检查（内网、robots）都是引擎那一套
pub(crate) fn page_meta(web: &Web, db: &impl crate::kb::Db, url: &str, conversation: Option<&str>, cancel: &AtomicBool) -> Result<PageMeta, CallError> {
    let args = json!({ "url": url, "via": "local", "max_chars": 3000, "max_pages": 1 });
    let out = match call_metered(web, db, "web_fetch", &args, "联网取页", conversation, cancel) {
        Err(CallError::NoArticle(why)) => return head_only(web, url, cancel).ok_or(CallError::NoArticle(why)),
        out => out?,
    };
    let d = &out.data;
    if d["not_web"].is_string() {
        return Err(CallError::Other("这个网址是一份文件，不是网页；这里不收文件。".into()));
    }
    let a = &d["article"];
    let get = |k: &str| a[k].as_str().or(d[k].as_str()).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty());
    let att = out.attachments.into_iter().next();
    let html = att.and_then(|x| bytes_of(x.content).ok().map(|b| engine_web::decode(&b, Some(&x.mime_type)).0)).unwrap_or_default();
    let (doi, arxiv) = ids_of(&html);
    let (byline, published) = if d["kind"] == "markdown" { front_of(d["markdown"].as_str().unwrap_or_default()) } else { Default::default() };
    Ok(PageMeta {
        url: d["url"].as_str().unwrap_or(url).to_string(),
        title: get("title"),
        byline: get("byline").or(byline),
        published: get("published").or(published),
        site: get("site"),
        lang: get("lang"),
        doi,
        arxiv,
    })
}

/// 没有正文的页（只有 `<head>` 写了题录）：同一个网址再取原件（正式的有缓存，不多抓），只看头部。网址出现过没有，前面查过了
fn head_only(web: &Web, url: &str, cancel: &AtomicBool) -> Option<PageMeta> {
    let base = if web.real { FetchOptions { cache: Some(net::page_cache()), ..net::options() } } else { net::mock_options() };
    let opts = FetchOptions { origin: engine_web::Origin::Model, ..base };
    let got = net::linked(cancel, |c| engine_web::fetch(url, &opts, web.transport.as_ref(), c)).ok()?;
    let a = engine_web::extract(&got.bytes, got.content_type.as_deref(), &got.url, &Default::default()).ok().filter(|a| a.bot_check.is_none())?;
    let (doi, arxiv) = ids_of(&engine_web::decode(&got.bytes, got.content_type.as_deref()).0);
    Some(PageMeta { url: got.url, title: a.title, byline: a.byline, published: a.published, site: a.site, lang: a.lang, doi, arxiv })
}

/// 网页 `<head>` 的 `<meta>` 里标的（DOI, arXiv 号）。正文里的不认：多半是引的别人的
fn ids_of(html: &str) -> (Option<String>, Option<String>) {
    static HIDDEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<!--.*?-->|<script\b.*?</script\s*>|<style\b.*?</style\s*>|<title\b.*?</title\s*>|<template\b.*?</template\s*>").expect("注释和脚本的正则"));
    static BODY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</head\s*>|<body\b").expect("正文开头的正则"));
    static META: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<meta\b(?:[^>"']|"[^"]*"|'[^']*')*>"#).expect("meta 的正则"));
    static ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)([a-z][a-z:._-]*)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#).expect("属性的正则"));
    let html = HIDDEN.replace_all(html, " ");
    let head = BODY.find(&html).map_or(&html[..], |m| &html[..m.start()]);
    let tags: Vec<(String, String)> = META
        .find_iter(head)
        .filter_map(|m| {
            let (mut name, mut content) = (None, None);
            for a in ATTR.captures_iter(m.as_str()) {
                let v = a.get(2).or(a.get(3)).or(a.get(4)).map_or("", |v| v.as_str());
                match a[1].to_ascii_lowercase().as_str() {
                    "name" | "property" => name = Some(v.trim().to_ascii_lowercase()),
                    "content" => content = Some(entities(v).trim().to_string()),
                    _ => {}
                }
            }
            Some((name?, content?))
        })
        .collect();
    let first = |names: &[&str], f: &dyn Fn(&str) -> Option<String>| names.iter().find_map(|n| tags.iter().filter(|(k, _)| k == n).find_map(|(_, v)| f(v)));
    const DC: [&str; 4] = ["dc.identifier", "dc.identifier.doi", "dcterms.identifier", "dc:identifier"];
    let doi = first(&["citation_doi", "prism.doi", "bepress_citation_doi"], &whole_doi).or_else(|| first(&DC, &whole_doi));
    let arxiv = first(&["citation_arxiv_id"], &|v| crate::import::intake::arxiv_in(&format!("arXiv:{v}"))).or_else(|| first(&DC, &crate::import::intake::arxiv_in));
    (doi, arxiv)
}

/// 有的网站给程序回 Markdown：作者、日期在它的 YAML 头里
fn front_of(md: &str) -> (Option<String>, Option<String>) {
    let Some((head, _)) = md.strip_prefix("---\n").and_then(|t| t.split_once("\n---")) else { return Default::default() };
    let Ok(y) = crate::notes::markdown::yaml(head) else { return Default::default() };
    let text = |v: &yaml_rust2::Yaml| v.as_str().or(v["name"].as_str()).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let names = |v: &yaml_rust2::Yaml| match v.as_vec() {
        Some(list) => Some(list.iter().filter_map(text).collect::<Vec<_>>().join("; ")).filter(|s| !s.is_empty()),
        None => text(v),
    };
    (names(&y["authors"]).or_else(|| names(&y["author"])), ["date", "published", "datePublished"].iter().find_map(|k| text(&y[*k])))
}

/// 整个值就是一个 DOI（带不带前缀都行）
fn whole_doi(v: &str) -> Option<String> {
    crate::text::normalize_doi(v).filter(|d| d.contains('/') && d.len() > 7 && !d.contains(char::is_whitespace))
}

/// 属性值里的字符实体（DOI 里会有 `&lt;`、`&#x2F;`）
fn entities(s: &str) -> String {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(?:#[xX]([0-9a-fA-F]{1,6})|#([0-9]{1,7})|(amp|lt|gt|quot|apos));").expect("字符实体的正则"));
    RE.replace_all(s, |c: &regex::Captures| {
        let code = c.get(1).map(|h| u32::from_str_radix(h.as_str(), 16)).or(c.get(2).map(|d| d.as_str().parse()));
        match (code, c.get(3).map(|n| n.as_str())) {
            (Some(n), _) => n.ok().and_then(char::from_u32).map_or_else(|| c[0].to_string(), String::from),
            (_, Some("amp")) => "&".into(),
            (_, Some("lt")) => "<".into(),
            (_, Some("gt")) => ">".into(),
            (_, Some("quot")) => "\"".into(),
            _ => "'".into(),
        }
    })
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::{front_of, ids_of};

    #[test]
    fn markdown_pages_carry_authors_and_date_in_the_header() {
        let some = |s: &str| Some(s.to_string());
        assert_eq!(front_of("---\n\"title\": \"T\"\n\"date\": \"2025-12-04\"\n\"authors\":\n  -\n    \"name\": \"Ann Reed\"\n  -\n    \"name\": \"Bo Lin\"\n---\n\n正文"), (some("Ann Reed; Bo Lin"), some("2025-12-04")));
        assert_eq!(front_of("---\nauthor: Ann Reed\npublished: 2025-12-04\n---\n"), (some("Ann Reed"), some("2025-12-04")));
        assert_eq!(front_of("# 没有头\n---\n"), (None, None));
        assert_eq!(front_of("---\nauthor: [没收尾\n---\n"), (None, None));
    }

    #[test]
    fn numbers_come_only_from_meta_tags_in_the_head() {
        let ids = |head: &str, body: &str| ids_of(&format!("<html><head>{head}</head><body>{body}</body></html>"));
        let doi = |s: &str| (Some(s.to_string()), None);
        assert_eq!(ids(r#"<meta name="citation_doi" content="10.5555/a.1">"#, ""), doi("10.5555/a.1"));
        assert_eq!(ids(r#"<META content='https://doi.org/10.5555/a.2' NAME='DC.Identifier' />"#, ""), doi("10.5555/a.2"));
        assert_eq!(ids("<meta property=prism.doi content=doi:10.5555/a.3>", ""), doi("10.5555/a.3"));
        // 老 DOI 里的尖括号、分号写成实体
        assert_eq!(ids(r#"<meta name="citation_doi" content="10.1002/(SICI)1097&#x2F;1&lt;1::AID-X1&gt;3.0.CO;2-Q">"#, ""), doi("10.1002/(SICI)1097/1<1::AID-X1>3.0.CO;2-Q"));
        // citation_doi 比 dc.identifier 可信（后者可能是整本刊的）
        assert_eq!(ids(r#"<meta name="dc.identifier" content="10.5555/issue"><meta name="citation_doi" content="10.5555/a.4">"#, ""), doi("10.5555/a.4"));
        assert_eq!(ids(r#"<meta name="citation_arxiv_id" content="2101.00001v2">"#, ""), (None, Some("2101.00001".into())));
        // 正文、注释、脚本、说明文字里的都不认
        assert_eq!(ids(r#"<!-- <meta name="citation_doi" content="10.5555/x"> --><script>'<meta name="citation_doi" content="10.5555/x">'</script>"#, ""), (None, None));
        assert_eq!(ids(r#"<title>例 <meta name="citation_doi" content="10.5555/x"></title><template><meta name="citation_doi" content="10.5555/x"></template>"#, ""), (None, None));
        assert_eq!(ids(r#"<meta name="description" content="见 10.5555/x">"#, r#"<p>doi:10.5555/x</p><meta name="citation_doi" content="10.5555/x">"#), (None, None));
        assert_eq!(ids(r#"<meta name="dc.identifier" content="ISSN 1234-5678">"#, ""), (None, None));
    }
}
