use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::chat::evidence;
use crate::gateway::presets::Slot;
use crate::gateway::{BAD_INPUT_KEY, ErrorKind, Message, Model, Part, SystemBlock};
use crate::text::short;

use super::tools::{ToolOut, Toolbox};
use super::{Ctx, DelegatePhase, DelegateStep, Ending, Event, Step, confront, prompt};

pub type Selected = (Box<dyn Model>, Option<&'static str>);
pub const PARALLEL: usize = 4;
/// 交回的「结束」里算成功交回的那几种（做完、到轮数上限收了尾、打转收了尾）：对峙 Hook 数 auditor 的轮数照它（`confront`）
pub const DONE_REASONS: [&str; 3] = ["做完", "到轮数上限，已收尾", "重复调用，已收尾"];

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    Worker,
    Member,
    Auditor,
}

#[derive(Deserialize)]
struct Task {
    role: Role,
    task: String,
    title: String,
    #[serde(default)]
    tools: Vec<String>,
}

pub(super) fn run(ctx: &Ctx, toolbox: &Toolbox, id: &str, input: &Value, purpose: &str) -> ToolOut {
    let out = run_child(ctx, toolbox, id, input, purpose);
    // auditor 交回就把反方意见发出去（不等同一批别的工具）；没成功交回的也发一条空的，好让主循环照先后放后面的
    // （轮数由主循环的 `confront::Release` 编，`harness::run_into`）
    if confront::is_auditor(input) {
        let (text, model) = confront::auditor_return(input, &out.output, out.is_error).unwrap_or_default();
        let label = if text.is_empty() { String::new() } else { confront::label_of(&model) };
        (ctx.sink)(Event::Rebuttal(confront::Rebuttal { round: 0, model, label, text, call: id.into() }));
    }
    out
}

fn run_child(ctx: &Ctx, toolbox: &Toolbox, id: &str, input: &Value, purpose: &str) -> ToolOut {
    if ctx.cancel.load(Ordering::SeqCst) {
        return ToolOut::error("已停止，子代理没有开始。");
    }
    if let Some(raw) = input.get(BAD_INPUT_KEY) {
        return ToolOut::error(format!(
            "参数不是完整的 JSON（可能被截断）：{}。重新调用一次。",
            raw.as_str().unwrap_or("")
        ));
    }
    let Ok(task) = serde_json::from_value::<Task>(input.clone()) else {
        return ToolOut::error("delegate 要填 role（worker、member 或 auditor）、task 和 title。");
    };
    if task.task.trim().is_empty() || task.title.trim().is_empty() {
        return ToolOut::error("delegate 的任务和标题都不能为空。");
    }
    let (role, slot) = match task.role {
        Role::Worker => ("worker", Slot::Worker),
        Role::Member => ("member", Slot::Member),
        Role::Auditor => ("auditor", Slot::Auditor),
    };
    let icon = "delegate";
    let selected = ctx.env.delegate_model(slot);
    let fallback = matches!(&selected, Ok(None));
    let group = |mut step: Step, phase| {
        step.delegate = Some(DelegateStep {
            id: id.into(),
            phase,
        });
        step
    };
    let title = short(task.title.trim(), 24);
    let start = group(
        Step::new(
            icon,
            format!(
                "{role} · {title}{}",
                if fallback { " · 退回对话" } else { "" }
            ),
        ),
        DelegatePhase::Start,
    );
    (ctx.sink)(Event::Step(start.clone()));
    let finish = group(Step::new(icon, "交回"), DelegatePhase::Done);
    let sink = |event| match event {
        Event::Step(s) => (ctx.sink)(Event::Step(group(s, DelegatePhase::Work))),
        Event::Change(c) => (ctx.sink)(Event::Change(c)),
        _ => {}
    };
    let mut text = format!(
        "你是 Pith 的子代理（{role}）。只做这项任务，做完就停。不能再派子代理、不能问站主。需要站主确认的改动别做，写进建议。最后一条回复写摘要，交代结论、依据的编号、没解决的事和产出路径（笔记、文件）。\n{}\n{}\n{}",
        prompt::SOURCE_RULE, prompt::LOAD_RULE, prompt::FILE_RULE,
    );
    if toolbox.in_project() {
        text.push('\n');
        text.push_str(prompt::WRITE_RULE);
    }
    let system = [SystemBlock { text, cache: true }];
    let (attachments, images) = ctx.env.attachments();
    let mut task_message = Message::user(task.task.trim());
    if let Some(note) = crate::chat::attach::note(&attachments, |r| r.image.as_ref().is_some_and(|i| images.iter().any(|j| j.label == i.label))) {
        task_message = Message::user(format!("{note}\n\n{}", task.task.trim()));
    }
    task_message.parts.extend(images.into_iter().map(|image| Part::Image { image }));
    let ignored = std::cell::RefCell::new(Vec::new());
    let attempt = |model: &dyn Model, effort: Option<&str>| {
        let child = Ctx {
            model,
            effort,
            sink: &sink,
            ..*ctx
        };
        let mut out = super::Outcome {
            model: model.spec().api_model.into(),
            ..Default::default()
        };
        let mut child_toolbox = toolbox.for_delegate().with_vision(model.spec().vision());
        child_toolbox.preload(&crate::chat::attach::tools(&attachments));
        *ignored.borrow_mut() = child_toolbox.preload(&task.tools);
        if catch_unwind(AssertUnwindSafe(|| {
            super::run_into(
                &child,
                &system,
                &child_toolbox,
                vec![task_message.clone()],
                purpose,
                &mut out,
                // 对峙 Hook 不管子代理
                false,
            );
        }))
        .is_err()
        {
            out.ending = Ending::Error;
            out.note = Some("子代理出了内部错误。".into());
        }
        out
    };
    // 子代理模型在首个工具前报鉴权、额度等错误，才换「对话」重试。已有工具结果时保留原来的交回。
    let retry = |first: super::Outcome| {
        if ctx.cancel.load(Ordering::SeqCst) {
            return first;
        }
        let back = group(Step::new("think", format!("退回对话 · {}", ctx.model.spec().label)), DelegatePhase::Work);
        (ctx.sink)(Event::Step(back.clone()));
        let mut out = attempt(ctx.model, ctx.effort);
        out.cost_usd += first.cost_usd;
        out.add_tokens(&first.tokens);
        out.steps = first.steps.into_iter().chain(std::iter::once(back)).chain(out.steps).collect();
        out
    };
    let mut out = match selected {
        Ok(Some((model, effort))) => {
            let first = attempt(model.as_ref(), effort);
            if first.ending == Ending::Error
                && matches!(first.error, Some(ErrorKind::Auth | ErrorKind::Busy | ErrorKind::BadRequest))
                && !first.turns.iter().flat_map(|m| &m.parts).any(|p| matches!(p, Part::ToolResult { .. }))
            {
                retry(first)
            } else {
                first
            }
        }
        Ok(None) => attempt(ctx.model, ctx.effort),
        Err(note) => retry(super::Outcome { ending: Ending::Error, note: Some(note), ..Default::default() }),
    };
    (ctx.sink)(Event::Step(finish.clone()));
    out.steps = std::iter::once(start)
        .chain(out.steps.into_iter().map(|s| group(s, DelegatePhase::Work)))
        .chain(std::iter::once(finish))
        .collect();
    out.artifacts.sort();
    out.artifacts.dedup();
    let summary = out
        .turns
        .iter()
        .rev()
        .find(|m| m.role == crate::gateway::Role::Assistant && m.tool_calls().is_empty())
        .map(Message::text)
        .unwrap_or_default();
    let reason = match (out.ending.clone(), out.note.as_deref()) {
        // 到了月上限：未完成，带上原因（主循环接着发也会停在月上限）
        (Ending::Budget, Some(note)) => format!("未完成：{note}"),
        (_, Some(note)) => note.to_string(),
        (ending, None) => match ending {
            Ending::Done => DONE_REASONS[0],
            Ending::Limit => DONE_REASONS[1],
            Ending::Looping => DONE_REASONS[2],
            Ending::Stopped => "已停止",
            Ending::Truncated => "回复被截断",
            _ => "未完成",
        }
        .to_string(),
    };
    let mut output = json!({
        "摘要": summary,
        "产出": out.artifacts,
        evidence::DELEGATE_QUOTES: evidence::delegate_quotes(&out.turns),
        "用量": { "模型": out.model, "轮数": out.rounds, "美元": out.cost_usd, "tokens": out.tokens },
        "结束": reason,
    });
    if !ignored.borrow().is_empty() {
        output["未预带的工具"] = json!(*ignored.borrow());
    }
    ToolOut {
        output: format!("{output:#}"),
        delegated: Some(Box::new(out)),
        ..Default::default()
    }
}
