//! 报告的章节在外面（站主的编辑器、别家 Agent）改了、删了：记日志时补一份能撤的快照。
//!
//! 知道的时候文件已经是新的了，「之前」只能从早先拍过的里面找：和索引里记的散列一样的那份才算，找不到就不配快照，不拿别的顶。
//! 一条日志只管自己的几个文件，别的文件后来怎么改都不影响撤它。
//! Pith 自己写章节前后都拍（[`super::before_write`]），没写过的靠启动时的基线（[`baseline`]）。

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use super::{Blob, Change, Folder, Round, STUDIO, Shadow, available, ignored, now_ms};
use crate::studio::Studio;

/// 外面改了的一章
pub(crate) struct Outside<'a> {
    /// Studio 里的相对路径
    pub(crate) path: &'a str,
    /// 索引里原来的散列（`kb::index::sig`）；原来没有是 `None`
    pub(crate) was: Option<i64>,
    /// 读到的新内容；删掉的是 `None`
    pub(crate) now: Option<&'a str>,
}

/// `Reports/<名>/<章节>` 拆成（报告文件夹, 章节）
fn split(rel: &str) -> Option<(&str, &str)> {
    let folder = crate::notes::log::folder_of(rel);
    let file = rel.strip_prefix(folder)?.strip_prefix('/')?;
    folder.starts_with("Reports/").then_some((folder, file))
}

/// 这几章现在的样子拍一份，留给以后外面的改动作「之前」。`chapters` 是 Studio 里的相对路径。没变就不再拍。
/// 交回没拍成的那几份的影子仓库：清理这次别动它们，里面可能是最后一份「之前」
pub(crate) fn baseline(data: &Path, studio: &Studio, chapters: &[(String, i64)], stop: impl Fn() -> bool) -> Vec<PathBuf> {
    let mut failed = Vec::new();
    if !available() {
        return failed;
    }
    let mut folders: BTreeMap<&str, Vec<(&str, i64)>> = BTreeMap::new();
    for (rel, hash) in chapters {
        let Some((folder, file)) = split(rel) else { continue };
        folders.entry(folder).or_default().push((file, *hash));
    }
    for (folder, mut files) in folders {
        if stop() {
            break;
        }
        let root = studio.root.join(folder);
        // 快照本来就不收的（忽略的、软链接）不算，不然整份报告一直拍不成
        files.retain(|(file, _)| {
            let path = root.join(file);
            !ignored(&root, &path) && !path.is_symlink()
        });
        if files.is_empty() {
            continue;
        }
        // 和写章前后的快照用同一份设置，不能同时来
        let Ok(_guard) = crate::notes::WriteGuard::take(studio) else {
            failed.push(Shadow::dir_of(data, STUDIO, &root));
            continue;
        };
        // 外面可能正在存盘，没进索引的版本不能顶掉上回的基线。
        let count = files.len();
        let mut checked = Vec::new();
        for (file, hash) in files {
            let Ok(text) = std::fs::read_to_string(root.join(file)) else { break };
            if crate::kb::index::sig(&text) != hash {
                break;
            }
            checked.push((file, text));
        }
        if stop() || checked.len() != count {
            failed.push(Shadow::dir_of(data, STUDIO, &root));
            continue;
        }
        if let Err(e) = Shadow::open(data, STUDIO, &root).and_then(|s| s.pin_files(&checked)) {
            eprintln!("{folder} 没拍成基线：{e}");
            failed.push(Shadow::dir_of(data, STUDIO, &root));
        }
    }
    failed
}

/// 外面改了的几章各配一份快照，交回 路径 → 快照；配不上的不在里面。同一份报告的合在一起拍，起几次 git 和有几章无关。
/// 一章一对树：撤一章不能带上同一批的别的章
pub(crate) fn outside(data: &Path, studio: &Studio, changed: &[Outside]) -> HashMap<String, Round> {
    let mut rounds = HashMap::new();
    if changed.is_empty() || !available() {
        return rounds;
    }
    let mut folders: BTreeMap<&str, Vec<(&str, &Outside)>> = BTreeMap::new();
    for one in changed {
        if let Some((folder, file)) = split(one.path) {
            folders.entry(folder).or_default().push((file, one));
        }
    }
    for (folder, mut chapters) in folders {
        let root = studio.root.join(folder);
        chapters.retain(|(_, one)| root.is_dir() && !ignored(&root, &studio.root.join(one.path)));
        if chapters.is_empty() {
            continue;
        }
        match shoot(data, &root, &chapters) {
            Ok(shot) => rounds.extend(shot),
            Err(e) => eprintln!("{folder} 外面的改动没配上快照：{e}"),
        }
    }
    rounds
}

/// 一份报告里的几章：（报告里的相对路径, 怎么改的）
fn shoot(data: &Path, root: &Path, chapters: &[(&str, &Outside)]) -> Result<Vec<(String, Round)>, String> {
    let shadow = Shadow::open(data, STUDIO, root)?;
    let old: Vec<(&str, i64)> = chapters.iter().filter_map(|(file, one)| Some((*file, one.was?))).collect();
    let files: Vec<&str> = old.iter().map(|(file, _)| *file).collect();
    let found = shadow.earlier(&files, |i, bytes| std::str::from_utf8(bytes).is_ok_and(|text| crate::kb::index::sig(text) == old[i].1))?;
    let mut found: HashMap<&str, String> = files.into_iter().zip(found).filter_map(|(file, blob)| Some((file, blob?))).collect();
    let (mut trees, mut pairs) = (Vec::new(), Vec::new());
    for (file, one) in chapters {
        let before = found.remove(file);
        let known = before.is_some() || one.was.is_none();
        // 找不到「之前」也把现在的留住，下一次改动才接得上
        if !known && one.now.is_none() {
            continue;
        }
        trees.push(("external", one.now.iter().map(|text| (*file, Blob::New(text.as_bytes()))).collect()));
        if known {
            trees.push(("before", before.into_iter().map(|blob| (*file, Blob::Kept(blob))).collect()));
            pairs.push((trees.len() - 1, *file, *one));
        }
    }
    if trees.is_empty() {
        return Ok(Vec::new());
    }
    let ids = shadow.pin_each(&trees)?;
    let at = now_ms();
    Ok(pairs.into_iter().map(|(i, file, one)| {
        let kind = if one.was.is_none() { "create" } else if one.now.is_none() { "delete" } else { "modify" };
        (one.path.to_string(), Round {
            project: STUDIO.into(),
            folders: vec![Folder { root: root.to_string_lossy().into_owned(), before: ids[i].clone(), after: ids[i - 1].clone(), at }],
            files: vec![Change { path: file.into(), kind: kind.into() }],
            undone: false,
        })
    }).collect())
}
