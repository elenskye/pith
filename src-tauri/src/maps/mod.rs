//! 思维导图（3.2.0 第 6 期，简报第八节）。
//!
//! - 一张导图一个文件夹 `Maps/<名>/`：正本 `content.json` 照 XMind 的 content.json（sheet 数组）存，
//!   前端交来的文字原样落盘（键的先后不动，认不得的字段原样带着）；图片在 `resources/`，主题里写 `xap:resources/<文件>`。
//! - 每次存经 `notes::commit_files`：拍快照、记一行 Studio 日志（`kind: map`），设置 › 数据 里能撤。
//!   前端只在停手几秒、离开这张图时存（一段编辑一行日志）。
//! - 存时带上次读到的 `stamp`；文件在别处改过（Agent、撤回）就退回，前端重新读。

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::Studio;
use crate::notes::{self, LogEntry, WriteGuard};

pub mod agent;
mod markdown;
mod ojson;
mod outline;
pub mod package;
mod patch;
pub mod sources;
mod tree;
mod xmind8;

pub use tree::is_ref;

pub const CONTENT: &str = "content.json";
const RESOURCES: &str = "resources";
const IMAGE_MAX: usize = 20 * 1024 * 1024;
pub const IMAGE_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

#[derive(Debug, Serialize, PartialEq)]
pub struct MapInfo {
    pub name: String,
    /// 第一张画布中心主题的字
    pub title: String,
    pub modified: String,
}

#[derive(Debug, Serialize)]
pub struct MapDoc {
    pub name: String,
    pub content: String,
    pub stamp: String,
}

fn dir(studio: &Studio) -> PathBuf {
    studio.root.join("Maps")
}

/// 导图名就是文件夹名：去掉首尾空白，不能空、不以点开头、不带路径符号，最长 80 个字
pub fn clean_name(raw: &str) -> Result<String, String> {
    let name: String = raw.trim().chars().filter(|c| !c.is_control()).collect();
    if name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', '\\', ':'])
        || name.chars().count() > 80
    {
        return Err("导图名不能用。".into());
    }
    Ok(name)
}

fn folder(studio: &Studio, name: &str) -> Result<PathBuf, String> {
    Ok(dir(studio).join(clean_name(name)?))
}

fn stamp(text: &str) -> String {
    format!("{:016x}", crate::kb::index::sig(text))
}

/// 正本像不像 XMind 的 content.json：非空数组，每张画布有 rootTopic
fn validate(content: &str) -> Result<serde_json::Value, String> {
    let v: serde_json::Value =
        serde_json::from_str(content).map_err(|_| "导图的内容不是 JSON。".to_string())?;
    let sheets = v
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or("导图的内容不对：没有画布。")?;
    if !sheets
        .iter()
        .all(|s| s.get("rootTopic").is_some_and(|t| t.is_object()))
    {
        return Err("导图的内容不对：画布缺中心主题。".into());
    }
    Ok(v)
}

fn root_title(v: &serde_json::Value) -> String {
    v.get(0)
        .and_then(|s| s.pointer("/rootTopic/title"))
        .and_then(|t| t.as_str())
        .unwrap_or_default()
        .trim()
        .to_string()
}

pub fn list(studio: &Studio) -> Result<Vec<MapInfo>, String> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir(studio)) else {
        return Ok(out);
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if clean_name(&name).ok().as_deref() != Some(name.as_str())
            || !e.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        let path = e.path().join(CONTENT);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let title = fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .map(|v| root_title(&v))
            .unwrap_or_default();
        let modified = meta.modified().map(crate::text::iso_of).unwrap_or_default();
        out.push(MapInfo {
            name,
            title,
            modified,
        });
    }
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.name.cmp(&b.name)));
    Ok(out)
}

pub fn read(studio: &Studio, name: &str) -> Result<MapDoc, String> {
    let path = folder(studio, name)?.join(CONTENT);
    let content = fs::read_to_string(&path).map_err(|_| "这张导图不在了。".to_string())?;
    Ok(MapDoc {
        name: name.to_string(),
        stamp: stamp(&content),
        content,
    })
}

fn entry(name: &str, action: &str) -> Result<LogEntry, String> {
    entry_by(name, action, "pith")
}

fn entry_by(name: &str, action: &str, client: &str) -> Result<LogEntry, String> {
    Ok(LogEntry {
        id: crate::common::new_uid()?,
        at: crate::text::now_iso(),
        action: action.into(),
        kind: "map".into(),
        path: format!("Maps/{name}/{CONTENT}"),
        note: None,
        title: name.into(),
        client: client.into(),
        model: String::new(),
        deleted: false,
        round: None,
        undoes: None,
        hashes: Default::default(),
    })
}

fn write(
    data: &Path,
    studio: &Studio,
    name: &str,
    content: &str,
    existing: bool,
    action: &str,
) -> Result<(), String> {
    write_by(data, studio, name, content, existing, entry(name, action)?)
}

fn write_by(
    data: &Path,
    studio: &Studio,
    name: &str,
    content: &str,
    existing: bool,
    log: LogEntry,
) -> Result<(), String> {
    let target = folder(studio, name)?.join(CONTENT);
    let writes = [notes::Write {
        old: existing.then(|| target.clone()),
        target,
        text: Some(content.to_string()),
    }];
    notes::commit_files(
        data,
        studio,
        &dir(studio),
        &writes,
        log,
        false,
    )
    .map(|_| ())
}

/// 新建一张：名字撞了就加「 2」「 3」
pub fn create(data: &Path, studio: &Studio, name: &str, content: &str) -> Result<MapDoc, String> {
    validate(content)?;
    let base = clean_name(name)?;
    let _guard = WriteGuard::take(studio)?;
    let mut name = base.clone();
    let mut n = 1;
    while fs::symlink_metadata(dir(studio).join(&name)).is_ok() {
        n += 1;
        name = clean_name(&format!("{base} {n}"))?;
    }
    write(data, studio, &name, content, false, "create")?;
    Ok(MapDoc {
        stamp: stamp(content),
        content: content.to_string(),
        name,
    })
}

/// 存：`base` 是上次读到或存下的 stamp，文件在别处改过就退回
pub fn save(
    data: &Path,
    studio: &Studio,
    name: &str,
    content: &str,
    base: &str,
) -> Result<String, String> {
    validate(content)?;
    let _guard = WriteGuard::take(studio)?;
    let now = read(studio, name)?;
    if now.stamp != base {
        return Err("导图在别处改过，已重新读。".into());
    }
    if now.content == content {
        return Ok(now.stamp);
    }
    write(data, studio, name, content, true, "edit")?;
    Ok(stamp(content))
}

fn reindex(data: &Path, studio: &Studio, paths: &[String]) {
    if let Err(e) = crate::studio_index::open(data)
        .and_then(|c| crate::studio_index::sync(&c, studio, paths, false, false))
    {
        eprintln!("导图没建好索引：{e}");
    }
}

/// 改名：整个文件夹挪过去（不拍快照，日志里记一行）
pub fn rename(data: &Path, studio: &Studio, name: &str, new: &str) -> Result<String, String> {
    let (from, new) = (folder(studio, name)?, clean_name(new)?);
    if new == name {
        return Ok(new);
    }
    let to = dir(studio).join(&new);
    let _guard = WriteGuard::take(studio)?;
    if fs::symlink_metadata(&to).is_ok() {
        return Err("已经有这个名字的导图。".into());
    }
    fs::rename(&from, &to).map_err(|e| format!("改不了名：{e}"))?;
    let (old_rel, new_rel) = (
        format!("Maps/{name}/{CONTENT}"),
        format!("Maps/{new}/{CONTENT}"),
    );
    let hash = fs::read_to_string(to.join(CONTENT))
        .ok()
        .map(|t| crate::kb::index::sig(&t));
    crate::studio_watch::wrote(studio, &old_rel, None);
    crate::studio_watch::wrote(studio, &new_rel, hash);
    let mut e = entry(&new, "rename")?;
    e.hashes = [(old_rel.clone(), None), (new_rel.clone(), hash)]
        .into_iter()
        .collect();
    let mut journal = notes::log::open(studio)?;
    notes::log::append(&mut journal, &e)?;
    reindex(data, studio, &[old_rel, new_rel]);
    Ok(new)
}

/// 删：整个文件夹放进废纸篓
pub fn remove(data: &Path, studio: &Studio, name: &str) -> Result<(), String> {
    let path = folder(studio, name)?;
    let _guard = WriteGuard::take(studio)?;
    if !path.is_dir() {
        return Ok(());
    }
    crate::originals::Trash::for_data(data).put(&path)?;
    let rel = format!("Maps/{name}/{CONTENT}");
    crate::studio_watch::wrote(studio, &rel, None);
    let mut e = entry(name, "delete")?;
    e.deleted = true;
    e.hashes = [(rel.clone(), None)].into_iter().collect();
    let mut journal = notes::log::open(studio)?;
    notes::log::append(&mut journal, &e)?;
    reindex(data, studio, &[rel]);
    Ok(())
}

/// 放一张图进 `resources/`（按内容取名，同一张只存一份），交回主题里写的 `xap:resources/<文件>`
pub fn put_image(studio: &Studio, name: &str, bytes: &[u8], ext: &str) -> Result<String, String> {
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    if !IMAGE_EXTS.contains(&ext.as_str()) {
        return Err("只收 PNG、JPEG、GIF、WebP 的图。".into());
    }
    if bytes.is_empty() || bytes.len() > IMAGE_MAX {
        return Err("图太大了（最多 20 MB）。".into());
    }
    let map = folder(studio, name)?;
    if !map.join(CONTENT).is_file() {
        return Err("这张导图不在了。".into());
    }
    let hex: String = Sha256::digest(bytes)
        .iter()
        .take(10)
        .map(|b| format!("{b:02x}"))
        .collect();
    let file = format!("{hex}.{ext}");
    let res = map.join(RESOURCES);
    fs::create_dir_all(&res).map_err(|e| format!("建不了图片文件夹：{e}"))?;
    let path = res.join(&file);
    if !path.is_file() {
        let tmp = res.join(format!(".{file}.tmp"));
        fs::write(&tmp, bytes)
            .and_then(|()| fs::rename(&tmp, &path))
            .map_err(|e| format!("存不了图：{e}"))?;
    }
    Ok(format!("xap:{RESOURCES}/{file}"))
}

/// `rl-file://localhost/map-image/<导图名>/<文件>` → `Maps/<导图名>/resources/<文件>`
pub fn image_path(studio: &Studio, name: &str, file: &str) -> Option<(PathBuf, String)> {
    let map = folder(studio, name).ok()?;
    if file.is_empty() || file.starts_with('.') || file.contains(['/', '\\']) {
        return None;
    }
    let ext = Path::new(file).extension()?.to_str()?.to_ascii_lowercase();
    (IMAGE_EXTS.contains(&ext.as_str()) || ext == "svg")
        .then(|| (map.join(RESOURCES).join(file), ext))
}

// ---- 命令 ----

#[tauri::command(async)]
pub fn maps_list(state: tauri::State<crate::AppState>) -> Result<Vec<MapInfo>, String> {
    list(&state.studio())
}

#[tauri::command(async)]
pub fn map_read(state: tauri::State<crate::AppState>, name: String) -> Result<MapDoc, String> {
    read(&state.studio(), &name)
}

#[tauri::command(async)]
pub fn map_create(
    state: tauri::State<crate::AppState>,
    name: String,
    content: String,
) -> Result<MapDoc, String> {
    create(&state.paths.root, &state.studio(), &name, &content)
}

#[tauri::command(async)]
pub fn map_save(
    state: tauri::State<crate::AppState>,
    name: String,
    content: String,
    base: String,
) -> Result<String, String> {
    save(&state.paths.root, &state.studio(), &name, &content, &base)
}

#[tauri::command(async)]
pub fn map_rename(
    state: tauri::State<crate::AppState>,
    name: String,
    to: String,
) -> Result<String, String> {
    rename(&state.paths.root, &state.studio(), &name, &to)
}

#[tauri::command(async)]
pub fn map_delete(state: tauri::State<crate::AppState>, name: String) -> Result<(), String> {
    remove(&state.paths.root, &state.studio(), &name)
}

/// 图：本机文件（`path`）或粘贴来的（`data` 是 base64，带 `ext`）
#[tauri::command(async)]
pub fn map_image_put(
    state: tauri::State<crate::AppState>,
    name: String,
    path: Option<String>,
    data: Option<String>,
    ext: Option<String>,
) -> Result<String, String> {
    let (bytes, ext) = match (path, data) {
        (Some(p), _) => {
            let p = PathBuf::from(p);
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_string();
            (fs::read(&p).map_err(|e| format!("读不了图：{e}"))?, ext)
        }
        (None, Some(d)) => (
            crate::common::base64_decode(&d).ok_or("图的数据不对。")?,
            ext.unwrap_or_default(),
        ),
        _ => return Err("没有图。".into()),
    };
    put_image(&state.studio(), &name, &bytes, &ext)
}

/// 导入几张 `.xmind`（原文件只读），交回清单
#[tauri::command(async)]
pub fn map_import(
    state: tauri::State<crate::AppState>,
    paths: Vec<String>,
) -> Result<Vec<package::ImportRow>, String> {
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    Ok(package::import(&state.paths.root, &state.studio(), &paths))
}

/// 导出：`format` 是 xmind、mm、opml、md；`sheet` 是第几张画布（`.xmind` 导整包）
#[tauri::command(async)]
pub fn map_export(
    state: tauri::State<crate::AppState>,
    name: String,
    format: String,
    path: String,
    sheet: Option<usize>,
) -> Result<(), String> {
    package::export(
        &state.studio(),
        &name,
        &format,
        Path::new(&path),
        sheet.unwrap_or(0),
    )
}

#[cfg(test)]
mod tests;
