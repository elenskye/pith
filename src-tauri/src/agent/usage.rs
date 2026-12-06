//! 用量账本与月度预算（`decisions/0004`、`0015`、`0018`、`0020`）。
//!
//! 每次调用模型或搜索记一行（`数据目录/agent/usage.jsonl`，只追加）：token 数取接口返回的 `usage`，费用按单价表算，
//! 不由模型自己报。发送前按「估计的输入 + 输出上限」算最坏情况，加上本月已花的超过上限就拒绝调用。
//! 账本不在 library.db 里：恢复旧备份不会把已经花掉的钱抹掉。
//!
//! v0.3 起排版 Agent 和事实调查共用这本账和同一个月度上限：每行记着是哪个接口（`provider`）、
//! 是模型调用还是搜索（`kind`），月度合计不分接口。
//!
//! 1.2.0 起 Mathpix 交给 engine-pdf：钱记在引擎所有 App 共用的账本（agent-engine `CLAUDE.md`「五」「花钱的规矩」），Pith 不另记；
//! `Ledger::all` 把那里 Pith 自己名字的行（`pdf::app_name`）一起读进来，月上限、用量圈照样算到。

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 排版 Agent 用的模型（`decisions/0015`）
pub const MODEL: &str = "claude-opus-5-5";
/// v0.3 起默认 $30（`decisions/0020`）；设置里存过的值不动
pub const DEFAULT_BUDGET_USD: f64 = 30.0;
pub const MIN_BUDGET_USD: f64 = 1.0;
pub const MAX_BUDGET_USD: f64 = 50.0;

/// 美元 / 百万 token
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub input: f64,
    pub output: f64,
}

/// 单价表。按接口说的实际回答的模型计价；1.1.0 起先查模型网关的清单（`gateway::catalog`，带缓存价和长提示加价），
/// 清单里没有的再查这里的旧表；都不认识的按最贵的算，宁可多记。
pub fn price(model: &str) -> Price {
    if let Some(r) = crate::gateway::catalog::price_of(model) {
        return Price { input: r.base.input, output: r.base.output };
    }
    match model {
        "claude-opus-5" | "claude-opus-4-8" | "claude-opus-4-7" => Price { input: 5.0, output: 25.0 },
        "claude-sonnet-5" => Price { input: 2.0, output: 10.0 },
        // v0.4 概念研究（缓存命中 $0.10、单次输入超 272K 的加价在 `concept::responses` 里算）
        "gpt-6.1-sol" => Price { input: 2.0, output: 10.0 },
        _ => UNKNOWN_PRICE,
    }
}

/// 不认识的模型按这个价记
pub const UNKNOWN_PRICE: Price = Price { input: 10.0, output: 50.0 };
/// Tavily：每点多少美元（基础搜索 1 点、高级 2 点；免费额度也照价记）
pub const TAVILY_CREDIT_USD: f64 = 0.008;
/// Claude 网页搜索：每次多少美元（每千次 $10）
pub const CLAUDE_SEARCH_USD: f64 = 0.01;

/// 设置里覆盖的单价（`decisions/0020`：模型名、接口地址、单价都可以改）。没写的用内置表。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prices {
    /// 模型名 → 美元 / 百万 token
    pub models: BTreeMap<String, Price>,
    pub tavily_credit_usd: Option<f64>,
    pub claude_search_usd: Option<f64>,
}

impl Prices {
    pub fn model(&self, model: &str) -> Price {
        self.models.get(model).copied().unwrap_or_else(|| price(model))
    }

    /// 这个模型有没有单价（内置表或设置里）；没有的按最贵的记，界面上提醒去填
    pub fn knows(&self, model: &str) -> bool {
        self.models.contains_key(model) || price(model) != UNKNOWN_PRICE
    }

    pub fn tavily_credit(&self) -> f64 {
        self.tavily_credit_usd.unwrap_or(TAVILY_CREDIT_USD)
    }

    pub fn claude_search(&self) -> f64 {
        self.claude_search_usd.unwrap_or(CLAUDE_SEARCH_USD)
    }

    /// 一次模型调用的费用。缓存命中的 token 已经算在输入里的接口（OpenAI 兼容）不另算，等于按原价记，宁可多记。
    #[cfg(test)]
    pub fn tokens_usd(&self, model: &str, input: u64, output: u64) -> f64 {
        let p = self.model(model);
        (input as f64 * p.input + output as f64 * p.output) / 1e6
    }

    /// 设置里填的单价要是正常的数
    pub fn check(&self) -> Result<(), String> {
        let ok = |v: f64| v.is_finite() && (0.0..=1000.0).contains(&v);
        for (name, p) in &self.models {
            if name.trim().is_empty() || !ok(p.input) || !ok(p.output) {
                return Err(format!("「{name}」的单价不对：要是 0 到 1000 之间的数（美元 / 百万 token）。"));
            }
        }
        if self.tavily_credit_usd.is_some_and(|v| !ok(v)) || self.claude_search_usd.is_some_and(|v| !ok(v)) {
            return Err("搜索的单价不对：要是 0 到 1000 之间的数。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
}

pub fn cost_usd(model: &str, t: &Tokens) -> f64 {
    let p = price(model);
    // 缓存写入按输入价的 1.25 倍、读取按 5%（本功能目前不用缓存，接口返回了就照算）
    (t.input as f64 * p.input + t.cache_write as f64 * p.input * 1.25 + t.cache_read as f64 * p.input * 0.05 + t.output as f64 * p.output) / 1e6
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Call {
    /// 本地时间 2026-11-10T16:20:31
    pub at: String,
    /// extract 提炼要求 / plan 文档计划；概念研究的是 concept；旧事实调查记的是 research_ 开头的几种（第 16 期起不再记）
    pub purpose: String,
    /// 哪个接口：anthropic / openai_compatible / tavily。v0.2 写的行没有这一项，都是 anthropic
    #[serde(default = "anthropic")]
    pub provider: String,
    /// model 模型调用 / search 搜索
    #[serde(default = "model_kind")]
    pub kind: String,
    /// 搜索次数（Tavily 是点数）；模型调用里用了自带搜索的也记在这
    #[serde(default)]
    pub searches: u64,
    pub model: String,
    pub tokens: Tokens,
    pub cost_usd: f64,
    /// 中断或出错、拿不到接口的用量时按估计记（宁多勿少）
    #[serde(default)]
    pub estimated: bool,
    /// 模拟模型：不联网、不花钱，不计入预算
    #[serde(default)]
    pub mock: bool,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub request_id: Option<String>,
    /// 1.1.0 起对话里的调用记着是哪段对话（用量明细按对话看）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
}

fn anthropic() -> String {
    PROVIDER_ANTHROPIC.into()
}

fn model_kind() -> String {
    KIND_MODEL.into()
}

pub const PROVIDER_ANTHROPIC: &str = "anthropic";
pub const KIND_MODEL: &str = "model";
pub const KIND_SEARCH: &str = "search";

pub struct Ledger {
    path: PathBuf,
    root: PathBuf,
    /// engine-pdf 的 Mathpix 账（共用账本里 Pith 的那几行）
    engine: engine_pdf::mathpix::spend::Book,
    /// engine-web 的 Tavily 账（1.3.0）
    web: engine_web::engine_core::spend::Book,
    app: &'static str,
}

/// engine 账本里 Mathpix 的那一行记成 Pith 账本的样子
pub const PURPOSE_PDF_MATHPIX: &str = "pdf_mathpix";
/// engine-web 账本里 Tavily 的那一行（事实调查、对话的搜索都在里面，引擎的账不分是谁搜的）
pub const PURPOSE_WEB_TAVILY: &str = "web_tavily";

/// 正在路上的请求按最坏情况先占着的钱（1.3.5 审查）：同一个数据目录一份，进程里共用。
/// 以前子代理几路并行时，每一路都拿「本月已花」查一次、谁也看不见别人正在花，月上限能被冲过好几倍
static IN_FLIGHT: std::sync::Mutex<Vec<(PathBuf, u64, f64)>> = std::sync::Mutex::new(Vec::new());

/// 占着的一笔：请求结束（记完账）时丢掉就放回
pub struct Hold {
    path: PathBuf,
    id: u64,
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut v = IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner());
        v.retain(|(p, id, _)| !(p == &self.path && *id == self.id));
    }
}

/// 月上限的判断（各处只用这一个）：本月已花 + 别的请求正占着的 + 这一笔最坏情况，不超过上限才发
pub fn fits(spent: f64, held: f64, worst_usd: f64, budget: f64) -> bool {
    spent + held + worst_usd <= budget
}

impl Ledger {
    /// 只查不占（发完才记账、不和别的请求抢的那几处：概念研究的联网、排版）：超了交回（已花, 别的请求占着的）
    pub fn check(&self, month: &str, worst_usd: f64, budget: f64) -> Result<Result<(), (f64, f64)>, String> {
        let spent = self.month_total(month)?;
        let held = self.in_flight();
        Ok(if fits(spent, held, worst_usd, budget) { Ok(()) } else { Err((spent, held)) })
    }

    /// 别的请求正占着多少
    pub fn in_flight(&self) -> f64 {
        let v = IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner());
        v.iter().filter(|(p, _, _)| p == &self.path).map(|(_, _, usd)| usd).sum()
    }

    /// 查上限并占住：本月已花 + 别的请求占着的 + 这一笔最坏情况，不超过 `budget` 才占；返回（已花, 占着的）给报错用。
    /// 查和占在同一把锁里，几路并行时不会都以为还有余量
    pub fn reserve(&self, month: &str, worst_usd: f64, budget: f64) -> Result<Result<Hold, (f64, f64)>, String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mut v = IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner());
        let spent = self.month_total(month)?;
        let held: f64 = v.iter().filter(|(p, _, _)| p == &self.path).map(|(_, _, usd)| usd).sum();
        if !fits(spent, held, worst_usd, budget) {
            return Ok(Err((spent, held)));
        }
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        v.push((self.path.clone(), id, worst_usd));
        Ok(Ok(Hold { path: self.path.clone(), id }))
    }

    pub fn new(data_dir: &Path) -> Self {
        // 引擎和服务的名字照 engine-pdf 的 `mathpix::Options::book`（pdf/tests.rs 核对两边一样）
        Ledger {
            path: data_dir.join("agent").join("usage.jsonl"),
            root: data_dir.to_path_buf(),
            engine: crate::net::ledger(data_dir).book("pdf", "Mathpix"),
            web: crate::net::ledger(data_dir).book("web", "tavily"),
            app: crate::pdf::app_name(),
        }
    }

    /// 数据目录（engine 的账本在测试里放这下面）
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// engine 账本里这个 App 的行
    fn engine_calls(&self) -> Vec<Call> {
        self.engine
            .entries(std::time::UNIX_EPOCH)
            .into_iter()
            .filter(|e| e.app == self.app)
            .map(|e| Call {
                at: crate::text::iso_from_unix(e.at as i64, 0),
                purpose: PURPOSE_PDF_MATHPIX.into(),
                provider: "mathpix".into(),
                kind: "convert".into(),
                searches: e.units.max(0.0).round() as u64,
                model: "v3/pdf".into(),
                tokens: Tokens::default(),
                cost_usd: e.usd,
                estimated: e.estimated,
                mock: false,
                note: Some("engine-pdf".into()),
                request_id: None,
                conversation: None,
            })
            .chain(self.web.entries(std::time::UNIX_EPOCH).into_iter().filter(|e| e.app == self.app).map(|e| Call {
                at: crate::text::iso_from_unix(e.at as i64, 0),
                purpose: PURPOSE_WEB_TAVILY.into(),
                provider: "tavily".into(),
                kind: KIND_SEARCH.into(),
                searches: e.units.max(0.0).round() as u64,
                model: "tavily".into(),
                tokens: Tokens::default(),
                cost_usd: e.usd,
                estimated: e.estimated,
                mock: false,
                note: Some("engine-web".into()),
                request_id: None,
                conversation: None,
            }))
            .collect()
    }

    /// 一行一次写完；1.1.0 起子代理会并行记账，进程里再加一把锁，行不会交错
    pub fn append(&self, call: &Call) -> Result<(), String> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("无法创建 {}：{e}", dir.display()))?;
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).map_err(|e| format!("无法写用量账本 {}：{e}", self.path.display()))?;
        let line = serde_json::to_string(call).map_err(|e| e.to_string())? + "\n";
        f.write_all(line.as_bytes()).map_err(|e| format!("无法写用量账本：{e}"))
    }

    /// 读不懂的行不丢：返回错误，预算检查据此拒绝调用（账本坏了不能当成没花过钱）
    pub fn all(&self) -> Result<Vec<Call>, String> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("无法读用量账本 {}：{e}", self.path.display())),
        };
        let mut calls: Vec<Call> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
            .map(|(i, l)| serde_json::from_str(l).map_err(|e| format!("用量账本第 {} 行读不懂（{}）：{e}", i + 1, self.path.display())))
            .collect::<Result<_, _>>()?;
        let engine = self.engine_calls();
        if !engine.is_empty() {
            calls.extend(engine);
            calls.sort_by(|a, b| a.at.cmp(&b.at));
        }
        Ok(calls)
    }

    /// 某个月（"2026-11"）真实调用的花费合计
    pub fn month_total(&self, month: &str) -> Result<f64, String> {
        Ok(self.all()?.iter().filter(|c| !c.mock && c.at.starts_with(month)).map(|c| c.cost_usd).sum())
    }

    /// `since`（同 `at` 的写法）以后、用途以 `purpose` 开头的真实调用合计
    pub fn total_since(&self, since: &str, purpose: &str) -> Result<f64, String> {
        Ok(self.all()?.iter().filter(|c| !c.mock && c.purpose.starts_with(purpose) && c.at.as_str() >= since).map(|c| c.cost_usd).sum())
    }

    /// 最近 24 小时（往回滚动）这一类活的合计：花钱的门槛按它算（`harness::perms::Spend`）
    pub fn day_total(&self, purpose: &str) -> Result<f64, String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
        self.total_since(&crate::text::iso_from_unix(now - 86_400, 0), purpose)
    }
}

/// 发送前估计 token 数（不联网：用接口数 token 就得先把内容发出去）。
/// 系数由真实调用校准（`decisions/0018`）：汉字和全角标点每个约 1.3 个 token，其余字符约 2 个一个 token，取偏高的值。
pub fn estimate_tokens(text: &str) -> u64 {
    let (mut wide, mut narrow) = (0u64, 0u64);
    for c in text.chars() {
        if (c as u32) >= 0x2E80 {
            wide += 1;
        } else {
            narrow += 1;
        }
    }
    (wide as f64 * WIDE_TOKENS + narrow as f64 / NARROW_CHARS_PER_TOKEN).ceil() as u64
}

pub const WIDE_TOKENS: f64 = 1.3;
pub const NARROW_CHARS_PER_TOKEN: f64 = 2.0;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub model: String,
    /// 发给哪个接口（1.3.5：排版经预设发，不一定是 Anthropic）
    pub provider: String,
    pub input_tokens: u64,
    /// 一般情况：输入 + 通常的输出量
    pub typical_usd: f64,
    /// 最坏情况：输入（留一成余量）+ 输出写满上限
    pub max_usd: f64,
    pub budget_usd: f64,
    pub month_spent_usd: f64,
    /// 最坏情况也不超预算
    pub within_budget: bool,
}

pub fn estimate(input_tokens: u64, typical_output: u64, max_output: u64, budget_usd: f64, month_spent_usd: f64) -> Estimate {
    let p = price(MODEL);
    let typical_usd = (input_tokens as f64 * p.input + typical_output as f64 * p.output) / 1e6;
    let max_usd = (input_tokens as f64 * 1.1 * p.input + max_output as f64 * p.output) / 1e6;
    Estimate { model: MODEL.into(), provider: "Anthropic".into(), input_tokens, typical_usd, max_usd, budget_usd, month_spent_usd, within_budget: fits(month_spent_usd, 0.0, max_usd, budget_usd) }
}

pub fn over_budget_message(e: &Estimate) -> String {
    format!(
        "这次调用最多可能花 ${:.2}，加上本月已花的 ${:.2} 会超过月度上限 ${:.2}，所以没有发送。可以在「设置 › 用量与费用」里调高上限（最高 ${MAX_BUDGET_USD:.0}），或下个月再用。",
        e.max_usd, e.month_spent_usd, e.budget_usd
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;

    fn call(at: &str, cost: f64, mock: bool) -> Call {
        Call { at: at.into(), purpose: "extract".into(), provider: PROVIDER_ANTHROPIC.into(), kind: KIND_MODEL.into(), searches: 0, model: MODEL.into(), tokens: Tokens::default(), cost_usd: cost, estimated: false, mock, note: None, request_id: None, conversation: None }
    }

    #[test]
    fn prices_and_cost() {
        let t = Tokens { input: 40_000, output: 9_000, cache_read: 0, cache_write: 0 };
        assert!((cost_usd(MODEL, &t) - (0.16 + 0.18)).abs() < 1e-9);
        // 别的模型按它自己的价，不认识的按最贵的
        assert!(cost_usd("claude-opus-5", &t) > cost_usd(MODEL, &t));
        assert_eq!(price("something-new"), Price { input: 10.0, output: 50.0 });
    }

    /// 月上限只有一处判断（`fits`）：只查的（`check`）和查了占住的（`reserve`）、确认框的估计结论一样，正在路上占着的都算进去
    #[test]
    fn every_budget_check_counts_spent_and_held_the_same_way() {
        let dir = temp_dir("agent-fits");
        let l = Ledger::new(&dir);
        l.append(&call("2026-11-02T00:00:00", 4.0, false)).unwrap();
        assert!(matches!(l.check("2026-11", 1.0, 5.0), Ok(Ok(()))), "正好到上限可以");
        assert!(matches!(l.check("2026-11", 1.5, 5.0), Ok(Err((s, h))) if s == 4.0 && h == 0.0));
        let hold = l.reserve("2026-11", 0.6, 5.0).unwrap().ok().unwrap();
        assert!(matches!(l.check("2026-11", 0.5, 5.0), Ok(Err((_, h))) if (h - 0.6).abs() < 1e-9), "别的请求占着的也算");
        assert!(l.reserve("2026-11", 0.5, 5.0).unwrap().is_err());
        drop(hold);
        assert!(matches!(l.check("2026-11", 0.5, 5.0), Ok(Ok(()))));
        assert!(estimate(1000, 100, 100, 5.0, 4.0).within_budget);
        assert!(!estimate(1000, 100, 1_000_000, 5.0, 4.0).within_budget);
    }

    #[test]
    fn ledger_sums_real_calls_of_the_month() {
        let dir = temp_dir("agent-ledger");
        let l = Ledger::new(&dir);
        assert_eq!(l.month_total("2026-11").unwrap(), 0.0);
        l.append(&call("2026-10-31T23:59:59", 5.0, false)).unwrap();
        l.append(&call("2026-11-01T00:00:01", 0.4, false)).unwrap();
        l.append(&call("2026-11-10T12:00:00", 0.3, false)).unwrap();
        l.append(&call("2026-11-10T12:05:00", 9.0, true)).unwrap();
        assert!((l.month_total("2026-11").unwrap() - 0.7).abs() < 1e-9);
        assert_eq!(l.all().unwrap().len(), 4);
        // 账本坏了：报错，不当成 0
        std::fs::write(dir.join("agent/usage.jsonl"), "{oops\n").unwrap();
        assert!(l.month_total("2026-11").unwrap_err().contains("读不懂"));
    }

    #[test]
    fn budget_uses_the_worst_case() {
        let e = estimate(50_000, 8_000, 32_000, 20.0, 19.0);
        assert!((e.typical_usd - (0.2 + 0.16)).abs() < 1e-9);
        assert!((e.max_usd - (0.22 + 0.64)).abs() < 1e-9);
        assert!(e.within_budget);
        let over = estimate(50_000, 8_000, 32_000, 20.0, 19.2);
        assert!(!over.within_budget);
        assert!(over_budget_message(&over).contains("没有发送"));
    }

    #[test]
    fn all_providers_share_one_ledger_and_one_monthly_total() {
        let dir = temp_dir("agent-ledger-providers");
        let l = Ledger::new(&dir);
        // v0.2 写的行没有 provider / kind：读成 anthropic 的模型调用
        std::fs::create_dir_all(dir.join("agent")).unwrap();
        std::fs::write(dir.join("agent/usage.jsonl"), "{\"at\":\"2026-11-10T12:00:00\",\"purpose\":\"extract\",\"model\":\"claude-opus-5-5\",\"tokens\":{\"input\":1000,\"output\":100},\"costUsd\":0.5}\n").unwrap();
        l.append(&Call { provider: "openai_compatible".into(), model: "deepseek-flash".into(), purpose: "research_extract".into(), ..call("2026-11-12T09:00:00", 0.02, false) }).unwrap();
        l.append(&Call { provider: "tavily".into(), kind: KIND_SEARCH.into(), searches: 2, model: "tavily".into(), purpose: "research_search".into(), ..call("2026-11-12T09:00:05", 0.016, false) }).unwrap();
        let all = l.all().unwrap();
        assert_eq!(all.iter().map(|c| (c.provider.as_str(), c.kind.as_str(), c.searches)).collect::<Vec<_>>(), [("anthropic", "model", 0), ("openai_compatible", "model", 0), ("tavily", "search", 2)]);
        // 月上限对所有接口合计
        assert!((l.month_total("2026-11").unwrap() - 0.536).abs() < 1e-9);
        assert_eq!(DEFAULT_BUDGET_USD, 30.0);
    }

    #[test]
    fn prices_follow_the_plan_and_settings_can_override() {
        let p = Prices::default();
        assert_eq!(p.model("claude-opus-5-5"), Price { input: 4.0, output: 20.0 });
        // 1.3.4：DeepSeek 按人民币填（高峰 ¥2 / ¥8），照汇率折美元
        let r = crate::gateway::catalog::cny_per_usd();
        assert_eq!(p.model("deepseek-flash"), Price { input: 2.0 / r, output: 8.0 / r });
        assert!((p.tokens_usd("deepseek-flash", 1_000_000, 500_000) - 6.0 / r).abs() < 1e-9);
        assert_eq!((p.tavily_credit(), p.claude_search()), (0.008, 0.01));
        assert!(p.knows("deepseek-flash") && !p.knows("some-new-model"));
        assert_eq!(p.model("some-new-model"), UNKNOWN_PRICE);
        let custom: Prices = serde_json::from_str(r#"{"models":{"some-new-model":{"input":0.1,"output":0.2},"deepseek-flash":{"input":0.15,"output":0.6}},"tavilyCreditUsd":0.005}"#).unwrap();
        assert!(custom.knows("some-new-model"));
        assert_eq!(custom.model("deepseek-flash"), Price { input: 0.15, output: 0.6 });
        assert_eq!((custom.tavily_credit(), custom.claude_search()), (0.005, 0.01));
        assert!(custom.check().is_ok());
        let bad: Prices = serde_json::from_str(r#"{"models":{"x":{"input":-1,"output":0.2}}}"#).unwrap();
        assert!(bad.check().unwrap_err().contains("单价不对"));
    }

    #[test]
    fn token_estimate_leans_high() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("页边距"), 4);
        assert_eq!(estimate_tokens("Times New Roman"), 8);
    }
}
