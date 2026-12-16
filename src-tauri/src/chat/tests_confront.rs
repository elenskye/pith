//! 对峙 Hook（3.4.0 第 4 期）：标「结论」、退回、两轮、反方意见、开关、子代理不管。
//! 子代理调 `delegate` 报「没有这个工具」在 `tests_delegate::child_cannot_delegate_or_ask_and_only_sees_auto_writes`。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::db::tests::temp_dir;
use crate::gateway::mock::{Brain, MockModel, Turn};
use crate::gateway::presets::Slot;
use crate::gateway::{Message, Part, Role, catalog, meter::Meter};
use crate::harness::confront::{self, Rebuttal};
use crate::harness::tools::{Env, Toolbox};
use crate::harness::{self, Ctx, Ending, Event, Limits, Outcome, delegate::Selected, prompt};

use super::run;

const CONV: &str = "confront-test";
const MAIN: &str = "deepseek/deepseek-flash";
const CHILD: &str = "aliyun/qwen4-max";

type ChildBrain = Arc<dyn Fn(Slot, &crate::gateway::Request) -> Turn + Send + Sync>;

/// 子代理：每派一次叫一次 `brain`（数着派了几次）
struct ChildEnv {
    brain: ChildBrain,
    sent: Arc<AtomicUsize>,
}

impl ChildEnv {
    fn new(f: impl Fn(Slot, &crate::gateway::Request) -> Turn + Send + Sync + 'static) -> ChildEnv {
        ChildEnv { brain: Arc::new(f), sent: Arc::new(AtomicUsize::new(0)) }
    }
}

impl Env for ChildEnv {
    fn delegate_model(&self, slot: Slot) -> Result<Option<Selected>, String> {
        let (brain, sent) = (self.brain.clone(), self.sent.clone());
        let b: Brain = Box::new(move |req| {
            sent.fetch_add(1, Ordering::SeqCst);
            brain(slot, req)
        });
        Ok(Some((Box::new(MockModel::with_brain(catalog::model(CHILD).unwrap(), b)), None)))
    }
}

fn task(role: &str, task: &str) -> Value {
    json!({ "role": role, "title": task, "task": task })
}

/// 跑一回主对话：交回结果和流给界面的事件
fn go(main: &MockModel, env: &dyn Env, history: Vec<Message>, on: bool, limits: Limits) -> (Outcome, Vec<Event>) {
    // 每一回一个目录（测试并行跑，共用一本账会互相踩）
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = temp_dir(&format!("confront-{}", NEXT.fetch_add(1, Ordering::SeqCst)));
    let meter = Meter::new(&dir, 0.0);
    let events = Mutex::new(Vec::new());
    let sink = |e| events.lock().unwrap().push(e);
    let ctx = Ctx { model: main, effort: None, meter: &meter, conversation: Some(CONV), env, cancel: &AtomicBool::new(false), sink: &sink, limits };
    let toolbox = Toolbox::main();
    let system = prompt::system_chat("", &toolbox, &[], None, on);
    let out = harness::run_main(&ctx, &system, &toolbox, history, "chat", on);
    (out, events.into_inner().unwrap())
}

fn ask() -> Vec<Message> {
    vec![Message::user("A 和 B 选哪个？")]
}

/// 界面上最后看到的正文（照 `chat_live` 攒事件的样子：Reset 清掉重来）
fn shown(events: &[Event]) -> String {
    let mut text = String::new();
    for e in events {
        match e {
            Event::Text(t) => text.push_str(t),
            Event::Reset => text.clear(),
            _ => {}
        }
    }
    text
}

fn retreats(out: &Outcome) -> usize {
    out.steps.iter().filter(|s| s.text == confront::STEP && s.agent == "cite").count()
}

fn result(m: &Message, i: usize) -> (&str, bool) {
    let Part::ToolResult { output, is_error, .. } = &m.parts[i] else { panic!("没有工具结果") };
    (output, *is_error)
}

#[test]
fn a_conclusion_without_auditor_is_sent_back_and_passes_after_one_round() {
    let env = ChildEnv::new(|slot, req| {
        assert_eq!(slot, Slot::Auditor);
        assert_eq!(req.messages[0].text(), "审：推荐 A");
        Turn::text("反方：样本太小 [P12]。")
    });
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![Turn::text("[结论]\n推荐 A。"), Turn::call("delegate", task("auditor", "审：推荐 A")), Turn::text("【结论】\n\n推荐 A，但样本小 [P12]。")],
    );
    let (out, events) = go(&main, &env, ask(), true, Limits::default());
    assert_eq!(out.ending, Ending::Done);
    assert_eq!(retreats(&out), 1, "{:?}", out.steps);
    // 模型收到了程序那条话；系统提示里有标结论那一条
    let reqs = main.requests();
    assert_eq!(reqs.len(), 3);
    assert_eq!(reqs[1].messages.last().unwrap().text(), confront::NUDGE);
    assert!(reqs[0].system[0].text.contains(confront::PROMPT));
    // 放行了：反方意见一条
    assert_eq!(out.rebuttals.len(), 1);
    let r = &out.rebuttals[0];
    assert_eq!((r.round, r.text.as_str()), (1, "反方：样本太小 [P12]。"));
    assert_eq!(r.model, catalog::model(CHILD).unwrap().api_model);
    assert!(!out.unconfronted);
    assert!(events.iter().any(|e| matches!(e, Event::Rebuttal(x) if x == r)), "子代理交回时就发给界面");
    // 记号：给站主看的没有，给模型看的原样
    assert_eq!(out.text, "推荐 A，但样本小 [P12]。");
    assert_eq!(shown(&events), out.text);
    assert!(events.iter().all(|e| !matches!(e, Event::Text(t) if t.contains("结论"))), "{events:?}");
    assert!(events.contains(&Event::Reset), "退回时清掉已流出的正文");
    assert!(out.turns[0].text().starts_with("[结论]"));
    assert!(out.turns.last().unwrap().text().starts_with("【结论】"));
    // 存下的回答：正文没有记号，反方单独一块
    let body = run::reply_body(&out, "模拟", &[]);
    assert_eq!(body["paragraphs"], json!(["推荐 A，但样本小 [P12]。"]));
    assert_eq!(body["rebuttals"][0]["text"], "反方：样本太小 [P12]。");
    assert_eq!(body["rebuttals"][0]["round"], 1);
    assert!(body.get("unconfronted").is_none());
}

#[test]
fn switch_off_lets_conclusions_through_and_does_not_cap_auditors() {
    let env = ChildEnv::new(|_, req| Turn::text(format!("反方 {}", req.messages[0].text())));
    let main = MockModel::scripted(catalog::model(MAIN).unwrap(), vec![Turn::text("[结论]\n推荐 A。")]);
    let (out, events) = go(&main, &env, ask(), false, Limits::default());
    assert_eq!(main.requests().len(), 1);
    assert!(!main.requests()[0].system[0].text.contains("[结论]"), "关着时系统提示不加那一条");
    assert_eq!(retreats(&out), 0);
    assert!(!out.unconfronted);
    assert_eq!(out.text, "推荐 A。");
    assert_eq!(shown(&events), "推荐 A。");

    // 关着：auditor 派三次都跑，反方照样收
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::call("delegate", task("auditor", "一")),
            Turn::call("delegate", task("auditor", "二")),
            Turn::call("delegate", task("auditor", "三")),
            Turn::text("[结论]\n好。"),
        ],
    );
    let (out, _) = go(&main, &env, ask(), false, Limits::default());
    assert_eq!(env.sent.load(Ordering::SeqCst), 3);
    assert_eq!(out.rebuttals.iter().map(|r| (r.round, r.text.as_str())).collect::<Vec<_>>(), [(1, "反方 一"), (2, "反方 二"), (3, "反方 三")]);
}

#[test]
fn replies_without_the_mark_are_not_sent_back() {
    let env = ChildEnv::new(|_, _| panic!("不该派子代理"));
    let main = MockModel::scripted(catalog::model(MAIN).unwrap(), vec![Turn::text("找到了三篇，结论待定。")]);
    let (out, _) = go(&main, &env, ask(), true, Limits::default());
    assert_eq!(main.requests().len(), 1);
    assert_eq!(retreats(&out), 0);
    assert!(!out.unconfronted);
    assert_eq!(out.text, "找到了三篇，结论待定。");
}

#[test]
fn a_third_auditor_in_one_round_is_refused_but_workers_still_run() {
    let env = ChildEnv::new(|_, req| Turn::text(format!("交回 {}", req.messages[0].text())));
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![
            Turn::call("delegate", task("auditor", "一")),
            Turn::call("delegate", task("auditor", "二")),
            Turn::calls(vec![("delegate", task("auditor", "三")), ("delegate", task("worker", "活"))]),
            Turn::text("[结论]\n推荐 A。"),
        ],
    );
    let (out, _) = go(&main, &env, ask(), true, Limits::default());
    assert_eq!(out.ending, Ending::Done);
    assert_eq!(env.sent.load(Ordering::SeqCst), 3, "两次 auditor + 一次 worker");
    let third = &out.turns[5];
    assert_eq!(result(third, 0), (confront::TOO_MANY, true));
    let (worker, err) = result(third, 1);
    assert!(!err && worker.contains("交回 活"), "{worker}");
    assert_eq!(out.rebuttals.iter().map(|r| r.round).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(retreats(&out), 0, "派过 auditor 之后标结论就放行");

    // 同一批里三个：前两个跑，第三个不跑
    let env = ChildEnv::new(|_, req| Turn::text(format!("交回 {}", req.messages[0].text())));
    let main = MockModel::scripted(
        catalog::model(MAIN).unwrap(),
        vec![Turn::calls(vec![("delegate", task("auditor", "一")), ("delegate", task("auditor", "二")), ("delegate", task("auditor", "三"))]), Turn::text("好。")],
    );
    let (out, _) = go(&main, &env, ask(), true, Limits::default());
    assert_eq!(env.sent.load(Ordering::SeqCst), 2);
    assert_eq!(result(&out.turns[1], 2), (confront::TOO_MANY, true));
    assert_eq!(out.rebuttals.len(), 2);
}

#[test]
fn after_two_retreats_the_third_conclusion_goes_through() {
    let env = ChildEnv::new(|_, _| panic!("模型没派"));
    let main = MockModel::scripted(catalog::model(MAIN).unwrap(), vec![Turn::text("[结论]\n一稿。"), Turn::text("[结论]\n二稿。"), Turn::text("[结论]\n三稿。")]);
    let (out, events) = go(&main, &env, ask(), true, Limits::default());
    assert_eq!(main.requests().len(), 3);
    assert_eq!(retreats(&out), 2);
    assert!(out.unconfronted, "没对峙就放行了，记一笔");
    assert_eq!(out.ending, Ending::Done);
    assert_eq!(out.text, "三稿。", "退回之前写的不算回答");
    assert_eq!(shown(&events), "三稿。");
    assert_eq!(run::reply_body(&out, "模拟", &[])["unconfronted"], true);

    // 最后一轮（不许调工具）不退回
    let main = MockModel::scripted(catalog::model(MAIN).unwrap(), vec![Turn::text("[结论]\n收尾。")]);
    let (out, _) = go(&main, &env, ask(), true, Limits { rounds: 0, ..Limits::default() });
    assert_eq!(main.requests().len(), 1);
    assert_eq!(retreats(&out), 0);
    assert!(out.unconfronted);
    assert_eq!(out.text, "收尾。");
}

#[test]
fn subagent_conclusions_are_not_hooked() {
    let env = ChildEnv::new(|_, req| {
        assert!(!req.system[0].text.contains(confront::PROMPT));
        Turn::text("[结论]\n子代理的结论。")
    });
    let main = MockModel::scripted(catalog::model(MAIN).unwrap(), vec![Turn::call("delegate", task("worker", "查")), Turn::text("查完了。")]);
    let (out, _) = go(&main, &env, ask(), true, Limits::default());
    assert_eq!(env.sent.load(Ordering::SeqCst), 1, "子代理没被退回");
    assert_eq!(retreats(&out), 0);
    let (output, _) = result(&out.turns[1], 0);
    let data: Value = serde_json::from_str(output).unwrap();
    assert_eq!(data["结束"], "做完");
    assert!(data["摘要"].as_str().unwrap().starts_with("[结论]"));
    assert!(out.rebuttals.is_empty(), "worker 交回的不算反方");
}

/// 接着开的一回（ASK 卡答了以后）：这一回之前派过的 auditor 算数，轮数接着编
#[test]
fn a_resumed_round_counts_auditors_from_the_saved_turns() {
    let done = |text: &str| json!({ "摘要": text, "结束": "做完", "用量": { "模型": "qwen4-max" } });
    let history = vec![
        Message::user("A 和 B 选哪个？"),
        Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: "a".into(), name: "delegate".into(), input: task("auditor", "一"), signature: None }] },
        Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "a".into(), output: format!("{:#}", done("第一轮")), is_error: false, images: vec![] }] },
    ];
    let env = ChildEnv::new(|_, _| Turn::text("第二轮"));
    let main = MockModel::scripted(catalog::model(MAIN).unwrap(), vec![Turn::call("delegate", task("auditor", "二")), Turn::call("delegate", task("auditor", "三")), Turn::text("[结论]\n推荐 A。")]);
    let (out, _) = go(&main, &env, history.clone(), true, Limits::default());
    assert_eq!(retreats(&out), 0);
    assert_eq!(out.rebuttals.iter().map(|r| r.round).collect::<Vec<_>>(), [2]);
    assert_eq!(result(&out.turns[3], 0), (confront::TOO_MANY, true), "这一回已经两轮了");

    // 和停下的那一回并起来：反方意见照整段对话重算
    let old = json!({ "transcript": history[1..].to_vec(), "steps": [], "asks": [] });
    let ask_card = harness::Asked { card: Default::default(), call_id: "q".into(), answer: None, retired: true };
    let r = run::Resume { message: 1, results: Message { role: Role::User, parts: vec![] }, asked: ask_card };
    let merged = run::resumed(&old, &r, out, &Toolbox::main());
    assert_eq!(merged.rebuttals.iter().map(|r| (r.round, r.text.as_str())).collect::<Vec<_>>(), [(1, "第一轮"), (2, "第二轮")]);
}

/// 实时那一份：正文先编号、反方接着编，同一段同一个号
#[test]
fn live_view_numbers_rebuttals_after_the_text() {
    let runs = run::Runs::default();
    let view = Arc::new(Mutex::new(run::LiveView {
        text: "推荐 A [P12]。".into(),
        rebuttals: vec![Rebuttal { round: 1, model: "qwen4-max".into(), label: String::new(), text: "反方 [P13]，见 [P12]。".into() }],
        ..Default::default()
    }));
    runs.watch(CONV, view, Arc::default(), Arc::default());
    let v = runs.view(CONV).unwrap();
    assert_eq!(v.text, "推荐 A [1]。");
    assert_eq!(v.rebuttals[0].text, "反方 [2]，见 [1]。");
    let json = serde_json::to_value(&v).unwrap();
    assert_eq!(json["rebuttals"][0]["round"], 1);
}
