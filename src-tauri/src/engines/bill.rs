//! 花钱的引擎工具：先报价、占月上限、要问就问，再带着同意的上限调。对话和 MCP 都走这里。

use engine_core::call::{Quote, ToolError, Zeroizing};
use engine_core::runtime::{Called, Context, Engine, Options, Quoted};
use serde_json::Value;

use super::{CALL_TIMEOUT, CLOUD_TRANSCRIBE, MATHPIX};
use crate::agent::secret::ApiKey;
use crate::agent::usage::Hold;

/// 百炼的地域：Pith 的阿里云密钥只有北京中国站的（`agent::secret`），没有地域设置
const BAILIAN_REGION: &str = "beijing";
/// 报价老在变时最多重来几次
const ROUNDS: usize = 4;

/// 这一次要用哪家的密钥（只交这一家）。云端转写照引擎选家的规矩：写了 `service` 照它，
/// 分说话人、不是只说英文的走百炼，别的走 OpenAI。参数自相矛盾（OpenAI 分说话人）的交回 `None`，由引擎报错
pub(crate) fn payee(name: &str, input: &Value) -> Option<ApiKey> {
    match name {
        MATHPIX => Some(ApiKey::Mathpix),
        CLOUD_TRANSCRIBE => {
            let speakers = input["speakers"] == true;
            match input["service"].as_str() {
                Some("openai") if speakers => None,
                Some("openai") => Some(ApiKey::Openai),
                Some(_) => Some(ApiKey::Aliyun),
                None if speakers || input["language"] != "en" => Some(ApiKey::Aliyun),
                None => Some(ApiKey::Openai),
            }
        }
        _ => None,
    }
}

/// 把这一家的密钥放进 `context`。没填、填得不完整：说清去哪填、不花钱的走法是什么
pub(crate) fn give_key(context: &mut Context, which: ApiKey, key: Option<Zeroizing<String>>) -> Result<(), String> {
    let (label, free) = match which {
        ApiKey::Mathpix => ("Mathpix", "扫描页已经在本机识别过了，先用 pdf_read 读字。"),
        ApiKey::Aliyun => ("阿里云百炼", "不分说话人的可以用 audio_transcribe 在本机转，不用密钥。"),
        ApiKey::Openai => ("OpenAI", "可以用 audio_transcribe 在本机转，不用密钥。"),
        _ => return Err("这家的密钥不交给引擎。".into()),
    };
    let key = key.filter(|k| !k.trim().is_empty()).ok_or_else(|| format!("没填 {label} 的密钥（设置 › API 接口）。{free}"))?;
    let mut put = |name: &str, value: &str| context.keys.insert(name.into(), Zeroizing::new(value.trim().to_string()));
    match which {
        ApiKey::Mathpix => {
            let (id, key) = key.split_once(':').ok_or("Mathpix 的密钥不完整（设置 › API 接口）。")?;
            put("mathpix_app_id", id);
            put("mathpix_app_key", key);
        }
        ApiKey::Aliyun => {
            put("bailian", &key);
            context.audio.insert("bailian_region".into(), BAILIAN_REGION.into());
        }
        _ => {
            put("openai", &key);
        }
    }
    Ok(())
}

/// 占月上限时、弹卡时给人看的一句
pub(crate) fn what(name: &str, label: &str, quote: Option<&Quote>) -> String {
    match name {
        MATHPIX => match quote {
            Some(q) => format!("用 Mathpix 识别 {label} 的 {} 页", q.units),
            None => format!("用 Mathpix 识别 {label}"),
        },
        CLOUD_TRANSCRIBE => {
            let service = match quote.map(|q| q.service.as_str()) {
                Some("openai") => "OpenAI",
                _ => "阿里云百炼",
            };
            format!("用{}{service}转写 {label}", if service == "OpenAI" { " " } else { "" })
        }
        _ => format!("{name} 处理 {label}"),
    }
}

/// 报错之前已经花掉的钱（美元）
pub(crate) fn spent(e: &ToolError) -> f64 {
    e.usage.iter().map(|usage| usage.usd).chain(e.extra_usage.iter().map(|usage| usage.usd)).sum()
}

/// 接在错误后面的一句：花过钱的说清楚
pub(crate) fn spent_note(e: &ToolError) -> String {
    let usd = spent(e);
    if usd > 0.0 { format!("（这次已经花了约 ${usd:.3}。）") } else { String::new() }
}

/// 问站主：报价（报不出是 None）、为什么问
type Ask<'a> = dyn Fn(Option<&Quote>, &str) -> Result<(), String> + 'a;

/// 一次花钱的调用要的东西
pub(crate) struct Bill<'a> {
    pub engine: &'a Engine,
    pub name: &'a str,
    pub input: &'a Value,
    pub context: &'a Context,
    pub cancelled: &'a (dyn Fn() -> bool + Sync),
    /// 照报价占月上限（开发版不占，交回 `None`）
    pub reserve: &'a dyn Fn(&Quote) -> Result<Option<Hold>, String>,
    /// 引擎说要先问：报价（算不出是 `None`）和为什么。站主答应了是 `Ok`，不答应、问不了是 `Err`
    pub ask: &'a Ask<'a>,
}

impl Bill<'_> {
    /// 交回做完的或引擎报的错（不会是 [`Called::Quote`]）。引擎返回前已记账，占着的额度到这时才放
    ///
    /// 每次都带着这次报价当上限（`max_usd`）：调的时候变贵、过了门槛，引擎一分不花交回来，按新价重占、重问。
    /// `denied`（预占撞上别的进程）没发过请求的重来一次；已经花了一部分的（长录音转到一半，实际比报价贵）照实退回：
    /// 再调一次就按剩下的重新报价、重新过门槛
    pub(crate) fn run(&self) -> Result<Called, String> {
        let mut agreed: Option<f64> = None;
        let mut denied = false;
        for _ in 0..ROUNDS {
            let options = |yes, max_usd| Options { yes, max_usd, cancelled: Some(self.cancelled), timeout: Some(CALL_TIMEOUT), ..Default::default() };
            let (quote, why, confirm) = match self.engine.quote(self.name, self.input, self.context, &options(false, None))? {
                Quoted::Failed(e) => return Ok(Called::Failed(e)),
                Quoted::Ready { quote, why, confirm } => (quote, why, confirm),
            };
            let usd = quote.as_ref().map(|q| q.usd);
            if usd.is_some_and(|n| !n.is_finite() || n < 0.0) {
                return Err(format!("{} 的报价读不了，没有调。", self.name));
            }
            let _hold = match &quote {
                Some(q) if q.usd > 0.0 => (self.reserve)(q)?,
                _ => None,
            };
            // 算不出价钱的每次都要问；站主答应过的数，再报价没超过就不重问
            let confirm = confirm || usd.is_none();
            if confirm && !agreed.zip(usd).is_some_and(|(a, n)| n <= a) {
                (self.ask)(quote.as_ref(), why.as_deref().unwrap_or(""))?;
                agreed = usd;
                // 卡片放了太久，占着的额度过期了：重新报价、重占，答应过的价不重问
                if _hold.as_ref().is_some_and(|hold| !hold.is_live().unwrap_or(false)) {
                    continue;
                }
            }
            if (self.cancelled)() {
                return Err("已叫停，没有调、没花钱。".into());
            }
            match self.engine.call(self.name, self.input, self.context, &options(confirm, usd))? {
                Called::Quote { .. } => continue,
                Called::Failed(e) if e.kind == "denied" && !denied && spent(&e) == 0.0 => denied = true,
                done => return Ok(done),
            }
        }
        Err(format!("{} 的报价一直在变，没有调。等一会儿再试。", self.name))
    }
}
