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

use super::store::{self, Conversation, Role};
use crate::AppState;
use crate::gateway::catalog::Pick;
use crate::gateway::meter::Meter;
use crate::gateway::mock::MockModel;
use crate::gateway::{Message, Model, Part, Provider, Role as Who, keys};
use crate::harness::tools::{Env, KbFound, KbRead, LibHit, Toolbox, WebAsk, WebRead};
use crate::kb::cite::{self, Cite};
use crate::harness::{self, Ctx, Ending, Event, Limits, Outcome, Step, prompt};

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
}

struct Live {
    view: Arc<Mutex<LiveView>>,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Runs {
    live: Mutex<HashMap<String, Live>>,
}

impl Runs {
    pub fn running(&self, conv: &str) -> bool {
        self.live.lock().map(|l| l.contains_key(conv)).unwrap_or(false)
    }

    /// 正文里的段落编号（[P123]）已经换成 [1]
    pub fn view(&self, conv: &str) -> Option<LiveView> {
        let mut v = self.live.lock().ok()?.get(conv).and_then(|l| l.view.lock().ok().map(|v| v.clone()))?;
        v.text = cite::number_live(&v.text);
        Some(v)
    }

    pub fn stop(&self, conv: &str) {
        if let Ok(l) = self.live.lock()
            && let Some(r) = l.get(conv)
        {
            r.cancel.store(true, Ordering::SeqCst);
        }
    }
}

pub fn manage(app: &tauri::App) {
    app.manage(Runs::default());
}

// ---------- 给模型看的对话 ----------

/// 由存下的消息拼出给模型看的对话。站主连着说的几句并成一条（几家都认），开头不是站主的去掉
pub fn history(conv: &Conversation) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::new();
    for m in &conv.messages {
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
pub fn you_body(c: &rusqlite::Connection, data: &std::path::Path, conv: &Conversation, text: &str, role: &str, today: &str, command: Option<&str>) -> Result<Value, String> {
    let kbs = crate::kb::store::kbs_list(c)?;
    let names: Vec<String> = conv.kbs.iter().filter_map(|u| kbs.iter().find(|k| &k.uid == u).map(|k| k.name.clone())).collect();
    let asked = (role != conv.role).then(|| store::role_get(c, role).ok()).flatten();
    let project = match &conv.project {
        Some(p) => crate::project::store::find(c, p)?,
        None => None,
    };
    let env = project.as_ref().map(crate::project::context::env_note);
    let command = command.map(str::trim).map(|c| c.trim_start_matches('/')).filter(|c| crate::project::context::COMMANDS.contains(c));
    let note = command.and_then(|cmd| crate::project::context::command_note(cmd, project.as_ref(), &crate::project::init::Templates::builtin(), &crate::project::default_home(c, data)));
    let sent = prompt::user_text(text, today, &names, asked.as_ref(), env.as_deref(), note.as_deref());
    let mut body = json!({ "text": text, "role": role, "sent": sent });
    if let Some(cmd) = command {
        body["command"] = json!(cmd);
    }
    Ok(body)
}

// ---------- 存下的回答 ----------

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "note" => "笔记",
        "concept" => "概念卡",
        "excerpt" => "摘抄",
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
        })
    });
    json!({
        "steps": o.steps,
        "paragraphs": paragraphs,
        "cites": cites,
        "ask": o.ask,
        "delivery": delivery,
        "model": model_label,
        "costUsd": o.cost_usd,
        "tokens": o.tokens,
        "ending": o.ending,
        "note": o.note,
        "transcript": o.turns,
        "task": o.task,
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

impl Env for ChatEnv<'_> {
    /// 项目里的工具：读的四个不碰库；交出去、接回来要记一笔（接回来种了报告就在后台补向量）
    fn project(&self, name: &str, input: &Value) -> Result<crate::project::handoff::Said, String> {
        use crate::project::handoff;
        let p = self.project.as_ref().ok_or("这段对话不在项目里。")?;
        let f = self.files.as_deref().ok_or_else(|| format!("项目「{}」的主文件夹 {} 不在了。", p.name, p.root))?;
        let now = crate::text::now_iso();
        match name {
            "handoff_write" => self.state.with_db(|c| handoff::write(c, p, f, input, &now)),
            "takeover_read" => {
                let (said, planted) = self.state.with_db(|c| handoff::take(c, &self.state.paths.root, p, f, input, &now))?;
                if planted {
                    (self.backfill)();
                }
                Ok(said)
            }
            "inbox_list" => self.state.with_db(|c| crate::project::inbox::call(c, &self.state.paths, p, name, input, &now)).map(|text| handoff::Said { text, card: None }),
            "inbox_plant" => {
                let text = self.state.with_db(|c| crate::project::inbox::call(c, &self.state.paths, p, name, input, &now))?;
                (self.backfill)();
                Ok(handoff::Said { text, card: None })
            }
            _ => crate::project::read::call(f, name, input).map(|text| handoff::Said { text, card: None }),
        }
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
        self.engine.get_or_init(|| (self.make_engine)()).call(name, input, vision, &stop)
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
                let how = crate::web::FetchArgs { fresh: ask.fresh, render: ask.render };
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
        crate::web::find(self.web(), self.state, url, query, under, max_hits, self.conversation.as_deref(), self.cancel)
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

/// 这一回用哪个预设：角色指定了预设就用它，不然用「对话」那一格的；子代理用「子代理」那一格的
fn picks(app: &AppHandle, state: &AppState, role: &Role) -> (Pick, Pick) {
    let m = role.model.trim();
    crate::gateway::commands::picks(app, state, (!m.is_empty()).then_some(m))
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

pub fn ready(app: &AppHandle, state: &AppState, p: Provider) -> bool {
    !crate::agent::use_real_model() || crate::gateway::commands::ready(app, state, p)
}

// ---------- 跑一回 ----------

/// 在后台开始回答。`author` 是这一句请的角色（`@`），空的就是对话的角色
pub fn start(app: &AppHandle, conv: &str, author: &str) -> Result<(), String> {
    let runs: tauri::State<Runs> = app.state();
    let view = Arc::new(Mutex::new(LiveView { run: crate::common::new_uid()?, author: author.into(), started_at: crate::text::now_iso(), ..Default::default() }));
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut live = runs.live.lock().map_err(|_| "内部错误".to_string())?;
        if live.contains_key(conv) {
            return Err("上一句还在回答。等它答完，或者先点停。".into());
        }
        live.insert(conv.to_string(), Live { view: view.clone(), cancel: cancel.clone() });
    }
    let (app, conv, author) = (app.clone(), conv.to_string(), author.to_string());
    std::thread::spawn(move || {
        let body = answer(&app, &conv, &view, &cancel).unwrap_or_else(|e| json!({ "steps": [], "paragraphs": [], "ending": Ending::Error, "note": e }));
        let state: tauri::State<AppState> = app.state();
        if let Err(e) = state.with_db(|c| store::add_message(c, &conv, &author, &body, &crate::text::now_iso())) {
            eprintln!("存不进回答：{e}");
        }
        let runs: tauri::State<Runs> = app.state();
        if let Ok(mut live) = runs.live.lock() {
            live.remove(&conv);
        }
    });
    Ok(())
}

fn answer(app: &AppHandle, conv_uid: &str, view: &Arc<Mutex<LiveView>>, cancel: &AtomicBool) -> Result<Value, String> {
    let state: tauri::State<AppState> = app.state();
    let (conv, main_role, kbs, project) = state.with_db(|c| {
        let conv = store::get(c, conv_uid)?;
        let role = store::role_get(c, &conv.role).or_else(|_| store::role_get(c, "pith"))?;
        Ok((conv, role, crate::kb::store::kbs_list(c)?, crate::project::store::of_conversation(c, conv_uid)?))
    })?;
    let (main, strong) = picks(app, &state, &main_role);
    if !ready(app, &state, main.model.provider) {
        return Err(crate::gateway::commands::not_ready(main.model.provider));
    }
    let model = build(app, &state, main)?;
    let strong_model = build(app, &state, strong)?;
    let mut meter = Meter::new(&state.paths.root, crate::agent::budget(&state), crate::research::commands::settings(&state).prices);
    meter.free = crate::gateway::commands::free(&state);
    let provider = main.model.provider;
    // 项目里的对话：项目的文件夹（读过的文件记在这里）；引擎工具的 FILE-n 只认这段对话勾的库和项目引用的库（勾的是空 = 全部）
    let files = project.as_ref().and_then(|p| crate::project::read::Files::of(p).ok()).map(Arc::new);
    let mut scope_kbs = conv.kbs.clone();
    if !scope_kbs.is_empty() {
        scope_kbs.extend(project.iter().flat_map(|p| p.kbs.iter().cloned()).filter(|k| !conv.kbs.contains(k)));
    }
    let scope = crate::engines::Scope { kbs: scope_kbs, files: files.clone() };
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
    };
    let sink = |e: Event| {
        if let Ok(mut v) = view.lock() {
            match e {
                Event::Step(s) => v.steps.push(s),
                Event::Text(t) => v.text.push_str(&t),
                Event::Reset => v.text.clear(),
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
    // 以前几回的页图从文件读回来（对话里只记了 SHA-256）
    let mut past = history(&conv);
    crate::gateway::images::hydrate(&mut past, &state.paths.chat_images);
    // 项目里的对话：工具箱里没有 project_init，系统提示多一块项目层（2.0.0）
    let toolbox = Toolbox::for_chat(project.is_some());
    let layer = project.as_ref().map(|p| crate::project::context::system_block(p, &crate::project::init::Templates::builtin().kinds()));
    let outcome = harness::run(&ctx, &prompt::system_for(&main_role, &toolbox, layer.as_deref()), &toolbox, past, "chat");
    let kb = conv.kbs.first().and_then(|u| kbs.iter().find(|k| &k.uid == u)).map(|k| (k.uid.as_str(), k.name.as_str()));
    let cites = state.with_db(|c| cite::cites(c, &cite::handles(&outcome.text)))?;
    drop(env);
    Ok(reply_body(&outcome, main.model.label, kb, &cites))
}
