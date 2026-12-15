//! 报告留底（`.pith/pristine/`）、版本记录（`.pith/record.json`）与动手前核对。

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use engine_word::{Cancel, Document, readback};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Rejected, newest, version_number};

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) reading: Option<Reading>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Reading {
    pub(super) original_sha: String,
    pub(super) user_sha: String,
    pub(super) next: Vec<readback::Cursor>,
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

fn real_directory(path: &Path) -> Result<bool, Rejected> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(Rejected::Failed("报告留底目录须为实际文件夹。".into())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Rejected::Failed("读不了报告留底目录。".into())),
    }
}

fn pristine_dir(dir: &Path) -> Result<Option<PathBuf>, Rejected> {
    let pith = dir.join(PITH_DIR);
    let pristine = pith.join(PRISTINE_DIR);
    Ok((real_directory(&pith)? && real_directory(&pristine)?).then_some(pristine))
}

pub(super) fn read_pristine(dir: &Path, filename: &str) -> Result<Option<Vec<u8>>, Rejected> {
    let Some(pristine) = pristine_dir(dir)? else { return Ok(None) };
    let path = pristine.join(filename);
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => fs::read(path).map(Some)
            .map_err(|_| Rejected::Failed("读不了原样副本。".into())),
        Ok(_) => Err(Rejected::Failed("原样副本须为实际文件。".into())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Rejected::Failed("读不了原样副本。".into())),
    }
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
    let bytes = fs::read(&path).map_err(|_| Rejected::Failed("读不了报告记录。".into()))?;
    // 记录截断时，用仍在的留底恢复各版核对；坏的那份先另存一份，下次发布会覆盖它
    match serde_json::from_slice(&bytes) {
        Ok(record) => Ok(Some(record)),
        Err(_) => {
            let _ = fs::write(path.with_extension("json.bad"), &bytes);
            Ok(None)
        }
    }
}

pub(super) fn save_record(dir: &Path, record: &Record) -> Result<(), Rejected> {
    let pith = dir.join(PITH_DIR);
    ensure_real_dir(&pith).map_err(|_| Rejected::Failed("建不了 .pith 文件夹。".into()))?;
    let json = serde_json::to_vec_pretty(record)
        .map_err(|_| Rejected::Failed("生成不了报告记录。".into()))?;
    write_atomic(&pith, &pith.join(RECORD_FILE), "record", &json)
}

pub(super) fn next_version(dir: &Path, name: &str, record: &Record) -> Result<u64, Rejected> {
    let scan = |dir: &Path| -> Result<u64, Rejected> {
        let read = || -> io::Result<_> {
            let mut max = 0;
            for entry in fs::read_dir(dir)? {
                if let Some(version) = version_number(&entry?.path(), name) {
                    max = max.max(version);
                }
            }
            Ok(max)
        };
        read().map_err(|_| Rejected::Failed("读不了报告版本。".into()))
    };
    let mut max = scan(dir)?;
    if let Some(pristine) = pristine_dir(dir)? {
        max = max.max(scan(&pristine)?);
    }
    for entry in &record.versions {
        if version_number(Path::new(&entry.file), name) == Some(entry.version)
            && !entry.file.contains(['/', '\\'])
        {
            max = max.max(entry.version);
        }
    }
    max.checked_add(1).ok_or_else(|| Rejected::Failed("报告版本号已用尽。".into()))
}

/// 先存独立留底和记录，再发布外层 Word。调用方持有 Studio 写锁。
pub(super) fn publish(
    dir: &Path, bytes: &[u8], record: &Record, entry: VersionRecord, cancel: &Cancel,
) -> Result<(), Rejected> {
    let pith = dir.join(PITH_DIR);
    let pristine = pith.join(PRISTINE_DIR);
    ensure_real_dir(&pith).map_err(|_| Rejected::Failed("建不了 .pith 文件夹。".into()))?;
    ensure_real_dir(&pristine).map_err(|_| Rejected::Failed("建不了留底文件夹。".into()))?;
    let filename = entry.file.clone();
    let backup = pristine.join(&filename);
    let target = dir.join(&filename);
    let id = crate::common::new_uid().map_err(Rejected::Failed)?;
    let stage = dir.join(format!(".pith-report-{id}.tmp"));
    let failed = |_| Rejected::Failed("存不了报告 Word。".into());
    let mut file = OpenOptions::new().write(true).create_new(true).open(&stage).map_err(failed)?;
    let result = (|| {
        file.write_all(bytes).map_err(failed)?;
        if cancel.is_cancelled() {
            return Err(Rejected::Failed("排版已取消。".into()));
        }
        let mut copy = OpenOptions::new().write(true).create_new(true).open(&backup)
            .map_err(|_| Rejected::Failed("建不了报告留底文件。".into()))?;
        let result = (|| {
            copy.write_all(bytes).map_err(|_| Rejected::Failed("写不了报告留底。".into()))?;
            let mut next = record.clone();
            next.upsert(entry);
            save_record(dir, &next)?;
            if let Err(e) = fs::hard_link(&stage, &target) {
                save_record(dir, record)?;
                return Err(failed(e));
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&backup);
        }
        result
    })();
    let _ = fs::remove_file(&stage);
    result
}

impl VersionRecord {
    pub(super) fn recover(version: u64, file: &str, pristine: &[u8], cancel: &Cancel) -> Result<Self, Rejected> {
        Ok(Self {
            version, file: file.into(), sha256: sha256_hex(pristine),
            fingerprint: fingerprint(pristine, cancel)?,
            template: String::new(), base: None, base_version: None,
            chapters: BTreeMap::new(), chapter_ranges: Vec::new(), typeset_at: String::new(),
            read_back: None, reading: None,
        })
    }
}

fn fingerprint(bytes: &[u8], cancel: &Cancel) -> Result<String, Rejected> {
    let doc = Document::open(bytes)
        .map_err(|e| Rejected::Failed(format!("读不了报告 Word：{e}")))?;
    readback::fingerprint(&doc, cancel).map(|fp| fp.value)
        .map_err(|_| Rejected::Failed(if cancel.is_cancelled() {
            "排版已取消。".into()
        } else {
            "算不出报告内容指纹。".into()
        }))
}

pub(super) fn check_before_typeset(
    dir: &Path, name: &str, record: &mut Record, cancel: &Cancel,
) -> Result<(), Rejected> {
    let Some((version, path)) = newest(dir, name)? else {
        return Ok(());
    };
    if crate::chat::opened::open_in_word(&path) {
        return Err(Rejected::Locked(version));
    }
    let filename = path.file_name().and_then(|s| s.to_str()).ok_or(Rejected::Invalid)?;
    if !record.get(version).is_some_and(|entry| entry.file == filename) {
        let Some(pristine) = read_pristine(dir, filename)? else { return Ok(()) };
        record.upsert(VersionRecord::recover(version, filename, &pristine, cancel)?);
    }
    let entry = record.get_mut(version).unwrap();
    let bytes = fs::read(&path)
        .map_err(|_| Rejected::Failed(format!("读不了 v{version} 的 Word 文件。")))?;
    let file_sha = sha256_hex(&bytes);
    if file_sha == entry.sha256 {
        return Ok(());
    }
    let fp = fingerprint(&bytes, cancel)?;
    if fp == entry.fingerprint {
        entry.sha256 = file_sha;
        return Ok(());
    }
    if entry.read_back.as_deref() == Some(fp.as_str()) {
        return Ok(());
    }
    Err(Rejected::Edited(version))
}
