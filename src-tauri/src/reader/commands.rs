//! 阅读器的命令：打开、存读到哪、标注、查找、导出带标注的 PDF、整理页面 / 填表 / 签名另存、设密码、签名库。

use tauri::State;
use tauri_plugin_opener::OpenerExt;

use crate::{AppState, library, mutate, pdf, reader};

#[tauri::command(async)]
pub fn reader_get(state: State<AppState>, id: i64) -> Result<reader::ReaderDoc, String> {
    state.with_db(|c| reader::reader_get(c, id))
}

#[tauri::command(async)]
pub fn reader_save_state(state: State<AppState>, id: i64, reading: serde_json::Value) -> Result<(), String> {
    state.with_db(|c| reader::reader_save_state(c, id, &reading))
}

#[tauri::command(async)]
pub fn annotations_list(state: State<AppState>, attachment_id: i64) -> Result<Vec<reader::Annotation>, String> {
    state.with_db(|c| reader::annotations_list(c, attachment_id))
}

#[tauri::command(async)]
pub fn annotations_create(state: State<AppState>, input: reader::NewAnnotation) -> Result<reader::Annotation, String> {
    mutate(&state, |c| reader::annotation_create(c, &input))
}

#[tauri::command(async)]
pub fn annotations_update(state: State<AppState>, id: i64, patch: reader::AnnotationPatch) -> Result<reader::Annotation, String> {
    mutate(&state, |c| reader::annotation_update(c, id, &patch))
}

#[tauri::command(async)]
pub fn annotations_delete(state: State<AppState>, ids: Vec<i64>) -> Result<(), String> {
    mutate(&state, |c| Ok(((), reader::annotations_delete(c, &ids)?)))
}

#[tauri::command(async)]
pub fn annotations_restore(state: State<AppState>, ids: Vec<i64>) -> Result<(), String> {
    mutate(&state, |c| Ok(((), reader::annotations_restore(c, &ids)?)))
}

/// 阅读器里的 PDF 文件、后台存下的每页（查找挑页用；没读完是 None）
fn reader_file(state: &AppState, id: i64) -> Result<(std::path::PathBuf, Option<Vec<pdf::PageText>>), String> {
    state.with_db(|c| {
        let path = match library::attachment_target(c, &crate::studio::resolve(c, &state.paths.root), id)? {
            library::Openable::File(p) => p,
            _ => return Err("这个附件不是文件。".into()),
        };
        let sha: Option<String> = c.query_row("SELECT sha256 FROM attachments WHERE id = ?1", [id], |r| r.get(0)).ok().flatten();
        let pages = sha.and_then(|s| pdf::store::pages(c, &s, true).ok().flatten());
        Ok((path, pages))
    })
}

/// 打开时输入的密码（只在这次打开时记在界面的内存里，每次调用交过来，用完清零）
fn pdf_password(p: Option<String>) -> Option<zeroize::Zeroizing<String>> {
    p.filter(|p| !p.is_empty()).map(zeroize::Zeroizing::new)
}

/// 阅读器里查找（1.2.0 第 4 期）：engine-pdf 的 find（简繁、连字、断词、扫描页都能找），交回 Web 套件要的样子。新的一次停掉上一次
#[tauri::command(async)]
pub fn reader_find(state: State<AppState>, id: i64, query: String, password: Option<String>) -> Result<engine_pdf::find::Found<engine_pdf::find::Location>, String> {
    let (path, pages) = reader_file(&state, id)?;
    let password = pdf_password(password);
    let doc = match &password {
        Some(p) => engine_pdf::Document::open_with_password(&path, p),
        None => engine_pdf::Document::open(&path),
    }
    .map_err(|e| format!("PDF 打不开：{e}"))?;
    let list = reader::find::candidates(doc.page_count(), pages.as_deref(), &query);
    reader::find::find(&doc, &list, &query, 300)
}

/// 导出带标注的 PDF（1.2.0 第 4 期）：库里的标注加进一份副本，存到站主选的地方（原文件不动）；open：存好用「预览」打开
/// （第 7 期：以前用系统默认的程序，默认是别的浏览器时提示说的「预览」对不上）。交回加进去几条
#[tauri::command(async)]
pub fn annotations_export(app: crate::AppHandle, state: State<AppState>, id: i64, path: String, open: bool, password: Option<String>) -> Result<usize, String> {
    let (src, _) = reader_file(&state, id)?;
    let list = state.with_db(|c| reader::annotations_list(c, id))?;
    let bytes = std::fs::read(&src).map_err(|e| format!("读不了 PDF 文件：{e}"))?;
    let (out, n) = reader::export::annotated(&bytes, &list, pdf_password(password).as_ref())?;
    let dest = std::path::PathBuf::from(&path);
    if dest == src {
        return Err("不能存回原文件。".into());
    }
    std::fs::write(&dest, out).map_err(|e| format!("存不了：{e}"))?;
    if open {
        let _ = app.opener().open_path(dest.to_string_lossy(), Some("Preview"));
    }
    Ok(n)
}

/// 整理、填表要的：页数、有没有密码、表单字段、PDF 自己的目录（1.2.0 第 5 期）
#[tauri::command(async)]
pub fn reader_pdf_info(state: State<AppState>, id: i64, password: Option<String>) -> Result<reader::copy::PdfInfo, String> {
    let (src, _) = reader_file(&state, id)?;
    let bytes = std::fs::read(&src).map_err(|e| format!("读不了 PDF 文件：{e}"))?;
    reader::copy::info(&bytes, pdf_password(password).as_ref())
}

/// PDF 文件自带的标注（一页）：套件存签名、表单时认出改的是哪一条
#[tauri::command(async)]
pub fn reader_pdf_annotations(state: State<AppState>, id: i64, page: u32, password: Option<String>) -> Result<Vec<engine_pdf::edit::Annotation>, String> {
    let (src, _) = reader_file(&state, id)?;
    let bytes = std::fs::read(&src).map_err(|e| format!("读不了 PDF 文件：{e}"))?;
    reader::copy::open(&bytes, pdf_password(password).as_ref())?.annotations(page).map_err(|e| e.to_string())
}

/// 整理页面、填表、签名、去掉密码：另存成同一条文献下的新附件，库里的标注跟着页复制过去（1.2.0 第 5 期）
#[tauri::command(async)]
pub fn reader_save_copy(state: State<AppState>, ix: State<std::sync::Arc<pdf::index::Indexer>>, id: i64, request: reader::copy::CopyRequest, password: Option<String>) -> Result<reader::copy::Copied, String> {
    let (src, _) = reader_file(&state, id)?;
    let bytes = std::fs::read(&src).map_err(|e| format!("读不了 PDF 文件：{e}"))?;
    let (out, flattened, total) = reader::copy::make(&bytes, pdf_password(password).as_ref(), &request)?;
    let map = reader::copy::page_map(request.plan.pages.as_deref(), total);
    let copied = mutate(&state, |c| reader::copy::save_as_attachment(c, &crate::studio::resolve(c, &state.paths.root), id, &out, request.made, &map, flattened))?;
    // 新附件也在后台读字、能搜
    ix.nudge();
    Ok(copied)
}

/// 设密码：加了锁的副本存到站主选的地方（不进文献库），存好在访达里显示
#[tauri::command(async)]
pub fn reader_lock_export(app: crate::AppHandle, state: State<AppState>, id: i64, request: reader::copy::LockRequest, password: Option<String>) -> Result<(), String> {
    let (src, _) = reader_file(&state, id)?;
    let marks = if request.with_marks { state.with_db(|c| reader::annotations_list(c, id))? } else { Vec::new() };
    let bytes = std::fs::read(&src).map_err(|e| format!("读不了 PDF 文件：{e}"))?;
    let out = reader::copy::locked(&bytes, pdf_password(password).as_ref(), &request, &marks)?;
    let dest = std::path::PathBuf::from(&request.path);
    if dest == src {
        return Err("不能存回原文件。".into());
    }
    std::fs::write(&dest, out).map_err(|e| format!("存不了：{e}"))?;
    let _ = app.opener().reveal_item_in_dir(&dest);
    Ok(())
}

/// 整理页面时插入的另一份 PDF（站主在对话框里选的本机文件）：交回文件的字节给阅读器画缩略图
#[tauri::command(async)]
pub fn reader_source_read(path: String) -> Result<tauri::ipc::Response, String> {
    let p = std::path::Path::new(&path);
    if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        return Err("只能插入 PDF".into());
    }
    let size = std::fs::metadata(p).map_err(|e| format!("读不了这个文件：{e}"))?.len();
    if size > 500 * 1024 * 1024 {
        return Err("这份 PDF 太大（超过 500 MB）".into());
    }
    Ok(tauri::ipc::Response::new(std::fs::read(p).map_err(|e| format!("读不了这个文件：{e}"))?))
}

#[tauri::command(async)]
pub fn signatures_list(state: State<AppState>) -> Result<Vec<reader::signatures::Signature>, String> {
    state.with_db(|c| reader::signatures::list(c))
}

#[tauri::command(async)]
pub fn signatures_add(state: State<AppState>, kind: String, data: serde_json::Value) -> Result<reader::signatures::Signature, String> {
    state.with_db(|c| reader::signatures::add(c, &kind, &data))
}

#[tauri::command(async)]
pub fn signatures_used(state: State<AppState>, id: i64) -> Result<(), String> {
    state.with_db(|c| reader::signatures::used(c, id))
}

#[tauri::command(async)]
pub fn signatures_delete(state: State<AppState>, id: i64) -> Result<(), String> {
    state.with_db(|c| reader::signatures::delete(c, id))
}
