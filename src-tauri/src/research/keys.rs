//! 旧事实调查留下、别处还在用的：搜索的单价（`research.settings` 的 `prices`）、DeepSeek 和 Tavily 两把密钥、
//! 经网关发一个预设（概念研究）、按对话的接口挑搜索（概念研究）。
//!
//! 2.0.0 第 16 期（`decisions/0069`）事实调查的流程和 16 个命令拿掉了；设置的键照旧是 `research.settings`
//! （可信度名单在它的 `trust` 字段里，`report::commands::trust_in`），这里只读 `prices`，别的键原样留着。

use std::sync::Arc;

use research_engine::ports::{Model, Search};
use serde::Deserialize;

use super::meter::Meter;
use crate::AppState;
use crate::agent::secret::{ApiKey, Secret};
use crate::agent::usage::Prices;
use crate::agent::{self as format_agent, AgentState};
use crate::gateway::catalog::Pick;

const SETTINGS_KEY: &str = "research.settings";

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// 单价覆盖：模型的价只在「模型预设」里填（读的时候清掉），搜索的单价照旧
    pub prices: Prices,
}

pub(crate) fn settings(state: &AppState) -> Settings {
    let mut s: Settings = format_agent::setting(state, SETTINGS_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    s.prices.models.clear();
    s
}

/// DeepSeek、Tavily 的密钥（别的几把在 `agent`、`concept::keys`、`gateway::keys`）
pub struct ResearchState {
    deepseek: Secret,
    tavily: Secret,
}

impl Default for ResearchState {
    fn default() -> Self {
        let official = format_agent::official();
        ResearchState { deepseek: Secret::for_key(ApiKey::Deepseek, official), tavily: Secret::for_key(ApiKey::Tavily, official) }
    }
}

pub(crate) fn key_saved_setting(which: ApiKey) -> &'static str {
    match which {
        ApiKey::Anthropic => format_agent::KEY_SAVED,
        ApiKey::Deepseek => "research.key_saved.deepseek",
        ApiKey::Tavily => "research.key_saved.tavily",
        // v0.4 概念研究的两把（`concept::keys`）
        ApiKey::Openai | ApiKey::Mathpix => crate::concept::keys::saved_setting(which),
        // 1.1.0 起模型网关的（`gateway::keys`）
        ApiKey::Google | ApiKey::Meta | ApiKey::Aliyun | ApiKey::Stepfun | ApiKey::Kimi | ApiKey::Openrouter => crate::gateway::keys::saved_setting(which),
    }
}

pub(crate) fn secret_of<'a>(which: ApiKey, agent: &'a AgentState, research: &'a ResearchState) -> &'a Secret {
    match which {
        ApiKey::Anthropic => agent.secret(),
        ApiKey::Deepseek => &research.deepseek,
        ApiKey::Tavily => &research.tavily,
        ApiKey::Openai | ApiKey::Mathpix => crate::concept::keys::secret(which),
        ApiKey::Google | ApiKey::Meta | ApiKey::Aliyun | ApiKey::Stepfun | ApiKey::Kimi | ApiKey::Openrouter => crate::gateway::keys::gateway_secret(which),
    }
}

/// 填没填（钥匙串里有、或设置里记着存过）
pub(crate) fn key_known(state: &AppState, agent: &AgentState, research: &ResearchState, which: ApiKey) -> bool {
    secret_of(which, agent, research).known_present(format_agent::setting(state, key_saved_setting(which)).as_deref() == Some("1"))
}

pub(crate) fn key_load(which: ApiKey, agent: &AgentState, research: &ResearchState) -> Result<String, String> {
    secret_of(which, agent, research).load()?.ok_or_else(|| format!("还没有填 {} 的 API 密钥。到「设置 › 密钥与费用」填写后再试。", which.label()))
}

/// 一个预设经网关发（1.3.4，`gateway::port`）：密钥从这里的几把里取，Vertex 用 gcloud 的 ADC
pub(crate) fn port_for(state: &AppState, agent: &AgentState, research: &ResearchState, pick: Pick) -> Result<Box<dyn Model>, String> {
    use crate::gateway::http::{Credential, HttpModel};
    let credential = match crate::gateway::keys::key_of(pick.model.provider) {
        Some(k) => Credential::Key(key_load(k, agent, research)?),
        None => Credential::Adc,
    };
    let vertex = crate::gateway::commands::vertex_config(state);
    let model = HttpModel::new(pick.model, credential, Some(&vertex)).map_err(|e| e.message)?;
    let mut meter = crate::gateway::meter::Meter::new(&state.paths.root, format_agent::budget(state), settings(state).prices);
    meter.free = crate::gateway::commands::free(state);
    Ok(Box::new(crate::gateway::port::ResearchPort { model: Box::new(model), pick, meter }))
}

/// 检索（1.3.4）：和对话一样，`chat` 这个接口自带的 → 「联网搜索」预设的 → Tavily → 借别的接口的
pub(crate) fn search_for(state: &AppState, agent: &AgentState, research: &ResearchState, chat: crate::gateway::Provider, meter: &Arc<Meter>) -> Option<Box<dyn Search>> {
    let key = |k: ApiKey| if key_known(state, agent, research, k) { key_load(k, agent, research).ok() } else { None };
    let vertex = crate::gateway::commands::vertex_config(state);
    let vertex = (vertex.is_set() && crate::gateway::vertex::adc_present()).then_some(vertex);
    let ready = |p: crate::gateway::Provider| match crate::gateway::keys::key_of(p) {
        Some(k) => key_known(state, agent, research, k),
        None => vertex.is_some(),
    };
    let searchers = crate::gateway::presets::load(state).searchers(chat, ready);
    let setup = crate::web::Setup { root: &state.paths.root, real: true, searchers, key: &key, vertex: vertex.clone(), budget_usd: meter.budget_usd, prices: meter.prices.clone(), conversation: None, seen: Vec::new() };
    crate::web::search_for(&setup, meter)
}

pub fn manage(app: &tauri::App) {
    use tauri::Manager;
    app.manage(ResearchState::default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_still_give_the_search_prices() {
        // 旧事实调查存的整份设置：别的键不管，单价照读
        let s: Settings = serde_json::from_str(r#"{"planner":{"provider":"anthropic","model":"x"},"tavilyDepth":"basic","prices":{"tavilyCreditUsd":0.01},"trust":{"tiers":{}}}"#).unwrap();
        assert!((s.prices.tavily_credit() - 0.01).abs() < 1e-12);
        let empty: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Settings::default());
    }
}
