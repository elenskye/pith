//! 旧流程（概念研究、Word 排版；v0.3 的事实调查已拿掉）经网关调预设（1.3.4，`decisions/0051`）。以前它们各带一个写死的客户端
//! （Claude、OpenAI Responses、DeepSeek），只能用那几个模型；现在都走网关，十个接口的预设都能用。
//!
//! - 旧流程要的是一个 JSON 对象：能约束的接口（Anthropic、OpenAI、Meta、Gemini）照 JSON Schema 约束，别的靠系统提示里的要求；
//!   读回来先把 JSON 抠出来（去掉 ```json 围栏、前后的话），再交给原来的解析和核对，程序照旧不信模型的话。
//! - 输出上限照模型的最大（思考算在里面），和对话一样（`decisions/0048`）；想多深照预设。
//! - 概念研究：发之前查月上限、收完记账都由网关做（`meter::send`，用途照旧：concept……）。
//!   Word 排版 1.3.5 起也由网关查上限、记账（以前在 `agent::call` 里按写死的 Claude 价和 48K 输出查，实际发的是预设模型的最大输出）。
//! - 计划时让模型自己上网摸底（以前只有 Claude 能）不做了：搜索交给检索那一步。

use std::sync::atomic::AtomicBool;

use research_engine::model::ModelRef;
use research_engine::ports::{ErrorKind as PortKind, ModelReply, ModelRequest, PortError, Usage};
use serde_json::Value;

use super::catalog::{self, Pick};
use super::meter::{Meter, Use};
use super::{Delta, ErrorKind, GateError, Message, Model, Request, Stop, SystemBlock};

/// 系统提示后面加的一段：只输出合这个 Schema 的 JSON
pub fn json_instruction(schema: &Value) -> String {
    if schema.is_null() || schema.as_object().is_some_and(|o| o.is_empty()) {
        return "只输出一个 JSON 对象，不要别的文字、不要代码围栏。".into();
    }
    format!("只输出一个 JSON 对象，不要别的文字、不要代码围栏。它要符合这个 JSON Schema：\n{schema}")
}

/// 从回答里把 JSON 抠出来：```json 围栏里的、或者第一个 { 到最后一个 }
pub fn json_text(text: &str) -> String {
    let t = text.trim();
    if serde_json::from_str::<Value>(t).is_ok() {
        return t.to_string();
    }
    let fenced = t.split("```").nth(1).map(|inner| inner.trim_start_matches("json").trim_start_matches("JSON").trim());
    if let Some(f) = fenced.filter(|f| serde_json::from_str::<Value>(f).is_ok()) {
        return f.to_string();
    }
    match (t.find('{'), t.rfind('}')) {
        (Some(a), Some(b)) if b > a => t[a..=b].to_string(),
        _ => t.to_string(),
    }
}

/// 照预设拼一个要 JSON 的请求
pub fn request(pick: &Pick, system: &str, user: &[String], schema: &Value) -> Request {
    let object = schema.as_object().is_some_and(|o| !o.is_empty());
    let mut req = Request {
        system: vec![SystemBlock { text: format!("{system}\n\n{}", json_instruction(schema)), cache: true }],
        messages: vec![Message::user(user.join("\n\n"))],
        effort: pick.effort.map(str::to_string),
        json_schema: object.then(|| schema.clone()),
        ..Default::default()
    };
    req.max_output_tokens = catalog::stream_max_output(pick.model, req.input_estimate());
    req
}

fn port_error(e: &GateError) -> PortError {
    let kind = match e.kind {
        ErrorKind::Cancelled => PortKind::Cancelled,
        ErrorKind::Budget => PortKind::Budget,
        ErrorKind::Auth => PortKind::Fatal,
        _ => PortKind::Failed,
    };
    PortError::new(kind, e.message.clone())
}

/// 概念研究用的模型（`research_engine::ports::Model`）
pub struct PortModel {
    pub model: Box<dyn Model>,
    pub pick: Pick,
    pub meter: Meter,
}

impl research_engine::ports::Model for PortModel {
    fn info(&self) -> ModelRef {
        ModelRef { provider: self.pick.model.provider.id().into(), model: self.pick.model.api_model.into() }
    }

    fn complete(&self, req: &ModelRequest, cancel: &AtomicBool) -> Result<ModelReply, PortError> {
        let r = request(&self.pick, &req.system, &req.user, &req.schema);
        let (reply, cost) = super::meter::send(self.model.as_ref(), &self.meter, &Use { purpose: req.purpose.key(), conversation: None }, &r, &mut |_| {}, cancel).map_err(|e| port_error(&e))?;
        let t = reply.tokens;
        let usage = Usage { input_tokens: t.input + t.cache_read + t.cache_write, output_tokens: t.output, searches: 0, cost_usd: cost };
        let fail = |message: String| PortError { kind: PortKind::Failed, message, usage };
        match reply.stop {
            Stop::MaxTokens => return Err(fail(format!("回答写到上限被截断了（思考也算在内），这一步的结果不能用。已经产生的 ${cost:.4} 记进了用量。可以换一个思考浅一点的预设再试。"))),
            Stop::Refusal => return Err(fail(format!("模型拒绝回答{}。费用 ${cost:.4} 已记进用量。", reply.refusal.as_deref().map(|r| format!("（{r}）")).unwrap_or_default()))),
            _ => {}
        }
        let text = json_text(&reply.message.text());
        if text.trim().is_empty() {
            return Err(fail(format!("模型没有给出文字。费用 ${cost:.4} 已记进用量，可以重试。")));
        }
        Ok(ModelReply { text, model: reply.model, usage, hits: Vec::new(), searched: Vec::new() })
    }
}

/// Word 排版用的模型（`agent::claude::Model`）：经网关查上限、发、记账（`metered`）
pub struct FormatPort {
    pub model: Box<dyn Model>,
    pub pick: Pick,
    pub meter: Meter,
}

impl crate::agent::claude::Model for FormatPort {
    fn is_mock(&self) -> bool {
        false
    }

    fn provider(&self) -> &str {
        self.pick.model.provider.id()
    }

    fn metered(&self) -> bool {
        true
    }

    fn complete(&self, _key: &str, req: &crate::agent::claude::Request, progress: &dyn Fn(crate::agent::claude::Progress), cancel: &AtomicBool) -> Result<crate::agent::claude::Reply, crate::agent::claude::Failure> {
        let r = request(&self.pick, &req.system, &req.user, &req.schema);
        let (mut thinking, mut output) = (0usize, 0usize);
        let mut on = |d: Delta| {
            match d {
                Delta::Reasoning(t) => thinking += t.chars().count(),
                Delta::Text(t) => output += t.chars().count(),
                Delta::ToolCall { .. } => {}
            }
            progress(crate::agent::claude::Progress { thinking_chars: thinking, output_chars: output });
        };
        match super::meter::send(self.model.as_ref(), &self.meter, &Use { purpose: req.purpose, conversation: None }, &r, &mut on, cancel) {
            Ok((reply, cost)) => {
                let stop_reason = match reply.stop {
                    Stop::MaxTokens => "max_tokens",
                    Stop::Refusal => "refusal",
                    _ => "end_turn",
                };
                Ok(crate::agent::claude::Reply { text: json_text(&reply.message.text()), model: reply.model, tokens: reply.tokens, stop_reason: stop_reason.into(), request_id: reply.request_id, cost_usd: Some(cost) })
            }
            // 中途停了、断了按估计记的那一笔网关已经记过了
            Err(e) => Err(crate::agent::claude::Failure { message: e.message.clone(), spent: None, cancelled: e.kind == ErrorKind::Cancelled }),
        }
    }
}


/// 一个预设经网关发（1.3.4）：密钥从 `keys` 的几把里取，Vertex 用 gcloud 的 ADC
pub(crate) fn port_for(state: &crate::AppState, agent: &crate::agent::AgentState, key_state: &super::keys::KeyState, pick: Pick) -> Result<Box<dyn research_engine::ports::Model>, String> {
    use super::http::{Credential, HttpModel};
    let credential = match super::keys::key_of(pick.model.provider) {
        Some(k) => Credential::Key(super::keys::load_from(agent, key_state, k)?),
        None => Credential::Adc,
    };
    let vertex = super::commands::vertex_config(state);
    let model = HttpModel::new(pick.model, credential, Some(&vertex)).map_err(|e| e.message)?;
    let mut meter = Meter::new(&state.paths.root, crate::agent::budget(state), super::meter::prices(state));
    meter.free = super::commands::free(state);
    Ok(Box::new(PortModel { model: Box::new(model), pick, meter }))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_comes_out_of_chatty_replies() {
        assert_eq!(json_text(" {\"a\":1} "), "{\"a\":1}");
        assert_eq!(json_text("好的：\n```json\n{\"a\": [1, 2]}\n```\n就这些。"), "{\"a\": [1, 2]}");
        assert_eq!(json_text("结果是 {\"a\": {\"b\": 2}} 。"), "{\"a\": {\"b\": 2}}");
        assert_eq!(json_text("没有 JSON"), "没有 JSON");
    }

    #[test]
    fn requests_ask_for_json_and_follow_the_preset() {
        let schema = json!({ "type": "object", "properties": { "x": { "type": "string" } } });
        let flash = catalog::model("deepseek/deepseek-flash").unwrap().settle(true, Some("max"));
        let r = request(&flash, "你是助手", &["问题".into(), "材料".into()], &schema);
        assert!(r.system[0].text.contains("JSON Schema") && r.system[0].text.contains("\"x\""));
        assert_eq!((r.effort.as_deref(), r.json_schema.is_some(), r.max_output_tokens), (Some("max"), true, 393_216));
        assert_eq!(r.messages[0].text(), "问题\n\n材料");
        let none = request(&flash, "s", &[], &Value::Null);
        assert!(none.json_schema.is_none() && !none.system[0].text.contains("Schema"));
    }
}
