//! MCP 排版工具：`pith_format_spec`、`pith_format_plan`、`pith_format_apply`。
//! 只收 Studio 内的相对路径（逐段检查无软链接）；共用 `crate::format::tools` 的核心。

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

pub(super) fn spec(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let resolve = |raw: &str| resolve_studio_rel(&studio, raw);
    let path_ctx = PathCtx { studio: &studio, data_dir: &ctx.state.paths.root, resolve: &resolve, studio_only: true, check_write: &|_| Ok(()) };
    let confirmed = match args.get("confirmed") {
        Some(value) => serde_json::from_value::<Vec<String>>(value.clone())
            .map_err(|_| Failure::Invalid(format!("confirmed 须是推断项编号数组，收到 {value}。")))?,
        None => Vec::new(),
    };
    let out = tools::spec(args, &path_ctx, InferredConfirm::List(confirmed)).map_err(map_err)?;
    Ok(Out { text: out.text, data: out.data })
}

pub(super) fn plan(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let resolve = |raw: &str| resolve_studio_rel(&studio, raw);
    let path_ctx = PathCtx { studio: &studio, data_dir: &ctx.state.paths.root, resolve: &resolve, studio_only: true, check_write: &|_| Ok(()) };
    let out = tools::plan(args, &path_ctx).map_err(map_err)?;
    Ok(Out { text: out.text, data: out.data })
}

pub(super) fn apply(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let resolve = |raw: &str| resolve_studio_rel(&studio, raw);
    let path_ctx = PathCtx { studio: &studio, data_dir: &ctx.state.paths.root, resolve: &resolve, studio_only: true, check_write: &|_| Ok(()) };
    let out = tools::apply_plan(args, &path_ctx).map_err(map_err)?;
    Ok(Out { text: out.text, data: out.data })
}
