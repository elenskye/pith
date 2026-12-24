//! `pith_report_fork`：把终稿另存成提交稿 `Reports/<名>-submission/`，附一份不变的基准（`base.rs`）。
//! 只读终稿。在 `Reports/` 的隐藏暂存文件夹里拼好，核过终稿没变，再一次改名发布。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path};

use engine_word::Cancel;
use serde::Serialize;
use zotero_import::util::sha256_hex;

use super::base::{self, Base, BaseData};
use super::data::DataScope;
use super::layout::{self, OUTLINE, REFERENCES};
use super::{Problem, Rejected, ReportGuard, newest, record, report_folder};
use crate::Studio;
use crate::maps::package::{MAX_ENTRIES, MAX_FILE, MAX_TOTAL};
use crate::notes::{self, WriteGuard};
use crate::project::undo::{Change, Folder, Round, STUDIO, Undone};

const SUFFIX: &str = "-submission";
const IMAGES: &str = "images";
const STAGE: (&str, &str) = (".fork-", ".pith-report.tmp");

#[derive(Debug, Serialize)]
pub(crate) struct Forked {
    /// `Reports/<名>-submission`
    pub(crate) path: String,
    pub(crate) from: String,
    pub(crate) chapters: usize,
    /// 章节以外、大纲和参考文献以外的，都是图
    pub(crate) pictures: usize,
    pub(crate) notices: Vec<String>,
    #[serde(skip)]
    pub(crate) log_id: String,
}

pub(crate) fn run(
    data: &Path, studio: &Studio, scope: &DataScope, folder: &str, client: &str, model: &str, cancel: &Cancel,
) -> Result<Forked, Rejected> {
    report_folder(studio, folder, false)?;
    let _report = ReportGuard::take(studio)?;
    let (name, dir) = report_folder(studio, folder, false)?;
    if base::exists(&dir) {
        return Err(Rejected::Refused(format!("Reports/{name} 本身就是提交稿，接着用它。")));
    }
    let target_name = format!("{name}{SUFFIX}");
    let target = dir.with_file_name(&target_name);
    vacant(&target, &target_name)?;

    let mut notices = Vec::new();
    unread_word(&dir, name, &mut notices, cancel)?;

    // 和排版同一套检查：缺章、坏链接、数据和占位符的问题一次列全
    let root = dir.canonicalize().map_err(|_| Rejected::Failed("读不了报告文件夹。".into()))?;
    let (mut problems, mut media) = (Vec::new(), BTreeMap::new());
    let draft = layout::manuscript(studio, scope, &root, name, &BTreeMap::new(), &mut media, &mut problems);
    let files = to_copy(&root, draft.chapter_hashes.keys(), media.keys(), &mut problems);
    drop(media);
    if !problems.is_empty() {
        problems.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        return Err(Rejected::Problems(problems));
    }
    if draft.terms.is_empty() {
        notices.push("大纲.md 的头里没写「术语」，以后核对不出术语有没有丢；要核对就先撤销，写上再建。".into());
    }
    let chapters: Vec<String> = draft.sections.iter().filter_map(|(file, _)| file.clone()).filter(|file| file != REFERENCES).collect();
    let out = Forked {
        path: format!("Reports/{target_name}"),
        from: format!("Reports/{name}"),
        chapters: chapters.len(),
        pictures: files.len() - draft.chapter_hashes.len(),
        notices,
        log_id: crate::common::new_uid().map_err(Rejected::Failed)?,
    };
    let entry = notes::LogEntry {
        id: out.log_id.clone(),
        at: crate::text::now_iso(),
        action: "fork".into(),
        // 没有大纲时章节都在最外层
        kind: "report".into(), path: format!("{}/{}", out.path, if files.contains(OUTLINE) { OUTLINE } else { &chapters[0] }),
        note: None, title: target_name.clone(), client: client.into(), model: model.into(), deleted: false, skill_manual: None,
        // 不拍快照：撤销时和基准比，见 [`undo`]
        round: Some(Round {
            project: STUDIO.into(),
            folders: vec![Folder { root: target.to_string_lossy().into_owned(), before: String::new(), after: String::new(), at: 0 }],
            files: files.iter().map(|file| Change { path: file.clone(), kind: "create".into() }).collect(),
            undone: false,
        }),
        undoes: None, merged: None, hashes: Default::default(),
    };
    let data_file = draft.data.map(|used| (BaseData { path: used.path, sha256: used.sha256 }, draft.data_bytes));
    let base = Base::new(out.from.clone(), chapters, data_file.as_ref().map(|(data, _)| data.clone()), draft.terms);

    // 暂存、发布全程拿着写锁：别的进程启动时拿写锁清暂存
    let _guard = WriteGuard::take(studio).map_err(Rejected::Failed)?;
    let stage = target.with_file_name(format!("{}{}{}", STAGE.0, entry.id, STAGE.1));
    fs::create_dir(&stage).map_err(|_| Rejected::Failed("建不了提交稿的暂存。".into()))?;
    let done = assemble(&root, &stage, &files, &draft.chapter_hashes, base, data_file.as_ref().map(|(_, bytes)| bytes.as_slice()), &entry.at, cancel)
        .and_then(|()| {
            vacant(&target, &target_name)?;
            publish(studio, &stage, &target, &entry)
        });
    if done.is_err() && let Err(e) = fs::remove_dir_all(&stage) {
        eprintln!("提交稿的暂存没清掉：{e}");
    }
    done?;
    // 提交稿不进索引；同名的旧文件夹留下的几行顺手清掉
    if let Err(e) = crate::studio_index::open(data).and_then(|c| crate::studio_index::sync(&c, studio, std::slice::from_ref(&out.path), false, false)) {
        eprintln!("提交稿没和索引对上：{e}");
    }
    Ok(out)
}

fn vacant(target: &Path, name: &str) -> Result<(), Rejected> {
    match target.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err(Rejected::Failed("读不了 Reports。".into())),
        Ok(_) if base::exists(target) => Err(Rejected::Refused(format!(
            "已经有 Reports/{name}，接着用它；要重来，先撤销建它的那一步或请站主删掉。"))),
        Ok(_) => Err(Rejected::Refused(format!("已经有 Reports/{name}，但不是 Pith 建的提交稿，请站主改名或删掉。"))),
    }
}

/// 最新一版 Word 站主改过、没读回的退回；和排版同一套规矩，但不写记录
fn unread_word(dir: &Path, name: &str, notices: &mut Vec<String>, cancel: &Cancel) -> Result<(), Rejected> {
    let mut known = record::peek(dir).unwrap_or_else(|why| {
        notices.push(format!("{why}，照留底核对的最新一版 Word。"));
        None
    }).unwrap_or_default();
    record::check_before_typeset(dir, name, &mut known, cancel)?;
    if let Some((version, _)) = newest(dir, name)?
        && known.get(version).is_none()
    {
        notices.push(format!("v{version} 没有排版记录，看不出站主改没改过，没核对。"));
    }
    Ok(())
}

/// 要复制的文件（报告文件夹里的相对路径）：稿件、`images/` 整个、各章用到的别处的图
fn to_copy<'a>(
    root: &Path, texts: impl Iterator<Item = &'a String>, pictures: impl Iterator<Item = &'a String>, problems: &mut Vec<Problem>,
) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    let picked = texts.map(|file| (file, "layout")).chain(pictures.map(|file| (file, "image")));
    for (file, kind) in picked {
        match place(root, file) {
            Ok(file) => {
                files.insert(file);
            }
            Err(message) => problems.push(Problem::new(file, 0, kind, message)),
        }
    }
    let mut pending = vec![IMAGES.to_string()];
    let mut seen = 0;
    while let Some(rel) = pending.pop() {
        let path = root.join(&rel);
        let meta = match path.symlink_metadata() {
            Err(e) if rel == IMAGES && e.kind() == ErrorKind::NotFound => break,
            Err(_) => {
                problems.push(Problem::new(&rel, 0, "image", "读不了。"));
                continue;
            }
            Ok(meta) => meta,
        };
        seen += 1;
        if seen > MAX_ENTRIES {
            problems.push(Problem::new(IMAGES, 0, "image", format!("文件太多（最多 {MAX_ENTRIES} 个）。")));
            break;
        }
        if meta.is_dir() {
            let names = fs::read_dir(&path).and_then(|entries| entries.map(|e| e.map(|e| e.file_name().into_string())).collect::<Result<Vec<_>, _>>());
            match names.map(|names| names.into_iter().collect::<Result<Vec<_>, _>>()) {
                Ok(Ok(names)) => pending.extend(names.into_iter().filter(|n| !n.starts_with('.') && !n.starts_with("~$")).map(|n| format!("{rel}/{n}"))),
                _ => problems.push(Problem::new(&rel, 0, "image", "读不了文件夹。")),
            }
        } else {
            match place(root, &rel) {
                Ok(file) => {
                    files.insert(file);
                }
                Err(message) => problems.push(Problem::new(&rel, 0, "image", message)),
            }
        }
    }
    files
}

/// 磁盘上真正的相对路径（大小写照磁盘的）；经软链接的、不是文件的、在 `.pith/` 里的退回
fn place(root: &Path, rel: &str) -> Result<String, &'static str> {
    let mut path = root.to_path_buf();
    for part in Path::new(rel).components().filter(|part| !matches!(part, Component::CurDir)) {
        path.push(part);
        if path.symlink_metadata().map_err(|_| "找不到文件。")?.is_symlink() {
            return Err("是软链接，换成实际文件再复制。");
        }
    }
    if !path.is_file() {
        return Err("不是实际文件。");
    }
    // 这两份按固定的名字找，不换写法
    if matches!(rel, OUTLINE | REFERENCES) {
        return Ok(rel.into());
    }
    let real = path.canonicalize().map_err(|_| "读不了文件。")?;
    let real = real.strip_prefix(root).ok().and_then(Path::to_str).ok_or("文件名认不出。")?;
    if real.split('/').next().is_some_and(|first| first.eq_ignore_ascii_case(".pith")) {
        return Err(".pith/ 是 Pith 自己用的，挪到别处。");
    }
    Ok(real.into())
}

const CHANGED: &str = "复制的时候终稿变了，停下来再建。";

/// 在暂存里拼好提交稿和基准，再核一遍终稿没变
#[allow(clippy::too_many_arguments)]
fn assemble(
    root: &Path, stage: &Path, files: &BTreeSet<String>, texts: &BTreeMap<String, String>,
    mut base: Base, data: Option<&[u8]>, at: &str, cancel: &Cancel,
) -> Result<(), Rejected> {
    let failed = |e: std::io::Error| Rejected::Failed(format!("写不了提交稿：{e}"));
    let put = |rel: &str, bytes: &[u8], fixed: bool| -> std::io::Result<()> {
        let path = stage.join(rel);
        fs::create_dir_all(path.parent().unwrap_or(stage))?;
        let mut file = fs::File::create_new(&path)?;
        file.write_all(bytes)?;
        if fixed {
            let mut mode = file.metadata()?.permissions();
            mode.set_readonly(true);
            file.set_permissions(mode)?;
        }
        Ok(())
    };
    let mut total = 0;
    for rel in files {
        if cancel.is_cancelled() {
            return Err(Rejected::Failed("已取消。".into()));
        }
        let limit = MAX_FILE.min(MAX_TOTAL - total);
        let mut bytes = Vec::new();
        OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(root.join(rel))
            .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
            .map_err(|_| Rejected::Refused(CHANGED.into()))?;
        if bytes.len() as u64 > limit {
            return Err(Rejected::Refused(format!("{rel} 放不下：单个文件最多 {} MB，合计最多 {} MB。", MAX_FILE >> 20, MAX_TOTAL >> 20)));
        }
        total += bytes.len() as u64;
        let sha256 = sha256_hex(&bytes);
        if let Some(read) = texts.get(rel) {
            if *read != sha256 {
                return Err(Rejected::Refused(CHANGED.into()));
            }
            put(&format!("{}/{rel}", base::TEXTS), &bytes, true).map_err(failed)?;
        }
        put(rel, &bytes, false).map_err(failed)?;
        base.files.insert(rel.clone(), sha256);
    }
    if let Some(bytes) = data {
        put(base::DATA, bytes, true).map_err(failed)?;
    }
    let (copied, chapters) = (base.files.clone(), base.chapters.clone());
    put(base::FILE, &base.sealed(at).map_err(Rejected::Failed)?, true).map_err(failed)?;

    // 链接经软链接指到别的名字的，在提交稿里就断了
    let stage = stage.canonicalize().map_err(failed)?;
    let mut problems = Vec::new();
    let outline_md = layout::read_optional(&stage, OUTLINE, "layout", &mut problems);
    let outline = layout::outline(&stage, outline_md.as_deref(), &mut problems);
    if !problems.is_empty() || !outline.chapters().map(|(file, _)| file).eq(chapters.iter()) {
        return Err(Rejected::Refused("大纲里有章节经软链接指到别的文件，换成实际文件再建。".into()));
    }
    #[cfg(test)]
    super::tests_fork::BEFORE_RECHECK.with_borrow_mut(|hook| if let Some(hook) = hook.take() { hook() });
    if copied.iter().any(|(rel, sha256)| base::sha(&root.join(rel)).as_ref() != Some(sha256)) {
        return Err(Rejected::Refused(CHANGED.into()));
    }
    Ok(())
}

/// 一次改名发布，记日志；记不下就撤回。调用方拿着写锁
fn publish(studio: &Studio, stage: &Path, target: &Path, entry: &notes::LogEntry) -> Result<(), Rejected> {
    let mut journal = notes::log::open(studio).map_err(Rejected::Failed)?;
    fs::rename(stage, target).map_err(|e| Rejected::Failed(format!("放不进 Reports：{e}")))?;
    notes::log::append(&mut journal, entry).map_err(|e| Rejected::Failed(match fs::rename(target, stage) {
        Ok(()) => format!("{e}，提交稿没建。"),
        Err(back) => format!("{e}，提交稿也撤不回：{back}")
    }))
}

/// 撤销（`notes::log_undo` 调，已拿着笔记写锁）：什么都没动过才整个进废纸篓，动过的交回冲突
pub(crate) fn undo(data: &Path, studio: &Studio, entry: &notes::LogEntry) -> Result<Undone, String> {
    let (folder, _) = entry.path.rsplit_once('/').ok_or("报告日志的位置有误。")?;
    let (_, dir) = report_folder(studio, folder, false).map_err(|_| "提交稿不在了，撤不了。")?;
    let Some(_guard) = ReportGuard::try_take(studio).map_err(|_| "报告锁拿不到。")? else {
        return Err("正在排版或读回，等一下再撤。".into());
    };
    let opened = match base::open(&dir) {
        Some(Ok(opened)) => opened,
        // 没有基准就看不出动没动过
        _ => return Ok(Undone::Conflict(vec![format!("{folder}/{}", base::FILE)])),
    };
    if opened.base.at != entry.at {
        return Err("这份提交稿是后来重建的，撤后面那一条。".into());
    }
    let touched = touched(&dir, &opened.base).map_err(|e| format!("读不了提交稿：{e}"))?;
    if !touched.is_empty() {
        return Ok(Undone::Conflict(touched.into_iter().map(|file| format!("{folder}/{file}")).collect()));
    }
    crate::originals::Trash::for_data(data).put(&dir)?;
    Ok(Undone::Done(opened.base.files.len()))
}

/// 和刚建好时不一样的文件。`.pith/` 里的（排版记录、留底）只在没有别的时才列
fn touched(dir: &Path, base: &Base) -> std::io::Result<BTreeSet<String>> {
    let mut now = BTreeSet::new();
    let mut pending = vec![String::new()];
    while let Some(rel) = pending.pop() {
        for entry in fs::read_dir(dir.join(&rel))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if entry.file_type()?.is_dir() {
                // 基准的原文 `base::open` 核过
                if path != base::TEXTS { pending.push(path); }
            } else if name != ".DS_Store" && path != base::FILE {
                now.insert(path);
            }
        }
    }
    // 排过又撤掉的，只剩一份空记录
    if record::peek(dir).is_ok_and(|record| record.is_some_and(|record| record.versions.is_empty())) {
        now.remove(record::PATH);
    }
    let missing = base.files.keys().filter(|file| !now.contains(*file)).cloned();
    let mut out: BTreeSet<String> = now.iter()
        .filter(|file| base.files.get(*file).is_none_or(|sha256| base::sha(&dir.join(file)).as_ref() != Some(sha256)))
        .cloned().chain(missing).collect();
    if out.iter().any(|file| !file.starts_with(".pith/")) {
        out.retain(|file| !file.starts_with(".pith/"));
    }
    Ok(out)
}

/// 终稿现在和基准不一样的文件。终稿不在了是 `None`
pub(super) fn drifted(studio: &Studio, base: &Base) -> Option<Vec<String>> {
    let (_, dir) = report_folder(studio, &base.from, false).ok()?;
    let mut out: Vec<String> = base.files.iter().filter(|(file, sha256)| base::sha(&dir.join(file)).as_ref() != Some(*sha256))
        .map(|(file, _)| file.clone()).collect();
    // 后来加的章
    if let Ok(root) = dir.canonicalize() {
        let mut problems = Vec::new();
        let outline_md = layout::read_optional(&root, OUTLINE, "layout", &mut problems);
        let outline = layout::outline(&root, outline_md.as_deref(), &mut problems);
        let added = [OUTLINE, REFERENCES].into_iter().filter(|file| root.join(file).is_file()).chain(outline.chapters().map(|(file, _)| file));
        out.extend(added.filter(|file| !base.files.contains_key(*file)).map(str::to_string));
    }
    Some(out)
}

/// 调用方持有写锁：上次没建成留下的暂存（`Reports/.fork-<编号>.pith-report.tmp`）。只清名字对得上的实际文件夹
pub(crate) fn clear_stages(studio: &Studio) -> Result<(), String> {
    let reports = studio.root.join("Reports");
    if !reports.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Ok(());
    }
    for entry in fs::read_dir(&reports).map_err(crate::common::err)? {
        let entry = entry.map_err(crate::common::err)?;
        let ours = entry.file_name().to_str().and_then(|name| name.strip_prefix(STAGE.0)?.strip_suffix(STAGE.1)).is_some_and(crate::common::is_uid);
        if ours && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            fs::remove_dir_all(entry.path()).map_err(crate::common::err)?;
        }
    }
    Ok(())
}
