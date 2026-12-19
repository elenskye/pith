//! Chat Completions（流式 SSE）：DeepSeek、阿里云百炼、阶跃星辰、Kimi、OpenRouter 五家共用，照 Peck 的 `convert/chat.rs` 改的。
//! 1.3.4 以前只有 DeepSeek（`deepseek.rs`），四家的写法差在几处（2026-12-01 对着各家文档核的）：
//!
//! | | DeepSeek | 阿里云（北京） | 阶跃（中国站） | OpenRouter |
//! | --- | --- | --- | --- | --- |
//! | 思考开关 | `thinking: {type}` | `enable_thinking` | 关不掉 | `reasoning: {effort: none}` |
//! | 强度 | `reasoning_effort` | `reasoning_effort` | `reasoning_effort` | `reasoning: {effort}` |
//! | 思考回来在 | `reasoning_content` | `reasoning_content` | `reasoning_content`（`reasoning_format: deepseek-style`） | `reasoning` + `reasoning_details` |
//! | 调工具时放回 | `reasoning_content` | `reasoning_content`（qwen4-max 必须） | `reasoning_content` | `reasoning_details` 原样 |
//! | 输出上限 | `max_tokens` | `max_completion_tokens` | `max_tokens` | `max_tokens` |（Kimi 和阿里云一样）
//! | 缓存命中 | `prompt_cache_hit_tokens` | `prompt_tokens_details.cached_tokens` | `cached_tokens`（两处都可能） | `prompt_tokens_details.cached_tokens` |
//!
//! - Kimi（中国站 api.moonshot.cn）和 DeepSeek 一样用 `reasoning_content`、必须放回；K3 系列思考关不掉、不收 `thinking` 参数，
//!   强度 `reasoning_effort` 只有 low / high / max；输出上限写 `max_completion_tokens`；函数定义默认 `strict: true`（按它自己的
//!   Schema 方言查），Pith 写 `strict: false`。
//! - 缓存都是自动的（阿里云的显式缓存没用）；OpenRouter 在 `usage.cost` 里报这一次的钱（美元），有就照它记账。
//! - 阶跃只认 `tool_choice: auto`：收尾那一轮（不许调工具）不带工具定义。
//! - 页图（能看图的模型）：工具结果是文字，图放在紧跟着的一条用户消息里（`image_url`，base64）。
//! - 要 JSON 的旧流程（`json_schema`）只靠提示词约束，读回来由调用方解析、核对。

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::catalog::{ModelSpec, Thinking};
use super::{Delta, Message, Opaque, Origin, Part, Provider, Reply, Request, Role, Stop, Tokens, WireStream, parse_tool_input, system_text};

pub fn url(p: Provider) -> &'static str {
    match p {
        Provider::Aliyun => "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions",
        Provider::Stepfun => "https://api.stepfun.com/v1/chat/completions",
        Provider::Kimi => "https://api.moonshot.cn/v1/chat/completions",
        Provider::Openrouter => "https://openrouter.ai/api/v1/chat/completions",
        _ => "https://api.deepseek.com/chat/completions",
    }
}

pub fn encode(req: &Request, spec: &ModelSpec, origin: &Origin) -> Value {
    let p = spec.provider;
    let mut messages = Vec::new();
    let system = system_text(req);
    if !system.is_empty() {
        messages.push(json!({ "role": "system", "content": system }));
    }
    for m in &req.messages {
        match m.role {
            Role::User => user_messages(m, &mut messages),
            Role::Assistant => messages.push(assistant_message(m, origin)),
        }
    }
    let mut body = json!({ "model": spec.api_model, "messages": messages, "stream": true });
    // OpenRouter 一直带用量（include_usage 是不起作用的旧参数）
    if p != Provider::Openrouter {
        body["stream_options"] = json!({ "include_usage": true });
    }
    let max_key = if matches!(p, Provider::Aliyun | Provider::Kimi) { "max_completion_tokens" } else { "max_tokens" };
    body[max_key] = json!(req.max_output_tokens);
    let tools_now = !req.tools.is_empty() && !(req.no_tools && p == Provider::Stepfun);
    if tools_now {
        body["tools"] = Value::Array(
            req.tools
                .iter()
                .map(|t| {
                    let mut f = json!({ "name": t.name, "description": t.description, "parameters": t.input_schema });
                    if p == Provider::Kimi {
                        f["strict"] = json!(false);
                    }
                    json!({ "type": "function", "function": f })
                })
                .collect(),
        );
        if req.no_tools {
            body["tool_choice"] = json!("none");
        }
    }
    match p {
        Provider::Aliyun => {
            if spec.thinking == Thinking::Switch {
                body["enable_thinking"] = json!(req.effort.is_some());
            }
            if let Some(e) = &req.effort {
                body["reasoning_effort"] = json!(e);
            }
        }
        Provider::Stepfun => {
            body["reasoning_format"] = json!("deepseek-style");
            if let Some(e) = &req.effort {
                body["reasoning_effort"] = json!(e);
            }
        }
        // K3 系列思考关不掉，不收 thinking 参数
        Provider::Kimi => {
            if let Some(e) = &req.effort {
                body["reasoning_effort"] = json!(e);
            }
        }
        Provider::Openrouter => match (&req.effort, spec.thinking) {
            (Some(e), _) => body["reasoning"] = json!({ "effort": e }),
            (None, Thinking::Switch) => body["reasoning"] = json!({ "effort": "none" }),
            _ => {}
        },
        _ => match &req.effort {
            Some(e) => {
                body["thinking"] = json!({ "type": "enabled" });
                body["reasoning_effort"] = json!(e);
            }
            None if spec.thinking != Thinking::Never => body["thinking"] = json!({ "type": "disabled" }),
            None => {}
        },
    }
    body
}

fn user_messages(m: &Message, messages: &mut Vec<Value>) {
    let attached = m.parts.iter().any(|p| matches!(p, Part::Image { .. }));
    let mut content = Vec::new();
    let mut texts = Vec::new();
    let mut pics: Vec<Value> = Vec::new();
    for part in &m.parts {
        match part {
            // 页图只给能看图的模型（看不了的在这之前就去掉了，`images::strip`）
            Part::ToolResult { call_id, output, images, .. } => {
                messages.push(json!({ "role": "tool", "tool_call_id": call_id, "content": output }));
                for i in images {
                    if let Some(d) = i.base64() {
                        pics.push(json!({ "type": "text", "text": format!("（{}的页图）", i.label) }));
                        pics.push(json!({ "type": "image_url", "image_url": { "url": format!("data:{};base64,{d}", i.media_type) } }));
                    }
                }
            }
            Part::Image { image } => {
                if let Some(d) = image.base64() {
                    content.push(json!({"type": "text", "text": format!("（{}）", image.label)}));
                    content.push(json!({"type": "image_url", "image_url": {"url": format!("data:{};base64,{d}", image.media_type)}}));
                }
            }
            Part::Text { text } if attached && !text.is_empty() => content.push(json!({"type": "text", "text": text})),
            Part::Text { text } if !text.is_empty() => texts.push(text.as_str()),
            _ => {}
        }
    }
    if !pics.is_empty() {
        messages.push(json!({ "role": "user", "content": pics }));
    }
    if !content.is_empty() {
        messages.push(json!({"role": "user", "content": content}));
    }
    if !texts.is_empty() {
        messages.push(json!({ "role": "user", "content": texts.join("\n\n") }));
    }
}

fn assistant_message(m: &Message, origin: &Origin) -> Value {
    let (mut text, mut reasoning, mut details, mut calls) = (String::new(), String::new(), Vec::new(), Vec::new());
    for part in &m.parts {
        match part {
            Part::Text { text: t } => text.push_str(t),
            Part::Reasoning { text: t, opaque } => {
                let Some(data) = opaque.as_ref().and_then(|o| o.for_origin(origin)) else { continue };
                match data["details"].as_array() {
                    Some(d) => details.extend(d.iter().cloned()),
                    None => reasoning.push_str(t),
                }
            }
            Part::ToolCall { call_id, name, input, .. } => calls.push(json!({ "id": call_id, "type": "function", "function": { "name": name, "arguments": input.to_string() } })),
            _ => {}
        }
    }
    let mut out = json!({ "role": "assistant", "content": text });
    if !reasoning.is_empty() {
        out["reasoning_content"] = json!(reasoning);
    }
    if !details.is_empty() {
        out["reasoning_details"] = Value::Array(details);
    }
    if !calls.is_empty() {
        out["tool_calls"] = Value::Array(calls);
    }
    out
}

struct Call {
    id: String,
    name: String,
    arguments: String,
    announced: bool,
}

pub struct ChatStream {
    origin: Origin,
    text: String,
    reasoning: String,
    /// OpenRouter 的 `reasoning_details`：按 index 拼好，原样放回
    details: BTreeMap<u64, Value>,
    calls: BTreeMap<u64, Call>,
    tokens: Tokens,
    cost: Option<f64>,
    finish: Option<String>,
    model: Option<String>,
    request_id: Option<String>,
    error: Option<String>,
    chars: usize,
}

impl ChatStream {
    pub fn new(origin: Origin, request_id: Option<String>) -> Self {
        ChatStream { origin, text: String::new(), reasoning: String::new(), details: BTreeMap::new(), calls: BTreeMap::new(), tokens: Tokens::default(), cost: None, finish: None, model: None, request_id, error: None, chars: 0 }
    }

    fn usage(&mut self, u: &Value) {
        let n = |v: &Value| v.as_u64().unwrap_or(0);
        let d = &u["prompt_tokens_details"];
        // 命中：DeepSeek 的 prompt_cache_hit_tokens；阿里云、OpenRouter 的 prompt_tokens_details.cached_tokens；阶跃两处都可能
        let hit = [&u["prompt_cache_hit_tokens"], &d["cached_tokens"], &u["cached_tokens"]].into_iter().map(n).max().unwrap_or(0);
        // 缓存写：OpenRouter 的 cache_write_tokens、阿里云显式缓存的 cache_creation_input_tokens（一样的数，不加）
        let written = n(&d["cache_write_tokens"]).max(n(&d["cache_creation_input_tokens"]));
        let input = u["prompt_cache_miss_tokens"].as_u64().unwrap_or_else(|| n(&u["prompt_tokens"]).saturating_sub(hit + written));
        self.tokens = Tokens { input, output: n(&u["completion_tokens"]), cache_read: hit, cache_write: written };
        if let Some(c) = u["cost"].as_f64() {
            self.cost = Some(c);
        }
    }
}

impl WireStream for ChatStream {
    fn feed(&mut self, data: &Value) -> Vec<Delta> {
        let who = self.origin.provider.label();
        if let Some(e) = data.get("error").filter(|e| !e.is_null()) {
            let m = e["message"].as_str().or_else(|| e.as_str()).unwrap_or("");
            self.error = Some(format!("{who} 在回答中途报错：{}", super::short(m, 160)));
            return vec![];
        }
        if let Some(m) = data["model"].as_str() {
            self.model = Some(m.into());
        }
        if let Some(id) = data["id"].as_str().filter(|_| self.request_id.is_none()) {
            self.request_id = Some(id.into());
        }
        if data["usage"].is_object() {
            self.usage(&data["usage"]);
        }
        let mut out = Vec::new();
        for choice in data["choices"].as_array().into_iter().flatten() {
            // Kimi（月之暗面）流式的用量放在最后一块的 choices[0].usage 里（1.3.5 审查：以前只读顶层，Kimi 每次都记成 0）
            if choice["usage"].is_object() {
                self.usage(&choice["usage"]);
            }
            let d = &choice["delta"];
            let thought = d["reasoning_content"].as_str().filter(|t| !t.is_empty()).or_else(|| d["reasoning"].as_str().filter(|t| !t.is_empty()));
            if let Some(t) = thought {
                self.reasoning.push_str(t);
                self.chars += t.chars().count();
                out.push(Delta::Reasoning(t.into()));
            }
            for (n, r) in d["reasoning_details"].as_array().into_iter().flatten().enumerate() {
                let index = r["index"].as_u64().unwrap_or(n as u64);
                let slot = self.details.entry(index).or_insert_with(|| json!({}));
                for (k, v) in r.as_object().into_iter().flatten() {
                    match (k.as_str(), v.as_str(), slot[k.as_str()].as_str()) {
                        // 文字、摘要一段段接着；别的（type、id、format、signature、data）取最新的
                        ("text" | "summary", Some(more), Some(had)) => slot[k.as_str()] = json!(format!("{had}{more}")),
                        _ => slot[k.as_str()] = v.clone(),
                    }
                }
            }
            if let Some(t) = d["content"].as_str().filter(|t| !t.is_empty()) {
                self.text.push_str(t);
                self.chars += t.chars().count();
                out.push(Delta::Text(t.into()));
            }
            for (n, call) in d["tool_calls"].as_array().into_iter().flatten().enumerate() {
                let index = call["index"].as_u64().unwrap_or(n as u64);
                let entry = self.calls.entry(index).or_insert_with(|| Call { id: String::new(), name: String::new(), arguments: String::new(), announced: false });
                if let Some(id) = call["id"].as_str().filter(|s| !s.is_empty()) {
                    entry.id = id.into();
                }
                if let Some(name) = call["function"]["name"].as_str() {
                    // 阿里云只在第一块给名字；有的家每块都重复一遍整个名字
                    if !entry.name.ends_with(name) || entry.name.is_empty() {
                        entry.name.push_str(name);
                    }
                }
                if let Some(args) = call["function"]["arguments"].as_str() {
                    self.chars += args.chars().count();
                    entry.arguments.push_str(args);
                }
                if !entry.announced && !entry.id.is_empty() && !entry.name.is_empty() {
                    entry.announced = true;
                    out.push(Delta::ToolCall { call_id: entry.id.clone(), name: entry.name.clone() });
                }
            }
            if let Some(f) = choice["finish_reason"].as_str() {
                if f == "error" {
                    self.error = Some(format!("{who} 在回答中途报错。"));
                }
                self.finish = Some(f.into());
            }
        }
        out
    }

    /// Chat Completions 以 `data: [DONE]` 收尾（`http` 认得它），用量在最后一块，所以这里不提前结束
    fn done(&self) -> bool {
        self.error.is_some()
    }

    fn chars(&self) -> usize {
        self.chars
    }

    fn finish(self: Box<Self>) -> Result<Reply, String> {
        let this = *self;
        if let Some(e) = this.error {
            return Err(e);
        }
        let Some(finish) = this.finish else { return Err("回答没有收完就断开了。".into()) };
        let mut parts = Vec::new();
        if !this.reasoning.is_empty() || !this.details.is_empty() {
            let data = if this.details.is_empty() { json!({ "type": "reasoning_content" }) } else { json!({ "type": "reasoning_details", "details": this.details.into_values().collect::<Vec<_>>() }) };
            parts.push(Part::Reasoning { text: this.reasoning, opaque: Some(Opaque { origin: this.origin.clone(), data }) });
        }
        if !this.text.is_empty() {
            parts.push(Part::Text { text: this.text });
        }
        for call in this.calls.into_values() {
            if call.id.is_empty() || call.name.is_empty() {
                return Err("工具调用的数据不完整，没执行。".into());
            }
            parts.push(Part::ToolCall { call_id: call.id, name: call.name, input: parse_tool_input(&call.arguments), signature: None });
        }
        let stop = match finish.as_str() {
            "stop" => Stop::EndTurn,
            "tool_calls" | "function_call" => Stop::ToolUse,
            "length" => Stop::MaxTokens,
            "content_filter" => Stop::Refusal,
            other => Stop::Other(other.into()),
        };
        let refusal = (stop == Stop::Refusal).then(|| "内容被过滤".to_string());
        let model = this.model.unwrap_or_else(|| this.origin.model.clone());
        Ok(Reply { message: Message { role: Role::Assistant, parts }, stop, tokens: this.tokens, model, request_id: this.request_id, refusal, cost_usd: this.cost })
    }
}

/// 去哪里填密钥、充值
fn console(p: Provider) -> &'static str {
    match p {
        Provider::Aliyun => "bailian.console.aliyun.com",
        Provider::Stepfun => "platform.stepfun.com",
        Provider::Kimi => "platform.moonshot.cn",
        Provider::Openrouter => "openrouter.ai",
        _ => "platform.deepseek.com",
    }
}

pub fn error_message(p: Provider, status: u16, body: &Value) -> String {
    let who = p.label();
    let raw = body.pointer("/error/message").and_then(Value::as_str).unwrap_or("");
    let code = body.pointer("/error/code").map(|c| c.as_str().map(str::to_string).unwrap_or_else(|| c.to_string())).unwrap_or_default();
    let detail = if raw.is_empty() { String::new() } else { format!("（{}）", super::short(raw, 200)) };
    match status {
        401 if p == Provider::Aliyun => "阿里云百炼的 API 密钥不对或已失效。Pith 走北京（中国站），要用北京地域的密钥。到「设置 › API 接口」重新填写。".into(),
        401 => format!("{who} 的 API 密钥不对或已失效。到「设置 › API 接口」重新填写。"),
        402 => format!("{who} 账户余额不足。到 {} 充值后再试。", console(p)),
        403 if code.contains("Arrearage") => "阿里云账户欠费了。到阿里云控制台处理后再试。".into(),
        400 if code.contains("DataInspection") => "内容没通过阿里云的内容审核，这次没有回答。".into(),
        451 => "内容没通过阶跃星辰的内容审核，这次没有回答。".into(),
        429 if code.contains("insufficient_quota") || code.contains("AllocationQuota") => format!("{who} 的额度用完了{detail}。"),
        429 => "调用太频繁，被限流了。等一两分钟再试。".into(),
        404 => format!("{who} 上找不到这个模型{detail}。到「设置 › 模型预设」核对接口里的名字。"),
        s if s >= 500 => format!("{who} 的服务出错（{s}）。等一会儿再试。"),
        _ => format!("请求没有被接受{detail}。"),
    }
}
