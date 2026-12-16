//! 工具权限的设置和命令：设置 `agent.permissions`（工具名 → 档），
//! Pith 工具页改档，回答里撤销改动。
//! 档怎么用在 `harness::perms`（只那一处查）。

use rusqlite::{Connection, params};
use serde_json::Value;
use tauri::State;

use super::run::{self, Runs};
use super::store::{self, Conversation};
use crate::AppState;
use crate::common::err;
use crate::harness::perms::{self, Level, Saved};

/// 设置里的键
pub const KEY: &str = "agent.permissions";

/// 读进来时旧名（3.4.0 以前的 `library_update` 这些）换成新名；新旧都有的以新名的为准
pub fn load_in(c: &Connection) -> Saved {
    let raw: Saved = crate::metadata::setting(c, KEY).ok().flatten().and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    let (renamed, kept): (Vec<_>, Vec<_>) = raw.into_iter().partition(|(name, _)| perms::canonical(name) != name.as_str());
    let mut saved: Saved = renamed.into_iter().map(|(name, level)| (perms::canonical(&name).to_string(), level)).collect();
    saved.extend(kept);
    saved
}

pub fn load(state: &AppState) -> Saved {
    state.with_db(|c| Ok(load_in(c))).unwrap_or_default()
}

/// 改一档。存的一律是新名，顺手清掉退役的键。
pub(crate) fn set_in(c: &Connection, tool: &str, level: Level) -> Result<(), String> {
    let tool = perms::canonical(tool);
    let undo = perms::managed(tool).ok_or_else(|| format!("没有叫 {tool} 的写的工具。"))?;
    if !perms::allowed(undo, level) {
        return Err(format!("「{}」做了不能撤销，不能设成直接做。", perms::label(tool)));
    }
    let mut saved = load_in(c);
    saved.retain(|name, _| perms::managed(name).is_some());
    saved.insert(tool.into(), level);
    crate::metadata::put_setting(c, KEY, Some(&serde_json::to_string(&saved).map_err(err)?))
}

/// 撤销回答里的改动。这一回还在答时不撤（它可能接着改同一处）。
#[tauri::command(async)]
pub fn chat_change_undo(app: crate::AppHandle, state: State<AppState>, runs: State<Runs>, uid: String, change: String) -> Result<Conversation, String> {
    if runs.running(&uid) {
        return Err("这一回还在答，答完再撤。".into());
    }
    undo_change(&state, &uid, &change)?;
    super::export::start(&app, &uid);
    let conv = state.with_db(|c| store::get(c, &uid))?;
    Ok(run::for_ui(conv, runs.running(&uid)))
}

/// 存着那一行的消息：（行号, body, 第几个）
fn find_row(c: &Connection, conv: &str, change: &str) -> Result<(i64, Value, usize), String> {
    let mut st = c
        .prepare("SELECT m.id, m.body FROM messages m JOIN conversations v ON v.id = m.conversation_id WHERE v.uid = ?1 AND instr(m.body, ?2) > 0 ORDER BY m.id DESC")
        .map_err(err)?;
    let rows = st.query_map(params![conv, change], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
    for (id, body) in rows {
        let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        if let Some(i) = body["changes"].as_array().and_then(|a| a.iter().position(|r| r["id"].as_str() == Some(change))) {
            return Ok((id, body, i));
        }
    }
    Err("找不到这一行改动。".into())
}

/// 撤销一行，记成撤过的
pub fn undo_change(state: &AppState, conv: &str, change: &str) -> Result<(), String> {
    let (_, body, i) = state.with_db(|c| find_row(c, conv, change))?;
    let row = &body["changes"][i];
    if row["undone"].as_bool() == Some(true) {
        return Err("这一行已经撤过了。".into());
    }
    if row["undoable"].as_bool() == Some(false) || row["undo"].is_null() {
        return Err("这一步不能撤销。".into());
    }
    super::changes::undo(state, &row["undo"])?;
    state.with_db(|c| {
        let (id, mut body, i) = find_row(c, conv, change)?;
        body["changes"][i]["undone"] = Value::Bool(true);
        store::set_body(c, id, &body, &crate::text::now_iso())
    })
}
