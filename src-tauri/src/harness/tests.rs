//! Agent 循环的测试：脚本化的模拟模型，不联网。查、算、问、交付、并行、轮数上限、打转、月上限、拒答、停、子代理。

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use serde_json::json;

use super::tools::{Env, KbFound, KbRead, LibHit, Toolbox};
use super::*;
use crate::agent::usage::Prices;
use crate::db::tests::temp_dir;
use crate::gateway::catalog;
use crate::gateway::meter::Meter;
use crate::gateway::mock::{MockModel, Turn};
use crate::gateway::{GateError, Message, Part, SystemBlock};

struct FakeEnv;

impl Env for FakeEnv {
    fn engine(&self, name: &str, input: &serde_json::Value, vision: bool) -> Result<crate::harness::tools::Said, String> {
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

    fn library_search(&self, query: &str, limit: usize) -> Result<Vec<LibHit>, String> {
        let all = vec![
            LibHit { id: 1, title: "An Inquiry into the Nature and Causes of the Wealth of Nations".into(), creator: "Smith".into(), year: Some(1776), container: String::new(), item_type: "book".into(), ..Default::default() },
            LibHit { id: 2, title: "The Division of Labor Is Limited by the Extent of the Market".into(), creator: "Stigler".into(), year: Some(1951), container: "Journal of Political Economy".into(), item_type: "journalArticle".into(), ..Default::default() },
        ];
        Ok(all.into_iter().filter(|h| query.is_empty() || h.title.to_lowercase().contains(&query.to_lowercase())).take(limit).collect())
    }

    fn library_item(&self, id: i64) -> Result<String, String> {
        if id == 2 { Ok("Stigler (1951)，JPE 59(3)。摘要：……".into()) } else { Err("没有这个条目。".into()) }
    }

    fn kb_search(&self, query: &str, _limit: usize, _vision: bool) -> Result<KbFound, String> {
        Ok(KbFound { text: format!("知识库里和「{query}」最相关的 1 段：\n\n[P7] 《国富论》 · I.iii.1 · 第 121 页\nAs it is the power of exchanging…"), hits: 1, semantic: true, ..Default::default() })
    }

    fn kb_read(&self, req: &KbRead) -> Result<String, String> {
        match req.passage {
            Some(7) => Ok(format!("[P6] I.ii.5\n……\n\n[P7] I.iii.1\nAs it is the power of exchanging…（{}）", req.scope)),
            _ => Err("没有这一段。".into()),
        }
    }

    fn kb_chapter(&self, passage: i64) -> Result<(String, String), String> {
        if passage == 7 { Ok(("第三章".into(), "《国富论》「第三章」：\n\n[P7] I.iii.1\nAs it is the power of exchanging…".into())) } else { Err("没有这一段。".into()) }
    }

    fn web_search(&self, query: &str, _limit: usize) -> Result<(String, usize), String> {
        Ok((format!("网上搜「{query}」的 1 条（模拟搜索）：\n\n1. 示例市统计局 — stats.example.gov\n   https://stats.example.gov/2024\n"), 1))
    }

    fn web_fetch(&self, ask: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        let read = |text: &str| Ok(crate::harness::tools::WebRead { text: text.into(), site: "stats.example.gov".into(), images: Vec::new() });
        match (ask.url.as_str(), ask.from) {
            (_, Some(9)) => read("[W9] 后半页"),
            ("https://stats.example.gov/2024", None) => read("「2024 年公报」：\n[W8] 16-24 岁失业率 15.7%。\n（后面还有 1 段没给出：from 写 W9 接着读。）"),
            _ => Err("连不上".into()),
        }
    }
}

fn spec() -> &'static catalog::ModelSpec {
    catalog::model("anthropic/claude-sonnet-5-5").unwrap()
}

fn strong_spec() -> &'static catalog::ModelSpec {
    catalog::model("anthropic/claude-opus-5-5").unwrap()
}

fn meter(name: &str) -> Meter {
    // 每次一个自己的文件夹：几条测试共用一个名字（`go_env`）时，并行跑会互相删掉对方的账本，那一回就成了「超预算」
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut m = Meter::new(&temp_dir(&format!("{name}-{n}")), 30.0, Prices::default());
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

fn go(model: &MockModel, strong: Option<&MockModel>, meter: &Meter, limits: Limits, cancel: bool, question: &str) -> Run {
    let events = Mutex::new(Vec::new());
    let sink = |e: Event| events.lock().unwrap().push(e);
    let cancel = AtomicBool::new(cancel);
    let ctx = Ctx {
        model,
        effort: Some("medium"),
        strong: strong.map(|s| (s as &dyn crate::gateway::Model, Some("high"))),
        meter,
        conversation: Some("conv-1"),
        env: &FakeEnv,
        cancel: &cancel,
        sink: &sink,
        limits,
    };
    let out = run(&ctx, &system(), &Toolbox::main(), vec![Message::user(question)], "chat");
    Run { out, events: events.into_inner().unwrap() }
}

fn agents(steps: &[Step]) -> Vec<&str> {
    steps.iter().map(|s| s.agent.as_str()).collect()
}

#[test]
fn searches_then_answers_and_keeps_the_transcript() {
    let m = MockModel::scripted(spec(), vec![Turn { text: "我查一下。".into(), calls: vec![("library_search".into(), json!({ "query": "division" }))], ..Default::default() }, Turn::text("Stigler 1951 讲过这件事。")]);
    let meter = meter("harness-basic");
    let r = go(&m, None, &meter, Limits::default(), false, "分工受什么限制？");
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
    let m = MockModel::scripted(spec(), vec![Turn::calls(vec![("calculate", json!({ "expression": "1+1" })), ("calculate", json!({ "expression": "2*3" })), ("library_item", json!({ "id": 2 })), ("calculate", json!({ "expression": "1/0" }))]), Turn::text("好了")]);
    let r = go(&m, None, &meter("harness-parallel"), Limits::default(), false, "算");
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
    fn library_search(&self, q: &str, l: usize) -> Result<Vec<LibHit>, String> {
        FakeEnv.library_search(q, l)
    }
    fn library_item(&self, id: i64) -> Result<String, String> {
        FakeEnv.library_item(id)
    }
    fn kb_search(&self, q: &str, l: usize, v: bool) -> Result<KbFound, String> {
        FakeEnv.kb_search(q, l, v)
    }
    fn kb_read(&self, r: &KbRead) -> Result<String, String> {
        FakeEnv.kb_read(r)
    }
    fn kb_chapter(&self, p: i64) -> Result<(String, String), String> {
        FakeEnv.kb_chapter(p)
    }
    fn web_search(&self, q: &str, l: usize) -> Result<(String, usize), String> {
        FakeEnv.web_search(q, l)
    }
    fn web_fetch(&self, a: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        FakeEnv.web_fetch(a)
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
    let ctx = Ctx { model, effort: None, strong: None, meter: &meter, conversation: Some("conv-1"), env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    run(&ctx, &system(), &Toolbox::main(), history, "chat")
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
fn the_count_carries_over_when_a_turn_resumes_and_subagents_and_others_cannot_ask() {
    // 接着开的一回：对话里站主那句以后已经问了 5 次
    let call = |i: usize| Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: format!("a{i}"), name: "ask_user".into(), input: card_input(), signature: None }] };
    let res = |i: usize| Message { role: Role::User, parts: vec![Part::ToolResult { call_id: format!("a{i}"), output: "站主回答了：…".into(), is_error: false, images: vec![] }] };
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
    // 问不了的地方（FakeEnv、命令行）：工具报错，让模型自己判断
    let m = MockModel::scripted(spec(), vec![Turn { text: String::new(), calls: vec![("ask_user".into(), card_input())], ..Default::default() }, Turn::text("好。")]);
    let o = go_env(&m, &FakeEnv, vec![Message::user("分工")]);
    assert!(result_of(&o.turns[1], 0).1 && result_of(&o.turns[1], 0).0.contains("问不了站主"));
    // 子代理没有 ask_user
    assert!(!Toolbox::subagent().has("ask_user") && !Toolbox::subagent().has("load_skill"));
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
    let spend = AskCard::spend("花钱", "识别 110 页，约 $0.6", "一次超过 $0.5");
    assert_eq!(spend.kind, "spend");
    assert!(crate::harness::ask::allowed(&Answer { skipped: false, items: vec![Picked { picked: vec!["允许".into()], ..Default::default() }], ..Default::default() }));
    assert!(!crate::harness::ask::allowed(&Answer { skipped: false, items: vec![Picked { picked: vec!["不要".into()], ..Default::default() }], ..Default::default() }));
}

#[test]
fn a_delivery_card_is_kept_and_the_model_goes_on() {
    let m = MockModel::scripted(spec(), vec![Turn::call("deliver", json!({ "kind": "concept", "title": "分工受市场范围限制", "summary": "斯密的推理", "body": "正文" })), Turn::text("卡片在下面。")]);
    let r = go(&m, None, &meter("harness-deliver"), Limits::default(), false, "做张卡");
    assert_eq!(r.out.delivery.as_ref().map(|d| (d.kind.as_str(), d.title.as_str(), d.body.as_str())), Some(("concept", "分工受市场范围限制", "正文")));
    assert_eq!(r.out.text, "卡片在下面。");
    assert_eq!(agents(&r.out.steps), ["think", "save", "write"]);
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
    let r = go(&m, None, &meter("harness-limit"), Limits { rounds: 3, ..Limits::default() }, false, "一直算");
    let reqs = m.requests();
    assert_eq!(reqs.len(), 4);
    assert_eq!(reqs.iter().map(|r| r.no_tools).collect::<Vec<_>>(), [false, false, false, true]);
    assert_eq!(r.out.ending, Ending::Limit);
    assert_eq!(r.out.text, "先写到这里。");
    assert_eq!(r.out.note, None, "界面只画结束词");
    assert!(r.out.why().contains("上限"), "子代理没交回东西时，主模型看得到原因");
}

#[test]
fn the_same_call_with_the_same_result_is_flagged_then_wrapped_up() {
    let m = MockModel::with_brain(spec(), Box::new(|req| if req.no_tools { Turn::text("就这样吧。") } else { Turn::call("library_search", json!({ "query": "smith" })) }));
    let r = go(&m, None, &meter("harness-loop"), Limits::default(), false, "打转");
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
    let r = go(&m, None, &meter("harness-refusal"), Limits::default(), false, "x");
    assert_eq!(r.out.ending, Ending::Refusal);
    assert_eq!(r.out.note, None, "没给原因就只有结束词");
    assert!(r.out.why().contains("拒绝"));

    let m = MockModel::scripted(spec(), vec![Turn::text("不该发出去")]);
    let r = go(&m, None, &meter("harness-cancel"), Limits::default(), true, "x");
    assert_eq!(r.out.ending, Ending::Stopped);
    assert_eq!(r.out.note, None);
    assert!(m.requests().is_empty());

    let m = MockModel::scripted(spec(), vec![Turn { error: Some(GateError::new(crate::gateway::ErrorKind::Budget, "超过月上限")), ..Default::default() }]);
    let r = go(&m, None, &meter("harness-budget"), Limits::default(), false, "x");
    assert_eq!(r.out.ending, Ending::Budget);
    assert_eq!(r.out.note.as_deref(), Some("超过月上限"));

    // 参数被截断的、不认识的工具：回一个出错的结果，模型接着做
    let m = MockModel::scripted(spec(), vec![Turn::calls(vec![("calculate", json!({ crate::gateway::BAD_INPUT_KEY: "{\"expr" })), ("rm_rf", json!({}))]), Turn::text("好")]);
    let r = go(&m, None, &meter("harness-bad"), Limits::default(), false, "x");
    let errs: Vec<String> = r.out.turns[1].parts.iter().map(|p| if let Part::ToolResult { output, is_error: true, .. } = p { output.clone() } else { String::new() }).collect();
    assert!(errs[0].contains("不是完整的 JSON") && errs[1].contains("没有叫 rm_rf"));
    assert_eq!(r.out.ending, Ending::Done);
}

#[test]
fn a_subagent_reads_with_the_stronger_model_and_reports_back() {
    let main = MockModel::scripted(spec(), vec![Turn::calls(vec![("delegate", json!({ "kind": "read", "title": "读斯密", "task": "读第一篇第三章，交回要点", "materials": "I.iii.1 ……" })), ("delegate", json!({ "kind": "read", "title": "读 Stigler", "task": "读 Stigler 1951" }))]), Turn::text("两份报告都回来了。")]);
    let strong = MockModel::with_brain(strong_spec(), Box::new(|req| {
        let task = req.messages[0].text();
        if req.messages.len() == 1 { Turn::call("calculate", json!({ "expression": "1776-1951" })) } else { Turn::text(format!("报告：{}", task.chars().take(10).collect::<String>())) }
    }));
    let meter = meter("harness-sub");
    let r = go(&main, Some(&strong), &meter, Limits::default(), false, "斯密和 Stigler 怎么说");
    let o = &r.out;
    assert_eq!(o.subagents, 2);
    assert_eq!(o.text, "两份报告都回来了。");
    // 报告交回主对话
    let results = &o.turns[1].parts;
    assert!(matches!(&results[0], Part::ToolResult { output, is_error: false, .. } if output.contains("子代理「读斯密」交回的报告") && output.contains("任务：读第一篇第三章")));
    // 子代理：强一档、子代理的规矩、只有只读的工具、看不到主对话
    let sub_reqs = strong.requests();
    assert_eq!(sub_reqs.len(), 4);
    assert!(sub_reqs[0].system[0].text.contains("规矩") || sub_reqs[0].system[0].text.contains("子代理"));
    let names: Vec<&str> = sub_reqs[0].tools.iter().map(|t| t.name.as_str()).collect();
    // 1.2.0 起有只读的 PDF 工具（第 3 期起有页图）；Mathpix 花钱，子代理不给；1.3.0 起有读本机文件的 txt_*、本机识别的 pdf_ocr；
    // 2.0.0 起照引擎的清单（顺序也照它），不改文件的都给
    assert_eq!(
        names,
        ["calculate", "kb_search", "kb_read", "library_search", "library_item", "web_fetch", "web_find", "pdf_info", "pdf_read", "pdf_render", "pdf_ocr", "pdf_outline", "pdf_annotations", "pdf_fields", "pdf_objects", "pdf_find", "pdf_mathpix_quote", "txt_info", "txt_outline", "txt_read", "txt_find"]
    );
    assert_eq!(sub_reqs[0].effort.as_deref(), Some("high"));
    assert!(sub_reqs[0].messages[0].text().starts_with("任务："));
    // 状态行：派的那一格，下面是它的步骤（带它的 id）
    let bg: Vec<&Step> = o.steps.iter().filter(|s| s.agent == "bg").collect();
    assert_eq!(bg.len(), 2);
    assert!(bg[0].text.contains("Claude Opus 5.5"));
    let subs: std::collections::HashSet<&str> = o.steps.iter().filter_map(|s| s.sub.as_deref()).collect();
    assert_eq!(subs, ["s1", "s2"].into_iter().collect());
    assert!(r.events.iter().any(|e| matches!(e, Event::Step(s) if s.sub.is_some() && s.agent == "compute")));
    // 账本：主对话两次、子代理各两次，都记着这段对话
    let calls = meter.ledger.all().unwrap();
    assert_eq!(calls.iter().filter(|c| c.purpose == "chat_subagent").count(), 4);
    assert_eq!(calls.iter().filter(|c| c.purpose == "chat").count(), 2);
}

#[test]
fn subagents_are_capped_per_answer() {
    let calls: Vec<(&str, serde_json::Value)> = (0..3).map(|i| ("delegate", json!({ "kind": "read", "title": format!("第 {i} 份"), "task": "读" }))).collect();
    let main = MockModel::scripted(spec(), vec![Turn::calls(calls), Turn::text("好")]);
    let strong = MockModel::with_brain(strong_spec(), Box::new(|_| Turn::text("报告")));
    let r = go(&main, Some(&strong), &meter("harness-sub-cap"), Limits { subagents: 2, ..Limits::default() }, false, "读三份");
    assert_eq!(r.out.subagents, 2);
    assert!(matches!(&r.out.turns[1].parts[2], Part::ToolResult { output, is_error: true, .. } if output.contains("到上限")));
}

#[test]
fn knowledge_base_tools_and_a_whole_chapter_for_a_subagent() {
    let main = MockModel::scripted(
        spec(),
        vec![
            Turn::call("kb_search", json!({ "query": "分工 市场" })),
            Turn::calls(vec![("kb_read", json!({ "passage": "P7", "scope": "chapter" })), ("delegate", json!({ "kind": "read", "title": "", "task": "读这一章，交回要点", "chapter": "[P7]" })), ("kb_read", json!({ "passage": "P99" }))]),
            Turn::text("分工受市场范围限制 [P7]。"),
        ],
    );
    let strong = MockModel::with_brain(strong_spec(), Box::new(|req| Turn::text(if req.messages[0].text().contains("[P7] I.iii.1") { "报告：拿到了整章 [P7]" } else { "报告：没有整章" })));
    let r = go(&main, Some(&strong), &meter("harness-kb"), Limits::default(), false, "分工受什么限制");
    let o = &r.out;
    assert_eq!(o.ending, Ending::Done);
    let texts: Vec<(&str, &str)> = o.steps.iter().filter(|s| s.sub.is_none()).map(|s| (s.agent.as_str(), s.text.as_str())).collect();
    assert!(texts.contains(&("search", "在知识库里找「分工 市场」：1 段")), "{texts:?}");
    assert!(texts.contains(&("read", "读了 P7 所在的整章")), "{texts:?}");
    // 子代理拿到整章原文（不经主对话的上下文），标题用章名，报告里照样带编号
    assert!(texts.iter().any(|(a, t)| *a == "bg" && t.contains("第三章")), "{texts:?}");
    let results = &o.turns[3].parts;
    assert!(matches!(&results[0], Part::ToolResult { output, is_error: false, .. } if output.contains("（chapter）")));
    assert!(matches!(&results[1], Part::ToolResult { output, is_error: false, .. } if output.contains("子代理「第三章」交回的报告") && output.contains("拿到了整章 [P7]")));
    // 没有的段落：出错的结果，模型接着做
    assert!(matches!(&results[2], Part::ToolResult { is_error: true, .. }));
    assert_eq!(o.text, "分工受市场范围限制 [P7]。");
}

#[test]
fn web_tools_search_fetch_and_continue() {
    let main = MockModel::scripted(
        spec(),
        vec![
            Turn::call("web_search", json!({ "query": "2024 青年失业率" })),
            Turn::calls(vec![("web_fetch", json!({ "url": "https://stats.example.gov/2024" })), ("web_fetch", json!({ "url": "https://stats.example.gov/2024", "from": "W9" })), ("web_fetch", json!({ "url": "https://nowhere.example" }))]),
            Turn::text("15.7% [W8]。"),
        ],
    );
    let r = go(&main, None, &meter("harness-web"), Limits::default(), false, "查一下 2024 年青年失业率");
    let o = &r.out;
    let texts: Vec<(&str, &str)> = o.steps.iter().map(|s| (s.agent.as_str(), s.text.as_str())).collect();
    assert!(texts.contains(&("web", "在网上搜「2024 青年失业率」：1 条")), "{texts:?}");
    assert!(texts.contains(&("web", "取回了 stats.example.gov 的网页")) && texts.contains(&("web", "接着读 stats.example.gov 的网页")), "{texts:?}");
    let results = &o.turns[3].parts;
    assert!(matches!(&results[0], Part::ToolResult { output, is_error: false, .. } if output.contains("[W8]")));
    assert!(matches!(&results[1], Part::ToolResult { output, is_error: false, .. } if output == "[W9] 后半页"));
    assert!(matches!(&results[2], Part::ToolResult { output, is_error: true, .. } if output.contains("没取到")));
    // 联网工具在「联网」插件里；子代理能取、能找，不能搜（搜索按次计费）
    let names: Vec<String> = Toolbox::subagent().specs().into_iter().map(|t| t.name).collect();
    assert!(!names.contains(&"web_search".to_string()) && names.contains(&"web_fetch".to_string()) && names.contains(&"web_find".to_string()));
}

/// 记下工具碰外面的先后、取网页时带没带「只走本机」；给了模型就能派「工」「审」
#[derive(Default)]
struct Rec<'a> {
    log: std::sync::Arc<Mutex<Vec<String>>>,
    crew: Option<(&'a MockModel, &'a MockModel)>,
}

impl Rec<'_> {
    fn note(&self, what: impl Into<String>) {
        self.log.lock().unwrap().push(what.into());
    }
    fn seen(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

impl Env for Rec<'_> {
    fn library_search(&self, q: &str, l: usize) -> Result<Vec<LibHit>, String> {
        FakeEnv.library_search(q, l)
    }
    fn library_item(&self, id: i64) -> Result<String, String> {
        FakeEnv.library_item(id)
    }
    fn kb_search(&self, q: &str, l: usize, v: bool) -> Result<KbFound, String> {
        self.note(format!("kb:{q}"));
        FakeEnv.kb_search(q, l, v)
    }
    fn kb_read(&self, r: &KbRead) -> Result<String, String> {
        FakeEnv.kb_read(r)
    }
    fn kb_chapter(&self, p: i64) -> Result<(String, String), String> {
        FakeEnv.kb_chapter(p)
    }
    fn web_search(&self, q: &str, l: usize) -> Result<(String, usize), String> {
        self.note("search");
        FakeEnv.web_search(q, l)
    }
    fn web_fetch(&self, a: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        self.note(format!("fetch local={}", a.local));
        FakeEnv.web_fetch(a)
    }
    fn web_find(&self, _u: &str, _q: &str, _h: Option<&str>, _m: usize) -> Result<(String, String), String> {
        self.note("find");
        Ok(("找到 1 处".into(), "stats.example.gov".into()))
    }
    fn web_find_local(&self, _u: &str, _q: &str, _h: Option<&str>, _m: usize) -> Result<(String, String), String> {
        self.note("find local");
        Ok(("找到 1 处".into(), "stats.example.gov".into()))
    }
    fn project_init(&self, _r: &crate::project::init::Request) -> Result<String, String> {
        self.note("init");
        Ok("起好了。".into())
    }
    fn project(&self, name: &str, _i: &serde_json::Value, _v: bool) -> Result<crate::project::handoff::Said, String> {
        self.note(format!("project:{name}"));
        Ok(crate::project::handoff::Said { text: "好".into(), ..Default::default() })
    }
    fn project_scoped(&self, name: &str, _i: &serde_json::Value, _v: bool, _only: &[std::path::PathBuf]) -> Result<crate::project::handoff::Said, String> {
        self.note(format!("scoped:{name}"));
        Ok(crate::project::handoff::Said { text: "好".into(), ..Default::default() })
    }
    fn work_areas(&self, paths: &[String]) -> Result<Vec<std::path::PathBuf>, String> {
        Ok(paths.iter().map(std::path::PathBuf::from).collect())
    }
    fn round_diff(&self) -> Result<String, String> {
        Ok("+ 一行".into())
    }
    fn crew(&self) -> Option<crate::harness::tools::Crew<'_>> {
        self.crew.map(|(w, r)| crate::harness::tools::Crew { worker: (w as &dyn crate::gateway::Model, None), review: (r as &dyn crate::gateway::Model, None), find: (r as &dyn crate::gateway::Model, None) })
    }
}

fn go_in(env: &dyn Env, model: &MockModel, strong: Option<&MockModel>, meter: &Meter, question: &str) -> Outcome {
    let sink = |_e: Event| {};
    let cancel = AtomicBool::new(false);
    let ctx = Ctx { model, effort: None, strong: strong.map(|s| (s as &dyn crate::gateway::Model, None)), meter, conversation: None, env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    run(&ctx, &system(), &Toolbox::main(), vec![Message::user(question)], "chat")
}

/// 一批里照写的顺序：改东西的调用前面的只读调用先跑完，后面的后跑（以前改东西的总是抢在同一批所有只读的前面）
#[test]
fn a_batch_runs_in_the_order_written_around_a_changing_call() {
    let env = Rec::default();
    let main = MockModel::scripted(spec(), vec![Turn::calls(vec![("kb_search", json!({ "query": "前" })), ("project_init", json!({ "name": "新项目" })), ("kb_search", json!({ "query": "后" }))]), Turn::text("好")]);
    let o = go_in(&env, &main, None, &meter("harness-order"), "先查再起项目再查");
    assert_eq!(o.ending, Ending::Done);
    assert_eq!(env.seen(), ["kb:前", "init", "kb:后"]);
    // 结果还是按调用的顺序
    assert!(matches!(&o.turns[1].parts[1], Part::ToolResult { output, .. } if output.contains("起好了")));
}

/// 子代理取网页只在本机取、不能搜；主对话的照旧
#[test]
fn subagents_fetch_pages_locally_and_cannot_search() {
    let env = Rec::default();
    let url = "https://stats.example.gov/2024";
    let main = MockModel::scripted(spec(), vec![Turn::calls(vec![("web_fetch", json!({ "url": url })), ("web_find", json!({ "url": url, "query": "失业率" })), ("delegate", json!({ "kind": "read", "title": "读公报", "task": "读这一页" }))]), Turn::text("好")]);
    let strong = MockModel::with_brain(
        strong_spec(),
        Box::new(move |req| if req.messages.len() == 1 { Turn::calls(vec![("web_fetch", json!({ "url": url })), ("web_find", json!({ "url": url, "query": "失业率" })), ("web_search", json!({ "query": "失业率" }))]) } else { Turn::text("报告") }),
    );
    go_in(&env, &main, Some(&strong), &meter("harness-sub-web"), "读公报");
    let mut seen = env.seen();
    seen.sort();
    assert_eq!(seen, ["fetch local=false", "fetch local=true", "find", "find local"], "子代理没有搜");
    // 工具箱里没有 web_search：模型硬调也只拿到一句「没有这个工具」
    let back = &strong.requests()[1].messages[2].parts;
    assert!(matches!(&back[2], Part::ToolResult { output, is_error: true, .. } if output.contains("没有叫 web_search 的工具")), "{back:?}");
    // 环境这一层也把着：三种子代理都搜不了，「审」只有读的五个，读报告的碰不到项目
    use crate::harness::crew::{Crewed, Scoped};
    let read = Scoped { inner: &env, kind: Crewed::Read };
    let review = Scoped { inner: &env, kind: Crewed::Review };
    let work = Scoped { inner: &env, kind: Crewed::Work(vec!["src".into()]) };
    for e in [&read, &review, &work] {
        assert!(e.web_search("x", 3).is_err());
        assert!(matches!(e.ask(&crate::harness::ask::Gate { card: &AskCard::default(), call_id: "c", out: &Outcome::default(), results: &[] }), crate::harness::ask::Reply::Unavailable(_)));
    }
    let empty = json!({});
    assert!(read.project("read_file", &empty, false).is_err());
    assert!(review.project("read_file", &empty, false).is_ok() && review.project("write_file", &empty, false).is_err() && review.project("bash_run", &empty, false).is_err() && review.project("undo_round", &empty, false).is_err());
    assert!(work.project("write_file", &empty, false).is_ok());
    assert_eq!(env.seen()[4..], ["project:read_file", "scoped:write_file"]);
}

/// 同一批里又派「工」又派「审」：「审」等「工」做完再开始，写在前面也一样
#[test]
fn a_reviewer_in_the_same_batch_waits_for_the_workers() {
    let log = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
    let (a, b) = (log.clone(), log.clone());
    let worker = MockModel::with_brain(
        spec(),
        Box::new(move |_| {
            std::thread::sleep(std::time::Duration::from_millis(150));
            a.lock().unwrap().push("工做完".into());
            Turn::text("改好了")
        }),
    );
    let reviewer = MockModel::with_brain(
        strong_spec(),
        Box::new(move |_| {
            b.lock().unwrap().push("审开始".into());
            Turn::text("没毛病")
        }),
    );
    let env = Rec { crew: Some((&worker, &reviewer)), ..Default::default() };
    let main = MockModel::scripted(spec(), vec![Turn::calls(vec![("delegate", json!({ "kind": "review", "title": "审一遍", "task": "看改动" })), ("delegate", json!({ "kind": "work", "title": "改", "task": "改 src", "paths": ["src"] }))]), Turn::text("好")]);
    let o = go_in(&env, &main, None, &meter("harness-review-after-work"), "改完审一遍");
    assert_eq!(*log.lock().unwrap(), ["工做完", "审开始"]);
    assert!(matches!(&o.turns[1].parts[0], Part::ToolResult { output, .. } if output.contains("「审」「审一遍」交回的报告")), "结果还是按调用的顺序");
}

#[test]
fn an_answer_written_alongside_the_delivery_card_is_kept() {
    // DeepSeek 的样子：查完，整篇回答和交付卡写在同一轮，最后一轮只说一句「上面放了交付卡」
    let main = MockModel::scripted(
        spec(),
        vec![
            Turn { text: "我先查一下。".into(), calls: vec![("library_search".into(), json!({ "query": "Smith" }))], ..Default::default() },
            Turn { text: "「看不见的手」只出现在 IV.ii.9。\n\n上下文在讲对外贸易。".into(), calls: vec![("deliver".into(), json!({ "kind": "answer", "title": "看不见的手", "summary": "出处" }))], ..Default::default() },
            Turn::text("上面放了一张交付卡。"),
        ],
    );
    let r = go(&main, None, &meter("harness-answer-with-card"), Limits::default(), false, "看不见的手在哪");
    assert_eq!(r.out.text, "「看不见的手」只出现在 IV.ii.9。\n\n上下文在讲对外贸易。\n\n上面放了一张交付卡。");
    // 过程话（跟着查的）清掉了，跟着交付卡写的没清
    let resets = r.events.iter().filter(|e| matches!(e, Event::Reset)).count();
    assert_eq!(resets, 1);
}

#[test]
fn page_images_reach_vision_models_only() {
    let script = || vec![Turn { calls: vec![("pdf_render".into(), json!({ "file": "PDF-3", "page": 5 }))], ..Default::default() }, Turn::text("图 3 是一条向下的曲线。")];
    let meter = meter("harness-images");
    let m = MockModel::scripted(spec(), script());
    let r = go(&m, None, &meter, Limits::default(), false, "图 3 画的是什么？");
    let Part::ToolResult { images, .. } = &r.out.turns[1].parts[0] else { panic!() };
    assert_eq!(images.len(), 1, "存下的结果带着页图");
    let sent = m.requests();
    assert!(sent[0].tools.iter().any(|t| t.name == "pdf_render"));
    assert!(matches!(&sent[1].messages.last().unwrap().parts[0], Part::ToolResult { images, .. } if images.len() == 1), "下一轮发给模型的带着图");
    assert!(r.out.steps.iter().any(|s| s.text.contains("页图")));
    // DeepSeek：没有 pdf_render；就算对话里有图也去掉，结果里说一声
    let ds = MockModel::scripted(catalog::model("deepseek/deepseek-flash").unwrap(), vec![Turn::text("好的。")]);
    let ctx_hist = vec![Message::user("图 3？"), r.out.turns[0].clone(), r.out.turns[1].clone(), Message::user("再说说")];
    let events = Mutex::new(Vec::new());
    let sink = |e: Event| events.lock().unwrap().push(e);
    let cancel = AtomicBool::new(false);
    let ctx = Ctx { model: &ds, effort: None, strong: None, meter: &meter, conversation: None, env: &FakeEnv, cancel: &cancel, sink: &sink, limits: Limits::default() };
    run(&ctx, &system(), &Toolbox::main(), ctx_hist, "chat");
    let req = &ds.requests()[0];
    assert!(!req.tools.iter().any(|t| t.name == "pdf_render"));
    let Part::ToolResult { images, output, .. } = &req.messages[2].parts[0] else { panic!() };
    assert!(images.is_empty() && output.contains("看不了图"));
}

/// 真接口：三家能看图的模型各自调 pdf_render，看引擎画的一页样本，说出只在图里的一句（页图的编码对不对）。手动跑，约 $0.02：
/// `PITH_API_KEY_FILE=<名字=密钥 的文件> cargo test --lib -- --ignored live_page_images --nocapture`
#[test]
#[ignore]
fn live_page_images() {
    use crate::agent::secret::ApiKey;
    use crate::gateway::http::{Credential, HttpModel};
    use engine_pdf::samples::Sample;
    struct PageEnv(Vec<u8>);
    impl Env for PageEnv {
        fn library_search(&self, _q: &str, _l: usize) -> Result<Vec<LibHit>, String> {
            Ok(Vec::new())
        }
        fn library_item(&self, _id: i64) -> Result<String, String> {
            Err("没有".into())
        }
        fn kb_search(&self, _q: &str, _l: usize, _v: bool) -> Result<KbFound, String> {
            Ok(KbFound::default())
        }
        fn kb_read(&self, _r: &KbRead) -> Result<String, String> {
            Err("没有".into())
        }
        fn kb_chapter(&self, _p: i64) -> Result<(String, String), String> {
            Err("没有".into())
        }
        fn web_search(&self, _q: &str, _l: usize) -> Result<(String, usize), String> {
            Err("没有".into())
        }
        fn web_fetch(&self, _a: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
            Err("没有".into())
        }
        fn engine(&self, name: &str, _input: &serde_json::Value, vision: bool) -> Result<crate::harness::tools::Said, String> {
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
    for (id, which) in [("anthropic/claude-haiku-5-5", ApiKey::Anthropic), ("openai/gpt-6-luna", ApiKey::Openai), (std::env::var("PITH_GEMINI").ok().and_then(|g| catalog::model(&g).map(|m| m.id)).unwrap_or("google/gemini-4-argon"), ApiKey::Google)].into_iter().filter(|(i, _)| i.contains(only.as_str())) {
        let spec = catalog::model(id).unwrap();
        let model = HttpModel::new(spec, Credential::Key(which.find_in(&keys).expect("密钥文件里缺这一家")), None).unwrap();
        let sink = |_e: Event| {};
        let cancel = AtomicBool::new(false);
        let ctx = Ctx { model: &model, effort: spec.default_effort, strong: None, meter: &meter, conversation: None, env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
        let q = "调 pdf_render 看 PDF-1 的第 1 页，把那一页正文的前六个英文词原样抄给我。只能从页图里看。";
        let out = run(&ctx, &system(), &Toolbox::main(), vec![Message::user(q)], "chat");
        let said = out.text.to_lowercase();
        let seen = words.iter().filter(|w| said.contains(w.as_str())).count();
        println!("{id}：{:?}{}，${:.4}，对上 {seen}/{} 个词：{}", out.ending, out.note.as_deref().map(|n| format!("（{n}）")).unwrap_or_default(), out.cost_usd, words.len(), out.text.chars().take(160).collect::<String>());
        assert!(seen * 2 >= words.len(), "{id} 没看到图：{}", out.text);
    }
}

/// 「工」「审」（2.0.0 第 7 期）：没有问题卡、不能再派、不能交付、没有按次计费的搜索；「审」只读、不能跑命令
#[test]
fn workers_and_reviewers_cannot_ask_delegate_or_spend() {
    let worker = Toolbox::worker(false);
    let reviewer = Toolbox::reviewer();
    for t in [&worker, &reviewer] {
        for name in ["ask_user", "delegate", "deliver", "load_skill", "web_search", "undo_round", "handoff_write", "takeover_read", "inbox_plant", "propose_skill", "project_init"] {
            assert!(!t.has(name), "{name}");
        }
        assert!(t.has("read_file") && t.has("search_text"));
    }
    assert!(worker.has("write_file") && worker.has("write_patch") && worker.has("bash_run"));
    assert!(!reviewer.has("write_file") && !reviewer.has("write_patch") && !reviewer.has("bash_run") && !reviewer.has("apply_patch"));
    assert!(Toolbox::worker(true).has("apply_patch") && !Toolbox::worker(true).has("write_patch"));
}

/// 提醒（2.0.0 第 7 期，源自 Peck 的 `loop.rs` 的 nudge）：能改文件的一回，过半还没改提醒一次、快到上限提醒收尾一次；只读的一回不提醒
#[test]
fn nudges_once_at_half_without_changes_and_once_near_the_limit() {
    let notes = |toolbox: Toolbox| {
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
        let meter = meter("harness-nudge");
        let cancel = AtomicBool::new(false);
        let ctx = Ctx { model: &m, effort: None, strong: None, meter: &meter, conversation: Some("conv-1"), env: &FakeEnv, cancel: &cancel, sink: &|_| {}, limits: Limits { rounds: 10, ..Limits::default() } };
        let o = run(&ctx, &system(), &toolbox, vec![Message::user("改一下")], "chat");
        o.turns.iter().flat_map(|t| t.parts.iter()).filter_map(|p| match p {
            Part::ToolResult { output, .. } => output.split_once("（提醒：").map(|(_, n)| n.chars().take(13).collect::<String>()),
            _ => None,
        }).collect::<Vec<_>>()
    };
    assert_eq!(notes(Toolbox::for_chat(true)), ["已经 5 轮了，一个文件还", "离这一回的轮数上限还剩 2"]);
    assert!(notes(Toolbox::main()).is_empty());
}
