//! 知识库的 Tauri 命令（`kb_*`）。规则在 `store`、`passages`、`read`、`index` 里，这里只取连接、记时间、种进来以后开始补向量。

use std::sync::Arc;

use tauri::{AppHandle, Manager, State};

use super::files;
use super::folders;
use super::index::{self, IndexStatus, Indexer};
use super::pdf as pdfkb;
use super::read::{self, View};
use super::store::{self, KnowledgeBase, Material};
use super::to_library;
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
/// 同一条路径改过了：更新同一份材料；同样的内容：就是那一份。kb 空着：第一个知识库，没有就建「随手存」。
/// 1.3.0 第 5 期：PDF 也收（后台读字，读完了切块）
#[tauri::command(async)]
pub fn kb_plant_files(app: AppHandle, state: State<AppState>, pdf: State<Arc<crate::pdf::index::Indexer>>, kb: Option<String>, paths: Vec<String>) -> Result<Vec<files::Planted>, String> {
    let kb = state.with_db(|c| kb_or_default(c, kb.as_deref(), &now_iso()))?;
    // 一批只做一份「导入前」备份（有书的时候）
    let backed = std::cell::Cell::new(false);
    let out: Vec<files::Planted> = paths.iter().map(|p| folders::plant_one_with(&state, &kb, p, &backed)).collect();
    if out.iter().any(reads_pdf) {
        pdf.nudge();
    }
    index::start(&app);
    Ok(out)
}

/// 种进来的是一份要后台读字的本机 PDF
fn reads_pdf(p: &files::Planted) -> bool {
    p.status != "failed" && files::Format::of(&p.name) == Some(files::Format::Pdf) && p.material.as_ref().is_some_and(|m| m.passages == 0)
}

/// 文件夹进知识库（1.3.0 第 5 期，`kb::folders`）：扫一遍列清单（不读内容、不改库）
#[tauri::command(async)]
pub fn kb_folder_scan(state: State<AppState>, folder: String) -> Result<folders::Scan, String> {
    state.with_db(|c| folders::scan(c, std::path::Path::new(&folder)))
}

/// 种进一个文件夹的清单（`kb_folder_scan` 的 todo，`folders::plant_all`）：先做「导入前」备份，一份一份种，每份报一次进度
/// （`kb-folder-progress`），能停（`kb_folder_stop`，种完手上这一份就停）。种完把原文件不在了的标出来，记下这个文件夹
#[tauri::command(async)]
pub fn kb_folder_plant(app: AppHandle, state: State<AppState>, pdf: State<Arc<crate::pdf::index::Indexer>>, run: State<folders::Run>, kb: Option<String>, folder: String, paths: Vec<String>) -> Result<folders::Done, String> {
    use std::sync::atomic::Ordering;
    use tauri::Emitter;
    if run.busy.swap(true, Ordering::SeqCst) {
        return Err("上一个文件夹还在种。".into());
    }
    let _busy = folders::Busy(&run.busy);
    run.stop.store(false, Ordering::SeqCst);
    let kb = state.with_db(|c| kb_or_default(c, kb.as_deref(), &now_iso()))?;
    let done = folders::plant_all(&state, &folder, &kb, &paths, &run.stop, &mut |done, total, name| {
        let _ = app.emit(folders::PROGRESS_EVENT, serde_json::json!({ "folder": folder, "done": done, "total": total, "name": name }));
    })?;
    if done.planted.iter().any(reads_pdf) {
        pdf.nudge();
    }
    index::start(&app);
    Ok(done)
}

/// 停下种文件夹（种完手上这一份）
#[tauri::command]
pub fn kb_folder_stop(run: State<folders::Run>) {
    run.stop.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// 导过的文件夹（「种进来」里一键再导）
#[tauri::command(async)]
pub fn kb_folders(state: State<AppState>) -> Result<Vec<folders::Folder>, String> {
    state.with_db(|c| folders::list(c))
}

/// 不再记这个文件夹（种进来的材料不动）
#[tauri::command]
pub fn kb_folder_forget(state: State<AppState>, folder: String) -> Result<(), String> {
    state.with_db(|c| folders::forget(c, &folder))
}

/// 知识库里的本机 PDF、网页文献页「导入文献库」（1.3.0 第 5 期，`kb::to_library`）。先做「导入前」备份，一份一份导，一份出错不挡别的。
/// kb：文献页取回的 PDF 种进哪个库（空着：那份网页材料的家）；collection：新条目放进哪个集合
#[tauri::command(async)]
pub fn kb_to_library(app: AppHandle, state: State<AppState>, pdf: State<Arc<crate::pdf::index::Indexer>>, kb: Option<String>, materials: Vec<String>, collection: Option<i64>) -> Result<Vec<to_library::Imported>, String> {
    let (out, lookups, read_pdfs) = to_library_with(&state, &|| crate::chat::run::default_model(&app), &|u| crate::chat::run::plant_web_kit(&app, u), kb.as_deref(), &materials, collection)?;
    if !lookups.is_empty() {
        crate::enqueue_lookups(&app, &lookups, "import");
    }
    if read_pdfs {
        pdf.nudge();
    }
    index::start(&app);
    Ok(out)
}

/// 造模型（认不出 DOI 的本机 PDF 让它读第一页）
pub type ModelMaker<'a> = &'a dyn Fn() -> Result<(Box<dyn crate::gateway::Model>, crate::gateway::meter::Meter), String>;

/// 导入文献库（不碰 Tauri，验收直接调）：`web_for` 给取文献页 PDF 的工具包。返回（每一份的结果, 要排进补全的条目, 有没有要后台读的 PDF）
pub fn to_library_with(state: &AppState, make_model: ModelMaker, web_for: &dyn Fn(&str) -> crate::web::Web, kb: Option<&str>, materials: &[String], collection: Option<i64>) -> Result<(Vec<to_library::Imported>, Vec<i64>, bool), String> {
    let plans: Vec<(String, Result<to_library::Plan, String>)> = state.with_db(|c| Ok(materials.iter().map(|u| (u.clone(), to_library::plan(c, &state.paths.root, u))).collect()))?;
    if plans.iter().any(|(_, p)| p.is_ok()) {
        state.with_db(|c| crate::import::backup_before(c, &state.paths.backups).map(|_| ()))?;
    }
    let auto = state.with_db(|c| Ok(crate::metadata::auto_allowed(c)))?;
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut model: Option<Result<(Box<dyn crate::gateway::Model>, crate::gateway::meter::Meter), String>> = None;
    let mut out = Vec::new();
    let mut lookups = Vec::new();
    let mut read_pdfs = false;
    for (uid, p) in plans {
        let r = match p {
            Err(e) => Err(e),
            Ok(to_library::Plan::Pdf { material, uid, title, file, path }) => import_pdf(make_model, state, &mut model, &cancel, auto, collection, material, &uid, &title, &file, &path, &mut lookups),
            Ok(to_library::Plan::Paper { material, uid, title, paper, url }) => import_paper(web_for, state, kb, collection, material, &uid, &title, &paper, url.as_deref(), auto, &cancel, &mut lookups),
        };
        out.push(r.unwrap_or_else(|e| to_library::Imported { material: uid, status: "failed".into(), note: Some(e), ..Default::default() }));
        read_pdfs |= out.last().is_some_and(|x| x.pdf);
    }
    Ok((out, lookups, read_pdfs))
}

/// 导一份本机 PDF（见 `kb::to_library`）
#[allow(clippy::too_many_arguments)]
fn import_pdf(
    make_model: ModelMaker,
    state: &AppState,
    model: &mut Option<Result<(Box<dyn crate::gateway::Model>, crate::gateway::meter::Meter), String>>,
    cancel: &std::sync::atomic::AtomicBool,
    auto: bool,
    collection: Option<i64>,
    material: i64,
    uid: &str,
    title: &str,
    file: &files::FileRow,
    path: &std::path::Path,
    lookups: &mut Vec<i64>,
) -> Result<to_library::Imported, String> {
    let done = |status: &str, item: Option<i64>, via: Option<&str>| to_library::Imported { material: uid.into(), title: title.into(), status: status.into(), item, via: via.map(str::to_string), ..Default::default() };
    // 文献库里有同样内容的 PDF：就是那一份
    if let Some(att) = state.with_db(|c| pdfkb::library_by_sha(c, &file.sha256))? {
        let item = state.with_db(|c| {
            let tx = Tx::begin(c)?;
            to_library::switch_to_attachment(c, material, file.id, att)?;
            tx.commit()?;
            c.query_row("SELECT item_id FROM attachments WHERE id = ?1", [att], |r| r.get::<_, Option<i64>>(0)).map_err(crate::common::err)
        })?;
        return Ok(done("same", item, None));
    }
    let text = match state.with_db(|c| to_library::first_pages(c, &file.sha256))? {
        Some(t) => t,
        None => to_library::read_first_pages(path),
    };
    let doi = to_library::find_doi(&text);
    // 文献库里有这个 DOI 的条目：PDF 加到那一条
    if let Some(d) = &doi
        && let Some(item) = state.with_db(|c| to_library::item_by_doi(c, d))?
    {
        state.with_db(|c| {
            let tx = Tx::begin(c)?;
            let (att, refs) = to_library::add_pdf(c, &state.paths.attachments, item, path, &file.name)?;
            to_library::switch_to_attachment(c, material, file.id, att)?;
            tx.commit()?;
            let _ = crate::search::update(c, &refs);
            Ok(())
        })?;
        return Ok(done("joined", Some(item), None));
    }
    // 条目的信息：有 DOI、打开了自动补全 → 排进补全；不然模型读第一页；都不行用 PDF 属性和文件名
    let mut cost = 0.0;
    let mut note = None;
    let (mut meta, via) = if doi.is_some() && auto {
        (to_library::meta_of_file(file), "doi")
    } else {
        if model.is_none() {
            *model = Some(make_model());
        }
        match model.as_ref().map(|m| m.as_ref()) {
            Some(Ok((m, meter))) => match to_library::ask_model(m.as_ref(), meter, &file.name, &text, cancel) {
                Ok((Some(meta), usd)) => {
                    cost = usd;
                    (meta, "model")
                }
                Ok((None, usd)) => {
                    cost = usd;
                    note = Some(if text.trim().is_empty() { "第一页没有字，题名用了文件名。".into() } else { "模型没认出题名，用了 PDF 属性、文件名。".into() });
                    (to_library::meta_of_file(file), "file")
                }
                Err(e) => {
                    note = Some(format!("模型没读成（{e}），题名用了 PDF 属性、文件名。"));
                    (to_library::meta_of_file(file), "file")
                }
            },
            Some(Err(e)) => {
                note = Some(format!("{e}题名用了 PDF 属性、文件名。"));
                (to_library::meta_of_file(file), "file")
            }
            None => (to_library::meta_of_file(file), "file"),
        }
    };
    if let Some(d) = &doi {
        meta.fields.entry("DOI".into()).or_insert_with(|| d.clone());
    }
    let item = state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let (item, mut refs) = to_library::create_item(c, &meta, collection, uid, via)?;
        let (att, more) = to_library::add_pdf(c, &state.paths.attachments, item, path, &file.name)?;
        refs.extend(more);
        to_library::switch_to_attachment(c, material, file.id, att)?;
        tx.commit()?;
        let _ = crate::search::update(c, &refs);
        Ok(item)
    })?;
    if via == "doi" {
        lookups.push(item);
    }
    Ok(to_library::Imported { cost_usd: cost, note, ..done("new", Some(item), Some(via)) })
}

/// 导一个网页文献页（见 `kb::to_library`）：建条目；有 PDF 网址就取回、存成附件、种进知识库
#[allow(clippy::too_many_arguments)]
fn import_paper(
    web_for: &dyn Fn(&str) -> crate::web::Web,
    state: &AppState,
    kb: Option<&str>,
    collection: Option<i64>,
    material: i64,
    uid: &str,
    title: &str,
    paper: &serde_json::Value,
    url: Option<&str>,
    auto: bool,
    cancel: &std::sync::atomic::AtomicBool,
    lookups: &mut Vec<i64>,
) -> Result<to_library::Imported, String> {
    let meta = to_library::meta_of_paper(paper, url).ok_or_else(|| format!("「{title}」的文献信息里没有题名。"))?;
    let base = to_library::Imported { material: uid.into(), title: title.into(), via: Some("paper".into()), ..Default::default() };
    let doi = meta.fields.get("DOI").cloned();
    if let Some(d) = &doi
        && let Some(item) = state.with_db(|c| to_library::item_by_doi(c, d))?
    {
        state.with_db(|c| to_library::mark_item(c, material, item))?;
        return Ok(to_library::Imported { status: "joined".into(), item: Some(item), ..base });
    }
    let item = state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let (item, refs) = to_library::create_item(c, &meta, collection, uid, "paper")?;
        to_library::mark_item(c, material, item)?;
        tx.commit()?;
        let _ = crate::search::update(c, &refs);
        Ok(item)
    })?;
    if doi.is_some() && auto {
        lookups.push(item);
    }
    let mut out = to_library::Imported { status: "new".into(), item: Some(item), ..base };
    // 有 PDF 网址：取回存成附件，种进同一个知识库（站主 2026-11-30 定）
    let Some(pdf_url) = paper["pdf_url"].as_str().map(str::trim).filter(|u| u.starts_with("http")) else { return Ok(out) };
    let web = web_for(pdf_url);
    let got = crate::web::download_pdf(&web, pdf_url, to_library::PAPER_PDF_MB, cancel).and_then(|bytes| {
        let dir = std::env::temp_dir().join(format!("pith-paper-{}", crate::common::new_uid()?));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let name = pdf_name(pdf_url, title);
        let tmp = dir.join(&name);
        std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        let r = state.with_db(|c| {
            let now = now_iso();
            let tx = Tx::begin(c)?;
            let (att, refs) = to_library::add_pdf(c, &state.paths.attachments, item, &tmp, &name)?;
            let home = match kb.filter(|k| !k.is_empty()) {
                Some(k) => k.to_string(),
                None => store::material_get(c, uid)?.kb,
            };
            pdfkb::plant(c, &[att], &home, &now)?;
            tx.commit()?;
            let _ = crate::search::update(c, &refs);
            Ok(())
        });
        let _ = std::fs::remove_dir_all(&dir);
        r
    });
    match got {
        Ok(()) => out.pdf = true,
        Err(e) => out.note = Some(format!("没取到 PDF：{e}")),
    }
    Ok(out)
}

/// 取回的 PDF 叫什么：网址最后一段是 .pdf 就用它，不然用题名
fn pdf_name(url: &str, title: &str) -> String {
    let last = url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("");
    if last.to_ascii_lowercase().ends_with(".pdf") && last.len() <= 120 {
        return last.to_string();
    }
    let t: String = title.chars().filter(|c| !"/\\:*?\"<>|".contains(*c)).take(60).collect();
    format!("{}.pdf", if t.trim().is_empty() { "paper" } else { t.trim() })
}

/// 种一个网址进知识库（1.3.0 第 3 期）：取回（engine-web，脚本页渲染、本机没取到让 Tavily、Claude 取），存成网页快照材料。
/// 以前种过、存过同一个网址：重抓、同一份材料换成新的一版，块按段落编号对回。返回（材料, 是不是更新了以前的）
#[tauri::command(async)]
pub fn kb_plant_url(app: AppHandle, state: State<AppState>, kb: Option<String>, url: String) -> Result<(Material, bool), String> {
    let url = url.trim().to_string();
    let web = crate::chat::run::plant_web_kit(&app, &url);
    let saved = plant_url_with(&state, &web, kb.as_deref(), &url)?;
    index::start(&app);
    Ok(saved)
}

/// 种一个网址（不碰 Tauri，验收直接调）：`web` 是取网页的工具包
pub fn plant_url_with(state: &AppState, web: &crate::web::Web, kb: Option<&str>, url: &str) -> Result<(Material, bool), String> {
    let stop = std::sync::atomic::AtomicBool::new(false);
    let page = crate::web::fetch(web, state, url, None, crate::web::FetchArgs { fresh: true, render: false }, &stop)?;
    // 文中的图一起下好（面板里原位显示，命中时给能看图的模型）；下不了的照样种
    let blocks: Vec<i64> = state.with_db(|c| crate::web::store::blocks(c, page))?.into_iter().map(|b| b.id).collect();
    let _ = crate::web::fetch_images_up_to(web, state, &blocks, crate::web::IMAGES_PER_PLANT, &stop);
    state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let now = now_iso();
        let kb = kb_or_default(c, kb, &now)?;
        let r = store::plant_web(c, page, &kb, &now)?;
        tx.commit()?;
        Ok(r)
    })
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
/// 文献库的 PDF、种进知识库的本机 PDF（1.3.0 第 5 期，附件号是 0）都行。扫描页用后台读字时存下的识别行，没存过现识别一次存下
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

// ---------- 阅读器里看种进知识库的本机 PDF（1.3.0 第 5 期：只看，不能标注；导入文献库以后能标注） ----------

/// 本机 PDF 这一行和存进来的那一份（还在知识库里的才给）
fn kb_pdf(state: &AppState, file: i64) -> Result<(files::FileRow, std::path::PathBuf, Option<String>), String> {
    state.with_db(|c| {
        let f = files::file(c, file)?.filter(|f| f.format == "pdf").ok_or("知识库里没有这份 PDF。")?;
        let uid = files::material_of(c, &f)?.ok_or("这份 PDF 已经不在知识库里了。")?;
        let title = store::material_get(c, &uid).map(|m| m.title).ok();
        let path = files::store_at(&state.paths.root).original(&f.sha256, &f.ext)?;
        if !path.is_file() {
            return Err("这份 PDF 存进来的那一份不在了。".into());
        }
        Ok((f, path, title))
    })
}

#[tauri::command(async)]
pub fn kb_file_reader(state: State<AppState>, file: i64) -> Result<crate::reader::ReaderDoc, String> {
    let (f, _, title) = kb_pdf(&state, file)?;
    Ok(crate::reader::ReaderDoc {
        id: f.id,
        title: title.unwrap_or(f.name),
        parent: None,
        size: Some(f.bytes),
        readonly: Some("知识库里的本机 PDF 只能看；导入文献库以后能标注。".into()),
        state: None,
    })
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
    index::status(&state, &state.local, &ix)
}

/// 在后台补齐向量（设置页的「建索引」）
#[tauri::command(async)]
pub fn kb_index_start(app: AppHandle, state: State<AppState>, ix: State<Arc<Indexer>>) -> Result<IndexStatus, String> {
    index::start(&app);
    index::status(&state, &state.local, &ix)
}

/// 段落编号在哪份材料、哪个库（知识库面板里点 `[P123]`，2.0.0 第 4 期）；不在了是 None
#[derive(serde::Serialize)]
pub struct PassageAt {
    pub kb: String,
    pub material: String,
}

#[tauri::command]
pub fn kb_passage_where(state: State<AppState>, passage: i64) -> Result<Option<PassageAt>, String> {
    state.with_db(|c| passage_where(c, passage))
}

pub fn passage_where(c: &rusqlite::Connection, passage: i64) -> Result<Option<PassageAt>, String> {
    let Some(p) = super::passages::get(c, passage)? else { return Ok(None) };
    let s = super::retrieve::source(c, p.material_id)?;
    Ok(Some(PassageAt { kb: s.kb, material: s.uid }))
}
