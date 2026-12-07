//! 记账和月上限：每次调模型之前按最坏情况（输入估计留一成 + 输出写满）查一次，加上本月已花的超过月上限就不发；
//! 收完按接口回报的用量 × 价格表（`catalog`，带缓存读写价）记进账本 `agent/usage.jsonl`——和排版 Agent、概念研究、
//! 联网（`port_meter`）共用一本账、一个月上限（`decisions/0030`：只看月上限，不逐次确认）。中途断了、停了按估计记（宁多勿少）。
//! 搜索的单价在设置 `research.settings` 的 `prices` 里（v0.3 事实调查留下的键名，`prices`）。

use std::sync::atomic::AtomicBool;

use super::catalog::{self, PriceRow};
use super::{Delta, ErrorKind, GateError, Model, Reply, Request, Tokens};
use crate::agent::usage::{self, Call, Ledger, Prices};

const PRICES_KEY: &str = "research.settings";

/// 设置 `research.settings` 里还读的那一项（同一个键里还有可信度名单，`report::commands::trust_in`）
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PriceSettings {
    /// 单价覆盖：模型的价只在「模型预设」里填（读的时候清掉），搜索的单价照旧
    prices: Prices,
}

/// 搜索的单价（模型的价清掉，照「模型预设」）
pub(crate) fn prices(state: &crate::AppState) -> Prices {
    prices_of(crate::agent::setting(state, PRICES_KEY).as_deref())
}

fn prices_of(raw: Option<&str>) -> Prices {
    let mut s: PriceSettings = raw.and_then(|v| serde_json::from_str(v).ok()).unwrap_or_default();
    s.prices.models.clear();
    s.prices
}

pub struct Meter {
    pub ledger: Ledger,
    pub budget_usd: f64,
    pub prices: Prices,
    pub now: fn() -> String,
    /// 用免费额度的几家（设置里标的，Google、Vertex）：账本记 0、不占月上限，备注里写按价目约多少
    pub free: Vec<super::Provider>,
}

/// 这一次调用是干什么的（账本里的 purpose）、哪段对话
#[derive(Clone, Copy, Debug)]
pub struct Use<'a> {
    pub purpose: &'a str,
    pub conversation: Option<&'a str>,
}

impl Meter {
    pub fn new(data_dir: &std::path::Path, budget_usd: f64, prices: Prices) -> Meter {
        Meter { ledger: Ledger::new(data_dir), budget_usd, prices, now: crate::text::now_iso, free: Vec::new() }
    }

    /// 这个模型这一次的价：接口回报的名字就是它（或者清单里查不到）用它自己的价；Anthropic 回退给了别的模型时用那个模型的
    pub fn row_for(&self, spec: &catalog::ModelSpec, reported: &str) -> PriceRow {
        let other = (reported != spec.api_model).then(|| catalog::by_api_name(Some(spec.provider), reported)).flatten().filter(|m| m.id != spec.id);
        self.scaled(reported, other.map_or(spec.price, |m| m.price))
    }

    fn scaled(&self, api_model: &str, base: PriceRow) -> PriceRow {
        match self.prices.models.get(api_model) {
            Some(p) => base.scaled(p.input, p.output),
            None => base,
        }
    }

    pub fn month(&self) -> String {
        (self.now)().get(..7).unwrap_or("").to_string()
    }

    /// 查上限并占住这一笔最坏情况，直到请求结束（`Hold` 丢掉）。别的请求正在路上占着的也算进去
    pub fn check(&self, worst_usd: f64) -> Result<usage::Hold, GateError> {
        match self.ledger.reserve(&self.month(), worst_usd, self.budget_usd) {
            Err(e) => Err(GateError::new(ErrorKind::Budget, format!("{e}。为了不超支，现在不发请求。"))),
            Ok(Ok(hold)) => Ok(hold),
            Ok(Err((spent, held))) => {
                let busy = if held > 0.0 { format!("、正在进行的请求最多 ${held:.2}") } else { String::new() };
                Err(GateError::new(
                    ErrorKind::Budget,
                    format!("这一步最多可能花 ${worst_usd:.2}，加上本月已花的 ${spent:.2}{busy}，会超过月上限 ${:.2}，所以没有发送。可以在「设置 › 用量与费用」调高上限。", self.budget_usd),
                ))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record(&self, model: &dyn Model, u: &Use, reported: &str, tokens: Tokens, cost: f64, estimated: bool, note: Option<String>, request_id: Option<String>) -> Result<(), GateError> {
        let call = Call {
            at: (self.now)(),
            purpose: u.purpose.into(),
            provider: model.spec().provider.id().into(),
            kind: usage::KIND_MODEL.into(),
            searches: 0,
            model: reported.into(),
            tokens,
            cost_usd: if model.is_mock() { 0.0 } else { cost },
            estimated,
            mock: model.is_mock(),
            note,
            request_id,
            conversation: u.conversation.map(str::to_string),
        };
        self.ledger.append(&call).map_err(|e| GateError::new(ErrorKind::Budget, e))
    }
}

/// 发一次：查上限 → 发 → 记账。返回回答和这一次花的美元数（模拟的是 0）
pub fn send(model: &dyn Model, meter: &Meter, u: &Use, req: &Request, on: &mut dyn FnMut(Delta), cancel: &AtomicBool) -> Result<(Reply, f64), GateError> {
    let spec = model.spec();
    let free = meter.free.contains(&spec.provider);
    // 占着到这个函数结束（记完账）
    let _hold = if !model.is_mock() && !free { Some(meter.check(catalog::worst_usd(&meter.row_for(spec, spec.api_model), req.input_estimate(), req.max_output_tokens))?) } else { None };
    // 免费额度：记 0，备注里留按价目的数
    let charge = |cost: f64, note: Option<String>| -> (f64, Option<String>) {
        if free {
            let list = format!("免费额度（按价目约 ${cost:.4}）");
            (0.0, Some(note.map_or(list.clone(), |n| format!("{n}；{list}"))))
        } else {
            (cost, note)
        }
    };
    match model.send(req, on, cancel) {
        Ok(reply) => {
            let note = match &reply.stop {
                super::Stop::Refusal => Some("模型拒答".to_string()),
                super::Stop::MaxTokens => Some("写到上限被截断".to_string()),
                _ => (reply.model != spec.api_model).then(|| format!("由 {} 回答", reply.model)),
            };
            // 接口一点用量都没报（1.3.5 审查）：不能记成 0、不占上限，按估计记（输入按估计，输出按写了多少字往高里算）
            let silent = !model.is_mock() && reply.cost_usd.is_none() && reply.tokens == Tokens::default();
            let (tokens, note) = if silent {
                let chars: u64 = reply
                    .message
                    .parts
                    .iter()
                    .map(|p| match p {
                        super::Part::Text { text } | super::Part::Reasoning { text, .. } => text.chars().count() as u64,
                        super::Part::ToolCall { input, .. } => input.to_string().chars().count() as u64,
                        _ => 0,
                    })
                    .sum();
                (Tokens { input: req.input_estimate(), output: chars * 3 / 2 + 200, ..Default::default() }, Some(note.map_or("接口没报用量，按估计记".to_string(), |n| format!("{n}；接口没报用量，按估计记"))))
            } else {
                (reply.tokens, note)
            };
            // OpenRouter 报了这一次的实际花费就照它记
            let (cost, note) = charge(reply.cost_usd.unwrap_or_else(|| meter.row_for(spec, &reply.model).usd(&tokens)), note);
            meter.record(model, u, &reply.model, tokens, cost, silent, note, reply.request_id.clone())?;
            Ok((reply, if model.is_mock() { 0.0 } else { cost }))
        }
        Err(e) => {
            if let Some(t) = e.spent {
                let note = if e.kind == ErrorKind::Cancelled { "中途停止，按估计记" } else { "中途出错，按估计记" };
                let (cost, note) = charge(meter.row_for(spec, spec.api_model).usd(&t), Some(note.into()));
                meter.record(model, u, spec.api_model, t, cost, true, note, None)?;
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_still_give_the_search_prices() {
        // 旧事实调查存的整份设置：别的键不管，单价照读，模型的价清掉
        let p = prices_of(Some(r#"{"planner":{"provider":"anthropic","model":"x"},"tavilyDepth":"basic","prices":{"tavilyCreditUsd":0.01,"models":{"x":{"input":1,"output":2}}},"trust":{"tiers":{}}}"#));
        assert!((p.tavily_credit() - 0.01).abs() < 1e-12);
        assert!(p.models.is_empty());
        assert_eq!(prices_of(Some("{}")), Prices::default());
        assert_eq!(prices_of(None), Prices::default());
    }
}
