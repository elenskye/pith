//! 写的工具在 App 里怎么做：算计划（每一项改的是谁、改哪、原来的、改成的，
//! 在回滚的事务里试一遍）、照计划做（只做勾了的，一次算撤销的一步）、撤销回答里的那一行。
//! 这里是三个分派和共用的；每个领域自带算计划、照做、撤销：`library`、`preset`。
//!
//! 权限、花钱的门槛不在这里：`harness::perms` 只那一处查，这里的 [`apply`] 只由它（经 `Env::change_apply`）调。

pub(crate) mod library;
mod preset;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use rusqlite::Connection;

use crate::AppState;
use crate::edit;
use crate::harness::perms::{self, Applied, ChangeItem, Plan, Row, Spend};

use crate::import::intake::add::{self, New};
use library::{Refused, coll_alive, field_value};
use preset::{preset_conv, preset_now};

/// 一项改动怎么做（存在卡上的每一项里：卡上显示的和真做的是同一份）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    /// `by`：补全（`pith_library_complete`）的来源标签（`lookup:<哪家>` / `pdf` / `rule`）；空的是 Agent 自己改的（记 `model`）
    Field {
        item: i64,
        field: String,
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
        /// 改稿的读到的是哪一版（`library::item_rev`）；没带的照卡上「原来的」核
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rev: Option<String>,
    },
    /// 作者整组换掉（补全，2.0.0 第 17 期）。`previous`：当时的整组；3.7.3 以前的补全没存
    Creators {
        item: i64,
        creators: Vec<edit::CreatorInput>,
        by: String,
        #[serde(default)]
        previous: Option<Vec<edit::CreatorInput>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rev: Option<String>,
    },
    TagAdd { item: i64, tag: String },
    TagRemove { item: i64, tag: String },
    /// 新建集合（同一张卡上放进它的几项认它）
    CollCreate { name: String, parent: Option<i64> },
    /// 放进集合：`coll` 空着是这张卡上新建的那一个
    CollAdd { coll: Option<i64>, name: String, item: i64 },
    CollRemove { coll: i64, item: i64 },
    Merge { master: i64, other: i64 },
    Trash { item: i64 },
    /// 加一条文献：查到的整份在这里，做的时候不再联网
    Add { add: Box<New> },
    /// 换这段对话的预设（2.0.0 第 15 期）：`from` 是原来这段对话换过的（空的 = 跟着默认预设）。
    /// 第 14 期卡上的 `project`、`slot` 不再认（读得进来，做的时候换的照旧是这段对话的）
    Preset {
        preset: String,
        from: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation: Option<String>,
    },
}

/// 做的时候要的（`ChatEnv` 给）
pub struct Doer<'a> {
    pub state: &'a AppState,
    pub conversation: Option<&'a str>,
    /// MCP 里调的：调用方的显示名（撤销提示里的「Claude · 改条目」）；对话里是 None
    pub caller: Option<&'a str>,
    /// 这一回点了停（一条条联网查的补全每条之前看它）
    pub cancel: &'a std::sync::atomic::AtomicBool,
    /// 对话那份联网工具（加文献收网址时取一次页，只取出现过的网址）；MCP 里是 None，现造一份
    pub web: Option<&'a (dyn Fn() -> &'a crate::web::Web + 'a)>,
}

fn change(n: usize, target: String, field: &str, before: Option<String>, after: Option<String>, op: &Op) -> ChangeItem {
    ChangeItem { id: (n + 1).to_string(), target, field: field.into(), before, after, op: serde_json::to_value(op).unwrap_or(Value::Null) }
}

fn plan_of(tool: &str, items: Vec<ChangeItem>, spend: Option<Spend>) -> Plan {
    let title = format!("{} · {} 项", perms::label(tool), items.len());
    Plan { tool: tool.into(), title, items, spend, ..Default::default() }
}

fn ops_of(items: &[ChangeItem]) -> Result<Vec<Op>, String> {
    items.iter().map(|i| serde_json::from_value(i.op.clone()).map_err(|_| "卡上的这一项读不出来了。".to_string())).collect()
}

/// 一项改动给模型看的「原来的、改成的」：名单太长的只列前几位和总数，再说改在第几位。卡上的 [`ChangeItem`] 照旧完整
pub(crate) fn told(i: &ChangeItem) -> (Option<String>, Option<String>) {
    let whole = || (i.before.clone(), i.after.clone());
    if !matches!(i.op["op"].as_str(), Some("creators" | "add")) { return whole(); }
    match serde_json::from_value(i.op.clone()) {
        Ok(Op::Creators { creators, previous, .. }) => {
            // 旧卡没存原来那组，只有写在卡上的一行字
            let Some(old) = previous else { return (i.before.as_deref().map(add::brief_line), add::brief(&creators)) };
            if !add::long(&old) && !add::long(&creators) { return whole(); }
            let after = add::brief(&creators).unwrap_or_else(|| "没有作者".into());
            (add::brief(&old), Some(format!("{after}（{}）", add::difference(&old, &creators))))
        }
        Ok(Op::Add { add }) => (i.before.clone(), Some(add.brief_head())),
        _ => whole(),
    }
}

fn ints(input: &Value, key: &str) -> Vec<i64> {
    let mut seen = BTreeSet::new();
    input[key].as_array().into_iter().flatten().filter_map(Value::as_i64).filter(|i| seen.insert(*i)).collect()
}

fn strs(input: &Value, key: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    input[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && seen.insert(s.clone())).collect()
}

fn text(input: &Value, key: &str) -> String {
    input[key].as_str().map(str::trim).unwrap_or("").to_string()
}

// ---------- 算计划 ----------

/// 算出要改的每一项，在回滚的事务里试一遍：试不过交回原因（什么都不改）。
/// 对话（经 `harness::perms`）和 MCP（`pith_tools`）都从这里算；旧名（3.4.0 以前的 `library_tag` 这些）也认
pub fn plan(d: &Doer, tool: &str, input: &Value) -> Result<Plan, String> {
    let tool = perms::canonical(tool);
    let p = match tool {
        t if crate::pith_tools::LIBRARY_WRITES.contains(&t) => library::plan(d, tool, input, false)?,
        "chat_preset" => preset::plan(d, input)?,
        _ => return Err(format!("{tool} 不是改库的工具。")),
    };
    Ok(p)
}

// ---------- 照计划做 ----------

/// 勾上的一项最后怎么样了
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Did,
    /// 卡出来以后又改过，没做
    Stale,
    /// 已经是要的样子，不用写
    Already,
}

/// 卡出来以后又改过的那一项（照卡上的「原来的」比现在的；条目进了回收站、集合删了、项目里的文件换了）：不做
fn stale(d: &Doer, c: &Connection, item: &ChangeItem, op: &Op) -> Result<bool, String> {
    let live = |id: i64| c.query_row("SELECT EXISTS(SELECT 1 FROM items WHERE id=?1 AND deleted_at IS NULL)", [id], |r| r.get::<_, bool>(0)).map_err(crate::common::err);
    let now = match op {
        Op::Field { item, .. } | Op::Creators { item, .. } if !live(*item)? => return Ok(true),
        Op::Merge { master, other } => return Ok(!live(*master)? || !live(*other)?),
        Op::TagAdd { item: id, .. } | Op::TagRemove { item: id, .. } | Op::CollAdd { item: id, .. } | Op::CollRemove { item: id, .. } | Op::Trash { item: id } => {
            let gone = !live(*id)?;
            let coll_gone = match op {
                Op::CollAdd { coll: Some(k), .. } | Op::CollRemove { coll: k, .. } => !coll_alive(c, *k)?,
                _ => false,
            };
            return Ok(gone || coll_gone);
        }
        Op::Field { item: id, field, .. } => field_value(c, *id, field)?,
        Op::Creators { item: id, previous, .. } => {
            let now = library::creators_now(c, *id)?;
            // 没存原来那组的旧卡：写成一行字的看不出分栏、角色变没变，当时就没有作者的才比得出
            return Ok(match previous {
                Some(old) => *old != now,
                None => item.before.is_some() || !now.is_empty(),
            });
        }
        Op::Preset { conversation, .. } => Some(preset_now(c, &preset_conv(d, conversation.as_deref())?)?.1),
        // 加文献的由 `add::recheck` 核，一次连结果一起拿
        Op::Add { .. } | Op::CollCreate { .. } => return Ok(false),
    };
    Ok(now.as_deref().map(str::trim) != item.before.as_deref().map(str::trim))
}

/// 照计划做：`checked` 空 = 全部。一次算撤销的一步。带了 rev 的有一项对不上就整批不做（[`Refused::Conflict`]）
pub(crate) fn apply(d: &Doer, plan: &Plan, checked: &[String]) -> Result<Applied, Refused> {
    let mut chosen: Vec<ChangeItem> = plan.items.iter().filter(|i| checked.is_empty() || checked.contains(&i.id)).cloned().collect();
    if chosen.is_empty() {
        return Err("一项都没勾。".to_string().into());
    }
    let mut notes = Vec::new();
    // 勾了放进新集合、没勾建那个集合：一起建（不然放不进去）
    let needs_new = ops_of(&chosen)?.iter().any(|o| matches!(o, Op::CollAdd { coll: None, .. }));
    let has_new = ops_of(&chosen)?.iter().any(|o| matches!(o, Op::CollCreate { .. }));
    if needs_new && !has_new
        && let Some(create) = plan.items.iter().find(|i| matches!(serde_json::from_value::<Op>(i.op.clone()), Ok(Op::CollCreate { .. })))
    {
        notes.push(format!("放进「{}」要先建这个集合，一起建了。", create.target));
        chosen.insert(0, create.clone());
    }
    let ops = ops_of(&chosen)?;
    let row_id = crate::common::new_uid()?;
    // 卡上存的旧名（3.4.0 以前出的卡）照新名做。卡出来以后又改过的那几项不做：
    // 核旧值、筛出仍有效的、写入在各领域的同一个写事务里，核完到写入之间别处插不进来
    let tool = perms::canonical(&plan.tool);
    let adding = tool == "pith_library_add";
    let mut results = Vec::new();
    let (fates, undo, said): (Vec<Fate>, Value, String) = match tool {
        t if crate::pith_tools::LIBRARY_WRITES.contains(&t) => {
            let (fates, undo, got) = library::apply(d, plan, &chosen, &ops)?;
            if adding {
                results = add::outcome(plan, got);
            }
            (fates, undo, String::new())
        }
        "chat_preset" => {
            let (kept, undo, said) = preset::apply(d, &chosen, &ops)?;
            (kept.into_iter().map(|k| if k { Fate::Did } else { Fate::Stale }).collect(), undo, said)
        }
        t => return Err(format!("{t} 不是改库的工具。").into()),
    };
    let listed = |fate: Fate| chosen.iter().zip(&fates).filter(|(_, f)| **f == fate).map(|(i, _)| format!("{}（{}）", i.target, i.field)).collect::<Vec<_>>();
    let (skipped, already) = (listed(Fate::Stale), listed(Fate::Already));
    let mut chosen: Vec<ChangeItem> = chosen.into_iter().zip(fates).filter(|(_, f)| *f == Fate::Did).map(|(i, _)| i).collect();
    if adding {
        for i in &mut chosen {
            if let Some(id) = results.iter().find(|l| i.op["add"]["n"] == l.n).and_then(|l| l.item) {
                i.target = format!("{}（条目 {id}）", i.target);
            }
        }
        notes.extend(results.iter().filter(|l| l.status == add::ADDED && !l.warnings.is_empty()).map(|l| format!("{}：{}", l.input, l.warnings.join("；"))));
        notes.extend(Some(add::left_text(&results)).filter(|t| !t.is_empty()).map(|t| format!("没加的：\n{t}")));
    } else if chosen.is_empty() && !skipped.is_empty() {
        return Err(format!("卡上的这几项在卡出来以后又改过，都没做：{}。要改先重新看一遍现在的样子。", skipped.join("、")).into());
    } else {
        if !skipped.is_empty() {
            notes.push(format!("这几项在卡出来以后又改过，没做：{}。", skipped.join("、")));
        }
        if !already.is_empty() {
            notes.push(format!("这几项已经是要的样子，没再写：{}。", already.join("、")));
        }
        notes.extend(plan.rest.iter().filter_map(Value::as_str).map(str::to_string));
    }
    let undoable = !undo.is_null();
    let summary = perms::summary(tool, chosen.len());
    let row = Row { id: row_id, tool: tool.to_string(), summary, undone: false, undoable, lab: None, undo };
    let details: Vec<String> = chosen.iter().map(|i| {
        let ch = match told(i) {
            (Some(b), Some(a)) => format!("{b} → {a}"),
            (None, Some(a)) => format!("+ {a}"),
            (Some(b), None) => format!("- {b}"),
            (None, None) => String::new(),
        };
        format!("{}：{} {ch}", i.target, i.field)
    }).collect();
    let did = if adding { format!("加了 {} 条", chosen.len()) } else { format!("做了 {} 项", chosen.len()) };
    let mut lines = vec![format!("{}：{did}。", perms::label(tool))];
    lines.extend(details.iter().take(20).map(|line| format!("- {line}")));
    if chosen.len() > 20 {
        lines.push(format!("……另 {} 项", chosen.len() - 20));
    }
    lines.extend(notes);
    if !said.is_empty() {
        lines.push(said);
    }
    let artifacts = if undoable && crate::pith_tools::LIBRARY_WRITES.contains(&tool) { details } else { Vec::new() };
    Ok(Applied { row, said: lines.join("\n"), artifacts, items: chosen, results })
}

/// 先拿写锁的事务：核旧值到写入之间，别的连接（本机 MCP 的独立进程）提交不进来。
/// 已在事务里的照旧嵌一层（`Tx`）
fn write_tx<T>(c: &Connection, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
    if !c.is_autocommit() {
        let tx = crate::common::Tx::begin(c)?;
        let out = f(&tx)?;
        tx.commit()?;
        return Ok(out);
    }
    c.execute_batch("BEGIN IMMEDIATE").map_err(crate::common::err)?;
    match f(c) {
        Ok(out) => match c.execute_batch("COMMIT") {
            Ok(()) => Ok(out),
            Err(e) => {
                let _ = c.execute_batch("ROLLBACK");
                Err(crate::common::err(e))
            }
        },
        Err(e) => {
            let _ = c.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

// ---------- 撤销回答里的那一行 ----------

/// 撤销一行（`chat_change_undo`）：冲突（之后别处又改过）整步不做，交回一句短错
pub fn undo(state: &AppState, undo: &Value) -> Result<(), String> {
    match undo["kind"].as_str() {
        Some("library") => library::undo(state, undo),
        Some("chat") => preset::undo(state, undo),
        Some("studio") => crate::notes::log_undo(&state.paths.root, &state.studio(), undo["entry"].as_str().ok_or("找不到撤销记录。")?).map(|_| ()),
        _ => Err("这一步不能撤销。".into()),
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;

    /// 核旧值到写入之间别的连接（本机 MCP 的独立进程）提交不进来：写事务一开头就拿写锁
    #[test]
    fn the_write_lock_is_held_from_the_check_on() {
        let dir = std::env::temp_dir().join(format!("pith-changes-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        let a = Connection::open(&path).unwrap();
        a.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('A');").unwrap();
        let b = Connection::open(&path).unwrap();
        b.busy_timeout(std::time::Duration::from_millis(50)).unwrap();
        let got = super::write_tx(&a, |c| {
            // 只读了旧值，还没写：另一条连接已经写不进来
            let v: String = c.query_row("SELECT v FROM t", [], |r| r.get(0)).map_err(crate::common::err)?;
            assert!(b.execute("UPDATE t SET v = 'C'", []).is_err(), "别的连接插进来了");
            c.execute("UPDATE t SET v = 'B'", []).map_err(crate::common::err)?;
            Ok(v)
        });
        assert_eq!(got.as_deref(), Ok("A"));
        assert_eq!(b.query_row("SELECT v FROM t", [], |r| r.get::<_, String>(0)).unwrap(), "B");
        // 出错整步回滚
        assert!(super::write_tx(&a, |c| {
            c.execute("UPDATE t SET v = 'D'", []).map_err(crate::common::err)?;
            Err::<(), _>("不做".into())
        }).is_err());
        assert_eq!(b.query_row("SELECT v FROM t", [], |r| r.get::<_, String>(0)).unwrap(), "B");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancelled_tag_never_writes() {
        let dir = crate::db::tests::temp_dir("cancel-tag");
        let state = AppState::init(crate::paths::DataPaths::new(dir.join("data")));
        let id = state.with_db(|c| crate::edit::item_create(c, "book", None)).unwrap();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let d = Doer { state: &state, conversation: None, caller: Some("Claude"), cancel: &stop, web: None };
        let p = plan(&d, "pith_library_tag", &serde_json::json!({"items":[id],"add":["读"]})).unwrap();
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(apply(&d, &p, &[]).is_err());
    }
}
