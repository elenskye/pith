//! 按章排版报告，Word 每次另存一版。
mod cite;
mod layout;
pub(crate) mod templates;
#[cfg(test)]
pub(crate) mod tests;

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use engine_word::{Cancel, Document, Error, create, fill, neutral::Doc, read::ReadOptions};
use pith_word::report::front::{has_front, prepend_front};
use serde::Serialize;

use crate::Studio;

#[derive(Debug, Serialize)]
pub(crate) struct Typeset {
    pub(crate) path: String,
    pub(crate) version: u64,
    pub(crate) paragraphs: usize,
    pub(crate) headings: usize,
    pub(crate) pictures: usize,
    pub(crate) citations: usize,
    pub(crate) notices: Vec<String>,
    pub(crate) warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Problem {
    file: String,
    line: usize,
    kind: &'static str,
    message: String,
}

#[derive(Debug)]
pub(crate) enum Rejected {
    Invalid,
    Missing,
    Problems(Vec<Problem>),
    Failed(String),
}

impl Problem {
    fn new(file: &str, line: usize, kind: &'static str, message: impl Into<String>) -> Self {
        Self { file: file.into(), line, kind, message: message.into() }
    }
}

fn report_folder<'a>(studio: &Studio, folder: &'a str) -> Result<(&'a str, PathBuf), Rejected> {
    let name = folder.strip_prefix("Reports/").unwrap_or(folder);
    if name.trim().is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\0']) {
        return Err(Rejected::Invalid);
    }
    let reports = studio.root.join("Reports");
    let path = reports.join(name);
    for dir in [&reports, &path] {
        match fs::symlink_metadata(dir) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(Rejected::Invalid),
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(Rejected::Missing),
            Err(_) => return Err(Rejected::Failed("读不了报告文件夹。".into())),
        }
    }
    Ok((name, path))
}

pub(crate) fn typeset(
    studio: &Studio, folder: &str, template: &str, cancel: &Cancel,
) -> Result<Typeset, Rejected> {
    typeset_with_versions(studio, folder, template, cancel, &templates::NATIVE)
}

fn typeset_with_versions(
    studio: &Studio, folder: &str, template: &str, cancel: &Cancel, natives: &[(&str, &str, u32)],
) -> Result<Typeset, Rejected> {
    let (name, dir) = report_folder(studio, folder)?;
    if template.trim().is_empty() || matches!(template, "." | "..") || template.contains(['/', '\\', '\0']) {
        return Err(Rejected::Invalid);
    }

    templates::ensure_native(studio).map_err(Rejected::Failed)?;
    let template_name = template;
    let mut problems = Vec::new();
    let template = templates::load(studio, template).map_err(|message| {
        problems.push(Problem::new("", 0, "template", message));
    }).ok();
    let props = template.as_deref().map(templates::template_props).unwrap_or_default();
    let mut options = create::Options { template, ..Default::default() };
    let root = dir.canonicalize().map_err(|_| Rejected::Failed("读不了报告文件夹。".into()))?;
    let layout::Manuscript { mut doc, title, fields, citations, mut notices, mut warnings } =
        layout::manuscript(&root, name, &props, &mut options.media, &mut problems);
    if props.get("PithTitle").is_none_or(|value| value != "no") {
        doc.title = title;
    }

    if cancel.is_cancelled() {
        return Err(Rejected::Failed("排版已取消。".into()));
    }
    let created = if problems.is_empty() {
        match create::docx_cancellable(&doc, &options, cancel) {
            Ok(created) => Some(created),
            Err(_) if cancel.is_cancelled() => return Err(Rejected::Failed("排版已取消。".into())),
            Err(_) if create::docx_cancellable(&Doc::default(), &options, cancel).is_err() => {
                problems.push(Problem::new("", 0, "template", "打不开排版模板。"));
                None
            }
            Err(_) => return Err(Rejected::Failed("生成不了报告 Word。".into())),
        }
    } else {
        // 稿件有问题时也检查模板，便于一次改齐。
        if options.template.is_some() {
            options.media.clear();
            if create::docx_cancellable(&Doc::default(), &options, cancel).is_err() {
                problems.push(Problem::new("", 0, "template", "打不开排版模板。"));
            }
        }
        None
    };
    if cancel.is_cancelled() {
        return Err(Rejected::Failed("排版已取消。".into()));
    }
    let Some(created) = created else {
        problems.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        return Err(Rejected::Problems(problems));
    };
    let mut bytes = created.bytes;
    let mut paragraphs = created.paragraphs;
    if let Some(template) = options.template.as_deref().filter(|bytes| has_front(bytes)) {
        let failed = |e: Error| Rejected::Failed(format!("填不了前置页：{e}"));
        let template_doc = Document::open(template).map_err(failed)?;
        let values = fields.into_iter().filter(|(_, value)| !value.trim().is_empty())
            .map(|(key, value)| (key, value.into())).collect();
        let args = fill::FillArgs { values: Some(values), missing: fill::Missing::Empty, ..Default::default() };
        let filled = match fill::apply(&template_doc, &args, cancel) {
            Ok(filled) => Some(filled),
            // 手写的前置页也可以没有占位。
            Err(Error::NotEditable(reason)) if reason.starts_with("模板里没有能填的：") => None,
            Err(e) => return Err(failed(e)),
        };
        let front = if let Some(filled) = &filled {
            let missing: std::collections::BTreeSet<_> = filled.blanked.iter().map(String::as_str)
                .chain(filled.unfilled.iter().map(|hit| hit.key.as_str())).collect();
            if !missing.is_empty() {
                notices.push(format!("封面没填：{}", missing.into_iter().collect::<Vec<_>>().join("、")));
            }
            warnings.extend(filled.warnings.iter().cloned());
            &filled.bytes
        } else {
            template
        };
        bytes = prepend_front(&bytes, front).map_err(Rejected::Failed)?;
        paragraphs = Document::open(&bytes).and_then(|doc| doc.read(&ReadOptions::ALL)).map_err(failed)?.total;
    }
    if let Some((base, old, current)) = templates::newer_base(&props, natives) {
        notices.push(format!("{template_name} 派生自 {base} 第 {old} 版，原生已到第 {current} 版"));
    }
    let (version, filename) = save(&dir, name, &bytes, cancel)?;
    Ok(Typeset {
        path: format!("Reports/{name}/{filename}"),
        version,
        paragraphs,
        headings: created.headings,
        pictures: created.pictures,
        citations,
        notices,
        warnings,
    })
}

fn newest(dir: &Path, name: &str) -> std::io::Result<Option<(u64, PathBuf)>> {
    let prefix = format!("{name}-v");
    let mut best = None;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| !ext.eq_ignore_ascii_case("docx")) || !entry.file_type()?.is_file() {
            continue;
        }
        let Some(digits) = path.file_stem().and_then(|s| s.to_str()).and_then(|s| s.strip_prefix(&prefix)) else { continue };
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(version) = digits.parse()
            && best.as_ref().is_none_or(|(n, p)| (version, &path) > (*n, p))
        {
            best = Some((version, path));
        }
    }
    Ok(best)
}

pub(crate) fn latest(studio: &Studio, folder: &str) -> Option<PathBuf> {
    let (name, dir) = report_folder(studio, folder).ok()?;
    newest(&dir, name).ok().flatten().map(|(_, path)| path)
}

fn save(dir: &Path, name: &str, bytes: &[u8], cancel: &Cancel) -> Result<(u64, String), Rejected> {
    let failed = |_| Rejected::Failed("存不了报告 Word。".into());
    let mut version = newest(dir, name).map_err(failed)?.map_or(0, |(version, _)| version);
    let id = crate::common::new_uid().map_err(|_| Rejected::Failed("建不了排版临时文件。".into()))?;
    let temp = dir.join(format!(".pith-report-{id}.tmp"));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temp).map_err(failed)?;
    let written = file.write_all(bytes).map_err(failed);
    drop(file);
    let result = written.and_then(|()| {
        loop {
            if cancel.is_cancelled() {
                return Err(Rejected::Failed("排版已取消。".into()));
            }
            version = version.checked_add(1).ok_or_else(|| Rejected::Failed("报告版本号已用尽。".into()))?;
            let filename = format!("{name}-v{version}.docx");
            match fs::hard_link(&temp, dir.join(&filename)) {
                Ok(()) => return Ok((version, filename)),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(failed(e)),
            }
        }
    });
    let _ = fs::remove_file(temp);
    result
}

#[tauri::command]
pub(crate) fn reports_open_latest(
    app: crate::AppHandle, state: tauri::State<'_, crate::AppState>, path: String,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let file = latest(&state.studio(), &path).ok_or("还没排过。")?;
    app.opener().open_path(file.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|_| "打不开报告 Word。".into())
}
