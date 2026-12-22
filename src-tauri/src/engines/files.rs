//! 引擎工具的文件参数、路径与编号互换。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

/// 参数里哪几处是文件（模型写编号或项目里的路径，Pith 换成真路径、放进允许读的）：`file`、`files`；`pdf_edit` 的附加 PDF
/// （`sources`）、`word_create` 的模板（`template`）和 `doc` 里图片的 `src`、`word_compare` 的两份（`old`、`new`）、
/// `word_image` 每项的 `src`、`excel_image` 的 `add`、`replace` 每项的 `path`。先列 `file` 这类（第一个当这次的「文件」）
pub(crate) fn file_fields(name: &str) -> &'static [&'static str] {
    match name {
        "pdf_edit" => &["file", "files", "sources"],
        "word_create" => &["template", "doc"],
        "ppt_create" => &["template", "pages"],
        "ppt_object" => &["file", "edits"],
        "ppt_readback" | "word_readback" => &["file", "original"],
        "word_compare" => &["old", "new"],
        "excel_image" => &["file", "files", "add", "replace"],
        "word_image" => &["file", "files", "ops"],
        _ => &["file", "files"],
    }
}

pub(crate) fn file_slots<'v>(name: &str, input: &'v mut Value) -> Vec<&'v mut Value> {
    let keys = file_fields(name);
    let (mut keyed, mut extra) = (Vec::new(), Vec::new());
    let Some(o) = input.as_object_mut() else { return keyed };
    for (k, v) in o.iter_mut() {
        let k = k.as_str();
        if !keys.contains(&k) {
            continue;
        }
        let field = match k {
            "add" | "replace" => "path",
            "ops" => "src",
            "pages" => {
                for page in v.as_array_mut().into_iter().flatten() {
                    for object in page.get_mut("objects").and_then(Value::as_array_mut).into_iter().flatten() {
                        if let Some(src) = object.pointer_mut("/picture/src") { extra.push(src); }
                    }
                }
                continue;
            }
            "edits" => {
                for item in v.as_array_mut().into_iter().flatten() {
                    if let Some(src) = item.pointer_mut("/object/picture/src") { extra.push(src); }
                }
                continue;
            }
            "doc" => {
                pictures(v, &mut extra);
                continue;
            }
            _ => {
                match v {
                    Value::Array(a) => keyed.extend(a.iter_mut()),
                    one => keyed.push(one),
                }
                continue;
            }
        };
        for item in v.as_array_mut().into_iter().flatten() {
            if let Some(p) = item.get_mut(field) {
                extra.push(p);
            }
        }
    }
    keyed.extend(extra);
    keyed
}

/// 中性文档里每张图（块和行内的 `{"type": "picture", "src": …}`，表格、列表、链接里的也算）的 `src`
fn pictures<'v>(v: &'v mut Value, out: &mut Vec<&'v mut Value>) {
    match v {
        Value::Object(o) => {
            let picture = o.get("type").and_then(Value::as_str) == Some("picture");
            for (k, x) in o.iter_mut() {
                if picture && k == "src" {
                    out.push(x);
                } else {
                    pictures(x, out);
                }
            }
        }
        Value::Array(a) => {
            for x in a.iter_mut() {
                pictures(x, out);
            }
        }
        _ => {}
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
/// 项目里的对话另认项目里的路径（相对主文件夹，挂的文件夹写完整路径；走不出项目的文件夹）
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
        if let Some(image) = &r.image
            && path.extension().is_some_and(|e| matches!(e.to_string_lossy().to_ascii_lowercase().as_str(), "heic" | "heif" | "tif" | "tiff" | "webp"))
        {
            let snapshot = crate::gateway::images::file(&paths.chat_images, &image.sha256, &image.media_type);
            if !std::fs::symlink_metadata(&snapshot).is_ok_and(|m| m.is_file()) {
                return Err(format!("附件「{}」的图片找不到了，请站主重新附进来。", r.title));
            }
            return Ok(snapshot);
        }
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
    match &scope.files {
        Some(f) => {
            let real = f.resolve(s)?;
            if real.is_dir() {
                return Err(format!("{s} 是文件夹，用 list_directory 看。"));
            }
            Ok(real)
        }
        None => Err(bad()),
    }
}
