//! Pith 旧的事实调查（v0.3，`decisions/0020`）留下的纯逻辑：不联网、不碰数据库、不依赖 Tauri 和 macOS。
//! 2.0.0 第 16 期起调查的流程在插件 `research` 的技能里（`decisions/0069`），这里只留别处还在用的：
//!
//! - `fold` / `numbers` / `dec`：文字折叠、认数、精确小数
//! - `verify`：摘录在正文里逐字找得到，数值和单位在摘录里
//! - `trust`：按数据生产者分级的可信度等级表（报告的来源等级、`source_rank`）
//! - `calc`：差、比、同比、平均……由代码算
//! - `model` / `ports`：旧调查的数据（迁旧调查时读）、模型 / 搜索 / 下载的接口（概念研究、联网在用）
//! - `report` / `render` / `diff`：一次旧调查整理成报告（迁旧调查、升级测试读）；`render::Doc` 也给 Word 导出用
//! - `fixture`：合成夹具（虚构的「示例市」）和模拟搜索

pub mod dec;
pub mod fold;
pub mod numbers;
pub mod calc;
pub mod model;
pub mod trust;
pub mod verify;
pub mod diff;
pub mod ports;
pub mod render;
pub mod report;
pub mod fixture;
