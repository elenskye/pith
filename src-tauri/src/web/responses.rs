//! OpenAI Responses API 的 `web_search` 工具，当成联网搜索（`OpenAiSearch`），和 Meta 的同款接口共用回复的解析（`parse_output`）。
//!
//! - `POST {base}/v1/responses`，不流式；`store: false`（不让 OpenAI 存对话）。
//! - 用量：`usage.input_tokens`（含缓存命中 `input_tokens_details.cached_tokens`）、`usage.output_tokens`（含推理 `output_tokens_details.reasoning_tokens`）。
//! - 单价（2026-11-13）：GPT-6.1 Sol 输入 $2、缓存输入 $0.10、输出 $10（每百万 token）；单次输入超过 272K 时整次按输入 2 倍、输出 1.5 倍；
//!   网页搜索每千次 $10（搜到的内容按输入 token 计）。
//! - 401 / 403 / 404 / 余额不足整个停下；408 / 409 / 429 / 5xx 重试三次；报错里不带密钥。

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use research_engine::model::Hit;
use research_engine::ports::{ErrorKind, PortError, Search, SearchReply};
use serde_json::{Value, json};

use crate::agent::usage::{self, Prices, Tokens};
use crate::gateway::port_meter::{self as meter, Meter};

pub const PROVIDER: &str = "openai";
pub const DEFAULT_BASE: &str = "https://api.openai.com";
pub const DEFAULT_MODEL: &str = "gpt-6.1-sol";
/// 缓存命中的输入（美元 / 百万 token）
pub const SOL_CACHED_INPUT: f64 = 0.10;
/// 单次输入超过这么多 token：整次按输入 2 倍、输出 1.5 倍计
pub const LONG_CONTEXT: u64 = 272_000;
/// OpenAI 网页搜索：每次多少美元（每千次 $10）
pub const WEB_SEARCH_USD: f64 = 0.01;
/// 账本里的用途（v0.4 概念研究起的名字，沿用）
const PURPOSE: &str = "concept_search";

/// 一次调用的费用。`input` 含缓存命中的 `cached`
pub fn cost(prices: &Prices, model: &str, input: u64, cached: u64, output: u64) -> f64 {
    let p = prices.model(model);
    let cached = cached.min(input);
    let cached_price = if model.starts_with(DEFAULT_MODEL) && !prices.models.contains_key(model) { SOL_CACHED_INPUT } else { p.input };
    let (mi, mo) = if input > LONG_CONTEXT { (2.0, 1.5) } else { (1.0, 1.0) };
    (((input - cached) as f64 * p.input + cached as f64 * cached_price) * mi + output as f64 * p.output * mo) / 1e6
}

pub struct Responses {
    agent: ureq::Agent,
    base: String,
    key: String,
    pub model: String,
    meter: Arc<Meter>,
}

pub fn error_message(status: u16, code: &str, message: &str) -> String {
    let detail = meter::detail(message);
    match (status, code) {
        (401, _) => "OpenAI 的 API 密钥不对或已失效。到「设置 › API 接口」重新填写。".into(),
        (429, "insufficient_quota") => "OpenAI 账户余额不足或超过了用量上限。充值后点「继续」。".into(),
        (403, _) => format!("这个 OpenAI 密钥没有权限调用这个模型{detail}。"),
        (404, _) => format!("OpenAI 找不到这个模型或接口{detail}。到「设置 › 模型预设」核对接口里的名字。"),
        (400 | 422, _) => format!("OpenAI 不接受这次请求{detail}。"),
        (429, _) => "OpenAI 说调用太频繁，被限流了。等一会儿再点「继续」。".into(),
        (s, _) if s >= 500 => format!("OpenAI 的服务出错（{s}）。等一会儿再点「继续」。"),
        (s, _) => format!("OpenAI 返回了 {s}{detail}。"),
    }
}

/// 回复里的文字（message 的 output_text 拼起来）、拒答、引用到的网址、网页搜索次数
#[derive(Debug, Default, PartialEq)]
pub struct Parsed {
    pub text: String,
    pub refusal: Option<String>,
    pub citations: Vec<Hit>,
    pub searches: u64,
}

pub fn parse_output(v: &Value) -> Parsed {
    let mut p = Parsed::default();
    for item in v["output"].as_array().into_iter().flatten() {
        match item["type"].as_str().unwrap_or("") {
            "message" => {
                for c in item["content"].as_array().into_iter().flatten() {
                    match c["type"].as_str().unwrap_or("") {
                        "output_text" => {
                            p.text.push_str(c["text"].as_str().unwrap_or(""));
                            for a in c["annotations"].as_array().into_iter().flatten().filter(|a| a["type"] == "url_citation") {
                                if let Some(url) = a["url"].as_str() {
                                    p.citations.push(Hit { url: url.into(), title: a["title"].as_str().unwrap_or("").into(), snippet: String::new(), published: None });
                                }
                            }
                        }
                        "refusal" => p.refusal = Some(c["refusal"].as_str().unwrap_or("").to_string()),
                        _ => {}
                    }
                }
            }
            "web_search_call" => {
                p.searches += 1;
                for s in item.pointer("/action/sources").and_then(Value::as_array).into_iter().flatten() {
                    if let Some(url) = s["url"].as_str() {
                        p.citations.push(Hit { url: url.into(), title: s["title"].as_str().unwrap_or("").into(), snippet: String::new(), published: None });
                    }
                }
            }
            _ => {}
        }
    }
    p
}

impl Responses {
    pub fn new(base: Option<&str>, key: String, model: &str, meter: Arc<Meter>) -> Self {
        let base = base.map(str::trim).filter(|b| !b.is_empty()).unwrap_or(DEFAULT_BASE).trim_end_matches('/').to_string();
        Responses { agent: meter::agent(Duration::from_secs(1200)), base, key, model: model.to_string(), meter }
    }

    fn endpoint(&self) -> String {
        if self.base.ends_with("/responses") { self.base.clone() } else { format!("{}/v1/responses", self.base.trim_end_matches("/v1")) }
    }

    /// 回复说的模型（可能带日期）按设置里的模型计价
    fn priced_model<'a>(&'a self, served: &'a str) -> &'a str {
        if served.starts_with(&self.model) || self.meter.prices.models.contains_key(served) || !self.meter.prices.knows(served) { &self.model } else { served }
    }

    /// 发一次（含重试），读回整份 JSON，记进账本
    fn send(&self, body: &Value, input_estimate: u64, max_output: u64, note: Option<String>, cancel: &AtomicBool) -> Result<(Value, Tokens, f64, u64), PortError> {
        let auth = format!("Bearer {}", self.key);
        let (purpose, kind) = (PURPOSE, usage::KIND_SEARCH);
        let mut attempt = 0;
        let mut resp = loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(PortError::new(ErrorKind::Cancelled, "已停止，没有产生费用。"));
            }
            let mut resp = meter::post_json(&self.agent, &self.endpoint(), &[("authorization", &auth), ("accept", "application/json")], body, "OpenAI")?;
            let status = resp.status().as_u16();
            if status == 200 {
                break resp;
            }
            let wait = meter::retry_after(&resp);
            let v = meter::error_body(&mut resp);
            let code = v.pointer("/error/code").and_then(Value::as_str).unwrap_or("");
            let message = v.pointer("/error/message").and_then(Value::as_str).unwrap_or("");
            if meter::retryable(status) && code != "insufficient_quota" && attempt < meter::WAITS.len() {
                meter::wait(wait.unwrap_or(meter::WAITS[attempt]), cancel)?;
                attempt += 1;
                continue;
            }
            let fatal = matches!(status, 401 | 403 | 404) || code == "insufficient_quota";
            return Err(PortError::new(if fatal { ErrorKind::Fatal } else { ErrorKind::Failed }, format!("{}这次没有产生费用。", error_message(status, code, message))));
        };
        let mut text = String::new();
        if let Err(e) = resp.body_mut().as_reader().take(16 * 1024 * 1024).read_to_string(&mut text) {
            // 读回答时断了：已经算过钱，按估计记
            let t = Tokens { input: input_estimate, output: max_output, cache_read: 0, cache_write: 0 };
            let c = cost(&self.meter.prices, &self.model, input_estimate, 0, max_output);
            let _ = self.meter.record(self.meter.call(purpose, PROVIDER, kind, &self.model, t, 0, c, true, Some("中途出错，按估计记".into()), None));
            return Err(PortError { kind: ErrorKind::Failed, message: format!("接收回答时连接断了：{e}。按估计记进了用量，可以点「继续」重试。"), usage: meter::usage_of(&t, 0, c) });
        }
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let get = |p: &str| v.pointer(p).and_then(Value::as_u64);
        let estimated = get("/usage/input_tokens").is_none();
        let (input, cached, output) = if estimated { (input_estimate, 0, max_output) } else { (get("/usage/input_tokens").unwrap_or(0), get("/usage/input_tokens_details/cached_tokens").unwrap_or(0), get("/usage/output_tokens").unwrap_or(0)) };
        let served = v["model"].as_str().filter(|m| !m.is_empty()).unwrap_or(&self.model).to_string();
        let parsed = parse_output(&v);
        let searches = parsed.searches;
        let c = cost(&self.meter.prices, self.priced_model(&served), input, cached, output) + searches as f64 * WEB_SEARCH_USD;
        // 账本：不是缓存命中的输入记 input，命中的记 cache_read
        let tokens = Tokens { input: input.saturating_sub(cached), output, cache_read: cached.min(input), cache_write: 0 };
        let mut note = note;
        if estimated {
            note = Some("接口没给用量，按估计记".into());
        }
        if let Some(r) = get("/usage/output_tokens_details/reasoning_tokens").filter(|r| *r > 0) {
            note = Some(format!("{}推理 {r} token", note.map(|n| format!("{n}；")).unwrap_or_default()));
        }
        let request_id = v["id"].as_str().map(str::to_string);
        self.meter.record(self.meter.call(purpose, PROVIDER, kind, &served, tokens, searches, c, estimated, note, request_id))?;
        Ok((v, Tokens { input, output, cache_read: cached, cache_write: 0 }, c, searches))
    }
}

/// Responses 的 `web_search` 工具当成专用搜索：让模型搜一次，取它引用和看过的网址
pub struct OpenAiSearch {
    pub model: Responses,
}

impl OpenAiSearch {
    pub fn body(&self, query: &str, max_results: usize) -> Value {
        json!({
            "model": self.model.model,
            "instructions": "You are a search helper. Use the web_search tool once, then list the most relevant sources (title and URL) for the query. Do not answer the question itself.",
            "input": [ { "role": "user", "content": [ { "type": "input_text", "text": format!("Query: {query}\nList up to {max_results} sources.") } ] } ],
            "tools": [ { "type": "web_search" } ],
            "tool_choice": "required",
            "include": ["web_search_call.action.sources"],
            "reasoning": { "effort": "low" },
            "store": false,
            "max_output_tokens": 2000,
        })
    }
}

/// 一次搜索最多花多少（估费用）：搜一次 + 搜到的内容按输入算（按 2 万 token 估）+ 输出写满
pub fn search_worst(prices: &Prices, model: &str) -> f64 {
    WEB_SEARCH_USD + cost(prices, model, 20_000, 0, 2000)
}

impl Search for OpenAiSearch {
    fn engine(&self) -> String {
        "openai_web_search".into()
    }

    fn search(&self, query: &str, max_results: usize, cancel: &AtomicBool) -> Result<SearchReply, PortError> {
        let worst = search_worst(&self.model.meter.prices, &self.model.model);
        self.model.meter.check(worst, "这次网页搜索")?;
        let (v, t, c, searches) = self.model.send(&self.body(query, max_results), 20_000, 2000, Some(format!("搜索「{query}」")), cancel)?;
        let mut hits: Vec<Hit> = Vec::new();
        for h in parse_output(&v).citations {
            if !hits.iter().any(|x| x.url == h.url) {
                hits.push(h);
            }
        }
        hits.truncate(max_results);
        Ok(SearchReply { hits, usage: research_engine::ports::Usage { input_tokens: t.input, output_tokens: t.output, searches: searches.max(1), cost_usd: c } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::usage::Ledger;
    use crate::db::tests::temp_dir;
    use crate::fixtures::server::{FakeServer, Resp};

    const KEY: &str = "sk-proj-TESTKEY0123456789abcdefTESTKEY";

    fn meter(dir: &std::path::Path, budget: f64) -> Arc<Meter> {
        let mut m = Meter::new(dir, budget, Prices::default());
        m.now = || "2026-11-13T10:00:00".into();
        Arc::new(m)
    }

    fn search(base: &str, dir: &std::path::Path, budget: f64) -> OpenAiSearch {
        OpenAiSearch { model: Responses::new(Some(base), KEY.into(), DEFAULT_MODEL, meter(dir, budget)) }
    }

    #[test]
    fn long_context_pricing() {
        let p = Prices::default();
        let normal = cost(&p, "gpt-6.1-sol", 200_000, 0, 10_000);
        assert!((normal - (0.4 + 0.1)).abs() < 1e-9);
        // 超过 272K：整次按输入 2 倍、输出 1.5 倍
        let long = cost(&p, "gpt-6.1-sol", 300_000, 0, 10_000);
        assert!((long - (300_000.0 * 2.0 * 2.0 + 10_000.0 * 10.0 * 1.5) / 1e6).abs() < 1e-9);
        // 缓存命中的输入 $0.10
        let cached = cost(&p, "gpt-6.1-sol", 10_000, 4_000, 2_000);
        assert!((cached - (6_000.0 * 2.0 + 4_000.0 * 0.10 + 2_000.0 * 10.0) / 1e6).abs() < 1e-12);
    }

    #[test]
    fn openai_web_search_tool() {
        let dir = temp_dir("openai-web-search");
        let reply = json!({
            "id": "r", "status": "completed", "model": "gpt-6.1-sol",
            "output": [
                { "type": "web_search_call", "id": "ws_1", "status": "completed", "action": { "type": "search", "query": "q", "sources": [ { "type": "url", "url": "https://example.org/a" } ] } },
                { "type": "message", "content": [ { "type": "output_text", "text": "Sources: a, b", "annotations": [ { "type": "url_citation", "url": "https://example.org/b", "title": "B" }, { "type": "url_citation", "url": "https://example.org/a", "title": "A" } ] } ] }
            ],
            "usage": { "input_tokens": 3000, "output_tokens": 200, "output_tokens_details": { "reasoning_tokens": 50 } }
        })
        .to_string();
        let s = FakeServer::start(move |_| Resp::json(200, &reply));
        let r = search(&s.base, &dir, 30.0).search("division of labour Adam Smith criticism", 3, &AtomicBool::new(false)).unwrap();
        // 搜索看过的网址在前，再是回答里引用的（去重）
        assert_eq!(r.hits.iter().map(|h| h.url.as_str()).collect::<Vec<_>>(), ["https://example.org/a", "https://example.org/b"]);
        assert_eq!(r.usage.searches, 1);
        assert!((r.usage.cost_usd - (0.01 + (3000.0 * 2.0 + 200.0 * 10.0) / 1e6)).abs() < 1e-12);
        let req = &s.requests()[0];
        assert_eq!((req.method.as_str(), req.path.as_str()), ("POST", "/v1/responses"));
        assert_eq!(req.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
        let b = req.json();
        assert_eq!(b["tools"][0]["type"], "web_search");
        assert_eq!(b["store"], false);
        let calls = Ledger::new(&dir).all().unwrap();
        assert_eq!((calls[0].kind.as_str(), calls[0].purpose.as_str(), calls[0].provider.as_str(), calls[0].searches), ("search", "concept_search", "openai", 1));
        assert!(calls[0].note.as_deref().unwrap().contains("推理 50 token"));
    }

    #[test]
    fn failures_are_reported_and_charged_correctly() {
        let dir = temp_dir("openai-web-search-fail");
        let stop = AtomicBool::new(false);
        // 密钥不对：整个停下，报错里没有密钥
        let s = FakeServer::start(|_| Resp::json(401, &json!({ "error": { "message": format!("Incorrect API key provided: {KEY}"), "code": "invalid_api_key" } }).to_string()));
        let e = search(&s.base, &dir, 30.0).search("q", 3, &stop).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Fatal);
        assert!(!e.message.contains("sk-"));
        // 余额不足（429 insufficient_quota）不重试，整个停下
        let s = FakeServer::start(|_| Resp::json(429, r#"{"error":{"message":"quota","code":"insufficient_quota"}}"#));
        let e = search(&s.base, &dir, 30.0).search("q", 3, &stop).unwrap_err();
        assert_eq!((e.kind, s.requests().len()), (ErrorKind::Fatal, 1));
        // 服务出错：重试一次后成功
        let n = std::sync::atomic::AtomicU32::new(0);
        let ok = json!({ "id": "r", "status": "completed", "model": "gpt-6.1-sol", "output": [], "usage": { "input_tokens": 10, "output_tokens": 5 } }).to_string();
        let s = FakeServer::start(move |_| if n.fetch_add(1, Ordering::SeqCst) == 0 { Resp::json(503, "{}").with("retry-after", "0") } else { Resp::json(200, &ok) });
        search(&s.base, &dir, 30.0).search("q", 3, &stop).unwrap();
        assert_eq!(s.requests().len(), 2);
        // 超预算：不发
        let s = FakeServer::start(|_| Resp::json(200, "{}"));
        let e = search(&s.base, &dir, 0.0001).search("q", 3, &stop).unwrap_err();
        assert_eq!((e.kind, s.requests().len()), (ErrorKind::Budget, 0));
    }
}
