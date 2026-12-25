//! 联网补全的命令：设置、排队查、看结果、逐项收下或撤回。

use serde::Serialize;
use tauri::State;

use crate::{AppState, enqueue_lookups, metadata, mutate};

#[tauri::command(async)]
pub fn metadata_settings_get(state: State<AppState>) -> Result<metadata::Settings, String> {
    state.with_db(|c| metadata::settings_get(c))
}

#[tauri::command(async)]
pub fn metadata_settings_set(app: crate::AppHandle, state: State<AppState>, patch: metadata::SettingsPatch) -> Result<metadata::Settings, String> {
    let settings = state.with_db(|c| metadata::settings_set(c, &patch))?;
    if settings.enabled == Some(true) {
        crate::enqueue_openalex_backfill(&app);
    }
    Ok(settings)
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
