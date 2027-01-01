//! 比较已有元数据与联网结果，生成并写入补全计划。

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::{Found, FoundCreator};
use crate::common::err;
use crate::edit::{self, CreatorInput, ItemPatch};
use crate::{fields, text};

/// 一处改动。kind：fill（原来空着）/ conflict（与现有不同）。
/// state：applied（已自动填）/ pending（待确认）/ accepted（用户采用）/ ignored（用户忽略）/ undone（已撤销）/ kept（要撤销时已被改过，保留）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    /// Zotero 字段名；另有 `creators`（作者整组）、`itemType`（文献类型）
    pub field: String,
    pub current: Option<String>,
    pub found: String,
    pub kind: String,
    pub state: String,
}

/// 文献现在的样子（比较用）
#[derive(Debug, Clone)]
pub struct Current {
    pub item_type: String,
    pub fields: BTreeMap<String, String>,
    pub creators: Vec<FoundCreator>,
}

pub(super) fn current(c: &Connection, id: i64) -> Result<Current, String> {
    let item_type: String = c.query_row("SELECT item_type FROM items WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(err)?.ok_or("找不到这条文献，可能已被删除")?;
    let mut st = c.prepare_cached("SELECT role, family, given, literal FROM creators WHERE item_id = ?1 ORDER BY position").map_err(err)?;
    let creators = st
        .query_map([id], |r| Ok(FoundCreator { role: r.get(0)?, family: r.get(1)?, given: r.get(2)?, literal: r.get(3)? }))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    Ok(Current { item_type, fields: fields::load(c, id)?, creators })
}

/// 与现有不同时要用户确认的字段；其余字段（摘要、语言、ISSN、页数……）只在空着时补，不提示不同
const CONFLICT_FIELDS: &[&str] = &[
    "title", "date", "publicationTitle", "bookTitle", "proceedingsTitle", "volume", "issue", "pages", "publisher", "university", "institution",
];
/// 文献类型与查到的不同时，也照样补的字段
const UNIVERSAL: &[&str] = &["title", "date", "abstractNote", "language"];

/// 这种类型在 Zotero 里有没有这个字段（只管会补的这些；标题、日期、期刊 / 书名、摘要、语言各类型都有）。
/// 例如期刊文章没有「出版者」，Crossref 给了也不补。
pub fn allowed(item_type: &str, field: &str) -> bool {
    if UNIVERSAL.contains(&field) || fields::TITLE_FIELDS.contains(&field) || fields::DATE_FIELDS.contains(&field) || fields::CONTAINER_FIELDS.contains(&field) {
        return true;
    }
    if field == "DOI" || field == "ISBN" {
        return true; // 标识本身（新建时写入；补全时 plan 会跳过）
    }
    let list: &[&str] = match item_type {
        "journalArticle" => &["volume", "issue", "pages", "ISSN", "journalAbbreviation", "series"],
        "magazineArticle" => &["volume", "issue", "pages", "ISSN"],
        "newspaperArticle" => &["pages", "ISSN", "edition", "place"],
        "book" => &["publisher", "place", "edition", "numPages", "series", "seriesNumber", "volume"],
        "bookSection" => &["publisher", "place", "edition", "pages", "series", "seriesNumber", "volume"],
        "conferencePaper" => &["conferenceName", "publisher", "place", "volume", "pages", "series"],
        "thesis" => &["university", "place", "thesisType", "numPages"],
        "report" => &["institution", "place", "reportNumber", "reportType", "pages"],
        "encyclopediaArticle" | "dictionaryEntry" => &["publisher", "place", "edition", "pages", "volume"],
        "dataset" | "computerProgram" => &["versionNumber"],
        _ => &[],
    };
    list.contains(&field)
}

/// 日期算不算一样：现有的年份等于查到的任何一个日期（出版、印刷、网络版）的年份
fn date_matches(current: &str, found: &Found, main: &str) -> bool {
    let year = |s: &str| text::parse_date(s).year;
    let Some(y) = year(current) else { return same("date", current, main) };
    std::iter::once(main).chain(found.date_alternatives.iter().map(String::as_str)).any(|d| year(d) == Some(y))
}

/// 字段的显示值（日期去掉排序值部分）
pub(super) fn shown(field: &str, v: &str) -> String {
    if fields::DATE_FIELDS.contains(&field) { text::split_multipart(v).1 } else { v.trim().to_string() }
}

fn norm_pages(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).map(|c| if "‐‑‒–—−".contains(c) { '-' } else { c }).collect::<String>().to_lowercase()
}

fn norm_num(s: &str) -> String {
    let t = s.trim().to_lowercase();
    t.trim_start_matches('0').to_string()
}

/// 两个值算不算一样（只用在会提示不同的字段上）
pub fn same(field: &str, a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    if fields::DATE_FIELDS.contains(&field) {
        // 线上 / 印刷日期常差几天、精度也不同：年份一样就算一样
        let (ya, yb) = (text::parse_date(a).year, text::parse_date(b).year);
        return ya.is_some() && ya == yb;
    }
    match field {
        "pages" => norm_pages(a) == norm_pages(b),
        "volume" | "issue" | "numPages" | "edition" => norm_num(a) == norm_num(b),
        _ => {
            let (na, nb) = (text::title_norm(a), text::title_norm(b));
            !na.is_empty() && na == nb
        }
    }
}

fn creator_name(c: &FoundCreator) -> String {
    match (&c.literal, &c.family, &c.given) {
        (Some(l), _, _) => l.clone(),
        (None, Some(f), Some(g)) => format!("{f}, {g}"),
        (None, Some(f), None) => f.clone(),
        (None, None, Some(g)) => g.clone(),
        _ => String::new(),
    }
}

/// 作者整组的显示：「LeCun, Yann; Bengio, Yoshua」（编者等标注角色）
pub fn creators_text(list: &[FoundCreator]) -> String {
    list.iter()
        .map(|c| if c.role == "author" { creator_name(c) } else { format!("{}（{}）", creator_name(c), c.role) })
        .collect::<Vec<_>>()
        .join("; ")
}

/// 两组作者是否一样：只比作者（author）的姓（单栏的比整名），不分大小写与标点
fn same_creators(a: &[FoundCreator], b: &[FoundCreator]) -> bool {
    let key = |list: &[FoundCreator]| -> Vec<String> {
        list.iter()
            .filter(|c| c.role == "author")
            .map(|c| text::title_norm(c.literal.as_deref().or(c.family.as_deref()).or(c.given.as_deref()).unwrap_or("")))
            .collect()
    };
    let (ka, kb) = (key(a), key(b));
    ka.is_empty() || kb.is_empty() || ka == kb
}

/// 比较现有与查到的：空的补（fill），不同的待确认（conflict）。DOI / ISBN 本身不动。
pub fn plan(cur: &Current, found: &Found) -> Vec<Change> {
    let same_type = cur.item_type == found.item_type;
    let found_container = fields::natural_container(&found.item_type);
    let mut out = Vec::new();
    for (k, v) in &found.fields {
        if k == "DOI" || k == "ISBN" || v.trim().is_empty() {
            continue;
        }
        // 落到这条文献自己用的字段上：标题（案例是 caseName……）、日期、「期刊 / 书名」
        let target: &str = if k == "title" {
            fields::title_field(&cur.fields)
        } else if k == "date" {
            fields::date_field(&cur.fields)
        } else if Some(k.as_str()) == found_container || fields::CONTAINER_FIELDS.contains(&k.as_str()) {
            match fields::container_field(&cur.item_type, &cur.fields) {
                Some(f) => f,
                None => continue,
            }
        } else if same_type || UNIVERSAL.contains(&k.as_str()) {
            k
        } else {
            continue;
        };
        if !allowed(&cur.item_type, target) {
            continue;
        }
        let now = cur.fields.get(target).map(|x| shown(target, x)).filter(|x| !x.is_empty());
        let check_as = if fields::CONTAINER_FIELDS.contains(&target) {
            "publicationTitle"
        } else if fields::DATE_FIELDS.contains(&target) {
            "date"
        } else if fields::TITLE_FIELDS.contains(&target) {
            "title"
        } else {
            target
        };
        match now {
            None => out.push(Change { field: target.into(), current: None, found: v.clone(), kind: "fill".into(), state: "applied".into() }),
            Some(n) if CONFLICT_FIELDS.contains(&check_as) && !(if check_as == "date" { date_matches(&n, found, v) } else { same(check_as, &n, v) }) => {
                out.push(Change { field: target.into(), current: Some(n), found: v.clone(), kind: "conflict".into(), state: "pending".into() })
            }
            _ => {}
        }
    }
    if !found.creators.is_empty() {
        if cur.creators.is_empty() {
            out.push(Change { field: "creators".into(), current: None, found: creators_text(&found.creators), kind: "fill".into(), state: "applied".into() });
        } else if !same_creators(&cur.creators, &found.creators) {
            out.push(Change {
                field: "creators".into(),
                current: Some(creators_text(&cur.creators)),
                found: creators_text(&found.creators),
                kind: "conflict".into(),
                state: "pending".into(),
            });
        }
    }
    // 只有「文档」这种笼统类型才建议改类型（改类型会换掉能用的字段，所以要确认）
    if cur.item_type == "document" && found.item_type != "document" {
        out.push(Change { field: "itemType".into(), current: Some(cur.item_type.clone()), found: found.item_type.clone(), kind: "conflict".into(), state: "pending".into() });
    }
    out.sort_by_key(|c| (rank(&c.field), c.field.clone()));
    out
}

/// 显示顺序：标题、类型、作者、日期、期刊 / 书名、卷期页、出版者……，其余按字段名
fn rank(field: &str) -> usize {
    const ORDER: &[&str] = &["itemType", "creators", "date", "volume", "issue", "pages", "publisher", "place", "edition", "numPages", "ISSN", "language", "abstractNote"];
    if fields::TITLE_FIELDS.contains(&field) {
        0
    } else if fields::CONTAINER_FIELDS.contains(&field) {
        4
    } else {
        ORDER.iter().position(|f| *f == field).map_or(99, |i| if i >= 3 { i + 2 } else { i + 1 })
    }
}

pub(super) fn creator_inputs(list: &[FoundCreator]) -> Vec<CreatorInput> {
    list.iter().map(|c| CreatorInput { role: c.role.clone(), family: c.family.clone(), given: c.given.clone(), literal: c.literal.clone() }).collect()
}

/// 把这些改动写进文献（在调用方的事务里）
pub(super) fn write_changes(c: &Connection, item_id: i64, changes: &[&Change], found: &Found) -> Result<(), String> {
    let mut patch = ItemPatch::default();
    for ch in changes {
        match ch.field.as_str() {
            "creators" => patch.creators = Some(creator_inputs(&found.creators)),
            "itemType" => patch.item_type = Some(ch.found.clone()),
            f => {
                patch.fields.insert(f.to_string(), ch.found.clone());
            }
        }
    }
    if patch.fields.is_empty() && patch.creators.is_none() && patch.item_type.is_none() {
        return Ok(());
    }
    // 联网查到的：字段记 lookup
    edit::item_update_by(c, item_id, &patch, &edit::By::of(edit::By::LOOKUP, Some(&found.source)))?;
    Ok(())
}
