//! 联网补全的命令：设置、排队查、看结果、逐项收下或撤回、按 DOI / ISBN 新建。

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

/// 按 DOI / ISBN 新建文献：读库挑出已有的 → 联网逐个查（不占数据库锁）→ 逐个建。
/// doi.org 查到的先建条目直接返回，OpenAlex 补全放进后台队列；仅 doi.org 查不到且开了联网补全时才同步用 OpenAlex 兜底。
#[tauri::command(async)]
pub fn metadata_add(app: crate::AppHandle, state: State<AppState>, text: String, collection_id: Option<i64>) -> Result<metadata::AddReport, String> {
    let (todo, mut report) = state.with_db(|c| metadata::add_prepare(c, &text))?;
    let settings = state.with_db(|c| metadata::settings_get(c))?;
    let email = settings.email;
    let http = metadata::net::Ureq::new(email.as_deref());
    // 站主关了联网补全时一次都不调 OpenAlex；开了也只读缓存/文件里的密钥（不弹钥匙串框）
    let oa_key = if settings.enabled == Some(true) {
        crate::gateway::keys::load_cached(&app, crate::agent::secret::ApiKey::Openalex)
    } else {
        None
    };
    let oa_ledger = crate::net::ledger(&state.paths.root);
    let cancel = engine_web::engine_core::Cancel::new();
    let mut pacer = metadata::net::Pacer::default();
    let mut oa_queue: Vec<i64> = Vec::new();
    for (i, id) in todo.iter().enumerate() {
        match metadata::fetch(&http, &mut pacer, std::slice::from_ref(id)) {
            Ok(metadata::Fetched::Found { found, .. }) => {
                let item = mutate(&state, |c| metadata::add_create_with_openalex(c, collection_id, id, &found, None))?;
                if matches!(id, metadata::Identifier::Doi(_)) && oa_key.is_some() {
                    oa_queue.push(item);
                }
                report.created.push(item);
            }
            Ok(metadata::Fetched::NotFound { message, .. }) => {
                if let (metadata::Identifier::Doi(doi), Some(key)) = (id, oa_key.as_deref())
                    && let Ok(metadata::openalex::OpenAlexOutcome::Found { record, found }) =
                        metadata::openalex::fetch_work(key, email.as_deref(), &engine_web::Ureq, &oa_ledger, &mut pacer, doi, &cancel)
                {
                    let item = mutate(&state, |c| metadata::add_create_with_openalex(c, collection_id, id, &found, Some(&record)))?;
                    report.created.push(item);
                    continue;
                }
                report.not_found.push(metadata::Missed { identifier: id.label(), message });
            }
            Err(e) => {
                let rest = todo.len() - i - 1;
                report.failed = Some(if rest > 0 { format!("{}：{}（后面 {rest} 个没有再查）", id.label(), e.message()) } else { format!("{}：{}", id.label(), e.message()) });
                break;
            }
        }
    }
    if !oa_queue.is_empty() {
        enqueue_lookups(&app, &oa_queue, "openalex");
    }
    Ok(report)
}
