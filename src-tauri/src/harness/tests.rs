//! Agent 循环的测试：脚本化的模拟模型，不联网。查、算、问、交付、并行、轮数上限、打转、月上限、拒答、停。

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use serde_json::json;

use super::tools::{Env, LibHit, Toolbox};
use crate::pith_tools::{Out, ToolError};
use super::*;
use crate::db::tests::temp_dir;
use crate::gateway::catalog;
use crate::gateway::meter::Meter;
use crate::gateway::mock::{MockModel, Turn};
use crate::gateway::{GateError, Message, Part, SystemBlock};

struct FakeEnv;

impl Env for FakeEnv {
    fn engine(&self, name: &str, input: &serde_json::Value, vision: bool, _interactive: bool, _model: &str) -> Result<crate::harness::tools::Said, String> {
        let page = input.get("page").and_then(serde_json::Value::as_i64).unwrap_or(1);
        let images = if vision && name == "pdf_render" {
            vec![crate::gateway::images::Image { media_type: "image/jpeg".into(), sha256: format!("p{page}"), label: format!("PDF-3 第 {page} 页"), data: Some(std::sync::Arc::new(vec![1, 2, 3])) }]
        } else {
            Vec::new()
        };
        Ok(crate::harness::tools::Said {
            text: format!("PDF-3 第 {page} 页"),
            images,
            ..Default::default()
        })
    }

    fn pith(&self, name: &str, input: &serde_json::Value, _interactive: bool, _api_model: &str) -> Result<Out, ToolError> {
        fake_pith(name, input)
    }
}

/// 假的 Pith 自有工具：文献库两条、原文一段 P7、一页网页（参数照清单核过、补了默认值）
fn fake_pith(name: &str, input: &serde_json::Value) -> Result<Out, ToolError> {
    let input = crate::pith_tools::prepare(name, input, "mock")?;
    let fail = |m: &str| ToolError { kind: "rejected".into(), message: m.into(), hint: String::new(), retry: false, details: None };
    let out = |text: String| Ok(Out { text, data: json!({}) });
    let s = |k: &str| input[k].as_str().unwrap_or_default().to_string();
    match name {
        "pith_library_search" => {
            let q = s("q");
            let all = vec![
                LibHit { id: 1, title: "An Inquiry into the Nature and Causes of the Wealth of Nations".into(), creator: "Smith".into(), year: Some(1776), container: String::new(), item_type: "book".into(), ..Default::default() },
                LibHit { id: 2, title: "The Division of Labor Is Limited by the Extent of the Market".into(), creator: "Stigler".into(), year: Some(1951), container: "Journal of Political Economy".into(), item_type: "journalArticle".into(), ..Default::default() },
            ];
            let limit = input["limit"].as_u64().unwrap_or(10) as usize;
            let hits: Vec<LibHit> = all.into_iter().filter(|h| q.is_empty() || h.title.to_lowercase().contains(&q.to_lowercase())).take(limit).collect();
            Ok(Out { text: crate::pith_tools::library::hits_text(&q, &hits), data: json!({ "items": hits.iter().map(|h| json!({ "id": h.id })).collect::<Vec<_>>() }) })
        }
        "pith_library_item" if input["id"] == 2 => out("Stigler (1951)，JPE 59(3)。摘要：……".into()),
        "pith_library_item" => Err(fail("没有这个条目。")),
        "pith_search" => Ok(Out { text: format!("原文里和「{}」最相关的 1 段：\n\n[P7] 《国富论》 · I.iii.1 · 第 121 页\nAs it is the power of exchanging…", s("q")), data: json!({ "hits": [{ "kind": "source", "target": "P7" }] }) }),
        "pith_read_source" if s("passage") == "P7" || s("passage") == "7" => out(format!("[P6] I.ii.5\n……\n\n[P7] I.iii.1\nAs it is the power of exchanging…（{}）", s("scope"))),
        "pith_read_source" => Err(fail("没有这一段。")),
        "pith_web_fetch" => {
            let read = |text: &str| Ok(Out { text: text.into(), data: json!({ "site": "stats.example.gov" }) });
            match (s("url").as_str(), s("from").as_str()) {
                (_, "W9") => read("[W9] 后半页"),
                ("https://stats.example.gov/2024", "") => read("「2024 年公报」：\n[W8] 16-24 岁失业率 15.7%。\n（后面还有 1 段没给出：from 写 W9 接着读。）"),
                _ => Err(fail("没取到这一页：连不上。")),
            }
        }
        _ => Err(fail("测试里没有这个工具。")),
    }
}

fn spec() -> &'static catalog::ModelSpec {
    catalog::model("anthropic/claude-sonnet-5-5").unwrap()
}

fn meter(name: &str) -> Meter {
    // 每次一个自己的文件夹：几条测试共用一个名字（`go_env`）时，并行跑会互相删掉对方的账本，那一回就成了「超预算」
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut m = Meter::new(&temp_dir(&format!("{name}-{n}")), 30.0);
    m.now = || "2026-11-26T10:00:00.000Z".into();
    m
}

fn system() -> Vec<SystemBlock> {
    vec![SystemBlock { text: "规矩".into(), cache: true }]
}

struct Run {
    out: Outcome,
    events: Vec<Event>,
}

fn go(model: &MockModel, meter: &Meter, limits: Limits, cancel: bool, question: &str) -> Run {
    let events = Mutex::new(Vec::new());
    let sink = |e: Event| events.lock().unwrap().push(e);
    let cancel = AtomicBool::new(cancel);
    let ctx = Ctx {
        model,
        effort: Some("medium"),
        meter,
        conversation: Some("conv-1"),
        env: &FakeEnv,
        cancel: &cancel,
        sink: &sink,
        limits,
    };
    let out = run(&ctx, &system(), &Toolbox::main().with_all_loaded(), vec![Message::user(question)], "chat");
    Run { out, events: events.into_inner().unwrap() }
}

fn agents(steps: &[Step]) -> Vec<&str> {
    steps.iter().map(|s| s.agent.as_str()).collect()
}

#[test]
fn searches_then_answers_and_keeps_the_transcript() {
    let m = MockModel::scripted(spec(), vec![Turn { text: "我查一下。".into(), calls: vec![("pith_library_search".into(), json!({ "q": "division" }))], ..Default::default() }, Turn::text("Stigler 1951 讲过这件事。")]);
    let meter = meter("harness-basic");
    let r = go(&m, &meter, Limits::default(), false, "分工受什么限制？");
    let o = &r.out;
    assert_eq!(o.ending, Ending::Done);
    assert_eq!(o.text, "Stigler 1951 讲过这件事。");
    assert_eq!(agents(&o.steps), ["think", "lib", "write"]);
    assert!(o.steps[1].text.contains("division") && o.steps[1].text.contains("1 条"));
    // 这一回新加的：模型 → 工具结果 → 模型
    assert_eq!(o.turns.len(), 3);
    match &o.turns[1].parts[0] {
        Part::ToolResult { output, is_error, .. } => assert!(!is_error && output.contains("[条目 2] Stigler （1951）")),
        other => panic!("{other:?}"),
    }
    // 第二次请求带着第一次的全部，没有改前面的（只往后追加）
    let reqs = m.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[1].messages[..1], reqs[0].messages[..]);
    assert_eq!(reqs[0].cache_key.as_deref(), Some("conv-1"));
    assert_eq!(reqs[0].effort.as_deref(), Some("medium"));
    assert!(!reqs[1].no_tools);
    // 过程话流出来以后清掉重来；最后的回答流出来
    let reset = r.events.iter().rposition(|e| *e == Event::Reset).expect("过程话清掉了");
    let streamed: String = r.events[reset..].iter().filter_map(|e| if let Event::Text(t) = e { Some(t.as_str()) } else { None }).collect();
    assert_eq!(streamed, "Stigler 1951 讲过这件事。");
    // 每次调用记一行账（模拟的），记着对话
    let calls = meter.ledger.all().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|c| c.mock && c.purpose == "chat" && c.conversation.as_deref() == Some("conv-1")));
}

#[test]
fn read_only_tools_run_together_and_keep_their_order() {
    let m = MockModel::scripted(spec(), vec![Turn::calls(vec![("calculate", json!({ "expression": "1+1" })), ("calculate", json!({ "expression": "2*3" })), ("pith_library_item", json!({ "id": 2 })), ("calculate", json!({ "expression": "1/0" }))]), Turn::text("好了")]);
    let r = go(&m, &meter("harness-parallel"), Limits::default(), false, "算");
    let results: Vec<(String, bool)> = r.out.turns[1].parts.iter().map(|p| match p {
        Part::ToolResult { output, is_error, .. } => (output.clone(), *is_error),
        _ => panic!(),
    }).collect();
    assert_eq!(results[0], ("C1 = 1+1 = 2".into(), false));
    assert_eq!(results[1], ("C2 = 2*3 = 6".into(), false));
    assert!(results[2].0.starts_with("Stigler"));
    assert!(results[3].1 && results[3].0.contains("除数"));
    assert_eq!(agents(&r.out.steps), ["think", "compute", "compute", "lib", "write"]);
}

// ---------- ASK 卡（2.0.0 第 5 期）----------

/// 闸门照剧本答；记下每次问的时候模型已经收了几个请求、这一批的结果
struct AskEnv<'a> {
    model: &'a MockModel,
    replies: Mutex<Vec<crate::harness::ask::Reply>>,
    seen: Mutex<Vec<(usize, Vec<Part>)>>,
}

impl Env for AskEnv<'_> {
    fn pith(&self, name: &str, input: &serde_json::Value, _interactive: bool, _api_model: &str) -> Result<Out, ToolError> {
        fake_pith(name, input)
    }
    fn ask(&self, gate: &crate::harness::ask::Gate) -> crate::harness::ask::Reply {
        self.seen.lock().unwrap().push((self.model.requests().len(), gate.results.to_vec()));
        let mut r = self.replies.lock().unwrap();
        if r.is_empty() { crate::harness::ask::Reply::Interrupted } else { r.remove(0) }
    }
}

fn ask_env<'a>(model: &'a MockModel, replies: Vec<crate::harness::ask::Reply>) -> AskEnv<'a> {
    AskEnv { model, replies: Mutex::new(replies), seen: Mutex::new(Vec::new()) }
}

fn go_env(model: &MockModel, env: &dyn Env, history: Vec<Message>) -> Outcome {
    let sink = |_: Event| {};
    let cancel = AtomicBool::new(false);
    let meter = meter("harness-ask");
    let ctx = Ctx { model, effort: None, meter: &meter, conversation: Some("conv-1"), env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    run(&ctx, &system(), &Toolbox::main().with_all_loaded(), history, "chat")
}

fn card_input() -> serde_json::Value {
    json!({ "questions": [
        { "question": "先看哪一个？", "header": "方向", "multiSelect": false, "options": [{ "label": "斯密（推荐）", "description": "从分工讲起" }, { "label": "Stigler", "description": "从产业讲起", "preview": "**Stigler 1951**" }] },
        { "question": "要几段？", "header": "篇幅", "multiSelect": true, "options": [{ "label": "一段", "description": "" }, { "label": "三段", "description": "" }] }
    ] })
}

fn answer(picks: &[&[&str]]) -> crate::harness::ask::Answer {
    crate::harness::ask::Answer { skipped: false, items: picks.iter().map(|p| crate::harness::ask::Picked { picked: p.iter().map(|s| s.to_string()).collect(), ..Default::default() }).collect(), ..Default::default() }
}

fn result_of(turn: &Message, i: usize) -> (String, bool) {
    match &turn.parts[i] {
        Part::ToolResult { output, is_error, .. } => (output.clone(), *is_error),
        _ => panic!("不是工具结果"),
    }
}

#[test]
fn ask_waits_at_the_gate_then_the_same_turn_goes_on() {
    let m = MockModel::scripted(spec(), vec![Turn { text: "先问一句。".into(), calls: vec![("ask_user".into(), card_input())], ..Default::default() }, Turn::text("照你选的，从斯密讲起。")]);
    let env = ask_env(&m, vec![crate::harness::ask::Reply::Answered(answer(&[&["斯密（推荐）"], &["一段", "三段"]]))]);
    let o = go_env(&m, &env, vec![Message::user("分工")]);
    // 等的时候没有请求：问的那一刻只发过第一个
    let seen = env.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, 1, "等 ASK 的时候不发请求");
    assert!(matches!(&seen[0].1[0], Part::ToolResult { output, .. } if output == crate::harness::ask::PLACEHOLDER));
    // 答了作为工具结果回去，同一回接着写
    assert_eq!(o.ending, Ending::Done);
    assert_eq!(m.requests().len(), 2);
    assert_eq!(result_of(&o.turns[1], 0), ("站主回答了：\n〈方向〉先看哪一个？ → 斯密（推荐）\n〈篇幅〉要几段？ → 一段、三段".into(), false));
    assert!(o.text.ends_with("照你选的，从斯密讲起。"));
    assert_eq!(o.asks.len(), 1);
    assert!(o.asks[0].answer.is_some() && !o.waiting);
    assert_eq!(o.asks[0].card.questions[1].options[1].label, "三段");
    // 缓存的前缀没变：第二个请求的系统提示、工具、前面的消息和第一个一样，只往后追加
    let reqs = m.requests();
    assert_eq!(reqs[0].system, reqs[1].system);
    assert_eq!(reqs[0].tools, reqs[1].tools);
    assert_eq!(reqs[1].messages[..reqs[0].messages.len()], reqs[0].messages[..]);
    assert_eq!(reqs[1].messages.len(), reqs[0].messages.len() + 2);
    assert_eq!(agents(&o.steps), ["think", "ask", "write"]);
}

#[test]
fn stopping_while_waiting_keeps_the_card_and_the_call() {
    let m = MockModel::scripted(spec(), vec![Turn { text: "先问一句。".into(), calls: vec![("ask_user".into(), card_input()), ("calculate".into(), json!({ "expression": "1+1" }))], ..Default::default() }, Turn::text("不该走到这里")]);
    let env = ask_env(&m, vec![crate::harness::ask::Reply::Interrupted]);
    let o = go_env(&m, &env, vec![Message::user("分工")]);
    assert_eq!(o.ending, Ending::Asked);
    assert!(o.waiting);
    assert_eq!(m.requests().len(), 1, "停在卡上，不再调模型");
    // 对话停在那次调用（结果等答了以后补上）；同一批别的工具已经跑完，结果交给闸门存着
    assert_eq!(o.turns.len(), 1);
    assert_eq!(o.turns[0].tool_calls().len(), 2);
    assert_eq!(env.seen.lock().unwrap()[0].1.len(), 2);
    assert!(matches!(&env.seen.lock().unwrap()[0].1[1], Part::ToolResult { output, .. } if output == "C1 = 1+1 = 2"));
    assert!(o.asks[0].answer.is_none());
}

#[test]
fn a_retired_card_ends_the_turn_with_a_result() {
    let m = MockModel::scripted(spec(), vec![Turn { text: String::new(), calls: vec![("ask_user".into(), card_input()), ("ask_user".into(), card_input())], ..Default::default() }, Turn::text("不该走到这里")]);
    let env = ask_env(&m, vec![crate::harness::ask::Reply::Retired]);
    let o = go_env(&m, &env, vec![Message::user("分工")]);
    assert_eq!(o.ending, Ending::Asked);
    assert!(!o.waiting);
    assert_eq!(m.requests().len(), 1);
    assert_eq!(result_of(&o.turns[1], 0).0, crate::harness::ask::RETIRED);
    assert_eq!(result_of(&o.turns[1], 1).0, crate::harness::ask::NOT_SHOWN, "同一批后面那张没给站主");
    assert_eq!(env.seen.lock().unwrap().len(), 1);
    assert!(o.asks[0].retired);
}

#[test]
fn at_most_five_asks_a_turn() {
    let mut turns: Vec<Turn> = (0..6).map(|_| Turn { text: String::new(), calls: vec![("ask_user".into(), card_input())], ..Default::default() }).collect();
    turns.push(Turn::text("按假设写了。"));
    let m = MockModel::scripted(spec(), turns);
    let env = ask_env(&m, (0..6).map(|_| crate::harness::ask::Reply::Answered(answer(&[&["斯密（推荐）"], &["一段"]]))).collect());
    let o = go_env(&m, &env, vec![Message::user("分工")]);
    assert_eq!(env.seen.lock().unwrap().len(), 5, "第 6 次不再给站主");
    assert!(result_of(&o.turns[11], 0).0.contains("已经问了 5 次"));
    assert_eq!(o.ending, Ending::Done);
    assert_eq!(o.asks.len(), 5);
}

#[test]
fn the_count_carries_over_when_a_turn_resumes_and_others_cannot_ask() {
    // 接着开的一回：对话里站主那句以后已经问了 5 次
    let call = |i: usize| Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: format!("a{i}"), name: "ask_user".into(), input: card_input(), signature: None }] };
    let res = |i: usize| Message { role: Role::User, parts: vec![Part::ToolResult { call_id: format!("a{i}"), output: "站主回答了：…".into(), is_error: false, loaded: Vec::new(), images: vec![] }] };
    let mut history = vec![Message::user("分工")];
    for i in 0..5 {
        history.push(call(i));
        history.push(res(i));
    }
    assert_eq!(crate::harness::ask::asked_since_user(&history), 5);
    let m = MockModel::scripted(spec(), vec![Turn { text: String::new(), calls: vec![("ask_user".into(), card_input())], ..Default::default() }, Turn::text("好。")]);
    let env = ask_env(&m, vec![]);
    let o = go_env(&m, &env, history);
    assert!(env.seen.lock().unwrap().is_empty());
    assert!(result_of(&o.turns[1], 0).0.contains("已经问了 5 次"));
    // 问不了的地方（FakeEnv）：工具报错，让模型自己判断
    let m = MockModel::scripted(spec(), vec![Turn { text: String::new(), calls: vec![("ask_user".into(), card_input())], ..Default::default() }, Turn::text("好。")]);
    let o = go_env(&m, &FakeEnv, vec![Message::user("分工")]);
    assert!(result_of(&o.turns[1], 0).1 && result_of(&o.turns[1], 0).0.contains("问不了站主"));
}

#[test]
fn ask_card_parsing_and_answers() {
    use crate::harness::ask::{AskCard, Answer, Picked};
    let card = AskCard::parse(&card_input()).unwrap();
    assert_eq!(card.questions.len(), 2);
    assert!(card.questions[1].multi_select && card.questions[0].options[1].preview.as_deref() == Some("**Stigler 1951**"));
    // 旧的 question + options 照样认
    let old = AskCard::parse(&json!({ "question": "先看哪一个？", "options": ["斯密", "Stigler", ""] })).unwrap();
    assert_eq!(old.questions[0].options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>(), ["斯密", "Stigler"]);
    // 不合规的
    assert!(AskCard::parse(&json!({ "questions": [] })).is_err());
    assert!(AskCard::parse(&json!({ "questions": [{ "question": "x", "header": "h", "options": [{ "label": "只有一个" }] }] })).is_err());
    let long = AskCard::parse(&json!({ "questions": [{ "question": "x", "header": "一二三四五六七八九十十一十二十三", "options": ["a", "b"] }] })).unwrap();
    assert_eq!(long.questions[0].header.chars().count(), 12, "页签截到 12 个字");
    // 其他、预览下记的话、跳过
    let one = AskCard::parse(&json!({ "questions": [{ "question": "年龄段？", "header": "范围", "options": ["16–24 岁", "25–29 岁"] }] })).unwrap();
    let a = Answer { skipped: false, items: vec![Picked { picked: vec!["16–24 岁".into()], other: "再加 30–34 岁".into(), note: "按国家统计局口径".into() }], ..Default::default() };
    assert_eq!(one.result_text(&a), "站主回答了：〈范围〉年龄段？ → 16–24 岁、其他：再加 30–34 岁（记了一句：按国家统计局口径）");
    assert!(one.result_text(&Answer { skipped: true, items: vec![], ..Default::default() }).contains("跳过，直接说"));
    assert_eq!(one.result_text(&Answer::default()), "站主回答了：〈范围〉年龄段？ → （没答）");
    // 花钱的卡：只有允许 / 不要
    let spend = AskCard::spend("花钱", "识别 700 页，约 $3.5", "一次超过 $3");
    assert_eq!(spend.kind, "spend");
    assert!(crate::harness::ask::allowed(&Answer { skipped: false, items: vec![Picked { picked: vec!["允许".into()], ..Default::default() }], ..Default::default() }));
    assert!(!crate::harness::ask::allowed(&Answer { skipped: false, items: vec![Picked { picked: vec!["不要".into()], ..Default::default() }], ..Default::default() }));
}

#[test]
fn round_limit_gives_one_last_round_without_tools() {
    let n = std::sync::atomic::AtomicUsize::new(0);
    let m = MockModel::with_brain(
        spec(),
        Box::new(move |req| {
            if req.no_tools {
                return Turn::text("先写到这里。");
            }
            let i = n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Turn::call("calculate", json!({ "expression": format!("{i}+1") }))
        }),
    );
    let r = go(&m, &meter("harness-limit"), Limits { rounds: 3, ..Limits::default() }, false, "一直算");
    let reqs = m.requests();
    assert_eq!(reqs.len(), 4);
    assert_eq!(reqs.iter().map(|r| r.no_tools).collect::<Vec<_>>(), [false, false, false, true]);
    assert_eq!(r.out.ending, Ending::Limit);
    assert_eq!(r.out.text, "先写到这里。");
    assert_eq!(r.out.note, None, "界面只画结束词");
}

#[test]
fn the_same_call_with_the_same_result_is_flagged_then_wrapped_up() {
    let m = MockModel::with_brain(spec(), Box::new(|req| if req.no_tools { Turn::text("就这样吧。") } else { Turn::call("pith_library_search", json!({ "q": "smith" })) }));
    let r = go(&m, &meter("harness-loop"), Limits::default(), false, "打转");
    let outputs: Vec<String> = r.out.turns.iter().filter(|t| t.role == crate::gateway::Role::User).map(|t| match &t.parts[0] {
        Part::ToolResult { output, .. } => output.clone(),
        _ => String::new(),
    }).collect();
    assert!(!outputs[1].contains("提醒"));
    assert!(outputs[2].contains("重复 3 次"));
    assert_eq!(outputs.len(), LOOP_STOP as usize);
    assert!(m.requests().last().unwrap().no_tools);
    assert_eq!(r.out.ending, Ending::Looping);
}

#[test]
fn refusal_cancel_and_errors_end_with_a_note() {
    let m = MockModel::scripted(spec(), vec![Turn { text: String::new(), stop: Some(crate::gateway::Stop::Refusal), ..Default::default() }]);
    let r = go(&m, &meter("harness-refusal"), Limits::default(), false, "x");
    assert_eq!(r.out.ending, Ending::Refusal);
    assert_eq!(r.out.note, None, "没给原因就只有结束词");

    let m = MockModel::scripted(spec(), vec![Turn::text("不该发出去")]);
    let r = go(&m, &meter("harness-cancel"), Limits::default(), true, "x");
    assert_eq!(r.out.ending, Ending::Stopped);
    assert_eq!(r.out.note, None);
    assert!(m.requests().is_empty());

    let m = MockModel::scripted(spec(), vec![Turn { error: Some(GateError::new(crate::gateway::ErrorKind::Budget, "超过月上限")), ..Default::default() }]);
    let r = go(&m, &meter("harness-budget"), Limits::default(), false, "x");
    assert_eq!(r.out.ending, Ending::Budget);
    assert_eq!(r.out.note.as_deref(), Some("超过月上限"));

    // 参数被截断的、不认识的工具：回一个出错的结果，模型接着做
    let m = MockModel::scripted(spec(), vec![Turn::calls(vec![("calculate", json!({ crate::gateway::BAD_INPUT_KEY: "{\"expr" })), ("rm_rf", json!({}))]), Turn::text("好")]);
    let r = go(&m, &meter("harness-bad"), Limits::default(), false, "x");
    let errs: Vec<String> = r.out.turns[1].parts.iter().map(|p| if let Part::ToolResult { output, is_error: true, .. } = p { output.clone() } else { String::new() }).collect();
    assert!(errs[0].contains("不是完整的 JSON") && errs[1].contains("没有叫 rm_rf"));
    assert_eq!(r.out.ending, Ending::Done);
}

#[test]
fn knowledge_base_tools_read_a_whole_chapter() {
    let main = MockModel::scripted(
        spec(),
        vec![
            Turn::call("pith_search", json!({ "q": "分工 市场" })),
            Turn::calls(vec![("pith_read_source", json!({ "passage": "P7", "scope": "chapter" })), ("pith_read_source", json!({ "passage": "P99" }))]),
            Turn::text("分工受市场范围限制 [P7]。"),
        ],
    );
    let r = go(&main, &meter("harness-kb"), Limits::default(), false, "分工受什么限制");
    let o = &r.out;
    assert_eq!(o.ending, Ending::Done);
    let texts: Vec<(&str, &str)> = o.steps.iter().map(|s| (s.agent.as_str(), s.text.as_str())).collect();
    assert!(texts.contains(&("search", "在原文和 Studio 里找「分工 市场」：1 处")), "{texts:?}");
    assert!(texts.contains(&("read", "读了 P7 所在的整章")), "{texts:?}");
    let results = &o.turns[3].parts;
    assert!(matches!(&results[0], Part::ToolResult { output, is_error: false, .. } if output.contains("（chapter）")));
    // 没有的段落：出错的结果，模型接着做
    assert!(matches!(&results[1], Part::ToolResult { is_error: true, .. }));
    assert_eq!(o.text, "分工受市场范围限制 [P7]。");
}

#[test]
fn web_tools_fetch_and_continue() {
    let main = MockModel::scripted(
        spec(),
        vec![
            Turn::calls(vec![("pith_web_fetch", json!({ "url": "https://stats.example.gov/2024" })), ("pith_web_fetch", json!({ "url": "https://stats.example.gov/2024", "from": "W9" })), ("pith_web_fetch", json!({ "url": "https://nowhere.example" }))]),
            Turn::text("15.7% [W8]。"),
        ],
    );
    let r = go(&main, &meter("harness-web"), Limits::default(), false, "查一下 2024 年青年失业率");
    let o = &r.out;
    let texts: Vec<(&str, &str)> = o.steps.iter().map(|s| (s.agent.as_str(), s.text.as_str())).collect();
    assert!(texts.contains(&("web", "取回了 stats.example.gov 的网页")) && texts.contains(&("web", "接着读 stats.example.gov 的网页")), "{texts:?}");
    let results = &o.turns[1].parts;
    assert!(matches!(&results[0], Part::ToolResult { output, is_error: false, .. } if output.contains("[W8]")));
    assert!(matches!(&results[1], Part::ToolResult { output, is_error: false, .. } if output == "[W9] 后半页"));
    assert!(matches!(&results[2], Part::ToolResult { output, is_error: true, .. } if output.contains("没取到")));
    // 联网工具是 Pith 自有工具：Pith 的对话里搜、取、找都有（搜默认开着，花钱经确认卡）
    let names: Vec<String> = Toolbox::main().specs().into_iter().map(|t| t.name).collect();
    assert!(names.contains(&"pith_web_search".to_string()) && names.contains(&"pith_web_fetch".to_string()) && names.contains(&"pith_web_find".to_string()));
}

/// 记下工具碰外面的先后
#[derive(Default)]
struct Rec {
    log: std::sync::Arc<Mutex<Vec<String>>>,
}

impl Rec {
    fn note(&self, what: impl Into<String>) {
        self.log.lock().unwrap().push(what.into());
    }
    fn seen(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

impl Env for Rec {
    fn pith(&self, name: &str, input: &serde_json::Value, _interactive: bool, _api_model: &str) -> Result<Out, ToolError> {
        match name {
            "pith_search" => self.note(format!("kb:{}", input["q"].as_str().unwrap_or_default())),
            "pith_web_fetch" => self.note("fetch"),
            "pith_save_note" => {
                self.note("save");
                return Ok(Out { text: "已存笔记 n-20261125-0001".into(), data: json!({}) });
            }

            "pith_web_find" => {
                self.note("find");
                return Ok(Out { text: "找到 1 处".into(), data: json!({ "site": "stats.example.gov" }) });
            }
            _ => {}
        }
        fake_pith(name, input)
    }
    fn project(&self, name: &str, _i: &serde_json::Value, _v: bool, _interactive: bool) -> Result<crate::project::act::Said, String> {
        self.note(format!("project:{name}"));
        Ok(crate::project::act::Said { text: "好".into(), ..Default::default() })
    }
}

fn go_in(env: &dyn Env, model: &MockModel, meter: &Meter, question: &str) -> Outcome {
    let sink = |_e: Event| {};
    let cancel = AtomicBool::new(false);
    let ctx = Ctx { model, effort: None, meter, conversation: None, env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    run(&ctx, &system(), &Toolbox::main().with_all_loaded(), vec![Message::user(question)], "chat")
}

/// 一批里照写的顺序：改东西的调用前面的只读调用先跑完，后面的后跑（以前改东西的总是抢在同一批所有只读的前面）
#[test]
fn a_batch_runs_in_the_order_written_around_a_changing_call() {
    let env = Rec::default();
    let main = MockModel::scripted(spec(), vec![Turn::calls(vec![("pith_search", json!({ "q": "前" })), ("pith_save_note", json!({ "markdown": "笔记", "model": "deepseek-flash" })), ("pith_search", json!({ "q": "后" }))]), Turn::text("好")]);
    let o = go_in(&env, &main, &meter("harness-order"), "先查再存笔记再查");
    assert_eq!(o.ending, Ending::Done);
    assert_eq!(env.seen(), ["kb:前", "save", "kb:后"]);
    // 结果还是按调用的顺序
    assert!(matches!(&o.turns[1].parts[1], Part::ToolResult { output, .. } if output.contains("已存笔记")));
}

#[test]
fn page_images_reach_vision_models_only() {
    let script = || vec![Turn { calls: vec![("pdf_render".into(), json!({ "file": "PDF-3", "page": 5 }))], ..Default::default() }, Turn::text("图 3 是一条向下的曲线。")];
    let meter = meter("harness-images");
    let m = MockModel::scripted(spec(), script());
    let r = go(&m, &meter, Limits::default(), false, "图 3 画的是什么？");
    let Part::ToolResult { images, .. } = &r.out.turns[1].parts[0] else { panic!() };
    assert_eq!(images.len(), 1, "存下的结果带着页图");
    let sent = m.requests();
    assert!(sent[0].tools.iter().any(|t| t.name == "pdf_render"));
    assert!(matches!(&sent[1].messages.last().unwrap().parts[0], Part::ToolResult { images, .. } if images.len() == 1), "下一轮发给模型的带着图");
    assert!(r.out.steps.iter().any(|s| s.text.contains("页图")));
    // 看不了图的模型：没有 pdf_render；就算对话里有图也去掉，结果里说一声
    let blind: &'static catalog::ModelSpec = Box::leak(Box::new(catalog::ModelSpec { vision: false, ..*catalog::model("deepseek/deepseek-flash").unwrap() }));
    let ds = MockModel::scripted(blind, vec![Turn::text("好的。")]);
    let ctx_hist = vec![Message::user("图 3？"), r.out.turns[0].clone(), r.out.turns[1].clone(), Message::user("再说说")];
    let events = Mutex::new(Vec::new());
    let sink = |e: Event| events.lock().unwrap().push(e);
    let cancel = AtomicBool::new(false);
    let ctx = Ctx { model: &ds, effort: None, meter: &meter, conversation: None, env: &FakeEnv, cancel: &cancel, sink: &sink, limits: Limits::default() };
    run(&ctx, &system(), &Toolbox::main().with_all_loaded(), ctx_hist, "chat");
    let req = &ds.requests()[0];
    assert!(!req.tools.iter().any(|t| t.name == "pdf_render"));
    let Part::ToolResult { images, output, .. } = &req.messages[2].parts[0] else { panic!() };
    assert!(images.is_empty() && output.contains("看不了图"));
}

/// 真接口：推荐的能看图的模型各自调 pdf_render，看引擎画的一页样本，说出只在图里的一句（页图的编码对不对）。手动跑，约 $0.02：
/// `PITH_API_KEY_FILE=<名字=密钥 的文件> cargo test --lib -- --ignored live_page_images --nocapture`
#[test]
#[ignore]
fn live_page_images() {
    use crate::agent::secret::ApiKey;
    use crate::gateway::http::{Credential, HttpModel};
    use engine_pdf::samples::Sample;
    struct PageEnv(Vec<u8>);
    impl Env for PageEnv {
        fn engine(&self, name: &str, _input: &serde_json::Value, vision: bool, _interactive: bool, _model: &str) -> Result<crate::harness::tools::Said, String> {
            if name != "pdf_render" || !vision {
                return Err("这里只有 pdf_render。".into());
            }
            let doc = engine_pdf::Document::from_bytes(&self.0).map_err(|e| e.to_string())?;
            let img = doc.render(1, engine_pdf::ImageFormat::Jpeg, 1568).map_err(|e| e.to_string())?;
            let dir = std::env::temp_dir().join("pith-live-images");
            let image =
                crate::gateway::images::save(&dir, img.bytes, "image/jpeg", "PDF-1 第 1 页")?;
            Ok(crate::harness::tools::Said {
                text: "## 第 1 页\n（页图见附件。）".into(),
                images: vec![image],
                ..Default::default()
            })
        }
    }
    let keys = std::fs::read_to_string(std::env::var("PITH_API_KEY_FILE").expect("要设 PITH_API_KEY_FILE")).unwrap();
    let page = Sample::TextEn.source_text(1).unwrap();
    let words: Vec<String> = page.split_whitespace().take(6).map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).filter(|w| w.len() > 3).collect();
    let env = PageEnv(Sample::TextEn.generate().unwrap());
    let meter = meter("harness-live-images");
    let only = std::env::var("PITH_ONLY").unwrap_or_default();
    for (id, which) in [("openai/gpt-6.1-terra", ApiKey::Openai), ("google/gemini-helium", ApiKey::Google), ("deepseek/deepseek-flash", ApiKey::Deepseek), ("aliyun/qwen4-max", ApiKey::Aliyun), ("anthropic/claude-haiku-5-5", ApiKey::Anthropic)].into_iter().filter(|(i, _)| i.contains(only.as_str())) {
        let spec = catalog::model(id).unwrap();
        let model = HttpModel::new(spec, Credential::Key(which.find_in(&keys).expect("密钥文件里缺这一家")));
        let sink = |_e: Event| {};
        let cancel = AtomicBool::new(false);
        let ctx = Ctx { model: &model, effort: spec.default_effort, meter: &meter, conversation: None, env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
        let q = "调 pdf_render 看 PDF-1 的第 1 页，把那一页正文的前六个英文词原样抄给我。只能从页图里看。";
        let out = run(&ctx, &system(), &Toolbox::main().with_all_loaded(), vec![Message::user(q)], "chat");
        let said = out.text.to_lowercase();
        let seen = words.iter().filter(|w| said.contains(w.as_str())).count();
        println!("{id}：{:?}{}，${:.4}，对上 {seen}/{} 个词：{}", out.ending, out.note.as_deref().map(|n| format!("（{n}）")).unwrap_or_default(), out.cost_usd, words.len(), out.text.chars().take(160).collect::<String>());
        assert!(seen * 2 >= words.len(), "{id} 没看到图：{}", out.text);
    }
}


#[test]
fn load_tools_appends_in_call_order_and_restores_only_explicit_successes() {
    let tb = Toolbox::main();
    let initial = tb.specs();
    let m = MockModel::scripted(spec(), vec![
        Turn::calls(vec![
            ("load_tools", json!({"names":["txt_read","not_a_tool","pdf_render"]})),
            ("pdf_render", json!({"file":"PDF-3","page":5})),
            ("pith_library_tag", json!({"items":[1],"add":["x"]})),
        ]),
        Turn::call("load_tools", json!({"names":["pdf_render","txt_read"]})),
        Turn::call("pdf_render", json!({"file":"PDF-3","page":5})),
        Turn::text("好了"),
    ]);
    let meter = meter("load-tools");
    let ctx = Ctx {model:&m, effort:None, meter:&meter, conversation:None, env:&FakeEnv, cancel:&AtomicBool::new(false), sink:&|_|{}, limits:Limits::default()};
    let out = run(&ctx, &system(), &tb, vec![Message::user("加载")], "chat");
    let req = m.requests();
    assert_eq!(req[0].tools, initial);
    assert_eq!(&req[1].tools[..initial.len()], &initial);
    assert_eq!(req[1].tools[initial.len()..].iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["txt_read","pdf_render","pith_library_tag"]);
    assert_eq!(req[1].tools, req[2].tools);
    assert!(matches!(&out.turns[1].parts[0], Part::ToolResult {loaded, output, ..} if loaded == &["txt_read","pdf_render"] && output.contains("不认识：not_a_tool")));
    for i in [1, 2] {
        assert!(matches!(&out.turns[1].parts[i], Part::ToolResult {loaded, output, images, ..} if loaded.len() == 1 && output.contains("重新调用") && images.is_empty()));
    }
    assert!(out.asks.is_empty());
    assert!(out.changes.is_empty());
    assert!(matches!(&out.turns[5].parts[0], Part::ToolResult {images, ..} if images.len() == 1));
    let mut restored = tb.clone();
    let serialized = serde_json::to_string(&out.turns).unwrap();
    restored.restore(&serde_json::from_str::<Vec<Message>>(&serialized).unwrap());
    assert_eq!(restored.specs(), req[2].tools);
    let mut compacted = tb.clone();
    // 压缩后的历史没有前一批记录，只保留摘要与重复加载的记录。
    compacted.restore(&[Message::user("摘要提过 pith_library_tag"), out.turns[2].clone(), out.turns[3].clone()]);
    assert!(compacted.has("pdf_render") && compacted.has("txt_read") && !compacted.has("pith_library_tag"));
    let mut denied = tb.with_perms(&[("pith_library_tag".into(), perms::Level::Never)].into());
    denied.restore(&out.turns);
    assert!(!denied.has("pith_library_tag"));
    assert!(!denied.specs().iter().find(|t| t.name == "load_tools").unwrap().description.contains("pith_library_tag："));
    // Never 权限的工具不能被 load_tools 加载，也不能直接误调触发加载
    let m_denied = MockModel::scripted(spec(), vec![
        Turn::calls(vec![
            ("load_tools", json!({"names": ["pith_library_tag"]})),
            ("pith_library_tag", json!({"items": [1], "add": ["x"]})),
        ]),
        Turn::text("结束"),
    ]);
    let meter_d = self::meter("load-denied");
    let ctx_d = Ctx { model: &m_denied, effort: None, meter: &meter_d, conversation: None, env: &FakeEnv, cancel: &AtomicBool::new(false), sink: &|_| {}, limits: Limits::default() };
    let out_d = run(&ctx_d, &system(), &denied, vec![Message::user("试权限")], "chat");
    assert!(matches!(&out_d.turns[1].parts[0], Part::ToolResult { is_error: true, loaded, output, .. } if loaded.is_empty() && output.contains("不认识：pith_library_tag")));
    assert!(matches!(&out_d.turns[1].parts[1], Part::ToolResult { is_error: true, loaded, output, .. } if loaded.is_empty() && output.contains("没有叫 pith_library_tag 的工具")));
    assert!(!m_denied.requests()[1].tools.iter().any(|t| t.name == "pith_library_tag"));
}

#[test]
fn load_tools_respects_context_budget_and_consecutive_round_limit() {
    // 1) 上下文剩余空间不足时拒绝加载，工具箱与 transcript 都不记录
    let tb = Toolbox::main();
    let initial = tb.specs();
    let window = clear::window_for(spec());
    // 构造足够大的系统提示，使当前请求本身接近窗口上限，再加载重工具就会超出窗口
    let big_system = vec![SystemBlock { text: "中".repeat(window.saturating_sub(500) as usize), cache: true }];
    let m = MockModel::scripted(spec(), vec![
        Turn::call("load_tools", json!({"names": ["pith_format_spec"]})),
        Turn::text("空间不够，直接答"),
    ]);
    let meter_b = meter("load-budget");
    let ctx = Ctx { model: &m, effort: None, meter: &meter_b, conversation: None, env: &FakeEnv, cancel: &AtomicBool::new(false), sink: &|_| {}, limits: Limits::default() };
    let out = run(&ctx, &big_system, &tb, vec![Message::user("加载")], "chat");
    assert!(matches!(&out.turns[1].parts[0], Part::ToolResult { is_error: true, loaded, output, .. } if loaded.is_empty() && output.contains("上下文剩余空间不足")));
    assert_eq!(m.requests()[1].tools, initial);

    // 2) 连续 3 轮纯 load_tools：前 2 轮不扣轮数，第 3 轮附提醒并计入轮数
    let m2 = MockModel::scripted(spec(), vec![
        Turn::call("load_tools", json!({"names": ["txt_read"]})),
        Turn::call("load_tools", json!({"names": ["txt_find"]})),
        Turn::call("load_tools", json!({"names": ["pdf_outline"]})),
        Turn::text("收到提醒"),
    ]);
    let meter_r = meter("load-rounds");
    // rounds = 1：若前 2 轮也扣轮数，第 2 轮就进 no_tools 了；前 2 轮免费，第 3 轮才扣满 1 轮，第 4 轮进 no_tools 收尾
    let ctx2 = Ctx { model: &m2, effort: None, meter: &meter_r, conversation: None, env: &FakeEnv, cancel: &AtomicBool::new(false), sink: &|_| {}, limits: Limits { rounds: 1, parallel: 4 } };
    let out2 = run(&ctx2, &system(), &tb, vec![Message::user("连续加载")], "chat");
    let reqs = m2.requests();
    assert!(!reqs[0].no_tools && !reqs[1].no_tools && !reqs[2].no_tools && reqs[3].no_tools);
    assert!(matches!(&out2.turns[1].parts[0], Part::ToolResult { output, .. } if !output.contains("先用已加载的工具")));
    assert!(matches!(&out2.turns[3].parts[0], Part::ToolResult { output, .. } if !output.contains("先用已加载的工具")));
    assert!(matches!(&out2.turns[5].parts[0], Part::ToolResult { output, .. } if output.contains("先用已加载的工具")));
    assert_eq!(out2.ending, Ending::Limit);
}

#[test]
fn child_preload_is_filtered_and_small_windows_load_only_web_tools() {
    let tb = Toolbox::main().with_perms(&[("pith_library_tag".into(), perms::Level::Ask)].into());
    let mut child = tb.for_delegate().with_vision(false);
    let ignored = child.preload(&["txt_read".into(), "pith_library_tag".into(), "pdf_render".into(), "ask_user".into(), "pdf_edit".into()]);
    assert_eq!(ignored, ["pith_library_tag", "pdf_render", "ask_user", "pdf_edit"]);
    assert!(child.has("txt_read") && child.has("load_tools"));
    let tools = crate::pith_tools::access::defaults(crate::pith_tools::Family::Pith);
    for mut tb in [Toolbox::for_map(tools.clone(), &perms::Saved::new(), true), Toolbox::for_map(tools.clone(), &perms::Saved::new(), false), Toolbox::for_reader(tools, &perms::Saved::new())] {
        assert!(tb.has("load_tools"));
        let names = super::tools::ASIDE_WEB_TOOLS.map(str::to_string);
        assert!(names.iter().all(|n| !tb.has(n)));
        assert!(tb.preload(&names).is_empty());
        assert!(names.iter().all(|n| tb.has(n)));
        assert_eq!(tb.preload(&["pith_web_paper_pdf".into(), "txt_read".into()]), ["pith_web_paper_pdf", "txt_read"]);
    }
}

#[test]
fn deck_tools_follow_chat_and_delegate_permissions() {
    use super::perms::{Level, Saved};
    for name in ["pith_deck_write", "pith_deck_publish", "pith_deck_style"] {
        for (level, main, delegated) in [(Level::Never, false, false), (Level::Ask, true, false), (Level::Auto, true, true)] {
            let saved = Saved::from([(name.into(), level)]);
            let project = Toolbox::for_chat(true).with_perms(&saved).with_all_loaded();
            assert_eq!(project.has(name), main);
            assert_eq!(project.for_delegate().with_all_loaded().has(name), delegated);
            assert_eq!(Toolbox::for_chat(false).with_perms(&saved).with_all_loaded().has(name), main);
        }
    }
}

/// 普通对话的 `undo_round` 不常驻：在 load_tools 的目录里（「对话」一组），加载后才能调；子代理不给；项目里照旧常驻
#[test]
fn plain_chat_undo_round_is_on_demand() {
    let loader = |tb: &Toolbox| tb.specs().into_iter().find(|s| s.name == "load_tools").unwrap().description;
    let normal = Toolbox::main();
    assert!(!normal.has("undo_round") && !normal.specs().iter().any(|s| s.name == "undo_round"));
    assert!(loader(&normal).contains("\n对话\nundo_round："), "{}", loader(&normal));
    assert!(normal.gathers("undo_round"));
    let mut loaded = normal.clone();
    assert!(loaded.preload(&["undo_round".into()]).is_empty());
    assert!(loaded.has("undo_round"));
    let spec = loaded.specs().into_iter().find(|s| s.name == "undo_round").unwrap();
    assert!(spec.description.contains("Studio") && !spec.description.contains("项目"), "{}", spec.description);
    assert!(loaded.tools().iter().any(|t| t.name == "undo_round" && t.group == "basic"));
    assert_eq!(normal.tools().len() + 1, loaded.tools().len());
    let mut child = loaded.for_delegate();
    assert!(!child.has("undo_round") && !loader(&child).contains("undo_round"));
    assert_eq!(child.preload(&["undo_round".into()]), ["undo_round"]);
    let project = Toolbox::for_chat(true);
    assert!(project.has("undo_round") && !loader(&project).contains("undo_round："));
    let spec = project.specs().into_iter().find(|s| s.name == "undo_round").unwrap();
    assert!(spec.description.contains("项目里那一回"));
}
