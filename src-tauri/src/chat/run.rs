//! 对话的一回（1.1.0 第 2 期）：站主说一句 → 后台线程跑 Agent 循环（`harness`）→ 存成一条消息。
//!
//! - 跑的时候界面每 0.2 秒问一次 `chat_live`：状态行到哪一格、正文写到哪了；点停是 `chat_stop`。
//! - 给模型看的对话由存下的消息拼出来：站主那一条用当时发出去的样子（`sent`），Pith 那一条用存下的 `transcript`，
//!   原样重放、只往后追加，缓存才命中。演示的回答（1.0.x 的 `mock: true`）不放进去。
//! - 模型：设置里选的对话模型和子代理模型，思考照设置里每个模型定的（`decisions/0041`）。开发版、测试用模拟模型（`harness::brain`）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

use super::store::{self, Conversation};
use super::{compact, evidence, guest, refs};
use crate::AppState;
use crate::gateway::catalog::Pick;
use crate::gateway::meter::Meter;
use crate::gateway::mock::MockModel;
use crate::gateway::{Message, Model, Part, Provider, Role as Who, SystemBlock};
use crate::harness::tools::Toolbox;
use crate::kb::cite::{self, Cite};
use crate::harness::ask::Answer;
use crate::harness::{self, AskCard, Asked, Ctx, Ending, Event, Limits, Outcome, Step, prompt};

/// 正在回答的那一回（界面轮询看到的样子）
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LiveView {
    pub run: String,
    /// 谁在答（角色 uid）
    pub author: String,
    pub steps: Vec<Step>,
    /// 正在写的正文
    pub text: String,
    pub started_at: String,
    /// 停在闸门上等站主的 ASK 卡（2.0.0 第 5 期）
    pub ask: Option<AskCard>,
    /// 任务板：这一回派的「工」「审」（2.0.0 第 7 期）
    pub board: Vec<harness::BoardItem>,
    /// 任务清单（2.0.0 第 11 期）
    pub plan: Vec<harness::PlanItem>,
    /// 这一回请来的角色答的（2.0.0 第 12 期）：和存下的那一条同一个样子（`guest::body`）
    pub guests: Vec<Value>,
    /// 这一回改的库（2.0.0 第 14 期）：「改了 3 条 · 撤销」，不带怎么撤
    pub changes: Vec<harness::perms::Row>,
    /// 同上，带怎么撤：只给 Rust（退出时没答完、出错了，存进 body 还能撤），不给界面
    #[serde(skip)]
    pub kept: Vec<harness::perms::Row>,
}

/// 交给等着的闸门的
#[derive(Clone, Debug, PartialEq)]
pub enum Signal {
    Answer(Answer),
    /// 站主没回答，直接发了新消息
    Retire,
}

pub type Slot = Arc<Mutex<Option<Signal>>>;

struct Live {
    view: Arc<Mutex<LiveView>>,
    cancel: Arc<AtomicBool>,
    signal: Slot,
    author: String,
    /// 这一回的结果有人存了（平时是它自己的线程；退出时没等到它收尾，`window::drain` 替它存已经写出来的）
    saved: Arc<AtomicBool>,
}

/// 退出时还没收尾的一回：已经写出来的
pub struct Half {
    pub conv: String,
    pub author: String,
    pub view: LiveView,
    saved: Arc<AtomicBool>,
}

impl Half {
    /// 没存成（或者不该存）：还给它自己的线程，万一它赶在进程结束前收了尾
    pub fn give_back(&self) {
        self.saved.store(false, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub struct Runs {
    live: Mutex<HashMap<String, Live>>,
}

/// 占好的「在回答」的位置（[`Runs::claim`]）：起那一回的线程要用的几样（2.0.0 第 13 期：先占位、再存站主这一句、再起线程）
pub struct Claim {
    pub(super) view: Arc<Mutex<LiveView>>,
    cancel: Arc<AtomicBool>,
    signal: Slot,
    saved: Arc<AtomicBool>,
    author: String,
}

impl Claim {
    fn new(author: &str) -> Result<Claim, String> {
        Ok(Claim {
            view: Arc::new(Mutex::new(LiveView { run: crate::common::new_uid()?, author: author.into(), started_at: crate::text::now_iso(), ..Default::default() })),
            cancel: Arc::new(AtomicBool::new(false)),
            signal: Arc::new(Mutex::new(None)),
            saved: Arc::new(AtomicBool::new(false)),
            author: author.into(),
        })
    }

    fn live(&self) -> Live {
        Live { view: self.view.clone(), cancel: self.cancel.clone(), signal: self.signal.clone(), author: self.author.clone(), saved: self.saved.clone() }
    }
}

/// 这段对话正在回答
pub const BUSY: &str = "上一句还在回答。等它答完，或者先点停。";

/// 确认卡上「把这个文件夹挂成项目」那一项
pub(super) const ATTACH: &str = "挂上";

/// 答给一张已经不在等的卡
pub const CARD_GONE: &str = "这张卡已经收起来了。";

/// 中毒的锁照样用：某一回的线程崩了，不该让这段对话从此「一直在回答」、别的对话也跟着坏
pub(super) fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Runs {
    pub fn running(&self, conv: &str) -> bool {
        held(&self.live).contains_key(conv)
    }

    /// 占位：这段对话没在回答才占得到（查和占在同一把锁里，两处同时来只有一处占到）
    pub fn claim(&self, conv: &str, author: &str) -> Result<Claim, String> {
        let c = Claim::new(author)?;
        let mut live = held(&self.live);
        if live.contains_key(conv) {
            return Err(BUSY.into());
        }
        live.insert(conv.to_string(), c.live());
        Ok(c)
    }

    /// 占了没用上（存站主这一句没存成）：让出来。只让自己占的那一个
    pub fn release(&self, conv: &str, c: &Claim) {
        self.leave(conv, &c.view);
    }

    /// 一回收尾：拿掉自己（已经交给下一回的不动）
    pub(super) fn leave(&self, conv: &str, view: &Arc<Mutex<LiveView>>) {
        let mut live = held(&self.live);
        if live.get(conv).is_some_and(|l| Arc::ptr_eq(&l.view, view)) {
            live.remove(conv);
        }
    }

    /// 一回收尾、下一回直接接上（后台的活做完、主角色自己接）：位置原地换给新的那一回，中间没有「不在答」的空档
    pub(super) fn hand_over(&self, conv: &str, view: &Arc<Mutex<LiveView>>, author: &str) -> Option<Claim> {
        let c = Claim::new(author).ok()?;
        let mut live = held(&self.live);
        let mine = live.get(conv).is_some_and(|l| Arc::ptr_eq(&l.view, view));
        if !mine {
            return None;
        }
        live.insert(conv.to_string(), c.live());
        Some(c)
    }

    /// 正文里的段落编号（[P123]）已经换成 [1]
    pub fn view(&self, conv: &str) -> Option<LiveView> {
        let mut v = held(&self.live).get(conv).map(|l| held(&l.view).clone())?;
        v.text = cite::number_live(&v.text);
        Some(v)
    }

    /// 交给等着的闸门（没在等：`Ok(false)`）。`card` 是这个回答冲着的那张卡的号：给了就得是正等着的那一张，
    /// 对不上的（连点两下、答的是上一张）不交、报 `CARD_GONE`。核对和交出去在同一把锁里，和 `ChatGate::wait` 不会岔开
    pub fn signal(&self, conv: &str, s: Signal, card: Option<&str>) -> Result<bool, String> {
        let l = held(&self.live);
        let Some(r) = l.get(conv) else { return Ok(false) };
        let v = held(&r.view);
        let Some(waiting) = &v.ask else { return Ok(false) };
        if card.is_some_and(|id| id != waiting.id) {
            return Err(CARD_GONE.into());
        }
        *held(&r.signal) = Some(s);
        Ok(true)
    }

    /// 测试：登记一段「在回答」的对话（App 里是 `start_with`）
    #[cfg(test)]
    pub fn watch(&self, conv: &str, view: Arc<Mutex<LiveView>>, signal: Slot, cancel: Arc<AtomicBool>) {
        held(&self.live).insert(conv.into(), Live { view, cancel, signal, author: "pith".into(), saved: Arc::default() });
    }

    /// 在跑的有几段（退出前问）
    pub fn count(&self) -> usize {
        held(&self.live).len()
    }

    /// 在跑的是哪几段对话（对话历史里标出来）
    pub fn list(&self) -> Vec<String> {
        held(&self.live).keys().cloned().collect()
    }

    /// 退出时没等到收尾的几回：把「存」的那一下拿过来（它的线程回头结束了也不再存一遍），交回各自写到哪了
    pub fn abandon(&self) -> Vec<Half> {
        held(&self.live)
            .iter()
            .filter(|(_, l)| !l.saved.swap(true, Ordering::SeqCst))
            .map(|(c, l)| Half { conv: c.clone(), author: l.author.clone(), view: held(&l.view).clone(), saved: l.saved.clone() })
            .collect()
    }

    /// 退出前：全部停掉（项目里的命令跟着结束整个进程组）
    pub fn stop_all(&self) {
        for r in held(&self.live).values() {
            r.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn stop(&self, conv: &str) {
        if let Some(r) = held(&self.live).get(conv) {
            r.cancel.store(true, Ordering::SeqCst);
        }
    }
}

/// 退出时没等到收尾的一回（[`Runs::abandon`]）：已经写出来的存成一条「停了」的回答，重开以后看得到。
/// 这一回已经有存下的那条（停在 ASK 卡上存过、接着开的一回：最后一条不是站主的）不动它，什么都没写出来的也不存
pub fn save_half(c: &rusqlite::Connection, half: &Half, now: &str) -> Result<bool, String> {
    let conv = store::get(c, &half.conv)?;
    // 后台的活做完、主角色自己接的一回：最后一条是任务卡（2.0.0 第 13 期）
    if conv.messages.last().is_none_or(|m| m.author != "you" && m.author != super::tasks::AUTHOR) || (half.view.text.trim().is_empty() && half.view.steps.is_empty()) {
        return Ok(false);
    }
    let cites = cite::cites(c, &cite::handles(&half.view.text))?;
    let text = cite::number(&half.view.text, &cite::order_of(&cites));
    let body = json!({
        "steps": half.view.steps,
        "paragraphs": paragraphs(&text),
        "cites": cites,
        "board": half.view.board,
        "plan": half.view.plan,
        "ending": Ending::Stopped,
        "note": "退出 Pith 时还没答完，停在这里。",
        "changes": half.view.kept,
    });
    store::add_message(c, &half.conv, &half.author, &body, now)?;
    Ok(true)
}

pub fn manage(app: &tauri::App) {
    app.manage(Runs::default());
}

// ---------- 给模型看的对话 ----------

/// 由存下的消息拼出给模型看的对话（看着的那一支）。站主连着说的几句并成一条（几家都认），开头不是站主的去掉。
/// 压缩过的（2.0.0 第 10 期）：盖到的那几回换成最后一份摘要的整块，放在头一条站主的消息里，后面照旧
pub fn history(conv: &Conversation) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::new();
    let mut from = 0;
    if let Some(s) = conv.summaries.last()
        && let Some(i) = conv.messages.iter().position(|m| m.id == s.upto_id)
    {
        out.push(Message::user(s.block.clone()));
        from = i + 1;
    }
    for m in &conv.messages[from..] {
        if guest::is_guest(&m.body) {
            continue;
        }
        if m.author == "you" || m.author == super::tasks::AUTHOR {
            // 后台的活交回的（2.0.0 第 13 期）：算站主那一侧
            let task = (m.author == super::tasks::AUTHOR).then(|| super::tasks::history_text(&m.body));
            let text = match &task {
                Some(t) => t.as_str(),
                None => m.body.get("sent").or_else(|| m.body.get("text")).and_then(Value::as_str).unwrap_or("").trim(),
            };
            if text.is_empty() {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.role == Who::User => last.parts.push(Part::Text { text: text.into() }),
                _ => out.push(Message::user(text)),
            }
        } else if let Some(turns) = m.body.get("transcript").and_then(|t| serde_json::from_value::<Vec<Message>>(t.clone()).ok()) {
            for t in turns {
                match (out.last_mut(), t.role) {
                    // 上一回停在工具结果（问题卡）、这一回又从站主开始：并成一条
                    (Some(last), Who::User) if last.role == Who::User => last.parts.extend(t.parts),
                    _ => out.push(t),
                }
            }
        } else if !m.body.get("mock").and_then(Value::as_bool).unwrap_or(false) {
            // 技能流程留下的（没有 transcript）：只留文字
            let text = m.body.get("paragraphs").and_then(Value::as_array).map(|ps| ps.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n")).unwrap_or_default();
            if !text.trim().is_empty() {
                out.push(Message { role: Who::Assistant, parts: vec![Part::Text { text }] });
            }
        }
    }
    while out.first().is_some_and(|m| m.role != Who::User) {
        out.remove(0);
    }
    out
}

/// 站主这一句存成什么样：`text` 给人看，`sent` 是发给模型的（带今天几号、勾了哪些知识库、`@` 请了谁；项目里的对话带项目的环境；
/// 用了斜杠命令的，前面加一段固定的指示）。`data` 是数据目录（项目默认建在哪要用）
#[cfg(test)]
pub fn you_body(c: &rusqlite::Connection, data: &std::path::Path, conv: &Conversation, text: &str, role: &str, today: &str, command: Option<&str>) -> Result<Value, String> {
    you_body_with(c, data, conv, text, role, today, command, None, &[])
}

/// 同上；`env` 是在库的锁外面拼好的项目环境（要跑 git、数暂存箱，`project::context::env_note`）。没给就在这里拼（测试）
#[allow(clippy::too_many_arguments)]
pub fn you_body_with(c: &rusqlite::Connection, data: &std::path::Path, conv: &Conversation, text: &str, role: &str, today: &str, command: Option<&str>, env: Option<&str>, refs: &[refs::Ref]) -> Result<Value, String> {
    let kbs = crate::kb::store::kbs_list(c)?;
    let names: Vec<String> = conv.kbs.iter().filter_map(|u| kbs.iter().find(|k| &k.uid == u).map(|k| k.name.clone())).collect();
    let asked = (role != conv.role).then(|| store::role_get(c, role).ok()).flatten();
    let project = match &conv.project {
        Some(p) => crate::project::store::find(c, p)?,
        None => None,
    };
    let env = project.as_ref().map(|p| env.map(str::to_string).unwrap_or_else(|| crate::project::context::env_note(p)));
    let typed = command.map(str::trim).map(|c| c.trim_start_matches('/')).filter(|c| !c.is_empty());
    let command = typed.filter(|c| crate::project::context::COMMANDS.contains(c));
    // 插件的斜杠命令（`/research` → `research:survey`，2.0.0 第 16 期）
    let by_command = typed.and_then(crate::plugins::by_command);
    let typed = by_command.as_deref().or(typed);
    let mut note = command.and_then(|cmd| crate::project::context::command_note(cmd, project.as_ref(), &crate::project::init::Templates::builtin(), &crate::project::default_home(c, data)));
    // 技能（2.0.0 第 5 期）：`/名字` 在这一回开头先读进来
    let skill = typed.filter(|_| command.is_none()).and_then(|name| skills_for(data, project.as_ref()).into_iter().find(|s| s.name == name));
    if let Some(s) = &skill {
        note = Some(format!("（站主用了 /{}：这一回先照下面这份技能做。）\n{}", s.name, crate::plugins::render(s)));
    }
    let command = command.or(skill.as_ref().map(|s| s.name.as_str()));
    // `@` 点名的以前的对话、调查报告（2.0.0 第 11 期）
    let refs = refs::clean(refs);
    let note = match (refs::note(&refs), note) {
        (Some(r), Some(n)) => Some(format!("{r}\n{n}")),
        (r, n) => r.or(n),
    };
    let sent = prompt::user_text(text, today, &names, asked.as_ref(), env.as_deref(), note.as_deref());
    let mut body = json!({ "text": text, "role": role, "sent": sent });
    if !refs.is_empty() {
        body["refs"] = json!(refs);
    }
    if let Some(cmd) = command {
        body["command"] = json!(cmd);
    }
    Ok(body)
}

/// 这段对话能用的技能：自带插件的 → 站主的 → 项目的（同名的后面的盖前面的）
pub fn skills_for(data: &std::path::Path, project: Option<&crate::project::store::Project>) -> Vec<crate::plugins::Skill> {
    let mine = project.filter(|p| !p.missing).map(|p| crate::project::skills::scan(std::path::Path::new(&p.root))).unwrap_or_default();
    crate::plugins::merge(&[crate::plugins::builtin_skills(), crate::plugins::user_skills(data), mine])
}

/// 这一回真要发出去的样子（页图：能看图的只带最近几张，看不了图的去掉；和 `harness::run` 一样），估输入用
fn sendable(past: &[Message], vision: bool) -> Vec<Message> {
    let mut m = past.to_vec();
    if vision {
        crate::gateway::images::cap(&mut m, crate::gateway::images::MAX_PER_REQUEST);
    } else {
        crate::gateway::images::strip(&mut m);
    }
    m
}

/// 存下一条回答，记进证据账（2.0.0 第 10 期）。`id` 有：写进那一条（停在 ASK 卡上存过的）；没有：新加一条。交回行号
pub fn save_reply(c: &rusqlite::Connection, conv: &str, author: &str, id: Option<i64>, body: &Value, now: &str) -> Result<i64, String> {
    let id = match id {
        Some(id) => {
            store::set_body(c, id, body, now)?;
            id
        }
        None => store::add_message_id(c, conv, author, body, now)?,
    };
    // 账记不上不挡回答（它是派生的，下次打开能补）
    if let Err(e) = evidence::record_message(c, conv, id, &evidence::app_reads, now) {
        eprintln!("证据账没记上：{e}");
    }
    // 报告卡（2.0.0 第 16 期）：这一版（和同一回里的前几版）记在这条回答上
    if let (Some(uid), Some(v)) = (body["report"]["uid"].as_str(), body["report"]["version"].as_i64()) {
        crate::report::store::link_message(c, uid, v, id)?;
    }
    Ok(id)
}

// ---------- 存下的回答 ----------

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "note" => "笔记",
        "concept" => "概念卡",
        "excerpt" => "摘抄",
        "page" => "网页",
        _ => "存下的回答",
    }
}

/// 回答拆成段：空行隔开，围栏代码块（``` 或 ~~~）里的空行不算。前端 `chat/markdown.ts` 的 `paragraphsOf` 是同一个规矩
pub fn paragraphs(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut fence: Option<&str> = None;
    let mut flush = |cur: &mut Vec<&str>| {
        let t = cur.join("\n");
        if !t.trim().is_empty() {
            out.push(t.trim().to_string());
        }
        cur.clear();
    };
    for l in text.split('\n') {
        let t = l.trim();
        let f = ["```", "~~~"].into_iter().find(|f| t.starts_with(f) && t[f.len()..].chars().all(|c| c.is_alphanumeric() || "+#.-_ ".contains(c)));
        if let Some(f) = f {
            fence = match fence {
                None => Some(f),
                Some(open) if open == f => None,
                other => other,
            };
        }
        if fence.is_none() && f.is_none() && t.is_empty() {
            flush(&mut cur);
        } else {
            cur.push(l);
        }
    }
    flush(&mut cur);
    out
}

/// 一回的结果 → 消息的 body（前端照它画：状态行、段落、页边注、问题卡、交付卡；`transcript` 只给下一回用）。
/// `cites` 是回答里的段落编号查出来的页边注（`kb::cite::cites`）：正文里的 [P123] 换成 [1]；
/// 交付卡存进知识库的正文也换好，后面附上出处
pub fn reply_body(o: &Outcome, model_label: &str, kb: Option<(&str, &str)>, cites: &[Cite]) -> Value {
    let text = cite::number(&o.text, &cite::order_of(cites));
    let paragraphs = paragraphs(&text);
    let delivery = o.delivery.as_ref().map(|d| {
        let body = if d.body.trim().is_empty() { &o.text } else { &d.body };
        json!({
            "kind": d.kind,
            "title": d.title,
            "desc": d.desc,
            "meta": format!("{} • {model_label}", kind_label(&d.kind)),
            "kb": kb.map(|(uid, name)| json!({ "uid": uid, "name": name })),
            "body": cite::with_sources(body, cites),
            "url": (!d.url.is_empty()).then_some(&d.url),
        })
    });
    json!({
        "steps": o.steps,
        "paragraphs": paragraphs,
        "cites": cites,
        "asks": o.asks,
        "waiting": o.waiting,
        "delivery": delivery,
        "model": model_label,
        "costUsd": o.cost_usd,
        "tokens": o.tokens,
        "ending": o.ending,
        "note": o.note,
        "transcript": o.turns,
        "task": o.task,
        "skill": o.skill,
        "board": o.board,
        "plan": o.plan,
        "changes": o.changes,
        "report": o.report,
    })
}

/// 给前端的对话：去掉只给模型看的（`sent`、`transcript`）
pub fn for_ui(mut conv: Conversation, running: bool) -> Conversation {
    for m in &mut conv.messages {
        let task = m.author == super::tasks::AUTHOR;
        if let Some(o) = m.body.as_object_mut() {
            o.remove("sent");
            o.remove("transcript");
            // 改库的那几行：怎么撤只给 Rust（2.0.0 第 14 期）
            if let Some(cs) = o.get_mut("changes").and_then(Value::as_array_mut) {
                for c in cs.iter_mut().filter_map(Value::as_object_mut) {
                    c.remove("undo");
                }
            }
            if task {
                o.remove("said");
            }
        }
    }
    conv.running = running;
    conv
}

use super::env::{ChatEnv, ChatGate, CrewModels, engine_kit, web_kit};

// ---------- 模型 ----------

pub(super) fn build(app: &AppHandle, state: &AppState, pick: Pick) -> Result<Box<dyn Model>, String> {
    if !crate::agent::use_real_model() {
        let mut m = MockModel::with_brain(pick.model, harness::brain::brain());
        m.delay = if cfg!(test) { Duration::ZERO } else { Duration::from_millis(35) };
        return Ok(Box::new(m));
    }
    crate::gateway::commands::http_model(app, state, pick)
}


/// 别处要用模型做一件小事（1.3.0 第 5 期：导入文献库时读 PDF 的第一页）：「导入文献库」那一格的预设、账本和月上限（和对话同一本账）
pub fn default_model(app: &AppHandle) -> Result<(Box<dyn Model>, Meter), String> {
    let state: tauri::State<AppState> = app.state();
    let main = crate::gateway::commands::pick(app, &state, crate::gateway::presets::Slot::Import);
    if !ready(app, &state, main.model.provider) {
        return Err(crate::gateway::commands::not_ready(main.model.provider));
    }
    let model = build(app, &state, main)?;
    let mut meter = Meter::new(&state.paths.root, crate::agent::budget(&state), crate::research::keys::settings(&state).prices);
    meter.free = crate::gateway::commands::free(&state);
    Ok((model, meter))
}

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
    let mut meter = Meter::new(&state.paths.root, crate::agent::budget(&state), crate::research::keys::settings(&state).prices);
    meter.free = crate::gateway::commands::free(&state);
    Ok((build(app, &state, main)?, meter))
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

pub fn ready(app: &AppHandle, state: &AppState, p: Provider) -> bool {
    !crate::agent::use_real_model() || crate::gateway::commands::ready(app, state, p)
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

/// 存着的那张卡答了：核对卡号、收掉，交回接着开一回要的东西和那条消息是谁答的
pub fn take_pending(c: &rusqlite::Connection, conv: &str, answer: Answer, card: Option<&str>) -> Result<(Resume, String), String> {
    let p = store::pending_get(c, conv)?.ok_or(CARD_GONE)?;
    let kept = p.card.get("id").and_then(Value::as_str).unwrap_or("");
    if card.is_some_and(|id| id != kept) {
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
        let conv = store::get(c, conv_uid)?;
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
    let mut meter = Meter::new(&state.paths.root, crate::agent::budget(&state), crate::research::keys::settings(&state).prices);
    meter.free = crate::gateway::commands::free(&state);
    let provider = main.model.provider;
    // 项目里的对话：项目的文件夹（读过的文件记在这里）；引擎工具的 FILE-n 只认这段对话勾的库和项目引用的库（`file_scope`）
    let files = project.as_ref().and_then(|p| crate::project::read::Files::of(p).ok()).map(|f| Arc::new(f.with_spill(crate::project::spill::dir(&state.paths.root, conv_uid))));
    let scope = crate::engines::Scope { kbs: file_scope(&conv.kbs, project.as_ref().map(|p| p.kbs.as_slice())), files: files.clone() };
    // 项目里的对话：工具箱里没有 project_init，系统提示多一块项目层（2.0.0）；技能：自带的、站主的进第一块，项目的进项目层
    // GPT 这一家改几处用 V4A 补丁（`apply_patch`），别家用 `write_patch`（2.0.0 第 6 期）
    let toolbox =
        Toolbox::for_chat(project.is_some()).v4a(provider == crate::gateway::Provider::Openai).with_perms(&super::perms::load(&state));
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
    let skills = skills_for(&state.paths.root, project.as_ref());
    let general: Vec<crate::plugins::Skill> = skills.iter().filter(|s| s.origin != "project").cloned().collect();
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
        state: &state,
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
            toolbox: &toolbox,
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
    let sink = |e: Event| {
        // 请来的角色那一条：页边注先在库里取好，再拿 view 的锁（不在 view 的锁里等库的锁：库 → Runs → view 会绕成环）
        let e = match e {
            Event::Guest(g) => {
                let cites = state.with_db(|c| cite::cites(c, &cite::handles(&g.text))).unwrap_or_default();
                let mut b = guest::body(&g, author, &cites);
                b.as_object_mut().map(|o| o.remove("transcript"));
                if let Ok(mut v) = view.lock() {
                    v.guests.push(json!({ "author": g.role, "body": b }));
                }
                return;
            }
            e => e,
        };
        if let Ok(mut v) = view.lock() {
            match e {
                Event::Step(s) => v.steps.push(s),
                Event::Text(t) => v.text.push_str(&t),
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
    };
    let ctx = Ctx {
        model: model.as_ref(),
        effort: main.effort,
        strong: Some((strong_model.as_ref(), strong.effort)),
        meter: &meter,
        conversation: Some(conv_uid),
        env: &env,
        cancel,
        sink: &sink,
        limits: Limits { rounds: crate::gateway::commands::rounds(&state), ..Limits::default() },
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
    let mut system = prompt::system_for(&main_role, &toolbox, &general, layer.as_deref());
    // 能请的角色（2.0.0 第 12 期）：从库里取
    if toolbox.has("ask_role")
        && let Some(r) = state.with_db(|c| store::roles_list(c)).ok().and_then(|rs| prompt::roster(&rs, &main_role.uid))
    {
        system.push(SystemBlock { text: r, cache: true });
    }
    // 这段对话有报告（2.0.0 第 16 期）：追问改这一份
    if let Some(card) = state.with_db(|c| crate::report::card_of(c, conv_uid)).ok().flatten() {
        system.push(SystemBlock { text: prompt::report_note(&card), cache: true });
    }
    let specs = toolbox.specs_for(main.model.vision());
    let window = main.model.context;
    // 以前几回的页图从文件读回来（对话里只记了 SHA-256）；接着开的一回先补上那一批结果
    let past_of = |conv: &Conversation| {
        let mut past = history(conv);
        if let Some(r) = resume {
            past.push(r.results.clone());
        }
        crate::gateway::images::hydrate(&mut past, &state.paths.chat_images);
        past
    };
    let mut past = past_of(&conv);
    // 压缩（2.0.0 第 10 期）：这一回的输入到窗口的八成，先把较早的回合换成摘要（和发请求同一个估法）。
    // 压过的：对话比上次压完又长了一截才再压（第 13 期，`compact::due`）
    let mut early: Vec<Step> = Vec::new();
    let sent = sendable(&past, main.model.vision());
    let last_after = conv.summaries.last().map(|s| s.tokens_after.max(0) as u64);
    if compact::due(compact::estimate(&system, &specs, &sent), compact::estimate_messages(&sent), window, last_after) {
        let s = Step::new("think", "压缩较早的对话");
        sink(Event::Step(s.clone()));
        early.push(s);
        let w = compact::Writer { model: model.as_ref(), meter: &meter, cancel };
        match compact::compact(&*state, conv_uid, &w, compact::KEEP, &evidence::app_reads) {
            Ok(Some(_)) => {
                let fresh = state.with_db(|c| store::get(c, conv_uid))?;
                past = past_of(&fresh);
                // 压完还在门槛上（最近几回本身就大）：说一声，下一回不再压，等对话再长一截
                if compact::over(compact::estimate(&system, &specs, &sendable(&past, main.model.vision())), window) {
                    let s = Step::new("think", "压过了还是很长：最近几回本身就大，先这样答，等对话再长一截再压");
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
    let mut outcome = harness::run(&ctx, &system, &toolbox, past, "chat");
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
        outcome = resumed(old, r, outcome, &toolbox);
    }
    let kb = kb.as_ref().map(|(u, n)| (u.as_str(), n.as_str()));
    let cites = state.with_db(|c| cite::cites(c, &cite::handles(&outcome.text)))?;
    let message = env
        .gate
        .as_ref()
        .and_then(|g| g.message.lock().ok().and_then(|m| *m));
    let round = env.undo.as_ref().and_then(|u| u.finish());
    let skip = env.gate.as_ref().and_then(|g| g.guests_saved.lock().ok().map(|n| *n)).unwrap_or(0);
    drop(env);
    // 请来的角色答的：先存，排在这一回的回答前面
    if outcome.guests.len() > skip {
        let now = crate::text::now_iso();
        state.with_db(|c| guest::save(c, conv_uid, author, &outcome.guests[skip..], &now))?;
    }
    let mut body = reply_body(&outcome, main.model.label, kb, &cites);
    if let Some(r) = round {
        body["undo"] = json!(r);
    }
    // 小环（2.0.0 第 10 期）：窗口多大、系统提示和工具各占多少
    body["context"] = compact::context_note(window, compact::estimate(&system, &[], &[]), compact::estimate(&[], &specs, &[]));
    Ok((
        match old.as_ref() {
            Some(old) => keep_cards(body, old),
            None => body,
        },
        message,
    ))
}
