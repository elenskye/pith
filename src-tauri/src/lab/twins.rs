//! 访达里整个复制出来的实验：声明里的编号也一样，快照、旧名会认错。原来那份留着编号，别的各换一个新的。

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use rusqlite::Connection;
use serde::Deserialize;

use super::{CANVAS, CANVAS_BYTES, TREE, check, net, part, spec};
use crate::Studio;
use crate::common::err;
use crate::notes::{self, LogEntry, Write};

/// 只为了知道编号在原文的哪几个字节
#[derive(Deserialize)]
struct Head<'a> {
    #[serde(borrow)]
    id: &'a str,
}

/// 只把编号从 `from` 换成 `id`，别的字节不动。编号已经不是 `from` 的不换
fn with_id(text: &str, from: &str, id: &str) -> Option<String> {
    let old = serde_json::from_str::<Head>(text).ok()?.id;
    if old != from {
        return None;
    }
    let at = old.as_ptr() as usize - text.as_ptr() as usize;
    Some(format!("{}{id}{}", &text[..at], &text[at + old.len()..]))
}

fn text(studio: &Studio, name: &str) -> Option<String> {
    part(studio, name, check::SPEC, spec::SPEC_BYTES).ok().flatten()
}

/// 声明里写着的每个编号归哪个实验。换号、索引、写入、快照、按编号读都问这一处：先看日志，从发号（`create`、`number`）那份一路跟着改名，
/// 普通更新可能是副本的，不算；再看索引里先记的；两处都没有的，照谁先建（改名不变，复制出来的总在后）。认出的那份声明暂时读不出，照旧归它
pub(crate) fn owners(c: &Connection, studio: &Studio) -> Result<BTreeMap<String, String>, String> {
    let (mut same, mut broken) = (BTreeMap::<String, Vec<String>>::new(), Vec::new());
    for name in super::names(studio).map_err(|e| format!("{e:?}"))? {
        match part(studio, &name, check::SPEC, spec::SPEC_BYTES).map(|text| text.map(|t| net::words(&t))) {
            Ok(Some(Some(words))) => if let Some(id) = words.id { same.entry(id).or_default().push(name) },
            Ok(None) => {}
            Ok(Some(None)) | Err(_) => broken.push(name),
        }
    }
    if broken.is_empty() && same.values().all(|names| names.len() == 1) {
        return Ok(same.into_iter().filter_map(|(id, mut names)| Some((id, names.pop()?))).collect());
    }
    let log = notes::log::entries(studio)?;
    let mut homes: BTreeMap<&str, &str> = BTreeMap::new();
    let mut deleted = HashSet::new();
    for entry in log.iter().filter(|e| e.kind == "lab") {
        let Some(id) = entry.note.as_deref() else { continue };
        if entry.action == "delete" { deleted.insert(entry.id.as_str()); }
        let starts = matches!(entry.action.as_str(), "create" | "number") || notes::log::moved(entry) || entry.undoes.as_deref().is_some_and(|id| deleted.contains(id));
        if homes.get(id).map_or(starts, |home| entry.hashes.iter().any(|(path, hash)| hash.is_none() && net::folder(path) == Some(home))) {
            match net::folder(&entry.path).filter(|_| entry.hashes.get(&entry.path) != Some(&None)) {
                Some(name) => homes.insert(id, name),
                None => homes.remove(id),
            };
        }
    }
    let mut st = c.prepare("SELECT note, path FROM search.studio_files WHERE root = ?1 AND kind = 'lab' ORDER BY rowid").map_err(err)?;
    let known = st.query_map([studio.root.to_string_lossy()], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<Vec<(Option<String>, String)>, _>>().map_err(err)?;
    Ok(same.into_iter().map(|(id, names)| {
        let indexed = |note: Option<&str>| known.iter().filter(|row| row.0.as_deref() == note).filter_map(|(_, path)| net::folder(path)).collect::<Vec<_>>();
        // APFS 的 inode 只增不重用。复制进早就有的文件夹里的，两份文件都比原件的晚；原件改过一份，另一份还是早的
        let ino = |path: &str| std::fs::metadata(studio.lab().join(path)).map_or(u64::MAX, |m| std::os::unix::fs::MetadataExt::ino(&m));
        let born = |name: &&str| ino(name).max(ino(&format!("{name}/{}", check::SPEC)).min(ino(&format!("{name}/{CANVAS}"))));
        let first = homes.get(id.as_str()).copied().into_iter().chain(indexed(Some(&id))).find(|name| names.iter().chain(&broken).any(|n| n == name))
            // 空着编号的早认出是副本
            .or_else(|| names.iter().map(String::as_str).filter(|name| !indexed(None).contains(name)).min_by_key(born)).unwrap_or(&names[0]).to_string();
        (id, first)
    }).collect())
}

/// 同上，索引自己开
pub(super) fn owners_now(studio: &Studio) -> Result<BTreeMap<String, String>, super::LabError> {
    let data = studio.data.as_deref().ok_or_else(|| super::LabError::Failed("没有索引。".into()))?;
    crate::studio_index::open(data).and_then(|c| owners(&c, studio)).map_err(super::LabError::Failed)
}

/// `name` 是别的实验的副本，还没换成编号
pub(super) fn copied(studio: &Studio, name: &str, id: &str) -> Result<bool, super::LabError> {
    Ok(owners_now(studio)?.get(id).is_some_and(|first| first != name))
}

/// 盯盘在更新索引之前做，持有写锁
pub(crate) fn part_ways(data: &Path, c: &Connection, studio: &Studio) -> Result<(), String> {
    let owners = owners(c, studio)?;
    for lab in super::list(studio).map_err(|e| format!("{e:?}"))? {
        if let Some(first) = owners.get(&lab.id).filter(|first| **first != lab.name)
            && let Err(e) = renumber(data, studio, &lab.id, first, &lab.name)
        {
            eprintln!("复制的实验没换成编号 {}：{e}", lab.name);
        }
    }
    Ok(())
}

/// 不拍快照：撤回去又成了两份一样的编号
pub(super) fn renumber(data: &Path, studio: &Studio, id: &str, first: &str, name: &str) -> Result<(), String> {
    let new = crate::common::new_uid()?;
    let old = text(studio, name).ok_or("读不出")?;
    let spec = with_id(&old, id, &new).ok_or("编号已经不是那个了")?;
    let dir = studio.lab().join(name);
    let title = net::words(&spec).map(|w| w.title).filter(|t| !t.is_empty()).unwrap_or_else(|| name.into());
    let entry = LogEntry {
        id: crate::common::new_uid()?, at: crate::text::now_iso(), action: "number".into(), kind: "lab".into(), path: format!("{TREE}/{name}/{}", check::SPEC),
        note: Some(new), title, client: "pith".into(), model: String::new(), deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes: Default::default(),
    };
    let beside: Vec<_> = part(studio, name, CANVAS, CANVAS_BYTES).ok().flatten().map(|text| (dir.join(CANVAS), text)).into_iter().collect();
    // 写之前再看一眼：原来那份还在、还是这个编号。复制出来的这份变没变由 `expected` 核对
    let still = text(studio, first).and_then(|t| net::id_of(&serde_json::from_str(&t).ok()?));
    if still.as_deref() != Some(id) {
        return Err("原来那份变了".into());
    }
    let target = dir.join(check::SPEC);
    let write = Write { old: Some(target.clone()), target, text: Some(spec), expected: Some(Some(old)) };
    // 根目录不拍快照
    notes::commit_files_beside(data, studio, &studio.root, &[write], &beside, entry, false, &crate::notes::NEVER).map(|_| ()).map_err(String::from)
}
