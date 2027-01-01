//! 联网查询：
//! - DOI → `https://doi.org/<DOI>`，按内容协商要 CSL JSON（doi.org 转到 Crossref、DataCite 等登记机构）；
//! - ISBN → Open Library 的 Books API；
//! - arXiv 号 → arXiv 的 Atom 接口；
//! - 没有标识时按题名搜 Crossref（文献入库、补全：只发题名本身）。
//!
//! 发出去的只有这些标识和题名。联系邮箱（站主填了才有）只放在发往 doi.org、Crossref 的 User-Agent 里（「礼貌请求」），
//! arXiv、Open Library 不带。
//! 查到的记录换成 Zotero 字段名（DOI 的 CSL JSON 复用导入用的解析器）。网络不在这里重试以外的地方处理。

use super::{Found, FoundCreator, Identifier};
use crate::import::formats::{self, Format, Record};
use crate::text;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

pub const APP_UA: &str = concat!("Pith/", env!("CARGO_PKG_VERSION"), " (personal research library app)");

pub struct Response {
    pub status: u16,
    pub body: String,
    /// 跳转后的最终地址（看是哪家登记机构）
    pub url: String,
    /// 429 / 503 时服务端要求等的秒数
    pub retry_after: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NetError {
    /// 连不上、超时、DNS 失败：多半是没网
    Offline(String),
    /// 别的失败（服务端出错、限流后重试仍不行、返回看不懂）
    Other(String),
}

impl NetError {
    pub fn message(&self) -> String {
        match self {
            NetError::Offline(m) => format!("连不上网络：{m}"),
            NetError::Other(m) => m.clone(),
        }
    }
}

/// 发 GET 的接口：正式用 `Ureq`，测试用录好的响应。`contact` = 这次请求可以带联系邮箱。
pub trait Http: Send + Sync {
    fn get(&self, url: &str, accept: &str, contact: bool) -> Result<Response, NetError>;
}

/// 用 ureq + macOS 系统 TLS（信任系统证书）
pub struct Ureq {
    with_contact: ureq::Agent,
    plain: ureq::Agent,
}

impl Ureq {
    pub fn new(email: Option<&str>) -> Self {
        let agent = |ua: String| -> ureq::Agent {
            ureq::Agent::config_builder()
                .timeout_connect(Some(Duration::from_secs(8)))
                .timeout_global(Some(Duration::from_secs(25)))
                .http_status_as_error(false)
                .max_redirects(5)
                .user_agent(ua)
                .tls_config(
                    ureq::tls::TlsConfig::builder()
                        .provider(ureq::tls::TlsProvider::NativeTls)
                        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                        .build(),
                )
                .build()
                .into()
        };
        let contact = match email.map(str::trim).filter(|e| !e.is_empty()) {
            Some(e) => format!("{APP_UA}; mailto:{e}"),
            None => APP_UA.to_string(),
        };
        Ureq { with_contact: agent(contact), plain: agent(APP_UA.to_string()) }
    }
}

impl Http for Ureq {
    fn get(&self, url: &str, accept: &str, contact: bool) -> Result<Response, NetError> {
        use ureq::ResponseExt;
        let agent = if contact { &self.with_contact } else { &self.plain };
        let mut resp = agent.get(url).header("Accept", accept).call().map_err(|e| match e {
            ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => NetError::Offline(e.to_string()),
            other => NetError::Other(format!("请求失败：{other}")),
        })?;
        let status = resp.status().as_u16();
        let final_url = resp.get_uri().to_string();
        let retry_after = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|s| s.trim().parse().ok());
        // 个别服务返回的不是 UTF-8：按字节读、坏字符替换掉，不因为编码整条失败
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| NetError::Other(format!("读取响应失败：{e}")))?;
        let body = String::from_utf8_lossy(&bytes).into_owned();
        Ok(Response { status, body, url: final_url, retry_after })
    }
}

/// 同一个服务两次请求之间至少隔多久（doi.org / Crossref 0.25 秒，Open Library 1 秒）
#[derive(Default)]
pub struct Pacer {
    last: HashMap<&'static str, Instant>,
    /// 测试里关掉等待
    pub disabled: bool,
}

impl Pacer {
    /// 不等待（测试用）
    #[cfg(test)]
    pub fn immediate() -> Self {
        Pacer { disabled: true, ..Default::default() }
    }

    pub(super) fn wait(&mut self, host: &'static str, gap: Duration) {
        if self.disabled {
            return;
        }
        if let Some(t) = self.last.get(host) {
            let since = t.elapsed();
            if since < gap {
                std::thread::sleep(gap - since);
            }
        }
        self.last.insert(host, Instant::now());
    }
}

/// 发请求；429 / 502 / 503 / 504 按服务端要求等一会儿再试，最多再试 2 次。
fn get_polite(http: &dyn Http, pacer: &mut Pacer, host: &'static str, gap: Duration, url: &str, accept: &str, contact: bool) -> Result<Response, NetError> {
    let mut tries = 0;
    loop {
        pacer.wait(host, gap);
        let r = http.get(url, accept, contact)?;
        if matches!(r.status, 429 | 502 | 503 | 504) && tries < 2 {
            tries += 1;
            if !pacer.disabled {
                std::thread::sleep(Duration::from_secs(r.retry_after.unwrap_or(3).clamp(1, 20)));
            }
            continue;
        }
        return Ok(r);
    }
}

pub enum Outcome {
    Found(Found),
    /// 查过了，没有这条（原因，中文）
    NotFound(String),
}

/// 按一个标识查。
pub fn lookup(http: &dyn Http, pacer: &mut Pacer, id: &Identifier) -> Result<Outcome, NetError> {
    match id {
        Identifier::Doi(doi) => lookup_doi(http, pacer, doi),
        Identifier::Isbn(isbn) => lookup_isbn(http, pacer, isbn),
    }
}

/// DOI 放进路径：除了不保留字符和 `/` 以外都百分号编码（DOI 里可以有 `<`、`#`、`?`、`;` 等）
pub fn doi_url(doi: &str) -> String {
    let mut s = String::from("https://doi.org/");
    for b in doi.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

pub const CSL_ACCEPT: &str = "application/vnd.citationstyles.csl+json";

fn lookup_doi(http: &dyn Http, pacer: &mut Pacer, doi: &str) -> Result<Outcome, NetError> {
    let r = get_polite(http, pacer, "doi.org", Duration::from_millis(250), &doi_url(doi), CSL_ACCEPT, true)?;
    match r.status {
        200 => {}
        404 => return Ok(Outcome::NotFound("doi.org 上没有这个 DOI（可能写错了）".into())),
        204 | 406 | 415 => return Ok(Outcome::NotFound("这个 DOI 的登记机构不提供可读的元数据".into())),
        s => return Err(NetError::Other(format!("doi.org 返回错误（{s}）"))),
    }
    let source = registration_agency(&r.url);
    // 有的登记机构对内容协商回网页而不是 JSON
    if !r.body.trim_start().starts_with('{') {
        return Ok(Outcome::NotFound(format!("{source} 没有给出可读的元数据")));
    }
    let Some(body) = crossref_types(&r.body) else {
        return Ok(Outcome::NotFound("这个 DOI 是整本期刊或整套丛书的，不是一篇文献".into()));
    };
    let parsed = formats::parse(Format::CslJson, &body).map_err(|e| NetError::Other(format!("{source} 的返回看不懂：{e}")))?;
    match parsed.records.into_iter().next() {
        Some(rec) => Ok(Outcome::Found(from_csl(rec, &source))),
        None => Ok(Outcome::NotFound(format!("{source} 没有给出可读的元数据"))),
    }
}

/// Crossref 的内容协商返回的 type 是它自己的类型名（journal-article、book-chapter……），不是 CSL 的；先换成 CSL 的再解析
fn crossref_types(body: &str) -> Option<String> {
    let Ok(mut v) = serde_json::from_str::<Value>(body) else { return Some(body.to_string()) };
    if let Some(t) = v.get("type").and_then(Value::as_str) {
        let csl = match t {
            // 整刊、卷期和整套丛书的题名常出现在页眉，不能拿来认文章
            "journal" | "journal-volume" | "journal-issue" | "book-series" | "proceedings-series" | "report-series" | "standard-series" => return None,
            "journal-article" => "article-journal",
            "book-chapter" | "book-section" | "book-part" => "chapter",
            "proceedings-article" => "paper-conference",
            "posted-content" => "article",
            "monograph" | "edited-book" | "reference-book" | "book-set" => "book",
            "reference-entry" => "entry-encyclopedia",
            "dissertation" => "thesis",
            "report-component" => "report",
            "database" => "dataset",
            "peer-review" => "review",
            "other" => "document",
            other => other,
        };
        v["type"] = Value::String(csl.to_string());
    }
    Some(v.to_string())
}

/// 跳转后的地址 → 登记机构
fn registration_agency(url: &str) -> String {
    let host = url.split("://").nth(1).unwrap_or(url).split(['/', ':']).next().unwrap_or("").to_ascii_lowercase();
    for (k, name) in [("crossref", "crossref"), ("datacite", "datacite"), ("crosscite", "datacite"), ("medra", "medra"), ("jalc", "jalc"), ("kisti", "kisti")] {
        if host.contains(k) {
            return name.into();
        }
    }
    if host.is_empty() || host == "doi.org" { "doi.org".into() } else { host }
}

/// CSL 字段里带的 HTML / JATS 标签（`<i>`、`<jats:p>`）去掉，空白并成一个
pub(super) fn plain(s: &str) -> String {
    text::html_to_text(s).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 摘要：去标签，保留段落；开头单独一行的「Abstract」去掉
pub(super) fn abstract_text(s: &str) -> String {
    // JATS 标签带命名空间（<jats:p>），去掉前缀才认得出段落；小标题后换行
    let s = s.replace("<jats:", "<").replace("</jats:", "</").replace("</title>", "</title><br>");
    // 有段落标签的：源码里的换行只是排版（Nature 把上标的引用号各放一行），并成空格；上标、下标贴着前面的字和后面的标点
    let s = if s.contains("<p") {
        static BEFORE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\s+(<su[pb]>)").expect("固定的正则"));
        static AFTER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(</su[pb]>)\s+([,.;:)，。；：）])").expect("固定的正则"));
        let s = s.replace(['\n', '\r'], " ");
        AFTER.replace_all(&BEFORE.replace_all(&s, "$1"), "$1$2").into_owned()
    } else {
        s
    };
    let t = text::html_to_text(&s);
    let mut lines: Vec<String> = t.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect();
    if lines.first().is_some_and(|l| ["abstract", "summary", "摘要"].contains(&l.to_lowercase().trim_end_matches([':', '：', '.']))) {
        lines.remove(0);
    }
    lines.join("\n")
}

/// 从记录里取的字段（Zotero 名）。其余（url、引用数、许可、`csl:` 原样字段……）不要。
const TAKE: &[&str] = &[
    "title", "journalAbbreviation", "volume", "issue", "pages", "publisher", "university", "institution", "place", "ISSN", "ISBN", "DOI",
    "edition", "numPages", "series", "seriesNumber", "abstractNote", "language", "conferenceName", "publicationTitle", "bookTitle",
    "proceedingsTitle", "websiteTitle", "encyclopediaTitle", "dictionaryTitle", "thesisType", "reportType", "reportNumber", "versionNumber",
];

fn from_csl(r: Record, source: &str) -> Found {
    let mut fields = BTreeMap::new();
    for k in TAKE {
        if let Some(v) = r.fields.get(*k) {
            let v = match *k {
                "abstractNote" => abstract_text(v),
                // 老 DOI 里的「<1661::AID-SIM968>」不是标签
                "DOI" => v.trim().to_string(),
                _ => plain(v),
            };
            if !v.is_empty() {
                fields.insert(k.to_string(), v);
            }
        }
    }
    // 副标题接在标题后（与 Zotero 的 Crossref 转换器一致）
    // CSL 的 subtitle 是数组，解析器把它原样存成 JSON 文本
    let subtitle = r.fields.get("csl:subtitle").map(|s| match serde_json::from_str::<Vec<String>>(s) {
        Ok(v) => plain(v.first().map(String::as_str).unwrap_or("")),
        Err(_) => plain(s),
    });
    if let (Some(t), Some(sub)) = (fields.get("title").cloned(), subtitle)
        && !sub.is_empty()
        && !text::title_norm(&t).contains(&text::title_norm(&sub))
    {
        fields.insert("title".into(), format!("{t}: {sub}"));
    }
    if let Some(d) = &r.date {
        let raw = match d.year {
            Some(y) => match (d.month, d.day) {
                (Some(m), Some(day)) => format!("{y:04}-{m:02}-{day:02}"),
                (Some(m), None) => format!("{y:04}-{m:02}"),
                _ => format!("{y:04}"),
            },
            None => d.raw.clone(),
        };
        fields.insert("date".into(), raw);
    }
    // 线上 / 印刷 / 出版日期（比较年份用：期刊常常线上先发、印刷晚一年）
    let mut date_alternatives = Vec::new();
    for k in ["csl:published-print", "csl:published-online", "csl:published"] {
        if let Some(parts) = r.fields.get(k).and_then(|raw| serde_json::from_str::<Value>(raw).ok()).and_then(|v| v.pointer("/date-parts/0").cloned()) {
            let n = |i: usize| parts.get(i).and_then(|x| x.as_i64().or_else(|| x.as_str().and_then(|s| s.parse().ok())));
            if let Some(y) = n(0) {
                let iso = match (n(1), n(2)) {
                    (Some(m), Some(d)) => format!("{y:04}-{m:02}-{d:02}"),
                    (Some(m), None) => format!("{y:04}-{m:02}"),
                    _ => format!("{y:04}"),
                };
                if !date_alternatives.contains(&iso) {
                    date_alternatives.push(iso);
                }
            }
        }
    }
    let creators = r
        .creators
        .into_iter()
        .map(|c| FoundCreator { role: c.role, family: c.family.map(|s| plain(&s)), given: c.given.map(|s| plain(&s)), literal: c.literal.map(|s| plain(&s)) })
        .collect();
    Found { source: source.to_string(), item_type: r.item_type, fields, creators, date_alternatives }
}

fn lookup_isbn(http: &dyn Http, pacer: &mut Pacer, isbn: &str) -> Result<Outcome, NetError> {
    let url = format!("https://openlibrary.org/api/books?bibkeys=ISBN:{isbn}&format=json&jscmd=data");
    let r = get_polite(http, pacer, "openlibrary.org", Duration::from_secs(1), &url, "application/json", false)?;
    if r.status != 200 {
        return Err(NetError::Other(format!("Open Library 返回错误（{}）", r.status)));
    }
    let v: Value = serde_json::from_str(&r.body).map_err(|_| NetError::Other("Open Library 的返回看不懂".into()))?;
    match v.as_object().and_then(|o| o.values().next()).and_then(Value::as_object) {
        Some(book) => Ok(Outcome::Found(from_open_library(book))),
        None => Ok(Outcome::NotFound("Open Library 没有这本书".into())),
    }
}

fn names(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.get("name").and_then(Value::as_str)).map(plain).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default()
}

/// 名字的后缀（「Jr.」「III」）
pub fn is_suffix(s: &str) -> bool {
    ["jr", "sr", "ii", "iii"].contains(&s.trim_end_matches('.').to_lowercase().as_str())
}

/// 「Jane Doe」→ 姓 Doe、名 Jane；「Doe, Jane」同；含中日文的不拆（单栏）
pub fn split_name(name: &str) -> FoundCreator {
    let name = name.trim();
    let author = |family: Option<&str>, given: Option<&str>, literal: Option<&str>| FoundCreator {
        role: "author".into(),
        family: family.map(str::to_string),
        given: given.map(str::to_string),
        literal: literal.map(str::to_string),
    };
    if text::detect_lang(name).is_some_and(|l| l != "en") {
        return author(None, None, Some(name));
    }
    // 后缀写在名后面（「John, Jr.」），和导入、Zotero 的约定一样
    if let Some((rest, suffix)) = name.rsplit_once([' ', ',']).filter(|(_, s)| is_suffix(s)) {
        let mut a = split_name(rest.trim_end_matches([' ', ',']));
        if let Some(g) = &mut a.given {
            g.push_str(&format!(", {suffix}"));
            return a;
        }
    }
    if let Some((f, g)) = name.split_once(',') {
        return author(Some(f.trim()), Some(g.trim()).filter(|g| !g.is_empty()), None);
    }
    match name.rsplit_once(' ') {
        Some((g, f)) => author(Some(f.trim()), Some(g.trim()), None),
        None => author(None, None, Some(name)),
    }
}

fn from_open_library(o: &serde_json::Map<String, Value>) -> Found {
    let mut fields = BTreeMap::new();
    let s = |k: &str| o.get(k).and_then(Value::as_str).map(plain).filter(|s| !s.is_empty());
    if let Some(t) = s("title") {
        let t = match s("subtitle") {
            Some(sub) => format!("{t}: {sub}"),
            None => t,
        };
        fields.insert("title".into(), t);
    }
    if let Some(p) = names(o.get("publishers")).into_iter().next() {
        fields.insert("publisher".into(), p);
    }
    if let Some(p) = names(o.get("publish_places")).into_iter().next() {
        fields.insert("place".into(), p);
    }
    if let Some(d) = s("publish_date") {
        fields.insert("date".into(), d);
    }
    if let Some(n) = o.get("number_of_pages").and_then(Value::as_u64) {
        fields.insert("numPages".into(), n.to_string());
    }
    let creators = names(o.get("authors")).iter().map(|n| split_name(n)).collect();
    Found { source: "openlibrary".into(), item_type: "book".into(), fields, creators, date_alternatives: Vec::new() }
}

// ---------------- 入库用的两个查询 ----------------

/// 查询参数里的字：除了不保留字符都百分号编码
pub fn query_escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// XML 的几个实体换回字
fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

/// `<tag ...>里面</tag>` 的里面（第一个；没有是 None）。`tag` 可以带前缀（`arxiv:doi`）
fn xml_first(body: &str, tag: &str) -> Option<String> {
    xml_all(body, tag).into_iter().next()
}

fn xml_all(body: &str, tag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = body;
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        // 别把 <author> 当成 <authorX>：后面要是 > 或空白
        if !after.starts_with(['>', ' ', '\n', '\t', '\r', '/']) {
            rest = after;
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        if after[..gt].ends_with('/') {
            rest = &after[gt + 1..];
            continue;
        }
        let inner = &after[gt + 1..];
        let Some(end) = inner.find(&close) else { break };
        out.push(inner[..end].to_string());
        rest = &inner[end + close.len()..];
    }
    out
}

/// 去掉 arXiv 号的版本号（2301.01234v2 → 2301.01234）
pub fn arxiv_base(id: &str) -> String {
    let id = id.trim();
    match id.rfind(['v', 'V']) {
        Some(i) if i > 0 && id[i + 1..].chars().all(|c| c.is_ascii_digit()) && !id[i + 1..].is_empty() && id[..i].chars().last().is_some_and(|c| c.is_ascii_digit()) => id[..i].to_string(),
        _ => id.to_string(),
    }
}

/// arXiv 号 → arXiv 的 Atom 接口（`export.arxiv.org/api/query?id_list=`）：题名、作者、年份、摘要、正式发表的 DOI。
/// 有 DOI 的由调用方再按 DOI 查一次
pub fn lookup_arxiv(http: &dyn Http, pacer: &mut Pacer, id: &str) -> Result<Outcome, NetError> {
    let id = arxiv_base(id);
    let url = format!("https://export.arxiv.org/api/query?id_list={}", query_escape(&id));
    // arXiv 要求两次请求至少隔 3 秒
    let r = get_polite(http, pacer, "arxiv.org", Duration::from_secs(3), &url, "application/atom+xml", false)?;
    if r.status != 200 {
        return Err(NetError::Other(format!("arXiv 返回错误（{}）", r.status)));
    }
    let Some(entry) = xml_first(&r.body, "entry") else { return Ok(Outcome::NotFound("arXiv 上没有这个编号".into())) };
    let entry_id = xml_first(&entry, "id").unwrap_or_default();
    let title = xml_first(&entry, "title").map(|t| plain(&xml_unescape(&t))).unwrap_or_default();
    if entry_id.contains("/api/errors") || title.is_empty() || title.eq_ignore_ascii_case("error") {
        return Ok(Outcome::NotFound("arXiv 上没有这个编号".into()));
    }
    let mut fields = BTreeMap::new();
    fields.insert("title".to_string(), title);
    if let Some(s) = xml_first(&entry, "summary").map(|s| xml_unescape(&s).split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty()) {
        fields.insert("abstractNote".into(), s);
    }
    if let Some(d) = xml_first(&entry, "published").map(|d| d.trim().chars().take(10).collect::<String>()).filter(|d| d.len() == 10) {
        fields.insert("date".into(), d);
    }
    if let Some(doi) = xml_first(&entry, "arxiv:doi").and_then(|d| text::normalize_doi(&xml_unescape(&d))) {
        fields.insert("DOI".into(), doi);
    }
    if let Some(j) = xml_first(&entry, "arxiv:journal_ref").map(|j| plain(&xml_unescape(&j))).filter(|j| !j.is_empty()) {
        fields.insert("extra".into(), format!("Journal ref: {j}"));
    }
    fields.insert("url".into(), format!("https://arxiv.org/abs/{id}"));
    fields.insert("repository".into(), "arXiv".into());
    fields.insert("archiveID".into(), format!("arXiv:{id}"));
    let creators = xml_all(&entry, "author").iter().filter_map(|a| xml_first(a, "name")).map(|n| split_name(&plain(&xml_unescape(&n)))).collect();
    Ok(Outcome::Found(Found { source: "arxiv".into(), item_type: "preprint".into(), fields, creators, date_alternatives: Vec::new() }))
}

/// Crossref 按题名搜到的一条（只用来认 DOI）
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub doi: String,
    pub title: String,
    pub first_family: Option<String>,
    pub year: Option<i64>,
}

/// 按题名在 Crossref 搜（`query.bibliographic`，前 3 条）
pub fn crossref_search(http: &dyn Http, pacer: &mut Pacer, title: &str) -> Result<Vec<Candidate>, NetError> {
    let url = format!("https://api.crossref.org/works?query.bibliographic={}&rows=3&select=DOI,title,author,issued", query_escape(title.trim()));
    let r = get_polite(http, pacer, "crossref.org", Duration::from_millis(250), &url, "application/json", true)?;
    if r.status != 200 {
        return Err(NetError::Other(format!("Crossref 返回错误（{}）", r.status)));
    }
    let v: Value = serde_json::from_str(&r.body).map_err(|_| NetError::Other("Crossref 的返回看不懂".into()))?;
    let items = v.pointer("/message/items").and_then(Value::as_array).cloned().unwrap_or_default();
    Ok(items
        .iter()
        .take(3)
        .filter_map(|it| {
            let doi = it["DOI"].as_str().and_then(text::normalize_doi)?;
            let title = it["title"].as_array().and_then(|a| a.first()).and_then(Value::as_str).map(plain).unwrap_or_default();
            let first_family = it["author"].as_array().and_then(|a| a.first()).and_then(|a| a["family"].as_str().or(a["name"].as_str())).map(plain);
            let year = it.pointer("/issued/date-parts/0/0").and_then(|y| y.as_i64().or_else(|| y.as_str().and_then(|s| s.parse().ok())));
            Some(Candidate { doi, title, first_family, year })
        })
        .collect())
}

/// 搜到的几条里认出那一条：归一题名完全相同，且第一作者的姓或年份对得上。只认一条，认不出是 None
pub fn crossref_pick(cands: &[Candidate], title: &str, first_family: Option<&str>, year: Option<i64>) -> Option<String> {
    pick(cands, title, first_family, year).map(|i| cands[i].doi.clone())
}

/// 同 [`crossref_pick`] 的标准（入库按题名搜 OpenAlex 也用它）：交回认上的那一条在第几
pub fn pick(cands: &[Candidate], title: &str, first_family: Option<&str>, year: Option<i64>) -> Option<usize> {
    let want = text::title_key(title);
    if text::title_norm(title).is_empty() {
        return None;
    }
    cands.iter().position(|c| text::title_key(&c.title) == want && author_or_year(c, first_family, year))
}

/// 第一作者的姓或年份对得上
pub fn author_or_year(c: &Candidate, first_family: Option<&str>, year: Option<i64>) -> bool {
    let fam = first_family.map(text::title_norm).filter(|f| !f.is_empty());
    fam.as_ref().is_some_and(|f| c.first_family.as_deref().map(text::title_norm).as_ref() == Some(f)) || (year.is_some() && c.year == year)
}

#[cfg(test)]
mod abstract_tests {
    use super::abstract_text;

    /// Nature 的 JATS 摘要把上标的引用号各放一行：并回一段，引用号贴着前面的字、后面的标点
    #[test]
    fn superscripts_on_their_own_lines_stay_in_the_paragraph() {
        let jats = "<jats:title>Abstract</jats:title><jats:p>Through an enormous effort\n<jats:sup>1–4</jats:sup>\n, structures have been determined\n<jats:sup>5</jats:sup>\n. H<jats:sub>2</jats:sub>O stays.</jats:p><jats:p>Second paragraph.</jats:p>";
        assert_eq!(abstract_text(jats), "Through an enormous effort1–4, structures have been determined5. H2O stays.\nSecond paragraph.");
    }

    /// 没有标签的摘要（DataCite）：换行就是分段，留着
    #[test]
    fn plain_text_keeps_its_line_breaks() {
        assert_eq!(abstract_text("First line.\nSecond line."), "First line.\nSecond line.");
    }
}

#[test]
fn matching_year_does_not_join_numbers() {
    let candidates = [Candidate { title: "Waves 1-2".into(), year: Some(2026), doi: "10.5555/a".into(), first_family: None }];
    assert_eq!(pick(&candidates, "Waves 12", None, Some(2026)), None);
    assert_eq!(pick(&candidates, "Waves 1–2", None, Some(2026)), Some(0));
}
