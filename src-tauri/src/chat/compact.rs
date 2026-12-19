//! 上下文压缩。
//!
//! - 发之前估这一回的输入（和发请求、记账同一个估法：`Request::input_estimate`），到窗口的 [`THRESHOLD`] 先压。
//! - 压：较早的回合换成一块交接摘要（这一支上从头盖到某一条，留最后几回完整）。块里：模型写的摘要（目标、定了什么、
//!   查到什么、还没做的），加上**原样留着的**：站主的原话、ASK 的回答、证据账（这几样程序直接从存下的消息里抄，不经模型）。
//! - 摘要里的编号程序核一遍：账上没有的去掉（`cite::retain`）。
//! - 原消息一条不动；摘要存进 `chat_summaries`，界面在盖到的那一条后面画一条细线。给模型看的对话由 `run::history` 拼。
//! - 摘要用这段对话的模型写，钱记在这段对话上（用途 `compact`）。

use std::sync::atomic::AtomicBool;

use serde::Serialize;
use serde_json::{Value, json};

use super::evidence::{self, Reads};
use super::store::{self, Conversation, SummaryMark};
use crate::gateway::meter::{self, Meter, Use};
use crate::gateway::{Message, Model, Part, Request, Role, SystemBlock, ToolSpec};
use crate::harness::ask::Asked;
use crate::harness::prompt::COMPACT_MARK;
use crate::kb::cite::{self, Handle};

/// 到窗口的多少先压
pub const THRESHOLD: f64 = 0.8;
/// 自动压时留最后几句站主的话往后的（上一回整个留着，加上这一问）
pub const KEEP: usize = 2;
/// 摘要最多写多长（输出上限）
const SUMMARY_MAX_OUTPUT: u32 = 4000;
/// 写摘要时，较早的回合整理成文字最多占窗口的几成（工具结果截短）
const RENDER_SHARE: f64 = 0.5;
/// 一个工具结果最多抄几个字给写摘要的模型
const RESULT_CHARS: usize = 600;


fn instructions() -> String {
    format!(
        "{COMPACT_MARK}，给接着做这件事的你自己看。只写下面四节，每节几条，短句：\n\
         ## 目标\n站主要做成什么。\n\
         ## 定了什么\n站主拍板的、你们说定的做法和口径。\n\
         ## 查到什么\n要紧的发现，每条带原来的编号（[P123]、[W45]，只写对话里出现过的，一个都不许编）。\n\
         ## 还没做的\n说了要做、还没做完的（有任务清单的，照它没做完的几项写）。\n\
         不写客套，不复述站主的原话（程序会另外原样附上），不写这四节以外的东西。"
    )
}

/// 这一回的输入估多少（和发请求时同一个估法）
pub fn estimate(system: &[SystemBlock], tools: &[ToolSpec], messages: &[Message]) -> u64 {
    Request { system: system.to_vec(), tools: tools.to_vec(), messages: messages.to_vec(), max_output_tokens: 0, effort: None, no_tools: false, cache_key: None, json_schema: None }.input_estimate()
}

/// 只算消息（压之前、之后这段对话多大）
pub fn estimate_messages(messages: &[Message]) -> u64 {
    estimate(&[], &[], messages)
}

pub fn over(total: u64, window: u64) -> bool {
    window > 0 && total as f64 >= window as f64 * THRESHOLD
}

/// 压过以后，对话要再涨窗口的这么多才再自动压（2.0.0 第 13 期：防止一回压一次）
pub const REGROW: f64 = 0.15;

/// 这一回要不要自动压：输入到门槛（`total`），并且没压过，或者对话（`chat`，只算消息）比上次压完（`last_after`）又涨了窗口的
/// [`REGROW`]。压完仍在门槛上（最近几回本身就大）：不一回压一次，等它再长一截
pub fn due(total: u64, chat: u64, window: u64, last_after: Option<u64>) -> bool {
    over(total, window) && last_after.is_none_or(|a| chat as f64 >= a as f64 + window as f64 * REGROW)
}

/// 小环点开看到的：窗口多大、各块多少（都是估的，同一个估法）
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Measure {
    pub window: u64,
    pub system: u64,
    pub tools: u64,
    /// 压缩摘要那一块
    pub summary: u64,
    /// 其余的对话
    pub chat: u64,
    /// 合起来
    pub used: u64,
    /// 到这个比例会自动压
    pub threshold: f64,
    /// 现在能不能压（有可以盖的回合）
    pub can_compact: bool,
}

/// 回答存下时记下的那一回的输入（窗口、系统提示、工具、模型看不看得了图），body 的 `context`
pub fn context_note(window: u64, system: u64, tools: u64, vision: bool) -> Value {
    json!({ "window": window, "system": system, "tools": tools, "vision": vision })
}

/// 这一支真要发出去的对话（页图照 `run::sendable` 去掉）：小环、压缩前后、自动压的判断都按它估
pub fn sendable_history(conv: &Conversation, vision: bool) -> Vec<Message> {
    super::run::sendable(&super::run::history(conv), vision)
}

/// 这段对话现在多大：系统提示和工具照最后一回记下的，对话照现在这一支（有摘要的话换成摘要）。
/// 页图照真发的算（旧的记录没写看不看得了图：当看得了）
#[cfg(test)]
pub fn measure(conv: &Conversation) -> Option<Measure> {
    let ctx = last_context(conv)?;
    let n = |k: &str| ctx.get(k).and_then(Value::as_u64).unwrap_or(0);
    Some(measure_with(Some(conv), Fixed { window: n("window"), vision: ctx.get("vision").and_then(Value::as_bool).unwrap_or(true), system: n("system"), tools: n("tools") }))
}

/// 最近一回回答存下的小环（窗口、系统、工具、看不看得了图）
fn last_context(conv: &Conversation) -> Option<&Value> {
    conv.messages.iter().rev().filter(|m| m.author != "you").find_map(|m| m.body.get("context").filter(|c| c.get("window").is_some()))
}

/// 最近一回存下的系统提示、工具各多大（没答过是 None）
pub fn stored_fixed(conv: &Conversation) -> Option<(u64, u64)> {
    let ctx = last_context(conv)?;
    let n = |k: &str| ctx.get(k).and_then(Value::as_u64).unwrap_or(0);
    Some((n("system"), n("tools")))
}

/// 小环要的「现在」的几样：窗口和看不看得了图照现在挑的预设（换了预设当下就变，2.0.3），系统提示和工具多大
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fixed {
    pub window: u64,
    pub vision: bool,
    pub system: u64,
    pub tools: u64,
}

/// 照给的窗口算：对话照现在这一支（有摘要的话换成摘要）；还没有对话（首页）只算系统和工具
pub fn measure_with(conv: Option<&Conversation>, f: Fixed) -> Measure {
    let (summary, chat, can_compact) = match conv {
        Some(conv) => {
            let past = sendable_history(conv, f.vision);
            let summary = conv.summaries.last().map(|s| estimate_messages(&[Message::user(s.block.clone())])).unwrap_or(0);
            (summary, estimate_messages(&past).saturating_sub(summary), cut(conv, 1).is_some())
        }
        None => (0, 0, false),
    };
    Measure { window: f.window, system: f.system, tools: f.tools, summary, chat, used: f.system + f.tools + summary + chat, threshold: THRESHOLD, can_compact }
}

/// 盖到哪：这一支上，上一份摘要之后、最后 `keep` 句站主的话之前的那一条（下标）。盖不了（回合不够、碰到等着的卡）是 None
pub fn cut(conv: &Conversation, keep: usize) -> Option<usize> {
    let ms = &conv.messages;
    let start = conv.summaries.last().and_then(|s| ms.iter().position(|m| m.id == s.upto_id)).map_or(0, |i| i + 1);
    let you: Vec<usize> = (start..ms.len()).filter(|&i| ms[i].author == "you").collect();
    if keep == 0 || you.len() < keep + 1 {
        return None;
    }
    let first_kept = you[you.len() - keep];
    let upto = first_kept.checked_sub(1)?;
    if upto < start || ms[start..=upto].iter().any(|m| m.body.get("waiting").and_then(Value::as_bool).unwrap_or(false)) {
        return None;
    }
    Some(upto)
}

/// 较早的回合写成文字给写摘要的模型：站主说的、模型写的、调了什么工具、结果的开头（截短）
fn render(ms: &[store::Message], prior: Option<&SummaryMark>, budget_chars: usize) -> String {
    let mut out = String::new();
    if let Some(p) = prior {
        out.push_str(&format!("（上一份摘要）\n{}\n\n（之后的对话）\n", p.text.trim()));
    }
    for m in ms {
        if m.author == "you" {
            let t = m.body.get("text").and_then(Value::as_str).unwrap_or("").trim();
            if !t.is_empty() {
                out.push_str(&format!("\n站主：{t}\n"));
            }
            continue;
        }
        let turns = evidence::turns_of(&m.body);
        if turns.is_empty() {
            let text = m.body.get("paragraphs").and_then(Value::as_array).map(|ps| ps.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n")).unwrap_or_default();
            if !text.trim().is_empty() {
                out.push_str(&format!("\n助手：{}\n", text.trim()));
            }
            continue;
        }
        for t in &turns {
            for p in &t.parts {
                match (t.role, p) {
                    (Role::Assistant, Part::Text { text }) if !text.trim().is_empty() => out.push_str(&format!("\n助手：{}\n", text.trim())),
                    (Role::Assistant, Part::ToolCall { name, input, .. }) => out.push_str(&format!("（调 {name} {}）\n", evidence::quote_of(&input.to_string(), 160))),
                    (Role::User, Part::ToolResult { output, is_error, .. }) => {
                        let head: String = output.chars().take(RESULT_CHARS).collect();
                        let more = if output.chars().count() > RESULT_CHARS { "……" } else { "" };
                        out.push_str(&format!("（{}：{head}{more}）\n", if *is_error { "出错" } else { "结果" }));
                    }
                    // 对峙 Hook 退回时程序追加的那条不是站主的话
                    (Role::User, Part::Text { text }) if text == crate::harness::confront::NUDGE => out.push_str("（程序退回：先派 auditor 对峙）\n"),
                    (Role::User, Part::Text { text }) if !text.trim().is_empty() => out.push_str(&format!("\n站主：{}\n", text.trim())),
                    _ => {}
                }
            }
        }
    }
    // 任务清单（2.0.0 第 11 期）：不原样留，告诉写摘要的还没做完的几项（写进「还没做的」）
    let plan: Option<Vec<crate::harness::PlanItem>> = ms.iter().rev().filter(|m| m.author != "you").find_map(|m| m.body.get("plan").and_then(|p| serde_json::from_value::<Vec<crate::harness::PlanItem>>(p.clone()).ok()).filter(|p| !p.is_empty()));
    if let Some(p) = plan {
        let open = crate::harness::plan::open_items(&p);
        if !open.is_empty() {
            out.push_str(&format!("\n（这时的任务清单还没做完的：{}）\n", open.join("；")));
        }
    }
    // 太长：留头留尾（中间的以摘要的上一份和尾巴为准）
    if out.chars().count() > budget_chars {
        let half = budget_chars / 2;
        let head: String = out.chars().take(half).collect();
        let tail: String = out.chars().rev().take(half).collect::<Vec<_>>().into_iter().rev().collect();
        out = format!("{head}\n\n（中间太长，略去）\n\n{tail}");
    }
    out
}

/// 一块交接摘要：模型写的（编号核过）+ 原样留着的站主原话、ASK 的回答、证据账。`ms` 是从头盖到的这一段。交回（整块, 核过的摘要）
pub fn block(c: &rusqlite::Connection, text: &str, ms: &[store::Message], reads: Reads) -> Result<(String, String), String> {
    let turns: Vec<Message> = ms.iter().filter(|m| m.author != "you").flat_map(|m| evidence::turns_of(&m.body)).collect();
    let ledger = evidence::scan(&turns, reads);
    let known: Vec<String> = ledger.iter().filter_map(|e| e.handle.clone()).collect();
    let text = cite::retain(text.trim(), |h: Handle| known.contains(&h.to_string()));
    let mut out = format!("（较早的对话压缩成了下面这份交接摘要。站主的原话、问站主的回答、读过的原文原样留着；里面的编号照旧能引用。）\n\n## 摘要\n{}\n", text.trim());
    // 站主的原话
    let said: Vec<&str> = ms.iter().filter(|m| m.author == "you").filter_map(|m| m.body.get("text").and_then(Value::as_str)).map(str::trim).filter(|t| !t.is_empty()).collect();
    if !said.is_empty() {
        out.push_str("\n## 站主说过的（原话）\n");
        for (i, t) in said.iter().enumerate() {
            out.push_str(&format!("{}. {t}\n", i + 1));
        }
    }
    if let Some(note) = super::attach::note(&super::refs::attachments(ms), |_| false) {
        out.push_str(&format!("\n## 附件\n{note}\n"));
    }
    // ASK 的回答
    let asks: Vec<String> = ms
        .iter()
        .filter(|m| m.author != "you")
        .flat_map(|m| m.body.get("asks").and_then(|a| serde_json::from_value::<Vec<Asked>>(a.clone()).ok()).unwrap_or_default())
        .filter_map(|a| a.answer.as_ref().map(|ans| a.card.result_text(ans)))
        .collect();
    if !asks.is_empty() {
        out.push_str("\n## 问过站主的（回答原样）\n");
        for a in asks {
            out.push_str(&format!("- {}\n", a.trim().replace('\n', "\n  ")));
        }
    }
    // 证据账：引过的带出处和原话开头；只读过的按出处列编号
    if !ledger.is_empty() {
        out.push_str("\n## 读过的原文（证据账）\n");
        out.push_str(&evidence::ledger_text(c, &ledger)?);
    }
    Ok((out, text))
}

/// 压完的结果
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub before: u64,
    pub after: u64,
    pub cost_usd: f64,
}

/// 写摘要的那一下（模型、账本、取消）
pub struct Writer<'a> {
    pub model: &'a dyn Model,
    pub meter: &'a Meter,
    pub cancel: &'a AtomicBool,
}

/// 压一次：这一支上较早的回合（留最后 `keep` 句站主的话往后的；不够就少留，最少留一句）换成一块摘要，存进库。
/// 没什么可盖的交回 None
pub fn compact(db: &impl crate::kb::Db, uid: &str, w: &Writer, keep: usize, reads: Reads) -> Result<Option<Done>, String> {
    let conv = db.with(|c| store::get(c, uid))?;
    let Some(upto) = (1..=keep.max(1)).rev().find_map(|k| cut(&conv, k)) else { return Ok(None) };
    let vision = w.model.spec().vision();
    let before = estimate_messages(&sendable_history(&conv, vision));
    let start = conv.summaries.last().and_then(|s| conv.messages.iter().position(|m| m.id == s.upto_id)).map_or(0, |i| i + 1);
    let window = w.model.spec().context;
    // 按一个字一个 token 算（中文是这样，英文更宽裕）
    let budget = ((window as f64 * RENDER_SHARE) as usize).max(8_000);
    let input = render(&conv.messages[start..=upto], conv.summaries.last(), budget);
    let req = Request {
        system: vec![SystemBlock { text: instructions(), cache: false }],
        tools: Vec::new(),
        messages: vec![Message::user(format!("{input}\n\n照上面的规矩写交接摘要。"))],
        max_output_tokens: SUMMARY_MAX_OUTPUT.min(w.model.spec().max_output),
        effort: None,
        no_tools: true,
        cache_key: None,
        json_schema: None,
    };
    let (reply, cost) = meter::send(w.model, w.meter, &Use { purpose: "compact", conversation: Some(uid) }, &req, &mut |_| {}, w.cancel).map_err(|e| e.message)?;
    let written = reply.message.text();
    if written.trim().is_empty() {
        return Err("写摘要的模型什么都没写。".into());
    }
    let model = reply.model.clone();
    let now = crate::text::now_iso();
    let range = &conv.messages[..=upto];
    let upto_id = conv.messages[upto].id;
    let done = db.with(|c| {
        let (block, text) = block(c, &written, range, reads)?;
        let after_conv = Conversation { summaries: vec![SummaryMark { upto: conv.messages[upto].position, text: text.clone(), block: block.clone(), tokens_before: 0, tokens_after: 0, created_at: now.clone(), upto_id }], ..conv.clone() };
        let after = estimate_messages(&sendable_history(&after_conv, vision));
        store::summary_add(c, uid, upto_id, &json!({ "text": text, "block": block }), before as i64, after as i64, cost, &model, &now)?;
        Ok(Done { before, after, cost_usd: cost })
    })?;
    Ok(Some(done))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::gateway::Message;
    use crate::harness::confront::NUDGE;

    /// 对峙 Hook 退回的那条写成「程序」，不当站主的话
    #[test]
    fn the_retreat_nudge_is_not_written_as_the_owner() {
        let turns = vec![Message::user("站主补一句"), Message::user(NUDGE)];
        let m = |author: &str, body| super::store::Message { id: 0, position: 0, author: author.into(), body, created_at: String::new(), variants: None };
        let text = super::render(&[m("you", json!({ "text": "A 和 B 选哪个？" })), m("ai", json!({ "transcript": turns }))], None, 10_000);
        assert!(text.contains("站主：A 和 B 选哪个？") && text.contains("站主：站主补一句"), "{text}");
        assert!(!text.contains(&format!("站主：{NUDGE}")) && text.contains("程序退回"), "{text}");
    }
}
