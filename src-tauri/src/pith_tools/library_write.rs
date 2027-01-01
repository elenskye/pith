//! 改文献库：`pith_library_update`、`tag`、`collect`、`merge`、`trash`、`complete`、`add`。算计划、照做都是 `chat::changes` 那一套
//! （在回滚的事务里先试一遍，撤销照对话那套记）。MCP 里直接做；对话里不走这里，由 `harness::perms` 管
//! （Ask 出改库卡、Auto 直接做，都经 `Env::change_plan`、`Env::change_apply` 回到同一套）。
//! 都能在 Pith 里 ⌘Z 撤：云端 MCP 跑在 App 里，压进 App 的那一摞；本机 pith-mcp 是另一个进程，记进 `library_steps`，
//! App 下次撤销、改库前收进来（`edit::undo`）。提示里带调用方（「撤销 · Claude · 改条目」）。

use serde_json::{Value, json};

use super::{Ctx, Failure, Family, Out};
use crate::chat::changes::{self, Doer, library::Refused};
use crate::import::intake::add::{self, Line};

/// 交回的话：站主在 Pith 里 ⌘Z 能撤（云端、本机 MCP 都是）
const UNDO: &str = "能在 Pith 里 ⌘Z 撤销";

fn refused(why: Refused) -> Failure {
    match why {
        Refused::Why(why) => Failure::Rejected(why),
        Refused::Conflict(conflict) => Failure::Conflict(conflict),
    }
}

fn write(tool: &str, args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let caller = match ctx.client.family {
        Family::Other => "MCP",
        f => f.label(),
    };
    let doer = Doer { state: ctx.state, conversation: ctx.conversation, caller: Some(caller), cancel: ctx.cancel(), web: None };
    let plan = changes::library::plan(&doer, tool, args, ctx.origin == super::Origin::Cloud).map_err(refused)?;
    let adding = tool == "pith_library_add";
    if adding && args["dry_run"] == true {
        let (text, lines) = add::preview(&plan);
        return Ok(Out { text, data: json!({ "changed": 0, "items": [], "undo": "无改动", "results": results(&lines) }) });
    }
    if plan.items.is_empty() && adding {
        let lines = add::outcome(&plan, Vec::new());
        return Ok(Out { text: format!("一条都没加：\n{}", add::left_text(&lines)), data: json!({ "changed": 0, "items": [], "undo": "无改动", "results": results(&lines) }) });
    }
    if plan.items.is_empty() {
        return Ok(Out { text: "不用改：要的样子已经是这样了。".into(), data: json!({ "changed": 0, "items": [], "undo": "无改动" }) });
    }
    ctx.go_on()?;
    let applied = changes::apply(&doer, &plan, &[]).map_err(refused)?;
    // 真做了的那几项：卡出来以后又改过、跳过的不报
    let items: Vec<Value> = applied
        .items
        .iter()
        .map(|i| {
            let (before, after) = changes::told(i);
            json!({ "target": i.target, "field": i.field, "before": before, "after": after })
        })
        .collect();
    let undo = if items.is_empty() { "无改动" } else { UNDO };
    let mut data = json!({ "changed": items.len(), "items": items, "undo": undo });
    if adding {
        data["results"] = results(&applied.results);
    }
    Ok(Out { text: format!("{}\n（{undo}。）", applied.said), data })
}

/// 加文献：给的每一项一条
fn results(lines: &[Line]) -> Value {
    let one = |l: &Line| {
        let mut v = json!({ "input": l.input, "status": l.status, "note": l.note });
        for (k, x) in [("item", json!(l.item)), ("title", json!(l.title)), ("authors", json!(l.authors)), ("year", json!(l.year))] {
            if !x.is_null() {
                v[k] = x;
            }
        }
        if let Some(p) = &l.preview { v["preview"] = p.clone(); }
        if !l.candidates.is_empty() {
            v["candidates"] = json!(l.candidates);
        }
        v
    };
    lines.iter().map(one).collect()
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
