//! 引擎联网调用的报价、确认、月上限和用量记账。

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

use engine_web::engine_core::call::{Ctx, Keys, Output, Prepared, Prices, ToolError, Toolkit, Usage};
use engine_web::engine_core::tool::{Cost, ToolSpec};
use serde_json::Value;

use super::{Host, Web};
use crate::net;

/// 一次工具调用里联网花了多少（`harness` 的 `run_one` 包着数，进回答的用量；失败的也算）：记账的那一处（[`record_usage`]）往上加。
/// 只数这条线程上的（工具在哪条线程跑，记账就在哪条线程）
pub(crate) struct Tally(Option<f64>);

thread_local! {
    static BILLED: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
}

impl Tally {
    /// 开始数（套着的里层接着往外层加）
    pub(crate) fn start() -> Tally {
        Tally(BILLED.with(|b| b.replace(Some(0.0))))
    }

    /// 数完：交回这一段花的
    pub(crate) fn finish(self) -> f64 {
        let got = BILLED.with(|b| b.replace(self.0)).unwrap_or(0.0);
        if let Some(outer) = self.0 {
            BILLED.with(|b| b.set(Some(outer + got)));
        }
        got
    }
}

/// 把引擎交回的 `usage` 和 `extra_usage` 都记进 Pith 自己的用量账（`usage.jsonl`），用途照 `purpose`。
/// 写不进账本的先留在进程里，之后的付费调用先停（`agent::usage::Ledger::append`）
pub(super) fn record_usage(data_dir: &Path, purpose: &str, tool: &str, conversation: Option<&str>, primary: Option<&Usage>, extra: &[Usage]) {
    let ledger = crate::agent::usage::Ledger::new(data_dir);
    let now = crate::text::now_iso();
    for u in primary.into_iter().chain(extra.iter()) {
        if !u.usd.is_finite() || u.usd < 0.0 {
            continue;
        }
        let units = if u.units.is_finite() { u.units.max(0.0) } else { 0.0 };
        if u.usd == 0.0 && units == 0.0 {
            continue;
        }
        let searches = if u.unit == "usd" { u64::from(u.usd > 0.0) } else { units.round() as u64 };
        BILLED.with(|b| b.set(b.get().map(|n| n + u.usd)));
        let kept = ledger.append(&crate::agent::usage::Call {
            at: now.clone(),
            purpose: purpose.into(),
            provider: u.service.clone(),
            kind: crate::agent::usage::KIND_SEARCH.into(),
            searches,
            model: format!("{}/{}", u.service, u.unit),
            tokens: crate::agent::usage::Tokens::default(),
            cost_usd: u.usd,
            estimated: u.estimated,
            mock: false,
            note: Some(tool.into()),
            request_id: None,
            conversation: conversation.map(str::to_string),
        });
        if let Err(e) = kept {
            eprintln!("联网的用量记不上：{e}");
        }
    }
}

/// 联网调用失败的结构化原因：区分月上限/未通过确认与其他错误，供 `web_fetch` 退回本机免费抓取
#[derive(Debug)]
pub(crate) enum CallError {
    Budget(String),
    Denied(String),
    /// 过了花钱门槛、这一回不弹卡（`Gate::Later`）：没调，交回这一次最多花多少，由调用方去问站主
    Ask(f64),
    /// 断网、超时、限流（引擎报的 `network`、`timeout`、`rate_limited`、`unknown_host`，取网页时网站回的 5xx、429）：过一会儿再试可能就好了
    Offline(String),
    /// 网页抓到了，没读到正文
    NoArticle(String),
    Pdf(String),
    Other(String),
}

impl CallError {
    pub(crate) fn message(self) -> String {
        match self {
            Self::Budget(m) | Self::Denied(m) | Self::Offline(m) | Self::NoArticle(m) | Self::Pdf(m) | Self::Other(m) => m,
            Self::Ask(usd) => format!("这一次最多约 ${usd:.3}，要站主先同意，没有调用。"),
        }
    }

    pub(super) fn is_spend_block(&self) -> bool {
        matches!(self, Self::Budget(_) | Self::Denied(_) | Self::Ask(_))
    }
}

/// 花钱过了门槛（或引擎要确认）时怎么办
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    /// 弹确认卡（对话；MCP 里没有卡就不调）
    Card,
    /// 不弹卡（后台的入库）：没同意的交回 `CallError::Ask`，站主在「要你看」的卡上同意以后带 `approved: true` 再调
    Later { approved: bool },
}

/// 从工具清单或价格覆盖表读某个服务某档的单价（不在 Pith 里写死数字）
fn rate_usd(spec: &ToolSpec, prices: &Prices, service: &str, unit: &str) -> Option<f64> {
    if let Some(p) = prices.get(service, unit) {
        return Some(p);
    }
    if let Cost::Metered { service: s, unit: u, usd_per_unit } = &spec.cost
        && s == service
        && u == unit
    {
        return Some(*usd_per_unit);
    }
    spec.rates.iter().find(|r| r.service == service && r.unit == unit).map(|r| r.usd_per_unit)
}

/// 这一次调用最多可能花多少：除了主报价，把引擎会自动走到的付费后备（前提是交了那家密钥）也算进来
pub(super) fn worst_usd(kit: &Toolkit<engine_web::tools::Web>, prepared: &Prepared, keys: &dyn Keys, prices: &Prices) -> f64 {
    let base = prepared.quote().map_or(0.0, |q| q.usd);
    let Some(spec) = kit.manifest().iter().find(|s| s.name == prepared.tool()) else {
        return base;
    };
    let args = prepared.args();
    match prepared.tool() {
        // 中文 auto 搜索走 DeepSeek，空结果或出错时引擎会自动换千帆（至多收一家，按更贵的算）
        "web_search"
            if args["source"].as_str() == Some("auto")
                && prepared.quote().is_some_and(|q| q.service == "deepseek")
                && keys.contains("qianfan") =>
        {
            let qianfan = rate_usd(spec, prices, "qianfan", "request").unwrap_or(0.0);
            base.max(qianfan)
        }
        // 自动提取有 Tavily 时只走它，否则 Parallel、DeepSeek 都可能扣费。
        "web_fetch" if args["via"].as_str() == Some("auto") && !keys.contains("tavily") => {
            // 主报价已按去重后的网址数计量，两家都按网址逐个提取。
            let n = prepared.quote().map_or(0.0, |q| q.units);
            let mut sum = 0.0;
            if keys.contains("parallel") {
                sum += n * rate_usd(spec, prices, "parallel", "url").unwrap_or(0.0);
            }
            if keys.contains("deepseek") {
                sum += n * rate_usd(spec, prices, "deepseek", "request").unwrap_or(0.0);
            }
            base.max(sum)
        }
        _ => base,
    }
}

/// 调 engine-web 的一个工具：真接口模式下先按最坏可能花费（含后备）占住月上限并过花钱门槛，调完记账后再放开占额
pub(crate) fn call_metered(
    web: &Web,
    db: &impl crate::kb::Db,
    name: &str,
    args: &Value,
    what: &str,
    conversation: Option<&str>,
    cancel: &AtomicBool,
) -> Result<Output, CallError> {
    call_gated(web, db, name, args, what, conversation, cancel, Gate::Card)
}

/// 同 [`call_metered`]，过门槛时照 `gate` 办
#[allow(clippy::too_many_arguments)]
pub(crate) fn call_gated(
    web: &Web,
    db: &impl crate::kb::Db,
    name: &str,
    args: &Value,
    what: &str,
    conversation: Option<&str>,
    cancel: &AtomicBool,
    gate: Gate,
) -> Result<Output, CallError> {
    let prices = Prices::new();
    let host = Host { web, key_error: Mutex::new(None), what, tool: name, cancel };
    net::linked(cancel, |c| {
        let progress = |_| {};
        let ctx = Ctx { cancel: c, keys: &host, files: &host, approve: &host, prices: &prices, progress: &progress };
        let mut prepared = web.kit.prepare(name, args, &ctx).map_err(|e| CallError::Other(said_with_key_err(&e, host.take_key_error())))?;
        let mut _hold = None;
        if web.real {
            let worst = worst_usd(&web.kit, &prepared, &host, &prices);
            if worst > 0.0 {
                let budget = db.with(|conn| Ok(crate::agent::budget_in(conn))).map_err(CallError::Other)?;
                // 占月上限和算 24 小时门槛在同一把锁里：同一类正在路上的也算进门槛（几路并行合起来越线的会被问到）
                let (hold, day_usd) = reserve(web, budget, worst, what)?;
                let mut hold = hold;
                let spend = crate::harness::perms::Spend { usd: Some(worst), over_budget: false, day_usd, what: what.to_string() };
                if spend.asks() || prepared.needs_confirm() {
                    let why = prepared.why().map(|w| w.to_string()).unwrap_or_else(|| format!("预计最多约 ${worst:.3}，24 小时内已花 ${day_usd:.2}"));
                    pass_gate(web, gate, what, worst, &why, cancel)?;
                    if !hold.is_live().map_err(CallError::Other)? {
                        prepared = web.kit.prepare(name, args, &ctx).map_err(|e| CallError::Other(said_with_key_err(&e, host.take_key_error())))?;
                        let current = worst_usd(&web.kit, &prepared, &host, &prices);
                        if current > worst {
                            return Err(CallError::Other("报价已提高，请重新确认。".into()));
                        }
                        let budget = db.with(|conn| Ok(crate::agent::budget_in(conn))).map_err(CallError::Other)?;
                        hold = reserve(web, budget, current, what)?.0;
                    }
                    prepared = prepared.approve();
                }
                _hold = Some(hold);
            } else if prepared.needs_confirm() {
                let why = prepared.why().map(|w| w.to_string()).unwrap_or_else(|| "需要确认".into());
                pass_gate(web, gate, what, 0.0, &why, cancel)?;
                prepared = prepared.approve();
            }
        }
        let res = web.kit.run(prepared, &ctx);
        if web.real {
            match &res {
                Ok(out) => record_usage(&web.data, web.purpose, name, conversation, out.usage.as_ref(), &out.extra_usage),
                Err(err) => record_usage(&web.data, web.purpose, name, conversation, err.usage.as_deref(), &err.extra_usage),
            }
        }
        drop(_hold);
        res.map_err(|e| {
            let said = said_with_key_err(&e, host.take_key_error());
            // 断了网多半是域名先解析不了；取网页时网站回的 5xx、429 也是过一会儿再试（付费的接口不算，免得重来一遍又花钱）
            let busy = name == "web_fetch" && e.kind == "http_status" && ["HTTP 5", "HTTP 429"].iter().any(|s| e.message.contains(s));
            let later = busy || ["network", "timeout", "rate_limited", "unknown_host"].contains(&e.kind.as_str());
            match e.kind.as_str() {
                _ if later => CallError::Offline(said),
                "not_web" if name == "web_find" && e.message == engine_web::Error::NotWeb(engine_web::Binary::Pdf).to_string() => CallError::Pdf(said),
                "no_article" | "render_failed" => CallError::NoArticle(said),
                _ => CallError::Other(said),
            }
        })
    })
}

/// 占住这一笔最坏情况（月上限），交回 24 小时门槛用的数（这一类最近 24 小时已花的 + 同一类正占着的）
fn reserve(web: &Web, budget: f64, worst: f64, what: &str) -> Result<(crate::agent::usage::Hold, f64), CallError> {
    let month = crate::text::now_iso().get(..7).unwrap_or("").to_string();
    match crate::agent::usage::Ledger::new(&web.data).reserve_as(&month, worst, budget, Some(web.purpose)) {
        Err(e) => Err(CallError::Other(format!("{e}。为了不超支，现在不发请求。"))),
        Ok(Ok(got)) => Ok(got),
        Ok(Err((spent, held))) => {
            let busy = if held > 0.0 { format!("、正在进行的请求最多 ${held:.3}") } else { String::new() };
            Err(CallError::Budget(format!(
                "{what}最多可能花 ${worst:.3}，加上本月已花的 ${spent:.2}{busy} 会超过月度上限 ${budget:.2}，所以没有发送。可以在「设置 › 用量与费用」调高上限后点「继续」。"
            )))
        }
    }
}

/// 过门槛：弹卡（`Card`），或站主已经同意过（`Later { approved: true }`）；不然不调
fn pass_gate(web: &Web, gate: Gate, what: &str, usd: f64, why: &str, cancel: &AtomicBool) -> Result<(), CallError> {
    match gate {
        Gate::Card if web.confirm(what, usd, why, cancel) => Ok(()),
        Gate::Card => Err(web.denied(what, why)),
        Gate::Later { approved: true } => Ok(()),
        Gate::Later { approved: false } => Err(CallError::Ask(usd)),
    }
}

fn said_with_key_err(e: &ToolError, key_err: Option<String>) -> String {
    match key_err {
        Some(err) if e.kind == "auth" => err,
        Some(err) => format!("{}（{err}）", said(e)),
        None => said(e),
    }
}

/// 引擎的出错：一句原因，加给模型的下一步（密钥缺失或无效指向「设置 › API 接口」）
fn said(e: &ToolError) -> String {
    let m = e.message.trim();
    if e.kind == "auth" {
        let sep = if m.ends_with('。') || m.ends_with('！') || m.ends_with('.') { "" } else { "。" };
        return format!("{m}{sep}请到「设置 › API 接口」填写后再试。");
    }
    let hint = e.hint.trim();
    if hint.is_empty() { m.to_string() } else { format!("{m}（{hint}）") }
}
