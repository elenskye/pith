//! 来源的先后：手里各来源（文件、模型、查到的、记录、站主写的）的字段照先后写进条目，记进 `field_sources`。

use std::collections::BTreeMap;

use rusqlite::Connection;

use super::{Found, Got, arxiv_of};
use crate::common::err;
use crate::edit::{self, By, CreatorInput, ItemPatch};
use crate::search::DocRef;

/// 来源的先后：站主的最高；查到的、导入的一样高；模型；PDF 属性最低。没记来源、有值的当导入的（不换）
fn rank(source: &str) -> u8 {
    match source {
        By::USER => 9,
        By::LOOKUP | By::IMPORT => 3,
        By::MODEL => 2,
        By::FILE => 1,
        _ => 3,
    }
}

/// 这种类型收不收这个字段（导入的记录照原样收）
fn fits(item_type: &str, field: &str, source: &str) -> bool {
    source == By::IMPORT
        || crate::metadata::allowed(item_type, field)
        || ["url", "extra", "ISSN", "language", "abstractNote", "DOI", "ISBN", "publisher", "university", "reportNumber"].contains(&field)
        || (item_type == "preprint" && ["repository", "archiveID"].contains(&field))
        || (item_type == "webpage" && field == "accessDate")
}

/// 虚拟名（title、date、container）落到这条的字段上；这种类型没有「期刊 / 书名」的是 None
fn resolve(name: &str, ty: &str, cur: &BTreeMap<String, String>) -> Option<String> {
    Some(match name {
        "title" => crate::fields::title_field(cur).to_string(),
        "date" => crate::fields::date_field(cur).to_string(),
        n if n == "container" || crate::fields::CONTAINER_FIELDS.contains(&n) => crate::fields::container_field(ty, cur)?.to_string(),
        n => n.to_string(),
    })
}

/// 把手里各来源的字段写进条目。`fill_only`：只补空的（并进别人的条目）；不然照来源的先后换（`user` 永远不动）。
/// `fallback`：一个题名都没有时用的（文件名、标识），来源最低
pub(super) fn merge_into(c: &Connection, item: i64, f: &Found, fill_only: bool, fallback: Option<&str>) -> Result<Vec<DocRef>, String> {
    // 标识：PDF 里、贴的、查到的（DOI 也会在查到的字段里）
    let mut ids = Got::default();
    if let Some(d) = &f.doi {
        ids.fields.insert("DOI".into(), d.clone());
    }
    if let Some(i) = &f.isbn {
        ids.fields.insert("ISBN".into(), i.clone());
    }
    let mut refs = Vec::new();
    let srcs = edit::sources(c, item)?;
    let user_any = srcs.values().any(|(s, _)| s == By::USER);
    let mut ty: String = c.query_row("SELECT item_type FROM items WHERE id = ?1", [item], |r| r.get(0)).map_err(err)?;
    // 自己建的条目：查到的类型更准就换（站主改过的条目、记录给了类型的不换）
    if !fill_only
        && !user_any
        && f.record.is_none()
        && let Some(l) = f.lookup.as_ref().filter(|l| !l.item_type.is_empty() && l.item_type != ty && l.item_type.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        // 查到是正式发表的：断网时先记的 arXiv 号，新类型没有这一栏（下面看要不要记进「额外」）
        let gone = srcs.get("archiveID").is_some_and(|(s, _)| s == By::FILE).then(|| ("archiveID".to_string(), String::new()));
        refs.extend(edit::item_update_by(c, item, &ItemPatch { item_type: Some(l.item_type.clone()), fields: gone.into_iter().collect(), ..Default::default() }, &By::of(By::LOOKUP, l.detail.as_deref()))?);
        ty = l.item_type.clone();
    }
    let cur = crate::fields::load(c, item)?;
    // arXiv 号：预印本有自己的栏；别的类型没有，条目和各来源都没写着它才记进「额外」
    if let Some(a) = &f.arxiv {
        let said = |fields: &BTreeMap<String, String>| ["archiveID", "extra", "url"].iter().any(|k| fields.get(*k).and_then(|v| arxiv_of(k, v)).is_some_and(|x| x.eq_ignore_ascii_case(a)));
        if ty == "preprint" {
            ids.fields.insert("archiveID".into(), format!("arXiv:{a}"));
        } else if ![Some(&cur), f.file.as_ref().map(|g| &g.fields), f.lookup.as_ref().map(|g| &g.fields), f.record.as_ref().map(|g| &g.fields)].into_iter().flatten().any(said) {
            ids.fields.insert("extra".into(), format!("arXiv: {a}"));
        }
    }
    let user_title = f.user_title.as_ref().map(|t| Got { fields: BTreeMap::from([("title".to_string(), t.clone())]), ..Default::default() });
    let named = fallback.map(|t| Got { fields: BTreeMap::from([("title".to_string(), t.to_string())]), ..Default::default() });
    let layers: Vec<(&Got, By)> = [
        (named.as_ref(), By::of(By::FILE, None)),
        (Some(&ids), By::of(By::FILE, None)),
        (f.file.as_ref(), By::of(By::FILE, None)),
        (f.model.as_ref(), By::of(By::MODEL, f.model.as_ref().and_then(|g| g.detail.as_deref()))),
        // 查到的和导入的一样高：同级后来的赢，记录排在后面——BibTeX / RIS 里有的字段照记录，查到的只补记录没有的
        (f.lookup.as_ref(), By::of(By::LOOKUP, f.lookup.as_ref().and_then(|g| g.detail.as_deref()))),
        (f.record.as_ref(), By::of(By::IMPORT, None)),
        (user_title.as_ref(), By::user()),
    ]
    .into_iter()
    .filter_map(|(g, b)| g.map(|g| (g, b)))
    .collect();
    // 每个字段要的值：来源越高越优先（同级后来的换掉先来的）
    let mut want: BTreeMap<String, (String, By)> = BTreeMap::new();
    for (g, by) in &layers {
        for (k, v) in &g.fields {
            let v = v.trim();
            if v.is_empty() {
                continue;
            }
            let Some(real) = resolve(k, &ty, &cur) else { continue };
            if !fits(&ty, &real, by.source) {
                continue;
            }
            if want.get(&real).is_none_or(|(_, w)| rank(by.source) >= rank(w.source)) {
                want.insert(real, (v.to_string(), by.clone()));
            }
        }
    }
    let creators: Option<(&Vec<CreatorInput>, By)> = layers.iter().rev().find(|(g, _)| !g.creators.is_empty()).map(|(g, b)| (&g.creators, b.clone()));
    // 照现在的值和来源挑出要写的，按来源分组写（一组一次 `item_update_by`，来源记在 field_sources）
    let mut groups: Vec<(By, ItemPatch)> = Vec::new();
    let mut put = |by: &By, f: &mut dyn FnMut(&mut ItemPatch)| {
        let i = match groups.iter().position(|(b, _)| b == by) {
            Some(i) => i,
            None => {
                groups.push((by.clone(), ItemPatch::default()));
                groups.len() - 1
            }
        };
        f(&mut groups[i].1);
    };
    // 站主的（连站主清空的）永远不动；别的：空的补上，不是只补空的时候来源更高的换掉
    let may = |field: &str, has: bool, by: &By| -> bool {
        let ex = srcs.get(field).map(|(s, _)| rank(s));
        ex != Some(rank(By::USER)) && (!has || (!fill_only && rank(by.source) > ex.unwrap_or(3)))
    };
    for (real, (v, by)) in &want {
        let now = cur.get(real).map(|x| crate::fields::display_value(real, x)).filter(|x| !x.trim().is_empty());
        if now.as_deref() == Some(v.as_str()) {
            continue;
        }
        if may(real, now.is_some(), by) {
            put(by, &mut |p| {
                p.fields.insert(real.clone(), v.clone());
            });
        }
    }
    if let Some((list, by)) = creators {
        let has: bool = c.query_row("SELECT EXISTS (SELECT 1 FROM creators WHERE item_id = ?1)", [item], |r| r.get(0)).map_err(err)?;
        if may(edit::CREATORS, has, &by) {
            super::add::creator_count(list.len())?;
            put(&by, &mut |p| p.creators = Some(list.clone()));
        }
    }
    for (by, patch) in groups {
        refs.extend(edit::item_update_by(c, item, &patch, &by)?);
    }
    Ok(refs)
}
