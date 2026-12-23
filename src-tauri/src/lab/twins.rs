//! 访达里整个复制出来的实验：声明里的编号也一样，快照、旧名会认错。原来那份留着编号，别的各换一个新的。

use std::collections::BTreeMap;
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

/// 这个编号索引里已经记给了别的实验，那份还在、还是这个编号：一个编号只记一份，没换成编号的副本分得出来
pub(crate) fn taken(c: &Connection, studio: &Studio, id: &str, rel: &str) -> Result<bool, String> {
    let mut st = c.prepare_cached("SELECT path FROM search.studio_files WHERE root = ?1 AND kind = 'lab' AND note = ?2 AND path <> ?3").map_err(err)?;
    let rows = st.query_map([studio.root.to_string_lossy().as_ref(), id, rel], |r| r.get::<_, String>(0)).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
    if rows.is_empty() {
        return Ok(false);
    }
    // 名字照磁盘上的认：只改大小写的改名，旧路径也 stat 得到
    let names = super::names(studio).map_err(|e| format!("{e:?}"))?;
    Ok(rows.iter().filter_map(|path| net::folder(path)).filter(|name| names.iter().any(|n| n == name))
        // 写坏了的，索引记的编号照旧算它的
        .any(|name| text(studio, name).is_some_and(|t| net::words(&t).is_none_or(|w| w.id.as_deref() == Some(id)))))
}

/// 索引里没有的，照日志从第一次用这个编号的那份一路跟改名
fn first_known(studio: &Studio, id: &str) -> Result<Option<String>, String> {
    let mut home: Option<String> = None;
    for entry in notes::log::entries(studio)?.iter().filter(|e| e.kind == "lab" && e.note.as_deref() == Some(id)) {
        if home.is_none() || entry.hashes.iter().any(|(path, hash)| hash.is_none() && net::folder(path) == home.as_deref()) {
            home = net::folder(&entry.path).map(str::to_string);
        }
    }
    Ok(home)
}

/// 盯盘在更新索引之前做，持有写锁：索引里还是复制之前的样子，看得出哪份先在。
/// 改名的只剩一份，不会到这里。两处都没记过的才照路径
pub(crate) fn part_ways(data: &Path, c: &Connection, studio: &Studio) -> Result<(), String> {
    let mut same: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for lab in super::list(studio).map_err(|e| format!("{e:?}"))?.into_iter().filter(|lab| crate::common::is_uid(&lab.id)) {
        same.entry(lab.id).or_default().push(lab.name);
    }
    for (id, names) in same.into_iter().filter(|(_, names)| names.len() > 1) {
        let known: Vec<String> = {
            let mut st = c.prepare("SELECT path FROM search.studio_files WHERE root = ?1 AND kind = 'lab' AND note = ?2 ORDER BY rowid").map_err(err)?;
            let rows = st.query_map([studio.root.to_string_lossy().as_ref(), &id], |r| r.get(0)).map_err(err)?;
            rows.collect::<Result<_, _>>().map_err(err)?
        };
        let here = |name: &String| names.contains(name);
        let first = match known.iter().filter_map(|path| net::folder(path)).map(str::to_string).find(here) {
            Some(name) => name,
            None => first_known(studio, &id)?.filter(here).unwrap_or_else(|| names[0].clone()),
        };
        for name in names.iter().filter(|name| **name != first) {
            if let Err(e) = renumber(data, studio, &id, &first, name) {
                eprintln!("复制的实验没换成编号 {name}：{e}");
            }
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
        id: crate::common::new_uid()?, at: crate::text::now_iso(), action: "update".into(), kind: "lab".into(), path: format!("{TREE}/{name}/{}", check::SPEC),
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
    notes::commit_files_beside(data, studio, &studio.root, &[write], &beside, entry, false).map(|_| ())
}
