//! 联网补全的命令：设置、排队查、看结果、逐项收下或撤回、按 DOI / ISBN 新建。

use serde::Serialize;
use tauri::State;

use crate::{AppState, enqueue_lookups, metadata, mutate};

#[tauri::command(async)]
pub fn metadata_settings_get(state: State<AppState>) -> Result<metadata::Settings, String> {
    state.with_db(|c| metadata::settings_get(c))
}

#[tauri::command(async)]
pub fn metadata_settings_set(state: State<AppState>, patch: metadata::SettingsPatch) -> Result<metadata::Settings, String> {
    state.with_db(|c| metadata::settings_set(c, &patch))
}

#[tauri::command(async)]
pub fn metadata_status(state: State<AppState>) -> metadata::Progress {
    state.lookups.status()
}

#[tauri::command(async)]
pub fn metadata_cancel(state: State<AppState>) {
    state.lookups.cancel();
}

/// 手动联网补全（单条或批量）：放进队列，返回排了几条
#[tauri::command(async)]
pub fn metadata_lookup(app: crate::AppHandle, state: State<AppState>, ids: Vec<i64>) -> Result<usize, String> {
    state.with_db(|c| metadata::require_enabled(c).map(|_| ()))?;
    enqueue_lookups(&app, &ids, "manual");
    Ok(ids.len())
}

/// 某次导入的文献（第一次同意联网后补查用）
#[tauri::command(async)]
pub fn metadata_lookup_run(app: crate::AppHandle, state: State<AppState>, run_id: i64) -> Result<usize, String> {
    let items = state.with_db(|c| {
        metadata::require_enabled(c)?;
        metadata::run_items(c, run_id)
    })?;
    enqueue_lookups(&app, &items, "import");
    Ok(items.len())
}

/// 全部有 DOI / ISBN 的文献（已经查过的跳过），返回排了几条
#[tauri::command(async)]
pub fn metadata_lookup_all(app: crate::AppHandle, state: State<AppState>) -> Result<usize, String> {
    let items = state.with_db(|c| {
        metadata::require_enabled(c)?;
        metadata::all_items(c)
    })?;
    enqueue_lookups(&app, &items, "import");
    Ok(items.len())
}

#[tauri::command(async)]
pub fn metadata_latest(state: State<AppState>, item_id: i64) -> Result<Option<metadata::LookupView>, String> {
    state.with_db(|c| metadata::latest(c, item_id))
}

#[tauri::command(async)]
pub fn metadata_resolve(state: State<AppState>, lookup_id: i64, field: String, accept: bool) -> Result<metadata::LookupView, String> {
    mutate(&state, |c| metadata::resolve(c, lookup_id, &field, accept))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UndoResult {
    lookup: metadata::LookupView,
    reverted: usize,
}

#[tauri::command(async)]
pub fn metadata_undo(state: State<AppState>, lookup_id: i64) -> Result<UndoResult, String> {
    mutate(&state, |c| metadata::undo(c, lookup_id).map(|(lookup, reverted, refs)| (UndoResult { lookup, reverted }, refs)))
}

/// 按 DOI / ISBN 新建文献：读库挑出已有的 → 联网逐个查（不占数据库锁）→ 逐个建。
#[tauri::command(async)]
pub fn metadata_add(state: State<AppState>, text: String, collection_id: Option<i64>) -> Result<metadata::AddReport, String> {
    let (todo, mut report) = state.with_db(|c| metadata::add_prepare(c, &text))?;
    let email = state.with_db(|c| metadata::settings_get(c))?.email;
    let http = metadata::net::Ureq::new(email.as_deref());
    let mut pacer = metadata::net::Pacer::default();
    for (i, id) in todo.iter().enumerate() {
        match metadata::fetch(&http, &mut pacer, std::slice::from_ref(id)) {
            Ok(metadata::Fetched::Found { found, .. }) => {
                let item = mutate(&state, |c| metadata::add_create(c, collection_id, id, &found))?;
                report.created.push(item);
            }
            Ok(metadata::Fetched::NotFound { message, .. }) => report.not_found.push(metadata::Missed { identifier: id.label(), message }),
            Err(e) => {
                let rest = todo.len() - i - 1;
                report.failed = Some(if rest > 0 { format!("{}：{}（后面 {rest} 个没有再查）", id.label(), e.message()) } else { format!("{}：{}", id.label(), e.message()) });
                break;
            }
        }
    }
    Ok(report)
}
