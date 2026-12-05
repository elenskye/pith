//! Tavily 搜索（`decisions/0020`）：执行模型没有专用搜索时用它（DeepSeek 就是这样）。
//!
//! 1.3.0 起交给 engine-web 的 `web_search` 工具（`decisions/0044`）：报价、点数、出错、重试、花钱的规矩（一次超过 $0.5、
//! 24 小时合计超过 $5 才问）和记账都在引擎；真花了钱记进共用账本 `engine-web/tavily-ledger.jsonl`（App 名「Pith」），
//! Pith 的用量圈、月上限把那几行算进来（`agent::usage::Ledger`），自己不另记。发之前照旧按月上限查一次。

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use engine_web::engine_core::call::{Approve, Ctx, Files, Keys, Prices, ToolError, Toolkit, Zeroizing};
use engine_web::engine_core::tool::ToolSpec;
use engine_web::tools::Web;
use research_engine::model::Hit;
use research_engine::ports::{ErrorKind, PortError, Search, SearchReply};
use serde_json::{Value, json};

use super::meter::{self, Meter};
use crate::agent::usage::Tokens;
use crate::net;

pub const PROVIDER: &str = "tavily";
/// 引擎照花钱的规矩要先问站主、这一次没搜时，出错里带的这几个字（对话里认它：主对话出花钱卡，子代理「搜」交回「超门槛，没搜」）
pub const ASK_FIRST: &str = "要先问站主才能花";
pub const DEFAULT_BASE: &str = engine_web::tavily::BASE;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Depth {
    #[default]
    Basic,
    Advanced,
}

impl Depth {
    pub fn credits(self) -> u64 {
        match self {
            Depth::Basic => 1,
            Depth::Advanced => 2,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Depth::Basic => "basic",
            Depth::Advanced => "advanced",
        }
    }
}

pub struct Tavily {
    kit: Toolkit<Web>,
    key: Zeroizing<String>,
    pub depth: Depth,
    meter: Arc<Meter>,
    /// 站主在花钱卡上点了「允许」的那一次（2.0.0 第 13 期）：只给那一次调用现造的这一个，不和别的搜索共用
    approved: bool,
}

/// 交给 engine-web 的密钥：只有 Tavily 这一把（没填是 None）
pub(crate) struct TavilyKey<'a>(pub Option<&'a Zeroizing<String>>);

impl Keys for TavilyKey<'_> {
    fn get(&self, name: &str) -> Option<Zeroizing<String>> {
        if name == "tavily" { self.0.cloned() } else { None }
    }
}

/// 搜索不读文件
pub(crate) struct NoFiles;

impl Files for NoFiles {
    fn read(&self, _: &str) -> Result<Vec<u8>, ToolError> {
        Err(ToolError::of("file"))
    }
}

/// 引擎照花钱的规矩要问时：这里不问（先看 `needs_confirm`，要问就不调）
pub(crate) struct Never;

impl Approve for Never {
    fn ask(&self, _: &ToolSpec, _: Option<&engine_web::engine_core::call::Quote>) -> bool {
        false
    }
}

/// 引擎的出错 → 事实调查的出错（密钥、额度是「停下来去改」，别的是「这一次没成」）
fn port_error(e: &ToolError) -> PortError {
    let message = match e.kind.as_str() {
        "auth" => "Tavily 的 API 密钥不对或已失效。到「设置 › API 接口」重新填写。".to_string(),
        "quota" => "Tavily 的额度用完了或超出了套餐的限制。到 app.tavily.com 查看后点「继续」。".to_string(),
        "rate_limited" => "Tavily 说搜索太频繁，被限流了。等一会儿再点「继续」。".to_string(),
        "cancelled" => "已停止，没有产生费用。".to_string(),
        _ => format!("Tavily 没搜成：{}", e.message.trim_end_matches('。')),
    };
    let kind = match e.kind.as_str() {
        "auth" | "quota" => ErrorKind::Fatal,
        "cancelled" => ErrorKind::Cancelled,
        _ => ErrorKind::Failed,
    };
    PortError::new(kind, message)
}

impl Tavily {
    pub fn new(base: Option<&str>, key: String, depth: Depth, meter: Arc<Meter>) -> Self {
        let mut web = Web::new(Arc::new(engine_web::Ureq));
        web.tavily_base = base.map(str::trim).filter(|b| !b.is_empty()).unwrap_or(DEFAULT_BASE).trim_end_matches('/').to_string();
        web.ledger = net::ledger(meter.ledger.root());
        web.app = net::app_name().into();
        Tavily { kit: engine_web::tools::toolkit_with(web), key: Zeroizing::new(key), depth, meter, approved: false }
    }

    /// 站主允许了这一次：要先问的照样搜（`crate::web::search_approved` 为这一次现造一个）
    pub fn approved(mut self) -> Self {
        self.approved = true;
        self
    }
}

impl Search for Tavily {
    fn engine(&self) -> String {
        PROVIDER.into()
    }

    fn search(&self, query: &str, max_results: usize, cancel: &AtomicBool) -> Result<SearchReply, PortError> {
        let args = json!({ "query": query.trim(), "max_results": max_results.clamp(1, 20), "depth": self.depth.key() });
        let keys = TavilyKey(Some(&self.key));
        let mut prices = Prices::new();
        prices.set("tavily", "credit", self.meter.prices.tavily_credit());
        let out = net::linked(cancel, |c| {
            let progress = |_| {};
            let ctx = Ctx { cancel: c, keys: &keys, files: &NoFiles, approve: &Never, prices: &prices, progress: &progress };
            let prepared = self.kit.prepare("web_search", &args, &ctx).map_err(|e| port_error(&e))?;
            if let Some(q) = prepared.quote() {
                self.meter.check(q.usd, "这次搜索")?;
            }
            let prepared = if !prepared.needs_confirm() {
                prepared
            } else if self.approved {
                prepared.approve()
            } else {
                let why = prepared.why().map(|w| w.to_string()).unwrap_or_default();
                let usd = prepared.quote().map(|q| format!("（约 ${:.3}）", q.usd)).unwrap_or_default();
                return Err(PortError::new(ErrorKind::Fatal, format!("Tavily 这一次{usd}{ASK_FIRST}：{why}现在没有搜。")));
            };
            self.kit.run(prepared, &ctx).map_err(|e| port_error(&e))
        })?;
        let (credits, cost) = out.usage.as_ref().map(|u| (u.units.max(0.0).round() as u64, u.usd)).unwrap_or((0, 0.0));
        let hits = out.data["results"]
            .as_array()
            .map(|a| {
                a.iter().filter_map(hit_of).take(max_results).collect()
            })
            .unwrap_or_default();
        Ok(SearchReply { hits, usage: meter::usage_of(&Tokens::default(), credits, cost) })
    }
}

/// 引擎结果里的一条 → 事实调查的搜索结果（摘要截到 300 字）
fn hit_of(r: &Value) -> Option<Hit> {
    Some(Hit { url: r["url"].as_str()?.trim().to_string(), title: r["title"].as_str().unwrap_or("").trim().to_string(), snippet: r["content"].as_str().unwrap_or("").chars().take(300).collect(), published: r["published"].as_str().map(str::to_string) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;
    use crate::research::testing::{FakeServer, Resp};

    const RESULTS: &str = include_str!("../../fixtures/research/recorded/tavily-search.json");

    fn meter(dir: &std::path::Path) -> Arc<Meter> {
        let mut m = Meter::new(dir, 30.0, Default::default());
        m.now = || "2026-11-12T09:00:00".into();
        Arc::new(m)
    }

    #[test]
    fn search_against_a_fake_tavily() {
        let dir = temp_dir("research-tavily");
        let server = FakeServer::start(|_| Resp::json(200, RESULTS));
        let t = Tavily::new(Some(&server.base), "tvly-dev-fake".into(), Depth::Basic, meter(&dir));
        let r = t.search("示例市 青年失业率", 5, &AtomicBool::new(false)).unwrap();
        assert_eq!(r.hits.iter().map(|h| h.url.as_str()).collect::<Vec<_>>(), ["https://stats.example.invalid/bulletin-2024", "https://survey.example.invalid/youth-2024", "https://blog.example.invalid/rumor"]);
        assert_eq!(r.hits[0].published.as_deref(), Some("2025-02-20"));
        assert!(r.hits[1].snippet.starts_with("示例大学"));
        assert_eq!(r.usage.searches, 1);
        assert!((r.usage.cost_usd - 0.008).abs() < 1e-12);
        let req = &server.requests()[0];
        assert_eq!((req.path.as_str(), req.header("authorization")), ("/search", Some("Bearer tvly-dev-fake")));
        let body = req.json();
        assert_eq!((body["query"].as_str(), body["search_depth"].as_str(), body["max_results"].as_u64()), (Some("示例市 青年失业率"), Some("basic"), Some(5)));
        // 账记在引擎的账本里，Pith 的账本读得到（只有自己名字的那几行）
        let all = crate::agent::usage::Ledger::new(&dir).all().unwrap();
        assert_eq!(all.iter().map(|c| (c.provider.as_str(), c.kind.as_str(), c.searches, c.purpose.as_str())).collect::<Vec<_>>(), [("tavily", "search", 1, crate::agent::usage::PURPOSE_WEB_TAVILY)]);
        assert!((crate::agent::usage::Ledger::new(&dir).month_total(&crate::text::now_iso()[..7]).unwrap() - 0.008).abs() < 1e-9);
        // 高级搜索 2 点；回复没给用量时按报价记
        let server = FakeServer::start(|_| Resp::json(200, r#"{"query":"q","results":[]}"#));
        let t = Tavily::new(Some(&server.base), "k".into(), Depth::Advanced, meter(&dir));
        let r = t.search("q", 50, &AtomicBool::new(false)).unwrap();
        assert!(r.hits.is_empty() && r.usage.searches == 2 && (r.usage.cost_usd - 0.016).abs() < 1e-12, "{:?}", r.usage);
        assert_eq!(server.requests()[0].json()["max_results"], 20);
    }

    #[test]
    fn errors() {
        let dir = temp_dir("research-tavily-errors");
        let server = FakeServer::start(|req| match req.header("authorization") {
            Some("Bearer bad") => Resp::json(401, r#"{"detail":{"error":"Unauthorized: missing or invalid API key tvly-bad"}}"#),
            Some("Bearer out") => Resp::json(432, r#"{"detail":{"error":"This request exceeds your plan's set usage limit."}}"#),
            _ => Resp::json(400, r#"{"detail":{"error":"Query is too long."}}"#),
        });
        let call = |key: &str| Tavily::new(Some(&server.base), key.into(), Depth::Basic, meter(&dir)).search("q", 5, &AtomicBool::new(false)).unwrap_err();
        let e = call("bad");
        assert!(e.kind == ErrorKind::Fatal && e.message.contains("密钥不对") && !e.message.contains("tvly-bad"));
        assert!(call("out").message.contains("额度用完"));
        let e = call("x");
        assert!(e.kind == ErrorKind::Failed && e.message.contains("Tavily 没搜成"), "{}", e.message);
        assert!(crate::agent::usage::Ledger::new(&dir).all().unwrap().is_empty());
        // 月上限不够：不发
        let mut m = Meter::new(&dir, 0.001, Default::default());
        m.now = crate::text::now_iso;
        let e = Tavily::new(Some(&server.base), "k".into(), Depth::Basic, Arc::new(m)).search("q", 5, &AtomicBool::new(false)).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Budget);
    }
}
