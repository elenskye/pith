//! 对话的一回（1.1.0 第 2 期）：站主说一句 → 后台线程跑 Agent 循环（`harness`）→ 存成一条消息。
//!
//! - 跑的时候的样子在 `super::live`；给模型看的对话、存下的回答在 `super::body`。
//! - 模型：这段对话用的预设（换过的 → 默认预设 → 「日常」），思考照设置里每个模型定的。开发版、测试用模拟模型（`harness::brain`）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use crate::AppHandle;
use tauri::Manager;

use super::store::{self, Conversation};
// 跑的时候的样子、拼对话和存回答的在 `live`、`body`；别处经这里用
pub use super::body::{activate_last, for_ui, history, reply_body, save_reply, you_body_with};
pub(super) use super::body::sendable;
pub use super::live::{CARD_GONE, Claim, LiveView, Runs, Signal, Slot, save_half};
pub(super) use super::live::held;
#[cfg(test)]
pub use super::{body::{paragraphs, you_body}, live::BUSY};
use super::{compact, evidence, refs};
use crate::AppState;
// 挑模型、造模型在网关
use crate::gateway::commands::{build, usable as ready};
use crate::gateway::catalog::Pick;
use crate::gateway::meter::Meter;
use crate::gateway::{Message, Model, Part, Role as Who, SystemBlock};
use crate::harness::tools::Toolbox;
use crate::kb::cite;
use crate::harness::ask::Answer;
use crate::harness::{self, AskCard, Asked, Ctx, Ending, Event, Limits, Outcome, Step, prompt};

pub fn manage(app: &crate::App) {
    app.manage(Runs::default());
}

use super::env::{ChatEnv, ChatGate, engine_kit, web_kit};

// ---------- 模型 ----------

/// 这段对话回答用的模型和账本（站主点「压缩」时写摘要用）：这一回用的预设
pub fn conv_model(app: &AppHandle, conv_uid: &str) -> Result<(Box<dyn Model>, Meter), String> {
    let state: tauri::State<AppState> = app.state();
    let preset = state.with_db(|c| store::get(c, conv_uid).map(|v| v.preset_effective))?;
    let main = crate::gateway::commands::chat_pick(&state, Some(&preset));
    if !ready(app, main.model.provider) {
        return Err(crate::gateway::commands::not_ready(main.model.provider));
    }
    let meter = Meter::new(&state.paths.root, crate::agent::budget(&state));
    Ok((build(app, main)?, meter))
}

/// 还没答过一回的小环（2.0.3）：系统提示和工具现估（对话提示词、工具、在不在项目里；项目层不算）
pub fn fixed_estimate(state: &AppState, project: Option<&str>, vision: bool) -> Result<(u64, u64), String> {
    let instructions = state.with_db(|c| store::chat_prompt(c))?;
    let p = match project {
        Some(p) => state.with_db(|c| crate::project::store::find(c, p))?,
        None => None,
    };
    let toolbox = Toolbox::for_chat(p.is_some()).with_pith(pith_on(state)).with_perms(&super::perms::load(state));
    let general = general_skills(state);
    let system = prompt::system_chat(&instructions, &toolbox, &general, None, crate::agent::confront(state));
    Ok((compact::estimate(&system, &[], &[]), compact::estimate(&[], &toolbox.specs_for(vision), &[])))
}

/// 系统提示里的 Studio 技能名录。关掉「自己用」的技能仍可用斜杠点名。
pub(super) fn general_skills(state: &AppState) -> Vec<crate::skills::Skill> {
    crate::skills::listed(&crate::skills::user_skills(&state.studio().skills()), &crate::skills::manual(state))
}

/// Pith 这一家开着的 Pith 自有工具（设置 › Pith 工具；和 MCP 列给 Pith 这一家的同一份）
pub(crate) fn pith_on(state: &AppState) -> Vec<&'static engine_core::tool::ToolSpec> {
    state
        .with_db(|c| crate::pith_tools::access::enabled_tools(c, crate::pith_tools::Family::Pith))
        .unwrap_or_else(|_| crate::pith_tools::access::defaults(crate::pith_tools::Family::Pith))
}

/// 重答之前（站主 2026-12-04 定）：那一版的回答是最近一回改了文件、还没撤的，先「撤销这一回」把文件还原；
/// 撤不了（后来又改过、别的对话正在改这个项目、git 用不了）就不撤，照旧重答。交回撤了几个文件
pub fn undo_before_retry(app: &AppHandle, conv: &str, replies: &[i64]) -> usize {
    let state: tauri::State<AppState> = app.state();
    let Ok(Some((id, round))) = state.with_db(|c| store::last_round(c, conv)) else { return 0 };
    if !replies.contains(&id) {
        return 0;
    }
    let held = state.with_db(|c| Ok(crate::project::store::of_conversation(c, conv)?.map(|p| p.uid))).ok().flatten();
    let title = state.with_db(|c| store::get(c, conv).map(|v| v.title)).unwrap_or_default();
    let _pen = match &held {
        Some(p) => match crate::project::workers::try_take(p, conv, &title) {
            Ok(pen) => Some(pen),
            Err(_) => return 0,
        },
        None => None,
    };
    match crate::project::undo::undo(&state.paths.root, Some(&state.studio()), &round, false) {
        Ok(crate::project::undo::Undone::Done(n)) => {
            let _ = state.with_db(|c| store::mark_undone(c, id, &crate::text::now_iso()));
            n
        }
        _ => 0,
    }
}

/// 重答的那一句：第几条、改成的字、斜杠命令、项目的环境、`@` 点名的
pub struct Retry {
    pub position: i64,
    pub text: String,
    pub command: Option<String>,
    pub env: Option<String>,
    pub refs: Vec<refs::Ref>,
}

/// 重答：站主那一句另起一版，加成了才调 `undo`（撤那一版改的文件）：加不成的，文件和对话都原样
pub fn retry_in(db: &impl crate::kb::Db, data: &std::path::Path, uid: &str, r: &Retry, today: &str, now: &str, undo: impl FnOnce()) -> Result<(), String> {
    db.with(|c| {
        // 新的一版接在原来那句的上一条后面：编号表只算到那里（后面那一版的回答不算）
        let mut conv = super::numbers::numbered(c, uid)?;
        // 没改字（命令、点名的也一样）：照原来那句发，连 `sent`、`activated`（不重新激活，缓存不变）
        let same = conv.messages.iter().find(|m| m.position == r.position && m.author == "you").map(|m| m.body.clone()).filter(|b| {
            let refs = refs::clean(&r.refs);
            b["text"].as_str() == Some(r.text.as_str())
                && b["command"].as_str() == r.command.as_deref()
                && if refs.is_empty() { b.get("refs").is_none() } else { b.get("refs") == Some(&serde_json::json!(refs)) }
        });
        if let Some(i) = conv.messages.iter().position(|m| m.position == r.position) {
            conv.messages.truncate(i);
        }
        let body = match same {
            Some(b) => b,
            None => you_body_with(c, data, &conv, &r.text, today, r.command.as_deref(), r.env.as_deref(), &r.refs)?,
        };
        store::add_variant(c, uid, r.position, &r.text, &body, now).map(|_| ())
    })?;
    undo();
    Ok(())
}

// ---------- 跑一回 ----------

/// 答了等着的 ASK 卡以后接着开的一回：从那个工具结果接着写，续进同一条消息
#[derive(Clone, Debug, PartialEq)]
pub struct Resume {
    pub message: i64,
    /// 补上的那一批工具结果（这张卡那一格是站主的回答，没回答的是一句「没回答」）
    pub results: Message,
    pub asked: Asked,
}

/// 等着的卡 → 补上的那一批结果。`answer` 空着：站主没回答、直接说了别的
pub fn resume_of(p: &store::Pending, answer: Option<Answer>) -> Result<Resume, String> {
    let card: AskCard = serde_json::from_value(p.card.clone()).map_err(crate::common::err)?;
    let mut parts: Vec<Part> = serde_json::from_value(p.results.clone()).map_err(crate::common::err)?;
    let text = match &answer {
        Some(a) => card.result_text(a),
        None => harness::ask::RETIRED.into(),
    };
    for part in &mut parts {
        if let Part::ToolResult { call_id, output, is_error, .. } = part {
            if *call_id == p.call_id {
                *output = text.clone();
                *is_error = false;
            } else if output == harness::ask::PLACEHOLDER {
                *output = harness::ask::NOT_SHOWN.into();
            }
        }
    }
    Ok(Resume { message: p.message, results: Message { role: Who::User, parts }, asked: Asked { card, call_id: p.call_id.clone(), retired: answer.is_none(), answer } })
}

/// 存下的 body 里的一项（读不出就是默认的）
fn field<T: serde::de::DeserializeOwned + Default>(body: &Value, key: &str) -> T {
    body.get(key).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// 问过的卡：换掉同一次调用的那张
fn with_asked(mut asks: Vec<Asked>, a: &Asked) -> Vec<Asked> {
    match asks.iter_mut().find(|x| x.call_id == a.call_id) {
        Some(x) => *x = a.clone(),
        None => asks.push(a.clone()),
    }
    asks
}

/// 停下那一回的对话接上补上的那一批结果（停在卡上时这一批没接进 `transcript`）
fn stopped_turns(old: &Value, r: &Resume) -> Vec<Message> {
    let mut turns: Vec<Message> = field(old, "transcript");
    turns.push(r.results.clone());
    turns
}

/// 接着开的一回，实时那一份先摆上停下那一回的：步骤、写出来的字、改的库、反方意见（照存下时的算法：
/// 对话连同补上的那一批结果一起重算，和 ASK 卡同一批的 auditor 也在里面；存下的那份编号已经换好，不能直接接）
pub fn carry_over(v: &mut LiveView, old: &Value, r: &Resume, toolbox: &Toolbox) {
    let mut steps: Vec<Step> = field(old, "steps");
    steps.append(&mut v.steps);
    v.steps = steps;
    let said = kept_text(&field::<Vec<Message>>(old, "transcript"), toolbox);
    if !said.trim().is_empty() {
        v.text = format!("{said}\n\n{}", v.text);
    }
    let mut changes: Vec<harness::perms::Row> = field::<Vec<harness::perms::Row>>(old, "changes").iter().map(|c| c.shown()).collect();
    changes.append(&mut v.changes);
    v.changes = changes;
    let mut rebuttals = harness::confront::rebuttals_in(&stopped_turns(old, r));
    rebuttals.append(&mut v.rebuttals);
    v.rebuttals = rebuttals;
}

/// 接着开的一回和停下的那一回并成一回：对话、状态行、问过的卡、钱都接上，回答照全部重算
pub fn resumed(old: &Value, r: &Resume, mut o: Outcome, toolbox: &Toolbox) -> Outcome {
    let mut turns = stopped_turns(old, r);
    turns.append(&mut o.turns);
    o.turns = turns;
    let mut steps: Vec<Step> = field(old, "steps");
    steps.append(&mut o.steps);
    o.steps = steps;
    let mut changes: Vec<harness::perms::Row> = field(old, "changes");
    changes.append(&mut o.changes);
    o.changes = changes;
    let mut asks = with_asked(field(old, "asks"), &r.asked);
    asks.append(&mut o.asks);
    o.asks = asks;
    // 反方意见照并好的对话重算（存下的那份编号已经换成 [n]，不能再接）
    o.rebuttals = harness::confront::rebuttals_in(&o.turns);
    o.unconfronted |= old.get("unconfronted").and_then(Value::as_bool).unwrap_or(false);
    o.cost_usd += old.get("costUsd").and_then(Value::as_f64).unwrap_or(0.0);
    let t: crate::gateway::Tokens = field(old, "tokens");
    o.tokens = crate::gateway::Tokens { input: o.tokens.input + t.input, output: o.tokens.output + t.output, cache_read: o.tokens.cache_read + t.cache_read, cache_write: o.tokens.cache_write + t.cache_write };
    o.text = harness::answer_text(&o.turns, toolbox);
    o
}

/// 停下那一回写出来、留到最后的字（`harness::kept_text`）：接着开的一回先摆上
fn kept_text(turns: &[Message], toolbox: &Toolbox) -> String {
    harness::kept_text(turns, toolbox)
}

/// 接着答时保留旧消息里存过的交付卡和技能卡，供翻看历史。
fn keep_cards(mut body: Value, old: &Value) -> Value {
    for k in ["delivery", "skill"] {
        if body[k].is_null() && !old[k].is_null() {
            body[k] = old[k].clone();
        }
    }
    body
}

/// 站主没回答、直接发了新消息：等着的卡收掉（记成没回答），那一条消息的对话补上这一批结果（不然下一回的对话不成立）
pub fn retire_in(c: &rusqlite::Connection, conv: &str, now: &str) -> Result<(), String> {
    let Some(p) = store::pending_get(c, conv)? else { return Ok(()) };
    let r = resume_of(&p, None)?;
    if let Ok((_, mut body)) = store::message_body(c, p.message) {
        let mut turns: Vec<Message> = field(&body, "transcript");
        turns.push(r.results.clone());
        body["transcript"] = json!(turns);
        body["asks"] = json!(with_asked(field(&body, "asks"), &r.asked));
        body["waiting"] = json!(false);
        store::set_body(c, p.message, &body, now)?;
    }
    store::pending_drop(c, conv)
}

/// 站主在这段对话里直接发新消息之前：正等着的闸门放开（那一回收尾），存着的卡收掉
pub fn retire(app: &AppHandle, conv: &str) -> Result<(), String> {
    let runs: tauri::State<Runs> = app.state();
    if runs.signal(conv, Signal::Retire, None)? {
        for _ in 0..200 {
            if !runs.running(conv) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    let state: tauri::State<AppState> = app.state();
    state.with_db(|c| retire_in(c, conv, &crate::text::now_iso()))
}

/// 站主答了 ASK 卡：正等着的交给闸门；不在等的（点过停、App 重开过）从那个工具结果接着开一回
///
/// `card` 是界面上那张卡的号：给了就得和等着的（或存着的）那一张对上，对不上回 `CARD_GONE`
pub fn answer_card(app: &AppHandle, conv: &str, answer: Answer, card: Option<&str>) -> Result<(), String> {
    let card = card.map(str::trim).filter(|c| !c.is_empty());
    let runs: tauri::State<Runs> = app.state();
    if runs.signal(conv, Signal::Answer(answer.clone()), card)? {
        return Ok(());
    }
    let state: tauri::State<AppState> = app.state();
    // 先占位，占到了再收卡；收不成让出来。在跑、没在等：给了卡号的是答给一张已经收起来的卡
    let claim = runs.claim(conv).map_err(|e| if card.is_some() { CARD_GONE.to_string() } else { e })?;
    match state.with_db(|c| take_pending(c, conv, answer, card)) {
        Ok(resume) => {
            launch(app, conv, claim, Some(resume));
            Ok(())
        }
        Err(e) => {
            runs.release(conv, &claim);
            Err(e)
        }
    }
}

/// 存着的那张卡答了：核对卡号、收掉，交回接着开一回要的东西。
/// 卡停在的那条消息不在看着的那一支上（换过一版）：那一批工具结果接不到这一支上，卡收掉（记成没回答）、不认
pub fn take_pending(c: &rusqlite::Connection, conv: &str, answer: Answer, card: Option<&str>) -> Result<Resume, String> {
    let p = store::pending_get(c, conv)?.ok_or(CARD_GONE)?;
    let kept = p.card.get("id").and_then(Value::as_str).unwrap_or("");
    if card.is_some_and(|id| id != kept) {
        return Err(CARD_GONE.into());
    }
    if !store::on_path(c, conv, p.message)? {
        retire_in(c, conv, &crate::text::now_iso())?;
        return Err(CARD_GONE.into());
    }
    let r = resume_of(&p, Some(answer))?;
    store::pending_drop(c, conv)?;
    Ok(r)
}

/// 在后台开始回答（占位 + 起线程）
pub fn start(app: &AppHandle, conv: &str) -> Result<(), String> {
    let runs: tauri::State<Runs> = app.state();
    let claim = runs.claim(conv)?;
    launch(app, conv, claim, None);
    Ok(())
}

/// 占好位置以后起那一回的线程
pub fn launch(app: &AppHandle, conv: &str, claim: Claim, resume: Option<Resume>) {
    let Claim { view, cancel, signal, saved } = claim;
    let (app, conv) = (app.clone(), conv.to_string());
    std::thread::spawn(move || {
        // 这一回怎么结束（连崩了）都把自己从「在回答」里拿掉
        let _leave = Leave { app: app.clone(), conv: conv.clone(), view: view.clone() };
        let state: tauri::State<AppState> = app.state();
        // 崩了当成一回出错的回答存下来：站主看得到一句话，对话接着能用
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| answer(&app, &conv, &view, &signal, &cancel, resume.as_ref()))).unwrap_or_else(|_| Err("这一回出了内部错误，停了。再说一遍试试。".into()));
        // 退出时没等到这里、已经替它存了半截的：不再存一遍
        if saved.swap(true, Ordering::SeqCst) {
            return;
        }
        let now = crate::text::now_iso();
        // 这一回已经改了的库（出错了也存进那一条，那几行还能撤）
        let kept = view.lock().map(|v| v.kept.clone()).unwrap_or_default();
        let saved = match ran {
            Ok((body, id)) => state.with_db(|c| save_reply(c, &conv, store::ASSISTANT, id, &body, &now).map(|_| ())),
            // 接着开的一回起不来：那一条补上这一批结果、记一句错（对话还成立）
            Err(e) => match &resume {
                Some(r) => state.with_db(|c| {
                    let (_, old) = store::message_body(c, r.message)?;
                    let mut turns: Vec<Message> = field(&old, "transcript");
                    turns.push(changed_or_not(r, &kept, &e).results);
                    let mut body = old.clone();
                    let mut changes: Vec<harness::perms::Row> = field(&old, "changes");
                    changes.extend(kept.iter().cloned());
                    body["changes"] = json!(changes);
                    body["transcript"] = json!(turns);
                    body["asks"] = json!(with_asked(field(&old, "asks"), &r.asked));
                    body["waiting"] = json!(false);
                    body["ending"] = json!(Ending::Error);
                    body["note"] = json!(e);
                    store::set_body(c, r.message, &body, &now)
                }),
                None => state.with_db(|c| store::add_message(c, &conv, store::ASSISTANT, &json!({ "steps": [], "paragraphs": [], "ending": Ending::Error, "note": e, "changes": kept }), &now)),
            },
        };
        match saved {
            // 存好了：后台把这段对话写进 Studio 的 Chats/Pith/
            Ok(()) => super::export::start(&app, &conv),
            Err(e) => eprintln!("存不进回答：{e}"),
        }
    });
}

/// 接着开的一回出错了、停在的是改库卡：补上的那一批结果别写「站主勾了几项」（模型会以为改了）。照卡做了的
/// （这一回第一行改动就是这张卡的）写做了，没做到的写没做
pub fn changed_or_not(r: &Resume, kept: &[harness::perms::Row], e: &str) -> Resume {
    let mut r = r.clone();
    if r.asked.card.kind != harness::perms::CHANGE || r.asked.answer.as_ref().is_none_or(|a| a.skipped || a.checked.is_empty()) {
        return r;
    }
    let canonical = harness::perms::canonical;
    let text = match kept.first().filter(|k| canonical(&k.tool) == canonical(&r.asked.card.tool)) {
        Some(k) => format!("站主确认了，做了（{}），但这一回后来出错了：{e}", k.summary),
        None => format!("没做：这一回没起来（{e}），库没改。"),
    };
    for part in &mut r.results.parts {
        if let Part::ToolResult { call_id, output, .. } = part
            && *call_id == r.asked.call_id
        {
            *output = text.clone();
        }
    }
    r
}

/// 一回的线程结束时（正常、出错、崩了）把这段对话从「在回答」里拿掉
struct Leave {
    app: AppHandle,
    conv: String,
    view: Arc<Mutex<LiveView>>,
}

impl Drop for Leave {
    fn drop(&mut self) {
        let runs: tauri::State<Runs> = self.app.state();
        runs.leave(&self.conv, &self.view);
    }
}

/// 跑一回，交回存下的 body 和它该写进的那条消息（停在 ASK 卡上存过、或者接着开的一回）
#[allow(clippy::too_many_arguments)]
fn answer(app: &AppHandle, conv_uid: &str, view: &Arc<Mutex<LiveView>>, signal: &Slot, cancel: &AtomicBool, resume: Option<&Resume>) -> Result<(Value, Option<i64>), String> {
    let state: tauri::State<AppState> = app.state();
    // 新的一句：先在它前面放上从脉里激活的（接着写的一回已经放过）
    if resume.is_none() {
        activate_last(&state, conv_uid, cancel);
    }
    let (conv, instructions, project, old) = state.with_db(|c| {
        // 编号表从这里起算（`v.turn`）：老对话先补编号
        let conv = super::numbers::numbered(c, conv_uid)?;
        let old = match resume {
            Some(r) => Some(store::message_body(c, r.message)?.1),
            None => None,
        };
        Ok((conv, store::chat_prompt(c)?, crate::project::store::of_conversation(c, conv_uid)?, old))
    })?;
    // 模型（2.0.0 第 15 期）：这段对话换过的 → 默认预设 → 「日常」（`conv.preset_effective`）
    let main = crate::gateway::commands::chat_pick(&state, Some(&conv.preset_effective));
    if !ready(app, main.model.provider) {
        return Err(crate::gateway::commands::not_ready(main.model.provider));
    }
    let model = build(app, main)?;
    let meter = Meter::new(&state.paths.root, crate::agent::budget(&state));
    // 项目里的对话：项目的文件夹（读过的文件记在这里）
    let studio = state.studio();
    let files = project.as_ref().and_then(|p| crate::project::read::Files::of(p, Some(studio.clone())).ok()).map(Arc::new);
    let scope = crate::engines::Scope { files: files.clone(), attachments: refs::attachments(&conv.messages), decks: Some(studio) };
    // 项目里的对话多一块项目层，工具箱里没有 project_init。
    let mut toolbox = Toolbox::for_chat(project.is_some())
        .with_pith(pith_on(&state))
        .with_perms(&super::perms::load(&state));
    preload(&conv, resume.map(|r| r.message), &mut toolbox);
    // 编号表（2.0.3）：这一支到现在的（接着写的那一条不算，它会整条重写）。接着开的一回：先把停下那一回的步骤、
    // 写出来的字、改的库摆上，界面上从头到尾只有一条（不再和存下的那半条各显示一份）
    if let Ok(mut v) = view.lock() {
        v.turn = super::numbers::Turn::of(&conv.messages, resume.map(|r| r.message));
        if let (Some(r), Some(old)) = (resume, old.as_ref()) {
            v.into = conv.messages.iter().find(|m| m.id == r.message).map(|m| m.position);
            carry_over(&mut v, old, r, &toolbox);
        }
    }
    let (env, general, layer) = chat_env(app, &state, conv_uid, view, signal, cancel, resume, &conv, &project, &old, files, scope, &toolbox, main);
    let (outcome, system, specs, window) = run_harness(&state, conv_uid, view, cancel, resume, &conv, &old, model.as_ref(), main, &meter, &env, &toolbox, &instructions, &general, &layer)?;
    save_answer(&state, conv_uid, env, outcome, main, window, &system, &specs, &old)
}

/// 照消息的先后预带按需的工具：附了文件的那几件引擎工具、用了 `/init` 的 `project_init`、模型自己加载过的、
/// 有过能撤的 Studio 改动以后的 `undo_round`（项目里它常驻）。
///
/// 只照还原样发的那几条算，每一回从同一处起、照同一个先后重放，清单只在末尾长：次序一变、少一件，缓存就断。
/// 所以改动撤过了 `undo_round` 也留着；压缩盖掉的只看有没有过改动，有就放最前。`resume` 是接着写的那条：
/// 它的改动等写完再算，不然会插到它后来加载的前面
pub(crate) fn preload(conv: &Conversation, resume: Option<i64>, toolbox: &mut Toolbox) {
    let changed = |m: &store::Message| m.body["changes"].as_array().into_iter().flatten().any(|row| row["undo"]["kind"] == "studio");
    let undo = ["undo_round".to_string()];
    let (gone, kept) = conv.messages.split_at(super::body::kept_from(conv));
    if gone.iter().any(changed) {
        toolbox.preload(&undo);
    }
    for m in kept {
        toolbox.preload(&super::attach::tools(&refs::of_message(m)));
        if m.body["command"] == "init" {
            toolbox.preload(&["project_init".to_string()]);
        }
        toolbox.restore(&super::evidence::turns_of(&m.body));
        if resume != Some(m.id) && changed(m) {
            toolbox.preload(&undo);
        }
    }
}

/// `chat_env` 交回的：env、Studio 技能名录、项目层
type EnvParts<'a> = (ChatEnv<'a>, Vec<crate::skills::Skill>, Option<String>);

/// `answer` 的第一段：快照、技能、项目层，组这一回的 `ChatEnv`（工具箱已经在 `answer` 里组好）。交回 env 和后面要的
/// 自带和站主的技能、项目层
#[allow(clippy::too_many_arguments)]
fn chat_env<'a>(
    app: &'a AppHandle,
    state: &'a AppState,
    conv_uid: &'a str,
    view: &Arc<Mutex<LiveView>>,
    signal: &Slot,
    cancel: &'a AtomicBool,
    resume: Option<&Resume>,
    conv: &Conversation,
    project: &Option<crate::project::store::Project>,
    old: &Option<Value>,
    files: Option<Arc<crate::project::read::Files>>,
    scope: crate::engines::Scope,
    toolbox: &'a Toolbox,
    main: Pick,
) -> EnvParts<'a> {
    // 快照（2.0.0 第 6 期）：项目里能改的文件夹；接着开的一回「之前」照停下那一回的
    let undo = match (project.as_ref(), files.as_ref()) {
        (Some(p), Some(f)) if crate::project::undo::available() => {
            let rec = crate::project::undo::Recorder::new(
                &state.paths.root,
                &p.uid,
                f.folders
                    .iter()
                    .filter(|(_, w)| *w)
                    .map(|(r, _)| r.clone())
                    .collect(),
            );
            if let Some(r) = old.as_ref().and_then(|o| {
                serde_json::from_value::<crate::project::undo::Round>(o["undo"].clone()).ok()
            }) {
                rec.resume(&r);
            }
            Some(rec)
        }
        _ => None,
    };
    let general = general_skills(state);
    let layer = project.as_ref().map(|p| {
        crate::project::context::system_block(p, &crate::project::init::Templates::builtin().kinds())
    });
    let web_view = view.clone();
    let web_signal = signal.clone();
    let env = ChatEnv {
        state,
        app: Some(app),
        conversation: Some(conv_uid.to_string()),
        cancel,
        backfill: Box::new(|| crate::kb::index::start(app)),
        make_web: Box::new(move |interactive| web_kit(app, conv_uid, interactive.then(|| (web_view.clone(), web_signal.clone())))),
        web: std::sync::OnceLock::new(),
        silent_web: std::sync::OnceLock::new(),
        make_engine: Box::new(move || engine_kit(app, scope.clone())),
        engine: std::sync::OnceLock::new(),
        project: project.clone(),
        files,
        gate: Some(ChatGate {
            conv: conv_uid.into(),
            view: view.clone(),
            signal: signal.clone(),
            message: Mutex::new(resume.map(|r| r.message)),
            label: main.model.label.to_string(),
            toolbox,
            earlier: Mutex::new(None),
        }),
        undo,
        pen: Mutex::new(None),
        file_write: Mutex::new(()),
        deck_entries: Mutex::new(super::env::deck_entries_of(old.as_ref())),
        title: conv.title.clone(),
    };
    (env, general, layer)
}

/// `answer` 的第二段：接上停下的改库卡、系统提示、要压就先压，跑 harness，接回停下那一回。交回结果和存的时候要的
/// 系统提示、工具、窗口
#[allow(clippy::too_many_arguments)]
fn run_harness(
    state: &AppState,
    conv_uid: &str,
    view: &Arc<Mutex<LiveView>>,
    cancel: &AtomicBool,
    resume: Option<&Resume>,
    conv: &Conversation,
    old: &Option<Value>,
    model: &dyn Model,
    main: Pick,
    meter: &Meter,
    env: &ChatEnv,
    toolbox: &Toolbox,
    instructions: &str,
    general: &[crate::skills::Skill],
    layer: &Option<String>,
) -> Result<(Outcome, Vec<SystemBlock>, Vec<crate::gateway::ToolSpec>, u64), String> {
    let sink = |e: Event| {
        let mut new_handles: Vec<cite::Handle> = Vec::new();
        if let Ok(mut v) = view.lock() {
            match e {
                Event::Step(s) => v.steps.push(s),
                Event::Text(t) => {
                    v.text.push_str(&t);
                    new_handles = v.unchecked();
                }
                Event::Reset => v.text.clear(),
                Event::Plan(p) => v.plan = p,
                Event::Change(c) => {
                    v.changes.push(c.shown());
                    v.kept.push(c);
                }
                Event::Rebuttal(r) => {
                    v.rebuttals.push(r);
                    new_handles = v.unchecked();
                }
            }
        }
        // 新写出来的编号查一下库里有没有（库的锁在 view 的锁外面拿）：没有的正在写时也不给号，和存下的一样
        if !new_handles.is_empty() {
            let gone: Vec<cite::Handle> = state.with_db(|c| Ok(new_handles.iter().filter(|h| !cite::exists(c, **h).unwrap_or(true)).copied().collect())).unwrap_or_default();
            if let Ok(mut v) = view.lock() {
                v.checked.extend(new_handles);
                v.gone.extend(gone);
            }
        }
    };
    let ctx = Ctx {
        model,
        effort: main.effort,
        meter,
        conversation: Some(conv_uid),
        env,
        cancel,
        sink: &sink,
        limits: Limits { rounds: crate::gateway::commands::rounds(state), ..Limits::default() },
    };
    // 停在改库卡上、点过停或 App 重开过以后才答的（2.0.0 第 14 期）：照卡上存的那一份做，占位的那一句换成做了什么
    let mut settled_row = None;
    let patched: Option<Resume> = match resume {
        Some(r) if r.asked.card.kind == harness::perms::CHANGE => r.asked.answer.as_ref().map(|a| {
            // 已经发出的卡（含旧版本的卡）照当前许可结算，仍复核站主的开关。
            let mut card_tools = toolbox.clone().with_vision(main.model.vision());
            card_tools.preload(&[harness::perms::canonical(&r.asked.card.tool).to_string()]);
            let (text, is_err, row) = harness::perms::settle(&ctx, &card_tools, &r.asked.card, a);
            if let Some(row) = &row {
                sink(Event::Change(row.clone()));
            }
            settled_row = row;
            let mut r = r.clone();
            for part in &mut r.results.parts {
                if let Part::ToolResult { call_id, output, is_error, .. } = part
                    && *call_id == r.asked.call_id
                {
                    *output = text.clone();
                    *is_error = is_err;
                }
            }
            r
        }),
        _ => None,
    };
    let resume = patched.as_ref().or(resume);
    if let (Some(g), Some(old), Some(r)) = (&env.gate, old, resume) {
        *held(&g.earlier) = Some((old.clone(), r.clone(), settled_row.clone()));
    }
    // 对峙 Hook 的开关（设置 › Agent）：关着时系统提示不加那一条、循环不退回、不限 auditor 次数
    let confront = crate::agent::confront(state);
    let system = prompt::system_chat(instructions, toolbox, general, layer.as_deref(), confront);
    let mut restored = toolbox.clone().with_vision(main.model.vision());
    let window = crate::harness::clear::window_for(main.model);
    // 以前几回的页图从文件读回来（对话里只记了 SHA-256）；接着开的一回先补上那一批结果
    let past_of = |conv: &Conversation| {
        let mut past = history(conv);
        if let Some(r) = resume {
            past.push(r.results.clone());
        }
        crate::gateway::images::hydrate(&mut past, &state.paths.chat_images);
        past
    };
    let mut past = past_of(conv);
    restored.restore(&past);
    let mut specs = restored.specs_for(main.model.vision());
    // 压缩（2.0.0 第 10 期）：这一回的输入到窗口的八成，先把较早的回合换成摘要（和发请求同一个估法）。
    // 压过的：对话比上次压完又长了一截才再压（第 13 期，`compact::due`）
    let mut early: Vec<Step> = Vec::new();
    let (lean, mut toolbox) = (std::cell::OnceCell::new(), toolbox);
    let sent = sendable(&past, main.model.vision());
    let last_after = conv.summaries.last().map(|s| s.tokens_after.max(0) as u64);
    if compact::due(compact::estimate(&system, &specs, &sent), compact::estimate_messages(&sent), window, last_after) {
        let s = Step::new("think", "压缩较早的对话");
        sink(Event::Step(s.clone()));
        early.push(s);
        let w = compact::Writer { model, meter, cancel };
        match compact::compact(state, conv_uid, &w, compact::KEEP, &evidence::app_reads) {
            Ok(Some(_)) => {
                let fresh = state.with_db(|c| store::get(c, conv_uid))?;
                past = past_of(&fresh);
                // 摘要盖掉的那几回加载的不再带，和下一回算出来的一样
                toolbox = lean.get_or_init(|| {
                    let mut lean = toolbox.unloaded();
                    preload(&fresh, resume.map(|r| r.message), &mut lean);
                    lean
                });
                restored = toolbox.clone().with_vision(main.model.vision());
                restored.restore(&past);
                specs = restored.specs_for(main.model.vision());
                // 压完还在门槛上（最近几回本身就大）：说一声，下一回不再压，等对话再长一截
                if compact::over(compact::estimate(&system, &specs, &sendable(&past, main.model.vision())), window) {
                    let s = Step::new("think", "压过仍长");
                    sink(Event::Step(s.clone()));
                    early.push(s);
                }
            }
            Ok(None) => {}
            Err(e) => {
                let s = Step::new("think", format!("没压成：{e}"));
                sink(Event::Step(s.clone()));
                early.push(s);
            }
        }
    }
    let mut outcome = harness::run_main(&ctx, &system, toolbox, past, "chat", confront);
    if let Some(row) = settled_row {
        outcome.changes.insert(0, row);
    }
    if !early.is_empty() {
        early.append(&mut outcome.steps);
        outcome.steps = early;
    }
    if let (Some(r), Some(old)) = (resume, old.as_ref()) {
        outcome = resumed(old, r, outcome, toolbox);
    }
    if !outcome.tool_specs.is_empty() {
        specs.clone_from(&outcome.tool_specs);
    }
    Ok((outcome, system, specs, window))
}

/// `answer` 的第三段：写这一回的 body（快照、小环；接着开的一回留下原来的卡）
#[allow(clippy::too_many_arguments)]
fn save_answer(
    state: &AppState,
    conv_uid: &str,
    env: ChatEnv,
    outcome: Outcome,
    main: Pick,
    window: u64,
    system: &[SystemBlock],
    specs: &[crate::gateway::ToolSpec],
    old: &Option<Value>,
) -> Result<(Value, Option<i64>), String> {
    let message = env
        .gate
        .as_ref()
        .and_then(|g| g.message.lock().ok().and_then(|m| *m));
    let round = env.undo.as_ref().and_then(|u| u.finish());
    drop(env);
    // 号照这一支的表接着编（2.0.3）
    let (cites, kept, mut calcs) = state.with_db(|c| {
        let mut turn = super::numbers::Turn::load(c, conv_uid, message)?;
        Ok((turn.cites(c, &super::body::cite_text(&outcome))?, turn.kept(), super::calcs::saved_calcs(c, conv_uid)?))
    })?;
    calcs.extend(super::calcs::seen_in(&outcome.turns).calcs);
    let mut body = reply_body(&outcome, main.model.label, &cites, &kept);
    super::body::show_calcs(&mut body, &calcs);
    if let Some(r) = round {
        body["undo"] = json!(r);
    }
    // 小环（2.0.0 第 10 期）：窗口多大、系统提示和工具各占多少
    body["context"] = compact::context_note(window, compact::estimate(system, &[], &[]), compact::estimate(&[], specs, &[]), main.model.vision());
    Ok((
        match old.as_ref() {
            Some(old) => keep_cards(body, old),
            None => body,
        },
        message,
    ))
}
