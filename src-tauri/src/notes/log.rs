use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::Path;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::WriteGuard;
use crate::Studio;
use crate::project::undo::{self, Round, Undone};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: String,
    pub at: String,
    pub action: String,
    pub kind: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub title: String,
    pub client: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// 删技能之前是否在手动名单里。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_manual: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<Round>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undoes: Option<String>,
    /// 合并时被并掉的那篇的编号，没有编号的是它原来的路径。早先的没有这一列
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<String>,
    /// 本回落盘后各路径的内容散列；null 表示删除。旧日志没有这一列。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hashes: BTreeMap<String, Option<i64>>,
}

#[derive(Debug, Serialize)]
pub struct LogRow {
    #[serde(flatten)]
    pub entry: LogEntry,
    pub undone: bool,
    pub can_undo: bool,
}

/// 日志里的全部记录（脉数报告、导图改过几次用）
pub(crate) fn entries(studio: &Studio) -> Result<Vec<LogEntry>, String> {
    read(studio)
}

/// 日志超过这么大，下次写之前换一份新的；旧的只留一份（`log.1.jsonl`），读的时候接在前面
const ROTATE_AT: u64 = 4 * 1024 * 1024;
const LOG: &str = "log.jsonl";
const OLD: &str = "log.1.jsonl";
/// 不轮转：盖掉更早那份之前，从里面收下挪过位置的几行，旧名一直认得出
const MOVED: &str = "moved.jsonl";

fn read(studio: &Studio) -> Result<Vec<LogEntry>, String> {
    let dir = studio.root.join(".pith");
    let mut entries: Vec<LogEntry> = Vec::new();
    read_into(&dir.join(MOVED), &mut entries)?;
    let kept = entries.len();
    for name in [OLD, LOG] {
        read_into(&dir.join(name), &mut entries)?;
    }
    // 收下了还没盖掉（停在半路）的两边都有：留带快照的那份
    if kept > 0 {
        let both: HashSet<String> = entries[kept..].iter().map(|e| e.id.clone()).collect();
        let mut at = 0;
        entries.retain(|e| {
            at += 1;
            at > kept || !both.contains(&e.id)
        });
    }
    crate::decks::follow_renames(&studio.decks(), &mut entries);
    Ok(entries)
}

fn read_into<T: serde::de::DeserializeOwned>(path: &Path, entries: &mut Vec<T>) -> Result<(), String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("读不了 Studio 日志：{e}")),
    };
    let mut reported = false;
    for (index, line) in BufReader::new(file).split(b'\n').enumerate() {
        let line = line.map_err(|e| format!("读不了 Studio 日志：{e}"))?;
        match serde_json::from_slice(&line) {
            Ok(entry) => entries.push(entry),
            Err(e) if !reported => {
                eprintln!("Studio 日志第 {} 行格式有误，已跳过坏行：{e}", index + 1);
                reported = true;
            }
            Err(_) => {}
        }
    }
    Ok(())
}

/// 从哪挪到了哪：没了的、有了的路径都有，而且不是同一份
pub(crate) fn moved(entry: &LogEntry) -> bool {
    entry.action == "rename" || (entry.hashes.values().any(Option::is_none) && entry.hashes.values().any(Option::is_some))
}

/// 这条说明哪个位置有东西用着。报告按文件删，看不出整份没了，不算
fn place(entry: &LogEntry) -> Option<&str> {
    match entry.kind.as_str() {
        "report" if gone(entry) => None,
        "map" | "report" => Some(folder_of(&entry.path)),
        _ => Some(&entry.path),
    }
}

fn gone(entry: &LogEntry) -> bool {
    !entry.hashes.is_empty() && entry.hashes.values().all(Option::is_none)
}

/// 早先的合并没记被并的编号，照它的路径上一次归谁认：哪条合并，并掉的是谁
fn guessed(log: &[LogEntry]) -> HashMap<&str, &str> {
    let (mut owner, mut out) = (HashMap::new(), HashMap::new());
    for entry in log.iter().filter(|e| e.kind == "note") {
        let Some(id) = entry.note.as_deref() else { continue };
        if entry.action == "merge" && entry.merged.is_none() {
            let gone = entry.hashes.iter().filter(|(_, hash)| hash.is_none());
            out.extend(gone.filter_map(|(path, _)| owner.get(path.as_str())).filter(|old| **old != id).map(|old| (entry.id.as_str(), *old)));
        }
        owner.insert(entry.path.as_str(), id);
    }
    out
}

/// 更早那份盖掉以后就认不出了：先把认得出的补进去，坏行原样留着
fn fill_merged(dir: &Path) -> Result<(), String> {
    let mut all = Vec::new();
    for name in [MOVED, OLD, LOG] {
        read_into(&dir.join(name), &mut all)?;
    }
    let guessed = guessed(&all);
    for path in [OLD, LOG].map(|name| dir.join(name)) {
        let (mut out, mut filled) = (Vec::new(), false);
        for line in fs::read(&path).unwrap_or_default().split_inclusive(|b| *b == b'\n') {
            match serde_json::from_slice::<LogEntry>(line).ok().and_then(|e| Some((guessed.get(e.id.as_str())?.to_string(), e))) {
                Some((old, entry)) => {
                    serde_json::to_writer(&mut out, &LogEntry { merged: Some(old), ..entry }).map_err(crate::common::err)?;
                    out.push(b'\n');
                    filled = true;
                }
                None => out.extend(line),
            }
        }
        if filled {
            crate::maps::package::write_atomic(&path, &out)?;
        }
    }
    Ok(())
}

/// 更早那份日志就要被盖掉：把里面挪过位置的收进 [`MOVED`]，连同撤掉它们的、腾出来的位置后来又给了谁（只留最后一条）。
/// 停在半路再来一次不会重
fn keep_moved(dir: &Path) -> Result<(), String> {
    let (mut old, mut kept): (Vec<LogEntry>, Vec<LogEntry>) = (Vec::new(), Vec::new());
    read_into(&dir.join(OLD), &mut old)?;
    read_into(&dir.join(MOVED), &mut kept)?;
    let (mut moves, mut left) = (HashSet::new(), HashSet::new());
    for entry in kept.iter().chain(&old).filter(|e| moved(e)) {
        moves.insert(entry.id.clone());
        left.extend(entry.hashes.iter().filter(|(_, hash)| hash.is_none())
            .map(|(path, _)| if matches!(entry.kind.as_str(), "map" | "report") { folder_of(path) } else { path }.to_string()));
    }
    old.reverse();
    old.retain(|e| moves.contains(&e.id) || e.undoes.as_ref().is_some_and(|id| moves.contains(id)) || place(e).is_some_and(|path| left.remove(path)));
    old.reverse();
    if old.is_empty() {
        return Ok(());
    }
    let kept: HashSet<String> = kept.into_iter().map(|e| e.id).collect();
    let mut file = open_file(&dir.join(MOVED))?;
    for entry in old.into_iter().filter(|e| !kept.contains(&e.id)) {
        append(&mut file, &LogEntry { round: None, ..entry })?;
    }
    Ok(())
}

/// 名字、编号现在归谁
pub(crate) enum Now<'a> {
    /// 实验、笔记（待办、问卷）的编号
    Id(&'a str),
    /// `Maps/<名>`、`Reports/<名>`、`Decks/<名>`
    Folder(&'a str),
}

/// 路径在哪个文件夹里（`Maps/<名>`）
pub(crate) fn folder_of(path: &str) -> &str {
    path.match_indices('/').nth(1).map_or(path, |(at, _)| &path[..at])
}

/// 导图、报告改名的那条：从哪个文件夹到哪个
fn folder_move(entry: &LogEntry) -> Option<(&str, &str)> {
    let side = |gone: bool| {
        let mut all = entry.hashes.iter().filter(|(_, hash)| hash.is_none() == gone).map(|(path, _)| folder_of(path));
        let first = all.next()?;
        all.all(|x| x == first).then_some(first)
    };
    side(true).zip(side(false)).filter(|(from, to)| from != to)
}

/// 日志里用过的名字（带目录、不带 `.md` 的写法，和光一个名字）、并进别篇的笔记的编号，现在各认到谁。
/// 一个名字先后给过几份的，归最后那份，那份没了就谁也不归；连着改几次一路接上。`now` 交回现在的那份，不在了是 `None`
pub(crate) fn aliases<T: Clone>(log: &[LogEntry], now: impl Fn(Now<'_>) -> Option<T>) -> HashMap<String, T> {
    let undone: HashSet<&str> = log.iter().filter(|e| e.action == "undo").filter_map(|e| e.undoes.as_deref()).collect();
    let guessed = guessed(log);
    let log: Vec<_> = log.iter().filter(|e| e.action != "merge" || !undone.contains(e.id.as_str())).collect();
    let merged: HashMap<&str, &str> = log.iter().filter(|e| e.action == "merge")
        .filter_map(|e| Some((e.merged.as_deref().or_else(|| guessed.get(e.id.as_str()).copied())?, e.note.as_deref()?))).collect();
    let by_id = |id: &str| {
        let mut id = id;
        for _ in 0..=merged.len() {
            if let Some(found) = now(Now::Id(id)) {
                return Some(found);
            }
            id = merged.get(id)?;
        }
        None
    };

    // 没了的也占着名字，不让更早的那份认回去
    let mut out: HashMap<String, Option<T>> = HashMap::new();
    let mut put = |path: &str, bare: &str, to: &Option<T>| for key in [path, bare] {
        if !out.contains_key(key) {
            out.insert(key.to_string(), to.clone());
        }
    };
    let bare = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
    // 从后往前：看到这里时，那时的文件夹名现在叫什么；`None` 是后来没了，叫这个名字的是另一份
    let mut names: HashMap<&str, Option<&str>> = HashMap::new();
    for entry in log.iter().rev() {
        match entry.kind.as_str() {
            "lab" => {
                let to = entry.note.as_deref().and_then(by_id);
                for name in std::iter::once(&entry.path).chain(entry.hashes.keys()).filter_map(|path| crate::lab::net::folder(path)) {
                    put(&format!("{}/{name}", crate::lab::TREE), name, &to);
                }
            },
            "note" => {
                let to = entry.note.as_deref().and_then(by_id);
                // 改名、合并连带改了双链的别的笔记也在散列里，那几份的名字不是它的
                let gone = entry.hashes.iter().filter(|(_, hash)| hash.is_none()).map(|(path, _)| path);
                for path in std::iter::once(&entry.path).chain(gone) {
                    let path = path.strip_suffix(".md").unwrap_or(path);
                    put(path, &bare(path), &to);
                }
            },
            // 稿自己的日志已经跟到现在的名字（`decks::follow_renames`），`note` 是旧名
            "deck" => if entry.action == "rename" && let Some(old) = &entry.note {
                put(&format!("Decks/{old}"), old, &now(Now::Folder(folder_of(&entry.path))));
            },
            "map" | "report" => {
                if let Some((from, to)) = folder_move(entry) {
                    let current = names.insert(to, None).unwrap_or(Some(to));
                    names.insert(from, current);
                    // 光写名字的双链本来就不认导图、报告
                    let from = from.strip_suffix(".md").unwrap_or(from);
                    put(from, from, &current.and_then(|name| now(Now::Folder(name))));
                    continue;
                }
                if entry.kind == "map" && gone(entry) {
                    names.insert(folder_of(&entry.path), None);
                }
                if let Some(folder) = place(entry) {
                    let bare = folder.strip_suffix(".md").unwrap_or(folder);
                    put(bare, bare, &now(Now::Folder(folder)));
                }
            }
            _ => {}
        }
    }
    for (old, id) in &merged {
        put(old, old, &by_id(id));
    }
    out.into_iter().filter_map(|(name, to)| Some((name, to?))).collect()
}

/// 撤过的那几条的编号。界面每次交回对话都要，只取两列
pub(crate) fn undone(studio: &Studio) -> Result<HashSet<String>, String> {
    #[derive(Deserialize)]
    struct Undo {
        action: String,
        undoes: Option<String>,
    }
    let mut rows = recent::<Undo>(studio)?;
    read_into(&studio.root.join(".pith").join(MOVED), &mut rows)?;
    Ok(rows.into_iter().filter(|e| e.action == "undo").filter_map(|e| e.undoes).collect())
}

/// 还没轮转掉的
fn recent<T: serde::de::DeserializeOwned>(studio: &Studio) -> Result<Vec<T>, String> {
    let mut rows = Vec::new();
    for name in [OLD, LOG] {
        read_into(&studio.root.join(".pith").join(name), &mut rows)?;
    }
    Ok(rows)
}

pub(crate) fn recent_hashes(studio: &Studio) -> Result<BTreeMap<String, Option<i64>>, String> {
    let now = SystemTime::now();
    let start = crate::text::iso_of(now - Duration::from_secs(60));
    let end = crate::text::iso_of(now);
    let mut hashes = BTreeMap::new();
    for entry in read(studio)?.into_iter().filter(|entry| entry.at >= start && entry.at <= end) {
        hashes.extend(entry.hashes);
    }
    Ok(hashes)
}

pub(crate) fn open(studio: &Studio) -> Result<File, String> {
    let dir = studio.root.join(".pith");
    fs::create_dir_all(&dir).map_err(|e| format!("建不了 Studio 日志目录：{e}"))?;
    if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return Err("Studio 日志目录请用实际文件夹。".into());
    }
    // 调用方持有写锁：太大了先把这份挪成旧的（盖掉更早的那份）
    let path = dir.join(LOG);
    if fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() > ROTATE_AT)
        && !fs::symlink_metadata(dir.join(OLD)).is_ok_and(|m| m.is_symlink() || m.is_dir())
        && let Err(e) = fill_merged(&dir).and_then(|()| keep_moved(&dir)).and_then(|()| fs::rename(&path, dir.join(OLD)).map_err(crate::common::err))
    {
        eprintln!("Studio 日志没换成新的一份：{e}");
    }
    open_file(&path)
}

fn open_file(path: &Path) -> Result<File, String> {
    use std::os::unix::fs::OpenOptionsExt;

    let file = OpenOptions::new().create(true).read(true).append(true).custom_flags(libc::O_NOFOLLOW).open(path)
        .map_err(|e| format!("打不开 Studio 日志：{e}"))?;
    // O_NOFOLLOW 挡不住硬链接：多个名字指着同一份的不追加
    use std::os::unix::fs::MetadataExt;
    match file.metadata() {
        Ok(meta) if meta.is_file() && meta.nlink() == 1 => Ok(file),
        Ok(_) => Err("打不开 Studio 日志：须为单独的实际文件。".into()),
        Err(e) => Err(format!("打不开 Studio 日志：{e}")),
    }
}

pub(crate) fn append(file: &mut File, entry: &LogEntry) -> Result<(), String> {
    append_all(file, std::slice::from_ref(entry))
}

/// 几条一起记，要么全记上、要么一条都没有
pub(crate) fn append_all(file: &mut File, entries: &[LogEntry]) -> Result<(), String> {
    let mut line = Vec::new();
    for entry in entries {
        serde_json::to_writer(&mut line, entry).map_err(|e| format!("记不下 Studio 日志：{e}"))?;
        line.push(b'\n');
    }
    let len = file.metadata().map_err(|e| format!("读不了 Studio 日志：{e}"))?.len();
    use std::os::unix::fs::FileExt;
    if len > 0 {
        let mut last = [0];
        file.read_exact_at(&mut last, len - 1).map_err(|e| format!("读不了 Studio 日志：{e}"))?;
        if last[0] != b'\n' { line.insert(0, b'\n'); }
    }
    file.write_all(&line).and_then(|_| file.sync_all()).map_err(|e| {
        if let Err(cleanup) = file.set_len(len) {
            eprintln!("Studio 日志没记全的几行没清掉：{cleanup}");
        }
        format!("记不下 Studio 日志：{e}")
    })
}

/// 实验改名没有快照，照日志里的新旧位置挪回去
fn moves_back(entry: &LogEntry) -> bool {
    entry.kind == "lab" && entry.action == "rename" && !entry.hashes.is_empty()
}

/// 外面连着改同一章，隔不到十分钟的算一阵
fn close(earlier: &str, later: &str) -> bool {
    let secs = crate::import::intake::text_secs;
    (0..600).contains(&(secs(later) - secs(earlier)))
}

pub fn log_list(studio: &Studio, limit: usize) -> Result<Vec<LogRow>, String> {
    let _guard = WriteGuard::take(studio)?;
    let entries = read(studio)?;
    let mut undone = HashSet::new();
    let mut rows = Vec::new();
    // 每一章后面紧接着的那次外面的改动：（时刻, 能不能撤）
    let mut next: HashMap<String, (String, bool)> = HashMap::new();
    for entry in entries.into_iter().rev() {
        if rows.len() >= limit {
            break;
        }
        let was_undone = undone.contains(&entry.id);
        if entry.action == "undo" && let Some(id) = &entry.undoes {
            undone.insert(id.clone());
        }
        let can_undo = (entry.round.as_ref().is_some_and(|r| !undo::outdated(r)) || moves_back(&entry)) && !was_undone;
        if entry.kind == "report" {
            let outside = entry.action == "external" && entry.hashes.len() == 1 && !was_undone;
            let later = next.remove(&entry.path).filter(|_| outside);
            for path in entry.hashes.keys() {
                next.remove(path);
            }
            if outside {
                next.insert(entry.path.clone(), (entry.at.clone(), can_undo));
            }
            // 边写边存的一章只列最近一次；撤掉它，前一次就露出来，一份都不丢
            if later.is_some_and(|(at, undoable)| (undoable || !can_undo) && close(&entry.at, &at)) {
                continue;
            }
        }
        rows.push(LogRow { can_undo, undone: was_undone, entry });
    }
    Ok(rows)
}

/// 设置里的快捷撤回，从同一份日志找最近仍能撤回的一条。
pub(crate) fn latest_undoable(studio: &Studio, kind: &str) -> Result<Option<LogRow>, String> {
    Ok(log_list(studio, usize::MAX)?.into_iter().find(|row| {
        row.entry.kind == kind && row.can_undo
            // 技能墙只撤技能正本的改动，演示稿偏好、母版仍在数据撤回。
            && (kind != "skill" || crate::studio_index::kind(&row.entry.path) == Some("skill"))
    }))
}

/// `root` 下 `rel` 所在的各级文件夹里有软链接（不在的那几级不算）
fn linked_dir(root: &Path, rel: &str) -> bool {
    let full = root.join(rel);
    let mut at = full.parent();
    while let Some(dir) = at.filter(|d| d.starts_with(root) && *d != root) {
        if fs::symlink_metadata(dir).is_ok_and(|m| m.is_symlink()) {
            return true;
        }
        at = dir.parent();
    }
    false
}

/// 撤销删技能时恢复「自己用」。先拿写锁再读，免得盖掉同时改的别的技能
fn restore_manual(c: &rusqlite::Connection, name: &str, manual: bool) -> Result<(), String> {
    let tx = rusqlite::Transaction::new_unchecked(c, rusqlite::TransactionBehavior::Immediate).map_err(crate::common::err)?;
    crate::skills::set_auto_in(&tx, name, !manual)?;
    tx.commit().map_err(crate::common::err)
}

/// 为撤回建的文件夹：没撤成就收走（有东西的收不掉）
struct Made(Vec<std::path::PathBuf>);

impl Drop for Made {
    fn drop(&mut self) {
        for dir in self.0.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

pub(crate) const MISSING_LOG: &str = "找不到这条 Studio 日志。";

/// 撤回成功为 true，先前已经撤回为 false。
pub fn log_undo(data: &Path, studio: &Studio, entry_id: &str) -> Result<bool, String> {
    // 稿锁先于 Studio 写锁；拿到后再核对日志是否已经撤过。
    let _deck = if let Some(entry) = read(studio)?.into_iter().rev().find(|e| e.id == entry_id && e.kind == "deck" && e.round.is_some()) {
        let (name, _) = crate::decks::split_ref(&entry.path).map_err(|e| e.to_string())?;
        // 盯盘恢复时会握一下稿锁，等它一秒
        let mut tries = 0;
        Some(loop {
            match crate::decks::DeckGuard::take(studio, name, None) {
                Err(crate::decks::Rejected::Refused(_)) if tries < 40 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                guard => break guard.map_err(|e| e.to_string())?,
            }
        })
    } else { None };
    let _guard = WriteGuard::take(studio)?;
    let entries = read(studio)?;
    let mut later = entries.iter().rev();
    let entry = loop {
        let entry = later.next().ok_or(MISSING_LOG)?;
        if entry.id == entry_id {
            break entry;
        }
        if entry.action == "undo" && entry.undoes.as_deref() == Some(entry_id) {
            return Ok(false);
        }
    };
    if entry.kind == "deck" && entry.round.is_some() && _deck.is_none() { return Err(MISSING_LOG.into()); }
    if moves_back(entry) {
        return crate::lab::commands::undo_rename(data, studio, entry).map(|()| true);
    }
    let Some(round) = &entry.round else {
        // 只剩收进 `MOVED` 的那行：和轮转掉的一样，过期了
        let kept = recent::<LogEntry>(studio)?.iter().any(|e| e.id == entry_id);
        return Err(if kept { "这条日志没有快照，撤不了。" } else { MISSING_LOG }.into());
    };
    let tree = match (entry.kind.as_str(), entry.path.split_once('/')) {
        ("note", Some(("Notes", _))) => "Notes",
        ("skill", Some(("Skills", _))) => "Skills",
        ("map", Some(("Maps", _))) => "Maps",
        ("deck", Some(("Decks", _))) => {
            let (folder, _) = entry.path.rsplit_once('/').ok_or("演示稿日志的位置有误。")?;
            if folder == "Decks" || folder["Decks/".len()..].contains('/') {
                return Err("演示稿日志的位置有误。".into());
            }
            folder
        }
        // 章节可以在子文件夹里：快照拍的是整个报告文件夹
        ("report", Some(("Reports", rest))) if rest.contains('/') => folder_of(&entry.path),
        ("report", _) => return Err("报告日志的位置有误。".into()),
        ("lab", Some(("WonderLab", _))) => {
            let (folder, _) = entry.path.rsplit_once('/').ok_or("实验日志的位置有误。")?;
            if folder == "WonderLab" || folder["WonderLab/".len()..].contains('/') {
                return Err("实验日志的位置有误。".into());
            }
            folder
        }
        ("chat", Some(("Chats", _))) => {
            // 摘要可以放在子文件夹里：快照拍的是整个 `Chats/<家>`
            let folder = folder_of(&entry.path);
            if folder == entry.path {
                return Err("对话日志缺少家族目录。".into());
            }
            folder
        }
        _ => return Err("Studio 日志的位置有误。".into()),
    };
    let dir = studio.abs(tree).filter(|_| crate::studio_index::visible(tree)).ok_or("Studio 日志的位置有误。")?;
    // 实验的两份是一对：后来只改了另一份的，单撤这一回会拼出没检查过的一对
    if entry.kind == "lab" && entry.hashes.iter().any(|(rel, hash)| {
        studio.abs(rel).filter(|p| p.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= 1024 * 1024))
            .and_then(|p| fs::read_to_string(p).ok()).map(|text| crate::kb::index::sig(&text)) != *hash
    }) {
        return Err("这个实验后来又改过，先撤后面那一回。".into());
    }
    // 删掉的实验：文件夹整个进了废纸篓，先建回来
    let mut made = Made(Vec::new());
    if entry.kind == "lab" && entry.action == "delete" {
        crate::lab::commands::free_to_return(data, studio, entry)?;
        crate::studio::real_dirs_noting(&studio.root, tree, &mut made.0)?;
    }
    if round.project != undo::STUDIO || round.folders.len() != 1 || Path::new(&round.folders[0].root) != dir
        || !crate::studio_index::current(studio, tree).map_err(crate::common::err)?.is_some_and(|(_, m)| m.is_dir())
    {
        return Err("Studio 目录已变，撤不了这条日志。".into());
    }
    // 导图共用一个快照，改了名的在上面看不出来：文件不在原处不等于撤过了
    if entry.kind == "map" && round.files.iter().any(|f| f.kind == "create" && entry.path == format!("Maps/{}", f.path))
        && studio.abs(&entry.path).is_none_or(|p| p.parent().is_none_or(|d| d.symlink_metadata().is_err()))
    {
        return Err("导图改了名或者已经删掉，撤不了这条日志。".into());
    }
    // 子文件夹换成了软链接：撤回会写到链接指的地方去
    if round.files.iter().any(|f| linked_dir(&dir, &f.path)) {
        return Err("Studio 里的文件夹换成了软链接，撤不了这条日志。".into());
    }

    let mut log = open(studio)?;
    let mut reverted = LogEntry {
        id: crate::common::new_uid()?, at: crate::text::now_iso(), action: "undo".into(),
        round: None, undoes: Some(entry.id.clone()), skill_manual: None, hashes: BTreeMap::new(),
        ..entry.clone()
    };
    let manual = entry.skill_manual.filter(|_| entry.kind == "skill" && entry.action == "delete");
    let _restore = manual.map(|_| crate::backup::restore_lock::shared(data)).transpose()?;
    let settings = if manual.is_some() {
        let c = rusqlite::Connection::open_with_flags(crate::paths::DataPaths::new(data.to_path_buf()).library_db, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(crate::common::err)?;
        let version = crate::db::user_version(&c)?;
        if version > crate::db::latest() { return Err(crate::db::newer_version(version, crate::db::latest())); }
        crate::db::configure(&c)?;
        Some(c)
    } else { None };
    // 删技能的撤销分两步：文件、设置。上次停在两步之间的（文件已经回来、日志没记），这次只补后一步
    let undone = if manual.is_some() && undo::already_back(data, round)? {
        Undone::Done(0)
    } else if entry.kind == "map" && entry.action == "import" {
        crate::maps::package::undo_import(data, studio, entry, round)?
    } else if entry.kind == "deck" {
        crate::decks::undo(data, studio, entry, &mut log)?
    } else if entry.kind == "report" && entry.action == "typeset" {
        crate::reports::undo_typeset(data, studio, entry)?
    } else if entry.kind == "report" && entry.action == "fork" {
        crate::reports::fork::undo(data, studio, entry)?
    } else if entry.kind == "report" && entry.action == "round" {
        crate::reports::round::undo(data, studio, entry, round)?
    } else if entry.kind == "report" {
        crate::reports::undo_write(data, studio, round)?
    } else {
        undo::undo(data, Some(studio), round, false)?
    };
    match undone {
        Undone::Done(_) => {
            let paths: Vec<_> = round.files.iter().map(|f| format!("{tree}/{}", f.path)).collect();
            for rel in &paths {
                if let Some(p) = studio.abs(rel) {
                    let hash = match fs::read_to_string(p) {
                        Ok(text) => Some(crate::kb::index::sig(&text)),
                        Err(e) if e.kind() == ErrorKind::NotFound => None,
                        Err(_) => continue,
                    };
                    reverted.hashes.insert(rel.clone(), hash);
                    crate::studio_watch::wrote(studio, rel, hash);
                }
            }
            if let Err(e) = crate::studio_index::open(data).and_then(|c| crate::studio_index::sync(&c, studio, &paths, entry.kind == "deck", false)) {
                eprintln!("撤回后的文件没建好索引：{e}");
            }
            // 文件撤完才开写事务，不让 Git 那一步占着库；没存上就不记日志，这条还能再撤
            if let (Some(c), Some(manual)) = (&settings, manual) {
                restore_manual(c, &entry.title, manual).map_err(|e| format!("文件已撤回，「自己用」没恢复，请再撤一次：{e}"))?;
            }
            append(&mut log, &reverted).map(|()| true).map_err(|e| format!("文件已撤回，{e}"))
        }
        Undone::Conflict(paths) => Err(format!("后来又改过：{}", paths.join("、"))),
    }
}
