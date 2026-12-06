//! 对话的 Agent 循环（1.1.0 第 2 期，`decisions/0035`、`0037`）：一个 Rust 写的循环，模型自己决定查什么、算什么、问不问、交不交付。
//!
//! 一轮：调模型（流式）→ 跑工具（只读的并行跑）→ 结果接回去 → 下一轮。停：
//! - 没有工具调用（写完了）；
//! - 问了站主（ASK 卡，2.0.0 第 5 期起）：停在闸门上等他回答（不发请求），答了接着写；点了停、App 退出，这一回停在这张卡上，
//!   答了从这个工具结果接着开一回（`ask`）；
//! - 轮数上限：最后一轮不许调工具，让模型收尾；
//! - 打转：同一个调用、同一个结果第 3 次提醒、第 5 次让它收尾；
//! - 月上限、模型拒答、写到上限被截断、点了停、出错。
//!
//! 每一步一条事件（状态行的一格：Agent 图标 + 一句话），子代理的步骤带它的 id；正文一边写一边流出来。
//! 给模型看的对话只往后追加（缓存才命中）：这一回新加的消息（模型的、工具结果）原样存进回答的 body（`transcript`）。

pub mod ask;
pub mod bind;
pub mod brain;
pub mod calc;
pub mod clear;
pub mod crew;
pub mod gate;
pub mod perms;
pub mod plan;
pub mod prompt;
pub mod role;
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
    /// Agent 图标（marks/agents/<id>）：think、search、read、write、lib、compute、ask、save、bg……
    pub agent: String,
    pub text: String,
    /// 子代理的步骤：它的 id（收在派它的那一格下面）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
}

impl Step {
    pub fn new(agent: &str, text: impl Into<String>) -> Step {
        Step { agent: agent.into(), text: text.into(), sub: None }
    }
}

pub use ask::{AskCard, Asked};

/// 交付卡：站主点「存进」才种进知识库
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Delivery {
    /// 知识库材料的种类（answer / note / concept / excerpt）
    pub kind: String,
    pub title: String,
    pub desc: String,
    /// 存进去的正文（空着就存这一回的回答）
    #[serde(default)]
    pub body: String,
    /// `page`：本机网址（点开是预览窗，2.0.0 第 8 期）
    #[serde(default)]
    pub url: String,
}

/// 任务板的一项（2.0.0 第 7 期）：这一回派出去的「工」「审」，谁在做什么。进度由程序填，模型不改
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardItem {
    /// 和它的步骤的 `sub` 一样（`s3`）
    pub id: String,
    /// `work` / `review`
    pub kind: String,
    pub title: String,
    /// 划给「工」的几块（相对主文件夹）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// `waiting` 排着 / `running` 在做 / `done` 做完 / `failed` 没做成
    pub status: String,
}

/// 实时的事件（界面轮询 `chat_live` 看到的就是这些攒起来的样子）
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Step(Step),
    /// 正文的增量
    Text(String),
    /// 这一轮写的是「我查一下」这类过程话、接着调了工具：正文清掉重来
    Reset,
    /// 任务板的一项变了（同一个 id 换掉）
    Board(BoardItem),
    /// 任务清单（2.0.0 第 11 期，`update_plan`）：整份换掉
    Plan(Vec<PlanItem>),
    /// 请来的角色答了一条（2.0.0 第 12 期，`ask_role`）
    Guest(GuestReply),
    /// 写的工具改了库（2.0.0 第 14 期）：回答里多一行「改了 3 条 · 撤销」
    Change(perms::Row),
}

/// 请来的角色答的一条（2.0.0 第 12 期）：存成那个角色的消息，排在这一回的回答前面
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuestReply {
    /// 角色的 uid
    pub role: String,
    pub name: String,
    /// 用的模型（给人看的名字）
    pub model: String,
    pub text: String,
    pub steps: Vec<Step>,
    /// 它那一回的消息（证据账照它记）
    pub turns: Vec<Message>,
    pub ending: Ending,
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

/// 循环的上限（1.3.2 放开，`decisions/0048`）。每次请求的输出上限不在这里：照模型的最大输出（`catalog::stream_max_output`）
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// 最多几轮（到了再给一轮不许调工具的，让模型收尾）；设置 › 用量与费用里能改（`ROUNDS_MIN..=ROUNDS_MAX`）
    pub rounds: usize,
    /// 一次回答最多派几个子代理
    pub subagents: usize,
    /// 同时跑几个
    pub parallel: usize,
    /// 子代理自己的轮数
    pub sub_rounds: usize,
    /// 每一轮发出去之前，把现在的清单附在最后一条消息的末尾（后台的长活，2.0.0 第 13 期；只改要发的那一份）
    pub recite: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { rounds: ROUNDS_DEFAULT, subagents: 12, parallel: 8, sub_rounds: 16, recite: false }
    }
}

/// 一回最多几轮：默认 40（照 Peck），设置里能改 5–200
pub const ROUNDS_DEFAULT: usize = 40;
pub const ROUNDS_MIN: usize = 5;
pub const ROUNDS_MAX: usize = 200;

/// 循环要用的东西（不碰 Tauri，测试直接调）
pub struct Ctx<'a> {
    pub model: &'a dyn Model,
    pub effort: Option<&'a str>,
    /// 强一档（子代理用）；没有就用同一个
    pub strong: Option<(&'a dyn Model, Option<&'a str>)>,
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
    /// 给站主看的回答（最后一条模型消息的文字）
    pub text: String,
    pub steps: Vec<Step>,
    /// 这一回问过的 ASK 卡（答了的带回答）
    pub asks: Vec<Asked>,
    /// 停在最后一张卡上等站主（点了停、App 退出）：`turns` 停在那次调用，答了从它的结果接着开一回
    pub waiting: bool,
    /// 提议写的项目技能（2.0.0 第 5 期，`project::skills`）：一回里最后一份
    pub skill: Option<serde_json::Value>,
    pub delivery: Option<Delivery>,
    /// 这一回写的报告（2.0.0 第 16 期，`report`）：最后一版的卡
    pub report: Option<crate::report::Card>,
    /// 交出去、接回来的那张卡（2.0.0 第 3 期，`project::handoff`）：一回里最后一张
    pub task: Option<serde_json::Value>,
    pub ending: Ending,
    /// 界面上跟在结束词后面的：出错、超了月上限的原因，拒答时模型给的原因；别的结束只有结束词（`why` 给模型看的另算）
    pub note: Option<String>,
    pub cost_usd: f64,
    pub tokens: Tokens,
    /// 实际回答的模型
    pub model: String,
    /// 派了几个子代理
    pub subagents: usize,
    /// 任务板（2.0.0 第 7 期）：这一回派的「工」「审」，最后的样子
    pub board: Vec<BoardItem>,
    /// 任务清单（2.0.0 第 11 期）：最后的样子；没列过是空的
    pub plan: Vec<PlanItem>,
    /// 请来的角色答的（2.0.0 第 12 期），照请的先后
    pub guests: Vec<GuestReply>,
    /// 请过几次（被拒的不算）
    pub invited: usize,
    /// 写的工具改了库的（2.0.0 第 14 期）：Auto 做的、改库卡确认后做的，照先后
    pub changes: Vec<perms::Row>,
}

impl Outcome {
    /// 给模型看的结束原因：子代理、请来的角色没交回东西时，主模型要知道为什么
    pub fn why(&self) -> String {
        let note = self.note.as_deref().unwrap_or("");
        match self.ending {
            Ending::Stopped => "停了。".into(),
            Ending::Refusal if note.is_empty() => "模型拒绝回答。".into(),
            Ending::Refusal => format!("模型拒绝回答（{note}）。"),
            Ending::Truncated => "回答太长，写到输出上限被截断了。".into(),
            Ending::Limit => "轮数到了上限还没查完。".into(),
            Ending::Looping => "同样的查法反复了几次，停下了。".into(),
            _ => note.to_string(),
        }
    }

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
/// 轮数上限小于这个的不提醒
pub const NUDGE_MIN_ROUNDS: usize = 10;
/// 离上限还剩几轮时提醒收尾
pub const WRAP_ROUNDS: usize = 2;
pub const LOOP_STOP: u32 = 5;

/// 跑一回。`history` 是给模型看的整段对话（最后一条是站主这一问）。
pub fn run(ctx: &Ctx, system: &[SystemBlock], toolbox: &Toolbox, history: Vec<Message>, purpose: &str) -> Outcome {
    let specs = toolbox.specs_for(ctx.model.spec().vision());
    let mut msgs = history;
    let mut out = Outcome { model: ctx.model.spec().api_model.into(), ..Default::default() };
    let step = |out: &mut Outcome, s: Step| {
        (ctx.sink)(Event::Step(s.clone()));
        out.steps.push(s);
    };
    step(&mut out, Step::new("think", "想了想"));
    let mut seen: HashMap<String, (String, u32)> = HashMap::new();
    // 这一问以来已经问了几次（接着开的一回从存下的对话里数）
    let mut asked = ask::asked_since_user(&msgs);
    let mut wrap_up = false;
    // 界面上已经写出来、下一轮接着写时要另起一段的
    let mut carry = false;
    let u = Use { purpose, conversation: ctx.conversation };
    let mut round = 0;
    // 提醒（2.0.0 第 7 期，源自 Peck 的 `loop.rs`（nudge），照 Pith 改写）：能改文件的一回，轮数过半还一处没改提醒一次动手，离上限还剩 2 轮提醒一次收尾
    let can_act = toolbox.has("write_file") && ctx.limits.rounds >= NUDGE_MIN_ROUNDS;
    let (mut acted, mut idle_told, mut wrap_told) = (false, false, false);
    // 一回之内清掉较早的工具结果（2.0.0 第 11 期，`clear`）：水位只往前走
    let step_at = clear::step_for(ctx.model.spec());
    let mut mark = clear::Mark::default();
    // 思考块绑着前文（`bind`）；清单复述附过的位置都记着、以后照样附，发出去的前文只往后长
    let mut bound = bind::Bind::default();
    let mut recited: Vec<(usize, String)> = Vec::new();
    loop {
        if ctx.cancel.load(Ordering::SeqCst) {
            out.ending = Ending::Stopped;
            break;
        }
        let last = round >= ctx.limits.rounds || wrap_up;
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
                step(&mut out, Step::new("think", format!("腾了地方：收起 {fresh} 份较早读过的原文")));
            }
            mark = moved;
        }
        clear::apply(&mut messages, mark.upto);
        // 长活：清单复述在上下文的尾巴上，不跑偏（存下的对话不带它）
        if ctx.limits.recite && !out.plan.is_empty() && messages.last().is_some_and(|m| m.role == crate::gateway::Role::User) {
            let at = messages.len() - 1;
            if recited.last().is_none_or(|(i, _)| *i != at) {
                recited.push((at, plan::recite(&out.plan)));
            }
        }
        for (i, text) in &recited {
            if let Some(m) = messages.get_mut(*i) {
                m.parts.push(Part::Text { text: text.clone() });
            }
        }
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
        // 输出上限照这个模型官方的最大（思考算在里面）；输入长时让出位置，不超过上下文。上下文不截断（`decisions/0048`）
        req.max_output_tokens = crate::gateway::catalog::stream_max_output(ctx.model.spec(), req.input_estimate());
        let mut streamed = false;
        let sent = meter::send(
            ctx.model,
            ctx.meter,
            &u,
            &req,
            &mut |d| {
                if let Delta::Text(t) = d {
                    // 上一轮写的留着（跟着交付卡写的回答）：这一轮另起一段
                    if !streamed && carry {
                        (ctx.sink)(Event::Text("\n\n".into()));
                    }
                    streamed = true;
                    (ctx.sink)(Event::Text(t));
                }
            },
            ctx.cancel,
        );
        let (reply, cost) = match sent {
            Ok(x) => x,
            Err(e) => {
                if let Some(t) = &e.spent {
                    out.add_tokens(t);
                    out.cost_usd += ctx.meter.row_for(ctx.model.spec(), ctx.model.spec().api_model).usd(t);
                }
                out.ending = ending_of(e.kind);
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
        let calls: Vec<(String, String, serde_json::Value)> = reply.message.tool_calls().into_iter().map(|(i, n, v)| (i.to_string(), n.to_string(), v.clone())).collect();
        msgs.push(reply.message.clone());
        out.turns.push(reply.message.clone());
        round += 1;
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
            if out.ending == Ending::Done && last {
                out.ending = if wrap_up { Ending::Looping } else { Ending::Limit };
            }
            break;
        }
        // 跟着查、读、算写的是「我查一下」这类过程话：清掉重来；跟着交付卡、问题卡写的是回答本身，留着
        // （1.1.0 真实验收：DeepSeek 把整篇回答和交付卡写在同一轮，以前被当成过程话丢了）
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
        let results: Vec<ToolOut> = match refuse {
            Some(why) => calls.iter().map(|_| ToolOut::error(why)).collect(),
            None => toolbox.run_all(ctx, &calls, &msgs, &mut out),
        };
        let mut parts = Vec::new();
        // 这一批里的 ASK 卡：（第几格, 卡）。别的工具都跑完了再一张一张问
        let mut cards: Vec<(usize, AskCard)> = Vec::new();
        for ((call_id, name, input), mut r) in calls.into_iter().zip(results) {
            if let Some(s) = r.step.take() {
                if r.announced {
                    out.steps.push(s);
                } else {
                    step(&mut out, s);
                }
            }
            out.steps.append(&mut r.sub_steps);
            let asking = r.ask.is_some();
            if let Some(a) = r.ask.take() {
                cards.push((parts.len(), a));
            }
            if let Some(t) = r.task.take() {
                out.task = Some(t);
            }
            if let Some(k) = r.skill.take() {
                out.skill = Some(k);
            }
            if let Some(d) = r.delivery.take() {
                out.delivery = Some(d);
            }
            if let Some(rp) = r.report.take() {
                out.report = Some(rp);
            }
            out.cost_usd += r.cost_usd;
            out.add_tokens(&r.tokens);
            // 打转：同一个调用、同一个结果（问站主的不算：答案在后面才有）。插件的「先问」拒的照算：拒了还原样再调的是在打转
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
            if let Some(b) = r.board.take() {
                out.board.retain(|x| x.id != b.id);
                out.board.push(b);
            }
            if let Some(p) = r.plan.take() {
                (ctx.sink)(Event::Plan(p.clone()));
                out.plan = p;
            }
            if let Some(g) = r.guest.take() {
                (ctx.sink)(Event::Guest(g.clone()));
                out.guests.push(g);
            }
            if let Some(c) = r.change.take() {
                (ctx.sink)(Event::Change(c.clone()));
                out.changes.push(c);
            }
            if !r.is_error && (tools::ACTIONS.contains(&name.as_str()) || (name == "delegate" && input["kind"] == "work")) {
                acted = true;
            }
            parts.push(Part::ToolResult { call_id, output: r.output, is_error: r.is_error, images: std::mem::take(&mut r.images) });
        }
        // 提醒接在这一批最后一个结果后面（只往后追加，缓存不断）
        if can_act && out.ending == Ending::Done && !wrap_up {
            let note = if !wrap_told && round + WRAP_ROUNDS >= ctx.limits.rounds {
                wrap_told = true;
                idle_told = true;
                Some(format!("（提醒：离这一回的轮数上限还剩 {} 轮。别开新的活：让改过的能编过、原来的测试照样过（改了一半的宁可改回去），然后写回答：做完了什么、还剩什么。）", ctx.limits.rounds.saturating_sub(round)))
            } else if !idle_told && !acted && round >= ctx.limits.rounds / 2 {
                idle_told = true;
                Some(format!("（提醒：已经 {round} 轮了，一个文件还没改。要改、也已经知道得够了，现在就动手；有什么挡着，停下来说清楚。别为了查而查。）"))
            } else {
                None
            };
            if let (Some(n), Some(Part::ToolResult { output, .. })) = (note, parts.iter_mut().rev().find(|p| matches!(p, Part::ToolResult { .. }))) {
                output.push_str(&format!("\n\n{n}"));
            }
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
            let reply = ctx.env.ask(&ask::Gate { card: &card, call_id: &call_id, out: &out, results: &parts });
            match reply {
                // 改库卡：只做勾了的，照卡上存的那一份做（不再问模型）
                ask::Reply::Answered(a) if change => {
                    let (text, error, row) = perms::settle(ctx, &card, &a);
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
                // 问不了站主：结果末尾都是「自己判断」那一句（插件的「先问」当跳过）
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
    out.text = answer_text(&out.turns, toolbox);
    if matches!(out.ending, Ending::Done | Ending::Limit | Ending::Looping | Ending::Asked) && !out.text.trim().is_empty() {
        step(&mut out, Step::new("write", "写好了"));
    }
    out
}

/// 给站主看的回答：最后一次查、读、算以后模型写的文字（跟着交付卡、问题卡写的也算），按顺序连起来；
/// 一段都没有（比如停在查的中途）就是最后一条有字的
pub fn answer_text(turns: &[Message], toolbox: &Toolbox) -> String {
    let mut answer: Vec<String> = Vec::new();
    for m in turns.iter().filter(|m| m.role == Role::Assistant) {
        if m.tool_calls().iter().any(|(_, n, _)| toolbox.gathers(n)) {
            answer.clear();
            continue;
        }
        let t = m.text();
        if !t.trim().is_empty() {
            answer.push(t.trim().to_string());
        }
    }
    if answer.is_empty() {
        return turns.iter().rev().filter(|m| m.role == Role::Assistant).map(Message::text).find(|t| !t.trim().is_empty()).unwrap_or_default();
    }
    answer.join("\n\n")
}

#[cfg(test)]
mod tests;
