use std::collections::{BTreeMap, HashSet};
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

fn read(studio: &Studio) -> Result<Vec<LogEntry>, String> {
    let mut entries = Vec::new();
    for name in [OLD, LOG] {
        read_into(&studio.root.join(".pith").join(name), &mut entries)?;
    }
    crate::decks::follow_renames(&studio.decks(), &mut entries);
    Ok(entries)
}

fn read_into(path: &Path, entries: &mut Vec<LogEntry>) -> Result<(), String> {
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
    use std::os::unix::fs::OpenOptionsExt;

    let dir = studio.root.join(".pith");
    fs::create_dir_all(&dir).map_err(|e| format!("建不了 Studio 日志目录：{e}"))?;
    if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return Err("Studio 日志目录请用实际文件夹。".into());
    }
    // 调用方持有写锁：太大了先把这份挪成旧的（盖掉更早的那份）
    let path = dir.join(LOG);
    if fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() > ROTATE_AT)
        && !fs::symlink_metadata(dir.join(OLD)).is_ok_and(|m| m.is_symlink() || m.is_dir())
        && let Err(e) = fs::rename(&path, dir.join(OLD))
    {
        eprintln!("Studio 日志没换成新的一份：{e}");
    }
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
    let mut line = serde_json::to_vec(entry).map_err(|e| format!("记不下 Studio 日志：{e}"))?;
    line.push(b'\n');
    let len = file.metadata().map_err(|e| format!("读不了 Studio 日志：{e}"))?.len();
    use std::os::unix::fs::FileExt;
    if len > 0 {
        let mut last = [0];
        file.read_exact_at(&mut last, len - 1).map_err(|e| format!("读不了 Studio 日志：{e}"))?;
        if last[0] != b'\n' { line.insert(0, b'\n'); }
    }
    file.write_all(&line).and_then(|_| file.sync_all()).map_err(|e| {
        if let Err(cleanup) = file.set_len(len) {
            eprintln!("Studio 日志末行没清掉：{cleanup}");
        }
        format!("记不下 Studio 日志：{e}")
    })
}

pub fn log_list(studio: &Studio, limit: usize) -> Result<Vec<LogRow>, String> {
    let _guard = WriteGuard::take(studio)?;
    let entries = read(studio)?;
    let mut undone = HashSet::new();
    let mut rows = Vec::new();
    for entry in entries.into_iter().rev().take(limit) {
        let was_undone = undone.contains(&entry.id);
        if entry.action == "undo" && let Some(id) = &entry.undoes {
            undone.insert(id.clone());
        }
        rows.push(LogRow { can_undo: entry.round.is_some() && !was_undone, undone: was_undone, entry });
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

pub(crate) const MISSING_LOG: &str = "找不到这条 Studio 日志。";

/// 撤回成功为 true，先前已经撤回为 false。
pub fn log_undo(data: &Path, studio: &Studio, entry_id: &str) -> Result<bool, String> {
    // 稿锁先于 Studio 写锁；拿到后再核对日志是否已经撤过。
    let _deck = if let Some(entry) = read(studio)?.into_iter().rev().find(|e| e.id == entry_id && e.kind == "deck") {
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
    if entry.kind == "deck" && _deck.is_none() { return Err(MISSING_LOG.into()); }
    let round = entry.round.as_ref().ok_or("这条日志没有快照，撤不了。")?;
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
        ("report", Some(("Reports", _))) => {
            let (folder, _) = entry.path.rsplit_once('/').ok_or("报告日志的位置有误。")?;
            if folder == "Reports" || folder["Reports/".len()..].contains('/') {
                return Err("报告日志的位置有误。".into());
            }
            folder
        }
        ("lab", Some(("WonderLab", _))) => {
            let (folder, _) = entry.path.rsplit_once('/').ok_or("实验日志的位置有误。")?;
            if folder == "WonderLab" || folder["WonderLab/".len()..].contains('/') {
                return Err("实验日志的位置有误。".into());
            }
            folder
        }
        ("chat", Some(("Chats", _))) => {
            let (folder, _) = entry.path.rsplit_once('/').ok_or("对话日志的位置有误。")?;
            if folder == "Chats" {
                return Err("对话日志缺少家族目录。".into());
            }
            folder
        }
        _ => return Err("Studio 日志的位置有误。".into()),
    };
    let dir = studio.abs(tree).filter(|_| crate::studio_index::visible(tree)).ok_or("Studio 日志的位置有误。")?;
    if round.project != undo::STUDIO || round.folders.len() != 1 || Path::new(&round.folders[0].root) != dir
        || !crate::studio_index::current(studio, tree).map_err(crate::common::err)?.is_some_and(|(_, m)| m.is_dir())
    {
        return Err("Studio 目录已变，撤不了这条日志。".into());
    }
    // 实验的两份是一对：后来只改了另一份的，单撤这一回会拼出没检查过的一对
    if entry.kind == "lab" && entry.hashes.iter().any(|(rel, hash)| {
        studio.abs(rel).filter(|p| p.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= 1024 * 1024))
            .and_then(|p| fs::read_to_string(p).ok()).map(|text| crate::kb::index::sig(&text)) != *hash
    }) {
        return Err("这个实验后来又改过，先撤后面那一回。".into());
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
