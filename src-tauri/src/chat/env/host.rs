//! 对话中 Pith 自有工具的宿主与附图。

use std::sync::atomic::AtomicBool;

use serde_json::Value;

use super::{ChatEnv, PAGE_IMAGES};
use crate::AppState;
use crate::harness::AskCard;

impl ChatEnv<'_> {
    pub(crate) fn pith_in(
        &self, name: &str, input: &Value, interactive: bool, api_model: &str,
        map: Option<&crate::maps::ai::Scope<'_>>, reader: bool,
    ) -> Result<crate::pith_tools::Out, crate::pith_tools::ToolError> {
        let host = ChatHost { env: self, interactive, api_model };
        let ctx = crate::pith_tools::Ctx {
            state: self.state,
            client: crate::pith_tools::Client::pith(),
            origin: crate::pith_tools::Origin::Local,
            conversation: self.conversation.as_deref(),
            host: Some(&host),
            map, reader,
            stop: None,
        };
        crate::pith_tools::call(name, input, &ctx)
    }

    /// `pith_search` 命中的原文：出自文献库 PDF 的那几页的页图（站主 2026-11-29 定，1.3.2 放开到 8 张），
    /// 再加命中的段落旁边的图、命中的图片材料，合起来最多 `PAGE_IMAGES` 张
    pub(super) fn page_images(&self, data: &Value) -> (Vec<crate::gateway::images::Image>, String) {
        let mut images = Vec::new();
        let mut notes = Vec::new();
        let pages: Vec<(i64, i64)> = data["pages"].as_array().into_iter().flatten().filter_map(|p| Some((p[0].as_i64()?, p[1].as_i64()?))).collect();
        // 程序自己画（不走 engine 命令）
        let paths = self.state.paths.clone();
        for (a, page) in pages.iter().take(PAGE_IMAGES) {
            let Ok(path) = self.state.with_db(|c| crate::pdf::tools::library_pdf(c, &paths, *a)) else { continue };
            if let Ok(image) = crate::pdf::tools::page_image(&path, *page, &crate::pdf::tools::file_id(*a), &paths.chat_images) {
                images.push(image);
            }
        }
        if !images.is_empty() {
            let shown = images.iter().map(|i: &crate::gateway::images::Image| i.label.as_str()).collect::<Vec<_>>().join("、");
            notes.push(format!("（附了 {shown} 的页图：段落在那一页上的样子，图表、公式看图。）"));
        }
        let pictures: Vec<crate::kb::images::Picture> = data["pictures"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some(crate::kb::images::Picture { kind: if p["kind"] == "web" { "web" } else { "kb" }, id: p["id"].as_i64()?, caption: p["caption"].as_str().unwrap_or_default().to_string() }))
            .collect();
        if !pictures.is_empty() && images.len() < PAGE_IMAGES {
            let room = PAGE_IMAGES - images.len();
            let (root, dir) = (self.state.paths.root.clone(), self.state.paths.chat_images.clone());
            let got: Vec<crate::gateway::images::Image> = self
                .state
                .with_db(|c| Ok(pictures.iter().take(room).filter_map(|p| crate::kb::images::for_model(c, &root, &dir, p, &if p.caption.is_empty() { "原文中的图".to_string() } else { format!("原文中的图：{}", p.caption) })).collect()))
                .unwrap_or_default();
            if !got.is_empty() {
                let shown = got.iter().map(|i| i.label.as_str()).collect::<Vec<_>>().join("、");
                notes.push(format!("（附了命中的段落旁边的图：{shown}。）"));
                images.extend(got);
            }
        }
        (images, notes.join("\n"))
    }

    /// 排版工具的文件：`ATT-1`、`FILE-3`、`PDF-12`、项目里的文件、Studio 里的
    fn format_path(&self, raw: &str) -> Result<(std::path::PathBuf, Option<String>), crate::format::tools::ToolErr> {
        use crate::format::tools::{self, ToolErr};
        let studio = self.state.studio();
        let original = |path: std::path::PathBuf, roots: &[std::path::PathBuf]| tools::resolve_original(&studio, path, roots);
        let s = raw.trim();
        if s.is_empty() || s.contains('\0') {
            return Err(ToolErr::Invalid("文件路径不能为空。".into()));
        }
        if s.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("ATT-")) {
            let p = (self.engine.get_or_init(|| (self.make_engine)()).resolve)(s).map_err(ToolErr::Rejected)?;
            let rel = studio.rel(&p);
            return Ok((p, rel));
        }
        if let Some(n) = s.strip_prefix("FILE-").or_else(|| s.strip_prefix("file-"))
            && let Ok(n) = n.trim().parse::<i64>()
            && n > 0
        {
            let p = self.state.with_db(|c| crate::kb::files::tool_file(c, &self.state.paths.root, n)).map_err(ToolErr::Rejected)?;
            return original(p, &[studio.sources(), studio.library()]);
        }
        if let Some(n) = s.strip_prefix("PDF-").or_else(|| s.strip_prefix("pdf-"))
            && let Ok(n) = n.trim().parse::<i64>()
            && n > 0
        {
            let p = self.state.with_db(|c| crate::pdf::tools::library_pdf(c, &self.state.paths, n)).map_err(ToolErr::Rejected)?;
            return original(p, &[studio.library()]);
        }
        if let Some(f) = self.files.as_deref()
            && let Ok(real) = f.resolve(s)
        {
            if real.is_dir() {
                return Err(ToolErr::Invalid(format!("{s} 是文件夹，不是文件。")));
            }
            return Ok((real.clone(), studio.rel(&real)));
        }
        let expanded = if let Some(rest) = s.strip_prefix("~/") { crate::project::home().join(rest) } else { std::path::PathBuf::from(s) };
        let rel = if expanded.is_absolute() { studio.rel(&expanded) } else { Some(s.to_string()) };
        if let Some(rel) = rel
            && studio.abs(&rel).is_some()
            && let Ok(Some((path, meta))) = crate::studio_index::current(&studio, &rel)
            && meta.is_file()
        {
            return Ok((path, Some(rel)));
        }
        Err(ToolErr::Rejected(format!("找不到 {s}，或路径不在允许范围内（支持 ATT-n、FILE-n、PDF-n、项目文件或 Studio 里的文件）。")))
    }
}

/// 对话里调 Pith 自有工具时交给它的：这段对话的联网工具、停的标记、排版认的文件和确认卡
struct ChatHost<'a, 'b> {
    env: &'a ChatEnv<'b>,
    interactive: bool,
    api_model: &'a str,
}

impl crate::pith_tools::Host for ChatHost<'_, '_> {
    fn deck_file(&self, raw: &str) -> Result<std::path::PathBuf, String> {
        let caller = self.env.engine.get_or_init(|| (self.env.make_engine)());
        (caller.resolve)(raw)
    }
    fn api_model(&self) -> Option<&str> {
        Some(self.api_model)
    }

    fn web(&self) -> &crate::web::Web {
        self.env.web(self.interactive)
    }

    fn cancel(&self) -> &AtomicBool {
        self.env.cancel
    }

    fn backfill(&self) {
        (self.env.backfill)()
    }

    fn resolve(&self, raw: &str) -> Result<(std::path::PathBuf, Option<String>), crate::format::tools::ToolErr> {
        self.env.format_path(raw)
    }

    fn in_project(&self, path: &std::path::Path) -> bool {
        self.env.files.as_deref().is_some_and(|f| path.canonicalize().is_ok_and(|p| f.inside(&p)))
    }

    fn check_write(&self, path: &std::path::Path) -> Result<(), crate::format::tools::ToolErr> {
        if let Some(files) = self.env.files.as_deref() {
            // 项目挂载的文件夹以项目写权限为准，哪怕也在 Studio 内。
            let parent = path.parent().unwrap_or(path);
            let real = parent.canonicalize().unwrap_or_else(|_| parent.to_path_buf());
            if files.inside(&real) {
                files.resolve_write(&path.to_string_lossy()).map_err(crate::format::tools::ToolErr::Rejected)?;
                self.env.before_change();
            }
        }
        Ok(())
    }

    fn confirm(&self, card: &AskCard) -> Option<Vec<String>> {
        let g = self.env.gate.as_ref().filter(|_| self.interactive)?;
        // 仅在本轮等待。重启或中止都视为取消，保存还未开始。
        let a = g.decide(card, self.env.cancel)?;
        if a.skipped { None } else { Some(a.checked) }
    }
}

/// 对话里给能看图的模型的：`pith_web_fetch` 读到的那几段旁边的图（已经下好的）
pub(super) fn web_images(web: &crate::web::Web, state: &AppState, data: &Value, cancel: &std::sync::atomic::AtomicBool) -> Vec<crate::gateway::images::Image> {
    let blocks: Vec<i64> = data["blocks"].as_array().into_iter().flatten().filter_map(|b| b.as_str()?.trim_start_matches('W').parse().ok()).collect();
    let site = data["site"].as_str().unwrap_or_default();
    let Ok(images) = crate::web::fetch_images(web, state, &blocks, cancel) else { return Vec::new() };
    images.iter().filter_map(|im| crate::web::for_model(web, im, &format!("{site} 的图：{}", im.words()))).collect()
}
