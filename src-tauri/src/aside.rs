//! 一次性的 AI 小窗（导图页的小窗 `maps::ai`、原文阅读器的侧栏 `reader::ai`，3.4.0 第 6、8 期）共用的零件。
//!
//! - **不存**：一段对话只在内存里（[`Room`]），不进数据库、不写 `Chats/Pith/`、不进脉；关窗、换图、离开这份原文时前端调清掉，
//!   App 退出就没了。给模型的对话只往后追加（`history`），一次只答一句。
//! - **同时只开一间**（[`Rooms`]）：开一间就关掉别的（导图小窗和阅读器侧栏之间也一样）。每一间绑着它开在哪（`bind`：
//!   哪张图的哪张画布、哪份原文），发话时核对。
//! - **跑法**：后台线程跑一回（[`spawn`]），界面轮询 `view` 拿实时的正文和步骤，停止只置标记。

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;

use crate::gateway::Message;
use crate::harness::{Ending, Event, Outcome, Step};

/// 要站主确认的事在小窗里不做：交回模型的那一句
pub const ELSEWHERE: &str = "要站主确认，到首页对话里做。";

/// 这一间已经关了（或从没开过）：界面认这一句，不报错
pub const CLOSED: &str = "AI_SESSION_CLOSED";

/// 数据块：JSON，尖括号也转义，避免内容自己关掉标签
pub fn data_block(tag: &str, data: Value) -> String {
    let json = data.to_string().replace('<', "\\u003c").replace('>', "\\u003e");
    format!("<{tag}>\n{json}\n</{tag}>")
}

pub fn today() -> String {
    crate::text::now_iso().get(..10).unwrap_or("").to_string()
}

/// 付费联网过了门槛：小窗里问不了站主，换成一句「到首页做」，状态行标「要确认 · 到首页」（`harness::tools::run`）
pub fn confirm_elsewhere(name: &str, mut e: crate::pith_tools::ToolError) -> crate::pith_tools::ToolError {
    if matches!(name, "pith_web_search" | "pith_web_paper" | "pith_web_citations" | "pith_web_crawl" | "pith_web_map") && e.message.contains("要站主确认") {
        e.kind = "map_search_confirmation".into();
        e.message = ELSEWHERE.into();
        e.hint.clear();
    }
    e
}

/// 站主的话和联网结果中的网址可以接着查；重开小窗就忘掉。
pub(crate) fn seen_texts(history: &[Message]) -> Vec<String> {
    use crate::gateway::{Part, Role};
    let calls: std::collections::HashSet<&str> = history.iter().flat_map(|m| m.tool_calls())
        .filter(|(_, name, _)| name.starts_with("pith_web_")).map(|(id, _, _)| id).collect();
    let calls = &calls;
    history.iter().flat_map(|m| m.parts.iter().filter_map(move |p| match p {
        Part::Text { text } if m.role == Role::User => Some(text.clone()),
        Part::ToolResult { call_id, output, is_error: false, .. } if calls.contains(call_id.as_str()) => Some(output.clone()),
        _ => None,
    })).collect()
}

/// 小窗那一回的环境：App 里的 `ChatEnv`，只是没有对话、没有闸门、没有项目；联网搜索不存、只在这一间里编号
pub fn chat_env<'a>(
    app: &'a crate::AppHandle,
    state: &'a crate::AppState,
    cancel: &'a AtomicBool,
    web: impl Fn() -> crate::web::Web + Send + Sync + 'a,
) -> crate::chat::env::ChatEnv<'a> {
    crate::chat::env::ChatEnv {
        state,
        app: Some(app),
        conversation: None,
        cancel,
        backfill: Box::new(|| crate::kb::index::start(app)),
        make_web: Box::new(move |_| web()),
        web: std::sync::OnceLock::new(),
        silent_web: std::sync::OnceLock::new(),
        make_engine: Box::new(|| crate::chat::env::engine_kit(app, crate::engines::Scope::default())),
        engine: std::sync::OnceLock::new(),
        project: None,
        files: None,
        gate: None,
        undo: None,
        pen: Mutex::new(None),
        file_write: Mutex::new(()),
        deck_entries: Default::default(),
        title: String::new(),
    }
}

// ---------- 内存里的对话 ----------

/// 一条给界面看的话
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    /// `you` / `ai`
    pub who: &'static str,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ending: Option<Ending>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub writes: Option<Writes>,
}

/// 同一回写出的正本版本（导图小窗用；跨开窗唯一）。阅读器侧栏不写东西，一直是空的
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Writes {
    pub round: String,
    pub stamps: Vec<String>,
}

/// 正在答的这一句
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Live {
    pub text: String,
    pub steps: Vec<Step>,
    pub writes: Writes,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub messages: Vec<Said>,
    pub live: Option<Live>,
}

#[derive(Default)]
struct Inner {
    /// 给模型看的整段对话（站主的话、这几回的 `turns`），只往后追加
    history: Vec<Message>,
    shown: Vec<Said>,
    live: Option<Live>,
    cancel: Arc<AtomicBool>,
    /// 清掉了：还在跑的那一回收尾时不再接上
    gone: bool,
}

/// 一间（一张画布、一份原文的一段对话）
#[derive(Default)]
pub struct Room {
    inner: Mutex<Inner>,
    /// 联网搜索结果在这一间里接着编的号（`web::Web::search_in_memory`）
    pub(crate) numbers: Arc<AtomicI64>,
}

impl Room {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 站主说一句：占住（一次只答一句）、记下。交回这一回给模型的对话（最后一条是这一句）和这一回的停止标记
    pub fn begin(&self, text: &str, sent: Message) -> Result<(Vec<Message>, Arc<AtomicBool>), String> {
        let mut g = self.inner();
        if g.gone {
            return Err(CLOSED.into());
        }
        if g.live.is_some() {
            return Err("还在回答上一句。".into());
        }
        let round = crate::common::new_uid()?;
        g.live = Some(Live { text: String::new(), steps: Vec::new(), writes: Writes { round, stamps: Vec::new() } });
        g.shown.push(Said { who: "you", text: text.to_string(), steps: Vec::new(), ending: None, note: None, writes: None });
        g.history.push(sent);
        g.cancel = Arc::new(AtomicBool::new(false));
        Ok((g.history.clone(), g.cancel.clone()))
    }

    /// 实时的一格
    pub fn event(&self, e: Event) {
        let mut g = self.inner();
        let Some(live) = g.live.as_mut() else { return };
        match e {
            Event::Step(s) => live.steps.push(s),
            Event::Text(t) => live.text.push_str(&t),
            Event::Reset => live.text.clear(),
            _ => {}
        }
    }

    pub(crate) fn wrote(&self, stamp: String) {
        if let Some(live) = self.inner().live.as_mut() {
            live.writes.stamps.push(stamp);
        }
    }

    /// 这一回答完（或没起来）：回答接进对话；一个字没发出去就把站主那句从给模型的对话里拿掉（下一句不连着两条站主的话）
    pub fn finish(&self, result: Result<Outcome, String>) {
        let mut g = self.inner();
        let writes = g.live.take().map(|l| l.writes);
        if g.gone {
            return;
        }
        match result {
            Ok(o) => {
                if o.turns.is_empty() {
                    g.history.pop();
                } else {
                    g.history.extend(o.turns);
                }
                let note = o.note.clone();
                g.shown.push(Said { who: "ai", text: o.text, steps: o.steps, ending: Some(o.ending), note, writes });
            }
            Err(e) => {
                g.history.pop();
                g.shown.push(Said { who: "ai", text: String::new(), steps: Vec::new(), ending: Some(Ending::Error), note: Some(e), writes });
            }
        }
    }

    pub fn view(&self) -> View {
        let g = self.inner();
        View { messages: g.shown.clone(), live: g.live.clone() }
    }

    pub fn stop(&self) {
        self.inner().cancel.store(true, Ordering::SeqCst);
    }

    fn close(&self) -> Vec<Writes> {
        let mut g = self.inner();
        g.gone = true;
        g.cancel.store(true, Ordering::SeqCst);
        g.history.clear();
        let shown = std::mem::take(&mut g.shown);
        let live = g.live.take();
        shown.into_iter().filter_map(|s| s.writes).chain(live.map(|l| l.writes))
            .filter(|w| !w.stamps.is_empty()).collect()
    }

    /// 给模型看的对话有几条（测试用）
    #[cfg(test)]
    pub fn sent_len(&self) -> usize {
        self.inner().history.len()
    }
}

struct OpenRoom {
    session: String,
    /// 开在哪：导图是「map」+ 图名 + 画布 id，阅读器是「reader」+ 原文（`bind_of`）
    bind: String,
    room: Arc<Room>,
}

#[derive(Default)]
struct RoomsState {
    open: Option<OpenRoom>,
    running: usize,
    exiting: bool,
}

/// 同时只开一间（导图小窗、阅读器侧栏合起来算）。已经关房的线程也计入 running，直到记账收尾。
#[derive(Default)]
pub struct Rooms(Mutex<RoomsState>);

pub type StartedTurn = (Arc<Room>, Vec<Message>, Arc<AtomicBool>);

/// 开在哪的键：几段用 `\0` 连起来（名字里不会有）
pub fn bind_of(parts: &[&str]) -> String {
    parts.join("\0")
}

impl Rooms {
    fn state(&self) -> std::sync::MutexGuard<'_, RoomsState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 开一间（关掉别的那一间，连同在跑的那一回）
    pub fn enter(&self, session: String, bind: String) -> Result<(), String> {
        let mut state = self.state();
        if state.exiting {
            return Err(CLOSED.into());
        }
        if let Some(old) = state.open.take() {
            old.room.close();
        }
        state.open = Some(OpenRoom { session, bind, room: Arc::new(Room::default()) });
        Ok(())
    }

    pub fn get(&self, session: &str) -> Result<Arc<Room>, String> {
        self.state().open.as_ref().filter(|r| r.session == session)
            .map(|r| r.room.clone()).ok_or_else(|| CLOSED.into())
    }

    /// 说一句：只认开着的这一间、开在同一处
    pub fn start(&self, session: &str, bind: &str, text: &str, sent: Message) -> Result<StartedTurn, String> {
        let mut state = self.state();
        let open = state.open.as_ref().filter(|r| r.session == session && r.bind == bind).ok_or(CLOSED)?;
        let room = open.room.clone();
        let (history, cancel) = room.begin(text, sent)?;
        state.running += 1;
        Ok((room, history, cancel))
    }

    pub(crate) fn finished(&self) {
        self.state().running -= 1;
    }

    pub fn count(&self) -> usize {
        self.state().running
    }

    pub fn clear(&self, session: &str) -> Vec<Writes> {
        let mut state = self.state();
        if state.open.as_ref().is_some_and(|r| r.session == session) {
            return state.open.take().unwrap().room.close();
        }
        Vec::new()
    }

    pub fn shutdown(&self) {
        let mut state = self.state();
        state.exiting = true;
        if let Some(open) = state.open.take() {
            open.room.close();
        }
    }
}

/// 后台跑这一回：跑完接进这一间、从退出等待里拿掉；panic 也收尾成一句错
pub fn spawn(app: crate::AppHandle, room: Arc<Room>, answer: impl FnOnce(&crate::AppHandle, &Room) -> Result<Outcome, String> + Send + 'static) {
    use tauri::Manager;
    std::thread::spawn(move || {
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| answer(&app, &room)))
            .unwrap_or_else(|_| Err("这一回出了内部错误，停了。".into()));
        room.finish(ran);
        app.state::<Rooms>().finished();
    });
}
