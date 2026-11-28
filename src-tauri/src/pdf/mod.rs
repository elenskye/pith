//! PDF 都交给 engine-pdf（1.2.0，`decisions/0042`）。这里只是 Pith 这边的接线：每页的字（文字页直接取，
//! 扫描页本机 Vision 识别，不联网、不花钱）、页数、Mathpix 的选项、记账用的名字。
//!
//! - 页码一律是原文件的物理页码（从 1 起），页标签另给（显示用）。
//! - 引擎的 `Document` 不跨线程：在哪条线程开就在哪条线程用完。
//! - 整份正文里页和页之间放一个换页符（`PAGE_BREAK`，和 pdftotext 一样），切块时按它分页、记页码。

use std::sync::atomic::{AtomicBool, Ordering};

use engine_pdf::{Cancel, Content, Document, Flow, Ocr, OcrOptions, ReadOptions};
use serde::Serialize;

pub mod index;
pub mod mathpix;
pub mod store;
pub mod tools;

/// 换页符：整份正文里页和页之间
pub const PAGE_BREAK: char = '\u{000C}';

/// 一页的字从哪来
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// 文字层
    Text,
    /// 本机识别（含引擎以前写进 PDF 的识别层）
    Ocr,
    /// 空白页
    Blank,
    /// 有画面但没取到字（扫描页没识别、识别不出来）
    NoText,
    /// 这一页读失败
    Failed,
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Source::Text => "text",
            Source::Ocr => "ocr",
            Source::Blank => "blank",
            Source::NoText => "no_text",
            Source::Failed => "failed",
        }
    }

    pub fn from_key(k: &str) -> Source {
        match k {
            "text" => Source::Text,
            "ocr" => Source::Ocr,
            "blank" => Source::Blank,
            "failed" => Source::Failed,
            _ => Source::NoText,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageText {
    /// 物理页码，从 1 起
    pub index: u32,
    pub label: Option<String>,
    pub source: Source,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pages {
    pub total: u32,
    pub pages: Vec<PageText>,
    /// 扫描页太多、这次没识别的（物理页码）
    pub not_recognized: Vec<u32>,
    /// 中途停了（`stop`）：`pages` 只是前面读到的
    pub stopped: bool,
}

impl Pages {
    /// 整份正文：每页整理过，页和页之间一个换页符
    pub fn joined(&self) -> String {
        let mut out = String::new();
        for (i, p) in self.pages.iter().enumerate() {
            if i > 0 {
                out.push(PAGE_BREAK);
                out.push('\n');
            }
            out.push_str(&tidy(&p.text));
        }
        out
    }

    /// 有字的页数（文字层或识别出来的）
    pub fn with_text(&self) -> usize {
        self.pages.iter().filter(|p| matches!(p.source, Source::Text | Source::Ocr) && !p.text.trim().is_empty()).count()
    }
}

/// 每行去掉两头的空格，连续空行并成一个（和 `research/content.rs` 的整理一样）
pub fn tidy(text: &str) -> String {
    crate::research::content::tidy(text)
}

pub fn open(bytes: &[u8]) -> Result<Document, String> {
    Document::from_bytes(bytes).map_err(|e| e.to_string())
}

pub fn page_count(bytes: &[u8]) -> Result<u32, String> {
    Ok(open(bytes)?.page_count())
}

/// 读整份：先取每页的文字层（不画图），再把没字的页按顺序在本机识别，最多 `ocr_limit` 页（0 = 不识别）。
/// `stop` 置上就停下，交回已经读到的（`stopped`）。
pub fn pages(bytes: &[u8], ocr_limit: usize, stop: &AtomicBool) -> Result<Pages, String> {
    let doc = open(bytes)?;
    pages_of(&doc, ocr_limit, stop, &mut |_, _| {})
}

/// 同 `pages`，每读完（或识别完）一页报一次（第几页、一共几页）
pub fn pages_of(doc: &Document, ocr_limit: usize, stop: &AtomicBool, progress: &mut dyn FnMut(u32, u32)) -> Result<Pages, String> {
    let total = doc.page_count();
    let all: Vec<u32> = (1..=total).collect();
    let opts = ReadOptions { ocr: Ocr::Off, render: None, ..Default::default() };
    let mut out = Pages { total, ..Default::default() };
    let mut need: Vec<usize> = Vec::new();
    engine_pdf::read_each(doc, &all, &opts, &Cancel::new(), |p| {
        let (source, text) = match p.content {
            Content::Text(t) => (Source::Text, t),
            Content::SearchableText(t) => (Source::Ocr, t),
            Content::Ocr(o) => (Source::Ocr, o.text),
            Content::Blank => (Source::Blank, String::new()),
            Content::NoText { reason, partial } => {
                if reason != engine_pdf::NoTextReason::NothingRecognized {
                    need.push(out.pages.len());
                }
                (Source::NoText, partial)
            }
            Content::Failed(_) => (Source::Failed, String::new()),
        };
        out.pages.push(PageText { index: p.index, label: p.label, source, text });
        if source != Source::NoText {
            progress(p.index, total);
        }
        if stop.load(Ordering::SeqCst) { Flow::Stop } else { Flow::Continue }
    })
    .map_err(|e| e.to_string())?;
    if stop.load(Ordering::SeqCst) {
        out.stopped = true;
        return Ok(out);
    }
    let ocr = OcrOptions::default();
    for (n, &i) in need.iter().enumerate() {
        let index = out.pages[i].index;
        if n >= ocr_limit {
            out.not_recognized.push(index);
            continue;
        }
        if stop.load(Ordering::SeqCst) {
            out.stopped = true;
            return Ok(out);
        }
        // 识别失败的一页不挡别的页
        if let Ok(r) = doc.ocr(index, &ocr)
            && !r.lines.is_empty()
            && !r.text.trim().is_empty()
        {
            out.pages[i].source = Source::Ocr;
            out.pages[i].text = r.text;
        }
        progress(index, total);
    }
    Ok(out)
}

/// 下载、取回的 PDF 最多现场识别这么多页扫描页（第一次加载识别模型要十几秒，之后每页约半秒）
pub const FETCH_OCR_PAGES: usize = 40;

/// 下载来的 PDF 的正文（事实调查、联网、概念研究的「查文献库」）：页和页之间换页符；
/// 一个字都没有返回原因；扫描页太多没识别完的在末尾说一声。
pub fn fetched_text(bytes: &[u8]) -> Result<String, String> {
    let never = AtomicBool::new(false);
    let p = pages(bytes, FETCH_OCR_PAGES, &never)?;
    if p.with_text() == 0 {
        return Err(if p.pages.iter().all(|x| x.source == Source::Failed) {
            "PDF 读不了：每一页都读失败".into()
        } else if p.pages.iter().any(|x| x.source == Source::NoText) {
            "PDF 里没有文字，本机也没识别出字（可能是扫描件里只有图）".into()
        } else {
            "PDF 里没有文字（空白页）".into()
        });
    }
    let mut text = p.joined();
    if let (Some(a), Some(b)) = (p.not_recognized.first(), p.not_recognized.last()) {
        text.push_str(&format!("\n（第 {a}–{b} 页里还有 {} 页扫描页这次没有识别。）\n", p.not_recognized.len()));
    }
    Ok(text)
}

/// 记进 engine 共用账本时用的 App 名：正式版「Pith」，开发版、测试、指定了数据目录的「Pith（测试）」。
/// Pith 的用量只算自己名字的那几行。
pub fn app_name() -> &'static str {
    if crate::paths::is_dev() || std::env::var_os(crate::paths::DATA_DIR_ENV).is_some_and(|v| !v.is_empty()) { "Pith（测试）" } else { "Pith" }
}

/// engine 的共用账本：正式版、开发版都是共用的那份（真花的钱各 App 合计）；`cargo test` 放在数据目录里，不碰共用的
pub fn ledger(data_dir: &std::path::Path) -> engine_pdf::mathpix::spend::Ledger {
    if cfg!(test) { engine_pdf::mathpix::spend::Ledger::At(data_dir.join("engine-ledger")) } else { engine_pdf::mathpix::spend::Ledger::Shared }
}

/// 进程里用过本机识别没有（第一次加载识别模型要十几秒，界面说「准备识别」）
static OCR_WARM: AtomicBool = AtomicBool::new(false);

pub fn ocr_warm() -> bool {
    OCR_WARM.load(Ordering::SeqCst)
}

pub fn set_ocr_warm() {
    OCR_WARM.store(true, Ordering::SeqCst);
}

// ---------- App 里 ----------

/// 打开 `pdf-text.db`（挂到主连接上）、对上它的搜索索引。都是派生数据：失败不挡启动
pub fn attach(c: &rusqlite::Connection, paths: &crate::paths::DataPaths) {
    match store::attach(c, &paths.pdf_text_db).and_then(|_| index::ensure(c)) {
        Ok(true) => eprintln!("PDF 的搜索索引已重建"),
        Ok(false) => {}
        Err(e) => eprintln!("PDF 文字库不可用：{e}"),
    }
}

/// 起后台读 PDF 的线程
pub fn manage(app: &tauri::App) {
    use tauri::Manager;
    let ix = std::sync::Arc::new(index::Indexer::default());
    app.manage(ix.clone());
    index::start(app.handle(), ix);
}

/// 设置 › 知识库与检索：文献库的 PDF 读到哪了
#[tauri::command(async)]
pub fn pdf_index_status(state: tauri::State<crate::AppState>, ix: tauri::State<std::sync::Arc<index::Indexer>>) -> Result<index::Status, String> {
    state.with_db(|c| Ok(ix.status(c)))
}

/// 暂停 / 接着读（记在设置里，重开 App 照旧）
#[tauri::command(async)]
pub fn pdf_index_pause(state: tauri::State<crate::AppState>, ix: tauri::State<std::sync::Arc<index::Indexer>>, paused: bool) -> Result<index::Status, String> {
    state.with_db(|c| crate::metadata::put_setting(c, index::PAUSED_KEY, Some(if paused { "1" } else { "0" })))?;
    ix.set_paused(paused);
    state.with_db(|c| Ok(ix.status(c)))
}

#[cfg(test)]
mod tests;
