//! 导出成别的软件认得的大纲（3.2.0 第 7 期）：Markdown、OPML、FreeMind 的 `.mm`。只导一张画布。
//!
//! 这三种只装得下树：主题的字（带挂的原文编号）、备注、链接、标签、标记（问号、星这几种常见的），游离主题接在后面；
//! 概要、外框、联系线、样式、图片装不下，不写。

use serde_json::Value;

/// 主题的字（几行连成一行），后面接挂的原文编号 [P12]（`pith.refs`，3.2.0 第 8 期）
fn title(t: &Value) -> String {
    let s = t.get("title").and_then(Value::as_str).unwrap_or_default();
    let mut out = s
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    for r in t.pointer("/pith/refs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|r| is_ref(r)) {
        out.push_str(&format!(" [{r}]"));
    }
    out
}

fn note(t: &Value) -> Option<String> {
    t.pointer("/notes/plain/content")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn href(t: &Value) -> Option<&str> {
    t.get("href").and_then(Value::as_str).filter(|h| {
        h.starts_with("http://") || h.starts_with("https://") || h.starts_with("mailto:")
    })
}

fn labels(t: &Value) -> Vec<&str> {
    t.get("labels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

fn markers(t: &Value) -> Vec<&str> {
    t.get("markers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| m.get("markerId").and_then(Value::as_str))
        .collect()
}

fn group<'a>(t: &'a Value, kind: &str) -> &'a [Value] {
    t.pointer(&format!("/children/{kind}"))
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

// ---- Markdown ----

fn md_line(t: &Value) -> String {
    let mut s = String::new();
    for m in markers(t) {
        match m {
            "symbol-question" => s.push_str("？ "),
            m if m.starts_with("star") => s.push_str("★ "),
            _ => {}
        }
    }
    let text = title(t).replace('[', "\\[").replace(']', "\\]");
    // 原文编号 [P12] 留原样（别家认得这个写法）
    let text = restore_refs(&text);
    match href(t) {
        Some(h) => s.push_str(&format!("[{text}]({h})")),
        None => s.push_str(&text),
    }
    for l in labels(t) {
        s.push_str(&format!(" `{l}`"));
    }
    s
}

/// `\[P12\]` 这类原文编号不转义
fn restore_refs(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("\\[") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find("\\]") {
            Some(j) if is_ref(&after[..j]) => {
                out.push('[');
                out.push_str(&after[..j]);
                out.push(']');
                rest = &after[j + 2..];
            }
            _ => {
                out.push_str("\\[");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

use super::tree::is_ref;

fn md_note(out: &mut String, t: &Value, indent: &str) {
    if let Some(n) = note(t) {
        for l in n.lines() {
            out.push_str(&format!("{indent}> {l}\n"));
        }
    }
}

fn md_list(out: &mut String, t: &Value, depth: usize) {
    let indent = "  ".repeat(depth);
    out.push_str(&format!("{indent}- {}\n", md_line(t)));
    md_note(out, t, &format!("{indent}  "));
    for k in group(t, "attached") {
        md_list(out, k, depth + 1);
    }
}

fn md_section(out: &mut String, t: &Value, hashes: &str) {
    out.push_str(&format!("{hashes} {}\n\n", md_line(t)));
    if note(t).is_some() {
        md_note(out, t, "");
        out.push('\n');
    }
    let kids = group(t, "attached");
    if hashes == "#" {
        for k in kids {
            md_section(out, k, "##");
        }
    } else if !kids.is_empty() {
        for k in kids {
            md_list(out, k, 0);
        }
        out.push('\n');
    }
}

pub fn markdown(sheet: &Value) -> String {
    let mut out = String::new();
    if let Some(root) = sheet.get("rootTopic") {
        md_section(&mut out, root, "#");
        for d in group(root, "detached") {
            md_section(&mut out, d, "##");
        }
    }
    out.trim_end().to_string() + "\n"
}

// ---- OPML ----

fn esc(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            '\n' => "&#10;".into(),
            c if (c as u32) < 0x20 && c != '\t' => String::new(),
            c => c.to_string(),
        })
        .collect()
}

fn opml_node(out: &mut String, t: &Value, depth: usize) {
    let pad = "  ".repeat(depth + 2);
    let mut attrs = format!("text=\"{}\"", esc(&title(t)));
    if let Some(n) = note(t) {
        attrs.push_str(&format!(" _note=\"{}\"", esc(&n)));
    }
    if let Some(h) = href(t) {
        attrs.push_str(&format!(" url=\"{}\"", esc(h)));
    }
    let ms = markers(t);
    if !ms.is_empty() {
        attrs.push_str(&format!(" _markers=\"{}\"", esc(&ms.join(" "))));
    }
    let kids = group(t, "attached");
    if kids.is_empty() {
        out.push_str(&format!("{pad}<outline {attrs}/>\n"));
    } else {
        out.push_str(&format!("{pad}<outline {attrs}>\n"));
        for k in kids {
            opml_node(out, k, depth + 1);
        }
        out.push_str(&format!("{pad}</outline>\n"));
    }
}

pub fn opml(sheet: &Value, name: &str) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head>\n    <title>{}</title>\n  </head>\n  <body>\n",
        esc(name)
    );
    if let Some(root) = sheet.get("rootTopic") {
        opml_node(&mut out, root, 0);
        for d in group(root, "detached") {
            opml_node(&mut out, d, 0);
        }
    }
    out.push_str("  </body>\n</opml>\n");
    out
}

// ---- FreeMind .mm ----

fn mm_icon(marker: &str) -> Option<&'static str> {
    Some(match marker {
        "symbol-question" => "help",
        m if m.starts_with("star") => "bookmark",
        m if m.starts_with("flag") => "flag",
        "symbol-lightning" => "idea",
        "symbol-exclam" => "messagebox_warning",
        m if m.starts_with("task-done") => "button_ok",
        _ => return None,
    })
}

fn mm_node(out: &mut String, t: &Value, depth: usize, side: Option<&str>) {
    let pad = "  ".repeat(depth + 1);
    let mut attrs = format!("TEXT=\"{}\"", esc(&title(t)));
    if let Some(id) = t.get("id").and_then(Value::as_str) {
        attrs.push_str(&format!(" ID=\"ID_{}\"", esc(id)));
    }
    if let Some(side) = side {
        attrs.push_str(&format!(" POSITION=\"{side}\""));
    }
    if t.get("branch").and_then(Value::as_str) == Some("folded") {
        attrs.push_str(" FOLDED=\"true\"");
    }
    if let Some(h) = href(t) {
        attrs.push_str(&format!(" LINK=\"{}\"", esc(h)));
    }
    out.push_str(&format!("{pad}<node {attrs}>\n"));
    for icon in markers(t).into_iter().filter_map(mm_icon) {
        out.push_str(&format!("{pad}  <icon BUILTIN=\"{icon}\"/>\n"));
    }
    if let Some(n) = note(t) {
        let body: String = n.lines().map(|l| format!("<p>{}</p>", esc(l))).collect();
        out.push_str(&format!("{pad}  <richcontent TYPE=\"NOTE\"><html><head/><body>{body}</body></html></richcontent>\n"));
    }
    for k in group(t, "attached") {
        mm_node(out, k, depth + 1, None);
    }
    out.push_str(&format!("{pad}</node>\n"));
}

pub fn mm(sheet: &Value) -> String {
    let mut out = String::from("<map version=\"1.0.1\">\n");
    if let Some(root) = sheet.get("rootTopic") {
        // 只有中心主题的一级分支要写左右；逻辑图向左的整棵放左边
        let left = root
            .get("structureClass")
            .and_then(Value::as_str)
            .is_some_and(|s| s.ends_with(".left"));
        let pad = "  ";
        let mut attrs = format!("TEXT=\"{}\"", esc(&title(root)));
        if let Some(id) = root.get("id").and_then(Value::as_str) {
            attrs.push_str(&format!(" ID=\"ID_{}\"", esc(id)));
        }
        out.push_str(&format!("{pad}<node {attrs}>\n"));
        if let Some(n) = note(root) {
            out.push_str(&format!("{pad}  <richcontent TYPE=\"NOTE\"><html><head/><body>{}</body></html></richcontent>\n", n.lines().map(|l| format!("<p>{}</p>", esc(l))).collect::<String>()));
        }
        for k in group(root, "attached")
            .iter()
            .chain(group(root, "detached"))
        {
            mm_node(&mut out, k, 1, Some(if left { "left" } else { "right" }));
        }
        out.push_str(&format!("{pad}</node>\n"));
    }
    out.push_str("</map>\n");
    out
}
