//! 导图画布转为 Markdown，并判断哪些记录能在 Markdown 中表示。

use std::collections::HashSet;

use crate::maps::ojson::Json;
use crate::maps::tree::{self, aliases, entries, id, kids, record_range, summary_topic};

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


/// 主题那一行的字：标题（换行写成 `<br>`）加原文编号
pub(super) fn line_text(t: &Json) -> String {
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

pub(super) fn visible_topics(root: &Json) -> (HashSet<&str>, HashSet<&str>) {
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

pub(super) fn boundary_shown(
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

pub(super) fn link_shown(record: &Json, visible: &HashSet<&str>) -> bool {
    !id(record).is_empty()
        && ["end1Id", "end2Id"].iter().all(|key| {
            record
                .get(key)
                .and_then(Json::as_str)
                .is_some_and(|id| visible.contains(id))
        })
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
