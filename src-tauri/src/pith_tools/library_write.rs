//! 改文献库：`pith_library_update`、`tag`、`collect`、`merge`、`trash`、`complete`、`add`。算计划、照做都是 `chat::changes` 那一套
//! （在回滚的事务里先试一遍，撤销照对话那套记）。MCP 里直接做；对话里不走这里，由 `harness::perms` 管
//! （Ask 出改库卡、Auto 直接做，都经 `Env::change_plan`、`Env::change_apply` 回到同一套）。
//! 都能在 Pith 里 ⌘Z 撤：云端 MCP 跑在 App 里，压进 App 的那一摞；本机 pith-mcp 是另一个进程，记进 `library_steps`，
//! App 下次撤销、改库前收进来（`edit::undo`）。提示里带调用方（「撤销 · Claude · 改条目」）。

use serde_json::{Value, json};

use super::{Ctx, Failure, Family, Out};
use crate::chat::changes::{self, Doer};
use crate::harness::perms::{ChangeItem, Plan};
use crate::import::intake::add::{self, Line, New};

/// 交回的话：站主在 Pith 里 ⌘Z 能撤（云端、本机 MCP 都是）
const UNDO: &str = "能在 Pith 里 ⌘Z 撤销";

fn write(tool: &str, args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let caller = match ctx.client.family {
        Family::Other => "MCP",
        f => f.label(),
    };
    let doer = Doer { state: ctx.state, conversation: ctx.conversation, caller: Some(caller), cancel: ctx.cancel(), web: None };
    let plan = changes::plan(&doer, tool, args).map_err(Failure::Rejected)?;
    let adding = tool == "pith_library_add";
    if plan.items.is_empty() && adding {
        let text = format!("一条都没加：\n{}", add::left_text(&plan.rest));
        return Ok(Out { text, data: json!({ "changed": 0, "items": [], "undo": "无改动", "results": results(&plan, &[], &[]) }) });
    }
    if plan.items.is_empty() {
        return Ok(Out { text: "不用改：要的样子已经是这样了。".into(), data: json!({ "changed": 0, "items": [], "undo": "无改动" }) });
    }
    let applied = changes::apply(&doer, &plan, &[]).map_err(Failure::Rejected)?;
    // 真做了的那几项：卡出来以后又改过、跳过的不报
    let items: Vec<Value> = applied
        .items
        .iter()
        .map(|i| json!({ "target": i.target, "field": i.field, "before": i.before, "after": i.after }))
        .collect();
    let mut data = json!({ "changed": items.len(), "items": items, "undo": UNDO });
    if adding {
        data["results"] = results(&plan, &applied.items, &applied.added);
    }
    Ok(Out { text: format!("{}\n（{UNDO}。）", applied.said), data })
}

/// 加文献：给的每一项一条，照给的先后。`done`、`added`：真建了的那几项和它们的条目号
fn results(plan: &Plan, done: &[ChangeItem], added: &[i64]) -> Value {
    let mut lines: Vec<Line> = plan.rest.iter().filter_map(|l| serde_json::from_value(l.clone()).ok()).collect();
    for i in &plan.items {
        if let Ok(new) = serde_json::from_value::<New>(i.op["add"].clone()) {
            lines.push(new.line(done.iter().position(|d| d.id == i.id).and_then(|k| added.get(k).copied())));
        }
    }
    lines.sort_by_key(|l| l.n);
    let ids: Vec<Option<i64>> = lines.iter().map(|l| l.item).collect();
    json!(lines
        .iter()
        .map(|l| {
            // 同一批里重复的指到新建的那条
            let item = l.item.or_else(|| l.same_as.and_then(|n| ids.get(n).copied().flatten()).filter(|_| l.status != "duplicate"));
            let mut v = json!({ "input": l.input, "status": l.status, "note": l.note });
            for (k, x) in [("item", json!(item)), ("title", json!(l.title)), ("authors", json!(l.authors)), ("year", json!(l.year))] {
                if !x.is_null() {
                    v[k] = x;
                }
            }
            if !l.candidates.is_empty() {
                v["candidates"] = json!(l.candidates);
            }
            v
        })
        .collect::<Vec<_>>())
}

pub(super) fn update(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    write("pith_library_update", args, ctx)
}

pub(super) fn tag(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    write("pith_library_tag", args, ctx)
}

pub(super) fn collect(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    write("pith_library_collect", args, ctx)
}

pub(super) fn merge(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    write("pith_library_merge", args, ctx)
}

pub(super) fn trash(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    write("pith_library_trash", args, ctx)
}

pub(super) fn complete(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    write("pith_library_complete", args, ctx)
}

pub(super) fn add(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    write("pith_library_add", args, ctx)
}
