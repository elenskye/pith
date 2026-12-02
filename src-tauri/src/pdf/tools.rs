//! 文献库 PDF 在对话里的编号和权限（1.2.0 第 2 期，`decisions/0042`）。模型用的 `pdf_*` 工具 2.0.0 起走装好的
//! `engine` 命令（`crate::engines`）；这里只剩编号、哪些 PDF 能给模型读，和程序自己画的页图（`kb_search` 命中 PDF 的
//! 段落自动附那几页，程序自己调的照旧直接用 engine-pdf 的库，`decisions/0053`）。
//!
//! - **文件**：模型写 `PDF-12`（12 是附件号，`library_search`、`library_item` 给的）；只放行文献库里不在回收站、文件在的 PDF。
//!   1.3.0 第 5 期：种进知识库的本机 PDF 写 `FILE-3`（`kb_files.id`，`kb_search` 给的），放行它存进来的那一份；
//!   内部按负数传（`parse_file_id("FILE-3")` 是 -3，`library_pdf` 认）。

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

/// `PDF-12` → 12；`FILE-3`（知识库里的本机 PDF）→ -3
#[cfg(test)]
pub fn parse_file_id(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Some(f) = s.strip_prefix("FILE-").or_else(|| s.strip_prefix("file-")) {
        return f.trim().parse::<i64>().ok().filter(|n| *n > 0).map(|n| -n);
    }
    let s = s.strip_prefix("PDF-").or_else(|| s.strip_prefix("pdf-")).unwrap_or(s);
    s.trim().parse().ok().filter(|n| *n > 0)
}

/// 程序自己画一页的页图（`kb_search` 命中 PDF 的段落附那几页）：存成文件，标上「PDF-12 第 3 页」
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

/// 文献库里这个附件能不能给模型读：不在回收站、是 PDF、文件在。负数是知识库里的本机 PDF（`FILE-3` 是 -3）：
/// 还在知识库里、存进来的那一份在
pub fn library_pdf(c: &rusqlite::Connection, paths: &crate::paths::DataPaths, id: i64) -> Result<PathBuf, String> {
    if id < 0 {
        let f = crate::kb::files::file(c, -id)?.filter(|f| f.format == "pdf").ok_or_else(|| format!("知识库里没有 PDF 的 FILE-{}。", -id))?;
        if crate::kb::files::material_of(c, &f)?.is_none() {
            return Err(format!("FILE-{} 已经不在知识库里了。", -id));
        }
        let p = crate::kb::files::store_at(&paths.root).original(&f.sha256, &f.ext)?;
        return if p.is_file() { Ok(p) } else { Err(format!("FILE-{} 存进来的那一份不在了。", -id)) };
    }
    let attachments = &paths.attachments;
    let ok: bool = c
        .query_row(&format!("SELECT EXISTS (SELECT 1 FROM ({}) x WHERE x.attachment_id = ?1)", super::store::LIBRARY_PDFS), [id], |r| r.get(0))
        .map_err(crate::common::err)?;
    if !ok {
        return Err(format!("文献库里没有 PDF-{id}（不是 PDF、在回收站里，或者文件丢了）。"));
    }
    match crate::library::attachment_target(c, attachments, id)? {
        crate::library::Openable::File(p) => Ok(p),
        _ => Err(format!("PDF-{id} 不是文件。")),
    }
}
