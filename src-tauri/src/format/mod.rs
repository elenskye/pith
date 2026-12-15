//! 排版插件核心：规范（`extract` + `store`）、文档计划（`planner`）、确定性应用与核对（`apply`）、统一工具入口（`tools`）。
//!
//! 模型不再由后端自己调，而是由对话里的模型或外部 Agent 经三个工具调用：
//! `format_spec`（MCP `pith_format_spec`）、`format_plan`（`pith_format_plan`）、`format_apply`（`pith_format_apply`）。

pub mod apply;
pub mod extract;
pub mod planner;
mod paragraphs;
pub mod store;
pub mod tools;
#[cfg(test)]
mod tests;

use std::path::Path;

use crate::Studio;

pub use store::is_native_skill;

/// 启动时：种入/恢复原生 `pith-format` 技能，并一次性迁移旧数据目录 `format/` 里的规范进 Studio
pub fn on_startup(data_dir: &Path, studio: &Studio) {
    if let Err(e) = store::ensure_native_skill(studio) {
        eprintln!("{e}");
    }
    if let Err(e) = store::migrate_legacy_rulesets(data_dir, studio) {
        eprintln!("迁移旧排版规范失败：{e}");
    }
}
