//! 报告留底（`.pith/pristine/`）、版本记录（`.pith/record.json`）与动手前核对。

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use engine_word::{Cancel, Document, readback};
use serde::{Deserialize, Serialize};
use zotero_import::util::sha256_hex;

use super::{Names, Rejected, same_name, select_version, split_version, version_files};
use crate::project::write::rename_new;

const PITH_DIR: &str = ".pith";
const PRISTINE_DIR: &str = "pristine";
const RECORD_FILE: &str = "record.json";
/// 相对报告文件夹
pub(super) const PATH: &str = ".pith/record.json";
/// 提交稿每一版排版时读进来的各章原文：`v<N>/<章的相对路径>`，开送检轮次时取（`round.rs`）
const SENT_DIR: &str = "sent";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Record {
    #[serde(default)]
    pub(super) versions: Vec<VersionRecord>,
    /// 撤销过的排版里最大的版本号，号码照旧不再用
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(super) retired: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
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
    pub(super) same_as: Option<String>,
    pub(super) fingerprint: String,
    pub(super) template: String,
    pub(super) base: Option<String>,
    pub(super) base_version: Option<u32>,
    pub(super) chapters: BTreeMap<String, String>,
    /// 各章照大纲的先后，不含大纲和参考文献；早先排的没有
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) order: Vec<String>,
    #[serde(default)]
    pub(super) chapter_ranges: Vec<ChapterRange>,
    pub(super) typeset_at: String,
    #[serde(default)]
    pub(super) read_back: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) reading: Option<Reading>,
    /// 另存稿首次读回时借的留底文件名
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pristine_from: Option<String>,
    /// 排这一版时用的数据；大纲没写「数据」的和 3.7.0 以前的没有
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) data: Option<DataRecord>,
    /// 排这一版时用的图：稿子里写的路径 → SHA-256。3.7.3 以前的没有
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pictures: Option<BTreeMap<String, String>>,
    /// 这次排版那条 Studio 日志的编号，撤销时对一下。3.7.0 以前的、从留底补出来的、另存的没有
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) log: Option<String>,
}

/// 一版 Word 是按哪份 `metrics.json` 填的
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct DataRecord {
    /// 大纲里写的路径
    pub(super) path: String,
    pub(super) sha256: String,
    /// `键` 或 `键|值` → 填出来的样子
    #[serde(default)]
    pub(super) filled: BTreeMap<String, String>,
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

    /// 另存稿是从哪一版来的。早先的没记借了哪份，记录是从原稿那版抄的，排版时刻一样
    pub(super) fn source(&self, entry: &VersionRecord) -> Option<u64> {
        match &entry.pristine_from {
            Some(file) => split_version(Path::new(file)).map(|(_, version)| version),
            None => self.versions.iter()
                .find(|other| other.version < entry.version && !entry.typeset_at.is_empty() && other.typeset_at == entry.typeset_at)
                .map(|other| other.version),
        }
    }

    /// 这一版照哪份留底比：另存的是原稿那份，不管有没有记下来
    fn pristine_file<'a>(&'a self, entry: &'a VersionRecord) -> &'a str {
        entry.pristine_from.as_deref()
            .or_else(|| self.source(entry).and_then(|version| self.get(version)).map(|from| from.file.as_str()))
            .unwrap_or(&entry.file)
    }

    /// 这一版是 Pith 自己排的，留底丢了也不借别版的
    fn typeset_here(&self, entry: &VersionRecord) -> bool {
        !entry.typeset_at.is_empty() && self.source(entry).is_none()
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

/// 留底在不在，不读它：带图的长报告一份几十 MB
fn has_pristine(dir: &Path, filename: &str) -> Result<bool, Rejected> {
    let Some(pristine) = pristine_dir(dir)? else { return Ok(false) };
    match pristine.join(filename).symlink_metadata() {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(Rejected::Failed("原样副本须为实际文件。".into())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Rejected::Failed("读不了原样副本。".into())),
    }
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
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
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
    match serde_json::from_slice::<Record>(&bytes) {
        Ok(mut record) => {
            for entry in &mut record.versions {
                if entry.fingerprint.starts_with(FINGERPRINT_PREFIX) {
                    continue;
                }
                let file = entry.pristine_from.as_deref().unwrap_or(&entry.file);
                if file.contains(['/', '\\']) || file == "." || file == ".." {
                    continue;
                }
                if let Some(bytes) = read_pristine(dir, file)? {
                    entry.fingerprint = fingerprint(&bytes, &Cancel::default())?;
                    entry.read_back = None;
                    entry.reading = None;
                }
            }
            Ok(Some(record))
        },
        Err(_) => {
            // 原子换上去：旁边那份是链接时只换掉这个名字，不写进它指的文件
            let _ = write_atomic(&pith, &path.with_extension("json.bad"), "record-bad", &bytes);
            Ok(None)
        }
    }
}

/// 核对用的读法：只读，坏记录不改名、不补指纹、不建任何文件（对照 [`load`]）
pub(super) fn peek(dir: &Path) -> Result<Option<Record>, &'static str> {
    let pith = dir.join(PITH_DIR);
    let path = pith.join(RECORD_FILE);
    for (path, file) in [(&pith, false), (&path, true)] {
        match fs::symlink_metadata(path) {
            Ok(meta) if if file { meta.is_file() } else { meta.is_dir() } => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            _ => return Err("版本记录读不了"),
        }
    }
    let bytes = fs::read(&path).map_err(|_| "版本记录读不了")?;
    serde_json::from_slice(&bytes).map(Some).map_err(|_| "版本记录坏了")
}

pub(super) fn save_record(dir: &Path, record: &Record) -> Result<(), Rejected> {
    let pith = dir.join(PITH_DIR);
    ensure_real_dir(&pith).map_err(|_| Rejected::Failed("建不了 .pith 文件夹。".into()))?;
    let json = serde_json::to_vec_pretty(record)
        .map_err(|_| Rejected::Failed("生成不了报告记录。".into()))?;
    write_atomic(&pith, &pith.join(RECORD_FILE), "record", &json)
}

pub(super) fn next_version(dir: &Path, name: &str, record: &Record) -> Result<u64, Rejected> {
    let names = Names { name, record };
    let scan = |dir: &Path| -> Result<u64, Rejected> {
        let read = || -> io::Result<_> {
            let mut max = 0;
            for entry in fs::read_dir(dir)? {
                if let Some(version) = names.number(&entry?.path()) {
                    max = max.max(version);
                }
            }
            Ok(max)
        };
        read().map_err(|_| Rejected::Failed("读不了报告版本。".into()))
    };
    let mut max = scan(dir)?.max(record.retired);
    if let Some(pristine) = pristine_dir(dir)? {
        max = max.max(scan(&pristine)?);
    }
    for entry in &record.versions {
        if split_version(Path::new(&entry.file)).is_some_and(|(_, version)| version == entry.version)
            && !entry.file.contains(['/', '\\'])
        {
            max = max.max(entry.version);
        }
    }
    max.checked_add(1).ok_or_else(|| Rejected::Failed("报告版本号已用尽。".into()))
}

/// 第 `version` 版各章的原文留在哪
pub(super) fn sent_dir(dir: &Path, version: u64) -> PathBuf {
    dir.join(PITH_DIR).join(SENT_DIR).join(format!("v{version}"))
}

fn remove_tree(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// 整个文件夹拼好再改名上去。调用方拿着报告锁、版号是新的：同名的、暂存都是上次断在半路的
fn keep_texts(dir: &Path, version: u64, texts: &BTreeMap<String, String>) -> io::Result<()> {
    let target = sent_dir(dir, version);
    let sent = dir.join(PITH_DIR).join(SENT_DIR);
    ensure_real_dir(&sent)?;
    let stage = sent.join(".stage");
    remove_tree(&stage)?;
    remove_tree(&target)?;
    let result = (|| {
        fs::create_dir(&stage)?;
        for (file, text) in texts {
            let path = stage.join(file);
            fs::create_dir_all(path.parent().unwrap_or(&stage))?;
            let mut out = fs::File::create_new(&path)?;
            out.write_all(text.as_bytes())?;
            out.sync_all()?;
        }
        rename_new(&stage, &target)
    })();
    if result.is_err() {
        let _ = remove_tree(&stage);
    }
    result
}

/// 中间隔着软链接的不是我们建的，不动
fn drop_texts(dir: &Path, version: u64) -> io::Result<()> {
    let sent = dir.join(PITH_DIR).join(SENT_DIR);
    if ![&dir.join(PITH_DIR), &sent].into_iter().all(|path| path.symlink_metadata().is_ok_and(|meta| meta.is_dir())) {
        return Ok(());
    }
    remove_tree(&sent_dir(dir, version))?;
    // 空了才删得掉
    let _ = fs::remove_dir(sent);
    Ok(())
}

/// 先存独立留底和记录，再发布外层 Word。`sent`：提交稿这一版各章的原文，一起留。调用方持有报告锁。
pub(super) fn publish(
    dir: &Path, bytes: &[u8], record: &Record, entry: VersionRecord, sent: Option<&BTreeMap<String, String>>, cancel: &Cancel,
) -> Result<(), Rejected> {
    let version = entry.version;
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
        file.write_all(bytes).and_then(|()| file.sync_all()).map_err(failed)?;
        if cancel.is_cancelled() {
            return Err(Rejected::Failed("排版已取消。".into()));
        }
        // 留底先写临时名、落盘，再硬链接成正式名（已有同名的不盖）：断电也不会留下半份留底
        let copy_stage = pristine.join(format!(".pith-pristine-{id}.tmp"));
        let staged = (|| {
            let mut copy = OpenOptions::new().write(true).create_new(true).open(&copy_stage)?;
            copy.write_all(bytes)?;
            copy.sync_all()?;
            fs::hard_link(&copy_stage, &backup)
        })();
        let _ = fs::remove_file(&copy_stage);
        staged.map_err(|_| Rejected::Failed("写不了报告留底。".into()))?;
        let mut kept = false;
        let result = (|| {
            if let Some(texts) = sent {
                keep_texts(dir, version, texts).map_err(|_| Rejected::Failed("留不下这一版的章节原文。".into()))?;
                kept = true;
            }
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
            if kept {
                let _ = drop_texts(dir, version);
            }
        }
        result
    })();
    let _ = fs::remove_file(&stage);
    result
}

impl VersionRecord {
    pub(super) fn recover(version: u64, file: &str, pristine: &[u8], cancel: &Cancel) -> Result<Self, Rejected> {
        Ok(Self { sha256: sha256_hex(pristine), fingerprint: fingerprint(pristine, cancel)?, ..Self::blank(version, file) })
    }

    /// 只知道版号和文件名
    fn blank(version: u64, file: &str) -> Self {
        Self {
            version, file: file.into(), sha256: String::new(), same_as: None, fingerprint: String::new(),
            template: String::new(), base: None, base_version: None,
            chapters: BTreeMap::new(), order: Vec::new(), chapter_ranges: Vec::new(), typeset_at: String::new(),
            read_back: None, reading: None, pristine_from: None, data: None, pictures: None, log: None,
        }
    }
}

pub(super) const FINGERPRINT_PREFIX: &str = "wfp3:";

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

/// `file`（第 `version` 版）是从哪份留底来的：（版本号, 文件名）。先找同名更低的，再找别的名字同号的、更低的；
/// 几份同样像、又分不出哪份登记过，就退回
fn lower_pristine(dir: &Path, names: Names<'_>, version: u64, file: &str) -> Result<Option<(u64, String)>, Rejected> {
    let Some(pristine) = pristine_dir(dir)? else { return Ok(None) };
    let own = split_version(Path::new(file)).map(|(name, _)| name);
    let read = || -> io::Result<_> {
        let mut found = Vec::new();
        for entry in fs::read_dir(&pristine)? {
            let entry = entry?;
            let path = entry.path();
            let same = split_version(&path).zip(own).is_some_and(|((name, _), own)| same_name(name, own));
            if let Some(v) = names.number(&path).filter(|&v| v < version || v == version && !same)
                && entry.file_type()?.is_file()
                && let Some(file) = path.file_name().and_then(|s| s.to_str())
            {
                found.push(((same, v, names.recorded(v, &path)), file.to_string()));
            }
        }
        Ok(found)
    };
    let mut found = read().map_err(|_| Rejected::Failed("读不了报告留底。".into()))?;
    found.sort();
    let best = found.pop();
    if let (Some((a, one)), Some((b, other))) = (&best, found.last())
        && a == b
    {
        return Err(Rejected::Refused(format!("{file} 的原稿可能是 {other}，也可能是 {one}，定不了；改成原稿的名字、更高的版号再来。")));
    }
    Ok(best.map(|((_, v, _), file)| (v, file)))
}

/// 一份成品 Word 是从哪来的
pub(super) struct Origin {
    pub(super) entry: VersionRecord,
    /// 当原样的留底；登记过、留底丢了的没有，要用它的（读回）自己退回
    pub(super) pristine: Option<Vec<u8>>,
    /// 留底是借哪一版的
    pub(super) lower: Option<u64>,
}

/// 登记的另存稿借的是哪一版
fn saved_from(file: &str, version: u64, filename: &str) -> Result<u64, Rejected> {
    split_version(Path::new(file)).map(|(_, v)| v)
        .filter(|&v| (v < version || v == version && !same_name(file, filename)) && !file.contains(['/', '\\']))
        .ok_or_else(|| Rejected::Failed("另存稿的留底记录有误。".into()))
}

/// 同 [`origin`]，只要记录：`pristine` 多半是空的，登记过的、有自己留底的都不读留底。没登记的，散列和指纹也是空的
pub(super) fn entry(
    dir: &Path, name: &str, version: u64, filename: &str, record: &Record, cancel: &Cancel,
) -> Result<Option<Origin>, Rejected> {
    let known = record.get(version).filter(|entry| same_name(&entry.file, filename));
    if let Some(entry) = known
        && let Some(file) = &entry.pristine_from
    {
        return Ok(Some(Origin { entry: entry.clone(), pristine: None, lower: Some(saved_from(file, version, filename)?) }));
    }
    if has_pristine(dir, filename)? {
        let entry = known.cloned().unwrap_or_else(|| VersionRecord::blank(version, filename));
        return Ok(Some(Origin { entry, pristine: None, lower: None }));
    }
    origin(dir, name, version, filename, record, cancel)
}

/// 认第 `version` 版 `filename` 的记录和原样：读回、排版前核对、开轮、比旧数据都照这一处。先后是：登记过借谁的、
/// 自己排的（留底丢了也认自己的记录）、没登记的另存稿。早先排的旧稿（没登记，也没有别版的记录）是 `None`
pub(super) fn origin(
    dir: &Path, name: &str, version: u64, filename: &str, record: &Record, cancel: &Cancel,
) -> Result<Option<Origin>, Rejected> {
    let known = record.get(version).filter(|entry| same_name(&entry.file, filename));
    // 另存稿固定用首次认定的留底
    if let Some(entry) = known
        && let Some(file) = &entry.pristine_from
    {
        let lower = saved_from(file, version, filename)?;
        return Ok(Some(Origin { entry: entry.clone(), pristine: read_pristine(dir, file)?, lower: Some(lower) }));
    }
    if let Some(pristine) = read_pristine(dir, filename)? {
        let entry = known.cloned().map_or_else(|| VersionRecord::recover(version, filename, &pristine, cancel), Ok)?;
        return Ok(Some(Origin { entry, pristine: Some(pristine), lower: None }));
    }
    let source = match known.filter(|entry| record.typeset_here(entry)) {
        // 早先登记的另存稿，原稿那条记录后来被重排的换掉了，看着像自己排的：散列就是借来那份的。
        // 光看散列不行：内容没变，前后两版排出来一字节不差。章节、时间都用它自己记的，原稿的已经没了
        Some(entry) => borrowed(dir, name, version, filename, record, cancel).ok().flatten().filter(|(copy, pristine, lower)| {
            sha256_hex(pristine) == entry.sha256
                && record.get(*lower).is_some_and(|there| copy.pristine_from.as_ref().is_some_and(|file| !same_name(file, &there.file)))
        }).map(|(copy, pristine, lower)| (VersionRecord { pristine_from: copy.pristine_from, ..entry.clone() }, pristine, lower)),
        None => borrowed(dir, name, version, filename, record, cancel)?,
    };
    if let Some((entry, pristine, lower)) = source
        && match known {
            // 看得出是从哪版另存的，只借那一版的
            Some(entry) => record.source(entry).is_none_or(|from| from == lower),
            None => !skips(dir, record, version, filename, lower)?,
        }
    {
        return Ok(Some(Origin { entry, pristine: Some(pristine), lower: Some(lower) }));
    }
    if let Some(entry) = known {
        return Ok(Some(Origin { entry: entry.clone(), pristine: None, lower: record.source(entry) }));
    }
    // 登记过不高于它的版本，就不是没有记录的旧稿，是留底丢了的另存稿：和登记过的哪版一字不差才认，别的说不准
    let mut sources = record.versions.iter().rev().filter(|entry| entry.version <= version).peekable();
    if sources.peek().is_none() {
        return Ok(None);
    }
    let file_sha = sha256_hex(&fs::read(dir.join(filename)).map_err(|_| Rejected::Failed(format!("读不了 v{version} 的 Word 文件。")))?);
    let source = sources.find(|entry| untouched(entry, None, &file_sha) || entry.read_back.as_ref() == Some(&file_sha))
        .ok_or_else(|| Rejected::Refused(format!(
            "{filename} 没有排版记录，原稿的留底也不在了，看不出站主改没改过。改过的先写进 Markdown，再请站主挪走这份。",
        )))?;
    let entry = VersionRecord {
        version, file: filename.into(), reading: None, log: None,
        pristine_from: Some(record.pristine_file(source).into()),
        ..source.clone()
    };
    // 照着另存稿又另存的，章节留在最早那版名下
    Ok(Some(Origin { entry, pristine: None, lower: Some(record.source(source).unwrap_or(source.version)) }))
}

/// 借的那版和这份另存稿中间，还有登记过、留底却丢了的一版：多半是从那版另存的，借更早的会把两版的差别当成站主改的
fn skips(dir: &Path, record: &Record, version: u64, filename: &str, lower: u64) -> Result<bool, Rejected> {
    let nearest = record.versions.iter()
        .filter(|entry| entry.version > lower && entry.version <= version && !same_name(&entry.file, filename))
        .max_by_key(|entry| entry.version);
    let Some(entry) = nearest else { return Ok(false) };
    Ok(read_pristine(dir, record.pristine_file(entry))?.is_none())
}

/// 这一版没有留底、别的有（站主另存为、手放的更高版号）：借 [`lower_pristine`] 那一版的留底和章节段号当原样，
/// 交回（这一版的记录, 借来的留底, 借的哪一版）。没得借交回 `None`
fn borrowed(
    dir: &Path, name: &str, version: u64, filename: &str, record: &Record, cancel: &Cancel,
) -> Result<Option<(VersionRecord, Vec<u8>, u64)>, Rejected> {
    let Some((lower, lower_file)) = lower_pristine(dir, Names { name, record }, version, filename)? else { return Ok(None) };
    let Some(bytes) = read_pristine(dir, &lower_file)? else { return Ok(None) };
    let mut entry = match record.get(lower).filter(|entry| same_name(&entry.file, &lower_file)) {
        Some(entry) => entry.clone(),
        None => VersionRecord::recover(lower, &lower_file, &bytes, cancel)?,
    };
    entry.version = version;
    entry.file = filename.into();
    entry.sha256 = sha256_hex(&bytes);
    entry.same_as = None;
    // 旧记录没有留底文件名。只在基准一致时保留读回状态，章节段号从同一份留底取。
    let previous = record.get(version).filter(|old| same_name(&old.file, filename) && old.fingerprint == entry.fingerprint);
    entry.read_back = previous.and_then(|old| old.read_back.clone());
    entry.reading = previous.and_then(|old| old.reading.clone());
    entry.pristine_from = Some(lower_file);
    entry.log = None;
    Ok(Some((entry, bytes, lower)))
}

/// 照散列看，Word 还是排出来那份，或早先认过内容没变
pub(super) fn untouched(entry: &VersionRecord, original: Option<&[u8]>, file_sha: &str) -> bool {
    original.is_some_and(|b| sha256_hex(b) == file_sha)
        || original.is_none() && file_sha == entry.sha256
        || entry.same_as.as_deref() == Some(file_sha)
}

/// 只动了排版、内容和留底一样。指纹不含列宽、图片尺寸等排版改动，用读回结果逐项判断。
pub(super) fn same_content(original: &[u8], file: &[u8], cancel: &Cancel) -> bool {
    let (Ok(original), Ok(file)) = (Document::open(original), Document::open(file)) else { return false };
    readback::run(&original, &file, &Default::default(), cancel).is_ok_and(|r| r.same_content)
}

pub(super) fn check_before_typeset(
    dir: &Path, name: &str, record: &mut Record, cancel: &Cancel,
) -> Result<(), Rejected> {
    let names = Names { name, record };
    for version in names.latest(&version_files(dir, names)?) {
        check_version(dir, name, version, record, cancel)?;
    }
    Ok(())
}

fn check_version(dir: &Path, name: &str, version: u64, record: &mut Record, cancel: &Cancel) -> Result<(), Rejected> {
    let Some((version, path)) = select_version(dir, Names { name, record }, Some(version))? else {
        return Ok(());
    };
    if crate::chat::opened::open_in_office(&path) {
        return Err(Rejected::Locked(version));
    }
    let filename = path.file_name().and_then(|s| s.to_str()).ok_or(Rejected::Invalid)?;
    let Some(Origin { entry, pristine: original, .. }) = origin(dir, name, version, filename, record, cancel)? else { return Ok(()) };
    record.upsert(entry);
    let entry = record.get_mut(version).unwrap();
    let bytes = fs::read(&path)
        .map_err(|_| Rejected::Failed(format!("读不了 v{version} 的 Word 文件。")))?;
    let file_sha = sha256_hex(&bytes);
    if untouched(entry, original.as_deref(), &file_sha) {
        return Ok(());
    }
    if entry.read_back.as_deref() == Some(file_sha.as_str()) {
        return Ok(());
    }
    if original.is_some_and(|original| same_content(&original, &bytes, cancel)) {
        entry.same_as = Some(file_sha.clone());
        entry.sha256 = file_sha;
        return Ok(());
    }
    if cancel.is_cancelled() { return Err(Rejected::Failed("排版已取消。".into())); }
    Err(Rejected::Edited(version))
}

/// 撤掉第 `version` 版的排版：Word 还是排出来那份（和留底同一个 SHA-256）才挪进废纸篓，
/// 仍被另存稿借用的留底和章段记录留着。版号记成用过的。调用方持有报告锁
pub(super) fn retire(data: &Path, dir: &Path, filename: &str, version: u64) -> Result<bool, String> {
    let said = |e: Rejected| match e {
        Rejected::Failed(m) | Rejected::Refused(m) => m,
        _ => "读不了报告留底。".into(),
    };
    let kept = read_pristine(dir, filename).map_err(said)?
        .ok_or_else(|| format!("v{version} 的留底不在了，撤不了。"))?;
    let target = dir.join(filename);
    match target.symlink_metadata() {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(format!("v{version} 的 Word 不是实际文件，撤不了。")),
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(format!("v{version} 的 Word 已经不在了。")),
        Err(_) => return Err(format!("读不了 v{version} 的 Word 文件。")),
    }
    let bytes = fs::read(&target).map_err(|_| format!("读不了 v{version} 的 Word 文件。"))?;
    let pristine_sha = sha256_hex(&kept);
    if sha256_hex(&bytes) != pristine_sha {
        return Ok(false);
    }
    // 先记下版号用过，再挪文件；挪不进废纸篓就把记录改回原样（Word 还在，读回状态和章段号不能丢）
    let record_path = dir.join(PITH_DIR).join(RECORD_FILE);
    let before = match fs::read(&record_path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(_) => return Err("读不了报告记录。".into()),
    };
    let mut record = load(dir).map_err(said)?.unwrap_or_default();
    let name = dir.file_name().and_then(|s| s.to_str()).ok_or("报告文件夹名有误。")?;
    let fingerprint = record.get(version).map(|entry| entry.fingerprint.clone());
    let mut borrowed = false;
    let known = record.clone();
    let names = Names { name, record: &known };
    for entry in &mut record.versions {
        if entry.pristine_from.as_deref().is_some_and(|file| same_name(file, filename)) {
            borrowed = true;
        } else if entry.pristine_from.is_none()
            && !known.typeset_here(entry)
            && entry.version > version
            && !entry.file.contains(['/', '\\'])
            && names.number(Path::new(&entry.file)) == Some(entry.version)
            && (entry.reading.as_ref().is_some_and(|r| r.original_sha == pristine_sha)
                || (fingerprint.as_ref() == Some(&entry.fingerprint)
                    && lower_pristine(dir, names, entry.version, &entry.file).map_err(said)?.is_some_and(|(_, file)| same_name(&file, filename))))
            && read_pristine(dir, &entry.file).map_err(said)?.is_none()
        {
            entry.pristine_from = Some(filename.into());
            borrowed = true;
        }
    }
    // 没登记的另存稿也可能靠这份
    for (v, path) in version_files(dir, names).map_err(said)? {
        let Some(file) = path.file_name().and_then(|s| s.to_str()) else { continue };
        borrowed = borrowed || (v > version || v == version && !same_name(file, filename)) && !names.recorded(v, &path) && read_pristine(dir, file).map_err(said)?.is_none()
            && lower_pristine(dir, names, v, file).map_err(said)?.is_some_and(|(_, file)| same_name(&file, filename));
    }
    if !borrowed {
        record.versions.retain(|entry| entry.version != version);
    }
    record.retired = record.retired.max(version);
    save_record(dir, &record).map_err(said)?;
    if let Err(e) = crate::originals::Trash::for_data(data).put(&target) {
        let back = match &before {
            Some(bytes) => write_atomic(&dir.join(PITH_DIR), &record_path, "record", bytes).map_err(said),
            None => fs::remove_file(&record_path).map_err(|e| e.to_string()),
        };
        return Err(match back {
            Ok(()) => e,
            Err(b) => format!("{e}；报告记录也没改回（{b}）"),
        });
    }
    if !borrowed {
        let backup = dir.join(PITH_DIR).join(PRISTINE_DIR).join(filename);
        fs::remove_file(backup).and_then(|()| drop_texts(dir, version)).map_err(|e| format!("Word 已挪进废纸篓，留底没删掉：{e}"))?;
    }
    Ok(true)
}
