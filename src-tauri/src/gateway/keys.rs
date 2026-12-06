//! 模型网关用的密钥：Anthropic、OpenAI、DeepSeek 沿用以前的（排版 Agent、概念研究、事实调查各存的那一把，一家一把、几处共用），
//! 1.1.0 加 Google 一把（Gemini 的 API Key），1.3.4 加 Meta、阿里云百炼、阶跃星辰、Kimi、OpenRouter 五把（`decisions/0051`）。
//! Vertex AI 不用密钥，用 gcloud 的 ADC（`vertex`）。存法照 `agent::secret`：正式版钥匙串，开发版、测试在内存或
//! `PITH_API_KEY_FILE` 的文件里。

use std::sync::OnceLock;

use crate::AppHandle;
use tauri::Manager;

use super::Provider;
use crate::AppState;
use crate::agent::AgentState;
use crate::agent::secret::{ApiKey, Secret};
use crate::research::keys::{ResearchState, key_saved_setting, secret_of};

/// 网关自己管的几把（别的几把在排版 Agent、事实调查、概念研究那里）
pub fn gateway_secret(which: ApiKey) -> &'static Secret {
    static GOOGLE: OnceLock<Secret> = OnceLock::new();
    static META: OnceLock<Secret> = OnceLock::new();
    static ALIYUN: OnceLock<Secret> = OnceLock::new();
    static STEPFUN: OnceLock<Secret> = OnceLock::new();
    static OPENROUTER: OnceLock<Secret> = OnceLock::new();
    static KIMI: OnceLock<Secret> = OnceLock::new();
    let cell = match which {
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
        _ => "model.key_saved.google",
    }
}

/// 这个接口用哪把密钥（Vertex 没有）
pub fn key_of(p: Provider) -> Option<ApiKey> {
    match p {
        Provider::Anthropic => Some(ApiKey::Anthropic),
        Provider::Openai => Some(ApiKey::Openai),
        Provider::Google => Some(ApiKey::Google),
        Provider::Vertex => None,
        Provider::Meta => Some(ApiKey::Meta),
        Provider::Aliyun => Some(ApiKey::Aliyun),
        Provider::Stepfun => Some(ApiKey::Stepfun),
        Provider::Kimi => Some(ApiKey::Kimi),
        Provider::Deepseek => Some(ApiKey::Deepseek),
        Provider::Openrouter => Some(ApiKey::Openrouter),
    }
}

pub fn secret<'a>(app: &'a AppHandle, which: ApiKey) -> &'a Secret {
    // 几把密钥都活在 Tauri 管着的状态里（排版 Agent、事实调查各一份，概念研究、网关的在进程级的静态变量里）
    let agent: tauri::State<'a, AgentState> = app.state();
    let research: tauri::State<'a, ResearchState> = app.state();
    secret_of(which, agent.inner(), research.inner())
}

/// 填过没有（不读钥匙串）
pub fn present(app: &AppHandle, which: ApiKey) -> bool {
    let (state, agent, research) = (app.state::<AppState>(), app.state::<AgentState>(), app.state::<ResearchState>());
    present_in(&state, &agent, &research, which)
}

pub fn load(app: &AppHandle, which: ApiKey) -> Result<String, String> {
    load_from(&app.state::<AgentState>(), &app.state::<ResearchState>(), which)
}

/// 同 [`present`]，给手里只有这几份状态的（概念研究的命令和它的测试）：钥匙串里有、或设置里记着存过
pub fn present_in(state: &AppState, agent: &AgentState, research: &ResearchState, which: ApiKey) -> bool {
    let saved = crate::agent::setting(state, key_saved_setting(which)).as_deref() == Some("1");
    secret_of(which, agent, research).known_present(saved)
}

/// 同 [`load`]
pub fn load_from(agent: &AgentState, research: &ResearchState, which: ApiKey) -> Result<String, String> {
    secret_of(which, agent, research).load()?.ok_or_else(|| format!("还没有填 {} 的 API 密钥。到「设置 › API 接口」填写后再试。", which.label()))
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
