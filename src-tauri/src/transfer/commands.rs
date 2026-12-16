//! 备份和整库导出的命令：列、建、恢复备份；导出、在访达里显示、看一眼、从导出恢复。

use tauri::State;
use tauri_plugin_opener::OpenerExt;

use crate::{AppState, backup, plugins, transfer};

#[tauri::command(async)]
pub fn backups_list(state: State<AppState>) -> Result<Vec<backup::BackupInfo>, String> {
    backup::list(&state.paths.backups)
}

#[tauri::command(async)]
pub fn backups_create(state: State<AppState>) -> Result<backup::BackupInfo, String> {
    let path = state.with_db(|c| backup::snapshot(c, &state.paths.backups, backup::MANUAL))?;
    backup::info_of(&path)
}

/// 恢复到某份备份（主库打不开时也行）。准备（复制、检查、升级）不占锁。
#[tauri::command(async)]
pub fn backups_restore(state: State<AppState>, file_name: String) -> Result<transfer::RestoreReport, String> {
    let prepared = transfer::prepare_backup(&state.paths.backups, &file_name)?;
    state.replace_library(prepared)
}

/// 整库导出到 `dir` 下的新文件夹：在锁里读出全部表，写文件与自检不占锁。
#[tauri::command(async)]
pub fn export_create(app: crate::AppHandle, state: State<AppState>, dir: String) -> Result<transfer::ExportReport, String> {
    let (snap, studio) = state.with_db(|c| Ok((transfer::snapshot(c)?, crate::studio::resolve(c, &state.paths.root))))?;
    let unchanged = || state.with_db(|c| Ok(crate::studio::resolve(c, &state.paths.root))).is_ok_and(|now| now == studio);
    transfer::export_while(&snap, &studio, std::path::Path::new(&dir), &app.package_info().version.to_string(), unchanged)
}

/// 在访达中显示一个整库导出（只认里面有 library.json 的文件夹）
#[tauri::command(async)]
pub fn export_reveal(app: crate::AppHandle, path: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if !p.join(transfer::JSON_NAME).is_file() {
        return Err("这不是整库导出的文件夹".into());
    }
    app.opener().reveal_item_in_dir(p).map_err(|e| format!("无法打开访达：{e}"))
}

#[tauri::command(async)]
pub fn export_inspect(state: State<AppState>, dir: String) -> Result<transfer::ExportPreview, String> {
    let studio = state.with_db(|c| Ok(crate::studio::resolve(c, &state.paths.root)))?;
    transfer::inspect(std::path::Path::new(&dir), &studio)
}

/// 从整库导出恢复（替换整个库）。读、核对、重建临时库不占锁。
#[tauri::command(async)]
pub fn export_restore(state: State<AppState>, dir: String) -> Result<transfer::RestoreReport, String> {
    let studio = state.with_db(|c| Ok(crate::studio::resolve(c, &state.paths.root)))?;
    let prepared = transfer::prepare_export(std::path::Path::new(&dir), Some(&studio), false)?;
    let report = state.replace_library(prepared)?;
    // 站主的技能放回 Studio 的 Skills/（恢复以后 Studio 照恢复来的设置取）
    let studio = state.studio();
    if let Err(e) = crate::notes::WriteGuard::take(&studio).and_then(|_guard| {
        plugins::restore_user_skills(std::path::Path::new(&dir), &studio.skills())
    }) {
        eprintln!("技能没放回去：{e}");
    }
    Ok(report)
}
