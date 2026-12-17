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
use super::tree::{self, aliases, entries, id, kids, record_range, summary_topic};

const DETACHED: [&str; 2] = ["游离", "detached"];
const SUMMARIES: [&str; 2] = ["概要", "summaries"];
const BOUNDARIES: [&str; 2] = ["外框", "boundaries"];
const RELATIONS: [&str; 2] = ["联系线", "relationships"];

fn escape(text: &str) -> String {
    let mut line_start = true;
    let mut out = String::new();
    for c in text.chars() {
        if matches!(c, '\\' | '[' | '<' | '^') || (line_start && matches!(c, '#' | '-' | '>')) {
            out.push('\\');
        }
        if c == '\n' {
            out.push_str("<br>");
        } else {
            out.push(c);
        }
        line_start = c == '\n';
    }
    out
}

fn unescape(mut text: &str) -> String {
    let mut out = String::new();
    while let Some(c) = text.chars().next() {
        text = &text[c.len_utf8()..];
        if c == '\\'
            && let Some(next @ ('\\' | '[' | '<' | '^' | '#' | '-' | '>')) = text.chars().next()
        {
            out.push(next);
            text = &text[next.len_utf8()..];
        } else if c == '<'
            && let Some(rest) = text.strip_prefix("br>")
        {
            out.push('\n');
            text = rest;
        } else {
            out.push(c);
        }
    }
    out
}

fn is_escaped(text: &str, at: usize) -> bool {
    text.as_bytes()[..at]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count()
        % 2
        == 1
}

/// 主题那一行的字：标题（换行写成 `<br>`）加原文编号
fn line_text(t: &Json) -> String {
    let mut s = escape(&tree::title(t).replace("\r\n", "\n"));
    for r in tree::refs(t) {
        s.push_str(&format!(" [{r}]"));
    }
    s
}

fn note_lines(out: &mut String, t: &Json, indent: &str) {
    if let Some(n) = tree::note(t).filter(|n| !n.trim().is_empty()) {
        for l in n.replace("\r\n", "\n").split('\n') {
            if l.is_empty() {
                out.push_str(&format!("{indent}>\n"));
            } else {
                out.push_str(&format!("{indent}> {}\n", escape(l)));
            }
        }
    }
}

fn visible_topics(root: &Json) -> (HashSet<&str>, HashSet<&str>) {
    let mut regular = HashSet::new();
    let mut visible = HashSet::new();
    let mut pending: Vec<_> = std::iter::once(root)
        .chain(kids(root, "detached"))
        .collect();
    while let Some(topic) = pending.pop() {
        regular.insert(id(topic));
        visible.insert(id(topic));
        pending.extend(kids(topic, "attached"));
        visible.extend(tree::summary_topics(topic).into_iter().map(id));
    }
    (regular, visible)
}

fn boundary_shown(
    parent: &Json,
    record: &Json,
    regular: &HashSet<&str>,
    visible: &HashSet<&str>,
) -> bool {
    !id(record).is_empty()
        && if record.get("range").and_then(Json::as_str) == Some("master") {
            visible.contains(id(parent))
        } else {
            regular.contains(id(parent)) && record_range(parent, record).is_some()
        }
}

fn link_shown(record: &Json, visible: &HashSet<&str>) -> bool {
    !id(record).is_empty()
        && ["end1Id", "end2Id"].iter().all(|key| {
            record
                .get(key)
                .and_then(Json::as_str)
                .is_some_and(|id| visible.contains(id))
        })
}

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

/// 一张画布 → Markdown
pub fn render(sheet: &Json) -> String {
    let Some(root) = sheet.get("rootTopic") else {
        return String::new();
    };
    let alias = aliases(&tree::all_ids(sheet));
    let a = |x: &str| alias.get(x).cloned().unwrap_or_else(|| x.to_string());
    let mut out = format!("# {} ^{}\n", line_text(root), a(id(root)));
    note_lines(&mut out, root, "");
    fn list(out: &mut String, t: &Json, depth: usize, a: &dyn Fn(&str) -> String) {
        let pad = "  ".repeat(depth);
        out.push_str(&format!("{pad}- {} ^{}\n", line_text(t), a(id(t))));
        note_lines(out, t, &format!("{pad}  "));
        for k in kids(t, "attached") {
            list(out, k, depth + 1, a);
        }
    }
    if !kids(root, "attached").is_empty() {
        out.push('\n');
    }
    for k in kids(root, "attached") {
        list(&mut out, k, 0, &a);
    }
    if !kids(root, "detached").is_empty() {
        out.push_str("\n## 游离\n");
        for k in kids(root, "detached") {
            list(&mut out, k, 0, &a);
        }
    }
    // 概要、外框：照主题的先后
    let mut topics = Vec::new();
    tree::walk(root, &mut topics);
    let mut sums = String::new();
    let mut bounds = String::new();
    let (regular, visible) = visible_topics(root);
    for t in &topics {
        let span = |record: &Json| -> Option<String> {
            let (x, y) = record_range(t, record)?;
            Some(format!("^{}..^{}", a(x), a(y)))
        };
        if regular.contains(id(t)) {
            for s in entries(t, "summaries") {
                if let (Some(span), Some(topic)) = (span(s), summary_topic(t, s)) {
                    sums.push_str(&format!(
                        "- {span} {} ^{}\n",
                        line_text(topic),
                        a(id(topic))
                    ));
                }
            }
        }
        for b in entries(t, "boundaries")
            .iter()
            .filter(|b| boundary_shown(t, b, &regular, &visible))
        {
            let span = span(b).unwrap_or_else(|| format!("^{}", a(id(t))));
            let title = escape(tree::title(b));
            let title = if title.is_empty() {
                String::new()
            } else {
                format!(" {title}")
            };
            bounds.push_str(&format!("- {span}{title} ^{}\n", a(id(b))));
        }
    }
    let mut rels = String::new();
    for r in entries(sheet, "relationships")
        .iter()
        .filter(|r| link_shown(r, &visible))
    {
        let e = |k: &str| r.get(k).and_then(Json::as_str).map(a).expect("端点已检查");
        let (x, y) = (e("end1Id"), e("end2Id"));
        let title = escape(tree::title(r));
        let title = if title.is_empty() {
            String::new()
        } else {
            format!(" {title}")
        };
        rels.push_str(&format!("- ^{x} -> ^{y}{title} ^{}\n", a(id(r))));
    }
    for (name, body) in [("概要", sums), ("外框", bounds), ("联系线", rels)] {
        if !body.is_empty() {
            out.push_str(&format!("\n## {name}\n{body}"));
        }
    }
    out
}

// ---------- 读回 ----------

#[derive(Default, Debug)]
struct Item {
    alias: Option<String>,
    text: String,
    note: Option<Vec<String>>,
    kids: Vec<usize>,
    line: usize,
}

#[derive(Debug)]
struct Span {
    from: String,
    to: Option<String>,
    text: String,
    alias: Option<String>,
    line: usize,
}

#[derive(Default)]
struct Doc {
    items: Vec<Item>,
    root: Option<usize>,
    detached: Vec<usize>,
    sums: Vec<Span>,
    bounds: Vec<Span>,
    rels: Vec<Span>,
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Tree,
    Detached,
    Sums,
    Bounds,
    Rels,
}

/// 行尾的 ` ^编号`
fn split_alias(s: &str) -> (String, Option<String>) {
    let s = s.trim_end();
    if let Some(at) = s.rfind('^').filter(|&at| !is_escaped(s, at)) {
        let tail = &s[at + 1..];
        let before = &s[..at];
        if !tail.is_empty()
            && !tail.contains(char::is_whitespace)
            && (before.is_empty() || before.ends_with(char::is_whitespace))
        {
            return (before.trim_end().to_string(), Some(tail.to_string()));
        }
    }
    (s.to_string(), None)
}

/// 开头的 `^编号`，交回编号和后面的
fn take_alias(s: &str) -> Option<(String, &str)> {
    let s = s.trim_start().strip_prefix('^')?;
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    let end = s.find("..").map_or(end, |d| d.min(end));
    (end > 0).then(|| (s[..end].to_string(), &s[end..]))
}

fn parse(md: &str) -> Result<Doc, Vec<String>> {
    let mut doc = Doc::default();
    let mut errors = Vec::new();
    let mut section = Section::Tree;
    // （缩进, 第几项）
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut last: Option<usize> = None;
    for (n, raw) in md.lines().enumerate() {
        let line = n + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("## ") {
            let h = h.trim().to_lowercase();
            section = if DETACHED.contains(&h.as_str()) {
                Section::Detached
            } else if SUMMARIES.contains(&h.as_str()) {
                Section::Sums
            } else if BOUNDARIES.contains(&h.as_str()) {
                Section::Bounds
            } else if RELATIONS.contains(&h.as_str()) {
                Section::Rels
            } else {
                errors.push(format!(
                    "第 {line} 行：认不得的一节「{}」，只有「游离」「概要」「外框」「联系线」。",
                    h
                ));
                continue;
            };
            stack.clear();
            last = None;
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("# ") {
            if section != Section::Tree || doc.root.is_some() {
                errors.push(format!(
                    "第 {line} 行：中心主题（`# `）只能有一个，写在最前面。"
                ));
                continue;
            }
            let (text, alias) = split_alias(h);
            doc.items.push(Item {
                alias,
                text: text.trim().to_string(),
                line,
                ..Default::default()
            });
            doc.root = Some(doc.items.len() - 1);
            last = doc.root;
            continue;
        }
        if let Some(rest) = raw.trim_start().strip_prefix('>') {
            let text = unescape(rest.strip_prefix(' ').unwrap_or(rest));
            match last {
                Some(i) if matches!(section, Section::Tree | Section::Detached) => {
                    doc.items[i].note.get_or_insert_with(Vec::new).push(text)
                }
                _ => errors.push(format!("第 {line} 行：备注（`>`）要紧跟在一个主题下面。")),
            }
            continue;
        }
        let item = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| (trimmed == "-").then_some(""));
        let Some(body) = item else {
            errors.push(format!(
                "第 {line} 行：认不得，主题写成「- 字」，备注写成「> 字」。"
            ));
            continue;
        };
        match section {
            Section::Tree | Section::Detached => {
                if section == Section::Tree && doc.root.is_none() {
                    errors.push(format!("第 {line} 行：先写中心主题（`# 字`）。"));
                    continue;
                }
                let indent = raw
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .map(|c| if c == '\t' { 2 } else { 1 })
                    .sum::<usize>();
                while stack.last().is_some_and(|(d, _)| *d >= indent) {
                    stack.pop();
                }
                if stack.len() + 2 > super::MAX_DEPTH {
                    return Err(vec![format!("第 {line} 行：导图主题超过 200 层。")]);
                }
                let (text, alias) = split_alias(body);
                doc.items.push(Item {
                    alias,
                    text: text.trim().to_string(),
                    line,
                    ..Default::default()
                });
                let me = doc.items.len() - 1;
                match stack.last() {
                    Some((_, p)) => doc.items[*p].kids.push(me),
                    None if section == Section::Tree => {
                        let r = doc.root.expect("上面查过");
                        doc.items[r].kids.push(me);
                    }
                    None => doc.detached.push(me),
                }
                stack.push((indent, me));
                last = Some(me);
            }
            Section::Sums | Section::Bounds | Section::Rels => {
                let Some((from, rest)) = take_alias(body) else {
                    errors.push(format!("第 {line} 行：要以 `^编号` 开头。"));
                    continue;
                };
                let (to, rest) = if section == Section::Rels {
                    match rest.trim_start().strip_prefix("->").and_then(take_alias) {
                        Some((to, rest)) => (Some(to), rest),
                        None => {
                            errors.push(format!("第 {line} 行：联系线写成「- ^甲 -> ^乙 字」。"));
                            continue;
                        }
                    }
                } else if let Some(r) = rest.strip_prefix("..") {
                    match take_alias(r) {
                        Some((to, rest)) => (Some(to), rest),
                        None => {
                            errors.push(format!("第 {line} 行：范围写成「^甲..^乙」。"));
                            continue;
                        }
                    }
                } else if section == Section::Sums {
                    errors.push(format!("第 {line} 行：概要写成「- ^甲..^乙 字」。"));
                    continue;
                } else {
                    (None, rest)
                };
                let (text, alias) = split_alias(rest.trim());
                let span = Span {
                    from,
                    to,
                    text: text.trim().to_string(),
                    alias,
                    line,
                };
                match section {
                    Section::Sums => doc.sums.push(span),
                    Section::Bounds => doc.bounds.push(span),
                    _ => doc.rels.push(span),
                }
            }
        }
    }
    if doc.root.is_none() && errors.is_empty() {
        errors.push("没有中心主题（`# 字`）。".into());
    }
    if errors.is_empty() {
        Ok(doc)
    } else {
        Err(errors)
    }
}

/// 一行的字 → 标题和原文编号（行尾的 `[P12]` `[W3]`）
fn split_refs(text: &str) -> (String, Vec<String>) {
    let mut s = text.trim_end();
    let mut refs = Vec::new();
    while let Some(open) = s.rfind('[').filter(|&i| !is_escaped(s, i)) {
        let tail = &s[open..];
        let Some(inner) = tail.strip_prefix('[').and_then(|t| t.strip_suffix(']')) else {
            break;
        };
        if !tree::is_ref(inner) {
            break;
        }
        refs.insert(0, inner.to_string());
        s = s[..open].trim_end();
    }
    (unescape(s), refs)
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
