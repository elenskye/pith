//! 报告留底（`.pith/pristine/`）、版本记录（`.pith/record.json`）与动手前核对。

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use engine_word::{Cancel, Document, readback};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Rejected, newest};

const PITH_DIR: &str = ".pith";
const PRISTINE_DIR: &str = "pristine";
const RECORD_FILE: &str = "record.json";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Record {
    #[serde(default)]
    pub(super) versions: Vec<VersionRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct ChapterRange {
    pub(super) file: String,
    pub(super) start: usize,
    pub(super) end: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct VersionRecord {
    pub(super) version: u64,
    pub(super) file: String,
    pub(super) sha256: String,
    pub(super) fingerprint: String,
    pub(super) template: String,
    pub(super) base: Option<String>,
    pub(super) base_version: Option<u32>,
    pub(super) chapters: BTreeMap<String, String>,
    #[serde(default)]
    pub(super) chapter_ranges: Vec<ChapterRange>,
    pub(super) typeset_at: String,
    #[serde(default)]
    pub(super) read_back: Option<String>,
}

impl Record {
    pub(super) fn get(&self, version: u64) -> Option<&VersionRecord> {
        self.versions.iter().find(|entry| entry.version == version)
    }

    pub(super) fn get_mut(&mut self, version: u64) -> Option<&mut VersionRecord> {
        self.versions.iter_mut().find(|entry| entry.version == version)
    }

    pub(super) fn upsert(&mut self, entry: VersionRecord) {
        if let Some(existing) = self.get_mut(entry.version) {
            *existing = entry;
        } else {
            self.versions.push(entry);
            self.versions.sort_by_key(|v| v.version);
        }
    }
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn pristine_path(dir: &Path, filename: &str) -> PathBuf {
    dir.join(PITH_DIR).join(PRISTINE_DIR).join(filename)
}

fn ensure_real_dir(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(io::Error::other("请用实际文件夹，不能用软链接或同名文件。")),
        Err(e) if e.kind() == ErrorKind::NotFound => fs::create_dir(path),
        Err(e) => Err(e),
    }
}

fn write_atomic(dir: &Path, target: &Path, prefix: &str, bytes: &[u8]) -> Result<(), Rejected> {
    let failed = |_| Rejected::Failed("写不了报告留底或记录。".into());
    let id = crate::common::new_uid().map_err(|_| Rejected::Failed("建不了临时文件。".into()))?;
    let temp = dir.join(format!(".{prefix}-{id}.tmp"));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temp).map_err(failed)?;
    let written = file.write_all(bytes);
    drop(file);
    let result = written.and_then(|()| fs::rename(&temp, target));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(failed)
}

pub(super) fn load(dir: &Path) -> Result<Option<Record>, Rejected> {
    let pith = dir.join(PITH_DIR);
    match fs::symlink_metadata(&pith) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(Rejected::Failed("报告 .pith 须为实际文件夹。".into())),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Rejected::Failed("读不了报告记录。".into())),
    }
    let path = pith.join(RECORD_FILE);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(Rejected::Failed("报告记录须为实际文件。".into())),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Rejected::Failed("读不了报告记录。".into())),
    }
    let text = fs::read_to_string(&path).map_err(|_| Rejected::Failed("读不了报告记录。".into()))?;
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|_| Rejected::Failed("报告记录格式有误。".into()))
}

pub(super) fn save_record(dir: &Path, record: &Record) -> Result<(), Rejected> {
    let pith = dir.join(PITH_DIR);
    ensure_real_dir(&pith).map_err(|_| Rejected::Failed("建不了 .pith 文件夹。".into()))?;
    let json = serde_json::to_vec_pretty(record)
        .map_err(|_| Rejected::Failed("生成不了报告记录。".into()))?;
    write_atomic(&pith, &pith.join(RECORD_FILE), "record", &json)
}

/// 保存独立原样副本（不硬链接）并更新 `.pith/record.json`。
pub(super) fn save_version(
    dir: &Path, filename: &str, bytes: &[u8], entry: VersionRecord,
) -> Result<(), Rejected> {
    let pith = dir.join(PITH_DIR);
    let pristine = pith.join(PRISTINE_DIR);
    ensure_real_dir(&pith).map_err(|_| Rejected::Failed("建不了 .pith 文件夹。".into()))?;
    ensure_real_dir(&pristine).map_err(|_| Rejected::Failed("建不了留底文件夹。".into()))?;
    write_atomic(&pristine, &pristine.join(filename), "pristine", bytes)?;
    let mut record = load(dir)?.unwrap_or_default();
    record.upsert(entry);
    save_record(dir, &record)
}

/// 按版本号找磁盘上的 `<名>-vN.docx`（忽略 `.docx` 大小写，和 `newest` 一致）。
pub(super) fn find_version_file(dir: &Path, name: &str, version: u64) -> io::Result<Option<(String, PathBuf)>> {
    let target_stem = format!("{name}-v{version}");
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file() {
            continue;
        }
        if path.extension().is_none_or(|ext| !ext.eq_ignore_ascii_case("docx")) {
            continue;
        }
        if path.file_stem().and_then(|s| s.to_str()) == Some(target_stem.as_str())
            && let Some(filename) = path.file_name().and_then(|s| s.to_str())
        {
            return Ok(Some((filename.to_string(), path)));
        }
    }
    Ok(None)
}

/// 排版前核对最新一版：
/// 1. Word 锁文件在 → 退回 `Locked(v)`；
/// 2. 没有记录或文件不在 → 放行；
/// 3. SHA-256 相同 → 放行；
/// 4. 内容指纹相同 → 放行并更新记录里的 SHA-256；
/// 5. 内容指纹等于 `read_back` → 放行；
/// 6. 否则 → 退回 `Edited(v)`。
pub(super) fn check_before_typeset(dir: &Path, name: &str, cancel: &Cancel) -> Result<(), Rejected> {
    let Some((version, path)) = newest(dir, name).map_err(|_| Rejected::Failed("读不了报告文件夹。".into()))? else {
        return Ok(());
    };
    if crate::chat::opened::open_in_word(&path) {
        return Err(Rejected::Locked(version));
    }
    let Some(mut record) = load(dir)? else {
        return Ok(());
    };
    let Some(entry) = record.get(version) else {
        return Ok(());
    };
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(Rejected::Failed(format!("读不了 v{version} 的 Word 文件。"))),
    };
    let file_sha = sha256_hex(&bytes);
    if file_sha == entry.sha256 {
        return Ok(());
    }
    let doc = Document::open(&bytes)
        .map_err(|e| Rejected::Failed(format!("读不了 v{version} 的 Word，没法核对改动：{e}")))?;
    let fp = readback::fingerprint(&doc, cancel)
        .map_err(|_| {
            if cancel.is_cancelled() {
                Rejected::Failed("排版已取消。".into())
            } else {
                Rejected::Failed(format!("算不出 v{version} 的内容指纹。"))
            }
        })?
        .value;
    if fp == entry.fingerprint {
        if let Some(slot) = record.get_mut(version) {
            slot.sha256 = file_sha;
        }
        save_record(dir, &record)?;
        return Ok(());
    }
    if entry.read_back.as_deref() == Some(fp.as_str()) {
        return Ok(());
    }
    Err(Rejected::Edited(version))
}
