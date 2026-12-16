//! OpenAlex 文献补全：按 DOI 取单篇（免费，不在后台花钱），补全空字段，并存下 OpenAlex 编号和参考文献列表供脉画线；
//! 入库还缺题录时按题名搜（`search_works`，免费密钥每天 $1 的额度里扣）。
//!
//! - 联网走引擎的 `engine_web::openalex::Client` 和 `Transport`（测试里换假实现，不联网）；
//! - 包装一层 `Transport` 顺手带联系邮箱（`mailto`）；参考文献取引擎 `Work::referenced_works`；
//! - 费用照 `net::ledger` 记进 `engine-web/openalex-ledger.jsonl`（免费的单篇查询也会记 $0 的行）。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use engine_web::engine_core::Cancel;
use engine_web::engine_core::call::Usage;
use engine_web::engine_core::spend::{Entry, Ledger};
use engine_web::openalex::{Client, Search, Spent, Work};
use engine_web::transport::{Request, Response};
use engine_web::{Error, Transport};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::net::{APP_UA, Pacer, abstract_text, plain, query_escape, split_name};
use super::{Found, FoundCreator};
use crate::common::err;
use crate::fields;

/// OpenAlex 单篇请求间隔（有密钥默认 10 次 / 秒，留余量）
const GAP: Duration = Duration::from_millis(200);

/// 存进 `item_openalex` 的一条记录
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenAlexRecord {
    /// 规范化小写 DOI
    pub doi: String,
    /// OpenAlex 作品编号（如 `W2100837269`）；None 表示 OpenAlex 没有收录（404）
    pub openalex_id: Option<String>,
    /// `referenced_works` 的 OpenAlex W 编号列表（已规范化、去重）
    pub refs: Vec<String>,
}

impl OpenAlexRecord {
    pub fn not_found(doi: &str) -> Self {
        Self { doi: doi.trim().to_ascii_lowercase(), openalex_id: None, refs: Vec::new() }
    }
}

/// 单篇查询的结果
#[derive(Debug, Clone, PartialEq)]
pub enum OpenAlexOutcome {
    Found { record: OpenAlexRecord, found: Found },
    NotFound { doi: String },
}

/// 单篇查询失败的分类
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenAlexError {
    /// 连不上网络、超时、解析不了域名
    Offline(String),
    /// 密钥无效、当日免费额度用尽或已取消：本轮队列不再继续调 OpenAlex
    StopAll(String),
    /// 其余服务端或格式错误
    Other(String),
}

/// OpenAlex 调用所需的外部环境（App 里读密钥和共用 `Ureq`，测试里用假的 `Transport` 和临时账本）
pub trait OpenAlexEnv: Send + Sync {
    /// 有密钥返回 `Some`，没填返回 `None`（绝不联网）
    fn key(&self) -> Option<String>;
    fn transport(&self) -> &dyn Transport;
    fn ledger(&self) -> Ledger;
}

/// 把 OpenAlex 网址或短号规范成 `W<数字>`，非法返回 None
pub fn normalize_work_id(raw: &str) -> Option<String> {
    let s = raw.trim();
    let s = s
        .strip_prefix("https://openalex.org/")
        .or_else(|| s.strip_prefix("http://openalex.org/"))
        .or_else(|| s.strip_prefix("https://api.openalex.org/works/"))
        .or_else(|| s.strip_prefix("http://api.openalex.org/works/"))
        .unwrap_or(s);
    let rest = s.strip_prefix('W').or_else(|| s.strip_prefix('w'))?;
    if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
        Some(format!("W{rest}"))
    } else {
        None
    }
}

/// 给 `engine_web::openalex::Client` 包一层 `Transport`：带联系邮箱（`mailto`）、记是否收到过回复
struct WrappingTransport<'a> {
    inner: &'a dyn Transport,
    email: Option<&'a str>,
    responded: AtomicBool,
}

impl<'a> WrappingTransport<'a> {
    fn new(inner: &'a dyn Transport, email: Option<&'a str>) -> Self {
        Self {
            inner,
            email: email.map(str::trim).filter(|e| !e.is_empty()),
            responded: AtomicBool::new(false),
        }
    }

    fn prepare_request(&self, req: &Request) -> Request {
        let mut out = req.clone();
        if let Some(email) = self.email {
            out.user_agent = format!("{APP_UA}; mailto:{email}");
            let sep = if out.url.contains('?') { '&' } else { '?' };
            out.url.push(sep);
            out.url.push_str("mailto=");
            out.url.push_str(&query_escape(email));
        } else {
            out.user_agent = APP_UA.to_string();
        }
        out
    }
}

impl Transport for WrappingTransport<'_> {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<std::net::IpAddr>, Error> {
        self.inner.resolve(host, port)
    }

    fn send(&self, req: &Request, cancel: &Cancel) -> Result<Response, Error> {
        let req = self.prepare_request(req);
        let resp = self.inner.send(&req, cancel)?;
        self.responded.store(true, Ordering::SeqCst);
        Ok(resp)
    }

    fn send_with_head(
        &self,
        req: &Request,
        cancel: &Cancel,
        on_head: &mut dyn FnMut(&Response),
    ) -> Result<Response, Error> {
        let req = self.prepare_request(req);
        let mut seen = false;
        let resp = self.inner.send_with_head(&req, cancel, &mut |head| {
            seen = true;
            on_head(head);
        })?;
        if seen {
            self.responded.store(true, Ordering::SeqCst);
        }
        Ok(resp)
    }

    fn simulated(&self) -> bool {
        self.inner.simulated()
    }
}

/// 记进引擎共用账本（`engine-web/openalex-ledger.jsonl`）：免费的按 DOI 单篇也会记 $0 的行
fn record_ledger(ledger: &Ledger, simulated: bool, responded: bool, spent: Spent) {
    if simulated || !spent.usd.is_finite() || spent.usd < 0.0 || (!responded && spent.usd == 0.0) {
        return;
    }
    let usage = Usage {
        service: "openalex".into(),
        unit: "usd".into(),
        units: spent.usd,
        usd: spent.usd,
        estimated: spent.estimated,
    };
    let _ = ledger.book("web", "openalex").record(&Entry::of(crate::net::app_name(), &usage));
}

/// OpenAlex 的 `type` → Zotero 文献类型
fn map_work_type(work_type: Option<&str>) -> &'static str {
    match work_type.map(str::trim).unwrap_or("") {
        "article" | "review" | "editorial" | "letter" | "erratum" => "journalArticle",
        "book-chapter" | "book-section" | "book-part" => "bookSection",
        "book" | "monograph" | "edited-book" | "reference-book" => "book",
        "proceedings-article" => "conferencePaper",
        "dissertation" => "thesis",
        "preprint" => "preprint",
        "report" => "report",
        "reference-entry" => "encyclopediaArticle",
        "dataset" => "dataset",
        _ => "document",
    }
}

/// 把 OpenAlex 单篇记录转成补全用的 `Found`（只放干净对应的 Zotero 字段，不硬凑）
pub fn from_work(work: &Work) -> Found {
    let item_type = map_work_type(work.work_type.as_deref()).to_string();
    let mut fields = BTreeMap::new();
    let title = plain(&work.title);
    if !title.is_empty() {
        fields.insert("title".into(), title);
    }
    if let Some(year) = work.year {
        fields.insert("date".into(), format!("{year:04}"));
    }
    if let Some(venue) = work.venue.as_deref().map(plain).filter(|s| !s.is_empty())
        && let Some(container) = fields::natural_container(&item_type)
    {
        fields.insert(container.into(), venue);
    }
    for (k, v) in [("volume", &work.volume), ("issue", &work.issue), ("pages", &work.pages)] {
        if let Some(val) = v.as_deref().map(plain).filter(|s| !s.is_empty()) {
            fields.insert(k.into(), val);
        }
    }
    if let Some(abs) = work.abstract_text.as_deref().map(abstract_text).filter(|s| !s.is_empty()) {
        fields.insert("abstractNote".into(), abs);
    }
    if let Some(lang) = work.language.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        fields.insert("language".into(), lang.to_string());
    }
    let creators: Vec<FoundCreator> = work
        .authors
        .iter()
        .map(|a| plain(&a.name))
        .filter(|n| !n.is_empty())
        .map(|n| split_name(&n))
        .collect();
    Found { source: "openalex".into(), item_type, fields, creators, date_alternatives: Vec::new() }
}

/// 把 OpenAlex 查到的补进主记录（doi.org）：只补主记录里缺的字段和作者，不覆盖主记录已有的精确值
pub fn merge_found(primary: &mut Found, extra: &Found) {
    if primary.item_type == "document" && extra.item_type != "document" {
        primary.item_type = extra.item_type.clone();
    }
    let has_container = fields::CONTAINER_FIELDS
        .iter()
        .any(|f| primary.fields.get(*f).is_some_and(|v| !v.trim().is_empty()));
    for (k, v) in &extra.fields {
        if v.trim().is_empty() {
            continue;
        }
        if fields::CONTAINER_FIELDS.contains(&k.as_str()) {
            if !has_container
                && let Some(target) = fields::natural_container(&primary.item_type)
            {
                primary.fields.insert(target.into(), v.clone());
            }
            continue;
        }
        if primary.fields.get(k).is_none_or(|cur| cur.trim().is_empty()) {
            primary.fields.insert(k.clone(), v.clone());
        }
    }
    if primary.creators.is_empty() && !extra.creators.is_empty() {
        primary.creators = extra.creators.clone();
    }
}

/// 按 DOI 取 OpenAlex 单篇记录（免费）；没密钥直接报错不联网
pub fn fetch_work(
    key: &str,
    email: Option<&str>,
    transport: &dyn Transport,
    ledger: &Ledger,
    pacer: &mut Pacer,
    doi: &str,
    cancel: &Cancel,
) -> Result<OpenAlexOutcome, OpenAlexError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(OpenAlexError::StopAll("没有填 OpenAlex 的 API 密钥".into()));
    }
    let norm_doi = doi.trim().to_ascii_lowercase();
    pacer.wait("api.openalex.org", GAP);
    let wrapped = WrappingTransport::new(transport, email);
    let client = Client::new(key, &wrapped);
    let call = client.work(&norm_doi, cancel);
    let spent = match &call {
        Ok((_, s)) => *s,
        Err(f) => f.spent,
    };
    record_ledger(ledger, transport.simulated(), wrapped.responded.load(Ordering::SeqCst), spent);
    match call {
        Ok((Some(work), _)) => {
            let found = from_work(&work);
            let record = OpenAlexRecord { doi: norm_doi, openalex_id: Some(work.id), refs: work.referenced_works };
            Ok(OpenAlexOutcome::Found { record, found })
        }
        Ok((None, _)) => Ok(OpenAlexOutcome::NotFound { doi: norm_doi }),
        Err(f) => Err(classify(f.error)),
    }
}

fn classify(e: Error) -> OpenAlexError {
    match e {
        Error::Network | Error::Timeout | Error::UnknownHost => OpenAlexError::Offline(crate::net::message(&e)),
        Error::Auth => OpenAlexError::StopAll("OpenAlex 密钥无效，请到「设置 › API 接口」检查".into()),
        Error::OpenAlexDailyBudget => OpenAlexError::StopAll("OpenAlex 今日免费额度已用完，明天再试".into()),
        Error::Cancelled => OpenAlexError::StopAll("已停止".into()),
        other => OpenAlexError::Other(format!("OpenAlex 查询失败：{}", crate::net::message(&other))),
    }
}

/// 按题名搜 OpenAlex（入库还缺题录时）：前 `per_page` 条。按次计费（每次约 $0.001），免费密钥每天 $1 的额度里扣，
/// 和按 DOI 取单篇一样只记引擎共用账本；没密钥直接报错不联网
#[allow(clippy::too_many_arguments)]
pub fn search_works(
    key: &str,
    email: Option<&str>,
    transport: &dyn Transport,
    ledger: &Ledger,
    pacer: &mut Pacer,
    query: &str,
    per_page: u64,
    cancel: &Cancel,
) -> Result<Vec<Work>, OpenAlexError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(OpenAlexError::StopAll("没有填 OpenAlex 的 API 密钥".into()));
    }
    let query: String = query.trim().chars().take(300).collect();
    pacer.wait("api.openalex.org", GAP);
    let wrapped = WrappingTransport::new(transport, email);
    let client = Client::new(key, &wrapped);
    let call = client.search(&Search { query: &query, per_page: per_page.clamp(1, 25), ..Default::default() }, cancel);
    let spent = match &call {
        Ok((_, s)) => *s,
        Err(f) => f.spent,
    };
    record_ledger(ledger, transport.simulated(), wrapped.responded.load(Ordering::SeqCst), spent);
    call.map(|(page, _)| page.works).map_err(|f| classify(f.error))
}

/// OpenAlex 的一篇 → 按题名认的时候比的那几样（DOI 没有是空的）
pub fn candidate(work: &Work) -> super::net::Candidate {
    let first_family = work.authors.first().map(|a| split_name(&plain(&a.name))).and_then(|c| c.family.or(c.literal));
    super::net::Candidate {
        doi: work.doi.as_deref().and_then(crate::text::normalize_doi).unwrap_or_default(),
        title: plain(&work.title),
        first_family,
        year: work.year.map(|y| y as i64),
    }
}

/// OpenAlex 的一篇 → 存进 `item_openalex` 的记录
pub fn record_of(work: &Work) -> OpenAlexRecord {
    let doi = work.doi.as_deref().and_then(crate::text::normalize_doi).unwrap_or_default().to_ascii_lowercase();
    OpenAlexRecord { doi, openalex_id: Some(work.id.clone()), refs: work.referenced_works.clone() }
}

// ---------------- 数据库读写 ----------------

/// 保存或更新一条文献的 OpenAlex 记录
pub fn save(c: &Connection, item_id: i64, record: &OpenAlexRecord, now: &str) -> Result<(), String> {
    let doi = record.doi.trim().to_ascii_lowercase();
    let wid = record.openalex_id.as_deref().and_then(normalize_work_id);
    let refs = serde_json::to_string(&record.refs).map_err(err)?;
    c.execute(
        "INSERT INTO item_openalex (item_id, doi, openalex_id, refs, fetched_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (item_id) DO UPDATE SET
           doi = excluded.doi,
           openalex_id = excluded.openalex_id,
           refs = excluded.refs,
           fetched_at = excluded.fetched_at",
        params![item_id, doi, wid, refs, now],
    )
    .map_err(err)?;
    Ok(())
}

/// 读一条文献的 OpenAlex 记录
#[cfg(test)]
pub fn get(c: &Connection, item_id: i64) -> Result<Option<OpenAlexRecord>, String> {
    c.query_row(
        "SELECT doi, openalex_id, refs FROM item_openalex WHERE item_id = ?1",
        [item_id],
        |r| {
            let refs_raw: String = r.get(2)?;
            Ok(OpenAlexRecord {
                doi: r.get(0)?,
                openalex_id: r.get(1)?,
                refs: serde_json::from_str(&refs_raw).unwrap_or_default(),
            })
        },
    )
    .optional()
    .map_err(err)
}

/// 这条文献当前 DOI 还没有对应的 OpenAlex 记录（没查过或 DOI 改过）
pub fn needs_fetch(c: &Connection, item_id: i64, doi: &str) -> Result<bool, String> {
    let want = doi.trim().to_ascii_lowercase();
    let stored: Option<String> = c
        .query_row("SELECT doi FROM item_openalex WHERE item_id = ?1", [item_id], |r| r.get(0))
        .optional()
        .map_err(err)?;
    Ok(stored.as_deref().map(str::to_ascii_lowercase).as_deref() != Some(want.as_str()))
}

/// 库里有 DOI 但还没有对应 OpenAlex 记录的条目（不含回收站），用于后台补旧
pub fn pending_items(c: &Connection) -> Result<Vec<i64>, String> {
    let mut st = c
        .prepare(
            "SELECT i.id
               FROM items i
               LEFT JOIN item_openalex o ON o.item_id = i.id
              WHERE i.deleted_at IS NULL
                AND i.doi IS NOT NULL AND trim(i.doi) != ''
                AND (o.item_id IS NULL OR lower(o.doi) != lower(i.doi))
              ORDER BY i.id",
        )
        .map_err(err)?;
    st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}
