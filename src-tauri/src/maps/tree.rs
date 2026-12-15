//! 导图正本（XMind `content.json` 里的一张画布）上的小工具：找主题、改主题、短编号。给 Markdown 和改动单两个工具共用。

use std::collections::{BTreeSet, HashMap, HashSet};

use super::ojson::Json;

pub const KINDS: [&str; 3] = ["attached", "detached", "summary"];

pub fn id(t: &Json) -> &str {
    t.get("id").and_then(Json::as_str).unwrap_or_default()
}

pub fn kids<'a>(t: &'a Json, kind: &str) -> &'a [Json] {
    t.get("children")
        .and_then(|c| c.get(kind))
        .and_then(Json::as_arr)
        .map_or(&[], Vec::as_slice)
}

/// 把某一种子主题换成这一组：原来有这个键就原处换，空了就拿掉（`children` 空了也拿掉）
pub fn set_kids(t: &mut Json, kind: &str, list: Vec<Json>) {
    if list.is_empty() {
        if let Some(c) = t.get_mut("children")
            && c.get(kind)
                .and_then(Json::as_arr)
                .is_some_and(|kids| !kids.is_empty())
        {
            c.remove(kind);
            if c.is_empty_obj() {
                t.remove("children");
            }
        }
    } else {
        t.entry_obj("children").set(kind, Json::Arr(list));
    }
}

/// 有就原处换，空的就拿掉
pub fn set_list(t: &mut Json, key: &str, list: Vec<Json>) {
    if list.is_empty() {
        if t.get(key)
            .and_then(Json::as_arr)
            .is_some_and(|items| !items.is_empty())
        {
            t.remove(key);
        }
    } else {
        t.set(key, Json::Arr(list));
    }
}

/// `pith` 里的一项：空了拿掉，`pith` 空了也拿掉
pub fn set_pith(t: &mut Json, key: &str, value: Option<Json>) {
    match value {
        Some(v) => t.entry_obj("pith").set(key, v),
        None => {
            if let Some(p) = t.get_mut("pith")
                && p.remove(key).is_some()
                && p.is_empty_obj()
            {
                t.remove("pith");
            }
        }
    }
}

/// 一张画布里的每个主题（中心主题、附着、游离、概要主题）：先根后子
pub fn walk<'a>(t: &'a Json, out: &mut Vec<&'a Json>) {
    out.push(t);
    for kind in KINDS {
        for k in kids(t, kind) {
            walk(k, out);
        }
    }
}

pub fn walk_mut(t: &mut Json, f: &mut dyn FnMut(&mut Json)) {
    f(t);
    if let Some(c) = t.get_mut("children") {
        for kind in KINDS {
            if let Some(list) = c.get_mut(kind).and_then(Json::as_arr_mut) {
                for k in list {
                    walk_mut(k, f);
                }
            }
        }
    }
}

pub fn find_mut<'a>(t: &'a mut Json, target: &str) -> Option<&'a mut Json> {
    if id(t) == target {
        return Some(t);
    }
    let Json::Obj(groups) = t.get_mut("children")? else {
        return None;
    };
    let mut seen = HashSet::new();
    for (kind, list) in groups.iter_mut().rev() {
        if let Some(kind) = kind.as_str()
            && KINDS.contains(&kind)
            && seen.insert(kind)
            && let Some(list) = list.as_arr_mut()
        {
            for child in list {
                if let Some(found) = find_mut(child, target) {
                    return Some(found);
                }
            }
        }
    }
    None
}

pub fn entries<'a>(t: &'a Json, key: &str) -> &'a [Json] {
    t.get(key).and_then(Json::as_arr).map_or(&[], Vec::as_slice)
}

pub fn all_ids(sheet: &Json) -> BTreeSet<String> {
    let mut topics = Vec::new();
    if let Some(root) = sheet.get("rootTopic") {
        walk(root, &mut topics);
    }
    topics
        .iter()
        .copied()
        .chain(topics.iter().flat_map(|t| {
            entries(t, "boundaries")
                .iter()
                .chain(entries(t, "summaries"))
        }))
        .chain(entries(sheet, "relationships"))
        .map(id)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn validate(sheet: &Json) -> Result<(), String> {
    let root = sheet.get("rootTopic").ok_or("画布缺中心主题。")?;
    let mut pending = vec![(root, 1)];
    let mut ids = HashSet::new();
    let mut summaries = Vec::new();
    while let Some((topic, depth)) = pending.pop() {
        if depth > super::MAX_DEPTH {
            return Err("导图主题超过 200 层。".into());
        }
        if topic.as_obj().is_none() || id(topic).is_empty() || !ids.insert(id(topic)) {
            return Err("画布主题必须是对象，且编号不能为空或重复。".into());
        }
        if let Some(children) = topic.get("children") {
            for (kind, group) in children.as_obj().ok_or("主题的 children 必须是对象。")? {
                if let Some(kids) = group.as_arr() {
                    pending.extend(kids.iter().map(|t| (t, depth + 1)));
                } else if kind.as_str().is_some_and(|kind| KINDS.contains(&kind)) {
                    return Err("主题的子组必须是数组。".into());
                }
            }
        }
        if let Some(list) = topic.get("summaries") {
            summaries.extend(list.as_arr().ok_or("概要必须是数组。")?);
        }
    }
    if summaries.iter().any(|s| {
        !s.get("topicId")
            .and_then(Json::as_str)
            .is_some_and(|id| ids.contains(id))
    }) {
        return Err("概要指向了不存在的主题。".into());
    }
    Ok(())
}

/// 主题 id → （父主题 id, 哪一种子主题, 第几个）
pub fn parents(root: &Json) -> HashMap<String, (String, &'static str, usize)> {
    fn go(t: &Json, out: &mut HashMap<String, (String, &'static str, usize)>) {
        for kind in KINDS {
            for (i, k) in kids(t, kind).iter().enumerate() {
                out.insert(id(k).to_string(), (id(t).to_string(), kind, i));
                go(k, out);
            }
        }
    }
    let mut out = HashMap::new();
    go(root, &mut out);
    out
}

/// `(0,2)` → (0, 2)
pub fn range(s: &str) -> Option<(usize, usize)> {
    let (a, b) = s
        .trim()
        .strip_prefix('(')?
        .strip_suffix(')')?
        .split_once(',')?;
    let (a, b) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (a <= b).then_some((a, b))
}

pub fn range_text(a: usize, b: usize) -> String {
    format!("({a},{b})")
}

/// 概要、外框记录的范围两头（父主题下第几个附着主题）的 id
pub fn record_range<'a>(parent: &'a Json, record: &Json) -> Option<(&'a str, &'a str)> {
    let (a, b) = range(record.get("range").and_then(Json::as_str)?)?;
    let list = kids(parent, "attached");
    Some((id(list.get(a)?), id(list.get(b)?)))
}

/// 概要记录对应的概要主题：范围成立、概要主题在父主题的 `children.summary` 里
pub fn summary_topic<'a>(parent: &'a Json, record: &Json) -> Option<&'a Json> {
    record_range(parent, record)?;
    let target = record.get("topicId").and_then(Json::as_str)?;
    kids(parent, "summary").iter().find(|t| id(t) == target)
}

/// 主题下面画得出来的概要主题，照概要记录的先后
pub fn summary_topics(parent: &Json) -> Vec<&Json> {
    entries(parent, "summaries")
        .iter()
        .filter_map(|record| summary_topic(parent, record))
        .collect()
}

/// 每个 id 的短编号：取开头几位（至少 6 位），撞了就再长一点；id 本身短的就用整个
pub fn aliases(ids: &BTreeSet<String>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut taken: HashSet<String> = ids.iter().cloned().collect();
    for id in ids {
        let mut end = id.char_indices().nth(6).map_or(id.len(), |(i, _)| i);
        while end < id.len()
            && ids
                .range(id[..end].to_string()..)
                .take_while(|other| other.starts_with(&id[..end]))
                .any(|other| other != id)
        {
            end += id[end..].chars().next().expect("还有字").len_utf8();
        }
        let prefix = &id[..end];
        let safe = |s: &str| {
            s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        };
        let alias = if safe(prefix) && (prefix == id || taken.insert(prefix.to_string())) {
            prefix.to_string()
        } else {
            let base: String = id
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let mut alias = base.clone();
            let mut n = 2;
            while !taken.insert(alias.clone()) {
                alias = format!("{base}_{n}");
                n += 1;
            }
            alias
        };
        out.insert(id.clone(), alias);
    }
    out
}

pub fn move_position(t: &mut Json, was_detached: bool, detached: bool) {
    if was_detached == detached {
        return;
    }
    if detached {
        let pos = t
            .get("pith")
            .and_then(|p| p.get("position"))
            .cloned()
            .unwrap_or_else(|| Json::from_value(&serde_json::json!({"x":0,"y":0})));
        set_pith(t, "position", None);
        t.set("position", pos);
    } else if let Some(pos) = t.remove("position") {
        set_pith(t, "position", Some(pos));
    }
}

/// 新主题、新联系线的 id：和 XMind 一样的 UUID
pub fn new_id() -> String {
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        b = t.to_le_bytes();
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

pub fn title(t: &Json) -> &str {
    t.get("title").and_then(Json::as_str).unwrap_or_default()
}

pub fn note(t: &Json) -> Option<&str> {
    t.get("notes")
        .and_then(|n| n.get("plain"))
        .and_then(|p| p.get("content"))
        .and_then(Json::as_str)
}

pub fn refs(t: &Json) -> Vec<String> {
    t.get("pith")
        .and_then(|p| p.get("refs"))
        .and_then(Json::as_arr)
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .map(str::to_string)
        .collect()
}

/// 原文编号：`P12`、`W3`
pub fn is_ref(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some('P' | 'W')) && s.len() > 1 && c.all(|ch| ch.is_ascii_digit())
}

pub fn set_title(t: &mut Json, text: &str) {
    if title(t) != text {
        t.set("title", Json::str(text));
        t.remove("attributedTitle");
    }
}

pub fn set_note(t: &mut Json, text: Option<&str>) {
    if note(t) == text {
        return;
    }
    match text {
        Some(text) => {
            let notes = t.entry_obj("notes");
            notes.remove("realHTML");
            notes.entry_obj("plain").set("content", Json::str(text));
        }
        None => {
            if let Some(n) = t.get_mut("notes") {
                n.remove("plain");
                n.remove("realHTML");
                if n.is_empty_obj() {
                    t.remove("notes");
                }
            }
        }
    }
}

pub fn set_refs(t: &mut Json, list: &[String]) {
    if refs(t) == list {
        return;
    }
    set_pith(
        t,
        "refs",
        (!list.is_empty()).then(|| Json::Arr(list.iter().map(Json::str).collect())),
    );
}

pub fn new_topic(id: &str, title: &str) -> Json {
    Json::Obj(vec![
        ("id".into(), Json::str(id)),
        ("class".into(), Json::str("topic")),
        ("title".into(), Json::str(title)),
    ])
}
