//! 导图正本（XMind `content.json` 里的一张画布）上的小工具：找主题、改主题、短编号。给 Markdown 和改动单两个工具共用。

use std::collections::{BTreeSet, HashMap};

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
        if let Some(c) = t.get_mut("children") {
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
        t.remove(key);
    } else {
        t.set(key, Json::Arr(list));
    }
}

/// `pith` 里的一项：空了拿掉，`pith` 空了也拿掉
pub fn set_pith(t: &mut Json, key: &str, value: Option<Json>) {
    match value {
        Some(v) => t.entry_obj("pith").set(key, v),
        None => {
            if let Some(p) = t.get_mut("pith") {
                p.remove(key);
                if p.is_empty_obj() {
                    t.remove("pith");
                }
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
    let Some(Json::Obj(kv)) = t.get_mut("children") else {
        return None;
    };
    for (kind, list) in kv.iter_mut() {
        if !KINDS.contains(&kind.as_str()) {
            continue;
        }
        if let Json::Arr(list) = list {
            for k in list {
                if let Some(x) = find_mut(k, target) {
                    return Some(x);
                }
            }
        }
    }
    None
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

/// 每个 id 的短编号：取开头几位（至少 6 位），撞了就再长一点；id 本身短的就用整个
pub fn aliases(ids: &BTreeSet<String>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for i in ids {
        let chars: Vec<char> = i.chars().collect();
        let mut n = 6.min(chars.len());
        loop {
            let a: String = chars[..n].iter().collect();
            let clash = ids.iter().any(|o| o != i && o.starts_with(&a));
            if !clash || n >= chars.len() {
                out.insert(i.clone(), safe(&a, i));
                break;
            }
            n += 1;
        }
    }
    out
}

/// 短编号里只留字母、数字、`-`、`_`；有别的字符的 id 用整个（`^` 后面到空格为止都算编号）
fn safe(alias: &str, full: &str) -> String {
    if alias
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        alias.to_string()
    } else {
        full.replace(char::is_whitespace, "_")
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
