//! 旧事实调查（v0.3，`decisions/0020`）留在 App 这一侧、别处还在用的：快照、下载与取正文、模型与搜索的接口、记账、
//! Word 导出、按网址找文献、旧调查的读取（迁旧调查时读）、密钥和搜索的单价（`keys`）。
//! 2.0.0 第 16 期（`decisions/0069`）调查的流程和命令拿掉了，换成插件 `research` 的技能和 `crate::report`。

pub mod content;
pub mod download;
pub mod fixtures;
pub mod keys;
pub mod snapshot;
pub mod store;
#[cfg(test)]
pub mod testing;
pub mod anthropic;
pub mod meter;
pub mod tavily;
pub mod docx;
pub mod library;
