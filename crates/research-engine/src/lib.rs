//! Pith 的研究用的纯逻辑（原是 v0.3 事实调查的引擎，`decisions/0020`）：不联网、不碰数据库、不依赖 Tauri 和 macOS。
//! 调查的流程 2.0.0 第 16 期拿掉了（`decisions/0069`），旧调查的读取 2.0.3 删了；留下的是别处在用的：
//!
//! - `ports` / `model`：模型、搜索、下载的接口和它们交换的数据（概念研究、联网）
//! - `trust`：按数据生产者分级的可信度等级表（报告的来源等级）
//! - `numbers` / `dec` / `fold`：认数、精确小数、文字折叠（报告的核对、`calculate`、概念研究的找原文）
//! - `render`：与格式无关的文档 `Doc` 和它的 Markdown（概念研究、报告的导出）
//! - `fixture`：合成的来源（虚构的「示例市」）和模拟搜索

pub mod dec;
pub mod fixture;
pub mod fold;
pub mod model;
pub mod numbers;
pub mod ports;
pub mod render;
pub mod trust;
