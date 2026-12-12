//! Pith 的研究用的纯逻辑（原是 v0.3 事实调查的引擎）：不联网、不碰数据库、不依赖 Tauri 和 macOS。留下的是别处在用的：
//!
//! - `ports`：按量计费的接口查月上限时的出错（`gateway::port_meter`）
//! - `dec`：精确小数（`calculate`）
//! - `fold`：文字折叠（合成夹具的核对）
//! - `fixture`：合成的来源（虚构的「示例市」），开发版和测试的合成网页

pub mod dec;
pub mod fixture;
pub mod fold;
pub mod ports;
