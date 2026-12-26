//! 排版核心：规范（`extract` + `store`）、文档计划（`planner`，程序自己出的在 `auto`）、确定性应用与核对（`apply`）、
//! 统一工具入口（`tools`）。
//!
//! 三个工具：`pith_format_spec`、`pith_format_plan`、`pith_format_apply`（一步排完，或照存好的计划）。
//! Word 选项卡的「Format」菜单（`word::format`）不经模型，走 `tools::format_once`。

pub mod apply;
pub mod auto;
pub mod extract;
pub mod planner;
mod paragraphs;
mod protected;
mod running;
pub mod store;
pub mod tools;
#[cfg(test)]
mod auto_tests;
#[cfg(test)]
mod feature_tests;
#[cfg(test)]
pub(crate) mod tests;

use std::path::Path;

use crate::Studio;

/// 启动时：以前的中文文件夹名改成英文，再一次性迁移旧数据目录 `format/` 里的规范进 Studio
pub fn on_startup(data_dir: &Path, studio: &Studio) {
    if let Err(e) = store::rename_folders(studio) {
        eprintln!("{e}");
    }
    if let Err(e) = store::migrate_legacy_rulesets(data_dir, studio) {
        eprintln!("迁移旧排版规范失败：{e}");
    }
}
