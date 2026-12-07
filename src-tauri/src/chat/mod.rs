//! 对话、角色、知识库（1.0.2，`decisions/0030`）。
//!
//! - `store`：存取（migration 0010）。
//! - `run`：一回回答（1.1.0 起是 Agent 循环，`harness`）：后台跑、界面轮询，跑完存成一条消息。
//! - `commands`：Tauri 命令（`chat_*`、`role_*`、`kb_*`）。
//! - `handbook`：Agent 说明书（2.0.0 第 15 期）：角色、子代理、循环七站、技能、提示词，都从真的清单取。

mod body;
pub mod changes;
pub mod commands;
pub mod compact;
pub mod env;
pub mod evidence;
pub mod guest;
pub mod handbook;
mod live;
pub mod numbers;
pub mod perms;
pub mod refs;
pub mod run;
pub mod store;
pub mod tasks;

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod tests_cite;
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
mod tests_intake;
#[cfg(test)]
mod tests_handbook;
#[cfg(test)]
mod tests_report;

#[cfg(test)]
mod acceptance;

#[cfg(test)]
mod acceptance_survey;

#[cfg(test)]
mod acceptance_app;
