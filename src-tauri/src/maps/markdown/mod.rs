//! 改导图的 Markdown（3.2.0 第 8 期，`docs/decisions/map.md`「改 Markdown 的工具」）：Pith 把一张画布转成 Markdown 交给 Agent，
//! Agent 改完交回，合并进正本。主题带短编号 `^xxxxxx`，认得出的主题只改字、备注、原文编号和位置（挪到哪一枝），
//! 样式、手动位置、图片、标记、XMind 别的字段原样留着；联系线、概要、外框写在后面三节。
//!
//! ```text
//! # 国富论 ^wealth
//! > 中心主题的备注
//!
//! - 分工 [P12] ^divisi
//!   > 备注，可以几行
//!   - 制针工场 ^pin123
//! - 新加的主题（不写编号就是新的）
//!
//! ## 游离
//! - 阅读札记 ^notes1
//!
//! ## 概要
//! - ^pin123..^market 机制 ^sum001
//!
//! ## 外框
//! - ^pin123..^market 框上的字 ^bound1
//! - ^divisi 整枝的外框 ^bound2
//!
//! ## 联系线
//! - ^pin123 -> ^market 交换 ^rel001
//! ```

use std::collections::{HashMap, HashSet};

use super::ojson::Json;
use super::tree::{self, aliases, entries, id, kids, summary_topic};

mod parse;
mod render;

use parse::{Doc, Item, Span, parse, split_refs, unescape};
#[cfg(test)]
use parse::{split_alias, take_alias};
pub use render::render;
use render::{line_text, visible_topics, boundary_shown, link_shown};

fn keep_unprojected(
    old: &[Json],
    edited: Vec<Json>,
    was_shown: impl Fn(&Json) -> bool,
) -> Vec<Json> {
    let mut edited = edited.into_iter();
    let mut out = Vec::new();
    for record in old {
        if was_shown(record) {
            out.extend(edited.next());
        } else {
            out.push(record.clone());
        }
    }
    out.extend(edited);
    out
}

#[derive(Debug, Default, PartialEq)]
pub struct Changes {
    pub added: usize,
    pub changed: usize,
    pub moved: usize,
    pub removed: usize,
}

/// 合并：`md` 是改过的整张画布；交回新的画布和改了几处。出错一条都不改，交回每处错（带行号）。
pub fn merge(sheet: &Json, md: &str) -> Result<(Json, Changes), Vec<String>> {
    let doc = parse(md)?;
    let old_root = sheet
        .get("rootTopic")
        .ok_or_else(|| vec!["这张画布没有中心主题。".to_string()])?;
    let ids = tree::all_ids(sheet);
    let alias = aliases(&ids);
    let mut by_alias: HashMap<String, String> =
        alias.iter().map(|(i, a)| (a.clone(), i.clone())).collect();
    for i in &ids {
        by_alias.entry(i.clone()).or_insert_with(|| i.clone());
    }
    // 旧的：主题、概要的记录（按概要主题）、外框、联系线
    let mut topics: HashMap<String, &Json> = HashMap::new();
    let mut flat = Vec::new();
    tree::walk(old_root, &mut flat);
    let mut sum_records: HashMap<String, Json> = HashMap::new();
    let mut bound_records: HashMap<String, Json> = HashMap::new();
    for t in &flat {
        topics.insert(id(t).to_string(), *t);
        for s in t
            .get("summaries")
            .and_then(Json::as_arr)
            .into_iter()
            .flatten()
        {
            if let Some(tid) = s.get("topicId").and_then(Json::as_str) {
                sum_records.insert(tid.to_string(), s.clone());
            }
        }
        for b in t
            .get("boundaries")
            .and_then(Json::as_arr)
            .into_iter()
            .flatten()
        {
            bound_records.insert(id(b).to_string(), b.clone());
        }
    }
    let rel_records: HashMap<String, Json> = sheet
        .get("relationships")
        .and_then(Json::as_arr)
        .into_iter()
        .flatten()
        .map(|r| (id(r).to_string(), r.clone()))
        .collect();
    let old_parents = tree::parents(old_root);

    let mut errors = Vec::new();
    let mut used = HashSet::new();
    let valid_new_name = |a: &str| {
        a.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
    };
    let root_i = doc.root.expect("parse 查过");
    let root_id = id(old_root);
    if let Some(a) = &doc.items[root_i].alias {
        match by_alias.get(a) {
            Some(existing) if existing != root_id => errors.push(format!(
                "第 {} 行：^{a} 是别的编号。",
                doc.items[root_i].line
            )),
            None if !valid_new_name(a) => errors.push(format!(
                "第 {} 行：新编号只能用字母、数字、汉字、下划线和短横线。",
                doc.items[root_i].line
            )),
            _ => {
                by_alias.insert(a.clone(), root_id.to_string());
            }
        }
    }
    used.insert(root_id.to_string());
    let mut item_ids = vec![String::new(); doc.items.len()];
    let mut fresh = vec![false; doc.items.len()];
    item_ids[root_i] = root_id.to_string();
    for (i, it) in doc.items.iter().enumerate().filter(|(i, _)| *i != root_i) {
        if let Some(a) = &it.alias {
            if !by_alias.contains_key(a) && !valid_new_name(a) {
                errors.push(format!(
                    "第 {} 行：新编号只能用字母、数字、汉字、下划线和短横线。",
                    it.line
                ));
            }
            let full = by_alias.entry(a.clone()).or_insert_with(tree::new_id);
            if !used.insert(full.clone()) {
                errors.push(format!("第 {} 行：^{a} 用了两次。", it.line));
            } else if ids.contains(full)
                && (!topics.contains_key(full) || sum_records.contains_key(full))
            {
                errors.push(format!("第 {} 行：^{a} 不是普通主题。", it.line));
            }
            item_ids[i] = full.clone();
        } else {
            item_ids[i] = tree::new_id();
        }
        fresh[i] = !topics.contains_key(&item_ids[i]);
    }
    for s in &doc.sums {
        if let Some(a) = &s.alias {
            if !by_alias.contains_key(a) && !valid_new_name(a) {
                errors.push(format!(
                    "第 {} 行：新编号只能用字母、数字、汉字、下划线和短横线。",
                    s.line
                ));
            }
            let full = by_alias.entry(a.clone()).or_insert_with(tree::new_id);
            if !used.insert(full.clone()) {
                errors.push(format!("第 {} 行：^{a} 用了两次。", s.line));
            } else if ids.contains(full) && !sum_records.contains_key(full) {
                errors.push(format!("第 {} 行：^{a} 不是概要。", s.line));
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut resolve =
        |alias: &Option<String>, line: usize, what: &str, errors: &mut Vec<String>| {
            let a = alias.as_ref()?;
            match by_alias.get(a) {
                Some(full) if used.insert(full.clone()) => Some(full.clone()),
                Some(_) => {
                    errors.push(format!("第 {line} 行：^{a} 用了两次。"));
                    None
                }
                None => {
                    errors.push(format!("第 {line} 行：^{a} 找不到{what}。"));
                    None
                }
            }
        };
    let mut changes = Changes::default();

    // 一项 → 主题（原来的整个带着，只改字、备注、原文编号和附着的子主题）
    struct Build<'a> {
        doc: &'a Doc,
        ids: &'a [String],
        fresh: &'a [bool],
        topics: &'a HashMap<String, &'a Json>,
    }
    impl Build<'_> {
        fn apply(&self, t: &mut Json, it: &Item, changes: &mut Changes, fresh: bool) {
            let before = (line_text(t), tree::note(t).map(str::to_string));
            // 行首行尾的空白 Markdown 留不住：比的时候不算
            if fresh || it.text != before.0.trim() {
                let (title, refs) = split_refs(&it.text);
                tree::set_title(t, &title);
                tree::set_refs(t, &refs);
            }
            let note = it
                .note
                .as_ref()
                .map(|l| l.join("\n"))
                .filter(|n| !n.trim().is_empty());
            let old_note = before
                .1
                .as_deref()
                .filter(|n| !n.trim().is_empty())
                .map(|n| n.replace("\r\n", "\n"));
            if note != old_note {
                tree::set_note(t, note.as_deref());
            }
            if !fresh && (line_text(t), tree::note(t).map(str::to_string)) != before {
                // 只在真改了的时候算
                changes.changed += 1;
            }
        }
        fn topic(&self, i: usize, changes: &mut Changes) -> Json {
            let it = &self.doc.items[i];
            let mut t = if self.fresh[i] {
                tree::new_topic(&self.ids[i], "")
            } else {
                self.topics[&self.ids[i]].clone()
            };
            self.apply(&mut t, it, changes, self.fresh[i]);
            if self.fresh[i] {
                changes.added += 1;
            }
            let kids: Vec<Json> = it.kids.iter().map(|k| self.topic(*k, changes)).collect();
            tree::set_kids(&mut t, "attached", kids);
            t
        }
    }
    let b = Build {
        doc: &doc,
        ids: &item_ids,
        fresh: &fresh,
        topics: &topics,
    };
    let mut root = b.topic(root_i, &mut changes);
    let detached: Vec<Json> = doc
        .detached
        .iter()
        .map(|i| b.topic(*i, &mut changes))
        .collect();
    tree::set_kids(&mut root, "detached", detached);

    let detached_ids: HashSet<&str> = doc.detached.iter().map(|&i| item_ids[i].as_str()).collect();
    let body_ids: HashSet<&str> = item_ids.iter().map(String::as_str).collect();
    tree::walk_mut(&mut root, &mut |t| {
        let me = id(t);
        if body_ids.contains(me)
            && let Some((_, kind, _)) = old_parents.get(me)
        {
            tree::move_position(t, *kind == "detached", detached_ids.contains(me));
        }
    });

    // 概要：概要主题是那一段的父主题的 `children.summary`，记录在父主题的 `summaries`
    let old_visible = visible_topics(old_root);
    let new_parents = tree::parents(&root);
    let span_of = |s: &Span,
                   errors: &mut Vec<String>,
                   what: &str,
                   parents: &HashMap<String, (String, &'static str, usize)>|
     -> Option<(String, String)> {
        let full = |a: &str, errors: &mut Vec<String>| match by_alias.get(a) {
            Some(f) if parents.contains_key(f) || f == root_id => Some(f.clone()),
            _ => {
                errors.push(format!(
                    "第 {} 行：^{a} 找不到这个主题（删掉了或写错了）。",
                    s.line
                ));
                None
            }
        };
        let from = full(&s.from, errors)?;
        let Some(to) = &s.to else {
            return Some((from.clone(), "master".into()));
        };
        let to = full(to, errors)?;
        match (parents.get(&from), parents.get(&to)) {
            (Some((p, "attached", i)), Some((q, "attached", j))) if p == q && i <= j => {
                Some((p.clone(), tree::range_text(*i, *j)))
            }
            _ => {
                errors.push(format!(
                    "第 {} 行：{what}的两头要是同一个主题下面的附着主题，先上后下。",
                    s.line
                ));
                None
            }
        }
    };
    let mut sums: HashMap<String, (Vec<Json>, Vec<Json>)> = HashMap::new();
    for s in &doc.sums {
        let Some((parent, range)) = span_of(s, &mut errors, "概要", &new_parents) else {
            continue;
        };
        let tid = s
            .alias
            .as_ref()
            .map(|a| by_alias[a].clone())
            .unwrap_or_else(tree::new_id);
        let old = sum_records.get(&tid);
        let (mut topic, mut record) = match old {
            Some(record) => (topics[&tid].clone(), record.clone()),
            None => {
                changes.added += 1;
                (
                    tree::new_topic(&tid, ""),
                    Json::Obj(vec![
                        ("id".into(), Json::str(tree::new_id())),
                        ("range".into(), Json::str(&range)),
                        ("topicId".into(), Json::str(&tid)),
                    ]),
                )
            }
        };
        let it = Item {
            text: s.text.clone(),
            note: tree::note(&topic).map(|n| vec![n.to_string()]),
            line: s.line,
            ..Default::default()
        };
        b.apply(&mut topic, &it, &mut changes, old.is_none());
        if record.get("range").and_then(Json::as_str) != Some(range.as_str()) {
            record.set("range", Json::str(&range));
            if old.is_some() {
                changes.changed += 1;
            }
        }
        let e = sums.entry(parent).or_default();
        e.0.push(record);
        e.1.push(topic);
    }
    tree::walk_mut(&mut root, &mut |t| {
        let me = id(t);
        let (records, stopics) = sums.remove(me).unwrap_or_default();
        let known = topics.get(me).copied();
        let hidden_records = match known {
            Some(old) => keep_unprojected(entries(old, "summaries"), records, |record| {
                old_visible.0.contains(me) && summary_topic(old, record).is_some()
            }),
            None => records,
        };
        let hidden_topics = match known {
            Some(old) => keep_unprojected(kids(old, "summary"), stopics, |topic| {
                old_visible.1.contains(id(topic)) && !old_visible.0.contains(id(topic))
            }),
            None => stopics,
        };
        tree::set_list(t, "summaries", hidden_records);
        tree::set_kids(t, "summary", hidden_topics);
    });
    let new_parents = tree::parents(&root);
    let mut bounds: HashMap<String, Vec<Json>> = HashMap::new();
    let old_bounds: HashSet<_> = flat
        .iter()
        .flat_map(|t| {
            entries(t, "boundaries")
                .iter()
                .filter(|b| boundary_shown(t, b, &old_visible.0, &old_visible.1))
                .map(id)
        })
        .collect();
    let mut kept_bounds = 0;
    for s in &doc.bounds {
        let Some((parent, range)) = span_of(s, &mut errors, "外框", &new_parents) else {
            continue;
        };
        let mut record = match resolve(&s.alias, s.line, "这个外框", &mut errors) {
            Some(full) => match bound_records.get(&full) {
                Some(r) => r.clone(),
                None => {
                    errors.push(format!(
                        "第 {} 行：^{} 不是外框。",
                        s.line,
                        s.alias.as_deref().unwrap_or_default()
                    ));
                    continue;
                }
            },
            None if s.alias.is_some() => continue,
            None => Json::Obj(vec![
                ("id".into(), Json::str(tree::new_id())),
                ("range".into(), Json::str(&range)),
            ]),
        };
        let orig = bound_records.get(id(&record)).cloned();
        if record.get("range").and_then(Json::as_str) != Some(range.as_str()) {
            record.set("range", Json::str(&range));
        }
        let text = unescape(&s.text);
        if tree::title(&record).trim() != text {
            if text.is_empty() {
                record.remove("title");
            } else {
                record.set("title", Json::str(text));
            }
        }
        match orig {
            Some(o) => {
                kept_bounds += usize::from(old_bounds.contains(id(&o)));
                if o != record {
                    changes.changed += 1;
                }
            }
            None => changes.added += 1,
        }
        bounds.entry(parent).or_default().push(record);
    }
    tree::walk_mut(&mut root, &mut |t| {
        let me = id(t);
        let records = bounds.remove(me).unwrap_or_default();
        let records = match topics.get(me).copied() {
            Some(old) => keep_unprojected(entries(old, "boundaries"), records, |record| {
                boundary_shown(old, record, &old_visible.0, &old_visible.1)
            }),
            None => records,
        };
        tree::set_list(t, "boundaries", records);
    });
    let mut rels = Vec::new();
    for s in &doc.rels {
        let ends: Vec<Option<String>> = [Some(&s.from), s.to.as_ref()]
            .into_iter()
            .map(|a| {
                let a = a?;
                match by_alias.get(a) {
                    Some(f) if new_parents.contains_key(f) || f == id(&root) => Some(f.clone()),
                    _ => {
                        errors.push(format!(
                            "第 {} 行：联系线的 ^{a} 找不到这个主题（删掉了或写错了）。",
                            s.line
                        ));
                        None
                    }
                }
            })
            .collect();
        let (Some(Some(x)), Some(Some(y))) = (ends.first().cloned(), ends.get(1).cloned()) else {
            continue;
        };
        let mut record = match resolve(&s.alias, s.line, "这条联系线", &mut errors) {
            Some(full) => match rel_records.get(&full) {
                Some(r) => r.clone(),
                None => {
                    errors.push(format!(
                        "第 {} 行：^{} 不是联系线。",
                        s.line,
                        s.alias.as_deref().unwrap_or_default()
                    ));
                    continue;
                }
            },
            None if s.alias.is_some() => continue,
            None => Json::Obj(vec![("id".into(), Json::str(tree::new_id()))]),
        };
        let orig = rel_records.get(id(&record)).cloned();
        for (k, v) in [("end1Id", x), ("end2Id", y)] {
            if record.get(k).and_then(Json::as_str) != Some(v.as_str()) {
                record.set(k, Json::str(v));
            }
        }
        let text = unescape(&s.text);
        if tree::title(&record).trim() != text {
            if text.is_empty() {
                record.remove("title");
            } else {
                record.set("title", Json::str(text));
            }
        }
        match orig {
            Some(o) if o != record => changes.changed += 1,
            Some(_) => {}
            None => changes.added += 1,
        }
        rels.push(record);
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let old_rel_count = rel_records
        .values()
        .filter(|r| link_shown(r, &old_visible.1))
        .count();
    let kept_rels = rels
        .iter()
        .filter(|r| {
            rel_records
                .get(id(r))
                .is_some_and(|old| link_shown(old, &old_visible.1))
        })
        .count();
    changes.removed += old_rel_count - kept_rels + old_bounds.len() - kept_bounds;
    let rels = keep_unprojected(entries(sheet, "relationships"), rels, |record| {
        !id(record).is_empty() && link_shown(record, &old_visible.1)
    });
    let mut out = sheet.clone();
    out.set("rootTopic", root);
    tree::set_list(&mut out, "relationships", rels);
    // 挪了的、删了的
    let new_parents = tree::parents(out.get("rootTopic").expect("刚放进去"));
    for (k, (p, kind, _)) in &old_parents {
        match new_parents.get(k) {
            None => changes.removed += 1,
            Some((q, kind2, _)) if q != p || kind2 != kind => changes.moved += 1,
            _ => {}
        }
    }
    Ok((out, changes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_alias_and_refs() {
        assert_eq!(
            split_alias("分工 [P12] ^abc123"),
            ("分工 [P12]".into(), Some("abc123".into()))
        );
        assert_eq!(split_alias("a^b"), ("a^b".into(), None));
        assert_eq!(
            split_refs("分工 [P12][W3]"),
            ("分工".into(), vec!["P12".into(), "W3".into()])
        );
        assert_eq!(
            split_refs("[注] 一行<br>二行"),
            ("[注] 一行\n二行".into(), vec![])
        );
        assert_eq!(take_alias("^ab..^cd 字"), Some(("ab".into(), "..^cd 字")));
        assert_eq!(take_alias("^ab -> ^cd"), Some(("ab".into(), " -> ^cd")));
    }
}
