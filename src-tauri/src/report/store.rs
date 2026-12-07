//! 报告和它的版本（`reports`、`report_versions`，migration 0029）。

use rusqlite::{Connection, OptionalExtension, params};

use super::{Doc, Entry};
use crate::common::{err, new_uid};

#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub uid: String,
    pub title: String,
    pub conversation: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub version: i64,
    pub doc: Doc,
    pub ledger: Vec<Entry>,
    pub message_id: Option<i64>,
    pub created_at: String,
}

/// 这段对话的报告（一段对话最多一份）
pub fn of_conversation(c: &Connection, conv: &str) -> Result<Option<String>, String> {
    c.query_row("SELECT uid FROM reports WHERE conversation = ?1 ORDER BY created_at, uid LIMIT 1", [conv], |r| r.get(0)).optional().map_err(err)
}

/// 有这份报告就交回它的 uid（去掉首尾空白）
pub fn find(c: &Connection, uid: &str) -> Result<Option<String>, String> {
    let uid = uid.trim();
    Ok(c.query_row("SELECT 1 FROM reports WHERE uid = ?1", [uid], |_| Ok(())).optional().map_err(err)?.map(|_| uid.to_string()))
}

pub fn head(c: &Connection, uid: &str) -> Result<Head, String> {
    c.query_row("SELECT uid, title, conversation, created_at, updated_at FROM reports WHERE uid = ?1", [uid], |r| Ok(Head { uid: r.get(0)?, title: r.get(1)?, conversation: r.get(2)?, created_at: r.get(3)?, updated_at: r.get(4)? }))
        .optional()
        .map_err(err)?
        .ok_or_else(|| "这份报告不存在了。".to_string())
}

fn json<T: serde::Serialize>(v: &T) -> Result<String, String> {
    serde_json::to_string(v).map_err(|e| e.to_string())
}

/// 新的一份，第 1 版
pub fn create(c: &Connection, conv: Option<&str>, doc: &Doc, ledger: &[Entry], now: &str) -> Result<String, String> {
    let uid = new_uid()?;
    c.execute("INSERT INTO reports (uid, conversation, title, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)", params![uid, conv, doc.title, now]).map_err(err)?;
    c.execute("INSERT INTO report_versions (report, version, doc, ledger, created_at) VALUES (?1, 1, ?2, ?3, ?4)", params![uid, json(doc)?, json(&ledger)?, now]).map_err(err)?;
    Ok(uid)
}

/// 下一版：交回版本号。标题跟着最新一版
pub fn add_version(c: &Connection, uid: &str, doc: &Doc, ledger: &[Entry], now: &str) -> Result<i64, String> {
    head(c, uid)?;
    let v: i64 = c.query_row("SELECT COALESCE(MAX(version), 0) + 1 FROM report_versions WHERE report = ?1", [uid], |r| r.get(0)).map_err(err)?;
    c.execute("INSERT INTO report_versions (report, version, doc, ledger, created_at) VALUES (?1, ?2, ?3, ?4, ?5)", params![uid, v, json(doc)?, json(&ledger)?, now]).map_err(err)?;
    c.execute("UPDATE reports SET title = ?2, updated_at = ?3 WHERE uid = ?1", params![uid, doc.title, now]).map_err(err)?;
    Ok(v)
}

/// 一版（`None` 是最新的）
pub fn version(c: &Connection, uid: &str, v: Option<i64>) -> Result<Version, String> {
    let row = |r: &rusqlite::Row| -> rusqlite::Result<(i64, String, String, Option<i64>, String)> { Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)) };
    let got = match v {
        Some(v) => c.query_row("SELECT version, doc, ledger, message_id, created_at FROM report_versions WHERE report = ?1 AND version = ?2", params![uid, v], row),
        None => c.query_row("SELECT version, doc, ledger, message_id, created_at FROM report_versions WHERE report = ?1 ORDER BY version DESC LIMIT 1", [uid], row),
    }
    .optional()
    .map_err(err)?;
    let (version, doc, ledger, message_id, created_at) = got.ok_or_else(|| match v {
        Some(v) => format!("这份报告没有第 {v} 版。"),
        None => "这份报告不存在了。".to_string(),
    })?;
    Ok(Version { version, doc: serde_json::from_str(&doc).map_err(|e| format!("报告读不出来：{e}"))?, ledger: serde_json::from_str(&ledger).unwrap_or_default(), message_id, created_at })
}

/// 全部版本：（版本号, 什么时候）
pub fn versions(c: &Connection, uid: &str) -> Result<Vec<(i64, String)>, String> {
    let mut st = c.prepare("SELECT version, created_at FROM report_versions WHERE report = ?1 ORDER BY version").map_err(err)?;
    st.query_map([uid], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 下一个新块的号：所有版本里用过的最大号 + 1（删掉的号不重用）
pub fn next_block(c: &Connection, uid: &str) -> Result<u32, String> {
    let mut st = c.prepare("SELECT doc FROM report_versions WHERE report = ?1").map_err(err)?;
    let docs: Vec<String> = st.query_map([uid], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    let max = docs
        .iter()
        .filter_map(|d| serde_json::from_str::<Doc>(d).ok())
        .flat_map(|d| d.blocks.into_iter().filter_map(|b| b.id().strip_prefix('b').and_then(|n| n.parse::<u32>().ok())))
        .max()
        .unwrap_or(0);
    Ok(max + 1)
}

/// 带这一版报告卡的那条回答（存回答时记；同一回里出的前几版也记在它上面）
pub fn link_message(c: &Connection, uid: &str, version: i64, message: i64) -> Result<(), String> {
    c.execute("UPDATE report_versions SET message_id = ?3 WHERE report = ?1 AND version <= ?2 AND message_id IS NULL", params![uid, version, message]).map_err(err)?;
    Ok(())
}
