//! 记录、留底和日志提交。
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::os::unix::fs::MetadataExt;

use engine_core::Cancel;
use serde::{Deserialize, Serialize};

use crate::{Studio, notes::{self, LogEntry, WriteGuard}, project::undo::{self, Change, Folder, Round, Undone}};

use super::*;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Record {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub rename_log: Option<LogEntry>,
    #[serde(default)]
    pub renaming: Option<(String, String)>,
    #[serde(default)]
    pub previous_names: Vec<String>,
    #[serde(default)]
    pub index_from: Vec<String>,
    pub versions: Vec<Version>,
    pub retired: u64,
    pub revisions: u64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub draft: Option<Draft>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub pending: Option<Pending>,
    #[serde(default)]
    pub discarded: Vec<(String, Draft)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Version {
    pub version: u64,
    #[serde(default)]
    pub entry: Option<String>,
    pub file: String,
    pub pristine_sha: String,
    pub published_sha: Option<String>,
    pub missed_base: Option<u64>,
    pub same_as: Option<String>,
    pub fingerprint: String,
    pub template: String,
    pub base: Option<u64>,
    pub revision: Option<u64>,
    pub published_at: String,
    pub read_back: Option<String>,
    pub reading: Option<Reading>,
    pub pristine_from: Option<String>,
    pub adopted: bool,
    pub draft: Option<Draft>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Draft { pub current: Step, pub undo: Vec<Step> }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Step {
    pub revision: u64,
    pub sha: String,
    pub template: String,
    pub base: Option<Base>,
    pub entry: String,
    #[serde(default)]
    pub issued_name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Base { pub version: u64, pub sha: String, pub copy: String }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Reading {
    pub original_sha: String,
    pub user_sha: String,
    pub next: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Pending {
    pub entry: LogEntry,
    pub before: Box<Record>,
    pub publish: Option<u64>,
    #[serde(default)]
    pub stage: Option<String>,
    pub base_sha: Option<String>,
}

impl Record {
    pub fn get(&self, version: u64) -> Option<&Version> {
        self.versions.iter().find(|e| e.version == version)
    }

    pub fn get_mut(&mut self, version: u64) -> Option<&mut Version> {
        self.versions.iter_mut().find(|e| e.version == version)
    }

    pub fn upsert(&mut self, version: Version) {
        self.versions.retain(|v| v.version != version.version);
        self.versions.push(version);
        self.versions.sort_by_key(|v| v.version);
    }
}

/// 改名后第一次用这个修订写，先请调用方核对稿件。
pub(super) fn check_draft_name(state: &DeckState, name: &str, record: &mut Record, revision: u64) -> Result<(), Rejected> {
    if record.draft.as_ref().is_none_or(|d| d.current.revision != revision) {
        return Err(stale(name, record.draft.as_ref()));
    }
    let d = record.draft.as_mut().unwrap();
    if let Some(old) = d.current.issued_name.as_ref().filter(|old| !old.nfc().eq(name.nfc())) {
        let base = d.current.base.as_ref().map_or("无底稿".into(), |b| format!("底稿 v{}", b.version));
        let message = format!("这份稿原来叫 {old}，现在的草稿引用是 `{}`（{base}）。确认要动的是这一份，再用它来一次。",
            canonical_ref(name, Kind::Draft(revision)));
        d.current.issued_name = Some(name.into());
        state.check()?;
        save(&state.dir, record)?;
        return Err(Rejected::Stale(message));
    }
    Ok(())
}

impl Version {
    pub fn from_bytes(version: u64, file: &str, bytes: &[u8], cancel: &Cancel) -> Result<Self, Rejected> {
        Ok(Self { version, entry: None, file: file.into(), pristine_sha: sha(bytes), published_sha: None, missed_base: None, same_as: None,
            fingerprint: gate::fingerprint(bytes, cancel)?, template: String::new(), base: None, revision: None,
            published_at: String::new(), read_back: None, reading: None, pristine_from: None, adopted: false, draft: None })
    }
}

pub(super) fn draft_path(dir: &Path, rev: u64) -> PathBuf {
    dir.join(".pith/draft").join(format!("r{rev}.pptx"))
}

pub(super) fn internal(dir: &Path, sub: &str, create: bool) -> Result<PathBuf, Rejected> {
    let pith = dir.join(".pith");
    real_dir(&pith, create)?;
    let path = pith.join(sub);
    real_dir(&path, create)?;
    Ok(path)
}

pub(super) fn load_raw(dir: &Path) -> Result<Option<Record>, Rejected> {
    let pith = dir.join(".pith");
    if !real_dir(&pith, false)? { return Ok(None); }
    for sub in ["draft", "pristine", "text"] { real_dir(&pith.join(sub), false)?; }
    let bytes = read_file(&pith.join("record.json"))?;
    if bytes.is_none() && revision_max(&pith.join("draft"))? > 0 {
        return Err(Rejected::Failed("草稿记录坏了：记录不在。".into()));
    }
    bytes.map(|bytes| {
        let mut record: Record = serde_json::from_slice(&bytes).map_err(|e| Rejected::Failed(format!("草稿记录坏了：{e}")))?;
        let name = dir.file_name().and_then(|s| s.to_str()).ok_or(Rejected::Invalid)?;
        if record.name.is_none() {
            record.name = record.versions.first().and_then(|v| version_name(&v.file)).map(str::to_string)
                .or_else(|| record.pending.as_ref().and_then(|p| split_ref(&p.entry.path).ok()).map(|(n, _)| n.to_string()));
        }
        validate(&record, record.name.as_deref().unwrap_or(name))?;
        Ok(record)
    }).transpose()
}

fn validate(record: &Record, name: &str) -> Result<(), Rejected> {
    let leaf = |s: &str| !s.is_empty() && !s.contains(['/', '\\', '\0']) && s != "." && s != "..";
    let valid_version = |s: &str| leaf(s) && version_number(name, s).is_some();
    let drafts = record.draft.iter().chain(record.versions.iter().filter_map(|v| v.draft.as_ref()))
        .chain(record.discarded.iter().map(|(_, d)| d));
    if !valid_name(name) || record.previous_names.iter().chain(&record.index_from).any(|n| !valid_name(n))
        || record.renaming.as_ref().is_some_and(|(from, to)| from != name || !valid_name(to))
        || record.name.as_ref().is_some_and(|n| normalized(n) != normalized(name))
        || record.versions.iter().any(|v| !valid_version(&v.file) || version_number(name, &v.file) != Some(v.version)
        || v.pristine_from.as_deref().is_some_and(|f| !valid_version(f)))
        || drafts.flat_map(|d| std::iter::once(&d.current).chain(&d.undo)).any(|s| {
            !leaf(&s.entry) || s.issued_name.as_ref().is_some_and(|n| !valid_name(n)) || s.base.as_ref().is_some_and(|b| !leaf(&b.copy)
                || b.copy.strip_suffix(".pptx").and_then(|s| number(s, "base-r")).is_none())
        })
    {
        return Err(Rejected::Failed("草稿记录坏了：文件路径有误。".into()));
    }
    if record.rename_log.as_ref().is_some_and(|e| !leaf(&e.id) || e.kind != "deck" || e.action != "rename"
        || e.path != format!("Decks/{name}") || e.round.is_some() || e.note.as_deref().is_some_and(|n| !valid_name(n)))
    {
        return Err(Rejected::Failed("草稿记录坏了：改名记录有误。".into()));
    }
    if let Some(p) = &record.pending {
        if p.before.pending.is_some() || !leaf(&p.entry.id)
            || p.entry.kind != "deck"
            || !split_ref(&p.entry.path).is_ok_and(|(folder, _)| normalized(folder) == normalized(name))
            || p.stage.as_ref().is_some_and(|s| !leaf(s) || !s.starts_with(".pith-") || !s.ends_with(".tmp"))
        {
            return Err(Rejected::Failed("草稿记录坏了：提交记录有误。".into()));
        }
        validate(&p.before, name)?;
    }
    Ok(())
}

pub(super) fn save(dir: &Path, record: &Record) -> Result<Vec<u8>, Rejected> {
    let pith = dir.join(".pith");
    real_dir(&pith, true)?;
    let bytes = serde_json::to_vec_pretty(record).map_err(|e| Rejected::Failed(e.to_string()))?;
    atomic(&pith.join("record.json"), &bytes)?;
    Ok(bytes)
}

fn revision_max(dir: &Path) -> Result<u64, Rejected> {
    let mut max = 0;
    if real_dir(dir, false)? {
        for e in fs::read_dir(dir)? {
            let file = e?.file_name().to_string_lossy().into_owned();
            if let Some(n) = file.strip_suffix(".pptx").and_then(|s| number(s, "r").or_else(|| number(s, "base-r"))) {
                max = max.max(n);
            }
        }
    }
    Ok(max)
}

pub(super) fn next_revision(dir: &Path, record: &Record) -> Result<u64, Rejected> {
    record.revisions.max(revision_max(&internal(dir, "draft", false)?)?)
        .checked_add(1).ok_or(Rejected::Invalid)
}

pub(super) fn next_version(dir: &Path, name: &str, record: &Record) -> Result<u64, Rejected> {
    let pristine = internal(dir, "pristine", false)?;
    let max = versions(dir, name)?.into_iter().chain(versions(&pristine, name)?)
        .map(|(v, _)| v).chain(record.versions.iter().map(|v| v.version)).max().unwrap_or(0);
    max.max(record.retired).checked_add(1).ok_or(Rejected::Invalid)
}

fn version_name(file: &str) -> Option<&str> {
    let (stem, _) = file.rsplit_once('.')?;
    let (name, _) = stem.rsplit_once('-')?;
    (valid_name(name) && version_number(name, file).is_some()).then_some(name)
}

pub(super) fn stored_name(studio: &Studio, dir: &Path, record: Option<&Record>) -> Result<Option<String>, Rejected> {
    if let Some(name) = record.and_then(|r| r.name.clone()) { return Ok(Some(name)); }
    let pristine = internal(dir, "pristine", false)?;
    let mut old: Option<String> = None;
    if real_dir(&pristine, false)? {
        for e in fs::read_dir(pristine)? {
            let file = e?.file_name();
            if let Some(name) = file.to_str().and_then(version_name) {
                if old.as_ref().is_some_and(|n| normalized(n) != normalized(name)) {
                    return Err(Rejected::Conflict("留底里有不同稿名，请站主核对。".into()));
                }
                old = Some(name.into());
            }
        }
    }
    if old.is_some() { return Ok(old); }
    // 旧格式的纯草稿只有日志知道稿名。
    if let Some(draft) = record.and_then(|r| r.draft.as_ref().or_else(|| r.discarded.last().map(|(_, d)| d))) {
        let entries = notes::log::entries(studio).map_err(Rejected::Failed)?;
        return Ok(entries.iter().rev().find(|e| e.id == draft.current.entry && e.kind == "deck")
            .and_then(|e| split_ref(&e.path).ok()).map(|(n, _)| n.to_string()));
    }
    Ok(None)
}

fn renamed_record(record: &mut Record, dir: &Path, old: &str, name: &str) -> Result<(), Rejected> {
    let renamed = |file: &str| version_number(old, file).map_or_else(|| file.to_string(), |v| format!("{name}-v{v}.pptx"));
    record.name = Some(name.into());
    if !record.previous_names.iter().any(|n| n == old) { record.previous_names.push(old.into()); }
    if !record.index_from.iter().any(|n| n == old) { record.index_from.push(old.into()); }
    record.renaming = None;
    for draft in record.draft.iter_mut().chain(record.versions.iter_mut().filter_map(|v| v.draft.as_mut()))
        .chain(record.discarded.iter_mut().map(|(_, d)| d))
    {
        for step in std::iter::once(&mut draft.current).chain(&mut draft.undo) {
            step.issued_name.get_or_insert_with(|| old.into());
        }
    }
    for v in &mut record.versions {
        v.file = renamed(&v.file);
        v.pristine_from = v.pristine_from.as_deref().map(renamed);
    }
    if let Some(pending) = &mut record.pending {
        let (_, file) = split_ref(&pending.entry.path)?;
        let path = format!("Decks/{name}/{}", renamed(file));
        if let Some(hash) = pending.entry.hashes.remove(&pending.entry.path) {
            pending.entry.hashes.insert(path.clone(), hash);
        }
        pending.entry.path = path;
        pending.entry.title = name.into();
        if let Some(round) = &mut pending.entry.round {
            for folder in &mut round.folders { folder.root = dir.to_string_lossy().into_owned(); }
            for change in &mut round.files { change.path = renamed(&change.path); }
        }
        renamed_record(&mut pending.before, dir, old, name)?;
    }
    Ok(())
}

fn rename(dir: &Path, record: &mut Record, old: &str, name: &str) -> Result<(), Rejected> {
    let mut moves = Vec::new();
    let mut parents = vec![dir.to_path_buf(), internal(dir, "pristine", false)?];
    let pith = dir.join(".pith");
    if real_dir(&pith, false)? {
        for e in fs::read_dir(pith)? {
            let e = e?;
            if e.file_type()?.is_dir() && e.file_name().to_string_lossy().starts_with("out-") {
                parents.push(e.path());
            }
        }
    }
    for parent in parents {
        if !real_dir(&parent, false)? { continue; }
        let files = fs::read_dir(&parent)?.collect::<io::Result<Vec<_>>>()?;
        let mut destinations = HashSet::new();
        for e in &files {
            let file = e.file_name().to_string_lossy().into_owned();
            let previous = version_number(old, &file);
            let current = version_number(name, &file);
            let Some(v) = previous.or(current) else { continue; };
            let source = e.path();
            let target_file = format!("{name}-v{v}.pptx");
            let target = parent.join(&target_file);
            if !e.file_type()?.is_file() { return Err(Rejected::Invalid); }
            if crate::chat::opened::open_in_office(&source)
                || crate::chat::opened::open_in_office(&parent.join(format!("{old}-v{v}.pptx")))
            {
                return Err(Rejected::Refused("先在 PowerPoint 里保存并关掉这份稿，再接着。".into()));
            }
            if file.nfc().eq(target_file.nfc()) { continue; }
            if previous.is_none() {
                if files.iter().any(|e| version_number(old, &e.file_name().to_string_lossy()) == Some(v)) {
                    return Err(Rejected::Conflict(format!("改名时已有 v{v}。")));
                }
                continue;
            }
            if !destinations.insert(v) { return Err(Rejected::Conflict(format!("改名时已有 v{v}。"))); }
            let meta = source.symlink_metadata()?;
            let exists = match target.symlink_metadata() {
                Ok(other) if other.is_file() && meta.ino() == other.ino() && meta.dev() == other.dev() => true,
                Ok(_) => return Err(Rejected::Conflict(format!("改名时已有同名文件 {}。", target.file_name().unwrap_or_default().to_string_lossy()))),
                Err(e) if e.kind() == ErrorKind::NotFound => false,
                Err(e) => return Err(e.into()),
            };
            // 大小写改名时，同一个目录项可能有两个拼法。
            let alias = exists && !files.iter().any(|e| e.file_name().to_string_lossy().nfc().eq(target_file.nfc()));
            moves.push((source, target, exists, alias));
        }
    }
    record.name = Some(old.into());
    record.renaming = Some((old.into(), name.into()));
    save(dir, record)?;
    #[cfg(test)]
    super::tests::hook("before_rename_files")?;
    for (source, target, exists, alias) in moves {
        if !exists { fs::hard_link(&source, &target)?; }
        #[cfg(test)]
        super::tests::hook("after_rename_link")?;
        let a = source.symlink_metadata()?;
        let b = target.symlink_metadata()?;
        if !a.is_file() || !b.is_file() || a.ino() != b.ino() || a.dev() != b.dev() {
            return Err(Rejected::Conflict(format!("改名时已有同名文件 {}。", target.file_name().unwrap_or_default().to_string_lossy())));
        }
        if alias { fs::rename(&source, &target)?; }
        else { fs::remove_file(&source)?; }
        #[cfg(test)]
        super::tests::hook("after_rename_file")?;
    }
    renamed_record(record, dir, old, name)?;
    let mut entry = entry(dir, name, "", "rename", Who { client: "Pith", model: "", merge: &[] })?;
    entry.path = format!("Decks/{name}");
    entry.round = None;
    // 旧名：改名以前的日志据此跟过来（`super::follow_renames`）
    entry.note = Some(old.into());
    record.rename_log = Some(entry);
    save(dir, record)?;
    #[cfg(test)]
    super::tests::hook("after_rename_record")?;
    Ok(())
}

pub(super) fn load(studio: &Studio, dir: &Path, name: &str, mut log: Option<&mut File>, writing: bool) -> Result<(Record, Vec<String>), Rejected> {
    if !valid_name(name) { return Err(Rejected::Invalid); }
    let pith = dir.join(".pith");
    let mut notices = Vec::new();
    // 只有 JSON 坏了才移走；软链接或 I/O 错误直接退回。
    let raw = load_raw(dir);
    let old = stored_name(studio, dir, raw.as_ref().ok().and_then(|r| r.as_ref()))?;
    let stored = old.as_deref().unwrap_or(name);
    let mut record = match raw {
        Ok(Some(record)) => record,
        Ok(None) => {
            let mut r = Record::default();
            for (v, file) in versions(&internal(dir, "pristine", false)?, stored)? {
                let bytes = read_file(&pith.join("pristine").join(&file))?.ok_or(Rejected::Missing)?;
                r.upsert(Version::from_bytes(v, &file, &bytes, &Cancel::default())?);
            }
            r
        }
        Err(Rejected::Failed(m)) if m.starts_with("草稿记录坏了：") && (writing || m != "草稿记录坏了：记录不在。") => {
            let id = crate::common::new_uid().map_err(Rejected::Failed)?;
            let mut r = Record::default();
            for (v, file) in versions(&pith.join("pristine"), stored)? {
                let bytes = read_file(&pith.join("pristine").join(&file))?.ok_or(Rejected::Missing)?;
                r.upsert(Version::from_bytes(v, &file, &bytes, &Cancel::default())?);
            }
            r.revisions = revision_max(&pith.join("draft"))?;
            if real_dir(&pith.join("draft"), false)? {
                let bad = format!("draft-{id}.bad");
                fs::rename(pith.join("draft"), pith.join(&bad))?;
                notices.push(format!("草稿记录坏了，草稿存在 Decks/{name}/.pith/{bad}"));
            } else {
                notices.push("草稿记录坏了。".into());
            }
            if pith.join("record.json").symlink_metadata().is_ok() {
                fs::rename(pith.join("record.json"), pith.join(format!("record-{id}.bad")))?;
            }
            r.name = Some(stored.into());
            save(dir, &r)?;
            r
        }
        Err(e) => return Err(e),
    };
    loop {
        if let Some(entry) = record.rename_log.take() {
            let _guard = if log.is_none() { Some(WriteGuard::take(studio).map_err(Rejected::Failed)?) } else { None };
            if let Some(log) = log.as_deref_mut() { append_once(studio, log, &entry)?; }
            else { append_once(studio, &mut notes::log::open(studio).map_err(Rejected::Failed)?, &entry)?; }
            #[cfg(test)]
            super::tests::hook("after_rename_log")?;
            save(dir, &record)?;
        }
        if let Some((from, to)) = record.renaming.clone() {
            rename(dir, &mut record, &from, &to)?;
            continue;
        }
        let old = record.name.as_deref().unwrap_or(stored).to_string();
        if old.nfc().eq(name.nfc()) { break; }
        rename(dir, &mut record, &old, name)?;
    }
    record.name = Some(name.into());
    let mut late = BTreeMap::new();
    let mut seen = HashSet::from([normalized(name)]);
    for old in &record.previous_names {
        if !seen.insert(normalized(old)) { continue; }
        for (version, file) in versions(dir, old)? {
            if late.insert(version, file).is_some() {
                return Err(Rejected::Conflict(format!("有多个 v{version} 的迟到文件，请站主留一个。")));
            }
        }
    }
    let mut recovered = false;
    for (version, file) in late {
        let source = dir.join(file);
        let target = if let Some((_, file)) = version_file(dir, name, Some(version))? {
            let target = dir.join(file);
            let a = source.symlink_metadata()?;
            let b = target.symlink_metadata()?;
            if a.dev() != b.dev() || a.ino() != b.ino() {
                return Err(Rejected::Conflict(format!("有迟到的 {}，当前已有 v{version}，请站主核对。", source.file_name().unwrap_or_default().to_string_lossy())));
            }
            target
        } else {
            let target = dir.join(format!("{name}-v{version}.pptx"));
            if crate::chat::opened::open_in_office(&source) { return Err(Rejected::Locked(version)); }
            fs::hard_link(&source, &target)?;
            target
        };
        let a = source.symlink_metadata()?;
        let b = target.symlink_metadata()?;
        if a.dev() != b.dev() || a.ino() != b.ino() { return Err(Rejected::Conflict(format!("改名时已有 v{version}。"))); }
        fs::remove_file(source)?;
        recovered = true;
    }
    // 坏记录恢复后的提醒也给后续调用。
    if real_dir(&pith, false)? {
        for e in fs::read_dir(&pith)? {
            let e = e?;
            let file = e.file_name().to_string_lossy().into_owned();
            if file.starts_with("out-") && e.file_type()?.is_dir() {
                let mut restored = false;
                for item in fs::read_dir(e.path())? {
                    let item = item?;
                    let file = item.file_name().to_string_lossy().into_owned();
                    let target = dir.join(&file);
                    let Some(version) = version_number(name, &file) else { continue };
                    if item.file_type()?.is_file() && record.get(version).is_some_and(|v| v.file == file)
                        && version_file(dir, name, Some(version))?.is_none()
                    {
                        fs::hard_link(item.path(), &target)?;
                        fs::remove_file(item.path())?;
                        restored = true;
                    }
                }
                if restored { recovered = true; let _ = fs::remove_dir(e.path()); }
            }
            if file.starts_with("draft-") && file.ends_with(".bad") && e.file_type()?.is_dir() {
                let notice = format!("草稿记录坏了，草稿存在 Decks/{name}/.pith/{file}");
                if !notices.contains(&notice) { notices.push(notice); }
                record.revisions = record.revisions.max(revision_max(&e.path())?);
            }
        }
    }
    if let Some(pending) = record.pending.take() {
        // 日志已经记下就是做完了，只差清标记，后来的改动不算在这次头上
        let logged = notes::log::entries(studio).map_err(Rejected::Failed)?.iter().any(|e| e.id == pending.entry.id);
        let mut conflict = None;
        let forward = match pending.entry.action.as_str() {
            _ if logged => true,
            "draft" | "discard" => true,
            "publish" => {
                let version = pending.publish.and_then(|v| record.get(v)).ok_or(Rejected::Invalid)?;
                let target = version_file(dir, name, Some(version.version))?.map(|(_, file)| dir.join(file)).unwrap_or_else(|| dir.join(&version.file));
                match target.symlink_metadata() {
                    Ok(m) if m.is_file() => {
                        let expected = version.published_sha.as_deref().unwrap_or(&version.pristine_sha);
                        let stage = pending.stage.as_ref().map(|s| pith.join(s));
                        let same_file = stage.as_ref().is_some_and(|s| s.symlink_metadata().is_ok_and(|s|
                            s.is_file() && s.dev() == m.dev() && s.ino() == m.ino()));
                        let edited = sha(&read_file(&target)?.ok_or(Rejected::Missing)?) != expected;
                        if !same_file && edited {
                            conflict = Some(format!("恢复交稿时发现外来的 v{}，无法确认是本次成品，草稿留着，请站主核对。", version.version));
                            false
                        } else if let Some(base) = pending.before.draft.as_ref().and_then(|d| d.current.base.as_ref()) {
                            let observed = pending.base_sha.as_deref().unwrap_or(&base.sha);
                            let current = version_file(dir, name, Some(base.version))?;
                            let unchanged = match current {
                                Some((_, file)) => read_file(&dir.join(file))?.is_some_and(|b| sha(&b) == observed),
                                None => false,
                            };
                            if !unchanged {
                                if edited || super::publish::reclaim(&target, &pith, &pending.entry.id, stage.as_deref(), expected)? {
                                    record.get_mut(version.version).unwrap().missed_base = Some(base.version);
                                    true
                                } else { false }
                            } else { true }
                        } else { true }
                    },
                    Ok(_) => return Err(Rejected::Invalid),
                    Err(e) if e.kind() == ErrorKind::NotFound => false,
                    Err(e) => return Err(e.into()),
                }
            }
            "create" | "update" => {
                let file = pending.entry.path.rsplit('/').next().ok_or(Rejected::Invalid)?;
                let bytes = read_file(&dir.join(file))?;
                bytes.as_deref().and_then(|b| std::str::from_utf8(b).ok()).map(crate::kb::index::sig)
                    == pending.entry.hashes.get(&pending.entry.path).copied().flatten()
            }
            _ => return Err(Rejected::Invalid),
        };
        if forward {
            let _guard = if log.is_none() { Some(WriteGuard::take(studio).map_err(Rejected::Failed)?) } else { None };
            if let Some(log) = log.as_deref_mut() { append_once(studio, log, &pending.entry)?; }
            else { append_once(studio, &mut notes::log::open(studio).map_err(Rejected::Failed)?, &pending.entry)?; }
            if let Some(data) = &studio.data {
                for (path, hash) in &pending.entry.hashes { crate::studio_watch::wrote(studio, path, *hash); }
                // 索引是派生的，没写完不挡着稿子
                if record.index_from.is_empty()
                    && let Err(e) = crate::studio_index::open(data).and_then(|c| crate::studio_index::sync(&c, studio, &[format!("Decks/{name}")], true, false))
                {
                    eprintln!("演示稿索引没写完：{e}");
                }
            }
        } else {
            record = rollback(dir, &record, &pending, false)?;
            recovered = true;
        }
        save(dir, &record)?;
        if let Some(stage) = pending.stage { let _ = fs::remove_file(pith.join(stage)); }
        cleanup(dir, &record)?;
        if let Some(message) = conflict { return Err(Rejected::Conflict(message)); }
    }
    for parent in [pith.clone(), internal(dir, "pristine", false)?] {
        if real_dir(&parent, false)? {
            for e in fs::read_dir(parent)? {
                let e = e?;
                let file = e.file_name();
                if e.file_type()?.is_file() && file.to_str().is_some_and(|f| f.starts_with(".pith-") && f.ends_with(".tmp")) {
                    fs::remove_file(e.path())?;
                }
            }
        }
    }
    let max = revision_max(&internal(dir, "draft", false)?)?;
    if max > record.revisions {
        record.revisions = max;
        save(dir, &record)?;
    }
    cleanup(dir, &record)?;
    for version in &record.versions {
        if let Some(base) = version.missed_base {
            notices.push(format!("v{} 交出去时 v{base} 又变过，没并进来，先读回 v{base} 核对", version.version));
        }
    }
    if (recovered || !record.index_from.is_empty()) && let Some(data) = &studio.data {
        let _guard = if log.is_none() { Some(WriteGuard::take(studio).map_err(Rejected::Failed)?) } else { None };
        let scope = if record.index_from.is_empty() { format!("Decks/{name}") } else { "Decks".into() };
        match crate::studio_index::open(data).and_then(|c| crate::studio_index::sync(&c, studio, &[scope], true, false)) {
            Ok(()) if !record.index_from.is_empty() => {
                record.index_from.clear();
                save(dir, &record)?;
            }
            Ok(()) => {}
            Err(e) => eprintln!("演示稿索引没写完：{e}"),
        }
    }
    Ok((record, notices))
}

pub(super) fn entry(dir: &Path, name: &str, file: &str, action: &str, who: Who<'_>) -> Result<LogEntry, Rejected> {
    Ok(LogEntry {
        id: crate::common::new_uid().map_err(Rejected::Failed)?, at: crate::text::now_iso(),
        action: action.into(), kind: "deck".into(), path: format!("Decks/{name}/{file}"), note: None,
        title: name.into(), client: who.client.into(), model: who.model.into(), deleted: false, skill_manual: None,
        round: Some(Round { project: undo::STUDIO.into(),
            folders: vec![Folder { root: dir.to_string_lossy().into_owned(), before: String::new(), after: String::new(), at: 0 }],
            files: vec![Change { path: file.into(), kind: if action == "create" || action == "publish" { "create" } else { "modify" }.into() }],
            undone: false }),
        undoes: None, merged: None, hashes: Default::default(),
    })
}

fn append_once(studio: &Studio, log: &mut File, entry: &LogEntry) -> Result<(), Rejected> {
    if !notes::log::entries(studio).map_err(Rejected::Failed)?.iter().any(|e| e.id == entry.id) {
        notes::log::append(log, entry).map_err(Rejected::Failed)?;
    }
    Ok(())
}

fn rollback(dir: &Path, record: &Record, pending: &Pending, keep_pristine: bool) -> Result<Record, Rejected> {
    let mut before = (*pending.before).clone();
    before.revisions = before.revisions.max(record.revisions);
    if let Some(v) = pending.publish {
        before.retired = before.retired.max(v);
        if !keep_pristine && let Some(version) = record.get(v) {
            let _ = fs::remove_file(dir.join(".pith/pristine").join(&version.file));
        }
    }
    save(dir, &before)?;
    cleanup(dir, &before)?;
    if matches!(pending.entry.action.as_str(), "create" | "update") {
        let _ = fs::remove_file(dir.join(".pith/text").join(&pending.entry.id));
    }
    Ok(before)
}

/// 成品或正文的落盘由调用方负责，失败时先收回本次落的文件。
pub(super) fn commit(
    data: &Path, studio: &Studio, state: &mut DeckState, mut next: Record, pending: Pending,
    apply: impl FnOnce(&DeckState) -> Result<(), Rejected>, revert: impl FnOnce(&Path) -> Result<bool, Rejected>,
) -> Result<(), Rejected> {
    let dir = state.dir.clone();
    next.pending = Some(pending.clone());
    let text = matches!(pending.entry.action.as_str(), "create" | "update");
    let _text_guard = if text { Some(WriteGuard::take(studio).map_err(Rejected::Failed)?) } else { None };
    let mut stored = false;
    let result = (|| {
        #[cfg(test)]
        super::tests::hook("before_record")?;
        state.save(&next)?;
        stored = true;
        #[cfg(test)]
        super::tests::hook("after_record")?;
        state.check()?;
        apply(state)?;
        #[cfg(test)]
        super::tests::hook("before_log")?;
        let _guard = if text { None } else { Some(WriteGuard::take(studio).map_err(Rejected::Failed)?) };
        state.check()?;
        append_once(studio, &mut notes::log::open(studio).map_err(Rejected::Failed)?, &pending.entry)
    })();
    if let Err(e) = result {
        let Some(current) = state.current_dir() else { return Err(e); };
        // 不等另一把稿锁，也不覆盖改名后已经有新操作的记录。
        let _moved = if current != dir && normalized(&current.file_name().unwrap_or_default().to_string_lossy())
            != normalized(&dir.file_name().unwrap_or_default().to_string_lossy())
        {
            Some(DeckGuard::take(studio, current.file_name().and_then(|n| n.to_str()).ok_or(Rejected::Invalid)?, None)?)
        } else { None };
        state.check_at(&current)?;
        let dir = current.as_path();
        let keep_pristine = revert(dir)?;
        if stored { rollback(dir, &next, &pending, keep_pristine)?; }
        else {
            if let Some(v) = pending.publish.and_then(|v| next.get(v)) {
                let _ = fs::remove_file(dir.join(".pith/pristine").join(&v.file));
            }
            let mut before = (*pending.before).clone();
            before.revisions = before.revisions.max(next.revisions);
            if let Some(v) = pending.publish { before.retired = before.retired.max(v); }
            let _ = save(dir, &before);
            cleanup(dir, &before)?;
            if matches!(pending.entry.action.as_str(), "create" | "update") {
                let _ = fs::remove_file(dir.join(".pith/text").join(&pending.entry.id));
            }
        }
        if let Some(stage) = &pending.stage { let _ = fs::remove_file(dir.join(".pith").join(stage)); }
        if keep_pristine {
            return Err(Rejected::Conflict("交稿时成品又被改过，成品和草稿都留着。".into()));
        }
        return Err(e);
    }
    next.pending = None;
    // 已记日志，下次恢复负责清标记。
    #[cfg(test)]
    if super::tests::hook("after_log").is_err() { return Ok(()); }
    if state.check().is_err() { return Ok(()); }
    let indexed = (|| {
        let _guard = if text { None } else { Some(WriteGuard::take(studio)?) };
        for (path, hash) in &pending.entry.hashes { crate::studio_watch::wrote(studio, path, *hash); }
        let c = crate::studio_index::open(data)?;
        crate::studio_index::sync(&c, studio, &[crate::graph::studio_key("deck", &pending.entry.path)], true, false)
    })();
    match indexed {
        Ok(()) => {
            if state.save(&next).is_ok() {
                if let Some(stage) = &pending.stage { let _ = fs::remove_file(dir.join(".pith").join(stage)); }
                if let Err(e) = cleanup(&dir, &next) { eprintln!("清不了多余草稿：{e}"); }
            }
        }
        Err(e) => eprintln!("演示稿索引没写完：{e}"),
    }
    Ok(())
}

pub(super) fn cleanup(dir: &Path, record: &Record) -> Result<(), Rejected> {
    let mut keep = HashSet::new();
    let drafts = record.draft.iter().chain(record.versions.iter().filter_map(|v| v.draft.as_ref()))
        .chain(record.discarded.iter().map(|(_, d)| d));
    for draft in drafts {
        for step in std::iter::once(&draft.current).chain(&draft.undo) {
            keep.insert(format!("r{}.pptx", step.revision));
            if let Some(base) = &step.base { keep.insert(base.copy.clone()); }
        }
    }
    let path = internal(dir, "draft", false)?;
    if real_dir(&path, false)? && record.pending.is_none() {
        for e in fs::read_dir(path)? {
            let e = e?;
            if e.file_type()?.is_file() && !keep.contains(&e.file_name().to_string_lossy().into_owned()) {
                fs::remove_file(e.path())?;
            }
        }
    }
    Ok(())
}

pub(crate) fn undo(data: &Path, studio: &Studio, entry: &LogEntry, log: &mut File) -> Result<Undone, String> {
    undo_inner(data, studio, entry, log).map_err(|e| e.to_string())
}

fn undo_inner(data: &Path, studio: &Studio, entry: &LogEntry, log: &mut File) -> Result<Undone, Rejected> {
    let (name, file) = split_ref(&entry.path)?;
    let (name, dir, _) = folder(studio, name, false)?;
    if entry.action == "publish" {
        let version = version_number(&name, file).ok_or(Rejected::Invalid)?;
        if load_raw(&dir)?.is_none_or(|r| r.get(version).is_some_and(|v| v.entry.as_deref() != Some(entry.id.as_str()))) {
            return Err(Rejected::Conflict("这一版已经不是当时交的那份。".into()));
        }
    }
    let (mut record, _) = load(studio, &dir, &name, Some(log), true)?;
    match entry.action.as_str() {
        "create" | "update" => {
            let entries = notes::log::entries(studio).map_err(Rejected::Failed)?;
            let mut undone = HashSet::new();
            for later in entries.iter().rev().take_while(|e| e.id != entry.id) {
                if let Some(id) = later.undoes.as_deref() { undone.insert(id); }
                if later.path == entry.path && later.kind == "deck"
                    && matches!(later.action.as_str(), "create" | "update") && !undone.contains(later.id.as_str())
                {
                    return Err(Rejected::Conflict("正文后来又改过。".into()));
                }
            }
            super::text::undo(&dir, file, entry)?;
        }
        "draft" => {
            let files = versions(&dir, &name)?;
            let exists = |v: &Version| files.iter().any(|(n, _)| *n == v.version);
            let contains = |d: &Draft| d.current.entry == entry.id || d.undo.iter().any(|s| s.entry == entry.id);
            if let Some(d) = record.draft.as_mut().filter(|d| contains(d)) {
                if d.current.entry != entry.id { return Err(Rejected::Conflict("草稿后来又改过".into())); }
                if let Some(previous) = d.undo.pop() { d.current = previous; }
                else { record.draft = None; }
            } else if let Some(v) = record.versions.iter().find(|v| v.draft.as_ref().is_some_and(contains) && exists(v)) {
                return Err(Rejected::Conflict(format!("先撤掉 v{}", v.version)));
            } else if record.discarded.iter().any(|(_, d)| contains(d)) {
                return Err(Rejected::Conflict("先撤掉丢草稿的改动。".into()));
            } else if let Some(v) = record.versions.iter().find(|v| v.revision >= draft_number(file) && exists(v)) {
                // 后面又交过一版，这段草稿的步骤已经不留了
                return Err(Rejected::Conflict(format!("先撤掉 v{}", v.version)));
            }
        }
        "discard" => {
            if let Some(i) = record.discarded.iter().position(|(id, _)| id == &entry.id) {
                if record.draft.is_some() { return Err(Rejected::Conflict("草稿后来又改过".into())); }
                record.draft = Some(record.discarded.remove(i).1);
            } else if record.draft.as_ref().is_none_or(|d| Some(d.current.revision) != draft_number(file)) {
                return Err(Rejected::Refused("已经清掉了".into()));
            }
        }
        "publish" => super::publish::undo(data, &dir, &name, &mut record, entry)?,
        _ => return Err(Rejected::Invalid),
    }
    save(&dir, &record)?;
    cleanup(&dir, &record)?;
    Ok(Undone::Done(1))
}
