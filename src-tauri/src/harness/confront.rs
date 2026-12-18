//! 对峙 Hook（3.4.0 第 4 期，`docs/decisions/agent.md`「对峙 Hook」）：只管 Pith 自己首页对话的主循环（`harness::run_main`），子代理、压缩、别的用途不拦。
//!
//! - 主模型回复是结论（推荐、判断、方案）时第一行只写 `[结论]`（全角 `【结论】` 也认）。记号不给站主看：流式输出先攒住开头几个字
//!   （`Head`），回答正文（`harness::answer_text`）、导出里都去掉；给模型看的 `turns` 留原样（只往后追加，缓存才命中）。
//! - 标了结论、要收尾、开关开着、这一回还没有一次成功交回的 auditor：退回（状态行「退回：先对峙」，追加一条程序的话 `NUDGE`），
//!   一回最多退回 `MAX_RETREATS` 次，再标照常放行、`Outcome::unconfronted` 记一笔。最后一轮（不许调工具）不退回；
//!   这一回 auditor 没跑成过（月上限、鉴权、额度、断网，结果后面接了 `failed` 那句）也不退回。
//! - 一回里 auditor 最多成功派 `MAX_AUDITS` 次，再派的直接回 `TOO_MANY`（worker、member 照旧）。开关关着不退回、不限次数。
//! - 每次 auditor 成功交回，摘要原文、模型、第几轮收进 `Outcome::rebuttals`，界面在回答下面单独一块「反方」。
//!
//! 「这一回」从站主最后那句话算起（接着开的一回从存下的对话里数，`tally`）；程序退回的那条 user 消息不算站主的话。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::delegate;
use crate::gateway::{Message, Part, Role};

/// 一回最多对峙几轮（站主 2026-12-16 定）
pub const MAX_AUDITS: usize = 2;
/// 一回最多退回几次；再标结论照常放行
pub const MAX_RETREATS: usize = 2;

/// 系统提示里的那一条（开关开着、工具箱里有 delegate 时才加）
pub const PROMPT: &str = "- 这次回复是结论（推荐、判断、方案）时，第一行只写 [结论]，第二行起写正文；查资料、闲聊、简单问答不写。写结论之前先用 delegate 派 auditor 审你的结论草稿（草稿和依据写进 task），看了反方意见再写；一回最多对峙两轮。";

/// 退回时追加给模型的那条（程序的话，固定文字）
pub const NUDGE: &str = "（程序：你这条回复标了 [结论]，这一回还没派 auditor 对峙。先用 delegate 派 auditor 审这个结论草稿（草稿和依据写进 task），看了反方意见再写回答，回答第一行照样写 [结论]。）";

/// 第三次派 auditor 的结果
pub const TOO_MANY: &str = "这一回已经对峙两轮了，直接写回答。";

/// 状态行那一格
pub const STEP: &str = "退回：先对峙";

/// auditor 没跑成时接在它的结果后面的那句开头（`tally` 照它认出这一回 auditor 没跑成过）
const FAILED: &str = "（程序：auditor 没跑成：";

/// auditor 没跑成（月上限、鉴权、额度、断网、模型不在）：接在结果后面给主模型的话。`why` 只取第一句
pub fn failed(why: &str) -> String {
    let why = why.trim();
    let first = why.find('。').map_or(why, |i| &why[..i]);
    let first = if first.trim().is_empty() { "出错了" } else { first.trim() };
    format!("\n\n{FAILED}{}。不用再派，这一条结论直接写。）", crate::text::short(first, 60))
}

/// 一轮反方意见（存进回答的 body：`rebuttals`）
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rebuttal {
    /// 这一回的第几轮（从 1 起）
    pub round: usize,
    /// 子代理实际回答的模型（接口里的名字）
    pub model: String,
    /// 这个模型在预设里的显示名；找不到是空的，界面显示 `model`
    #[serde(default)]
    pub label: String,
    /// 子代理的摘要原文（`delegate` 交回的「摘要」，开头的 `[结论]` 去掉）
    pub text: String,
    /// 哪一次调用（`call_id`）：只在一回之内给 `Release` 排先后用，不存、不给界面
    #[serde(skip)]
    pub call: String,
}

/// 模型在预设（模型清单）里的显示名；找不到交回空的
pub fn label_of(model: &str) -> String {
    crate::gateway::catalog::by_api_name(None, model).map(|m| m.label.to_string()).filter(|l| !l.trim().is_empty() && l != model).unwrap_or_default()
}

const OPEN: [char; 2] = ['[', '【'];
const CLOSE: [char; 2] = [']', '】'];
const WORD: [char; 2] = ['结', '论'];

/// `s`（已去掉开头空白）和记号比：完整的记号交回它的字节长度；还可能是记号（太短）交回 `Err(true)`；不是记号 `Err(false)`
fn match_mark(s: &str) -> Result<usize, bool> {
    let mut chars = s.char_indices();
    for i in 0..4 {
        let Some((_, c)) = chars.next() else { return Err(true) };
        let ok = match i {
            0 => OPEN.contains(&c),
            1 | 2 => c == WORD[i - 1],
            _ => CLOSE.contains(&c),
        };
        if !ok {
            return Err(false);
        }
        if i == 3 {
            return Ok(chars.next().map_or(s.len(), |(j, _)| j));
        }
    }
    Err(false)
}

/// 这段文字以 `[结论]` 开头（允许前面有空白）
pub fn marked(text: &str) -> bool {
    match_mark(text.trim_start()).is_ok()
}

/// 去掉开头的记号（连同后面的空白、换行）；没有记号原样交回
pub fn strip(text: &str) -> &str {
    let t = text.trim_start();
    match match_mark(t) {
        Ok(n) => t[n..].trim_start(),
        Err(_) => text,
    }
}

/// 流式输出时攒住开头几个字：确定不是记号再放出去，是记号就去掉（连同后面的换行）
#[derive(Default)]
pub struct Head {
    buf: String,
    state: HeadState,
}

#[derive(Default, PartialEq)]
enum HeadState {
    #[default]
    Deciding,
    /// 记号去掉了，接着去掉后面的空白
    Stripping,
    Open,
}

impl Head {
    /// 来了一段：交回现在能放出去的（可能是空的）
    pub fn push(&mut self, t: &str) -> String {
        match self.state {
            HeadState::Open => t.to_string(),
            HeadState::Stripping => {
                let rest = t.trim_start();
                if !rest.is_empty() {
                    self.state = HeadState::Open;
                }
                rest.to_string()
            }
            HeadState::Deciding => {
                self.buf.push_str(t);
                let s = self.buf.trim_start();
                if s.is_empty() {
                    return String::new();
                }
                match match_mark(s) {
                    Err(true) => String::new(),
                    Ok(n) => {
                        let rest = s[n..].trim_start().to_string();
                        self.buf.clear();
                        self.state = if rest.is_empty() { HeadState::Stripping } else { HeadState::Open };
                        rest
                    }
                    Err(false) => {
                        self.state = HeadState::Open;
                        std::mem::take(&mut self.buf)
                    }
                }
            }
        }
    }

    /// 写完了：还攒着的（没凑够记号那几个字）放出去
    pub fn finish(&mut self) -> String {
        self.state = HeadState::Open;
        std::mem::take(&mut self.buf)
    }
}

/// 这是程序退回时追加的那条（不是站主的话）
pub fn is_nudge(m: &Message) -> bool {
    m.role == Role::User && {
        let mut texts = m.parts.iter().filter_map(|p| if let Part::Text { text } = p { Some(text.as_str()) } else { None }).peekable();
        texts.peek().is_some() && texts.all(|t| t == NUDGE)
    }
}

/// 站主说的话（带文字的 user 消息；工具结果、程序退回的那条不算）
pub fn from_owner(m: &Message) -> bool {
    m.role == Role::User && m.parts.iter().any(|p| matches!(p, Part::Text { .. })) && !is_nudge(m)
}

/// 一次 `delegate` 是成功交回的 auditor：交回（摘要, 模型）。交回的结果后面可能接了程序的提醒，只读开头那个 JSON。
/// auditor 常照着草稿的格式写，摘要开头的 `[结论]` 去掉（给模型看的结果不动）
pub fn auditor_return(input: &Value, output: &str, is_error: bool) -> Option<(String, String)> {
    if is_error || !is_auditor(input) {
        return None;
    }
    let v: Value = serde_json::Deserializer::from_str(output).into_iter::<Value>().next()?.ok()?;
    let reason = v.get("结束").and_then(Value::as_str)?;
    if !delegate::DONE_REASONS.contains(&reason) {
        return None;
    }
    let summary = v.get("摘要").and_then(Value::as_str).map(|s| strip(s).trim()).filter(|s| !s.is_empty())?;
    Some((summary.to_string(), v.pointer("/用量/模型").and_then(Value::as_str).unwrap_or("").to_string()))
}

/// `delegate` 的参数是派 auditor
pub fn is_auditor(input: &Value) -> bool {
    input.get("role").and_then(Value::as_str) == Some("auditor")
}

/// 一批工具里 auditor 交回的反方意见（`delegate::run` 交回时经 sink 发来、`text` 空的是没成功交回）：交回就放给界面，
/// 轮数照调用的先后接着这一回已有的编（和 `rebuttals_in` 照对话重算的一样）。同一批里前面的 auditor 还没交回，
/// 后面先交回的等它交回再放
pub struct Release {
    state: std::sync::Mutex<Releasing>,
}

struct Releasing {
    /// 这一批要跑的 auditor 调用，照先后
    order: Vec<String>,
    next: usize,
    round: usize,
    done: std::collections::HashMap<String, Option<Rebuttal>>,
    all: Vec<Rebuttal>,
}

impl Releasing {
    /// 照先后放：`rest` 时没交回的（崩了、没跑）跳过
    fn drain(&mut self, rest: bool) -> Vec<Rebuttal> {
        let mut out = Vec::new();
        while let Some(id) = self.order.get(self.next).cloned() {
            match self.done.remove(&id) {
                Some(Some(mut r)) => {
                    self.round += 1;
                    r.round = self.round;
                    self.all.push(r.clone());
                    out.push(r);
                }
                Some(None) => {}
                None if rest => {}
                None => break,
            }
            self.next += 1;
        }
        out
    }
}

impl Release {
    /// `before`：这一回到这一批之前成功交回了几次；`order`：这一批要跑的 auditor 的 `call_id`，照先后
    pub fn new(before: usize, order: Vec<String>) -> Release {
        Release { state: std::sync::Mutex::new(Releasing { order, next: 0, round: before, done: Default::default(), all: Vec::new() }) }
    }

    /// 一个 auditor 交回了：交回现在能放出去的（编好轮数）
    pub fn returned(&self, r: Rebuttal) -> Vec<Rebuttal> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !s.order.contains(&r.call) {
            return Vec::new();
        }
        let ok = !r.text.trim().is_empty();
        s.done.insert(r.call.clone(), ok.then_some(r));
        s.drain(false)
    }

    /// 这一批跑完了：交回（还没放出去的, 这一批全部）
    pub fn finish(self) -> (Vec<Rebuttal>, Vec<Rebuttal>) {
        let mut s = self.state.into_inner().unwrap_or_else(|e| e.into_inner());
        let late = s.drain(true);
        (late, s.all)
    }
}

/// 一段对话里的反方意见：每个成功交回的 auditor 一轮，照先后从 `first` 起编号
fn rebuttals_from(msgs: &[Message], first: usize) -> Vec<Rebuttal> {
    let mut calls: std::collections::HashMap<&str, &Value> = std::collections::HashMap::new();
    let mut out = Vec::new();
    for m in msgs {
        for p in &m.parts {
            match p {
                Part::ToolCall { call_id, name, input, .. } if name == "delegate" => {
                    calls.insert(call_id.as_str(), input);
                }
                Part::ToolResult { call_id, output, is_error, .. } => {
                    if let Some((text, model)) = calls.remove(call_id.as_str()).and_then(|input| auditor_return(input, output, *is_error)) {
                        out.push(Rebuttal { round: first + out.len(), label: label_of(&model), model, text, call: call_id.clone() });
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// 一条回答（`transcript`）里的反方意见：接着开的一回和停下的那一回并成一回以后重算（编号从 1 起）
pub fn rebuttals_in(turns: &[Message]) -> Vec<Rebuttal> {
    rebuttals_from(turns, 1)
}

/// 这一回（站主最后那句话以后）到现在：成功交回的 auditor 几次、退回过几次、auditor 没跑成过没有（ASK 卡续答以后照样记得）
pub fn tally(msgs: &[Message]) -> (usize, usize, bool) {
    let start = msgs.iter().rposition(from_owner).map_or(0, |i| i + 1);
    let since = &msgs[start..];
    let failed = since.iter().flat_map(|m| &m.parts).any(|p| matches!(p, Part::ToolResult { output, .. } if output.contains(FAILED)));
    (rebuttals_from(since, 1).len(), since.iter().filter(|m| is_nudge(m)).count(), failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn marks_are_recognised_with_spaces_and_full_width_brackets() {
        for t in ["[结论]\n推荐 A。", "  \n[结论] 推荐 A。", "【结论】\r\n推荐 A。", "[结论】推荐 A。"] {
            assert!(marked(t), "{t}");
            assert_eq!(strip(t), "推荐 A。", "{t}");
        }
        for t in ["结论：推荐 A。", "[结] 推荐", "推荐 A。\n[结论]", "[P12] 原文"] {
            assert!(!marked(t), "{t}");
            assert_eq!(strip(t), t);
        }
        assert_eq!(strip("[结论]"), "");
    }

    #[test]
    fn head_holds_back_the_first_few_characters() {
        let run = |chunks: &[&str]| {
            let mut h = Head::default();
            let mut out: String = chunks.iter().map(|c| h.push(c)).collect();
            out.push_str(&h.finish());
            out
        };
        assert_eq!(run(&["[", "结", "论]", "\n", "\n推荐", " A。"]), "推荐 A。");
        assert_eq!(run(&["  【结论】\n推荐 A。"]), "推荐 A。");
        assert_eq!(run(&["[P", "12] 原文"]), "[P12] 原文");
        assert_eq!(run(&["\n好的"]), "\n好的");
        assert_eq!(run(&["[结"]), "[结", "没写完的照样放出去");
        // 还没定下来时什么都不放
        let mut h = Head::default();
        assert_eq!(h.push("[结"), "");
        assert_eq!(h.push("论]\n正"), "正");
    }

    #[test]
    fn tally_counts_auditors_and_retreats_since_the_owner_spoke() {
        let call = |id: &str, role: &str| Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: id.into(), name: "delegate".into(), input: json!({ "role": role, "task": "t", "title": "t" }), signature: None }] };
        let result = |id: &str, out: Value| Message { role: Role::User, parts: vec![Part::ToolResult { call_id: id.into(), output: format!("{out:#}"), is_error: false, loaded: Vec::new(), images: vec![] }] };
        let done = json!({ "摘要": "反方：样本太小。", "结束": "做完", "用量": { "模型": "neon" } });
        let msgs = vec![
            Message::user("上一问"),
            call("a", "auditor"),
            result("a", done.clone()),
            Message::user("这一问"),
            Message { role: Role::Assistant, parts: vec![Part::Text { text: "[结论]\nA".into() }] },
            Message::user(NUDGE),
            call("b", "auditor"),
            result("b", done.clone()),
            call("c", "worker"),
            result("c", done.clone()),
            call("d", "auditor"),
            result("d", json!({ "摘要": "", "结束": "超过月上限" })),
        ];
        assert_eq!(tally(&msgs), (1, 1, false), "上一问的不算；worker、没做完的不算；退回的那条不算站主的话");
        // auditor 没跑成、接了程序那句：续答时照样记得
        let mut broke = msgs.clone();
        broke.push(call("e", "auditor"));
        broke.push(result("e", json!({ "摘要": "", "结束": "未完成：超过月上限" })));
        if let Some(Part::ToolResult { output, .. }) = broke.last_mut().unwrap().parts.last_mut() {
            output.push_str(&super::failed("超过月上限。下个月再说。"));
        }
        assert_eq!(tally(&broke), (1, 1, true));
        assert!(super::failed("密钥不对。去设置里换。").contains("auditor 没跑成：密钥不对。不用再派"));
        broke.push(Message::user("下一问"));
        assert!(!tally(&broke).2, "上一问没跑成的不算这一回");
        let r = rebuttals_in(&msgs[3..]);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].round, r[0].model.as_str(), r[0].text.as_str()), (1, "neon", "反方：样本太小。"));
        // 结果后面接了打转的提醒也认
        assert!(auditor_return(&json!({ "role": "auditor" }), &format!("{done:#}\n\n（提醒：重复 3 次了。）"), false).is_some());
        assert!(auditor_return(&json!({ "role": "auditor" }), &format!("{done:#}"), true).is_none());
    }

    /// auditor 照着草稿的格式写了 `[结论]`：反方意见里去掉；只有记号的不算交回
    #[test]
    fn a_conclusion_mark_in_the_rebuttal_is_dropped() {
        let out = |s: &str| format!("{:#}", json!({ "摘要": s, "结束": "做完", "用量": { "模型": "neon" } }));
        let auditor = json!({ "role": "auditor" });
        assert_eq!(auditor_return(&auditor, &out("[结论]\n反方：样本太小。"), false), Some(("反方：样本太小。".into(), "neon".into())));
        assert_eq!(auditor_return(&auditor, &out("  【结论】 反方。"), false).unwrap().0, "反方。");
        assert!(auditor_return(&auditor, &out("[结论]\n"), false).is_none());
    }

    /// 一批里的 auditor：交回就放，前面的没交回时后面的等着；没成功的不占轮数；跑完还没交回的跳过
    #[test]
    fn release_numbers_rebuttals_in_call_order() {
        let r = |call: &str, text: &str| Rebuttal { call: call.into(), text: text.into(), model: "neon".into(), ..Default::default() };
        let rel = Release::new(1, vec!["a".into(), "b".into(), "c".into(), "d".into()]);
        assert!(rel.returned(r("b", "二")).is_empty(), "a 还没交回");
        assert!(rel.returned(r("x", "不是这一批的")).is_empty());
        let out = rel.returned(r("a", ""));
        assert_eq!(out.iter().map(|x| (x.round, x.text.as_str())).collect::<Vec<_>>(), [(2, "二")], "a 没成功、不占轮数，b 接着这一回已有的一轮编");
        assert!(rel.returned(r("d", "四")).is_empty(), "c 还没交回");
        let (late, all) = rel.finish();
        assert_eq!(late.iter().map(|x| (x.round, x.text.as_str())).collect::<Vec<_>>(), [(3, "四")], "c 没交回（崩了）：跑完照先后放");
        assert_eq!(all.iter().map(|x| x.round).collect::<Vec<_>>(), [2, 3]);
    }
}
