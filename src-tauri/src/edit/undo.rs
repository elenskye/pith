//! 文献库的撤销（做法参考 Pomelo 的 `undo.rs`）。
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
/// 不是文献库的数据（界面的设置、补全的记录……），不记。字段的来源（`field_sources`）也不记：⌘Z 撤字段时它不跟着撤；
/// 入库的队列、盯着的文件夹是过程数据（2.0.0 第 17 期）
const SKIP: &[&str] = &["settings", "metadata_lookups", "item_openalex", "reader_states", "field_sources", "import_queue", "library_watch"];

struct Step {
    /// 这一步的号（对话里的改库行认它，2.0.0 第 14 期）
    id: String,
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

    /// 压一步，交回它的号
    pub fn push(&mut self, label: &str, forward: Vec<u8>, refs: Vec<DocRef>) -> String {
        let id = crate::common::new_uid().unwrap_or_else(|_| format!("{}-{}", label, self.undo.len()));
        self.undo.push(Step { id: id.clone(), label: label.into(), forward, refs });
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        id
    }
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
pub fn revert(c: &Connection, h: &mut History, id: &str, forward: &[u8], refs: Vec<DocRef>) -> Result<Reverted, String> {
    if let Some(i) = h.redo.iter().position(|s| s.id == id) {
        h.redo.remove(i);
        return Ok(Reverted::Already);
    }
    let at = h.undo.iter().position(|s| s.id == id);
    let bytes = at.map(|i| h.undo[i].forward.clone()).unwrap_or_else(|| forward.to_vec());
    if bytes.is_empty() {
        return Err("这一步没有记下改了什么，撤不回。".into());
    }
    if invert(&bytes).and_then(|inv| apply(c, &inv)).is_err() {
        // 不在两摞里（⌘Z 撤过以后重做那一摞被清了、App 重开过）而正向的整步还放得上：现在就是撤过的样子
        if at.is_none() && fits(c, &bytes) {
            return Ok(Reverted::Already);
        }
        return Err(REVERT_CHANGED.to_string());
    }
    let refs = match at {
        Some(i) => h.undo.remove(i).refs,
        None => refs,
    };
    Ok(Reverted::Done(refs))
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
    // 改了又改回去（净改动为空）：不压一个什么都不做的步
    Ok((out, (!bytes.is_empty()).then_some(bytes)))
}

const CHANGED: &str = "文献库在这之后又改过，这一步撤不回了。";

/// 违反外键的行（表, rowid）：放之前、放之后各数一次
fn dangling(c: &Connection) -> Result<std::collections::BTreeSet<(String, Option<i64>)>, String> {
    let mut st = c.prepare("PRAGMA foreign_key_check").map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?))).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// changeset 里已经有级联的改动，放的时候关掉外键动作（不然放回去的删除会再级联一次、撞上自己）。
/// 有任何冲突 = 数据变了 → 整步不做。外键关着放，放完查一遍：没记下的写入在这一步的行下面挂了东西
/// （新建的集合里又按 DOI 加了条目、新建的条目标了「不是重复」），撤掉它会留下指向不存在的行，也当数据变了、整步不做
fn apply(c: &Connection, changeset: &[u8]) -> Result<(), String> {
    c.execute_batch("PRAGMA foreign_keys = OFF").map_err(err)?;
    let r = apply_checked(c, changeset);
    c.execute_batch("PRAGMA foreign_keys = ON").map_err(err)?;
    r
}

fn apply_checked(c: &Connection, changeset: &[u8]) -> Result<(), String> {
    // 以前留下的悬空行不算这一步的
    let before = dangling(c)?;
    c.execute_batch("BEGIN").map_err(err)?;
    let mut input: &[u8] = changeset;
    let applied = c.apply_strm(&mut input, None::<fn(&str) -> bool>, |_: ConflictType, _| ConflictAction::SQLITE_CHANGESET_ABORT).map_err(|_| CHANGED.to_string());
    // 不记的那几张挂在条目下的（字段的来源、入库的队列）：条目撤没了就跟着清掉，不算悬空
    let swept = applied.and_then(|_| {
        c.execute_batch(
            "DELETE FROM field_sources WHERE item_id NOT IN (SELECT id FROM items);
             DELETE FROM item_openalex WHERE item_id NOT IN (SELECT id FROM items);
             UPDATE import_queue SET item_id = NULL WHERE item_id IS NOT NULL AND item_id NOT IN (SELECT id FROM items);",
        )
        .map_err(err)
    });
    let checked = swept.and_then(|_| dangling(c)).and_then(|after| if after.is_subset(&before) { Ok(()) } else { Err(CHANGED.to_string()) });
    match checked {
        Ok(()) => c.execute_batch("COMMIT").map_err(err).inspect_err(|_| {
            let _ = c.execute_batch("ROLLBACK");
        }),
        Err(e) => {
            let _ = c.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

/// 这份 changeset 现在能不能整份放上（只试，不留下）
fn fits(c: &Connection, changeset: &[u8]) -> bool {
    if c.execute_batch("PRAGMA foreign_keys = OFF; BEGIN").is_err() {
        let _ = c.execute_batch("PRAGMA foreign_keys = ON");
        return false;
    }
    let mut input: &[u8] = changeset;
    let ok = c.apply_strm(&mut input, None::<fn(&str) -> bool>, |_: ConflictType, _| ConflictAction::SQLITE_CHANGESET_ABORT).is_ok();
    let _ = c.execute_batch("ROLLBACK; PRAGMA foreign_keys = ON");
    ok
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

    /// 没记下的写入在这一步的行下面挂了东西：撤掉会留下悬空的行，整步不做（审核 7–9 期二.24 的三个例子）
    #[test]
    fn undoing_a_row_that_unrecorded_writes_hang_on_is_refused() {
        let c = crate::db::tests::memory_db();
        let now = "2026-12-04T08:00:00.000Z";
        let dangling = |c: &Connection| n(c, "SELECT count(*) FROM pragma_foreign_key_check");
        // 新建集合 → 按 DOI 加进这个集合（`metadata_add` 走 mutate，不记）→ 撤销新建集合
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
        assert_eq!(undo(&c, &mut h).unwrap().label, None, "这一摞清空了");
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
