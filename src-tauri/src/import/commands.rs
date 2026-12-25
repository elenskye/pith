//! 文献入库的命令：加进队列、看队列、答「要你看」、盯文件夹。
//! 写完马上叫醒后台线程，告诉界面 `intake-changed`。

use std::path::PathBuf;

use crate::AppHandle;
use tauri::{Emitter, Manager, State};

use super::intake::{self, IntakeRow};
use super::watch::{self, Watch};
use crate::{AppState, import, lookups_after_import, search};
use crate::harness::ask::{Answer, AskCard};
use crate::text::now_iso;

fn home(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().home_dir().map_err(|e| format!("找不到用户目录：{e}"))
}

/// 加了、改了队列：叫醒后台，告诉界面
fn changed(app: &AppHandle, state: &AppState) {
    state.intake.nudge();
    let _ = app.emit("intake-changed", ());
}

fn rows(state: &AppState, uids: &[String]) -> Result<Vec<IntakeRow>, String> {
    state.with_db(|c| uids.iter().map(|u| intake::row(c, u)).collect())
}

/// 拖进来的文件 / 文件夹（`paths`）、贴的 BibTeX / RIS / 标识（`text`）。贴的字不像能入库的：一行都不进，交回空的
#[tauri::command(async)]
pub fn intake_add(app: AppHandle, state: State<AppState>, paths: Option<Vec<String>>, text: Option<String>) -> Result<Vec<IntakeRow>, String> {
    let home = home(&app)?;
    let now = now_iso();
    let mut uids = Vec::new();
    if let Some(p) = paths.filter(|p| !p.is_empty()) {
        // 往下走、读 BibTeX / RIS 在库锁外面
        let studio = state.with_db(|c| Ok(crate::studio::resolve(c, &state.paths.root)))?;
        let jobs = intake::jobs_of_paths(&p, &home, &state.paths.root, &studio)?;
        uids.extend(state.with_db(|c| intake::enqueue_all(c, jobs, &now))?);
    }
    let pasted = text.is_some();
    if let Some(t) = text.filter(|t| !t.trim().is_empty()) {
        uids.extend(state.with_db(|c| intake::add_text(c, &t, &now))?);
    }
    if uids.is_empty() {
        return if pasted { Ok(Vec::new()) } else { Err("没有能收的东西。".into()) };
    }
    changed(&app, &state);
    rows(&state, &uids)
}

/// 文献库「按编号添加」：当场查、当场建，不进队列（断网、查不到的不留空条目）
#[tauri::command(async)]
pub fn intake_by_ids(state: State<AppState>, text: String, collection_id: Option<i64>) -> Result<intake::add::Report, String> {
    let settings = state.with_db(|c| crate::metadata::require_enabled(c))?;
    let http = intake::http_for(&state, &mut None);
    let openalex = crate::AppOpenAlex::of(&state);
    let web = crate::web::outside(&state);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let page = |url: &str| crate::web::page_meta(&web, &*state, url, None, &cancel);
    let net = intake::add::Net { http: http.as_ref(), openalex: Some(&openalex), email: settings.email.as_deref(), page: &page, cancel: &cancel };
    intake::add::by_hand(&state, &text, collection_id, &net, &mut crate::metadata::net::Pacer::default())
}

/// 拖进来、但拿不到路径的文件：请求体是文件的字节，头 `x-name` 是 encodeURIComponent 过的文件名。
/// BibTeX / RIS 里有几条就进几行，交回第一行
#[tauri::command(async)]
pub fn intake_upload(app: AppHandle, state: State<AppState>, request: tauri::ipc::Request) -> Result<IntakeRow, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("没收到文件。".into());
    };
    let name = request.headers().get("x-name").and_then(|v| v.to_str().ok()).map(percent_decode).unwrap_or_default();
    let name = name.trim();
    if name.is_empty() {
        return Err("没收到文件名。".into());
    }
    let dir = state.paths.root.join("intake");
    // 暂存、读在库锁外面，只进队列时拿锁
    let jobs = intake::upload_jobs(&dir, name, bytes)?;
    let uids = state.with_db(|c| intake::enqueue_all(c, jobs, &now_iso()))?;
    changed(&app, &state);
    let first = uids.first().ok_or_else(|| "没有能收的东西。".to_string())?;
    state.with_db(|c| intake::row(c, first))
}

#[tauri::command(async)]
pub fn intake_list(state: State<AppState>) -> Result<Vec<IntakeRow>, String> {
    state.with_db(|c| intake::list(c, intake::now_secs()))
}

#[tauri::command(async)]
pub fn intake_retry(app: AppHandle, state: State<AppState>, uid: String) -> Result<IntakeRow, String> {
    let r = state.with_db(|c| intake::retry(c, &uid, &now_iso()))?;
    changed(&app, &state);
    Ok(r)
}

#[tauri::command(async)]
pub fn intake_dismiss(app: AppHandle, state: State<AppState>, uid: String) -> Result<(), String> {
    state.with_db(|c| intake::dismiss(c, &uid, &now_iso()))?;
    let _ = app.emit("intake-changed", ());
    Ok(())
}

#[tauri::command(async)]
pub fn intake_card(state: State<AppState>, uid: String) -> Result<AskCard, String> {
    state.with_db(|c| intake::card(c, &uid))
}

#[tauri::command(async)]
pub fn intake_answer(app: AppHandle, state: State<AppState>, uid: String, answer: Answer) -> Result<IntakeRow, String> {
    let r = state.with_db(|c| intake::answer(c, &uid, &answer, &now_iso()))?;
    changed(&app, &state);
    Ok(r)
}

#[tauri::command(async)]
pub fn watch_list(state: State<AppState>) -> Result<Vec<Watch>, String> {
    state.with_db(|c| watch::list(c))
}

#[tauri::command(async)]
pub fn watch_add(app: AppHandle, state: State<AppState>, path: String) -> Result<Watch, String> {
    let home = home(&app)?;
    let w = state.with_db(|c| watch::add(c, &path, &home, &state.paths.root, &now_iso()))?;
    state.studio_watch.refresh();
    changed(&app, &state);
    Ok(w)
}

#[tauri::command(async)]
pub fn watch_remove(state: State<AppState>, id: i64) -> Result<(), String> {
    state.with_db(|c| watch::remove(c, id))?;
    state.studio_watch.refresh();
    Ok(())
}

#[tauri::command(async)]
pub fn watch_set(app: AppHandle, state: State<AppState>, id: i64, enabled: bool) -> Result<(), String> {
    state.with_db(|c| watch::set(c, id, enabled))?;
    state.studio_watch.refresh();
    if enabled {
        changed(&app, &state);
    }
    Ok(())
}

/// encodeURIComponent 的反过来（`%XX` → 字节，按 UTF-8 读）
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::percent_decode;

    #[test]
    fn decodes_encode_uri_component() {
        assert_eq!(percent_decode("%E8%AE%BA%E6%96%87%20(1).pdf"), "论文 (1).pdf");
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("plain.bib"), "plain.bib");
    }
}

// ---------- 从 Zotero、文件导入（一次一批，导入记录） ----------

fn zotero_options(base_dir: Option<String>) -> import::zotero::Options {
    import::zotero::Options { base_dir: base_dir.filter(|b| !b.is_empty()).map(Into::into) }
}

#[tauri::command(async)]
pub fn import_zotero_preview(state: State<AppState>, dir: String, base_dir: Option<String>) -> Result<import::zotero::Preview, String> {
    state.with_db(|c| import::zotero::preview(c, std::path::Path::new(&dir), &zotero_options(base_dir)))
}

#[tauri::command(async)]
pub fn import_zotero_run(app: crate::AppHandle, state: State<AppState>, dir: String, base_dir: Option<String>) -> Result<import::RunDetail, String> {
    let run = state.with_db(|c| {
        let run = import::zotero::run(c, &state.paths, std::path::Path::new(&dir), &zotero_options(base_dir))?;
        if let Err(e) = search::update_run(c, run.summary.id) {
            eprintln!("更新搜索索引失败：{e}");
        }
        Ok(run)
    })?;
    lookups_after_import(&app, &state, run.summary.id);
    Ok(run)
}

#[tauri::command(async)]
pub fn import_file_preview(app: crate::AppHandle, state: State<AppState>, path: String) -> Result<import::file::Preview, String> {
    let home = home(&app)?;
    state.with_db(|c| {
        import::file::allowed(c, &state.paths, &home, std::path::Path::new(&path))?;
        import::file::preview(c, std::path::Path::new(&path))
    })
}

#[tauri::command(async)]
pub fn import_file_run(app: crate::AppHandle, state: State<AppState>, path: String, skip_duplicates: bool, into_collection: bool) -> Result<import::RunDetail, String> {
    let opts = import::file::Options { skip_duplicates, into_collection };
    let home = home(&app)?;
    let run = state.with_db(|c| {
        let run = import::file::run(c, &state.paths, &home, std::path::Path::new(&path), &opts)?;
        if let Err(e) = search::update_run(c, run.summary.id) {
            eprintln!("更新搜索索引失败：{e}");
        }
        Ok(run)
    })?;
    lookups_after_import(&app, &state, run.summary.id);
    Ok(run)
}

#[tauri::command(async)]
pub fn import_runs_list(state: State<AppState>) -> Result<Vec<import::RunSummary>, String> {
    state.with_db(|c| import::runs_list(c))
}

#[tauri::command(async)]
pub fn import_runs_get(state: State<AppState>, id: i64) -> Result<import::RunDetail, String> {
    state.with_db(|c| import::runs_get(c, id))
}
