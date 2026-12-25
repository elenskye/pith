//! 引擎工具的路径与编号互换，和交回的新文件。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

/// 引擎交回的一份内容：小的读进内存；大的（长录音转成的 WAV 能到 1 GB）从引擎的临时文件夹挪出来，写进项目时直接拷
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Bytes(Vec<u8>),
    File(Arc<Moved>),
}

/// 挪出来的临时文件，用完就删
#[derive(Debug, PartialEq)]
pub struct Moved(PathBuf);

impl Drop for Moved {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 超过这么大的不读进内存
const IN_MEMORY: u64 = 32 * 1024 * 1024;

impl Content {
    /// 收下引擎的一份附件（它的临时文件夹随调用结果一起删）
    pub(crate) fn take(path: &Path) -> std::io::Result<Content> {
        if std::fs::metadata(path)?.len() <= IN_MEMORY {
            return std::fs::read(path).map(Content::Bytes);
        }
        let to = std::env::temp_dir().join(format!("pith-out-{}", crate::common::new_uid().map_err(std::io::Error::other)?));
        let moved = Moved(to);
        std::fs::rename(path, &moved.0).or_else(|_| std::fs::copy(path, &moved.0).map(drop))?;
        Ok(Content::File(Arc::new(moved)))
    }

    pub(crate) fn write_to(&self, path: &Path) -> std::io::Result<()> {
        match self {
            Content::Bytes(b) => std::fs::write(path, b),
            Content::File(f) => std::fs::copy(&f.0, path).map(drop),
        }
    }

    pub(crate) fn into_bytes(self) -> std::io::Result<Vec<u8>> {
        match self {
            Content::Bytes(b) => Ok(b),
            Content::File(f) => std::fs::read(&f.0),
        }
    }
}

impl From<Vec<u8>> for Content {
    fn from(bytes: Vec<u8>) -> Content {
        Content::Bytes(bytes)
    }
}

/// 结果里的真路径换回模型写的编号
pub(crate) fn back_to_ids(text: &str, files: &[(String, PathBuf)]) -> String {
    let mut t = text.to_string();
    for (id, path) in files {
        t = t.replace(&*path.to_string_lossy(), id);
        if path.iter().any(|p| p == ".pith") && let Some(name) = path.file_name().and_then(|n| n.to_str()) && name.starts_with(".pith-") {
            t = t.replace(name, id);
            if let Some(stem) = path.file_stem().and_then(|n| n.to_str()) { t = t.replace(stem, id); }
        }
    }
    t
}

pub(crate) fn restore_ids(value: &mut Value, files: &[(String, PathBuf)]) {
    match value {
        Value::String(s) => *s = back_to_ids(s, files),
        Value::Array(items) => items.iter_mut().for_each(|v| restore_ids(v, files)),
        Value::Object(items) => items.values_mut().for_each(|v| restore_ids(v, files)),
        _ => {}
    }
}

/// 引擎工具能读哪些（2.0.0 第 3 期）：`FILE-n` 只认这几个库里的材料（空 = 全部）；项目里的对话还认项目里的路径
#[derive(Clone, Default)]
pub struct Scope {
    pub files: Option<Arc<crate::project::read::Files>>,
    pub attachments: Vec<crate::chat::refs::Ref>,
    pub decks: Option<crate::Studio>,
}

/// App 里：模型写的编号 → 能给引擎读的路径。`PDF-12`：文献库里的 PDF；`FILE-3`：知识库里存进来的本机文件；
/// 项目里的对话另认项目里的路径（相对主文件夹，挂的文件夹写完整路径；走不出项目的文件夹）；`Reports/` 里的只读
pub fn resolve(c: &rusqlite::Connection, paths: &crate::paths::DataPaths, scope: &Scope, id: &str) -> Result<PathBuf, String> {
    if Path::new(id.trim()).iter().any(|p| p.eq_ignore_ascii_case(".pith")) { return Err("不能读受保护目录。".into()); }
    if let Some(studio) = &scope.decks && id.trim().starts_with("Decks/") {
        return crate::decks::locate(studio, id.trim(), false).unwrap().map(|l| l.path).map_err(|e| e.to_string());
    }
    let path = resolve_other(c, paths, scope, id)?;
    if let Some(studio) = &scope.decks && let Some(found) = crate::decks::locate(studio, &path.to_string_lossy(), false) {
        let located = found.map_err(|e| e.to_string())?;
        if let crate::decks::Kind::Version(_) = located.kind { return Ok(located.path); }
        return Err("草稿只能用 Decks/ 下的草稿引用。".into());
    }
    if path.iter().any(|p| p.eq_ignore_ascii_case(".pith")) { return Err("不能读受保护目录。".into()); }
    Ok(path)
}

fn resolve_other(c: &rusqlite::Connection, paths: &crate::paths::DataPaths, scope: &Scope, id: &str) -> Result<PathBuf, String> {
    let bad = || {
        let project = if scope.files.is_some() { "，或者项目里的文件（相对主文件夹的路径）" } else { "" };
        format!("file 要写文献库里 PDF 的编号（如 PDF-12，pith_library_search 给的），或者 Sources 里本机文件的编号（如 FILE-3，pith_search 给的）{project}。")
    };
    let s = id.trim();
    if s.starts_with("Decks/") { return Err(bad()); }
    if s.to_ascii_uppercase().starts_with("ATT-") {
        let r = scope.attachments.iter().find(|r| r.uid.eq_ignore_ascii_case(s)).ok_or("这段对话没有这个附件。")?;
        let path = Path::new(r.path.as_deref().unwrap_or(""));
        let fence = crate::project::fence(c, &paths.root);
        if path.canonicalize().is_err() {
            return Err(format!("附件「{}」找不到了，可能挪了或删了，请站主重新附进来。", r.title));
        }
        let path = crate::chat::attach::check(&fence, path).map_err(|e| format!("附件「{}」读不了。{e}", r.title))?;
        return Ok(path);
    }
    if let Some(n) = s.strip_prefix("FILE-").or_else(|| s.strip_prefix("file-"))
        && let Ok(n) = n.trim().parse::<i64>()
        && n > 0
    {
        return crate::kb::files::tool_file(c, &paths.root, n);
    }
    if let Some(n) = s.strip_prefix("PDF-").or_else(|| s.strip_prefix("pdf-"))
        && let Ok(n) = n.trim().parse::<i64>()
        && n > 0
    {
        return crate::pdf::tools::library_pdf(c, paths, n);
    }
    if s.starts_with("Skills/pith-ppt/templates/") {
        return crate::decks::templates::resolve(&crate::studio::resolve(c, &paths.root), s);
    }
    if let Some(studio) = &scope.decks {
        let path = Path::new(s);
        let given = if let Some(rest) = s.strip_prefix("~/") { Some(crate::project::home().join(rest)) }
            else if path.is_absolute() { Some(path.to_owned()) }
            else { scope.files.as_ref().map(|f| f.root.join(path)) };
        if let Some(given) = given && let Some(found) = crate::decks::locate(studio, &given.to_string_lossy(), false) {
            return found.map(|l| l.path).map_err(|e| e.to_string());
        }
    }
    let report = || scope.decks.as_ref().and_then(|studio| report_file(studio, s));
    match &scope.files {
        Some(f) => {
            let real = match f.resolve(s) {
                Ok(real) => real,
                Err(why) => return report().ok_or(why),
            };
            if real.is_dir() {
                return Err(format!("{s} 是文件夹，用 list_directory 看。"));
            }
            Ok(real)
        }
        None => report().ok_or_else(bad),
    }
}

/// `Reports/` 里的文件（Word 成品、`.bib`、送检的报告），只读：改稿的工具在 `ChatEnv::engine` 里拦。写成相对路径、`~/…`、完整路径都行
fn report_file(studio: &crate::Studio, raw: &str) -> Option<PathBuf> {
    let given = raw.strip_prefix("~/").map_or_else(|| PathBuf::from(raw), |rest| crate::project::home().join(rest));
    let rel = if given.is_absolute() { studio.rel(&given)? } else { raw.to_string() };
    studio.abs(&rel).filter(|_| rel.starts_with("Reports/"))?;
    let (path, meta) = crate::studio_index::current(studio, &rel).ok()??;
    meta.is_file().then_some(path)
}

/// 在 `Reports/` 里、又不在这个项目里的：只读
pub fn report_only(studio: &crate::Studio, files: Option<&crate::project::read::Files>, path: &Path) -> bool {
    studio.rel(path).is_some_and(|rel| rel.starts_with("Reports/")) && !files.is_some_and(|f| f.inside(path))
}
