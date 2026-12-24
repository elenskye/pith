//! 演示稿的受控草稿、交稿和读回。
pub(crate) mod templates;
pub(crate) mod draft;
pub(crate) mod publish;
pub(crate) mod readback;
pub(crate) mod text;
mod gate;
mod record;
pub(crate) use record::undo;

#[cfg(test)]
mod tests;

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::{fd::AsRawFd, unix::fs::{MetadataExt, OpenOptionsExt}};
use std::path::{Path, PathBuf};
use std::time::Duration;

use engine_core::Cancel;
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;
use zotero_import::util::sha256_hex as sha;

use crate::Studio;

pub(crate) const WRITES: &[&str] = &["ppt_create", "ppt_edit", "ppt_object", "ppt_chart"];
/// 引擎回话里说文件去处的那句；受控草稿的去处由 Pith 定，接上草稿引用前去掉
pub(crate) const ENGINE_SAVED: &str = "文件在附件里，存到哪由用户定。";
pub(crate) const READBACK_ALONE: &str = "读回单独调，看完结果再改。";

pub(crate) fn after_readback(name: &str, input: &Value, writes_draft: bool) -> bool {
    writes_draft || matches!(name, "pith_deck_publish" | "pith_deck_write" | "pith_report_typeset" | "delegate")
        || (name == "pith_deck_style" && matches!(input["action"].as_str(), Some("derive" | "prefer")))
}

#[derive(Debug)]
pub(crate) enum Rejected {
    NoOutput,
    Invalid,
    Missing,
    Edited(u64),
    Locked(u64),
    Stale(String),
    Conflict(String),
    Refused(String),
    Failed(String),
}

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoOutput => f.write_str("没有生成演示文稿。"),
            Self::Invalid => f.write_str("稿名、引用或参数有误。"),
            Self::Missing => f.write_str("找不到这份稿或版本。"),
            Self::Edited(v) => write!(f, "v{v} 站主改过，先用 pith_deck_readback 读回。"),
            Self::Locked(v) => write!(f, "先在 PowerPoint 里保存并关掉 v{v}。"),
            Self::Stale(m) | Self::Conflict(m) | Self::Refused(m) | Self::Failed(m) => f.write_str(m),
        }
    }
}

impl From<io::Error> for Rejected {
    fn from(e: io::Error) -> Self { Self::Failed(e.to_string()) }
}

#[derive(Clone, Copy)]
pub(crate) struct Who<'a> {
    pub(crate) client: &'a str,
    pub(crate) model: &'a str,
    /// 这一回已经记下的改草稿日志：草稿眼下那一步是其中一条就并进去（按编号认，稿改过名也认得）
    pub(crate) merge: &'a [String],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind { Draft(u64), Version(u64) }

#[derive(Debug)]
pub(crate) struct Located {
    pub(crate) kind: Kind,
    pub(crate) path: PathBuf,
    pub(crate) reference: String,
}

pub(crate) fn normalized(name: &str) -> String {
    name.nfc().flat_map(char::to_uppercase).flat_map(char::to_lowercase).nfc().collect()
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.starts_with('.') && !name.starts_with("~$") && !name.contains(['/', '\\', '\0'])
        && !name.strip_prefix("草稿-r").is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

fn number(s: &str, prefix: &str) -> Option<u64> {
    let digits = s.strip_prefix(prefix)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) { return None; }
    digits.parse::<u64>().ok().filter(|n| *n > 0)
}

fn real_dir(path: &Path, create: bool) -> Result<bool, Rejected> {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => Ok(true),
        Ok(_) => Err(Rejected::Invalid),
        Err(e) if e.kind() == ErrorKind::NotFound && create => {
            match fs::create_dir(path) {
                Ok(()) => Ok(true),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => real_dir(path, false),
                Err(e) => Err(e.into()),
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn name_arg(raw: &str) -> Result<&str, Rejected> {
    let name = raw.strip_prefix("Decks/").unwrap_or(raw);
    if name.starts_with("~$") { return Err(Rejected::Refused("稿名不能以 ~$ 开头，请改名。".into())); }
    if !valid_name(name) { return Err(Rejected::Invalid); }
    Ok(name)
}

fn folder(studio: &Studio, name: &str, create: bool) -> Result<(String, PathBuf, bool), Rejected> {
    if !valid_name(name) || !real_dir(&studio.root, false)? { return Err(Rejected::Invalid); }
    let root = studio.decks();
    if !real_dir(&root, create)? { return Err(Rejected::Missing); }
    let key = normalized(name);
    let entries = fs::read_dir(&root)?.collect::<io::Result<Vec<_>>>()?;
    let mut matches = entries.iter().filter(|e| normalized(&e.file_name().to_string_lossy()) == key);
    if let Some(e) = matches.next() {
        if matches.next().is_some() || !e.file_type()?.is_dir() { return Err(Rejected::Invalid); }
        let actual = e.file_name().into_string().map_err(|_| Rejected::Invalid)?;
        let dir = root.join(&actual);
        if !real_dir(&dir, false)? { return Err(Rejected::Missing); }
        return Ok((actual, dir, false));
    }
    if !create { return Err(Rejected::Missing); }
    // 旧名重新使用前先补完改名日志，否则新稿的日志也会跟到旧稿。
    for e in entries {
        let actual = e.file_name().to_string_lossy().into_owned();
        if !valid_name(&actual) || !e.file_type()?.is_dir() { continue; }
        let dir = e.path();
        let Ok(Some(r)) = record::load_raw(&dir) else { continue; };
        if record::stored_name(studio, &dir, Some(&r)).ok().flatten().is_some_and(|n| normalized(&n) == key)
            || r.rename_log.as_ref().and_then(|e| e.note.as_ref()).is_some_and(|n| normalized(n) == key)
            || r.renaming.as_ref().is_some_and(|(from, to)| normalized(from) == key || normalized(to) == key)
        {
            // 已握新稿名锁，另一把只试拿，不互相等待。
            let _guard = DeckGuard::take(studio, &actual, None).map_err(|e| match e {
                Rejected::Refused(_) => Rejected::Refused(format!("旧稿 {actual} 正在修改，稍后再新建 {name}。")),
                other => other,
            })?;
            record::load(studio, &dir, &actual, None, false)?;
        }
    }
    let dir = root.join(name);
    match fs::create_dir(&dir) {
        Ok(()) => Ok((name.into(), dir, true)),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => folder(studio, name, false),
        Err(e) => Err(e.into()),
    }
}

pub(crate) struct DeckGuard { _file: crate::common::Flocked }

/// 稿名锁挡不住 Finder 改名。握住原目录，核对目录身份和盘上的记录。
struct DeckState {
    dir: PathBuf,
    directory: File,
    record: Option<Vec<u8>>,
}

impl DeckState {
    fn new(dir: &Path) -> Result<Self, Rejected> {
        let directory = OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(dir)?;
        Ok(Self { dir: dir.into(), directory, record: None })
    }

    fn matches(&self, dir: &Path) -> bool {
        self.directory.metadata().is_ok_and(|a| dir.symlink_metadata().is_ok_and(|b|
            b.is_dir() && a.dev() == b.dev() && a.ino() == b.ino()))
    }

    fn check_at(&self, dir: &Path) -> Result<(), Rejected> {
        if !self.matches(dir) || read_file(&dir.join(".pith/record.json"))? != self.record {
            return Err(Rejected::Conflict("稿文件夹或草稿记录已变，先用 pith_decks 核对。".into()));
        }
        Ok(())
    }

    fn check(&self) -> Result<(), Rejected> { self.check_at(&self.dir) }

    fn refresh(&mut self) -> Result<(), Rejected> {
        if !self.matches(&self.dir) {
            return Err(Rejected::Conflict("稿文件夹已改名或被替换，先用 pith_decks 核对。".into()));
        }
        self.record = read_file(&self.dir.join(".pith/record.json"))?;
        Ok(())
    }

    fn save(&mut self, record: &record::Record) -> Result<(), Rejected> {
        self.check()?;
        self.record = Some(record::save(&self.dir, record)?);
        Ok(())
    }

    // 出错时只收回原目录里的本次文件，即使站主已把它改名。
    fn current_dir(&self) -> Option<PathBuf> {
        if self.matches(&self.dir) { return Some(self.dir.clone()); }
        fs::read_dir(self.dir.parent()?).ok()?.flatten().map(|e| e.path()).find(|p| self.matches(p))
    }

    fn remove_staged(&self, path: &Path) {
        if let Some(dir) = self.current_dir() && let Ok(rel) = path.strip_prefix(&self.dir) {
            let _ = fs::remove_file(dir.join(rel));
        }
    }
}

impl DeckGuard {
    pub(crate) fn take(studio: &Studio, name: &str, cancel: Option<&Cancel>) -> Result<Self, Rejected> {
        if !valid_name(name) || !real_dir(&studio.root, false)? { return Err(Rejected::Invalid); }
        let pith = studio.root.join(".pith");
        real_dir(&pith, true)?;
        let locks = pith.join("locks");
        real_dir(&locks, true)?;
        let hash = sha(normalized(name).as_bytes());
        let file = OpenOptions::new().create(true).truncate(false).write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(locks.join(format!("deck-{}.lock", &hash[..16])))?;
        if !file.metadata()?.is_file() { return Err(Rejected::Invalid); }
        loop {
            if cancel.is_some_and(Cancel::is_cancelled) { return Err(Rejected::Failed("已取消。".into())); }
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                return Ok(Self { _file: crate::common::Flocked(file) });
            }
            let e = io::Error::last_os_error();
            if e.kind() == ErrorKind::Interrupted { continue; }
            if e.kind() != ErrorKind::WouldBlock { return Err(e.into()); }
            if cancel.is_none() { return Err(Rejected::Refused("正在改这份稿，等一下再撤".into())); }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

pub(crate) fn read_file(path: &Path) -> Result<Option<Vec<u8>>, Rejected> {
    let mut file = match OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !file.metadata()?.is_file() { return Err(Rejected::Invalid); }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

fn checked(path: &Path, expected: &str) -> Result<Vec<u8>, Rejected> {
    let bytes = read_file(path)?.ok_or(Rejected::Missing)?;
    if sha(&bytes) != expected { return Err(Rejected::Failed("留底或草稿已变，先用 pith_decks 查看。".into())); }
    Ok(bytes)
}

fn stage(dir: &Path, bytes: &[u8], suffix: &str, mode: u32) -> Result<PathBuf, Rejected> {
    let path = dir.join(format!(".pith-{}.{suffix}", crate::common::new_uid().map_err(Rejected::Failed)?));
    let mut file = OpenOptions::new().create_new(true).write(true).mode(mode).open(&path)?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(&path);
        return Err(e.into());
    }
    Ok(path)
}

fn atomic(path: &Path, bytes: &[u8]) -> Result<(), Rejected> {
    let tmp = stage(path.parent().ok_or(Rejected::Invalid)?, bytes, "tmp", 0o644)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

pub(crate) fn version_number(name: &str, file: &str) -> Option<u64> {
    if file.starts_with("~$") { return None; }
    let (stem, ext) = file.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case("pptx") { return None; }
    let stem = normalized(stem);
    number(&stem, &format!("{}-v", normalized(name)))
}

pub(crate) fn draft_number(file: &str) -> Option<u64> { number(file.strip_suffix(".pptx")?, "草稿-r") }

fn versions(dir: &Path, name: &str) -> Result<Vec<(u64, String)>, Rejected> {
    let mut found = Vec::new();
    if real_dir(dir, false)? {
        for e in fs::read_dir(dir)? {
            let e = e?;
            let file = e.file_name().to_string_lossy().into_owned();
            if let Some(v) = version_number(name, &file) {
                if !e.file_type()?.is_file() { return Err(Rejected::Invalid); }
                found.push((v, file));
            }
        }
    }
    found.sort();
    for pair in found.windows(2) {
        if pair[0].0 == pair[1].0 {
            return Err(Rejected::Refused(format!("有多个 v{} 的文件，请站主留一个。", pair[0].0)));
        }
    }
    Ok(found)
}

fn version_file(dir: &Path, name: &str, version: Option<u64>) -> Result<Option<(u64, String)>, Rejected> {
    Ok(versions(dir, name)?.into_iter().rev().find(|(v, _)| version.is_none_or(|n| *v == n)))
}

fn stale(name: &str, draft: Option<&record::Draft>) -> Rejected {
    Rejected::Stale(match draft {
        Some(d) => format!("草稿已经改到 r{}，用 `{}`。", d.current.revision, canonical_ref(name, Kind::Draft(d.current.revision))),
        None => "这份草稿已经不在了。".into(),
    })
}

pub(crate) fn canonical_ref(name: &str, kind: Kind) -> String {
    match kind {
        Kind::Draft(r) => format!("Decks/{name}/草稿-r{r}.pptx"),
        Kind::Version(v) => format!("Decks/{name}/{name}-v{v}.pptx"),
    }
}

pub(crate) fn split_ref(raw: &str) -> Result<(&str, &str), Rejected> {
    let (name, file) = raw.strip_prefix("Decks/").ok_or(Rejected::Invalid)?.split_once('/').ok_or(Rejected::Invalid)?;
    if !valid_name(name) || file.contains(['/', '\\', '\0']) { return Err(Rejected::Invalid); }
    Ok((name, file))
}

/// 读取时也补完未完成的提交和改名。
pub(crate) fn locate(studio: &Studio, raw: &str, recover: bool) -> Option<Result<Located, Rejected>> {
    let path = Path::new(raw);
    let real;
    let raw = if raw.starts_with("Decks/") { raw } else if path.is_absolute() {
        if !studio.in_decks(path) && !path.starts_with(studio.decks()) { return None; }
        if let Ok(rel) = path.strip_prefix(studio.decks()) {
            if rel.components().count() != 2 || rel.iter().any(|p| p.to_string_lossy().starts_with('.')) {
                return Some(Err(Rejected::Invalid));
            }
            if let Some(parent) = path.parent() && !parent.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                return Some(Err(Rejected::Invalid));
            }
            if !path.symlink_metadata().is_ok_and(|m| m.is_file()) { return Some(Err(Rejected::Invalid)); }
        }
        real = crate::project::roots::real(path);
        let root = crate::project::roots::real(&studio.decks());
        let Ok(rel) = real.strip_prefix(&root) else { return Some(Err(Rejected::Invalid)); };
        // 真路径不能用虚引用，也不能指进内部目录。
        if rel.components().count() != 2 || !real.is_file() { return Some(Err(Rejected::Invalid)); }
        let Some(rel) = rel.to_str() else { return Some(Err(Rejected::Invalid)); };
        return Some(locate_ref(studio, &format!("Decks/{rel}"), false, recover));
    } else { return None; };
    Some(locate_ref(studio, raw, true, recover))
}

fn locate_ref(studio: &Studio, raw: &str, virtual_ok: bool, recover: bool) -> Result<Located, Rejected> {
    let (name, file) = split_ref(raw)?;
    let (name, dir, _) = folder(studio, name, false)?;
    let draft = draft_number(file).filter(|_| virtual_ok);
    // 记录坏了不挡着读已交的版本。
    let mut record = match record::load_raw(&dir) {
        Err(Rejected::Failed(_)) if draft.is_none() => None,
        record => record?,
    };
    let renamed = record::stored_name(studio, &dir, record.as_ref())?.is_some_and(|old| !old.nfc().eq(name.nfc()));
    let needs_recovery = renamed || record.as_ref().is_some_and(|r|
        r.pending.is_some() || r.renaming.is_some() || r.rename_log.is_some() || !r.index_from.is_empty());
    let missing = if recover && !needs_recovery && let Some(v) = version_number(&name, file) {
        record.as_ref().is_some_and(|r| r.get(v).is_some()) && version_file(&dir, &name, Some(v))?.is_none()
    } else { false };
    if recover && (needs_recovery || missing) {
        let _guard = DeckGuard::take(studio, &name, Some(&Cancel::default()))?;
        record = Some(record::load(studio, &dir, &name, None, false)?.0);
    } else if renamed {
        return Err(Rejected::Refused("这份稿的文件夹改过名，先用 pith_decks 看一眼。".into()));
    }
    if let Some(r) = draft {
        let record = record.unwrap_or_default();
        let d = record.draft.as_ref().filter(|d| d.current.revision == r)
            .ok_or_else(|| stale(&name, record.draft.as_ref()))?;
        let path = record::draft_path(&dir, r);
        checked(&path, &d.current.sha)?;
        return Ok(Located { kind: Kind::Draft(r), path, reference: canonical_ref(&name, Kind::Draft(r)) });
    }
    let v = version_number(&name, file).ok_or(Rejected::Invalid)?;
    let (_, file) = version_file(&dir, &name, Some(v))?.ok_or(Rejected::Missing)?;
    Ok(Located { kind: Kind::Version(v), path: dir.join(&file), reference: format!("Decks/{name}/{file}") })
}

pub(crate) fn list(studio: &Studio, cancel: &Cancel) -> Result<Vec<Value>, Rejected> {
    let mut result = Vec::new();
    if !real_dir(&studio.decks(), false)? { return Ok(result); }
    for e in fs::read_dir(studio.decks())? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        if !e.file_type()?.is_dir() { continue; }
        if name.starts_with("~$") {
            result.push(json!({"name":name,"latest":null,"draft":null,"notices":["稿名不能以 ~$ 开头，请改名。"]}));
            continue;
        }
        if !valid_name(&name) { continue; }
        let item = (|| {
            let _guard = DeckGuard::take(studio, &name, Some(cancel))?;
            let (name, dir, _) = folder(studio, &name, false)?;
            let (record, notices) = record::load(studio, &dir, &name, None, false)?;
            let latest = versions(&dir, &name)?.last().map(|(v, _)| *v);
            if latest.is_none() && record.draft.is_none()
                && !dir.join("大纲.md").exists() && !dir.join("设计说明.md").exists()
            {
                return Ok(None);
            }
            Ok::<_, Rejected>(Some(json!({"name": name, "latest": latest,
                "draft": record.draft.as_ref().map(|d| canonical_ref(&name, Kind::Draft(d.current.revision))), "notices": notices})))
        })();
        match item {
            Ok(Some(item)) => result.push(item),
            Ok(None) => (),
            Err(e) if cancel.is_cancelled() => return Err(e),
            Err(e) => result.push(json!({"name": name, "latest": null, "draft": null, "notices": [e.to_string()]})),
        }
    }
    Ok(result)
}

pub(crate) fn status(studio: &Studio, deck: &str, cancel: &Cancel) -> Result<Value, Rejected> {
    let name = name_arg(deck)?;
    let _guard = DeckGuard::take(studio, name, Some(cancel))?;
    let (name, dir, _) = folder(studio, name, false)?;
    let (record, notices) = record::load(studio, &dir, &name, None, false)?;
    let files = versions(&dir, &name)?;
    let latest = if let Some((v, file)) = files.last() {
        let state = gate::status(&dir, &name, &record, *v, file, cancel)?;
        Some(json!({"version": v, "reference": format!("Decks/{name}/{file}"), "state": state}))
    } else { None };
    let markdown = |file| -> Result<Option<Value>, Rejected> {
        read_file(&dir.join(file))?.map(|b| {
            let rev = sha(&b)[..12].to_string();
            let text = String::from_utf8(b).map_err(|_| Rejected::Invalid)?;
            Ok(json!({"rev": rev, "text": text}))
        }).transpose()
    };
    Ok(json!({"name": name, "versions": files, "latest": latest, "notices": notices,
        "draft": record.draft.as_ref().map(|d| json!({"reference": canonical_ref(&name, Kind::Draft(d.current.revision)),
            "revision": d.current.revision, "base": d.current.base.as_ref().map(|b| b.version)})),
        "大纲.md": markdown("大纲.md")?, "设计说明.md": markdown("设计说明.md")?}))
}

/// 改名以前的日志跟到现在的稿名（`decks` 是 Studio 的 `Decks/`）。「改名」那条的 `note` 是旧名；
/// 从后往前看，一条改名只管它前面的记录，后来新建的同名稿不受影响；连着改几次名一路接上
pub(crate) fn follow_renames(decks: &Path, entries: &mut [crate::notes::LogEntry]) {
    let mut to: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for e in entries.iter_mut().rev() {
        if e.kind != "deck" { continue; }
        let rename = (e.action == "rename").then(|| e.note.clone()).flatten()
            .zip(e.path.strip_prefix("Decks/").map(str::to_string))
            .filter(|(old, new)| valid_name(old) && valid_name(new));
        if !to.is_empty() { follow(decks, e, &to); }
        if let Some((old, new)) = rename {
            let (from, key) = (normalized(&old), normalized(&new));
            let current = to.get(&key).cloned().unwrap_or(new);
            // 改名以前叫这个新名字的是另一份稿
            if from != key { to.remove(&key); }
            to.insert(from, current);
        }
    }
}

fn follow(decks: &Path, e: &mut crate::notes::LogEntry, to: &std::collections::HashMap<String, String>) {
    let Some(rest) = e.path.strip_prefix("Decks/") else { return };
    let old = rest.split_once('/').map_or(rest, |(n, _)| n).to_string();
    let Some(new) = to.get(&normalized(&old)).filter(|n| **n != old) else { return };
    let file = |f: &str| version_number(&old, f).map_or_else(|| f.to_string(), |v| format!("{new}-v{v}.pptx"));
    let path = |p: &str| p.strip_prefix("Decks/").and_then(|r| r.split_once('/'))
        .filter(|(n, _)| normalized(n) == normalized(&old)).map(|(_, f)| format!("Decks/{new}/{}", file(f)));
    e.path = path(&e.path).unwrap_or_else(|| format!("Decks/{new}"));
    if normalized(&e.title) == normalized(&old) { e.title = new.clone(); }
    e.hashes = std::mem::take(&mut e.hashes).into_iter().map(|(p, h)| (path(&p).unwrap_or(p), h)).collect();
    if let Some(round) = &mut e.round {
        for folder in &mut round.folders {
            let root = Path::new(&folder.root);
            if root.parent() == Some(decks) && root.file_name().is_some_and(|n| normalized(&n.to_string_lossy()) == normalized(&old)) {
                folder.root = decks.join(new).to_string_lossy().into_owned();
            }
        }
        for change in &mut round.files { change.path = file(&change.path); }
    }
}

pub(crate) fn index_rename_sources(dir: &Path) -> Vec<String> {
    record::load_raw(dir).ok().flatten().map(|r| r.index_from).unwrap_or_default()
}

/// 扫描和打开前补完交稿及改名。忙着的稿留给正在写的进程。
pub(crate) fn recover(studio: &Studio, scope: &str) {
    if scope == "Decks" {
        if !real_dir(&studio.decks(), false).unwrap_or(false) { return; }
        if let Ok(entries) = fs::read_dir(studio.decks()) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    recover(studio, &format!("Decks/{}", entry.file_name().to_string_lossy()));
                }
            }
        }
        return;
    }
    let Some(name) = scope.strip_prefix("Decks/").and_then(|s| s.split('/').next()) else { return };
    if name.starts_with("~$") {
        eprintln!("稿名不能以 ~$ 开头，请改名。");
        return;
    }
    let Ok((name, dir, _)) = folder(studio, name, false) else { return };
    let Ok(_guard) = DeckGuard::take(studio, &name, None) else { return };
    if let Err(e) = record::load(studio, &dir, &name, None, false) {
        eprintln!("演示稿恢复失败：{e}");
    }
}

pub(crate) fn latest(studio: &Studio, path: &str) -> Result<Option<PathBuf>, Rejected> {
    let name = name_arg(path)?;
    let (name, dir, _) = match folder(studio, name, false) {
        Ok(found) => found,
        Err(Rejected::Missing) => return Ok(None),
        Err(e) => return Err(e),
    };
    let _guard = DeckGuard::take(studio, &name, None)?;
    record::load(studio, &dir, &name, None, false)?;
    Ok(version_file(&dir, &name, None)?.map(|(_, file)| dir.join(file)))
}

#[tauri::command]
pub(crate) fn decks_open_latest(
    app: crate::AppHandle, state: tauri::State<'_, crate::AppState>, path: String, file: Option<String>,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let studio = state.studio();
    let target = latest(&studio, &path).map_err(|e| e.to_string())?.or_else(|| {
        let file = file.as_deref()?;
        if crate::studio_index::kind(file) != Some("deck") || crate::studio_index::is_ppt(file)
            || crate::graph::studio_key("deck", file) != path { return None; }
        crate::studio_index::current(&studio, file).ok()?.filter(|(_, m)| m.is_file()).map(|(p, _)| p)
    }).ok_or("还没交过稿。")?;
    app.opener().open_path(target.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|_| "打不开演示稿。".into())
}
