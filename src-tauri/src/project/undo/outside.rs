//! 报告的章节在外面（站主的编辑器、别家 Agent）改了、删了：记日志时补一份能撤的快照。
//!
//! 知道的时候文件已经是新的了，「之前」只能从早先拍过的里面找：和索引里记的散列一样的那份才算，找不到就不配快照，不拿别的顶。
//! 一条日志只管自己的几个文件，别的文件后来怎么改都不影响撤它。
//! Pith 自己写章节前后都拍（[`super::before_write`]），没写过的靠启动时的基线（[`baseline`]）。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use super::{Change, Folder, Round, STUDIO, Shadow, available, ignored, now_ms};
use crate::studio::Studio;

/// 一处改动前后的内容散列（`kb::index::sig`）；没有这个文件是 `None`
pub(crate) type Hashes = BTreeMap<String, Option<i64>>;

/// `Reports/<名>/<章节>` 拆成（报告文件夹, 章节）
fn split(rel: &str) -> Option<(&str, &str)> {
    let folder = crate::notes::log::folder_of(rel);
    let file = rel.strip_prefix(folder)?.strip_prefix('/')?;
    folder.starts_with("Reports/").then_some((folder, file))
}

/// 这几章现在的样子拍一份，留给以后外面的改动作「之前」。`chapters` 是 Studio 里的相对路径。没变就不再拍
pub(crate) fn baseline(data: &Path, studio: &Studio, chapters: &[String], stop: impl Fn() -> bool) {
    if !available() {
        return;
    }
    let mut folders: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (folder, file) in chapters.iter().filter_map(|rel| split(rel)) {
        folders.entry(folder).or_default().push(file);
    }
    for (folder, files) in folders {
        if stop() {
            return;
        }
        // 和写章前后的快照用同一份设置，不能同时来
        let Ok(_guard) = crate::notes::WriteGuard::take(studio) else { continue };
        let root = studio.root.join(folder);
        let files: Vec<&str> = files.into_iter().filter(|f| root.join(f).symlink_metadata().is_ok_and(|m| m.is_file()) && !ignored(&root, &root.join(f))).collect();
        if files.is_empty() {
            continue;
        }
        if let Err(e) = Shadow::open(data, STUDIO, &root).and_then(|s| s.pin_files(&files)) {
            eprintln!("{folder} 没拍成基线：{e}");
        }
    }
}

/// 外面的一处改动（一章，或者同一份报告里改了名）的快照。`old` 是索引里原来的散列，`new` 是记进日志的，`texts` 是读到的新内容
pub(crate) fn outside(data: &Path, studio: &Studio, old: &HashMap<String, Option<i64>>, new: &Hashes, texts: &HashMap<String, String>) -> Option<Round> {
    let folders: BTreeSet<&str> = new.keys().filter_map(|rel| split(rel)).map(|(folder, _)| folder).collect();
    let folder = *folders.first().filter(|_| folders.len() == 1 && new.keys().all(|rel| split(rel).is_some()))?;
    let root = studio.root.join(folder);
    if !available() || !root.is_dir() || new.keys().any(|rel| ignored(&root, &studio.root.join(rel))) {
        return None;
    }
    let round = || -> Result<Option<Round>, String> {
        let shadow = Shadow::open(data, STUDIO, &root)?;
        let (mut before, mut after) = (Vec::new(), Vec::new());
        for rel in new.keys().filter(|rel| new[*rel].is_some()) {
            let Some(text) = texts.get(rel) else { return Ok(None) };
            after.push((&rel[folder.len() + 1..], shadow.store(text.as_bytes())?));
        }
        // 找不到「之前」也先把现在的留住，下一次改动才接得上
        let after = shadow.pin_blobs("external", &after)?;
        for rel in new.keys() {
            let file = &rel[folder.len() + 1..];
            if let Some(hash) = old.get(rel).copied().flatten() {
                let same = |bytes: &[u8]| std::str::from_utf8(bytes).is_ok_and(|text| crate::kb::index::sig(text) == hash);
                let Some(blob) = shadow.earlier(file, same)? else { return Ok(None) };
                before.push((file, blob));
            }
        }
        let before = shadow.pin_blobs("before", &before)?;
        let at = now_ms();
        shadow.record_pre(at);
        let files: Vec<Change> = shadow.round_changes(&before, &after, at)?;
        Ok((!files.is_empty()).then(|| Round {
            project: STUDIO.into(),
            folders: vec![Folder { root: root.to_string_lossy().into_owned(), before, after, at }],
            files,
            undone: false,
        }))
    };
    round().unwrap_or_else(|e| {
        eprintln!("{folder} 外面的改动没配上快照：{e}");
        None
    })
}
