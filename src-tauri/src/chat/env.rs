//! App 里的工具环境（2.0.0 第 13 期从 `run` 拆出来）：Agent 的工具碰到的外面——数据库、本机模型、联网、项目、
//! ASK 卡的闸门。不碰 Tauri 的部分 App 和真实验收共用；造引擎工具、联网工具的几个要 `AppHandle`。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use crate::AppHandle;
use tauri::Manager;

use super::run::{ATTACH, LiveView, Signal, Slot, held, reply_body, save_reply};
use super::{guest, refs, store};
use crate::AppState;
use crate::gateway::{Model, Provider, keys};
use crate::harness::ask::{Answer, Gate, Reply};
use crate::harness::tools::{Env, KbFound, KbRead, LibHit, Toolbox, WebAsk, WebRead};
use crate::harness::{self, AskCard, Asked, Ending, Step};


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
    /// 请来的角色用的模型（2.0.0 第 12 期）：它自己角色的预设（不看这段对话换过的，第 15 期）→ 模型、想多深。没有的请不了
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
    /// 派到后台（2.0.0 第 13 期，`super::tasks`）：主对话才有；后台的活、子代理、测试没有
    pub spawn: Option<Box<Spawn<'a>>>,
    /// 开概念研究（2.0.0 第 14 期，`super::changes`）：App 里的主对话才有
    pub starter: Option<Box<super::changes::Starter<'a>>>,
}

/// 派一件后台的活：交回给模型看的一句
pub type Spawn<'a> = dyn Fn(&crate::harness::crew::TaskAsk) -> Result<String, String> + Send + Sync + 'a;

/// 子代理用的模型（预设「用在哪」的「工」「审」「查和搜」三格）
pub struct CrewModels {
    pub worker: Box<dyn Model>,
    pub worker_effort: Option<&'static str>,
    pub review: Box<dyn Model>,
    pub review_effort: Option<&'static str>,
    pub find: Box<dyn Model>,
    pub find_effort: Option<&'static str>,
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

    /// 写的工具在 App 里怎么做（2.0.0 第 14 期）：交给 `super::changes`
    fn doing<T>(&self, f: impl FnOnce(&super::changes::Doer) -> T) -> T {
        let fetch = |url: &str| crate::web::fetch(self.web(), self.state, url, self.conversation.as_deref(), crate::web::FetchArgs::default(), self.cancel);
        let d = super::changes::Doer {
            state: self.state,
            conversation: self.conversation.as_deref(),
            files: self.files.as_deref(),
            fetch: &fetch,
            starter: self.starter.as_deref(),
            planted: &*self.backfill,
            cancel: self.cancel,
        };
        f(&d)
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
    let meter = real.then(|| crate::gateway::port_meter::Meter::new(&state.paths.root, crate::agent::budget(&state), crate::gateway::meter::prices(&state)));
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
        let (at, saved) = self.state.with_db(|c| {
            // 消息和卡一起存：只存下一半（有消息没卡）的话，站主看到一张答不了的卡
            let tx = crate::common::Tx::begin(c)?;
            let mut message = g.message.lock().map_err(|_| "内部错误".to_string())?;
            // 号照这一支的表接着编（2.0.3）：先存过的那一条不算（整条重写）
            let mut turn = super::numbers::Turn::load(c, &g.conv, *message)?;
            // 请来的角色先存（排在这一回的回答前面）
            let mut done = g.guests_saved.lock().map_err(|_| "内部错误".to_string())?;
            guest::save(c, &g.conv, &g.author, &o.guests[(*done).min(o.guests.len())..], &mut turn, &now)?;
            let cites = turn.cites(c, &o.text)?;
            let mut body = reply_body(
                &o,
                &g.label,
                g.kb.as_ref().map(|(u, n)| (u.as_str(), n.as_str())),
                &cites,
            );
            if let Some(r) = &undo {
                body["undo"] = json!(r);
            }
            let id = save_reply(c, &g.conv, &g.author, *message, &body, &now)?;
            store::pending_put(c, &g.conv, &store::Pending { message: id, call_id: gate.call_id.into(), card, results }, &now)?;
            tx.commit()?;
            // 提交成了才记：没存成的角色下回（`save_answer`）还要存
            *done = o.guests.len();
            *message = Some(id);
            Ok((store::position_of(c, id)?, *done))
        })?;
        // 界面：这一回接着写进存下的那条，对话刷新以后不再单画它和先存的角色（库的锁外面拿 view 的锁）
        if let Ok(mut v) = g.view.lock() {
            v.into = Some(at);
            v.guests_saved = saved;
        }
        Ok(())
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

    /// Word 正开着 `open` 这份时的 Word 写工具（`super::opened`）：先预览出改动卡，站主勾了、Word 里关了这份才真写。
    /// 问不了站主的（后台的活）不写；卡出来以后这份被存过的，重新预览、重新出卡
    fn engine_shown(&self, caller: &crate::engines::Caller, f: &crate::project::read::Files, name: &str, input: &Value, vision: bool, open: &std::path::Path) -> Result<crate::engines::Said, String> {
        use super::opened;
        let stop = || self.cancel.load(Ordering::SeqCst);
        let confirm = |card: &AskCard| self.confirm(card);
        let label = open.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let no = || format!("{label} 在 Word 里开着，站主没要这次的修改，文件没改。别换个法子再改，要改先问清楚他要什么。");
        let Some(g) = &self.gate else { return Err(format!("{label} 在 Word 里开着，改之前要给站主看，这里问不了站主，没改。")) };
        let mut look = input.clone();
        look["check_only"] = json!(true);
        loop {
            let was = std::fs::read(open).ok();
            let seen = caller.call(name, &look, vision, &stop, &confirm)?;
            let mut card = opened::card(name, &label, &seen.data, &seen.text);
            loop {
                let a = g.decide(&card, self.cancel).ok_or_else(no)?;
                let checked: Vec<String> = if a.skipped { Vec::new() } else { card.changes.iter().filter(|c| a.checked.contains(&c.id)).map(|c| c.id.clone()).collect() };
                let real = opened::narrow(&card, input, &checked).ok_or_else(no)?;
                // Word 里还开着：先不写，等站主关了再点
                if opened::open_in_word(open) {
                    card.title = opened::CLOSE_FIRST.into();
                    continue;
                }
                // 卡出来以后这份被存过：照现在的样子重新预览
                if std::fs::read(open).ok() != was {
                    break;
                }
                let mut said = caller.call(name, &real, vision, &stop, &confirm)?;
                let placed = crate::project::write::place(f, &said.outputs, said.source.as_deref(), said.save_as.as_deref(), &|| self.before_change())?;
                said.text = format!("{}\n{}\n\n{placed}", opened::said_of(&card, &checked), said.text.trim_end());
                said.outputs.clear();
                return Ok(said);
            }
        }
    }

    /// 改文件之前拍「之前」的快照
    fn before_change(&self) {
        if let Some(u) = &self.undo {
            u.ensure();
        }
    }
}

impl Env for ChatEnv<'_> {
    fn change_plan(&self, tool: &str, input: &Value) -> Result<harness::perms::Plan, String> {
        self.doing(|d| super::changes::plan(d, tool, input))
    }

    fn change_apply(&self, plan: &harness::perms::Plan, checked: &[String]) -> Result<harness::perms::Applied, String> {
        self.doing(|d| super::changes::apply(d, plan, checked))
    }

    fn spend_ok(&self, card: &AskCard) -> bool {
        self.confirm(card)
    }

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

    /// 请一个角色（2.0.0 第 12 期）：按名字找，在答的这个请不了自己；用它自己角色的预设（第 15 期：不看这段对话换过的），
    /// 看这段对话写成的文字
    fn guest(&self, role: &str) -> Result<harness::tools::Guest, String> {
        let (Some(me), Some(make)) = (&self.conversation, &self.make_guest) else { return Err("这里请不了别的角色。".into()) };
        let author = self.gate.as_ref().map(|g| g.author.clone()).unwrap_or_default();
        let (role, asker, context) = self.state.with_db(|c| {
            let conv = store::get(c, me)?;
            let asker = guest::asker(c, &conv.role, &author)?;
            Ok((guest::find(c, role, &asker.uid)?, asker.name, guest::context(c, &conv)?))
        })?;
        let (model, effort) = make(role.model.trim())?;
        Ok(harness::tools::Guest { role, model, effort, context, asker })
    }

    fn plugins_off(&self) -> Vec<String> {
        crate::plugins::off(self.state)
    }

    /// 关掉的插件带的技能读不到（这一回开头之后才关的也一样）
    fn skill(&self, name: &str) -> Result<String, String> {
        let name = name.trim().trim_start_matches('/');
        let off = self.plugins_off();
        let usable: Vec<&crate::plugins::Skill> = self.skills.iter().filter(|s| crate::plugins::skill_on(s, &off)).collect();
        usable.iter().find(|s| s.name == name).map(|s| crate::plugins::render(s)).ok_or_else(|| format!("没有叫 {name} 的技能。能用的有：{}", usable.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("、")))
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
        if self.project.is_none() {
            return Err("这段对话不在项目里，没有改动可审：要核一份草稿就写 draft。".into());
        }
        self.undo.as_ref().map(|u| u.diff()).ok_or_else(|| "这台机器上 git 用不了，拿不到这一回的改动。".into())
    }

    fn project_layer(&self) -> Option<String> {
        self.layer.clone()
    }

    fn crew(&self) -> Option<harness::tools::Crew<'_>> {
        self.crew.as_ref().map(|c| harness::tools::Crew { worker: (c.worker.as_ref(), c.worker_effort), review: (c.review.as_ref(), c.review_effort), find: (c.find.as_ref(), c.find_effort) })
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
        // Word 正开着的那份（规则 4）：先给站主看改动卡，点头才写（`super::opened`）
        let word = caller.catalog.get(name).is_some_and(|t| t.engine == "word");
        let preview = input.get("check_only").and_then(Value::as_bool) == Some(true);
        if let Some(f) = self.files.as_deref().filter(|_| writes && word && !preview) {
            let source = input.get("file").and_then(Value::as_str).and_then(|id| (caller.resolve)(id.trim()).ok());
            let save_as = input.get(crate::engines::SAVE_AS).and_then(Value::as_str);
            if let Some(open) = super::opened::target(f, source.as_deref(), save_as).filter(|p| super::opened::open_in_word(p)) {
                return self.engine_shown(caller, f, name, input, vision, &open);
            }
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

    /// 花钱要先问站主的（Tavily 超门槛、算不出价）：给站主一张花钱的卡，允许了再搜这一次（2.0.0 第 13 期）
    fn web_search(&self, query: &str, limit: usize) -> Result<(String, usize), String> {
        match self.web_search_quiet(query, limit) {
            Err(e) if crate::web::asks_first(&e) && self.gate.is_some() => {
                let card = AskCard::spend("花钱", &format!("搜「{}」要先问你", query.trim().chars().take(30).collect::<String>()), &e);
                if !self.confirm(&card) {
                    return Err("站主没答应这一次搜索，没有搜、没花钱。".into());
                }
                // 放行只给这一次调用（不经过共用的开关）
                let f = crate::web::search_approved(self.web(), query, limit, self.cancel)?;
                Ok((f.text, f.hits))
            }
            r => r,
        }
    }

    fn web_search_quiet(&self, query: &str, limit: usize) -> Result<(String, usize), String> {
        let f = crate::web::search(self.web(), query, limit, self.cancel)?;
        Ok((f.text, f.hits))
    }

    fn evidence(&self) -> Result<String, String> {
        let uid = self.conversation.as_deref().ok_or("这里拿不到这段对话的证据账。")?;
        self.state.with_db(|c| super::evidence::quotes(c, uid, super::evidence::QUOTES_CHARS))
    }

    fn report_write(&self, input: &Value, seen: &crate::report::Seen) -> Result<crate::report::Saved, String> {
        let uid = self.conversation.as_deref().ok_or("这里写不了报告。")?;
        let now = crate::text::now_iso();
        // 种进知识库那一步照权限另走（`harness::perms::plant_report`）
        self.state.with_db(|c| {
            let trust = crate::report::commands::trust_in(c);
            crate::report::save(c, uid, input, seen, &trust, &now)
        })
    }

    fn report_read(&self, report: Option<&str>) -> Result<String, String> {
        let uid = self.conversation.as_deref().ok_or("这里读不了报告。")?;
        self.state.with_db(|c| crate::report::read(c, uid, report))
    }

    fn report_draft(&self, report: &str) -> Result<String, String> {
        let uid = self.conversation.as_deref().ok_or("这里拿不到报告。")?;
        self.state.with_db(|c| crate::report::draft(c, uid, report))
    }

    fn report(&self) -> Option<crate::report::Card> {
        let uid = self.conversation.as_deref()?;
        self.state.with_db(|c| crate::report::card_of(c, uid)).ok().flatten()
    }

    fn trust(&self) -> research_engine::trust::TrustTable {
        self.state.with_db(|c| Ok(crate::report::commands::trust_in(c))).unwrap_or_default()
    }

    fn saved_calcs(&self) -> crate::report::Calcs {
        let Some(uid) = self.conversation.as_deref() else { return Default::default() };
        self.state.with_db(|c| crate::report::saved_calcs(c, uid)).unwrap_or_default()
    }

    fn background(&self, ask: &crate::harness::crew::TaskAsk) -> Result<String, String> {
        match &self.spawn {
            Some(s) => s(ask),
            None => Err("这里派不了后台的活：在这一回里做（不写 background）。".into()),
        }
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
pub(super) fn web_kit(app: &AppHandle, provider: Provider, conversation: &str) -> crate::web::Web {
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
        prices: crate::gateway::meter::prices(&state),
        conversation: Some(conversation),
        seen: state.with_db(|c| crate::web::seen_texts(c, conversation)).unwrap_or_default(),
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
