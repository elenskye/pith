//! 文献库的撤销（做法参考 Pomelo 的 `undo.rs`）。
//!
//! 文献库里改数据的命令（编辑、批量改、合并、标签、集合、回收站）在一个 SQLite session 里跑，改了什么（连外键级联的）
//! 存成一份 changeset，压进内存里的一摞。⌘Z 放它的反面，⌘⇧Z 再放一次。只在这次打开期间，退出就清；最多 100 步；
//! 整库恢复时清空。永久删除、清空回收站不记（它们删文件，照旧先问）。
//!
//! 放回去时数据和记下的对不上（比如联网补全、永久删除）就只丢掉冲突的一步，其余仍可尝试撤销。
//! 只有修改时间（`updated_at`）对不上不算（3.4.3）：别处动过同一条的别的字段也会刷新它；这一步改的列没人动过就照放。撤销、重做动到的行修改时间一律记成现在（3.7.3）。
//! 搜索索引在 `search.db`（不在 session 里）：每一步记下它动过的文档，撤销、重做以后照着更新。
//!
//! 本机 MCP 是另一个进程（3.4.0 第 8 期）：它改库的每一步和改动在同一个写事务里记进 `library_steps`（[`stash`]），
//! App 压步、撤销、重做之前按先后收进这一摞、删掉那几行（[`unstash`]、[`History::absorb`]）。最多留 100 行，超过 7 天的启动时清掉。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

use rusqlite::{Connection, OptionalExtension};
use rusqlite::session::{ChangesetItem, ChangesetIter, ConflictAction, ConflictType, Session, invert_strm};
use rusqlite::types::ValueRef;
use serde::Serialize;

use crate::common::{Tx, err};
use crate::search::DocRef;

const LIMIT: usize = 100;
/// 不是文献库的数据（界面的设置、补全的记录……），不记。字段来源跟着字段一起撤销、重做。
/// 入库的队列、盯着的文件夹是过程数据（2.0.0 第 17 期）
/// 本机 MCP 记下的步（`library_steps`）自己也不记
const SKIP: &[&str] = &["settings", "metadata_lookups", "item_openalex", "reader_states", "local_reader_states", "import_queue", "library_watch", "library_steps"];

struct Step {
    /// 这一步的号（对话里的改库行认它，2.0.0 第 14 期）
    id: String,
    label: String,
    /// 身份和正向 changeset（这一步做了什么）
    forward: Vec<u8>,
    refs: Vec<DocRef>,
    /// 撤掉新建的条目时跟着清掉的字段来源、OpenAlex 记录、PDF 类型变化和段落（changeset），重做时放回来
    cleared: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct History {
    undo: Vec<Arc<Step>>,
    redo: Vec<Arc<Step>>,
}

impl History {
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// 压一步，交回它的号
    pub fn push(&mut self, label: &str, forward: Vec<u8>, refs: Vec<DocRef>) -> String {
        let id = crate::common::new_uid().unwrap_or_else(|_| format!("{}-{}", label, self.undo.len()));
        self.undo.push(Arc::new(Step { id: id.clone(), label: label.into(), forward, refs, cleared: Vec::new() }));
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        id
    }

    /// 这一步已经用 ⌘Z 撤了（在重做那一摞里）
    pub fn undone(&self, id: &str) -> bool {
        self.redo.iter().any(|s| s.id == id)
    }

    /// 撤销那一摞里各步的名字（先的在前）
    #[cfg(test)]
    pub fn undo_labels(&self) -> Vec<&str> {
        self.undo.iter().map(|s| s.label.as_str()).collect()
    }

    /// 收进本机 MCP 记下的步（[`unstash`] 取出来的，先的在前）：照 [`History::push`] 一步步压
    pub fn absorb(&mut self, steps: Vec<Stashed>) {
        for s in steps {
            self.push(&s.label, s.forward, s.refs);
        }
    }
}

/// 本机 MCP 记在 `library_steps` 里的一步
pub struct Stashed {
    pub label: String,
    pub forward: Vec<u8>,
    pub refs: Vec<DocRef>,
}

/// `library_steps` 最多留几天（App 启动时清，[`prune_stash`]）
const STASH_DAYS: i64 = 7;

/// 本机 MCP 这边：记下一步（在调用方的写事务里，回滚了这一行也没有）；表里只留最近的 100 行。交回这一行的号
pub fn stash(c: &Connection, label: &str, caller: &str, forward: &[u8], refs: &[DocRef]) -> Result<i64, String> {
    c.execute(
        "INSERT INTO library_steps (label, forward, refs, caller, at) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![label, forward, refs_text(refs), caller, crate::text::now_iso()],
    )
    .map_err(err)?;
    let id = c.last_insert_rowid();
    c.execute("DELETE FROM library_steps WHERE id <= ?1", [id - LIMIT as i64]).map_err(err)?;
    Ok(id)
}

/// App 这边：取出 `library_steps` 里全部的步（按记下的先后）并删掉，在调用方的写事务里
pub fn unstash(c: &Connection) -> Result<Vec<Stashed>, String> {
    let mut st = c.prepare_cached("SELECT id, label, forward, refs FROM library_steps ORDER BY id").map_err(err)?;
    let rows: Vec<(i64, Stashed)> = st
        .query_map([], |r| Ok((r.get(0)?, Stashed { label: r.get(1)?, forward: r.get(2)?, refs: refs_parse(&r.get::<_, String>(3)?) })))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    if let Some((last, _)) = rows.last() {
        c.execute("DELETE FROM library_steps WHERE id <= ?1", [last]).map_err(err)?;
    }
    Ok(rows.into_iter().map(|(_, s)| s).collect())
}

/// App 启动时：清掉超过 7 天的
pub fn prune_stash(c: &Connection) -> Result<(), String> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let cutoff = crate::text::iso_from_unix(now - STASH_DAYS * 86_400, 0);
    c.execute("DELETE FROM library_steps WHERE at < ?1", [cutoff]).map(|_| ()).map_err(err)
}

/// 整库换掉（恢复、导入整库）：记下的步对不上新库了
pub fn clear_stash(c: &Connection) -> Result<(), String> {
    c.execute("DELETE FROM library_steps", []).map(|_| ()).map_err(err)
}

/// 要更新索引的文档写成 `[["item",1],…]`（和对话里存的那一行同一种写法）
fn refs_text(refs: &[DocRef]) -> String {
    use crate::search::DocKind;
    let all: Vec<(&str, i64)> = refs
        .iter()
        .map(|r| (match r.kind {
            DocKind::Item => "item",
            DocKind::Attachment => "attachment",
            DocKind::Note => "note",
        }, r.id))
        .collect();
    serde_json::to_string(&all).unwrap_or_else(|_| "[]".into())
}

fn refs_parse(text: &str) -> Vec<DocRef> {
    let all: Vec<(String, i64)> = serde_json::from_str(text).unwrap_or_default();
    all.into_iter()
        .filter_map(|(kind, id)| match kind.as_str() {
            "item" => Some(DocRef::item(id)),
            "attachment" => Some(DocRef::attachment(id)),
            "note" => Some(DocRef::note(id)),
            _ => None,
        })
        .collect()
}

/// 撤掉指定的一步（对话里改库那一行的「撤销」，2.0.0 第 14 期）
#[derive(Debug, PartialEq)]
pub enum Reverted {
    /// 撤了；要更新索引的文档（这一步还在这一摞里时是它记下的，不在时是调用方给的）
    Done(Vec<DocRef>),
    /// 已经用 ⌘Z 撤过了（在重做那一摞里）：从重做那一摞拿掉，⌘⇧Z 不再把它放回来
    Already,
}

/// 撤销冲突（之后别处又改过同一行）：整步不做
pub const REVERT_CHANGED: &str = "之后又改过这几条，这一步撤不回了。";

/// 撤掉号是 `id` 的那一步：不必是栈顶。`forward` 是存在对话里的那份 changeset（App 重开过、这一摞里已经没有它时用它）。
/// 冲突（之后别处又改过同一行、撤了会留下悬空的行）整步不做；这一摞不清（别的步照样能撤）。撤成了从这一摞里拿掉它
pub(super) fn revert(c: &Connection, h: &mut History, id: &str, forward: &[u8], refs: Vec<DocRef>, verified: &Verified) -> Result<Reverted, String> {
    if let Some(i) = h.redo.iter().position(|s| s.id == id) {
        h.redo.remove(i);
        return Ok(Reverted::Already);
    }
    let at = h.undo.iter().position(|s| s.id == id);
    let bytes = at.map_or(forward, |i| h.undo[i].forward.as_slice());
    if bytes.is_empty() {
        return Err("这一步没有记下改了什么，撤不回。".into());
    }
    let done = write_without_fk(c, verified, |c, files| {
        // 同一步的存档可补 UID，先逐字节核对旧记录。
        let verified = if !bytes.starts_with(b"[") && forward.starts_with(b"[") && payload(forward)? == bytes {
            let end = forward.len() - bytes.len() - 1;
            let saved: Vec<Identity> = serde_json::from_slice(&forward[..end]).map_err(|_| OLD_IDS)?;
            let current = identities(c, bytes)?;
            if current.is_empty() || current.iter().any(|row| row.2.as_deref().is_none_or(str::is_empty) || !saved.contains(row)) {
                return Err(OLD_IDS.into());
            }
            Ok(bytes)
        } else {
            checked(c, bytes, &refs)
        };
        let bytes = match verified {
            // 新建的已经撤掉了：对象不在，正向的一步又放得上
            Err(e) if e == GONE && at.is_none() && fits(c, payload(bytes)?)? => return Ok(Reverted::Already),
            Err(e) if e == GONE => return Err(REVERT_CHANGED.into()),
            other => other?,
        };
        match apply(c, &invert(bytes)?, &[], files) {
            Ok(_) => Ok(Reverted::Done(at.map_or(refs, |i| h.undo[i].refs.clone()))),
            // 退出 App 或清掉重做栈以后，试放正向的一步来判定是否已撤。
            Err(e) if e == CHANGED && at.is_none() && fits(c, bytes)? => Ok(Reverted::Already),
            Err(e) if e == CHANGED => Err(REVERT_CHANGED.into()),
            Err(e) => Err(e),
        }
    })?;
    if let Some(i) = at {
        h.undo.remove(i);
    }
    Ok(done)
}

/// 旧记录确认不了关联对象时整步拒绝。
pub const OLD_IDS: &str = "这一步是旧版记的，对象对不准了，撤不回。";

/// 旧关联的两端都要能认回。整行有 uid；普通编辑可用同一行记下的修改时间核对。
pub fn ambiguous(c: &Connection, mut changeset: &[u8], refs: &[DocRef]) -> Result<bool, String> {
    use rusqlite::fallible_streaming_iterator::FallibleStreamingIterator as _;
    use rusqlite::hooks::Action;
    let legacy = !changeset.starts_with(b"[");
    changeset = payload(changeset)?;
    let mut needed = HashMap::new();
    if legacy {
        for (table, id, uid) in identities(c, changeset)? {
            needed.insert((table, id), uid);
        }
    }
    let stamps = stamps(c)?;
    let input: &mut dyn std::io::Read = &mut changeset;
    let mut rows = ChangesetIter::start_strm(&input).map_err(err)?;
    let (mut linked, mut named) = (HashSet::new(), HashSet::new());
    while let Some(row) = rows.next().map_err(err)? {
        let op = row.op().map_err(err)?;
        let inserted = op.code() == Action::SQLITE_INSERT;
        let int = |col: usize| match if inserted { row.new_value(col) } else { row.old_value(col) } {
            Ok(ValueRef::Integer(n)) => Some(n),
            _ => None,
        };
        let table = op.table_name();
        if let Some(stamp) = stamps.get(table)
            && let Some(id) = int(stamp.key)
            && let Some(uid) = needed.remove(&(table.to_owned(), id))
        {
            // 导入会沿用原库的创建时间，故还要核本机生成的 ULID。相同毫秒分不清先后。
            if op.code() == Action::SQLITE_UPDATE {
                let Ok(ValueRef::Text(time)) = row.new_value(stamp.column) else { return Ok(true) };
                let Some(ms) = uid.as_deref().and_then(crate::common::uid_millis) else { return Ok(true) };
                let born = crate::text::iso_from_unix((ms / 1000) as i64, (ms % 1000) as u32);
                let created: String = c.query_row(&format!("SELECT created_at FROM {table} WHERE id=?1"), [id], |r| r.get(0)).map_err(err)?;
                if time.len() != born.len() || born.as_bytes() >= time || created.as_bytes() >= time {
                    return Ok(true);
                }
            }
        }
        match table {
            "item_tags" | "attachment_tags" | "note_tags" | "annotation_tags" => linked.extend(int(1)),
            "tags" => named.extend(int(0)),
            "creators" if op.code() == Action::SQLITE_UPDATE => {
                let item: Option<i64> = c.query_row("SELECT item_id FROM creators WHERE id = ?1", [int(0)], |r| r.get(0)).optional().map_err(err)?;
                if item.is_some_and(|i| !refs.contains(&DocRef::item(i))) {
                    return Ok(true);
                }
            }
            _ => {}
        }
    }
    Ok(!needed.is_empty() || !linked.is_subset(&named))
}

// changeset 只记改过的列。用同一份带身份的记录传给内存、MCP 和对话，旧的仍是原始 SQLite 字节。
type Identity = (String, i64, Option<String>);

fn identities(c: &Connection, mut bytes: &[u8]) -> Result<Vec<Identity>, String> {
    use rusqlite::fallible_streaming_iterator::FallibleStreamingIterator as _;
    use rusqlite::hooks::Action;
    let input: &mut dyn std::io::Read = &mut bytes;
    let mut rows = ChangesetIter::start_strm(&input).map_err(err)?;
    let mut ids = HashSet::new();
    let mut columns = HashMap::new();
    let mut schema = c.prepare_cached(
        "SELECT t.cid, f.\"table\" FROM pragma_foreign_key_list(?1) f JOIN pragma_table_info(?1) t ON t.name = f.\"from\"
         WHERE f.\"table\" IN ('items','collections','attachments','notes','annotations')
         UNION ALL SELECT cid, ?1 FROM pragma_table_info(?1) WHERE name='id' AND ?1 IN ('items','collections','attachments','notes','annotations')"
    ).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let op = row.op().map_err(err)?;
        let table = op.table_name();
        if !columns.contains_key(table) {
            let fields = schema.query_map([table], |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, String>(1)?)))
                .map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
            columns.insert(table.to_owned(), fields);
        }
        for (col, parent) in &columns[table] {
            if op.code() != Action::SQLITE_INSERT && let Ok(ValueRef::Integer(id)) = row.old_value(*col) {
                ids.insert((parent.clone(), id));
            }
            if op.code() != Action::SQLITE_DELETE && let Ok(ValueRef::Integer(id)) = row.new_value(*col) {
                ids.insert((parent.clone(), id));
            }
        }
        // 只改作者名字时，changeset 里没有所属条目列。
        if table == "creators" && op.code() == Action::SQLITE_UPDATE
            && let ValueRef::Integer(id) = row.old_value(0).map_err(err)?
        {
            let item = c.query_row("SELECT item_id FROM creators WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
            ids.insert(("items".into(), item));
        }
    }
    ids.into_iter().map(|(table, id)| Ok((table.clone(), id, uid(c, &table, id)?))).collect()
}

fn uid(c: &Connection, table: &str, id: i64) -> Result<Option<String>, String> {
    if !matches!(table, "items" | "collections" | "attachments" | "notes" | "annotations") {
        return Err(CHANGED.into());
    }
    c.prepare_cached(&format!("SELECT uid FROM {table} WHERE id=?1")).map_err(err)?
        .query_row([id], |r| r.get(0)).optional().map_err(err)
}

fn payload(bytes: &[u8]) -> Result<&[u8], String> {
    if bytes.starts_with(b"[") {
        bytes.splitn(2, |b| *b == b'\n').nth(1).ok_or_else(|| CHANGED.to_string())
    } else {
        Ok(bytes)
    }
}

/// 身份按正向写完的状态记。重做在同一事务里放完再核，冲突就整笔回滚。
fn checked<'a>(c: &Connection, bytes: &'a [u8], refs: &[DocRef]) -> Result<&'a [u8], String> {
    if !bytes.starts_with(b"[") {
        return if ambiguous(c, bytes, refs)? { Err(OLD_IDS.into()) } else { Ok(bytes) };
    }
    let end = bytes.iter().position(|b| *b == b'\n').ok_or(CHANGED)?;
    let ids: Vec<Identity> = serde_json::from_slice(&bytes[..end]).map_err(|_| CHANGED)?;
    for (table, id, expected) in ids {
        let now = uid(c, &table, id)?;
        if now != expected {
            return Err(if now.is_none() { GONE } else { WRONG_UID }.into());
        }
    }
    Ok(&bytes[end + 1..])
}

/// 跑 `f`，记下它改了什么；什么都没改交回 None
pub fn record<T>(c: &Connection, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<(T, Option<Vec<u8>>), String> {
    let mut s = Session::new(c).map_err(err)?;
    s.table_filter(Some(|t: &str| !SKIP.contains(&t)));
    s.attach(None::<&str>).map_err(err)?;
    let out = f(c)?;
    if s.is_empty() {
        return Ok((out, None));
    }
    let mut bytes = Vec::new();
    s.changeset_strm(&mut bytes).map_err(err)?;
    if !bytes.is_empty() {
        let mut saved = serde_json::to_vec(&identities(c, &bytes)?).map_err(err)?;
        saved.push(b'\n');
        saved.extend(bytes);
        bytes = saved;
    }
    // 改了又改回去（净改动为空）：不压一个什么都不做的步
    Ok((out, (!bytes.is_empty()).then_some(bytes)))
}

const WRONG_UID: &str = "文献库里的编号已换了对象，撤不回。";
const GONE: &str = "改的条目已经不在文献库里，撤不回。";
const CHANGED: &str = "文献库在这之后又改过，这一步撤不回了。";

/// 违反外键的行（表, rowid）：放之前、放之后各数一次
fn dangling(c: &Connection) -> Result<std::collections::BTreeSet<(String, Option<i64>)>, String> {
    let mut st = c.prepare("PRAGMA foreign_key_check").map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?))).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// 挪一份原件；Studio 和数据目录不在一个盘上时复制好再删
fn carry(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() { return Ok(()); }
    if let Err(e) = std::fs::copy(from, to) {
        crate::originals::remove_read_only(to);
        return Err(e);
    }
    crate::originals::remove_read_only(from);
    Ok(())
}

/// 撤销时收起来的原件（`Trash/Library/<附件 uid>/`）过了 7 天：重做不了了，挪进废纸篓
pub fn sweep_originals(data: &Path, trash: &crate::originals::Trash) {
    let week = std::time::Duration::from_secs(7 * 24 * 3600);
    for dir in std::fs::read_dir(data.join("Trash/Library")).into_iter().flatten().flatten() {
        // 收进来时文件夹的修改时间就是那一刻
        let old = dir.metadata().ok().filter(|m| m.is_dir()).and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|d| d > week);
        if !old { continue; }
        for f in std::fs::read_dir(dir.path()).into_iter().flatten().flatten() {
            if let Err(e) = trash.put(&f.path()) { eprintln!("收起来的原件没能放进废纸篓：{e}"); }
        }
        let _ = std::fs::remove_dir(dir.path());
    }
}

struct Original {
    uid: String,
    rel: String,
    sha: String,
    restore: bool,
}

impl Original {
    fn read(c: &Connection, row: &ChangesetItem, inserted: bool, restore: bool) -> Result<Option<Self>, String> {
        let value = |i| if inserted { row.new_value(i) } else { row.old_value(i) };
        if value(3).map_err(err)? != ValueRef::Text(b"stored") { return Ok(None); }
        let col: i64 = c.query_row("SELECT cid FROM pragma_table_info('attachments') WHERE name='path'", [], |r| r.get(0)).map_err(err)?;
        let ValueRef::Text(path) = value(col as usize).map_err(err)? else { return Ok(None) };
        let rel = std::str::from_utf8(path).map_err(err)?.to_owned();
        let uid = value(1).map_err(err)?.as_str().map_err(err)?.to_owned();
        if !rel.starts_with("Library/") || uid.contains(['/', '\\']) || matches!(uid.as_str(), "" | "." | "..") {
            return Err(CHANGED.into());
        }
        let sha = value(4).map_err(err)?.as_str().unwrap_or_default().to_owned();
        Ok(Some(Self { uid, rel, sha, restore }))
    }

    fn source(&self, data: &Path, studio: &crate::Studio) -> Result<PathBuf, String> {
        let path = studio.abs(&self.rel).ok_or(CHANGED)?;
        let (base, from) = if self.restore {
            (data.join("Trash"), data.join("Trash/Library").join(&self.uid).join(path.file_name().ok_or(CHANGED)?))
        } else {
            (studio.library(), path)
        };
        if from.symlink_metadata().is_ok() && !crate::studio::real_chain(&base, from.parent().ok_or(CHANGED)?) {
            return Err(format!("原件目录已变：{}", self.rel));
        }
        Ok(from)
    }
}

pub(super) type Verified = HashMap<PathBuf, (String, std::fs::Metadata)>;

// 先看要撤的那一步，不出栈、不收走 MCP 的记录。大文件在库锁外读，真正移动前再核身份。
pub(super) fn verify_originals(state: &crate::AppState, target: Option<(&str, &[u8])>, redo: bool) -> Result<Verified, String> {
    use rusqlite::fallible_streaming_iterator::FallibleStreamingIterator as _;
    use rusqlite::hooks::Action;
    let pending = state.with_db(|c| {
        let h = super::commands::history(state)?;
        let stash: Option<Vec<u8>>;
        let forward = if let Some((id, saved)) = target {
            if h.undone(id) { return Ok(Vec::new()); }
            h.undo.iter().find(|s| s.id == id).map_or(saved, |s| s.forward.as_slice())
        } else {
            stash = c.query_row("SELECT forward FROM library_steps ORDER BY id DESC LIMIT 1", [], |r| r.get(0)).optional().map_err(err)?;
            if redo && stash.is_some() { return Ok(Vec::new()); }
            let stack = if redo { &h.redo } else { &h.undo };
            let Some(bytes) = stash.as_deref().or_else(|| stack.last().map(|s| s.forward.as_slice())) else { return Ok(Vec::new()) };
            bytes
        };
        let mut bytes = payload(forward)?;
        let input: &mut dyn std::io::Read = &mut bytes;
        let mut rows = ChangesetIter::start_strm(&input).map_err(err)?;
        let mut sizes = HashMap::new();
        let mut files = Vec::new();
        while let Some(row) = rows.next().map_err(err)? {
            let op = row.op().map_err(err)?;
            let inserted = match op.code() {
                Action::SQLITE_INSERT => true,
                Action::SQLITE_DELETE => false,
                _ => continue,
            };
            if op.table_name() == "attachments" && let Some(file) = Original::read(c, row, inserted, inserted == redo)? {
                files.push(file);
            } else if op.table_name() == "files" && inserted {
                sizes.insert(row.new_value(0).map_err(err)?.as_str().map_err(err)?.to_owned(), row.new_value(1).map_err(err)?.as_i64().map_err(err)?);
            }
        }
        if files.is_empty() { return Ok(Vec::new()); }
        let data = c.path().and_then(|p| Path::new(p).parent()).ok_or("找不到文献库目录。")?;
        let studio = crate::studio::resolve(c, data);
        files.into_iter().map(|file| {
            let size = match sizes.get(&file.sha) {
                Some(n) => Some(*n),
                None => c.query_row("SELECT size FROM files WHERE sha256=?1", [&file.sha], |r| r.get(0)).optional().map_err(err)?,
            };
            Ok((file.source(data, &studio)?, file, size))
        }).collect()
    })?;
    let mut verified = HashMap::new();
    for (path, file, size) in pending {
        let meta = match path.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            other => other.map_err(|e| format!("读不了原件 {}：{e}", file.rel))?,
        };
        if !meta.is_file() || size.is_some_and(|n| n as u64 != meta.len())
            || zotero_import::util::hash_file(&path).map_err(|e| format!("读不了原件 {}：{e}", file.rel))?.0 != file.sha
        {
            return Err(format!("原件已被替换：{}。放回原件后可重试。", file.rel));
        }
        verified.insert(path, (file.sha, meta));
    }
    Ok(verified)
}

/// changeset 自带级联改动。外键动作须在事务开始前关闭，避免重复级联。
fn write_without_fk<T>(c: &Connection, verified: &Verified, f: impl FnOnce(&Connection, &mut Vec<Original>) -> Result<T, String>) -> Result<T, String> {
    use rusqlite::config::DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY;
    let was_enabled = c.db_config(SQLITE_DBCONFIG_ENABLE_FKEY).map_err(err)?;
    c.set_db_config(SQLITE_DBCONFIG_ENABLE_FKEY, false).map_err(err)?;
    // 先验完数据库，再挪文件。提交失败或后面的文件挪不动，按相反顺序放回。
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let result = super::commands::write_tx(c, |c| {
        let mut files = Vec::new();
        let out = f(c, &mut files)?;
        if files.is_empty() { return Ok(out); }
        let data = c.path().and_then(|p| Path::new(p).parent()).ok_or("找不到文献库目录。")?;
        let studio = crate::studio::resolve(c, data);
        for file in files {
            let from = file.source(data, &studio)?;
            let (folder, name) = file.rel.rsplit_once('/').ok_or(CHANGED)?;
            // 站主事先拿走的原件照旧可撤，核对后才消失的要重试。
            let meta = match from.symlink_metadata() {
                Err(e) if !file.restore && e.kind() == std::io::ErrorKind::NotFound && !verified.contains_key(&from) => continue,
                result => result.map_err(|e| format!("原件不在 {}：{e}", file.rel))?,
            };
            let unchanged = verified.get(&from).is_some_and(|(sha, old)| {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    if (old.dev(), old.ino(), old.ctime(), old.ctime_nsec()) != (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()) { return false; }
                }
                meta.is_file() && sha == &file.sha && old.len() == meta.len() && old.modified().ok() == meta.modified().ok()
            });
            if !unchanged { return Err(format!("原件或撤销记录已变：{}。请重试。", file.rel)); }
            let dest = if file.restore {
                crate::studio::real_dirs(&studio.root, folder)?
            } else {
                crate::studio::real_dirs(data, &format!("Trash/Library/{}", file.uid))?
            };
            let to = dest.join(name);
            if to.symlink_metadata().is_ok() { return Err("原件目标位置已被占用。".into()); }
            carry(&from, &to).map_err(|e| format!("挪不了原件：{e}"))?;
            moved.push((from, to));
        }
        Ok(out)
    });
    for (from, to) in moved.iter().rev() {
        let empty = if result.is_ok() { from } else {
            if let Err(e) = carry(to, from) { eprintln!("原件没能放回：{e}"); }
            to
        };
        if let Some(dir) = empty.parent() { let _ = std::fs::remove_dir(dir); }
    }
    c.set_db_config(SQLITE_DBCONFIG_ENABLE_FKEY, was_enabled).map_err(err)?;
    result
}

/// 有任何冲突 = 数据变了 → 整步不做。外键关着放，放完查一遍：没记下的写入在这一步的行下面挂了东西
/// （新建的集合里又有别处加的条目、新建的条目标了「不是重复」），撤掉它会留下指向不存在的行，也当数据变了、整步不做。
/// `cleared`：重做时一起放回来的、上次撤销清掉的那几行；交回这一次清掉的
fn apply(c: &Connection, changeset: &[u8], cleared: &[u8], files: &mut Vec<Original>) -> Result<Vec<u8>, String> {
    use rusqlite::fallible_streaming_iterator::FallibleStreamingIterator as _;
    use rusqlite::hooks::Action;
    let before = dangling(c)?;
    let tx = Tx::begin(c)?;
    let stamps = stamps(c)?;
    // 只碰这一步增删的原件和 PDF 材料。先把后台判定的 scan/full 还原成记步时的值，
    // 其他列仍由 SQLite 逐列核对。重做时用 cleared 放回判定结果和后台新增的段落。
    let mut gone = Vec::new();
    let mut derived = Session::new(c).map_err(err)?;
    derived.attach(Some("kb_materials")).map_err(err)?;
    let mut pdfs = Vec::new();
    let mut removed = Vec::new();
    let mut originals = Vec::new();
    let mut passage_materials = HashSet::new();
    let mut only_derived = true;
    // 改回去的、放回来的行：修改时间记成现在，不跟着退回去，按它增量列的（`pith_library_list`）才看得到
    let mut touched: std::collections::BTreeSet<(String, i64)> = std::collections::BTreeSet::new();
    let mut bytes = changeset;
    let input: &mut dyn std::io::Read = &mut bytes;
    let mut rows = ChangesetIter::start_strm(&input).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let op = row.op().map_err(err)?;
        if op.table_name() == "passages" {
            let parent = match op.code() {
                Action::SQLITE_INSERT => row.new_value(1),
                Action::SQLITE_DELETE => row.old_value(1),
                _ => { only_derived = false; continue; }
            };
            if let ValueRef::Integer(id) = parent.map_err(err)? { passage_materials.insert(id); }
        }
        if op.code() != Action::SQLITE_DELETE && let Some(stamp) = stamps.get(op.table_name()) {
            let key = if op.code() == Action::SQLITE_INSERT { row.new_value(stamp.key) } else { row.old_value(stamp.key) };
            if let ValueRef::Integer(id) = key.map_err(err)? { touched.insert((op.table_name().to_string(), id)); }
        }
        let restore = match op.code() {
            Action::SQLITE_INSERT => true,
            Action::SQLITE_DELETE => false,
            _ => continue,
        };
        if !matches!(op.table_name(), "attachments" | "kb_materials") { continue; }
        let value = |i| if restore { row.new_value(i) } else { row.old_value(i) };
        let ValueRef::Integer(id) = value(0).map_err(err)? else { continue };
        match op.table_name() {
            "attachments" => originals.extend(Original::read(c, row, restore, restore)?),
            "kb_materials" => {
                let source: i64 = c.query_row("SELECT cid FROM pragma_table_info('kb_materials') WHERE name='source_kind'", [], |r| r.get(0)).map_err(err)?;
                if value(source as usize).map_err(err)? != ValueRef::Text(b"attachment") { continue; }
                if restore {
                    pdfs.push(id);
                } else {
                    let kind = value(3).map_err(err)?.as_str().map_err(err)?;
                    c.execute("UPDATE kb_materials SET kind=?2 WHERE id=?1 AND kind IN ('full','scan') AND ?2 IN ('full','scan') AND kind<>?2", rusqlite::params![id,kind]).map_err(err)?;
                    removed.push(id);
                }
            }
            _ => {}
        }
    }
    derived.changeset_strm(&mut gone).map_err(err)?;
    drop(derived);
    let mut stale = Vec::new();
    for id in &removed {
        let mut st = c.prepare_cached("SELECT id FROM passages WHERE material_id=?1").map_err(err)?;
        stale.extend(st.query_map([id], |r| r.get::<_, i64>(0)).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?);
    }
    // 入库时已有缓存的段落也会被后台重切。只在这些段落全属本步增删的附件材料时，
    // 跳过旧快照，撤销时由 cleared 收下当前整组，重做时按原编号放回。
    let derived_passages = only_derived && !passage_materials.is_empty()
        && passage_materials.iter().all(|id| removed.contains(id) || pdfs.contains(id));
    apply_rows(c, changeset, &stamps, derived_passages)?;
    let now = crate::text::now_iso();
    for (table, id) in touched {
        let key = &stamps[&table].key_name;
        c.execute(&format!("UPDATE \"{table}\" SET updated_at = ?1 WHERE \"{key}\" = ?2"), rusqlite::params![now, id]).map_err(err)?;
    }
    if !cleared.is_empty() {
        apply_rows(c, &invert(cleared)?, &stamps, false)?;
    }
    // 旧记录没记来源，后台也可能新增来源和队列记录；条目撤没了就跟着清掉
    let mut s = Session::new(c).map_err(err)?;
    for t in ["field_sources", "item_openalex", "passages"] {
        s.attach(Some(t)).map_err(err)?;
    }
    c.execute_batch(
            "DELETE FROM field_sources WHERE item_id NOT IN (SELECT id FROM items);
             DELETE FROM item_openalex WHERE item_id NOT IN (SELECT id FROM items);
             UPDATE import_queue SET item_id = NULL WHERE item_id IS NOT NULL AND item_id NOT IN (SELECT id FROM items);",
        )
        .map_err(err)?;
    for id in removed {
        c.execute("DELETE FROM passages WHERE material_id=?1", [id]).map_err(err)?;
    }
    let mut restored = Vec::new();
    for id in pdfs {
        let mut st = c.prepare_cached("SELECT id, role, text FROM passages WHERE material_id=?1").map_err(err)?;
        restored.extend(st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?);
    }
    if !stale.is_empty() || !restored.is_empty() {
        crate::kb::index::update(c, &restored, &stale)?;
    }
    s.changeset_strm(&mut gone).map_err(err)?;
    drop(s);
    if !dangling(c)?.is_subset(&before) {
        return Err(CHANGED.into());
    }
    tx.commit()?;
    files.extend(originals);
    Ok(gone)
}

/// 带修改时间的表：`updated_at` 是第几列、整数主键是第几列和它的名字
struct Stamp {
    column: usize,
    key: usize,
    key_name: String,
}
type Stamps = Arc<HashMap<String, Stamp>>;

fn stamps(c: &Connection) -> Result<Stamps, String> {
    let mut st = c
        .prepare(
            "SELECT m.name, u.cid, k.cid, k.name FROM sqlite_master m
             JOIN pragma_table_info(m.name) u ON u.name = 'updated_at'
             JOIN pragma_table_info(m.name) k ON k.pk = 1 AND upper(k.type) = 'INTEGER'
             WHERE m.type = 'table' AND NOT EXISTS (SELECT 1 FROM pragma_table_info(m.name) WHERE pk > 1)",
        )
        .map_err(err)?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, Stamp { column: r.get::<_, i64>(1)? as usize, key: r.get::<_, i64>(2)? as usize, key_name: r.get(3)? })))
        .map_err(err)?;
    Ok(Arc::new(rows.collect::<Result<_, _>>().map_err(err)?))
}

/// 这一行和记下的只差修改时间。这一步改的别的列有一处对不上就不是
fn only_stamp_differs(item: &ChangesetItem, stamps: &Stamps) -> bool {
    let differs = || -> Option<bool> {
        let op = item.op().ok()?;
        let stamp = stamps.get(op.table_name())?;
        let mut differs = false;
        for col in 0..op.number_of_columns() as usize {
            // UPDATE 里没改的列没有旧值，不比
            let Ok(old) = item.old_value(col) else { continue };
            if old != item.conflict(col).ok()? {
                if col != stamp.column {
                    return None;
                }
                differs = true;
            }
        }
        Some(differs)
    };
    differs().unwrap_or(false)
}

/// 放一份 changeset。只差修改时间的行照放
fn apply_rows(c: &Connection, mut changeset: &[u8], stamps: &Stamps, derived_passages: bool) -> Result<(), String> {
    let conflict = Arc::new(AtomicBool::new(false));
    let reported = conflict.clone();
    let known = stamps.clone();
    c.apply_strm(&mut changeset, Some(move |table: &str| !derived_passages || table != "passages"), move |kind: ConflictType, item: ChangesetItem| {
        if matches!(kind, ConflictType::SQLITE_CHANGESET_DATA) && only_stamp_differs(&item, &known) {
            return ConflictAction::SQLITE_CHANGESET_REPLACE;
        }
        reported.store(true, Ordering::Relaxed);
        ConflictAction::SQLITE_CHANGESET_ABORT
    }).map_err(|e| if conflict.load(Ordering::Relaxed) { CHANGED.into() } else { err(e) })
}

/// 这份 changeset 现在能不能整份放上（只试，不留下）
fn fits(c: &Connection, changeset: &[u8]) -> Result<bool, String> {
    let _tx = Tx::begin(c)?;
    match apply_rows(c, changeset, &stamps(c)?, false) {
        Ok(()) => Ok(true),
        Err(e) if e == CHANGED => Ok(false),
        Err(e) => Err(e),
    }
}

fn invert(changeset: &[u8]) -> Result<Vec<u8>, String> {
    let mut input: &[u8] = changeset;
    let mut out = Vec::new();
    invert_strm(&mut input, &mut out).map_err(err)?;
    Ok(out)
}

/// 撤销、重做了哪一步：名字（「加标签」）和要更新索引的文档；没有可撤的是 None
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    pub label: Option<String>,
    #[serde(skip)]
    pub refs: Vec<DocRef>,
}

#[cfg(test)]
pub fn undo(c: &Connection, h: &mut History) -> Result<Done, String> {
    step_back(c, h, false, &Verified::new())
}

#[cfg(test)]
pub fn redo(c: &Connection, h: &mut History) -> Result<Done, String> {
    step_back(c, h, true, &Verified::new())
}

pub(super) fn step_back(c: &Connection, h: &mut History, redo: bool, verified: &Verified) -> Result<Done, String> {
    let mut next = h.clone();
    let done = write_without_fk(c, verified, |c, files| {
        next.absorb(unstash(c)?);
        let (from, to) = if redo { (&mut next.redo, &mut next.undo) } else { (&mut next.undo, &mut next.redo) };
        let Some(s) = from.pop() else { return Ok(Ok(Done { label: None, refs: vec![] })) };
        let result = if redo {
            let bytes = payload(&s.forward)?;
            let tx = Tx::begin(c)?;
            apply(c, bytes, &s.cleared, files).and_then(|cleared| {
                checked(c, &s.forward, &s.refs)?;
                tx.commit()?;
                Ok(cleared)
            })
        } else {
            checked(c, &s.forward, &s.refs).and_then(|bytes| apply(c, &invert(bytes)?, &[], files))
        };
        if result.is_err() { files.clear(); }
        match result {
            // 只丢弃冲突的这一步。数据库错误则回滚整笔，也不改内存。
            Err(e) if [CHANGED, WRONG_UID, GONE].contains(&e.as_str()) => Ok(Err(if redo { e.replace("撤不回", "重做不了") } else { e })),
            Err(e) => Err(e),
            Ok(cleared) => {
                let done = Done { label: Some(s.label.clone()), refs: s.refs.clone() };
                let same = s.cleared == cleared;
                to.push(if same { s } else { Arc::new(Step { id: s.id.clone(), label: s.label.clone(), forward: s.forward.clone(), refs: s.refs.clone(), cleared }) });
                Ok(Ok(done))
            }
        }
    })?;
    *h = next;
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{self, Target};

    fn revert(c: &Connection, h: &mut History, id: &str, forward: &[u8], refs: Vec<DocRef>) -> Result<Reverted, String> {
        super::revert(c, h, id, forward, refs, &Verified::new())
    }

    fn step(c: &Connection, h: &mut History, label: &str, f: impl FnOnce(&Connection) -> Result<(), String>) {
        let ((), cs) = record(c, f).unwrap();
        if let Some(b) = cs {
            h.push(label, b, vec![]);
        }
    }

    fn n(c: &Connection, sql: &str) -> i64 {
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn title(c: &Connection, id: i64) -> String {
        c.query_row("SELECT value FROM item_fields WHERE item_id = ?1 AND field = 'title'", [id], |r| r.get(0)).unwrap_or_default()
    }

    #[test]
    fn put_away_originals_go_to_the_trash_after_a_week() {
        let data = crate::db::tests::temp_dir("undo-sweep");
        let trash = crate::originals::Trash::Folder(data.join("Trash"));
        for (uid, days) in [("old", 8), ("new", 6)] {
            let dir = data.join("Trash/Library").join(uid);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{uid}.pdf")), uid).unwrap();
            let then = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
            std::fs::File::open(&dir).unwrap().set_modified(then).unwrap();
        }
        sweep_originals(&data, &trash);
        assert!(data.join("Trash/old.pdf").is_file() && !data.join("Trash/Library/old").exists());
        assert!(data.join("Trash/Library/new/new.pdf").is_file());
    }

    /// 没有附加行要存的步：整个挪过去，不复制
    #[test]
    fn a_plain_step_moves_without_copying() {
        let c = crate::db::tests::memory_db();
        let mut h = History::default();
        let a = edit::item_create(&c, "book", None).unwrap();
        step(&c, &mut h, "加标签", |c| edit::tags_add(c, &[Target::item(a)], "经济学").map(|_| ()));
        let s = h.undo[0].clone();
        undo(&c, &mut h).unwrap();
        assert!(Arc::ptr_eq(&s, &h.redo[0]));
        redo(&c, &mut h).unwrap();
        assert!(Arc::ptr_eq(&s, &h.undo[0]));
    }

    #[test]
    fn edits_tags_collections_trash_and_merge_undo_and_redo() {
        let c = crate::db::tests::memory_db();
        let mut h = History::default();
        let a = edit::item_create(&c, "book", None).unwrap();
        let b = edit::item_create(&c, "book", None).unwrap();
        let patch = |t: &str| serde_json::from_value::<edit::ItemPatch>(serde_json::json!({ "fields": { "title": t } })).unwrap();
        edit::item_update(&c, a, &patch("国富论")).unwrap();
        edit::item_update(&c, b, &patch("国富论（重复）")).unwrap();
        crate::metadata::put_setting(&c, "x.ui", Some("1")).unwrap();

        step(&c, &mut h, "改条目", |c| edit::item_update(c, a, &patch("国民财富的性质和原因")).map(|_| ()));
        step(&c, &mut h, "加标签", |c| edit::tags_add(c, &[Target::item(a), Target::item(b)], "经济学").map(|_| ()));
        let coll = edit::collection_create(&c, "书", None).unwrap();
        step(&c, &mut h, "放进集合", |c| edit::collection_add(c, coll, &[Target::item(a)]).map(|_| ()));
        step(&c, &mut h, "移进回收站", |c| edit::trash(c, &[Target::item(b)]).map(|_| ()));
        step(&c, &mut h, "改设置", |c| crate::metadata::put_setting(c, "x.ui", Some("2")));
        assert_eq!(h.undo.len(), 4, "设置不记");

        assert_eq!(n(&c, "SELECT count(*) FROM items WHERE deleted_at IS NOT NULL"), 1);
        assert_eq!(undo(&c, &mut h).unwrap().label.as_deref(), Some("移进回收站"));
        assert_eq!(n(&c, "SELECT count(*) FROM items WHERE deleted_at IS NOT NULL"), 0);
        assert_eq!(undo(&c, &mut h).unwrap().label.as_deref(), Some("放进集合"));
        assert_eq!(n(&c, "SELECT count(*) FROM collection_items"), 0);
        assert_eq!(undo(&c, &mut h).unwrap().label.as_deref(), Some("加标签"));
        assert_eq!(n(&c, "SELECT count(*) FROM item_tags"), 0);
        assert_eq!(undo(&c, &mut h).unwrap().label.as_deref(), Some("改条目"));
        assert_eq!(title(&c, a), "国富论");
        assert_eq!(undo(&c, &mut h).unwrap().label, None);

        assert_eq!(redo(&c, &mut h).unwrap().label.as_deref(), Some("改条目"));
        assert_eq!(title(&c, a), "国民财富的性质和原因");
        assert_eq!(redo(&c, &mut h).unwrap().label.as_deref(), Some("加标签"));
        assert_eq!(n(&c, "SELECT count(*) FROM item_tags"), 2);

        // 合并：被并掉的条目、挪过去的标签都回来，同一个编号
        step(&c, &mut h, "合并", |c| edit::items_merge(c, a, &[b]).map(|_| ()));
        assert_eq!(n(&c, "SELECT count(*) FROM items WHERE deleted_at IS NULL"), 1);
        undo(&c, &mut h).unwrap();
        assert_eq!(n(&c, "SELECT count(*) FROM items WHERE deleted_at IS NULL"), 2);
        assert_eq!(title(&c, b), "国富论（重复）");
        let fk: i64 = n(&c, "PRAGMA foreign_keys");
        assert_eq!(fk, 1, "外键开回来了");

        // 做了新的一步，重做的那一摞清掉
        step(&c, &mut h, "删标签", |c| {
            let id: i64 = c.query_row("SELECT id FROM tags", [], |r| r.get(0)).map_err(err)?;
            edit::tag_delete(c, id).map(|_| ())
        });
        assert_eq!(redo(&c, &mut h).unwrap().label, None);
        undo(&c, &mut h).unwrap();
        assert_eq!(n(&c, "SELECT count(*) FROM item_tags"), 2, "删标签撤回来，挂着的也回来");
    }

    /// ⌘Z 撤过、又改了别的（重做那一摞清了）：对话里那一行再撤，认作已经撤过，不报「之后又改过」
    #[test]
    fn reverting_a_step_already_undone_after_redo_was_cleared_is_already() {
        let c = crate::db::tests::memory_db();
        let mut h = History::default();
        let a = edit::item_create(&c, "book", None).unwrap();
        let b = edit::item_create(&c, "book", None).unwrap();
        let ((), cs) = record(&c, |c| edit::tags_add(c, &[Target::item(a)], "就业").map(|_| ())).unwrap();
        let forward = cs.unwrap();
        let id = h.push("加标签", forward.clone(), vec![]);
        undo(&c, &mut h).unwrap();
        step(&c, &mut h, "改别的", |c| edit::items_set_field(c, &[b], "date", "1999").map(|_| ()));
        assert_eq!(revert(&c, &mut h, &id, &forward, vec![]).unwrap(), Reverted::Already);
        assert_eq!(n(&c, &format!("SELECT count(*) FROM item_tags WHERE item_id = {a}")), 0, "试放的不留下");
        // 之后别处真改过同一行（不是撤过的样子）：照旧报冲突
        let ((), cs) = record(&c, |c| edit::items_set_field(c, &[a], "date", "1776").map(|_| ())).unwrap();
        let forward = cs.unwrap();
        c.execute("UPDATE item_fields SET value = '1777' WHERE item_id = ?1 AND field = 'date'", [a]).unwrap();
        h.clear();
        assert_eq!(revert(&c, &mut h, "gone", &forward, vec![]).unwrap_err(), REVERT_CHANGED);
    }

    #[test]
    fn a_failed_commit_keeps_the_stash_and_both_history_stacks() {
        let dir = crate::db::tests::temp_dir("undo-stash-commit");
        let path = dir.join("library.db");
        let mut c = Connection::open(&path).unwrap();
        crate::db::configure(&c).unwrap();
        c.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA busy_timeout = 0").unwrap();
        crate::db::migrate(&mut c, crate::db::MIGRATIONS, &dir).unwrap();
        let other = Connection::open(&path).unwrap();
        let item = edit::item_create(&c, "book", None).unwrap();
        let mut h = History::default();
        step(&c, &mut h, "改题名", |c| edit::items_set_field(c, &[item], "title", "旧题名").map(|_| ()));
        step(&c, &mut h, "改日期", |c| edit::items_set_field(c, &[item], "date", "2026").map(|_| ()));
        undo(&c, &mut h).unwrap();
        super::super::commands::write_tx(&other, |other| {
            let ((), cs) = record(other, |c| edit::items_set_field(c, &[item], "title", "MCP 新题名").map(|_| ()))?;
            stash(other, "MCP · 改题名", "MCP", &cs.unwrap(), &[])?;
            Ok(())
        }).unwrap();
        other.execute_batch("BEGIN").unwrap();
        assert_eq!(title(&other, item), "MCP 新题名");
        assert!(undo(&c, &mut h).is_err(), "另一连接读着，提交会失败");
        assert_eq!(h.undo_labels(), ["改题名"]);
        assert_eq!(h.redo[0].label, "改日期");
        assert_eq!(n(&c, "SELECT count(*) FROM library_steps"), 1);
        assert_eq!(title(&c, item), "MCP 新题名");
        other.execute_batch("ROLLBACK").unwrap();
        assert_eq!(undo(&c, &mut h).unwrap().label.as_deref(), Some("MCP · 改题名"));
        assert_eq!(title(&c, item), "旧题名");
        assert_eq!(n(&c, "SELECT count(*) FROM library_steps"), 0);
    }

    #[test]
    fn a_step_whose_rows_changed_since_is_refused_whole() {
        let c = crate::db::tests::memory_db();
        let mut h = History::default();
        let a = edit::item_create(&c, "book", None).unwrap();
        let patch = |t: &str| serde_json::from_value::<edit::ItemPatch>(serde_json::json!({ "fields": { "title": t } })).unwrap();
        step(&c, &mut h, "改条目", |c| edit::item_update(c, a, &patch("甲")).map(|_| ()));
        // 两步不落在同一毫秒：条目的修改时间不一样
        std::thread::sleep(std::time::Duration::from_millis(3));
        step(&c, &mut h, "批量改", |c| edit::items_set_field(c, &[a], "date", "1776").map(|_| ()));
        // 别处（联网补全）又改了同一条的同一个字段
        c.execute("UPDATE item_fields SET value = '1777' WHERE item_id = ?1 AND field = 'date'", [a]).unwrap();
        assert!(undo(&c, &mut h).is_err());
        let date: String = c.query_row("SELECT value FROM item_fields WHERE item_id = ?1 AND field = 'date'", [a], |r| r.get(0)).unwrap();
        assert_eq!(date, "1777", "整步不做");
        assert_eq!(title(&c, a), "甲");
        assert_eq!(undo(&c, &mut h).unwrap().label.as_deref(), Some("改条目"), "更早的步仍可撤");
    }

    /// 去掉标签、再加别的标签：新标签拿新编号，撤「去掉」照撤，两个都在。3.7.0 以前新标签占着旧编号，误报「又改过」
    #[test]
    fn a_new_tag_does_not_block_undoing_the_removal_of_an_old_one() {
        let c = crate::db::tests::memory_db();
        let mut h = History::default();
        let a = edit::item_create(&c, "book", None).unwrap();
        let on = [Target::item(a)];
        edit::tags_add(&c, &on, "旧标签").unwrap();
        step(&c, &mut h, "去掉标签", |c| edit::tags_remove(c, &on, "旧标签").map(|_| ()));
        edit::tags_add(&c, &on, "新标签").unwrap();
        assert_eq!(undo(&c, &mut h).unwrap().label.as_deref(), Some("去掉标签"));
        let names = |c: &Connection| -> Vec<String> { c.prepare("SELECT t.name FROM tags t JOIN item_tags l ON l.tag_id = t.id ORDER BY t.name").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect() };
        assert_eq!(names(&c), ["新标签", "旧标签"]);
        redo(&c, &mut h).unwrap();
        assert_eq!(names(&c), ["新标签"]);
    }

    /// 作者同理：改了一条的作者，别的条目又加了作者，照撤
    #[test]
    fn new_creators_elsewhere_do_not_block_undoing_creators() {
        let c = crate::db::tests::memory_db();
        let mut h = History::default();
        let (a, b) = (edit::item_create(&c, "book", None).unwrap(), edit::item_create(&c, "book", None).unwrap());
        let patch = |names: &[&str]| edit::ItemPatch {
            creators: Some(names.iter().map(|n| edit::CreatorInput { role: "author".into(), family: None, given: None, literal: Some(n.to_string()) }).collect()),
            ..Default::default()
        };
        edit::item_update(&c, a, &patch(&["张三", "李四"])).unwrap();
        step(&c, &mut h, "改作者", |c| edit::item_update(c, a, &patch(&["张三"])).map(|_| ()));
        edit::item_update(&c, b, &patch(&["王五", "赵六"])).unwrap();
        undo(&c, &mut h).unwrap();
        let of = |c: &Connection, id: i64| -> Vec<String> { c.prepare("SELECT literal FROM creators WHERE item_id = ?1 ORDER BY position").unwrap().query_map([id], |r| r.get(0)).unwrap().map(Result::unwrap).collect() };
        assert_eq!(of(&c, a), ["张三", "李四"]);
        assert_eq!(of(&c, b), ["王五", "赵六"]);
        redo(&c, &mut h).unwrap();
        assert_eq!(of(&c, a), ["张三"]);
    }

    /// 撤回来以后又改了名的，仍不动
    #[test]
    fn a_restored_tag_renamed_later_is_left_alone() {
        let c = crate::db::tests::memory_db();
        let a = edit::item_create(&c, "book", None).unwrap();
        let on = [Target::item(a)];
        edit::tags_add(&c, &on, "旧标签").unwrap();
        let tag = n(&c, "SELECT id FROM tags");
        let ((), cs) = record(&c, |c| edit::tags_remove(c, &on, "旧标签").map(|_| ())).unwrap();
        let forward = cs.unwrap();
        let mut h = History::default();
        let id = h.push("去掉标签", forward.clone(), vec![]);
        undo(&c, &mut h).unwrap();
        edit::tag_rename(&c, tag, "新标签").unwrap();
        assert_eq!(revert(&c, &mut History::default(), &id, &forward, vec![]).unwrap_err(), REVERT_CHANGED);
        assert_eq!(n(&c, "SELECT count(*) FROM tags WHERE name = '新标签'"), 1);
        assert_eq!(n(&c, "SELECT count(*) FROM item_tags"), 1);
    }

    #[test]
    fn reused_item_cannot_inherit_a_tag() {
        let c = crate::db::tests::memory_db();
        let a = edit::item_create(&c, "book", None).unwrap();
        let b = edit::item_create(&c, "book", None).unwrap();
        edit::tags_add(&c, &[Target::item(a), Target::item(b)], "共用").unwrap();
        let (_, step) = record(&c, |c| edit::tags_remove(c, &[Target::item(b)], "共用")).unwrap();
        c.execute("DELETE FROM items WHERE id=?1", [b]).unwrap();
        assert_eq!(edit::item_create(&c, "book", None).unwrap(), b);
        assert!(revert(&c, &mut History::default(), "old", &step.unwrap(), vec![]).is_err());
        assert_eq!(n(&c, "SELECT count(*) FROM item_tags"), 1);
    }

    #[test]
    fn a_created_item_already_undone_is_recognised() {
        let c = crate::db::tests::memory_db();
        let (_, step) = record(&c, |c| edit::item_create(c, "book", None)).unwrap();
        let step = step.unwrap();
        assert!(matches!(revert(&c, &mut History::default(), "old", &step, vec![]).unwrap(), Reverted::Done(_)));
        assert!(matches!(revert(&c, &mut History::default(), "old", &step, vec![]).unwrap(), Reverted::Already));
        // 编号给了别的条目：不算撤过
        edit::item_create(&c, "book", None).unwrap();
        assert!(revert(&c, &mut History::default(), "old", &step, vec![]).is_err());
    }

    #[test]
    fn redo_rechecks_the_item_in_the_same_transaction() {
        let c = crate::db::tests::memory_db();
        let a = edit::item_create(&c, "book", None).unwrap();
        let b = edit::item_create(&c, "book", None).unwrap();
        edit::tags_add(&c, &[Target::item(a)], "共用").unwrap();
        let mut history = History::default();
        step(&c, &mut history, "加标签", |c| edit::tags_add(c, &[Target::item(b)], "共用").map(|_| ()));
        undo(&c, &mut history).unwrap();
        c.execute("DELETE FROM items WHERE id=?1", [b]).unwrap();
        assert_eq!(edit::item_create(&c, "book", None).unwrap(), b);
        assert!(redo(&c, &mut history).unwrap_err().contains("重做"));
        assert_eq!(n(&c, "SELECT count(*) FROM item_tags"), 1);
    }

    #[test]
    fn legacy_links_need_both_endpoints() {
        let c = crate::db::tests::memory_db();
        c.execute_batch("
            INSERT INTO collections(id,uid,name,created_at,updated_at) VALUES(1,'c','集合','','');
            INSERT INTO attachments(id,uid,kind,created_at,updated_at) VALUES(1,'a','linked_url','','');
            INSERT INTO notes(id,uid,html,created_at,updated_at) VALUES(1,'n','正文','','');
            INSERT INTO annotations(id,uid,attachment_id,kind,page_index,position,sort_key,created_at,updated_at)
                VALUES(1,'h',1,'note',0,'{}','1','','');
        ").unwrap();
        for link in ["collection_notes", "collection_attachments", "annotation_tags", "note_tags", "attachment_tags"] {
            let (_, bytes) = record(&c, |c| {
                if link.ends_with("_tags") {
                    c.execute("INSERT INTO tags(name) VALUES(?1)", [link]).map_err(err)?;
                    c.execute(&format!("INSERT INTO {link} VALUES(1, last_insert_rowid(), 'manual')"), []).map_err(err)?;
                } else {
                    c.execute(&format!("INSERT INTO {link} VALUES(1,1)"), []).map_err(err)?;
                }
                Ok(())
            }).unwrap();
            assert!(ambiguous(&c, payload(&bytes.unwrap()).unwrap(), &[]).unwrap(), "{link}");
        }
        let (_, bytes) = record(&c, |c| edit::item_create(c, "book", None)).unwrap();
        assert!(!ambiguous(&c, payload(&bytes.unwrap()).unwrap(), &[]).unwrap());
    }

    #[test]
    fn legacy_title_edit_needs_independent_uid_when_stamp_is_missing() {
        let c = crate::db::tests::memory_db();
        let id = edit::item_create(&c, "book", None).unwrap();
        c.execute("UPDATE items SET title='甲' WHERE id=?1", [id]).unwrap();
        let (_, saved) = record(&c, |c| c.execute("UPDATE items SET title='乙' WHERE id=?1", [id]).map_err(err)).unwrap();
        let saved = saved.unwrap();
        let raw = payload(&saved).unwrap();
        let refs = vec![DocRef::item(id)];
        assert_eq!(revert(&c, &mut History::default(), "old", raw, refs.clone()).unwrap_err(), OLD_IDS);
        let mut h = History::default();
        let step = h.push("编辑", raw.to_vec(), refs.clone());
        let uid: String = c.query_row("SELECT uid FROM items", [], |r| r.get(0)).unwrap();
        c.execute("UPDATE items SET uid='other'", []).unwrap();
        assert_eq!(revert(&c, &mut h, &step, &saved, refs.clone()).unwrap_err(), OLD_IDS);
        c.execute("UPDATE items SET uid=?1", [uid]).unwrap();
        assert!(matches!(revert(&c, &mut h, &step, &saved, refs), Ok(Reverted::Done(_))));
        assert_eq!(c.query_row("SELECT title FROM items", [], |r| r.get::<_, String>(0)).unwrap(), "甲");
    }

    #[test]
    fn legacy_edit_with_earlier_identity_can_be_undone() {
        let c = crate::db::tests::memory_db();
        let id = edit::item_create(&c, "book", None).unwrap();
        c.execute("UPDATE items SET uid='01ARZ3NDEKTSV4RRFFQ69G5FAV', created_at='2019-01-01T00:00:00.000Z', updated_at='2020-01-01T00:00:00.000Z'", []).unwrap();
        let (_, saved) = record(&c, |c| edit::items_set_field(c, &[id], "title", "编辑")).unwrap();
        let bytes = saved.unwrap();
        assert!(matches!(revert(&c, &mut History::default(), "old", payload(&bytes).unwrap(), vec![DocRef::item(id)]), Ok(Reverted::Done(_))));
    }

    #[test]
    fn legacy_last_tag_cannot_follow_reused_item_id() {
        let c = crate::db::tests::memory_db();
        let id = edit::item_create(&c, "book", None).unwrap();
        edit::tags_add(&c, &[Target::item(id)], "独占").unwrap();
        let (_, saved) = record(&c, |c| edit::tags_remove(c, &[Target::item(id)], "独占")).unwrap();
        c.execute("DELETE FROM items WHERE id=?1", [id]).unwrap();
        assert_eq!(edit::item_create(&c, "book", None).unwrap(), id);
        let bytes = saved.unwrap();
        let result = revert(&c, &mut History::default(), "old", payload(&bytes).unwrap(), vec![DocRef::item(id)]);
        assert!(matches!(result, Err(e) if e == OLD_IDS));
        assert_eq!(n(&c, "SELECT count(*) FROM item_tags"), 0);
    }

    #[test]
    fn steps_recorded_with_reusable_ids_are_voided_when_ambiguous() {
        let c = crate::db::tests::memory_db();
        let (a, b) = (edit::item_create(&c, "book", None).unwrap(), edit::item_create(&c, "book", None).unwrap());
        let kept = |f: &dyn Fn(&Connection) -> Result<(), String>| record(&c, f).unwrap().1.unwrap();
        let added = kept(&|c| edit::tags_add(c, &[Target::item(a)], "共用").map(|_| ()));
        assert!(!ambiguous(&c, &added, &[DocRef::item(a)]).unwrap(), "这一步自己建的标签，名字可核");
        edit::tags_add(&c, &[Target::item(b)], "共用").unwrap();
        let removed = kept(&|c| edit::tags_remove(c, &[Target::item(a)], "共用").map(|_| ()));
        assert!(ambiguous(&c, &removed, &[DocRef::item(a)]).unwrap(), "标签还有别处在用，只记着编号");
        let titled = kept(&|c| edit::items_set_field(c, &[a], "title", "题名").map(|_| ()));
        assert!(!ambiguous(&c, &titled, &[DocRef::item(a)]).unwrap());
        // 作者行现在是别的条目的
        c.execute("INSERT INTO creators (id, item_id, role, literal, position) VALUES (900, ?1, 'author', '甲', 0)", [a]).unwrap();
        let renamed = kept(&|c| c.execute("UPDATE creators SET literal = '乙' WHERE id = 900", []).map(|_| ()).map_err(err));
        assert!(!ambiguous(&c, &renamed, &[DocRef::item(a)]).unwrap());
        c.execute("UPDATE creators SET item_id = ?1 WHERE id = 900", [b]).unwrap();
        assert!(ambiguous(&c, &renamed, &[DocRef::item(a)]).unwrap());
    }

    /// 别处（没记下的写入）动过同一条的别的字段：只有修改时间对不上，这一步照撤、照重做，修改时间记成现在
    #[test]
    fn another_field_changed_elsewhere_does_not_block_undo() {
        let c = crate::db::tests::memory_db();
        let mut h = History::default();
        let a = edit::item_create(&c, "book", None).unwrap();
        let patch = |field: &str, v: &str| serde_json::from_value::<edit::ItemPatch>(serde_json::json!({ "fields": { field: v } })).unwrap();
        let stamp = |c: &Connection| c.query_row("SELECT updated_at FROM items WHERE id = ?1", [a], |r| r.get::<_, String>(0)).unwrap();
        let abstract_of = |c: &Connection| c.query_row("SELECT abstract FROM items WHERE id = ?1", [a], |r| r.get::<_, Option<String>>(0)).unwrap().unwrap_or_default();
        edit::item_update(&c, a, &patch("title", "旧题名")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
        step(&c, &mut h, "改题名", |c| edit::item_update(c, a, &patch("title", "新题名")).map(|_| ()));
        std::thread::sleep(std::time::Duration::from_millis(3));
        edit::item_update(&c, a, &patch("abstractNote", "补全填的摘要")).unwrap();
        let filled = stamp(&c);

        std::thread::sleep(std::time::Duration::from_millis(3));
        assert_eq!(undo(&c, &mut h).unwrap().label.as_deref(), Some("改题名"));
        assert_eq!(title(&c, a), "旧题名");
        assert_eq!(n(&c, "SELECT count(*) FROM items WHERE title = '旧题名'"), 1, "条目表上的题名列跟着回去");
        assert_eq!(abstract_of(&c), "补全填的摘要", "别处填的字段留着");
        assert!(stamp(&c) > filled, "修改时间记成现在，不退回改题名之前");

        std::thread::sleep(std::time::Duration::from_millis(3));
        let undone = stamp(&c);
        assert_eq!(redo(&c, &mut h).unwrap().label.as_deref(), Some("改题名"));
        assert_eq!(title(&c, a), "新题名");
        assert_eq!(abstract_of(&c), "补全填的摘要");
        assert!(stamp(&c) > undone);
    }

    /// 撤销、重做也算改动：修改时间记成现在，不退回原来的（清单按它增量列）；连着撤几步不碍事
    #[test]
    fn undo_and_redo_count_as_changes() {
        let c = crate::db::tests::memory_db();
        let mut h = History::default();
        let wait = || std::thread::sleep(std::time::Duration::from_millis(3));
        let a = edit::item_create(&c, "book", None).unwrap();
        let other = edit::item_create(&c, "book", None).unwrap();
        let stamp = |id: i64| c.query_row("SELECT updated_at FROM items WHERE id = ?1", [id], |r| r.get::<_, String>(0)).unwrap();
        let patch = |t: &str| serde_json::from_value::<edit::ItemPatch>(serde_json::json!({ "fields": { "title": t } })).unwrap();
        let untouched = stamp(other);
        for t in ["一", "二"] {
            wait();
            step(&c, &mut h, "改题名", |c| edit::item_update(c, a, &patch(t)).map(|_| ()));
        }
        wait();
        step(&c, &mut h, "移进回收站", |c| edit::trash(c, &[edit::Target::item(a)]).map(|_| ()));
        let mut last = stamp(a);
        let mut moved = |what: &str| {
            let now = stamp(a);
            assert!(now > last, "{what}");
            last = now;
        };
        for (title_now, what) in [("二", "撤回收站"), ("一", "撤第二次改名"), ("", "撤第一次改名")] {
            wait();
            undo(&c, &mut h).unwrap();
            assert_eq!(c.query_row("SELECT COALESCE(title, '') FROM items WHERE id = ?1 AND deleted_at IS NULL", [a], |r| r.get::<_, String>(0)).unwrap(), title_now, "{what}");
            moved(what);
        }
        for what in ["重做一", "重做二", "重做三"] {
            wait();
            redo(&c, &mut h).unwrap();
            moved(what);
        }
        assert_eq!(stamp(other), untouched, "没动到的不变");
    }

    /// 别处改了这一步改过的那一列：照旧整步不做
    #[test]
    fn the_same_column_changed_elsewhere_still_blocks_undo() {
        let c = crate::db::tests::memory_db();
        let mut h = History::default();
        let a = edit::item_create(&c, "book", None).unwrap();
        let patch = |t: &str| serde_json::from_value::<edit::ItemPatch>(serde_json::json!({ "fields": { "title": t } })).unwrap();
        step(&c, &mut h, "改题名", |c| edit::item_update(c, a, &patch("新题名")).map(|_| ()));
        std::thread::sleep(std::time::Duration::from_millis(3));
        edit::item_update(&c, a, &patch("别处改的题名")).unwrap();
        assert!(undo(&c, &mut h).is_err());
        assert_eq!(title(&c, a), "别处改的题名");
        assert_eq!(n(&c, "SELECT count(*) FROM items WHERE title = '别处改的题名'"), 1);
    }

    /// 没记下的写入在这一步的行下面挂了东西：撤掉会留下悬空的行，整步不做（审核 7–9 期二.24 的三个例子）
    #[test]
    fn undoing_a_row_that_unrecorded_writes_hang_on_is_refused() {
        let c = crate::db::tests::memory_db();
        let now = "2026-12-04T08:00:00.000Z";
        let dangling = |c: &Connection| n(c, "SELECT count(*) FROM pragma_foreign_key_check");
        // 新建集合 → 没记下的写入往里加了一条 → 撤销新建集合
        let mut h = History::default();
        let item = edit::item_create(&c, "book", None).unwrap();
        let mut coll = 0;
        step(&c, &mut h, "新建集合", |c| {
            coll = edit::collection_create(c, "新书", None)?;
            Ok(())
        });
        c.execute("INSERT INTO collection_items (collection_id, item_id) VALUES (?1, ?2)", [coll, item]).unwrap();
        assert_eq!(undo(&c, &mut h).unwrap_err(), CHANGED);
        assert_eq!(n(&c, "SELECT count(*) FROM collections WHERE deleted_at IS NULL"), 1, "集合还在");
        assert_eq!(dangling(&c), 0);
        assert_eq!(n(&c, "PRAGMA foreign_keys"), 1);
        assert_eq!(undo(&c, &mut h).unwrap().label, None, "冲突的步已移除");
        // 新建条目 →「不是重复」（只插 duplicate_dismissals）→ 撤销新建条目
        let mut x = 0;
        step(&c, &mut h, "新建条目", |c| {
            x = edit::item_create(c, "book", None)?;
            Ok(())
        });
        let (a, b) = (item.min(x), item.max(x));
        c.execute("INSERT INTO duplicate_dismissals (item_a, item_b, created_at) VALUES (?1, ?2, ?3)", rusqlite::params![a, b, now]).unwrap();
        assert!(undo(&c, &mut h).is_err());
        assert_eq!(n(&c, &format!("SELECT count(*) FROM items WHERE id = {x}")), 1, "条目还在");
        assert_eq!(dangling(&c), 0);
        // 新建条目 → 自动补全失败只插 metadata_lookups（不记的表）→ 撤销新建条目
        let mut y = 0;
        step(&c, &mut h, "新建条目", |c| {
            y = edit::item_create(c, "book", None)?;
            Ok(())
        });
        c.execute("INSERT INTO metadata_lookups (item_id, identifier, trigger, status, created_at, updated_at) VALUES (?1, 'doi:10.1/x', 'add', 'failed', ?2, ?2)", rusqlite::params![y, now]).unwrap();
        assert!(undo(&c, &mut h).is_err());
        assert_eq!(n(&c, &format!("SELECT count(*) FROM items WHERE id = {y}")), 1);
        assert_eq!(dangling(&c), 0);
        // 没挂东西的照样撤得回；以前就悬空的行不挡后面的撤销
        c.execute_batch("PRAGMA foreign_keys = OFF; INSERT INTO collection_items (collection_id, item_id) VALUES (99999, 99999); PRAGMA foreign_keys = ON;").unwrap();
        let old = dangling(&c);
        assert!(old > 0);
        let mut z = 0;
        step(&c, &mut h, "新建条目", |c| {
            z = edit::item_create(c, "book", None)?;
            Ok(())
        });
        assert_eq!(undo(&c, &mut h).unwrap().label.as_deref(), Some("新建条目"));
        assert_eq!(n(&c, &format!("SELECT count(*) FROM items WHERE id = {z}")), 0);
        assert_eq!(dangling(&c), old, "以前那一行还在，没多");
    }

    /// 改了又改回去：不压一个空步
    #[test]
    fn a_change_undone_within_the_same_command_is_not_a_step() {
        let c = crate::db::tests::memory_db();
        let a = edit::item_create(&c, "book", None).unwrap();
        let patch = |t: &str| serde_json::from_value::<edit::ItemPatch>(serde_json::json!({ "fields": { "title": t } })).unwrap();
        edit::item_update(&c, a, &patch("甲")).unwrap();
        let set = |c: &Connection, t: &str| c.execute("UPDATE item_fields SET value = ?2 WHERE item_id = ?1 AND field = 'title'", rusqlite::params![a, t]).map(|_| ()).map_err(err);
        let ((), cs) = record(&c, |c| {
            set(c, "乙")?;
            set(c, "甲")
        })
        .unwrap();
        assert!(cs.is_none(), "净改动为空");
        let ((), cs) = record(&c, |c| set(c, "乙")).unwrap();
        assert!(cs.is_some());
    }

    /// 本机 MCP 记下的步：最多留 100 行；收进来照 push 的规矩（清重做、限 100 步），先的在前；超过 7 天的清掉
    #[test]
    fn stashed_steps_are_capped_absorbed_in_order_and_pruned() {
        let c = crate::db::tests::memory_db();
        let count = |c: &Connection| n(c, "SELECT count(*) FROM library_steps");
        for i in 0..105 {
            stash(&c, &format!("Claude · {i}"), "Claude", b"x", &[DocRef::item(i), DocRef::note(7)]).unwrap();
        }
        assert_eq!(count(&c), 100);
        let mut h = History::default();
        h.push("App 的", vec![], vec![]);
        h.redo.push(Arc::new(Step { id: "r".into(), label: "重做的".into(), forward: vec![], refs: vec![], cleared: vec![] }));
        let got = unstash(&c).unwrap();
        assert_eq!(count(&c), 0);
        assert_eq!(got[0].label, "Claude · 5", "最早的 5 行挤掉了");
        assert_eq!(got[0].refs, [DocRef::item(5), DocRef::note(7)]);
        h.absorb(got);
        assert!(h.redo.is_empty(), "清了重做");
        assert_eq!(h.undo.len(), LIMIT);
        assert_eq!(h.undo.last().unwrap().label, "Claude · 104");
        assert_eq!(h.undo[0].label, "Claude · 5", "App 的那一步挤出去了");
        // 启动时清掉超过 7 天的
        stash(&c, "新的", "Claude", b"x", &[]).unwrap();
        c.execute("INSERT INTO library_steps (label, forward, caller, at) VALUES ('旧的', x'00', 'Claude', '2020-01-01T00:00:00.000Z')", []).unwrap();
        prune_stash(&c).unwrap();
        assert_eq!(unstash(&c).unwrap().iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["新的"]);
        stash(&c, "又一步", "Claude", b"x", &[]).unwrap();
        clear_stash(&c).unwrap();
        assert_eq!(count(&c), 0);
    }

    /// 记进表的那一行自己不进 changeset
    #[test]
    fn the_stash_table_is_not_recorded() {
        let c = crate::db::tests::memory_db();
        let ((), cs) = record(&c, |c| stash(c, "Claude · 改条目", "Claude", b"x", &[]).map(|_| ())).unwrap();
        assert!(cs.is_none());
    }

    #[test]
    fn keeps_at_most_a_hundred_steps() {
        let mut h = History::default();
        for i in 0..105 {
            h.push(&format!("{i}"), vec![], vec![]);
        }
        assert_eq!(h.undo.len(), LIMIT);
        assert_eq!(h.undo[0].label, "5");
    }
}
