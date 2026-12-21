//! 一回之内清掉较早的工具结果。
//!
//! 一回最多几十次调模型，每次都把到现在的整段重发一遍。窗口（都是百万级）一般撑不满，要管的是钱（有的模型过了一档整条换高价）
//! 和质量（旧网页堆着，模型漏掉中间的细节）。所以：要发的输入过了「价格台阶」（没有台阶的：窗口的一半）就把较早的工具结果换成一行，
//! 不调模型。照 Anthropic 的 context editing、OpenHands 的观察遮蔽：
//!
//! - 只改要发的那一份（和页图的 `images::cap` 一样）；存下的 `transcript` 原样，证据账照它记。
//! - 水位只往前走：清过的下一次照样清着，前缀不变、缓存只断一次；一次清够一批（清到台阶的一半），不每轮清一点。
//! - 最近 [`KEEP`] 次调工具的结果原样；问站主的、技能全文、出错的、短的不清（再要一次代价大，或者本来就小）。
//! - 换成的那一行写清是哪个工具、带过哪些编号（证据账里都有，回答里照样能引），要再看就再调一次。
//! - 兜底：单份结果自己就占了台阶的 1/[`CAP_SHARE`] 以上（最近几次的也算），截到这么长、标「截了」（[`cap`]）。
//!   只看这一份和台阶，截法每次一样，前缀不变。

use crate::gateway::catalog::ModelSpec;
use crate::gateway::{Message, Part, Role};

/// 最近几次调了工具的模型消息，结果原样留着
pub const KEEP: usize = 3;
/// 比这短的结果不清（字）
pub const MIN_CHARS: usize = 1200;
/// 过了台阶的几成开始清（估的数有误差，留一点）
pub const AT: f64 = 0.9;
/// 一次清到台阶的几成
pub const DOWN_TO: f64 = 0.5;
/// 单份结果最多占台阶的几分之一，过了截掉（最近几次加上前文还放得下）
pub const CAP_SHARE: u64 = 4;
/// 这几个工具的结果不清
const KEEP_TOOLS: [&str; 5] = ["ask_user", "pith_skills", "load_skill", "update_plan", "delegate"];

/// 测试里压低的台阶、窗口（真实验收的长对话要让「收起」「压缩」真的发生，`chat::acceptance_app`）：0 = 照模型的
#[cfg(test)]
pub static TEST_STEP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(test)]
pub static TEST_WINDOW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
fn lowered(n: u64, to: &std::sync::atomic::AtomicU64) -> u64 {
    match to.load(std::sync::atomic::Ordering::SeqCst) {
        0 => n,
        t => n.min(t),
    }
}

/// 一回之内收起旧结果的台阶（测试里可以压低）
pub fn step_for(spec: &ModelSpec) -> u64 {
    #[cfg(test)]
    return lowered(step_of(spec), &TEST_STEP);
    #[cfg(not(test))]
    step_of(spec)
}

/// 跨回自动压缩看的窗口（测试里可以压低）
pub fn window_for(spec: &ModelSpec) -> u64 {
    #[cfg(test)]
    return lowered(spec.context, &TEST_WINDOW);
    #[cfg(not(test))]
    spec.context
}

/// 这个模型的台阶：有「超过多少整条换价」的，取它和窗口一半里小的；没有的，窗口的一半
pub fn step_of(spec: &ModelSpec) -> u64 {
    let half = spec.context / 2;
    match spec.price.above {
        Some((n, _)) if n > 0 => n.min(half),
        _ => half,
    }
}

/// 这一回清到哪了：`upto` 之前（`msgs` 的下标）的工具结果都换成一行
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    pub upto: usize,
    /// 清掉了几份（给状态行）
    pub cleared: usize,
}

fn names(msgs: &[Message]) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    for m in msgs {
        for p in &m.parts {
            if let Part::ToolCall { call_id, name, .. } = p {
                out.insert(call_id.clone(), name.clone());
            }
        }
    }
    out
}

fn clearable(name: &str, output: &str, is_error: bool, images: usize) -> bool {
    !is_error && !KEEP_TOOLS.contains(&name) && (output.chars().count() >= MIN_CHARS || images > 0) && !output.starts_with(PREFIX)
}

const PREFIX: &str = "〔较早的这份";

/// 换成的那一行
pub fn placeholder(name: &str, output: &str) -> String {
    let hs = crate::chat::evidence::delivered(name, output);
    let n = output.chars().count();
    if hs.is_empty() {
        format!("{PREFIX} {name} 结果已从上下文里收起（原来约 {n} 字）。要再看就再调一次 {name}。〕")
    } else {
        let list = hs.iter().map(|h| format!("[{h}]")).collect::<Vec<_>>().join(" ");
        format!("{PREFIX} {name} 结果已从上下文里收起（原来约 {n} 字）。里面的编号 {list} 照样能在回答里引；要再看原文就再调一次 {name}。〕")
    }
}

/// 把 `upto` 之前该清的换掉（只改要发的这一份）。交回清了几份
pub fn apply(messages: &mut [Message], upto: usize) -> usize {
    let names = names(messages);
    let mut n = 0;
    for m in messages.iter_mut().take(upto) {
        if m.role != Role::User {
            continue;
        }
        for p in &mut m.parts {
            if let Part::ToolResult { call_id, output, is_error, images, .. } = p {
                let name = names.get(call_id).map(String::as_str).unwrap_or("");
                if clearable(name, output, *is_error, images.len()) {
                    *output = placeholder(name, output);
                    images.clear();
                    n += 1;
                }
            }
        }
    }
    n
}

const CUT_PREFIX: &str = "〔截了：";

thread_local! {
    static BUDGET: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// 对话里调 Pith 工具：`step` 是这次的台阶，单份结果最多留 `step / CAP_SHARE`（[`cap`]）。读回照它分页，
/// 免得记了「读完」、模型拿到的却被截短；MCP 和别处调的没有这个上限
pub fn within<T>(step: u64, f: impl FnOnce() -> T) -> T {
    let prev = BUDGET.with(|b| b.replace(Some(step / CAP_SHARE).filter(|n| *n > 0)));
    let out = f();
    BUDGET.with(|b| b.set(prev));
    out
}

/// 这份结果放得进这次对话的单份上限（没有上限的都放得进）
pub fn fits(text: &str) -> bool {
    BUDGET.with(std::cell::Cell::get).is_none_or(|max| crate::agent::usage::estimate_tokens(text) <= max)
}

/// 单份工具结果过了 `step / CAP_SHARE`（token）就截到这么长，后面标「截了」（只改要发的这一份）。交回截了几份
pub fn cap(messages: &mut [Message], step: u64) -> usize {
    let max = step / CAP_SHARE;
    if max == 0 {
        return 0;
    }
    let est = crate::agent::usage::estimate_tokens;
    let mut n = 0;
    for m in messages.iter_mut().filter(|m| m.role == Role::User) {
        for p in &mut m.parts {
            if let Part::ToolResult { output, .. } = p {
                let tokens = est(output);
                if tokens <= max || output.contains(CUT_PREFIX) {
                    continue;
                }
                let total = output.chars().count();
                let keep = (total as u128 * max as u128 / tokens as u128) as usize;
                let head: String = output.chars().take(keep).collect();
                *output = format!("{head}\n\n{CUT_PREFIX}这份结果原来约 {total} 字，太长，只留了前 {keep} 字。要后面的，缩小范围再调一次。〕");
                n += 1;
            }
        }
    }
    n
}

/// 要发的输入过了台阶：水位往前挪，清到台阶的 [`DOWN_TO`]（最多挪到倒数第 [`KEEP`] 次调工具的那条之前）。
/// `estimate` 估一份消息要多少 token（和发送、记账同一个估法）。没过台阶、或者没得清，原样交回
pub fn advance(msgs: &[Message], mark: Mark, step: u64, estimate: &dyn Fn(&[Message]) -> u64) -> Mark {
    let view = |upto: usize| {
        let mut m = msgs.to_vec();
        let n = apply(&mut m, upto);
        (m, n)
    };
    let (now, _) = view(mark.upto);
    if step == 0 || (estimate(&now) as f64) < step as f64 * AT {
        return mark;
    }
    // 能挪到的边界：每条调了工具的模型消息后面那条（结果在那里）；最近 KEEP 次的不算
    let calls: Vec<usize> = msgs.iter().enumerate().filter(|(_, m)| m.role == Role::Assistant && m.parts.iter().any(|p| matches!(p, Part::ToolCall { .. }))).map(|(i, _)| i).collect();
    if calls.len() <= KEEP {
        return mark;
    }
    let limit = calls[calls.len() - KEEP];
    let mut best = mark;
    for &i in &calls[..calls.len() - KEEP] {
        let upto = (i + 2).min(limit);
        if upto <= best.upto {
            continue;
        }
        let (m, n) = view(upto);
        best = Mark { upto, cleared: n };
        if (estimate(&m) as f64) <= step as f64 * DOWN_TO {
            break;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(id: &str, name: &str) -> Message {
        Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: id.into(), name: name.into(), input: json!({}), signature: None }] }
    }
    fn result(id: &str, output: &str) -> Message {
        Message { role: Role::User, parts: vec![Part::ToolResult { call_id: id.into(), output: output.into(), is_error: false, loaded: Vec::new(), images: Vec::new() }] }
    }
    fn chars(m: &[Message]) -> u64 {
        m.iter().flat_map(|m| &m.parts).map(|p| if let Part::ToolResult { output, .. } = p { output.chars().count() as u64 } else { 10 }).sum()
    }

    fn round(n: usize) -> Vec<Message> {
        let mut msgs = vec![Message::user("问")];
        for i in 0..n {
            let id = format!("c{i}");
            let name = if i == 1 { "ask_user" } else { "kb_read" };
            msgs.push(call(&id, name));
            msgs.push(result(&id, &format!("[P{}] {}", 100 + i, "长".repeat(5000))));
        }
        msgs
    }

    #[test]
    fn below_the_step_nothing_moves() {
        let msgs = round(8);
        assert_eq!(advance(&msgs, Mark::default(), 1_000_000, &chars), Mark::default());
    }

    #[test]
    fn over_the_step_clears_a_batch_keeps_the_last_three_and_the_answers() {
        let msgs = round(10);
        let mark = advance(&msgs, Mark::default(), 50_000, &chars);
        assert!(mark.upto > 0 && mark.cleared > 0, "{mark:?}");
        let mut view = msgs.clone();
        apply(&mut view, mark.upto);
        assert!(chars(&view) as f64 <= 50_000.0 * DOWN_TO, "清到台阶的一半");
        // 最后三次原样
        for m in &view[view.len() - 6..] {
            if let Some(Part::ToolResult { output, .. }) = m.parts.first() {
                assert!(!output.starts_with(PREFIX));
            }
        }
        // 问站主的不清；清掉的带着编号
        let Part::ToolResult { output, .. } = &view[4].parts[0] else { panic!() };
        assert!(output.contains("长长长"), "ask_user 原样");
        let Part::ToolResult { output, .. } = &view[2].parts[0] else { panic!() };
        assert!(output.starts_with(PREFIX) && output.contains("[P100]") && output.contains("kb_read"), "{output}");
        // 存下的那份没动
        let Part::ToolResult { output, .. } = &msgs[2].parts[0] else { panic!() };
        assert!(output.contains("长长长"));
    }

    #[test]
    fn the_mark_only_moves_forward_and_stays_stable() {
        let mut msgs = round(8);
        let a = advance(&msgs, Mark::default(), 30_000, &chars);
        // 再长两次：清过的还清着，前缀一样（缓存）
        msgs.extend(round(2).into_iter().skip(1).enumerate().map(|(i, m)| match m.parts[0].clone() {
            Part::ToolCall { name, .. } => call(&format!("d{i}"), &name),
            Part::ToolResult { output, .. } => result(&format!("d{}", i - 1), &output),
            _ => m,
        }));
        let b = advance(&msgs, a, 30_000, &chars);
        assert!(b.upto >= a.upto);
        let (mut x, mut y) = (msgs[..a.upto].to_vec(), msgs[..a.upto].to_vec());
        apply(&mut x, a.upto);
        apply(&mut y, a.upto);
        assert_eq!(x, y);
        // 没有台阶以下的余地也不往回走
        assert_eq!(advance(&msgs, b, 1_000_000, &chars), b);
    }

    #[test]
    fn few_tool_rounds_are_never_cleared() {
        let msgs = round(3);
        assert_eq!(advance(&msgs, Mark::default(), 10, &chars), Mark::default());
    }

    #[test]
    fn a_single_result_over_its_share_of_the_step_is_cut_and_marked() {
        let mut msgs = round(3);
        let huge = "长".repeat(60_000);
        msgs.push(call("big", "kb_read"));
        msgs.push(result("big", &huge));
        let step = crate::agent::usage::estimate_tokens(&huge) * 2;
        let mut view = msgs.clone();
        assert_eq!(cap(&mut view, step), 1, "只截过了份额的那一份");
        let Part::ToolResult { output, .. } = &view.last().unwrap().parts[0] else { panic!() };
        assert!(output.contains("〔截了：") && output.contains("60000"), "{output}");
        assert!(crate::agent::usage::estimate_tokens(output) <= step / CAP_SHARE + 100);
        // 截法每次一样；截过的不再截
        let mut again = msgs.clone();
        cap(&mut again, step);
        assert_eq!(again, view);
        assert_eq!(cap(&mut view, step), 0);
        // 存下的那份没动
        let Part::ToolResult { output, .. } = &msgs.last().unwrap().parts[0] else { panic!() };
        assert_eq!(output.chars().count(), 60_000);
    }

    #[test]
    fn the_step_is_the_price_tier_or_half_the_window() {
        let haiku = crate::gateway::catalog::by_api_name(None, "claude-haiku-5-5").unwrap();
        assert_eq!(step_of(haiku), 100_000);
        let fable = crate::gateway::catalog::by_api_name(None, "claude-fable-5-2").unwrap();
        assert_eq!(step_of(fable), 500_000);
    }
}
