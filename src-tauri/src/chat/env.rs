//! App 里的工具环境（2.0.0 第 13 期从 `run` 拆出来）：Agent 的工具碰到的外面——数据库、本机模型、联网、项目、
//! ASK 卡的闸门。不碰 Tauri 的部分 App 和真实验收共用；造引擎工具、联网工具的几个要 `AppHandle`。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use crate::AppHandle;
use tauri::Manager;

use super::run::{LiveView, Signal, Slot, held, reply_body, save_reply};
use super::{refs, store};
use crate::AppState;
use crate::gateway::keys;
use crate::harness::ask::{Answer, Gate, Reply};
use crate::harness::tools::{Env, LibHit, Toolbox};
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

/// 接着答的一回（ASK 卡、确认卡之后）：这条回答已经记下的改草稿行（稿名 → 日志条目），
/// 后面接着改同一份稿并进原来那一条（`decks::Who::merge` 按日志编号认，稿中途改了名也并得上；
/// 草稿被别家改过时 `draft::write` 照旧另起一条）
pub(crate) fn deck_entries_of(old: Option<&Value>) -> std::collections::HashMap<String, String> {
    old.and_then(|o| o["changes"].as_array()).into_iter().flatten()
        .filter(|row| row["tool"] == "deck_draft" && row["undone"] != true)
        .filter_map(|row| Some((row["undo"]["deck"].as_str()?.to_string(), row["undo"]["entry"].as_str()?.to_string())))
        .collect()
}

/// Agent 的工具碰到的外面：数据库、本机模型、联网（不碰 Tauri：App 和真实验收共用这一套）
pub struct ChatEnv<'a> {
    pub state: &'a AppState,
    pub app: Option<&'a AppHandle>,
    /// 这段对话的编号（工具取对话上下文用）
    pub conversation: Option<String>,
    pub cancel: &'a AtomicBool,
    /// 检索时发现缺向量：在后台补
    pub backfill: Box<dyn Fn() + Send + Sync + 'a>,
    /// 联网工具第一次用到时才造
    pub make_web: Box<dyn Fn(bool) -> crate::web::Web + Send + Sync + 'a>,
    pub web: std::sync::OnceLock<crate::web::Web>,
    pub silent_web: std::sync::OnceLock<crate::web::Web>,
    /// 引擎工具（2.0.0 起走装好的 `engine`，`crate::engines`）第一次用到时才造
    pub make_engine: Box<dyn Fn() -> crate::engines::Caller<'a> + Send + Sync + 'a>,
    pub engine: std::sync::OnceLock<crate::engines::Caller<'a>>,
    /// 这段对话属于的项目（2.0.0），和它的文件夹（主文件夹不在了是 None）；这一回读过的文件记在 `files` 里
    pub project: Option<crate::project::store::Project>,
    pub files: Option<Arc<crate::project::read::Files>>,
    /// ASK 卡的闸门（App 里的对话才有；没有的问不了）
    pub gate: Option<ChatGate<'a>>,
    /// 这一回的快照（项目里的对话、机器上 git 能用才有；2.0.0 第 6 期）
    pub undo: Option<crate::project::undo::Recorder>,
    /// 这个项目的笔（2.0.0 第 7 期）：第一次改文件时拿，这一回结束放下
    pub pen: Mutex<Option<crate::project::workers::Pen>>,
    /// 同一回的并行子代理共用一支笔，项目文件仍逐次写回。
    pub file_write: Mutex<()>,
    pub deck_entries: Mutex<std::collections::HashMap<String, String>>,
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
    fn deck_target_in(&self, studio: &crate::Studio, name: &str, input: &Value) -> Result<Option<String>, String> {
        if name == "ppt_create" {
            return input.get("deck").map(|d| d.as_str().map(str::to_string)
                .ok_or("deck 要写稿名或草稿引用。".to_string())).transpose();
        }
        if !matches!(name, "ppt_edit" | "ppt_object" | "ppt_chart") { return Ok(None); }
        let Some(file) = input["file"].as_str().map(str::trim) else { return Ok(None); };
        let caller = self.engine.get_or_init(|| (self.make_engine)());
        let found = if file.starts_with("Decks/") {
            crate::decks::locate(studio, file, true)
        } else {
            let path = (caller.resolve)(file)?;
            crate::decks::locate(studio, &path.to_string_lossy(), true)
        };
        found.map(|l| l.map(|l| l.reference).map_err(|e| e.to_string())).transpose()
    }

    fn web(&self, interactive: bool) -> &crate::web::Web {
        let web = if interactive { &self.web } else { &self.silent_web };
        web.get_or_init(|| (self.make_web)(interactive))
    }

    /// 写的工具在 App 里怎么做（2.0.0 第 14 期）：交给 `super::changes`
    fn doing<T>(&self, f: impl FnOnce(&super::changes::Doer) -> T) -> T {
        let d = super::changes::Doer {
            state: self.state,
            conversation: self.conversation.as_deref(),
            caller: None,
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
pub(crate) fn item_pdfs(c: &rusqlite::Connection, item: i64) -> Result<Vec<String>, String> {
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
            let cites = turn.cites(c, &super::body::cite_text(&o))?;
            let kept = turn.kept();
            let mut body = reply_body(
                &o,
                &g.label,
                &cites,
                &kept,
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

    /// `read_notebook`、撤销（`project::act`）；撤销要问站主的弹卡（`choose`）。
    /// 普通对话（没有项目）只有撤销，撤的是写进 Studio 的那几行，项目文件那一半没有
    fn act(&self, name: &str, input: &Value, vision: bool, files: &crate::project::read::Files, interactive: bool) -> Result<crate::project::act::Said, String> {
        let conv = self.conversation.as_deref().ok_or(if self.project.is_some() { "这段对话不在项目里。" } else { "这里撤销不了。" })?;
        let _write = if name == "undo_round" {
            let write = held(&self.file_write);
            if self.cancel.load(Ordering::SeqCst) {
                return Err("已停止。".into());
            }
            self.hold()?;
            Some(write)
        } else { None };
        let none = crate::project::undo::Recorder::new(&self.state.paths.root, self.project.as_ref().map_or(conv, |p| p.uid.as_str()), Vec::new());
        let files_too = self.project.is_some();
        let last = || self.state.with_db(|c| store::last_step_of(c, conv, files_too));
        let mark = |id: i64| self.state.with_db(|c| store::mark_undone(c, id, &crate::text::now_iso()));
        let undo_change = |change: &str| super::perms::undo_change(self.state, conv, change);
        let choose = |card: &AskCard| self.choose(card);
        let act = crate::project::act::Act {
            files,
            data: &self.state.paths.root,
            recorder: self.undo.as_ref().unwrap_or(&none),
            choose: interactive.then_some(&choose),
            images: &self.state.paths.chat_images,
            last_step: &last,
            mark_undone: &mark,
            undo_change: &undo_change,
        };
        crate::project::act::call(&act, name, input, vision)
    }

    /// Word 正开着 `open` 这份时的 Word 写工具（`super::opened`）：先预览出改动卡，站主勾了、Word 里关了这份才真写。
    /// 问不了站主的不写；卡出来以后这份被存过的，重新预览、重新出卡
    fn engine_shown(&self, caller: &crate::engines::Caller, f: &crate::project::read::Files, name: &str, input: &Value, vision: bool, open: &std::path::Path) -> Result<crate::engines::Said, String> {
        use super::opened;
        let stop = || self.cancel.load(Ordering::SeqCst);
        let confirm = |card: &AskCard| self.confirm(card) && crate::engines::has(name);
        let label = open.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let no = || format!("{label} 在 Word 里开着，站主没要这次的修改，文件没改。别换个法子再改，要改先问清楚他要什么。");
        let Some(g) = &self.gate else { return Err(format!("{label} 在 Word 里开着，改之前要给站主看，这里问不了站主，没改。")) };
        let mut look = input.clone();
        look["check_only"] = json!(true);
        loop {
            let was = std::fs::read(open).ok();
            let seen = caller.call(name, &look, vision, &stop, Some(&confirm))?;
            let mut card = opened::card(name, &label, &seen.data, &seen.text);
            loop {
                let a = g.decide(&card, self.cancel).ok_or_else(no)?;
                let checked: Vec<String> = if a.skipped { Vec::new() } else { card.changes.iter().filter(|c| a.checked.contains(&c.id)).map(|c| c.id.clone()).collect() };
                let real = opened::narrow(&card, input, &checked).ok_or_else(no)?;
                if !crate::engines::has(name) {
                    return Err(harness::perms::disabled(name));
                }
                // Word 里还开着：先不写，等站主关了再点
                if opened::open_in_office(open) {
                    card.title = opened::CLOSE_FIRST.into();
                    // 再出的卡保住站主勾过的
                    card.checked = checked.clone();
                    continue;
                }
                // 卡出来以后这份被存过：照现在的样子重新预览
                if std::fs::read(open).ok() != was {
                    break;
                }
                let mut said = caller.call(name, &real, vision, &stop, Some(&confirm))?;
                attachment_kept(f, input, &said)?;
                // 站主刚在改动卡上点过头：只拍快照，不再问撤不撤得回
                let (placed, artifacts) = crate::project::write::place(f, &said.outputs, said.source.as_deref(), said.save_as.as_deref(), &|_| {
                    if !crate::engines::has(name) {
                        return Err(harness::perms::disabled(name));
                    }
                    self.studio_kept(f)?;
                    self.before_change();
                    Ok(())
                })?;
                said.text = format!("{}\n{}\n\n{}", opened::said_of(&card, &checked), said.text.trim_end(), self.noted(placed));
                said.artifacts = artifacts;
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

    /// 引擎写回项目之前（[`crate::project::write::place`]）：拍快照，再看这一回的快照盖不盖得住要换掉的那几份
    /// （被忽略的、没有 git 时没有记录器的盖不住）。盖不住就是撤不回的改动（规则 4）：子代理不写；
    /// 主对话照不能撤的写工具（`harness::perms`：只给 Ask）先出改动卡，站主勾了才写
    fn before_write(&self, f: &crate::project::read::Files, replaced: &[std::path::PathBuf], tool: &str, interactive: bool) -> Result<(), String> {
        self.studio_kept(f)?;
        self.before_change();
        let bare: Vec<String> = replaced.iter().filter(|p| !self.undo.as_ref().is_some_and(|u| u.covers(p))).map(|p| f.rel(p)).collect();
        if bare.is_empty() {
            return Ok(());
        }
        let names = bare.join("、");
        if !interactive {
            return Err(format!("{names} 不在快照里，这次改动撤不回来，要站主确认，子代理做不了；写进交回的建议，由主模型来问。文件没改。"));
        }
        let no = || format!("{names} 不在快照里，改了撤不回来，站主没要这次的修改，文件没改。别换个法子再改，要改先问清楚他要什么。");
        let Some(g) = &self.gate else { return Err(format!("{names} 不在快照里，改了撤不回来，这里问不了站主，没改。")) };
        let changes = bare
            .iter()
            .enumerate()
            .map(|(i, n)| harness::perms::ChangeItem { id: (i + 1).to_string(), target: n.clone(), field: "撤不回".into(), ..Default::default() })
            .collect();
        let card = AskCard { kind: harness::perms::CHANGE.into(), tool: tool.into(), title: format!("{} · 撤不回", crate::text::short(&bare[0], 24)), changes, whole: true, ..Default::default() };
        let a = g.decide(&card, self.cancel).ok_or_else(no)?;
        if a.skipped || a.checked.is_empty() {
            return Err(no());
        }
        if !crate::engines::has(tool) {
            return Err(harness::perms::disabled(tool));
        }
        self.studio_kept(f)
    }

    /// 项目写回提交前：Studio 还是这一回开始时那一个（项目的边界、封着的 `Decks/` 都按它判过）
    fn studio_kept(&self, f: &crate::project::read::Files) -> Result<(), String> {
        match &f.studio {
            Some(s) if self.state.studio() != *s => Err("Studio 换了位置，重新来一次。".into()),
            _ => Ok(()),
        }
    }
}

/// 经 `ATT-n` 调的写工具没写 save_as、会换掉原件：原件在项目能改的地方就退回（附件只读），说清它在项目里的路径。
/// 原件在项目外的照旧另存进主文件夹（`project::write::place`）
pub(crate) fn attachment_kept(f: &crate::project::read::Files, input: &Value, said: &crate::engines::Said) -> Result<(), String> {
    let Some(id) = input.get("file").and_then(Value::as_str).map(str::trim).filter(|id| id.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("ATT-"))) else { return Ok(()) };
    let Some(src) = said.source.as_deref().filter(|_| said.save_as.is_none() && said.outputs.len() == 1) else { return Ok(()) };
    let ext = |p: &std::path::Path| p.extension().map(|e| e.to_string_lossy().to_lowercase());
    if src.is_file() && ext(src) == ext(std::path::Path::new(&said.outputs[0].filename))
        && f.resolve_write(&src.to_string_lossy()).is_ok_and(|p| p == src)
    {
        return Err(format!("{id} 只读；它是项目里的 `{}`，要改用这个路径。", f.rel(src)));
    }
    Ok(())
}

impl Env for ChatEnv<'_> {
    fn attachments(&self) -> (Vec<super::refs::Ref>, Vec<crate::gateway::images::Image>) {
        let Some(uid) = self.conversation.as_deref() else { return Default::default() };
        let Ok(conv) = self.state.with_db(|c| super::store::get(c, uid)) else { return Default::default() };
        let refs = super::refs::attachments(&conv.messages);
        if refs.is_empty() {
            return Default::default();
        }
        let from = conv.summaries.last().and_then(|s| conv.messages.iter().position(|m| m.id == s.upto_id)).map_or(0, |i| i + 1);
        let parts = conv.messages[from..].iter().flat_map(super::refs::of_message).filter_map(|r| {
            r.image.map(|image| crate::gateway::Part::Image { image })
        }).collect();
        let mut messages = [crate::gateway::Message { role: crate::gateway::Role::User, parts }];
        crate::gateway::images::hydrate(&mut messages, &self.state.paths.chat_images);
        crate::gateway::images::cap(&mut messages, crate::gateway::images::MAX_PER_REQUEST);
        let images = messages.into_iter().flat_map(|m| m.parts).filter_map(|p| {
            if let crate::gateway::Part::Image { image } = p { Some(image) } else { None }
        }).collect();
        (refs, images)
    }

    fn attachment_title(&self, id: &str) -> Option<String> {
        if !id.to_ascii_uppercase().starts_with("ATT-") { return None; }
        let uid = self.conversation.as_deref()?;
        let conv = self.state.with_db(|c| super::store::get(c, uid)).ok()?;
        super::refs::attachments(&conv.messages).into_iter().find(|r| r.uid.eq_ignore_ascii_case(id)).map(|r| r.title)
    }

    fn delegate_model(&self, slot: crate::gateway::presets::Slot) -> Result<Option<harness::delegate::Selected>, String> {
        let Some(app) = self.app else { return Ok(None) };
        crate::gateway::commands::delegate_model(app, self.state, slot)
    }

    fn change_plan(&self, tool: &str, input: &Value) -> Result<harness::perms::Plan, String> {
        if tool == "project_init" {
            let mut req: crate::project::init::Request = serde_json::from_value(input.clone()).map_err(crate::common::err)?;
            let target = self.state.with_db(|c| {
                let data = &self.state.paths.root;
                crate::project::init::target(c, &crate::project::fence(c, data), &crate::project::default_home(c, data), &req)
            })?;
            let path = target.root.to_string_lossy().into_owned();
            req.path = Some(path.clone());
            let title = if target.plain { "起项目" } else { "挂文件夹" };
            return Ok(harness::perms::Plan { tool: tool.into(), title: title.into(), items: vec![harness::perms::ChangeItem {
                id: "1".into(), target: req.name.clone(), field: title.into(), after: Some(path),
                op: serde_json::to_value(req).map_err(crate::common::err)?, ..Default::default()
            }], spend: None });
        }
        self.doing(|d| super::changes::plan(d, tool, input))
    }

    fn change_enabled(&self, tool: &str) -> Result<bool, String> {
        self.state.with_db(|c| super::perms::change_enabled(c, tool))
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

    /// 项目里的工具：读的几个不碰库；撤销、`read_notebook` 走 `project::act`
    fn project(
        &self,
        name: &str,
        input: &Value,
        vision: bool,
        interactive: bool,
    ) -> Result<crate::project::act::Said, String> {
        use crate::project::act::Said;
        if name == "undo_round" && self.project.is_none() {
            return self.act(name, input, vision, &crate::project::read::Files::new(Vec::new()), interactive);
        }
        let p = self.project.as_ref().ok_or("这段对话不在项目里。")?;
        let f = self.files.as_deref().ok_or_else(|| format!("项目「{}」的主文件夹 {} 不在了。", p.name, p.root))?;
        if crate::project::act::NAMES.contains(&name) {
            return self.act(name, input, vision, f, interactive);
        }
        crate::project::read::call(f, name, input).map(|text| Said { text, ..Default::default() })
    }

    /// 起项目（`project_init`）：这段对话从此属于它
    fn project_init(&self, req: &crate::project::init::Request) -> Result<String, String> {
        let conv = self.conversation.as_deref().ok_or("这里起不了项目。")?;
        let data = &self.state.paths.root;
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

    fn deck_source_name(&self, raw: &str) -> Option<String> {
        let caller = self.engine.get_or_init(|| (self.make_engine)());
        let path = (caller.resolve)(raw).ok()?;
        if self.state.studio().in_decks(&path) || !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx")) { return None; }
        path.file_name()?.to_str().map(str::to_string)
    }

    fn deck_target(&self, name: &str, input: &Value) -> Result<Option<String>, String> {
        self.deck_target_in(&self.state.studio(), name, input)
    }

    fn engine(&self, name: &str, input: &Value, vision: bool, interactive: bool, model: &str) -> Result<crate::engines::Said, String> {
        let stop = || self.cancel.load(std::sync::atomic::Ordering::SeqCst);
        let ask = |card: &AskCard| self.confirm(card) && crate::engines::has(name);
        let confirm: Option<&dyn Fn(&AskCard) -> bool> = interactive.then_some(&ask);
        let caller = self.engine.get_or_init(|| (self.make_engine)());
        // 出新文件的（2.0.0 第 6 期）：只在项目里，交回的文件写进项目（改之前拍快照）
        let writes = caller.catalog.get(name).is_some_and(|t| t.writes);
        if writes && self.files.is_none() && !crate::decks::WRITES.contains(&name) {
            return Err(format!("{name} 会出新文件，只在项目里的对话用。"));
        }
        let studio = writes.then(|| self.state.studio());
        if let Some(studio) = studio && let Some(reference) = self.deck_target_in(&studio, name, input)? {
            use crate::decks::{self, draft::Target, Who, Rejected};
            use harness::perms::{self, Undo, Level, Row, ChangeItem, Plan};
            if input.get(crate::engines::SAVE_AS).is_some() {
                return Err("受控演示草稿不能用 save_as，做完用 pith_deck_publish 交稿。".into());
            }
            let preview = input["check_only"] == true;
            let deck = if reference.starts_with("Decks/") && reference[6..].contains('/') {
                decks::split_ref(&reference).map_err(|e| e.to_string())?.0
            } else { decks::name_arg(&reference).map_err(|e| e.to_string())? };
            let level = perms::level_of(&super::perms::load(self.state), "deck_draft", Undo::Studio);
            if level == Level::Never { return Err("站主关了「改演示草稿」。".into()); }
            if !preview {
                match level {
                    Level::Ask if !interactive => return Err("改演示草稿要站主确认，子代理做不了；由主模型来问。".into()),
                    Level::Ask => {
                        let card = Plan { tool: "deck_draft".into(), title: format!("改草稿 · {deck}"),
                            items: vec![ChangeItem { id: "1".into(), target: deck.into(), field: "改草稿".into(), ..Default::default() }],
                            ..Default::default() }.card();
                        if !self.gate.as_ref().and_then(|g| g.decide(&card, self.cancel))
                            .is_some_and(|a| !a.skipped && a.checked.iter().any(|id| id == "1")) {
                            return Err("站主没要这次的改动，草稿没改。".into());
                        }
                        if !self.change_enabled("deck_draft")? { return Err(perms::disabled("deck_draft")); }
                    }
                    Level::Auto | Level::Never => {}
                }
            }
            let key = decks::normalized(deck);
            let merge: Vec<String> = held(&self.deck_entries).values().cloned().collect();
            if self.state.studio() != studio { return Err("Studio 换了位置，重新来一次。".into()); }
            let target = if name == "ppt_create" {
                Target::Create { deck: &reference, template: input["template"].as_str().unwrap_or("Pith 默认") }
            } else { Target::Edit { file: &reference } };
            let mut said = None;
            let drafted = crate::net::linked(self.cancel, |cancel| decks::draft::write(
                &self.state.paths.root, &studio, Who { client: "pith", model, merge: &merge },
                target, cancel, preview, |file| {
                    let mut out = caller.call_with_file(name, input, vision, &stop, confirm, file.map(|p| (reference.as_str(), p)))?;
                    let bytes = if preview || out.outputs.is_empty() { Vec::new() }
                        else if out.outputs.len() == 1 && out.outputs[0].filename.ends_with(".pptx") {
                            out.outputs.pop().unwrap().bytes
                        } else { return Err("引擎须交回一份 .pptx。".into()); };
                    out.outputs.clear();
                    out.source = None;
                    said = Some(out);
                    Ok(bytes)
                }));
            let drafted = match drafted {
                Ok(d) => d,
                Err(Rejected::NoOutput) if said.is_some() && preview => return Ok(said.unwrap()),
                Err(e) => return Err(e.to_string()),
            };
            let mut said = said.unwrap();
            let deck = decks::split_ref(&drafted.reference).map_err(|e| e.to_string())?.0;
            let base = drafted.base.map_or("无底稿".into(), |v| format!("底稿 v{v}"));
            said.text = said.text.replace(decks::ENGINE_SAVED, "");
            said.text.push_str(&format!("\n\n草稿引用：`{}`（{base}）。接着用这个引用读、改，做完用 pith_deck_publish 交稿。", drafted.reference));
            for note in drafted.notices { said.text.push_str(&format!("\n{note}")); }
            said.data["draft"] = json!(drafted.reference);
            if drafted.new_entry {
                said.change = Some(Row { id: drafted.entry.clone(), tool: "deck_draft".into(), summary: format!("改草稿 · {deck}"),
                    undoable: true, undo: json!({"kind":"studio","entry":drafted.entry,"deck":key}), ..Default::default() });
            }
            held(&self.deck_entries).insert(key, drafted.entry.clone());
            return Ok(said);
        }
        if writes && self.files.is_none() {
            return Err(if name == "ppt_create" { "写 deck（稿名）。" } else { "先用 pith_deck_publish（action: import）导入成新稿。" }.into());
        }
        // Word 正开着的那份（规则 4）：先给站主看改动卡，点头才写（`super::opened`）
        let word = caller.catalog.get(name).is_some_and(|t| t.engine == "word");
        let preview = input.get("check_only").and_then(Value::as_bool) == Some(true);
        let ppt = caller.catalog.get(name).is_some_and(|t| t.engine == "ppt");
        let target = self.files.as_deref().filter(|_| writes && (word || ppt) && !preview).and_then(|f| {
            let source = input.get("file").and_then(Value::as_str).and_then(|id| (caller.resolve)(id.trim()).ok());
            let save_as = input.get(crate::engines::SAVE_AS).and_then(Value::as_str);
            super::opened::target(f, source.as_deref(), save_as)
        });
        let open = target.as_ref().filter(|p| (!ppt || p.is_file()) && super::opened::open_in_office(p));
        if ppt && let Some(path) = open {
            return Err(super::opened::ppt_locked(path));
        }
        if open.is_some() && !interactive {
            return Err("这份文件在 Word 里开着，这一步要站主确认，子代理做不了；写进交回的建议，由主模型来问。".into());
        }
        let _write = if writes && !preview {
            let write = held(&self.file_write);
            if stop() {
                return Err("已停止。".into());
            }
            self.hold()?;
            Some(write)
        } else { None };
        if ppt && let Some(path) = target.as_ref().filter(|p| p.is_file() && super::opened::open_in_office(p)) {
            return Err(super::opened::ppt_locked(path));
        }
        if let (Some(f), Some(open)) = (self.files.as_deref(), open) {
            return self.engine_shown(caller, f, name, input, vision, open);
        }
        let mut said = caller.call(name, input, vision, &stop, confirm)?;
        if let Some(f) = self.files.as_deref().filter(|_| writes && !said.outputs.is_empty()) {
            attachment_kept(f, input, &said)?;
            let _write = if _write.is_none() {
                let write = held(&self.file_write);
                if stop() {
                    return Err("已停止。".into());
                }
                self.hold()?;
                Some(write)
            } else { None };
            let (placed, artifacts) = crate::project::write::place(
                f,
                &said.outputs,
                said.source.as_deref(),
                said.save_as.as_deref(),
                &|replaced| {
                    if ppt && let Some(path) = replaced.iter().find(|p| super::opened::open_in_office(p)) {
                        return Err(super::opened::ppt_locked(path));
                    }
                    self.before_write(f, replaced, name, interactive)?;
                    if ppt && let Some(path) = replaced.iter().find(|p| super::opened::open_in_office(p)) {
                        return Err(super::opened::ppt_locked(path));
                    }
                    Ok(())
                },
            )?;
            if !placed.is_empty() {
                said.text = format!("{}\n\n{}", said.text.trim_end(), self.noted(placed));
            }
            said.artifacts = artifacts;
            said.outputs.clear();
        }
        Ok(said)
    }

    fn saved_calcs(&self) -> crate::chat::calcs::Calcs {
        let Some(uid) = self.conversation.as_deref() else { return Default::default() };
        self.state.with_db(|c| crate::chat::calcs::saved_calcs(c, uid)).unwrap_or_default()
    }

    fn pith(&self, name: &str, input: &Value, interactive: bool, api_model: &str) -> Result<crate::pith_tools::Out, crate::pith_tools::ToolError> {
        self.pith_in(name, input, interactive, api_model, None)
    }

    fn format_plan_thesis(&self, plan: &str) -> Option<String> {
        crate::format::store::load_plan(&self.state.paths.root, plan).ok().map(|p| p.thesis_name).filter(|name| !name.trim().is_empty())
    }

    fn pith_images(&self, name: &str, data: &Value, interactive: bool) -> (Vec<crate::gateway::images::Image>, String) {
        match name {
            "pith_search" => self.page_images(data),
            "pith_web_fetch" => (web_images(self.web(interactive), self.state, data, self.cancel), String::new()),
            _ => (Vec::new(), String::new()),
        }
    }
}

impl ChatEnv<'_> {
    pub(crate) fn pith_in(
        &self, name: &str, input: &Value, interactive: bool, api_model: &str,
        map: Option<&crate::maps::ai::Scope<'_>>,
    ) -> Result<crate::pith_tools::Out, crate::pith_tools::ToolError> {
        let host = ChatHost { env: self, interactive, api_model };
        let ctx = crate::pith_tools::Ctx {
            state: self.state,
            client: crate::pith_tools::Client::pith(),
            origin: crate::pith_tools::Origin::Local,
            conversation: self.conversation.as_deref(),
            host: Some(&host),
            map,
        };
        crate::pith_tools::call(name, input, &ctx)
    }

    /// `pith_search` 命中的原文：出自文献库 PDF 的那几页的页图（站主 2026-11-29 定，1.3.2 放开到 8 张），
    /// 再加命中的段落旁边的图、命中的图片材料，合起来最多 `PAGE_IMAGES` 张
    fn page_images(&self, data: &Value) -> (Vec<crate::gateway::images::Image>, String) {
        let mut images = Vec::new();
        let mut notes = Vec::new();
        let pages: Vec<(i64, i64)> = data["pages"].as_array().into_iter().flatten().filter_map(|p| Some((p[0].as_i64()?, p[1].as_i64()?))).collect();
        // 程序自己画（不走 engine 命令）
        let paths = self.state.paths.clone();
        for (a, page) in pages.iter().take(PAGE_IMAGES) {
            let Ok(path) = self.state.with_db(|c| crate::pdf::tools::library_pdf(c, &paths, *a)) else { continue };
            if let Ok(image) = crate::pdf::tools::page_image(&path, *page, &crate::pdf::tools::file_id(*a), &paths.chat_images) {
                images.push(image);
            }
        }
        if !images.is_empty() {
            let shown = images.iter().map(|i: &crate::gateway::images::Image| i.label.as_str()).collect::<Vec<_>>().join("、");
            notes.push(format!("（附了 {shown} 的页图：段落在那一页上的样子，图表、公式看图。）"));
        }
        let pictures: Vec<crate::kb::images::Picture> = data["pictures"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some(crate::kb::images::Picture { kind: if p["kind"] == "web" { "web" } else { "kb" }, id: p["id"].as_i64()?, caption: p["caption"].as_str().unwrap_or_default().to_string() }))
            .collect();
        if !pictures.is_empty() && images.len() < PAGE_IMAGES {
            let room = PAGE_IMAGES - images.len();
            let (root, dir) = (self.state.paths.root.clone(), self.state.paths.chat_images.clone());
            let got: Vec<crate::gateway::images::Image> = self
                .state
                .with_db(|c| Ok(pictures.iter().take(room).filter_map(|p| crate::kb::images::for_model(c, &root, &dir, p, &if p.caption.is_empty() { "原文中的图".to_string() } else { format!("原文中的图：{}", p.caption) })).collect()))
                .unwrap_or_default();
            if !got.is_empty() {
                let shown = got.iter().map(|i| i.label.as_str()).collect::<Vec<_>>().join("、");
                notes.push(format!("（附了命中的段落旁边的图：{shown}。）"));
                images.extend(got);
            }
        }
        (images, notes.join("\n"))
    }

    /// 排版工具的文件：`FILE-3`、`PDF-12`、项目里的文件、Studio 里的
    fn format_path(&self, raw: &str) -> Result<(std::path::PathBuf, Option<String>), crate::format::tools::ToolErr> {
        use crate::format::tools::{self, ToolErr};
        let studio = self.state.studio();
        let original = |path: std::path::PathBuf, roots: &[std::path::PathBuf]| tools::resolve_original(&studio, path, roots);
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
        let expanded = if let Some(rest) = s.strip_prefix("~/") { crate::project::home().join(rest) } else { std::path::PathBuf::from(s) };
        let rel = if expanded.is_absolute() { studio.rel(&expanded) } else { Some(s.to_string()) };
        if let Some(rel) = rel
            && studio.abs(&rel).is_some()
            && let Ok(Some((path, meta))) = crate::studio_index::current(&studio, &rel)
            && meta.is_file()
        {
            return Ok((path, Some(rel)));
        }
        Err(ToolErr::Rejected(format!("找不到 {s}，或路径不在允许范围内（支持 FILE-n、PDF-n、项目文件或 Studio 里的文件）。")))
    }
}

/// 对话里调 Pith 自有工具时交给它的：这段对话的联网工具、停的标记、排版认的文件和确认卡
struct ChatHost<'a, 'b> {
    env: &'a ChatEnv<'b>,
    interactive: bool,
    api_model: &'a str,
}

impl crate::pith_tools::Host for ChatHost<'_, '_> {
    fn deck_file(&self, raw: &str) -> Result<std::path::PathBuf, String> {
        let caller = self.env.engine.get_or_init(|| (self.env.make_engine)());
        (caller.resolve)(raw)
    }
    fn api_model(&self) -> Option<&str> {
        Some(self.api_model)
    }

    fn web(&self) -> &crate::web::Web {
        self.env.web(self.interactive)
    }

    fn cancel(&self) -> &AtomicBool {
        self.env.cancel
    }

    fn backfill(&self) {
        (self.env.backfill)()
    }

    fn resolve(&self, raw: &str) -> Result<(std::path::PathBuf, Option<String>), crate::format::tools::ToolErr> {
        self.env.format_path(raw)
    }

    fn check_write(&self, path: &std::path::Path) -> Result<(), crate::format::tools::ToolErr> {
        if let Some(files) = self.env.files.as_deref() {
            // 项目挂载的文件夹以项目写权限为准，哪怕也在 Studio 内。
            let parent = path.parent().unwrap_or(path);
            let real = parent.canonicalize().unwrap_or_else(|_| parent.to_path_buf());
            if files.inside(&real) {
                files.resolve_write(&path.to_string_lossy()).map_err(crate::format::tools::ToolErr::Rejected)?;
                self.env.before_change();
            }
        }
        Ok(())
    }

    fn confirm(&self, card: &AskCard) -> Option<Vec<String>> {
        let g = self.env.gate.as_ref().filter(|_| self.interactive)?;
        // 仅在本轮等待。重启或中止都视为取消，保存还未开始。
        let a = g.decide(card, self.env.cancel)?;
        if a.skipped { None } else { Some(a.checked) }
    }
}

/// App 里交给 engine-web 的密钥：parallel / qianfan / openalex / deepseek / tavily，走 `gateway::keys`；Host 按工具限制 Tavily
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
pub(super) fn web_kit(app: &AppHandle, conversation: &str, gate: Option<(Arc<Mutex<LiveView>>, Slot)>) -> crate::web::Web {
    let state: tauri::State<AppState> = app.state();
    let approve = gate.map(|(view, signal)| -> crate::web::ApproveFn { Arc::new(move |what, _usd, why, cancel| {
        let card = AskCard::spend("花钱", what, why);
        decide_card(&view, &signal, &card, cancel).is_some_and(|a| harness::ask::allowed(&a))
    }) });
    crate::web::kit(&crate::web::Setup {
        root: &state.paths.root,
        real: crate::agent::use_real_model(),
        conversation: Some(conversation),
        seen: state.with_db(|c| crate::web::seen_texts(c, conversation)).unwrap_or_default(),
        keys: Some(Arc::new(AppKeys(app.clone()))),
        approve,
        any_url: false,
    })
}

/// 导图小窗的联网工具（3.4.0 第 6 期，`maps::ai`）：没有数据库对话（网址只在小窗里记），问不了站主
/// （过门槛的不调），花费记 `map_ai`（用量页「导图」，和小窗的模型算同一个 24 小时合计）
pub(crate) fn map_web_kit(app: &AppHandle, seen: Vec<String>) -> crate::web::Web {
    let state: tauri::State<AppState> = app.state();
    crate::web::kit(&crate::web::Setup {
        root: &state.paths.root,
        real: crate::agent::use_real_model(),
        conversation: None,
        seen,
        keys: Some(Arc::new(AppKeys(app.clone()))),
        approve: None,
        any_url: false,
    })
    .billed_as(crate::agent::usage::PURPOSE_MAP_AI)
}

/// 一次知识库检索最多附几页的页图
pub const PAGE_IMAGES: usize = 8;

/// 对话里给能看图的模型的：`pith_web_fetch` 读到的那几段旁边的图（已经下好的）
fn web_images(web: &crate::web::Web, state: &AppState, data: &Value, cancel: &std::sync::atomic::AtomicBool) -> Vec<crate::gateway::images::Image> {
    let blocks: Vec<i64> = data["blocks"].as_array().into_iter().flatten().filter_map(|b| b.as_str()?.trim_start_matches('W').parse().ok()).collect();
    let site = data["site"].as_str().unwrap_or_default();
    let Ok(images) = crate::web::fetch_images(web, state, &blocks, cancel) else { return Vec::new() };
    images.iter().filter_map(|im| crate::web::for_model(web, im, &format!("{site} 的图：{}", im.words()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word_edit_catalog() -> Arc<crate::engines::Catalog> {
        let spec: engine_core::runtime::RemoteSpec = serde_json::from_value(json!({
            "name": "word_edit", "title": "word_edit", "description": "改 Word", "engine": "word",
            "params": { "type": "object", "properties": { "file": { "type": "string" } } },
            "result": "文字", "result_schema": {}, "errors": [],
            "cost": { "kind": "free" }, "confirm": { "kind": "never" },
            "effects": { "network": false, "writes": "new_bytes" }, "examples": []
        })).unwrap();
        let m = engine_core::runtime::Manifest {
            version: "9.9.9".into(),
            features: Default::default(),
            tools: vec![spec],
            skipped: Vec::new(),
        };
        Arc::new(crate::engines::Catalog::from_manifest(None, &m, false).unwrap())
    }

    #[test]
    fn preview_and_subagent_open_in_word_do_not_hold_pen_or_file_write() {
        let dir = crate::db::tests::temp_dir("env-preview-pen");
        let root = dir.canonicalize().unwrap();
        let proj_dir = root.join("proj");
        std::fs::create_dir_all(&proj_dir).unwrap();
        let doc = proj_dir.join("论文.docx");
        std::fs::write(&doc, b"docx").unwrap();
        std::fs::write(proj_dir.join("~$文.docx"), b"lock").unwrap();

        let state = AppState::init(crate::paths::DataPaths::new(root.join("data")));
        let cancel = AtomicBool::new(false);
        let files = Arc::new(crate::project::read::Files::new(vec![(proj_dir.clone(), true)]));
        let catalog = word_edit_catalog();
        let scope_files = Arc::clone(&files);
        let images_dir = root.join("chat-images");
        let env = ChatEnv {
            state: &state,
            app: None,
            conversation: Some("conv-preview-pen".into()),
            cancel: &cancel,
            backfill: Box::new(|| {}),
            make_web: Box::new(|_| panic!("不该调 web")),
            web: std::sync::OnceLock::new(),
            silent_web: std::sync::OnceLock::new(),
            make_engine: Box::new(move || {
                let scope_files = Arc::clone(&scope_files);
                crate::engines::Caller {
                    catalog: Arc::clone(&catalog),
                    resolve: Box::new(move |id| scope_files.resolve(id)),
                    mathpix: Box::new(|| None),
                    meter: None,
                    images: images_dir.clone(),
                    ledger: Some("off".into()),
                }
            }),
            engine: std::sync::OnceLock::new(),
            project: Some(crate::project::store::Project {
                uid: "proj-preview-pen".into(),
                name: "测试项目".into(),
                slug: "test".into(),
                kind: None,
                root: proj_dir.to_string_lossy().into_owned(),
                initialized: true,
                folders: Vec::new(),
                missing: false,
                created_at: "2026-12-16T00:00:00.000Z".into(),
                updated_at: "2026-12-16T00:00:00.000Z".into(),
            }),
            files: Some(files),
            gate: None,
            undo: None,
            pen: Mutex::new(None),
            file_write: Mutex::new(()),
            deck_entries: Default::default(),
            title: "测试".into(),
        };

        // 先占住 file_write，证明两条路径既不抢 file_write 也不拿项目 Pen。
        let _write_busy = env.file_write.lock().unwrap();

        // 1. check_only 预览：不加 file_write，不拿 Pen（无真实 engine 二进制会在 caller.call 报「没有 engine」）。
        let preview_err = env
            .engine("word_edit", &json!({ "file": "论文.docx", "check_only": true }), false, false, "test")
            .unwrap_err();
        assert_eq!(preview_err, "没有 engine。");
        assert!(env.pen.lock().unwrap().is_none(), "预览不能占住项目 Pen");

        // 2. 子代理写 Word 正开着的文件：先拒写，不加 file_write，不拿 Pen，且文案统一。
        let open_err = env
            .engine("word_edit", &json!({ "file": "论文.docx" }), false, false, "test")
            .unwrap_err();
        assert!(open_err.contains("在 Word 里开着") && open_err.contains("这一步要站主确认") && open_err.contains("子代理做不了") && open_err.contains("由主模型来问"), "{open_err}");
        assert!(env.pen.lock().unwrap().is_none(), "Word 拒写不能占住项目 Pen");
    }

    #[test]
    fn ppt_project_create_edit_lock_and_undo() {
        use std::os::unix::fs::PermissionsExt;
        if !crate::project::undo::git_for_tests() { return; }
        let Some(mut catalog) = crate::engines::installed_for_tests(false, Some("off".into())) else { return };
        let dir = crate::db::tests::temp_dir("env-ppt");
        let root = dir.canonicalize().unwrap();
        let state = AppState::init(crate::paths::DataPaths::new(root.join("data")));
        let studio = state.studio();
        let proj = studio.projects().join("汇报");
        std::fs::create_dir(&proj).unwrap();
        let path = proj.join("汇报.pptx");
        let lock = proj.join("~$报.pptx");
        let late = root.join("late");
        let real_engine = catalog.engine.as_ref().unwrap().program.clone();
        let wrapper = root.join("engine");
        std::fs::write(&wrapper, format!(r#"#!/bin/sh
'{}' "$@"
status=$?
if [ "$2" = "ppt_edit" ] && [ -e '{}' ]; then
  touch '{}'
fi
exit "$status"
"#, real_engine.display(), late.display(), lock.display())).unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
        catalog.engine = Some(engine_core::runtime::Engine::at(&wrapper));
        let catalog = Arc::new(catalog);
        let cancel = AtomicBool::new(false);
        let mut files = crate::project::read::Files::new(vec![(proj.clone(), true)]);
        files.studio = Some(studio.clone());
        let files = Arc::new(files);
        let scope = crate::engines::Scope { files: Some(files.clone()), ..Default::default() };
        let mut env = ChatEnv {
            state: &state, app: None, conversation: None, cancel: &cancel,
            backfill: Box::new(|| {}), make_web: Box::new(|_| panic!("不该调 web")),
            web: std::sync::OnceLock::new(), silent_web: std::sync::OnceLock::new(),
            make_engine: Box::new(|| crate::engines::Caller {
                catalog: catalog.clone(),
                resolve: Box::new(|id| state.with_db(|c| crate::engines::resolve(c, &state.paths, &scope, id))),
                mathpix: Box::new(|| None), meter: None, images: root.join("images"), ledger: Some("off".into()),
            }),
            engine: std::sync::OnceLock::new(), project: None, files: Some(files.clone()), gate: None,
            undo: Some(crate::project::undo::Recorder::new(&state.paths.root, "ppt-project", vec![proj.clone()])),
            pen: Mutex::new(None), file_write: Mutex::new(()),
            deck_entries: Default::default(), title: "测试".into(),
        };
        let create = json!({"template":"Skills/pith-ppt/templates/Pith 默认.pptx","name":"汇报.pptx","pages":[{"layout":"封面","fill":[{"slot":"标题","text":"原稿"}]}]});
        let out = env.engine("ppt_create", &create, false, false, "test").unwrap();
        assert_eq!(out.artifacts, ["汇报.pptx"]);
        let original = std::fs::read(&path).unwrap();
        assert!(env.undo.as_ref().unwrap().finish().is_some());
        env.undo = Some(crate::project::undo::Recorder::new(&state.paths.root, "ppt-project", vec![proj.clone()]));
        let edit = json!({"file":"汇报.pptx","edits":[{"action":"replace_text","expect":"原稿","text":"新稿"}]});
        std::fs::write(&lock, b"lock").unwrap();
        assert!(env.engine("ppt_edit", &edit, false, false, "test").unwrap_err().contains("PowerPoint"));
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let mut save = create.clone();
        save["save_as"] = json!("汇报.pptx");
        assert!(env.engine("ppt_create", &save, false, false, "test").unwrap_err().contains("PowerPoint"));
        let mut preview = edit.clone();
        preview["check_only"] = json!(true);
        env.engine("ppt_edit", &preview, false, false, "test").unwrap();
        std::fs::remove_file(&lock).unwrap();
        std::fs::write(&late, b"").unwrap();
        assert!(env.engine("ppt_edit", &edit, false, false, "test").unwrap_err().contains("PowerPoint"));
        assert_eq!(std::fs::read(&path).unwrap(), original);
        std::fs::remove_file(&late).unwrap();
        std::fs::remove_file(&lock).unwrap();
        let out = env.engine("ppt_edit", &edit, false, false, "test").unwrap();
        assert_eq!(out.artifacts, ["汇报.pptx"]);
        assert_ne!(std::fs::read(&path).unwrap(), original);
        let out = env.engine("ppt_read", &json!({"file":"汇报.pptx","pages":"1","images":true}), false, false, "test").unwrap();
        assert!(out.text.contains("新稿") && out.images.is_empty(), "{}", out.text);
        let out = env.engine("ppt_pages", &json!({"file":"汇报.pptx","show":["images","overview"]}), false, false, "test").unwrap();
        assert!(out.images.is_empty(), "不能看图的模型只做体检");
        let round = env.undo.as_ref().unwrap().finish().unwrap();
        assert_eq!(crate::project::undo::undo(&state.paths.root, None, &round, false).unwrap(), crate::project::undo::Undone::Done(1));
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let deck = studio.decks().join("汇报");
        std::fs::create_dir(&deck).unwrap();
        std::os::unix::fs::symlink(&deck, proj.join("link")).unwrap();
        for save in [deck.join("new.pptx").to_string_lossy().into_owned(), "link/new.pptx".into(), "../../Decks/汇报/new.pptx".into()] {
            let mut args = create.clone();
            args["save_as"] = json!(save);
            assert!(env.engine("ppt_create", &args, false, false, "test").is_err());
        }
        assert_eq!(std::fs::read_dir(&deck).unwrap().count(), 0);
        let final_deck = deck.join("汇报-v1.pptx");
        std::fs::write(&final_deck, &original).unwrap();
        let attached = crate::engines::Scope {
            files: None,
            decks: None,
            attachments: vec![crate::chat::refs::Ref { kind: "file".into(), uid: "ATT-1".into(), title: "汇报-v1.pptx".into(), path: Some(final_deck.to_string_lossy().into_owned()), image: None }],
        };
        let readonly = crate::engines::Caller {
            catalog: catalog.clone(), resolve: Box::new(|id| state.with_db(|c| crate::engines::resolve(c, &state.paths, &attached, id))),
            mathpix: Box::new(|| None), meter: None, images: root.join("images"), ledger: Some("off".into()),
        };
        for (tool, args) in [
            ("ppt_read", json!({"file":"ATT-1","pages":"1"})),
            ("ppt_find", json!({"file":"ATT-1","query":"原稿"})),
            ("ppt_pages", json!({"file":"ATT-1","show":["check"]})),
            ("ppt_template_info", json!({"file":"Skills/pith-ppt/templates/Pith 默认.pptx"})),
        ] {
            readonly.call(tool, &args, false, &|| false, None).unwrap();
        }
        env.files = None;
        assert!(env.engine("ppt_create", &create, false, false, "test").unwrap_err().contains("写 deck"));
        assert!(Toolbox::for_chat_with(catalog.clone(), false).with_all_loaded().has("ppt_create"));
    }

    #[test]
    fn controlled_deck_through_chat_and_tools() {
        use harness::perms::{Level, Row};
        let Some(catalog) = crate::engines::installed_for_tests(false, Some("off".into())) else { return };
        let catalog = Arc::new(catalog);
        let dir = crate::db::tests::temp_dir("env-deck");
        let state = AppState::init(crate::paths::DataPaths::new(dir.join("data")));
        let studio = state.studio();
        let project = studio.projects().join("测试");
        std::fs::create_dir(&project).unwrap();
        let version = studio.decks().join("Cafe/Cafe-v1.pptx");
        let source = project.join("外部.pptx");
        let scope = crate::engines::Scope {
            files: None, decks: Some(studio.clone()),
            attachments: vec![crate::chat::refs::Ref { kind: "file".into(), uid: "ATT-1".into(), title: "Cafe-v1.pptx".into(),
                path: Some(version.to_string_lossy().into_owned()), image: None },
                crate::chat::refs::Ref { kind: "file".into(), uid: "ATT-2".into(), title: "外部.pptx".into(), path: Some(source.to_string_lossy().into_owned()), image: None }],
        };
        let cancel = AtomicBool::new(false);
        let toolbox = Toolbox::for_chat_with(catalog.clone(), false).with_all_loaded();
        let mut env = ChatEnv {
            state: &state, app: None, conversation: None, cancel: &cancel,
            backfill: Box::new(|| {}), make_web: Box::new(|_| panic!("不该调 web")),
            web: Default::default(), silent_web: Default::default(),
            make_engine: Box::new(|| crate::engines::Caller {
                catalog: catalog.clone(), resolve: Box::new(|id| state.with_db(|c| crate::engines::resolve(c, &state.paths, &scope, id))),
                mathpix: Box::new(|| None), meter: None, images: dir.join("images"), ledger: Some("off".into()),
            }),
            engine: Default::default(), project: None, files: None, gate: None, undo: None,
            pen: Default::default(), file_write: Default::default(), deck_entries: Default::default(), title: "测试".into(),
        };
        let create = json!({"deck":"Cafe","template":"Skills/pith-ppt/templates/Pith 默认.pptx","name":"汇报.pptx","pages":[{"layout":"封面","fill":[{"slot":"标题","text":"原稿"}]}]});
        let set = |tool: &str, level| state.with_db(|c| super::super::perms::set_in(c, tool, level)).unwrap();
        let run = |env: &ChatEnv<'_>, name, args: &Value| env.engine(name, args, false, false, "test");
        let tool = |env: &ChatEnv<'_>, name, args: &Value| env.pith(name, args, false, "test").unwrap();
        let mut missing = create.clone();
        missing.as_object_mut().unwrap().remove("deck");
        assert!(run(&env, "ppt_create", &missing).unwrap_err().contains("写 deck"));
        missing["check_only"] = json!(true);
        assert!(run(&env, "ppt_create", &missing).is_err());
        let mut bypass = create.clone();
        bypass["save_as"] = json!("Projects/汇报.pptx");
        assert!(run(&env, "ppt_create", &bypass).is_err());
        let mut preview = create.clone();
        preview["check_only"] = json!(true);
        let out = run(&env, "ppt_create", &preview).unwrap();
        assert!(out.text.contains("预览") && out.change.is_none());
        assert!(!studio.decks().join("Cafe").exists());
        set("deck_draft", Level::Never);
        assert!(run(&env, "ppt_create", &create).unwrap_err().contains("关了"));
        set("deck_draft", Level::Ask);
        assert!(run(&env, "ppt_create", &create).unwrap_err().contains("子代理"));
        let view = Arc::new(Mutex::new(LiveView::default()));
        let signal = Arc::new(Mutex::new(None));
        env.gate = Some(ChatGate { conv: "deck".into(), view: view.clone(), signal: signal.clone(),
            message: Mutex::new(None), label: "测试".into(), toolbox: &toolbox });
        let other = crate::Studio::new(dir.join("other"));
        other.ensure().unwrap();
        let switched = std::thread::scope(|s| {
            s.spawn(|| {
                for _ in 0..300 {
                    if held(&view).ask.is_some() {
                        state.with_db(|c| crate::metadata::put_setting(c, crate::studio::HOME_KEY, other.root.to_str())).unwrap();
                        *held(&signal) = Some(Signal::Answer(Answer { checked: vec!["1".into()], ..Default::default() }));
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                cancel.store(true, Ordering::SeqCst);
            });
            env.engine("ppt_create", &create, false, true, "test")
        });
        state.with_db(|c| crate::metadata::put_setting(c, crate::studio::HOME_KEY, None)).unwrap();
        assert!(switched.unwrap_err().contains("Studio 换了位置，重新来一次。"));
        assert!(!other.decks().join("Cafe").exists());
        let first = std::thread::scope(|s| {
            s.spawn(|| {
                for _ in 0..300 {
                    if let Some(card) = held(&view).ask.as_ref() {
                        assert_eq!(card.tool, "deck_draft");
                        assert_eq!(card.changes[0].target, "Cafe");
                        *held(&signal) = Some(Signal::Answer(Answer { checked: vec!["1".into()], ..Default::default() }));
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                cancel.store(true, Ordering::SeqCst);
                panic!("没等到改草稿卡");
            });
            env.engine("ppt_create", &create, false, true, "test").unwrap().change.unwrap()
        });
        set("deck_draft", Level::Auto);
        assert_eq!(first.summary, "改草稿 · Cafe");
        let draft = |r| format!("Decks/Cafe/草稿-r{r}.pptx");
        let edit = |file: &str, before, after| json!({"file":file,"edits":[{"action":"replace_text","expect":before,"text":after}]});
        let mut look = edit(&draft(1), "原稿", "预览");
        look["name"] = json!(" ");
        look["check_only"] = json!(true);
        let preview = run(&env, "ppt_edit", &look).unwrap();
        assert!(preview.change.is_none());
        assert_eq!(preview.data["name"], draft(1));
        let second = run(&env, "ppt_edit", &edit("Decks/cafe/草稿-r1.pptx", "原稿", "二稿")).unwrap();
        assert!(second.text.contains(&draft(2)) && second.change.is_none());
        assert!(!second.text.contains(".pith") && !second.data.to_string().contains(".pith"));
        let third = run(&env, "ppt_edit", &edit(&draft(2), "二稿", "三稿")).unwrap();
        assert!(third.text.contains(&draft(3)) && third.change.is_none());
        assert_eq!(crate::notes::log::entries(&studio).unwrap().len(), 1);
        assert!(run(&env, "ppt_read", &json!({"file":draft(2),"pages":"1"})).is_err());
        for (name, args) in [("ppt_read", json!({"file":draft(3),"pages":"1"})),
            ("ppt_find", json!({"file":draft(3),"query":"三稿"})), ("ppt_pages", json!({"file":draft(3),"show":["check"]}))] {
            let out = run(&env, name, &args).unwrap();
            assert!(!out.text.contains(".pith") && !out.data.to_string().contains(".pith"));
        }
        let private = studio.decks().join("Cafe/.pith/draft/r3.pptx");
        assert!(run(&env, "ppt_read", &json!({"file":private,"pages":"1"})).is_err());
        assert!(env.pen.lock().unwrap().is_none());

        let model = crate::gateway::mock::MockModel::scripted(crate::gateway::catalog::model("anthropic/claude-sonnet-5-5").unwrap(), vec![]);
        let meter = crate::gateway::meter::Meter::new(&dir, 10.0);
        let ctx = harness::Ctx { model: &model, effort: None, meter: &meter, conversation: None, env: &env,
            cancel: &cancel, sink: &|_| {}, limits: Default::default() };
        let one = |name: &str, args: Value, level| {
            set(name, level);
            let box_ = Toolbox::for_chat_with(catalog.clone(), false).with_perms(&super::super::perms::load(&state)).with_all_loaded();
            box_.run_all(&ctx, &[("1".into(), name.into(), args)], &[], "chat").remove(0)
        };
        let outline = json!({"deck":"Cafe","file":"大纲.md","markdown":"# 汇报"});
        assert!(one("pith_deck_write", outline.clone(), Level::Never).is_error);
        let ask = one("pith_deck_write", outline.clone(), Level::Ask).ask.unwrap();
        assert_eq!(ask.title, "写大纲 · Cafe");
        let (_, done, row) = harness::perms::settle(&ctx, &toolbox, &ask, &Answer { checked: vec!["1".into()], ..Default::default() });
        assert!(!done && row.is_some());
        let design = one("pith_deck_write", json!({"deck":"Cafe","file":"设计说明.md","markdown":"# 母版"}), Level::Auto);
        assert_eq!(design.change.unwrap().summary, "写设计说明 · Cafe");
        let publish = json!({"draft":draft(3)});
        assert!(one("pith_deck_publish", publish.clone(), Level::Never).is_error);
        let ask = one("pith_deck_publish", publish.clone(), Level::Ask).ask.unwrap();
        assert_eq!(ask.title, "交稿 · Cafe");
        let (_, done, row) = harness::perms::settle(&ctx, &toolbox, &ask, &Answer { checked: vec!["1".into()], ..Default::default() });
        assert!(!done);
        let publish_id = row.unwrap().undo["entry"].as_str().unwrap().to_string();
        set("pith_deck_publish", Level::Auto);
        assert!(version.is_file());
        let original = std::fs::read(&version).unwrap();
        let alias = project.join("另名.pptx");
        std::os::unix::fs::symlink(&version, &alias).unwrap();
        for file in ["ATT-1", version.to_str().unwrap(), alias.to_str().unwrap(), "Decks/CAFE/cafe-v1.pptx"] {
            let path = state.with_db(|c| crate::engines::resolve(c, &state.paths, &scope, file)).unwrap();
            assert_eq!(path.canonicalize().unwrap(), version.canonicalize().unwrap());
        }
        std::fs::write(&source, &original).unwrap();
        let import = json!({"action":"import","deck":"导入稿","file":"ATT-2"});
        let card = one("pith_deck_publish", import.clone(), Level::Ask).ask.unwrap();
        assert_eq!(card.title, "导入 · 导入稿");
        assert_eq!(card.changes[0].after.as_deref(), Some("外部.pptx"));
        let (_, bad, _) = harness::perms::settle(&ctx, &toolbox, &card, &Answer { checked: vec!["1".into()], ..Default::default() });
        assert!(!bad);
        assert!(one("pith_deck_publish", import, Level::Auto).is_error);
        assert!(one("pith_deck_publish", json!({"action":"import","deck":"缺来源"}), Level::Ask).ask.is_none());
        set("pith_deck_publish", Level::Auto);
        // 普通对话只从附件读项目外的文件。
        assert!(run(&env, "ppt_edit", &edit("ATT-2", "三稿", "四稿")).unwrap_err().contains("先用 pith_deck_publish"));
        assert!(run(&env, "ppt_edit", &edit(source.to_str().unwrap(), "三稿", "四稿")).is_err());
        let change = edit("ATT-1", "三稿", "站主改过");
        // 模拟站主保存成品，绕开宿主写回但仍用真引擎生成修改字节。
        let caller = env.engine.get().unwrap();
        let changed = caller.call("ppt_edit", &change, false, &|| false, None).unwrap().outputs.remove(0).bytes;
        std::fs::write(&version, &changed).unwrap();
        assert!(run(&env, "ppt_edit", &edit("ATT-1", "站主改过", "四稿")).unwrap_err().contains("先用 pith_deck_readback"));
        let read = json!({"deck":"Cafe"});
        let ledger = crate::engines::ledger_of(&state.paths.root, crate::agent::use_real_model());
        let engine = catalog.engine.as_ref().unwrap();
        engine.set_caller("claude", "ppt_readback", false, ledger.as_deref()).unwrap();
        let outside = crate::pith_tools::Ctx::outside(&state, crate::pith_tools::Client::new("Claude"), crate::pith_tools::Origin::Local);
        assert!(crate::pith_tools::call("pith_deck_readback", &read, &outside).unwrap_err().message.contains("ppt_readback"));
        engine.set_caller("claude", "ppt_readback", true, ledger.as_deref()).unwrap();
        state.with_db(|c| c.execute("INSERT INTO tool_access (family, tool, enabled) VALUES ('pith', 'pith_deck_readback', 0)", []).map(|_| ()).map_err(crate::common::err)).unwrap();
        assert!(env.pith("pith_deck_readback", &read, false, "test").unwrap_err().message.contains("pith_deck_readback"));
        state.with_db(|c| c.execute("UPDATE tool_access SET enabled = 1 WHERE family = 'pith' AND tool = 'pith_deck_readback'", []).map(|_| ()).map_err(crate::common::err)).unwrap();
        set("pith_report_typeset", Level::Ask);
        let batch_box = Toolbox::for_chat_with(catalog.clone(), false).with_perms(&super::super::perms::load(&state)).with_all_loaded();
        let batch = batch_box.run_all(&ctx, &[
            ("t".into(), "pith_report_typeset".into(), json!({"folder":"报告","template":"模板"})),
            ("r".into(), "pith_deck_readback".into(), read.clone()),
            ("w".into(), "ppt_edit".into(), edit("ATT-1", "站主改过", "四稿")),
            ("d".into(), "delegate".into(), json!({"task":"改演示稿"})),
            ("o".into(), "pith_deck_write".into(), outline.clone()),
            ("s".into(), "pith_deck_style".into(), json!({"action":"prefer","text":"偏好"})),
        ], &[], "chat");
        assert!(!batch[1].is_error, "{}", batch[1].output);
        for i in [0, 2, 3, 4, 5] { assert!(batch[i].is_error && batch[i].ask.is_none() && batch[i].output.contains("读回单独调")); }
        let fourth = run(&env, "ppt_edit", &edit("ATT-1", "站主改过", "四稿")).unwrap().change.unwrap();
        let batch = toolbox.run_all(&ctx, &[
            ("r".into(), "pith_report_readback".into(), json!({"folder":"不存在"})),
            ("w".into(), "pith_deck_publish".into(), json!({"draft":draft(4)})),
        ], &[], "chat");
        assert!(batch[1].is_error && batch[1].output.contains("读回单独调"));
        assert_ne!(fourth.id, first.id);
        assert_eq!(std::fs::read(&version).unwrap(), changed);
        // 起草后站主再改，交稿须先读回再丢稿。
        std::fs::write(&version, &original).unwrap();
        assert!(env.pith("pith_deck_publish", &json!({"draft":draft(4)}), false, "test").is_err());
        tool(&env, "pith_deck_readback", &read);
        let discarded = tool(&env, "pith_deck_publish", &json!({"draft":draft(4),"action":"discard"}));
        let discarded_id = discarded.data["log_id"].as_str().unwrap();
        assert!(crate::notes::log_undo(&state.paths.root, &studio, discarded_id).unwrap());
        let discarded = tool(&env, "pith_deck_publish", &json!({"draft":draft(4),"action":"discard"}));
        let fifth = run(&env, "ppt_edit", &edit(alias.to_str().unwrap(), "三稿", "五稿")).unwrap().change.unwrap();
        let second = tool(&env, "pith_deck_publish", &json!({"draft":draft(5)}));
        assert_eq!(second.data["version"], 2);
        assert_eq!(std::fs::read(&version).unwrap(), original);
        assert_eq!(tool(&env, "pith_decks", &read).data["latest"]["version"], 2);
        // 依次撤去这几步，恢复第一版草稿。
        for id in [second.data["log_id"].as_str().unwrap(), fifth.undo["entry"].as_str().unwrap(),
            discarded.data["log_id"].as_str().unwrap(), fourth.undo["entry"].as_str().unwrap(), &publish_id] {
            assert!(crate::notes::log_undo(&state.paths.root, &studio, id).unwrap());
        }
        let Row { undo, .. } = first;
        assert!(crate::notes::log_undo(&state.paths.root, &studio, undo["entry"].as_str().unwrap()).unwrap());
        assert!(tool(&env, "pith_decks", &read).data["draft"].is_null());
        assert!(env.pen.lock().unwrap().is_none());
        assert_eq!(std::fs::read_dir(&project).unwrap().count(), 2);
    }

    /// 普通对话的 `undo_round`：撤上一回写进 Studio 的那几行（草稿、交稿），交稿后照撤稿的规矩；
    /// 接着答的一回（ASK 卡之后）接着改同一份草稿并进原来那一条，中间被别家改过的另起一条
    #[test]
    fn plain_chat_undo_round_and_resumed_drafts_merge() {
        use harness::perms::Level;
        let Some(catalog) = crate::engines::installed_for_tests(false, Some("off".into())) else { return };
        let catalog = Arc::new(catalog);
        let dir = crate::db::tests::temp_dir("env-plain-undo");
        let state = AppState::init(crate::paths::DataPaths::new(dir.join("data")));
        let studio = state.studio();
        let now = "2026-12-21T10:00:00.000Z";
        let conv = state.with_db(|c| store::create(c, "汇报", now)).unwrap();
        state.with_db(|c| super::super::perms::set_in(c, "deck_draft", Level::Auto)).unwrap();
        let scope = crate::engines::Scope { files: None, decks: Some(studio.clone()), attachments: Vec::new() };
        let cancel = AtomicBool::new(false);
        let env_with = |entries: std::collections::HashMap<String, String>| ChatEnv {
            state: &state, app: None, conversation: Some(conv.clone()), cancel: &cancel,
            backfill: Box::new(|| {}), make_web: Box::new(|_| panic!("不该调 web")),
            web: Default::default(), silent_web: Default::default(),
            make_engine: Box::new(|| crate::engines::Caller {
                catalog: catalog.clone(), resolve: Box::new(|id| state.with_db(|c| crate::engines::resolve(c, &state.paths, &scope, id))),
                mathpix: Box::new(|| None), meter: None, images: dir.join("images"), ledger: Some("off".into()),
            }),
            engine: Default::default(), project: None, files: None, gate: None, undo: None,
            pen: Default::default(), file_write: Default::default(), deck_entries: Mutex::new(entries), title: "汇报".into(),
        };
        let create = json!({"deck":"Cafe","template":"Skills/pith-ppt/templates/Pith 默认.pptx","name":"汇报.pptx","pages":[{"layout":"封面","fill":[{"slot":"标题","text":"原稿"}]}]});
        let edit = |file: &Value, before: &str, after: &str| json!({"file":file,"edits":[{"action":"replace_text","expect":before,"text":after}]});
        // 存成一条回答：这一回的改动行
        let answer = |rows: Vec<Value>| state.with_db(|c| store::add_message_id(c, &conv, "pith", &json!({"text": "好了", "changes": rows}), now)).unwrap();
        let row = |change: harness::perms::Row| serde_json::to_value(change).unwrap();
        let undo = |env: &ChatEnv<'_>| env.project("undo_round", &json!({}), false, true).map(|s| s.text);
        let draft = |env: &ChatEnv<'_>| env.pith("pith_decks", &json!({"deck":"Cafe"}), false, "test").unwrap().data["draft"]["reference"].clone();
        let mut tb = Toolbox::for_chat_with(catalog.clone(), false);
        state.with_db(|c| super::super::run::preload_undo(c, &conv, &mut tb)).unwrap();
        assert!(!tb.has("undo_round"), "没有能撤的不预带");

        // 出草稿 → 下一回撤：回到没有草稿（走工具箱，和模型调的同一条路）
        let first = env_with(Default::default());
        let made = first.engine("ppt_create", &create, false, false, "test").unwrap().change.unwrap();
        assert_eq!(made.undo["deck"], "cafe");
        answer(vec![row(made)]);
        state.with_db(|c| super::super::run::preload_undo(c, &conv, &mut tb)).unwrap();
        assert!(tb.has("undo_round"));
        let next = env_with(Default::default());
        let model = crate::gateway::mock::MockModel::scripted(crate::gateway::catalog::model("anthropic/claude-sonnet-5-5").unwrap(), vec![]);
        let meter = crate::gateway::meter::Meter::new(&dir, 10.0);
        let ctx = harness::Ctx { model: &model, effort: None, meter: &meter, conversation: Some(&conv), env: &next,
            cancel: &cancel, sink: &|_| {}, limits: Default::default() };
        let out = tb.run_all(&ctx, &[("1".into(), "undo_round".into(), json!({}))], &[], "chat").remove(0);
        assert!(!out.is_error && out.output.contains("Studio 的 1 步"), "{}", out.output);
        assert!(draft(&next).is_null());
        assert!(undo(&next).unwrap_err().contains("没有能撤销的改动"));
        let mut tb = Toolbox::for_chat_with(catalog.clone(), false);
        state.with_db(|c| super::super::run::preload_undo(c, &conv, &mut tb)).unwrap();
        assert!(!tb.has("undo_round"), "都撤过了不再预带");

        // 改草稿两回，撤一回只退一回
        let a = env_with(Default::default());
        let one = a.engine("ppt_create", &create, false, false, "test").unwrap();
        let r_one = one.data["draft"].clone();
        answer(vec![row(one.change.unwrap())]);
        let b = env_with(Default::default());
        let two = b.engine("ppt_edit", &edit(&r_one, "原稿", "二稿"), false, false, "test").unwrap();
        assert_eq!(draft(&b), two.data["draft"]);
        answer(vec![row(two.change.unwrap())]);
        assert!(undo(&b).unwrap().contains("Studio 的 1 步"));
        assert_eq!(draft(&b), r_one);

        // 交稿后的回合：PowerPoint 开着、成品改过时不撤，说清楚；都好了照撤
        let c = env_with(Default::default());
        let published = c.pith("pith_deck_publish", &json!({"draft":r_one}), false, "test").unwrap();
        let entry = published.data["log_id"].as_str().unwrap().to_string();
        answer(vec![json!({"id": entry, "tool": "pith_deck_publish", "summary": "交稿 · Cafe", "undoable": true, "undo": {"kind": "studio", "entry": entry}})]);
        let version = studio.decks().join("Cafe/Cafe-v1.pptx");
        let original = std::fs::read(&version).unwrap();
        let lock = studio.decks().join("Cafe/~$Cafe-v1.pptx");
        std::fs::write(&lock, b"lock").unwrap();
        let locked = undo(&c).unwrap_err();
        assert!(locked.contains("PowerPoint") && locked.contains("没撤成"), "{locked}");
        std::fs::remove_file(&lock).unwrap();
        std::fs::write(&version, b"changed").unwrap();
        let edited = undo(&c).unwrap_err();
        assert!(edited.contains("后来又改过"), "{edited}");
        std::fs::write(&version, &original).unwrap();
        assert!(undo(&c).unwrap().contains("Studio 的 1 步"));
        assert!(!version.exists());
        assert_eq!(draft(&c), r_one);
        // 剩下出草稿的那一回（改草稿那一回撤过了）
        assert!(undo(&c).unwrap().contains("Studio 的 1 步"));
        assert!(draft(&c).is_null());
        assert!(undo(&c).is_err());

        // 接着答：改草稿 → ASK 卡（存下半条）→ 接着跑再改同一份，日志只有一条、回答只有一行、一次撤到底
        let logs = || crate::notes::log::entries(&studio).unwrap().len();
        let before = logs();
        let asked = env_with(Default::default());
        let out = asked.engine("ppt_create", &create, false, false, "test").unwrap();
        let reference = out.data["draft"].clone();
        let message = answer(vec![row(out.change.unwrap())]);
        let (_, old) = state.with_db(|c| store::message_body(c, message)).unwrap();
        let resumed = env_with(deck_entries_of(Some(&old)));
        let merged = resumed.engine("ppt_edit", &edit(&reference, "原稿", "续写"), false, false, "test").unwrap();
        assert!(merged.change.is_none());
        assert_eq!(logs(), before + 1);
        assert!(undo(&resumed).unwrap().contains("Studio 的 1 步"));
        assert!(draft(&resumed).is_null());

        // 中间被别家接着改过：另起一条
        let asked = env_with(Default::default());
        let out = asked.engine("ppt_create", &create, false, false, "test").unwrap();
        let reference = out.data["draft"].clone();
        let message = answer(vec![row(out.change.unwrap())]);
        let other = env_with(Default::default());
        let theirs = other.engine("ppt_edit", &edit(&reference, "原稿", "别家"), false, false, "test").unwrap();
        assert!(theirs.change.is_some());
        let (_, old) = state.with_db(|c| store::message_body(c, message)).unwrap();
        let resumed = env_with(deck_entries_of(Some(&old)));
        let before = logs();
        assert!(resumed.engine("ppt_edit", &edit(&theirs.data["draft"], "别家", "续写"), false, false, "test").unwrap().change.is_some());
        assert_eq!(logs(), before + 1);

        // 接着答之前站主在 Finder 里给稿改了名：照样并进原来那一条，回答下面照样撤
        let asked = env_with(Default::default());
        let mocha = json!({"deck":"Mocha","template":"Skills/pith-ppt/templates/Pith 默认.pptx","name":"汇报.pptx","pages":[{"layout":"封面","fill":[{"slot":"标题","text":"原稿"}]}]});
        let out = asked.engine("ppt_create", &mocha, false, false, "test").unwrap();
        let reference = out.data["draft"].as_str().unwrap().replace("Decks/Mocha/", "Decks/Latte/");
        let message = answer(vec![row(out.change.unwrap())]);
        std::fs::rename(studio.decks().join("Mocha"), studio.decks().join("Latte")).unwrap();
        let (_, old) = state.with_db(|c| store::message_body(c, message)).unwrap();
        let resumed = env_with(deck_entries_of(Some(&old)));
        let before = logs();
        // 改名后第一次拿草稿引用来改先退回一次，说清原来叫什么（`decks::record::check_draft_name`）
        let asked = resumed.engine("ppt_edit", &edit(&json!(reference), "原稿", "续写"), false, false, "test").unwrap_err();
        assert!(asked.contains("原来叫 Mocha"), "{asked}");
        let merged = resumed.engine("ppt_edit", &edit(&json!(reference), "原稿", "续写"), false, false, "test").unwrap();
        assert!(merged.change.is_none());
        assert_eq!(logs(), before + 1, "只多一条改名");
        assert!(undo(&resumed).unwrap().contains("Studio 的 1 步"));
        assert!(resumed.pith("pith_decks", &json!({"deck":"Latte"}), false, "test").unwrap().data["draft"].is_null());
    }

    #[test]
    fn resumed_deck_entries_skip_undone_and_old_rows() {
        let old = json!({"changes": [
            {"id": "a", "tool": "deck_draft", "undo": {"kind": "studio", "entry": "a", "deck": "cafe"}},
            {"id": "b", "tool": "deck_draft", "undone": true, "undo": {"kind": "studio", "entry": "b", "deck": "茶"}},
            {"id": "c", "tool": "deck_draft", "undo": {"kind": "studio", "entry": "c"}},
            {"id": "d", "tool": "pith_deck_publish", "undo": {"kind": "studio", "entry": "d", "deck": "书"}},
            {"id": "e", "tool": "deck_draft", "undo": {"kind": "studio", "entry": "e", "deck": "cafe"}},
        ]});
        let entries = deck_entries_of(Some(&old));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries["cafe"], "e", "同一份稿取最后一行");
        assert!(deck_entries_of(None).is_empty());
    }

    /// 回答中途 Studio 换了位置：项目写回（对话和委派同一条）提交前拦下，一份都不写
    #[test]
    fn project_writes_stop_when_the_studio_moved_mid_answer() {
        let dir = crate::db::tests::temp_dir("env-studio-moved");
        let root = dir.canonicalize().unwrap();
        let proj_dir = root.join("proj");
        std::fs::create_dir_all(&proj_dir).unwrap();
        let state = AppState::init(crate::paths::DataPaths::new(root.join("data")));
        let cancel = AtomicBool::new(false);
        let mut files = crate::project::read::Files::new(vec![(proj_dir.clone(), true)]);
        files.studio = Some(state.studio());
        let files = Arc::new(files);
        let env = ChatEnv {
            state: &state, app: None, conversation: None, cancel: &cancel,
            backfill: Box::new(|| {}), make_web: Box::new(|_| panic!("不该调 web")),
            web: std::sync::OnceLock::new(), silent_web: std::sync::OnceLock::new(),
            make_engine: Box::new(|| panic!("不该调引擎")), engine: std::sync::OnceLock::new(),
            project: None, files: Some(files.clone()), gate: None, undo: None,
            pen: Mutex::new(None), file_write: Mutex::new(()), deck_entries: Default::default(), title: "测试".into(),
        };
        let write = |name: &str| crate::project::write::place(&files, &[crate::engines::Output {
            filename: name.into(), mime_type: "text/plain".into(), bytes: b"new".to_vec(),
        }], None, Some(name), &|replaced| env.before_write(&files, replaced, "txt_edit", false));
        write("a.txt").unwrap();
        state.with_db(|c| crate::metadata::put_setting(c, crate::studio::HOME_KEY, proj_dir.join("Studio").to_str())).unwrap();
        let err = write("b.txt").unwrap_err();
        state.with_db(|c| crate::metadata::put_setting(c, crate::studio::HOME_KEY, None)).unwrap();
        assert!(err.contains("Studio 换了位置，重新来一次。"), "{err}");
        assert!(proj_dir.join("a.txt").is_file() && !proj_dir.join("b.txt").exists());
    }

    /// 引擎写回之前看快照盖不盖得住要换掉的那份：被忽略的、没有记录器（没 git）的盖不住，
    /// 子代理不写、交回「要站主确认」；主对话问不了站主也不写；盖得住的照写
    #[test]
    fn engine_writes_the_snapshot_cannot_cover_need_the_owner() {
        if !crate::project::undo::git_for_tests() {
            return;
        }
        let dir = crate::db::tests::temp_dir("env-uncovered");
        let root = dir.canonicalize().unwrap();
        let proj_dir = root.join("proj");
        std::fs::create_dir_all(proj_dir.join("out")).unwrap();
        std::fs::write(proj_dir.join(".gitignore"), "out/\n").unwrap();
        std::fs::write(proj_dir.join("a.txt"), "a").unwrap();
        std::fs::write(proj_dir.join("out/r.txt"), "r").unwrap();
        let state = AppState::init(crate::paths::DataPaths::new(root.join("data")));
        let cancel = AtomicBool::new(false);
        let files = Arc::new(crate::project::read::Files::new(vec![(proj_dir.clone(), true)]));
        let toolbox = Toolbox::for_chat(true);
        let mut env = ChatEnv {
            state: &state,
            app: None,
            conversation: Some("conv-uncovered".into()),
            cancel: &cancel,
            backfill: Box::new(|| {}),
            make_web: Box::new(|_| panic!("不该调 web")),
            web: std::sync::OnceLock::new(),
            silent_web: std::sync::OnceLock::new(),
            make_engine: Box::new(|| panic!("不该调引擎")),
            engine: std::sync::OnceLock::new(),
            project: None,
            files: Some(files.clone()),
            gate: None,
            undo: Some(crate::project::undo::Recorder::new(&root.join("data"), "p-uncovered", vec![proj_dir.clone()])),
            pen: Mutex::new(None),
            file_write: Mutex::new(()),
            deck_entries: Default::default(),
            title: "测试".into(),
        };
        let (plain, ignored) = (proj_dir.join("a.txt"), proj_dir.join("out/r.txt"));
        assert_eq!(env.before_write(&files, std::slice::from_ref(&plain), "txt_edit", false), Ok(()), "盖得住的照写");
        let sub = env.before_write(&files, std::slice::from_ref(&ignored), "txt_edit", false).unwrap_err();
        assert!(sub.contains("out/r.txt") && sub.contains("要站主确认") && sub.contains("子代理做不了"), "{sub}");
        let main = env.before_write(&files, std::slice::from_ref(&ignored), "txt_edit", true).unwrap_err();
        assert!(main.contains("问不了站主"), "{main}");
        let view = Arc::new(Mutex::new(LiveView::default()));
        let signal = Arc::new(Mutex::new(None));
        env.gate = Some(ChatGate {
            conv: "conv-uncovered".into(), view: view.clone(), signal: signal.clone(),
            message: Mutex::new(None), label: "测试".into(), toolbox: &toolbox,
        });
        std::thread::scope(|s| {
            s.spawn(|| {
                for _ in 0..200 {
                    {
                        let view = held(&view);
                        if view.ask.is_some() {
                            *held(&signal) = Some(Signal::Answer(Answer { checked: vec!["1".into()], ..Default::default() }));
                            return;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                cancel.store(true, Ordering::SeqCst);
                panic!("没有等到确认卡");
            });
            let err = crate::project::write::place(&files, &[crate::engines::Output {
                filename: "r.txt".into(), mime_type: "text/plain".into(), bytes: b"new".to_vec(),
            }], Some(&ignored), None, &|replaced| env.before_write(&files, replaced, "已关闭的引擎工具", true)).unwrap_err();
            assert!(err.contains("作废"), "{err}");
        });
        assert_eq!(std::fs::read_to_string(&ignored).unwrap(), "r");
        // 没有记录器（机器上没有 git）：换掉哪份都撤不回
        env.undo = None;
        assert!(env.before_write(&files, std::slice::from_ref(&plain), "txt_edit", false).unwrap_err().contains("子代理做不了"));
        assert_eq!(env.before_write(&files, &[], "txt_edit", false), Ok(()), "只出新文件的不问");
    }
}
