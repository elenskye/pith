//! 模型清单和价格（1.3.4 起是预设制，`decisions/0051`；取代 `0041` 的「每家一份模型清单」）。
//!
//! - 模型是站主在「设置 › 模型预设」里填的（`ModelDef`，存在设置 `model.defs`）；第一次打开时 Pith 先填好推荐的几个
//!   （`recommended`，2026-12-01 对着官方文档核过）。别处不直接选模型，只选预设（`presets`）。
//! - 一个模型：哪个接口、接口里的名字、显示名、最大输入（上下文）、最大输出（思考算在里面）、思考（一直想 / 能关 / 不想）和认的强度、
//!   能不能看图、价格（入 / 出 / 缓存读，每百万 token；可以再填一档「超过多少 token 整条换价」）。
//! - 币种：中国的几家（DeepSeek、阿里云、阶跃星辰）按人民币填，别的按美元；账本和月上限都是美元，人民币按设置里的汇率
//!   （`model.cny_per_usd`，默认 `CNY_PER_USD`）折算。缓存写不用填：Anthropic、OpenAI 按输入的 1.25 倍，别家和输入一样。
//! - 登记：设置里的模型启动时、改了以后登记成 `&'static ModelSpec`（同样的内容不再造一份，活到 App 退出），
//!   推荐的模型总能按 id 找到（测试、删掉以后账本里的旧名字也查得到价）。
//! - 输出上限：对话、子代理这些流式请求照模型的最大输出发（`stream_max_output`，输入太长时让位），不流式的小调用各自写小上限。

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use super::{Provider, Tokens};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rate {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceRow {
    pub base: Rate,
    /// 一次请求的提示（输入 + 缓存读写）超过这么多 token，整条按 `high` 算
    pub above: Option<(u64, Rate)>,
}

impl PriceRow {
    pub fn rate_for(&self, prompt_tokens: u64) -> Rate {
        match self.above {
            Some((n, r)) if prompt_tokens > n => r,
            _ => self.base,
        }
    }

    /// 一次调用的美元数
    pub fn usd(&self, t: &Tokens) -> f64 {
        let r = self.rate_for(t.input + t.cache_read + t.cache_write);
        (t.input as f64 * r.input + t.output as f64 * r.output + t.cache_read as f64 * r.cache_read + t.cache_write as f64 * r.cache_write) / 1e6
    }

    /// 设置里改了输入、输出价（旧流程的单价覆盖）：缓存价照原来的比例跟着变
    pub fn scaled(&self, input: f64, output: f64) -> PriceRow {
        let s = |r: Rate| {
            let k = if r.input > 0.0 { input / r.input } else { 1.0 };
            Rate { input, output, cache_read: r.cache_read * k, cache_write: r.cache_write * k }
        };
        PriceRow { base: s(self.base), above: self.above.map(|(n, r)| (n, s(r))) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Thinking {
    /// 不思考（没有强度可调）
    Never,
    /// 能开能关
    Switch,
    /// 一直开着（effort 只管强度）
    Always,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Currency {
    #[default]
    Usd,
    Cny,
}

/// 人民币折美元的默认汇率（1 美元 = 多少元），设置里能改
pub const CNY_PER_USD: f64 = 7.1;

/// 认得的思考强度，从浅到深（各家的写法都在这里面）
pub const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    /// `接口/接口里的名字`，全清单唯一
    pub id: &'static str,
    pub provider: Provider,
    /// 发给接口的名字
    pub api_model: &'static str,
    pub label: &'static str,
    /// 最大输入（上下文）
    pub context: u64,
    /// 一次最多输出多少（思考算在里面）
    pub max_output: u32,
    pub thinking: Thinking,
    /// Anthropic：关掉思考时 `thinking.type` 写什么（`disabled`，或 Sonnet 5.5 的 `between_tools`）
    #[serde(skip)]
    pub off: Option<&'static str>,
    /// 认的强度，从浅到深
    pub efforts: &'static [&'static str],
    /// 预设没写强度时用哪一档
    pub default_effort: Option<&'static str>,
    /// 美元价（人民币的已经折好）
    pub price: PriceRow,
    /// 能看图（工具结果里的页图）
    pub vision: bool,
    /// Anthropic：开服务端的拒答回退（`fallbacks: "default"`）
    #[serde(skip)]
    pub fallback: bool,
}

/// 「超过多少 token 整条换价」那一档
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier {
    pub tokens: u64,
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
}

/// 站主填的一个模型（设置 `model.defs`）。价格按 `currency` 填
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDef {
    pub provider: Provider,
    /// 接口里的名字（`deepseek-flash`、`qwen4-max`）
    pub api_model: String,
    /// 显示名（`DeepSeek V4.1 Flash`）；空着用接口里的名字
    #[serde(default)]
    pub label: String,
    /// 最大输入
    pub context: u64,
    pub max_output: u32,
    pub thinking: Thinking,
    #[serde(default)]
    pub efforts: Vec<String>,
    #[serde(default)]
    pub default_effort: Option<String>,
    #[serde(default)]
    pub vision: bool,
    #[serde(default)]
    pub currency: Currency,
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    #[serde(default)]
    pub above: Option<Tier>,
    /// Anthropic 能关思考的模型关的写法（`disabled` / `between_tools`），空着是 `disabled`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off: Option<String>,
}

impl ModelDef {
    pub fn id(&self) -> String {
        format!("{}/{}", self.provider.id(), self.api_model.trim())
    }

    pub fn label(&self) -> &str {
        if self.label.trim().is_empty() { self.api_model.trim() } else { self.label.trim() }
    }

    /// 存之前查一遍：名字、上限、强度、价格
    pub fn check(&self) -> Result<(), String> {
        let m = self.api_model.trim();
        if m.is_empty() || m.len() > 120 || !m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '/' | '@' | '~')) {
            return Err("接口里的名字只能有英文字母、数字和 . - _ : / @ ~，不超过 120 个字符。".into());
        }
        if self.label.chars().count() > 40 {
            return Err("显示名最多 40 个字。".into());
        }
        if !(1_000..=20_000_000).contains(&self.context) {
            return Err("最大输入写一个 1,000 到 20,000,000 之间的 token 数。".into());
        }
        if !(256..=10_000_000).contains(&self.max_output) {
            return Err("最大输出写一个 256 到 10,000,000 之间的 token 数。".into());
        }
        for e in &self.efforts {
            if !EFFORTS.contains(&e.as_str()) {
                return Err(format!("不认得「{e}」这一档强度。"));
            }
        }
        if self.thinking != Thinking::Never && self.efforts.is_empty() {
            return Err("会思考的模型至少要选一档强度。".into());
        }
        if let Some(d) = self.default_effort.as_deref()
            && !self.efforts.iter().any(|e| e == d)
        {
            return Err(format!("默认强度「{d}」不在它认的几档里。"));
        }
        let price_ok = |x: f64| x.is_finite() && (0.0..=10_000.0).contains(&x);
        if ![self.input, self.output, self.cache_read].into_iter().all(price_ok) {
            return Err("价格写 0 到 10,000 之间的数（每百万 token）。".into());
        }
        if let Some(t) = &self.above
            && (!(1_000..=20_000_000).contains(&t.tokens) || ![t.input, t.output, t.cache_read].into_iter().all(price_ok))
        {
            return Err("长提示那一档：token 数和三个价格要填对。".into());
        }
        Ok(())
    }
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn known_effort(e: &str) -> &'static str {
    EFFORTS.into_iter().chain(["disabled", "between_tools"]).find(|k| *k == e).unwrap_or_else(|| leak(e))
}

/// 按站主填的造一个能发请求的模型（人民币按 `cny_per_usd` 折美元）
pub fn make(d: &ModelDef, cny_per_usd: f64) -> ModelSpec {
    let k = match d.currency {
        Currency::Usd => 1.0,
        Currency::Cny => 1.0 / cny_per_usd.max(0.01),
    };
    // 缓存写：Anthropic、OpenAI 按输入的 1.25 倍收（5 分钟、30 分钟的写），别家没有另收
    let write = if matches!(d.provider, Provider::Anthropic | Provider::Openai) { 1.25 } else { 1.0 };
    let rate = |input: f64, output: f64, cache_read: f64| Rate { input: input * k, output: output * k, cache_read: cache_read * k, cache_write: input * k * write };
    let efforts: Vec<&'static str> = d.efforts.iter().map(|e| known_effort(e)).collect();
    let efforts: &'static [&'static str] = Box::leak(efforts.into_boxed_slice());
    let default_effort = d.default_effort.as_deref().and_then(|w| efforts.iter().find(|e| **e == w).copied()).or_else(|| pick_default(efforts));
    let api = d.api_model.trim();
    ModelSpec {
        id: leak(&d.id()),
        provider: d.provider,
        api_model: leak(api),
        label: leak(d.label()),
        context: d.context,
        max_output: d.max_output,
        thinking: d.thinking,
        off: (d.provider == Provider::Anthropic && d.thinking == Thinking::Switch).then(|| known_effort(d.off.as_deref().unwrap_or("disabled"))),
        efforts,
        default_effort: if d.thinking == Thinking::Never { None } else { default_effort },
        price: PriceRow { base: rate(d.input, d.output, d.cache_read), above: d.above.as_ref().map(|t| (t.tokens, rate(t.input, t.output, t.cache_read))) },
        vision: d.vision,
        // 拒答回退只有 Fable、Opus、Sonnet 有
        fallback: d.provider == Provider::Anthropic && ["claude-fable", "claude-opus", "claude-sonnet"].iter().any(|p| api.starts_with(p)),
    }
}

/// 没写默认强度：medium，没有就 high，再没有就最浅的（none 不算）
fn pick_default(efforts: &'static [&'static str]) -> Option<&'static str> {
    ["medium", "high"].iter().find_map(|w| efforts.iter().find(|e| *e == w).copied()).or_else(|| efforts.iter().find(|e| **e != "none").copied())
}

// ---------- 推荐的模型（第一次打开时填进设置） ----------

#[allow(clippy::too_many_arguments)]
fn def(provider: Provider, api: &str, label: &str, context: u64, max_output: u32, thinking: Thinking, efforts: &[&str], default_effort: &str, vision: bool, price: (f64, f64, f64)) -> ModelDef {
    ModelDef {
        provider,
        api_model: api.into(),
        label: label.into(),
        context,
        max_output,
        thinking,
        efforts: efforts.iter().map(|e| e.to_string()).collect(),
        default_effort: Some(default_effort.into()),
        vision,
        currency: if provider.chinese() { Currency::Cny } else { Currency::Usd },
        input: price.0,
        output: price.1,
        cache_read: price.2,
        above: None,
        off: None,
    }
}

/// Pith 推荐的模型（站主 2026-12-01 定的几个，2026-12-01 对着各家官方文档核的上限和价，出处在 `decisions/0051`）。
/// 中国的几家是中国站的人民币价
pub fn recommended() -> Vec<ModelDef> {
    use Provider::*;
    use Thinking::*;
    vec![
        // 极低成本，快速问答、子代理；偏英文。思考关不掉，默认 max；超过 20 万 token 的请求整条换价
        ModelDef { above: Some(Tier { tokens: 200_000, input: 0.30, output: 1.50, cache_read: 0.012 }), ..def(Meta, "muse-ember-1.0", "Muse Ember", 1_048_576, 524_288, Always, &["minimal", "low", "medium", "high", "xhigh", "max"], "max", true, (0.10, 0.50, 0.004)) },
        // 性价比高，偏英文。最大输入 922,000；超过 27.2 万 token 整条换价
        ModelDef { above: Some(Tier { tokens: 272_000, input: 2.0, output: 7.50, cache_read: 0.10 }), ..def(Openai, "gpt-6.1-terra", "GPT-6.1 Terra", 922_000, 128_000, Switch, &["low", "medium", "high", "xhigh", "max"], "medium", true, (1.0, 5.0, 0.05)) },
        // 常驻。接口名 deepseek-flash 现在是 V4.1-Flash-1017；高峰价（北京时间工作日 9–12 点、14–18 点），别的时间半价
        def(Deepseek, "deepseek-flash", "DeepSeek V4.1 Flash", 1_048_576, 393_216, Switch, &["low", "high", "max"], "high", false, (2.0, 8.0, 0.04)),
        // 研究主力，中文强。思考能关（enable_thinking）；开着时最大输入 983,616；缓存读打一折以下
        def(Aliyun, "qwen4-max", "Qwen4-Max", 983_616, 131_072, Switch, &["low", "high", "xhigh"], "high", true, (10.0, 30.0, 0.5)),
        def(Stepfun, "step-5", "Step-5", 1_000_000, 65_536, Always, &["low", "medium", "high", "xhigh", "max"], "medium", true, (7.0, 20.0, 0.70)),
        // 1M 窗口没有长文本加价；只有隐式缓存
        def(Google, "gemini-4-hydrogen", "Gemini 4 Hydrogen", 1_048_576, 65_536, Always, &["low", "medium", "high", "xhigh"], "high", true, (1.50, 7.50, 0.075)),
        def(Google, "gemini-4-neon", "Gemini 4 Neon", 1_048_576, 65_536, Always, &["low", "medium", "high", "xhigh"], "high", true, (3.0, 15.0, 0.15)),
        def(Anthropic, "claude-fable-5-2", "Claude Fable 5.2", 1_000_000, 128_000, Always, &["low", "medium", "high", "xhigh", "max"], "high", true, (8.0, 40.0, 0.20)),
        // Flash 级里最聪明、最快；思考能关（disabled）；提示超过 10 万 token 整条按五倍价
        ModelDef { above: Some(Tier { tokens: 100_000, input: 0.50, output: 2.50, cache_read: 0.05 }), off: Some("disabled".into()), ..def(Anthropic, "claude-haiku-5-5", "Claude Haiku 5.5", 1_000_000, 128_000, Switch, &["low", "medium", "high", "xhigh", "max"], "medium", true, (0.10, 0.50, 0.01)) },
        // 长文阅读最强；走 Kimi 自己的中国站。思考关不掉、强度只有三档；官方最多能输出 1,048,576（和输入共用窗口），
        // 先填 262,144：输出 ¥68 / 百万，填满一次最坏要 $2.5，月上限会挡得太早
        def(Kimi, "kimi-k3.1-pro", "Kimi K3.1 Pro", 1_048_576, 262_144, Always, &["low", "high", "max"], "max", true, (13.0, 68.0, 1.3)),
    ]
}

/// 测试里另外认得的几个（1.3.3 以前自带清单里的，旧测试用它们核各家的写法；不进站主的设置）
#[cfg(test)]
fn test_extras() -> Vec<ModelDef> {
    use Provider::*;
    use Thinking::*;
    const C: &[&str] = &["low", "medium", "high", "xhigh", "max"];
    const G: &[&str] = &["low", "medium", "high"];
    vec![
        def(Anthropic, "claude-opus-5-5", "Claude Opus 5.5", 1_000_000, 128_000, Always, C, "high", true, (4.0, 20.0, 0.20)),
        ModelDef { off: Some("between_tools".into()), ..def(Anthropic, "claude-sonnet-5-5", "Claude Sonnet 5.5", 1_000_000, 128_000, Switch, C, "medium", true, (2.0, 10.0, 0.10)) },
        ModelDef { above: Some(Tier { tokens: 272_000, input: 4.0, output: 15.0, cache_read: 0.20 }), ..def(Openai, "gpt-6.2-sol", "GPT-6.2 Sol", 1_050_000, 128_000, Always, C, "medium", true, (2.0, 10.0, 0.10)) },
        def(Openai, "gpt-6-luna", "GPT-6 Luna", 1_050_000, 128_000, Switch, C, "low", true, (0.10, 0.50, 0.01)),
        def(Google, "gemini-4-carbon", "Gemini 4 Carbon", 1_048_576, 65_536, Always, G, "high", true, (4.0, 20.0, 0.20)),
        def(Google, "gemini-4-argon", "Gemini 4 Argon", 1_048_576, 65_536, Always, G, "high", true, (4.0, 20.0, 0.20)),
        def(Google, "gemini-3.8-flash", "Gemini 3.8 Flash", 1_048_576, 65_536, Always, G, "medium", true, (0.75, 3.75, 0.075)),
        def(Google, "gemini-3.5-flash-lite", "Gemini 3.5 Flash Lite", 1_048_576, 65_536, Always, &["minimal", "low", "medium", "high"], "low", true, (0.30, 2.50, 0.03)),
        def(Vertex, "gemini-4-carbon", "Gemini 4 Carbon", 1_048_576, 65_536, Always, G, "high", true, (4.0, 20.0, 0.20)),
        def(Vertex, "gemini-3.8-flash", "Gemini 3.8 Flash", 1_048_576, 65_536, Always, G, "medium", true, (0.75, 3.75, 0.075)),
    ]
}

/// 总能按 id 找到的：推荐的（测试里再加几个旧的）
fn seed_defs() -> Vec<ModelDef> {
    #[cfg(test)]
    return recommended().into_iter().chain(test_extras()).collect();
    #[cfg(not(test))]
    recommended()
}

// ---------- 登记 ----------

#[derive(Default)]
struct Registry {
    /// 设置里现在的模型，按站主排的顺序
    list: Vec<&'static ModelSpec>,
    /// 推荐的（总能按 id 找到）
    seeds: Vec<&'static ModelSpec>,
    /// 同样的内容不再造一份
    made: HashMap<String, &'static ModelSpec>,
    cny_per_usd: f64,
}

fn registry() -> &'static RwLock<Registry> {
    static R: OnceLock<RwLock<Registry>> = OnceLock::new();
    R.get_or_init(|| {
        let mut r = Registry { cny_per_usd: CNY_PER_USD, ..Default::default() };
        r.list = recommended().iter().map(|d| made(&mut r, d)).collect();
        r.seeds = seed_defs().iter().map(|d| made(&mut r, d)).collect();
        RwLock::new(r)
    })
}

fn made(r: &mut Registry, d: &ModelDef) -> &'static ModelSpec {
    let key = format!("{}|{}", r.cny_per_usd, serde_json::to_string(d).unwrap_or_default());
    *r.made.entry(key).or_insert_with(|| Box::leak(Box::new(make(d, r.cny_per_usd))))
}

/// 登记设置里的模型（整份换掉）和汇率；推荐的照旧能按 id 找到
pub fn register(defs: &[ModelDef], cny_per_usd: f64) {
    let Ok(mut r) = registry().write() else { return };
    if (r.cny_per_usd - cny_per_usd).abs() > 1e-9 {
        r.cny_per_usd = cny_per_usd;
        let seeds: Vec<_> = seed_defs().iter().map(|d| made(&mut r, d)).collect();
        r.seeds = seeds;
    }
    let mut list: Vec<&'static ModelSpec> = Vec::new();
    for d in defs {
        let s = made(&mut r, d);
        if !list.iter().any(|x| x.id == s.id) {
            list.push(s);
        }
    }
    r.list = list;
}

/// 设置里现在的模型（真接口的检查用）
#[cfg(test)]
pub fn models() -> Vec<&'static ModelSpec> {
    registry().read().map(|r| r.list.clone()).unwrap_or_default()
}

pub fn model(id: &str) -> Option<&'static ModelSpec> {
    let r = registry().read().ok()?;
    r.list.iter().chain(&r.seeds).find(|m| m.id == id).copied()
}

/// 按发给接口的名字找（账本里记的是接口回报的名字；带日期、`@default` 的去掉再找）。同名的先找同一个接口的
pub fn by_api_name(provider: Option<Provider>, name: &str) -> Option<&'static ModelSpec> {
    let r = registry().read().ok()?;
    let all: Vec<&'static ModelSpec> = r.list.iter().chain(&r.seeds).copied().collect();
    let base = name.split('@').next().unwrap_or(name).trim();
    let find = |n: &str| all.iter().find(|m| m.api_model == n && provider.is_none_or(|p| p == m.provider)).or_else(|| all.iter().find(|m| m.api_model == n)).copied();
    find(base).or_else(|| {
        let undated = base.rsplit_once('-').filter(|(_, d)| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit())).map(|(h, _)| h)?;
        find(undated)
    })
}

pub fn cny_per_usd() -> f64 {
    registry().read().map(|r| r.cny_per_usd).unwrap_or(CNY_PER_USD)
}

// ---------- 用哪个模型、思考多深 ----------

impl ModelSpec {
    /// 能看图（工具结果里的页图）
    pub fn vision(&self) -> bool {
        self.vision
    }

    /// 把预设里的思考对到这个模型上：认不得的强度换成默认，关不掉的照开
    pub fn settle(&'static self, think: bool, effort: Option<&str>) -> Pick {
        let on = match self.thinking {
            Thinking::Never => false,
            Thinking::Always => true,
            Thinking::Switch => think,
        };
        if !on {
            return Pick { model: self, effort: None };
        }
        let effort = effort.and_then(|w| self.efforts.iter().find(|e| **e == w && **e != "none").copied()).or(self.default_effort);
        Pick { model: self, effort }
    }
}

/// 这一回用哪个模型、思考多深（None：能关的关掉思考；一直开着的用接口默认）
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    #[serde(serialize_with = "spec_id")]
    pub model: &'static ModelSpec,
    pub effort: Option<&'static str>,
}

fn spec_id<S: serde::Serializer>(m: &&'static ModelSpec, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(m.id)
}

/// 照模型的默认挑（测试、真实验收用）
#[cfg(test)]
pub fn default_pick(id: &str) -> Pick {
    let m = model(id).unwrap_or_else(|| panic!("清单里没有 {id}"));
    m.settle(true, None)
}

/// 账本按接口回报的模型名计价：清单里有的用这里的价；没有的 None（由 `usage::price` 的旧表或最贵的价接手）
pub fn price_of(api_name: &str) -> Option<PriceRow> {
    by_api_name(None, api_name).map(|m| m.price)
}

/// 流式请求（对话、子代理）的输出上限：这个模型的最大输出；输入太长时让出位置，加起来不超过上下文。最少 1024
pub fn stream_max_output(m: &ModelSpec, input_estimate: u64) -> u32 {
    let room = m.context.saturating_sub(input_estimate);
    (m.max_output as u64).min(room).max(1024) as u32
}

/// 发送前的最坏情况：输入留一成余量（按没命中缓存算）+ 输出写满上限
pub fn worst_usd(row: &PriceRow, input_estimate: u64, max_output: u32) -> f64 {
    let input = input_estimate + input_estimate.div_ceil(10);
    let r = row.rate_for(input);
    (input as f64 * r.input.max(r.cache_write) + max_output as f64 * r.output) / 1e6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommended_models_check_out_and_are_findable() {
        let defs = recommended();
        let ids: std::collections::HashSet<_> = defs.iter().map(ModelDef::id).collect();
        assert_eq!(ids.len(), defs.len(), "id 唯一");
        for d in &defs {
            d.check().unwrap_or_else(|e| panic!("{}：{e}", d.id()));
            let m = model(&d.id()).unwrap();
            let p = m.settle(true, None);
            if let Some(e) = p.effort {
                assert!(m.efforts.contains(&e), "{} 不认 {e}", m.id);
            }
            assert_eq!(d.currency == Currency::Cny, d.provider.chinese(), "中国的几家按人民币填：{}", d.id());
        }
        let flash = model("deepseek/deepseek-flash").unwrap();
        assert_eq!((flash.settle(true, Some("max")).effort, flash.settle(false, Some("max")).effort), (Some("max"), None));
        // 关不掉的照开；认不得的回到默认
        let ember = model("meta/muse-ember-1.0").unwrap();
        assert_eq!(ember.settle(false, Some("low")).effort, Some("low"));
        assert_eq!(ember.settle(true, Some("bogus")).effort, Some("max"));
        // 拒答回退只给 Fable、Opus、Sonnet
        assert!(model("anthropic/claude-fable-5-2").unwrap().fallback && !ember.fallback);
    }

    #[test]
    fn yuan_prices_turn_into_dollars() {
        let step = make(&recommended().into_iter().find(|d| d.api_model == "step-5").unwrap(), 7.0);
        assert!((step.price.base.input - 1.0).abs() < 1e-9 && (step.price.base.output - 20.0 / 7.0).abs() < 1e-9);
        assert!((step.price.base.cache_read - 0.1).abs() < 1e-9);
        // 缓存写：Anthropic、OpenAI 1.25 倍，别家和输入一样
        let fable = make(&recommended().into_iter().find(|d| d.provider == Provider::Anthropic).unwrap(), 7.0);
        assert!((fable.price.base.cache_write - 10.0).abs() < 1e-9);
        assert!((step.price.base.cache_write - step.price.base.input).abs() < 1e-9);
    }

    #[test]
    fn checks_catch_bad_models() {
        let good = recommended().remove(0);
        assert!(ModelDef { api_model: "有 空格".into(), ..good.clone() }.check().is_err());
        assert!(ModelDef { efforts: vec!["huge".into()], ..good.clone() }.check().is_err());
        assert!(ModelDef { default_effort: Some("none".into()), ..good.clone() }.check().is_err());
        assert!(ModelDef { thinking: Thinking::Switch, efforts: vec![], ..good.clone() }.check().is_err());
        assert!(ModelDef { input: -1.0, ..good.clone() }.check().is_err());
        assert!(ModelDef { thinking: Thinking::Never, efforts: vec![], default_effort: None, ..good }.check().is_ok());
    }

    #[test]
    fn cost_counts_cache_and_long_prompt_tiers() {
        let ember = model("meta/muse-ember-1.0").unwrap().price;
        let t = Tokens { input: 100_000, output: 10_000, cache_read: 50_000, cache_write: 0 };
        assert!((ember.usd(&t) - (0.01 + 0.005 + 0.0002)).abs() < 1e-9);
        // 超过 20 万 token 整条换高一档
        let big = Tokens { input: 150_000, cache_read: 100_000, output: 1_000, ..Default::default() };
        assert!((ember.usd(&big) - (0.045 + 0.0015 + 0.0012)).abs() < 1e-9);
        let s = ember.scaled(0.2, 1.0);
        assert!((s.base.cache_read - 0.008).abs() < 1e-9);
    }

    #[test]
    fn stream_output_leaves_room_for_long_input() {
        let fable = model("anthropic/claude-fable-5-2").unwrap();
        assert_eq!(stream_max_output(fable, 20_000), 128_000);
        assert_eq!(stream_max_output(fable, 950_000), 50_000);
        assert_eq!(stream_max_output(fable, 2_000_000), 1024, "最少给 1024");
        let w = worst_usd(&fable.price, 100_000, 16_000);
        assert!((w - (110_000.0 * 10.0 + 16_000.0 * 40.0) / 1e6).abs() < 1e-9);
    }

    #[test]
    fn names_from_the_ledger_find_their_price() {
        assert_eq!(by_api_name(None, "gemini-4-neon").unwrap().id, "google/gemini-4-neon");
        assert_eq!(by_api_name(None, "claude-fable-5-2@default").unwrap().id, "anthropic/claude-fable-5-2");
        assert_eq!(by_api_name(None, "gemini-4-hydrogen-20261112").unwrap().api_model, "gemini-4-hydrogen");
        assert!(price_of("something-else").is_none());
    }

    #[test]
    fn registering_replaces_the_list_but_seeds_stay_findable() {
        // 只在这个测试里换：别的测试照旧找得到推荐的
        let mine = ModelDef { provider: Provider::Openrouter, api_model: "test/only-here".into(), label: "只在这里".into(), ..recommended().remove(0) };
        let one = make(&mine, CNY_PER_USD);
        assert_eq!((one.id, one.provider, one.fallback), ("openrouter/test/only-here", Provider::Openrouter, false));
        assert!(model("deepseek/deepseek-flash").is_some());
    }
}
