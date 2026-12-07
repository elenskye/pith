//! 对话、角色的 Tauri 命令（知识库的在 `crate::kb::commands`）。规则都在 `store`、`run` 里，这里只取连接、记时间。
//! 1.1.0 起回答由 Agent 循环在后台给（`run`）：`chat_start` / `chat_send` 存下站主这一句就返回，界面轮询 `chat_live`。

use crate::AppHandle;
use tauri::State;

use super::run::{self, LiveView, Runs};
use super::store::{self, ConvSummary, Conversation, Role};
use super::tasks::{TaskView, Tasks};
use crate::AppState;
use crate::common::Tx;
use crate::text::now_iso;

fn today() -> String {
    now_iso().get(..10).unwrap_or("").to_string()
}

/// 存下站主这一句（带发给模型的样子；`command` 是 `/init` 这样的 Pith 自己的斜杠命令）
#[allow(clippy::too_many_arguments)]
fn say(c: &rusqlite::Connection, data: &std::path::Path, uid: &str, text: &str, role: &str, command: Option<&str>, env: Option<&str>, refs: &[crate::chat::refs::Ref]) -> Result<(), String> {
    let conv = super::numbers::numbered(c, uid)?;
    let body = run::you_body_with(c, data, &conv, text, role, &today(), command, env, refs)?;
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
    // 老对话第一次打开：证据账从存下的工具结果补（2.0.0 第 10 期）。引擎的清单先在库的锁外面读好
    let _ = crate::engines::catalog();
    let conv = state.with_db(|c| {
        if let Err(e) = super::evidence::backfill(c, &uid, &super::evidence::app_reads, &now_iso()) {
            eprintln!("补证据账失败：{e}");
        }
        // 老对话：引用编号照整段对话连着编重排一遍（2.0.3）；正在答的等答完再补
        if !runs.running(&uid)
            && let Err(e) = super::numbers::backfill(c, &uid)
        {
            eprintln!("补编号失败：{e}");
        }
        store::get(c, &uid)
    })?;
    Ok(run::for_ui(conv, runs.running(&uid)))
}

/// 重答（2.0.0 第 10 期）：站主那一句（`position`）另起一版再答，`text` 给了就是改过的那一句；旧的几版留着。
/// 项目里的：那一版的回答是最近一回改了文件的，先撤销再重答（撤不了就不撤）
#[tauri::command]
pub fn chat_retry(app: AppHandle, state: State<AppState>, runs: State<Runs>, uid: String, position: i64, text: Option<String>) -> Result<Conversation, String> {
    run::retire(&app, &uid)?;
    let (you, replies, project, role) = state.with_db(|c| {
        let conv = store::get(c, &uid)?;
        let i = conv.messages.iter().position(|m| m.position == position && m.author == "you").ok_or("那一句不在看着的这一支上了。")?;
        let replies: Vec<i64> = conv.messages[i + 1..].iter().take_while(|m| m.author != "you").map(|m| m.id).collect();
        let you = conv.messages[i].clone();
        let role = you.body.get("role").and_then(|v| v.as_str()).map(str::to_string).unwrap_or_else(|| conv.role.clone());
        Ok((you, replies, crate::project::store::of_conversation(c, &uid)?, role))
    })?;
    // 先占位（和后台的活做完自己接的那一回抢同一个位置），占不到就不动这一句（2.0.0 第 13 期）
    let claim = runs.claim(&uid, &role)?;
    let field = |k: &str| you.body.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let text = text.filter(|t| !t.trim().is_empty()).or_else(|| field("text")).unwrap_or_default();
    // 重答照原来那句点名的（`@` 以前的对话）
    let refs: Vec<crate::chat::refs::Ref> = you.body.get("refs").and_then(|r| serde_json::from_value(r.clone()).ok()).unwrap_or_default();
    let ask = run::Retry { position, text, role, command: field("command"), env: env_of(project), refs };
    // 新的一版先加成，再撤那一版改的文件（加不成文件不动）
    if let Err(e) = run::retry_in(&*state, &state.paths.root, &uid, &ask, &today(), &now_iso(), || {
        run::undo_before_retry(&app, &uid, &replies);
    }) {
        runs.release(&uid, &claim);
        return Err(e);
    }
    run::launch(&app, &uid, claim, None, false);
    let conv = state.with_db(|c| store::get(c, &uid))?;
    Ok(run::for_ui(conv, runs.running(&uid)))
}

/// 换着看重答过的几版：站主那一句的另一版（`position`）。停住的 ASK 卡先收掉（照 `chat_retry`）：
/// 卡等的那一批工具结果属于原来那一支，换过去再答就接到了别的支上
#[tauri::command]
pub fn chat_variant(app: AppHandle, state: State<AppState>, runs: State<Runs>, uid: String, position: i64) -> Result<Conversation, String> {
    if runs.running(&uid) {
        return Err("正在回答，等它答完再换着看。".into());
    }
    run::retire(&app, &uid)?;
    state.with_db(|c| store::show_variant(c, &uid, position))?;
    let conv = state.with_db(|c| store::get(c, &uid))?;
    Ok(run::for_ui(conv, false))
}

/// 小环：这段对话用了窗口的多少、各块多少（还没答过一回是 null）
#[tauri::command]
///
/// 窗口照现在挑的预设算（2.0.3：换了预设当下就变）：`preset` 给了用它（首页挑的），没给用这段对话实际用的。
/// 没答过的（新对话、首页）系统提示和工具现估；`role` 是首页挑的角色
pub fn chat_context(app: AppHandle, state: State<AppState>, uid: Option<String>, preset: Option<String>, role: Option<String>) -> Result<Option<super::compact::Measure>, String> {
    let conv = match uid.as_deref().filter(|u| !u.is_empty()) {
        Some(u) => Some(state.with_db(|c| store::get(c, u))?),
        None => None,
    };
    let preset = preset.filter(|p| !p.is_empty()).or_else(|| conv.as_ref().map(|c| c.preset_effective.clone()));
    let main = crate::gateway::commands::picks(&app, &state, preset.as_deref()).main;
    let (window, vision) = (crate::harness::clear::window_for(main.model), main.model.vision());
    let (system, tools) = match conv.as_ref().and_then(super::compact::stored_fixed) {
        Some(st) => st,
        None => {
            let role = role.filter(|r| !r.is_empty()).or_else(|| conv.as_ref().map(|c| c.role.clone())).unwrap_or_else(|| "pith".into());
            run::fixed_estimate(&state, &role, conv.as_ref().and_then(|c| c.project.as_deref()), vision)?
        }
    };
    Ok(Some(super::compact::measure_with(conv.as_ref(), super::compact::Fixed { window, vision, system, tools })))
}

/// 站主点「压缩」：较早的回合现在就换成摘要（留最后一回完整）。要调模型：在线程池里跑。
/// 和一回回答占同一个位置（压的时候发不了新的一句、不会两边各压一次），点停停得下来
#[tauri::command(async)]
pub fn chat_compact(app: AppHandle, uid: String) -> Result<Conversation, String> {
    use tauri::Manager;
    let runs: State<Runs> = app.state();
    let state: State<AppState> = app.state();
    let role = state.with_db(|c| store::get(c, &uid))?.role;
    let claim = runs.claim(&uid, &role).map_err(|_| "正在回答，等它答完再压缩。".to_string())?;
    let done = (|| {
        let (model, meter) = run::conv_model(&app, &uid)?;
        let w = super::compact::Writer { model: model.as_ref(), meter: &meter, cancel: claim.cancel() };
        let _ = crate::engines::catalog();
        super::compact::compact(&*state, &uid, &w, 1, &super::evidence::app_reads)
    })();
    runs.release(&uid, &claim);
    if done?.is_none() {
        return Err("没有可以压的回合。".into());
    }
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
/// project：在这个项目里开（2.0.0）；command：`init` 这样的斜杠命令；
/// preset：发第一句前在首页换过的预设（2.0.0 第 15 期），成了这段对话换过的；没给的从角色的预设起步（NULL）
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn chat_start(app: AppHandle, state: State<AppState>, runs: State<Runs>, text: String, role: String, kbs: Vec<String>, skill: Option<String>, project: Option<String>, command: Option<String>, refs: Option<Vec<crate::chat::refs::Ref>>, preset: Option<String>) -> Result<Conversation, String> {
    let env = match project.as_deref().filter(|p| !p.is_empty()) {
        Some(p) => env_of(state.with_db(|c| crate::project::store::find(c, p))?),
        None => None,
    };
    let uid = state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let uid = store::create(c, &text, &role, &kbs, skill.as_deref(), None, &now_iso())?;
        store::set_preset(c, &uid, preset.as_deref())?;
        if let Some(p) = project.as_deref().filter(|p| !p.is_empty()) {
            crate::project::store::set_conversation(c, &uid, Some(p))?;
        }
        say(c, &state.paths.root, &uid, &text, &role, command.as_deref(), env.as_deref(), refs.as_deref().unwrap_or_default())?;
        tx.commit()?;
        Ok(uid)
    })?;
    // 新对话还没有后台的活：不会有人和它抢位置，占位和起线程一起
    if skill.is_none() {
        run::start(&app, &uid, &role)?;
    }
    let conv = state.with_db(|c| store::get(c, &uid))?;
    Ok(run::for_ui(conv, runs.running(&uid)))
}

/// 接着问。role 是这一句点名的角色（@，只答这一句、用它自己角色的预设），空的就用对话的角色。
/// 对话的主角色第一句以后不变（2.0.0 第 15 期，站主 12-05 定）：这里不改它，也没有别的命令改它（只有 `store::create` 写）
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn chat_send(app: AppHandle, state: State<AppState>, runs: State<Runs>, uid: String, text: String, role: Option<String>, kbs: Option<Vec<String>>, command: Option<String>, refs: Option<Vec<crate::chat::refs::Ref>>) -> Result<Conversation, String> {
    // 等着的 ASK 卡：站主没回答、直接说了别的，收掉
    run::retire(&app, &uid)?;
    let env = env_of(state.with_db(|c| crate::project::store::of_conversation(c, &uid))?);
    let role = match role {
        Some(r) => r,
        None => state.with_db(|c| store::get(c, &uid))?.role,
    };
    // 先占位（和后台的活做完自己接的那一回抢同一个位置），占不到就照旧说「还在回答」、这一句不存（2.0.0 第 13 期）
    let claim = runs.claim(&uid, &role)?;
    let said = state.with_db(|c| {
        // 做完了、卡还没存的后台的活（停在 ASK 卡上时做完的）：先存卡（不另接），站主这一句排在后面，这一回看得到
        super::tasks::post_ready(c, &uid, &now_iso())?;
        // 接着问时在输入框里勾的知识库（1.3.5 审查：以前勾了不生效）：换成这几个，这一回和以后都在它们里面找
        if let Some(kbs) = &kbs {
            store::set_kbs(c, &uid, kbs)?;
        }
        say(c, &state.paths.root, &uid, &text, &role, command.as_deref(), env.as_deref(), refs.as_deref().unwrap_or_default())
    });
    if let Err(e) = said {
        runs.release(&uid, &claim);
        return Err(e);
    }
    run::launch(&app, &uid, claim, None, false);
    let conv = state.with_db(|c| store::get(c, &uid))?;
    Ok(run::for_ui(conv, runs.running(&uid)))
}

/// 输入框下面换预设（2.0.0 第 15 期，站主 12-05 定）：只换这段对话主角色的，下一回起用；null = 跟回角色的
#[tauri::command]
pub fn chat_set_preset(state: State<AppState>, runs: State<Runs>, uid: String, preset: Option<String>) -> Result<Conversation, String> {
    state.with_db(|c| {
        store::set_preset(c, &uid, preset.as_deref())?;
        store::get(c, &uid)
    })
    .map(|conv| run::for_ui(conv, runs.running(&uid)))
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

/// 输入框 / 里列的技能（2.0.0 第 5 期）：自带插件的（关掉的插件的不列）、站主的、这个项目的
#[tauri::command]
pub fn chat_skills(state: State<AppState>, project: Option<String>) -> Result<Vec<crate::plugins::Skill>, String> {
    let p = match project.as_deref().filter(|p| !p.is_empty()) {
        Some(uid) => state.with_db(|c| crate::project::store::find(c, uid))?,
        None => None,
    };
    Ok(run::skills_on(&state.paths.root, p.as_ref(), &crate::plugins::off(&state)))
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

/// 一段对话的后台的活（在跑的和做完的），按开始的先后（2.0.0 第 13 期）
#[tauri::command]
pub fn chat_tasks(state: State<AppState>, tasks: State<Tasks>, uid: String) -> Result<Vec<TaskView>, String> {
    Ok(state.with_db(|c| super::tasks::list(c, &uid))?.iter().map(|r| super::tasks::view(r, tasks.step(&r.uid))).collect())
}

/// 停一件后台的活（主对话的「停」不停它）
#[tauri::command]
pub fn chat_task_stop(tasks: State<Tasks>, task: String) {
    tasks.stop(&task);
}

/// 这段对话用到的资料：证据账里回答引过的，按资料分组
#[tauri::command]
pub fn chat_sources(state: State<AppState>, uid: String) -> Result<Vec<super::evidence::SourceGroup>, String> {
    state.with_db(|c| super::evidence::sources(c, &uid))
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
pub fn chat_delete(state: State<AppState>, runs: State<Runs>, tasks: State<Tasks>, uid: String) -> Result<(), String> {
    // 还在回答的先停下（1.3.5 审查：以前删了对话，后台照样跑完四十轮、照样花钱，最后存不进、白花）；后台的活也停
    runs.stop(&uid);
    tasks.stop_conv(&uid);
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

/// 存角色：预设必填（2.0.0 第 15 期），改了提示词、预设下一句就用（每一回从库里取）
#[tauri::command]
pub fn role_save(state: State<AppState>, role: Role) -> Result<Role, String> {
    state.with_db(|c| store::role_save(c, &role, &now_iso()))
}

#[tauri::command]
pub fn role_delete(state: State<AppState>, uid: String) -> Result<(), String> {
    state.with_db(|c| store::role_delete(c, &uid))
}
