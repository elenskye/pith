//! `@` 引用以前的对话。
//!
//! - 站主在输入框里 `@` 点名的，存在这一句的 body 里（`refs`），发给模型的那一份开头写明引用了哪几段、uid 是什么。
//! - 模型用 `conversation_read(uid)` 读：只认这段对话（看着的这一支）上站主点名过的，别的一概读不了，不是翻全部历史的口子。
//! - 读到的：站主说过的话、最后的回答（编号是原来的 `[P123]`，这段对话里照样能引）、以前的交付卡，加那段对话的证据账。
//!   只读，项目的对话点名别的项目的也只读。

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{evidence, store};

/// 点名的对话或附件
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ref {
    /// `chat`：以前的对话；`file`：附件（ATT-n）
    pub kind: String,
    pub uid: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<crate::gateway::images::Image>,
}

/// 读到的最多几个字（太长截尾，说明截了）
pub const MAX_CHARS: usize = 24_000;
/// 一张交付卡的正文最多几个字（3.2.0 起不再出交付卡，以前的照样读得到）
const CARD_CHARS: usize = 3_000;

/// 空的、重复的引用去掉
pub fn clean(refs: &[Ref]) -> Vec<Ref> {
    let mut out: Vec<Ref> = Vec::new();
    for r in refs {
        if r.kind == "file" {
            match out.iter_mut().find(|x| x.kind == "file" && x.path == r.path) {
                // 同一份又拖了一次：编号照第一次的，图用后来存的那张
                Some(x) if r.image.is_some() => x.image = r.image.clone(),
                Some(_) => {}
                None if r.path.is_some() => out.push(r.clone()),
                None => {}
            }
            continue;
        }
        let uid = r.uid.trim();
        if uid.is_empty() || r.kind != "chat" || out.iter().any(|x| x.kind == "chat" && x.uid == uid) {
            continue;
        }
        out.push(Ref { kind: r.kind.clone(), uid: uid.into(), title: r.title.trim().chars().take(60).collect(), path: None, image: None });
    }
    out
}

/// 发给模型的那一份开头加的一句
pub fn note(refs: &[Ref]) -> Option<String> {
    refs.iter().any(|r| r.kind == "chat").then(|| {
        let list = refs.iter().filter(|r| r.kind == "chat").map(|r| format!("对话「{}」（uid: {}）", r.title, r.uid)).collect::<Vec<_>>().join("、");
        format!("（站主在这一句里引用了以前的：{list}。要用到就用 conversation_read 读。）")
    })
}

/// 这段对话（看着的这一支）上站主点名过的
pub fn named(conv: &store::Conversation) -> Vec<Ref> {
    clean(&conv.messages.iter().flat_map(of_message).filter(|r| r.kind == "chat").collect::<Vec<_>>())
}

pub fn of_message(m: &store::Message) -> Vec<Ref> {
    if m.author != "you" { return Vec::new(); }
    m.body.get("refs").and_then(|r| serde_json::from_value(r.clone()).ok()).unwrap_or_default()
}

pub fn attachments(ms: &[store::Message]) -> Vec<Ref> {
    clean(&ms.iter().flat_map(of_message).filter(|r| r.kind == "file").collect::<Vec<_>>())
}

pub fn numbered(conv: &store::Conversation, refs: &[Ref]) -> Vec<Ref> {
    let mut old = attachments(&conv.messages);
    let mut refs = clean(refs);
    for r in refs.iter_mut().filter(|r| r.kind == "file") {
        if r.uid.is_empty() {
            r.uid = old.iter().find(|a| a.path == r.path).map(|a| a.uid.clone()).unwrap_or_else(|| format!("ATT-{}", old.len() + 1));
        }
        if let Some(image) = &mut r.image {
            image.label = format!("附件 {}「{}」", r.uid, r.title);
        }
        if !old.iter().any(|a| a.path == r.path) { old.push(r.clone()); }
    }
    refs
}

/// 读一段：先看是不是点名过的
pub fn read(c: &Connection, conv: &store::Conversation, uid: &str) -> Result<(String, String), String> {
    let uid = uid.trim();
    let Some(r) = named(conv).into_iter().find(|r| r.uid == uid) else {
        return Err("只能读站主在这段对话里用 @ 点名的。这一段没有点名，读不了；要用就请站主 @ 它。".into());
    };
    if r.uid == conv.uid {
        return Err("这就是现在这段对话。".into());
    }
    let text = read_chat(c, &r)?;
    let text = if text.chars().count() > MAX_CHARS { format!("{}\n\n（后面太长，截掉了。）", text.chars().take(MAX_CHARS).collect::<String>()) } else { text };
    Ok((r.title, text))
}

fn read_chat(c: &Connection, r: &Ref) -> Result<String, String> {
    let conv = store::get(c, &r.uid).map_err(|_| format!("「{}」这段对话已经删了。", r.title))?;
    let mut out = format!("# 以前的对话「{}」\n（{} 开始，{} 最后一次）\n", conv.title, &conv.created_at[..conv.created_at.len().min(10)], &conv.updated_at[..conv.updated_at.len().min(10)]);
    let said: Vec<&str> = conv.messages.iter().filter(|m| m.author == "you").filter_map(|m| m.body.get("text").and_then(Value::as_str)).map(str::trim).filter(|t| !t.is_empty()).collect();
    if !said.is_empty() {
        out.push_str("\n## 站主说过的\n");
        for (i, t) in said.iter().enumerate() {
            out.push_str(&format!("{}. {t}\n", i + 1));
        }
    }
    if let Some(last) = conv.messages.iter().rev().find(|m| m.author != "you") {
        let answer = answer_of(&last.body);
        if !answer.trim().is_empty() {
            out.push_str(&format!("\n## 最后的回答\n{}\n", answer.trim()));
        }
    }
    let cards: Vec<String> = conv
        .messages
        .iter()
        .filter_map(|m| m.body.get("delivery"))
        .filter(|d| d.is_object())
        .map(|d| {
            let s = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
            let body: String = s("body").chars().take(CARD_CHARS).collect();
            format!("### {}\n{}\n{}", s("title"), s("desc"), body).trim().to_string()
        })
        .collect();
    if !cards.is_empty() {
        out.push_str("\n## 交付卡\n");
        out.push_str(&cards.join("\n\n"));
        out.push('\n');
    }
    // 和上面站主说的、最后的回答一样只看那段对话看着的那一支（重答丢掉的那一支读的不算）
    let ledger = evidence::on_branch(c, &r.uid, &evidence::app_reads)?;
    if !ledger.is_empty() {
        out.push_str("\n## 那段对话读过的原文（证据账；编号照样能引）\n");
        out.push_str(&evidence::ledger_text(c, &ledger)?);
    }
    Ok(out)
}

/// 回答的原文：从存下的对话里取模型最后写的（编号还是 `[P123]`）；技能流程留下的没有，用段落（编号已换成 [n]，去掉）
pub(super) fn answer_of(body: &Value) -> String {
    let turns = evidence::turns_of(body);
    if !turns.is_empty() {
        let toolbox = crate::harness::tools::Toolbox::for_chat(false);
        let text = crate::harness::answer_text(&turns, &toolbox);
        if !text.trim().is_empty() {
            return text;
        }
    }
    let paras = body.get("paragraphs").and_then(Value::as_array).map(|ps| ps.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n")).unwrap_or_default();
    strip_numbers(&paras)
}

/// 换好的 `[3]` 在别的对话里没意义：去掉
fn strip_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('[') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        match tail.find(']') {
            Some(j) if j > 1 && tail[1..j].chars().all(|ch| ch.is_ascii_digit() || ch == ',' || ch == ' ' || ch == '–' || ch == '-') => rest = &tail[j + 1..],
            _ => {
                out.push('[');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_from_another_conversation_are_dropped_but_brackets_stay() {
        assert_eq!(strip_numbers("分工[1]受市场[2, 3]限制[注]，见[4–6]。"), "分工受市场限制[注]，见。");
    }
}
