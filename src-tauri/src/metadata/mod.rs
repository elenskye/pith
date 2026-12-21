//! 联网补全：按 DOI / ISBN 联网查元数据，补到文献上。
//! 规则：
//! - 只有在设置里打开了才联网（第一次用之前界面先说明会发什么、发给谁，用户同意后才打开）；
//! - 填了 OpenAlex 密钥时，有 DOI 的条目在查 doi.org 后再免费按 DOI 取一次 OpenAlex 单篇记录，补空字段并记下 OpenAlex 编号和参考文献；
//! - 查到的只**自动填空着的**字段（作者整组为空时才填作者）；与现有不同的列为「待确认」，用户逐条采用或忽略；
//! - 每次查询记一行 `metadata_lookups`（查到的记录、改了什么、每处改动的状态）；自动填的可以撤销（只撤销之后没再被改过的）；
//! - 联网时不拿数据库锁：`prepare`（读库）→ `fetch`（联网）→ `record`（写库）；
//! - 导入后、填了 DOI / ISBN 后、启动与填密钥补旧时在后台排队查（`Queue` + `work`），一次一条、不超速。

pub mod commands;
pub mod net;
pub mod openalex;

use crate::common::{Tx, err};
use crate::edit::{self, ItemPatch};
use crate::search::DocRef;
use crate::text;
use net::{Http, NetError, Outcome, Pacer};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[cfg(test)]
use std::{collections::VecDeque, sync::Mutex};

mod comparison;
mod queue;

pub use comparison::*;
pub use queue::{Progress, Queue, Db, work_with};
#[cfg(test)]
pub use queue::work;

// ---------------- 标识与查到的记录 ----------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identifier {
    Doi(String),
    Isbn(String),
}

impl Identifier {
    /// 存库用：`doi:10.1/x`、`isbn:9780140449136`
    pub fn key(&self) -> String {
        match self {
            Identifier::Doi(d) => format!("doi:{}", d.to_lowercase()),
            Identifier::Isbn(i) => format!("isbn:{i}"),
        }
    }
    /// 给人看：`DOI 10.1/x`
    pub fn label(&self) -> String {
        match self {
            Identifier::Doi(d) => format!("DOI {d}"),
            Identifier::Isbn(i) => format!("ISBN {i}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundCreator {
    pub role: String,
    pub family: Option<String>,
    pub given: Option<String>,
    pub literal: Option<String>,
}

/// 查到的记录：字段已换成 Zotero 字段名（`date` 是原文，如 2015-05-27）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    /// crossref / datacite / … / openlibrary
    pub source: String,
    pub item_type: String,
    pub fields: BTreeMap<String, String>,
    pub creators: Vec<FoundCreator>,
    /// 其他日期（印刷版、网络版），比较年份时也算
    #[serde(default)]
    pub date_alternatives: Vec<String>,
}

// ---------------- 设置 ----------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// None = 还没问过用户（第一次用前界面要先说明范围）
    pub enabled: Option<bool>,
    /// 导入后、填了 DOI / ISBN 后自动查
    pub auto: bool,
    /// 联系邮箱（只放在发给 doi.org / Crossref 的请求里）
    pub email: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatch {
    pub enabled: Option<bool>,
    pub auto: Option<bool>,
    /// 空字符串 = 不带邮箱
    pub email: Option<String>,
}

pub(crate) fn setting(c: &Connection, key: &str) -> Result<Option<String>, String> {
    c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional().map_err(err)
}

pub(crate) fn put_setting(c: &Connection, key: &str, value: Option<&str>) -> Result<(), String> {
    match value {
        Some(v) => c.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value", params![key, v]),
        None => c.execute("DELETE FROM settings WHERE key = ?1", [key]),
    }
    .map_err(err)?;
    Ok(())
}

pub fn settings_get(c: &Connection) -> Result<Settings, String> {
    Ok(Settings {
        enabled: setting(c, "metadata.enabled")?.map(|v| v == "1"),
        auto: setting(c, "metadata.auto")?.is_none_or(|v| v == "1"),
        email: setting(c, "metadata.email")?.filter(|e| !e.is_empty()),
    })
}

/// 邮箱只做最基本的检查：一个 @、两边不空、没有空白、不太长
fn check_email(e: &str) -> Result<(), String> {
    let ok = e.len() <= 200 && !e.chars().any(char::is_whitespace) && e.split('@').count() == 2 && e.split('@').all(|p| !p.is_empty()) && e.rsplit('@').next().is_some_and(|d| d.contains('.'));
    if ok { Ok(()) } else { Err(format!("邮箱格式不对：{e}")) }
}

pub fn settings_set(c: &Connection, p: &SettingsPatch) -> Result<Settings, String> {
    let tx = Tx::begin(c)?;
    if let Some(e) = &p.enabled {
        put_setting(&tx, "metadata.enabled", Some(if *e { "1" } else { "0" }))?;
    }
    if let Some(a) = &p.auto {
        put_setting(&tx, "metadata.auto", Some(if *a { "1" } else { "0" }))?;
    }
    if let Some(e) = &p.email {
        let e = e.trim();
        if !e.is_empty() {
            check_email(e)?;
        }
        put_setting(&tx, "metadata.email", Some(e).filter(|e| !e.is_empty()))?;
    }
    tx.commit()?;
    settings_get(c)
}

/// 自动查（导入后、改了 DOI / ISBN 后）：打开了联网、也打开了自动
pub fn auto_allowed(c: &Connection) -> bool {
    settings_get(c).is_ok_and(|s| s.enabled == Some(true) && s.auto)
}

/// 某次导入带来的、有 DOI 或 ISBN 的文献
pub fn run_items(c: &Connection, run_id: i64) -> Result<Vec<i64>, String> {
    let mut st = c
        .prepare("SELECT id FROM items WHERE import_run_id = ?1 AND deleted_at IS NULL AND (doi IS NOT NULL OR isbn IS NOT NULL) ORDER BY id")
        .map_err(err)?;
    st.query_map([run_id], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 库里全部有 DOI 或 ISBN 的文献（设置页「补全全部文献」）
pub fn all_items(c: &Connection) -> Result<Vec<i64>, String> {
    let mut st = c.prepare("SELECT id FROM items WHERE deleted_at IS NULL AND (doi IS NOT NULL OR isbn IS NOT NULL) ORDER BY id").map_err(err)?;
    st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

pub fn require_enabled(c: &Connection) -> Result<Settings, String> {
    let s = settings_get(c)?;
    match s.enabled {
        Some(true) => Ok(s),
        Some(false) => Err("联网补全已关闭，可以在「设置」里打开".into()),
        None => Err("还没有打开联网补全：第一次使用前请先确认联网范围".into()),
    }
}

/// 这条文献可以用来查的标识：DOI 在前（字段或 extra 里的「DOI: …」），ISBN（统一成 13 位）在后。回收站里的不查。
pub fn identifiers_of(c: &Connection, item_id: i64) -> Result<Vec<Identifier>, String> {
    let row: Option<(Option<String>, Option<String>, Option<String>)> = c
        .query_row("SELECT doi, isbn, deleted_at FROM items WHERE id = ?1", [item_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()
        .map_err(err)?;
    let Some((doi, isbn, None)) = row else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    if let Some(d) = doi.as_deref().and_then(text::normalize_doi) {
        out.push(Identifier::Doi(d));
    }
    if let Some(i) = isbn.as_deref().and_then(text::isbn13) {
        out.push(Identifier::Isbn(i));
    }
    Ok(out)
}

/// 用户粘贴的一段文字 → 标识（按空白、逗号、分号分开；DOI 可带 https://doi.org/、doi: 前缀；ISBN 可带连字符）。
/// 返回认出的（去重）和认不出的片段。
pub fn parse_identifiers(input: &str) -> (Vec<Identifier>, Vec<String>) {
    let mut ids: Vec<Identifier> = Vec::new();
    let mut bad = Vec::new();
    for tok in input.split(|c: char| c.is_whitespace() || c == ',' || c == '，' || c == ';' || c == '；').map(|t| t.trim_matches(['.', '。', '"', '“', '”'])) {
        if tok.is_empty() {
            continue;
        }
        let tok_l = tok.to_ascii_lowercase();
        let isbn_tok = tok_l.strip_prefix("isbn:").or_else(|| tok_l.strip_prefix("isbn")).unwrap_or(&tok_l).to_string();
        let id = if let Some(d) = text::normalize_doi(tok).filter(|d| d.contains('/') && d.len() > 7) {
            Some(Identifier::Doi(d))
        } else {
            isbn_checked(&isbn_tok).map(Identifier::Isbn)
        };
        match id {
            Some(id) if !ids.iter().any(|x| x.key() == id.key()) => ids.push(id),
            Some(_) => {}
            None if tok.eq_ignore_ascii_case("isbn") || tok.eq_ignore_ascii_case("doi") => {}
            None => bad.push(tok.to_string()),
        }
    }
    (ids, bad)
}

/// 用户输入的 ISBN：只由数字、连字符、X 组成，校验位对，统一成 13 位
pub(crate) fn isbn_checked(tok: &str) -> Option<String> {
    if !tok.chars().all(|c| c.is_ascii_digit() || c == '-' || c == 'x' || c == 'X') {
        return None;
    }
    let d = text::normalize_isbn(tok)?;
    let digit = |b: u8| if b == b'X' { 10 } else { u32::from(b - b'0') };
    let ok = match d.len() {
        10 => d.bytes().enumerate().map(|(i, b)| digit(b) * (10 - i as u32)).sum::<u32>() % 11 == 0,
        13 => d.bytes().enumerate().map(|(i, b)| digit(b) * if i % 2 == 0 { 1 } else { 3 }).sum::<u32>() % 10 == 0,
        _ => false,
    };
    if ok { text::isbn13(&d) } else { None }
}

// ---------------- 查询记录 ----------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LookupView {
    pub id: i64,
    pub item_id: i64,
    pub identifier: String,
    /// import / edit / manual / add
    pub trigger: String,
    /// found / not_found / failed
    pub status: String,
    pub source: Option<String>,
    pub message: Option<String>,
    pub changes: Vec<Change>,
    pub created_at: String,
    pub updated_at: String,
}

fn lookup_view(c: &Connection, id: i64) -> Result<LookupView, String> {
    c.query_row(
        "SELECT id, item_id, identifier, trigger, status, source, message, changes, created_at, updated_at FROM metadata_lookups WHERE id = ?1",
        [id],
        |r| {
            Ok(LookupView {
                id: r.get(0)?,
                item_id: r.get(1)?,
                identifier: r.get(2)?,
                trigger: r.get(3)?,
                status: r.get(4)?,
                source: r.get(5)?,
                message: r.get(6)?,
                changes: serde_json::from_str(&r.get::<_, String>(7)?).unwrap_or_default(),
                created_at: r.get(8)?,
                updated_at: r.get(9)?,
            })
        },
    )
    .optional()
    .map_err(err)?
    .ok_or_else(|| "找不到这次联网补全的记录".to_string())
}

/// 这条文献最近一次联网补全。OpenAlex 补旧插的新记录挤不掉原来还待确认的（[`REVIEW_IDS`] 同一个判定）：
/// 还算数的几条里先给有待确认的 doi.org / Open Library 那条，再给有待确认的 OpenAlex 那条，都没有给最新的
pub fn latest(c: &Connection, item_id: i64) -> Result<Option<LookupView>, String> {
    let mut st = c
        .prepare_cached(
            "SELECT m.id, m.source IS 'openalex',
                    EXISTS (SELECT 1 FROM json_each(m.changes) j WHERE json_extract(j.value, '$.state') = 'pending')
               FROM metadata_lookups m
              WHERE m.item_id = ?1
                AND NOT EXISTS (SELECT 1 FROM metadata_lookups x WHERE x.item_id = m.item_id AND x.id > m.id
                                  AND (x.source IS NOT 'openalex' OR m.source IS 'openalex'))
              ORDER BY m.id DESC",
        )
        .map_err(err)?;
    let live: Vec<(i64, bool, bool)> = st.query_map([item_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    let pick = live.iter().find(|(_, oa, pending)| *pending && !*oa).or_else(|| live.iter().find(|(_, _, pending)| *pending)).or(live.first());
    pick.map(|(id, _, _)| lookup_view(c, *id)).transpose()
}

/// 还算数的 doi.org / Open Library 那条里待确认的字段（OpenAlex 补旧不在这几处另起待确认：doi.org 优先）
fn held_fields(c: &Connection, item_id: i64) -> Result<Vec<String>, String> {
    let mut st = c
        .prepare_cached(
            "SELECT json_extract(j.value, '$.field')
               FROM metadata_lookups m, json_each(m.changes) j
              WHERE m.item_id = ?1 AND m.source IS NOT 'openalex'
                AND json_extract(j.value, '$.state') = 'pending'
                AND NOT EXISTS (SELECT 1 FROM metadata_lookups x WHERE x.item_id = m.item_id AND x.id > m.id AND x.source IS NOT 'openalex')",
        )
        .map_err(err)?;
    st.query_map([item_id], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 联网回来时条目还在、标识没换：发请求时问的（`asked`：doi.org / Open Library 的标识；`doi`：OpenAlex 的 DOI）现在还是这条文献的。
/// 联网期间站主把 DOI 改了、条目进了回收站：查到的是旧标识的，一样不写（改了标识另排一次）
fn still_asked(c: &Connection, item_id: i64, asked: Option<&Identifier>, doi: Option<&str>) -> Result<bool, String> {
    let now: Vec<String> = identifiers_of(c, item_id)?.iter().map(Identifier::key).collect();
    if now.is_empty() {
        return Ok(false);
    }
    Ok(asked.is_none_or(|id| now.contains(&id.key())) && doi.is_none_or(|d| now.contains(&Identifier::Doi(d.to_string()).key())))
}

/// 联网查的结果
pub enum Fetched {
    Found { id: Identifier, found: Found },
    /// 每个标识都查过，都没有（最后一个的原因）
    NotFound { id: Identifier, message: String },
}

/// 依次按 DOI、ISBN 查，查到一个就停。
pub fn fetch(http: &dyn Http, pacer: &mut Pacer, ids: &[Identifier]) -> Result<Fetched, NetError> {
    let mut last = None;
    for id in ids {
        match net::lookup(http, pacer, id)? {
            Outcome::Found(found) => return Ok(Fetched::Found { id: id.clone(), found }),
            Outcome::NotFound(m) => last = Some((id.clone(), m)),
        }
    }
    let (id, message) = last.ok_or_else(|| NetError::Other("这条文献没有 DOI 或 ISBN".into()))?;
    Ok(Fetched::NotFound { id, message })
}

/// 一条文献这次补全的结果（汇总进度用）
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ItemResult {
    pub found: bool,
    pub filled: usize,
    pub conflicts: usize,
}

/// 记下查询结果：查到时按**现在**的库重新比较（联网期间可能被改过），空的直接补上，不同的列为待确认。
#[cfg(test)]
pub fn record(c: &Connection, item_id: i64, trigger: &str, fetched: Result<Fetched, String>) -> Result<(ItemResult, Vec<DocRef>), String> {
    record_with_openalex(c, item_id, trigger, fetched, None, None)
}

/// 同 [`record`]，在同一事务里一并保存 OpenAlex 记录（有则存；`asked_doi` 是问 OpenAlex 时用的 DOI）。
/// 条目进了回收站、标识换了：什么都不写（[`still_asked`]）
pub fn record_with_openalex(
    c: &Connection,
    item_id: i64,
    trigger: &str,
    fetched: Result<Fetched, String>,
    oa: Option<&openalex::OpenAlexRecord>,
    asked_doi: Option<&str>,
) -> Result<(ItemResult, Vec<DocRef>), String> {
    let tx = Tx::begin(c)?;
    let asked = match &fetched {
        Ok(Fetched::Found { id, .. } | Fetched::NotFound { id, .. }) => Some(id),
        Err(_) => None,
    };
    if !still_asked(&tx, item_id, asked, oa.and(asked_doi))? {
        return Ok((ItemResult::default(), Vec::new()));
    }
    let now = text::now_iso();
    let insert = |identifier: &str, status: &str, source: Option<&str>, message: Option<&str>, record: Option<String>, changes: &[Change]| -> Result<(), String> {
        tx.execute(
            "INSERT INTO metadata_lookups (item_id, identifier, trigger, status, source, message, record, changes, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
            params![item_id, identifier, trigger, status, source, message, record, serde_json::to_string(changes).map_err(err)?, now],
        )
        .map_err(err)?;
        Ok(())
    };
    let (result, refs) = match fetched {
        Err(message) => {
            let id = identifiers_of(&tx, item_id)?.first().map(Identifier::key).unwrap_or_default();
            insert(&id, "failed", None, Some(&message), None, &[])?;
            (ItemResult::default(), Vec::new())
        }
        Ok(Fetched::NotFound { id, message }) => {
            insert(&id.key(), "not_found", None, Some(&message), None, &[])?;
            (ItemResult::default(), Vec::new())
        }
        Ok(Fetched::Found { id, found }) => {
            let changes = plan(&current(&tx, item_id)?, &found);
            let fills: Vec<&Change> = changes.iter().filter(|ch| ch.state == "applied").collect();
            write_changes(&tx, item_id, &fills, &found)?;
            let res = ItemResult { found: true, filled: fills.len(), conflicts: changes.len() - fills.len() };
            insert(&id.key(), "found", Some(&found.source), None, Some(serde_json::to_string(&found).map_err(err)?), &changes)?;
            (res, if fills.is_empty() { Vec::new() } else { vec![DocRef::item(item_id)] })
        }
    };
    if let Some(oa) = oa {
        openalex::save(&tx, item_id, oa, &now)?;
    }
    tx.commit()?;
    Ok((result, refs))
}

/// 只查了 OpenAlex（补旧或之前已查过 doi.org）：存 `item_openalex`；有空字段或冲突时补全并记一条 `metadata_lookups`，无改动时不覆盖原有待确认记录。
/// doi.org 那条还待确认的字段不另起待确认；条目进了回收站、DOI 换了（`asked_doi` 不再是它的）什么都不写
pub fn record_openalex_only(
    c: &Connection,
    item_id: i64,
    trigger: &str,
    oa: Option<&openalex::OpenAlexRecord>,
    found: Option<&Found>,
    asked_doi: Option<&str>,
) -> Result<(ItemResult, Vec<DocRef>), String> {
    let tx = Tx::begin(c)?;
    if !still_asked(&tx, item_id, None, asked_doi)? {
        return Ok((ItemResult::default(), Vec::new()));
    }
    let now = text::now_iso();
    if let Some(rec) = oa {
        openalex::save(&tx, item_id, rec, &now)?;
    }
    let (result, refs) = match found {
        Some(found) => {
            let held = held_fields(&tx, item_id)?;
            let mut changes = plan(&current(&tx, item_id)?, found);
            changes.retain(|ch| !(ch.state == "pending" && held.contains(&ch.field)));
            if changes.is_empty() {
                (ItemResult { found: true, filled: 0, conflicts: 0 }, Vec::new())
            } else {
                let fills: Vec<&Change> = changes.iter().filter(|ch| ch.state == "applied").collect();
                write_changes(&tx, item_id, &fills, found)?;
                let identifier = oa.map(|r| format!("doi:{}", r.doi.to_ascii_lowercase())).unwrap_or_default();
                tx.execute(
                    "INSERT INTO metadata_lookups (item_id, identifier, trigger, status, source, message, record, changes, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 'found', ?4, NULL, ?5, ?6, ?7, ?7)",
                    params![item_id, identifier, trigger, found.source, serde_json::to_string(found).map_err(err)?, serde_json::to_string(&changes).map_err(err)?, now],
                )
                .map_err(err)?;
                let res = ItemResult { found: true, filled: fills.len(), conflicts: changes.len() - fills.len() };
                (res, if fills.is_empty() { Vec::new() } else { vec![DocRef::item(item_id)] })
            }
        }
        None => (ItemResult::default(), Vec::new()),
    };
    tx.commit()?;
    Ok((result, refs))
}

fn stored_found(c: &Connection, lookup_id: i64) -> Result<Found, String> {
    let rec: Option<String> = c.query_row("SELECT record FROM metadata_lookups WHERE id = ?1", [lookup_id], |r| r.get(0)).optional().map_err(err)?.flatten();
    rec.and_then(|r| serde_json::from_str(&r).ok()).ok_or_else(|| "这次补全没有查到记录".to_string())
}

fn save_changes(c: &Connection, lookup_id: i64, changes: &[Change]) -> Result<(), String> {
    c.execute(
        "UPDATE metadata_lookups SET changes = ?1, updated_at = ?2 WHERE id = ?3",
        params![serde_json::to_string(changes).map_err(err)?, text::now_iso(), lookup_id],
    )
    .map_err(err)?;
    Ok(())
}

/// 处理一处待确认：采用（写入查到的值）或忽略
pub fn resolve(c: &Connection, lookup_id: i64, field: &str, accept: bool) -> Result<(LookupView, Vec<DocRef>), String> {
    let mut view = lookup_view(c, lookup_id)?;
    let i = view.changes.iter().position(|ch| ch.field == field && ch.state == "pending").ok_or("这一处已经处理过了，请刷新")?;
    let tx = Tx::begin(c)?;
    let deleted: Option<String> = tx.query_row("SELECT deleted_at FROM items WHERE id = ?1", [view.item_id], |r| r.get(0)).optional().map_err(err)?.flatten();
    if deleted.is_some() {
        return Err("这条文献在回收站里，恢复后才能修改".into());
    }
    let mut refs = Vec::new();
    if accept {
        let found = stored_found(&tx, lookup_id)?;
        write_changes(&tx, view.item_id, &[&view.changes[i]], &found)?;
        refs.push(DocRef::item(view.item_id));
    }
    view.changes[i].state = (if accept { "accepted" } else { "ignored" }).into();
    save_changes(&tx, lookup_id, &view.changes)?;
    tx.commit()?;
    Ok((lookup_view(c, lookup_id)?, refs))
}

/// 撤销这次自动填的字段。之后被改过的（值已不是当时填的）保留不动。返回撤销了几处。
pub fn undo(c: &Connection, lookup_id: i64) -> Result<(LookupView, usize, Vec<DocRef>), String> {
    let mut view = lookup_view(c, lookup_id)?;
    let tx = Tx::begin(c)?;
    let cur = current(&tx, view.item_id)?;
    let found = stored_found(&tx, lookup_id).ok();
    let mut patch = ItemPatch::default();
    let mut n = 0;
    for ch in view.changes.iter_mut().filter(|ch| ch.state == "applied") {
        let unchanged = match ch.field.as_str() {
            "creators" => found.as_ref().is_some_and(|f| creators_text(&cur.creators) == creators_text(&f.creators)),
            f => cur.fields.get(f).is_some_and(|v| shown(f, v) == ch.found.trim()),
        };
        if !unchanged {
            ch.state = "kept".into();
            continue;
        }
        if ch.field == "creators" {
            patch.creators = Some(Vec::new());
        } else {
            patch.fields.insert(ch.field.clone(), String::new());
        }
        ch.state = "undone".into();
        n += 1;
    }
    if n == 0 && !view.changes.iter().any(|ch| ch.state == "kept") {
        return Err("这次补全没有可以撤销的改动".into());
    }
    if n > 0 {
        edit::item_update(&tx, view.item_id, &patch)?;
    }
    save_changes(&tx, lookup_id, &view.changes)?;
    tx.commit()?;
    Ok((lookup_view(c, lookup_id)?, n, if n > 0 { vec![DocRef::item(view.item_id)] } else { Vec::new() }))
}

/// 还算数的补全记录里有待确认改动的文献（「待确认」视图）。还算数：doi.org / Open Library 那条只被之后同类的盖掉，
/// OpenAlex 补旧那条被之后任何一条盖掉（补旧插的新记录挤不掉原来的待确认；详情 [`latest`] 同一个判定）
pub const REVIEW_IDS: &str = "SELECT m.item_id FROM metadata_lookups m
     WHERE NOT EXISTS (SELECT 1 FROM metadata_lookups x WHERE x.item_id = m.item_id AND x.id > m.id
                         AND (x.source IS NOT 'openalex' OR m.source IS 'openalex'))
       AND EXISTS (SELECT 1 FROM json_each(m.changes) j WHERE json_extract(j.value, '$.state') = 'pending')";

// ---------------- 排队：导入后、改了 DOI / ISBN 后在后台查 ----------------

/// 要不要查这条：回收站里的、没有 DOI / ISBN 的不查；导入触发的，这个标识查过（查到或确认没有）就不再查；
/// 改了标识触发的，标识和上次一样就不查；手动的总是查。
pub fn prepare(c: &Connection, item_id: i64, trigger: &str) -> Result<Option<Vec<Identifier>>, String> {
    let ids = identifiers_of(c, item_id)?;
    if ids.is_empty() {
        return Ok(None);
    }
    let keys: Vec<String> = ids.iter().map(Identifier::key).collect();
    let skip = match trigger {
        "import" => {
            let mut st = c.prepare_cached("SELECT identifier FROM metadata_lookups WHERE item_id = ?1 AND status IN ('found', 'not_found')").map_err(err)?;
            let done: Vec<String> = st.query_map([item_id], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
            keys.iter().any(|k| done.contains(k))
        }
        "edit" => latest(c, item_id)?.is_some_and(|l| keys.contains(&l.identifier) && l.status != "failed"),
        "openalex" => true,
        _ => false,
    };
    Ok((!skip).then_some(ids))
}

// ---------------- 按 DOI / ISBN 新建文献 ----------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Existing {
    pub identifier: String,
    pub item_id: i64,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Missed {
    pub identifier: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddReport {
    pub created: Vec<i64>,
    /// 库里已经有（没有重复添加）
    pub existing: Vec<Existing>,
    pub not_found: Vec<Missed>,
    /// 认不出是 DOI 还是 ISBN 的片段
    pub invalid: Vec<String>,
    /// 联网失败（后面的没有再查）
    pub failed: Option<String>,
}

/// 一次最多添加多少个
pub const MAX_ADD: usize = 50;

/// 第一步（读库）：认出标识，库里已有的挑出来。返回要联网查的和报告的开头。
pub fn add_prepare(c: &Connection, input: &str) -> Result<(Vec<Identifier>, AddReport), String> {
    require_enabled(c)?;
    let (ids, invalid) = parse_identifiers(input);
    if ids.is_empty() {
        return Err(if invalid.is_empty() { "没有输入 DOI 或 ISBN".into() } else { format!("认不出 DOI 或 ISBN：{}", invalid.join("、")) });
    }
    if ids.len() > MAX_ADD {
        return Err(format!("一次最多添加 {MAX_ADD} 个"));
    }
    let mut report = AddReport { invalid, ..Default::default() };
    let mut todo = Vec::new();
    for id in ids {
        let hit: Option<(i64, Option<String>)> = match &id {
            Identifier::Doi(d) => c.query_row("SELECT id, title FROM items WHERE deleted_at IS NULL AND lower(doi) = ?1", [d.to_lowercase()], |r| Ok((r.get(0)?, r.get(1)?))),
            Identifier::Isbn(i) => c.query_row("SELECT id, title FROM items WHERE deleted_at IS NULL AND isbn = ?1", [i], |r| Ok((r.get(0)?, r.get(1)?))),
        }
        .optional()
        .map_err(err)?;
        match hit {
            Some((item_id, title)) => report.existing.push(Existing { identifier: id.label(), item_id, title }),
            None => todo.push(id),
        }
    }
    Ok((todo, report))
}

/// 第三步（写库）：按查到的记录新建一条文献（来源记为 lookup），记一行补全记录。
#[cfg(test)]
pub fn add_create(c: &Connection, collection: Option<i64>, id: &Identifier, found: &Found) -> Result<(i64, Vec<DocRef>), String> {
    add_create_with_openalex(c, collection, id, found, None)
}

/// 同 [`add_create`]，在同一事务里一并保存 OpenAlex 记录。
pub fn add_create_with_openalex(
    c: &Connection,
    collection: Option<i64>,
    id: &Identifier,
    found: &Found,
    oa: Option<&openalex::OpenAlexRecord>,
) -> Result<(i64, Vec<DocRef>), String> {
    let tx = Tx::begin(c)?;
    let now = text::now_iso();
    let item_id = edit::item_create(&tx, &found.item_type, collection)?;
    let mut patch = ItemPatch { creators: Some(creator_inputs(&found.creators)), ..Default::default() };
    for (k, v) in found.fields.iter().filter(|(k, _)| allowed(&found.item_type, k)) {
        patch.fields.insert(k.clone(), v.clone());
    }
    // 标识本身：DOI 字段（没有 DOI 字段的类型 Zotero 也照样存）；ISBN
    match id {
        Identifier::Doi(d) => {
            patch.fields.insert("DOI".into(), d.clone());
        }
        Identifier::Isbn(i) => {
            patch.fields.entry("ISBN".into()).or_insert_with(|| i.clone());
        }
    }
    edit::item_update_by(&tx, item_id, &patch, &edit::By::of(edit::By::LOOKUP, Some(&found.source)))?;
    let meta = serde_json::json!({ "identifier": id.key(), "source": found.source });
    tx.execute("UPDATE items SET source = 'lookup', source_key = ?1, source_meta = ?2 WHERE id = ?3", params![id.key(), meta.to_string(), item_id])
        .map_err(err)?;
    let changes: Vec<Change> = patch
        .fields
        .iter()
        .map(|(k, v)| Change { field: k.clone(), current: None, found: v.clone(), kind: "fill".into(), state: "applied".into() })
        .collect();
    tx.execute(
        "INSERT INTO metadata_lookups (item_id, identifier, trigger, status, source, record, changes, created_at, updated_at)
         VALUES (?1, ?2, 'add', 'found', ?3, ?4, ?5, ?6, ?6)",
        params![item_id, id.key(), found.source, serde_json::to_string(found).map_err(err)?, serde_json::to_string(&changes).map_err(err)?, now],
    )
    .map_err(err)?;
    if let Some(oa) = oa {
        openalex::save(&tx, item_id, oa, &now)?;
    }
    tx.commit()?;
    Ok((item_id, vec![DocRef::item(item_id)]))
}

#[cfg(test)]
mod tests;
