//! 知识库的 Tauri 命令（`kb_*`）。规则在 `store`、`passages`、`read`、`index` 里，这里只取连接、记时间、种进来以后开始补向量。

use std::sync::Arc;

use tauri::{AppHandle, Manager, State};

use super::index::{self, IndexStatus, Indexer};
use super::pdf as pdfkb;
use super::read::{self, View};
use super::store::{self, KnowledgeBase, Material};
use crate::AppState;
use crate::common::Tx;
use crate::text::now_iso;

#[tauri::command]
pub fn kb_list(state: State<AppState>) -> Result<Vec<KnowledgeBase>, String> {
    state.with_db(|c| store::kbs_list(c))
}

#[tauri::command]
pub fn kb_create(state: State<AppState>, name: String, note: String) -> Result<String, String> {
    state.with_db(|c| store::kb_create(c, &name, &note, &now_iso()))
}

#[tauri::command]
pub fn kb_update(state: State<AppState>, uid: String, name: String, note: String) -> Result<(), String> {
    state.with_db(|c| store::kb_update(c, &uid, &name, &note, &now_iso()))
}

#[tauri::command]
pub fn kb_delete(state: State<AppState>, uid: String) -> Result<(), String> {
    state.with_db(|c| {
        let tx = Tx::begin(c)?;
        store::kb_delete(c, &uid)?;
        tx.commit()
    })
}

#[tauri::command]
pub fn kb_materials(state: State<AppState>, kb: Option<String>) -> Result<Vec<Material>, String> {
    state.with_db(|c| store::materials(c, kb.as_deref()))
}

/// 种进知识库。kb 是空的：种进第一个知识库，没有就建一个「随手存」。种好在后台补向量
#[tauri::command(async)]
pub fn kb_material_add(app: AppHandle, state: State<AppState>, material: Material) -> Result<Material, String> {
    let saved = state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let now = now_iso();
        let mut m = material;
        if m.kb.is_empty() {
            m.kb = match store::kbs_list(c)?.first() {
                Some(k) => k.uid.clone(),
                None => store::kb_create(c, "随手存", "对话里存下的回答和随手种进来的东西", &now)?,
            };
        }
        if m.source_kind.as_deref() == Some(pdfkb::SOURCE)
            && let Some(a) = m.source_ref.as_deref().and_then(|r| r.parse::<i64>().ok())
        {
            pdfkb::fill_outlines(c, &state.paths.attachments, &[a])?;
        }
        let saved = store::material_add(c, &m, &now)?;
        if let (Some(pdfkb::SOURCE), Some(a)) = (saved.source_kind.as_deref(), saved.source_ref.as_deref())
            && let Some(sha) = c.query_row("SELECT sha256 FROM attachments WHERE id = ?1", [a], |r| r.get::<_, Option<String>>(0)).ok().flatten()
        {
            pdfkb::settle_kind(c, saved.id, &sha)?;
        }
        tx.commit()?;
        Ok(saved)
    })?;
    if let Some(ix) = app.try_state::<Arc<crate::pdf::index::Indexer>>()
        && saved.source_kind.as_deref() == Some(pdfkb::SOURCE)
        && saved.passages == 0
    {
        ix.nudge();
    }
    index::start(&app);
    Ok(saved)
}

#[tauri::command(async)]
pub fn kb_material_update(app: AppHandle, state: State<AppState>, uid: String, title: String, body: String, stage: i64) -> Result<Material, String> {
    let m = state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let m = store::material_update(c, &uid, &title, &body, stage, &now_iso())?;
        tx.commit()?;
        Ok(m)
    })?;
    index::start(&app);
    Ok(m)
}

/// 从一个库里拿掉（kb 空着：哪个库都不要了）。哪个库都没有它了，这份材料就删掉
#[tauri::command]
pub fn kb_material_delete(state: State<AppState>, uid: String, kb: Option<String>) -> Result<(), String> {
    state.with_db(|c| {
        let tx = Tx::begin(c)?;
        store::material_remove(c, &uid, kb.as_deref())?;
        tx.commit()
    })
}

/// 再放进一个库
#[tauri::command]
pub fn kb_material_link(state: State<AppState>, uid: String, kb: String) -> Result<Material, String> {
    state.with_db(|c| store::material_link(c, &uid, &kb, &now_iso()))
}

/// 对话里取回的一页存进知识库（页边注的「存进知识库」）。kb 是空的：种进第一个知识库，没有就建「随手存」
#[tauri::command(async)]
pub fn kb_save_web(app: AppHandle, state: State<AppState>, page: i64, kb: Option<String>, conversation: Option<String>) -> Result<Material, String> {
    let saved = state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let now = now_iso();
        // 没给库：这段对话勾的第一个库；也没勾就第一个库，没有就建「随手存」
        let picked = conversation.as_deref().and_then(|u| crate::chat::store::get(c, u).ok()).and_then(|conv| conv.kbs.into_iter().find(|k| store::kb_id(c, k).is_ok()));
        let kb = match kb.filter(|k| !k.is_empty()).or(picked) {
            Some(k) => k,
            None => match store::kbs_list(c)?.first() {
                Some(k) => k.uid.clone(),
                None => store::kb_create(c, "随手存", "对话里存下的回答和随手种进来的东西", &now)?,
            },
        };
        let m = store::save_web(c, page, &kb, conversation.as_deref(), &now)?;
        tx.commit()?;
        Ok(m)
    })?;
    index::start(&app);
    Ok(saved)
}

#[tauri::command(async)]
pub fn kb_candidates(state: State<AppState>) -> Result<Vec<Material>, String> {
    state.with_db(|c| store::candidates(c))
}

/// 种文献库的 PDF 进知识库（1.2.0 第 3 期）：几份附件、一条文献的 PDF、或一个集合里的 PDF（种的时候有的，`0042`）。
/// kb 空着：第一个知识库，没有就建「随手存」。后台还没读完的先种着，读完了切块；种进来的后台先读
#[tauri::command(async)]
pub fn kb_plant_pdfs(
    app: AppHandle,
    state: State<AppState>,
    pdf: State<Arc<crate::pdf::index::Indexer>>,
    kb: Option<String>,
    attachments: Option<Vec<i64>>,
    item: Option<i64>,
    collection: Option<i64>,
    include_children: Option<bool>,
) -> Result<pdfkb::Planted, String> {
    let planted = state.with_db(|c| {
        let mut ids = attachments.unwrap_or_default();
        if let Some(i) = item {
            ids.extend(pdfkb::item_pdfs(c, i)?);
        }
        if let Some(col) = collection {
            ids.extend(pdfkb::collection_pdfs(c, col, include_children.unwrap_or(true))?);
        }
        if ids.is_empty() {
            return Err("这里没有能种进知识库的 PDF。".into());
        }
        pdfkb::fill_outlines(c, &state.paths.attachments, &ids)?;
        let tx = Tx::begin(c)?;
        let now = now_iso();
        let kb = match kb.filter(|k| !k.is_empty()) {
            Some(k) => k,
            None => match store::kbs_list(c)?.first() {
                Some(k) => k.uid.clone(),
                None => store::kb_create(c, "随手存", "对话里存下的回答和随手种进来的东西", &now)?,
            },
        };
        let p = pdfkb::plant(c, &ids, &kb, &now)?;
        for &a in &ids {
            if let Some(uid) = store::by_source(c, pdfkb::SOURCE, &a.to_string())?
                && let Ok(id) = store::material_id(c, &uid)
                && let Some(sha) = c.query_row("SELECT sha256 FROM attachments WHERE id = ?1", [a], |r| r.get::<_, Option<String>>(0)).ok().flatten()
            {
                pdfkb::settle_kind(c, id, &sha)?;
            }
        }
        tx.commit()?;
        Ok(p)
    })?;
    if planted.waiting > 0 {
        pdf.nudge();
    }
    index::start(&app);
    Ok(planted)
}

/// 阅读器里亮出一块（引用的「在阅读器里打开」）：那一页上这一段的框
#[tauri::command(async)]
pub fn kb_passage_marks(state: State<AppState>, passage: i64) -> Result<pdfkb::Marks, String> {
    let (p, path) = state.with_db(|c| {
        let p = super::passages::get(c, passage)?.ok_or("这一段不在了。")?;
        let (Some(a), Some(_)) = (p.attachment, p.pdf_page) else { return Err("这一段不是从 PDF 来的。".to_string()) };
        let path = match crate::library::attachment_target(c, &state.paths.attachments, a)? {
            crate::library::Openable::File(f) => f,
            _ => return Err("这份 PDF 的文件不在了。".into()),
        };
        Ok((p, path))
    })?;
    let (a, page) = (p.attachment.unwrap_or_default(), p.pdf_page.unwrap_or(1));
    let doc = engine_pdf::Document::open(&path).map_err(|e| e.to_string())?;
    Ok(pdfkb::passage_marks(&doc, a, page, &p.text))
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
    index::status(&state, &state.local, &ix)
}

/// 在后台补齐向量（设置页的「建索引」）
#[tauri::command(async)]
pub fn kb_index_start(app: AppHandle, state: State<AppState>, ix: State<Arc<Indexer>>) -> Result<IndexStatus, String> {
    index::start(&app);
    index::status(&state, &state.local, &ix)
}
