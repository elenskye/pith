//! 工具 `pith_library_add`：给几个 DOI、arXiv 号、ISBN 或网址，当场查、当场建条目，不进队列。
//! 查（[`look_up`]）和建（[`create`]、[`merge_into`]）和后台队列是同一套；这里只多了：
//! - **查到才建**：查不到、断网、写错的都不建，逐条说原因；
//! - **不重复建**：同编号、同网址的算已在；题名年份撞上的退回，`allow_duplicate` 才建；一批里的也互相比；
//! - **网址**：网址里、页面 `<meta>` 里有编号的照编号入，都没有的抓一次网页取题名（`web::page_meta`）。界面贴网址照旧不取网页。
//!
//! 查好的（[`New`]）整份存在改库卡上，站主点头以后照它建，不再联网；写之前在写事务里连不建的那几行再核一遍（[`recheck`]）。
//! 文献库「新建 › 按编号添加」也走这里（[`by_hand`]）：不上卡，查好就建。
//! 不做「入库前」备份：⌘Z 已经兜住；而且每个 pith-mcp 进程都会备一次，把 App 自己留的那几份挤掉。

mod records;
pub use records::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::merge::merge_into;
use super::{Found, Got, arxiv_id, by_ids, by_url, create, creator_of, dup_key, enrich, fetch, ids_in, ids_of_url, pieces, title_dups, url_key, year_of};
use crate::AppState;
use crate::common::err;
use crate::edit::CreatorInput;
use crate::harness::perms::Plan;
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
/// 查的时候在库里，写之前刚被移走
const REMOVED: &str = "removed";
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
    #[serde(default)]
    pub original: Option<Original>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// 题名年份撞上的已有条目
    pub candidates: Vec<i64>,
    /// 和这一批里的第几个是同一篇
    pub same_as: Option<usize>,
    /// 因为库里有、这一批里有才没建的：写之前照它再核一遍
    pub key: Option<Key>,
    pub preview: Option<serde_json::Value>,
}

/// 拿来比重的
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Key {
    sha: Option<String>,
    record_doi: Option<String>,
    section_authors: Option<String>,
    /// （种类, 小写的号）：给的和查到的题录里的都算，arXiv 发的 DOI 算成 arXiv 号
    ids: Vec<(String, String)>,
    /// 归一过的（[`url_key`]）
    urls: Vec<String>,
    /// 放行只针对库内，同批仍比原件和题名年份。
    allow_duplicate: bool,
    title: Option<(String, Option<i64>)>,
}

impl Key {
    fn of(f: &Found, urls: &[String], allow_duplicate: bool) -> Self {
        let looked = f.lookup.as_ref().and_then(|g| g.fields.get("DOI")).and_then(|d| text::normalize_doi(d));
        let doi = f.doi.iter().chain(&looked).map(|d| arxiv_of_doi(d).map_or_else(|| ("doi", d.clone()), |a| ("arxiv", a)));
        let all = doi.chain(f.arxiv.iter().map(|a| ("arxiv", a.clone()))).chain(f.isbn.iter().map(|i| ("isbn", i.clone())));
        Key {
            sha: None,
            record_doi: f.record.as_ref().and(f.doi.as_ref()).map(|d| d.to_lowercase()),
            section_authors: f.record.as_ref().filter(|g| section(&g.item_type)).and_then(|g| names(&g.creators)),
            ids: all.map(|(k, id)| (k.to_string(), id.to_lowercase())).collect(),
            urls: urls.iter().filter_map(|u| url_key(u)).collect(),
            title: dup_key(f),
            allow_duplicate,
        }
    }

    /// 同一篇：编号或网址一样
    fn same(&self, o: &Key) -> bool {
        (self.sha.is_some() && self.sha == o.sha) || self.ids.iter().any(|x| o.ids.contains(x)) || self.urls.iter().any(|u| o.urls.contains(u))
    }

    /// 题名、年份一样
    fn alike(&self, o: &Key) -> bool {
        if self.section_authors.as_ref().zip(o.section_authors.as_ref()).is_some_and(|(a, b)| a != b) { return false; }
        matches!((&self.title, &o.title), (Some((a, Some(x))), Some((b, Some(y)))) if x == y && text::title_norm(a) == text::title_norm(b))
    }

    // 核实题录有明确 DOI 时，共用网址、原件、书号或题名年份都不能盖过 DOI 冲突。
    fn conflicts(&self, c: &Connection, id: i64) -> Result<bool, String> {
        let Some(doi) = &self.record_doi else { return Ok(false) };
        let other: Option<String> = c.query_row("SELECT doi FROM items WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
        Ok(other.is_some_and(|d| !d.is_empty() && !doi.eq_ignore_ascii_case(&d)))
    }

    /// 库里已有同一篇（不在回收站）
    fn known(&self, c: &Connection) -> Result<Option<i64>, String> {
        for (kind, id) in &self.ids {
            let one = |k: &str| (k == kind).then(|| id.clone());
            let f = Found { doi: one("doi"), arxiv: one("arxiv"), isbn: one("isbn"), ..Default::default() };
            let mut skip = Vec::new();
            while let Some(i) = by_ids(c, &f, &skip)? {
                if !self.conflicts(c, i)? { return Ok(Some(i)); }
                skip.push(i);
            }
        }
        let mut skip = Vec::new();
        while let Some(i) = by_url(c, &self.urls, &skip)? {
            if !self.conflicts(c, i)? { return Ok(Some(i)); }
            skip.push(i);
        }
        Ok(None)
    }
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
    // 全角的写法换成半角（网址原样）。标点留着：编号到哪儿为止要看它（[`pieces`]）
    let half: String = if input.trim_start().starts_with("http") { input.into() } else {
        input.chars().map(|c| if "，；（）".contains(c) { c } else { text::halfwidth(c) }).collect()
    };
    let mut t = half.trim_matches(|c: char| c.is_whitespace() || "。.,;\"“”‘’<>《》".contains(c));
    // 「DOI: 10.…」
    if t.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("doi")) && t[3..].trim_start_matches([':', ' ']).starts_with("10.") {
        t = t[3..].trim_start_matches([':', ' ']);
    }
    if t.is_empty() {
        return Err(format!("是空的。{ONLY}"));
    }
    if crate::import::formats::detect_format("", t).is_some() {
        return Err(format!("BibTeX、RIS 原文请写进 records。{ONLY}"));
    }
    let pieces = pieces(t);
    let alone = pieces.len() == 1;
    let mut ids: Vec<_> = pieces.into_iter().filter_map(|(_, id)| id).collect();
    // 「书号ISBN978…」这样和字连着写的
    if !ids.iter().any(|(k, _)| ["isbn", "url"].contains(k))
        && let Some(i) = ids_in(t).2
    {
        ids.push(("isbn", i));
    }
    if ids.len() > 1 {
        return Err(format!("这一项里不止一个编号。{ONLY}"));
    }
    let (kind, id) = ids.pop().ok_or_else(|| format!("认不出编号。{ONLY}"))?;
    // 夹在话里的网址不知道到哪里为止
    if kind == "url" && !alone {
        return Err(format!("网址要单独写，前后不带别的字。{ONLY}"));
    }
    let mut f = Found::default();
    let mut urls = Vec::new();
    match kind {
        "doi" => f.doi = Some(id),
        "arxiv" => f.arxiv = Some(id),
        "isbn" => f.isbn = Some(id),
        _ => {
            // 和队列一样：网址里的编号照编号查，网址留在最低一层
            (f.doi, f.arxiv) = ids_of_url(&id);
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
    arxiv_id(id)
}

/// arXiv 发的 DOI 改按 arXiv 号查：arXiv 那边才有正式版的 DOI
fn by_arxiv(f: &mut Found) -> bool {
    let own = f.doi.as_deref().and_then(arxiv_of_doi);
    if own.is_some() {
        (f.doi, f.arxiv) = (None, own);
    }
    f.arxiv.is_some()
}

/// 这一行（带着 `key`）库里已经有了：编号、网址一样的是已在，再看题名年份。交回照库里现在写好的那一行
fn held(c: &Connection, l: &Line) -> Result<Option<Line>, String> {
    let Some(key) = &l.key else { return Ok(None) };
    let l = Line { item: None, candidates: Vec::new(), same_as: None, ..l.clone() };
    if !key.allow_duplicate && let Some(sha) = &key.sha
        && let Some((att, item)) = c.query_row(
            "SELECT a.id, a.item_id FROM attachments a LEFT JOIN items i ON a.item_id=i.id LEFT JOIN notes n ON a.note_id=n.id
             WHERE n.deleted_at IS NULL AND a.sha256=?1 AND a.deleted_at IS NULL AND i.deleted_at IS NULL
               AND (?2 IS NULL OR i.doi IS NULL OR lower(i.doi)=?2) ORDER BY a.item_id IS NULL, a.id LIMIT 1",
            rusqlite::params![sha, key.record_doi], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?))).optional().map_err(err)?
    {
        let owner = item.map_or_else(|| "独立附件".into(), |id| format!("条目 {id}"));
        return Ok(Some(Line { status: EXISTS.into(), item, note: format!("原件内容与{owner}的附件 {att} 一样。"), ..l }));
    }
    if let Some(id) = key.known(c)? {
        let d = crate::library::item_get(c, id)?;
        let cs: Vec<CreatorInput> = d.creators.into_iter().map(|x| CreatorInput { role: x.role, family: x.family, given: x.given, literal: x.literal }).collect();
        let year = c.query_row("SELECT year FROM items WHERE id = ?1", [id], |r| r.get(0)).map_err(err)?;
        let title = d.title.unwrap_or_default();
        return Ok(Some(Line { status: EXISTS.into(), item: Some(id), note: format!("已经在库里：《{}》（条目 {id}）。", text::short(&title, 60)), title: Some(title), authors: who(&cs), year, ..l }));
    }
    if key.allow_duplicate { return Ok(None); }
    let Some((title, year)) = &key.title else { return Ok(None) };
    let mut dups = Vec::new();
    for id in title_dups(c, title, *year)? {
        if key.conflicts(c, id)? { continue; }
        if let Some(authors) = &key.section_authors {
            let cs: Vec<_> = crate::library::item_get(c, id)?.creators.into_iter()
                .map(|x| CreatorInput { role: x.role, family: x.family, given: x.given, literal: x.literal }).collect();
            if names(&cs).is_some_and(|other| other != *authors) { continue; }
        }
        dups.push(id);
    }
    let with = dups.iter().map(i64::to_string).collect::<Vec<_>>().join("、");
    Ok((!dups.is_empty()).then(|| Line { status: DUPLICATE.into(), note: format!("题名、年份和条目 {with} 一样，没有加；{ALLOW}"), candidates: dups, ..l }))
}

/// 写之前在写事务里照库里现在的样子再核一遍：要建的哪几条还没有，和不建的那几行（刚被别处加了的、计划里就没上卡的）
pub fn recheck(c: &Connection, plan: &Plan, news: &[&New]) -> Result<(Vec<bool>, Vec<Line>), String> {
    let hits: Vec<Option<Line>> = news.iter().map(|n| held(c, &n.line(None))).collect::<Result<_, _>>()?;
    let fresh = hits.iter().map(Option::is_none).collect();
    let mut lines: Vec<Line> = hits.into_iter().flatten().collect();
    for l in rest_of(plan).filter(|l| l.key.is_some()) {
        match held(c, &l)? {
            Some(now) => lines.push(now),
            // 和这一批里的某条重的，看那条最后加没加（[`outcome`]）
            None if l.same_as.is_some() => {}
            None => lines.push(Line { status: REMOVED.into(), item: None, candidates: Vec::new(), note: "刚刚被移走了，没有加；要的话再加一次。".into(), ..l }),
        }
    }
    Ok((fresh, lines))
}

fn rest_of(plan: &Plan) -> impl Iterator<Item = Line> + '_ {
    plan.rest.iter().filter_map(|l| serde_json::from_value(l.clone()).ok())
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
    let day = p.publication_date();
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
    use regex::Regex;
    use std::sync::LazyLock;
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:(?:(?:written\s+by|by|author(?:\(s\)|s)?|记者|作者)\s*[:：]|(?:written\s+by|by|作者|author|记者|dr\.?|prof\.?)\s+|文\s*[/／])\s*)+").unwrap());
    static DEGREE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:,?\s*\b(?:ph\.?d|m\.?d|m\.?sc|mba)\.?)+$").unwrap());
    static AND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+and\s+|&").unwrap());
    static LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:(?:senior|contributing|editorial|staff|guest|site)\s+)*(?:authors?|staff|admin(?:istrator)?|team|editors?|contributors?|writers?|记者|作者|编辑部)$").unwrap());
    if byline.contains("://") || byline.chars().count() > 500 { return Vec::new(); }
    let mut out = Vec::new();
    let literal = |s: &str| CreatorInput { role: "author".into(), family: None, given: None, literal: Some(s.into()) };
    let org = |s: &str| crate::import::complete::org_like(s) || s.split_whitespace().any(|w| matches!(w.to_ascii_lowercase().as_str(), "centers" | "bank" | "fund"));
    for group in byline.split([';', '；', '、', '，', '|']) {
        let group = PREFIX.replace(group.trim(), "");
        let group = group.split(" - ").next().unwrap_or_default().trim();
        // 先看连接词前的机构标志，避免把「人名 & 机构」也吞成一个机构。
        let first = AND.split(group).next().unwrap_or_default().trim();
        if org(first) || group.rsplit_once('&').is_some_and(|(_, tail)| tail.trim().eq_ignore_ascii_case("company")) {
            out.push(literal(group));
            continue;
        }
        for part in AND.split(group) {
            let part = PREFIX.replace(part.trim(), "");
            let words: Vec<_> = part.split_whitespace().collect();
            if words.len() > 1 && words.iter().all(|w| (2..=4).contains(&w.chars().count()) && w.chars().all(|c| ('一'..='鿿').contains(&c))) {
                out.extend(words.into_iter().map(literal));
                continue;
            }
            let part = if part.ends_with(", Md.") { std::borrow::Cow::Borrowed(part.as_ref()) } else { DEGREE.replace(&part, "") };
            let mut names: Vec<(&str, Option<&str>)> = Vec::new();
            for x in part.split(',').map(str::trim).filter(|x| x.chars().any(char::is_alphabetic) && !LABEL.is_match(x)) {
                if let Some(last) = names.last_mut() && (net::is_suffix(x) || x == "IV") {
                    last.1 = Some(x);
                } else {
                    names.push((x, None));
                }
            }
            let reversed;
            if let [(a, None), (b, suffix)] = &names[..] && (!a.contains(' ') || (a.split_whitespace().count() == 2 && !b.contains(' ')))
                && [a, b].iter().all(|x| text::detect_lang(x).is_none_or(|l| l == "en") && !org(x))
            {
                reversed = format!("{a}, {b}");
                names = vec![(&reversed, *suffix)];
            }
            for (x, suffix) in names {
                let uncertain = x.split_whitespace().count() > 5 || x.chars().any(|c| !c.is_alphabetic() && !" .,-'’".contains(c));
                let mut author = if uncertain || org(x) { literal(x) } else { creator_of(x) };
                if !x.contains(',') && let (Some(g), Some(f)) = (&mut author.given, &mut author.family) {
                    while let Some((given, particle)) = g.rsplit_once(' ')
                        && matches!(particle, "van" | "von" | "de" | "del" | "der" | "den" | "della" | "la" | "le" | "du" | "di" | "da")
                    {
                        *f = format!("{particle} {f}");
                        *g = given.trim_end().into();
                    }
                }
                if let Some(s) = suffix {
                    if let Some(g) = &mut author.given { g.push_str(&format!(", {s}")); }
                    else { author = literal(&format!("{x}, {s}")); }
                }
                out.push(author);
            }
        }
    }
    out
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
        self.head_with(self.found.record.as_ref().and_then(|g| names(&g.creators)))
    }

    /// 同上，给模型看的：名单长的只列前几位
    pub fn brief_head(&self) -> String {
        self.head_with(None)
    }

    fn head_with(&self, authors: Option<String>) -> String {
        let l = self.line(None);
        let authors = authors.or(l.authors);
        let mut head: Vec<String> = authors.into_iter().chain(l.year.map(|y| y.to_string())).collect();
        if let Some(file) = &self.original {
            head.push(file.file.clone());
        }
        if head.is_empty() { text::short(&self.input, 80) } else { head.join(" · ") }
    }

    /// 这一条的结果：建成了的（`item`），或还没建、站主没勾的
    pub fn line(&self, item: Option<i64>) -> Line {
        let (status, note) = if item.is_some() { (ADDED, "加进来了。") } else { (UNCHECKED, "站主没勾，没有加。") };
        let mut l = Line { status: status.into(), item, note: note.into(), ..line_of(self.n, &self.input, &self.found, &self.urls, self.allow_duplicate) };
        l.warnings.clone_from(&self.warnings);
        if self.found.record.is_some() {
            if let Some(k) = &mut l.key {
                k.sha = self.original.as_ref().map(|o| o.sha.clone());
            }
            if let (Some(p), Some(file)) = (&mut l.preview, &self.original) { p["file"] = file.file.clone().into(); }
        }
        l
    }
}

/// 一行里和做没做成无关的那些
fn line_of(n: usize, input: &str, f: &Found, urls: &[String], allow_duplicate: bool) -> Line {
    Line {
        n,
        input: input.into(),
        title: dup_key(f).map(|(t, _)| t),
        authors: f.record.as_ref().and_then(|g| brief(&g.creators)).or_else(|| f.lookup.as_ref().and_then(|g| who(&g.creators))),
        year: year_of(f),
        preview: f.record.as_ref().or(f.lookup.as_ref()).map(|g| {
            let group: Vec<_> = shown(&g.creators).iter().map(|p| {
                let mut v = serde_json::json!({"role":p.role});
                for (k, s) in [("name", &p.literal), ("family", &p.family), ("given", &p.given)] {
                    if let Some(x) = s { v[k] = x.clone().into(); }
                }
                v
            }).collect();
            let mut v = serde_json::json!({"type": g.item_type, "title": g.fields.get("title"), "creators": group, "date": g.fields.get("date"), "file": null});
            if long(&g.creators) { v["creators_total"] = g.creators.len().into(); }
            v
        }),
        key: Some(Key::of(f, urls, allow_duplicate)),
        ..Default::default()
    }
}

/// 逐条查、比重（联网不拿库锁）：交回要建的和不建的（带原因）
pub fn find(state: &AppState, ids: &[String], allow_duplicate: bool, by: &str, net: &Net, pacer: &mut Pacer) -> Result<(Vec<New>, Vec<Line>), String> {
    let mut news: Vec<New> = Vec::new();
    let mut lines = Vec::new();
    // 前面要建的那几条，拿来比
    let mut batch: Vec<Line> = Vec::new();
    // 哪一种编号的服务连不上了
    let mut down: BTreeMap<String, String> = BTreeMap::new();
    // 停了整批都不要：已经查好的也不加
    let stopped = || if net.cancel.load(Ordering::SeqCst) { Err(STOPPED.to_string()) } else { Ok(()) };
    for (n, input) in ids.iter().enumerate() {
        stopped()?;
        let failed = |status: &str, note: String| Line { n, input: input.clone(), status: status.into(), note, ..Default::default() };
        let (kind, mut found, mut urls) = match identify(input) {
            Ok(x) => x,
            Err(note) => {
                lines.push(failed(INVALID, note));
                continue;
            }
        };
        // 查之前、查到以后各比一次重
        let mut looked = false;
        let line = loop {
            let l = line_of(n, input, &found, &urls, allow_duplicate);
            if let Some(l) = state.with_db(|c| held(c, &l))? {
                break Some(l);
            }
            let twin = |f: fn(&Key, &Key) -> bool| batch.iter().find(|p| p.key.as_ref().zip(l.key.as_ref()).is_some_and(|(a, b)| f(a, b))).map(|p| p.n);
            if let Some((same_as, status)) = twin(Key::same).map(|n| (n, EXISTS)).or_else(|| twin(Key::alike).map(|n| (n, DUPLICATE))) {
                break Some(Line { status: status.into(), same_as: Some(same_as), ..l });
            }
            if looked {
                let people = found.lookup.as_ref().map_or(0, |g| g.creators.len());
                if let Err(why) = creator_count(people) {
                    break Some(Line { status: INVALID.into(), note: format!("{why}没有加。"), ..l });
                }
                batch.push(l);
                break None;
            }
            let got = match down.get(&kind) {
                Some(why) => Err(Miss::Offline { why: why.clone(), down: true }),
                None => resolve(net, pacer, &kind, &mut found, &mut urls),
            };
            match got {
                Ok(()) => looked = true,
                Err(Miss::None(note)) => break Some(failed(NOT_FOUND, format!("{note}没有加。"))),
                Err(Miss::Offline { why, down: gone }) => {
                    if gone {
                        down.insert(kind.clone(), why.clone());
                    }
                    let why = why.trim_end_matches('。');
                    break Some(failed(OFFLINE, format!("{why}。没有加，过一会儿可以再试。")));
                }
            }
        };
        match line {
            Some(l) => lines.push(l),
            None => {
                let warnings = found.lookup.as_ref().map(|g| records::dataset_gaps(&found, g)).unwrap_or_default();
                news.push(New { n, input: input.clone(), kind, found, urls, allow_duplicate, by: by.into(), original: None, warnings });
            }
        }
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
    super::add_tags(c, item, &a.found.tags)?;
    if let Some(oa) = &a.found.openalex {
        crate::metadata::openalex::save(c, item, oa, &stamp)?;
    }
    refs.push(DocRef::item(item));
    Ok((item, refs))
}

/// 「按编号添加」那个框一次最多几个
const MAX_BY_HAND: usize = 50;

/// 「按编号添加」的结果
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub created: Vec<i64>,
    pub existing: Vec<Existing>,
    /// 没查到的、没连上的、认不出的：站主写的原样
    pub not_found: Vec<String>,
    pub offline: Vec<String>,
    pub invalid: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Existing {
    pub item_id: i64,
    pub title: Option<String>,
}

/// 文献库「按编号添加」：切开、查、建，新建的放进 `collection`，一起算撤销的一步。
/// 题名年份撞上的照样建：站主自己写的编号，「可能重复」里看得到
pub fn by_hand(state: &AppState, input: &str, collection: Option<i64>, net: &Net, pacer: &mut Pacer) -> Result<Report, String> {
    if crate::import::formats::detect_format("", input.trim()).is_some() {
        return Err("BibTeX、RIS 直接贴进文献库。".into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut ids = Vec::new();
    let mut known = 0;
    for (s, id) in pieces(input) {
        // 单独一个「DOI」是编号前面的标签
        if ["doi", "isbn", "arxiv"].iter().any(|l| s.eq_ignore_ascii_case(l)) || !seen.insert(id.clone().map_or_else(|| s.clone(), |(_, id)| id)) {
            continue;
        }
        known += usize::from(id.is_some());
        ids.push(s);
    }
    if known == 0 {
        return Err("没有认得出的编号。".into());
    }
    if known > MAX_BY_HAND {
        return Err(format!("一次最多 {MAX_BY_HAND} 个。"));
    }
    let (news, mut lines) = find(state, &ids, true, "文献库", net, pacer)?;
    // 和这一批里前面那条是同一篇的，看那一条
    lines.retain(|l| l.same_as.is_none());
    lines.extend(crate::undoable(state, "按编号添加", |c| {
        let (mut got, mut refs) = (Vec::new(), Vec::new());
        for n in &news {
            if let Some(l) = held(c, &n.line(None))? {
                got.push(l);
                continue;
            }
            let (item, more) = put(c, n)?;
            if let Some(coll) = collection {
                crate::edit::collection_add(c, coll, &[crate::edit::Target::item(item)])?;
            }
            refs.extend(more);
            got.push(n.line(Some(item)));
        }
        Ok((got, refs))
    })?);
    lines.sort_by_key(|l| l.n);
    let mut r = Report::default();
    for l in lines {
        match (l.status.as_str(), l.item) {
            (ADDED, Some(id)) => r.created.push(id),
            (_, Some(id)) if r.created.contains(&id) || r.existing.iter().any(|e| e.item_id == id) => {}
            (_, Some(id)) => r.existing.push(Existing { item_id: id, title: l.title }),
            (OFFLINE, _) => r.offline.push(l.input),
            (INVALID, _) => r.invalid.push(l.input),
            _ => r.not_found.push(l.input),
        }
    }
    Ok(r)
}

/// 每一项最后怎么样了，照给的先后。`lines`：写的时候核过、建成的那几行；计划里有、它里面没有的是照旧的和站主没勾的
pub fn outcome(plan: &Plan, mut lines: Vec<Line>) -> Vec<Line> {
    let news = plan.items.iter().filter_map(|i| serde_json::from_value::<New>(i.op["add"].clone()).ok()).map(|n| n.line(None));
    for l in rest_of(plan).chain(news) {
        if !lines.iter().any(|x| x.n == l.n) {
            lines.push(l);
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
        } else {
            // 同一篇的几行，题录也用同一份
            let status = if twin.item.is_some() { EXISTS.into() } else { twin.status.clone() };
            *l = Line { n: l.n, input: std::mem::take(&mut l.input), note: std::mem::take(&mut l.note), warnings: std::mem::take(&mut l.warnings), same_as: l.same_as, status, preview: l.preview.take().or_else(|| twin.preview.clone()), ..twin.clone() };
        }
    }
    for l in &mut lines { l.note.push_str(&l.warnings.join("；")); }
    lines
}

/// 没加的那几条写成给模型看的字（没有是空的）
pub fn left_text(lines: &[Line]) -> String {
    lines.iter().filter(|l| l.status != ADDED).map(|l| format!("- {}：{}", l.input, l.note)).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_byline_distinguishes_labels_people_and_organizations() {
        for label in ["Senior Contributing Authors", "Staff", "Admin", "Editorial Team", "By Staff", "https://example.org"] {
            assert!(authors_of(label).is_empty(), "{label}");
        }
        let authors = authors_of("Author(s): Kevin Lane Keller; Written by Dr. Jane Doe, PhD and Smith, John & World Health Organization、作者：张三、文/李四");
        assert_eq!(names(&authors).unwrap(), "Keller, Kevin Lane; Doe, Jane; Smith, John; World Health Organization; 张三; 李四");
        assert_eq!(authors[3].literal.as_deref(), Some("World Health Organization"));
        assert_eq!(authors[4].literal.as_deref(), Some("张三"));
        assert_eq!(names(&authors_of("By Anne Reed, Tom Lee")).unwrap(), "Reed, Anne; Lee, Tom");
        assert_eq!(authors_of("A. B. (Guest)")[0].literal.as_deref(), Some("A. B. (Guest)"));
    }

    #[test]
    fn web_dates_have_no_zero_month_or_day() {
        for (raw, expected) in [("2024-00-00", "2024"), ("2024-00-00 2024", "2024"), ("2024-03-00", "2024-03"), ("2024-03-15T05:00", "2024-03-15"), ("March 2024", "March 2024")] {
            let p = PageMeta { title: Some("Test".into()), published: Some(raw.into()), ..Default::default() };
            assert_eq!(webpage(&p).unwrap().fields["date"], expected);
        }
    }

    #[test]
    fn web_names_preserve_organizations_suffixes_and_particles() {
        for org in ["Department of Health and Human Services", "Centers for Disease Control and Prevention", "University of California, Berkeley", "Pew Research Center, Inc.", "World Bank", "McKinsey & Company"] {
            let a = authors_of(org);
            assert_eq!(a.len(), 1, "{org}");
            assert_eq!(a[0].literal.as_deref(), Some(org));
        }
        for (raw, expected) in [("Smith, John, Jr.", "Smith, John, Jr."), ("John Smith, IV","Smith, John, IV"), ("Vincent van Gogh","van Gogh, Vincent"),
            ("van Gogh, Vincent","van Gogh, Vincent"), ("Charles de Gaulle","de Gaulle, Charles"), ("García Márquez, Gabriel","García Márquez, Gabriel"),
            ("张三 李四 王五","张三; 李四; 王五"), ("作者 张三","张三"), ("Author Jane Doe","Doe, Jane"), ("Jane Doe - Reuters","Doe, Jane"), ("Rahman, Md.","Rahman, Md.")] {
            assert_eq!(names(&authors_of(raw)).as_deref(), Some(expected), "{raw}");
        }
    }
}
