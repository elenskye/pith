//! 全 App 共用的 Agent 基础设施：密钥（`secret`）、用量账本与月度上限（`usage`）、真接口 / 模拟开关。
//!
//! 运行方式：只有「应用程序」里用正式数据目录的 Pith 用真模型和钥匙串；
//! 开发版、测试、指定了数据目录的打包版用模拟模型（不联网、不花钱、不碰钥匙串），
//! 要在这些场合用真模型得显式设 `PITH_REAL_MODEL=1`（密钥从 `PITH_API_KEY_FILE` 的文件或界面给）。

pub mod secret;
pub mod usage;

use serde::Serialize;
use tauri::{Manager, State};

use crate::{AppState, paths, text};
use usage::Ledger;

pub const REAL_MODEL_ENV: &str = "PITH_REAL_MODEL";

/// 正式版：发布构建，并且没有用 PITH_DATA_DIR 另指数据目录
pub fn official() -> bool {
    !paths::is_dev() && std::env::var_os(paths::DATA_DIR_ENV).is_none_or(|v| v.is_empty())
}

/// 联网、PDF 转文字也按这个决定用真接口还是模拟接口
pub(crate) fn use_real_model() -> bool {
    official() || std::env::var(REAL_MODEL_ENV).is_ok_and(|v| v == "1")
}

pub struct AgentState {
    secret: secret::Secret,
}

impl Default for AgentState {
    fn default() -> Self {
        AgentState { secret: secret::Secret::new(official()) }
    }
}

impl AgentState {
    /// Anthropic 的密钥（Claude 的网页搜索、抓取也用这一把）
    pub(crate) fn secret(&self) -> &secret::Secret {
        &self.secret
    }
}

// 整个 App 共用月度上限和 Anthropic 的密钥
pub(crate) const BUDGET_KEY: &str = "agent.budget_usd";
pub(crate) const KEY_SAVED: &str = "agent.key_saved";

pub(crate) fn setting(state: &AppState, key: &str) -> Option<String> {
    state.with_db(|c| crate::metadata::setting(c, key)).ok().flatten()
}

pub(crate) fn budget(state: &AppState) -> f64 {
    setting(state, BUDGET_KEY).and_then(|v| v.parse::<f64>().ok()).filter(|v| (usage::MIN_BUDGET_USD..=usage::MAX_BUDGET_USD).contains(v)).unwrap_or(usage::DEFAULT_BUDGET_USD)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatus {
    /// 模拟模型：不联网、不花钱
    mock: bool,
    has_key: bool,
    budget_usd: f64,
    month_spent_usd: f64,
}

fn status(state: &AppState, agent: &AgentState) -> AgentStatus {
    let ledger = Ledger::new(&state.paths.root);
    let now = text::now_iso();
    let month = now.get(..7).unwrap_or("");
    let preset = crate::gateway::presets::load(state);
    let pick = preset.pick(crate::gateway::presets::Slot::Chat);
    AgentStatus {
        mock: !use_real_model(),
        has_key: match crate::gateway::keys::key_of(pick.model.provider) {
            None => true,
            Some(secret::ApiKey::Anthropic) => agent.secret.known_present(setting(state, KEY_SAVED).as_deref() == Some("1")),
            Some(k) => setting(state, crate::gateway::keys::key_saved_setting(k)).as_deref() == Some("1") || std::env::var_os(secret::KEY_FILE_ENV).is_some_and(|v| !v.is_empty()),
        },
        budget_usd: budget(state),
        month_spent_usd: ledger.month_total(month).unwrap_or(0.0),
    }
}

#[tauri::command(async)]
pub fn agent_status(state: State<AppState>, agent: State<AgentState>) -> AgentStatus {
    status(&state, &agent)
}

#[tauri::command(async)]
pub fn agent_budget_set(state: State<AppState>, agent: State<AgentState>, usd: f64) -> Result<AgentStatus, String> {
    if !usd.is_finite() || !(usage::MIN_BUDGET_USD..=usage::MAX_BUDGET_USD).contains(&usd) {
        return Err(format!("月度上限要在 ${:.0} 到 ${:.0} 之间。", usage::MIN_BUDGET_USD, usage::MAX_BUDGET_USD));
    }
    let v = format!("{:.2}", usd);
    state.with_db(|c| crate::metadata::put_setting(c, BUDGET_KEY, Some(&v)))?;
    Ok(status(&state, &agent))
}

pub fn manage(app: &crate::App) {
    app.manage(AgentState::default());
}

#[cfg(test)]
mod tests {
    use super::usage;

    #[test]
    fn parallel_requests_hold_their_worst_case_under_the_cap() {
        let dir = crate::db::tests::temp_dir("usage-hold");
        let ledger = usage::Ledger::new(&dir);
        let month = &crate::text::now_iso()[..7];
        let a = ledger.reserve(month, 3.0, 5.0).unwrap().expect("第一路占得下");
        assert!((ledger.in_flight() - 3.0).abs() < 1e-9);
        let (spent, held) = ledger.reserve(month, 3.0, 5.0).unwrap().err().expect("第二路要等第一路");
        assert_eq!((spent, held), (0.0, 3.0));
        drop(a);
        assert_eq!(ledger.in_flight(), 0.0);
        assert!(ledger.reserve(month, 3.0, 5.0).unwrap().is_ok(), "第一路结束、放回以后能占");
    }
}
