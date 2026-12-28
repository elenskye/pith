//! 原文地址。存快照只比网址，脉还认同一篇的其他标识。
use std::collections::BTreeSet;
use std::sync::LazyLock;
use regex::Regex;
use crate::import::{commands::percent_decode, intake};

static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)(?:https?://|(?:www\.|arxiv\.org/|doi\.org/))[^\s"`，。；：！？、（）【】《》「」『』〈〉〔〕〖〗［］“”‘’]+"#).unwrap());
static DOI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"10\.[0-9]{4,9}/[-a-zA-Z0-9._;()<>/:+]+").unwrap());
static PMC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bPMC([0-9]{4,})\b").unwrap());
static PMID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bPMID\s*[:：]?\s*([0-9]{4,9})\b").unwrap());
static MED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bext_id:\s*([0-9]+)\b").unwrap());
static LIST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:[-*+]|[0-9]{1,9}[.)])\s").unwrap());

fn trim(mut s: &str) -> &str {
    // 「[题目](网址)[W12]」「(网址),[P3]」「网址|」：多出来的右括号、方括号、表格线起就不是网址了
    let mut open = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => open += 1,
            ')' if open == 0 => { s = &s[..i]; break; }
            ')' => open -= 1,
            '[' | ']' | '|' => { s = &s[..i]; break; }
            _ => {}
        }
    }
    loop {
        s = s.trim_end_matches(['.', ',', ';', ':', ']', '}', '`', '*', '_', '\'']);
        let open = match s.as_bytes().last() {
            Some(b')') => '(',
            Some(b'>') => '<',
            _ => break,
        };
        let close = if open == '(' { ')' } else { '>' };
        if s.matches(open).count() >= s.matches(close).count() { break; }
        s = &s[..s.len()-1];
    }
    s
}

pub fn url_key(raw: &str) -> Option<String> {
    let u = tauri::Url::parse(raw).ok()?;
    if !matches!(u.scheme(), "http" | "https") { return None; }
    let mut key = format!("url:{}", u.host_str()?.trim_start_matches("www."));
    if let Some(port) = u.port() { key.push_str(&format!(":{port}")); }
    // 分段解码，编码过的斜线仍是段内的字。
    let path = u.path().trim_end_matches('/');
    if path.contains('%') {
        for part in path.split('/').skip(1) {
            key.push('/');
            key.push_str(&percent_decode(part).replace('%', "%25").replace('/', "%2F").replace('?', "%3F"));
        }
    } else {
        key.push_str(path);
    }
    let mut sep = '?';
    for (k, v) in u.query_pairs() {
        let name = k.to_ascii_lowercase();
        if name.starts_with("utm_") || matches!(name.as_str(), "redirectedfrom" | "fbclid" | "gclid" | "msclkid") { continue; }
        key.push(sep);
        key.push_str(&k.replace('%', "%25").replace('&', "%26").replace('=', "%3D"));
        key.push('=');
        key.push_str(&v.replace('%', "%25").replace('&', "%26"));
        sep = '&';
    }
    Some(key)
}

pub(crate) fn dois(s: &str, keys: &mut BTreeSet<String>) {
    for m in DOI.find_iter(s) {
        // 前面连着数字、字母、点的（`/2010.12345/post`）不是 DOI 的开头
        let before = &s[..m.start()];
        if before.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '.') && !before.to_ascii_lowercase().ends_with("doi") { continue; }
        let d = trim(m.as_str()).trim_end_matches('/').to_ascii_lowercase();
        let d = d.rsplit_once('/').filter(|(base, tail)| base.contains('/') && matches!(*tail, "full" | "pdf" | "epdf" | "html" | "abstract" | "meta")).map_or(d.as_str(), |(base, _)| base);
        let d = d.strip_suffix(".pdf").unwrap_or(d);
        if let Some(id) = d.strip_prefix("10.48550/arxiv.").and_then(intake::arxiv_id) {
            keys.insert(format!("arxiv:{id}"));
        } else if !d.ends_with('/') && let Some(doi) = crate::text::normalize_doi(d) {
            keys.insert(format!("doi:{doi}"));
        }
    }
}

/// 不是网址的字里写着的论文编号：DOI、arXiv、PMC、PMID
pub(crate) fn ids(text: &str, keys: &mut BTreeSet<String>) {
    dois(text, keys);
    for cap in intake::ARXIV_RE.captures_iter(text) {
        if let Some(id) = intake::arxiv_id(&cap[1]) { keys.insert(format!("arxiv:{}", id.to_ascii_lowercase())); }
    }
    keys.extend(PMC.captures_iter(text).map(|c| format!("pmc:{}", &c[1])));
    keys.extend(PMID.captures_iter(text).map(|c| format!("pmid:{}", &c[1])));
}

/// 一个网址的键：网址自己，和它是哪一篇（只看路径和 `?doi=`、`?id=`；搜索词、要跳去的网址不算）
pub fn url(raw: &str, keys: &mut BTreeSet<String>) {
    let Some(key) = url_key(raw) else { return };
    let addr = &key[4..];
    let base = addr.split('?').next().unwrap_or_default();
    let (host, path) = base.split_once('/').unwrap_or((base, ""));
    if host == "arxiv.org" || host.ends_with(".arxiv.org") {
        if let Some(("arxiv", id)) = intake::id_of(raw) {
            keys.insert(format!("arxiv:{}", id.to_ascii_lowercase()));
        }
    } else if host == "pubmed.ncbi.nlm.nih.gov" || host == "europepmc.org" || (host == "ebi.ac.uk" && path.starts_with("europepmc/")) {
        let id = match path.get(..12) {
            Some(head) if host == "europepmc.org" && head.eq_ignore_ascii_case("article/med/") => &path[12..],
            _ if host == "europepmc.org" => "",
            _ => path,
        };
        if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) { keys.insert(format!("pmid:{id}")); }
        if host == "ebi.ac.uk" && let Some(cap) = MED.captures(addr) { keys.insert(format!("pmid:{}", &cap[1])); }
    }
    if let Some(cap) = PMC.captures(base) { keys.insert(format!("pmc:{}", &cap[1])); }
    if addr.contains("10.") {
        if base.contains('%') { dois(&percent_decode(base), keys); } else { dois(base, keys); }
        if let Ok(u) = tauri::Url::parse(raw) {
            for (_, v) in u.query_pairs().filter(|(k, v)| (k.eq_ignore_ascii_case("doi") || k.eq_ignore_ascii_case("id")) && v.starts_with("10.")) { dois(&v, keys); }
        }
    }
    keys.insert(key);
}

pub fn body(text: &str) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let mut fenced = false;
    // 空行后面缩进四格的是代码；列表里的缩进是列表的下一级
    let (mut list, mut blank) = (false, true);
    for (line, kind) in crate::notes::markdown::structure(text) {
        if matches!(kind, crate::notes::markdown::Line::Fence) { fenced = !fenced; continue; }
        if fenced { continue; }
        if line.trim().is_empty() { blank = true; continue; }
        let indented = line.starts_with("    ") || line.starts_with('\t');
        if indented && !list && blank { continue; }
        if !indented && !line.starts_with(' ') && blank { list = false; }
        if LIST.is_match(line) { list = true; }
        blank = false;
        let mut start = 0;
        while let Some(m) = URL.find_at(line, start) {
            ids(&line[start..m.start()], &mut keys);
            let raw = trim(m.as_str());
            // 从截下来的地方接着找：后面可能紧跟着另一个网址
            start = if raw.is_empty() { m.end() } else { m.start() + raw.len() };
            if raw.contains("://") { url(raw, &mut keys); } else { url(&format!("https://{raw}"), &mut keys); }
        }
        ids(&line[start..], &mut keys);
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_in_prose() {
        let keys = body("[文](HTTP://WWW.Example.org/Foo_(bar)/?id=3&utm_medium=x&redirectedFrom=q&fbclid=1&gclid=a#n)。\n**https://x.org/%E4%B9%A6**，`https://y.org/p`.,;:)]}_\n~~~\nhttps://x.org/no 10.1234/no\n~~~");
        assert_eq!(keys, BTreeSet::from(["url:example.org/Foo_(bar)?id=3".into(), "url:x.org/书".into(), "url:y.org/p".into()]));
        assert_eq!(body("[甲](https://x.org/a_(b))[W12]/[乙](https://y.org/p),[P3] |https://z.org/q|https://z.org/r|"),
            BTreeSet::from(["url:x.org/a_(b)".into(), "url:y.org/p".into(), "url:z.org/q".into(), "url:z.org/r".into()]));
        assert_eq!(body("见「https://x.org/a」与「https://x.org/b」，https://x.org/c［W1］").len(), 3);
        assert_eq!(body("- 结论\n    - 依据：https://x.org/a 10.1234/b\n\n    接着 https://x.org/c\n\n正文\n\n    代码 https://x.org/no").len(), 3);
        assert_eq!(body("```https://x.org``` 是示例\nhttps://x.org/a").len(), 2);
        assert_ne!(url_key("https://x/a?ref=v1"), url_key("https://x/a?ref=v2"));
        assert_ne!(url_key("https://x/a?p=1"), url_key("https://x/a?p=2"));
        assert_ne!(url_key("https://x/a%2fb"), url_key("https://x/a/b"));
        assert_eq!(url_key("https://x/%7E"), url_key("http://www.x/~/"));
    }

    #[test]
    fn paper_identifiers() {
        for s in ["arxiv.org/abs/2101.00001", "https://arxiv.org/pdf/2101.00001v2.pdf", "https://arxiv.org/html/2101.00001v1", "arXiv:2101.00001", "10.48550/arXiv.2101.00001"] {
            assert!(body(s).contains("arxiv:2101.00001"), "{s}");
        }
        for s in ["10.1234/Ab(C);<DE>.", "https://api.crossref.org/works/10.1234/ab(c);%3CDE%3E", "https://x.org/10.1234/AB(c);<de>/full?x=2"] {
            assert!(body(s).contains("doi:10.1234/ab(c);<de>"), "{s}");
        }
        for s in ["https://pubmed.ncbi.nlm.nih.gov/123/", "https://europepmc.org/article/MED/123", "https://www.ebi.ac.uk/europepmc/webservices/rest/search?query=ext_id%3A123"] {
            assert!(body(s).contains("pmid:123"), "{s}");
        }
        assert!(body("https://pmc.ncbi.nlm.nih.gov/articles/PMC1234567/").contains("pmc:1234567"));
        assert!(!body("https://elsewhere.org/123 10.2/no").contains("pmid:123"));
        assert_eq!(body("PMID: 12345，PMCID: PMC45678"), BTreeSet::from(["pmid:12345".into(), "pmc:45678".into()]));
        assert!(body("https://europepmc.org/article/med/123").contains("pmid:123"));
        assert!(body("https://x.org/content/pdf/10.1007/s00134-020-06294-x.pdf").contains("doi:10.1007/s00134-020-06294-x"));
        assert!(body("https://x.org/article?id=10.1234/abc&type=full").contains("doi:10.1234/abc"));
        // 查它的检索页、夹在别的参数里的、路径里凑巧像的，都不是这一篇
        for s in ["https://scholar.example.org/scholar?q=10.1234/abc", "https://europepmc.org/search?query=CITES:PMC12345", "https://x.org/2010.12345/post", "https://x.org/go?to=arxiv:2101.00001"] {
            assert_eq!(body(s).len(), 1, "{s}");
        }
        for suffix in ["pdf", "abstract", "meta"] {
            assert!(body(&format!("https://x.org/10.1234%2Fabc/{suffix}")).contains("doi:10.1234/abc"));
        }
    }
}
