//! `.xmind` 导入导出（3.2.0 第 7 期，`docs/decisions/map.md`「正本是 XMind 的 `content.json`」）。
//!
//! - 导入：`.xmind` 是 zip。XMind Zen 以后的（有 `content.json`）整包原样拆进 `Maps/<名>/`：`content.json` 一字不改，
//!   `metadata.json`、`manifest.json`、`content.xml`、`Thumbnails/`、`resources/` 和认不得的文件都照原路径放着，导出时原样装回去。
//!   XMind 8 的老图（只有 `content.xml`）转成 `content.json`，图挪进 `resources/`，转不过来的列进清单的「没带过来的」；老图只导入。
//! - 导出：`.xmind` 把文件夹整个装回 zip（`manifest.json` 只在多了图时补上那几项，`metadata.json` 没有才补）；
//!   `.mm`、OPML、Markdown 只导一张画布（`outline.rs`）。
//! - 原文件只读；导入先在 `Maps/.import-…` 暂存里解压并校验，再将整张导图一次挪进 Maps，拍快照并记日志；
//!   撤回这条日志时整个文件夹进废纸篓。没导完的暂存在下次导入时、启动时清掉。

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use super::ojson::Json;
use serde::Serialize;

use super::{
    CONTENT, MapDoc, RESOURCES, checked, clean_name, dir, entry, folder, maps_root, open_checked,
    reindex, stamp, tree, unique_name, validate,
};
use crate::Studio;
use crate::notes::{self, LogEntry, WriteGuard};
use crate::project::undo::{self, Undone};

pub(crate) const MAX_ENTRIES: usize = 20_000;
pub(crate) const MAX_TOTAL: u64 = 1024 * 1024 * 1024;
pub(crate) const MAX_FILE: u64 = 200 * 1024 * 1024;

#[derive(Debug, Serialize, Default, PartialEq)]
pub struct ImportRow {
    /// 原文件名
    pub file: String,
    /// 导进来叫什么（出错时没有）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub sheets: usize,
    pub topics: usize,
    pub images: usize,
    pub relationships: usize,
    pub summaries: usize,
    pub boundaries: usize,
    /// 没带过来的（只有 XMind 8 老图会有）
    pub missing: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 数一份 content.json 里有什么（清单用）
fn tally(sheets: &Json, row: &mut ImportRow) {
    for s in sheets.as_arr().into_iter().flatten() {
        row.sheets += 1;
        row.relationships += tree::entries(s, "relationships").len();
        let mut topics = Vec::new();
        if let Some(root) = s.get("rootTopic") {
            tree::walk(root, &mut topics);
        }
        for t in topics {
            row.topics += 1;
            row.images += usize::from(t.get("image").is_some());
            row.summaries += tree::entries(t, "summaries").len();
            row.boundaries += tree::entries(t, "boundaries").len();
        }
    }
}

fn unpack(path: &Path, stage: &Path) -> Result<(), String> {
    let f = fs::File::open(path).map_err(|e| format!("打不开：{e}"))?;
    let mut z =
        zip::ZipArchive::new(f).map_err(|_| "不是 .xmind 文件（打不开压缩包）。".to_string())?;
    if z.has_duplicate_names() {
        return Err("压缩包有重名文件。".into());
    }
    if z.len() > MAX_ENTRIES {
        return Err("压缩包里的文件太多。".into());
    }
    let mut total = 0u64;
    let mut names: HashMap<String, (String, bool)> = HashMap::new();
    let mut declared = BTreeSet::new();
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| format!("读不了压缩包：{e}"))?;
        if e.size() > MAX_FILE {
            return Err("压缩包有文件超过 200 MiB。".into());
        }
        total = total
            .checked_add(e.size())
            .filter(|&n| n <= MAX_TOTAL)
            .ok_or("压缩包解压量超过 1 GiB。")?;
        if e.is_symlink() {
            continue;
        }
        let raw_path = e.name_raw();
        let raw_path = raw_path.strip_suffix(b"/").unwrap_or(raw_path);
        if raw_path.split(|&b| b == b'/').any(|p| {
            p.is_empty()
                || p.starts_with(b".")
                || p.eq_ignore_ascii_case(b"__MACOSX")
                || p.iter()
                    .any(|b| matches!(b, b'\\' | b':') || b.is_ascii_control())
        }) {
            continue;
        }
        let raw = e.name().map_err(|_| "压缩包有文件名读不了。")?;
        let rel = if e.is_dir() {
            raw.strip_suffix('/').unwrap_or(&raw)
        } else {
            &raw
        };
        if rel.split('/').any(|p| {
            p.is_empty()
                || p.starts_with('.')
                || p.eq_ignore_ascii_case("__MACOSX")
                || p.contains(['\\', ':'])
                || p.chars().any(char::is_control)
        }) {
            continue;
        }
        if !declared.insert(rel.to_lowercase()) {
            return Err("压缩包有重名文件。".into());
        }
        // 父目录也用排他创建，交给磁盘检查 Unicode 等价名字。
        let mut prefix = String::new();
        let mut parts = rel.split('/').peekable();
        while let Some(part) = parts.next() {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            let is_dir = parts.peek().is_some() || e.is_dir();
            match names.entry(prefix.to_lowercase()) {
                std::collections::hash_map::Entry::Occupied(old)
                    if old.get() != &(prefix.clone(), is_dir) =>
                {
                    return Err("压缩包有重名文件。".into());
                }
                std::collections::hash_map::Entry::Occupied(_) => {}
                std::collections::hash_map::Entry::Vacant(slot) => {
                    if is_dir {
                        fs::create_dir(stage.join(&prefix))
                            .map_err(|e| format!("建不了暂存文件夹：{e}"))?;
                    }
                    slot.insert((prefix.clone(), is_dir));
                }
            }
        }
        if !e.is_dir() {
            let size = e.size();
            let mut file = fs::File::create_new(stage.join(&prefix))
                .map_err(|e| format!("建不了暂存文件：{e}"))?;
            if io::copy(&mut e, &mut file).map_err(|e| format!("解不了压缩包：{e}"))? != size
            {
                return Err("压缩包里的文件长度不对。".into());
            }
        }
    }
    Ok(())
}

/// 文件名去掉 `.xmind`，太长的截到 80 个字
fn base_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem: String = stem
        .trim()
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':'))
        .take(80)
        .collect();
    let stem = stem.trim_start_matches('.').trim().to_string();
    if stem.is_empty() {
        "导入的导图".into()
    } else {
        stem
    }
}

/// 调用方持有写锁。上次没导完的导入、没建成的冲突稿留下的暂存（`Maps/.import-<UID>.pith-map.tmp`、`.duplicate-…`）：
/// 只清名字对得上的实际文件夹（下次导入时、启动时）
pub(crate) fn clear_stages(studio: &Studio) -> Result<(), String> {
    maps_root(studio)?;
    let entries = match fs::read_dir(dir(studio)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("读不了导图列表：{e}")),
    };
    for entry in entries {
        let entry = entry.map_err(|e| format!("读不了导图列表：{e}"))?;
        if entry.file_name().to_str().is_some_and(|name| {
            [".import-", ".duplicate-"].iter().any(|prefix| {
                name.strip_prefix(prefix)
                    .and_then(|id| id.strip_suffix(".pith-map.tmp"))
                    .is_some_and(crate::common::is_uid)
            })
        })
            && entry.file_type().is_ok_and(|t| t.is_dir())
        {
            fs::remove_dir_all(entry.path()).map_err(|e| format!("清不了导入暂存：{e}"))?;
        }
    }
    Ok(())
}

fn import_one(data: &Path, studio: &Studio, path: &Path) -> Result<ImportRow, String> {
    let _guard = WriteGuard::take(studio)?;
    let root = dir(studio);
    maps_root(studio)?;
    fs::create_dir_all(&root).map_err(|e| format!("建不了 Maps 文件夹：{e}"))?;
    clear_stages(studio)?;
    let name = unique_name(studio, &base_name(path))?;
    let mut log = entry(&name, "import")?;
    let stage = root.join(format!(".import-{}.pith-map.tmp", log.id));
    fs::create_dir(&stage).map_err(|e| format!("建不了导入暂存：{e}"))?;
    let placed = (|| {
        let unpacked = stage.join("unpacked");
        fs::create_dir(&unpacked).map_err(|e| format!("建不了导入暂存：{e}"))?;
        unpack(path, &unpacked)?;
        let mut row = ImportRow::default();
        let pack = if unpacked.join(CONTENT).is_file() {
            unpacked
        } else {
            let xml = fs::read_to_string(unpacked.join("content.xml")).map_err(|e| {
                if e.kind() == io::ErrorKind::NotFound {
                    "压缩包里没有导图正本。".into()
                } else {
                    format!("读不了 content.xml：{e}")
                }
            })?;
            let converted = stage.join("converted");
            fs::create_dir(&converted).map_err(|e| format!("建不了导入暂存：{e}"))?;
            let old =
                super::xmind8::convert(&xml, &unpacked, &converted, &files_under(&unpacked)?)?;
            let mut content = fs::File::create_new(converted.join(CONTENT))
                .map_err(|e| format!("写不了导图正本：{e}"))?;
            content
                .write_all(old.content.as_bytes())
                .map_err(|e| format!("写不了导图正本：{e}"))?;
            let thumbnails = unpacked.join("Thumbnails");
            if thumbnails.is_dir() {
                fs::rename(thumbnails, converted.join("Thumbnails"))
                    .map_err(|e| format!("带不过来缩略图：{e}"))?;
            }
            row.missing = old.missing;
            converted
        };
        let content =
            fs::read_to_string(pack.join(CONTENT)).map_err(|e| format!("读不了导图正本：{e}"))?;
        let sheets = validate(&content)?;
        tally(&sheets, &mut row);
        publish(data, studio, &pack, &content, &mut log)?;
        row.name = Some(name);
        Ok(row)
    })();
    if let Err(e) = fs::remove_dir_all(&stage) {
        eprintln!("导入暂存没清掉：{e}");
    }
    placed
}

/// 整包一次放进 Maps，记日志失败就挪回暂存。快照失败时仍可建图。
fn publish(
    data: &Path, studio: &Studio, pack: &Path, content: &str, log: &mut LogEntry,
) -> Result<(), String> {
    let root = dir(studio);
    let name = &log.title;
    let mut journal = notes::log::open(studio)?;
    let shot = undo::before_write(data, studio, &root).unwrap_or_else(|e| {
        eprintln!("导图没拍成快照：{e}");
        None
    });
    let target = root.join(name);
    fs::rename(pack, &target).map_err(|e| format!("放不进 Maps：{e}"))?;
    let prefix = format!("{name}/");
    let content_path = format!("{name}/{CONTENT}");
    log.round = shot.as_ref().and_then(|s| s.capture()).filter(|round| {
        round.files.iter().any(|f| f.path == content_path)
            && round.files.iter().all(|f| f.kind == "create" && f.path.starts_with(&prefix))
    });
    let hash = Some(crate::kb::index::sig(content));
    log.hashes.insert(log.path.clone(), hash);
    if let Err(e) = notes::log::append(&mut journal, log) {
        fs::rename(&target, pack)
            .map_err(|rollback| format!("{e}，也撤不回导图文件夹：{rollback}"))?;
        return Err(e);
    }
    crate::studio_watch::wrote(studio, &log.path, hash);
    reindex(data, studio, std::slice::from_ref(&log.path));
    Ok(())
}

pub(super) fn duplicate(
    data: &Path, studio: &Studio, from: &str, name: &str, content: &str,
) -> Result<MapDoc, String> {
    validate(content)?;
    let _guard = WriteGuard::take(studio)?;
    let name = unique_name(studio, name)?;
    let from = clean_name(from)?;
    let resource_error = |e| format!("拷不了导图资源：{e}");
    if checked(studio, &format!("Maps/{from}/{CONTENT}"), false)
        .map_err(resource_error)?
        .is_none()
    {
        return Err("原导图不在了。".into());
    }
    let resources = checked(studio, &format!("Maps/{from}/{RESOURCES}"), true).map_err(resource_error)?;
    let mut log = entry(&name, "create")?;
    let stage = dir(studio).join(format!(".duplicate-{}.pith-map.tmp", log.id));
    fs::create_dir(&stage).map_err(|e| format!("建不了导图暂存：{e}"))?;
    let placed = (|| {
        if let Some((source, _)) = resources {
            let mut pending = vec![(source, stage.join(RESOURCES))];
            let mut total = 0;
            let mut count = 0;
            while let Some((source, target)) = pending.pop() {
                if !fs::symlink_metadata(&source).map_err(resource_error)?.is_dir() {
                    return Err("导图资源目录必须是实际文件夹。".into());
                }
                fs::create_dir(&target).map_err(resource_error)?;
                for child in fs::read_dir(&source).map_err(resource_error)? {
                    let child = child.map_err(resource_error)?;
                    count += 1;
                    if count > MAX_ENTRIES {
                        return Err("导图资源里的文件太多。".into());
                    }
                    let dest = target.join(child.file_name());
                    let meta = child.metadata().map_err(resource_error)?;
                    if meta.is_dir() {
                        pending.push((child.path(), dest));
                    } else if meta.is_file() {
                        let limit = MAX_FILE.min(MAX_TOTAL - total);
                        if meta.len() > limit {
                            return Err("导图资源超过大小上限（单个 200 MiB，合计 1 GiB）。".into());
                        }
                        let file = open_checked(&child.path(), &meta).map_err(resource_error)?;
                        let mut out = fs::File::create_new(dest).map_err(resource_error)?;
                        let copied = io::copy(&mut file.take(limit + 1), &mut out).map_err(resource_error)?;
                        if copied > limit {
                            return Err("导图资源超过大小上限（单个 200 MiB，合计 1 GiB）。".into());
                        }
                        total += copied;
                    } else {
                        return Err("导图资源必须是实际文件或文件夹。".into());
                    }
                }
            }
        }
        fs::write(stage.join(CONTENT), content).map_err(|e| format!("写不了导图正本：{e}"))?;
        // 只有冲突稿走这里：放上标记（`super::conflict_of`）
        fs::write(stage.join(super::CONFLICT_MARK), serde_json::json!({ "from": from }).to_string())
            .map_err(|e| format!("写不了冲突稿的标记：{e}"))?;
        publish(data, studio, &stage, content, &mut log)
    })();
    if let Err(e) = placed {
        fs::remove_dir_all(&stage).map_err(|cleanup| format!("{e}；导图暂存没清掉：{cleanup}"))?;
        return Err(e);
    }
    Ok(MapDoc { stamp: stamp(content), content: content.to_string(), name })
}

pub(crate) fn undo_import(
    data: &Path,
    studio: &Studio,
    log: &LogEntry,
    round: &undo::Round,
) -> Result<Undone, String> {
    let name = log
        .path
        .strip_prefix("Maps/")
        .and_then(|s| s.strip_suffix("/content.json"))
        .ok_or("导图日志的位置有误。")?;
    let path = folder(studio, name)?;
    let root = dir(studio);
    if !undo::Shadow::dir_of(data, &round.project, &root)
        .join("HEAD")
        .is_file()
    {
        return Err("导图快照已过期。".into());
    }
    let shadow = undo::Shadow::open(data, &round.project, &root)?;
    let current = shadow.tree("before-undo")?;
    let saved = &round.folders[0];
    let prefix = format!("{name}/");
    let drifted: Vec<_> = shadow
        .round_changes(&saved.after, &current, saved.at)?
        .into_iter()
        // 导入的图已经删掉的就是导入前的样子，不算又改过
        .filter(|f| f.path.starts_with(&prefix) && f.kind != "delete")
        .map(|f| f.path)
        .collect();
    if !drifted.is_empty() {
        return Ok(Undone::Conflict(drifted));
    }
    crate::originals::Trash::for_data(data).put(&path)?;
    Ok(Undone::Done(round.files.len()))
}

/// 一次导入几张：每张一行清单，出错的那张写错误、不挡别的
pub fn import(data: &Path, studio: &Studio, paths: &[PathBuf]) -> Vec<ImportRow> {
    paths
        .iter()
        .map(|p| {
            let file = p
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            match import_one(data, studio, p) {
                Ok(row) => ImportRow { file, ..row },
                Err(e) => ImportRow {
                    file,
                    error: Some(e),
                    ..Default::default()
                },
            }
        })
        .collect()
}

/// 文件夹里的文件（相对路径，`/` 分隔），隐藏的不算
fn files_under(root: &Path) -> Result<Vec<String>, String> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<String>) -> Result<(), String> {
        for e in fs::read_dir(at).map_err(|e| format!("读不了导图文件夹：{e}"))? {
            let e = e.map_err(|e| format!("读不了导图文件夹：{e}"))?;
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let t = e.file_type().map_err(|e| e.to_string())?;
            if t.is_symlink() {
                return Err("导图包里有符号链接。".into());
            }
            if t.is_dir() {
                walk(root, &e.path(), out)?;
            } else if t.is_file() {
                let rel = e
                    .path()
                    .strip_prefix(root)
                    .map_err(|e| e.to_string())?
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push(rel);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    out.sort();
    Ok(out)
}

/// `manifest.json`：原来有就只在缺图的时候往末尾补（不重排，没缺就一字不动）；没有就照 XMind 的写法新写一份
fn manifest(old: Option<String>, files: &[String]) -> Result<String, String> {
    let want: Vec<&String> = files
        .iter()
        .filter(|f| *f != "manifest.json" && *f != "content.xml")
        .collect();
    let Some(old) = old else {
        // 新写的：metadata.json 是导出时补的，也要列上
        let mut want: Vec<&str> = want.iter().map(|s| s.as_str()).collect();
        if !want.contains(&"metadata.json") {
            want.insert(
                want.iter().position(|f| *f == CONTENT).map_or(0, |i| i + 1),
                "metadata.json",
            );
        }
        let entries: Vec<String> = want
            .iter()
            .map(|f| format!("{}:{{}}", serde_json::to_string(f).unwrap_or_default()))
            .collect();
        return Ok(format!("{{\"file-entries\":{{{}}}}}", entries.join(",")));
    };
    let v = Json::parse(&old).map_err(|_| "manifest.json 不是 JSON。".to_string())?;
    let entries = v.get("file-entries");
    let add: Vec<String> = want
        .iter()
        .filter(|f| f.starts_with("resources/") && entries.and_then(|v| v.get(f)).is_none())
        .map(|f| {
            format!(
                "{}:{{}}",
                serde_json::to_string(f).expect("文件名可写成 JSON")
            )
        })
        .collect();
    if add.is_empty() {
        return Ok(old);
    }
    let at = Json::object_end(&old, "file-entries")
        .ok_or("manifest.json 的 file-entries 必须是对象。")?;
    let mut text = old;
    let mut insertion = add.join(",");
    if entries.is_none() {
        insertion = format!(r#""file-entries":{{{insertion}}}"#);
    }
    if !entries.unwrap_or(&v).is_empty_obj() {
        insertion.insert(0, ',');
    }
    text.insert_str(at, &insertion);
    Ok(text)
}

fn metadata() -> String {
    format!(
        r#"{{"dataStructureVersion":"2","creator":{{"name":"Pith","version":"{}"}},"layoutEngineVersion":"3"}}"#,
        env!("CARGO_PKG_VERSION")
    )
}

/// 写到旁边的临时文件再换过去：中途失败不留半个文件，盖掉的那份是什么权限还是什么权限
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_file_name(format!(
        ".export-{}.pith-map.tmp",
        crate::common::new_uid()?
    ));
    let mut file = fs::File::create_new(&tmp).map_err(|e| format!("写不了导出的文件：{e}"))?;
    fs::metadata(path)
        .map_or(Ok(()), |old| file.set_permissions(old.permissions()))
        .and_then(|()| file.write_all(bytes))
        .and_then(|()| fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("写不了导出的文件：{e}")
        })
}

fn pack_xmind(studio: &Studio, name: &str, folder: &Path) -> Result<Vec<u8>, String> {
    let files = files_under(folder)?;
    if !files.iter().any(|f| f == CONTENT) {
        return Err("这张导图不在了。".into());
    }
    let read = |f: &str| {
        let rel = format!("Maps/{name}/{f}");
        let (path, meta) = crate::studio_index::current(studio, &rel)
            .map_err(|e| format!("读不了 {f}：{e}"))?
            .ok_or_else(|| format!("找不到 {f}。"))?;
        super::open_checked(&path, &meta).map_err(|e| format!("读不了 {f}：{e}"))
    };
    let man = if files.iter().any(|f| f == "manifest.json") {
        let mut text = String::new();
        use std::io::Read as _;
        read("manifest.json")?
            .read_to_string(&mut text)
            .map_err(|e| format!("读不了 manifest.json：{e}"))?;
        manifest(Some(text), &files)?
    } else {
        manifest(None, &files)?
    };
    let mut order: Vec<String> = vec![CONTENT.into(), "metadata.json".into()];
    order.extend(
        files
            .iter()
            .filter(|f| !matches!(f.as_str(), CONTENT | "metadata.json" | "manifest.json"))
            .cloned(),
    );
    order.push("manifest.json".into());
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for f in &order {
        z.start_file(f.as_str(), opt)
            .map_err(|e| format!("打不了包：{e}"))?;
        match f.as_str() {
            "manifest.json" => z.write_all(man.as_bytes()),
            "metadata.json" if !files.iter().any(|x| x == f) => z.write_all(metadata().as_bytes()),
            _ => io::copy(&mut read(f)?, &mut z).map(|_| ()),
        }
        .map_err(|e| format!("打不了包：{e}"))?;
    }
    Ok(z.finish()
        .map_err(|e| format!("打不了包：{e}"))?
        .into_inner())
}

pub fn export(
    studio: &Studio,
    name: &str,
    format: &str,
    path: &Path,
    sheet: usize,
) -> Result<(), String> {
    let _guard = WriteGuard::take(studio)?;
    let name = super::clean_name(name)?;
    let folder = folder(studio, &name)?;
    let bytes = match format {
        "xmind" => pack_xmind(studio, &name, &folder)?,
        "mm" | "opml" | "md" => {
            let doc = super::read(studio, &name).map_err(|e| e.to_string())?;
            let v = validate(&doc.content)?;
            let s = v
                .as_arr()
                .and_then(|sheets| sheets.get(sheet))
                .ok_or("这张画布不在了。")?;
            match format {
                "mm" => super::outline::mm(s),
                "opml" => super::outline::opml(s, &name),
                _ => super::outline::markdown(s),
            }
            .into_bytes()
        }
        _ => return Err("不认得这种格式。".into()),
    };
    write_atomic(path, &bytes)
}

#[cfg(test)]
#[test]
fn manifest_inserts_into_the_top_level_file_entries_only() {
    let files = ["resources/图.png".into()];
    let old = r#"{"\u0066ile-entries":{"resources/a.png":{}}, "extra":{"file-entries":{}}}  "#;
    assert_eq!(
        manifest(Some(old.into()), &files).unwrap(),
        old.replace("a.png\":{}", "a.png\":{},\"resources/图.png\":{}")
    );
    assert_eq!(
        manifest(Some("{}  ".into()), &files).unwrap(),
        r#"{"file-entries":{"resources/图.png":{}}}  "#
    );
}
