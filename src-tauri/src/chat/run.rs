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
use crate::gateway::{Message, Model, Part, Provider, Role as Who, SystemBlock, keys};
use crate::harness::tools::{Env, KbFound, KbRead, LibHit, Toolbox, WebAsk, WebRead};
use crate::kb::cite::{self, Cite};
use crate::harness::ask::{Answer, Gate, Reply};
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

/// 确认卡上「把这个文件夹挂成项目」那一项
const ATTACH: &str = "挂上";

/// 答给一张已经不在等的卡
pub const CARD_GONE: &str = "这张卡已经收起来了。";

/// 中毒的锁照样用：某一回的线程崩了，不该让这段对话从此「一直在回答」、别的对话也跟着坏
fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Runs {
    pub fn running(&self, conv: &str) -> bool {
        held(&self.live).contains_key(conv)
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
    if conv.messages.last().is_none_or(|m| m.author != "you") || (half.view.text.trim().is_empty() && half.view.steps.is_empty()) {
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
        if m.author == "you" {
            let text = m.body.get("sent").or_else(|| m.body.get("text")).and_then(Value::as_str).unwrap_or("").trim();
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
    })
}

/// 给前端的对话：去掉只给模型看的（`sent`、`transcript`）
pub fn for_ui(mut conv: Conversation, running: bool) -> Conversation {
    for m in &mut conv.messages {
        if let Some(o) = m.body.as_object_mut() {
            o.remove("sent");
            o.remove("transcript");
        }
    }
    conv.running = running;
    conv
}

// ---------- App 里的工具环境 ----------

/// 文献库里搜条目（只要条目，不要独立附件、笔记）
pub fn search_library(c: &rusqlite::Connection, query: &str, limit: usize) -> Result<Vec<LibHit>, String> {
    let mut q = crate::library::ListQuery::of(crate::library::Scope::All);
    q.q = query.trim().to_string();
    Ok(crate::library::items_list(c, &q)?
        .into_iter()
        .filter(|r| r.kind == "item")
        .take(limit)
        .map(|r| LibHit { id: r.id, title: r.title.unwrap_or_default(), creator: r.first_creator.map(|c| if r.creator_count > 1 { format!("{c} 等") } else { c }).unwrap_or_default(), year: r.year, container: r.container_title.unwrap_or_default(), item_type: r.item_type.unwrap_or_default(), ..Default::default() })
        .collect())
}

/// 一个条目的详情，写成给模型看的几行
pub fn describe_item(c: &rusqlite::Connection, id: i64) -> Result<String, String> {
    let d = crate::library::item_get(c, id).map_err(|_| format!("文献库里没有条目 {id}。"))?;
    let mut lines = vec![format!("[条目 {}] {}", d.id, d.title.clone().unwrap_or_default()), format!("类型：{}", d.item_type)];
    if !d.creators.is_empty() {
        lines.push(format!("作者：{}", d.creators.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join("；")));
    }
    for (k, v) in [("日期", &d.date), ("出处", &d.container_title), ("DOI", &d.doi), ("ISBN", &d.isbn), ("语言", &d.language)] {
        if let Some(v) = v.as_ref().filter(|v| !v.trim().is_empty()) {
            lines.push(format!("{k}：{v}"));
        }
    }
    if !d.tags.is_empty() {
        lines.push(format!("标签：{}", d.tags.join("、")));
    }
    lines.push(format!("附件 {} 个，笔记 {} 条", d.attachments.len(), d.notes.len()));
    if let Some(a) = d.abstract_text.as_ref().filter(|a| !a.trim().is_empty()) {
        lines.push(format!("摘要：{}", a.chars().take(3000).collect::<String>()));
    }
    if d.deleted_at.is_some() {
        lines.push("（这一条在回收站里）".into());
    }
    Ok(lines.join("\n"))
}

/// 被请来的角色用哪个模型：交它的预设，回模型和想多深（2.0.0 第 12 期）
pub type MakeGuest<'a> = dyn Fn(&str) -> Result<(Box<dyn Model>, Option<&'static str>), String> + Send + Sync + 'a;

/// Agent 的工具碰到的外面：数据库、本机模型、联网（不碰 Tauri：App 和真实验收共用这一套）
pub struct ChatEnv<'a> {
    pub state: &'a AppState,
    /// 这段对话勾的知识库（空 = 全部）
    pub kbs: Vec<String>,
    pub conversation: Option<String>,
    pub cancel: &'a AtomicBool,
    /// 检索时发现缺向量：在后台补
    pub backfill: Box<dyn Fn() + Send + Sync + 'a>,
    /// 联网工具第一次用到时才造（才去读密钥）
    pub make_web: Box<dyn Fn() -> crate::web::Web + Send + Sync + 'a>,
    pub web: std::sync::OnceLock<crate::web::Web>,
    /// 引擎工具（2.0.0 起走装好的 `engine`，`crate::engines`）第一次用到时才造
    pub make_engine: Box<dyn Fn() -> crate::engines::Caller<'a> + Send + Sync + 'a>,
    pub engine: std::sync::OnceLock<crate::engines::Caller<'a>>,
    /// 这段对话属于的项目（2.0.0），和它的文件夹（主文件夹不在了是 None）；这一回读过的文件记在 `files` 里
    pub project: Option<crate::project::store::Project>,
    pub files: Option<Arc<crate::project::read::Files>>,
    /// 这段对话能用的技能（`load_skill`）
    pub skills: Vec<crate::plugins::Skill>,
    /// ASK 卡的闸门（App 里的对话才有；没有的问不了）
    pub gate: Option<ChatGate<'a>>,
    /// 请来的角色用的模型（2.0.0 第 12 期）：角色指定的预设（空的照对话的）→ 模型、想多深。没有的请不了
    pub make_guest: Option<Box<MakeGuest<'a>>>,
    /// 这一回的快照（项目里的对话、机器上 git 能用才有；2.0.0 第 6 期）
    pub undo: Option<crate::project::undo::Recorder>,
    /// 这个项目的笔（2.0.0 第 7 期）：第一次改文件时拿，这一回结束放下
    pub pen: Mutex<Option<crate::project::workers::Pen>>,
    /// 这段对话的标题（别的对话等笔时写在状态行上）
    pub title: String,
    /// 「工」「审」的模型（项目里的对话才有）
    pub crew: Option<CrewModels>,
    /// 项目层的系统提示（「工」「审」也带）
    pub layer: Option<String>,
}

/// 「工」「审」用的模型（预设「用在哪」的两格）
pub struct CrewModels {
    pub worker: Box<dyn Model>,
    pub worker_effort: Option<&'static str>,
    pub review: Box<dyn Model>,
    pub review_effort: Option<&'static str>,
}

/// App 里的闸门：卡片给界面（`LiveView::ask`）、存进库，等站主
pub struct ChatGate<'a> {
    pub conv: String,
    pub author: String,
    pub view: Arc<Mutex<LiveView>>,
    pub signal: Slot,
    /// 这一回存成的那条消息（接着开的一回一开始就有）
    pub message: Mutex<Option<i64>>,
    pub label: String,
    pub kb: Option<(String, String)>,
    pub toolbox: &'a Toolbox,
    /// 停在 ASK 卡上先存那一条时，已经替它存下的请来的角色（几条）
    pub guests_saved: Mutex<usize>,
}

impl ChatGate<'_> {
    /// 等站主：`Some(回答)`，或者没在等了（点停、没回答直接说了别的）
    ///
    /// 卡进门先清掉槽里剩的（上一张卡迟到的回答不能算到这一张头上）；挂卡、取回答、收卡都在 `view` 的锁里，
    /// `Runs::signal` 也先拿这把锁：回答要么交给它冲着的那张卡，要么不交
    pub(crate) fn wait(&self, card: &AskCard, cancel: &AtomicBool) -> Option<Signal> {
        let mut card = card.clone();
        card.stamp();
        {
            let mut v = held(&self.view);
            *held(&self.signal) = None;
            v.ask = Some(card);
        }
        loop {
            {
                let mut v = held(&self.view);
                let got = held(&self.signal).take();
                if got.is_some() || cancel.load(Ordering::SeqCst) {
                    v.ask = None;
                    return got;
                }
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    }

    /// Pith 自己出的确认卡（花钱、出沙箱、高危命令）不存库，只在这一回里等。站主没答、直接说了别的：
    /// 这一回跟着停（不然它当成「不要」接着往下做，站主的新一句却在等它收尾）
    pub(crate) fn decide(&self, card: &AskCard, cancel: &AtomicBool) -> Option<Answer> {
        match self.wait(card, cancel) {
            Some(Signal::Answer(a)) => Some(a),
            Some(Signal::Retire) => {
                cancel.store(true, Ordering::SeqCst);
                None
            }
            None => None,
        }
    }
}

impl ChatEnv<'_> {
    fn web(&self) -> &crate::web::Web {
        self.web.get_or_init(|| (self.make_web)())
    }
}

/// App 里造引擎工具：文件只放行文献库里的 PDF 和知识库里存进来的本机文件；Mathpix 的密钥真要识别时才读；
/// 开发版、测试不给花钱的工具、不记账
pub fn engine_kit(app: &AppHandle, scope: crate::engines::Scope) -> crate::engines::Caller<'static> {
    let state: tauri::State<AppState> = app.state();
    let real = crate::agent::use_real_model();
    let data = state.paths.clone();
    let (a, b) = (app.clone(), app.clone());
    let resolve = Box::new(move |id: &str| {
        let st: tauri::State<AppState> = a.state();
        st.with_db(|c| crate::engines::resolve(c, &data, &scope, id))
    });
    let mathpix = Box::new(move || -> Option<String> {
        keys::present(&b, crate::agent::secret::ApiKey::Mathpix).then(|| keys::load(&b, crate::agent::secret::ApiKey::Mathpix).ok()).flatten()
    });
    let meter = real.then(|| crate::research::meter::Meter::new(&state.paths.root, crate::agent::budget(&state), crate::research::commands::settings(&state).prices));
    crate::engines::Caller { catalog: crate::engines::catalog(), resolve, mathpix, meter, images: state.paths.chat_images.clone(), ledger: crate::engines::ledger_of(&state.paths.root, real) }
}

/// 文献库搜索的结果加上每条的 PDF 编号、PDF 里命中的页（给模型看）
pub(crate) fn with_pdfs(c: &rusqlite::Connection, query: &str, mut hits: Vec<LibHit>) -> Result<Vec<LibHit>, String> {
    let pages = if query.trim().is_empty() { Vec::new() } else { crate::pdf::index::search(c, query, 30).unwrap_or_default() };
    for h in &mut hits {
        h.pdfs = item_pdfs(c, h.id)?;
        for p in pages.iter().filter(|p| p.item_id == Some(h.id)).take(3) {
            let label = p.label.as_deref().filter(|l| *l != p.page.to_string()).map(|l| format!("（印刷页 {l}）")).unwrap_or_default();
            h.pages.push(format!("{} 第 {} 页{label}：{}", crate::pdf::tools::file_id(p.attachment_id), p.page, p.snippet));
        }
    }
    Ok(hits)
}

/// 一条文献的 PDF：「PDF-12（23 页）」；还没读完的说一声
fn item_pdfs(c: &rusqlite::Connection, item: i64) -> Result<Vec<String>, String> {
    let ready = crate::pdf::store::ready(c);
    let sql = if ready {
        format!("SELECT x.attachment_id, t.pages, t.status FROM ({}) x LEFT JOIN pdftext.files t ON t.sha256 = x.sha256 WHERE x.item_id = ?1 ORDER BY x.attachment_id", crate::pdf::store::LIBRARY_PDFS)
    } else {
        format!("SELECT x.attachment_id, NULL, NULL FROM ({}) x WHERE x.item_id = ?1 ORDER BY x.attachment_id", crate::pdf::store::LIBRARY_PDFS)
    };
    let mut st = c.prepare(&sql).map_err(crate::common::err)?;
    let rows = st
        .query_map([item], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<String>>(2)?)))
        .map_err(crate::common::err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(crate::common::err)?;
    Ok(rows
        .into_iter()
        .map(|(id, pages, status)| {
            let what = match (status.as_deref(), pages) {
                (Some("done"), Some(n)) => format!("{n} 页"),
                (Some("locked"), _) => "要密码，读不了".into(),
                (Some("failed"), _) => "打不开".into(),
                _ => "后台还没读完，字可能搜不全".into(),
            };
            format!("{}（{what}）", crate::pdf::tools::file_id(id))
        })
        .collect())
}

impl ChatEnv<'_> {
    /// 等着时先存一份（App 退出了卡片还在）：这一回到现在的样子存成一条消息、卡片和这一批的结果存进 `chat_asks`
    fn keep(&self, g: &ChatGate, gate: &Gate) -> Result<(), String> {
        let mut o = gate.out.clone();
        o.asks.push(Asked { card: gate.card.clone(), call_id: gate.call_id.into(), answer: None, retired: false });
        o.waiting = true;
        o.ending = Ending::Asked;
        o.text = harness::answer_text(&o.turns, g.toolbox);
        let now = crate::text::now_iso();
        let results = serde_json::to_value(gate.results).map_err(crate::common::err)?;
        let card = serde_json::to_value(gate.card).map_err(crate::common::err)?;
        // 快照在库的锁外面拍（要跑 git）
        let undo = self.undo.as_ref().and_then(|u| u.finish());
        self.state.with_db(|c| {
            let cites = cite::cites(c, &cite::handles(&o.text))?;
            let mut body = reply_body(
                &o,
                &g.label,
                g.kb.as_ref().map(|(u, n)| (u.as_str(), n.as_str())),
                &cites,
            );
            if let Some(r) = &undo {
                body["undo"] = json!(r);
            }
            // 消息和卡一起存：只存下一半（有消息没卡）的话，站主看到一张答不了的卡
            let tx = crate::common::Tx::begin(c)?;
            let mut message = g.message.lock().map_err(|_| "内部错误".to_string())?;
            // 请来的角色先存（排在这一回的回答前面）
            let mut done = g.guests_saved.lock().map_err(|_| "内部错误".to_string())?;
            guest::save(c, &g.conv, &g.author, &o.guests[(*done).min(o.guests.len())..], &now)?;
            *done = o.guests.len();
            let id = save_reply(c, &g.conv, &g.author, *message, &body, &now)?;
            store::pending_put(c, &g.conv, &store::Pending { message: id, call_id: gate.call_id.into(), card, results }, &now)?;
            tx.commit()?;
            *message = Some(id);
            Ok(())
        })
    }

    /// 引擎说要先问的花钱：一张「允许 / 不要」的卡，只在这一回里等（不存：点停、关了 App 就当「不要」）
    fn confirm(&self, card: &AskCard) -> bool {
        let Some(g) = &self.gate else { return false };
        g.decide(card, self.cancel).is_some_and(|a| harness::ask::allowed(&a))
    }

    /// Pith 自己要先问的（出沙箱、高危命令、撤销冲突）：同样只在这一回里等，交回点的那一项
    fn choose(&self, card: &AskCard) -> Option<String> {
        let g = self.gate.as_ref()?;
        g.decide(card, self.cancel).and_then(|a| harness::ask::picked(&a))
    }

    /// 改文件之前先拿这个项目的笔：同一个项目同时只让一回改文件，别的对话拿着就等（2.0.0 第 7 期）
    fn hold(&self) -> Result<(), String> {
        let (Some(p), Some(conv)) = (self.project.as_ref(), self.conversation.as_deref()) else { return Ok(()) };
        let mut pen = held(&self.pen);
        if pen.is_some() {
            return Ok(());
        }
        let waiting = |other: &str| {
            if let Some(g) = &self.gate
                && let Ok(mut v) = g.view.lock()
            {
                v.steps.push(Step::new("bg", format!("等「{other}」改完这个项目的文件")));
            }
        };
        *pen = Some(crate::project::workers::take(&p.uid, conv, &self.title, self.cancel, &waiting)?);
        Ok(())
    }

    /// 改文件、跑命令、撤销（`project::act`）。`files` 是「工」时只能写划给它的几块；`choose` 弹卡（「工」不弹）
    fn act(&self, name: &str, input: &Value, vision: bool, files: &crate::project::read::Files, choose: &dyn Fn(&AskCard) -> Option<String>) -> Result<crate::project::handoff::Said, String> {
        let p = self.project.as_ref().ok_or("这段对话不在项目里。")?;
        let conv = self.conversation.as_deref().ok_or("这段对话不在项目里。")?;
        if !crate::project::act::READS.contains(&name) {
            self.hold()?;
        }
        let none = crate::project::undo::Recorder::new(&self.state.paths.root, &p.uid, Vec::new());
        let others = || {
            self.state
                .with_db(|c| crate::project::store::list(c))
                .unwrap_or_default()
                .into_iter()
                .filter(|o| o.uid != p.uid)
                .flat_map(|o| std::iter::once(o.root.clone()).chain(o.folders.into_iter().map(|x| x.path)).collect::<Vec<_>>())
                .filter_map(|r| std::path::Path::new(&r).canonicalize().ok())
                .collect()
        };
        let last = || self.state.with_db(|c| store::last_round(c, conv));
        let mark = |id: i64| self.state.with_db(|c| store::mark_undone(c, id, &crate::text::now_iso()));
        let act = crate::project::act::Act {
            files,
            data: &self.state.paths.root,
            project: &p.uid,
            conversation: conv,
            recorder: self.undo.as_ref().unwrap_or(&none),
            cancel: self.cancel,
            choose,
            others: &others,
            images: &self.state.paths.chat_images,
            last_round: &last,
            mark_undone: &mark,
        };
        crate::project::act::call(&act, name, input, vision)
    }

    /// 改文件之前拍「之前」的快照
    fn before_change(&self) {
        if let Some(u) = &self.undo {
            u.ensure();
        }
    }
}

impl Env for ChatEnv<'_> {
    fn ask(&self, gate: &Gate) -> Reply {
        let Some(g) = &self.gate else { return Reply::Unavailable("这里问不了站主：自己判断，在回答里写明你的假设。".into()) };
        // 存不下就不问：卡只在内存里的话，App 一退它就没了，这一回也接不上
        if let Err(e) = self.keep(g, gate) {
            eprintln!("存不下问题卡：{e}");
            return Reply::Unavailable("这张卡没存下来，没给站主：自己判断，在回答里写明你的假设。".into());
        }
        let got = g.wait(gate.card, self.cancel);
        if got.is_some() {
            let _ = self.state.with_db(|c| store::pending_drop(c, &g.conv));
        }
        match got {
            Some(Signal::Answer(a)) => Reply::Answered(a),
            Some(Signal::Retire) => Reply::Retired,
            None => Reply::Interrupted,
        }
    }

    /// `@` 点名的以前的对话、调查报告：只认这段对话上点名过的（`refs::read` 先查）
    fn conversation_read(&self, uid: &str) -> Result<(String, String), String> {
        let Some(me) = &self.conversation else { return Err("这里读不了以前的对话。".into()) };
        self.state.with_db(|c| refs::read(c, &store::get(c, me)?, uid))
    }

    /// 请一个角色（2.0.0 第 12 期）：按名字找，在答的这个请不了自己；用它的预设，看这段对话写成的文字
    fn guest(&self, role: &str) -> Result<harness::tools::Guest, String> {
        let (Some(me), Some(make)) = (&self.conversation, &self.make_guest) else { return Err("这里请不了别的角色。".into()) };
        let author = self.gate.as_ref().map(|g| g.author.clone()).unwrap_or_else(|| "pith".into());
        let (role, asker, context) = self.state.with_db(|c| {
            let conv = store::get(c, me)?;
            let author = if author.is_empty() { conv.role.clone() } else { author.clone() };
            let asker = store::role_get(c, &author).map(|r| r.name).unwrap_or_else(|_| "Picky".into());
            Ok((guest::find(c, role, &author)?, asker, guest::context(c, &conv)?))
        })?;
        let (model, effort) = make(role.model.trim())?;
        Ok(harness::tools::Guest { role, model, effort, context, asker })
    }

    fn skill(&self, name: &str) -> Result<String, String> {
        let name = name.trim().trim_start_matches('/');
        self.skills.iter().find(|s| s.name == name).map(crate::plugins::render).ok_or_else(|| format!("没有叫 {name} 的技能。能用的有：{}", self.skills.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("、")))
    }

    /// 项目里的工具：读的四个不碰库；交出去、接回来要记一笔（接回来种了报告就在后台补向量）
    fn project(
        &self,
        name: &str,
        input: &Value,
        vision: bool,
    ) -> Result<crate::project::handoff::Said, String> {
        use crate::project::handoff;
        let p = self.project.as_ref().ok_or("这段对话不在项目里。")?;
        let f = self.files.as_deref().ok_or_else(|| format!("项目「{}」的主文件夹 {} 不在了。", p.name, p.root))?;
        let now = crate::text::now_iso();
        if crate::project::act::NAMES.contains(&name) {
            return self.act(name, input, vision, f, &|card: &AskCard| self.choose(card));
        }
        match name {
            "handoff_write" => {
                self.hold()?;
                self.state.with_db(|c| handoff::write(c, p, f, input, &now))
            }
            // 接回、暂存箱：读文件、跑 git、算摘要、解析都在库的锁外面，锁里只查和写
            "takeover_read" => {
                let picked = self.state.with_db(|c| handoff::pick(c, p, input))?;
                let got = handoff::gather(&self.state.paths.root, f, &picked)?;
                let (said, planted) = self.state.with_db(|c| handoff::finish(c, &self.state.paths.root, p, &picked, got, &now))?;
                if planted {
                    (self.backfill)();
                }
                Ok(said)
            }
            "propose_skill" => crate::project::skills::propose(&f.root, &self.state.paths.root, input),
            "inbox_list" | "inbox_plant" => {
                // 种进去要把文件挪出暂存箱：也是改项目的文件
                if name == "inbox_plant" {
                    self.hold()?;
                }
                let text = crate::project::inbox::run(self.state, &self.state.paths, p, name, input, &now)?;
                if name == "inbox_plant" {
                    (self.backfill)();
                }
                Ok(handoff::Said { text, card: None, ..Default::default() })
            }
            _ => crate::project::read::call(f, name, input).map(|text| handoff::Said {
                text,
                card: None,
                ..Default::default()
            }),
        }
    }

    /// 「工」的项目工具：读的照旧，写、跑命令只能碰划给它的几块，不弹卡
    fn project_scoped(&self, name: &str, input: &Value, vision: bool, only: &[std::path::PathBuf]) -> Result<crate::project::handoff::Said, String> {
        if !crate::harness::tools::WORKER_PROJECT.contains(&name) && name != "apply_patch" {
            return Err(format!("「工」用不了 {name}。"));
        }
        let p = self.project.as_ref().ok_or("这段对话不在项目里。")?;
        let f = self.files.as_deref().ok_or_else(|| format!("项目「{}」的主文件夹 {} 不在了。", p.name, p.root))?;
        if crate::project::act::NAMES.contains(&name) {
            return self.act(name, input, vision, &f.with_only(only.to_vec()), &|_| None);
        }
        crate::project::read::call(f, name, input).map(|text| crate::project::handoff::Said { text, ..Default::default() })
    }

    fn work_areas(&self, paths: &[String]) -> Result<Vec<std::path::PathBuf>, String> {
        let f = self.files.as_deref().ok_or("「工」只在项目里的对话能派。")?;
        if paths.is_empty() {
            return Err("派「工」要写 paths：划给它能改的文件或文件夹（相对主文件夹）。".into());
        }
        paths.iter().map(|p| f.writable_area(p).map_err(|e| format!("划给「工」的 {p}：{e}"))).collect()
    }

    fn round_diff(&self) -> Result<String, String> {
        self.undo.as_ref().map(|u| u.diff()).ok_or_else(|| "这台机器上 git 用不了，拿不到这一回的改动。".into())
    }

    fn project_layer(&self) -> Option<String> {
        self.layer.clone()
    }

    fn crew(&self) -> Option<harness::tools::Crew<'_>> {
        self.crew.as_ref().map(|c| harness::tools::Crew { worker: (c.worker.as_ref(), c.worker_effort), review: (c.review.as_ref(), c.review_effort) })
    }

    /// 起项目（`project_init`）：这段对话从此属于它
    fn project_init(&self, req: &crate::project::init::Request) -> Result<String, String> {
        let conv = self.conversation.as_deref().ok_or("这里起不了项目。")?;
        let data = &self.state.paths.root;
        // 先看落在哪（规矩先查过）。不是「默认位置下新建的文件夹」：挂上以后 Pith 能读、能改里面的文件，先问站主
        let target = self.state.with_db(|c| {
            if let Some(p) = crate::project::store::of_conversation(c, conv)? {
                return Err(format!("这段对话已经属于项目「{}」了。", p.name));
            }
            crate::project::init::target(c, &crate::project::fence(data), &crate::project::default_home(c, data), req)
        })?;
        if !target.plain {
            let card = AskCard::confirm("挂文件夹", &format!("把 {} 挂成项目「{}」？", target.root.display(), req.name.trim()), &[(ATTACH, "Pith 能读、能改里面的文件"), ("不要", "什么都不动")]);
            if self.choose(&card).as_deref() != Some(ATTACH) {
                return Err(format!("站主没同意把 {} 挂成项目，什么都没动。", target.root.display()));
            }
        }
        self.state.with_db(|c| {
            if let Some(p) = crate::project::store::of_conversation(c, conv)? {
                return Err(format!("这段对话已经属于项目「{}」了。", p.name));
            }
            let home = crate::project::default_home(c, data);
            let made = crate::project::init::create(c, &crate::project::fence(data), &home, &crate::project::init::Templates::builtin(), req, &crate::text::now_iso())?;
            crate::project::store::set_conversation(c, conv, Some(&made.project.uid))?;
            Ok(made.describe())
        })
    }

    fn library_search(&self, query: &str, limit: usize) -> Result<Vec<LibHit>, String> {
        self.state.with_db(|c| with_pdfs(c, query, search_library(c, query, limit)?))
    }

    fn library_item(&self, id: i64) -> Result<String, String> {
        self.state.with_db(|c| {
            let mut text = describe_item(c, id)?;
            let pdfs = item_pdfs(c, id)?;
            if !pdfs.is_empty() {
                let how = if crate::engines::has("pdf_read") { "（用 pdf_read、pdf_find 读）" } else { "" };
                text.push_str(&format!("\nPDF：{}{how}", pdfs.join("；")));
            }
            Ok(text)
        })
    }

    fn engine(&self, name: &str, input: &Value, vision: bool) -> Result<crate::engines::Said, String> {
        let stop = || self.cancel.load(std::sync::atomic::Ordering::SeqCst);
        let confirm = |card: &AskCard| self.confirm(card);
        let caller = self.engine.get_or_init(|| (self.make_engine)());
        // 出新文件的（2.0.0 第 6 期）：只在项目里，交回的文件写进项目（改之前拍快照）
        let writes = caller.catalog.get(name).is_some_and(|t| t.writes);
        if writes && self.files.is_none() {
            return Err(format!("{name} 会出新文件，只在项目里的对话用。"));
        }
        if writes {
            self.hold()?;
        }
        let mut said = caller.call(name, input, vision, &stop, &confirm)?;
        if let Some(f) = self.files.as_deref().filter(|_| writes) {
            let placed = crate::project::write::place(
                f,
                &said.outputs,
                said.source.as_deref(),
                said.save_as.as_deref(),
                &|| self.before_change(),
            )?;
            if !placed.is_empty() {
                said.text = format!("{}\n\n{placed}", said.text.trim_end());
            }
            said.outputs.clear();
        }
        Ok(said)
    }

    fn kb_search(&self, query: &str, limit: usize, vision: bool) -> Result<KbFound, String> {
        let mut f = kb_search_in(self.state, &self.state.local, &self.kbs, query, limit, || (self.backfill)())?;
        // 能看图的模型：命中文献库 PDF 的段落，附那几页的页图（站主 2026-11-29 定，一次最多 4 张；1.3.2 放开到 8 张）
        if vision && !f.pages.is_empty() {
            // 程序自己画（不走 engine 命令）
            let paths = self.state.paths.clone();
            for (a, page) in f.pages.iter().take(PAGE_IMAGES) {
                let Ok(path) = self.state.with_db(|c| crate::pdf::tools::library_pdf(c, &paths, *a)) else { continue };
                if let Ok(image) = crate::pdf::tools::page_image(&path, *page, &crate::pdf::tools::file_id(*a), &paths.chat_images) {
                    f.images.push(image);
                }
            }
            if !f.images.is_empty() {
                let shown = f.images.iter().map(|i| i.label.as_str()).collect::<Vec<_>>().join("、");
                f.text.push_str(&format!("\n\n（附了 {shown} 的页图：段落在那一页上的样子，图表、公式看图。）"));
            }
        }
        // 命中的段落后面的图、命中的图片材料（1.3.0 第 4 期）：和页图合起来最多 `PAGE_IMAGES` 张
        if vision && !f.pictures.is_empty() && f.images.len() < PAGE_IMAGES {
            let room = PAGE_IMAGES - f.images.len();
            let (root, dir) = (self.state.paths.root.clone(), self.state.paths.chat_images.clone());
            let got: Vec<crate::gateway::images::Image> = self.state.with_db(|c| {
                Ok(f.pictures.iter().take(room).filter_map(|p| crate::kb::images::for_model(c, &root, &dir, p, &if p.caption.is_empty() { "知识库里的图".to_string() } else { format!("知识库里的图：{}", p.caption) })).collect())
            })?;
            if !got.is_empty() {
                let shown = got.iter().map(|i| i.label.as_str()).collect::<Vec<_>>().join("、");
                f.text.push_str(&format!("\n\n（附了命中的段落旁边的图：{shown}。）"));
                f.images.extend(got);
            }
        }
        Ok(f)
    }

    fn kb_read(&self, req: &KbRead) -> Result<String, String> {
        self.state.with_db(|c| crate::kb::read::read(c, req))
    }

    fn kb_chapter(&self, passage: i64) -> Result<(String, String), String> {
        self.state.with_db(|c| crate::kb::read::chapter_for_subagent(c, passage, false))
    }

    fn web_search(&self, query: &str, limit: usize) -> Result<(String, usize), String> {
        let f = crate::web::search(self.web(), query, limit, self.cancel)?;
        Ok((f.text, f.hits))
    }

    fn web_fetch(&self, ask: &WebAsk) -> Result<WebRead, String> {
        let web = self.web();
        // 接着读：就是那一页；要重抓（fresh）就重抓，再在新的一版里找同一段（段落编号一样）
        let (page, from) = match ask.from {
            Some(b) if !ask.fresh => (self.state.with_db(|c| crate::web::store::block(c, b))?.map(|(_, p)| p.id).ok_or_else(|| format!("没有编号 W{b} 的段落。"))?, Some(b)),
            _ => {
                let how = crate::web::FetchArgs { fresh: ask.fresh, render: ask.render, local: ask.local };
                let id = crate::web::fetch(web, self.state, &ask.url, self.conversation.as_deref(), how, self.cancel)?;
                (id, self.state.with_db(|c| crate::web::resume(c, id, ask.from))?)
            }
        };
        let (shown, site) = self.state.with_db(|c| Ok((crate::web::shown(c, page, from)?, crate::web::store::page(c, page)?.map(|p| p.site).unwrap_or_default())))?;
        // 读到的那几段旁边的图：下载（页边注里显示），能看图的模型一起看
        let images = crate::web::fetch_images(web, self.state, &shown.blocks, self.cancel)?;
        let images = if ask.vision { images.iter().filter_map(|im| crate::web::for_model(web, im, &format!("{site} 的图：{}", im.words()))).collect() } else { Vec::new() };
        Ok(WebRead { text: shown.text, site, images })
    }

    fn web_find(&self, url: &str, query: &str, under: Option<&str>, max_hits: usize) -> Result<(String, String), String> {
        crate::web::find(self.web(), self.state, url, query, under, max_hits, self.conversation.as_deref(), false, self.cancel)
    }

    fn web_find_local(&self, url: &str, query: &str, under: Option<&str>, max_hits: usize) -> Result<(String, String), String> {
        crate::web::find(self.web(), self.state, url, query, under, max_hits, self.conversation.as_deref(), true, self.cancel)
    }
}

/// App 里造联网工具：密钥从钥匙串（正式版）或内存、文件来；Vertex 要项目填了、gcloud 登录过；搜索照预设挑
fn web_kit(app: &AppHandle, provider: Provider, conversation: &str) -> crate::web::Web {
    let state: tauri::State<AppState> = app.state();
    let vertex = crate::gateway::commands::vertex_config(&state);
    let key = |k: crate::agent::secret::ApiKey| -> Option<String> { if keys::present(app, k) { keys::load(app, k).ok() } else { None } };
    crate::web::kit(&crate::web::Setup {
        root: &state.paths.root,
        real: crate::agent::use_real_model(),
        searchers: crate::gateway::commands::searchers(app, &state, provider),
        key: &key,
        vertex: (vertex.is_set() && crate::gateway::vertex::adc_present()).then_some(vertex),
        budget_usd: crate::agent::budget(&state),
        prices: crate::research::commands::settings(&state).prices,
        conversation: Some(conversation),
        seen: state.with_db(|c| crate::web::seen_texts(c, conversation)).unwrap_or_default(),
    })
}

/// 知识库里「种进来 › 网址…」用的联网工具（1.3.0 第 3 期）：不在对话里，站主给的网址算出现过；本机没取到照样让 Tavily、Claude 取
pub fn plant_web_kit(app: &AppHandle, url: &str) -> crate::web::Web {
    let state: tauri::State<AppState> = app.state();
    let key = |k: crate::agent::secret::ApiKey| -> Option<String> { if keys::present(app, k) { keys::load(app, k).ok() } else { None } };
    crate::web::kit(&crate::web::Setup {
        root: &state.paths.root,
        real: crate::agent::use_real_model(),
        // 只取网页、不搜
        searchers: crate::web::Searchers::default(),
        key: &key,
        vertex: None,
        budget_usd: crate::agent::budget(&state),
        prices: crate::research::commands::settings(&state).prices,
        conversation: None,
        seen: vec![url.to_string()],
    })
}

/// 在知识库里找（不碰 Tauri，测试直接调）。搜索词空着：列出有哪些材料。缺向量时 `backfill` 在后台补
pub fn kb_search_in(db: &impl crate::kb::Db, local: &crate::local::LocalModels, kbs: &[String], query: &str, limit: usize, backfill: impl FnOnce()) -> Result<KbFound, String> {
    if query.trim().is_empty() {
        let text = db.with(|c| crate::kb::retrieve::list_materials(c, kbs))?;
        return Ok(KbFound { text, hits: 0, semantic: false, ..Default::default() });
    }
    let f = crate::kb::retrieve::search(db, local, query, kbs, limit)?;
    if f.note.is_some() {
        backfill();
    }
    // 命中的段落里出自文献库 PDF 的那几页（按相关度，不重复）：给能看图的模型附页图
    let mut pages: Vec<(i64, i64)> = Vec::new();
    for h in &f.hits {
        if let (Some(a), Some(p)) = (h.passage.attachment, h.passage.pdf_page)
            && !pages.contains(&(a, p))
        {
            pages.push((a, p));
        }
    }
    // 命中的段落后面的图、命中的图片材料（1.3.0 第 4 期）
    let hit_ids: Vec<i64> = f.hits.iter().map(|h| h.passage.id).collect();
    let pictures = db.with(|c| crate::kb::images::for_passages(c, &hit_ids))?;
    Ok(KbFound { text: crate::kb::retrieve::format(query, &f), hits: f.hits.len(), semantic: f.mode == "semantic", images: Vec::new(), pages, pictures })
}

/// 一次知识库检索最多附几页的页图
pub const PAGE_IMAGES: usize = 8;

// ---------- 模型 ----------

fn build(app: &AppHandle, state: &AppState, pick: Pick) -> Result<Box<dyn Model>, String> {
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
    let mut meter = Meter::new(&state.paths.root, crate::agent::budget(&state), crate::research::commands::settings(&state).prices);
    meter.free = crate::gateway::commands::free(&state);
    Ok((model, meter))
}

/// 这段对话回答用的模型和账本（站主点「压缩」时写摘要用）：和 `answer` 同一个挑法
pub fn conv_model(app: &AppHandle, conv_uid: &str) -> Result<(Box<dyn Model>, Meter), String> {
    let state: tauri::State<AppState> = app.state();
    let (role, project) = state.with_db(|c| {
        let conv = store::get(c, conv_uid)?;
        Ok((store::role_get(c, &conv.role).or_else(|_| store::role_get(c, "pith"))?, crate::project::store::of_conversation(c, conv_uid)?))
    })?;
    let role_preset = Some(role.model.trim()).filter(|m| !m.is_empty());
    let main = crate::gateway::commands::picks(app, &state, project.as_ref().and_then(|p| p.preset.as_deref()), role_preset, role.uid == "coding").main;
    if !ready(app, &state, main.model.provider) {
        return Err(crate::gateway::commands::not_ready(main.model.provider));
    }
    let mut meter = Meter::new(&state.paths.root, crate::agent::budget(&state), crate::research::commands::settings(&state).prices);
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
    for k in ["delivery", "task", "skill"] {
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
    if runs.running(conv) {
        // 在跑、没在等：给了卡号的是答给一张已经收起来的卡
        return Err(if card.is_some() { CARD_GONE.into() } else { "上一句还在回答。等它答完，或者先点停。".into() });
    }
    let state: tauri::State<AppState> = app.state();
    let (resume, author) = state.with_db(|c| take_pending(c, conv, answer, card))?;
    start_with(app, conv, &author, Some(resume))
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

/// 在后台开始回答。`author` 是这一句请的角色（`@`），空的就是对话的角色
pub fn start(app: &AppHandle, conv: &str, author: &str) -> Result<(), String> {
    start_with(app, conv, author, None)
}

fn start_with(app: &AppHandle, conv: &str, author: &str, resume: Option<Resume>) -> Result<(), String> {
    let runs: tauri::State<Runs> = app.state();
    let view = Arc::new(Mutex::new(LiveView { run: crate::common::new_uid()?, author: author.into(), started_at: crate::text::now_iso(), ..Default::default() }));
    let cancel = Arc::new(AtomicBool::new(false));
    let signal: Slot = Arc::new(Mutex::new(None));
    let saved = Arc::new(AtomicBool::new(false));
    {
        let mut live = held(&runs.live);
        if live.contains_key(conv) {
            return Err("上一句还在回答。等它答完，或者先点停。".into());
        }
        live.insert(conv.to_string(), Live { view: view.clone(), cancel: cancel.clone(), signal: signal.clone(), author: author.into(), saved: saved.clone() });
    }
    let (app, conv, author) = (app.clone(), conv.to_string(), author.to_string());
    std::thread::spawn(move || {
        // 这一回怎么结束（连崩了）都把自己从「在回答」里拿掉
        let _leave = Leave { app: app.clone(), conv: conv.clone() };
        let state: tauri::State<AppState> = app.state();
        // 崩了当成一回出错的回答存下来：站主看得到一句话，对话接着能用
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| answer(&app, &conv, &author, &view, &signal, &cancel, resume.as_ref()))).unwrap_or_else(|_| Err("这一回出了内部错误，停了。再说一遍试试。".into()));
        // 退出时没等到这里、已经替它存了半截的：不再存一遍
        if saved.swap(true, Ordering::SeqCst) {
            return;
        }
        let now = crate::text::now_iso();
        let saved = match ran {
            Ok((body, id)) => state.with_db(|c| save_reply(c, &conv, &author, id, &body, &now).map(|_| ())),
            // 接着开的一回起不来：那一条补上这一批结果、记一句错（对话还成立）
            Err(e) => match &resume {
                Some(r) => state.with_db(|c| {
                    let (_, old) = store::message_body(c, r.message)?;
                    let mut turns: Vec<Message> = field(&old, "transcript");
                    turns.push(r.results.clone());
                    let mut body = old.clone();
                    body["transcript"] = json!(turns);
                    body["asks"] = json!(with_asked(field(&old, "asks"), &r.asked));
                    body["waiting"] = json!(false);
                    body["ending"] = json!(Ending::Error);
                    body["note"] = json!(e);
                    store::set_body(c, r.message, &body, &now)
                }),
                None => state.with_db(|c| store::add_message(c, &conv, &author, &json!({ "steps": [], "paragraphs": [], "ending": Ending::Error, "note": e }), &now)),
            },
        };
        if let Err(e) = saved {
            eprintln!("存不进回答：{e}");
        }
    });
    Ok(())
}

/// 一回的线程结束时（正常、出错、崩了）把这段对话从「在回答」里拿掉
struct Leave {
    app: AppHandle,
    conv: String,
}

impl Drop for Leave {
    fn drop(&mut self) {
        let runs: tauri::State<Runs> = self.app.state();
        held(&runs.live).remove(&self.conv);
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
fn answer(app: &AppHandle, conv_uid: &str, author: &str, view: &Arc<Mutex<LiveView>>, signal: &Slot, cancel: &AtomicBool, resume: Option<&Resume>) -> Result<(Value, Option<i64>), String> {
    let state: tauri::State<AppState> = app.state();
    let (conv, main_role, kbs, project, old) = state.with_db(|c| {
        let conv = store::get(c, conv_uid)?;
        let role = store::role_get(c, &conv.role).or_else(|_| store::role_get(c, "pith"))?;
        let old = match resume {
            Some(r) => Some(store::message_body(c, r.message)?.1),
            None => None,
        };
        Ok((conv, role, crate::kb::store::kbs_list(c)?, crate::project::store::of_conversation(c, conv_uid)?, old))
    })?;
    // 主模型：项目记住的预设 → 角色指定的 → 「编码」角色用「编码」那一格（2.0.0 第 7 期）
    let role_preset = Some(main_role.model.trim()).filter(|m| !m.is_empty());
    let pk = crate::gateway::commands::picks(app, &state, project.as_ref().and_then(|p| p.preset.as_deref()), role_preset, main_role.uid == "coding");
    let (main, strong) = (pk.main, pk.sub);
    if !ready(app, &state, main.model.provider) {
        return Err(crate::gateway::commands::not_ready(main.model.provider));
    }
    let model = build(app, &state, main)?;
    let strong_model = build(app, &state, strong)?;
    let crew = match project {
        Some(_) => Some(CrewModels { worker: build(app, &state, pk.worker)?, worker_effort: pk.worker.effort, review: build(app, &state, pk.review)?, review_effort: pk.review.effort }),
        None => None,
    };
    let mut meter = Meter::new(&state.paths.root, crate::agent::budget(&state), crate::research::commands::settings(&state).prices);
    meter.free = crate::gateway::commands::free(&state);
    let provider = main.model.provider;
    // 项目里的对话：项目的文件夹（读过的文件记在这里）；引擎工具的 FILE-n 只认这段对话勾的库和项目引用的库（`file_scope`）
    let files = project.as_ref().and_then(|p| crate::project::read::Files::of(p).ok()).map(|f| Arc::new(f.with_spill(crate::project::spill::dir(&state.paths.root, conv_uid))));
    let scope = crate::engines::Scope { kbs: file_scope(&conv.kbs, project.as_ref().map(|p| p.kbs.as_slice())), files: files.clone() };
    // 项目里的对话：工具箱里没有 project_init，系统提示多一块项目层（2.0.0）；技能：自带的、站主的进第一块，项目的进项目层
    // GPT 这一家改几处用 V4A 补丁（`apply_patch`），别家用 `write_patch`（2.0.0 第 6 期）
    let toolbox =
        Toolbox::for_chat(project.is_some()).v4a(provider == crate::gateway::Provider::Openai);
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
            let pk = crate::gateway::commands::picks(app, &state, None, Some(preset).filter(|p| !p.is_empty()), false);
            let model = build(app, &state, pk.main)?;
            Ok((model, pk.main.effort))
        })),
        undo,
        pen: Mutex::new(None),
        title: conv.title.clone(),
        crew,
        layer: layer.clone(),
    };
    let sink = |e: Event| {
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
                Event::Guest(g) => {
                    let cites = state.with_db(|c| cite::cites(c, &cite::handles(&g.text))).unwrap_or_default();
                    let mut b = guest::body(&g, author, &cites);
                    b.as_object_mut().map(|o| o.remove("transcript"));
                    v.guests.push(json!({ "author": g.role, "body": b }));
                }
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
    let mut system = prompt::system_for(&main_role, &toolbox, &general, layer.as_deref());
    // 能请的角色（2.0.0 第 12 期）：从库里取
    if toolbox.has("ask_role")
        && let Some(r) = state.with_db(|c| store::roles_list(c)).ok().and_then(|rs| prompt::roster(&rs, &main_role.uid))
    {
        system.push(SystemBlock { text: r, cache: true });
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
    // 压缩（2.0.0 第 10 期）：这一回的输入到窗口的八成，先把较早的回合换成摘要（和发请求同一个估法）
    let mut early: Vec<Step> = Vec::new();
    if compact::over(compact::estimate(&system, &specs, &sendable(&past, main.model.vision())), window) {
        let s = Step::new("think", "压缩较早的对话");
        sink(Event::Step(s.clone()));
        early.push(s);
        let w = compact::Writer { model: model.as_ref(), meter: &meter, cancel };
        match compact::compact(&*state, conv_uid, &w, compact::KEEP, &evidence::app_reads) {
            Ok(Some(_)) => {
                let fresh = state.with_db(|c| store::get(c, conv_uid))?;
                past = past_of(&fresh);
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
