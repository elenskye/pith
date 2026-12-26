//! 文献库里的 PDF 都能搜：
//!
//! - **后台读**（`start`）：一条线程，一份一份、一页一页读文献库里的 PDF（文字页直接取，扫描页本机识别，不联网、不花钱），
//!   读一页存一页（`pdf::store`）；能停（设置里「暂停」，记在设置里，重开 App 也是停着的），关了 App 再开从下一页接着读；
//!   没有要读的就每分钟看一次有没有新加的。读的时候不拿数据库的锁，只有存一页时拿一下。
//! - **按词找**：`search.pdf_fts(body)`，rowid = `pdftext.pages.id`；分词和查询改写用文献库的（中文二元组、西文前缀）。
//!   `search.db` 重建了（版本变了）就从 `pdf-text.db` 重建这张表，不用重读 PDF。
//! - **文献库搜索**并进命中的页：哪篇、第几页（页标签）、那一页里的一句（`doc_hits`、`search`）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use engine_pdf::{Cancel, Content, Document, Ocr, OcrOptions, ReadOptions};
use rusqlite::{Connection, params};
use serde::Serialize;

use super::store::{self, LIBRARY_PDFS};
use super::{PageText, Source};
use crate::common::{Tx, err, ids};
use crate::search::DocRef;

const FTS: &str = "CREATE VIRTUAL TABLE IF NOT EXISTS search.pdf_fts USING fts5(body, tokenize = 'unicode61 remove_diacritics 2')";
/// 暂停记在设置里
pub const PAUSED_KEY: &str = "pdf.index.paused";
/// 旧版引擎读碎的 PDF 标回重读（`store::reread_fragmented`）做过一次就记下，不每次启动都翻一遍
const REREAD_KEY: &str = "pdf.index.reread_fragmented";

/// 有字的页才进索引
const INDEXED: &str = "SELECT id FROM pdftext.pages WHERE text != '' ORDER BY id";

/// 表不在就建；和 `pdf-text.db` 对不上就重建。返回是否重建了
pub fn ensure(c: &Connection) -> Result<bool, String> {
    if !store::ready(c) {
        return Ok(false);
    }
    c.execute_batch(FTS).map_err(err)?;
    let want = ids(c, INDEXED)?;
    let have = ids(c, "SELECT rowid FROM search.pdf_fts ORDER BY rowid").unwrap_or_default();
    if have == want {
        return Ok(false);
    }
    let tx = Tx::begin(c)?;
    tx.execute_batch(&format!("DROP TABLE IF EXISTS search.pdf_fts; {FTS};")).map_err(err)?;
    let rows: Vec<(i64, String)> = {
        let mut st = tx.prepare("SELECT id, text FROM pdftext.pages WHERE text != '' ORDER BY id").map_err(err)?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    {
        let mut ins = tx.prepare("INSERT INTO search.pdf_fts (rowid, body) VALUES (?1, ?2)").map_err(err)?;
        for (id, text) in &rows {
            ins.execute(params![id, crate::search::index_text(text)]).map_err(err)?;
        }
    }
    crate::search::refolded(&tx, "pdf_fts", None)?;
    tx.commit()?;
    Ok(true)
}

/// 折叠规则升级后重写一批（`search::refold`）
pub(crate) fn refold(c: &Connection, after: i64) -> Result<Option<i64>, String> {
    if !store::ready(c) {
        return Err("PDF 文字库没有打开".into());
    }
    c.execute_batch(FTS).map_err(err)?;
    let mut st = c.prepare("SELECT id, text FROM pdftext.pages WHERE id > ?1 AND text != '' ORDER BY id LIMIT ?2").map_err(err)?;
    let rows: Vec<(i64, String)> = st.query_map(params![after, crate::search::REFOLD_BATCH], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    for (id, text) in &rows {
        c.execute("DELETE FROM search.pdf_fts WHERE rowid = ?1", [id]).map_err(err)?;
        c.execute("INSERT INTO search.pdf_fts (rowid, body) VALUES (?1, ?2)", params![id, crate::search::index_text(text)]).map_err(err)?;
    }
    Ok(rows.last().map(|r| r.0))
}

/// 存一页并进索引（搜索索引挂不上也照样存字）
pub fn put(c: &Connection, sha256: &str, p: &PageText, now: &str) -> Result<(), String> {
    let id = store::put_page(c, sha256, p, now)?;
    let _ = c.execute("DELETE FROM search.pdf_fts WHERE rowid = ?1", [id]);
    if !p.text.trim().is_empty() {
        let _ = c.execute_batch(FTS);
        let _ = c.execute("INSERT INTO search.pdf_fts (rowid, body) VALUES (?1, ?2)", params![id, crate::search::index_text(&p.text)]);
    }
    Ok(())
}

// ---------- 找 ----------

/// 命中的一页
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageHit {
    pub attachment_id: i64,
    pub item_id: Option<i64>,
    /// 物理页码，从 1 起
    pub page: u32,
    pub label: Option<String>,
    /// 那一页里命中的地方前后几十个字
    pub snippet: String,
    /// bm25（越小越相关）
    #[serde(skip)]
    pub rank: f64,
}

/// 按词找 PDF 里的字，最相关的 `limit` 页（一个附件可以有几页）
pub fn search(c: &Connection, q: &str, limit: usize) -> Result<Vec<PageHit>, String> {
    let p = crate::search::parse_query(q);
    if p.fts.is_empty() || !store::ready(c) {
        return Ok(Vec::new());
    }
    let has_fts = c.query_row("SELECT 1 FROM search.sqlite_master WHERE name = 'pdf_fts'", [], |_| Ok(())).is_ok();
    if !has_fts {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT x.attachment_id, x.item_id, pg.page, pg.label, pg.text, h.r
           FROM (SELECT rowid AS id, bm25(pdf_fts) AS r FROM search.pdf_fts WHERE pdf_fts MATCH ?1 ORDER BY r LIMIT ?2) h
           JOIN pdftext.pages pg ON pg.id = h.id
           JOIN ({LIBRARY_PDFS}) x ON x.sha256 = pg.sha256
          ORDER BY h.r, x.attachment_id"
    );
    let mut st = c.prepare(&sql).map_err(err)?;
    let rows = st
        .query_map(params![p.expr(), (limit * 4) as i64], |r| {
            let text: String = r.get(4)?;
            Ok(PageHit { attachment_id: r.get(0)?, item_id: r.get(1)?, page: r.get::<_, i64>(2)? as u32, label: r.get(3)?, snippet: snippet(&text, q), rank: r.get(5)? })
        })
        .map_err(|e| format!("搜索 PDF 失败：{e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("搜索 PDF 失败：{e}"))?;
    Ok(rows.into_iter().take(limit).collect())
}

/// 文献库列表用：每篇文献（或独立附件）最相关的那一页，和一共几页命中
pub fn doc_hits(c: &Connection, q: &str) -> Result<HashMap<DocRef, (PageHit, usize)>, String> {
    let mut out: HashMap<DocRef, (PageHit, usize)> = HashMap::new();
    for h in search(c, q, 400)? {
        let d = match h.item_id {
            Some(i) => DocRef::item(i),
            None => DocRef::attachment(h.attachment_id),
        };
        match out.get_mut(&d) {
            Some((_, n)) => *n += 1,
            None => {
                out.insert(d, (h, 1));
            }
        }
    }
    Ok(out)
}

/// 那一页里第一个命中的词前后各约 40 个字（换行并成空格；中文之间的换行去掉）
pub fn snippet(text: &str, q: &str) -> String {
    let chars: Vec<char> = flatten(text).chars().collect();
    let (i, n) = crate::search::locate(&chars, q).unwrap_or((0, 0));
    let start = i.saturating_sub(40);
    let end = (i + n + 40).min(chars.len());
    let mut s: String = chars[start..end].iter().collect();
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s.trim().to_string()
}

fn flatten(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            let prev = out.chars().last().unwrap_or(' ');
            // 中文和中文之间的换行（行尾断开的词）不加空格
            if !(is_wide(prev) && is_wide(ch)) {
                out.push(' ');
            }
        }
        space = false;
        out.push(ch);
    }
    out
}

fn is_wide(c: char) -> bool {
    (c as u32) >= 0x2E80
}

// ---------- 后台读 ----------

/// 读到哪了：给设置页看
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Current {
    pub title: String,
    pub page: u32,
    pub pages: u32,
    /// 正在本机识别这一页（扫描页）
    pub ocr: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    #[serde(flatten)]
    pub counts: store::Counts,
    pub paused: bool,
    pub current: Option<Current>,
    /// 第一次加载识别模型（要十几秒）
    pub warming: bool,
    /// 后台读不了（`pdf-text.db` 打不开之类）
    pub error: Option<String>,
}

/// 后台读的开关和进度（App 里一份）
#[derive(Default)]
pub struct Indexer {
    paused: AtomicBool,
    current: Mutex<Option<Current>>,
    warming: AtomicBool,
    error: Mutex<Option<String>>,
    wake: (Mutex<bool>, Condvar),
    started: AtomicBool,
}

impl Indexer {
    pub fn status(&self, c: &Connection) -> Status {
        let (counts, error) = match store::counts(c) {
            Ok(n) => (n, self.error.lock().ok().and_then(|e| e.clone())),
            Err(e) => (store::Counts::default(), Some(e)),
        };
        Status { counts, paused: self.paused.load(Ordering::SeqCst), current: self.current.lock().ok().and_then(|c| c.clone()), warming: self.warming.load(Ordering::SeqCst), error }
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
        if paused && let Ok(mut c) = self.current.lock() {
            *c = None;
        }
        self.nudge();
    }

    /// 有新的 PDF 了、或者不停了：别等一分钟
    pub fn nudge(&self) {
        let (m, cv) = &self.wake;
        if let Ok(mut w) = m.lock() {
            *w = true;
            cv.notify_all();
        }
    }

    fn sleep(&self, d: Duration) {
        let (m, cv) = &self.wake;
        if let Ok(mut w) = m.lock() {
            if !*w {
                w = cv.wait_timeout(w, d).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
            }
            *w = false;
        }
    }

    fn set_current(&self, cur: Option<Current>) {
        if let Ok(mut c) = self.current.lock() {
            *c = cur;
        }
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
}

/// 读一份：从 `todo.from` 页接着读到最后一页（暂停了就停在这一页之后）。返回读完了没有
pub fn read_one(db: &impl crate::kb::Db, paths: &crate::paths::DataPaths, ix: &Indexer, todo: &store::Todo) -> Result<bool, String> {
    let now = crate::text::now_iso;
    let path = match (todo.attachment_id, todo.file) {
        (Some(a), _) => db.with(|c| match crate::library::attachment_target(c, &crate::studio::resolve(c, &paths.root), a)? {
            crate::library::Openable::File(p) => Ok(p),
            _ => Err("不是文件".into()),
        }),
        // Sources 里的本机 PDF：存进来的那一份
        (None, Some(id)) => db.with(|c| match crate::kb::files::file(c, id)? {
            Some(f) => crate::kb::files::stored_in(c, &paths.root, &f),
            None => Err("原文里没有这份 PDF".into()),
        }),
        (None, None) => Err("不知道读哪一份".into()),
    };
    // 找不到文件、或者那里已经不是这份内容：记「暂缺」（文件回来再排，`store::missing_back`）
    let path = match path {
        Ok(p) if crate::originals::hash_is(&p, &todo.sha256) => p,
        Ok(_) => {
            db.with(|c| store::finish(c, &todo.sha256, "missing", Some("文件换了内容"), &now()))?;
            return Ok(true);
        }
        Err(e) => {
            db.with(|c| store::finish(c, &todo.sha256, "missing", Some(&e), &now()))?;
            return Ok(true);
        }
    };
    let doc = match Document::open(&path) {
        Ok(d) => d,
        Err(e) => {
            let status = if matches!(e, engine_pdf::Error::Locked | engine_pdf::Error::WrongPassword) { "locked" } else { "failed" };
            db.with(|c| store::finish(c, &todo.sha256, status, Some(&e.to_string()), &now()))?;
            return Ok(true);
        }
    };
    let total = doc.page_count();
    let chapters = crate::kb::pdf::chapters(&doc.outline());
    db.with(|c| {
        store::begin(c, &todo.sha256, total, &now())?;
        store::put_outline(c, &todo.sha256, &chapters)
    })?;
    let opts = ReadOptions { ocr: Ocr::Off, render: None, ..Default::default() };
    let ocr = OcrOptions::default();
    let cancel = Cancel::new();
    for index in todo.from..=total {
        if ix.paused() {
            ix.set_current(None);
            return Ok(false);
        }
        ix.set_current(Some(Current { title: todo.title.clone(), page: index, pages: total, ocr: false }));
        let page = engine_pdf::read(&doc, &[index], &opts, &cancel).map_err(|e| e.to_string())?.pop();
        let Some(p) = page else { continue };
        let (source, mut text) = match p.content {
            Content::Text(t) => (Source::Text, t),
            Content::SearchableText(t) => (Source::Ocr, t),
            Content::Ocr(o) => (Source::Ocr, o.text),
            Content::Blank => (Source::Blank, String::new()),
            Content::NoText { partial, .. } => (Source::NoText, partial),
            Content::Failed(_) => (Source::Failed, String::new()),
        };
        let mut source = source;
        if source == Source::NoText {
            ix.set_current(Some(Current { title: todo.title.clone(), page: index, pages: total, ocr: true }));
            ix.warming.store(!super::ocr_warm(), Ordering::SeqCst);
            let r = doc.ocr(index, &ocr);
            super::set_ocr_warm();
            ix.warming.store(false, Ordering::SeqCst);
            let mut lines = Vec::new();
            if let Ok(r) = r
                && !r.text.trim().is_empty()
            {
                source = Source::Ocr;
                text = r.text;
                lines = r.lines.iter().map(store::LineBox::of).collect();
            }
            // 识别出的行和框也存下（引用点开时亮扫描页上的那一段，不用再识别一次）
            if !lines.is_empty() {
                db.with(|c| store::put_lines(c, &todo.sha256, index, &lines))?;
            }
        }
        let pt = PageText { index, label: p.label, source, text: super::tidy(&text) };
        db.with(|c| put(c, &todo.sha256, &pt, &now()))?;
    }
    // 读的时候文件被换了：这一轮的字不要，从头再排
    if !crate::originals::hash_is(&path, &todo.sha256) {
        db.with(|c| {
            for id in store::forget(c, &todo.sha256)? {
                let _ = c.execute("DELETE FROM search.pdf_fts WHERE rowid = ?1", [id]);
            }
            Ok(())
        })?;
        ix.set_current(None);
        return Ok(true);
    }
    db.with(|c| store::finish(c, &todo.sha256, "done", None, &now()))?;
    if let Err(e) = crate::kb::pdf::on_pdf_ready(db, &todo.sha256) {
        eprintln!("PDF 原文同步失败：{e}");
    }
    ix.set_current(None);
    Ok(true)
}

/// 后台读字让着前台：这条线程照 macOS 的 utility 档跑（省电、不抢打开 App、翻页、回答的 CPU；本机识别也跟着降）
fn lower_priority() {
    #[cfg(target_os = "macos")]
    // SAFETY: 只改调用它的这条线程自己的 QoS，参数是系统定义的常量；失败（返回非 0）就照原来的档跑
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
}

/// 旧版引擎读碎的 PDF 标回重读，只做一次（1.3.1，engine-pdf v1.0.2）
pub fn reread_once(c: &Connection) -> Result<usize, String> {
    if !store::ready(c) || crate::metadata::setting(c, REREAD_KEY)?.as_deref() == Some("1.0.2") {
        return Ok(0);
    }
    let n = store::reread_fragmented(c)?;
    crate::metadata::put_setting(c, REREAD_KEY, Some("1.0.2"))?;
    Ok(n)
}

/// 起后台线程（App 启动时一次）
pub fn start(app: &crate::AppHandle, ix: Arc<Indexer>) {
    use tauri::Manager;
    if ix.started.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::Builder::new()
        .name("pith-pdf-index".into())
        .spawn(move || {
            lower_priority();
            let state = app.state::<crate::AppState>();
            ix.paused.store(state.with_db(|c| crate::metadata::setting(c, PAUSED_KEY)).ok().flatten().as_deref() == Some("1"), Ordering::SeqCst);
            // 启动时别和打开 App 抢
            ix.sleep(Duration::from_secs(5));
            let _ = state.with_db(|c| reread_once(c));
            // 暂停读 PDF 也照做：重写的是已有的索引
            crate::search::refold(&*state);
            loop {
                if ix.paused() {
                    ix.sleep(Duration::from_secs(60));
                    continue;
                }
                let todo = match state.with_db(|c| if store::ready(c) { store::next(c) } else { Err("PDF 文字库没有打开".into()) }) {
                    Ok(t) => t,
                    Err(e) => {
                        if let Ok(mut x) = ix.error.lock() {
                            *x = Some(e);
                        }
                        ix.sleep(Duration::from_secs(60));
                        continue;
                    }
                };
                let Some(todo) = todo else {
                    ix.sleep(Duration::from_secs(60));
                    continue;
                };
                match read_one(&*state, &state.paths, &ix, &todo) {
                    Ok(true) => crate::kb::index::start(&app),
                    Ok(false) => {}
                    Err(e) => {
                        eprintln!("读 PDF 的字失败（{}）：{e}", todo.title);
                        let _ = state.with_db(|c| store::finish(c, &todo.sha256, "failed", Some(&e), &crate::text::now_iso()));
                    }
                }
            }
        })
        .ok();
}
