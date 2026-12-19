//! 对话、提示词、知识库。
//!
//! - `store`：存取（migration 0010）。
//! - `run`：一回回答（1.1.0 起是 Agent 循环，`harness`）：后台跑、界面轮询，跑完存成一条消息。
//! - `commands`：Tauri 命令（`chat_*`、`role_*`、`kb_*`）。
//! - `export`：每回答完一回把对话写成 Markdown（Studio 的 `Chats/Pith/`，3.0.0）。
//! - `handbook`：Agent 说明书（2.0.0 第 15 期）：研究循环、工具和技能，都从真的清单取。

pub mod attach;
mod body;
pub mod calcs;
pub mod changes;
pub mod commands;
pub mod compact;
pub mod env;
pub mod evidence;
pub mod export;
pub mod handbook;
mod live;
pub mod numbers;
pub mod opened;
pub mod perms;
pub mod refs;
pub mod run;
pub mod store;

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod tests_cite;
#[cfg(test)]
mod tests_confront;
#[cfg(test)]
mod tests_delegate;
#[cfg(test)]
mod tests_loop;
#[cfg(test)]
mod tests_plan;
#[cfg(test)]
mod tests_perms;
#[cfg(test)]
mod tests_intake;
#[cfg(test)]
mod tests_handbook;
#[cfg(test)]
mod tests_pith;

#[cfg(test)]
mod acceptance;

#[cfg(test)]
mod acceptance_app;
