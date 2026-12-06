//! 写的工具在 App 里怎么做（2.0.0 第 14 期，`decisions/0061`「三」）：算计划（每一项改的是谁、改哪、原来的、改成的，
//! 在回滚的事务里试一遍）、照计划做（只做勾了的，一次算撤销的一步）、撤销回答里的那一行。
//! 这里是三个分派和共用的；每个领域自带算计划、照做、撤销：`library`、`kb`、`preset`、`report`、`concept`。
//!
//! 权限、花钱的门槛不在这里：`harness::perms` 只那一处查，这里的 [`apply`] 只由它（经 `Env::change_apply`）调。

mod concept;
mod kb;
mod library;
mod preset;
mod report;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use rusqlite::Connection;

use crate::AppState;
use crate::edit;
use crate::harness::perms::{self, Applied, ChangeItem, Plan, Row, Spend};

pub use concept::start_in_app;
use library::{coll_alive, field_value, item_head};
use preset::{preset_conv, preset_now};

/// 一项改动怎么做（存在卡上的每一项里：卡上显示的和真做的是同一份）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    /// `by`：补全（`library_complete`）的来源标签（`lookup:<哪家>` / `pdf` / `rule`）；空的是 Agent 自己改的（记 `model`）
    Field {
        item: i64,
        field: String,
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
    },
    /// 作者整组换掉（补全，2.0.0 第 17 期）
    Creators { item: i64, creators: Vec<edit::CreatorInput>, by: String },
    TagAdd { item: i64, tag: String },
    TagRemove { item: i64, tag: String },
    /// 新建集合（同一张卡上放进它的几项认它）
    CollCreate { name: String, parent: Option<i64> },
    /// 放进集合：`coll` 空着是这张卡上新建的那一个
    CollAdd { coll: Option<i64>, name: String, item: i64 },
    CollRemove { coll: i64, item: i64 },
    Merge { master: i64, other: i64 },
    Trash { item: i64 },
    /// 种网址：`kb` 空着是暂存箱（真做时才建）
    KbUrl { kb: String, url: String },
    KbFile { kb: String, path: String },
    KbPlace { material: String, kb: String },
    KbStage { material: String, from: i64, to: i64 },
    Concept { text: String, skill: String, chapter: String },
    /// 报告种进知识库（第一次）或换成最新一版的正文（`report::plant`）
    Report { report: String },
    /// 换这段对话的预设（2.0.0 第 15 期）：`from` 是原来这段对话换过的（空的 = 跟着角色）。
    /// 第 14 期卡上的 `project`、`slot` 不再认（读得进来，做的时候换的照旧是这段对话的）
    Preset {
        preset: String,
        from: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation: Option<String>,
    },
}

/// 开概念研究（App 里才有：要 `AppHandle`，`run.rs` 造）
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub text: String,
    pub skill: String,
    pub chapter: String,
}

/// 报价或开了以后
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Started {
    /// 最多花多少；算不出是 None
    pub usd: Option<f64>,
    pub over_budget: bool,
    /// 开了以后交回模型的一句
    pub said: String,
}

/// `go = false` 只报价（顺带查缺不缺密钥、书和技能在不在）；`true` 真开
pub type Starter<'a> = dyn Fn(&Start, bool) -> Result<Started, String> + Send + Sync + 'a;

/// 做的时候要的（`ChatEnv` 给）
pub struct Doer<'a> {
    pub state: &'a AppState,
    pub conversation: Option<&'a str>,
    pub files: Option<&'a crate::project::read::Files>,
    /// 取回一页（交回页号）
    pub fetch: &'a dyn Fn(&str) -> Result<i64, String>,
    pub starter: Option<&'a Starter<'a>>,
    /// 种进知识库以后在后台补向量
    pub planted: &'a dyn Fn(),
    /// 这一回点了停（一条条联网查的补全每条之前看它）
    pub cancel: &'a std::sync::atomic::AtomicBool,
}

const STAGES: [&str; 3] = ["发芽", "生长", "常青"];

fn stage_name(s: i64) -> String {
    STAGES.get(s as usize).map(|s| s.to_string()).unwrap_or_else(|| s.to_string())
}

fn change(n: usize, target: String, field: &str, before: Option<String>, after: Option<String>, op: &Op) -> ChangeItem {
    ChangeItem { id: (n + 1).to_string(), target, field: field.into(), before, after, op: serde_json::to_value(op).unwrap_or(Value::Null) }
}

fn plan_of(tool: &str, items: Vec<ChangeItem>, spend: Option<Spend>) -> Plan {
    let title = format!("{} · {} 项", perms::label(tool), items.len());
    Plan { tool: tool.into(), title, items, spend }
}

fn ops_of(items: &[ChangeItem]) -> Result<Vec<Op>, String> {
    items.iter().map(|i| serde_json::from_value(i.op.clone()).map_err(|_| "卡上的这一项读不出来了。".to_string())).collect()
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

/// 算出要改的每一项，在回滚的事务里试一遍：试不过交回原因（什么都不改）
pub fn plan(d: &Doer, tool: &str, input: &Value) -> Result<Plan, String> {
    let p = match tool {
        "library_update" | "library_tag" | "library_collect" | "library_merge" | "library_trash" | "library_complete" => library::plan(d, tool, input)?,
        "kb_add" | "kb_place" | "kb_stage" => kb::plan(d, tool, input)?,
        "concept_start" => concept::start_plan(d, tool, input)?,
        "report_write" => report::plan(d, input)?,
        "chat_preset" => preset::plan(d, input)?,
        _ => return Err(format!("{tool} 不是改库的工具。")),
    };
    Ok(p)
}

// ---------- 照计划做 ----------

/// 卡出来以后又改过的那一项（照卡上的「原来的」比现在的；条目进了回收站、集合删了、项目里的文件换了）：不做
fn stale(d: &Doer, c: &Connection, item: &ChangeItem, op: &Op) -> Result<bool, String> {
    let now = match op {
        Op::TagAdd { item: id, .. } | Op::TagRemove { item: id, .. } | Op::CollAdd { item: id, .. } | Op::CollRemove { item: id, .. } | Op::Trash { item: id } => {
            let gone = item_head(c, *id).map_or(true, |(_, deleted)| deleted);
            let coll_gone = match op {
                Op::CollAdd { coll: Some(k), .. } | Op::CollRemove { coll: k, .. } => !coll_alive(c, *k)?,
                _ => false,
            };
            return Ok(gone || coll_gone);
        }
        // 文件确认时再认一遍：还在项目里、还是卡出来时的那个真身（中间换成指向别处的软链接的不认）
        Op::KbFile { path, .. } => {
            let same = d.files.and_then(|f| f.resolve(path).ok()).is_some_and(|real| real.is_file() && real == std::path::Path::new(path));
            return Ok(!same);
        }
        Op::Field { item: id, field, .. } => field_value(c, *id, field)?,
        Op::Creators { item: id, .. } => {
            let now: Vec<edit::CreatorInput> = crate::library::item_get(c, *id)?.creators.into_iter().map(|x| edit::CreatorInput { role: x.role, family: x.family, given: x.given, literal: x.literal }).collect();
            crate::import::complete::names(&now)
        }
        Op::KbStage { material, .. } => Some(stage_name(crate::kb::store::material_get(c, material)?.stage)),
        Op::Preset { conversation, .. } => Some(preset_now(c, &preset_conv(d, conversation.as_deref())?)?.1),
        _ => return Ok(false),
    };
    Ok(now.as_deref().map(str::trim) != item.before.as_deref().map(str::trim))
}

/// 照计划做：`checked` 空 = 全部。一次算撤销的一步
pub fn apply(d: &Doer, plan: &Plan, checked: &[String]) -> Result<Applied, String> {
    let mut chosen: Vec<ChangeItem> = plan.items.iter().filter(|i| checked.is_empty() || checked.contains(&i.id)).cloned().collect();
    if chosen.is_empty() {
        return Err("一项都没勾。".into());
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
    // 卡出来以后又改过的那几项不做
    let ops = ops_of(&chosen)?;
    let gone: Vec<bool> = d.state.with_db(|c| chosen.iter().zip(&ops).map(|(i, o)| stale(d, c, i, o)).collect())?;
    let skipped: Vec<String> = chosen.iter().zip(&gone).filter(|(_, g)| **g).map(|(i, _)| format!("{}（{}）", i.target, i.field)).collect();
    let (chosen, ops): (Vec<ChangeItem>, Vec<Op>) = chosen.into_iter().zip(ops).zip(gone).filter(|(_, g)| !g).map(|(p, _)| p).unzip();
    if chosen.is_empty() {
        return Err(format!("卡上的这几项在卡出来以后又改过，都没做：{}。要改先重新看一遍现在的样子。", skipped.join("、")));
    }
    if !skipped.is_empty() {
        notes.push(format!("这几项在卡出来以后又改过，没做：{}。", skipped.join("、")));
    }
    let row_id = crate::common::new_uid()?;
    let (undo, said): (Value, String) = match plan.tool.as_str() {
        "library_update" | "library_tag" | "library_collect" | "library_merge" | "library_trash" | "library_complete" => library::apply(d, plan, &ops)?,
        "kb_add" | "kb_place" | "kb_stage" => kb::apply(d, &ops)?,
        "concept_start" => concept::apply(d, plan, &ops)?,
        "report_write" => report::apply(d, &ops)?,
        "chat_preset" => preset::apply(d, &ops)?,
        t => return Err(format!("{t} 不是改库的工具。")),
    };
    let undoable = !undo.is_null();
    let summary = match plan.tool.as_str() {
        "concept_start" => format!("{} · 开始了", perms::label(&plan.tool)),
        t if !undoable && t.starts_with("kb_") => format!("{} · 已经在了", perms::label(t)),
        "report_write" if !undoable => format!("{} · 没换", perms::label(&plan.tool)),
        t => perms::summary(t, chosen.len()),
    };
    let row = Row { id: row_id, tool: plan.tool.clone(), summary, undone: false, undoable, undo };
    let mut lines = vec![format!("{}：做了 {} 项。", perms::label(&plan.tool), chosen.len())];
    for i in chosen.iter().take(20) {
        let ch = match (&i.before, &i.after) {
            (Some(b), Some(a)) => format!("{b} → {a}"),
            (None, Some(a)) => format!("+ {a}"),
            (Some(b), None) => format!("- {b}"),
            (None, None) => String::new(),
        };
        lines.push(format!("- {}：{} {ch}", i.target, i.field));
    }
    if chosen.len() > 20 {
        lines.push(format!("……另 {} 项", chosen.len() - 20));
    }
    lines.extend(notes);
    if !said.is_empty() {
        lines.push(said);
    }
    Ok(Applied { row, said: lines.join("\n") })
}

// ---------- 撤销回答里的那一行 ----------

/// 撤销一行（`chat_change_undo`）：冲突（之后别处又改过）整步不做，交回一句短错
pub fn undo(state: &AppState, undo: &Value) -> Result<(), String> {
    match undo["kind"].as_str() {
        Some("library") => library::undo(state, undo),
        Some("kb") => kb::undo(state, undo),
        Some("chat") => preset::undo(state, undo),
        _ => Err("这一步不能撤销。".into()),
    }
}
