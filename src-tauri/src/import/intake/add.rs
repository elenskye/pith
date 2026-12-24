//! 工具 `pith_library_add`：给几个 DOI、arXiv 号、ISBN 或网址，当场查、当场建条目，不进队列。
//! 查（[`look_up`]）和建（[`create`]、[`merge_into`]）和后台队列是同一套；这里只多了：
//! - **查到才建**：查不到、断网、写错的都不建，逐条说原因；
//! - **不重复建**：同编号、同网址的算已在；题名年份撞上的退回，`allow_duplicate` 才建；一批里的也互相比；
//! - **网址**：网址里、页面 `<meta>` 里有编号的照编号入，都没有的抓一次网页取题名（`web::page_meta`）。界面贴网址照旧不取网页。
//!
//! 查好的（[`New`]）整份存在改库卡上，站主点头以后照它建，不再联网；建的那一刻在写事务里再比一次重（[`taken`]）。
//! 不做「入库前」备份：⌘Z 已经兜住；而且每个 pith-mcp 进程都会备一次，把 App 自己留的那几份挤掉。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::merge::merge_into;
use super::{Found, Got, arxiv_in, by_ids, create, creator_of, dup_key, enrich, fetch, id_of, ids_in, title_dups, tokens, year_of};
use crate::AppState;
use crate::common::err;
use crate::edit::CreatorInput;
use crate::harness::perms::Plan;
use crate::import::commands::percent_decode;
use crate::metadata::net::{self, Http, NetError, Pacer};
use crate::metadata::openalex::OpenAlexEnv;
use crate::search::DocRef;
use crate::text;
use crate::web::{CallError, PageMeta};

/// 一次最多几条
pub const MAX_IDS: usize = 10;

pub const ADDED: &str = "added";
const EXISTS: &str = "exists";
const DUPLICATE: &str = "duplicate";
const NOT_FOUND: &str = "not_found";
const OFFLINE: &str = "offline";
const INVALID: &str = "invalid";
/// 只在对话里有：卡上没勾的
const UNCHECKED: &str = "unchecked";

pub const STOPPED: &str = "停了，一条都没有加。";
const ALLOW: &str = "核对过不是同一篇，再带 allow_duplicate: true 加。";

/// 查好了、要建的一条（存在改库卡的那一项里）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct New {
    /// `ids` 里的第几个（0 起）
    pub n: usize,
    pub input: String,
    pub kind: String,
    pub found: Found,
    /// 给的网址和跳转以后的
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub allow_duplicate: bool,
    /// 谁加的：「对话」或调用方的显示名
    pub by: String,
}

/// 逐条的结果
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub n: usize,
    pub input: String,
    pub status: String,
    pub item: Option<i64>,
    pub title: Option<String>,
    pub authors: Option<String>,
    pub year: Option<i64>,
    pub note: String,
    /// 题名年份撞上的已有条目
    pub candidates: Vec<i64>,
    /// 和这一批里的第几个是同一篇
    pub same_as: Option<usize>,
}

/// 联网用的（正式的由 `chat::changes` 造；测试里给录好的回应）
pub struct Net<'a> {
    pub http: &'a dyn Http,
    pub openalex: Option<&'a dyn OpenAlexEnv>,
    pub email: Option<&'a str>,
    pub page: &'a dyn Fn(&str) -> Result<PageMeta, CallError>,
    pub cancel: &'a AtomicBool,
}

/// 一条为什么没查成
enum Miss {
    None(String),
    /// 断网、限流：过一会儿再试可能就好了。`down`：连都连不上，同一家的不用再一个个等超时
    Offline { why: String, down: bool },
}

impl From<NetError> for Miss {
    fn from(e: NetError) -> Self {
        Miss::Offline { why: e.message(), down: matches!(e, NetError::Offline(_)) }
    }
}

/// 认一条：只收一个 DOI、arXiv 号、ISBN 或网址
pub(super) fn identify(input: &str) -> Result<(String, Found, Vec<String>), String> {
    const ONLY: &str = "只收 DOI、arXiv 号、ISBN 和 http(s) 网址，一项写一个。";
    // 全角的写法换成半角（网址原样）
    let half: String = if input.trim_start().starts_with("http") { input.into() } else { input.chars().map(text::halfwidth).collect() };
    let mut t = half.trim_matches(|c: char| c.is_whitespace() || "。.,;\"“”‘’<>《》".contains(c));
    // 「DOI: 10.…」
    if t.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("doi")) && t[3..].trim_start_matches([':', ' ']).starts_with("10.") {
        t = t[3..].trim_start_matches([':', ' ']);
    }
    if t.is_empty() {
        return Err(format!("是空的。{ONLY}"));
    }
    if crate::import::formats::detect_format("", t).is_some() {
        return Err(format!("不收 BibTeX、RIS 原文。{ONLY}"));
    }
    let mut ids: Vec<_> = tokens(t).filter_map(id_of).collect();
    // ISBN 中间可以有空格
    if !ids.iter().any(|(k, _)| ["isbn", "url"].contains(k))
        && let Some(i) = crate::metadata::isbn_checked(&t.replace(' ', "")).or_else(|| ids_in(t).2)
    {
        ids.push(("isbn", i));
    }
    if ids.len() > 1 {
        return Err(format!("这一项里不止一个编号。{ONLY}"));
    }
    let (kind, id) = ids.pop().ok_or_else(|| format!("认不出编号。{ONLY}"))?;
    // 中间没有空白的整串算一个：DOI、网址里可以有逗号、分号
    let (kind, id) = match id_of(t) {
        Some(one) if !t.contains(char::is_whitespace) => one,
        // 夹在话里的网址不知道到哪里为止
        _ if kind == "url" => return Err(format!("网址要单独写，前后不带别的字。{ONLY}")),
        _ => (kind, id),
    };
    let mut f = Found::default();
    let mut urls = Vec::new();
    match kind {
        "doi" => f.doi = Some(id),
        "arxiv" => f.arxiv = Some(id),
        "isbn" => f.isbn = Some(id),
        _ => {
            // 和队列认网址一样：网址里的编号照编号查，网址留在最低一层。查询参数里夹着的别的网址不看
            let mut parts = id.split(['?', '&', '#']);
            let mut own: Vec<&str> = parts.next().into_iter().collect();
            own.extend(parts.filter(|q| !["://", "doi.org/"].iter().any(|x| percent_decode(q).to_lowercase().contains(x))));
            (f.doi, f.arxiv, _) = ids_in(&own.join(" "));
            f.file = Some(Got { item_type: "webpage".into(), fields: BTreeMap::from([("url".to_string(), id.clone())]), ..Default::default() });
            urls.push(id);
        }
    }
    let kind = if by_arxiv(&mut f) && kind == "doi" { "arxiv" } else { kind };
    Ok((kind.into(), f, urls))
}

/// arXiv 自己发的 DOI（10.48550/arXiv.…）对应的号
fn arxiv_of_doi(doi: &str) -> Option<String> {
    let id = doi.get(..15).filter(|p| p.eq_ignore_ascii_case("10.48550/arxiv.")).map(|_| &doi[15..])?;
    arxiv_in(&format!("arXiv:{id}"))
}

/// arXiv 发的 DOI 改按 arXiv 号查：arXiv 那边才有正式版的 DOI
fn by_arxiv(f: &mut Found) -> bool {
    let own = f.doi.as_deref().and_then(arxiv_of_doi);
    if own.is_some() {
        (f.doi, f.arxiv) = (None, own);
    }
    f.arxiv.is_some()
}

/// 比网址用的写法：不分 http 和 https，去掉 `#…`、默认端口和路径末尾的 `/`（查询参数照原样）
pub(super) fn url_key(u: &str) -> Option<String> {
    let u = engine_web::check_url(u).ok()?;
    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!("{}{port}{}?{}", u.host_str()?, u.path().trim_end_matches('/'), u.query().unwrap_or_default()))
}

/// 同网址的条目已在库里（不在回收站）
fn by_url(c: &Connection, urls: &[String]) -> Result<Option<i64>, String> {
    let keys: Vec<String> = urls.iter().filter_map(|u| url_key(u)).collect();
    if keys.is_empty() {
        return Ok(None);
    }
    let mut st = c.prepare_cached("SELECT f.item_id, f.value FROM item_fields f JOIN items i ON i.id = f.item_id WHERE i.deleted_at IS NULL AND f.field = 'url' ORDER BY f.item_id").map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
    for row in rows {
        let (id, url) = row.map_err(err)?;
        if url_key(&url).is_some_and(|k| keys.contains(&k)) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// 拿来比的编号（种类, 小写的号）：给的和查到的题录里的都算，arXiv 发的 DOI 算成 arXiv 号
fn numbers(f: &Found) -> Vec<(&'static str, String)> {
    let looked = f.lookup.as_ref().and_then(|g| g.fields.get("DOI")).and_then(|d| text::normalize_doi(d));
    let doi = f.doi.iter().chain(&looked).map(|d| arxiv_of_doi(d).map_or_else(|| ("doi", d.to_lowercase()), |a| ("arxiv", a.to_lowercase())));
    doi.chain(f.arxiv.iter().map(|a| ("arxiv", a.to_lowercase()))).chain(f.isbn.iter().map(|i| ("isbn", i.clone()))).collect()
}

/// 同一篇已在库里：编号或网址一样
fn known(c: &Connection, f: &Found, urls: &[String]) -> Result<Option<i64>, String> {
    for (kind, id) in numbers(f) {
        let one = |k: &str| (k == kind).then(|| id.clone());
        if let Some(i) = by_ids(c, &Found { doi: one("doi"), arxiv: one("arxiv"), isbn: one("isbn"), ..Default::default() })? {
            return Ok(Some(i));
        }
    }
    by_url(c, urls)
}

/// 建之前在写事务里再比一次：查完到现在，别处已经加了同一篇（交回那一条的结果）
pub fn taken(c: &Connection, a: &New) -> Result<Option<Line>, String> {
    if let Some(id) = known(c, &a.found, &a.urls)? {
        return existing(c, a.line(None), id).map(Some);
    }
    match dup_key(&a.found) {
        Some((t, y)) if !a.allow_duplicate => Ok(Some(title_dups(c, &t, y)?).filter(|d| !d.is_empty()).map(|d| a.duplicate(d))),
        _ => Ok(None),
    }
}

/// 两条是同一篇
fn same(a: &New, f: &Found, urls: &[String]) -> bool {
    let (x, keys) = (numbers(&a.found), urls.iter().filter_map(|u| url_key(u)).collect::<Vec<_>>());
    numbers(f).iter().any(|n| x.contains(n)) || a.urls.iter().filter_map(|u| url_key(u)).any(|k| keys.contains(&k))
}

fn look_up(net: &Net, pacer: &mut Pacer, f: &mut Found) -> Result<Option<Got>, NetError> {
    let got = fetch(net.http, pacer, f)?;
    // 没有题名的不算查到
    Ok(enrich(net.openalex, net.email, net.cancel, pacer, f, got).filter(|g| g.fields.get("title").is_some_and(|t| !t.trim().is_empty())))
}

/// 查一条：查到的放进 `f.lookup`
fn resolve(net: &Net, pacer: &mut Pacer, kind: &str, f: &mut Found, urls: &mut Vec<String>) -> Result<(), Miss> {
    if f.doi.is_some() || f.arxiv.is_some() || f.isbn.is_some() {
        if let Some(got) = look_up(net, pacer, f)? {
            f.lookup = Some(got);
            return Ok(());
        }
        let what = match kind {
            "doi" => "没查到这个 DOI（可能写错了，或登记的机构不给题录）",
            "arxiv" => "arXiv 上没有这个号",
            "isbn" => "Open Library 没有这本书",
            _ => "",
        };
        if kind != "url" {
            return Err(Miss::None(format!("{what}，请核对。")));
        }
    }
    // 网址里的编号查不到（多半是多认了后面一截）：看页面自己标的
    let page = (net.page)(&urls[0]).map_err(|e| match e {
        CallError::Offline(m) => Miss::Offline { why: plain(&m), down: false },
        e => Miss::None(plain(&e.message())),
    })?;
    if !urls.contains(&page.url) {
        urls.push(page.url.clone());
    }
    (f.doi, f.arxiv, f.openalex) = (page.doi.clone(), page.arxiv.clone(), None);
    by_arxiv(f);
    if (f.doi.is_some() || f.arxiv.is_some())
        && let Some(got) = look_up(net, pacer, f)?
    {
        f.lookup = Some(got);
        return Ok(());
    }
    // 照网页建：查不到的编号不写进去
    (f.doi, f.arxiv, f.openalex, f.file) = (None, None, None, None);
    f.lookup = Some(webpage(&page).ok_or_else(|| Miss::None("这一页没有题名。".into()))?);
    Ok(())
}

/// 引擎出错的那句话后面跟着给 `web_fetch` 用的建议（换参数、换付费来源），这里用不上
fn plain(m: &str) -> String {
    m.split_once("。（").map_or_else(|| m.to_string(), |(a, _)| format!("{a}。"))
}

fn webpage(p: &PageMeta) -> Option<Got> {
    let mut fields = BTreeMap::from([("title".to_string(), p.title.clone()?), ("url".to_string(), p.url.clone())]);
    fields.insert("accessDate".into(), text::local_day(&text::now_iso()));
    // 发布时间常带时分，只留到日
    let day = p.published.as_deref().map(|d| d.get(..10).filter(|x| x.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })).unwrap_or(d).to_string());
    // 网站的 lang 常是模板里没改的「en」：题名是中日韩文字的以题名为准
    let lang = crate::text::detect_lang(p.title.as_deref()?).filter(|l| *l != "en" && !p.lang.as_deref().is_some_and(|x| x.to_lowercase().starts_with(l))).map(String::from).or_else(|| p.lang.clone());
    for (k, v) in [("date", &day), ("websiteTitle", &p.site), ("language", &lang)] {
        if let Some(v) = v {
            fields.insert(k.into(), v.clone());
        }
    }
    Some(Got { item_type: "webpage".into(), fields, creators: p.byline.as_deref().map(authors_of).unwrap_or_default(), detail: Some("web".into()) })
}

/// 网页的署名 → 作者（机构、中文名整个放一栏）
fn authors_of(byline: &str) -> Vec<CreatorInput> {
    let mut s = byline.trim();
    for p in ["By ", "by ", "BY ", "作者：", "作者:", "记者：", "记者 "] {
        s = s.strip_prefix(p).unwrap_or(s).trim();
    }
    if s.contains("://") || s.chars().count() > 200 {
        return Vec::new();
    }
    // 「Doe, Jane」是一个人
    if let Some((a, b)) = s.split_once(',')
        && s.is_ascii()
        && [a, b].iter().all(|x| !x.trim().is_empty() && !x.trim().contains([' ', ',', ';']))
    {
        return vec![creator_of(s)];
    }
    let mut names: Vec<String> = Vec::new();
    for x in s.replace(" and ", ";").replace(" & ", ";").split([';', '；', '、', '，', ',', '|']).map(str::trim).filter(|x| x.chars().any(char::is_alphabetic)) {
        match names.last_mut() {
            // 「King, Jr.」的后缀留给前一个人
            Some(last) if net::is_suffix(x) => last.push_str(&format!(", {x}")),
            _ => names.push(x.into()),
        }
    }
    names
        .iter()
        .map(|x| if crate::import::complete::org_like(x) { CreatorInput { role: "author".into(), family: None, given: None, literal: Some(x.clone()) } } else { creator_of(x) })
        .collect()
}

/// 前三位作者的姓（卡上、逐条结果里）
fn who(cs: &[CreatorInput]) -> Option<String> {
    let names: Vec<&str> = cs.iter().filter_map(|c| c.family.as_deref().or(c.literal.as_deref())).filter(|n| !n.trim().is_empty()).collect();
    let more = if names.len() > 3 { format!(" 等 {} 人", names.len()) } else { String::new() };
    (!names.is_empty()).then(|| format!("{}{more}", names[..names.len().min(3)].join("、")))
}

impl New {
    pub fn title(&self) -> String {
        dup_key(&self.found).map_or_else(|| self.input.clone(), |(t, _)| t)
    }

    /// 卡上题名旁边的：作者、年份
    pub fn head(&self) -> String {
        let l = self.line(None);
        let head: Vec<String> = l.authors.into_iter().chain(l.year.map(|y| y.to_string())).collect();
        if head.is_empty() { text::short(&self.input, 80) } else { head.join(" · ") }
    }

    /// 这一条的结果：建成了的（`item`），或还没建、站主没勾的
    pub fn line(&self, item: Option<i64>) -> Line {
        let (status, note) = if item.is_some() { (ADDED, "加进来了。") } else { (UNCHECKED, "站主没勾，没有加。") };
        Line {
            n: self.n,
            input: self.input.clone(),
            status: status.into(),
            item,
            title: Some(self.title()),
            authors: self.found.lookup.as_ref().and_then(|g| who(&g.creators)),
            year: year_of(&self.found),
            note: note.into(),
            ..Default::default()
        }
    }

    /// 题名、年份和库里的 `dups` 一样
    fn duplicate(&self, dups: Vec<i64>) -> Line {
        let with = dups.iter().map(i64::to_string).collect::<Vec<_>>().join("、");
        Line { status: DUPLICATE.into(), note: format!("题名、年份和条目 {with} 一样，没有加；{ALLOW}"), candidates: dups, ..self.line(None) }
    }
}

fn existing(c: &Connection, l: Line, id: i64) -> Result<Line, String> {
    let d = crate::library::item_get(c, id)?;
    let cs: Vec<CreatorInput> = d.creators.into_iter().map(|x| CreatorInput { role: x.role, family: x.family, given: x.given, literal: x.literal }).collect();
    let year = c.query_row("SELECT year FROM items WHERE id = ?1", [id], |r| r.get(0)).map_err(err)?;
    let title = d.title.unwrap_or_default();
    Ok(Line { status: EXISTS.into(), item: Some(id), note: format!("已经在库里：《{}》（条目 {id}）。", text::short(&title, 60)), title: Some(title), authors: who(&cs), year, ..l })
}

/// 逐条查、比重（联网不拿库锁）：交回要建的和不建的（带原因）
pub fn find(state: &AppState, ids: &[String], allow_duplicate: bool, by: &str, net: &Net, pacer: &mut Pacer) -> Result<(Vec<New>, Vec<Line>), String> {
    let mut news: Vec<New> = Vec::new();
    let mut lines = Vec::new();
    // 哪一种编号的服务连不上了
    let mut down: BTreeMap<String, String> = BTreeMap::new();
    // 停了整批都不要：已经查好的也不加
    let stopped = || if net.cancel.load(Ordering::SeqCst) { Err(STOPPED.to_string()) } else { Ok(()) };
    for (n, input) in ids.iter().enumerate() {
        stopped()?;
        let base = Line { n, input: input.clone(), ..Default::default() };
        let (kind, mut found, mut urls) = match identify(input) {
            Ok(x) => x,
            Err(note) => {
                lines.push(Line { status: INVALID.into(), note, ..base });
                continue;
            }
        };
        let mut looked = false;
        let line = loop {
            if let Some(id) = state.with_db(|c| known(c, &found, &urls))? {
                break Some(state.with_db(|c| existing(c, base, id))?);
            }
            if let Some(p) = news.iter().find(|p| same(p, &found, &urls)) {
                break Some(Line { n, input: input.clone(), status: EXISTS.into(), same_as: Some(p.n), ..p.line(None) });
            }
            if looked {
                break None;
            }
            let got = match down.get(&kind) {
                Some(why) => Err(Miss::Offline { why: why.clone(), down: true }),
                None => resolve(net, pacer, &kind, &mut found, &mut urls),
            };
            match got {
                Ok(()) => looked = true,
                Err(Miss::None(note)) => break Some(Line { status: NOT_FOUND.into(), note: format!("{note}没有加。"), ..base }),
                Err(Miss::Offline { why, down: gone }) => {
                    if gone {
                        down.insert(kind.clone(), why.clone());
                    }
                    let why = why.trim_end_matches('。');
                    break Some(Line { status: OFFLINE.into(), note: format!("{why}。没有加，过一会儿可以再试。"), ..base });
                }
            }
        };
        if let Some(l) = line {
            lines.push(l);
            continue;
        }
        let new = New { n, input: input.clone(), kind, found, urls, allow_duplicate, by: by.into() };
        if !allow_duplicate && let Some((t, y)) = dup_key(&new.found) {
            let dups = state.with_db(|c| title_dups(c, &t, y))?;
            let twin = news.iter().find(|p| y.is_some() && dup_key(&p.found).is_some_and(|(pt, py)| py == y && text::title_norm(&pt) == text::title_norm(&t)));
            if !dups.is_empty() || twin.is_some() {
                lines.push(Line { same_as: twin.filter(|_| dups.is_empty()).map(|p| p.n), ..new.duplicate(dups) });
                continue;
            }
        }
        news.push(new);
    }
    stopped()?;
    Ok((news, lines))
}

/// 建一条（在调用方的事务里）：和队列的 `write` 同一套建、并字段、记来源
pub fn put(c: &Connection, a: &New) -> Result<(i64, Vec<DocRef>), String> {
    let stamp = text::now_iso();
    let meta = serde_json::json!({ "tool": "pith_library_add", "by": a.by, "via": a.kind, "input": a.input });
    let item = create(c, &a.kind, &a.found, &meta, &stamp)?;
    let mut refs = merge_into(c, item, &a.found, false, None)?;
    if let Some(oa) = &a.found.openalex {
        crate::metadata::openalex::save(c, item, oa, &stamp)?;
    }
    refs.push(DocRef::item(item));
    Ok((item, refs))
}

/// 每一项最后怎么样了，照给的先后。`got`：真去建的那几项各自的结果；计划里有、它里面没有的是站主没勾
pub fn outcome(plan: &Plan, got: Vec<Line>) -> Vec<Line> {
    let mut lines: Vec<Line> = plan.rest.iter().filter_map(|l| serde_json::from_value(l.clone()).ok()).chain(got).collect();
    for new in plan.items.iter().filter_map(|i| serde_json::from_value::<New>(i.op["add"].clone()).ok()) {
        if !lines.iter().any(|l| l.n == new.n) {
            lines.push(new.line(None));
        }
    }
    lines.sort_by_key(|l| l.n);
    // 和这一批里的某条是同一篇（或题名年份一样）的，看那条最后加没加
    let ends: BTreeMap<usize, Line> = lines.iter().map(|l| (l.n, l.clone())).collect();
    for l in &mut lines {
        let Some(twin) = l.same_as.and_then(|n| ends.get(&n)) else { continue };
        let alike = if l.status == DUPLICATE { "题名、年份一样" } else { "是同一篇" };
        let end = match twin.item {
            Some(id) => format!("那条是条目 {id}"),
            None => "那条没有加".into(),
        };
        l.note = format!("和这一批里的「{}」{alike}，{end}；这一项没有另外加。", twin.input);
        if l.status == DUPLICATE {
            l.candidates = twin.item.into_iter().collect();
            l.note.push_str(ALLOW);
        } else {
            (l.item, l.status, l.candidates) = (twin.item, if twin.item.is_some() { EXISTS.into() } else { twin.status.clone() }, twin.candidates.clone());
        }
    }
    lines
}

/// 没加的那几条写成给模型看的字（没有是空的）
pub fn left_text(lines: &[Line]) -> String {
    lines.iter().filter(|l| l.status != ADDED).map(|l| format!("- {}：{}", l.input, l.note)).collect::<Vec<_>>().join("\n")
}
