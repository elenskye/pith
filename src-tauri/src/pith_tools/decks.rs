use serde_json::{Value, json};
use super::{Ctx, Failure, Out};
use crate::decks::{self, Who, Rejected, readback::ReadbackArgs};

fn rejected(e: Rejected) -> Failure { Failure::Rejected(e.to_string()) }

pub(super) fn list(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let data = crate::net::linked(ctx.cancel(), |cancel| match args["deck"].as_str() {
        Some(deck) => decks::status(&studio, deck, cancel),
        None => decks::list(&studio, cancel).map(|decks| json!({"decks": decks})),
    }).map_err(rejected)?;
    Ok(Out { text: serde_json::to_string_pretty(&data).unwrap(), data })
}

pub(super) fn write(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    if !ctx.host.is_some_and(|h| h.project_decks()) {
        return Err(Failure::Rejected("这一期只在项目对话里写演示稿。".into()));
    }
    let model = ctx.model(args);
    let who = Who { client: &ctx.client.name, model: &model, merge: None };
    let (path, log) = crate::net::linked(ctx.cancel(), |cancel| decks::text::write(
        &ctx.state.paths.root, &ctx.state.studio(), who, args["deck"].as_str().unwrap(),
        args["file"].as_str().unwrap(), args["markdown"].as_str().unwrap(), cancel,
    )).map_err(rejected)?;
    Ok(Out { text: format!("已存 `{path}`。"), data: json!({"path":path}) }.with_log(ctx, log))
}

pub(super) fn readback(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let enabled = ctx.state.with_db(|c| super::access::enabled_tools(c, ctx.client.family))
        .map_err(Failure::Rejected)?.iter().any(|s| s.name == "pith_deck_readback");
    if !enabled { return Err(Failure::Rejected("pith_deck_readback 已关闭。".into())); }
    let catalogs = super::engine::Catalogs::new(ctx.state);
    if !catalogs.get(ctx.client.family).is_some_and(|c| c.tools.iter().any(|s| s.name == "ppt_readback")) {
        return Err(Failure::Rejected("ppt_readback 已关闭或不可用。".into()));
    }
    let req = ReadbackArgs { version: args["version"].as_u64(), limit: args["limit"].as_u64().map(|n| n as usize),
        after: args["after"].as_str().map(str::to_string) };
    let out = crate::net::linked(ctx.cancel(), |cancel| decks::readback::run(
        &ctx.state.studio(), args["deck"].as_str().unwrap(), &req, cancel,
    )).map_err(rejected)?;
    Ok(Out { text: out.text, data: out.data })
}

pub(super) fn publish(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    if !ctx.host.is_some_and(|h| h.project_decks()) {
        return Err(Failure::Rejected("这一期只在项目对话里交稿。".into()));
    }
    let model = ctx.model(args);
    let who = Who { client: &ctx.client.name, model: &model, merge: None };
    let reference = args["draft"].as_str().unwrap();
    let studio = ctx.state.studio();
    if args["action"] == "discard" {
        let log = crate::net::linked(ctx.cancel(), |cancel| decks::draft::discard(&studio, who, reference, cancel)).map_err(rejected)?;
        return Ok(Out { text: format!("已丢掉草稿 `{reference}`。"), data: json!({"draft":reference}) }.with_log(ctx, Some(log)));
    }
    let result = crate::net::linked(ctx.cancel(), |cancel| decks::publish::run(&ctx.state.paths.root, &studio, who, reference, cancel)).map_err(rejected)?;
    Ok(Out { text: format!("已交稿，存为 `{}`。", result.reference),
        data: json!({"path":result.reference,"version":result.version}) }.with_log(ctx, Some(result.entry)))
}
