//! 改文献库：`pith_library_update`、`tag`、`collect`、`merge`、`trash`、`complete`。算计划、照做都是 `chat::changes` 那一套
//! （在回滚的事务里先试一遍，撤销照对话那套记）。MCP 里直接做；对话里不走这里，由 `harness::perms` 管
//! （Ask 出改库卡、Auto 直接做，都经 `Env::change_plan`、`Env::change_apply` 回到同一套）。
//! 云端 MCP 共用 App 的撤销历史。本机 pith-mcp 的历史在独立进程里。

use serde_json::{Value, json};

use super::{Ctx, Failure, Origin, Out};
use crate::chat::changes::{self, Doer};

fn write(tool: &str, args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let doer = Doer { state: ctx.state, conversation: ctx.conversation, cancel: ctx.cancel() };
    let plan = changes::plan(&doer, tool, args).map_err(Failure::Rejected)?;
    if plan.items.is_empty() {
        return Ok(Out { text: "不用改：要的样子已经是这样了。".into(), data: json!({ "changed": 0, "items": [], "undo": "无改动" }) });
    }
    let applied = changes::apply(&doer, &plan, &[]).map_err(Failure::Rejected)?;
    let items: Vec<Value> = plan
        .items
        .iter()
        .map(|i| json!({ "target": i.target, "field": i.field, "before": i.before, "after": i.after }))
        .collect();
    let undo = match ctx.origin {
        Origin::Cloud => "能在 Pith 里 ⌘Z 撤销",
        Origin::Local => "不进 Pith 的撤销",
    };
    Ok(Out {
        text: format!("{}\n（{undo}。）", applied.said),
        data: json!({ "changed": items.len(), "items": items, "undo": undo }),
    })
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
