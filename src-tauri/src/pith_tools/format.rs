//! 排版工具：`pith_format_spec`、`pith_format_plan`、`pith_format_apply`，共用 `crate::format::tools` 的核心。
//! MCP 里只收 Studio 内的相对路径（逐段检查无软链接）；Pith 的对话里文件照对话的认法（`Host::resolve`）。

use std::path::PathBuf;

use serde_json::Value;

use crate::format::tools::{self, InferredConfirm, PathCtx, ToolErr};
use crate::{Studio, studio_index};

use super::{Ctx, Failure, Out};

fn resolve_studio_rel(studio: &Studio, raw: &str) -> Result<(PathBuf, Option<String>), ToolErr> {
    let rel = raw.trim();
    if rel.is_empty() || rel.contains('\0') || studio.abs(rel).is_none() {
        return Err(ToolErr::Invalid("请用 Studio 内的相对路径。".into()));
    }
    let Some((path, meta)) = studio_index::current(studio, rel).map_err(|e| ToolErr::Failed(crate::common::err(e)))? else {
        return Err(ToolErr::NotFound(format!("找不到文件 {rel}，或路径含软链接。")));
    };
    if !meta.is_file() {
        return Err(ToolErr::Invalid(format!("{rel} 不是文件。")));
    }
    let full = path.canonicalize().map_err(|e| ToolErr::Failed(crate::common::err(e)))?;
    let root = studio.root.canonicalize().map_err(|e| ToolErr::Failed(crate::common::err(e)))?;
    let path = studio.root.join(full.strip_prefix(root).map_err(|_| ToolErr::Rejected("文件不在 Studio 里。".into()))?);
    Ok((path, Some(rel.to_string())))
}

fn map_err(e: ToolErr) -> Failure {
    match e {
        ToolErr::Invalid(s) => Failure::Invalid(s),
        ToolErr::NotFound(_) => Failure::Missing,
        ToolErr::Rejected(s) => Failure::Rejected(s),
        ToolErr::Failed(s) => Failure::Failed(s),
    }
}

/// 排版工具的文件和写之前的检查：对话里认对话的（`ATT-1`、`FILE-3`、`PDF-12`、项目里的文件、Studio 里的），MCP 里只认 Studio 相对路径
fn with_paths<R>(ctx: &Ctx<'_>, f: impl FnOnce(&PathCtx<'_>) -> R) -> R {
    let studio = ctx.state.studio();
    match ctx.host {
        Some(host) => {
            let resolve = |raw: &str| host.resolve(raw);
            let check_write = |path: &std::path::Path| host.check_write(path);
            f(&PathCtx { stop: ctx.cancel(), studio: &studio, data_dir: &ctx.state.paths.root, resolve: &resolve, studio_only: false, check_write: &check_write, in_project: &|path| host.in_project(path) })
        }
        None => {
            let resolve = |raw: &str| resolve_studio_rel(&studio, raw);
            let check_write = |_: &std::path::Path| ctx.go_on().map_err(|_| ToolErr::Rejected("已取消。".into()));
            f(&PathCtx { stop: ctx.cancel(), studio: &studio, data_dir: &ctx.state.paths.root, resolve: &resolve, studio_only: true, check_write: &check_write, in_project: &|_| false })
        }
    }
}

pub(super) fn spec(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let confirmed = match args.get("confirmed") {
        Some(value) => serde_json::from_value::<Vec<String>>(value.clone())
            .map_err(|_| Failure::Invalid(format!("confirmed 须是推断项编号数组，收到 {value}。")))?,
        None => Vec::new(),
    };
    // 对话里推断项出卡给站主勾（问不了、没答就不存）；MCP 里只认 confirmed 列出来的
    let out = with_paths(ctx, |paths| match ctx.host {
        Some(host) => {
            let card = |card: &crate::harness::AskCard| host.confirm(card);
            tools::spec(args, paths, InferredConfirm::Card(&card))
        }
        None => tools::spec(args, paths, InferredConfirm::List(confirmed)),
    })
    .map_err(map_err)?;
    Ok(Out { text: out.text, data: out.data })
}

pub(super) fn plan(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let out = with_paths(ctx, |paths| tools::plan(args, paths)).map_err(map_err)?;
    Ok(Out { text: out.text, data: out.data })
}

pub(super) fn apply(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let out = with_paths(ctx, |paths| tools::apply_plan(args, paths)).map_err(map_err)?;
    Ok(Out { text: out.text, data: out.data })
}
