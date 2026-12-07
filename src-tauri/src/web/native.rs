//! 1.3.4 新加的四家自带搜索（`decisions/0051`，站主定：每个接口先用自己的原生搜索）。和以前三家（Claude 网页搜索、
//! OpenAI 网页搜索、Google 搜索）一样：一次便宜的调用，交回标题和网址，不让主模型自己搜。
//!
//! - Meta、阿里云百炼：Responses 的 `web_search` 工具（`tool_choice` 只用 `auto`：两家都不认 `required`）；网址从 `url_citation`
//!   注释和 `web_search_call.action.sources` 里取（`concept::responses::parse_output`）。每次搜索另收钱：Meta $2.5 / 千次，
//!   阿里云（北京）约 ¥4 / 千次。
//! - 阶跃星辰：单独的搜索接口 `POST /v1/search`（step-5 不认对话里的 `web_search` 工具），一次 ¥0.04，不经模型。
//! - Kimi（中国站）：单独的搜索接口 `POST /v1/tools/search_pro`（`text_query`、`limit`，结果在 `search_results`），一次 ¥0.015，
//!   有结果才收钱；以前的 `$web_search` 已经下线。
//! - OpenRouter：Chat Completions 带 `plugins: [{id: "web"}]`，网址在 `message.annotations` 的 `url_citation` 里；
//!   钱照它在 `usage.cost` 里报的记（搜索费算在里面）。
//! - 发之前照样按最坏情况查月上限；记进账本（对话里是 `chat_web`）。报错里不带密钥。

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use research_engine::model::Hit;
use research_engine::ports::{ErrorKind, PortError, Search, SearchReply, Usage};
use serde_json::{Value, json};

use crate::agent::usage::{self, Tokens};
use crate::gateway::Provider;
use crate::gateway::catalog::{self, Pick};
use crate::gateway::port_meter::{self as meter, Meter};

const PURPOSE: &str = "research_search";
/// 搜一次按这么多 token 的输入估最坏情况（搜到的内容算输入）
const SEARCH_INPUT: u64 = 20_000;
const SEARCH_OUTPUT: u32 = 2_000;

/// 每次搜索另收的钱（美元）：Meta $2.5 / 千次；阿里云北京约 ¥4 / 千次；阶跃 ¥0.04 / 次
fn per_search_usd(p: Provider) -> f64 {
    match p {
        Provider::Meta => 0.0025,
        Provider::Aliyun => 0.004 / catalog::cny_per_usd(),
        Provider::Stepfun => 0.04 / catalog::cny_per_usd(),
        Provider::Kimi => 0.015 / catalog::cny_per_usd(),
        _ => 0.0,
    }
}

fn agent() -> ureq::Agent {
    meter::agent(Duration::from_secs(300))
}

/// 发一次（含重试），读回整份 JSON
fn post(url: &str, key: &str, body: &Value, who: &str, cancel: &AtomicBool) -> Result<Value, PortError> {
    let auth = format!("Bearer {key}");
    let agent = agent();
    let mut attempt = 0;
    let mut resp = loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(PortError::new(ErrorKind::Cancelled, "已停止，没有产生费用。"));
        }
        let mut resp = meter::post_json(&agent, url, &[("authorization", &auth), ("accept", "application/json")], body, who)?;
        let status = resp.status().as_u16();
        if status == 200 {
            break resp;
        }
        let wait = meter::retry_after(&resp);
        let v = meter::error_body(&mut resp);
        let message = v.pointer("/error/message").and_then(Value::as_str).unwrap_or("");
        if meter::retryable(status) && attempt < meter::WAITS.len() {
            meter::wait(wait.unwrap_or(meter::WAITS[attempt]), cancel)?;
            attempt += 1;
            continue;
        }
        let fatal = matches!(status, 401..=403);
        let why = match status {
            401 => format!("{who} 的密钥不对或已失效"),
            402 => format!("{who} 账户余额不足"),
            429 => "调用太频繁，被限流了".into(),
            _ => format!("{who} 的搜索没有成功（{status}）{}", meter::detail(message)),
        };
        return Err(PortError::new(if fatal { ErrorKind::Fatal } else { ErrorKind::Failed }, format!("{why}。这次没有产生费用。")));
    };
    let mut text = String::new();
    resp.body_mut().as_reader().take(8 * 1024 * 1024).read_to_string(&mut text).map_err(|e| PortError::new(ErrorKind::Failed, format!("接收搜索结果时连接断了：{e}。")))?;
    serde_json::from_str(&text).map_err(|_| PortError::new(ErrorKind::Failed, format!("{who} 的搜索回了读不懂的东西。")))
}

fn dedup(mut hits: Vec<Hit>, max: usize) -> Vec<Hit> {
    let mut out: Vec<Hit> = Vec::new();
    for h in hits.drain(..) {
        if !h.url.is_empty() && !out.iter().any(|x| x.url == h.url) {
            out.push(h);
        }
    }
    out.truncate(max);
    out
}

#[allow(clippy::too_many_arguments)]
fn record(m: &Meter, provider: Provider, model: &str, tokens: Tokens, searches: u64, cost: f64, query: &str, request_id: Option<String>) -> Result<(), PortError> {
    m.record(m.call(PURPOSE, provider.id(), usage::KIND_SEARCH, model, tokens, searches, cost, false, Some(format!("搜索「{query}」")), request_id))
}

fn reply(hits: Vec<Hit>, tokens: &Tokens, searches: u64, cost: f64) -> SearchReply {
    SearchReply { hits, usage: Usage { input_tokens: tokens.input + tokens.cache_read, output_tokens: tokens.output, searches, cost_usd: cost } }
}

/// 最浅的一档思考（`none` 不算）
fn lightest(pick: &Pick) -> Option<&'static str> {
    pick.effort.and(pick.model.efforts.iter().find(|e| **e != "none").copied())
}

// ---------- Meta、阿里云：Responses 的 web_search ----------

pub struct ResponsesSearch {
    pub pick: Pick,
    pub key: String,
    pub meter: Arc<Meter>,
}

impl ResponsesSearch {
    fn url(&self) -> &'static str {
        match self.pick.model.provider {
            Provider::Aliyun => "https://dashscope.aliyuncs.com/compatible-mode/v1/responses",
            _ => "https://api.meta.ai/v1/responses",
        }
    }

    pub fn body(&self, query: &str, max_results: usize) -> Value {
        let mut b = json!({
            "model": self.pick.model.api_model,
            "instructions": "You are a search helper. Use the web_search tool once, then list the most relevant sources (title and URL) for the query. Do not answer the question itself.",
            "input": [ { "role": "user", "content": [ { "type": "input_text", "text": format!("Query: {query}\nList up to {max_results} sources.") } ] } ],
            "tools": [ { "type": "web_search" } ],
            "tool_choice": "auto",
            "store": false,
            "max_output_tokens": SEARCH_OUTPUT,
        });
        if let Some(e) = lightest(&self.pick) {
            b["reasoning"] = json!({ "effort": e });
        }
        b
    }
}

impl Search for ResponsesSearch {
    fn engine(&self) -> String {
        format!("{}_web_search", self.pick.model.provider.id())
    }

    fn search(&self, query: &str, max_results: usize, cancel: &AtomicBool) -> Result<SearchReply, PortError> {
        let spec = self.pick.model;
        let fee = per_search_usd(spec.provider);
        self.meter.check(catalog::worst_usd(&spec.price, SEARCH_INPUT, SEARCH_OUTPUT) + fee, "这次网页搜索")?;
        let v = post(self.url(), &self.key, &self.body(query, max_results), spec.provider.label(), cancel)?;
        let get = |p: &str| v.pointer(p).and_then(Value::as_u64).unwrap_or(0);
        let cached = get("/usage/input_tokens_details/cached_tokens");
        let tokens = Tokens { input: get("/usage/input_tokens").saturating_sub(cached), output: get("/usage/output_tokens"), cache_read: cached, cache_write: 0 };
        let parsed = crate::concept::responses::parse_output(&v);
        let searches = parsed.searches.max(1);
        let cost = spec.price.usd(&tokens) + searches as f64 * fee;
        record(&self.meter, spec.provider, v["model"].as_str().unwrap_or(spec.api_model), tokens, searches, cost, query, v["id"].as_str().map(str::to_string))?;
        Ok(reply(dedup(parsed.citations, max_results), &tokens, searches, cost))
    }
}

// ---------- 阶跃星辰：/v1/search ----------

pub struct StepSearch {
    pub key: String,
    pub meter: Arc<Meter>,
}

/// 搜索结果的数组（文档没写清在哪一层：results、data、items 都认）
pub fn step_hits(v: &Value) -> Vec<Hit> {
    let list = ["/results", "/search_results", "/data", "/items", "/data/results", "/data/search_results"].iter().find_map(|p| v.pointer(p).and_then(Value::as_array)).cloned().unwrap_or_default();
    list.iter()
        .map(|r| Hit {
            url: r["url"].as_str().or_else(|| r["link"].as_str()).unwrap_or("").into(),
            title: r["title"].as_str().unwrap_or("").into(),
            snippet: r["snippet"].as_str().or_else(|| r["content"].as_str()).or_else(|| r["summary"].as_str()).unwrap_or("").chars().take(400).collect(),
            published: r["published_date"].as_str().or_else(|| r["date"].as_str()).map(str::to_string),
        })
        .collect()
}

impl Search for StepSearch {
    fn engine(&self) -> String {
        "stepfun_search".into()
    }

    fn search(&self, query: &str, max_results: usize, cancel: &AtomicBool) -> Result<SearchReply, PortError> {
        let fee = per_search_usd(Provider::Stepfun);
        self.meter.check(fee, "这次网页搜索")?;
        let v = post("https://api.stepfun.com/v1/search", &self.key, &json!({ "query": query, "n": max_results.clamp(1, 20) }), "阶跃星辰", cancel)?;
        let tokens = Tokens::default();
        record(&self.meter, Provider::Stepfun, "step-search", tokens, 1, fee, query, v["id"].as_str().map(str::to_string))?;
        Ok(reply(dedup(step_hits(&v), max_results), &tokens, 1, fee))
    }
}

// ---------- Kimi：/v1/tools/search_pro ----------

pub struct KimiSearch {
    pub key: String,
    pub meter: Arc<Meter>,
}

impl Search for KimiSearch {
    fn engine(&self) -> String {
        "kimi_search".into()
    }

    fn search(&self, query: &str, max_results: usize, cancel: &AtomicBool) -> Result<SearchReply, PortError> {
        let fee = per_search_usd(Provider::Kimi);
        self.meter.check(fee, "这次网页搜索")?;
        let v = post("https://api.moonshot.cn/v1/tools/search_pro", &self.key, &json!({ "text_query": query, "limit": max_results.clamp(1, 20) }), "Kimi", cancel)?;
        let hits = step_hits(&v);
        // 没有结果不收钱
        let cost = if hits.is_empty() { 0.0 } else { fee };
        let tokens = Tokens::default();
        record(&self.meter, Provider::Kimi, "search_pro", tokens, 1, cost, query, v["id"].as_str().map(str::to_string))?;
        Ok(reply(dedup(hits, max_results), &tokens, 1, cost))
    }
}

// ---------- OpenRouter：web 插件 ----------

pub struct OpenRouterSearch {
    pub pick: Pick,
    pub key: String,
    pub meter: Arc<Meter>,
}

/// 正文里列的网址（模型照「列出来源」写成一行一条、没挂 `url_citation` 时）：一行里的第一个网址，前面的字当标题
pub fn listed_hits(text: &str) -> Vec<Hit> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(at) = line.find("https://").or_else(|| line.find("http://")) else { continue };
        let url: String = line[at..].chars().take_while(|c| !c.is_whitespace() && !matches!(c, ')' | ']' | '>' | '"' | '\'' | '，' | '。')).collect();
        let url = url.trim_end_matches(['.', ',', ';']).to_string();
        let title = line[..at].trim().trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '*' | ' ' | '#')).replace("**", "");
        let title = title.trim().trim_end_matches(['—', '-', ':', '：', '(', '[', ']', ' ']).trim().trim_start_matches('[').to_string();
        if url.len() > 12 {
            out.push(Hit { url, title, snippet: String::new(), published: None });
        }
    }
    out
}

/// `message.annotations` 里的 `url_citation`；没有就读正文里列的网址
pub fn openrouter_hits(v: &Value) -> Vec<Hit> {
    let cited = openrouter_cited(v);
    if !cited.is_empty() {
        return cited;
    }
    listed_hits(v.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or(""))
}

fn openrouter_cited(v: &Value) -> Vec<Hit> {
    v.pointer("/choices/0/message/annotations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|a| a["type"] == "url_citation")
        .map(|a| {
            let c = if a["url_citation"].is_object() { &a["url_citation"] } else { a };
            Hit { url: c["url"].as_str().unwrap_or("").into(), title: c["title"].as_str().unwrap_or("").into(), snippet: c["content"].as_str().unwrap_or("").chars().take(400).collect(), published: None }
        })
        .collect()
}

impl OpenRouterSearch {
    pub fn body(&self, query: &str, max_results: usize) -> Value {
        let mut b = json!({
            "model": self.pick.model.api_model,
            "messages": [
                { "role": "system", "content": "You are a search helper. List the most relevant sources (title and URL) for the query. Do not answer the question itself." },
                { "role": "user", "content": format!("Query: {query}\nList up to {max_results} sources.") },
            ],
            "plugins": [ { "id": "web", "max_results": max_results.clamp(1, 10) } ],
            "max_tokens": SEARCH_OUTPUT,
        });
        if let Some(e) = lightest(&self.pick) {
            b["reasoning"] = json!({ "effort": e });
        }
        b
    }
}

impl Search for OpenRouterSearch {
    fn engine(&self) -> String {
        "openrouter_web_search".into()
    }

    fn search(&self, query: &str, max_results: usize, cancel: &AtomicBool) -> Result<SearchReply, PortError> {
        let spec = self.pick.model;
        // Exa 一次最多约 $0.007（10 条以内）
        self.meter.check(catalog::worst_usd(&spec.price, SEARCH_INPUT, SEARCH_OUTPUT) + 0.02, "这次网页搜索")?;
        let v = post("https://openrouter.ai/api/v1/chat/completions", &self.key, &self.body(query, max_results), "OpenRouter", cancel)?;
        let get = |p: &str| v.pointer(p).and_then(Value::as_u64).unwrap_or(0);
        let cached = get("/usage/prompt_tokens_details/cached_tokens");
        let tokens = Tokens { input: get("/usage/prompt_tokens").saturating_sub(cached), output: get("/usage/completion_tokens"), cache_read: cached, cache_write: 0 };
        let cost = v.pointer("/usage/cost").and_then(Value::as_f64).unwrap_or_else(|| spec.price.usd(&tokens) + 0.007);
        record(&self.meter, Provider::Openrouter, v["model"].as_str().unwrap_or(spec.api_model), tokens, 1, cost, query, v["id"].as_str().map(str::to_string))?;
        Ok(reply(dedup(openrouter_hits(&v), max_results), &tokens, 1, cost))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_come_out_of_each_shape() {
        let step = json!({ "results": [ { "title": "A", "url": "https://a.example/1", "snippet": "x" }, { "title": "A again", "url": "https://a.example/1" } ] });
        assert_eq!(dedup(step_hits(&step), 5).len(), 1);
        let step2 = json!({ "data": [ { "title": "B", "link": "https://b.example", "content": "y" } ] });
        assert_eq!(step_hits(&step2)[0].url, "https://b.example");
        let or = json!({ "choices": [ { "message": { "content": "…", "annotations": [ { "type": "url_citation", "url_citation": { "url": "https://c.example", "title": "C", "content": "z" } } ] } } ] });
        assert_eq!((openrouter_hits(&or)[0].url.as_str(), openrouter_hits(&or)[0].title.as_str()), ("https://c.example", "C"));
        // 没挂引用：读正文里一行一条的网址
        let listed = json!({ "choices": [ { "message": { "content": "我列几条：\n\n1. **The Wealth of Nations - Wikipedia** — https://en.wikipedia.org/wiki/The_Wealth_of_Nations\n2. [NYPL](https://www.nypl.org/item/3559).\n没有网址的一行" } } ] });
        let h = openrouter_hits(&listed);
        assert_eq!(h.iter().map(|x| (x.url.as_str(), x.title.as_str())).collect::<Vec<_>>(), [("https://en.wikipedia.org/wiki/The_Wealth_of_Nations", "The Wealth of Nations - Wikipedia"), ("https://www.nypl.org/item/3559", "NYPL")]);
    }

    /// 1.3.4 真实验收：阿里云（北京）的 Responses 网页搜索、OpenRouter 的 web 插件各搜一次（Meta、阶跃、Kimi 没有密钥，没测）
    /// `PITH_API_KEY_FILE=… cargo test --lib -- --ignored live_native_search --nocapture`
    #[test]
    #[ignore]
    fn live_native_search() {
        use crate::agent::secret::ApiKey;
        let keys = std::fs::read_to_string(std::env::var("PITH_API_KEY_FILE").expect("要设 PITH_API_KEY_FILE")).unwrap();
        let dir = crate::db::tests::temp_dir("native-search-live");
        let meter = Arc::new(Meter::new(&dir, 30.0, Default::default()));
        let cancel = AtomicBool::new(false);
        let mut searches: Vec<Box<dyn Search>> = Vec::new();
        if let Some(k) = ApiKey::Aliyun.find_in(&keys) {
            searches.push(Box::new(ResponsesSearch { pick: catalog::model("aliyun/qwen4-max").unwrap().settle(false, None), key: k, meter: meter.clone() }));
        }
        if let Some(k) = ApiKey::Openrouter.find_in(&keys) {
            let def = catalog::ModelDef { provider: Provider::Openrouter, api_model: "meta/muse-ember".into(), ..catalog::recommended().remove(0) };
            let spec: &'static catalog::ModelSpec = Box::leak(Box::new(catalog::make(&def, catalog::CNY_PER_USD)));
            searches.push(Box::new(OpenRouterSearch { pick: spec.settle(true, Some("minimal")), key: k, meter: meter.clone() }));
        }
        let mut failed = Vec::new();
        for s in &searches {
            match s.search("Adam Smith Wealth of Nations first edition 1776 publisher", 5, &cancel) {
                Ok(r) => {
                    println!("{}：{} 条，${:.4}；{:?}", s.engine(), r.hits.len(), r.usage.cost_usd, r.hits.iter().take(3).map(|h| &h.url).collect::<Vec<_>>());
                    if r.hits.is_empty() {
                        failed.push(s.engine());
                    }
                }
                Err(e) => {
                    println!("{}：没成：{}", s.engine(), e.message);
                    failed.push(s.engine());
                }
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }

    #[test]
    fn search_bodies_use_auto_and_the_lightest_effort() {
        let dir = crate::db::tests::temp_dir("native-search");
        let meter = Arc::new(Meter::new(&dir, 30.0, Default::default()));
        let ember = catalog::model("meta/muse-ember-1.0").unwrap().settle(true, Some("max"));
        let b = ResponsesSearch { pick: ember, key: "k".into(), meter: meter.clone() }.body("q", 5);
        assert_eq!((b["tool_choice"].as_str(), b["reasoning"]["effort"].as_str()), (Some("auto"), Some("minimal")));
        let qwen = catalog::model("aliyun/qwen4-max").unwrap().settle(false, None);
        let s = ResponsesSearch { pick: qwen, key: "k".into(), meter };
        assert!(s.body("q", 5).get("reasoning").is_none(), "思考关着的不带强度");
        assert!(s.url().starts_with("https://dashscope.aliyuncs.com/"), "阿里云走北京");
    }
}
