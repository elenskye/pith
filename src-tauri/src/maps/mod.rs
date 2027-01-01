//! 思维导图（3.2.0 第 6 期，`docs/decisions/map.md`）。
//!
//! - 一张导图一个文件夹 `Maps/<名>/`：正本 `content.json` 照 XMind 的 content.json（sheet 数组）存，
//!   前端交来的文字原样落盘（键的先后不动，认不得的字段原样带着）；图片在 `resources/`，主题里写 `xap:resources/<文件>`。
//! - 每次存经 `notes::commit_files`：拍快照、记一行 Studio 日志（`kind: map`），设置 › 数据 里能撤。
//!   前端只在停手几秒、离开这张图时存（一段编辑一行日志）。
//! - 存时带上次读到的 `stamp`；文件在别处改过（Agent、撤回）就退回，前端重新读。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::Studio;
use crate::notes::{self, LogEntry, WriteGuard};

pub mod agent;
pub mod ai;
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
const MAX_DEPTH: usize = 200;
const IMAGE_MAX: usize = 20 * 1024 * 1024;
pub const IMAGE_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

/// 索引里的导图路径：文件夹名或顶层 JSON 的文件名（去掉扩展名）。
pub(crate) fn name_from_path(path: &str) -> &str {
    let rel = path.strip_prefix("Maps/").unwrap_or(path);
    match rel.split_once('/') {
        Some((name, _)) => name,
        None => Path::new(rel).file_stem().and_then(|n| n.to_str()).unwrap_or(rel),
    }
}

#[derive(Debug, Serialize, PartialEq)]
pub struct MapInfo {
    pub name: String,
    /// 第一张画布中心主题的字
    pub title: String,
    pub modified: String,
}

/// 导图库用的列表项，Agent 的 MapInfo 及其序列化照旧。
#[derive(Debug, Serialize)]
pub struct MapLibraryInfo {
    #[serde(flatten)]
    info: MapInfo,
    sheets: Vec<String>,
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
    let filtered: String = raw.chars().filter(|c| !c.is_control()).collect();
    let name = filtered.trim();
    if name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', '\\', ':'])
        || name.chars().count() > 80
    {
        return Err("导图名不能用。".into());
    }
    Ok(name.to_string())
}

fn folder(studio: &Studio, name: &str) -> Result<PathBuf, String> {
    let name = clean_name(name)?;
    maps_root(studio)?;
    checked(studio, &format!("Maps/{name}"), true).map_err(|e| e.to_string())?;
    Ok(dir(studio).join(name))
}

fn stamp(text: &str) -> String {
    format!("{:016x}", crate::kb::index::sig(text))
}

/// 冲突稿的标记（`map_duplicate` 只给冲突稿用）：建的时候在冲突稿的文件夹里放这个隐藏文件，记着原图的名字。
/// 激活不给冲突稿（脉页上照旧）；存冲突稿时缺的图从原图补；改了名就不算冲突稿。导出 `.xmind` 不带隐藏文件
pub(crate) const CONFLICT_MARK: &str = ".pith-conflict.json";

/// 这张图是冲突稿：交回原图的名字
pub(crate) fn conflict_of(studio: &Studio, name: &str) -> Option<String> {
    clean_name(name).ok().filter(|n| n == name)?;
    let (path, meta) = checked(studio, &format!("Maps/{name}/{CONFLICT_MARK}"), false).ok()??;
    let mut text = String::new();
    open_checked(&path, &meta).ok()?.take(64 * 1024).read_to_string(&mut text).ok()?;
    serde_json::from_str::<serde_json::Value>(&text).ok()?["from"].as_str().map(str::to_string)
}

/// 冲突稿里写了、自己的 `resources/` 里没有的图（冲突稿建好以后才往原图插的），从原图补过来。调用方持有写锁；尽力而为
fn fill_images(studio: &Studio, name: &str, from: &str, content: &str) {
    static REF: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"xap:resources/([^"\\/]+)""#).unwrap());
    let Ok(from) = clean_name(from) else { return };
    for file in REF.captures_iter(content).map(|c| c[1].to_string()).collect::<std::collections::BTreeSet<_>>() {
        let ext = crate::paths::extension_lowercase(Path::new(&file));
        if file.starts_with('.') || file.chars().any(char::is_control) || file.contains(':') || !IMAGE_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let own = format!("Maps/{name}/{RESOURCES}");
        if !matches!(checked(studio, &format!("{own}/{file}"), false), Ok(None)) {
            continue;
        }
        let Ok(Some((src, meta))) = checked(studio, &format!("Maps/{from}/{RESOURCES}/{file}"), false) else { continue };
        if meta.len() > IMAGE_MAX as u64 {
            continue;
        }
        let copied = (|| {
            let res = match checked(studio, &own, true)? {
                Some((res, _)) => res,
                None => {
                    let res = dir(studio).join(name).join(RESOURCES);
                    fs::create_dir(&res)?;
                    res
                }
            };
            let tmp = res.join(format!(".image-{}", crate::common::new_uid().map_err(io::Error::other)?));
            let done = File::create_new(&tmp).and_then(|mut out| io::copy(&mut open_checked(&src, &meta)?, &mut out))
                .and_then(|_| fs::rename(&tmp, res.join(&file)));
            if done.is_err() {
                let _ = fs::remove_file(&tmp);
            }
            done
        })();
        if let Err(e) = copied {
            eprintln!("冲突稿没从原图补上图 {file}：{e}");
        }
    }
}

fn checked(
    studio: &Studio,
    rel: &str,
    directory: bool,
) -> io::Result<Option<(PathBuf, fs::Metadata)>> {
    if let Some((path, meta)) = crate::studio_index::current(studio, rel)?
        && if directory {
            meta.is_dir()
        } else {
            meta.is_file()
        }
    {
        return Ok(Some((path, meta)));
    }
    match fs::symlink_metadata(studio.root.join(rel)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(_) => Err(io::Error::other("导图路径必须使用实际文件或文件夹。")),
    }
}

fn maps_root(studio: &Studio) -> Result<(), String> {
    checked(studio, "Maps", true)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 写锁内给新图选名字，按字符给后缀留位置。
fn unique_name(studio: &Studio, raw: &str) -> Result<String, String> {
    let base = clean_name(raw)?;
    maps_root(studio)?;
    let mut name = base.clone();
    for n in 2.. {
        match fs::symlink_metadata(dir(studio).join(&name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(name),
            Err(e) => return Err(format!("查不了导图名：{e}")),
            Ok(_) => {}
        }
        let suffix = format!(" {n}");
        name = base.chars().take(80 - suffix.len()).collect::<String>();
        name.push_str(&suffix);
    }
    unreachable!()
}

fn open_checked(path: &Path, expected: &fs::Metadata) -> io::Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let actual = f.metadata()?;
    if !actual.is_file() || actual.dev() != expected.dev() || actual.ino() != expected.ino() {
        return Err(io::Error::other("导图文件已经变了。"));
    }
    Ok(f)
}

fn validate(content: &str) -> Result<ojson::Json, String> {
    let sheets = ojson::Json::parse(content)?;
    validate_sheets(&sheets)?;
    Ok(sheets)
}

fn validate_sheets(sheets: &ojson::Json) -> Result<(), String> {
    for sheet in sheets
        .as_arr()
        .filter(|a| !a.is_empty())
        .ok_or("导图没有画布。")?
    {
        tree::validate(sheet)?;
    }
    Ok(())
}

fn root_title(v: &ojson::Json) -> String {
    v.as_arr()
        .and_then(|sheets| sheets.first())
        .and_then(|s| s.get("rootTopic"))
        .map(|t| tree::title(t).trim().to_string())
        .unwrap_or_default()
}

pub fn list(studio: &Studio) -> Result<Vec<MapInfo>, String> {
    Ok(list_entries(studio)?.into_iter().map(|item| item.info).collect())
}

fn list_entries(studio: &Studio) -> Result<Vec<MapLibraryInfo>, String> {
    let mut out = Vec::new();
    maps_root(studio)?;
    let entries = match fs::read_dir(dir(studio)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(format!("读不了导图列表：{e}")),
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
        let content = read(studio, &name)
            .ok()
            .and_then(|doc| ojson::Json::parse(&doc.content).ok());
        let title = content.as_ref().map(root_title).unwrap_or_default();
        let sheets = content
            .as_ref()
            .and_then(ojson::Json::as_arr)
            .map(|sheets| sheets.iter().map(|sheet| {
                sheet.get("title").and_then(ojson::Json::as_str).unwrap_or_default().to_string()
            }).collect())
            .unwrap_or_default();
        let modified = meta.modified().map(crate::text::iso_of).unwrap_or_default();
        out.push(MapLibraryInfo {
            info: MapInfo { name, title, modified },
            sheets,
        });
    }
    out.sort_by(|a, b| b.info.modified.cmp(&a.info.modified).then(a.info.name.cmp(&b.info.name)));
    Ok(out)
}

const ORDER_KEY: &str = "maps.order";

fn stored_order(c: &Connection) -> Result<Vec<String>, String> {
    Ok(crate::metadata::setting(c, ORDER_KEY)?
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default())
}

fn write_order(c: &Connection, names: &[String]) -> Result<(), String> {
    let json = serde_json::to_string(names).map_err(|e| e.to_string())?;
    crate::metadata::put_setting(c, ORDER_KEY, Some(&json))
}

fn library_list(c: &Connection, studio: &Studio) -> Result<Vec<MapLibraryInfo>, String> {
    let order = stored_order(c)?;
    let mut maps = list_entries(studio)?;
    // 稳定排序：不在手动顺序里的排最前，沿用改动时间倒序。
    maps.sort_by_key(|item| order.iter().position(|name| name == &item.info.name));
    Ok(maps)
}

fn set_order(c: &Connection, studio: &Studio, mut names: Vec<String>) -> Result<(), String> {
    let maps = list(studio)?;
    let mut seen = std::collections::HashSet::new();
    names.retain(|name| maps.iter().any(|item| &item.name == name) && seen.insert(name.clone()));
    write_order(c, &names)
}

fn rename_order(c: &Connection, name: &str, next: &str) -> Result<(), String> {
    let mut order = stored_order(c)?;
    if let Some(at) = order.iter().position(|item| item == name) {
        order[at] = next.to_string();
        write_order(c, &order)?;
    }
    Ok(())
}

#[derive(Debug)]
pub enum ReadError {
    Missing,
    Invalid(String),
    Failed(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("这张导图不在了。"),
            Self::Invalid(e) | Self::Failed(e) => f.write_str(e),
        }
    }
}

pub fn read(studio: &Studio, name: &str) -> Result<MapDoc, ReadError> {
    let name = clean_name(name).map_err(ReadError::Invalid)?;
    folder(studio, &name).map_err(ReadError::Failed)?;
    let failed = |e| ReadError::Failed(format!("读不了导图：{e}"));
    let (path, meta) = checked(studio, &format!("Maps/{name}/{CONTENT}"), false)
        .map_err(failed)?
        .ok_or(ReadError::Missing)?;
    let mut content = String::new();
    open_checked(&path, &meta)
        .and_then(|mut f| f.read_to_string(&mut content))
        .map_err(failed)?;
    Ok(MapDoc {
        name,
        stamp: stamp(&content),
        content,
    })
}

/// 大小写和 Unicode 的别名归到卷上的实际目录项。
fn actual_name(studio: &Studio, name: &str) -> Result<String, ReadError> {
    let failed = |e| ReadError::Failed(format!("读不了导图目录：{e}"));
    let (_, map) = checked(studio, &format!("Maps/{name}"), true)
        .map_err(failed)?
        .ok_or(ReadError::Missing)?;
    for entry in fs::read_dir(dir(studio)).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let spelling = entry.file_name();
        if (spelling == name
            || entry.metadata().is_ok_and(|m| m.dev() == map.dev() && m.ino() == map.ino()))
            && let Ok(actual) = spelling.into_string()
        {
            return Ok(actual);
        }
    }
    Err(ReadError::Missing)
}

fn entry(name: &str, action: &str) -> Result<LogEntry, String> {
    entry_by(name, action, ("pith", ""))
}

fn entry_by(name: &str, action: &str, (client, model): (&str, &str)) -> Result<LogEntry, String> {
    Ok(LogEntry {
        id: crate::common::new_uid()?,
        at: crate::text::now_iso(),
        action: action.into(),
        kind: "map".into(),
        path: format!("Maps/{name}/{CONTENT}"),
        note: None,
        title: name.into(),
        client: client.into(),
        model: model.into(),
        deleted: false, skill_manual: None,
        round: None,
        undoes: None, merged: None,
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
    write_by(
        data,
        studio,
        name,
        content,
        existing,
        entry(name, action)?,
        false,
        &notes::NEVER,
    )
}

#[allow(clippy::too_many_arguments)]
fn write_by(
    data: &Path,
    studio: &Studio,
    name: &str,
    content: &str,
    existing: bool,
    log: LogEntry,
    require_undo: bool,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    let target = folder(studio, name)?.join(CONTENT);
    checked(studio, &format!("Maps/{name}/{CONTENT}"), false).map_err(|e| e.to_string())?;
    let writes = [notes::Write {
        expected: None,
        old: existing.then(|| target.clone()),
        target,
        text: Some(content.to_string()),
    }];
    notes::commit_files(data, studio, &dir(studio), &writes, log, require_undo, stop).map(|_| ()).map_err(String::from)
}

/// 新建一张：名字撞了就加「 2」「 3」
pub fn create(data: &Path, studio: &Studio, name: &str, content: &str) -> Result<MapDoc, String> {
    validate(content)?;
    let _guard = WriteGuard::take(studio)?;
    let name = unique_name(studio, name)?;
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
    let now = read(studio, name).map_err(|e| e.to_string())?;
    if now.stamp != base {
        return Err("导图在别处改过，已重新读。".into());
    }
    if now.content == content {
        return Ok(now.stamp);
    }
    if let Some(from) = conflict_of(studio, &now.name) {
        fill_images(studio, &now.name, &from, content);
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
    let name = clean_name(name)?;
    let new = clean_name(new)?;
    if new == name {
        return Ok(new);
    }
    let _guard = WriteGuard::take(studio)?;
    let doc = read(studio, &name).map_err(|e| e.to_string())?;
    let name = actual_name(studio, &doc.name).map_err(|e| e.to_string())?;
    if new == name {
        return Ok(new);
    }
    let from = folder(studio, &name)?;
    let to = dir(studio).join(&new);
    if let Ok(other) = fs::symlink_metadata(&to) {
        let same = name.to_lowercase() == new.to_lowercase()
            && fs::symlink_metadata(&from)
                .is_ok_and(|m| m.dev() == other.dev() && m.ino() == other.ino());
        if !same {
            return Err("已经有这个名字的导图。".into());
        }
    }
    let mut journal = notes::log::open(studio)?;
    let mut e = entry(&new, "rename")?;
    let (old_rel, new_rel) = (format!("Maps/{name}/{CONTENT}"), e.path.clone());
    let hash = Some(crate::kb::index::sig(&doc.content));
    e.hashes = [(old_rel.clone(), None), (new_rel.clone(), hash)]
        .into_iter()
        .collect();
    fs::rename(&from, &to).map_err(|e| format!("改不了名：{e}"))?;
    // 站主给冲突稿改了名，就当留下来的一张图
    if checked(studio, &format!("Maps/{new}/{CONFLICT_MARK}"), false).is_ok_and(|m| m.is_some())
        && let Err(e) = fs::remove_file(to.join(CONFLICT_MARK))
    {
        eprintln!("冲突稿的标记没清掉：{e}");
    }
    crate::studio_watch::wrote(studio, &old_rel, None);
    crate::studio_watch::wrote(studio, &new_rel, hash);
    notes::log::append(&mut journal, &e).map_err(|_| "导图已改名，日志没写成。".to_string())?;
    if from.exists() {
        // 旧拼法也能打开时，从父目录按实际目录项重扫。
        reindex(data, studio, &["Maps".into()]);
    } else {
        reindex(data, studio, &[old_rel, new_rel]);
    }
    Ok(new)
}

/// 删：整个文件夹放进废纸篓
pub fn remove(data: &Path, studio: &Studio, name: &str) -> Result<(), String> {
    let _guard = WriteGuard::take(studio)?;
    let name = clean_name(name)?;
    let path = folder(studio, &name)?;
    if !path.is_dir() {
        return Ok(());
    }
    checked(studio, &format!("Maps/{name}/{CONTENT}"), false).map_err(|e| e.to_string())?;
    let mut journal = notes::log::open(studio)?;
    let mut e = entry(&name, "delete")?;
    let rel = e.path.clone();
    e.deleted = true;
    e.hashes = [(rel.clone(), None)].into_iter().collect();
    crate::originals::Trash::for_data(data).put(&path)?;
    crate::studio_watch::wrote(studio, &rel, None);
    notes::log::append(&mut journal, &e)
        .map_err(|_| "导图已移到废纸篓，日志没写成。".to_string())?;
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
        return Err("图太大了（最多 20 MiB）。".into());
    }
    let _guard = WriteGuard::take(studio)?;
    let name = clean_name(name)?;
    let map = folder(studio, &name)?;
    if checked(studio, &format!("Maps/{name}/{CONTENT}"), false)
        .map_err(|e| e.to_string())?
        .is_none()
    {
        return Err("这张导图不在了。".into());
    }
    let hex: String = Sha256::digest(bytes)
        .iter()
        .take(10)
        .map(|b| format!("{b:02x}"))
        .collect();
    let file = format!("{hex}.{ext}");
    let res = map.join(RESOURCES);
    let rel = format!("Maps/{name}/{RESOURCES}");
    if checked(studio, &rel, true)
        .map_err(|e| e.to_string())?
        .is_none()
    {
        fs::create_dir(&res).map_err(|e| format!("建不了图片文件夹：{e}"))?;
    }
    if checked(studio, &format!("{rel}/{file}"), false)
        .map_err(|e| e.to_string())?
        .is_none()
    {
        let tmp = res.join(format!(".image-{}", crate::common::new_uid()?));
        let mut out = File::create_new(&tmp).map_err(|e| format!("存不了图：{e}"))?;
        if let Err(e) = out
            .write_all(bytes)
            .and_then(|()| fs::rename(&tmp, res.join(&file)))
        {
            let _ = fs::remove_file(&tmp);
            return Err(format!("存不了图：{e}"));
        }
    }
    Ok(format!("xap:{RESOURCES}/{file}"))
}

/// 图片路径只含实际的相对路径段。
pub fn open_image(studio: &Studio, name: &str, file: &str) -> Option<(PathBuf, File, String)> {
    let name = clean_name(name).ok()?;
    if !file.split('/').all(|part| {
        !part.is_empty()
            && !part.starts_with('.')
            && !part.contains(['\\', ':'])
            && !part.chars().any(char::is_control)
    }) {
        return None;
    }
    let ext = Path::new(file).extension()?.to_str()?.to_ascii_lowercase();
    if !IMAGE_EXTS.contains(&ext.as_str()) && ext != "svg" {
        return None;
    }
    let rel = format!("Maps/{name}/{RESOURCES}/{file}");
    let (path, meta) = crate::studio_index::current(studio, &rel).ok()??;
    let opened = open_checked(&path, &meta).ok()?;
    Some((path, opened, ext))
}

#[cfg(test)]
fn image_path(studio: &Studio, name: &str, file: &str) -> Option<(PathBuf, String)> {
    open_image(studio, name, file).map(|(path, _, ext)| (path, ext))
}

// ---- 命令 ----

#[tauri::command(async)]
pub fn maps_list(state: tauri::State<crate::AppState>) -> Result<Vec<MapLibraryInfo>, String> {
    let studio = state.studio();
    state.with_db(|c| library_list(c, &studio))
}

#[tauri::command(async)]
pub fn maps_order_set(state: tauri::State<crate::AppState>, names: Vec<String>) -> Result<(), String> {
    let studio = state.studio();
    state.with_db(|c| set_order(c, &studio, names))
}

#[tauri::command(async)]
pub fn map_read(state: tauri::State<crate::AppState>, name: String) -> Result<MapDoc, String> {
    read(&state.studio(), &name).map_err(|e| e.to_string())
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
pub fn map_duplicate(
    state: tauri::State<crate::AppState>,
    from: String,
    name: String,
    content: String,
) -> Result<MapDoc, String> {
    package::duplicate(&state.paths.root, &state.studio(), &from, &name, &content)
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
    let next = rename(&state.paths.root, &state.studio(), &name, &to)?;
    state.with_db(|c| rename_order(c, &name, &next))?;
    Ok(next)
}

#[tauri::command(async)]
pub fn map_delete(state: tauri::State<crate::AppState>, name: String) -> Result<(), String> {
    remove(&state.paths.root, &state.studio(), &name)?;
    state.with_db(|c| {
        let mut order = stored_order(c)?;
        if order.contains(&name) {
            order.retain(|item| item != &name);
            write_order(c, &order)?;
        }
        Ok(())
    })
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
            let f = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&p)
                .map_err(|e| format!("读不了图：{e}"))?;
            let meta = f.metadata().map_err(|e| format!("读不了图：{e}"))?;
            if !meta.is_file() {
                return Err("请选一张图片文件。".into());
            }
            if meta.len() > IMAGE_MAX as u64 {
                return Err("图太大了（最多 20 MiB）。".into());
            }
            let mut bytes = Vec::new();
            f.take(IMAGE_MAX as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| format!("读不了图：{e}"))?;
            (bytes, ext)
        }
        (None, Some(d)) => {
            let max_encoded = (IMAGE_MAX * 4).div_ceil(3);
            if d.bytes()
                .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
                .take(max_encoded + 1)
                .count()
                > max_encoded
            {
                return Err("图太大了（最多 20 MiB）。".into());
            }
            (
                crate::common::base64_decode(&d).ok_or("图的数据不对。")?,
                ext.unwrap_or_default(),
            )
        }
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
#[cfg(test)]
mod tests_ai;
