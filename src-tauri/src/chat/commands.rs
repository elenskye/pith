//! 对话、角色的 Tauri 命令（知识库的在 `crate::kb::commands`）。规则都在 `store`、`run` 里，这里只取连接、记时间。
//! 1.1.0 起回答由 Agent 循环在后台给（`run`）：`chat_start` / `chat_send` 存下站主这一句就返回，界面轮询 `chat_live`。

use tauri::{AppHandle, State};

use super::run::{self, LiveView, Runs};
use super::store::{self, ConvSummary, Conversation, Role};
use crate::AppState;
use crate::common::Tx;
use crate::text::now_iso;

fn today() -> String {
    now_iso().get(..10).unwrap_or("").to_string()
}

/// 存下站主这一句（带发给模型的样子；`command` 是 `/init` 这样的 Pith 自己的斜杠命令）
fn say(c: &rusqlite::Connection, data: &std::path::Path, uid: &str, text: &str, role: &str, command: Option<&str>, env: Option<&str>) -> Result<(), String> {
    let conv = store::get(c, uid)?;
    let body = run::you_body_with(c, data, &conv, text, role, &today(), command, env)?;
    store::add_message(c, uid, "you", &body, &now_iso())
}

/// 项目的环境（主文件夹、git 分支、暂存箱有几份）：要跑 git、读文件夹，在库的锁外面拼
fn env_of(project: Option<crate::project::store::Project>) -> Option<String> {
    project.as_ref().map(crate::project::context::env_note)
}

#[tauri::command]
pub fn chat_list(state: State<AppState>) -> Result<Vec<ConvSummary>, String> {
    state.with_db(|c| store::list(c))
}

#[tauri::command]
pub fn chat_get(state: State<AppState>, runs: State<Runs>, uid: String) -> Result<Conversation, String> {
    let conv = state.with_db(|c| store::get(c, &uid))?;
    Ok(run::for_ui(conv, runs.running(&uid)))
}

/// 在跑的是哪几段对话（对话历史里标出来，2.0.0 第 7 期）
#[tauri::command]
pub fn chat_running(runs: State<Runs>) -> Vec<String> {
    let mut v = runs.list();
    v.sort();
    v
}

/// 开始一段对话。skill 是空的：Pith 在后台回答；点名了技能：先建对话，技能跑起来以后 `chat_link`。
/// project：在这个项目里开（2.0.0）；command：`init` 这样的斜杠命令
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn chat_start(app: AppHandle, state: State<AppState>, runs: State<Runs>, text: String, role: String, kbs: Vec<String>, skill: Option<String>, project: Option<String>, command: Option<String>) -> Result<Conversation, String> {
    let env = match project.as_deref().filter(|p| !p.is_empty()) {
        Some(p) => env_of(state.with_db(|c| crate::project::store::find(c, p))?),
        None => None,
    };
    let uid = state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let uid = store::create(c, &text, &role, &kbs, skill.as_deref(), None, &now_iso())?;
        if let Some(p) = project.as_deref().filter(|p| !p.is_empty()) {
            crate::project::store::set_conversation(c, &uid, Some(p))?;
        }
        say(c, &state.paths.root, &uid, &text, &role, command.as_deref(), env.as_deref())?;
        tx.commit()?;
        Ok(uid)
    })?;
    if skill.is_none() {
        run::start(&app, &uid, &role)?;
    }
    let conv = state.with_db(|c| store::get(c, &uid))?;
    Ok(run::for_ui(conv, runs.running(&uid)))
}

/// 接着问。role 是这一句点名的角色（@），空的就用对话的角色
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn chat_send(app: AppHandle, state: State<AppState>, runs: State<Runs>, uid: String, text: String, role: Option<String>, kbs: Option<Vec<String>>, command: Option<String>) -> Result<Conversation, String> {
    // 等着的 ASK 卡：站主没回答、直接说了别的，收掉
    run::retire(&app, &uid)?;
    if runs.running(&uid) {
        return Err("上一句还在回答。等它答完，或者先点停。".into());
    }
    let env = env_of(state.with_db(|c| crate::project::store::of_conversation(c, &uid))?);
    let role = state.with_db(|c| {
        // 接着问时在输入框里勾的知识库（1.3.5 审查：以前勾了不生效）：换成这几个，这一回和以后都在它们里面找
        if let Some(kbs) = &kbs {
            store::set_kbs(c, &uid, kbs)?;
        }
        let role = match role {
            Some(r) => r,
            None => store::get(c, &uid)?.role,
        };
        say(c, &state.paths.root, &uid, &text, &role, command.as_deref(), env.as_deref())?;
        Ok(role)
    })?;
    run::start(&app, &uid, &role)?;
    let conv = state.with_db(|c| store::get(c, &uid))?;
    Ok(run::for_ui(conv, runs.running(&uid)))
}

/// 答 ASK 卡（2.0.0 第 5 期）：正等着的那一回接着写；点过停、App 重开过的从那个工具结果接着开一回
///
/// `card` 是答的那张卡的号（卡上带着）：和正等着的不是同一张（连点了两下、卡已经换了）就不认
#[tauri::command]
pub fn chat_answer(app: AppHandle, state: State<AppState>, runs: State<Runs>, uid: String, answer: crate::harness::ask::Answer, card: Option<String>) -> Result<Conversation, String> {
    run::answer_card(&app, &uid, answer, card.as_deref())?;
    let conv = state.with_db(|c| store::get(c, &uid))?;
    Ok(run::for_ui(conv, runs.running(&uid)))
}

/// 存下提议的项目技能（`propose_skill` 的卡上点「存」）：写进项目的文件夹，卡上记一笔
#[tauri::command]
pub fn chat_skill_save(state: State<AppState>, runs: State<Runs>, uid: String, position: i64) -> Result<Conversation, String> {
    // 写进项目的文件夹：同一个项目的另一段对话正在改文件就不写（不等）
    let held = state.with_db(|c| Ok(crate::project::store::of_conversation(c, &uid)?.map(|p| (p.uid, store::get(c, &uid).map(|v| v.title).unwrap_or_default()))))?;
    let _pen = match &held {
        Some((project, title)) => Some(crate::project::workers::try_take(project, &uid, title).map_err(|o| crate::project::workers::busy(&o))?),
        None => None,
    };
    state.with_db(|c| crate::project::skills::save_from_chat(c, &state.paths.root, &uid, position, &now_iso()))?;
    state.with_db(|c| store::get(c, &uid)).map(|conv| run::for_ui(conv, runs.running(&uid)))
}

/// 输入框 / 里列的技能（2.0.0 第 5 期）：自带插件的、站主的、这个项目的
#[tauri::command]
pub fn chat_skills(state: State<AppState>, project: Option<String>) -> Result<Vec<crate::plugins::Skill>, String> {
    let p = match project.as_deref().filter(|p| !p.is_empty()) {
        Some(uid) => state.with_db(|c| crate::project::store::find(c, uid))?,
        None => None,
    };
    Ok(run::skills_for(&state.paths.root, p.as_ref()))
}

/// 正在回答的那一回到哪了（没在回答是 null）
#[tauri::command]
pub fn chat_live(runs: State<Runs>, uid: String) -> Option<LiveView> {
    runs.view(&uid)
}

/// 停下正在回答的那一回（已经写出来的照样存下）
#[tauri::command]
pub fn chat_stop(runs: State<Runs>, uid: String) {
    runs.stop(&uid);
}

/// 以前的调查、研究：接着问之前建一段对话连上它，返回对话的 uid
#[tauri::command]
pub fn chat_open_ref(state: State<AppState>, skill: String, ref_uid: String, title: String) -> Result<String, String> {
    state.with_db(|c| store::ensure_for_ref(c, &skill, &ref_uid, &title, &now_iso()))
}

#[tauri::command]
pub fn chat_link(state: State<AppState>, uid: String, skill: String, ref_uid: String) -> Result<(), String> {
    state.with_db(|c| store::link(c, &uid, &skill, &ref_uid, &now_iso()))
}

#[tauri::command]
pub fn chat_rename(state: State<AppState>, uid: String, title: String) -> Result<(), String> {
    state.with_db(|c| store::rename(c, &uid, &title))
}

#[tauri::command]
pub fn chat_delete(state: State<AppState>, runs: State<Runs>, uid: String) -> Result<(), String> {
    // 还在回答的先停下（1.3.5 审查：以前删了对话，后台照样跑完四十轮、照样花钱，最后存不进、白花）
    runs.stop(&uid);
    state.with_db(|c| {
        store::delete(c, &uid)?;
        // 这段对话里的页图别处没用到就删掉（删不掉不挡删对话）
        if let Err(e) = crate::gateway::images::sweep(c, &state.paths.chat_images) {
            eprintln!("清页图失败：{e}");
        }
        Ok(())
    })
}

#[tauri::command]
pub fn role_list(state: State<AppState>) -> Result<Vec<Role>, String> {
    state.with_db(|c| store::roles_list(c))
}

#[tauri::command]
pub fn role_save(state: State<AppState>, role: Role) -> Result<Role, String> {
    state.with_db(|c| store::role_save(c, &role, &now_iso()))
}

#[tauri::command]
pub fn role_delete(state: State<AppState>, uid: String) -> Result<(), String> {
    state.with_db(|c| store::role_delete(c, &uid))
}
