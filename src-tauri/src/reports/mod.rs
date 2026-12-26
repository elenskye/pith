//! 按章排版报告，Word 每次另存一版；排版后留底并记指纹，支持读回站主改动。
mod against;
mod base;
mod bib_match;
pub(crate) mod bibtex;
pub(crate) mod check;
mod cite;
pub(crate) mod data;
pub(crate) mod fork;
mod layout;
mod metrics;
mod numbers;
pub(crate) mod readback;
mod record;
pub(crate) mod round;
mod style_notes;
pub(crate) mod templates;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_against;
#[cfg(test)]
mod tests_bibtex;
#[cfg(test)]
mod tests_bibtex_match;
#[cfg(test)]
mod tests_bibtex_refs;
#[cfg(test)]
mod tests_fork;
#[cfg(test)]
mod tests_metrics;
#[cfg(test)]
mod tests_outside;
#[cfg(test)]
mod tests_round;
#[cfg(test)]
mod tests_versions;

use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use engine_word::{Cancel, Document, Error, NS_W, create, fill, neutral::{Block, Doc}, read::ReadOptions};
use pith_word::report::front::{has_front, prepend_front};
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use crate::{Studio, notes::{self, WriteGuard}, project::undo::{self, Undone}};
use data::DataScope;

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
    /// `notices`、`warnings` 里和数据有关的几条，另写进给模型看的字
    #[serde(skip)]
    pub(crate) reminders: Vec<String>,
    /// 这次排版的标识：版本记录里记着，日志拿它当编号
    #[serde(skip)]
    log_id: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Problem {
    file: String,
    line: usize,
    kind: &'static str,
    message: String,
    /// 说的是数据里的哪个键
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<String>,
}

#[derive(Debug)]
pub(crate) enum Rejected {
    Invalid,
    Missing,
    Edited(u64),
    Locked(u64),
    Refused(String),
    Problems(Vec<Problem>),
    Failed(String),
}

impl Problem {
    fn new(file: &str, line: usize, kind: &'static str, message: impl Into<String>) -> Self {
        Self { file: file.into(), line, kind, message: message.into(), key: None }
    }
}

#[cfg(test)]
pub(crate) fn metrics_file_ok(bytes: &[u8]) -> bool {
    metrics::parse(bytes).is_ok_and(|metrics| metrics.is_empty())
}

/// 同一 Studio 的报告排版和读回串行化，不占笔记写锁。
pub(super) struct ReportGuard {
    _file: crate::common::Flocked,
}

impl ReportGuard {
    pub(super) fn take(studio: &Studio) -> Result<Self, Rejected> {
        Self::lock(studio, true)?.ok_or_else(|| Rejected::Failed("报告锁拿不到。".into()))
    }

    /// 撤销时用，拿不到就报错、不等：已经拿着笔记写锁，等报告锁会和写章（先报告锁再笔记锁）互相等
    fn for_undo(studio: &Studio) -> Result<Self, String> {
        Self::lock(studio, false).map_err(|_| "报告锁拿不到。")?.ok_or_else(|| "报告正在排版、读回或改写，等一下再撤。".into())
    }

    fn lock(studio: &Studio, wait: bool) -> Result<Option<Self>, Rejected> {
        let dir = studio.root.join(".pith");
        fs::create_dir_all(&dir).map_err(|e| Rejected::Failed(format!("建不了 .pith 目录：{e}")))?;
        if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
            return Err(Rejected::Failed("Studio 的 .pith 请用实际文件夹。".into()));
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(dir.join("reports.lock"))
            .map_err(|e| Rejected::Failed(format!("打不开报告锁：{e}")))?;
        let op = if wait { libc::LOCK_EX } else { libc::LOCK_EX | libc::LOCK_NB };
        loop {
            // 每次 open 独立持有 file description，同进程多线程与跨进程均靠 flock 串行。
            if unsafe { libc::flock(file.as_raw_fd(), op) } == 0 {
                return Ok(Some(Self { _file: crate::common::Flocked(file) }));
            }
            let error = std::io::Error::last_os_error();
            if error.kind() == ErrorKind::WouldBlock {
                return Ok(None);
            }
            if error.kind() != ErrorKind::Interrupted {
                return Err(Rejected::Failed(format!("报告锁拿不到：{error}")));
            }
        }
    }
}

fn report_folder<'a>(studio: &Studio, folder: &'a str, create: bool) -> Result<(&'a str, PathBuf), Rejected> {
    let name = folder.strip_prefix("Reports/").unwrap_or(folder);
    if name.trim().is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\0']) {
        return Err(Rejected::Invalid);
    }
    if !studio.root.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err(Rejected::Invalid);
    }
    let reports = studio.root.join("Reports");
    let path = reports.join(name);
    for dir in [&reports, &path] {
        match fs::symlink_metadata(dir) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(Rejected::Invalid),
            Err(e) if e.kind() == ErrorKind::NotFound && create => {
                fs::create_dir(dir).map_err(|_| Rejected::Failed("建不了报告文件夹。".into()))?;
            }
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(Rejected::Missing),
            Err(_) => return Err(Rejected::Failed("读不了报告文件夹。".into())),
        }
    }
    Ok((name, path))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn write(
    data: &Path, studio: &Studio, folder: &str, file: &str, markdown: &str, seen: Option<&str>, client: &str, model: &str, stop: &std::sync::atomic::AtomicBool,
) -> Result<(String, Option<String>), Rejected> {
    let Some(name) = folder.strip_prefix("Reports/") else {
        return Err(Rejected::Refused(format!("folder「{folder}」不在 Reports/ 下。")));
    };
    if name.trim().is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\0']) {
        return Err(Rejected::Refused(format!("报告名「{name}」不能为空、以 . 开头或含 /。")));
    }
    if file.contains("..") || file.contains(['\\', '\0']) || file.split('/').any(|part| part.is_empty() || part.starts_with('.'))
        || !Path::new(file).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        || Path::new(file).file_stem().and_then(|s| s.to_str()).is_none_or(|s| s.trim().is_empty())
    {
        return Err(Rejected::Refused(format!("file「{file}」不是 .md 文件名，也不是大纲.md 里那样的章节路径。")));
    }
    let nested = file.contains('/');
    if !studio.root.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err(Rejected::Invalid);
    }
    // 先拿报告锁再拿笔记写锁（排版、读回只拿报告锁），同一文件夹里排版写出的文件不会落进这次的快照前后
    let _report = ReportGuard::take(studio)?;
    let _guard = WriteGuard::take_unless(studio, stop).map_err(Rejected::Failed)?;
    let (title, dir) = report_folder(studio, folder, !nested).map_err(|e| match e {
        Rejected::Missing => Rejected::Refused(format!("没有 {folder}。")),
        e => e,
    })?;
    let linked = nested.then(|| round::record_file(&dir, file).unwrap_or_else(|| linked_chapter(&dir, file))).transpose()?;
    let file = linked.as_deref().unwrap_or(file);
    let target = dir.join(file);
    let old = match target.symlink_metadata() {
        Ok(meta) if meta.is_file() => Some(target.clone()),
        Ok(_) => return Err(Rejected::Invalid),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(_) => return Err(Rejected::Failed("读不了报告稿件。".into())),
    };
    let before = old.as_ref().map(|old| fs::read_to_string(old).map_err(|e| match e.kind() {
        ErrorKind::InvalidData => Rejected::Refused(format!("{file} 不是 UTF-8 文字，请站主先转好。")),
        _ => Rejected::Failed("读不了报告稿件。".into()),
    })).transpose()?;
    let path = format!("{folder}/{file}");
    let entry = notes::LogEntry {
        id: crate::common::new_uid().map_err(Rejected::Failed)?,
        at: crate::text::now_iso(),
        action: if old.is_some() { "update" } else { "create" }.into(),
        kind: "report".into(), path: path.clone(), note: None, title: title.into(),
        client: client.into(), model: model.into(),
        deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes: Default::default(),
    };
    if before.as_deref() == Some(markdown) {
        return Ok((path, None));
    }
    // 站主（或别的 Agent）后来改过的不能整章盖掉：没读过、读的是旧的都退回
    if let Some(now) = &before && seen != Some(notes::form::rev(now).as_str()) {
        return Err(Rejected::Refused(format!(
            "{file} {}，没有写。用 pith_read 读 `{path}`（长的读到底），改好再带上它给的 rev 写。",
            if seen.is_some() { "后来又改过" } else { "已经有了" },
        )));
    }
    let writes = [notes::Write { expected: Some(before), old, target, text: Some(markdown.into()) }];
    let log_id = entry.id.clone();
    notes::commit_files(data, studio, &dir, &writes, entry, true, stop).map_err(Rejected::Failed)?;
    Ok((path, Some(log_id)))
}

/// 子文件夹里的稿件只收 大纲.md 已经链到、已经在的章，不经软链接。交回盘上真正的相对路径
fn linked_chapter(dir: &Path, file: &str) -> Result<String, Rejected> {
    let refuse = |why: &str| Rejected::Refused(format!("子文件夹里只能改 大纲.md 已经链到、已经在的章，「{file}」{why}"));
    let root = dir.canonicalize().map_err(|_| Rejected::Failed("读不了报告文件夹。".into()))?;
    let real = fork::place(&root, file).map_err(refuse)?;
    let mut problems = Vec::new();
    let outline = layout::read_optional(&root, layout::OUTLINE, "layout", &mut problems);
    let linked = layout::outline(&root, outline.as_deref(), &mut problems).chapters()
        .any(|(chapter, _)| fork::place(&root, chapter).is_ok_and(|chapter| chapter == real));
    if outline.is_some() && linked { Ok(real) } else { Err(refuse("没链到。")) }
}

/// 只排版、不记日志（测试用；工具走 [`typeset_logged`]）
#[cfg(test)]
pub(crate) fn typeset(
    studio: &Studio, folder: &str, template: &str, cancel: &Cancel,
) -> Result<Typeset, Rejected> {
    typeset_with_versions(studio, folder, template, cancel, &templates::NATIVE)
}

/// 排版并记一条 Studio 日志（`log`，一般是 [`log_typeset`]），交回（排版结果, 日志编号）。
/// 两步都成才算排好：日志记不下（撤不了）就在报告锁里把刚发布的这一版撤回（同撤销，版号不再用），报失败
pub(crate) fn typeset_logged(
    data: &Path, studio: &Studio, scope: &DataScope, folder: &str, template: &str, cancel: &Cancel,
    log: impl FnOnce(&Typeset) -> Result<String, String>,
) -> Result<(Typeset, String), Rejected> {
    let mut logged = None;
    let out = typeset_inner(studio, scope, folder, template, cancel, &templates::NATIVE, |dir, out| {
        let e = match log(out) {
            Ok(id) => {
                logged = Some(id);
                return Ok(());
            }
            Err(e) => e,
        };
        let file = out.path.rsplit_once('/').map_or(out.path.as_str(), |(_, file)| file);
        Err(Rejected::Failed(match record::retire(data, dir, file, out.version) {
            Ok(true) => format!("v{} 排好了，但记不进 Studio 日志（{e}），撤不了，已撤回；再排一次。", out.version),
            Ok(false) => format!("v{} 排好了，但记不进 Studio 日志（{e}），撤不了；Word 刚被改过，没撤回。", out.version),
            Err(r) => format!("v{} 排好了，但记不进 Studio 日志（{e}），撤不了；撤回也没成（{r}）。", out.version),
        }))
    })?;
    Ok((out, logged.unwrap_or_default()))
}

#[cfg(test)]
fn typeset_with_versions(
    studio: &Studio, folder: &str, template: &str, cancel: &Cancel, natives: &[(&str, &str, u32)],
) -> Result<Typeset, Rejected> {
    typeset_inner(studio, &DataScope::studio_only(studio), folder, template, cancel, natives, |_, _| Ok(()))
}

/// `published`：发布以后、放报告锁之前调（记日志）；出错交回它的错
fn typeset_inner(
    studio: &Studio, scope: &DataScope, folder: &str, template: &str, cancel: &Cancel, natives: &[(&str, &str, u32)],
    published: impl FnOnce(&Path, &Typeset) -> Result<(), Rejected>,
) -> Result<Typeset, Rejected> {
    report_folder(studio, folder, false)?;
    if template.trim().is_empty() || matches!(template, "." | "..") || template.contains(['/', '\\', '\0']) {
        return Err(Rejected::Invalid);
    }
    templates::ensure_native(studio).map_err(Rejected::Failed)?;
    let _guard = ReportGuard::take(studio)?;
    let (name, dir) = report_folder(studio, folder, false)?;
    let mut record = record::load(&dir)?.unwrap_or_default();
    record::check_before_typeset(&dir, name, &mut record, cancel)?;
    let template_name = template;
    let mut problems = Vec::new();
    let raw_template = templates::load(studio, template).map_err(|message| {
        problems.push(Problem::new("", 0, "template", message));
    }).ok();
    let props = raw_template.as_deref().map(templates::template_props).unwrap_or_default();
    let mut options = create::Options { template: raw_template.clone(), ..Default::default() };
    let root = dir.canonicalize().map_err(|_| Rejected::Failed("读不了报告文件夹。".into()))?;
    let layout::Manuscript {
        sections, title, fields, format_notes, chapter_hashes, outline, references, texts,
        citations, mut notices, mut warnings, data, numbers, mut reminders, ..
    } = layout::manuscript(studio, scope, &root, &base::title(&dir, name), &props, &mut options.media, &mut problems);
    let mut doc = Doc::default();
    let english = props.get("PithLang").is_some_and(|s| s == "en");
    if english {
        // 模板没定义的样式由引擎补，行内代码也可能直接指定字体。
        doc.look.fonts.heading = doc.look.fonts.body.clone();
        doc.look.fonts.code = doc.look.fonts.body.latin.clone();
    }
    let has_title = props.get("PithTitle").is_none_or(|value| value != "no");
    if has_title {
        doc.title = title;
    }

    if let Some(tpl) = raw_template.as_deref()
        && !format_notes.is_empty()
    {
        options.template = Some(style_notes::apply_styles(tpl, &format_notes, &mut problems, cancel)?);
    }

    if cancel.is_cancelled() {
        return Err(Rejected::Failed("排版已取消。".into()));
    }
    let mut boundaries = Vec::new();
    let order = layout::order(&sections);
    for (file, blocks) in sections.into_iter().filter(|(_, blocks)| !blocks.is_empty()) {
        let padding = matches!((doc.blocks.last(), blocks.first()), (Some(Block::Table { .. }), Some(Block::Table { .. })));
        let bookmark = format!("PithChapter{}", boundaries.len());
        doc.blocks.push(Block::Para { inlines: Vec::new(), align: None, bookmark: Some(bookmark.clone()) });
        doc.blocks.extend(blocks);
        boundaries.push((bookmark, file, padding));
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
    let (mut bytes, mut chapter_ranges) = chapter_ranges(&created.bytes, &boundaries, english)?;
    let mut front_paras = 0;
    if let Some(template) = raw_template.as_deref().filter(|bytes| has_front(bytes)) {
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
        front_paras = Document::open(front)
            .and_then(|doc| doc.read(&ReadOptions::ALL))
            .map_err(failed)?
            .total;
        bytes = prepend_front(&bytes, front).map_err(Rejected::Failed)?;
    }

    for range in &mut chapter_ranges {
        range.start += front_paras;
        range.end += front_paras;
    }
    if !format_notes.is_empty() {
        bytes = style_notes::apply_paragraphs(&bytes, &format_notes, front_paras, &mut notices, &mut problems, cancel)?;
    }
    if !problems.is_empty() {
        return Err(Rejected::Problems(problems));
    }

    // 页眉页脚的域先算好：Word 打开不问、原样存一遍内容不变（`pith_word::report::fields`）
    let title = (has_title && !doc.title.is_empty()).then_some(doc.title.as_str());
    bytes = pith_word::report::fields::settle(&bytes, title).map_err(Rejected::Failed)?;

    let final_doc = Document::open(&bytes)
        .map_err(|e| Rejected::Failed(format!("核对生成的 Word 失败：{e}")))?;
    let paragraphs = final_doc.read(&ReadOptions::ALL)
        .map_err(|e| Rejected::Failed(format!("读不了生成的 Word：{e}")))?.total;
    let fingerprint = engine_word::readback::fingerprint(&final_doc, cancel)
        .map_err(|_| {
            if cancel.is_cancelled() {
                Rejected::Failed("排版已取消。".into())
            } else {
                Rejected::Failed("算不出报告内容指纹。".into())
            }
        })?
        .value;

    #[cfg(test)]
    tests_fork::BEFORE_PUBLISH.with_borrow_mut(|hook| if let Some(hook) = hook.take() { hook() });
    if let Some((base, old, current)) = templates::newer_base(&props, natives) {
        notices.push(format!("{template_name} 派生自 {base} 第 {old} 版，原生已到第 {current} 版"));
    }
    // 拿排进去的这一稿对照，不重读：盘上的可能又变了
    let now = against::Side {
        outline: outline.as_deref(), references: references.as_deref(),
        chapters: order.iter().filter_map(|file| Some((file.as_str(), texts.get(file)?.as_str()))).collect(),
    };
    let against = check::base_reminders(&root, &now, data.as_ref());
    // 排的时候站主可能又存了一笔：发布以后最新的是新版，旧版上的改动就没人拦了
    record::check_before_typeset(&dir, name, &mut record, cancel)?;
    let version = record::next_version(&dir, name, &record)?;
    let filename = format!("{name}-v{version}.docx");
    let log_id = crate::common::new_uid().map_err(Rejected::Failed)?;
    let entry = record::VersionRecord {
        version,
        file: filename.clone(),
        sha256: zotero_import::util::sha256_hex(&bytes), same_as: None,
        fingerprint,
        template: template_name.to_string(),
        base: props.get("PithBase").cloned(),
        base_version: props.get("PithBaseVersion").and_then(|v| v.parse().ok()),
        chapters: chapter_hashes,
        order,
        chapter_ranges,
        typeset_at: crate::text::now_iso(),
        read_back: None,
        reading: None,
        pristine_from: None,
        data,
        log: Some(log_id.clone()),
    };
    let unbound = check::reminders(&numbers);
    notices.extend(unbound.iter().cloned());
    reminders.extend(unbound);
    notices.extend(against.iter().cloned());
    reminders.extend(against);
    let sent = base::exists(&dir).then_some(&texts);
    record::publish(&dir, &bytes, &record, entry, sent, cancel)?;
    let out = Typeset {
        path: format!("Reports/{name}/{filename}"),
        version,
        paragraphs,
        headings: created.headings,
        pictures: created.pictures,
        citations,
        notices,
        warnings,
        reminders,
        log_id,
    };
    published(&dir, &out)?;
    Ok(out)
}

/// 排版记一条 Studio 日志（撤销走 [`undo_typeset`]），交回日志编号
pub(crate) fn log_typeset(studio: &Studio, out: &Typeset, client: &str, model: &str) -> Result<String, String> {
    use crate::project::undo::{Change, Folder, Round, STUDIO};
    let (folder, file) = out.path.rsplit_once('/').ok_or("报告位置有误。")?;
    let dir = studio.abs(folder).ok_or("报告位置有误。")?;
    let entry = notes::LogEntry {
        id: out.log_id.clone(),
        at: crate::text::now_iso(),
        action: "typeset".into(),
        kind: "report".into(), path: out.path.clone(), note: None,
        title: folder.strip_prefix("Reports/").unwrap_or(folder).into(),
        client: client.into(), model: model.into(), deleted: false, skill_manual: None,
        // 不拍快照：撤销时比的是留底（排出来的原样），见 `record::retire`
        round: Some(Round {
            project: STUDIO.into(),
            folders: vec![Folder { root: dir.to_string_lossy().into_owned(), before: String::new(), after: String::new(), at: 0 }],
            files: vec![Change { path: file.into(), kind: "create".into() }],
            undone: false,
        }),
        undoes: None, merged: None, hashes: Default::default(),
    };
    let _guard = WriteGuard::take(studio)?;
    let mut log = notes::log::open(studio)?;
    notes::log::append(&mut log, &entry)?;
    Ok(entry.id)
}

/// 撤销写章、写 `.bib`（`notes::log_undo` 调，已拿着笔记写锁）：排版、读回时不换稿子
pub(crate) fn undo_write(data: &Path, studio: &Studio, round: &undo::Round) -> Result<Undone, String> {
    let _guard = ReportGuard::for_undo(studio)?;
    undo::undo(data, Some(studio), round, false)
}

/// 撤销一次排版（`notes::log_undo` 调，已拿着笔记写锁）：Word 还是排出来那份才删，动过的交回冲突
pub(crate) fn undo_typeset(data: &Path, studio: &Studio, entry: &notes::LogEntry) -> Result<Undone, String> {
    let (folder, file) = entry.path.rsplit_once('/').ok_or("报告日志的位置有误。")?;
    let (_, dir) = report_folder(studio, folder, false).map_err(|_| "报告文件夹不在了，撤不了。")?;
    let (_, version) = split_version(Path::new(file)).ok_or("报告日志的位置有误。")?;
    let _guard = ReportGuard::for_undo(studio)?;
    // 文件夹删了重建，会又排出同名的一版。早先的记录没有标识，照旧
    let known = record::peek(&dir).ok().flatten().unwrap_or_default();
    if known.get(version).filter(|known| same_name(&known.file, file)).and_then(|known| known.log.as_ref()).is_some_and(|log| *log != entry.id) {
        return Err(format!("现在的 v{version} 是后来重排的，不是这条日志排的，没动它。"));
    }
    if crate::chat::opened::open_in_office(&dir.join(file)) {
        return Err(format!("先在 Word 里关掉 v{version}。"));
    }
    Ok(if record::retire(data, &dir, file, version)? {
        Undone::Done(1)
    } else {
        Undone::Conflict(vec![entry.path.clone()])
    })
}

// 用生成稿中的临时书签取实际段号，目录与表格均按 Word 里的段落计。
fn chapter_ranges(
    bytes: &[u8], boundaries: &[(String, Option<String>, bool)], english: bool,
) -> Result<(Vec<u8>, Vec<record::ChapterRange>), Rejected> {
    let failed = |e: Error| Rejected::Failed(format!("算不出各章段落范围：{e}"));
    let invalid = || Rejected::Failed("找不到报告章节边界。".into());
    let doc = Document::open(bytes).map_err(failed)?;
    let main = doc.main_part().to_owned();
    let mut pkg = doc.into_package();
    let mut source = pkg.get_str(&main).map_err(failed)?;
    let tree = roxmltree::Document::parse(&source).map_err(|_| invalid())?;
    let body = tree.root_element().children().find(|n| n.has_tag_name((NS_W, "body"))).ok_or_else(invalid)?;
    let mut ranges = Vec::new();
    let mut changes = Vec::new();
    let (mut next, mut para, mut start, mut chapter) = (0, 0, 1, None);
    for node in body.descendants().filter(|n| n.has_tag_name((NS_W, "p"))) {
        if let Some((bookmark, file, padding)) = boundaries.get(next)
            && node.children().any(|n| n.has_tag_name((NS_W, "bookmarkStart"))
                && n.attribute((NS_W, "name")) == Some(bookmark))
        {
            // 两张表紧邻时保留引擎本来会插入的垫段，归到前一章。
            let replacement = if *padding {
                para += 1;
                r#"<w:p><w:pPr><w:spacing w:after="0"/></w:pPr></w:p>"#
            } else {
                ""
            };
            if let Some(file) = chapter.take()
                && start <= para
            {
                ranges.push(record::ChapterRange { file, start, end: para });
            }
            changes.push((node.range(), replacement));
            start = para + 1;
            chapter = file.clone();
            next += 1;
        } else {
            para += 1;
        }
    }
    if next != boundaries.len() {
        return Err(invalid());
    }
    if let Some(file) = chapter
        && start <= para
    {
        ranges.push(record::ChapterRange { file, start, end: para });
    }
    if english {
        // 引擎固定的空目录域结果、图片对象名；保留稿件里的原文。
        for node in body.descendants() {
            if matches!(node.tag_name().name(), "docPr" | "cNvPr")
                && let Some(attr) = node.attribute_node("name")
                && attr.value().starts_with("图片 ")
            {
                let start = attr.range_value().start;
                changes.push((start..start + "图片".len(), "Picture"));
            }
            if node.has_tag_name((NS_W, "p"))
                && node.descendants().any(|n| n.has_tag_name((NS_W, "instrText")) && n.text().is_some_and(|t| t.trim_start().starts_with("TOC ")))
                && let Some(text) = node.descendants().find(|n| n.has_tag_name((NS_W, "t")) && n.text() == Some("（没有标题；在 Word 里更新域后显示目录）"))
                && let Some(text) = text.first_child()
            {
                changes.push((text.range(), "(No headings; update the field in Word to display the contents.)"));
            }
        }
        changes.sort_by_key(|(range, _)| range.start);
    }
    for (range, replacement) in changes.into_iter().rev() {
        source.replace_range(range, replacement);
    }
    pkg.set(&main, source.into_bytes());
    Ok((pkg.write().map_err(failed)?, ranges))
}

/// 报告名、成品和留底的文件名是不是同一个：é 有合成、拆开两种写法，看着一样、APFS 上也打开同一份，字节不一样
fn same_name(a: &str, b: &str) -> bool {
    a.nfc().eq(b.nfc())
}

/// `<名>-v<版号>.docx` 拆成（名, 版号）
fn split_version(path: &Path) -> Option<(&str, u64)> {
    if !path.extension()?.eq_ignore_ascii_case("docx") {
        return None;
    }
    let (name, digits) = path.file_stem()?.to_str()?.rsplit_once("-v")?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|&n| n > 0).map(|n| (name, n))
}

/// 认这份报告的成品和留底：叫文件夹现在的名字，或排版记录里用过的名字（文件夹改过名、是复制出来的，旧成品还叫旧名）。
/// 只看文件名，都在自己的文件夹里找
#[derive(Clone, Copy)]
struct Names<'a> {
    name: &'a str,
    record: &'a record::Record,
}

impl Names<'_> {
    fn number(self, path: &Path) -> Option<u64> {
        let (name, version) = split_version(path)?;
        let used = || self.record.versions.iter().flat_map(|entry| std::iter::once(&entry.file).chain(&entry.pristine_from))
            .any(|file| split_version(Path::new(file)).is_some_and(|(old, _)| same_name(old, name)));
        (same_name(name, self.name) || used()).then_some(version)
    }

    fn recorded(self, version: u64, path: &Path) -> bool {
        self.record.get(version).is_some_and(|entry| path.file_name().and_then(|file| file.to_str()).is_some_and(|file| same_name(file, &entry.file)))
    }

    /// 最新的是哪一版，一般是版号最大的；3.7.0 以前改名后会从 v1 排起，那种照排版时间认。
    /// 另存稿的时间是从原稿抄的，不知道哪份更晚：两份都交回，头一份最像
    fn latest(self, versions: &[(u64, PathBuf)]) -> Vec<u64> {
        let there = |entry: &&record::VersionRecord| versions.iter().any(|(v, path)| *v == entry.version && self.recorded(*v, path));
        let named = |entry: &record::VersionRecord| split_version(Path::new(&entry.file)).map(|(name, _)| name.nfc().collect::<String>());
        let Some(top) = versions.iter().map(|(version, _)| *version).max() else { return Vec::new() };
        let Some(last) = self.record.get(top).filter(there).filter(|entry| !entry.typeset_at.is_empty()) else { return vec![top] };
        let later: Vec<_> = self.record.versions.iter().filter(there)
            .filter(|entry| entry.typeset_at > last.typeset_at && named(entry) != named(last)).collect();
        let Some(newest) = later.iter().max_by(|a, b| a.typeset_at.cmp(&b.typeset_at)).map(|entry| entry.version) else { return vec![top] };
        match self.record.source(last) {
            // 自己有留底的是 Pith 排的；没有的也可能是早先的另存稿，原稿那条记录被重排的换掉了
            None if versions.iter().find(|(v, _)| *v == top).and_then(|(_, path)| path.parent())
                .is_some_and(|dir| record::read_pristine(dir, &last.file).is_ok_and(|kept| kept.is_some())) => vec![newest],
            None => vec![newest, top],
            // 比原稿排得晚、号却不比它大：从头编过号
            Some(source) if later.iter().any(|entry| entry.version <= source) => vec![newest, top],
            Some(_) => vec![top, newest],
        }
    }
}

fn version_files(dir: &Path, names: Names<'_>) -> Result<Vec<(u64, PathBuf)>, Rejected> {
    let read = || -> std::io::Result<_> {
        let mut versions = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if let Some(version) = names.number(&path)
                && entry.file_type()?.is_file()
            {
                versions.push((version, path));
            }
        }
        Ok(versions)
    };
    read().map_err(|_| Rejected::Failed("读不了报告版本。".into()))
}

fn newest(dir: &Path, names: Names<'_>) -> Result<Option<(u64, PathBuf)>, Rejected> {
    select_version(dir, names, None)
}

fn select_version(dir: &Path, names: Names<'_>, requested: Option<u64>) -> Result<Option<(u64, PathBuf)>, Rejected> {
    let versions = version_files(dir, names)?;
    let Some(version) = requested.or_else(|| names.latest(&versions).first().copied()) else { return Ok(None) };
    let mut found: Vec<_> = versions.into_iter().filter(|(v, _)| *v == version).collect();
    if found.len() < 2 {
        return Ok(found.pop());
    }
    // 几份同号的：别的都是排出来就没动过的，才认登记的那份
    let untouched = |path: &Path| path.file_name().and_then(|file| file.to_str())
        .and_then(|file| record::read_pristine(dir, file).ok()?)
        .is_some_and(|kept| fs::read(path).is_ok_and(|now| now == kept));
    let ours = found.iter().position(|(v, path)| names.recorded(*v, path));
    if let Some(ours) = ours
        && found.iter().enumerate().all(|(i, (_, path))| i == ours || untouched(path))
    {
        return Ok(Some(found.swap_remove(ours)));
    }
    let mut files: Vec<_> = found.iter().filter_map(|(_, path)| path.file_name()?.to_str()).collect();
    files.sort_unstable();
    Err(Rejected::Refused(format!("有多个 v{version} 的 Word 文件（{}），请保留一个。", files.join("、"))))
}

pub(crate) fn latest(studio: &Studio, folder: &str) -> Option<PathBuf> {
    let (name, dir) = report_folder(studio, folder, false).ok()?;
    let record = record::peek(&dir).ok().flatten().unwrap_or_default();
    newest(&dir, Names { name, record: &record }).ok().flatten().map(|(_, path)| path)
}

#[tauri::command]
pub(crate) fn reports_open_latest(
    app: crate::AppHandle, state: tauri::State<'_, crate::AppState>, path: String, file: Option<String>,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let studio = state.studio();
    let file = latest(&studio, &path).or_else(|| {
        let file = file.as_deref()?;
        if crate::studio_index::kind(file) != Some("report")
            || crate::graph::studio_key("report", file) != path { return None; }
        crate::studio_index::current(&studio, file).ok()?.filter(|(_, m)| m.is_file()).map(|(p, _)| p)
    }).ok_or("还没排过。")?;
    app.opener().open_path(file.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|_| "打不开报告 Word。".into())
}
