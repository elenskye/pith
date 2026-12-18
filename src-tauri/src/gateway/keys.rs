//! 模型网关用的密钥：Anthropic、OpenAI、DeepSeek、Mathpix 沿用以前的（v0.2、v0.4 概念研究、v0.3 事实调查当初各存的那一把，一家一把、几处共用），
//! 1.1.0 加 Google 一把（Gemini 的 API Key），1.3.4 加 Meta、阿里云百炼、阶跃星辰、Kimi、OpenRouter 五把。
//! DeepSeek 那一把活在 Tauri 管着的 `KeyState` 里，「填过没有」的设置键照旧是 `research.key_saved.deepseek`。
//! 存法照 `agent::secret`：正式版钥匙串，开发版、测试在内存或 `PITH_API_KEY_FILE` 的文件里。

use std::sync::OnceLock;

use crate::AppHandle;
use tauri::Manager;

use super::Provider;
use crate::AppState;
use crate::agent::AgentState;
use crate::agent::secret::{ApiKey, Secret};

/// DeepSeek 的密钥（别的几把在 `agent` 和下面的 `gateway_secret`、`openai_or_mathpix`）
pub struct KeyState {
    deepseek: Secret,
}

impl Default for KeyState {
    fn default() -> Self {
        let official = crate::agent::official();
        KeyState { deepseek: Secret::for_key(ApiKey::Deepseek, official) }
    }
}

pub fn manage(app: &crate::App) {
    app.manage(KeyState::default());
}

/// 「填过没有」记在哪个设置键
pub(crate) fn key_saved_setting(which: ApiKey) -> &'static str {
    match which {
        ApiKey::Anthropic => crate::agent::KEY_SAVED,
        ApiKey::Deepseek => "research.key_saved.deepseek",
        // v0.4 概念研究存的两把，设置键沿用
        ApiKey::Openai => "concept.key_saved.openai",
        ApiKey::Mathpix => "concept.key_saved.mathpix",
        ApiKey::Google | ApiKey::Meta | ApiKey::Aliyun | ApiKey::Stepfun | ApiKey::Kimi | ApiKey::Openrouter | ApiKey::Parallel | ApiKey::Qianfan | ApiKey::Openalex | ApiKey::Tavily => saved_setting(which),
    }
}

pub(crate) fn secret_of<'a>(which: ApiKey, agent: &'a AgentState, key_state: &'a KeyState) -> &'a Secret {
    match which {
        ApiKey::Anthropic => agent.secret(),
        ApiKey::Deepseek => &key_state.deepseek,
        ApiKey::Openai | ApiKey::Mathpix => openai_or_mathpix(which),
        ApiKey::Google | ApiKey::Meta | ApiKey::Aliyun | ApiKey::Stepfun | ApiKey::Kimi | ApiKey::Openrouter | ApiKey::Parallel | ApiKey::Qianfan | ApiKey::Openalex | ApiKey::Tavily => gateway_secret(which),
    }
}

/// OpenAI、Mathpix（`app_id:app_key` 一对存在一个条目里）
fn openai_or_mathpix(which: ApiKey) -> &'static Secret {
    static OPENAI: OnceLock<Secret> = OnceLock::new();
    static MATHPIX: OnceLock<Secret> = OnceLock::new();
    let cell = if which == ApiKey::Mathpix { &MATHPIX } else { &OPENAI };
    cell.get_or_init(|| Secret::for_key(which, crate::agent::official()))
}

/// 界面上分两个框填的 Mathpix：拼成一个条目
pub fn mathpix_pair(app_id: &str, app_key: &str) -> String {
    format!("{}:{}", app_id.trim(), app_key.trim())
}

/// 网关自己管的几把（别的几把在 `agent`（Anthropic）、`KeyState` 和上面的 `openai_or_mathpix`）
pub fn gateway_secret(which: ApiKey) -> &'static Secret {
    static GOOGLE: OnceLock<Secret> = OnceLock::new();
    static META: OnceLock<Secret> = OnceLock::new();
    static ALIYUN: OnceLock<Secret> = OnceLock::new();
    static STEPFUN: OnceLock<Secret> = OnceLock::new();
    static OPENROUTER: OnceLock<Secret> = OnceLock::new();
    static KIMI: OnceLock<Secret> = OnceLock::new();
    static PARALLEL: OnceLock<Secret> = OnceLock::new();
    static QIANFAN: OnceLock<Secret> = OnceLock::new();
    static TAVILY: OnceLock<Secret> = OnceLock::new();
    static OPENALEX: OnceLock<Secret> = OnceLock::new();
    let cell = match which {
        ApiKey::Parallel => &PARALLEL,
        ApiKey::Qianfan => &QIANFAN,
        ApiKey::Openalex => &OPENALEX,
        ApiKey::Tavily => &TAVILY,
        ApiKey::Meta => &META,
        ApiKey::Aliyun => &ALIYUN,
        ApiKey::Stepfun => &STEPFUN,
        ApiKey::Openrouter => &OPENROUTER,
        ApiKey::Kimi => &KIMI,
        _ => &GOOGLE,
    };
    cell.get_or_init(|| Secret::for_key(which, crate::agent::official()))
}

/// 「填过没有」记在设置里（正式版不读钥匙串就能显示）
pub fn saved_setting(which: ApiKey) -> &'static str {
    match which {
        ApiKey::Meta => "model.key_saved.meta",
        ApiKey::Aliyun => "model.key_saved.aliyun",
        ApiKey::Stepfun => "model.key_saved.stepfun",
        ApiKey::Openrouter => "model.key_saved.openrouter",
        ApiKey::Kimi => "model.key_saved.kimi",
        ApiKey::Parallel => "web.key_saved.parallel",
        ApiKey::Qianfan => "web.key_saved.qianfan",
        ApiKey::Openalex => "web.key_saved.openalex",
        ApiKey::Tavily => "web.key_saved.tavily",
        _ => "model.key_saved.google",
    }
}

/// 这个接口用哪把密钥
pub fn key_of(p: Provider) -> ApiKey {
    match p {
        Provider::Anthropic => ApiKey::Anthropic,
        Provider::Openai => ApiKey::Openai,
        Provider::Google => ApiKey::Google,
        Provider::Meta => ApiKey::Meta,
        Provider::Aliyun => ApiKey::Aliyun,
        Provider::Stepfun => ApiKey::Stepfun,
        Provider::Kimi => ApiKey::Kimi,
        Provider::Deepseek => ApiKey::Deepseek,
        Provider::Openrouter => ApiKey::Openrouter,
    }
}

pub fn secret<'a>(app: &'a AppHandle, which: ApiKey) -> &'a Secret {
    // 几把密钥都活在 Tauri 管着的状态里（`agent`（Anthropic）、`KeyState` 各一份，OpenAI、Mathpix 和网关的在进程级的静态变量里）
    let agent: tauri::State<'a, AgentState> = app.state();
    let key_state: tauri::State<'a, KeyState> = app.state();
    secret_of(which, agent.inner(), key_state.inner())
}

/// 填过没有（不读钥匙串）
pub fn present(app: &AppHandle, which: ApiKey) -> bool {
    let (state, agent, key_state) = (app.state::<AppState>(), app.state::<AgentState>(), app.state::<KeyState>());
    present_in(&state, &agent, &key_state, which)
}

pub fn load(app: &AppHandle, which: ApiKey) -> Result<String, String> {
    load_from(&app.state::<AgentState>(), &app.state::<KeyState>(), which)
}

/// 后台只读缓存取密钥（绝不触发钥匙串弹窗；文件模式实查文件里有没有这一把）
pub fn load_cached(app: &AppHandle, which: ApiKey) -> Option<String> {
    secret(app, which).load_cached().filter(|k| !k.trim().is_empty())
}

/// 同 [`present`]，给手里只有这几份状态的（解析成文本的命令）：钥匙串里有、或设置里记着存过
pub fn present_in(state: &AppState, agent: &AgentState, key_state: &KeyState, which: ApiKey) -> bool {
    let saved = crate::agent::setting(state, key_saved_setting(which)).as_deref() == Some("1");
    secret_of(which, agent, key_state).known_present(saved)
}

/// 同 [`load`]
pub fn load_from(agent: &AgentState, key_state: &KeyState, which: ApiKey) -> Result<String, String> {
    secret_of(which, agent, key_state).load()?.ok_or_else(|| format!("还没有填 {} 的 API 密钥。到「设置 › API 接口」填写后再试。", which.label()))
}

pub fn save(app: &AppHandle, which: ApiKey, key: &str) -> Result<(), String> {
    secret(app, which).save(key)?;
    let state: tauri::State<AppState> = app.state();
    state.with_db(|c| crate::metadata::put_setting(c, key_saved_setting(which), Some("1")))
}

pub fn clear(app: &AppHandle, which: ApiKey) -> Result<(), String> {
    secret(app, which).clear()?;
    let state: tauri::State<AppState> = app.state();
    state.with_db(|c| crate::metadata::put_setting(c, key_saved_setting(which), None))
}
