//! 后台的活（2.0.0 第 13 期，`decisions/0061`「后台的活」）：`delegate background=true` 派出去的查、搜、读。
//!
//! - 派：主对话那一格马上交回一句，这一回照常结束、站主能接着发。一件一个线程（不起常驻进程、不开线程池，做完线程就没了），
//!   自己造模型（「查和搜」或「读」那一格）、账本、环境（`ChatEnv`：没有闸门、不能问站主、不能再派、不改文件），
//!   跑 `harness::crew::run_crew`。同一段对话同时最多 4 件。
//! - 做完（做完、没做成、停了）：落库（`chat_tasks`：报告、步骤、花了多少），对话里加一条 `author = "task"` 的消息（任务卡），
//!   报告里的编号进这段对话的证据账，Pith 不在前台时发一条系统通知。
//! - 接一回（站主 12-05 定）：先落库，再占「在回答」的位置（`Runs::claim`），占到了才存卡：存卡和「主角色空着」之间没有空档，
//!   卡不会插进正在答的一回中间。占到了 → 存卡，要接就用这个位置让对话的角色自己接一回（只看历史，不加站主的话），
//!   不接就让出来；占不到（正在答）→ 等那一回收尾（`run::Leave`）时存。站主在做完以后说过新的一句 → 只存卡不另接。
//!   停在 ASK 卡上等站主的：先不存卡（卡插在工具调用和它的结果中间，对话就不成立了），等那张卡答了、那一回结束再存。
//! - 花的钱记在这段对话上（账本的 purpose 是 `chat_task`），过月上限照 `Meter` 的停。
//! - 停：`chat_task_stop` 停一件；点主对话的「停」不停它；删对话连带停。关 App 全部停，下次打开时还标着在跑的改成「没做完」，
//!   存一张「没做完」的卡（不接一回、不重跑）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::{Value, json};
use crate::AppHandle;
use tauri::{Emitter, Manager};

use super::run::{self, Claim, Runs, held};
use super::{evidence, store};
use crate::AppState;
use crate::common::err;
use crate::gateway::{Message, Part, Role as Who};
use crate::harness::crew::{self, Crewed, TaskAsk};
use crate::harness::{Ctx, Ending, Event, Limits, Step};
use crate::kb::{Db, cite};

/// 同一段对话同时最多几件
pub const MAX_PER_CONV: usize = 4;
/// 后台的活自己最多几轮（比在这一回里派的多一些：放到后台的本来就是长活）
pub const ROUNDS: usize = 24;
/// 任务卡上的「几句」最多几个字
const SUMMARY_CHARS: usize = 120;
/// 消息的作者
pub const AUTHOR: &str = "task";

/// 存下的一件
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub uid: String,
    pub conversation: String,
    pub kind: String,
    pub title: String,
    pub task: String,
    pub status: String,
    pub report: String,
    pub note: String,
    pub cost_usd: f64,
    pub steps: Vec<Step>,
    pub posted_at: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
    /// 派的那一刻看着的那一支的最后一条（消息的行号）；旧数据没有
    pub origin: Option<i64>,
}

/// 给界面的一件（`chat_tasks`）
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskView {
    pub uid: String,
    pub kind: String,
    pub title: String,
    pub status: String,
    /// 到哪一步（最近一步的文字）；没开始是空的
    pub step: String,
}

/// 做完的样子
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    /// done / failed / stopped / unfinished
    pub status: &'static str,
    pub report: String,
    pub note: String,
    pub cost_usd: f64,
    pub steps: Vec<Step>,
}

// ---------- 表 ----------

/// 登记一件（在跑），记下是在哪一支上派的
pub fn insert(c: &Connection, conv: &str, uid: &str, ask: &TaskAsk, now: &str) -> Result<(), String> {
    let id = store::conv_id(c, conv)?;
    let origin = store::tree(c, id)?.leaf();
    c.execute(
        "INSERT INTO chat_tasks (uid, conversation_id, kind, title, task, status, started_at, origin_id) VALUES (?1, ?2, ?3, ?4, ?5, 'running', ?6, ?7)",
        params![uid, id, ask.kind.key(), ask.title, ask.task, now, origin],
    )
    .map_err(err)?;
    Ok(())
}

/// 记下做完的样子（报告、步骤、花了多少）
pub fn land(c: &Connection, uid: &str, d: &Done, now: &str) -> Result<(), String> {
    c.execute(
        "UPDATE chat_tasks SET status = ?2, report = ?3, note = ?4, cost_usd = ?5, steps = ?6, finished_at = ?7 WHERE uid = ?1",
        params![uid, d.status, d.report, d.note, d.cost_usd, serde_json::to_string(&d.steps).map_err(err)?, now],
    )
    .map_err(err)?;
    Ok(())
}

const COLUMNS: &str = "t.uid, v.uid, t.kind, t.title, t.task, t.status, t.report, t.note, t.cost_usd, t.steps, t.posted_at, t.started_at, t.finished_at, t.origin_id";

fn row_of(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    let steps: String = r.get(9)?;
    Ok(Row {
        uid: r.get(0)?,
        conversation: r.get(1)?,
        kind: r.get(2)?,
        title: r.get(3)?,
        task: r.get(4)?,
        status: r.get(5)?,
        report: r.get(6)?,
        note: r.get(7)?,
        cost_usd: r.get(8)?,
        steps: serde_json::from_str(&steps).unwrap_or_default(),
        posted_at: r.get(10)?,
        started_at: r.get(11)?,
        finished_at: r.get(12)?,
        origin: r.get(13)?,
    })
}

/// 一段对话的（在跑的和做完的），按开始的先后
pub fn list(c: &Connection, conv: &str) -> Result<Vec<Row>, String> {
    let mut st = c.prepare(&format!("SELECT {COLUMNS} FROM chat_tasks t JOIN conversations v ON v.id = t.conversation_id WHERE v.uid = ?1 ORDER BY t.started_at, t.id")).map_err(err)?;
    st.query_map([conv], row_of).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)
}

/// 结束了的几种（都要存一张卡）
const ENDED: &str = "'done', 'failed', 'stopped', 'unfinished'";

/// 结束了、卡还没存的（做完的先后）
pub fn unposted(c: &Connection, conv: &str) -> Result<Vec<Row>, String> {
    Ok(list(c, conv)?.into_iter().filter(|r| r.posted_at.is_none() && matches!(r.status.as_str(), "done" | "failed" | "stopped" | "unfinished")).collect())
}

/// 启动时：上次关 App 时还在跑的标成「没做完」（不重跑）；结束了、卡还没存的（标了「没做完」的、退出那一刻刚做完的）补存卡，
/// 不接一回。交回标了几件
pub fn on_startup(c: &Connection) -> usize {
    let n = match c.execute("UPDATE chat_tasks SET status = 'unfinished', note = '关 Pith 时还没做完。', finished_at = COALESCE(finished_at, started_at) WHERE status = 'running'", []) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("标「没做完」失败：{e}");
            0
        }
    };
    if let Err(e) = post_left(c, &crate::text::now_iso()) {
        eprintln!("补存后台的活的卡失败：{e}");
    }
    n
}

/// 做完了、卡还没存的几段对话：存卡（不接一回；停在 ASK 卡上的照旧等）
fn post_left(c: &Connection, now: &str) -> Result<(), String> {
    let convs: Vec<String> = c
        .prepare(&format!("SELECT DISTINCT v.uid FROM chat_tasks t JOIN conversations v ON v.id = t.conversation_id WHERE t.posted_at IS NULL AND t.status IN ({ENDED})"))
        .map_err(err)?
        .query_map([], |r| r.get(0))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    for conv in convs {
        post_ready(c, &conv, now)?;
    }
    Ok(())
}

/// 报告开头几句：编号（[1]、[1, 2]、[P12]）去掉，卡上那几句点不开；卡上不排 Markdown，行首的 `#`、`-`、`>` 和 `**`、反引号也去掉
pub fn summary_of(report: &str) -> String {
    let plain = unmarked(report)
        .lines()
        .map(|l| {
            let t = l.trim_start();
            let t = t.trim_start_matches('#').trim_start();
            ["- ", "* ", "> "].iter().find_map(|m| t.strip_prefix(m)).unwrap_or(t)
        })
        .collect::<Vec<_>>()
        .join(" ")
        .replace("**", "")
        .replace("__", "")
        .replace('`', "");
    let flat = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for ch in flat.chars() {
        out.push(ch);
        if out.chars().count() >= SUMMARY_CHARS {
            out.push('…');
            break;
        }
        if "。！？!?".contains(ch) && out.chars().count() >= SUMMARY_CHARS / 2 {
            break;
        }
    }
    out.trim().to_string()
}

/// 去掉方括号里的编号：[1]、[1, 2]、[1–3]、[P12]、[W3, P4]
fn unmarked(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('[') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        match tail.find(']') {
            Some(j) if j > 1 && tail[1..j].chars().all(|ch| ch.is_ascii_digit() || "PWpw,，、 -–".contains(ch)) && tail[1..j].chars().any(|ch| ch.is_ascii_digit()) => rest = &tail[j + 1..],
            _ => {
                out.push('[');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// 存卡时一起存的对话（一次 delegate、它的结果是报告）：证据账、压缩、补账都认它（`for_ui` 去掉，给模型的历史用 `said`）
fn transcript_of(r: &Row) -> Vec<Message> {
    vec![
        Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: format!("task-{}", r.uid), name: "delegate".into(), input: json!({ "kind": r.kind, "title": r.title, "background": true }), signature: None }] },
        Message { role: Who::User, parts: vec![Part::ToolResult { call_id: format!("task-{}", r.uid), output: r.report.clone(), is_error: false, images: vec![] }] },
    ]
}

/// 任务卡（消息的 body）：`task` 一块（报告、几句里的编号照回答那样换成 [n]：号照它接上的那一支的表连着编，2.0.3）、
/// 页边注 `cites`；`said` 是报告原文（编号还是 `[P123]`，只给模型的历史用，界面上去掉）
pub fn card_body(c: &Connection, r: &Row, table: &mut cite::Numbers) -> Result<Value, String> {
    let cites = cite::cites_in(c, &cite::handles(&r.report), table)?;
    let report = cite::number_cites(&r.report, &cites);
    Ok(json!({
        "task": {
            "uid": r.uid,
            "kind": r.kind,
            "title": r.title,
            "status": r.status,
            "summary": summary_of(&report),
            "report": report,
            "note": r.note,
            "costUsd": r.cost_usd,
        },
        "cites": cites,
        "said": r.report,
        "transcript": transcript_of(r),
    }))
}

/// 给模型的历史里这一条（算站主那一侧）
pub fn history_text(body: &Value) -> String {
    let t = &body["task"];
    let s = |k: &str| t.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let report = body.get("said").and_then(Value::as_str).map(str::trim).map(str::to_string).unwrap_or_else(|| s("report"));
    let verb = Crewed::of_background(&s("kind")).unwrap_or(Crewed::Read).verb();
    let head = format!("（这一条是后台的活交回的，不是站主说的话。）\n后台的「{}」（{verb}）", s("title"));
    match s("status").as_str() {
        "done" => format!("{head}交回的报告：\n\n{report}"),
        "stopped" if !report.is_empty() => format!("{head}被停了，停之前写出来的：\n\n{report}"),
        "stopped" => format!("{head}被站主停了，没有报告。"),
        _ => format!("{head}没做成：{}", if s("note").is_empty() { "没有交回报告。".to_string() } else { s("note") }),
    }
}

/// 这一件是在看着的那一支上派的（旧数据不知道，算是）
fn here(c: &Connection, r: &Row) -> Result<bool, String> {
    match r.origin {
        Some(o) => store::on_path(c, &r.conversation, o),
        None => Ok(true),
    }
}

/// 存卡：对话里加一条任务卡，报告里的编号记进证据账、标成引过（站主在卡里看得见、点得开），标上存过了。
/// 卡接在派它的那一支后面：就是看着的这一支的接在最后；站主换了一版、重答过的，接回它自己那一支，不换看着的。交回消息的行号
pub fn post(c: &Connection, r: &Row, now: &str) -> Result<i64, String> {
    // 老对话先补编号，卡的号才接得上
    super::numbers::backfill(c, &r.conversation)?;
    // 接回别的那一支的：照那一支编号（那条不在了就照看着的这一支，和下面存卡一样退回去）
    let away = match r.origin {
        Some(o) if !here(c, r)? => Some(o),
        _ => None,
    };
    let branch = match away {
        Some(o) => store::branch_from(c, &r.conversation, o).or_else(|_| store::get(c, &r.conversation).map(|v| v.messages))?,
        None => store::get(c, &r.conversation)?.messages,
    };
    let body = card_body(c, r, &mut super::numbers::table(&branch))?;
    let id = match away {
        Some(o) => store::add_message_on(c, &r.conversation, o, AUTHOR, &body, now).or_else(|_| store::add_message_id(c, &r.conversation, AUTHOR, &body, now))?,
        None => store::add_message_id(c, &r.conversation, AUTHOR, &body, now)?,
    };
    let conv = store::conv_id(c, &r.conversation)?;
    evidence::record(c, conv, id, &evidence::turns_of(&body), &|_| false, now)?;
    evidence::mark_cited(c, conv, &cite::handles(&r.report))?;
    c.execute("UPDATE chat_tasks SET posted_at = ?2 WHERE uid = ?1", params![r.uid, now]).map_err(err)?;
    Ok(id)
}

/// 做完的几件该怎么办
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// 停在 ASK 卡上等站主：先不存卡，等那一回结束
    Wait,
    /// 存卡；`start`：主角色自己接一回
    Post { start: bool },
    /// 没有要存的
    Nothing,
}

/// 存着的对话 → 该怎么办（调用方占着「在回答」的位置：自己是那一回、或者刚占到）。站主在最早做完的那一件之后说过话
/// （或者最后一条是站主的）就不另接；只有没做成、停了、没做完的也不另接；别的支上派的（卡接回那一支）不算
pub fn decide(c: &Connection, conv: &str) -> Result<Next, String> {
    let all = unposted(c, conv)?;
    if all.is_empty() {
        return Ok(Next::Nothing);
    }
    if store::pending_get(c, conv)?.is_some() {
        return Ok(Next::Wait);
    }
    let mut rows = Vec::new();
    for r in all {
        if here(c, &r)? {
            rows.push(r);
        }
    }
    if rows.is_empty() {
        return Ok(Next::Post { start: false });
    }
    let first = rows.iter().filter_map(|r| r.finished_at.clone()).min().unwrap_or_default();
    let messages = store::get(c, conv)?.messages;
    let spoke = messages.iter().any(|m| m.author == "you" && m.created_at > first);
    let last_you = messages.last().is_some_and(|m| m.author == "you");
    // 上一回是站主点停结束的：他不想它接着说，只存卡
    let stopped = messages.iter().rev().find(|m| m.author != AUTHOR && m.author != "you").is_some_and(|m| m.body.get("ending").and_then(Value::as_str) == Some("stopped"));
    let any_done = rows.iter().any(|r| r.status == "done");
    Ok(Next::Post { start: any_done && !spoke && !last_you && !stopped })
}

/// 存这段对话做完了的卡（照 `decide`；调用方占着「在回答」的位置，或者是启动时还没有谁在答）。交回要不要接一回
pub fn post_ready(c: &Connection, conv: &str, now: &str) -> Result<Next, String> {
    let next = decide(c, conv)?;
    if let Next::Post { .. } = next {
        let tx = crate::common::Tx::begin(c)?;
        for r in unposted(c, conv)? {
            post(c, &r, now)?;
        }
        tx.commit()?;
    }
    Ok(next)
}

/// 后台的一件结束：先落库（自己一个事务：存卡出错不连带丢掉）；没做完的（退出时停下的）、对话删了停下的（`only_land`）
/// 只落库，别的照 [`deliver_in`] 存卡。交回占到的位置：要接一回，调用方用它开那一回
pub fn finish(db: &impl Db, runs: &Runs, uid: &str, conv: &str, d: &Done, only_land: bool, now: &str) -> Result<Option<Claim>, String> {
    db.with(|c| land(c, uid, d, now))?;
    if d.status == "unfinished" || only_land {
        return Ok(None);
    }
    deliver_in(db, runs, conv, now)
}

/// 存这段对话结束了的卡：先占「在回答」的位置，占不到（正在答）就交给那一回收尾时存（`run::Leave`）；占到了存卡，
/// 要接一回就交回这个位置（调用方开那一回），不接就让出来。让出来以后再看一次：占着的这一会儿别的后台的活做完、没占到的，
/// 指望的是这里
pub fn deliver_in(db: &impl Db, runs: &Runs, conv: &str, now: &str) -> Result<Option<Claim>, String> {
    loop {
        let role = db.with(|c| store::get(c, conv).map(|v| v.role))?;
        let Ok(claim) = runs.claim(conv, &role) else { return Ok(None) };
        match db.with(|c| post_ready(c, conv, now)) {
            Ok(Next::Post { start: true }) => return Ok(Some(claim)),
            Ok(Next::Post { start: false }) => runs.release(conv, &claim),
            Ok(_) => {
                runs.release(conv, &claim);
                return Ok(None);
            }
            Err(e) => {
                runs.release(conv, &claim);
                return Err(e);
            }
        }
    }
}

/// 界面上的一件：在跑的到哪一步从 `live` 取，做完的是最后一步
pub fn view(r: &Row, live: Option<String>) -> TaskView {
    let step = live.unwrap_or_else(|| r.steps.iter().rev().find(|s| !s.text.is_empty()).map(|s| s.text.clone()).unwrap_or_default());
    TaskView { uid: r.uid.clone(), kind: r.kind.clone(), title: r.title.clone(), status: r.status.clone(), step }
}

// ---------- 跑一件（不碰 Tauri，测试直接调） ----------

/// 跑一件：`ctx` 是它自己的（模型、账本、环境、取消）。停了（`cancel`）、出错、过月上限、没交回报告都照实落
pub fn execute(ctx: &Ctx, ask: &TaskAsk, quitting: &AtomicBool) -> Done {
    let o = crew::run_crew_with(ctx, ask.kind.clone(), ask.ask.clone(), None, "chat_task", true);
    let report = crew::report_of(&o, &ask.given);
    // 给接手的主角色看的原因（轮数到了、截断这些不上界面的也要带上）
    let note = o.why();
    let status = if quitting.load(Ordering::SeqCst) {
        "unfinished"
    } else if o.ending == Ending::Stopped || ctx.cancel.load(Ordering::SeqCst) {
        "stopped"
    } else if report.is_empty() || matches!(o.ending, Ending::Budget | Ending::Error | Ending::Refusal) {
        "failed"
    } else {
        "done"
    };
    Done { status, report, note, cost_usd: o.cost_usd, steps: o.steps }
}

// ---------- 在跑的（App 里） ----------

struct Live {
    conv: String,
    cancel: Arc<AtomicBool>,
    step: Arc<Mutex<String>>,
    /// 对话删了停下的：不发通知、不出事件
    dropped: Arc<AtomicBool>,
}

/// 占到的一件（`Tasks::claim`）
pub struct Held {
    pub cancel: Arc<AtomicBool>,
    pub step: Arc<Mutex<String>>,
    pub dropped: Arc<AtomicBool>,
}

/// 在跑的后台的活（进程里）
#[derive(Default)]
pub struct Tasks {
    live: Mutex<HashMap<String, Live>>,
    /// 在退出：停下的标「没做完」，不存卡、不接
    quitting: Arc<AtomicBool>,
}

impl Tasks {
    /// 在跑的一共几件（退出前问）
    pub fn count(&self) -> usize {
        held(&self.live).len()
    }

    /// 在跑的那一件到哪一步了
    pub fn step(&self, uid: &str) -> Option<String> {
        held(&self.live).get(uid).map(|l| held(&l.step).clone())
    }

    /// 停一件（交回它在不在跑）
    pub fn stop(&self, uid: &str) -> bool {
        match held(&self.live).get(uid) {
            Some(l) => {
                l.cancel.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    /// 停这段对话的全部（删对话）
    pub fn stop_conv(&self, conv: &str) {
        for l in held(&self.live).values().filter(|l| l.conv == conv) {
            l.dropped.store(true, Ordering::SeqCst);
            l.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// 退出：全部停，停下的标「没做完」
    pub fn quit_all(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        for l in held(&self.live).values() {
            l.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    /// 占一个位置：这段对话已经有 4 件在跑的拒
    pub(super) fn claim(&self, conv: &str, uid: &str) -> Result<Held, String> {
        let mut live = held(&self.live);
        if self.quitting() {
            return Err("Pith 正在退出，派不了后台的活。".into());
        }
        if live.values().filter(|l| l.conv == conv).count() >= MAX_PER_CONV {
            return Err(format!("这段对话已经有 {MAX_PER_CONV} 件后台的活在跑了，到上限了：等它们做完，或者这一件在这一回里做（不写 background）。"));
        }
        let h = Held { cancel: Arc::default(), step: Arc::default(), dropped: Arc::default() };
        live.insert(uid.to_string(), Live { conv: conv.to_string(), cancel: h.cancel.clone(), step: h.step.clone(), dropped: h.dropped.clone() });
        Ok(h)
    }

    pub(super) fn leave(&self, uid: &str) {
        held(&self.live).remove(uid);
    }
}

/// 占着的一件：怎么结束（连收尾时崩了）都让出位置，不留一件停不掉的「在跑」
pub(super) struct Seat<'a> {
    pub tasks: &'a Tasks,
    pub uid: String,
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        self.tasks.leave(&self.uid);
    }
}

pub fn manage(app: &crate::App) {
    app.manage(Tasks::default());
}

/// 派一件到后台（主对话的 `Env::background`）：占位置、登记、起线程。交回给模型看的一句
pub fn spawn(app: &AppHandle, conv: &str, ask: &TaskAsk) -> Result<String, String> {
    let tasks: tauri::State<Tasks> = app.state();
    let uid = crate::common::new_uid()?;
    let Held { cancel, step, dropped } = tasks.claim(conv, &uid)?;
    let state: tauri::State<AppState> = app.state();
    if let Err(e) = state.with_db(|c| insert(c, conv, &uid, ask, &crate::text::now_iso())) {
        tasks.leave(&uid);
        return Err(e);
    }
    let quitting = tasks.quitting.clone();
    let said = format!("已派到后台{}：「{}」。做完会回到这段对话（对话里一张卡，报告接进下一回）；你接着答站主，不用等它，也别自己再做一遍。", ask.kind.verb(), ask.title);
    let (app, conv, ask, task_uid) = (app.clone(), conv.to_string(), ask.clone(), uid.clone());
    std::thread::spawn(move || {
        let tasks: tauri::State<Tasks> = app.state();
        let seat = Seat { tasks: &tasks, uid: task_uid.clone() };
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_in_app(&app, &conv, &ask, &cancel, &step, &quitting)));
        let done = ran.unwrap_or_else(|_| Err("出了内部错误，停了。".into())).unwrap_or_else(|e| Done { status: if quitting.load(Ordering::SeqCst) { "unfinished" } else { "failed" }, report: String::new(), note: e, cost_usd: 0.0, steps: Vec::new() });
        // 先落库、存卡、要接就用占到的位置开一回，最后才让出位置、发通知和事件：界面收到事件时卡和那一回都已经在了。
        // 退出时刚做完的只落库（下次启动补存卡）
        let state: tauri::State<AppState> = app.state();
        let runs: tauri::State<Runs> = app.state();
        let gone = dropped.load(Ordering::SeqCst);
        match finish(&*state, &runs, &task_uid, &conv, &done, gone || tasks.quitting(), &crate::text::now_iso()) {
            Ok(Some(claim)) => run::launch(&app, &conv, claim, None, true),
            Ok(None) => {}
            Err(e) => eprintln!("后台的活没落进库、卡没存上：{e}"),
        }
        drop(seat);
        if done.status == "unfinished" || gone {
            return;
        }
        notify(&app, &ask.title, done.status);
        let _ = app.emit("pith:task-done", json!({ "conversation": conv, "task": task_uid }));
    });
    Ok(said)
}

/// 在 App 里跑一件：照 `run::answer` 的挑法造它的模型（查、搜用「查和搜」那一格，读用「读」那一格）、账本、环境
fn run_in_app(app: &AppHandle, conv_uid: &str, ask: &TaskAsk, cancel: &AtomicBool, step: &Arc<Mutex<String>>, quitting: &AtomicBool) -> Result<Done, String> {
    let state: tauri::State<AppState> = app.state();
    let (conv, project, preset) = state.with_db(|c| {
        let conv = store::get(c, conv_uid)?;
        // 主角色这一回用的（和界面上显示的同一个）
        let preset = conv.preset_effective.clone();
        Ok((conv, crate::project::store::of_conversation(c, conv_uid)?, preset))
    })?;
    let pk = crate::gateway::commands::picks(app, &state, Some(&preset));
    let pick = match ask.kind {
        Crewed::Find | Crewed::Search => pk.find,
        _ => pk.sub,
    };
    if !run::ready(app, &state, pick.model.provider) {
        return Err(crate::gateway::commands::not_ready(pick.model.provider));
    }
    let model = run::build(app, &state, pick)?;
    let mut meter = crate::gateway::meter::Meter::new(&state.paths.root, crate::agent::budget(&state), crate::gateway::meter::prices(&state));
    meter.free = crate::gateway::commands::free(&state);
    // 引擎工具只读：文件认这段对话勾的库和项目引用的库、项目里的文件（只读，不给写）
    let files = project.as_ref().and_then(|p| crate::project::read::Files::of(p).ok()).map(Arc::new);
    let scope = crate::engines::Scope { kbs: run::file_scope(&conv.kbs, project.as_ref().map(|p| p.kbs.as_slice())), files };
    let provider = pk.main.model.provider;
    let env = super::env::ChatEnv {
        state: &state,
        kbs: conv.kbs.clone(),
        conversation: Some(conv_uid.to_string()),
        cancel,
        backfill: Box::new(|| crate::kb::index::start(app)),
        make_web: Box::new(move || super::env::web_kit(app, provider, conv_uid)),
        web: std::sync::OnceLock::new(),
        make_engine: Box::new(move || super::env::engine_kit(app, scope.clone())),
        engine: std::sync::OnceLock::new(),
        // 不碰项目：没有项目工具、拿不到笔、不拍快照
        project: None,
        files: None,
        skills: Vec::new(),
        // 不能问站主、不能请角色、不能再派
        gate: None,
        make_guest: None,
        undo: None,
        pen: Mutex::new(None),
        title: conv.title.clone(),
        crew: None,
        layer: None,
        spawn: None,
        starter: None,
    };
    let sink = |e: Event| {
        if let Event::Step(s) = e
            && !s.text.is_empty()
        {
            *held(step) = s.text;
        }
    };
    let ctx = Ctx {
        model: model.as_ref(),
        effort: pick.effort,
        strong: None,
        meter: &meter,
        conversation: Some(conv_uid),
        env: &env,
        cancel,
        sink: &sink,
        limits: Limits { sub_rounds: ROUNDS, ..Limits::default() },
    };
    Ok(execute(&ctx, ask, quitting))
}

/// 结束了的卡（[`deliver_in`]）：要接一回就用占到的位置开（不能再派后台的活）
pub fn deliver(app: &AppHandle, conv: &str) {
    if app.state::<Tasks>().quitting() {
        return;
    }
    let state: tauri::State<AppState> = app.state();
    let runs: tauri::State<Runs> = app.state();
    match deliver_in(&*state, &runs, conv, &crate::text::now_iso()) {
        Ok(Some(claim)) => run::launch(app, conv, claim, None, true),
        Ok(None) => {}
        Err(e) => eprintln!("后台的活的卡没存上：{e}"),
    }
}

/// 一回收尾时（`run::Leave`，自己还占着位置）：存这段对话做完了的卡，要接一回就交回对话的角色（位置由 Leave 原地交过去）
pub fn settle(app: &AppHandle, conv: &str) -> Option<String> {
    if app.state::<Tasks>().quitting() {
        return None;
    }
    let state: tauri::State<AppState> = app.state();
    // 自己这一回的回答已经存下了，位置还占着
    match state.with_db(|c| post_ready(c, conv, &crate::text::now_iso())) {
        Ok(Next::Post { start: true }) => state.with_db(|c| store::get(c, conv).map(|v| v.role)).ok(),
        Ok(_) => None,
        Err(e) => {
            eprintln!("后台的活的卡没存上：{e}");
            None
        }
    }
}

/// 结束时 Pith 不在前台就发一条系统通知（前端不发；在前台的看得到卡）。点了回到 Pith 由前端接 `pith:task-done`
fn notify(app: &AppHandle, title: &str, status: &str) {
    use tauri_plugin_notification::NotificationExt;
    // 没装通知插件（测试里的模拟 App）：不发
    if app.try_state::<tauri_plugin_notification::Notification<crate::Rt>>().is_none() {
        return;
    }
    let focused = app.get_webview_window(crate::window::MAIN).and_then(|w| w.is_focused().ok()).unwrap_or(false);
    if focused {
        return;
    }
    let head = match status {
        "done" => "后台的活做完了",
        "stopped" => "后台的活停了",
        _ => "后台的活没做成",
    };
    let _ = app.notification().builder().title(head).body(title).show();
}
