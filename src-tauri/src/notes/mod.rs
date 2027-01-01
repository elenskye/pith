//! Studio 笔记的 Markdown、改名和撤回。
pub(crate) mod conflict;
pub(crate) mod form;
pub(crate) mod log;
pub(crate) mod markdown;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write as _};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};

use serde::Serialize;
use serde_json::json;
use yaml_rust2::Yaml;

use crate::Studio;
use crate::common::Flocked;
use crate::local::LocalModels;
use crate::project::undo;
use crate::{studio_index, studio_watch};

pub(crate) use conflict::{Conflict, Seen};
pub use log::{LogEntry, LogRow, log_list, log_undo};
pub use markdown::{LinkTarget, WikiLink, section_key, wiki_links};
use markdown::{split_head, validate, yaml};

/// 串行分配编号、拍快照和记日志。
pub(crate) static WRITING: Mutex<()> = Mutex::new(());

/// 这个 Studio 的进程内写锁。一个进程只有一个 Studio，就是 [`WRITING`]
#[cfg(not(test))]
pub(crate) fn writing(_: &Studio) -> &'static Mutex<()> {
    &WRITING
}

/// 测试里几十个 Studio 同时在写，各用各的：共用一把的话，`try_take` 会一直抢不过别的测试
#[cfg(test)]
pub(crate) fn writing(studio: &Studio) -> &'static Mutex<()> {
    static LOCKS: Mutex<BTreeMap<PathBuf, &'static Mutex<()>>> = Mutex::new(BTreeMap::new());
    LOCKS.lock().unwrap_or_else(|e| e.into_inner()).entry(studio.root.clone()).or_insert_with(|| Box::leak(Box::default()))
}

const SCAN_BYTES: u64 = 8 * 1024;
/// 头部比 `SCAN_BYTES` 还长的，再读到这么多
const HEAD_BYTES: u64 = 256 * 1024;

/// 不会被取消的那些写（App 自己的、测试）
pub(crate) static NEVER: AtomicBool = AtomicBool::new(false);

/// 先拿进程内的写锁，再拿 Studio 的文件锁。需要主库时，最后才拿库锁。
pub(crate) struct WriteGuard {
    _file: Flocked,
    _local: MutexGuard<'static, ()>,
}

impl WriteGuard {
    pub(crate) fn take(studio: &Studio) -> Result<Self, String> {
        let local = writing(studio).lock().map_err(|_| "Studio 暂不能写，请重开 Pith。")?;
        let file = Self::open_lock(studio)?;
        flock(&file, libc::LOCK_EX).map_err(|e| format!("Studio 写锁拿不到：{e}"))?;
        Ok(Self { _file: Flocked(file), _local: local })
    }

    /// 同 [`Self::take`]；等锁的工夫被取消了就放手，什么都还没写
    pub(crate) fn take_unless(studio: &Studio, stop: &AtomicBool) -> Result<Self, String> {
        let guard = Self::take(studio)?;
        if stop.load(Ordering::Relaxed) { Err("已取消。".into()) } else { Ok(guard) }
    }

    pub(crate) fn try_take(studio: &Studio) -> Result<Option<Self>, String> {
        let local = match writing(studio).try_lock() {
            Ok(local) => local,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Poisoned(_)) => return Err("Studio 暂不能写，请重开 Pith。".into()),
        };
        let file = Self::open_lock(studio)?;
        match flock(&file, libc::LOCK_EX | libc::LOCK_NB) {
            Ok(()) => Ok(Some(Self { _file: Flocked(file), _local: local })),
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(format!("Studio 写锁拿不到：{e}")),
        }
    }

    fn open_lock(studio: &Studio) -> Result<File, String> {
        let dir = studio.root.join(".pith");
        fs::create_dir_all(&dir).map_err(crate::common::err)?;
        if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
            return Err("Studio 的 .pith 请用实际文件夹。".into());
        }
        OpenOptions::new().create(true).truncate(false).write(true)
            .custom_flags(libc::O_NOFOLLOW).open(dir.join("write.lock")).map_err(crate::common::err)
    }
}

fn flock(file: &File, operation: libc::c_int) -> std::io::Result<()> {
    loop {
        // File 在调用期间保持 fd 有效，关闭 fd 时 flock 自动释放。
        if unsafe { libc::flock(file.as_raw_fd(), operation) } == 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[derive(Debug, Default)]
pub struct Draft {
    pub claim: String,
    pub answers: Vec<String>,
    pub as_of: Option<String>,
    pub confidence: String,
    /// 取代了哪几篇（编号，没有重的）
    pub supersedes: Vec<String>,
    pub body: String,
}

#[derive(Debug, Serialize)]
pub struct Saved {
    pub id: String,
    /// 相对 Studio 的路径
    pub path: String,
    pub warnings: Vec<String>,
    pub similar: Vec<String>,
    #[serde(skip)]
    pub(crate) changed: Vec<String>,
    /// 存成的那一版。交稿的没看到全文（待办里留着站主填的）就不给，接着改要先读
    #[serde(skip)]
    pub(crate) rev: Option<String>,
    /// 和已有的一字不差、什么都没写时是空的
    #[serde(skip)]
    pub(crate) log_id: Option<String>,
}

/// 调用方持有 Studio 写锁；删除和撤回文件都不退回编号。
pub(crate) fn next_serial(studio: &Studio, prefix: &str, day: &str, on_disk_max: u32) -> Result<u32, String> {
    let path = studio.root.join(".pith/ids.json");
    // 坏了的当没有（磁盘上的最大号兜底）；编号带日期，过去的日子不留
    let mut ids: BTreeMap<String, u32> = match OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&path) {
        Ok(file) => serde_json::from_reader(file).unwrap_or_default(),
        Err(e) if e.kind() == ErrorKind::NotFound => BTreeMap::new(),
        Err(e) => return Err(format!("读不了 Studio 编号：{e}")),
    };
    ids.retain(|key, _| key.rsplit('-').next().is_some_and(|d| d >= day));
    let key = format!("{prefix}-{day}");
    let number = ids.get(&key).copied().unwrap_or(0).max(on_disk_max).checked_add(1)
        .ok_or("Studio 编号已用完。")?;
    ids.insert(key, number);
    let bytes = serde_json::to_vec(&ids).map_err(crate::common::err)?;
    let tmp = path.with_extension(format!("{}.tmp", crate::common::new_uid()?));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)
        .map_err(|e| format!("存不了 Studio 编号：{e}"))?;
    file.write_all(&bytes).and_then(|_| fs::rename(&tmp, &path)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("存不了 Studio 编号：{e}")
    })?;
    Ok(number)
}

pub(crate) fn id_parts(id: &str) -> Option<(&str, u32)> {
    let (day, number) = id.strip_prefix("n-")?.split_once('-')?;
    if day.len() != 8 || !day.bytes().all(|b| b.is_ascii_digit()) || number.len() != 4 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((day, number.parse().ok()?))
}

pub(crate) struct Existing {
    pub(crate) path: PathBuf,
    pub(crate) id: Option<String>,
    claim: Option<String>,
    /// 待办、问卷（`form`）
    form: bool,
    /// 头部 `supersedes`（一个或一串编号）
    pub(crate) supersedes: Vec<String>,
    /// 头部全部字段；没有头部、读不出的是 `Null`
    pub(crate) fields: Yaml,
}

/// 写下 `id` 取代 `start` 以后，沿取代关系能不能绕回 `id`（互相取代、更长的环）。
/// `drop`：合并时被并掉的编号（别的笔记指向它的改成 `id`）。交回绕回来之前经过的那篇
fn cycle(notes: &[Existing], id: &str, start: &[&str], drop: Option<&str>) -> Option<String> {
    let mut next: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for n in notes {
        let Some(nid) = n.id.as_deref().filter(|nid| *nid != id && Some(*nid) != drop) else { continue };
        let out = next.entry(nid).or_default();
        out.extend(n.supersedes.iter().map(|s| if Some(s.as_str()) == drop { id } else { s.as_str() }));
    }
    let mut seen = HashSet::new();
    let mut queue: Vec<(&str, &str)> = start.iter().map(|s| (*s, *s)).collect();
    while let Some((at, via)) = queue.pop() {
        if at == id {
            return Some(via.to_string());
        }
        if seen.insert(at) {
            queue.extend(next.get(at).into_iter().flatten().map(|n| (*n, at)));
        }
    }
    None
}

pub(crate) fn scan(studio: &Studio) -> Result<Vec<Existing>, String> {
    let mut files = std::collections::BTreeMap::new();
    studio_index::collect(studio, "Notes", &mut files).map_err(crate::common::err)?;
    let mut notes = Vec::new();
    for (path, _) in files.into_values() {
        let head = |most: u64| {
            let mut bytes = Vec::new();
            File::open(&path).and_then(|f| f.take(most).read_to_end(&mut bytes)).map(|_| String::from_utf8_lossy(&bytes).into_owned())
        };
        let mut text = match head(SCAN_BYTES) {
            Ok(text) => text,
            // 列完目录才被删、改名的
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("读不了笔记 {}：{e}", path.display())),
        };
        if text.len() as u64 >= SCAN_BYTES && split_head(&text).is_err() && let Ok(more) = head(HEAD_BYTES) {
            text = more;
        }
        let head = match split_head(&text) {
            Ok((head, _)) => head,
            // 程序写的 id 永远在第一行，头部很长时也能取到。
            Err(_) => text.lines().nth(1).filter(|line| line.starts_with("id:")).unwrap_or_default(),
        };
        let fields = yaml(head).unwrap_or(Yaml::Null);
        let id = fields["id"].as_str().map(str::to_string);
        let supersedes = superseded(&fields);
        let claim = fields["claim"].as_str().map(str::to_string);
        let form = form::kind_of(&fields).is_some();
        notes.push(Existing { path, id, claim, form, supersedes, fields });
    }
    Ok(notes)
}

fn note_path(dir: &Path, claim: &str, old: Option<&Path>) -> Result<PathBuf, EditError> {
    let clean: String = claim.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')).collect();
    let spaced = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let stem = spaced.trim_matches([' ', '.']);
    if stem.is_empty() {
        return Err(EditError::Rejected("claim 清洗后没有可用的文件名，请补上文字。".into()));
    }

    let mut number = 1;
    let mut max_chars: usize = 100;
    loop {
        let suffix = if number == 1 { String::new() } else { format!(" ({number})") };
        let base: String = stem.chars().take(max_chars - suffix.len()).collect();
        let path = dir.join(format!("{}{suffix}.md", base.trim_end_matches([' ', '.'])));
        if old == Some(path.as_path()) {
            return Ok(path);
        }
        match fs::symlink_metadata(&path) {
            Ok(_) => number += 1,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(path),
            // 有些 Studio 所在的磁盘还有文件名的字节上限。
            Err(e) if e.raw_os_error() == Some(libc::ENAMETOOLONG) && base.len() > 1 => max_chars = base.chars().count() + suffix.len() - 1,
            Err(e) => return Err(format!("用不了笔记文件名：{e}").into()),
        }
    }
}

struct Header<'a> {
    id: &'a str,
    claim: &'a str,
    answers: &'a [String],
    as_of: Option<&'a str>,
    confidence: &'a str,
    sources: Vec<String>,
    supersedes: &'a [String],
    /// 实验的快照（`lab::snap`）：哪个实验、哪组参数
    lab: Option<serde_json::Value>,
    client: &'a str,
    model: &'a str,
    created: &'a str,
    updated: &'a str,
    edits: u64,
}

impl Header<'_> {
    fn render(&self, body: &str) -> String {
        let mut out = String::from("---\n");
        let mut field = |key, value| out.push_str(&format!("{key}: {value}\n"));
        field("id", json!(self.id));
        field("claim", json!(self.claim));
        if !self.answers.is_empty() {
            field("answers", json!(self.answers));
        }
        if let Some(as_of) = self.as_of {
            field("as_of", json!(as_of));
        }
        field("confidence", json!(self.confidence));
        field("sources", json!(self.sources));
        match self.supersedes {
            [] => {}
            [one] => field("supersedes", json!(one)),
            more => field("supersedes", json!(more)),
        }
        if let Some(lab) = &self.lab {
            field("lab", lab.clone());
        }
        field("client", json!(self.client));
        field("model", json!(self.model));
        field("created", json!(self.created));
        field("updated", json!(self.updated));
        field("edits", json!(self.edits));
        out.push_str(&format!("---\n\n{}\n", body.trim_matches(['\r', '\n'])));
        out
    }
}

/// 从同一个时刻算本地分钟和时差，跨天时笔记编号跟着本地日期。
pub(crate) fn local_minute(utc: &str) -> Result<String, String> {
    let c = rusqlite::Connection::open_in_memory().map_err(|e| format!("取不了本地时间：{e}"))?;
    let (local, offset): (String, i64) = c.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M', ?1, 'localtime'), (unixepoch(?1, 'localtime') - unixepoch(?1)) / 60",
        [utc], |row| Ok((row.get(0)?, row.get(1)?)),
    ).map_err(|e| format!("取不了本地时间：{e}"))?;
    let sign = if offset < 0 { '-' } else { '+' };
    let offset = offset.abs();
    Ok(format!("{local}{sign}{:02}:{:02}", offset / 60, offset % 60))
}

pub(crate) struct Write {
    pub(crate) old: Option<PathBuf>,
    pub(crate) target: PathBuf,
    pub(crate) text: Option<String>,
    /// Some 时核对原文，新增是 Some(None)，并且只撤本次写入。
    pub(crate) expected: Option<Option<String>>,
}

#[derive(Debug)]
pub(crate) enum EditError {
    Missing,
    Conflict(Box<Conflict>),
    Rejected(String),
    Failed(String),
}

/// [`commit_files`] 没写成
#[derive(Debug)]
pub(crate) enum Unwritten {
    /// 核对过以后、写的那一刻，要动的文件被外面改了；自己写的已经收回
    Changed(String),
    Failed(String),
}

impl From<String> for Unwritten {
    fn from(reason: String) -> Self { Self::Failed(reason) }
}

impl From<&str> for Unwritten {
    fn from(reason: &str) -> Self { reason.to_string().into() }
}

impl From<Unwritten> for String {
    fn from(e: Unwritten) -> Self {
        let (Unwritten::Changed(reason) | Unwritten::Failed(reason)) = e;
        reason
    }
}

/// 改稿没写成，说给交稿的：工具交来的，文件刚被改过就报冲突。`own` 是要改的那几篇，别的是跟着改链接的
fn unwritten(data: &Path, studio: &Studio, seen: Seen<'_>, e: Unwritten, own: &[(&str, &Path)], writes: &[Write]) -> EditError {
    let reason = match (e, seen) {
        (Unwritten::Changed(reason), Seen::Tool { .. }) => reason,
        (e, _) => return EditError::Failed(e.into()),
    };
    let (mut mine, mut linked) = (Vec::new(), Vec::new());
    for write in writes {
        let (Some(file), Some(Some(read))) = (&write.old, &write.expected) else { continue };
        match own.iter().find(|(_, path)| path == file) {
            Some((id, _)) => mine.push((id.to_string(), file, read)),
            None => linked.push((studio.rel(file).unwrap_or_default(), file, read)),
        }
    }
    let raced = |all: &[(String, &PathBuf, &String)], why: &str| {
        let all: Vec<_> = all.iter().map(|(target, file, read)| (target.as_str(), file.as_path(), read.as_str())).collect();
        Conflict::raced(data, studio, &studio.notes(), why, &all)
    };
    raced(&mine, &format!("{reason}没有写。"))
        .or_else(|| raced(&linked, &format!("{reason}没有写。变的是跟着改链接的，要改的没变，照原样再交一次就行。")))
        .map_or_else(|| EditError::Rejected(format!("{reason}没有写，照原样再交一次。")), |conflict| EditError::Conflict(Box::new(conflict)))
}

impl From<String> for EditError {
    fn from(reason: String) -> Self { Self::Failed(reason) }
}

impl From<&str> for EditError {
    fn from(reason: &str) -> Self { reason.to_string().into() }
}

#[derive(Clone, Copy)]
pub(crate) enum Edit<'a> {
    Save(Option<&'a str>),
    /// 实验的快照：新的一篇，头部带 `lab`。这一段只有这里写得进，交来的 Markdown 自己写的不认；以后改、合并、改名都照旧带着
    Snapshot(&'a serde_json::Value),
    Merge { keep: &'a str, drop: &'a str },
}

fn missing(id: &str) -> String {
    format!("找不到 supersedes 指向的笔记 {id}，请核对编号。")
}

fn similar_to(c: &rusqlite::Connection, studio: &Studio, local: &LocalModels, path: &str) -> Result<Vec<String>, String> {
    let vectors = studio_index::fill(c, studio, local, Some(path), false)?;
    studio_index::similar(c, studio, path, vectors)
}

fn reindex(data: &Path, studio: &Studio, paths: &[String]) -> Result<rusqlite::Connection, String> {
    let c = studio_index::open(data)?;
    studio_index::sync(&c, studio, paths, false, false)?;
    Ok(c)
}

/// 认回已有的那份时补索引：这个编号记着的路径全对一遍，上回改名没清掉的旧路径跟着去掉
fn repair_index(data: &Path, studio: &Studio, id: &str, path: &str) -> Result<rusqlite::Connection, String> {
    let mut paths = studio_index::open(data)?.prepare("SELECT path FROM search.studio_files WHERE note = ?1 AND kind IN ('note', 'form')")
        .and_then(|mut st| st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()).map_err(crate::common::err)?;
    paths.push(path.into());
    reindex(data, studio, &paths)
}

/// 字段和正文都一样（编号、日期、是谁写的不算）的，交回比的时候读到的字：给出去的版本只能是比过的这一份
fn same(path: &Path, draft: &Draft) -> Option<String> {
    let word = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let text = fs::read_to_string(path).ok()?;
    Draft::from_markdown(&text).is_ok_and(|old| {
        old.claim.trim() == draft.claim.trim() && old.answers == draft.answers && word(&old.as_of) == word(&draft.as_of)
            && old.confidence.trim() == draft.confidence.trim() && old.supersedes == draft.supersedes
            // 首尾的空行写的时候会去掉（`Header::render`）；缩进有意思，不能去
            && old.body.trim_matches(['\r', '\n']) == draft.body.trim_matches(['\r', '\n'])
    }).then_some(text)
}

pub(crate) fn store(data: &Path, studio: &Studio, edit: Edit<'_>, text: &str, client: &str, model: &str, local: &LocalModels) -> Result<Saved, EditError> {
    store_seen(data, studio, edit, text, Seen::Unasked, client, model, local, &NEVER)
}

/// 同 [`store`]；`seen` 是改稿的读到的那一版：工具交来的没带、对不上就退回，内容已经一样的认回。待办和问卷见 `form::store`
#[allow(clippy::too_many_arguments)]
pub(crate) fn store_seen(data: &Path, studio: &Studio, edit: Edit<'_>, text: &str, seen: Seen<'_>, client: &str, model: &str, local: &LocalModels, stop: &AtomicBool) -> Result<Saved, EditError> {
    if split_head(text).ok().and_then(|(head, _)| yaml(head).ok()).is_some_and(|f| !matches!(f["form"], Yaml::BadValue | Yaml::Null)) {
        return match edit {
            Edit::Save(id) => form::store(data, studio, id, text, seen, client, model, stop),
            Edit::Merge { .. } => Err(EditError::Rejected("待办和问卷不能合并，请直接改其中一份。".into())),
            // 快照的正文是程序写的，走不到
            Edit::Snapshot(_) => Err(EditError::Rejected("快照只能存成笔记。".into())),
        };
    }
    let mut draft = Draft::from_markdown(text).map_err(EditError::Rejected)?;
    if let Edit::Merge { keep, drop } = edit {
        draft.supersedes.retain(|s| s != keep && s != drop);
    }
    let draft = draft;
    let mut warnings = validate(&draft).map_err(EditError::Rejected)?;
    let claim = draft.claim.trim();
    let as_of = draft.as_of.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let supersedes: Vec<&str> = draft.supersedes.iter().map(String::as_str).collect();

    let guard = WriteGuard::take_unless(studio, stop)?;
    let dir = studio.notes();
    fs::create_dir_all(&dir).map_err(crate::common::err)?;
    if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return Err("笔记目录请用实际文件夹。".into());
    }
    let notes = scan(studio)?;
    let absent = || supersedes.iter().find(|s| !notes.iter().any(|n| n.id.as_deref() == Some(**s)));
    // 回话在路上丢了，客户端会把同一篇再存一次：认回已有的，不另存一篇、不多记一次修改
    if let Edit::Save(wanted) = edit
        && let Some((id, old, text)) = notes.iter()
            // 头部太长的扫不出 claim，留给全文比；外面放进来的编号不合规、和别篇重了的不认
            .filter(|n| n.claim.as_deref().is_none_or(|c| c.trim() == claim))
            .filter_map(|n| Some((n.id.as_deref().filter(|id| id_parts(id).is_some())?, n)))
            .filter(|(id, _)| wanted.is_none_or(|w| w == *id) && notes.iter().filter(|o| o.id.as_deref() == Some(*id)).count() == 1)
            .find_map(|(id, n)| Some((id, n, same(&n.path, &draft)?)))
    {
        if let Some(target) = absent() {
            warnings.push(missing(target));
        }
        let (id, file) = (id.to_string(), old.path.clone());
        return recognized(data, studio, local, guard, id, &file, &text, warnings, Vec::new());
    }
    // 没有编号的（外面放进来的）按相似笔记交回的路径认
    let find = |key: &str| notes.iter().find(|n| n.id.as_deref() == Some(key)).or_else(|| notes.iter().find(|n| n.id.is_none() && studio.rel(&n.path).as_deref() == Some(key)));
    let touched = match edit { Edit::Save(id) => [id, None], Edit::Merge { keep, drop } => [Some(keep), Some(drop)], Edit::Snapshot(_) => [None, None] };
    if let Some(id) = touched.into_iter().flatten().find(|id| find(id).is_some_and(|n| n.form)) {
        return Err(EditError::Rejected(format!("{id} 是待办或问卷，不能当笔记改。")));
    }
    // 合并成了、回话丢了又来一次：被并的那篇已经没了，日志里记着并进了这一篇
    if let Edit::Merge { keep, drop } = edit && let Some(kept) = find(keep) && find(drop).is_none() && let Some(done) = merged_before(studio, keep, drop)? {
        let Some(text) = same(&kept.path, &draft) else {
            let now = fs::read_to_string(&kept.path).map_err(|e| format!("读不了旧笔记：{e}"))?;
            let rev = match seen { Seen::Tool { rev, .. } => rev, Seen::Unasked => None };
            let mut conflict = Conflict::of(data, studio, &dir, keep, &kept.path, &now, rev);
            conflict.why = format!("{drop} 已经并进 {keep}，{keep} 后来又改过，没有写。不用再合并，要接着改就读 {keep}，用 pith_save_note 存。");
            return Err(EditError::Conflict(Box::new(conflict)));
        };
        let changed = done.hashes.iter().filter(|(path, hash)| hash.is_some() && **path != done.path).map(|(path, _)| path.clone()).collect();
        let file = kept.path.clone();
        return recognized(data, studio, local, guard, keep.to_string(), &file, &text, warnings, changed);
    }
    let (id, dropped) = match edit {
        Edit::Save(id) => (id, None),
        Edit::Snapshot(_) => (None, None),
        Edit::Merge { keep, drop } => {
            if keep == drop {
                return Err(EditError::Rejected("请选两篇不同的笔记。".into()));
            }
            (Some(keep), Some(find(drop).ok_or(EditError::Missing)?))
        }
    };
    if let Some(id) = absent() {
        warnings.push(missing(id));
    }

    // 被并掉的那篇也得是他读过的那一版
    let gone = dropped.map(|n| fs::read_to_string(&n.path)).transpose().map_err(|e| format!("读不了旧笔记：{e}"))?;
    let at = crate::text::now_iso();
    let updated = local_minute(&at)?;
    let mut expected = None;
    let (id, created, edits, lab, old, target, action) = if let Some(id) = id {
        let old = notes.iter().find(|note| note.id.as_deref() == Some(id)).ok_or(EditError::Missing)?;
        let text = fs::read_to_string(&old.path).map_err(|e| format!("读不了旧笔记：{e}"))?;
        if let Seen::Tool { rev, drop } = seen {
            let other = match edit { Edit::Merge { drop, .. } => drop, _ => "" };
            let mut off = Conflict::check(data, studio, (id, &old.path, &text), rev).into_iter()
                .chain(dropped.zip(gone.as_deref()).and_then(|(n, text)| Conflict::check(data, studio, (other, &n.path, text), drop)));
            if let Some(mut first) = off.next() {
                first.also.extend(off);
                return Err(EditError::Conflict(Box::new(first)));
            }
        }
        expected = Some(Some(text.clone()));
        let fields = yaml(split_head(&text)?.0)?;
        let created = fields["created"].as_str().ok_or("旧笔记缺 created，请补上创建时间。")?;
        let edits = fields["edits"].as_i64().filter(|&n| n >= 0).and_then(|n| n.checked_add(1)).ok_or("旧笔记 edits 有误，请填修改次数。")? as u64;
        let target = if fields["claim"].as_str() == Some(claim) { old.path.clone() } else { note_path(old.path.parent().unwrap_or(&dir), claim, Some(&old.path))? };
        (id.to_string(), created.to_string(), edits, markdown::mapping(&fields["lab"]), Some(old.path.clone()), target, if dropped.is_some() { "merge" } else { "update" })
    } else {
        let day = updated[..10].replace('-', "");
        let on_disk_max = notes.iter().filter_map(|note| id_parts(note.id.as_deref()?))
            .filter(|(d, _)| *d == day).map(|(_, n)| n).max().unwrap_or(0);
        let number = next_serial(studio, "n", &day, on_disk_max)?;
        if number > 9999 {
            return Err("今天的笔记编号已用完，请明天再存。".into());
        }
        let lab = if let Edit::Snapshot(lab) = edit { Some(lab.clone()) } else { None };
        (format!("n-{day}-{number:04}"), updated.clone(), 1, lab, None, note_path(&dir, claim, None)?, "save")
    };
    if let Some(via) = cycle(&notes, &id, &supersedes, dropped.and_then(|n| n.id.as_deref())) {
        return Err(EditError::Rejected(format!("supersedes 会让 {id} 和 {via} 互相取代，请核对编号。")));
    }

    let sources = crate::kb::cite::cited(&draft.body).iter().map(ToString::to_string).collect();
    let header = Header { id: &id, claim, answers: &draft.answers, as_of, confidence: draft.confidence.trim(), sources,
        supersedes: &draft.supersedes, lab, client, model, created: &created, updated: &updated, edits };
    let text = header.render(&draft.body);
    let rev = Some(form::rev(&text));
    let mut writes = vec![Write { expected, old: old.clone(), target: target.clone(), text: Some(text) }];
    let mut changed = Vec::new();

    let renamed = old.as_ref().filter(|p| **p != target).and_then(|p| p.file_stem()).and_then(|s| s.to_str());
    let drop_stem = dropped.and_then(|n| n.path.file_stem()).and_then(|s| s.to_str());
    let drop_id = dropped.and_then(|n| n.id.as_deref());
    if renamed.is_some() || dropped.is_some() {
        let new_name = target.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        // 带路径的写法（`Notes/…`，带不带 `.md`）、带锚点的写法一起改
        let rel = |p: &Path| studio.rel(p).map(|r| r.strip_suffix(".md").unwrap_or(&r).to_string());
        let new_rel = rel(&target).unwrap_or_default();
        let old_rels: Vec<String> = old.iter().filter(|p| **p != target).chain(dropped.map(|n| &n.path)).filter_map(|p| rel(p)).collect();
        for other in notes.iter().filter(|n| Some(&n.path) != old.as_ref() && dropped.is_none_or(|d| d.path != n.path)) {
            let before = fs::read_to_string(&other.path).map_err(crate::common::err)?;
            let mut text = before.clone();
            let (head, body) = split_head(&text).unwrap_or(("", &text));
            let offset = text.len() - body.len();
            // 代码里的是字面，不是链接；问卷里站主填的话也在代码块里
            let code = markdown::code(body);
            let links: Vec<_> = wiki_links(body).filter(|link| !code.iter().any(|c| c.contains(&link.target_range.start))).filter_map(|link| match link.target {
                LinkTarget::File(name) => {
                    let file = name.split_once('#').map_or(name, |(file, _)| file).trim_end();
                    let file = file.strip_suffix(".md").unwrap_or(file);
                    let range = link.target_range.start..link.target_range.start + file.len();
                    if Some(file) == renamed || Some(file) == drop_stem {
                        Some((range, new_name))
                    } else if old_rels.iter().any(|r| r == file) {
                        Some((range, new_rel.as_str()))
                    } else {
                        (Some(file) == drop_id).then_some((range, id.as_str()))
                    }
                }
                LinkTarget::Id(name) if Some(name) == drop_id => Some((link.target_range, id.as_str())),
                _ => None,
            }).collect();
            let mut fields = yaml(head).unwrap_or(yaml_rust2::Yaml::Null);
            let supersedes = drop_id.and_then(|drop| replaced(&fields["supersedes"], drop, &id));
            if links.is_empty() && supersedes.is_none() {
                continue;
            }
            for (range, replacement) in links.into_iter().rev() {
                text.replace_range(offset + range.start..offset + range.end, replacement);
            }
            if let Some(supersedes) = supersedes {
                fields.as_mut_hash().unwrap().insert(Yaml::String("supersedes".into()), supersedes);
                text = markdown::replace_head(&fields, &text[offset..])?;
            }
            changed.push(studio.rel(&other.path).ok_or("笔记位置不在 Studio。")?);
            writes.push(Write { expected: Some(Some(before)), old: Some(other.path.clone()), target: other.path.clone(), text: Some(text) });
        }
    }
    if let Some(dropped) = dropped {
        writes.push(Write { expected: Some(gone), old: Some(dropped.path.clone()), target: dropped.path.clone(), text: None });
    }

    let path = studio.rel(&target).ok_or("笔记位置不在 Studio。")?;
    let entry = LogEntry { id: crate::common::new_uid()?, at, action: action.into(), kind: "note".into(),
        path: path.clone(), note: Some(id.clone()), title: claim.into(), client: client.into(), model: model.into(), deleted: false, skill_manual: None, round: None, undoes: None, merged: dropped.and_then(|n| n.id.clone().or_else(|| studio.rel(&n.path))), hashes: Default::default() };
    let log_id = Some(entry.id.clone());
    let indexed = commit_files(data, studio, &dir, &writes, entry, true, stop).map_err(|e| {
        let kept = old.as_deref().map(|file| (id.as_str(), file));
        let gone = dropped.map(|n| (match edit { Edit::Merge { drop, .. } => drop, _ => "" }, n.path.as_path()));
        unwritten(data, studio, seen, e, &kept.into_iter().chain(gone).collect::<Vec<_>>(), &writes)
    })?;
    drop(guard);
    let similar = indexed.map(|c| similar_to(&c, studio, local, &path)).transpose().unwrap_or_else(|e| {
        eprintln!("笔记没建好索引：{e}");
        None
    }).unwrap_or_default();
    Ok(Saved { id, path, warnings, similar, changed, rev, log_id })
}

/// 头部 `supersedes` 里的编号（一个或一串）
fn superseded(fields: &Yaml) -> Vec<String> {
    match &fields["supersedes"] {
        Yaml::Array(list) => list.iter().filter_map(Yaml::as_str).map(|s| s.trim().to_string()).collect(),
        other => other.as_str().map(|s| s.trim().to_string()).into_iter().collect(),
    }
}

/// 头部的 `supersedes`（一个或一串）里把 `drop` 换成 `keep`，换完重了的只留一个；里面没有 `drop` 是 `None`
fn replaced(field: &Yaml, drop: &str, keep: &str) -> Option<Yaml> {
    let hit = |one: &Yaml| one.as_str().is_some_and(|s| s.trim() == drop);
    let Yaml::Array(list) = field else { return hit(field).then(|| Yaml::String(keep.into())) };
    if !list.iter().any(hit) { return None; }
    let mut out: Vec<Yaml> = Vec::new();
    for one in list {
        let one = if hit(one) { Yaml::String(keep.into()) } else { one.clone() };
        if !out.contains(&one) { out.push(one); }
    }
    Some(Yaml::Array(out))
}

/// 内容和盘上的一样（`text` 是比的时候读到的）：认回那一篇，什么都不写，索引没跟上的补上
#[allow(clippy::too_many_arguments)]
fn recognized(data: &Path, studio: &Studio, local: &LocalModels, guard: WriteGuard, id: String, file: &Path, text: &str, warnings: Vec<String>, changed: Vec<String>) -> Result<Saved, EditError> {
    #[cfg(test)]
    run_hook(&RECOGNIZED);
    let path = studio.rel(file).ok_or("笔记位置不在 Studio。")?;
    let rev = Some(form::rev(text));
    let indexed = repair_index(data, studio, &id, &path);
    drop(guard);
    let similar = indexed.and_then(|c| similar_to(&c, studio, local, &path)).unwrap_or_else(|e| {
        eprintln!("笔记没建好索引：{e}");
        Vec::new()
    });
    Ok(Saved { id, path, warnings, similar, changed, rev, log_id: None })
}

/// 日志里 `drop`（编号，或没有编号的那篇的路径）并进 `keep` 的那一条，撤掉的不算。
/// 没记被并的是谁的旧日志不认：没了的路径也可能是 `keep` 自己改名前的
fn merged_before(studio: &Studio, keep: &str, drop: &str) -> Result<Option<LogEntry>, String> {
    let entries = log::entries(studio)?;
    let undone: HashSet<String> = entries.iter().filter(|e| e.action == "undo").filter_map(|e| e.undoes.clone()).collect();
    Ok(entries.into_iter().rev().find(|e| e.action == "merge" && e.note.as_deref() == Some(keep) && !undone.contains(&e.id)
        && e.merged.as_deref() == Some(drop)))
}

/// 交回新笔记的路径、日志号（已经标过的没有）、现在的版本。`seen` 是新笔记的
#[allow(clippy::too_many_arguments)]
pub(crate) fn supersede(data: &Path, studio: &Studio, new: &str, old: &str, seen: Seen<'_>, client: &str, api_model: Option<&str>, stop: &AtomicBool) -> Result<(String, Option<String>, String), EditError> {
    if new == old {
        return Err(EditError::Rejected("笔记不能取代自己。".into()));
    }
    let _guard = WriteGuard::take_unless(studio, stop)?;
    let notes = scan(studio)?;
    let note = notes.iter().find(|n| n.id.as_deref() == Some(new)).ok_or(EditError::Missing)?;
    if !notes.iter().any(|n| n.id.as_deref() == Some(old)) {
        return Err(EditError::Missing);
    }
    if notes.iter().any(|n| n.form && matches!(n.id.as_deref(), Some(id) if id == new || id == old)) {
        return Err(EditError::Rejected("待办和问卷没有取代关系。".into()));
    }
    if let Some(via) = cycle(&notes, new, &[old], None) {
        return Err(EditError::Rejected(format!("{new} 取代 {old} 会和 {via} 互相取代，请核对编号。")));
    }
    let text = fs::read_to_string(&note.path).map_err(crate::common::err)?;
    let (head, body) = split_head(&text).map_err(EditError::Rejected)?;
    let mut fields = yaml(head).map_err(EditError::Rejected)?;
    let path = studio.rel(&note.path).ok_or("笔记位置不在 Studio。")?;
    let mut supersedes = superseded(&fields);
    supersedes.retain(|id| !id.is_empty());
    if supersedes.iter().any(|id| id == old) {
        return Ok((path, None, form::rev(&text)));
    }
    if let Seen::Tool { rev, .. } = seen && let Some(conflict) = Conflict::check(data, studio, (new, &note.path, &text), rev) {
        return Err(EditError::Conflict(Box::new(conflict)));
    }
    let edits = fields["edits"].as_i64().and_then(|n| n.checked_add(1)).ok_or_else(|| EditError::Rejected("新笔记的 edits 有误，请修正修改次数。".into()))?;
    let at = crate::text::now_iso();
    let title = fields["claim"].as_str().unwrap_or_default().to_string();
    let model = api_model.or_else(|| fields["model"].as_str()).unwrap_or_default().to_string();
    // 原来取代的照旧留着，接在后面
    let supersedes = if supersedes.is_empty() { Yaml::String(old.into()) } else { Yaml::Array(supersedes.into_iter().chain([old.to_string()]).map(Yaml::String).collect()) };
    let hash = fields.as_mut_hash().ok_or_else(|| EditError::Rejected("新笔记缺少 YAML 头部。".into()))?;
    hash.insert(Yaml::String("supersedes".into()), supersedes);
    hash.insert(Yaml::String("edits".into()), Yaml::Integer(edits));
    hash.insert(Yaml::String("updated".into()), Yaml::String(local_minute(&at)?));
    let entry = LogEntry { id: crate::common::new_uid()?, at, action: "supersede".into(), kind: "note".into(),
        path: path.clone(), note: Some(new.into()), title, client: client.into(), model, deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes: Default::default() };
    let marked = markdown::replace_head(&fields, body)?;
    let rev = form::rev(&marked);
    let writes = [Write { old: Some(note.path.clone()), target: note.path.clone(), text: Some(marked), expected: Some(Some(text)) }];
    let log_id = entry.id.clone();
    commit_files(data, studio, &studio.notes(), &writes, entry, true, stop)
        .map_err(|e| unwritten(data, studio, seen, e, &[(new, &note.path)], &writes))?;
    Ok((path, Some(log_id), rev))
}

/// 写到一半崩了留下的暂存放多久以后清掉（留一阵，万一要从里面找回旧版）
const STALE_WRITE: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// 调用方持有写锁。清掉 `.pith/.write-<日志号>/` 和 `dirs` 里同目录的 `.write-<日志号>-<n>.pith-write.tmp`，
/// 原件能无覆盖地放回才清。认不出的原件留在暂存；同目录那份认不出的，里面可能是外部编辑器刚存的，在原文件旁边另存。
pub(crate) fn clear_stale_writes(studio: &Studio, dirs: &[&Path]) {
    let pith = studio.root.join(".pith");
    if !fs::symlink_metadata(&pith).is_ok_and(|m| m.is_dir()) {
        return;
    }
    let stage = |name: &str| name.strip_prefix(".write-").is_some_and(crate::common::is_uid);
    let adjacent = |name: &str| {
        name.strip_prefix(".write-").and_then(|n| n.strip_suffix(".pith-write.tmp")).and_then(|n| n.rsplit_once('-'))
            .filter(|(id, _)| crate::common::is_uid(id)).and_then(|(id, i)| Some((id.to_string(), i.parse::<usize>().ok()?)))
    };
    // 先看同目录的：认它要用暂存里的两份
    for (dir, in_pith) in dirs.iter().map(|d| (*d, false)).chain(std::iter::once((pith.as_path(), true))) {
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for e in entries.flatten() {
            let (Some(name), Ok(meta)) = (e.file_name().to_str().map(str::to_string), e.path().symlink_metadata()) else { continue };
            if !meta.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > STALE_WRITE) {
                continue;
            }
            let done = if in_pith && meta.is_dir() && stage(&name) {
                let path = e.path();
                let Ok(children) = fs::read_dir(&path).and_then(|entries| entries.collect::<std::io::Result<Vec<_>>>()) else { continue };
                let mut originals = children.iter().filter(|child| child.file_name().to_string_lossy().starts_with("old-")).peekable();
                if originals.peek().is_some() {
                    let origins = fs::read(path.join("origins.json")).ok()
                        .and_then(|bytes| serde_json::from_slice::<Vec<Option<String>>>(&bytes).ok());
                    let Some(origins) = origins else { continue };
                    let id = name.trim_start_matches(".write-");
                    if !log::entries(studio).is_ok_and(|rows| rows.iter().all(|row| row.id != id)) {
                        continue;
                    }
                    let mut keep = false;
                    for old in originals {
                        let name = old.file_name();
                        let target = name.to_str().and_then(|s| s.strip_prefix("old-")).and_then(|i| i.parse::<usize>().ok())
                            .and_then(|i| origins.get(i)?.as_deref()).filter(|p| studio_index::visible(p))
                            .and_then(|rel| {
                                let target = studio.abs(rel)?;
                                let (parent, _) = rel.rsplit_once('/')?;
                                studio_index::current(studio, parent).ok().flatten().filter(|(_, m)| m.is_dir())?;
                                Some(target)
                            });
                        if !old.file_type().is_ok_and(|t| t.is_file()) || !target.is_some_and(|target| {
                            crate::project::write::link_new(&old.path(), &target).and_then(|()| fs::remove_file(old.path())).is_ok()
                        }) {
                            keep = true;
                        }
                    }
                    if keep {
                        continue;
                    }
                }
                fs::remove_dir_all(e.path())
            } else if let Some((id, i)) = adjacent(&name).filter(|_| meta.is_file()) {
                clear_adjacent(studio, &pith.join(format!(".write-{id}")), i, &e.path())
            } else {
                continue;
            };
            if let Err(err) = done {
                eprintln!("没清掉上次的暂存 {}：{err}", e.path().display());
            }
        }
    }
}

/// 清原地换时放在旁边的那份：要换上去的（可能只写了半截）、换下来的原文，`stage` 里都有一样的，能清。
/// 别的是换的那一刻外面刚存的，只有这一份：在原文件旁边另存。暂存不在了、认不出的留着
fn clear_adjacent(studio: &Studio, stage: &Path, i: usize, path: &Path) -> std::io::Result<()> {
    let now = fs::read(path)?;
    let kept = |what: &str| fs::read(stage.join(format!("{what}-{i}")));
    if !kept("new").is_ok_and(|new| new.starts_with(&now)) && !kept("old").is_ok_and(|old| old == now) {
        let target = fs::read(stage.join("origins.json")).ok().and_then(|bytes| serde_json::from_slice::<Vec<Option<String>>>(&bytes).ok())
            .and_then(|origins| studio.abs(origins.get(i)?.as_deref()?)).filter(|target| target.parent() == path.parent());
        let Some(target) = target else { return Ok(()) };
        let other = put_beside(path, &target)?;
        eprintln!("上次写到一半时外面存过一份，另存在：{}", other.display());
    }
    fs::remove_file(path)
}

#[cfg(test)]
type Hook = std::cell::RefCell<Option<Box<dyn FnOnce()>>>;

#[cfg(test)]
thread_local! {
    /// 测试用：拍完快照、动文件之前调一次（模拟外部编辑器这时存了一下）
    pub(crate) static AFTER_SNAPSHOT: Hook = const { std::cell::RefCell::new(None) };
    /// 测试用：`put_over` 换下来的不对、还没放回去；`put_aside` 刚把旧的挪开
    static MIDWAY: Hook = const { std::cell::RefCell::new(None) };
    /// 测试用：原地换之前，已经核对过原文
    static BEFORE_PUT: Hook = const { std::cell::RefCell::new(None) };
    /// 测试用：写好、记完日志，还没清换下来的那份
    static BEFORE_CLEANUP: Hook = const { std::cell::RefCell::new(None) };
    /// 测试用：比出内容一样、还没把版本交回去
    static RECOGNIZED: Hook = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn run_hook(hook: &'static std::thread::LocalKey<Hook>) {
    if let Some(hook) = hook.take() { hook(); }
}

const CHANGED: &str = "文件已被修改，请先读最新原文。";

/// 换、收一份文件的结果。`Changed`：那里已经是外面改过的，他的留在原处；原处又被占了的，另存在交回的路径
#[derive(Debug, PartialEq, Eq)]
enum Put {
    Done,
    Changed(Option<PathBuf>),
}

/// 用 `new` 换下 `target`：两个文件对调，再看换下来的是不是 `expected`，核对和替换之间没有空当；不是就放回去。
/// 换完 `new` 那里是旧的那份，放回去的 `new` 不在了。出错时 `new` 可能是外面改过的那份，调用方认过再清。
/// 不支持对调的盘（exFAT、网盘）走 [`put_aside`]
fn put_over(new: &Path, target: &Path, expected: &str) -> std::io::Result<Put> {
    use std::os::unix::ffi::OsStrExt;
    let name = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(std::io::Error::other);
    let (from, to) = (name(new)?, name(target)?);
    let ours = fs::read(new)?;
    // 两个路径在调用期间有效。
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } != 0 {
        let e = std::io::Error::last_os_error();
        return if matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL)) { put_aside(new, target, expected) } else { Err(e) };
    }
    if fs::read(new).is_ok_and(|old| old == expected.as_bytes()) {
        return Ok(Put::Done);
    }
    #[cfg(test)]
    run_hook(&MIDWAY);
    // 放回去之前外面可能又存了一次：先收走自己的，收不到就是他又存了，换下来的那份另存在旁边
    let spare = new.with_extension("spare");
    let taken = take_ours(target, &ours, &spare)?;
    if taken == Put::Done {
        let _ = fs::remove_file(&spare);
    }
    let other = put_back(new, target)?;
    Ok(Put::Changed(other.or(if let Put::Changed(at) = taken { at } else { None })))
}

/// 不能对调时：先把 `target` 挪开再核对，空出来的位置只放不盖。中途崩了，暂存里的 `old-<n>` 会放回来
fn put_aside(new: &Path, target: &Path, expected: &str) -> std::io::Result<Put> {
    let aside = new.with_extension("old");
    fs::rename(target, &aside)?;
    #[cfg(test)]
    run_hook(&MIDWAY);
    if !fs::read(&aside).is_ok_and(|old| old == expected.as_bytes()) {
        return Ok(Put::Changed(put_back(&aside, target)?));
    }
    match crate::project::write::link_new(new, target) {
        // 已经换好了，收拾不成不算失败：挪开的就是读过的那份，调用方有
        Ok(()) => {
            if fs::rename(&aside, new).is_err() { let _ = fs::remove_file(&aside); }
            Ok(Put::Done)
        }
        // 挪开后又有人存了一份：留他的；挪开的就是读过的那份，和他直接盖掉一样
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            fs::remove_file(&aside)?;
            Ok(Put::Changed(None))
        }
        Err(e) => match put_back(&aside, target)? {
            Some(other) => Ok(Put::Changed(Some(other))),
            None => Err(e),
        },
    }
}

/// 在 `path` 旁边另存一份（`<名>.rollback-…`，不进索引），交回存在哪
fn put_beside(backup: &Path, path: &Path) -> std::io::Result<PathBuf> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".rollback-{}", crate::common::new_uid().map_err(std::io::Error::other)?));
    let other = path.with_file_name(name);
    crate::project::write::link_new(backup, &other).map(|()| other)
}

/// 把挪开的放回原处，不盖那里已有的：有同名的就在旁边另存一份，交回存在哪
fn put_back(backup: &Path, path: &Path) -> std::io::Result<Option<PathBuf>> {
    let place = || match crate::project::write::link_new(backup, path) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => put_beside(backup, path).map(Some),
        result => result.map(|()| None),
    };
    let saved = place().map_err(|e| std::io::Error::other(format!("{e}，原件留在：{}", backup.display())))?;
    // 已经放好了，多出来的这份清不掉也不算失败
    let _ = fs::remove_file(backup);
    Ok(saved)
}

/// 收走自己写在 `target` 的那份，挪到 `spare`；已经不在了也算收走。换成别人的就放回去
fn take_ours(target: &Path, ours: &[u8], spare: &Path) -> std::io::Result<Put> {
    match fs::symlink_metadata(target) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Put::Done),
        Ok(m) if m.is_file() => fs::rename(target, spare)?,
        _ => return Ok(Put::Changed(None)),
    }
    if fs::read(spare).is_ok_and(|bytes| bytes == ours) {
        return Ok(Put::Done);
    }
    Ok(Put::Changed(put_back(spare, target)?))
}

/// 调用方持有写锁。一回内写文件、记日志、同步索引；写或记日志失败时恢复原文件。
pub(crate) fn commit_files(data: &Path, studio: &Studio, dir: &Path, writes: &[Write], entry: LogEntry, require_undo: bool, stop: &AtomicBool) -> Result<Option<rusqlite::Connection>, Unwritten> {
    commit_files_beside(data, studio, dir, writes, &[], entry, require_undo, stop)
}

/// 同 [`commit_files`]；`beside` 是这回不改、但须和改的那份配成一对的文件（路径, 该有的字）：落盘后再核一遍，散列一起记进日志。
#[allow(clippy::too_many_arguments)]
pub(crate) fn commit_files_beside(data: &Path, studio: &Studio, dir: &Path, writes: &[Write], beside: &[(PathBuf, String)], mut entry: LogEntry, require_undo: bool, stop: &AtomicBool) -> Result<Option<rusqlite::Connection>, Unwritten> {
    for change in writes {
        studio.check_decks_write(&change.target)?;
        if let Some(old) = &change.old { studio.check_decks_write(old)?; }
    }
    let parents: Vec<&Path> = writes.iter().filter_map(|w| w.target.parent()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    clear_stale_writes(studio, &parents);
    let mut hashes = BTreeMap::new();
    for change in writes {
        if let Some(old) = change.old.as_ref().filter(|p| **p != change.target).and_then(|p| studio.rel(p)) {
            hashes.insert(old, None);
        }
        if let Some(rel) = studio.rel(&change.target) {
            hashes.insert(rel, change.text.as_deref().map(crate::kb::index::sig));
        }
    }
    for (path, text) in beside {
        if let Some(rel) = studio.rel(path) {
            hashes.insert(rel, Some(crate::kb::index::sig(text)));
        }
    }
    entry.hashes = hashes;
    let mut journal = log::open(studio)?;
    // 外面刚改过、盯盘还没来得及记的，先记下，不然盖掉以后就没有这一条了
    if entry.kind == "report" {
        let paths: Vec<String> = entry.hashes.keys().cloned().collect();
        if let Err(e) = studio_index::open(data).and_then(|c| studio_index::sync_outside(&c, data, studio, &paths)) {
            eprintln!("外面的改动没先记下：{e}");
        }
    }
    let shot = match undo::before_write(data, studio, dir) {
        Ok(Some(shot)) => Some(shot),
        Ok(None) if require_undo => return Err("没有可用的文件快照。".into()),
        Err(e) if require_undo => return Err(e.into()),
        Err(e) => { eprintln!("文件没拍成快照：{e}"); None }
        Ok(None) => None,
    };
    #[cfg(test)]
    run_hook(&AFTER_SNAPSHOT);
    // 拿到锁后还会扫笔记、同步外面的改动、拍快照。落盘前最后看一次，开始写了就做完这一批。
    if stop.load(Ordering::Relaxed) {
        return Err("已取消。".into());
    }

    // 没写成是因为文件被外面改了
    let raced = std::cell::Cell::new(false);
    let stale = || { raced.set(true); CHANGED.to_string() };
    let stage = studio.root.join(".pith").join(format!(".write-{}", entry.id));
    fs::create_dir(&stage).map_err(|e| format!("建不了文件暂存目录：{e}"))?;
    let paired = || {
        let same = |(path, text): &(PathBuf, String)| path.symlink_metadata().is_ok_and(|m| m.is_file()) && fs::read_to_string(path).ok().as_ref() == Some(text);
        let written = writes.iter().filter(|w| w.expected.is_some()).filter_map(|w| Some((w.target.clone(), w.text.clone()?)));
        // 改名、删掉的，原处得真的空了；只改大小写的改名，两个名字是同一个文件
        let gone = |w: &Write| match (&w.old, w.old.as_ref().map(fs::symlink_metadata)) {
            (Some(old), Some(Ok(there))) => w.text.is_some() && (*old == w.target || fs::symlink_metadata(&w.target).is_ok_and(|m| (m.dev(), m.ino()) == (there.dev(), there.ino()))),
            (Some(_), Some(Err(e))) => e.kind() == ErrorKind::NotFound,
            _ => true,
        };
        if beside.iter().all(same) && written.into_iter().all(|w| same(&w)) && writes.iter().all(gone) { Ok(()) } else { Err(stale()) }
    };
    // 动过原处的有几份。原地换的动手之前就算上：出错时原处可能已经是新的，动没动成回滚时看暂存
    let mut applied = 0;
    let mut adjacent = BTreeMap::new();
    // 挪进暂存的原件（改名的、删掉的）刚挪走时的字节
    let mut aside: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    // 回滚冲突：分不清归谁的，另存、留在哪
    let mut conflicts: Vec<PathBuf> = Vec::new();
    let mut done = (|| {
        let origins: Vec<_> = writes.iter().map(|change| change.old.as_ref().and_then(|old| studio.rel(old))).collect();
        fs::write(stage.join("origins.json"), serde_json::to_vec(&origins)?)?;
        for (i, change) in writes.iter().enumerate() {
            let Some(text) = &change.text else { continue };
            let mut file = if change.old.as_ref() == Some(&change.target) {
                let old = &change.target;
                fs::copy(old, stage.join(format!("old-{i}")))?;
                // 崩了以后认得出旁边那份是不是自己的（`clear_adjacent`）
                fs::write(stage.join(format!("new-{i}")), text)?;
                let new = old.with_file_name(format!(".write-{}-{i}.pith-write.tmp", entry.id));
                let file = File::create_new(&new)?;
                adjacent.insert(i, new);
                file
            } else {
                File::create_new(stage.join(format!("new-{i}")))?
            };
            file.write_all(text.as_bytes())?;
            if let Some(old) = &change.old {
                file.set_permissions(fs::metadata(old)?.permissions())?;
            }
        }
        for (i, change) in writes.iter().enumerate() {
            // 改名的核对原来那份
            let source = change.old.as_ref().unwrap_or(&change.target);
            if let Some(Some(expected)) = &change.expected && (!source.symlink_metadata().is_ok_and(|m| m.is_file()) || fs::read_to_string(source).as_ref().ok() != Some(expected)) {
                return Err(std::io::Error::other(stale()));
            }
            if let Some(new) = adjacent.get(&i) {
                applied += 1;
                #[cfg(test)]
                run_hook(&BEFORE_PUT);
                match &change.expected {
                    Some(Some(expected)) => if let Put::Changed(other) = put_over(new, &change.target, expected)? {
                        // 已经放回去了，原处没有自己的
                        applied -= 1;
                        conflicts.extend(other);
                        return Err(std::io::Error::other(stale()));
                    },
                    _ => fs::rename(new, &change.target)?,
                }
                continue;
            }
            if let Some(old) = &change.old {
                let moved = stage.join(format!("old-{i}"));
                fs::rename(old, &moved)?;
                let bytes = fs::read(&moved).ok();
                if matches!(&change.expected, Some(Some(read)) if bytes.as_deref() != Some(read.as_bytes())) {
                    return Err(std::io::Error::other(stale()));
                }
                aside.extend(bytes.map(|bytes| (i, bytes)));
            }
            if change.text.is_some() {
                fs::create_dir_all(change.target.parent().unwrap())?;
                let new = stage.join(format!("new-{i}"));
                crate::project::write::link_new(&new, &change.target)?;
            }
            applied += 1;
        }
        Ok::<(), std::io::Error>(())
    })().map_err(|e| {
        if e.kind() == ErrorKind::AlreadyExists { "目标文件已存在，请重试。".into() } else { format!("写不了文件：{e}") }
    }).and_then(|()| {
        paired()?;
        let planned: HashSet<_> = writes.iter().flat_map(|w| w.old.iter().chain([&w.target]))
            .filter_map(|p| p.strip_prefix(dir).ok()?.to_str()).collect();
        entry.round = shot.as_ref().and_then(undo::StudioWrite::capture).filter(|r| {
            r.files.len() == planned.len() && r.files.iter().all(|f| planned.contains(f.path.as_str()))
        });
        if writes.iter().any(|w| w.text.is_none() && (
            !matches!(w.target.symlink_metadata(), Err(e) if e.kind() == ErrorKind::NotFound)
            || entry.round.as_ref().is_some_and(|round| !round.files.iter().any(|f|
                f.kind == "delete" && w.target.strip_prefix(dir).ok() == Some(Path::new(&f.path))))
        )) {
            return Err(stale());
        }
        if require_undo && entry.round.is_none() {
            return Err("这次改动没拍进快照。".into());
        }
        // 删掉的每一份：实际挪进暂存的字节须和改之前快照里的一样（拍完快照、挪走之前被外部改过的，撤销找不回）
        if let (Some(shot), Some(_)) = (&shot, &entry.round)
            && writes.iter().enumerate().any(|(i, w)| w.text.is_none() && w.old.is_some() && {
                let path = w.target.strip_prefix(dir).ok().and_then(Path::to_str);
                let moved = fs::read(stage.join(format!("old-{i}")));
                !matches!((path, moved), (Some(path), Ok(bytes)) if shot.before_bytes(path, &bytes))
            })
        {
            return Err(stale());
        }
        if let (Some(shot), Some(round)) = (&shot, &entry.round)
            && writes.iter().any(|w| w.expected.is_some() && w.text.as_ref().is_some_and(|text|
                w.target.strip_prefix(dir).ok().and_then(|path| path.to_str())
                    .is_none_or(|path| !shot.captured_bytes(round, path, text.as_bytes()))))
        {
            return Err(stale());
        }
        // 拍完快照以后才变的
        paired()?;
        log::append(&mut journal, &entry)
    });
    let mut restored = true;
    let mut failed = |what: &Path, e: std::io::Error| {
        eprintln!("文件没恢复到写入前 {}：{e}", what.display());
        restored = false;
    };
    if done.is_err() {
        for (i, change) in writes.iter().enumerate().rev() {
            let in_place = change.text.is_some() && change.old.as_ref() == Some(&change.target);
            let backup = stage.join(format!("old-{i}"));
            if let Some(text) = change.text.as_ref().filter(|_| i < applied) {
                // 要换上去的还原样在、也没有挪开的：根本没换成，原处空了是外面移走的，不去补一份
                if let Some(new) = adjacent.get(&i)
                    && fs::read(new).is_ok_and(|now| now == text.as_bytes()) && !new.with_extension("old").exists() { continue; }
                let undone = match fs::read(&change.target) {
                    // 没换成，或写完又被外面改过：留着他的
                    Ok(now) if in_place && now != text.as_bytes() => continue,
                    Ok(_) if in_place => put_over(&backup, &change.target, text),
                    _ => take_ours(&change.target, text.as_bytes(), &stage.join(format!("undo-{i}"))),
                };
                match undone {
                    Ok(Put::Done) => {}
                    Ok(Put::Changed(other)) => {
                        conflicts.extend(other);
                        if in_place { continue; }
                        // 新名字那里留着他改过的，原件照样放回旧名字
                        conflicts.push(change.target.clone());
                    }
                    Err(e) => failed(&change.target, e),
                }
            }
            // 原地换的，换回来以后备份那里是自己写的；只有原处空了才放
            if let Some(old) = change.old.as_ref().filter(|_| backup.exists() && (!in_place || (i < applied && fs::symlink_metadata(&change.target).is_err()))) {
                match put_back(&backup, old) {
                    Ok(other) => conflicts.extend(other),
                    Err(e) => failed(old, e),
                }
            }
        }
    }
    #[cfg(test)]
    run_hook(&BEFORE_CLEANUP);
    // 外部编辑器早就开着原文件、换完才原地写进来的：写的是换下来的这份，另存在旁边
    let mut late: Vec<PathBuf> = Vec::new();
    for (i, new) in &adjacent {
        // 换到一半出错的，里面可能是外面改过的那份：不是自己写的、也不是读过的，放回去
        let change = &writes[*i];
        // 读不出来的当变过
        if done.is_ok() && matches!(&change.expected, Some(Some(read)) if fs::read(new).map_or_else(|e| e.kind() != ErrorKind::NotFound, |now| now != read.as_bytes())) {
            match put_back(new, &change.target) {
                Ok(other) => late.push(other.unwrap_or_else(|| change.target.clone())),
                Err(e) => {
                    eprintln!("外面改过的那份没另存 {}：{e}", new.display());
                    late.push(new.clone());
                }
            }
            continue;
        }
        let known = done.is_ok() || *i >= applied
            || fs::read(new).map_or_else(|e| e.kind() == ErrorKind::NotFound, |bytes| change.text.iter().chain(change.expected.iter().flatten()).any(|t| t.as_bytes() == bytes));
        if !known {
            match put_back(new, &change.target) {
                Ok(other) => conflicts.extend(other),
                Err(e) => failed(new, e),
            }
        } else if let Err(e) = fs::remove_file(new) && e.kind() != ErrorKind::NotFound {
            eprintln!("文件暂存没清掉 {}：{e}", new.display());
        }
    }
    // 改名、删掉的也一样：编辑器写进来的在暂存里。另存在旁边，不放回原名：那里多出一份同编号的笔记，撤销也会撞上
    let mut keep_stage = false;
    for (i, was) in aside.iter().filter(|_| done.is_ok()) {
        let moved = stage.join(format!("old-{i}"));
        if !fs::read(&moved).map_or_else(|e| e.kind() != ErrorKind::NotFound, |now| now != *was) { continue; }
        late.push(put_beside(&moved, &writes[*i].target).unwrap_or_else(|e| {
            eprintln!("外面改过的那份没另存 {}：{e}", moved.display());
            keep_stage = true;
            moved.clone()
        }));
    }
    if let Err(reason) = &done {
        let mut reason = reason.clone();
        if !conflicts.is_empty() {
            let at: Vec<_> = conflicts.iter().map(|p| p.display().to_string()).collect();
            reason.push_str(&format!(" 回滚冲突，留下的在：{}", at.join("、")));
        }
        if !restored {
            return Err(format!("{reason} 部分文件未能恢复，暂存目录：{}", stage.display()).into());
        }
        done = Err(reason);
    }
    if !keep_stage && let Err(e) = fs::remove_dir_all(&stage) {
        eprintln!("文件暂存目录没清掉 {}：{e}", stage.display());
    }
    done.map_err(|reason| if raced.get() { Unwritten::Changed(reason) } else { Unwritten::Failed(reason) })?;
    for (path, hash) in &entry.hashes {
        studio_watch::wrote(studio, path, *hash);
    }
    let paths: Vec<_> = entry.hashes.into_keys().collect();
    let indexed = reindex(data, studio, &paths);
    if let Err(e) = &indexed {
        eprintln!("文件没建好索引：{e}");
    }
    if !late.is_empty() {
        let at: Vec<_> = late.iter().map(|p| p.display().to_string()).collect();
        return Err(format!("已经写进去了，但外部编辑器同时也存了一份，另存在：{}。请读过两份再合并。", at.join("、")).into());
    }
    Ok(indexed.ok())
}

#[tauri::command(async)]
pub fn notes_log(state: tauri::State<crate::AppState>, limit: Option<usize>, undo_kind: Option<String>) -> Result<Vec<LogRow>, String> {
    let studio = state.studio();
    if let Some(kind) = undo_kind {
        return Ok(log::latest_undoable(&studio, &kind)?.into_iter().collect());
    }
    log_list(&studio, limit.unwrap_or(100))
}

#[tauri::command(async)]
pub fn notes_log_undo(state: tauri::State<crate::AppState>, entry: String) -> Result<(), String> {
    if !log_undo(&state.paths.root, &state.studio(), &entry)? {
        return Err("这条日志已经撤回。".into());
    }
    Ok(())
}
