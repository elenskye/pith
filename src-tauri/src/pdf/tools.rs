//! 文献库 PDF 在对话里的编号和权限。模型用的 `pdf_*` 工具 2.0.0 起走装好的
//! `engine` 命令（`crate::engines`）；这里只剩编号、哪些 PDF 能给模型读，和程序自己画的页图（`pith_search` 命中 PDF 的
//! 段落自动附那几页，程序自己调的照旧直接用 engine-pdf 的库）。
//!
//! - **文件**：模型写 `PDF-12`（12 是附件号，`pith_library_search`、`pith_library_item` 给的）；只放行文献库里不在回收站、文件在的 PDF。
//!   Sources 里的本机 PDF 写 `FILE-3`，走 `kb::files::tool_file`（`engines::resolve`）。

use std::path::{Path, PathBuf};

use engine_pdf::Cancel;
use engine_pdf::tools::{self as kit, Approve, AttachmentContent, Ctx, Files, Keys, Prices, Quote, ToolError, ToolSpec};
use serde_json::json;
use zeroize::Zeroizing;

/// 页图最长边（Claude 建议的上限）
const MAX_SIDE: u64 = 1568;

/// 文件标识：`PDF-12`
pub fn file_id(attachment_id: i64) -> String {
    format!("PDF-{attachment_id}")
}

/// 程序自己画一页的页图（`pith_search` 命中 PDF 的段落附那几页）：存成文件，标上「PDF-12 第 3 页」
pub fn page_image(path: &Path, page: i64, label: &str, images: &Path) -> Result<crate::gateway::images::Image, String> {
    let files = OneFile(path.to_path_buf());
    let cancel = Cancel::new();
    let prices = Prices::default();
    let progress = |_| {};
    let ctx = Ctx { cancel: &cancel, keys: &NoKeys, files: &files, approve: &Never, prices: &prices, progress: &progress };
    let input = json!({ "file": "page.pdf", "page": page, "format": "jpeg", "max_side": MAX_SIDE });
    let out = kit::toolkit().call("pdf_render", &input, &ctx).map_err(|e| e.message)?;
    let a = out.attachments.into_iter().next().ok_or("这一页没有画出来。")?;
    let bytes = match a.content {
        AttachmentContent::Bytes(b) => b,
        AttachmentContent::TempFile(f) => std::fs::read(f.path()).map_err(|e| e.to_string())?,
    };
    crate::gateway::images::save(images, bytes, &a.mime_type, &format!("{label} 第 {page} 页"))
}

/// 程序自己认一页的表格（后台读扫描页，`super::tables`）：引擎交回的结构化结果。引擎只把它做成工具，没有单独的函数
pub fn ocr_tables(path: &Path, page: u32) -> Result<serde_json::Value, String> {
    let files = OneFile(path.to_path_buf());
    let cancel = Cancel::new();
    let prices = Prices::default();
    let progress = |_| {};
    let ctx = Ctx { cancel: &cancel, keys: &NoKeys, files: &files, approve: &Never, prices: &prices, progress: &progress };
    Ok(kit::toolkit().call("pdf_ocr", &json!({ "file": "page.pdf", "pages": [page], "tables": true }), &ctx).map_err(|e| e.message)?.data)
}

struct OneFile(PathBuf);

impl Files for OneFile {
    fn read(&self, _path: &str) -> Result<Vec<u8>, ToolError> {
        std::fs::read(&self.0).map_err(|_| ToolError::new("file_unreadable", "这份 PDF 的文件读不了。", "", false))
    }

    fn local_path(&self, _path: &str) -> Option<PathBuf> {
        Some(self.0.clone())
    }
}

struct NoKeys;

impl Keys for NoKeys {
    fn get(&self, _name: &str) -> Option<Zeroizing<String>> {
        None
    }
}

struct Never;

impl Approve for Never {
    fn ask(&self, _tool: &ToolSpec, _quote: Option<&Quote>) -> bool {
        false
    }
}

/// 文献库里这个附件能不能给模型读：不在回收站、是 PDF、文件在
pub fn library_pdf(c: &rusqlite::Connection, paths: &crate::paths::DataPaths, id: i64) -> Result<PathBuf, String> {
    let ok: bool = c
        .query_row(&format!("SELECT EXISTS (SELECT 1 FROM ({}) x WHERE x.attachment_id = ?1)", super::store::LIBRARY_PDFS), [id], |r| r.get(0))
        .map_err(crate::common::err)?;
    if !ok {
        return Err(format!("文献库里没有 PDF-{id}（不是 PDF、在回收站里，或者文件丢了）。"));
    }
    match crate::library::attachment_target(c, &crate::studio::resolve(c, &paths.root), id)? {
        crate::library::Openable::File(p) => Ok(p),
        _ => Err(format!("PDF-{id} 不是文件。")),
    }
}
