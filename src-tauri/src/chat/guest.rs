//! 请别的角色说一条（2.0.0 第 12 期，`decisions/0061` 第 12 期、`0065`）。
//!
//! - 模型用 `ask_role(role, question)` 请：角色按名字（或 uid）从库里找，这一回在答的那个请不了自己。
//! - 被请的看这段对话（看着的这一支：站主说的、各角色最后答的，写成文字，不带工具结果），用自己的提示词和预设答一条；
//!   工具和子代理「读」的一样（只读、不花钱），没有 `ask_role`、`delegate`（`harness::tools::guest`）。
//! - 它答的存成它自己的一条消息（body 的 `guest: true`、`askedBy`），排在这一回的回答前面；
//!   给下一回的模型看的对话里跳过它（请它的那一回的 `transcript` 里已经有它的原话）。花的钱记在请它的那一回上。

use rusqlite::Connection;
use serde_json::{Value, json};

use super::store::{self, Conversation, Role};
use crate::harness::GuestReply;
use crate::kb::cite::{self, Cite};

/// 给被请的看的对话最多几个字（从后往前留）
pub const CONTEXT_CHARS: usize = 30_000;

/// 找角色：名字（不分大小写）或 uid；`me` 是这一回在答的
pub fn find(c: &Connection, wanted: &str, me: &str) -> Result<Role, String> {
    let wanted = wanted.trim().trim_matches(|ch| ch == '「' || ch == '」' || ch == '@');
    let roles = store::roles_list(c)?;
    let hit = roles.iter().find(|r| r.uid == wanted).or_else(|| roles.iter().find(|r| r.name.trim().eq_ignore_ascii_case(wanted)));
    match hit {
        Some(r) if r.uid == me => Err(format!("「{}」就是你自己，请别的角色。", r.name)),
        Some(r) => Ok(r.clone()),
        None => {
            let names: Vec<&str> = roles.iter().filter(|r| r.uid != me).map(|r| r.name.as_str()).collect();
            Err(format!("没有叫「{wanted}」的角色。能请的：{}。", names.join("、")))
        }
    }
}

/// 这一回在答的角色：`@` 点名的（`author`），没点名的是对话的主角色；删了的照 Picky（`store::main_role`）。
/// 能请的名单、请人时排除的、被请的看到的「谁请的」都认它
pub fn asker(c: &Connection, conv_role: &str, author: &str) -> Result<Role, String> {
    store::main_role(c, if author.is_empty() { conv_role } else { author })
}

/// 消息作者的名字：库里没有的（删了的自建角色）不冒充别人
pub const GONE: &str = "（已删的角色）";

/// 是请来说一条的那种消息
pub fn is_guest(body: &Value) -> bool {
    body.get("guest").and_then(Value::as_bool).unwrap_or(false)
}

/// 这段对话到现在，写成给被请的看的文字：站主说的原话、各角色最后答的（编号照原来的 `[P123]`）
pub fn context(c: &Connection, conv: &Conversation) -> Result<String, String> {
    let roles = store::roles_list(c)?;
    let name_of = |uid: &str| roles.iter().find(|r| r.uid == uid).map(|r| r.name.clone()).unwrap_or_else(|| GONE.into());
    let mut parts: Vec<String> = Vec::new();
    if let Some(s) = conv.summaries.last() {
        parts.push(format!("## 较早的对话（摘要）\n{}", s.block.trim()));
    }
    let from = conv.summaries.last().and_then(|s| conv.messages.iter().position(|m| m.id == s.upto_id)).map(|i| i + 1).unwrap_or(0);
    for m in &conv.messages[from..] {
        if m.author == "you" {
            let t = m.body.get("text").and_then(Value::as_str).unwrap_or("").trim();
            if !t.is_empty() {
                parts.push(format!("## 站主\n{t}"));
            }
            continue;
        }
        // 后台的活交回的（2.0.0 第 13 期）
        if m.author == super::tasks::AUTHOR {
            parts.push(format!("## 后台的活\n{}", super::tasks::history_text(&m.body)));
            continue;
        }
        let said = if is_guest(&m.body) { m.body.get("said").and_then(Value::as_str).map(str::to_string).unwrap_or_default() } else { super::refs::answer_of(&m.body) };
        if !said.trim().is_empty() {
            let who = if is_guest(&m.body) { format!("{}（被请来说的）", name_of(&m.author)) } else { name_of(&m.author) };
            parts.push(format!("## {who}\n{}", said.trim()));
        }
    }
    let all = format!("# 这段对话「{}」到现在\n\n{}", conv.title, parts.join("\n\n"));
    let n = all.chars().count();
    Ok(if n > CONTEXT_CHARS { format!("（前面太长，只留后面的。）\n…{}", all.chars().skip(n - CONTEXT_CHARS).collect::<String>()) } else { all })
}

/// 存下的那一条：段落（编号换成这段对话连着编的 [n]）、页边注、步骤；`said` 是原话（编号还是 `[P123]`，给下一个被请的看）；
/// `transcript` 让证据账记得到它读过的。花的钱算在请它的那一回上，这里不记
pub fn body(g: &GuestReply, asked_by: &str, cites: &[Cite]) -> Value {
    let text = cite::number_cites(&g.text, cites);
    json!({
        "guest": true,
        "askedBy": asked_by,
        "steps": g.steps,
        "paragraphs": super::run::paragraphs(&text),
        "cites": cites,
        "model": g.model,
        "ending": g.ending,
        "said": g.text,
        "transcript": g.turns,
    })
}

/// 存下这一回请来的几条（照请的先后），接在站主那句后面、这一回的回答前面。号照这一支的表接着编（2.0.3）
pub fn save(c: &Connection, conv: &str, asked_by: &str, guests: &[GuestReply], turn: &mut super::numbers::Turn, now: &str) -> Result<(), String> {
    for g in guests {
        let cites = turn.cites(c, &g.text)?;
        store::add_message(c, conv, &g.role, &body(g, asked_by, &cites), now)?;
    }
    Ok(())
}
