//! 原文阅读和索引的 IPC。

use std::sync::Arc;

use rusqlite::{OptionalExtension, params};
use tauri::State;

use crate::common::err;
use crate::{AppHandle, AppState};
use super::{cite::Handle, files, index::{self, Indexer, IndexStatus}, pdf as pdfkb, read::{self, View}, store::{self, Material}};

#[tauri::command]
pub fn kb_material(state: State<AppState>, uid: String) -> Result<Material, String> {
    state.with_db(|c| store::material_get(c, &uid))
}

/// 本机文件这份材料的原文件（路径、格式、元数据）；不是本机文件是 None
#[tauri::command]
pub fn kb_file_info(state: State<AppState>, material: String) -> Result<Option<files::FileRow>, String> {
    state.with_db(|c| files::of_material(c, &material))
}

/// 「打开原文件」：用系统默认的程序开（Word 的在 Word 里开）；原文件不在了开存进来的那一份
#[tauri::command(async)]
pub fn kb_open_file(app: AppHandle, state: State<AppState>, material: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let path = state.with_db(|c| files::open_target(c, &state.paths.root, &material))?;
    app.opener().open_path(path.display().to_string(), None::<&str>).map_err(|e| format!("打不开：{e}"))
}

/// 阅读器里亮出一块（引用的「在阅读器里打开」）：那一页上这一段的框
#[tauri::command(async)]
/// 文献库的 PDF、Sources 里的本机 PDF（1.3.0 第 5 期，附件号是 0）都行。扫描页用后台读字时存下的识别行，没存过现识别一次存下
pub fn kb_passage_marks(state: State<AppState>, passage: i64) -> Result<pdfkb::Marks, String> {
    let (p, path, sha) = state.with_db(|c| {
        let p = super::passages::get(c, passage)?.ok_or("这一段不在了。")?;
        if p.pdf_page.is_none() {
            return Err("这一段不是从 PDF 来的。".to_string());
        }
        let (path, sha) = pdfkb::passage_pdf(c, &state.paths, &p)?;
        Ok((p, path, sha))
    })?;
    let (a, page) = (p.attachment.unwrap_or_default(), p.pdf_page.unwrap_or(1));
    let doc = engine_pdf::Document::open(&path).map_err(|e| e.to_string())?;
    let at = page.max(1) as u32;
    let mut lines = || match state.with_db(|c| crate::pdf::store::lines(c, &sha, at)).ok().flatten() {
        Some(l) => l,
        None => {
            let l = pdfkb::ocr_lines(&doc, at);
            if !l.is_empty() {
                let _ = state.with_db(|c| crate::pdf::store::put_lines(c, &sha, at, &l));
            }
            l
        }
    };
    Ok(pdfkb::passage_marks_with(&doc, a, page, &p.text, &mut lines))
}

// ---------- 阅读器里看Sources 里的本机 PDF（1.3.0 第 5 期：只看，不能标注；导入文献库以后能标注） ----------

/// 本机 PDF 这一行和存进来的那一份（还在知识库里的才给）
fn kb_pdf(state: &AppState, file: i64) -> Result<(files::FileRow, std::path::PathBuf, Option<String>), String> {
    state.with_db(|c| {
        let f = files::file(c, file)?.filter(|f| f.format == "pdf").ok_or("原文里没有这份 PDF。")?;
        let uid = files::material_of(c, &f)?.ok_or("这份 PDF 已经不在原文里了。")?;
        let title = store::material_get(c, &uid).map(|m| m.title).ok();
        let path = files::stored_in(c, &state.paths.root, &f)?;
        Ok((f, path, title))
    })
}

#[tauri::command(async)]
pub fn kb_file_reader(state: State<AppState>, file: i64, sha256: String) -> Result<crate::reader::ReaderDoc, String> {
    let (f, _, title) = kb_pdf(&state, file)?;
    let reading = state.with_db(|c| crate::reader::local_state(c, &sha256))?;
    Ok(crate::reader::ReaderDoc {
        id: f.id,
        title: title.unwrap_or(f.name),
        parent: None,
        size: Some(f.bytes),
        readonly: Some("Sources 里的 PDF 为只读。".into()),
        state: reading,
        file_sha256: Some(sha256),
    })
}

#[tauri::command(async)]
pub fn kb_file_save_state(state: State<AppState>, sha256: String, reading: serde_json::Value) -> Result<(), String> {
    state.with_db(|c| crate::reader::local_save_state(c, &sha256, &reading))
}

/// 阅读器里查找（照文献库的 PDF：后台读好的字先挑页，引擎的 find）
#[tauri::command(async)]
pub fn kb_file_find(state: State<AppState>, file: i64, query: String) -> Result<engine_pdf::find::Found<engine_pdf::find::Location>, String> {
    let (f, path, _) = kb_pdf(&state, file)?;
    let pages = state.with_db(|c| crate::pdf::store::pages(c, &f.sha256, true)).ok().flatten();
    let doc = engine_pdf::Document::open(&path).map_err(|e| format!("PDF 打不开：{e}"))?;
    let list = crate::reader::find::candidates(doc.page_count(), pages.as_deref(), &query);
    crate::reader::find::find(&doc, &list, &query, 300)
}

/// PDF 文件自带的标注（PDF.js 画、列表里只读）
#[tauri::command(async)]
pub fn kb_file_pdf_annotations(state: State<AppState>, file: i64, page: u32) -> Result<Vec<engine_pdf::edit::Annotation>, String> {
    let (_, path, _) = kb_pdf(&state, file)?;
    let bytes = std::fs::read(&path).map_err(|e| format!("读不了 PDF 文件：{e}"))?;
    crate::reader::copy::open(&bytes, None)?.annotations(page).map_err(|e| e.to_string())
}

/// 用系统程序打开（原文件还在开原文件，不在了开存进来的那一份）
#[tauri::command(async)]
pub fn kb_file_open(app: AppHandle, state: State<AppState>, file: i64) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let (f, stored, _) = kb_pdf(&state, file)?;
    let original = std::path::PathBuf::from(&f.path);
    let path = if original.is_file() { original } else { stored };
    app.opener().open_path(path.display().to_string(), None::<&str>).map_err(|e| format!("打不开：{e}"))
}

/// 面板里读一份材料的原文：给了段落读它那一章，给了章（目录下标）读那一章
#[tauri::command(async)]
pub fn kb_read(state: State<AppState>, material: String, unit: Option<usize>, passage: Option<i64>) -> Result<View, String> {
    state.with_db(|c| {
        let id = store::material_id(c, &material)?;
        read::view(c, id, unit, passage)
    })
}

#[tauri::command(async)]
pub fn kb_index_status(state: State<AppState>, ix: State<Arc<Indexer>>) -> Result<IndexStatus, String> {
    index::status(&state, &state.local(), &ix)
}

/// 在后台补齐向量（设置页的「建索引」）
#[tauri::command(async)]
pub fn kb_index_start(app: AppHandle, state: State<AppState>, ix: State<Arc<Indexer>>) -> Result<IndexStatus, String> {
    index::start(&app);
    index::status(&state, &state.local(), &ix)
}

/// 段落编号在哪份原文；书还带阅读器的章和段。
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct PassageAt {
    pub material: String,
    pub passage: i64,
    pub book: Option<crate::concept::commands::BookPassageAt>,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
pub enum PassageRef {
    Id(i64),
    Handle(String),
}

#[tauri::command(async)]
pub fn kb_passage_where(state: State<AppState>, passage: PassageRef) -> Result<Option<PassageAt>, String> {
    let handle = match passage {
        PassageRef::Id(id) => Some(Handle::P(id)),
        PassageRef::Handle(s) => Handle::parse(&s),
    };
    let Some(handle) = handle else { return Ok(None) };
    state.with_db(|c| passage_where(c, handle))
}

pub fn passage_where(c: &rusqlite::Connection, handle: Handle) -> Result<Option<PassageAt>, String> {
    let passage = match handle {
        Handle::P(id) => id,
        Handle::W(id) => {
            // 网页挂进原文层时沿用段落锚点，旧快照用页内顺序。
            return c.query_row(
                "SELECT m.uid, p.id FROM web_blocks b
                 JOIN kb_materials m ON m.source_kind = 'web_page' AND m.source_ref = CAST(b.page_id AS TEXT)
                 JOIN passages p ON p.material_id = m.id
                    AND (p.anchor = b.key OR (b.key IS NULL AND p.seq = b.seq))
                 WHERE b.id = ?1 ORDER BY p.id LIMIT 1",
                [id], |r| Ok(PassageAt { material: r.get(0)?, passage: r.get(1)?, book: None }),
            ).optional().map_err(err);
        }
    };
    let row = c.query_row(
        "SELECT m.uid, CASE WHEN m.source_kind = 'concept_text' THEN m.source_ref END, p.seq, m.title
         FROM passages p JOIN kb_materials m ON m.id = p.material_id WHERE p.id = ?1",
        params![passage], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?, r.get(2)?, r.get::<_, String>(3)?)),
    ).optional().map_err(err)?;
    let Some((material, text, seq, title)) = row else { return Ok(None) };
    let book = match text {
        Some(uid) => crate::concept::commands::passage_at(c, &uid, seq, &title)?,
        None => None,
    };
    Ok(Some(PassageAt { material, passage, book }))
}
