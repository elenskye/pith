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
use super::{Names, Problem, Rejected, ReportGuard, newest, record, report_folder, same_name};
use crate::Studio;
use crate::maps::package::{MAX_ENTRIES, MAX_FILE, MAX_TOTAL};
use crate::notes::{self, WriteGuard};
use crate::project::write::rename_new;
use crate::project::undo::{Change, Folder, Round, STUDIO, Undone};

const SUFFIX: &str = "-submission";
const IMAGES: &str = "images";
const STAGE: (&str, &str) = (".fork-", ".pith-report.tmp");
/// 撤回时先挪进 `Reports/.unfork-<日志编号>.pith-report.tmp/<原名>` 再核对；不是垃圾，启动时、再建之前放回去
const ASIDE: &str = ".unfork-";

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
    // 启动时写锁被占着就没恢复，这里补上
    {
        let _guard = WriteGuard::take(studio).map_err(Rejected::Failed)?;
        if let Err(e) = clear_stages(studio) {
            eprintln!("提交稿的暂存没清掉：{e}");
        }
    }
    let (name, dir) = report_folder(studio, folder, false)?;
    match base::open(&dir) {
        None => {}
        Some(Ok(_)) => return Err(Rejected::Refused(format!("Reports/{name} 本身就是提交稿，接着用它。"))),
        Some(Err(why)) => return Err(Rejected::Refused(format!("Reports/{name} 本身是提交稿，{why}，请站主看过再定。"))),
    }
    let from = format!("Reports/{name}");
    let target_name = format!("{name}{SUFFIX}");
    let target = dir.with_file_name(&target_name);
    if target.symlink_metadata().is_ok() {
        return Err(taken(studio, &target, &target_name, &from, client, model));
    }

    let mut notices = Vec::new();
    let mut known = unread_word(&dir, name, &mut notices, cancel)?;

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
    let chapters: Vec<String> = layout::order(&draft.sections);
    let out = Forked {
        path: format!("Reports/{target_name}"),
        from,
        chapters: chapters.len(),
        pictures: files.len() - draft.chapter_hashes.len(),
        notices,
        log_id: crate::common::new_uid().map_err(Rejected::Failed)?,
    };
    let data_file = draft.data.map(|used| (BaseData { path: used.path, sha256: used.sha256 }, draft.data_bytes));
    let mut base = Base::new(out.from.clone(), chapters, data_file.as_ref().map(|(data, _)| data.clone()), draft.terms);
    base.at = crate::text::now_iso();

    // 暂存、发布全程拿着写锁：别的进程启动时拿写锁清暂存
    let _guard = WriteGuard::take(studio).map_err(Rejected::Failed)?;
    let stage = target.with_file_name(format!("{}{}{}", STAGE.0, out.log_id, STAGE.1));
    fs::create_dir(&stage).map_err(|_| Rejected::Failed("建不了提交稿的暂存。".into()))?;
    let done = assemble(&root, &stage, &files, &draft.chapter_hashes, base, data_file.as_ref().map(|(_, bytes)| bytes.as_slice()), cancel)
        .and_then(|base| {
            // 复制的时候站主可能又在 Word 里存了一笔
            record::check_before_typeset(&dir, name, &mut known, cancel)?;
            publish(studio, &stage, &target, &log_entry(out.log_id.clone(), &target, &target_name, &base, client, model))
        });
    if done.is_err() && let Err(e) = fs::remove_dir_all(&stage) && e.kind() != ErrorKind::NotFound {
        eprintln!("提交稿的暂存没清掉：{e}");
    }
    done?;
    // 提交稿不进索引；同名的旧文件夹留下的几行顺手清掉
    if let Err(e) = crate::studio_index::open(data).and_then(|c| crate::studio_index::sync(&c, studio, std::slice::from_ref(&out.path), false, false)) {
        eprintln!("提交稿没和索引对上：{e}");
    }
    Ok(out)
}

/// 已经有同名的：基准好、是从这份终稿建的才叫接着用。建好了没来得及记日志就断电的，这时补记，能照常撤销
fn taken(studio: &Studio, target: &Path, name: &str, from: &str, client: &str, model: &str) -> Rejected {
    let base = match base::open(target) {
        None => return Rejected::Refused(format!("已经有 Reports/{name}，但不是 Pith 建的提交稿，请站主改名或删掉。")),
        Some(Err(why)) => return Rejected::Refused(format!("已经有 Reports/{name}，但{why}，请站主看过再改名或删掉。")),
        Some(Ok(opened)) => opened.base,
    };
    if !same_name(&base.from, from) {
        return Rejected::Refused(format!("已经有 Reports/{name}，但它是从 {} 建的，不是这份终稿的，请站主看过再改名或删掉。", base.from));
    }
    let logged = (|| {
        let _guard = WriteGuard::take(studio)?;
        if notes::log::entries(studio)?.iter().any(|e| e.kind == "report" && e.action == "fork" && e.at == base.at && same_name(&e.title, name)) {
            return Ok(false);
        }
        let mut journal = notes::log::open(studio)?;
        notes::log::append(&mut journal, &log_entry(crate::common::new_uid()?, target, name, &base, client, model)).map(|()| true)
    })();
    let more = match logged {
        Ok(true) => "它漏记了日志，已补上。",
        Ok(false) => "",
        Err(e) => {
            eprintln!("提交稿漏记的日志没补上：{e}");
            ""
        }
    };
    Rejected::Refused(format!("已经有 Reports/{name}，接着用它；要重来，先撤销建它的那一步或请站主删掉。{more}"))
}

/// 建提交稿的那条日志。不拍快照：撤销时和基准比，见 [`undo`]
fn log_entry(id: String, target: &Path, name: &str, base: &Base, client: &str, model: &str) -> notes::LogEntry {
    let first = if base.files.contains_key(OUTLINE) { OUTLINE } else { base.chapters.first().map_or(OUTLINE, String::as_str) };
    notes::LogEntry {
        id, at: base.at.clone(), action: "fork".into(), kind: "report".into(), path: format!("Reports/{name}/{first}"),
        note: None, title: name.into(), client: client.into(), model: model.into(), deleted: false, skill_manual: None,
        round: Some(Round {
            project: STUDIO.into(),
            folders: vec![Folder { root: target.to_string_lossy().into_owned(), before: String::new(), after: String::new(), at: 0 }],
            files: base.files.keys().map(|file| Change { path: file.clone(), kind: "create".into() }).collect(),
            undone: false,
        }),
        undoes: None, merged: None, hashes: Default::default(),
    }
}

/// 最新一版 Word 站主改过、没读回的退回；和排版同一套规矩，但不写记录。交回核对用的记录
fn unread_word(dir: &Path, name: &str, notices: &mut Vec<String>, cancel: &Cancel) -> Result<record::Record, Rejected> {
    let mut known = record::peek(dir).unwrap_or_else(|why| {
        notices.push(format!("{why}，照留底核对的最新一版 Word。"));
        None
    }).unwrap_or_default();
    record::check_before_typeset(dir, name, &mut known, cancel)?;
    if let Some((version, _)) = newest(dir, Names { name, record: &known })?
        && known.get(version).is_none()
    {
        notices.push(format!("v{version} 没有排版记录，看不出站主改没改过，没核对。"));
    }
    Ok(known)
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
pub(super) fn place(root: &Path, rel: &str) -> Result<String, &'static str> {
    let mut path = root.to_path_buf();
    for part in Path::new(rel).components().filter(|part| !matches!(part, Component::CurDir)) {
        path.push(part);
        if path.symlink_metadata().map_err(|_| "找不到文件。")?.is_symlink() {
            return Err("是软链接，请换成实际文件。");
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

/// 在暂存里拼好提交稿和基准，再核一遍终稿没变。交回写好的基准
fn assemble(
    root: &Path, stage: &Path, files: &BTreeSet<String>, texts: &BTreeMap<String, String>,
    mut base: Base, data: Option<&[u8]>, cancel: &Cancel,
) -> Result<Base, Rejected> {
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
    let stopped = || if cancel.is_cancelled() { Err(Rejected::Failed("已取消。".into())) } else { Ok(()) };
    let mut total = 0;
    for rel in files {
        stopped()?;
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
    put(base::FILE, &base.sealed().map_err(Rejected::Failed)?, true).map_err(failed)?;

    // 链接经软链接指到别的名字的，在提交稿里就断了
    let stage = stage.canonicalize().map_err(failed)?;
    let mut problems = Vec::new();
    let outline_md = layout::read_optional(&stage, OUTLINE, "layout", &mut problems);
    let outline = layout::outline(&stage, outline_md.as_deref(), &mut problems);
    if !problems.is_empty() || !outline.chapters().map(|(file, _)| file).eq(base.chapters.iter()) {
        return Err(Rejected::Refused("大纲里有章节经软链接指到别的文件，换成实际文件再建。".into()));
    }
    #[cfg(test)]
    super::tests_fork::BEFORE_RECHECK.with_borrow_mut(|hook| if let Some(hook) = hook.take() { hook() });
    for (rel, sha256) in &base.files {
        stopped()?;
        if base::sha(&root.join(rel)).as_ref() != Some(sha256) {
            return Err(Rejected::Refused(CHANGED.into()));
        }
    }
    stopped()?;
    Ok(base)
}

/// 一次改名发布，记日志；记不下就挪回暂存（调用方清），发布后有人动过的留着。调用方拿着写锁
fn publish(studio: &Studio, stage: &Path, target: &Path, entry: &notes::LogEntry) -> Result<(), Rejected> {
    let mut journal = notes::log::open(studio).map_err(Rejected::Failed)?;
    let folder = notes::log::folder_of(&entry.path);
    rename_new(stage, target).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => Rejected::Refused(format!("刚有了 {folder}，再试一次。")),
        _ => Rejected::Failed(format!("放不进 Reports：{e}")),
    })?;
    #[cfg(test)]
    super::tests_fork::AFTER_PUBLISH.with_borrow_mut(|hook| if let Some(hook) = hook.take() {
        hook();
        journal = fs::File::open("/dev/null").unwrap();
    });
    notes::log::append(&mut journal, entry).map_err(|e| Rejected::Failed(match withdraw(target, entry, |aside| fs::rename(aside, stage).map_err(crate::common::err)) {
        Ok(Undone::Done(_)) => format!("{e}，提交稿没建。"),
        Ok(Undone::Conflict(files)) => format!("{e}。发布后有人改过 {}，提交稿留在 {folder}，再建一次会补记日志。", files.join("、")),
        Err(back) => format!("{e}。{back}"),
    }))
}

/// 建好以后动过的：（几个文件, 动过的）
fn look(dir: &Path, entry: &notes::LogEntry) -> Result<(usize, Vec<String>), String> {
    let folder = notes::log::folder_of(&entry.path);
    // 没有基准就看不出动没动过
    let Some(Ok(base::Opened { base, .. })) = base::open(dir) else { return Ok((0, vec![format!("{folder}/{}", base::FILE)])) };
    if base.at != entry.at {
        return Err("这份提交稿是后来重建的，撤后面那一条。".into());
    }
    let touched = touched(dir, &base).map_err(|e| format!("读不了提交稿：{e}"))?;
    Ok((base.files.len(), touched.into_iter().map(|file| format!("{folder}/{file}")).collect()))
}

/// 看过没动过到挪走之间还可能存进一笔：先挪开，别的程序照原路径写不到了，再看一遍。没动过才 `gone`，动过的放回原处
fn withdraw(dir: &Path, entry: &notes::LogEntry, gone: impl FnOnce(&Path) -> Result<(), String>) -> Result<Undone, String> {
    let name = dir.file_name().and_then(|name| name.to_str()).ok_or("提交稿的名字认不出。")?;
    let holder = format!("{ASIDE}{}{}", entry.id, STAGE.1);
    let held = dir.with_file_name(&holder);
    let aside = held.join(name);
    match fs::create_dir(&held) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists || !held.symlink_metadata().is_ok_and(|meta| meta.is_dir()) => return Err(format!("挪不开提交稿：{e}")),
        _ => {}
    }
    if let Err(e) = rename_new(dir, &aside) {
        let _ = fs::remove_dir(&held);
        return Err(format!("挪不开提交稿：{e}"));
    }
    #[cfg(test)]
    super::tests_fork::AFTER_MOVE.with_borrow_mut(|hook| if let Some(hook) = hook.take() { hook() });
    let done = look(&aside, entry).and_then(|(count, touched)| {
        if !touched.is_empty() {
            return Ok(Undone::Conflict(touched));
        }
        gone(&aside).map(|()| Undone::Done(count))
    });
    if !matches!(done, Ok(Undone::Done(_))) {
        put_back(&aside, dir).map_err(|e| {
            let why = match &done {
                Ok(Undone::Conflict(files)) => format!("后来又改过：{}", files.join("、")),
                Ok(Undone::Done(_)) => String::new(),
                Err(why) => why.clone(),
            };
            format!("{why}；提交稿没放回原处（{e}），现在在 Reports/{holder}/{name}。")
        })?;
    }
    let _ = fs::remove_dir(&held);
    done
}

/// 撤销（`notes::log_undo` 调，已拿着笔记写锁）：什么都没动过才整个进废纸篓，动过的交回冲突
pub(crate) fn undo(data: &Path, studio: &Studio, entry: &notes::LogEntry) -> Result<Undone, String> {
    let (_, dir) = report_folder(studio, notes::log::folder_of(&entry.path), false).map_err(|_| "提交稿不在了，撤不了。")?;
    let _guard = ReportGuard::for_undo(studio)?;
    let (_, touched) = look(&dir, entry)?;
    if !touched.is_empty() {
        return Ok(Undone::Conflict(touched));
    }
    #[cfg(test)]
    super::tests_fork::BEFORE_MOVE.with_borrow_mut(|hook| if let Some(hook) = hook.take() { hook() });
    withdraw(&dir, entry, |aside| crate::originals::Trash::for_data(data).put(aside).map(|_| ()))
}

/// 挪开的放回原处。原处又有了同名的就不动
fn put_back(aside: &Path, dir: &Path) -> Result<(), String> {
    rename_new(aside, dir).map_err(|e| if e.kind() == ErrorKind::AlreadyExists { "原处又有了同名的".into() } else { e.to_string() })
}

/// 撤到一半留下的：编号对得上建它的日志、名字和基准都对的才放回，别的不动
fn restore(studio: &Studio, held: &Path, id: &str) -> Result<(), String> {
    let entries = notes::log::entries(studio)?;
    let entry = entries.iter().find(|e| e.id == id && e.kind == "report" && e.action == "fork").ok_or("日志里没有这个编号")?;
    let name = notes::log::folder_of(&entry.path).strip_prefix("Reports/").filter(|name| !name.starts_with('.')).ok_or("日志的位置有误")?;
    let aside = held.join(name);
    if !aside.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err(format!("里面没有 {name}"));
    }
    match base::open(&aside) {
        Some(Ok(opened)) if opened.base.at == entry.at => put_back(&aside, &studio.root.join("Reports").join(name)),
        Some(Err(why)) => Err(why),
        _ => Err("不是这条日志建的提交稿".into()),
    }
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
                pending.push(path);
            } else if path.strip_prefix(base::TEXTS).and_then(|file| file.strip_prefix('/')).is_some_and(|file| base.files.contains_key(file) && base.is_text(file))
                || path == base::DATA && base.data.is_some()
            {
                // 基准的原文，`base::open` 核过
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

/// 调用方持有写锁：上次没建成留下的暂存（`Reports/.fork-<编号>.pith-report.tmp`）清掉，撤销到一半挪开的放回原处。
/// 只认名字对得上的实际文件夹
pub(crate) fn clear_stages(studio: &Studio) -> Result<(), String> {
    let reports = studio.root.join("Reports");
    if !reports.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Ok(());
    }
    for entry in fs::read_dir(&reports).map_err(crate::common::err)? {
        let entry = entry.map_err(crate::common::err)?;
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let name = entry.file_name();
        let ours = |start: &str| name.to_str().and_then(|name| name.strip_prefix(start)?.strip_suffix(STAGE.1)).filter(|id| crate::common::is_uid(id));
        if ours(STAGE.0).is_some() {
            fs::remove_dir_all(entry.path()).map_err(crate::common::err)?;
        } else if let Some(id) = ours(ASIDE) {
            // 空壳：里面的已经进了废纸篓
            if fs::remove_dir(entry.path()).is_ok() {
                continue;
            }
            match restore(studio, &entry.path(), id) {
                Ok(()) => { let _ = fs::remove_dir(entry.path()); }
                Err(e) => eprintln!("撤到一半的提交稿没放回（{e}），还在 {}", entry.path().display()),
            }
        }
    }
    Ok(())
}
