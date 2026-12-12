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
    transfer::export(&snap, &studio, &state.paths.root, std::path::Path::new(&dir), &app.package_info().version.to_string())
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
    let mut report = state.replace_library(prepared)?;
    if let Err(e) = plugins::restore_user_skills(std::path::Path::new(&dir), &state.paths.root) {
        eprintln!("技能没放回去：{e}");
    }
    // 2.0.0 第 9 期：数据目录里的知识库文件、网页快照（`transfer::stores`）
    match transfer::stores::restore(std::path::Path::new(&dir), &state.paths.root) {
        Ok(r) => {
            report.data_files = r.copied;
            report.data_files_bad = r.bad;
        }
        Err(e) => eprintln!("本机文件没放回去：{e}"),
    }
    Ok(report)
}
