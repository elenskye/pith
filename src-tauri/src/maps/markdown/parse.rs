//! Markdown 的语法、短编号和原文编号解析。

use crate::maps::tree;

const DETACHED: [&str; 2] = ["游离", "detached"];
const SUMMARIES: [&str; 2] = ["概要", "summaries"];
const BOUNDARIES: [&str; 2] = ["外框", "boundaries"];
const RELATIONS: [&str; 2] = ["联系线", "relationships"];

pub(super) fn unescape(mut text: &str) -> String {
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


#[derive(Default, Debug)]
pub(super) struct Item {
    pub(super) alias: Option<String>,
    pub(super) text: String,
    pub(super) note: Option<Vec<String>>,
    pub(super) kids: Vec<usize>,
    pub(super) line: usize,
}

#[derive(Debug)]
pub(super) struct Span {
    pub(super) from: String,
    pub(super) to: Option<String>,
    pub(super) text: String,
    pub(super) alias: Option<String>,
    pub(super) line: usize,
}

#[derive(Default)]
pub(super) struct Doc {
    pub(super) items: Vec<Item>,
    pub(super) root: Option<usize>,
    pub(super) detached: Vec<usize>,
    pub(super) sums: Vec<Span>,
    pub(super) bounds: Vec<Span>,
    pub(super) rels: Vec<Span>,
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
pub(super) fn split_alias(s: &str) -> (String, Option<String>) {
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
pub(super) fn take_alias(s: &str) -> Option<(String, &str)> {
    let s = s.trim_start().strip_prefix('^')?;
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    let end = s.find("..").map_or(end, |d| d.min(end));
    (end > 0).then(|| (s[..end].to_string(), &s[end..]))
}

pub(super) fn parse(md: &str) -> Result<Doc, Vec<String>> {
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
                if stack.len() + 2 > crate::maps::MAX_DEPTH {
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
pub(super) fn split_refs(text: &str) -> (String, Vec<String>) {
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
