//! 设置 › API 接口、设置 › 模型预设、输入框下面的预设和用量圈用的命令（`model_*`、`usage_*`）。1.3.4 起是预设制（`decisions/0051`）。
//!
//! - API 接口：九个接口的密钥（Vertex AI 是项目、区域和 gcloud 登录），Tavily、Mathpix 两把别的密钥；Google、Vertex 能标「用免费额度」
//!   （`model.free`：账本记 0、不占月上限）。只管存取和更新，不列模型。
//! - 模型预设：模型（站主手填，Pith 先填好推荐的）、预设、用在哪、人民币汇率（`presets`）。
//! - 一回最多几轮（`chat.rounds`）。
//! - 用量：本月合计、各家、各用途、缓存命中、最近几笔（都从账本算，不存别处）。
//! - 以前的「默认模型」（`model.prefs`）、「每个模型的思考」（`model.thinking`）、「刷新拿到的模型」（`model.discovered`）不再读，启动时 `presets::on_startup` 删掉。

use serde::Serialize;
use crate::AppHandle;
use tauri::State;

use super::catalog::{self, ModelDef, Pick};
use super::presets::{self, Preset, Setup, Slot};
use super::vertex::{self, VertexConfig};
use super::{Provider, keys};
use crate::AppState;
use crate::agent::secret::{ApiKey, Place};
use crate::agent::usage::{Call, Ledger};

/// 一回最多几轮（1.3.2，`decisions/0048`）
const ROUNDS_KEY: &str = "chat.rounds";
pub const FREE_KEY: &str = "model.free";

/// 对话一回最多几轮：设置里存的（5–200），没存过是 40
pub fn rounds(state: &AppState) -> usize {
    use crate::harness::{ROUNDS_DEFAULT, ROUNDS_MAX, ROUNDS_MIN};
    crate::agent::setting(state, ROUNDS_KEY).and_then(|v| v.parse::<usize>().ok()).filter(|n| (ROUNDS_MIN..=ROUNDS_MAX).contains(n)).unwrap_or(ROUNDS_DEFAULT)
}

/// 用免费额度的几家
pub fn free(state: &AppState) -> Vec<Provider> {
    crate::agent::setting(state, FREE_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

pub fn vertex_config(state: &AppState) -> VertexConfig {
    VertexConfig { project: crate::agent::setting(state, vertex::PROJECT_KEY).unwrap_or_default(), location: crate::agent::setting(state, vertex::LOCATION_KEY).unwrap_or_else(|| vertex::DEFAULT_LOCATION.into()) }
}

/// 这个接口能不能用：填了密钥；Vertex 是填了项目、有 ADC
pub fn ready(app: &AppHandle, state: &AppState, p: Provider) -> bool {
    match keys::key_of(p) {
        Some(k) => keys::present(app, k),
        None => vertex_config(state).is_set() && vertex::adc_present(),
    }
}

/// 没有对话的事（导入文献库）用哪个模型、思考多深：那一格的接口没填密钥就用「日常」（2.0.0 第 15 期以前退回「对话」那一格）。开发版不看密钥
pub fn pick(app: &AppHandle, state: &AppState, slot: Slot) -> Pick {
    let real = crate::agent::use_real_model();
    let s = presets::load(state);
    s.pick_ready(slot, s.daily(), |p| !real || ready(app, state, p))
}

/// 一回用到的几个模型：`preset` 是主角色这一回用的预设（`run::speaker_preset`；空的用「日常」），子代理照它们那几格
pub fn picks(app: &AppHandle, state: &AppState, preset: Option<&str>) -> presets::Picks {
    let real = crate::agent::use_real_model();
    presets::load(state).picks(preset, |p| !real || ready(app, state, p))
}

/// 联网搜索用谁：主角色的接口上最便宜的预设、「联网搜索」那一格的预设、别的填了密钥的接口上最便宜的预设
pub fn searchers(app: &AppHandle, state: &AppState, chat: Provider) -> crate::web::Searchers {
    presets::load(state).searchers(chat, |p| ready(app, state, p))
}

/// 这个预设能发请求的模型（真接口）。开发版、测试别处各有模拟的
pub fn http_model(app: &AppHandle, state: &AppState, pick: Pick) -> Result<Box<dyn super::Model>, String> {
    let credential = match keys::key_of(pick.model.provider) {
        Some(k) => super::http::Credential::Key(keys::load(app, k)?),
        None => super::http::Credential::Adc,
    };
    let vertex = vertex_config(state);
    Ok(Box::new(super::http::HttpModel::new(pick.model, credential, Some(&vertex)).map_err(|e| e.message)?))
}

/// 开发版、测试用模拟的模型，都能用；真接口看 [`ready`]
pub fn usable(app: &AppHandle, state: &AppState, p: Provider) -> bool {
    !crate::agent::use_real_model() || ready(app, state, p)
}

/// 这个预设的模型：真接口经 [`http_model`]；开发版、测试是照 `harness::brain` 演的模拟模型
pub fn build(app: &AppHandle, state: &AppState, pick: Pick) -> Result<Box<dyn super::Model>, String> {
    if !crate::agent::use_real_model() {
        let mut m = super::mock::MockModel::with_brain(pick.model, crate::harness::brain::brain());
        m.delay = if cfg!(test) { std::time::Duration::ZERO } else { std::time::Duration::from_millis(35) };
        return Ok(Box::new(m));
    }
    http_model(app, state, pick)
}

/// 别处要用模型做一件小事（1.3.0 第 5 期：导入文献库时读 PDF 的第一页）：「导入文献库」那一格的预设、账本和月上限（和对话同一本账）
pub fn default_model(app: &AppHandle) -> Result<(Box<dyn super::Model>, super::meter::Meter), String> {
    use tauri::Manager;
    let state: State<AppState> = app.state();
    let main = pick(app, &state, Slot::Import);
    if !usable(app, &state, main.model.provider) {
        return Err(not_ready(main.model.provider));
    }
    let model = build(app, &state, main)?;
    let mut meter = super::meter::Meter::new(&state.paths.root, crate::agent::budget(&state), crate::research::keys::settings(&state).prices);
    meter.free = free(&state);
    Ok((model, meter))
}

/// 接口没填密钥时的话
pub fn not_ready(p: Provider) -> String {
    match p {
        Provider::Vertex => "Vertex AI 还不能用：到「设置 › API 接口」填项目 ID，并在终端里跑一次 gcloud auth application-default login。".into(),
        p => format!("还没有填 {} 的密钥。到「设置 › API 接口」填好，或者在「设置 › 模型预设」换一个预设。", p.label()),
    }
}

// ---------- 给设置页看的 ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderView {
    id: Provider,
    label: &'static str,
    ready: bool,
    /// 用哪把密钥（Vertex 没有）
    key: Option<ApiKey>,
    key_place: Option<Place>,
    /// 按人民币计价（中国的几家）；界面上只标一个 ¥（1.3.5 规则 0，不写说明）
    cny: bool,
    /// 标成用免费额度（只有 Google、Vertex 能标）
    free: Option<bool>,
    /// 清单里有几个模型在这个接口上
    models: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyView {
    which: ApiKey,
    label: &'static str,
    has: bool,
    place: Place,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VertexView {
    project: String,
    location: String,
    adc: bool,
    gcloud: bool,
}

/// 装好的 `engine`（2.0.0，`crate::engines`）：版本、给模型几个工具；没装是 None
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineView {
    version: Option<String>,
    tools: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelView {
    id: String,
    label: String,
    def: ModelDef,
    /// 接口能不能用
    ready: bool,
    /// 哪几个预设在用它
    presets: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetView {
    #[serde(flatten)]
    preset: Preset,
    model_label: String,
    provider: Option<Provider>,
    /// 实际发的强度（预设没写的是模型的默认；能关的关了是 None）
    effort: Option<&'static str>,
    ready: bool,
    /// 用在哪几格
    slots: Vec<Slot>,
    /// 美元单价（入、出），比贵不贵
    input_usd: f64,
    output_usd: f64,
    /// 照模型填的币种写的单价（中国的几家是人民币），给站主看
    currency: catalog::Currency,
    input: f64,
    output: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotView {
    id: Slot,
    label: &'static str,
    preset: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    /// 开发版、测试：模拟模型，不联网、不花钱
    mock: bool,
    providers: Vec<ProviderView>,
    /// 不是模型接口、但在「API 接口」填的密钥（Tavily、Mathpix）
    other_keys: Vec<KeyView>,
    vertex: VertexView,
    engine: EngineView,
    models: Vec<ModelView>,
    presets: Vec<PresetView>,
    slots: Vec<SlotView>,
    cny_per_usd: f64,
    budget_usd: f64,
    /// 对话一回最多几轮
    rounds: usize,
}

pub fn status(app: &AppHandle, state: &AppState) -> ModelStatus {
    let s = presets::load(state);
    let free = free(state);
    let mock = !crate::agent::use_real_model();
    let ready_of = |p: Provider| ready(app, state, p);
    let providers = Provider::ALL
        .into_iter()
        .map(|p| ProviderView {
            id: p,
            label: p.label(),
            ready: ready_of(p),
            key: keys::key_of(p),
            key_place: keys::key_of(p).map(|k| keys::secret(app, k).place()),
            cny: p.chinese(),
            free: matches!(p, Provider::Google | Provider::Vertex).then(|| free.contains(&p)),
            models: s.defs.iter().filter(|d| d.provider == p).count(),
        })
        .collect();
    let other = |which: ApiKey| KeyView { which, label: which.label(), has: keys::present(app, which), place: keys::secret(app, which).place() };
    let v = vertex_config(state);
    ModelStatus {
        mock,
        providers,
        other_keys: vec![other(ApiKey::Tavily), other(ApiKey::Mathpix)],
        vertex: VertexView { project: v.project, location: v.location, adc: vertex::adc_present(), gcloud: vertex::find_gcloud().is_some() },
        engine: {
            let c = crate::engines::catalog();
            EngineView { version: c.version.clone(), tools: c.tools.len() }
        },
        models: s.defs.iter().map(|d| ModelView { id: d.id(), label: d.label().to_string(), def: d.clone(), ready: mock || ready_of(d.provider), presets: s.presets.iter().filter(|p| p.model == d.id()).map(|p| p.name.clone()).collect() }).collect(),
        presets: s.presets.iter().map(|p| preset_view(&s, p, mock || p.spec().is_some_and(|m| ready_of(m.provider)))).collect(),
        slots: Slot::ALL.into_iter().map(|x| SlotView { id: x, label: x.label(), preset: s.slots.get(&x).cloned().unwrap_or_default() }).collect(),
        cny_per_usd: s.cny_per_usd,
        budget_usd: crate::agent::budget(state),
        rounds: rounds(state),
    }
}

fn preset_view(s: &Setup, p: &Preset, ready: bool) -> PresetView {
    let pick = p.pick();
    let m = p.spec();
    let def = s.defs.iter().find(|d| d.id() == p.model);
    PresetView {
        preset: p.clone(),
        model_label: m.map(|m| m.label.to_string()).unwrap_or_else(|| format!("（清单里没有 {}）", p.model)),
        provider: m.map(|m| m.provider),
        effort: pick.and_then(|x| x.effort),
        ready,
        slots: s.slots.iter().filter(|(_, v)| **v == p.id).map(|(k, _)| *k).collect(),
        input_usd: m.map(|m| m.price.base.input).unwrap_or(0.0),
        output_usd: m.map(|m| m.price.base.output).unwrap_or(0.0),
        currency: def.map(|d| d.currency).unwrap_or_default(),
        input: def.map(|d| d.input).unwrap_or(0.0),
        output: def.map(|d| d.output).unwrap_or(0.0),
    }
}

fn with_presets(app: &AppHandle, state: &AppState, f: impl FnOnce(&rusqlite::Connection) -> Result<Setup, String>) -> Result<ModelStatus, String> {
    state.with_db(|c| f(c).map(|_| ()))?;
    Ok(status(app, state))
}

#[tauri::command(async)]
pub fn model_status(app: AppHandle, state: State<AppState>) -> ModelStatus {
    status(&app, &state)
}

/// 存一个模型（`old`：改之前的 id，新加的空着）
#[tauri::command(async)]
pub fn model_def_save(app: AppHandle, state: State<AppState>, def: ModelDef, old: Option<String>) -> Result<ModelStatus, String> {
    with_presets(&app, &state, |c| presets::save_def(c, def, old.as_deref()))
}

#[tauri::command(async)]
pub fn model_def_delete(app: AppHandle, state: State<AppState>, id: String) -> Result<ModelStatus, String> {
    with_presets(&app, &state, |c| presets::delete_def(c, &id))
}

#[tauri::command(async)]
pub fn model_preset_save(app: AppHandle, state: State<AppState>, preset: Preset) -> Result<ModelStatus, String> {
    with_presets(&app, &state, |c| presets::save_preset(c, preset))
}

#[tauri::command(async)]
pub fn model_preset_delete(app: AppHandle, state: State<AppState>, id: String) -> Result<ModelStatus, String> {
    with_presets(&app, &state, |c| presets::delete_preset(c, &id))
}

/// 某一格用哪个预设（输入框下面换的是这段对话的，`chat_set_preset`）
#[tauri::command(async)]
pub fn model_slot_set(app: AppHandle, state: State<AppState>, slot: Slot, preset: String) -> Result<ModelStatus, String> {
    with_presets(&app, &state, |c| presets::set_slot(c, slot, &preset))
}

/// 人民币汇率（1 美元 = 多少元）
#[tauri::command(async)]
pub fn model_rate_set(app: AppHandle, state: State<AppState>, cny_per_usd: f64) -> Result<ModelStatus, String> {
    with_presets(&app, &state, |c| presets::set_rate(c, cny_per_usd))
}

/// 对话一回最多几轮（5–200）
#[tauri::command(async)]
pub fn model_rounds_set(app: AppHandle, state: State<AppState>, rounds: usize) -> Result<ModelStatus, String> {
    use crate::harness::{ROUNDS_MAX, ROUNDS_MIN};
    if !(ROUNDS_MIN..=ROUNDS_MAX).contains(&rounds) {
        return Err(format!("一回最多几轮要在 {ROUNDS_MIN} 到 {ROUNDS_MAX} 之间。"));
    }
    state.with_db(|c| crate::metadata::put_setting(c, ROUNDS_KEY, Some(&rounds.to_string())))?;
    Ok(status(&app, &state))
}

/// 标一家用免费额度（Google、Vertex）
#[tauri::command(async)]
pub fn model_free_set(app: AppHandle, state: State<AppState>, provider: Provider, free: bool) -> Result<ModelStatus, String> {
    if !matches!(provider, Provider::Google | Provider::Vertex) {
        return Err("只有 Gemini 和 Vertex AI 能标免费额度。".into());
    }
    let mut list = self::free(&state);
    list.retain(|p| *p != provider);
    if free {
        list.push(provider);
    }
    let json = serde_json::to_string(&list).map_err(|e| e.to_string())?;
    state.with_db(|c| crate::metadata::put_setting(c, FREE_KEY, Some(&json)))?;
    Ok(status(&app, &state))
}

/// 填一把密钥。Mathpix 要两项：`key` 是 app_id，`app_key` 是 app_key
#[tauri::command(async)]
pub fn model_key_set(app: AppHandle, state: State<AppState>, which: ApiKey, key: String, app_key: Option<String>) -> Result<ModelStatus, String> {
    let value = if which == ApiKey::Mathpix { crate::concept::keys::mathpix_pair(&key, app_key.as_deref().unwrap_or("")) } else { key };
    keys::save(&app, which, &value)?;
    Ok(status(&app, &state))
}

#[tauri::command(async)]
pub fn model_key_clear(app: AppHandle, state: State<AppState>, which: ApiKey) -> Result<ModelStatus, String> {
    keys::clear(&app, which)?;
    Ok(status(&app, &state))
}

#[tauri::command(async)]
pub fn model_vertex_set(app: AppHandle, state: State<AppState>, config: VertexConfig) -> Result<ModelStatus, String> {
    config.check()?;
    state.with_db(|c| {
        let tx = crate::common::Tx::begin(c)?;
        crate::metadata::put_setting(c, vertex::PROJECT_KEY, Some(config.project.trim()).filter(|s| !s.is_empty()))?;
        crate::metadata::put_setting(c, vertex::LOCATION_KEY, Some(config.location.trim()).filter(|s| !s.is_empty()))?;
        tx.commit()
    })?;
    vertex::token().forget();
    Ok(status(&app, &state))
}

// ---------- 用量 ----------

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Slice {
    pub key: String,
    pub label: String,
    pub usd: f64,
    pub calls: u64,
}

#[derive(Serialize, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct CacheView {
    /// 没命中缓存的输入
    pub input: u64,
    pub read: u64,
    pub write: u64,
    /// 命中的占全部输入的比例（0–1）
    pub hit_rate: f64,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummary {
    pub month: String,
    pub spent_usd: f64,
    pub budget_usd: f64,
    pub mock: bool,
    pub ledger_error: Option<String>,
    pub by_provider: Vec<Slice>,
    pub by_purpose: Vec<Slice>,
    /// 本月每天花了多少（1 号起）
    pub days: Vec<f64>,
    pub cache: CacheView,
    /// 最近的调用，新的在前（最多 20 笔，含模拟的）
    pub recent: Vec<Call>,
    /// 只算这段对话（给了对话 uid 时）
    pub conversation_usd: Option<f64>,
}

pub fn provider_label(p: &str) -> String {
    match p {
        "anthropic" => "Anthropic",
        "openai" => "OpenAI",
        "openai_compatible" | "deepseek" => "DeepSeek",
        "google" => "Gemini",
        "vertex" => "Vertex AI",
        "meta" => "Meta",
        "aliyun" => "阿里云百炼",
        "stepfun" => "阶跃星辰",
        "kimi" => "Kimi",
        "openrouter" => "OpenRouter",
        "tavily" => "Tavily",
        "mathpix" => "Mathpix",
        other => other,
    }
    .to_string()
}

pub fn purpose_label(p: &str) -> &'static str {
    match p {
        "chat" => "对话",
        "chat_subagent" => "子代理",
        "chat_guest" => "请来的角色",
        "chat_task" => "后台的活",
        "chat_web" => "联网",
        "model_probe" => "刷新模型清单",
        "extract" | "plan" => "排版",
        p if p.starts_with("research") => "事实调查",
        "pdf_mathpix" => "PDF 识别",
        "web_tavily" => "Tavily 搜索",
        p if p.starts_with("concept") || p.starts_with("mathpix") => "概念研究",
        _ => "其他",
    }
}

fn slices(calls: &[&Call], key: impl Fn(&Call) -> (String, String)) -> Vec<Slice> {
    let mut out: Vec<Slice> = Vec::new();
    for c in calls {
        let (k, label) = key(c);
        match out.iter_mut().find(|s| s.key == k) {
            Some(s) => {
                s.usd += c.cost_usd;
                s.calls += 1;
            }
            None => out.push(Slice { key: k, label, usd: c.cost_usd, calls: 1 }),
        }
    }
    out.sort_by(|a, b| b.usd.total_cmp(&a.usd));
    out
}

/// 从账本算本月的用量（`month` 是 "2026-11"）
pub fn summarize(ledger: &Ledger, month: &str, budget_usd: f64, mock: bool, conversation: Option<&str>) -> UsageSummary {
    let (all, ledger_error) = match ledger.all() {
        Ok(a) => (a, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let this: Vec<&Call> = all.iter().filter(|c| !c.mock && c.at.starts_with(month)).collect();
    let mut days = vec![0.0; 31];
    for c in &this {
        if let Some(d) = c.at.get(8..10).and_then(|d| d.parse::<usize>().ok()).filter(|d| (1..=31).contains(d)) {
            days[d - 1] += c.cost_usd;
        }
    }
    // 这个月：到今天；以前的月：到最后一天有花销的
    let now = crate::text::now_iso();
    let today = now.get(8..10).and_then(|d| d.parse::<usize>().ok()).filter(|_| now.starts_with(month));
    let last_spent = days.iter().rposition(|v| *v > 0.0).map_or(0, |i| i + 1);
    days.truncate(today.unwrap_or(last_spent).max(last_spent));
    let models: Vec<&&Call> = this.iter().filter(|c| c.kind == crate::agent::usage::KIND_MODEL).collect();
    let (input, read, write) = models.iter().fold((0, 0, 0), |(i, r, w), c| (i + c.tokens.input, r + c.tokens.cache_read, w + c.tokens.cache_write));
    let total = input + read + write;
    let mut recent: Vec<Call> = all.iter().rev().take(20).cloned().collect();
    recent.iter_mut().for_each(|c| c.request_id = None);
    UsageSummary {
        month: month.to_string(),
        spent_usd: this.iter().map(|c| c.cost_usd).sum(),
        budget_usd,
        mock,
        ledger_error,
        by_provider: slices(&this, |c| (c.provider.clone(), provider_label(&c.provider))),
        by_purpose: slices(&this, |c| (purpose_label(&c.purpose).to_string(), purpose_label(&c.purpose).to_string())),
        days,
        cache: CacheView { input, read, write, hit_rate: if total > 0 { read as f64 / total as f64 } else { 0.0 } },
        recent,
        conversation_usd: conversation.map(|u| all.iter().filter(|c| !c.mock && c.conversation.as_deref() == Some(u)).map(|c| c.cost_usd).sum()),
    }
}

#[tauri::command(async)]
pub fn usage_summary(state: State<AppState>, conversation: Option<String>) -> UsageSummary {
    let now = crate::text::now_iso();
    summarize(&Ledger::new(&state.paths.root), now.get(..7).unwrap_or(""), crate::agent::budget(&state), !crate::agent::use_real_model(), conversation.as_deref())
}
