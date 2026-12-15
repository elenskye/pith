//! 工具权限的设置和命令：设置 `agent.permissions`（工具名 → 档），
//! 权限表（`agent_permissions`）、改一档（`agent_permission_set`）、撤销回答里改库的那一行（`chat_change_undo`）。
//! 档怎么用在 `harness::perms`（只那一处查）。

use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::Value;
use tauri::State;

use super::run::{self, Runs};
use super::store::{self, Conversation};
use crate::AppState;
use crate::common::err;
use crate::harness::perms::{self, Level, Saved, Undo, WRITERS, Writes};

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

/// 权限表的一行
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermRow {
    pub tool: String,
    pub plugin: String,
    /// 插件的中文名（`plugin.json` 的 `pith.title`）
    pub plugin_title: String,
    pub label: String,
    pub writes: Writes,
    pub undo: Undo,
    pub level: Level,
    /// 项目里的现有规矩：只看不改
    pub fixed: bool,
}

/// 全部写的工具：由权限管的，加项目里的那几个（`fixed`，照项目的规矩，`perms::fixed_level`）
pub fn rows(saved: &Saved) -> Vec<PermRow> {
    WRITERS
        .iter()
        .map(|t| {
            let fixed = perms::managed(t.name).is_none();
            let level = if fixed { perms::fixed_level(t.name) } else { perms::level_of(saved, t.name, t.undo) };
            PermRow { tool: t.name.into(), plugin: t.plugin.into(), plugin_title: crate::plugins::title(t.plugin), label: perms::label(t.name).into(), writes: t.writes, undo: t.undo, level, fixed }
        })
        .collect()
}

/// 权限表：关掉的插件那一组不列
pub fn table_in(c: &Connection) -> Vec<PermRow> {
    let off = crate::plugins::off_in(c);
    rows(&load_in(c)).into_iter().filter(|r| !off.contains(&r.plugin)).collect()
}

/// 改一档：不能撤的不能设成直接做；项目里的规矩不能改
/// 存的一律是新名（旧名读进来时已经换掉）
pub fn set_in(c: &Connection, tool: &str, level: Level) -> Result<Vec<PermRow>, String> {
    let t = perms::writer(tool).ok_or_else(|| format!("没有叫 {tool} 的写的工具。"))?;
    if perms::managed(t.name).is_none() {
        return Err("项目里的工具照项目的规矩，这里不能改。".into());
    }
    if !perms::allowed(t.undo, level) {
        return Err(format!("「{}」做了不能撤销，不能设成直接做。", perms::label(tool)));
    }
    let mut saved = load_in(c);
    saved.retain(|name, _| perms::managed(name).is_some());
    saved.insert(t.name.into(), level);
    crate::metadata::put_setting(c, KEY, Some(&serde_json::to_string(&saved).map_err(err)?))?;
    Ok(table_in(c))
}

#[tauri::command]
pub fn agent_permissions(state: State<AppState>) -> Result<Vec<PermRow>, String> {
    state.with_db(|c| Ok(table_in(c)))
}

#[tauri::command]
pub fn agent_permission_set(state: State<AppState>, tool: String, level: Level) -> Result<Vec<PermRow>, String> {
    state.with_db(|c| set_in(c, &tool, level))
}

/// 撤销回答里改库的那一行（Auto 做的、卡确认后做的）。这一回还在答时不撤（它可能接着改同一处）
#[tauri::command(async)]
pub fn chat_change_undo(state: State<AppState>, runs: State<Runs>, uid: String, change: String) -> Result<Conversation, String> {
    if runs.running(&uid) {
        return Err("这一回还在答，答完再撤。".into());
    }
    undo_change(&state, &uid, &change)?;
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
