//! 项目：一个真文件夹加它的对话。规矩、Skill、脚本留在文件夹里，对话留在 Pith 的库里。
//!
//! - `store`：项目的表、挂的文件夹、对话属于哪个项目（migration 0020）；
//! - `roots`：文件夹的规矩（不能互相套着、不能是 `/`、家目录、数据目录、`~/Zotero`、别的项目的文件夹）；
//! - `init`：模板 → 骨架；空文件夹才写，有东西的只挂上；
//! - `context`：项目层的系统提示、每句话前面的环境、斜杠命令的指示；
//! - `read`、`notebook`：项目里的只读工具；
//! - `skills`：项目里的 Skill：名录、读全文、提议写；
//! - `write`：引擎交回的新文件写进项目（原子写入、越界检查）；`undo`：快照和撤销；`act`：`read_notebook`、`undo_round`；
//! - `workers`：同一个项目同时只一段对话改文件（「笔」）；`sweep`：清旧快照；
//! - `secrets`：「像不像密钥」；
//! - `git`：跑 git 的一个入口（限时、不执行仓库配置里的程序）；
//! - `commands`：Tauri 命令（`project_*`）。

pub mod act;
pub mod commands;
pub mod context;
pub mod git;
pub mod init;
pub mod notebook;
pub mod read;
pub mod roots;
pub mod secrets;
pub mod skills;
pub mod store;
pub mod sweep;
pub mod undo;
pub mod workers;
pub mod write;

#[cfg(test)]
pub(crate) mod tests;

use std::path::{Path, PathBuf};

/// 用户的家目录（不碰 Tauri；测试和 App 一样）
pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// 这个 Pith 的规矩（数据目录来自 `DataPaths`，Studio 照设置）
pub fn fence(c: &rusqlite::Connection, data: &Path) -> roots::Fence {
    roots::Fence::new(&home(), data, &crate::studio::resolve(c, data).root)
}

/// 项目默认建在哪：`<Studio>/Projects`
pub fn default_home(c: &rusqlite::Connection, data: &Path) -> PathBuf {
    crate::studio::resolve(c, data).projects()
}

/// 项目文件夹里的一个路径走到真身：真身还在 `root` 里才交回（软链接指到项目外的不认；不存在的也是 None）。
/// 程序自己读项目里固定名字的文件（`CLAUDE.md`、`HANDOFF.md`）都先过这一关
pub fn real_inside(root: &Path, path: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let real = path.canonicalize().ok()?;
    real.starts_with(&root).then_some(real)
}
