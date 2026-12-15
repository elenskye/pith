//! 改文献库：`pith_library_update`、`tag`、`collect`、`merge`、`trash`、`complete`。算计划、照做都是 `chat::changes` 那一套
//! （在回滚的事务里先试一遍，撤销照对话那套记）。MCP 里直接做；对话里不走这里，由 `harness::perms` 管
//! （Ask 出改库卡、Auto 直接做，都经 `Env::change_plan`、`Env::change_apply` 回到同一套）。
//! MCP 是另一个进程：撤销那一摞在它自己的内存里，Pith 窗口的 ⌘Z 够不着，所以不对外说能撤。

use serde_json::{Value, json};

use super::{Ctx, Failure, Out};
use crate::chat::changes::{self, Doer};

fn write(tool: &str, args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let doer = Doer { state: ctx.state, conversation: ctx.conversation, cancel: ctx.cancel() };
    let plan = changes::plan(&doer, tool, args).map_err(Failure::Rejected)?;
    if plan.items.is_empty() {
        return Ok(Out { text: "不用改：要的样子已经是这样了。".into(), data: json!({ "changed": 0, "items": [] }) });
    }
    let applied = changes::apply(&doer, &plan, &[]).map_err(Failure::Rejected)?;
    let items: Vec<Value> = plan
        .items
        .iter()
        .map(|i| json!({ "target": i.target, "field": i.field, "before": i.before, "after": i.after }))
        .collect();
    Ok(Out {
        text: format!("{}\n（从这里改的不进 Pith 的撤销；改错了照原样再改回来。）", applied.said),
        data: json!({ "changed": items.len(), "items": items }),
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
