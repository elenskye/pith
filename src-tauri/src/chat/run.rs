//! 对话的一回（1.1.0 第 2 期）：站主说一句 → 后台线程跑 Agent 循环（`harness`）→ 存成一条消息。
//!
//! - 跑的时候的样子在 `super::live`；给模型看的对话、存下的回答在 `super::body`。
//! - 模型：设置里选的对话模型和子代理模型，思考照设置里每个模型定的。开发版、测试用模拟模型（`harness::brain`）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use crate::AppHandle;
use tauri::Manager;

use super::store::{self, Conversation};
// 跑的时候的样子、拼对话和存回答的在 `live`、`body`；别处经这里用
pub use super::body::{for_ui, history, paragraphs, reply_body, save_reply, skills_on, you_body_with};
pub(super) use super::body::sendable;
pub use super::live::{CARD_GONE, Claim, LiveView, Runs, Signal, Slot, save_half};
pub(super) use super::live::{ATTACH, held};
#[cfg(test)]
pub use super::{body::{skills_for, you_body}, live::BUSY};
use super::{compact, evidence, guest, refs};
use crate::AppState;
// 挑模型、造模型在网关（`chat::tasks` 经这里用）
pub(super) use crate::gateway::commands::{build, usable as ready};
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

use super::env::{ChatEnv, ChatGate, CrewModels, engine_kit, web_kit};

// ---------- 模型 ----------

/// 这一回答话的是谁（2.0.0 第 15 期）：`main` 是不是这段对话的主角色——这一句没点名（空的）、点名的就是对话的角色、
/// 点名的角色找不到了，都算主角色（对话的角色删了的照 Picky，但照样是主角色，对话换过的预设照样管用）
pub struct Speaker {
    pub role: store::Role,
    pub main: bool,
}

/// 这一回答话的角色：`author` 是 `@` 点名的（空的、等于对话的角色、认不得的就是主角色）
pub fn speaker(c: &rusqlite::Connection, conv: &Conversation, author: &str) -> Result<Speaker, String> {
    if !author.is_empty() && author != conv.role
        && let Ok(role) = store::role_get(c, author)
    {
        return Ok(Speaker { role, main: false });
    }
    Ok(Speaker { role: store::main_role(c, &conv.role)?, main: true })
}

/// 这一回答话的用哪个预设（站主 12-05 定）：主角色 → `conv.preset_effective`（和界面上显示的是同一个，`store::get` 算的：
/// 这段对话换过的 → 角色的 → 「日常」）；`@` 点名答一句的（别的角色）→ 它自己角色的 → 「日常」，不看这段对话换过的
pub fn speaker_preset(setup: &crate::gateway::presets::Setup, conv: &Conversation, who: &Speaker) -> String {
    if who.main { conv.preset_effective.clone() } else { setup.main_preset(None, Some(&who.role.model)) }
}

/// 这段对话回答用的模型和账本（站主点「压缩」时写摘要用；以前用「对话」那一格的地方）：主角色这一回用的预设
pub fn conv_model(app: &AppHandle, conv_uid: &str) -> Result<(Box<dyn Model>, Meter), String> {
    let state: tauri::State<AppState> = app.state();
    let preset = state.with_db(|c| store::get(c, conv_uid).map(|v| v.preset_effective))?;
    let main = crate::gateway::commands::picks(app, &state, Some(&preset)).main;
    if !ready(app, &state, main.model.provider) {
        return Err(crate::gateway::commands::not_ready(main.model.provider));
    }
    let mut meter = Meter::new(&state.paths.root, crate::agent::budget(&state), crate::gateway::meter::prices(&state));
    meter.free = crate::gateway::commands::free(&state);
    Ok((build(app, &state, main)?, meter))
}

/// 还没答过一回的小环（2.0.3）：系统提示和工具现估（这个角色、这些插件、在不在项目里；项目层不算）
pub fn fixed_estimate(state: &AppState, role: &str, project: Option<&str>, vision: bool) -> Result<(u64, u64), String> {
    let role = state.with_db(|c| store::main_role(c, role))?;
    let p = match project {
        Some(p) => state.with_db(|c| crate::project::store::find(c, p))?,
        None => None,
    };
    let off = crate::plugins::off(state);
    let toolbox = Toolbox::for_chat(p.is_some()).with_perms(&super::perms::load(state)).without_plugins(&off);
    let general = general_skills(state, &skills_on(&state.paths.root, p.as_ref(), &off));
    let system = prompt::system_for(&role, &toolbox, &general, None);
    Ok((compact::estimate(&system, &[], &[]), compact::estimate(&[], &toolbox.specs_for(vision), &[])))
}

/// 系统提示第一块的技能名录：项目的不算（进项目层）；「自己决定用」关掉的不列（设置 › 插件），`/` 点名、load_skill 照常读得到（env 拿的是全部）。
/// 真跑和现估都走这里
fn general_skills(state: &AppState, skills: &[crate::plugins::Skill]) -> Vec<crate::plugins::Skill> {
    crate::plugins::listed(&skills.iter().filter(|s| s.origin != "project").cloned().collect::<Vec<_>>(), &crate::plugins::manual(state))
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
    match crate::project::undo::undo(&state.paths.root, &round, false) {
        Ok(crate::project::undo::Undone::Done(n)) => {
            let _ = state.with_db(|c| store::mark_undone(c, id, &crate::text::now_iso()));
            n
        }
        _ => 0,
    }
}

/// 重答的那一句：第几条、改成的字、谁答、斜杠命令、项目的环境、`@` 点名的
pub struct Retry {
    pub position: i64,
    pub text: String,
    pub role: String,
    pub command: Option<String>,
    pub env: Option<String>,
    pub refs: Vec<refs::Ref>,
}

/// 重答：站主那一句另起一版（同一个事务里，做完了、卡还没存的后台的活接在新的这一句后面，这一回看得到），
/// 加成了才调 `undo`（撤那一版改的文件）：加不成的，文件和对话都原样
pub fn retry_in(db: &impl crate::kb::Db, data: &std::path::Path, uid: &str, r: &Retry, today: &str, now: &str, undo: impl FnOnce()) -> Result<(), String> {
    db.with(|c| {
        // 新的一版接在原来那句的上一条后面：编号表只算到那里（后面那一版的回答不算）
        let mut conv = super::numbers::numbered(c, uid)?;
        if let Some(i) = conv.messages.iter().position(|m| m.position == r.position) {
            conv.messages.truncate(i);
        }
        let body = you_body_with(c, data, &conv, &r.text, &r.role, today, r.command.as_deref(), r.env.as_deref(), &r.refs)?;
        let tx = crate::common::Tx::begin(c)?;
        store::add_variant(c, uid, r.position, &r.text, &body, now)?;
        super::tasks::post_ready(c, uid, now)?;
        tx.commit()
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

/// 接着开的一回和停下的那一回并成一回：对话、状态行、问过的卡、钱都接上，回答照全部重算
pub fn resumed(old: &Value, r: &Resume, mut o: Outcome, toolbox: &Toolbox) -> Outcome {
    let mut turns: Vec<Message> = field(old, "transcript");
    turns.push(r.results.clone());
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
    o.cost_usd += old.get("costUsd").and_then(Value::as_f64).unwrap_or(0.0);
    let t: crate::gateway::Tokens = field(old, "tokens");
    o.tokens = crate::gateway::Tokens { input: o.tokens.input + t.input, output: o.tokens.output + t.output, cache_read: o.tokens.cache_read + t.cache_read, cache_write: o.tokens.cache_write + t.cache_write };
    o.text = harness::answer_text(&o.turns, toolbox);
    o
}

/// 停下那一回写出来、留到最后的字（`harness::answer_text` 去掉「一个字没留就取最后一段」那一步）：接着开的一回先摆上
fn kept_text(turns: &[Message], toolbox: &Toolbox) -> String {
    let mut answer: Vec<String> = Vec::new();
    for m in turns.iter().filter(|m| m.role == Who::Assistant) {
        if m.tool_calls().iter().any(|(_, n, _)| toolbox.gathers(n)) {
            answer.clear();
            continue;
        }
        let t = m.text();
        if !t.trim().is_empty() {
            answer.push(t.trim().to_string());
        }
    }
    answer.join("\n\n")
}

/// 并好的 body：停下那一回的交付卡、交接单、技能提议，新的一回没有就留着
fn keep_cards(mut body: Value, old: &Value) -> Value {
    for k in ["delivery", "task", "skill", "report"] {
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
    // 先占位（和后台的活做完自己接的那一回抢的是同一个位置），占到了再收卡；收不成让出来
    let author = state.with_db(|c| match store::pending_get(c, conv)? {
        Some(p) => Ok(store::message_body(c, p.message)?.0),
        None => Ok(String::new()),
    })?;
    // 在跑、没在等：给了卡号的是答给一张已经收起来的卡
    let claim = runs.claim(conv, &author).map_err(|e| if card.is_some() { CARD_GONE.to_string() } else { e })?;
    match state.with_db(|c| take_pending(c, conv, answer, card)) {
        Ok((resume, _)) => {
            launch(app, conv, claim, Some(resume), false);
            Ok(())
        }
        Err(e) => {
            runs.release(conv, &claim);
            Err(e)
        }
    }
}

/// 存着的那张卡答了：核对卡号、收掉，交回接着开一回要的东西和那条消息是谁答的。
/// 卡停在的那条消息不在看着的那一支上（换过一版）：那一批工具结果接不到这一支上，卡收掉（记成没回答）、不认
pub fn take_pending(c: &rusqlite::Connection, conv: &str, answer: Answer, card: Option<&str>) -> Result<(Resume, String), String> {
    let p = store::pending_get(c, conv)?.ok_or(CARD_GONE)?;
    let kept = p.card.get("id").and_then(Value::as_str).unwrap_or("");
    if card.is_some_and(|id| id != kept) {
        return Err(CARD_GONE.into());
    }
    if !store::on_path(c, conv, p.message)? {
        retire_in(c, conv, &crate::text::now_iso())?;
        return Err(CARD_GONE.into());
    }
    let (author, _) = store::message_body(c, p.message)?;
    let r = resume_of(&p, Some(answer))?;
    store::pending_drop(c, conv)?;
    Ok((r, author))
}

/// 在后台开始回答（占位 + 起线程）。`author` 是这一句请的角色（`@`），空的就是对话的角色
pub fn start(app: &AppHandle, conv: &str, author: &str) -> Result<(), String> {
    let runs: tauri::State<Runs> = app.state();
    let claim = runs.claim(conv, author)?;
    launch(app, conv, claim, None, false);
    Ok(())
}

/// 占好位置以后起那一回的线程。`auto`：后台的活做完、主角色自己接的一回（不能再派后台的活，2.0.0 第 13 期）
pub fn launch(app: &AppHandle, conv: &str, claim: Claim, resume: Option<Resume>, auto: bool) {
    let Claim { view, cancel, signal, saved, author } = claim;
    let (app, conv) = (app.clone(), conv.to_string());
    std::thread::spawn(move || {
        // 这一回怎么结束（连崩了）都把自己从「在回答」里拿掉（要接的交给下一回）
        let _leave = Leave { app: app.clone(), conv: conv.clone(), view: view.clone() };
        let state: tauri::State<AppState> = app.state();
        // 崩了当成一回出错的回答存下来：站主看得到一句话，对话接着能用
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| answer(&app, &conv, &author, &view, &signal, &cancel, resume.as_ref(), auto))).unwrap_or_else(|_| Err("这一回出了内部错误，停了。再说一遍试试。".into()));
        // 退出时没等到这里、已经替它存了半截的：不再存一遍
        if saved.swap(true, Ordering::SeqCst) {
            return;
        }
        let now = crate::text::now_iso();
        // 这一回已经改了的库（出错了也存进那一条，那几行还能撤）
        let kept = view.lock().map(|v| v.kept.clone()).unwrap_or_default();
        let saved = match ran {
            Ok((body, id)) => state.with_db(|c| save_reply(c, &conv, &author, id, &body, &now).map(|_| ())),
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
                None => state.with_db(|c| store::add_message(c, &conv, &author, &json!({ "steps": [], "paragraphs": [], "ending": Ending::Error, "note": e, "changes": kept }), &now)),
            },
        };
        if let Err(e) = saved {
            eprintln!("存不进回答：{e}");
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
    let text = match kept.first().filter(|k| k.tool == r.asked.card.tool) {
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
        // 这一回答的时候做完的后台的活（2.0.0 第 13 期）：回答已经存下了，先存卡；要接就把「在回答」的位置原地交给下一回
        // （界面上没有「不在答」的空档），再拿掉自己
        if let Some(role) = super::tasks::settle(&self.app, &self.conv)
            && let Some(claim) = runs.hand_over(&self.conv, &self.view, &role)
        {
            launch(&self.app, &self.conv, claim, None, true);
            return;
        }
        runs.leave(&self.conv, &self.view);
        // 拿掉以后再看一次：收尾这一会儿刚做完的
        super::tasks::deliver(&self.app, &self.conv);
    }
}

/// 引擎工具的 `FILE-n` 认哪几个库里的文件：这段对话勾的，加项目引用的。项目里的对话一个库没勾：就是项目引用的那几个
/// （以前这时是「全部」：项目没引用的库里的文件也读得到）。都空着才是全部
pub fn file_scope(conv_kbs: &[String], project_kbs: Option<&[String]>) -> Vec<String> {
    let mut out = conv_kbs.to_vec();
    out.extend(project_kbs.into_iter().flatten().filter(|k| !conv_kbs.contains(k)).cloned());
    out
}

/// 跑一回，交回存下的 body 和它该写进的那条消息（停在 ASK 卡上存过、或者接着开的一回）
#[allow(clippy::too_many_arguments)]
fn answer(app: &AppHandle, conv_uid: &str, author: &str, view: &Arc<Mutex<LiveView>>, signal: &Slot, cancel: &AtomicBool, resume: Option<&Resume>, auto: bool) -> Result<(Value, Option<i64>), String> {
    let state: tauri::State<AppState> = app.state();
    let (conv, main_role, kbs, project, old, preset) = state.with_db(|c| {
        // 编号表从这里起算（`v.turn`）：老对话先补编号
        let conv = super::numbers::numbered(c, conv_uid)?;
        let role = store::main_role(c, &conv.role)?;
        let old = match resume {
            Some(r) => Some(store::message_body(c, r.message)?.1),
            None => None,
        };
        // 主模型（2.0.0 第 15 期）：主角色答 → 这段对话换过的 → 角色的；`@` 点名的答 → 它自己的
        let preset = speaker_preset(&crate::gateway::presets::load_in(c)?, &conv, &speaker(c, &conv, author)?);
        Ok((conv, role, crate::kb::store::kbs_list(c)?, crate::project::store::of_conversation(c, conv_uid)?, old, preset))
    })?;
    let pk = crate::gateway::commands::picks(app, &state, Some(&preset));
    let (main, strong) = (pk.main, pk.sub);
    if !ready(app, &state, main.model.provider) {
        return Err(crate::gateway::commands::not_ready(main.model.provider));
    }
    let model = build(app, &state, main)?;
    let strong_model = build(app, &state, strong)?;
    // 子代理的模型：「查和搜」在哪都有；「工」只在项目里派得出（`work_areas`），「审」不在项目里时核草稿（2.0.0 第 13 期）
    let crew = Some(CrewModels { worker: build(app, &state, pk.worker)?, worker_effort: pk.worker.effort, review: build(app, &state, pk.review)?, review_effort: pk.review.effort, find: build(app, &state, pk.find)?, find_effort: pk.find.effort });
    let mut meter = Meter::new(&state.paths.root, crate::agent::budget(&state), crate::gateway::meter::prices(&state));
    meter.free = crate::gateway::commands::free(&state);
    let provider = main.model.provider;
    // 项目里的对话：项目的文件夹（读过的文件记在这里）；引擎工具的 FILE-n 只认这段对话勾的库和项目引用的库（`file_scope`）
    let files = project.as_ref().and_then(|p| crate::project::read::Files::of(p).ok()).map(|f| Arc::new(f.with_spill(crate::project::spill::dir(&state.paths.root, conv_uid))));
    let scope = crate::engines::Scope { kbs: file_scope(&conv.kbs, project.as_ref().map(|p| p.kbs.as_slice())), files: files.clone() };
    // 项目里的对话：工具箱里没有 project_init，系统提示多一块项目层（2.0.0）；技能：自带的、站主的进第一块，项目的进项目层
    // GPT 这一家改几处用 V4A 补丁（`apply_patch`），别家用 `write_patch`（2.0.0 第 6 期）
    // 关掉的插件：它的工具、技能都不给（设置 › Agent）
    let off = crate::plugins::off(&state);
    let toolbox = Toolbox::for_chat(project.is_some())
        .v4a(provider == crate::gateway::Provider::Openai)
        .with_perms(&super::perms::load(&state))
        .without_plugins(&off);
    // 编号表（2.0.3）：这一支到现在的（接着写的那一条不算，它会整条重写）。接着开的一回：先把停下那一回的步骤、
    // 写出来的字、改的库摆上，界面上从头到尾只有一条（不再和存下的那半条各显示一份）
    if let Ok(mut v) = view.lock() {
        v.turn = super::numbers::Turn::of(&conv.messages, resume.map(|r| r.message));
        if let (Some(r), Some(old)) = (resume, old.as_ref()) {
            v.into = conv.messages.iter().find(|m| m.id == r.message).map(|m| m.position);
            let mut steps: Vec<Step> = field(old, "steps");
            steps.append(&mut v.steps);
            v.steps = steps;
            let said = kept_text(&field::<Vec<Message>>(old, "transcript"), &toolbox);
            if !said.trim().is_empty() {
                v.text = format!("{said}\n\n{}", v.text);
            }
            let mut changes: Vec<harness::perms::Row> = field::<Vec<harness::perms::Row>>(old, "changes").iter().map(|c| c.shown()).collect();
            changes.append(&mut v.changes);
            v.changes = changes;
        }
    }
    let (env, general, layer, kb) = chat_env(app, &state, conv_uid, author, view, signal, cancel, resume, auto, &conv, &kbs, &project, &old, files, scope, &off, &toolbox, main, provider, crew);
    let (outcome, system, specs, window) = run_harness(&state, conv_uid, author, view, cancel, resume, &conv, &old, model.as_ref(), main, strong_model.as_ref(), strong, &meter, &env, &toolbox, &main_role, &general, &layer)?;
    save_answer(&state, conv_uid, author, env, outcome, kb, main, window, &system, &specs, &old)
}

/// `chat_env` 交回的：env、自带和站主的技能、项目层、勾的头一个知识库
type EnvParts<'a> = (ChatEnv<'a>, Vec<crate::plugins::Skill>, Option<String>, Option<(String, String)>);

/// `answer` 的第一段：快照、技能、项目层，组这一回的 `ChatEnv`（工具箱已经在 `answer` 里组好）。交回 env 和后面要的
/// 自带和站主的技能、项目层、这段对话勾的头一个知识库
#[allow(clippy::too_many_arguments)]
fn chat_env<'a>(
    app: &'a AppHandle,
    state: &'a AppState,
    conv_uid: &'a str,
    author: &str,
    view: &Arc<Mutex<LiveView>>,
    signal: &Slot,
    cancel: &'a AtomicBool,
    resume: Option<&Resume>,
    auto: bool,
    conv: &Conversation,
    kbs: &[crate::kb::store::KnowledgeBase],
    project: &Option<crate::project::store::Project>,
    old: &Option<Value>,
    files: Option<Arc<crate::project::read::Files>>,
    scope: crate::engines::Scope,
    off: &[String],
    toolbox: &'a Toolbox,
    main: Pick,
    provider: crate::gateway::Provider,
    crew: Option<CrewModels>,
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
    let skills = skills_on(&state.paths.root, project.as_ref(), off);
    let general = general_skills(state, &skills);
    let layer = project.as_ref().map(|p| {
        let mut l = crate::project::context::system_block(p, &crate::project::init::Templates::builtin().kinds());
        let mine: Vec<crate::plugins::Skill> = skills.iter().filter(|s| s.origin == "project").cloned().collect();
        if let Some(cat) = crate::project::skills::catalog_block(&mine) {
            l.push_str(&format!("\n\n{cat}"));
        }
        l
    });
    let kb = conv.kbs.first().and_then(|u| kbs.iter().find(|k| &k.uid == u)).map(|k| (k.uid.clone(), k.name.clone()));
    let env = ChatEnv {
        state,
        kbs: conv.kbs.clone(),
        conversation: Some(conv_uid.to_string()),
        cancel,
        backfill: Box::new(|| crate::kb::index::start(app)),
        make_web: Box::new(move || web_kit(app, provider, conv_uid)),
        web: std::sync::OnceLock::new(),
        make_engine: Box::new(move || engine_kit(app, scope.clone())),
        engine: std::sync::OnceLock::new(),
        project: project.clone(),
        files,
        skills: skills.clone(),
        gate: Some(ChatGate {
            conv: conv_uid.into(),
            author: author.into(),
            view: view.clone(),
            signal: signal.clone(),
            message: Mutex::new(resume.map(|r| r.message)),
            label: main.model.label.to_string(),
            kb: kb.clone(),
            toolbox,
            guests_saved: Mutex::new(0),
        }),
        make_guest: Some(Box::new(move |preset: &str| {
            let state: tauri::State<AppState> = app.state();
            let pk = crate::gateway::commands::picks(app, &state, Some(preset).filter(|p| !p.is_empty()));
            let model = build(app, &state, pk.main)?;
            Ok((model, pk.main.effort))
        })),
        undo,
        pen: Mutex::new(None),
        title: conv.title.clone(),
        crew,
        layer: layer.clone(),
        // 派到后台（2.0.0 第 13 期）；自己接的那一回不再派（不然一件接一件停不下来）
        spawn: (!auto).then(|| Box::new(move |ask: &harness::crew::TaskAsk| super::tasks::spawn(app, conv_uid, ask)) as Box<super::env::Spawn>),
        starter: Some(Box::new(move |s: &super::changes::Start, go: bool| super::changes::start_in_app(app, s, go))),
    };
    (env, general, layer, kb)
}

/// `answer` 的第二段：接上停下的改库卡、系统提示、要压就先压，跑 harness，接回停下那一回。交回结果和存的时候要的
/// 系统提示、工具、窗口
#[allow(clippy::too_many_arguments)]
fn run_harness(
    state: &AppState,
    conv_uid: &str,
    author: &str,
    view: &Arc<Mutex<LiveView>>,
    cancel: &AtomicBool,
    resume: Option<&Resume>,
    conv: &Conversation,
    old: &Option<Value>,
    model: &dyn Model,
    main: Pick,
    strong_model: &dyn Model,
    strong: Pick,
    meter: &Meter,
    env: &ChatEnv,
    toolbox: &Toolbox,
    main_role: &store::Role,
    general: &[crate::plugins::Skill],
    layer: &Option<String>,
) -> Result<(Outcome, Vec<SystemBlock>, Vec<crate::gateway::ToolSpec>, u64), String> {
    let sink = |e: Event| {
        let mut new_handles: Vec<cite::Handle> = Vec::new();
        // 请来的角色那一条：页边注先在库里取好，再拿 view 的锁（不在 view 的锁里等库的锁：库 → Runs → view 会绕成环）
        let e = match e {
            Event::Guest(g) => {
                // 号照这一回的表接着编（2.0.3）：先拿一份表，查完库再写回去
                let mut turn = view.lock().map(|v| v.turn.clone()).unwrap_or_default();
                let cites = state.with_db(|c| turn.cites(c, &g.text)).unwrap_or_default();
                let mut b = guest::body(&g, author, &cites);
                b.as_object_mut().map(|o| o.remove("transcript"));
                if let Ok(mut v) = view.lock() {
                    v.turn = turn;
                    v.guests.push(json!({ "author": g.role, "body": b }));
                }
                return;
            }
            e => e,
        };
        if let Ok(mut v) = view.lock() {
            match e {
                Event::Step(s) => v.steps.push(s),
                Event::Text(t) => {
                    v.text.push_str(&t);
                    new_handles = v.unchecked();
                }
                Event::Reset => v.text.clear(),
                // 同一格换状态：原地换，顺序照派的先后
                Event::Board(b) => match v.board.iter_mut().find(|x| x.id == b.id) {
                    Some(x) => *x = b,
                    None => v.board.push(b),
                },
                Event::Plan(p) => v.plan = p,
                Event::Change(c) => {
                    v.changes.push(c.shown());
                    v.kept.push(c);
                }
                Event::Guest(_) => {}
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
        strong: Some((strong_model, strong.effort)),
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
            let (text, is_err, row) = harness::perms::settle(&ctx, &r.asked.card, a);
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
    let mut system = prompt::system_for(main_role, toolbox, general, layer.as_deref());
    // 能请的角色（2.0.0 第 12 期）：从库里取，去掉这一回在答的（`@` 点名的就是它，和 `ask_role` 拒的是同一个）
    if toolbox.has("ask_role")
        && let Some(r) = state.with_db(|c| Ok((store::roles_list(c)?, guest::asker(c, &conv.role, author)?.uid))).ok().and_then(|(rs, me)| prompt::roster(&rs, &me))
    {
        system.push(SystemBlock { text: r, cache: true });
    }
    // 这段对话有报告（2.0.0 第 16 期）：追问改这一份
    if let Some(card) = state.with_db(|c| crate::report::card_of(c, conv_uid)).ok().flatten() {
        system.push(SystemBlock { text: prompt::report_note(&card), cache: true });
    }
    let specs = toolbox.specs_for(main.model.vision());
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
    // 压缩（2.0.0 第 10 期）：这一回的输入到窗口的八成，先把较早的回合换成摘要（和发请求同一个估法）。
    // 压过的：对话比上次压完又长了一截才再压（第 13 期，`compact::due`）
    let mut early: Vec<Step> = Vec::new();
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
    let mut outcome = harness::run(&ctx, &system, toolbox, past, "chat");
    if let Some(row) = settled_row {
        outcome.changes.insert(0, row);
    }
    if !early.is_empty() {
        early.append(&mut outcome.steps);
        outcome.steps = early;
    }
    // 这一回起的后台命令一起停（留着的 dev server 不动，2.0.0 第 8 期）
    crate::project::background::stop_owned(conv_uid);
    if let (Some(r), Some(old)) = (resume, old.as_ref()) {
        outcome = resumed(old, r, outcome, toolbox);
    }
    Ok((outcome, system, specs, window))
}

/// `answer` 的第三段：请来的角色先存，再写这一回的 body（快照、小环；接着开的一回留下原来的卡）
#[allow(clippy::too_many_arguments)]
fn save_answer(
    state: &AppState,
    conv_uid: &str,
    author: &str,
    env: ChatEnv,
    outcome: Outcome,
    kb: Option<(String, String)>,
    main: Pick,
    window: u64,
    system: &[SystemBlock],
    specs: &[crate::gateway::ToolSpec],
    old: &Option<Value>,
) -> Result<(Value, Option<i64>), String> {
    let kb = kb.as_ref().map(|(u, n)| (u.as_str(), n.as_str()));
    let message = env
        .gate
        .as_ref()
        .and_then(|g| g.message.lock().ok().and_then(|m| *m));
    let round = env.undo.as_ref().and_then(|u| u.finish());
    let skip = env.gate.as_ref().and_then(|g| g.guests_saved.lock().ok().map(|n| *n)).unwrap_or(0);
    drop(env);
    // 请来的角色答的：先存，排在这一回的回答前面；号照这一支的表接着编（2.0.3），回答接在它们后面
    let (cites, mut calcs) = state.with_db(|c| {
        let mut turn = super::numbers::Turn::load(c, conv_uid, message)?;
        if outcome.guests.len() > skip {
            guest::save(c, conv_uid, author, &outcome.guests[skip..], &mut turn, &crate::text::now_iso())?;
        }
        Ok((turn.cites(c, &outcome.text)?, crate::report::saved_calcs(c, conv_uid)?))
    })?;
    calcs.extend(crate::report::seen_in(&outcome.turns).calcs);
    let mut body = reply_body(&outcome, main.model.label, kb, &cites);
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
