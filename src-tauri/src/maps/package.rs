//! `.xmind` 导入导出（3.2.0 第 7 期，简报第八节「无损导入导出」）。
//!
//! - 导入：`.xmind` 是 zip。XMind Zen 以后的（有 `content.json`）整包原样拆进 `Maps/<名>/`：`content.json` 一字不改，
//!   `metadata.json`、`manifest.json`、`content.xml`、`Thumbnails/`、`resources/` 和认不得的文件都照原路径放着，导出时原样装回去。
//!   XMind 8 的老图（只有 `content.xml`）转成 `content.json`，图挪进 `resources/`，转不过来的列进清单的「没带过来的」；老图只导入。
//! - 导出：`.xmind` 把文件夹整个装回 zip（`manifest.json` 只在多了图时补上那几项，`metadata.json` 没有才补）；
//!   `.mm`、OPML、Markdown 只导一张画布（`outline.rs`）。
//! - 原文件只读；导入经 `notes::commit_files` 写 `content.json`（快照、日志），别的文件先放进隐藏的暂存文件夹再整个挪过去。

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use super::{CONTENT, RESOURCES, clean_name, dir, validate, write};
use crate::Studio;
use crate::notes::WriteGuard;

const MAX_ENTRIES: usize = 20_000;
const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;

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
pub fn tally(sheets: &Value, row: &mut ImportRow) {
    fn walk(t: &Value, row: &mut ImportRow) {
        row.topics += 1;
        row.images += usize::from(t.get("image").is_some());
        row.summaries += t
            .get("summaries")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        row.boundaries += t
            .get("boundaries")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        if let Some(groups) = t.get("children").and_then(Value::as_object) {
            for kids in groups.values().filter_map(Value::as_array) {
                kids.iter().for_each(|k| walk(k, row));
            }
        }
    }
    for s in sheets.as_array().into_iter().flatten() {
        row.sheets += 1;
        row.relationships += s
            .get("relationships")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        if let Some(root) = s.get("rootTopic") {
            walk(root, row);
        }
    }
}

/// 拆出来的一包：正本加别的文件（相对路径 → 字节）
struct Unpacked {
    content: String,
    files: Vec<(String, Vec<u8>)>,
    missing: Vec<String>,
}

fn read_zip(path: &Path) -> Result<Unpacked, String> {
    let f = fs::File::open(path).map_err(|e| format!("打不开：{e}"))?;
    let mut z =
        zip::ZipArchive::new(f).map_err(|_| "不是 .xmind 文件（打不开压缩包）。".to_string())?;
    if z.len() > MAX_ENTRIES {
        return Err("压缩包里的文件太多。".into());
    }
    let mut total = 0u64;
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| format!("读不了压缩包：{e}"))?;
        if e.is_dir() {
            continue;
        }
        // 出不了包的路径才收（`..`、绝对路径、隐藏文件、Mac 的 __MACOSX 都不要）
        let Some(rel) = e.enclosed_name() else {
            continue;
        };
        let rel: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        if rel.is_empty() || rel.iter().any(|p| p.starts_with('.') || p == "__MACOSX") {
            continue;
        }
        total += e.size();
        if total > MAX_TOTAL {
            return Err("压缩包太大。".into());
        }
        let mut bytes = Vec::with_capacity(e.size() as usize);
        e.read_to_end(&mut bytes)
            .map_err(|e| format!("读不了压缩包：{e}"))?;
        entries.push((rel.join("/"), bytes));
    }
    if let Some(at) = entries.iter().position(|(p, _)| p == CONTENT) {
        let (_, bytes) = entries.remove(at);
        let content =
            String::from_utf8(bytes).map_err(|_| "content.json 不是 UTF-8。".to_string())?;
        validate(&content)?;
        return Ok(Unpacked {
            content,
            files: entries,
            missing: Vec::new(),
        });
    }
    let Some(at) = entries.iter().position(|(p, _)| p == "content.xml") else {
        return Err("压缩包里没有导图（没有 content.json，也没有 content.xml）。".into());
    };
    let xml = String::from_utf8(entries[at].1.clone())
        .map_err(|_| "content.xml 不是 UTF-8。".to_string())?;
    let old = super::xmind8::convert(&xml, &entries)?;
    let mut files: Vec<(String, Vec<u8>)> = old.images;
    files.extend(
        entries
            .into_iter()
            .filter(|(p, _)| p.starts_with("Thumbnails/")),
    );
    Ok(Unpacked {
        content: old.content,
        files,
        missing: old.missing,
    })
}

fn unique_name(studio: &Studio, base: &str) -> Result<String, String> {
    let base = clean_name(base)?;
    let mut name = base.clone();
    let mut n = 1;
    while fs::symlink_metadata(dir(studio).join(&name)).is_ok() {
        n += 1;
        name = clean_name(&format!("{base} {n}"))?;
    }
    Ok(name)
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

fn import_one(data: &Path, studio: &Studio, path: &Path) -> Result<ImportRow, String> {
    let pack = read_zip(path)?;
    let mut row = ImportRow {
        missing: pack.missing,
        ..Default::default()
    };
    tally(
        &serde_json::from_str(&pack.content).map_err(|e| e.to_string())?,
        &mut row,
    );
    let _guard = WriteGuard::take(studio)?;
    let name = unique_name(studio, &base_name(path))?;
    // 先在隐藏的暂存文件夹里放好别的文件，再整个挪成 `Maps/<名>/`，最后经 commit_files 写正本
    fs::create_dir_all(dir(studio)).map_err(|e| format!("建不了 Maps 文件夹：{e}"))?;
    let stage = dir(studio).join(format!(".import-{}", crate::common::new_uid()?));
    let placed = (|| -> Result<(), String> {
        for (rel, bytes) in &pack.files {
            let to = stage.join(rel);
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("建不了文件夹：{e}"))?;
            }
            fs::write(&to, bytes).map_err(|e| format!("写不了 {rel}：{e}"))?;
        }
        fs::create_dir_all(&stage).map_err(|e| format!("建不了文件夹：{e}"))?;
        fs::rename(&stage, dir(studio).join(&name)).map_err(|e| format!("放不进 Maps：{e}"))
    })();
    if let Err(e) = placed {
        let _ = fs::remove_dir_all(&stage);
        return Err(e);
    }
    if let Err(e) = write(data, studio, &name, &pack.content, false, "import") {
        let _ = fs::remove_dir_all(dir(studio).join(&name));
        return Err(e);
    }
    row.name = Some(name);
    Ok(row)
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
        for e in fs::read_dir(at)
            .map_err(|e| format!("读不了导图文件夹：{e}"))?
            .flatten()
        {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let t = e.file_type().map_err(|e| e.to_string())?;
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
    let v: Value =
        serde_json::from_str(&old).map_err(|_| "manifest.json 不是 JSON。".to_string())?;
    let have: BTreeSet<&str> = v
        .get("file-entries")
        .and_then(Value::as_object)
        .map(|m| m.keys().map(String::as_str).collect())
        .unwrap_or_default();
    let add: Vec<String> = want
        .iter()
        .filter(|f| f.starts_with(&format!("{RESOURCES}/")) && !have.contains(f.as_str()))
        .map(|f| format!("{}:{{}}", serde_json::to_string(f).unwrap_or_default()))
        .collect();
    if add.is_empty() {
        return Ok(old);
    }
    // `{"file-entries":{ … }}`：在里面那层的 `}` 前补
    let trimmed = old.trim_end();
    let inner = trimmed
        .strip_suffix('}')
        .map(str::trim_end)
        .and_then(|s| s.strip_suffix('}'))
        .ok_or("manifest.json 的写法认不得。")?;
    let sep = if inner.trim_end().ends_with('{') {
        ""
    } else {
        ","
    };
    Ok(format!("{inner}{sep}{}}}}}", add.join(",")))
}

fn metadata() -> String {
    format!(
        r#"{{"dataStructureVersion":"2","creator":{{"name":"Pith","version":"{}"}},"layoutEngineVersion":"3"}}"#,
        env!("CARGO_PKG_VERSION")
    )
}

/// 写到旁边的临时文件再换过去：中途失败不留半个文件
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let name = path
        .file_name()
        .ok_or("导出的位置不对。")?
        .to_string_lossy()
        .into_owned();
    let tmp = path.with_file_name(format!(".{name}.pith-tmp"));
    fs::write(&tmp, bytes)
        .and_then(|()| fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("写不了导出的文件：{e}")
        })
}

pub fn pack_xmind(folder: &Path) -> Result<Vec<u8>, String> {
    let files = files_under(folder)?;
    if !files.iter().any(|f| f == CONTENT) {
        return Err("这张导图不在了。".into());
    }
    let read = |f: &str| fs::read(folder.join(f)).map_err(|e| format!("读不了 {f}：{e}"));
    let man = manifest(
        fs::read_to_string(folder.join("manifest.json")).ok(),
        &files,
    )?;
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
        let bytes = match f.as_str() {
            "manifest.json" => man.clone().into_bytes(),
            "metadata.json" if !files.iter().any(|x| x == f) => metadata().into_bytes(),
            _ => read(f)?,
        };
        z.start_file(f.as_str(), opt)
            .map_err(|e| format!("打不了包：{e}"))?;
        z.write_all(&bytes).map_err(|e| format!("打不了包：{e}"))?;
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
    let folder = super::folder(studio, name)?;
    let bytes = match format {
        "xmind" => pack_xmind(&folder)?,
        "mm" | "opml" | "md" => {
            let doc = super::read(studio, name)?;
            let v: Value = serde_json::from_str(&doc.content)
                .map_err(|_| "导图的内容不是 JSON。".to_string())?;
            let s = v
                .get(sheet)
                .or_else(|| v.get(0))
                .ok_or("这张导图没有画布。")?;
            match format {
                "mm" => super::outline::mm(s),
                "opml" => super::outline::opml(s, name),
                _ => super::outline::markdown(s),
            }
            .into_bytes()
        }
        _ => return Err("不认得这种格式。".into()),
    };
    write_atomic(path, &bytes)
}
