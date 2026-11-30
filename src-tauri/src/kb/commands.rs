//! 知识库的 Tauri 命令（`kb_*`）。规则在 `store`、`passages`、`read`、`index` 里，这里只取连接、记时间、种进来以后开始补向量。

use std::sync::Arc;

use tauri::{AppHandle, Manager, State};

use super::files;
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

/// 没给库：第一个知识库，没有就建一个「随手存」
fn kb_or_default(c: &rusqlite::Connection, kb: Option<&str>, now: &str) -> Result<String, String> {
    if let Some(k) = kb.filter(|k| !k.is_empty()) {
        return Ok(k.to_string());
    }
    Ok(match store::kbs_list(c)?.first() {
        Some(k) => k.uid.clone(),
        None => store::kb_create(c, "随手存", "对话里存下的回答和随手种进来的东西", now)?,
    })
}

/// 种进知识库。kb 是空的：种进第一个知识库，没有就建一个「随手存」。种好在后台补向量
#[tauri::command(async)]
pub fn kb_material_add(app: AppHandle, state: State<AppState>, material: Material) -> Result<Material, String> {
    let saved = state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let now = now_iso();
        let mut m = material;
        m.kb = kb_or_default(c, Some(&m.kb), &now)?;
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

/// 种本机文件进知识库（1.3.0 第 3 期，`kb::files`）：一份一份读（锁外面）、存一份进 Pith、切块；读不了的写明为什么，别的照种。
/// 同一条路径改过了：更新同一份材料；同样的内容：就是那一份。kb 空着：第一个知识库，没有就建「随手存」
#[tauri::command(async)]
pub fn kb_plant_files(app: AppHandle, state: State<AppState>, kb: Option<String>, paths: Vec<String>) -> Result<Vec<files::Planted>, String> {
    let store_dir = files::store_at(&state.paths.root);
    let kb = state.with_db(|c| kb_or_default(c, kb.as_deref(), &now_iso()))?;
    let mut out = Vec::new();
    for p in paths {
        let path = std::path::PathBuf::from(&p);
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(&p).to_string();
        let done = files::read(&path).and_then(|r| {
            store_dir.put(&r.bytes, &r.ext)?;
            state.with_db(|c| {
                let tx = Tx::begin(c)?;
                let planted = files::plant(c, &state.paths.root, &r, &kb, &now_iso())?;
                tx.commit()?;
                Ok(planted)
            })
        });
        out.push(done.unwrap_or_else(|e| files::Planted { name, status: "failed".into(), material: None, error: Some(e) }));
    }
    index::start(&app);
    Ok(out)
}

/// 种一个网址进知识库（1.3.0 第 3 期）：取回（engine-web，脚本页渲染、本机没取到让 Tavily、Claude 取），存成网页快照材料。
/// 以前种过、存过同一个网址：重抓、同一份材料换成新的一版，块按段落编号对回。返回（材料, 是不是更新了以前的）
#[tauri::command(async)]
pub fn kb_plant_url(app: AppHandle, state: State<AppState>, kb: Option<String>, url: String) -> Result<(Material, bool), String> {
    let url = url.trim().to_string();
    let web = crate::chat::run::plant_web_kit(&app, &url);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let page = crate::web::fetch(&web, &*state, &url, None, crate::web::FetchArgs { fresh: true, render: false }, &stop)?;
    // 文中的图一起下好（面板里原位显示，命中时给能看图的模型）；下不了的照样种
    let blocks: Vec<i64> = state.with_db(|c| crate::web::store::blocks(c, page))?.into_iter().map(|b| b.id).collect();
    let _ = crate::web::fetch_images_up_to(&web, &*state, &blocks, crate::web::IMAGES_PER_PLANT, &stop);
    let saved = state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let now = now_iso();
        let kb = kb_or_default(c, kb.as_deref(), &now)?;
        let r = store::plant_web(c, page, &kb, &now)?;
        tx.commit()?;
        Ok(r)
    })?;
    index::start(&app);
    Ok(saved)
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
