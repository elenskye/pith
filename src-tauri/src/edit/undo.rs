//! 文献库的撤销（2.0.0 第 9 期，`decisions/0059`；做法参考 Pomelo 的 `undo.rs`）。
//!
//! 文献库里改数据的命令（编辑、批量改、合并、标签、集合、回收站）在一个 SQLite session 里跑，改了什么（连外键级联的）
//! 存成一份 changeset，压进内存里的一摞。⌘Z 放它的反面，⌘⇧Z 再放一次。只在这次打开期间，退出就清；最多 100 步；
//! 整库恢复时清空。永久删除、清空回收站不记（它们删文件，照旧先问）。
//!
//! 放回去时数据和记下的对不上（别处改过同一行，比如联网补全、永久删除）就整步不做、清空这一摞，不放一半。
//! 搜索索引在 `search.db`（不在 session 里）：每一步记下它动过的文档，撤销、重做以后照着更新。

use rusqlite::Connection;
use rusqlite::session::{ConflictAction, ConflictType, Session, invert_strm};
use serde::Serialize;

use crate::common::err;
use crate::search::DocRef;

const LIMIT: usize = 100;
/// 不是文献库的数据（界面的设置、补全的记录……），不记
const SKIP: &[&str] = &["settings", "metadata_lookups", "reader_states"];

struct Step {
    label: String,
    /// 正向的 changeset（这一步做了什么）
    forward: Vec<u8>,
    refs: Vec<DocRef>,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl History {
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub fn push(&mut self, label: &str, forward: Vec<u8>, refs: Vec<DocRef>) {
        self.undo.push(Step { label: label.into(), forward, refs });
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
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
    Ok((out, Some(bytes)))
}

/// changeset 里已经有级联的改动，放的时候关掉外键动作（不然放回去的删除会再级联一次、撞上自己）。
/// 有任何冲突 = 数据变了 → 整步不做
fn apply(c: &Connection, changeset: &[u8]) -> Result<(), String> {
    c.execute_batch("PRAGMA foreign_keys = OFF").map_err(err)?;
    let mut input: &[u8] = changeset;
    let r = c.apply_strm(&mut input, None::<fn(&str) -> bool>, |_: ConflictType, _| ConflictAction::SQLITE_CHANGESET_ABORT);
    c.execute_batch("PRAGMA foreign_keys = ON").map_err(err)?;
    r.map_err(|_| "文献库在这之后又改过，这一步撤不回了。".to_string())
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

pub fn undo(c: &Connection, h: &mut History) -> Result<Done, String> {
    let Some(s) = h.undo.pop() else { return Ok(Done { label: None, refs: vec![] }) };
    if let Err(e) = invert(&s.forward).and_then(|inv| apply(c, &inv)) {
        h.clear();
        return Err(e);
    }
    let done = Done { label: Some(s.label.clone()), refs: s.refs.clone() };
    h.redo.push(s);
    Ok(done)
}

pub fn redo(c: &Connection, h: &mut History) -> Result<Done, String> {
    let Some(s) = h.redo.pop() else { return Ok(Done { label: None, refs: vec![] }) };
    if let Err(e) = apply(c, &s.forward) {
        h.clear();
        return Err(e.replace("撤不回", "重做不了"));
    }
    let done = Done { label: Some(s.label.clone()), refs: s.refs.clone() };
    h.undo.push(s);
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{self, Target};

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

    #[test]
    fn a_step_whose_rows_changed_since_is_refused_whole() {
        let c = crate::db::tests::memory_db();
        let mut h = History::default();
        let a = edit::item_create(&c, "book", None).unwrap();
        let patch = |t: &str| serde_json::from_value::<edit::ItemPatch>(serde_json::json!({ "fields": { "title": t } })).unwrap();
        step(&c, &mut h, "改条目", |c| edit::item_update(c, a, &patch("甲")).map(|_| ()));
        step(&c, &mut h, "批量改", |c| edit::items_set_field(c, &[a], "date", "1776").map(|_| ()));
        // 别处（联网补全）又改了同一条的同一个字段
        c.execute("UPDATE item_fields SET value = '1777' WHERE item_id = ?1 AND field = 'date'", [a]).unwrap();
        assert!(undo(&c, &mut h).is_err());
        let date: String = c.query_row("SELECT value FROM item_fields WHERE item_id = ?1 AND field = 'date'", [a], |r| r.get(0)).unwrap();
        assert_eq!(date, "1777", "整步不做");
        assert_eq!(title(&c, a), "甲");
        assert_eq!(undo(&c, &mut h).unwrap().label, None, "这一摞清空了");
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
