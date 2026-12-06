//! `@` 引用以前的对话、调查报告（2.0.0 第 11 期，`decisions/0047`「对话里借的四件」、`0061` 第 11 期）。
//!
//! - 站主在输入框里 `@` 点名的，存在这一句的 body 里（`refs`），发给模型的那一份开头写明引用了哪几段、uid 是什么。
//! - 模型用 `conversation_read(uid)` 读：只认这段对话（看着的这一支）上站主点名过的，别的一概读不了，不是翻全部历史的口子。
//! - 读到的：站主说过的话、最后的回答（编号是原来的 `[P123]`，这段对话里照样能引）、交付卡，加那段对话的证据账；
//!   调查报告（`report`；旧的点名记的是迁过来的那次调查的 uid，`report::legacy::resolve`）：种进过知识库的给带编号的块，
//!   没种的给报告全文。只读，项目的对话点名别的项目的也只读。

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{evidence, store};

/// 点名的一段
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ref {
    /// `chat`：一段对话（对话的 uid）；`research`：一份调查报告（报告的 uid，旧的是迁过来的那次调查的 uid）
    pub kind: String,
    pub uid: String,
    pub title: String,
}

/// 读到的最多几个字（太长截尾，说明截了）
pub const MAX_CHARS: usize = 24_000;
/// 一张交付卡的正文最多几个字
const CARD_CHARS: usize = 3_000;

/// 认得的几种；空的、重复的去掉
pub fn clean(refs: &[Ref]) -> Vec<Ref> {
    let mut out: Vec<Ref> = Vec::new();
    for r in refs {
        let uid = r.uid.trim();
        if uid.is_empty() || !["chat", "research"].contains(&r.kind.as_str()) || out.iter().any(|x| x.uid == uid) {
            continue;
        }
        out.push(Ref { kind: r.kind.clone(), uid: uid.into(), title: r.title.trim().chars().take(60).collect() });
    }
    out
}

/// 发给模型的那一份开头加的一句
pub fn note(refs: &[Ref]) -> Option<String> {
    (!refs.is_empty()).then(|| {
        let list = refs.iter().map(|r| format!("{}「{}」（uid: {}）", if r.kind == "chat" { "对话" } else { "调查报告" }, r.title, r.uid)).collect::<Vec<_>>().join("、");
        format!("（站主在这一句里引用了以前的：{list}。要用到就用 conversation_read 读。）")
    })
}

/// 这段对话（看着的这一支）上站主点名过的
pub fn named(conv: &store::Conversation) -> Vec<Ref> {
    let all: Vec<Ref> = conv.messages.iter().filter(|m| m.author == "you").filter_map(|m| m.body.get("refs")).filter_map(|r| serde_json::from_value::<Vec<Ref>>(r.clone()).ok()).flatten().collect();
    clean(&all)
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
    let text = match r.kind.as_str() {
        "chat" => read_chat(c, &r)?,
        _ => read_research(c, &r)?,
    };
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
    if let Some(last) = conv.messages.iter().rev().find(|m| m.author != "you" && m.author != super::tasks::AUTHOR && !super::guest::is_guest(&m.body)) {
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

fn read_research(c: &Connection, r: &Ref) -> Result<String, String> {
    let gone = || format!("「{}」这份报告不在了。", r.title);
    let uid = crate::report::legacy::resolve(c, &r.uid)?.ok_or_else(gone)?;
    // 种进过知识库的：给带编号的块（这段对话里照样能引）
    let material: Option<i64> = c.query_row("SELECT id FROM kb_materials WHERE source_kind = ?1 AND source_ref = ?2", [crate::report::SOURCE, uid.as_str()], |x| x.get(0)).ok();
    if let Some(id) = material {
        let mut st = c.prepare("SELECT id, text FROM passages WHERE material_id = ?1 ORDER BY seq").map_err(crate::common::err)?;
        let rows: Vec<(i64, String)> = st.query_map([id], |x| Ok((x.get(0)?, x.get(1)?))).map_err(crate::common::err)?.filter_map(Result::ok).collect();
        if !rows.is_empty() {
            let body = rows.iter().map(|(p, t)| format!("[P{p}] {}", crate::kb::cite::defang(t.trim()))).collect::<Vec<_>>().join("\n\n");
            return Ok(format!("# 调查报告「{}」（种进了知识库，段前是编号）\n\n{body}", r.title));
        }
    }
    let doc = crate::report::store::version(c, &uid, None).map_err(|_| gone())?.doc;
    Ok(format!("# 调查报告「{}」\n\n{}", r.title, crate::kb::cite::defang(&crate::report::render::markdown_raw(&doc, false))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_from_another_conversation_are_dropped_but_brackets_stay() {
        assert_eq!(strip_numbers("分工[1]受市场[2, 3]限制[注]，见[4–6]。"), "分工受市场限制[注]，见。");
    }
}
