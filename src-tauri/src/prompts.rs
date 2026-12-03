//! 提示词库（2.0.0 第 8 期，`decisions/0055`、`0058`；migration 0024）：从空的开始，不导入 Peck 的。
//! 输入框里写好的一段存成提示词；`/` 单子里、⌘K 里选了填进输入框；改名、改、删在 ⌘K 的条目上做。

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use tauri::State;

use crate::AppState;
use crate::common::err;
use crate::text::now_iso;

/// 名字最多几个字（存的时候没给名字：取全文第一行）
pub const NAME_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    pub uid: String,
    pub name: String,
    pub body: String,
    pub updated_at: String,
}

/// 名字：给了用给的，没给取正文第一行；都截到 `NAME_CHARS` 个字
fn name_of(name: &str, body: &str) -> String {
    let n = name.trim();
    let base = if n.is_empty() { body.trim().lines().next().unwrap_or("").trim() } else { n };
    let mut out: String = base.chars().take(NAME_CHARS).collect();
    if base.chars().count() > NAME_CHARS {
        out.push('…');
    }
    out
}

/// 最近改过的在前
pub fn list(c: &Connection) -> Result<Vec<Prompt>, String> {
    let mut st = c.prepare("SELECT uid, name, body, updated_at FROM prompts ORDER BY updated_at DESC, id DESC").map_err(err)?;
    let rows = st
        .query_map([], |r| Ok(Prompt { uid: r.get(0)?, name: r.get(1)?, body: r.get(2)?, updated_at: r.get(3)? }))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err);
    rows
}

pub fn get(c: &Connection, uid: &str) -> Result<Prompt, String> {
    c.query_row("SELECT uid, name, body, updated_at FROM prompts WHERE uid = ?1", [uid], |r| Ok(Prompt { uid: r.get(0)?, name: r.get(1)?, body: r.get(2)?, updated_at: r.get(3)? }))
        .optional()
        .map_err(err)?
        .ok_or_else(|| "这条提示词不在了。".into())
}

pub fn save(c: &Connection, name: &str, body: &str, now: &str) -> Result<Prompt, String> {
    if body.trim().is_empty() {
        return Err("提示词是空的。".into());
    }
    let uid = crate::common::new_uid()?;
    c.execute("INSERT INTO prompts (uid, name, body, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)", params![uid, name_of(name, body), body.trim_end(), now]).map_err(err)?;
    get(c, &uid)
}

/// 改名、改正文（没给的不动）
pub fn update(c: &Connection, uid: &str, name: Option<&str>, body: Option<&str>, now: &str) -> Result<Prompt, String> {
    let old = get(c, uid)?;
    let body = body.map(str::trim_end).unwrap_or(&old.body).to_string();
    if body.trim().is_empty() {
        return Err("提示词是空的。".into());
    }
    let name = match name {
        Some(n) => name_of(n, &body),
        None => old.name,
    };
    c.execute("UPDATE prompts SET name = ?2, body = ?3, updated_at = ?4 WHERE uid = ?1", params![uid, name, body, now]).map_err(err)?;
    get(c, uid)
}

pub fn delete(c: &Connection, uid: &str) -> Result<(), String> {
    c.execute("DELETE FROM prompts WHERE uid = ?1", [uid]).map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn prompt_list(state: State<AppState>) -> Result<Vec<Prompt>, String> {
    state.with_db(|c| list(c))
}

#[tauri::command]
pub fn prompt_save(state: State<AppState>, name: String, body: String) -> Result<Prompt, String> {
    state.with_db(|c| save(c, &name, &body, &now_iso()))
}

#[tauri::command]
pub fn prompt_update(state: State<AppState>, uid: String, name: Option<String>, body: Option<String>) -> Result<Prompt, String> {
    state.with_db(|c| update(c, &uid, name.as_deref(), body.as_deref(), &now_iso()))
}

#[tauri::command]
pub fn prompt_delete(state: State<AppState>, uid: String) -> Result<(), String> {
    state.with_db(|c| delete(c, &uid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts_start_empty_and_save_use_edit_delete() {
        let c = crate::db::tests::memory_db();
        assert!(list(&c).unwrap().is_empty(), "从空的开始");
        let p = save(&c, "", "把这一段改成更短的句子\n第二行", "2026-12-03T10:00:00Z").unwrap();
        assert_eq!(p.name, "把这一段改成更短的句子", "没给名字取第一行");
        assert!(save(&c, "x", "  \n", "2026-12-03T10:00:00Z").is_err(), "空的不存");
        let q = save(&c, "审稿", "挑三个最大的问题", "2026-12-03T10:01:00Z").unwrap();
        assert_eq!(list(&c).unwrap().iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["审稿", "把这一段改成更短的句子"]);
        let r = update(&c, &p.uid, Some("改短"), None, "2026-12-03T10:02:00Z").unwrap();
        assert_eq!((r.name.as_str(), r.body.as_str()), ("改短", "把这一段改成更短的句子\n第二行"), "改名不动正文");
        let r = update(&c, &p.uid, None, Some("新的正文"), "2026-12-03T10:03:00Z").unwrap();
        assert_eq!((r.name.as_str(), r.body.as_str()), ("改短", "新的正文"));
        assert_eq!(list(&c).unwrap()[0].uid, p.uid, "改过的排前面");
        delete(&c, &q.uid).unwrap();
        assert_eq!(list(&c).unwrap().len(), 1);
        assert!(get(&c, &q.uid).is_err());
        let long = save(&c, &"长".repeat(60), "x", "2026-12-03T10:04:00Z").unwrap();
        assert_eq!(long.name.chars().count(), NAME_CHARS + 1, "太长的名字截短、加省略号");
    }
}
