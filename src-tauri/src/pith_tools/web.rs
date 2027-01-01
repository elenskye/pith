//! 联网：搜索、取页、找字、论文信息、引用关系、论文 PDF、爬站、列网址，核心在 `crate::web`。
//! 对话里用对话那份（只取这段对话出现过的网址、花钱弹卡，`Host::web`）；MCP 里每次造一份不限网址的，
//! 取页只在本机取，花钱照 Pith 的门槛和月上限、记在 Pith 名下，要站主确认的不调、退回一句请站主在 Pith 里做。

use serde_json::{Value, json};

use super::{Ctx, Failure, Out};
use crate::kb::cite::Handle;
use crate::web::search::{Kind, SearchArgs};
use crate::web::{self as core, FetchArgs, Web};

/// 用这一次的联网工具：对话里是对话那份，MCP 里现造一份
fn with_web<R>(ctx: &Ctx<'_>, f: impl FnOnce(&Web) -> R) -> R {
    if let Some(host) = ctx.host {
        return f(host.web());
    }
    f(&core::outside(ctx.state))
}

/// 清单里的下一步写着「这段对话里出现过的」网址，只对 Pith 自己的对话成立；MCP 里不限网址，换成这一句
pub(super) fn outside_hint(tool: &str, outside: bool) -> Option<&'static str> {
    match tool {
        "pith_web_fetch" if outside => Some("照上面写的原因和下一步处理；网址要是完整的 http(s)。"),
        "pith_web_find" if outside => Some("照上面写的原因和下一步处理；网址要是完整的 http(s)。"),
        _ => None,
    }
}

fn backfill(ctx: &Ctx<'_>) {
    if let Some(host) = ctx.host {
        host.backfill();
    }
}

pub(super) fn search(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let query = args["query"].as_str().unwrap_or_default().trim().to_string();
    if query.is_empty() {
        return Err(Failure::Invalid("query 不能是空的".into()));
    }
    let kind = Kind::parse(args["kind"].as_str()).map_err(Failure::Invalid)?;
    let ask = SearchArgs {
        query,
        kind,
        recency: args["recency"].as_str().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string),
        domains: args["domains"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .collect(),
        max_results: args["max_results"].as_u64().unwrap_or(0) as usize,
    };
    let out = with_web(ctx, |web| core::search::search(web, ctx.state, &ask, ctx.conversation, ctx.cancel())).map_err(Failure::Rejected)?;
    if out.page.is_some() {
        backfill(ctx);
    }
    let blocks: Vec<String> = out.blocks.iter().map(|id| format!("W{id}")).collect();
    Ok(Out {
        data: json!({
            "kind": kind.key(),
            "source": out.source,
            "provider": core::provider_label(&out.source),
            "count": out.count,
            "blocks": blocks,
            "urls": out.urls,
        }),
        text: out.text,
    })
}

pub(super) fn fetch(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let url = args["url"].as_str().unwrap_or_default().trim().to_string();
    let from = match args["from"].as_str().map(|h| Handle::given(h, Handle::W)) {
        None => None,
        Some(Some(Handle::W(n))) => Some(n),
        Some(_) => return Err(Failure::Invalid("from 写上次给的 W 编号，如 W123".into())),
    };
    let fresh = args["fresh"].as_bool().unwrap_or(false);
    let render = args["render"].as_bool().unwrap_or(false);
    if url.is_empty() && from.is_none() {
        return Err(Failure::Invalid("要给 url；接着读存过的网页只给 from，如 W123".into()));
    }
    if url.is_empty() && fresh {
        return Err(Failure::Invalid("fresh 是重抓，要同时给 url；接着读存着的那一份就去掉 fresh".into()));
    }
    let state = ctx.state;
    // 小窗里新发现的网址也能直接读，但不生成快照或续读编号。
    if let Some(web) = ctx.host.map(|host| host.web()).filter(|web| web.in_memory()) {
        if from.is_some() {
            return Err(Failure::Rejected("小窗的网页没有续读编号；请给网址。".into()));
        }
        let out = core::fetch_output(web, state, &url, ctx.conversation, FetchArgs { fresh, render }, ctx.cancel()).map_err(Failure::Rejected)?;
        if out.data["not_web"].is_string() {
            return Err(Failure::Rejected("取回的是文件，要读全文请到首页对话里做。".into()));
        }
        return Ok(Out {
            data: json!({"site": core::store::site(&url), "blocks": [], "images": []}),
            text: crate::kb::cite::defang(&out.text),
        });
    }
    let (shown, site, page) = with_web(ctx, |web| -> Result<_, String> {
        // 接着读：就是那一页（搜索快照不能接着读）；要重抓就重抓，再在新的一版里找同一段
        let (page, from) = match from {
            Some(b) if !fresh => (state.with_db(|c| core::block_page_for_fetch(c, b))?, Some(b)),
            _ => {
                let id = core::fetch(web, state, &url, ctx.conversation, FetchArgs { fresh, render }, ctx.cancel())?;
                (id, state.with_db(|c| core::resume(c, id, from))?)
            }
        };
        let (shown, site) = state.with_db(|c| Ok((core::shown(c, page, from)?, core::store::page(c, page)?.map(|p| p.site).unwrap_or_default())))?;
        // 读到的那几段旁边的图：下载下来（页边注、能看图的模型用）
        let images = core::fetch_images(web, state, &shown.blocks, ctx.cancel())?;
        let images: Vec<Value> = images.iter().map(|im| json!({ "id": im.id, "words": im.words(), "url": im.url, "path": im.path })).collect();
        Ok((shown, site, json!({ "id": page, "images": images })))
    })
    .map_err(Failure::Rejected)?;
    backfill(ctx);
    let blocks: Vec<String> = shown.blocks.iter().map(|id| format!("W{id}")).collect();
    Ok(Out {
        data: json!({ "site": site, "page": page["id"], "blocks": blocks, "images": page["images"] }),
        text: shown.text,
    })
}

pub(super) fn find(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let url = args["url"].as_str().unwrap_or_default();
    let query = args["query"].as_str().unwrap_or_default();
    let under = args["under"].as_str();
    let max_hits = args["max_hits"].as_u64().unwrap_or(20) as usize;
    let context = args["context"].as_u64().map(|n| n as usize);
    let out = with_web(ctx, |web| {
        core::find_out(web, ctx.state, url, query, under, max_hits, context, ctx.conversation, ctx.cancel())
    }).map_err(Failure::Rejected)?;
    Ok(Out {
        data: json!({ "site": out.site, "hits": out.hits, "total": out.total, "truncated": out.truncated }),
        text: out.text,
    })
}

pub(super) fn paper(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let (data, text) = with_web(ctx, |web| core::papers::lookup(web, ctx.state, "web_paper", args, ctx.conversation, ctx.cancel())).map_err(Failure::Rejected)?;
    if ctx.host.is_some_and(|host| !host.web().in_memory()) { backfill(ctx); }
    Ok(Out { data, text })
}

pub(super) fn citations(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let (data, text) = with_web(ctx, |web| core::papers::lookup(web, ctx.state, "web_citations", args, ctx.conversation, ctx.cancel())).map_err(Failure::Rejected)?;
    if ctx.host.is_some_and(|host| !host.web().in_memory()) { backfill(ctx); }
    Ok(Out { data, text })
}

pub(super) fn paper_pdf(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let (data, text) = with_web(ctx, |web| core::papers::pdf(web, ctx.state, args, ctx.conversation, ctx.cancel())).map_err(Failure::Rejected)?;
    backfill(ctx);
    Ok(Out { data, text })
}

pub(super) fn crawl(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let (data, text) = with_web(ctx, |web| core::site::crawl(web, ctx.state, args, ctx.conversation, ctx.cancel())).map_err(Failure::Rejected)?;
    if ctx.host.is_some_and(|host| !host.web().in_memory()) { backfill(ctx); }
    Ok(Out { data, text })
}

pub(super) fn map(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let (data, text) = with_web(ctx, |web| core::site::map(web, ctx.state, args, ctx.conversation, ctx.cancel())).map_err(Failure::Rejected)?;
    Ok(Out { data, text })
}

#[test]
fn forwarded_bounds_fit_engine() {
    let manifest = engine_web::tools::manifest();
    for raw in [include_str!("specs/pith_web_find.json"), include_str!("specs/pith_web_fetch.json")] {
        let spec: Value = serde_json::from_str(raw).unwrap();
        let name = spec["name"].as_str().unwrap().strip_prefix("pith_").unwrap();
        let engine = manifest.iter().find(|t| t.name == name).unwrap();
        for (param, ours) in spec["params"]["properties"].as_object().unwrap() {
            let theirs = &engine.params["properties"][param];
            for bound in ["minimum", "maximum"] {
                if let Some(limit) = theirs[bound].as_i64() {
                    let n = ours[bound].as_i64().expect("缺少引擎要求的界限");
                    assert!(if bound == "minimum" { n >= limit } else { n <= limit }, "{name}.{param}.{bound}");
                }
            }
        }
    }
}
