//! 对话的 Agent 循环：一个 Rust 写的循环，模型自己决定查什么、算什么、问不问、交不交付。
//!
//! 一轮：调模型（流式）→ 跑工具（只读的并行跑）→ 结果接回去 → 下一轮。停：
//! - 没有工具调用（写完了）；
//! - 问了站主（ASK 卡，2.0.0 第 5 期起）：停在闸门上等他回答（不发请求），答了接着写；点了停、App 退出，这一回停在这张卡上，
//!   答了从这个工具结果接着开一回（`ask`）；
//! - 轮数上限：最后一轮不许调工具，让模型收尾；
//! - 打转：同一个调用、同一个结果第 3 次提醒、第 5 次让它收尾；
//! - 月上限、模型拒答、写到上限被截断、点了停、出错。
//!
//! 每一步一条事件（状态行的一格：Agent 图标 + 一句话）；正文一边写一边流出来。
//! 给模型看的对话只往后追加（缓存才命中）：这一回新加的消息（模型的、工具结果）原样存进回答的 body（`transcript`）。

pub mod ask;
pub mod bind;
pub mod brain;
pub mod calc;
pub mod clear;
pub mod confront;
pub(crate) mod delegate;
pub mod perms;
pub mod plan;
pub mod prompt;
pub mod tools;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::gateway::meter::{self, Meter, Use};
use crate::gateway::{Delta, ErrorKind, Message, Model, Part, Request, Role, Stop, SystemBlock, Tokens};
use tools::{Toolbox, ToolOut};

/// 状态行的一格
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Agent 图标（marks/agents/<id>）：think、search、read、write、lib、compute、ask、save、bg、delegate……
    pub agent: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegate: Option<DelegateStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DelegateStep {
    pub id: String,
    pub phase: DelegatePhase,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegatePhase {
    Start,
    Work,
    Done,
}

impl Step {
    pub fn new(agent: &str, text: impl Into<String>) -> Step {
        Step { agent: agent.into(), text: text.into(), delegate: None }
    }
}

pub use ask::{AskCard, Asked};

/// 实时的事件（界面轮询 `chat_live` 看到的就是这些攒起来的样子）
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Step(Step),
    /// 正文的增量
    Text(String),
    /// 这一轮写的是「我查一下」这类过程话、接着调了工具：正文清掉重来
    Reset,
    /// 任务清单（2.0.0 第 11 期，`update_plan`）：整份换掉
    Plan(Vec<PlanItem>),
    /// 写的工具改了库（2.0.0 第 14 期）：回答里多一行「改了 3 条 · 撤销」
    Change(perms::Row),
    /// auditor 交回了一轮反方意见（3.4.0 第 4 期，`confront`）
    Rebuttal(confront::Rebuttal),
}

/// 任务清单的一项（2.0.0 第 11 期）：照 Claude Code 的 TodoWrite，一次只一项在做
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub content: String,
    /// `pending` / `in_progress` / `completed`
    pub status: String,
}

/// 这一回怎么结束的
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    #[default]
    Done,
    /// 问了站主：停在 ASK 卡上等他（`Outcome::waiting`），或者他没回答、直接说了别的
    Asked,
    /// 轮数到了，最后一轮收的尾
    Limit,
    /// 打转，让它收的尾
    Looping,
    Stopped,
    Budget,
    Refusal,
    /// 写到输出上限被截断
    Truncated,
    Error,
}

/// 循环的上限（1.3.2 放开）。每次请求的输出上限不在这里：照模型的最大输出（`catalog::stream_max_output`）
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// 最多几轮（到了再给一轮不许调工具的，让模型收尾）；设置 › 用量与费用里能改（`ROUNDS_MIN..=ROUNDS_MAX`）
    pub rounds: usize,
    /// 一批里只读的调用同时跑几个
    pub parallel: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { rounds: ROUNDS_DEFAULT, parallel: 8 }
    }
}

/// 一回最多几轮：默认 40（照 Peck），设置里能改 5–200
pub const ROUNDS_DEFAULT: usize = 40;
pub const ROUNDS_MIN: usize = 5;
pub const ROUNDS_MAX: usize = 200;

// 这一线程正在执行的工具调用是哪个模型发出的：那一轮服务端真回报的 `reply.model`（Studio 写入记它）
thread_local! {
    static REPLIED: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// 记下这一轮回报的模型，到这一轮的工具跑完（离开作用域换回原来的）。空的不算
pub(crate) struct Replied(String);

impl Replied {
    pub(crate) fn set(model: &str) -> Self {
        Replied(REPLIED.replace(model.trim().to_string()))
    }
}

impl Drop for Replied {
    fn drop(&mut self) {
        REPLIED.set(std::mem::take(&mut self.0));
    }
}

/// Studio 写入记的模型：发出这次调用那一轮真回报的；没有（还没回报过、并行读的线程）就是预设的
pub(crate) fn writer_model(ctx: &Ctx) -> String {
    REPLIED.with_borrow(|m| if m.is_empty() { ctx.model.spec().api_model.to_string() } else { m.clone() })
}

/// 循环要用的东西（不碰 Tauri，测试直接调）
pub struct Ctx<'a> {
    pub model: &'a dyn Model,
    pub effort: Option<&'a str>,
    pub meter: &'a Meter,
    pub conversation: Option<&'a str>,
    pub env: &'a dyn tools::Env,
    pub cancel: &'a AtomicBool,
    pub sink: &'a (dyn Fn(Event) + Sync),
    pub limits: Limits,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// 这一回新加的消息（模型的、工具结果），原样存下来，下一回接在后面
    pub turns: Vec<Message>,
    /// 最后一轮实际发出的工具定义（占用显示）。
    pub tool_specs: Vec<crate::gateway::ToolSpec>,
    /// 给站主看的回答（最后一条模型消息的文字）
    pub text: String,
    pub steps: Vec<Step>,
    /// 这一回问过的 ASK 卡（答了的带回答）
    pub asks: Vec<Asked>,
    /// 停在最后一张卡上等站主（点了停、App 退出）：`turns` 停在那次调用，答了从它的结果接着开一回
    pub waiting: bool,
    pub ending: Ending,
    /// 界面上跟在结束词后面的：出错、超了月上限的原因，拒答时模型给的原因；别的结束只有结束词（`why` 给模型看的另算）
    pub note: Option<String>,
    pub cost_usd: f64,
    pub tokens: Tokens,
    pub rounds: usize,
    /// 工具实际写出的文件、笔记和文献库改动。
    pub artifacts: Vec<String>,
    /// 实际回答的模型
    pub model: String,
    /// 任务清单（2.0.0 第 11 期）：最后的样子；没列过是空的
    pub plan: Vec<PlanItem>,
    /// 写的工具改了库的（2.0.0 第 14 期）：Auto 做的、改库卡确认后做的，照先后
    pub changes: Vec<perms::Row>,
    /// auditor 交回的反方意见（3.4.0 第 4 期，`confront`）：一轮一条，照先后
    pub rebuttals: Vec<confront::Rebuttal>,
    /// 对峙 Hook 开着、标了结论却没对峙就放行了（退回满了、最后一轮）：只记，界面不显示
    pub unconfronted: bool,
    /// 请求出错停下时网关的错误种类（子代理据此决定换对话模型重试，`delegate`）
    pub error: Option<ErrorKind>,
}

impl Outcome {
    fn add_tokens(&mut self, t: &Tokens) {
        self.tokens = Tokens { input: self.tokens.input + t.input, output: self.tokens.output + t.output, cache_read: self.tokens.cache_read + t.cache_read, cache_write: self.tokens.cache_write + t.cache_write };
    }
}

fn ending_of(kind: ErrorKind) -> Ending {
    match kind {
        ErrorKind::Cancelled => Ending::Stopped,
        ErrorKind::Budget => Ending::Budget,
        _ => Ending::Error,
    }
}

/// 打转的提醒：同一个调用、同一个结果第几次
pub const LOOP_WARN: u32 = 3;
pub const LOOP_STOP: u32 = 5;

/// 跑一回（没有对峙 Hook；测试用）。`history` 是给模型看的整段对话（最后一条是站主这一问）。
#[cfg(test)]
pub fn run(ctx: &Ctx, system: &[SystemBlock], toolbox: &Toolbox, history: Vec<Message>, purpose: &str) -> Outcome {
    run_main(ctx, system, toolbox, history, purpose, false)
}

/// 跑一回。首页对话的主循环带对峙 Hook（`confront`，设置 › Agent 的开关）；子代理（`delegate` 直接调 `run_into`）不带
pub fn run_main(ctx: &Ctx, system: &[SystemBlock], toolbox: &Toolbox, history: Vec<Message>, purpose: &str, confront: bool) -> Outcome {
    let mut out = Outcome { model: ctx.model.spec().api_model.into(), ..Default::default() };
    run_into(ctx, system, toolbox, history, purpose, &mut out, confront);
    // 记账写不进（磁盘满、没权限）：回答照样留着，标一句；这本账上之后的付费调用先停（`agent::usage::Ledger::append`）
    let lost = ctx.meter.ledger.unrecorded();
    if lost > 0.0 && out.note.is_none() {
        out.note = Some(format!("${lost:.3} 没记上账"));
    }
    out
}

pub(crate) fn run_into(ctx: &Ctx, system: &[SystemBlock], toolbox: &Toolbox, history: Vec<Message>, purpose: &str, out: &mut Outcome, hook: bool) {
    let vision = ctx.model.spec().vision();
    let mut toolbox = toolbox.clone().with_vision(vision);
    toolbox.restore(&history);
    let mut msgs = history;
    let mut free_loads = 0;
    let mut loading_rounds = 0;
    // 对峙 Hook：这一回到现在成功交回的 auditor、退回过几次（接着开的一回从存下的对话里数）
    // 这一回派的 auditor 没跑成过（月上限、鉴权、额度、断网……）：这一条结论按没对峙成放行，不再退回
    let (mut audits, mut retreats, mut audit_failed) = confront::tally(&msgs);
    let step = |out: &mut Outcome, s: Step| {
        (ctx.sink)(Event::Step(s.clone()));
        out.steps.push(s);
    };
    step(out, Step::new("think", "想了想"));
    let mut seen: HashMap<String, (String, u32)> = HashMap::new();
    // 这一问以来已经问了几次（接着开的一回从存下的对话里数）
    let mut asked = ask::asked_since_user(&msgs);
    let mut wrap_up = false;
    // 界面上已经写出来、下一轮接着写时要另起一段的
    let mut carry = false;
    let u = Use { purpose, conversation: ctx.conversation };
    // 一回之内清掉较早的工具结果（2.0.0 第 11 期，`clear`）：水位只往前走
    let step_at = clear::step_for(ctx.model.spec());
    let mut mark = clear::Mark::default();
    // 思考块绑着前文（`bind`）：发出去的前文只往后长
    let mut bound = bind::Bind::default();
    loop {
        if ctx.cancel.load(Ordering::SeqCst) {
            out.ending = Ending::Stopped;
            break;
        }
        let last = out.rounds.saturating_sub(free_loads) >= ctx.limits.rounds || wrap_up;
        let specs = toolbox.specs_for(vision);
        out.tool_specs.clone_from(&specs);
        // 页图：能看图的模型只带最近的几张，看不了图的都去掉（只改要发的这一份）
        let mut messages = msgs.clone();
        if ctx.model.spec().vision() {
            crate::gateway::images::cap(&mut messages, crate::gateway::images::MAX_PER_REQUEST);
        } else {
            crate::gateway::images::strip(&mut messages);
        }
        let fixed = Request { system: system.to_vec(), tools: specs.clone(), messages: Vec::new(), max_output_tokens: 0, effort: None, no_tools: false, cache_key: None, json_schema: None }.input_estimate();
        let moved = clear::advance(&messages, mark, step_at.saturating_sub(fixed), &|m| Request { system: Vec::new(), tools: Vec::new(), messages: m.to_vec(), max_output_tokens: 0, effort: None, no_tools: false, cache_key: None, json_schema: None }.input_estimate());
        if moved.upto > mark.upto {
            // 状态行写这一次新收起的几份；水位挪了却没有可收的（占地方的是最近几次的结果）不写
            let fresh = moved.cleared.saturating_sub(mark.cleared);
            if fresh > 0 {
                step(out, Step::new("think", format!("腾了地方：收起 {fresh} 份较早读过的原文")));
            }
            mark = moved;
        }
        clear::apply(&mut messages, mark.upto);
        // 兜底：单份结果自己就太大（最近几次的收不起来）截掉
        clear::cap(&mut messages, step_at);
        bound.fix(&mut messages);
        let mut req = Request {
            system: system.to_vec(),
            tools: specs.clone(),
            messages,
            max_output_tokens: 0,
            effort: ctx.effort.map(str::to_string),
            no_tools: last,
            cache_key: ctx.conversation.map(str::to_string),
            json_schema: None,
        };
        // 输出上限照这个模型官方的最大（思考算在里面）；输入长时让出位置，不超过上下文。上下文不截断
        req.max_output_tokens = crate::gateway::catalog::stream_max_output(ctx.model.spec(), req.input_estimate());
        let mut streamed = false;
        // 开头的 `[结论]` 不给站主看：先攒住开头几个字
        let mut head = confront::Head::default();
        let emit = |t: String, streamed: &mut bool| {
            if t.is_empty() {
                return;
            }
            // 上一轮写的留着：这一轮另起一段
            if !*streamed && carry {
                (ctx.sink)(Event::Text("\n\n".into()));
            }
            *streamed = true;
            (ctx.sink)(Event::Text(t));
        };
        let sent = meter::send(
            ctx.model,
            ctx.meter,
            &u,
            &req,
            &mut |d| {
                if let Delta::Text(t) = d {
                    emit(head.push(&t), &mut streamed);
                }
            },
            ctx.cancel,
        );
        emit(head.finish(), &mut streamed);
        let (reply, cost) = match sent {
            Ok(x) => x,
            Err(e) => {
                if let Some(t) = &e.spent {
                    out.add_tokens(t);
                    out.cost_usd += ctx.meter.row_for(ctx.model.spec(), ctx.model.spec().api_model).usd(t);
                }
                out.ending = ending_of(e.kind);
                out.error = Some(e.kind);
                out.note = match (e.kind, &e.spent) {
                    (ErrorKind::Cancelled, _) => None,
                    // 写到一半断了：已经生成的照样计费（1.1.0 真实验收里 Gemini 中途 503，提示却说没有产生费用）
                    (_, Some(_)) => Some(format!("{}中途断了。", e.message.replace("这次没有产生费用。", ""))),
                    _ => Some(e.message),
                };
                break;
            }
        };
        out.cost_usd += cost;
        out.add_tokens(&reply.tokens);
        out.model = reply.model.clone();
        let _replied = Replied::set(&reply.model);
        let calls: Vec<(String, String, serde_json::Value)> = reply.message.tool_calls().into_iter().map(|(i, n, v)| (i.to_string(), n.to_string(), v.clone())).collect();
        msgs.push(reply.message.clone());
        out.turns.push(reply.message.clone());
        out.rounds += 1;
        match reply.stop {
            Stop::Paused => continue,
            Stop::Refusal => {
                out.ending = Ending::Refusal;
                out.note = reply.refusal.filter(|r| !r.trim().is_empty());
            }
            Stop::MaxTokens => {
                out.ending = Ending::Truncated;
            }
            _ => {}
        }
        if calls.is_empty() {
            // 对峙 Hook：要收尾的这一轮标了结论、这一回还没对峙过
            // 工具箱里没有 delegate（系统提示也没加那一条）：本来就对峙不了，不管
            if hook && toolbox.has("delegate") && out.ending == Ending::Done && audits == 0 && confront::marked(&reply.message.text()) {
                // 不退回：下一轮就是最后一轮（不许调工具，退回了也派不成）、退回满了、这一回 auditor 没跑成过
                if !last && out.rounds.saturating_sub(free_loads) < ctx.limits.rounds && retreats < confront::MAX_RETREATS && !audit_failed {
                    retreats += 1;
                    (ctx.sink)(Event::Reset);
                    step(out, Step::new("cite", confront::STEP));
                    let nudge = Message::user(confront::NUDGE);
                    msgs.push(nudge.clone());
                    out.turns.push(nudge);
                    carry = false;
                    continue;
                }
                out.unconfronted = true;
            }
            if out.ending == Ending::Done && last {
                out.ending = if wrap_up { Ending::Looping } else { Ending::Limit };
            }
            break;
        }
        // 跟着查、读、算写的是「我查一下」这类过程话：清掉重来；跟着问题卡写的是回答本身，留着
        let gathering = calls.iter().any(|(_, n, _)| toolbox.gathers(n));
        if streamed && gathering {
            (ctx.sink)(Event::Reset);
        }
        carry = (streamed && !gathering) || (carry && !streamed && !gathering);
        // 工具调用一定配上结果（不然下一回的对话不成立）；被截断、拒答、最后一轮的调用回一句不执行
        let refuse = if out.ending != Ending::Done {
            Some("这一回已经结束，这个调用没有执行。")
        } else if last {
            Some("这一轮不能再调工具了，直接把已经知道的写成回答。")
        } else {
            None
        };
        let auditor = |(_, n, input): &(String, String, serde_json::Value)| n == "delegate" && toolbox.has(n) && confront::is_auditor(input);
        // 对峙 Hook：一回里 auditor 最多两轮，再派的不跑、直接回一句（worker、member 照旧）。开关关着不拦
        let blocked: Vec<bool> = match refuse {
            None if hook => {
                let mut left = confront::MAX_AUDITS.saturating_sub(audits);
                calls
                    .iter()
                    .map(|c| {
                        if !auditor(c) {
                            false
                        } else if left == 0 {
                            true
                        } else {
                            left -= 1;
                            false
                        }
                    })
                    .collect()
            }
            _ => vec![false; calls.len()],
        };
        let keep: Vec<_> = calls.iter().zip(&blocked).filter(|(_, b)| !**b).map(|(c, _)| c.clone()).collect();
        // auditor 交回就发反方意见（`delegate::run` 经 sink 发来），轮数照调用先后接着这一回已有的编
        let release = confront::Release::new(audits, keep.iter().filter(|c| auditor(c)).map(|(id, _, _)| id.clone()).collect());
        let relay = |e: Event| match e {
            Event::Rebuttal(r) => {
                for r in release.returned(r) {
                    (ctx.sink)(Event::Rebuttal(r));
                }
            }
            e => (ctx.sink)(e),
        };
        let mut results: Vec<ToolOut> = match refuse {
            Some(why) => calls.iter().map(|_| ToolOut::error(why)).collect(),
            None => {
                let tools = Ctx { sink: &relay, ..*ctx };
                let mut ran = toolbox.run_all(&tools, &keep, &msgs, purpose).into_iter();
                blocked.iter().map(|b| if *b { ToolOut::error(confront::TOO_MANY) } else { ran.next().unwrap_or_else(|| ToolOut::error("工具没有执行。")) }).collect()
            }
        };
        // 整批按发出请求时的工具箱执行；在模型给出的顺序上验预算、追加加载。
        // 估算下一轮时，把这批实际结果也算进去，再照现有的收起旧结果机制让位。
        let mut next_messages = msgs.clone();
        next_messages.push(Message { role: Role::User, parts: calls.iter().zip(&results).map(|((id, _, _), r)| Part::ToolResult {
            call_id: id.clone(), output: r.output.clone(), is_error: r.is_error, loaded: Vec::new(), images: r.images.clone(),
        }).collect() });
        for result in &mut results {
            if result.loaded.is_empty() {
                continue;
            }
            if result.loaded.iter().all(|n| toolbox.has(n)) {
                continue;
            }
            let mut next = toolbox.clone();
            next.preload(&result.loaded);
            let mut request = Request { system: system.to_vec(), tools: next.specs_for(vision), ..Default::default() };
            let fixed = request.input_estimate();
            request.messages = next_messages.clone();
            if vision {
                crate::gateway::images::cap(&mut request.messages, crate::gateway::images::MAX_PER_REQUEST);
            } else {
                crate::gateway::images::strip(&mut request.messages);
            }
            let next_mark = clear::advance(&request.messages, mark, step_at.saturating_sub(fixed), &|m| Request { messages: m.to_vec(), ..Default::default() }.input_estimate());
            clear::apply(&mut request.messages, next_mark.upto);
            clear::cap(&mut request.messages, step_at);
            if request.input_estimate().saturating_add(1024) > clear::window_for(ctx.model.spec()) {
                *result = ToolOut::error("上下文剩余空间不足，无法加载这些工具。请先用已有工具，或收尾后再继续。");
            } else {
                toolbox = next;
            }
        }
        let pure_load = refuse.is_none() && calls.iter().all(|(_, name, _)| name == "load_tools");
        if pure_load {
            loading_rounds += 1;
            if loading_rounds < 3 {
                free_loads += 1;
            } else if let Some(result) = results.last_mut() {
                result.output.push_str("\n先用已加载的工具。");
            }
        } else {
            loading_rounds = 0;
        }
        let (late, fresh) = release.finish();
        for r in late {
            (ctx.sink)(Event::Rebuttal(r));
        }
        // 反方意见（开关关着也收，界面照样显示）
        audits += fresh.len();
        out.rebuttals.extend(fresh);
        let mut parts = Vec::new();
        // 这一批里的 ASK 卡：（第几格, 卡）。别的工具都跑完了再一张一张问
        let mut cards: Vec<(usize, AskCard)> = Vec::new();
        for ((call_id, name, input), mut r) in calls.into_iter().zip(results) {
            if let Some(child) = r.delegated.take() {
                // auditor 没跑成（月上限、鉴权、额度、断网、模型不在）：这一回不再为它退回，告诉主模型不用再派
                if hook && matches!(child.ending, Ending::Budget | Ending::Error) && confront::is_auditor(&input) {
                    audit_failed = true;
                    r.output.push_str(&confront::failed(child.note.as_deref().unwrap_or("")));
                }
                out.cost_usd += child.cost_usd;
                out.add_tokens(&child.tokens);
                // 子代理的步骤和改动已经实时发出。
                out.steps.extend(child.steps);
                out.changes.extend(child.changes);
                out.artifacts.extend(child.artifacts);
            }
            out.artifacts.append(&mut r.artifacts);
            out.cost_usd += r.cost_usd;
            if let Some(s) = r.step.take() {
                step(out, s);
            }
            let asking = r.ask.is_some();
            if let Some(a) = r.ask.take() {
                cards.push((parts.len(), a));
            }
            // 打转：同一个调用、同一个结果（问站主的不算：答案在后面才有）
            let entry = seen.entry(format!("{name}:{input}")).or_insert((String::new(), 0));
            if entry.0 == r.output && !asking {
                entry.1 += 1;
            } else {
                *entry = (r.output.clone(), 1);
            }
            if entry.1 >= LOOP_STOP {
                wrap_up = true;
            } else if entry.1 >= LOOP_WARN {
                r.output.push_str(&format!("\n\n（提醒：这个调用和结果已经重复 {} 次了。换个办法，或者直接回答。）", entry.1));
            }
            if let Some(p) = r.plan.take() {
                (ctx.sink)(Event::Plan(p.clone()));
                out.plan = p;
            }
            if let Some(c) = r.change.take() {
                (ctx.sink)(Event::Change(c.clone()));
                out.changes.push(c);
            }
            parts.push(Part::ToolResult { call_id, output: r.output, is_error: r.is_error, loaded: r.loaded, images: std::mem::take(&mut r.images) });
        }
        // 闸门：等站主回答，等的时候不发请求
        let mut retired = false;
        for (i, mut card) in cards {
            let set = |parts: &mut Vec<Part>, text: String, error: bool| {
                if let Some(Part::ToolResult { output, is_error, .. }) = parts.get_mut(i) {
                    *output = text;
                    *is_error = error;
                }
            };
            let Some(Part::ToolResult { call_id, .. }) = parts.get(i) else { continue };
            let call_id = call_id.clone();
            if ctx.cancel.load(Ordering::SeqCst) {
                set(&mut parts, "已停止，这张卡没有发出。".into(), true);
                continue;
            }
            if retired {
                set(&mut parts, ask::NOT_SHOWN.into(), false);
                continue;
            }
            // 改库卡（2.0.0 第 14 期）不算「问」：模型要改库，程序照权限出的卡
            let change = card.kind == perms::CHANGE;
            if !change && asked >= ask::MAX_ASKS {
                set(&mut parts, format!("这一回已经问了 {} 次，不再问站主了：{}", ask::MAX_ASKS, ask::ON_YOUR_OWN), false);
                continue;
            }
            if !change {
                asked += 1;
            }
            // 发卡：给它一个号，回答带着号来才认（`chat::run::Runs::signal`）
            card.stamp();
            let reply = ctx.env.ask(&ask::Gate { card: &card, call_id: &call_id, out, results: &parts });
            match reply {
                // 改库卡：只做勾了的，照卡上存的那一份做（不再问模型）
                ask::Reply::Answered(a) if change => {
                    let (text, error, row) = perms::settle(ctx, &toolbox, &card, &a);
                    set(&mut parts, text, error);
                    if let Some(row) = row {
                        (ctx.sink)(Event::Change(row.clone()));
                        out.changes.push(row);
                    }
                    out.asks.push(Asked { card, call_id, answer: Some(a), retired: false });
                }
                ask::Reply::Answered(a) => {
                    set(&mut parts, card.result_text(&a), false);
                    out.asks.push(Asked { card, call_id, answer: Some(a), retired: false });
                }
                ask::Reply::Interrupted => {
                    out.asks.push(Asked { card, call_id, answer: None, retired: false });
                    out.waiting = true;
                    break;
                }
                ask::Reply::Retired => {
                    set(&mut parts, ask::RETIRED.into(), false);
                    out.asks.push(Asked { card, call_id, answer: None, retired: true });
                    retired = true;
                }
                ask::Reply::Unavailable(why) if change => set(&mut parts, format!("这张改库卡没给站主（{why}），库没改。"), true),
                // 问不了站主：结果末尾都是「自己判断」那一句
                ask::Reply::Unavailable(why) => set(&mut parts, if why.ends_with(ask::ON_YOUR_OWN) { why } else { format!("{why}{}", ask::ON_YOUR_OWN) }, true),
            }
        }
        if out.waiting {
            // 停在这张卡上：这一批的结果不接（答了以后由接着开的一回补上，`chat::run`）
            out.ending = Ending::Asked;
            break;
        }
        let results = Message { role: Role::User, parts };
        msgs.push(results.clone());
        out.turns.push(results);
        if out.ending != Ending::Done {
            break;
        }
        if retired {
            out.ending = Ending::Asked;
            break;
        }
    }
    out.text = answer_text(&out.turns, &toolbox);
    if matches!(out.ending, Ending::Done | Ending::Limit | Ending::Looping | Ending::Asked) && !out.text.trim().is_empty() {
        step(out, Step::new("write", "写好了"));
    }
}

/// 给站主看的回答：最后一次查、读、算以后模型写的文字（跟着问题卡写的也算），按顺序连起来；
/// 一段都没有（比如停在查的中途）就是最后一条有字的。开头的 `[结论]` 记号去掉；对峙 Hook 退回过的，退回之前写的不算
/// （后备也只看最后一次退回以后的：退回以后没写出新回答就停了，不能把退回前没审过的草稿当回答）
pub fn answer_text(turns: &[Message], toolbox: &Toolbox) -> String {
    let answer = kept_text(turns, toolbox);
    if answer.is_empty() {
        let from = turns.iter().rposition(confront::is_nudge).map_or(0, |i| i + 1);
        return turns[from..].iter().rev().filter(|m| m.role == Role::Assistant).map(|m| confront::strip(&m.text()).to_string()).find(|t| !t.trim().is_empty()).unwrap_or_default();
    }
    answer
}

/// `answer_text` 去掉「一个字没留就取最后一段」那一步：最后一次查、读、算（和退回）以后写的字
pub fn kept_text(turns: &[Message], toolbox: &Toolbox) -> String {
    let mut answer: Vec<String> = Vec::new();
    for m in turns {
        if confront::is_nudge(m) {
            answer.clear();
            continue;
        }
        if m.role != Role::Assistant {
            continue;
        }
        if m.tool_calls().iter().any(|(_, n, _)| toolbox.gathers(n)) {
            answer.clear();
            continue;
        }
        let t = m.text();
        let t = confront::strip(&t).trim();
        if !t.is_empty() {
            answer.push(t.to_string());
        }
    }
    answer.join("\n\n")
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod snapshots;
