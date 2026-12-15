//! App 里的工具环境（2.0.0 第 13 期从 `run` 拆出来）：Agent 的工具碰到的外面——数据库、本机模型、联网、项目、
//! ASK 卡的闸门。不碰 Tauri 的部分 App 和真实验收共用；造引擎工具、联网工具的几个要 `AppHandle`。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use crate::AppHandle;
use tauri::Manager;

use super::run::{ATTACH, LiveView, Signal, Slot, held, reply_body, save_reply};
use super::{refs, store};
use crate::AppState;
use crate::gateway::keys;
use crate::harness::ask::{Answer, Gate, Reply};
use crate::harness::tools::{Env, KbFound, KbRead, LibHit, Toolbox, WebAsk, WebRead, WebSearchAsk, WebSearchOut};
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

/// Agent 的工具碰到的外面：数据库、本机模型、联网（不碰 Tauri：App 和真实验收共用这一套）
pub struct ChatEnv<'a> {
    pub state: &'a AppState,
    /// 这段对话的编号（工具取对话上下文用）
    pub conversation: Option<String>,
    pub cancel: &'a AtomicBool,
    /// 检索时发现缺向量：在后台补
    pub backfill: Box<dyn Fn() + Send + Sync + 'a>,
    /// 联网工具第一次用到时才造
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
    /// 这一回的快照（项目里的对话、机器上 git 能用才有；2.0.0 第 6 期）
    pub undo: Option<crate::project::undo::Recorder>,
    /// 这个项目的笔（2.0.0 第 7 期）：第一次改文件时拿，这一回结束放下
    pub pen: Mutex<Option<crate::project::workers::Pen>>,
    /// 这段对话的标题（别的对话等笔时写在状态行上）
    pub title: String,
}

/// App 里的闸门：卡片给界面（`LiveView::ask`）、存进库，等站主
pub struct ChatGate<'a> {
    pub conv: String,
    pub view: Arc<Mutex<LiveView>>,
    pub signal: Slot,
    /// 这一回存成的那条消息（接着开的一回一开始就有）
    pub message: Mutex<Option<i64>>,
    pub label: String,
    pub toolbox: &'a Toolbox,
}

impl ChatGate<'_> {
    /// 等站主：`Some(回答)`，或者没在等了（点停、没回答直接说了别的）
    ///
    /// 卡进门先清掉槽里剩的（上一张卡迟到的回答不能算到这一张头上）；挂卡、取回答、收卡都在 `view` 的锁里，
    /// `Runs::signal` 也先拿这把锁：回答要么交给它冲着的那张卡，要么不交
    pub(crate) fn wait(&self, card: &AskCard, cancel: &AtomicBool) -> Option<Signal> {
        wait_card(&self.view, &self.signal, card, cancel)
    }

    /// Pith 自己出的确认卡（花钱、Word 开着的那份的改动、撤销冲突）不存库，只在这一回里等。站主没答、直接说了别的：
    /// 这一回跟着停（不然它当成「不要」接着往下做，站主的新一句却在等它收尾）
    pub(crate) fn decide(&self, card: &AskCard, cancel: &AtomicBool) -> Option<Answer> {
        decide_card(&self.view, &self.signal, card, cancel)
    }
}

fn wait_card(view: &Arc<Mutex<LiveView>>, signal: &Slot, card: &AskCard, cancel: &AtomicBool) -> Option<Signal> {
    let mut card = card.clone();
    card.stamp();
    {
        let mut v = held(view);
        *held(signal) = None;
        v.ask = Some(card);
    }
    loop {
        {
            let mut v = held(view);
            let got = held(signal).take();
            if got.is_some() || cancel.load(Ordering::SeqCst) {
                v.ask = None;
                return got;
            }
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}

fn decide_card(view: &Arc<Mutex<LiveView>>, signal: &Slot, card: &AskCard, cancel: &AtomicBool) -> Option<Answer> {
    match wait_card(view, signal, card, cancel) {
        Some(Signal::Answer(a)) => Some(a),
        Some(Signal::Retire) => {
            cancel.store(true, Ordering::SeqCst);
            None
        }
        None => None,
    }
}

impl ChatEnv<'_> {
    fn web(&self) -> &crate::web::Web {
        self.web.get_or_init(|| (self.make_web)())
    }

    /// 写的工具在 App 里怎么做（2.0.0 第 14 期）：交给 `super::changes`
    fn doing<T>(&self, f: impl FnOnce(&super::changes::Doer) -> T) -> T {
        let d = super::changes::Doer {
            state: self.state,
            conversation: self.conversation.as_deref(),
            cancel: self.cancel,
        };
        f(&d)
    }
}

/// App 里造引擎工具：文件只放行文献库里的 PDF 和知识库里存进来的本机文件；Mathpix 的密钥真要识别时才读；
/// 模拟时不给花钱的工具，开关和调用日志放在数据目录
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
    let meter = real.then(|| crate::gateway::port_meter::Meter::new(&state.paths.root, crate::agent::budget(&state)));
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
        let at = self.state.with_db(|c| {
            // 消息和卡一起存：只存下一半（有消息没卡）的话，站主看到一张答不了的卡
            let tx = crate::common::Tx::begin(c)?;
            let mut message = g.message.lock().map_err(|_| "内部错误".to_string())?;
            // 号照这一支的表接着编（2.0.3）：先存过的那一条不算（整条重写）
            let mut turn = super::numbers::Turn::load(c, &g.conv, *message)?;
            let cites = turn.cites(c, &o.text)?;
            let mut body = reply_body(
                &o,
                &g.label,
                &cites,
            );
            if let Some(r) = &undo {
                body["undo"] = json!(r);
            }
            let id = save_reply(c, &g.conv, store::ASSISTANT, *message, &body, &now)?;
            store::pending_put(c, &g.conv, &store::Pending { message: id, call_id: gate.call_id.into(), card, results }, &now)?;
            tx.commit()?;
            *message = Some(id);
            store::position_of(c, id)
        })?;
        // 界面：这一回接着写进存下的那条，对话刷新以后不再单画它（库的锁外面拿 view 的锁）
        if let Ok(mut v) = g.view.lock() {
            v.into = Some(at);
        }
        Ok(())
    }

    /// 引擎说要先问的花钱：一张「允许 / 不要」的卡，只在这一回里等（不存：点停、关了 App 就当「不要」）
    fn confirm(&self, card: &AskCard) -> bool {
        let Some(g) = &self.gate else { return false };
        g.decide(card, self.cancel).is_some_and(|a| harness::ask::allowed(&a))
    }

    /// Pith 自己要先问的（撤销冲突）：同样只在这一回里等，交回点的那一项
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

    /// `read_notebook`、撤销（`project::act`）；撤销要问站主的弹卡（`choose`）
    fn act(&self, name: &str, input: &Value, vision: bool, files: &crate::project::read::Files) -> Result<crate::project::act::Said, String> {
        let p = self.project.as_ref().ok_or("这段对话不在项目里。")?;
        let conv = self.conversation.as_deref().ok_or("这段对话不在项目里。")?;
        if name == "undo_round" {
            self.hold()?;
        }
        let none = crate::project::undo::Recorder::new(&self.state.paths.root, &p.uid, Vec::new());
        let last = || self.state.with_db(|c| store::last_round(c, conv));
        let mark = |id: i64| self.state.with_db(|c| store::mark_undone(c, id, &crate::text::now_iso()));
        let choose = |card: &AskCard| self.choose(card);
        let act = crate::project::act::Act {
            files,
            data: &self.state.paths.root,
            recorder: self.undo.as_ref().unwrap_or(&none),
            choose: &choose,
            images: &self.state.paths.chat_images,
            last_round: &last,
            mark_undone: &mark,
        };
        crate::project::act::call(&act, name, input, vision)
    }

    /// Word 正开着 `open` 这份时的 Word 写工具（`super::opened`）：先预览出改动卡，站主勾了、Word 里关了这份才真写。
    /// 问不了站主的不写；卡出来以后这份被存过的，重新预览、重新出卡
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
                said.text = format!("{}\n{}\n\n{}", opened::said_of(&card, &checked), said.text.trim_end(), self.noted(placed));
                said.outputs.clear();
                return Ok(said);
            }
        }
    }

    /// 拍快照时出的状况（哪个文件夹没拍成、哪些嵌套仓库不在快照里）接在写进项目的那句后面，只说一次
    fn noted(&self, placed: String) -> String {
        let notes = self.undo.as_ref().map(|u| u.take_notes()).unwrap_or_default();
        if notes.is_empty() { placed } else { format!("{placed}\n（快照：{}）", notes.join("")) }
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

    /// `@` 点名的以前的对话：只认这段对话上点名过的（`refs::read` 先查）
    fn conversation_read(&self, uid: &str) -> Result<(String, String), String> {
        let Some(me) = &self.conversation else { return Err("这里读不了以前的对话。".into()) };
        self.state.with_db(|c| refs::read(c, &store::get(c, me)?, uid))
    }

    /// 关掉的插件带的技能读不到（这一回开头之后才关的也一样）
    fn skill(&self, name: &str) -> Result<String, String> {
        let name = name.trim().trim_start_matches('/');
        let off = crate::plugins::off(self.state);
        let usable: Vec<&crate::plugins::Skill> = self.skills.iter().filter(|s| crate::plugins::skill_on(s, &off)).collect();
        usable.iter().find(|s| s.name == name).map(|s| crate::plugins::render(s)).ok_or_else(|| format!("没有叫 {name} 的技能。能用的有：{}", usable.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("、")))
    }

    /// 项目里的工具：读的几个不碰库；撤销、`read_notebook` 走 `project::act`
    fn project(
        &self,
        name: &str,
        input: &Value,
        vision: bool,
    ) -> Result<crate::project::act::Said, String> {
        use crate::project::act::Said;
        let p = self.project.as_ref().ok_or("这段对话不在项目里。")?;
        let f = self.files.as_deref().ok_or_else(|| format!("项目「{}」的主文件夹 {} 不在了。", p.name, p.root))?;
        if crate::project::act::NAMES.contains(&name) {
            return self.act(name, input, vision, f);
        }
        match name {
            "propose_skill" => crate::project::skills::propose(&f.root, &self.state.studio().skills(), input),
            _ => crate::project::read::call(f, name, input).map(|text| Said {
                text,
                card: None,
                ..Default::default()
            }),
        }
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
            crate::project::init::target(c, &crate::project::fence(c, data), &crate::project::default_home(c, data), req)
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
            let made = crate::project::init::create(c, &crate::project::fence(c, data), &home, &crate::project::init::Templates::builtin(), req, &crate::text::now_iso())?;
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
                said.text = format!("{}\n\n{}", said.text.trim_end(), self.noted(placed));
            }
            said.outputs.clear();
        }
        Ok(said)
    }

    fn kb_search(&self, query: &str, limit: usize, vision: bool) -> Result<KbFound, String> {
        let mut f = kb_search_in(self.state, &self.state.local, query, limit, || (self.backfill)())?;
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
                Ok(f.pictures.iter().take(room).filter_map(|p| crate::kb::images::for_model(c, &root, &dir, p, &if p.caption.is_empty() { "原文中的图".to_string() } else { format!("原文中的图：{}", p.caption) })).collect())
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

    fn saved_calcs(&self) -> crate::chat::calcs::Calcs {
        let Some(uid) = self.conversation.as_deref() else { return Default::default() };
        self.state.with_db(|c| crate::chat::calcs::saved_calcs(c, uid)).unwrap_or_default()
    }

    fn web_search(&self, ask: &WebSearchAsk) -> Result<WebSearchOut, String> {
        let out = crate::web::search::search(self.web(), self.state, ask, self.conversation.as_deref(), self.cancel)?;
        if out.page.is_some() {
            (self.backfill)();
        }
        Ok(out)
    }

    fn web_fetch(&self, ask: &WebAsk) -> Result<WebRead, String> {
        let web = self.web();
        // 接着读：就是那一页（搜索快照不能接着读，直接提示传结果里的网址）；要重抓（fresh）就重抓，再在新的一版里找同一段
        let (page, from) = match ask.from {
            Some(b) if !ask.fresh => (self.state.with_db(|c| crate::web::block_page_for_fetch(c, b))?, Some(b)),
            _ => {
                let how = crate::web::FetchArgs { fresh: ask.fresh, render: ask.render };
                let id = crate::web::fetch(web, self.state, &ask.url, self.conversation.as_deref(), how, self.cancel)?;
                (self.backfill)();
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
        crate::web::find(self.web(), self.state, url, query, under, max_hits, self.conversation.as_deref(), self.cancel)
    }

    fn format_tool(&self, name: &str, input: &Value) -> Result<String, String> {
        use crate::format::tools::{self, InferredConfirm, PathCtx, ToolErr};
        let studio = self.state.studio();
        let original = |path: std::path::PathBuf, roots: &[std::path::PathBuf]| {
            tools::resolve_original(&studio, path, roots)
        };
        let resolve = |raw: &str| -> Result<(std::path::PathBuf, Option<String>), ToolErr> {
            let s = raw.trim();
            if s.is_empty() || s.contains('\0') {
                return Err(ToolErr::Invalid("文件路径不能为空。".into()));
            }
            if let Some(n) = s.strip_prefix("FILE-").or_else(|| s.strip_prefix("file-"))
                && let Ok(n) = n.trim().parse::<i64>()
                && n > 0
            {
                let p = self.state.with_db(|c| crate::kb::files::tool_file(c, &self.state.paths.root, n)).map_err(ToolErr::Rejected)?;
                return original(p, &[studio.sources(), studio.library()]);
            }
            if let Some(n) = s.strip_prefix("PDF-").or_else(|| s.strip_prefix("pdf-"))
                && let Ok(n) = n.trim().parse::<i64>()
                && n > 0
            {
                let p = self.state.with_db(|c| crate::pdf::tools::library_pdf(c, &self.state.paths, n)).map_err(ToolErr::Rejected)?;
                return original(p, &[studio.library()]);
            }
            if let Some(f) = self.files.as_deref()
                && let Ok(real) = f.resolve(s)
            {
                if real.is_dir() {
                    return Err(ToolErr::Invalid(format!("{s} 是文件夹，不是文件。")));
                }
                return Ok((real.clone(), studio.rel(&real)));
            }
            let expanded = if let Some(rest) = s.strip_prefix("~/") {
                crate::project::home().join(rest)
            } else {
                std::path::PathBuf::from(s)
            };
            let rel = if expanded.is_absolute() {
                studio.rel(&expanded)
            } else {
                Some(s.to_string())
            };
            if let Some(rel) = rel
                && studio.abs(&rel).is_some()
                && let Ok(Some((path, meta))) = crate::studio_index::current(&studio, &rel)
                && meta.is_file()
            {
                return Ok((path, Some(rel)));
            }
            Err(ToolErr::Rejected(format!("找不到 {s}，或路径不在允许范围内（支持 FILE-n、PDF-n、项目文件或 Studio 里的文件）。")))
        };
        let check_write = |path: &std::path::Path| {
            if let Some(files) = self.files.as_deref() {
                // 项目挂载的文件夹以项目写权限为准，哪怕也在 Studio 内。
                let parent = path.parent().unwrap_or(path);
                let real = parent.canonicalize().unwrap_or_else(|_| parent.to_path_buf());
                if files.inside(&real) {
                    files.resolve_write(&path.to_string_lossy()).map_err(ToolErr::Rejected)?;
                    self.before_change();
                }
            }
            Ok(())
        };
        let ctx = PathCtx { studio: &studio, data_dir: &self.state.paths.root, resolve: &resolve, studio_only: false, check_write: &check_write };
        let res = match name {
            "format_spec" => {
                let confirm_card = |card: &AskCard| -> Option<Vec<String>> {
                    let g = self.gate.as_ref()?;
                    // 仅在本轮等待。重启或中止都视为取消，保存还未开始。
                    let a = g.decide(card, self.cancel)?;
                    if a.skipped { None } else { Some(a.checked) }
                };
                tools::spec(input, &ctx, InferredConfirm::Card(&confirm_card))
            }
            "format_plan" => tools::plan(input, &ctx),
            "format_apply" => tools::apply_plan(input, &ctx),
            _ => return Err(format!("没有叫 {name} 的工具。")),
        };
        res.map(|o| o.text).map_err(|e| e.to_string())
    }
}

/// App 里交给 engine-web 的密钥：parallel / qianfan / openalex / deepseek，走 `gateway::keys`，不给 tavily
struct AppKeys(AppHandle);

impl AppKeys {
    fn key(name: &str) -> Option<crate::agent::secret::ApiKey> {
        use crate::agent::secret::ApiKey;
        ApiKey::WEB.into_iter().chain([ApiKey::Deepseek]).find(|k| k.service() == name)
    }
}

impl crate::web::KeyStore for AppKeys {
    fn has(&self, name: &str) -> bool {
        let Some(which) = Self::key(name) else { return false };
        // 文件模式（`PITH_API_KEY_FILE`）下 `known_present` 恒为 true，直接查文件里有没有这一把
        if keys::secret(&self.0, which).place() == crate::agent::secret::Place::File {
            keys::secret(&self.0, which).load_cached().is_some()
        } else {
            keys::present(&self.0, which)
        }
    }

    fn load(&self, name: &str) -> Result<Option<engine_web::engine_core::call::Zeroizing<String>>, String> {
        let Some(which) = Self::key(name) else { return Ok(None) };
        if !self.has(name) {
            return Ok(None);
        }
        // 保留钥匙串被拒等错误，不当成「没填密钥」
        match keys::secret(&self.0, which).load() {
            Ok(Some(k)) if !k.trim().is_empty() => Ok(Some(engine_web::engine_core::call::Zeroizing::new(k))),
            Ok(_) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// App 里造联网工具：这段对话里出现过的网址从库里重新记；真接口模式下交给引擎 `AppKeys` 和花钱确认卡
pub(super) fn web_kit(app: &AppHandle, conversation: &str, view: Arc<Mutex<LiveView>>, signal: Slot) -> crate::web::Web {
    let state: tauri::State<AppState> = app.state();
    let approve: crate::web::ApproveFn = Arc::new(move |what, _usd, why, cancel| {
        let card = AskCard::spend("花钱", what, why);
        decide_card(&view, &signal, &card, cancel).is_some_and(|a| harness::ask::allowed(&a))
    });
    crate::web::kit(&crate::web::Setup {
        root: &state.paths.root,
        real: crate::agent::use_real_model(),
        conversation: Some(conversation),
        seen: state.with_db(|c| crate::web::seen_texts(c, conversation)).unwrap_or_default(),
        keys: Some(Arc::new(AppKeys(app.clone()))),
        approve: Some(approve),
    })
}

/// 在知识库里找（不碰 Tauri，测试直接调）。搜索词空着：列出有哪些材料。缺向量时 `backfill` 在后台补
pub fn kb_search_in(db: &impl crate::kb::Db, local: &crate::local::LocalModels, query: &str, limit: usize, backfill: impl FnOnce()) -> Result<KbFound, String> {
    if query.trim().is_empty() {
        let text = db.with(crate::kb::retrieve::list_materials)?;
        return Ok(KbFound { text, hits: 0, semantic: false, ..Default::default() });
    }
    let f = crate::kb::retrieve::search(db, local, query, limit)?;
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
