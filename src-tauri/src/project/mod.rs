//! 项目（2.0.0，`decisions/0053`、`0055`）：一个真文件夹加它的对话。规矩、Skill、脚本、交接单留在文件夹里，对话留在 Pith 的库里。
//!
//! - `store`：项目的表、挂的文件夹、对话属于哪个项目（migration 0020）；
//! - `roots`：文件夹的规矩（不能互相套着、不能是 `/`、家目录、数据目录、`~/Zotero`、别的项目的文件夹）；
//! - `init`：模板 → 骨架；空文件夹才写，有东西的只挂上；
//! - `context`：项目层的系统提示、每句话前面的环境、斜杠命令的指示；
//! - `read`、`handoff`：项目里的只读工具、交接单和接回（第 3 期）；
//! - `inbox`：暂存箱（第 4 期）：列、放、种进知识库；
//! - `skills`：项目里的 Skill（第 5 期）：名录、读全文、提议写；
//! - 第 6 期（改文件、跑命令、撤销）：`write`（`write_file`、`write_patch`）、`v4a`（GPT 的 `apply_patch`）、`notebook`、
//!   `shell`（`bash_run`）、`sandbox`、`risk`（高危命令）、`spill`（长输出落盘）、`undo`（快照和撤销）；
//! - 第 8 期：`background`（后台命令、留着的 dev server）、`page`（截本机网页）；
//! - `git`：跑 git 的一个入口（限时、不执行仓库配置里的程序）；
//! - `commands`：Tauri 命令（`project_*`）。

pub mod act;
pub mod background;
pub mod commands;
pub mod context;
pub mod git;
pub mod handoff;
pub mod inbox;
pub mod init;
pub mod notebook;
pub mod page;
pub mod read;
pub mod risk;
pub mod roots;
pub mod sandbox;
pub mod secrets;
pub mod shell;
pub mod skills;
pub mod spill;
pub mod store;
pub mod sweep;
pub mod undo;
pub mod v4a;
pub mod workers;
pub mod write;

#[cfg(test)]
pub(crate) mod tests;

use std::path::{Path, PathBuf};

/// 用户的家目录（不碰 Tauri；测试和 App 一样）
pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// 这个 Pith 的规矩（数据目录来自 `DataPaths`）
pub fn fence(data: &Path) -> roots::Fence {
    roots::Fence::new(&home(), data)
}

/// 项目默认建在哪（设置里能改）
pub fn default_home(c: &rusqlite::Connection, data: &Path) -> PathBuf {
    init::default_home(crate::metadata::setting(c, init::HOME_KEY).ok().flatten(), &home(), data)
}

/// 项目文件夹里的一个路径走到真身：真身还在 `root` 里才交回（软链接指到项目外的不认；不存在的也是 None）。
/// 程序自己读项目里固定名字的文件（`CLAUDE.md`、`HANDOFF.md`、交接单、来源说明）都先过这一关
pub fn real_inside(root: &Path, path: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let real = path.canonicalize().ok()?;
    real.starts_with(&root).then_some(real)
}
