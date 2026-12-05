//! 对话、角色、知识库（1.0.2，`decisions/0030`）。
//!
//! - `store`：存取（migration 0010）。
//! - `run`：一回回答（1.1.0 起是 Agent 循环，`harness`）：后台跑、界面轮询，跑完存成一条消息。
//! - `commands`：Tauri 命令（`chat_*`、`role_*`、`kb_*`）。

pub mod changes;
pub mod commands;
pub mod compact;
pub mod env;
pub mod evidence;
pub mod guest;
pub mod perms;
pub mod refs;
pub mod run;
pub mod store;
pub mod tasks;

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod tests_loop;
#[cfg(test)]
mod tests_plan;
#[cfg(test)]
mod tests_guest;
#[cfg(test)]
mod tests_tasks;
#[cfg(test)]
mod tests_perms;

#[cfg(test)]
mod acceptance;
