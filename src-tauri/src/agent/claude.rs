//! 排版 Agent 调模型的接口（`decisions/0018`）。1.3.4 起正式版经模型网关发「Word 排版」那一格的预设
//! （`gateway::port::FormatPort`，`decisions/0051`），以前只连 Claude 的那个客户端拿掉了。
//!
//! 模型只返回结构化数据；读回来以后还要过 Rust 这边的解析和核对（`extract`、`planner`），不直接执行。
//! 开发版、测试和指定了数据目录的打包版用 `Mock`（不联网、不花钱）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

use super::usage::{self, Tokens};

pub struct Request {
    /// extract / plan：记进账本
    pub purpose: &'static str,
    pub system: String,
    /// 用户消息的各段文字（要求文档、论文摘要等）
    pub user: Vec<String>,
    /// 输出的 JSON Schema
    pub schema: Value,
    pub max_tokens: u32,
    /// 模拟模型直接返回这段（由调用方按输入确定地算出）
    pub mock_reply: Option<String>,
}

impl Request {
    /// 发送的文字总量（估计 token 用）
    pub fn text_len_estimate(&self) -> u64 {
        usage::estimate_tokens(&self.system) + self.user.iter().map(|u| usage::estimate_tokens(u)).sum::<u64>() + usage::estimate_tokens(&self.schema.to_string())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub text: String,
    pub model: String,
    pub tokens: Tokens,
    pub stop_reason: String,
    pub request_id: Option<String>,
    /// 模型自己经网关查过上限、记过账（`metered`）时，这一次花了多少；None 由 `agent::call` 照价算、记账
    pub cost_usd: Option<f64>,
}

/// 调用失败。`spent`：已经产生费用但拿不到确切用量时的估计（中断、流中断开），记进账本
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub message: String,
    pub spent: Option<Tokens>,
    pub cancelled: bool,
}

impl Failure {
    fn plain(message: impl Into<String>) -> Self {
        Failure { message: message.into(), spent: None, cancelled: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    /// 已收到的回答字数（思考过程不显示，只算字数）
    pub thinking_chars: usize,
    pub output_chars: usize,
}

pub trait Model: Send + Sync {
    fn is_mock(&self) -> bool;
    /// 记进账本的接口名（1.3.4 起排版也能用别的接口的预设，`gateway::port::FormatPort`）
    fn provider(&self) -> &str {
        usage::PROVIDER_ANTHROPIC
    }
    fn complete(&self, key: &str, req: &Request, progress: &dyn Fn(Progress), cancel: &AtomicBool) -> Result<Reply, Failure>;
    /// 查上限、记账在模型里做了（经网关的预设，1.3.5）：`agent::call` 不再查、不再记
    fn metered(&self) -> bool {
        false
    }
}

// ---------- 模拟模型 ----------

/// 不联网、不花钱：返回调用方按输入算好的结果，用量是编的（标成模拟，不计入预算）
#[derive(Default)]
pub struct Mock {
    /// 测试里让它失败
    pub fail: Option<Failure>,
    pub delay: Duration,
}

impl Model for Mock {
    fn is_mock(&self) -> bool {
        true
    }

    fn complete(&self, _key: &str, req: &Request, progress: &dyn Fn(Progress), cancel: &AtomicBool) -> Result<Reply, Failure> {
        if let Some(f) = &self.fail {
            return Err(f.clone());
        }
        let text = req.mock_reply.clone().ok_or_else(|| Failure::plain("模拟模型没有准备这类回答"))?;
        let total = text.chars().count();
        for step in 1..=4 {
            if cancel.load(Ordering::SeqCst) {
                return Err(Failure { message: "已停止（模拟模型，没有费用）。".into(), spent: None, cancelled: true });
            }
            std::thread::sleep(self.delay / 4);
            progress(Progress { thinking_chars: 300 * step, output_chars: total * step / 4 });
        }
        let tokens = Tokens { input: req.text_len_estimate(), output: usage::estimate_tokens(&text) + 400, cache_read: 0, cache_write: 0 };
        Ok(Reply { text, model: "模拟模型".into(), tokens, stop_reason: "end_turn".into(), request_id: None, cost_usd: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet(_: Progress) {}

    #[test]
    fn mock_returns_the_prepared_reply() {
        let req = Request { purpose: "plan", system: String::new(), user: vec![], schema: serde_json::json!({}), max_tokens: 100, mock_reply: Some("{}".into()) };
        let r = Mock::default().complete("", &req, &quiet, &AtomicBool::new(false)).unwrap();
        assert_eq!(r.text, "{}");
        assert!(Mock::default().complete("", &Request { mock_reply: None, ..req }, &quiet, &AtomicBool::new(false)).is_err());
    }
}
