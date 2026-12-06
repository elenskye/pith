//! 2.0.0 第 16 期：深度调研（`decisions/0069`「测试」）。用 App 里的环境（`ChatEnv`：报告存进库、种进知识库），
//! 站主怎么答 ASK 卡由测试定，模型是开发版的脑子（`harness::brain` 的调查那条路）。
//! 报告本身的核对、版本、导出在 `report/tests.rs`；「先问」的关的单测在 `harness/gate.rs`。

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};

use super::tests_perms::chat_env;
use super::{env, run, store};
use crate::AppState;
use crate::db::tests::{TempDir, temp_dir};
use crate::gateway::mock::MockModel;
use crate::gateway::{Message, Part, Role as Who, SystemBlock, catalog, meter::Meter};
use crate::harness::ask::{Answer, Gate, Picked, Reply};
use crate::harness::tools::{Env, Toolbox};
use crate::harness::{self, Ctx, Ending, Event, Limits, Outcome, prompt};
use crate::kb::store::{self as kbs, Material};
use crate::paths::DataPaths;
use crate::report;

const NOW: &str = "2026-12-05T10:00:00.000Z";

/// App 里的环境；ASK 卡答几题（None：问不了），联网的记下搜了什么、不真搜
struct Surveyed<'a> {
    inner: env::ChatEnv<'a>,
    answer: Option<Answer>,
    searched: Mutex<Vec<String>>,
    asked: Mutex<usize>,
}

impl Env for Surveyed<'_> {
    fn library_search(&self, q: &str, limit: usize) -> Result<Vec<crate::harness::tools::LibHit>, String> {
        self.inner.library_search(q, limit)
    }
    fn library_item(&self, id: i64) -> Result<String, String> {
        self.inner.library_item(id)
    }
    fn kb_search(&self, q: &str, limit: usize, _vision: bool) -> Result<crate::harness::tools::KbFound, String> {
        let local = crate::local::LocalModels::new(crate::local::Mode::Off, std::path::PathBuf::from("/nonexistent"));
        env::kb_search_in(self.inner.state, &local, &[], q, limit, || {})
    }
    fn kb_read(&self, req: &crate::harness::tools::KbRead) -> Result<String, String> {
        self.inner.kb_read(req)
    }
    fn kb_chapter(&self, p: i64) -> Result<(String, String), String> {
        self.inner.kb_chapter(p)
    }
    fn web_search(&self, q: &str, _limit: usize) -> Result<(String, usize), String> {
        self.searched.lock().unwrap().push(q.into());
        Err("测试里不联网".into())
    }
    fn web_fetch(&self, _a: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        Err("测试里不联网".into())
    }
    fn ask(&self, _gate: &Gate) -> Reply {
        *self.asked.lock().unwrap() += 1;
        match &self.answer {
            Some(a) => Reply::Answered(a.clone()),
            None => Reply::Unavailable("这里问不了站主：自己判断，在回答里写明你的假设。".into()),
        }
    }
    fn evidence(&self) -> Result<String, String> {
        self.inner.evidence()
    }
    fn report_write(&self, input: &Value, seen: &report::Seen) -> Result<report::Saved, String> {
        self.inner.report_write(input, seen)
    }
    fn report_read(&self, uid: Option<&str>) -> Result<String, String> {
        self.inner.report_read(uid)
    }
    fn report_draft(&self, uid: &str) -> Result<String, String> {
        self.inner.report_draft(uid)
    }
    fn report(&self) -> Option<report::Card> {
        self.inner.report()
    }
    fn trust(&self) -> research_engine::trust::TrustTable {
        self.inner.trust()
    }
    fn saved_calcs(&self) -> report::Calcs {
        self.inner.saved_calcs()
    }
    fn change_plan(&self, tool: &str, input: &Value) -> Result<crate::harness::perms::Plan, String> {
        self.inner.change_plan(tool, input)
    }
    fn change_apply(&self, plan: &crate::harness::perms::Plan, checked: &[String]) -> Result<crate::harness::perms::Applied, String> {
        self.inner.change_apply(plan, checked)
    }
}

fn three() -> Answer {
    Answer { items: (0..3).map(|_| Picked { picked: vec!["（推荐）".into()], ..Default::default() }).collect(), ..Default::default() }
}

fn fixture(name: &str) -> (TempDir, AppState, String) {
    let dir = temp_dir(name);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    let conv = state
        .with_db(|c| {
            let kb = kbs::kb_create(c, "调查", "", NOW)?;
            kbs::material_add(c, &Material { kb, kind: "note".into(), title: "统计局公报".into(), body: "2023 年 6 月 16–24 岁城镇青年失业率是 21.3%，新口径下 2024 年 6 月是 13.2%。".into(), ..Default::default() }, NOW)?;
            store::create(c, "青年失业率", "pith", &[], None, None, NOW)
        })
        .unwrap();
    (dir, state, conv)
}

/// 照 App 的 `run::answer` 答一回：站主这一句（可以带斜杠命令）、系统提示（有报告时加那一句）、存下回答
fn answer(state: &AppState, env: &Surveyed, conv: &str, q: &str, command: Option<&str>, model: &MockModel) -> (Outcome, Value) {
    state
        .with_db(|c| {
            let v = store::get(c, conv)?;
            let you = run::you_body_with(c, &std::env::temp_dir(), &v, q, "pith", "2026-12-05", command, None, &[])?;
            store::add_message(c, conv, "you", &you, NOW)
        })
        .unwrap();
    let (v, role) = state.with_db(|c| Ok((store::get(c, conv)?, store::role_get(c, "pith")?))).unwrap();
    let mut system = prompt::system(&role);
    if let Some(card) = state.with_db(|c| report::card_of(c, conv)).unwrap() {
        system.push(SystemBlock { text: prompt::report_note(&card), cache: true });
    }
    let mut meter = Meter::new(&state.paths.root, 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = AtomicBool::new(false);
    let sink = |_e: Event| {};
    let ctx = Ctx { model, effort: None, strong: None, meter: &meter, conversation: Some(conv), env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let o = harness::run(&ctx, &system, &Toolbox::main(), run::history(&v), "chat");
    let body = state
        .with_db(|c| {
            let cites = crate::kb::cite::cites(c, &crate::kb::cite::handles(&o.text))?;
            let body = run::reply_body(&o, "模拟", None, &cites);
            run::save_reply(c, conv, "pith", None, &body, NOW)?;
            Ok(body)
        })
        .unwrap();
    (o, body)
}

fn results_of(o: &Outcome, name: &str) -> Vec<(String, bool)> {
    let mut ids = std::collections::HashMap::new();
    let mut out = Vec::new();
    for m in &o.turns {
        for p in &m.parts {
            match p {
                Part::ToolCall { call_id, name: n, .. } => {
                    ids.insert(call_id.clone(), n.clone());
                }
                Part::ToolResult { call_id, output, is_error, .. } if ids.get(call_id).map(String::as_str) == Some(name) => out.push((output.clone(), *is_error)),
                _ => {}
            }
        }
    }
    out
}

#[test]
fn a_survey_asks_first_then_writes_reviews_and_revises_the_report() {
    let (_dir, state, conv) = fixture("survey-flow");
    let cancel = AtomicBool::new(false);
    let env = Surveyed { inner: chat_env(&state, &conv, &cancel), answer: Some(three()), searched: Mutex::default(), asked: Mutex::new(0) };
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let (o, body) = answer(&state, &env, &conv, "这几年青年失业率到底怎么算的", Some("/research"), &model);
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    // 「/research」读进了技能：站主这一句前面是技能全文，命令记成技能名
    let you = state.with_db(|c| store::get(c, &conv)).unwrap().messages.into_iter().find(|m| m.author == "you").unwrap();
    assert_eq!(you.body["command"], "research:survey");
    assert!(you.body["sent"].as_str().unwrap().contains("（站主用了 /research:survey：这一回先照下面这份技能做。）"));
    // 先问三题，答了才搜（一次都没被拦）
    assert_eq!(*env.asked.lock().unwrap(), 1);
    let card = &o.asks[0].card;
    assert_eq!(card.questions.iter().map(|q| q.header.as_str()).collect::<Vec<_>>(), ["范围", "口径和时间", "用途"]);
    assert!(results_of(&o, "delegate").iter().all(|(r, err)| !err && !r.starts_with("先用 ASK 卡")), "{:?}", results_of(&o, "delegate"));
    // 计算接着编号
    let calcs: Vec<String> = results_of(&o, "calculate").into_iter().map(|r| r.0).collect();
    assert_eq!(calcs, ["C1 = 21.3 - 13.2 = 8.1", "C2 = 13.2 / 21.3 * 100 = 61.971831"]);
    // 第 1 版 → 「审」→ 第 2 版：审的意见进了第二稿
    let written = results_of(&o, "report_write");
    assert_eq!(written.len(), 2, "{written:?}");
    assert!(written.iter().all(|(r, err)| !err && r.starts_with("报告 ")), "{written:?}");
    let card = o.report.clone().unwrap();
    assert_eq!(card.version, 2);
    let review = results_of(&o, "delegate").pop().unwrap().0;
    assert!(review.contains("〔b3〕") && review.contains("结论：要改"), "{review}");
    let review_ask = model.requests().iter().find(|r| r.messages.iter().any(|m| m.text().contains(harness::crew::DRAFT_MARK))).map(|r| r.messages[0].text()).unwrap();
    assert!(review_ask.contains(&format!("（报告 {} 第 1 版", card.uid)) && review_ask.contains("这一版引到的原文"), "{review_ask}");
    let (v1, v2) = state.with_db(|c| Ok((report::store::version(c, &card.uid, Some(1))?, report::store::version(c, &card.uid, Some(2))?))).unwrap();
    let para = |d: &report::Doc, id: &str| d.blocks.iter().find(|b| b.id() == id).and_then(|b| b.texts().first().map(|t| t.to_string())).unwrap();
    assert!(para(&v1.doc, "b3").contains("明显好转"));
    assert!(para(&v2.doc, "b3").contains("审过改的") && !para(&v2.doc, "b3").contains("明显好转"));
    assert_eq!(para(&v1.doc, "b2"), para(&v2.doc, "b2"), "没挑的那一段不动");
    // 回答下面是报告卡；两版都记在这条回答上
    assert_eq!(body["report"], json!({ "uid": card.uid, "version": 2, "title": card.title, "short": card.short }));
    assert!(o.text.contains("第 2 版"), "{}", o.text);
    let msg: i64 = state.with_db(|c| c.query_row("SELECT MAX(id) FROM messages", [], |r| r.get(0)).map_err(crate::common::err)).unwrap();
    assert_eq!((v1.message_id, v2.message_id), (Some(msg), Some(msg)));
    // 种进了暂存箱（这段对话没勾库）；报告页的编号换成了 [n]，计算是一条 calc 旁注
    let view = state
        .with_db(|c| {
            let m = kbs::by_source(c, report::SOURCE, &card.uid)?.ok_or("没种进去")?;
            assert_eq!(kbs::material_get(c, &m)?.kb, kbs::inbox_ensure(c, NOW)?);
            report::render::view(c, &card.uid, None)
        })
        .unwrap();
    assert!(!view.doc.short.contains("[P") && !view.doc.short.contains("[C") && view.doc.short.contains("[1]"), "{}", view.doc.short);
    assert!(view.cites.iter().any(|x| x.kind == "calc" && x.text == "21.3 - 13.2 = 8.1"));

    // 追问「和日本比呢」：读报告 → 加一节、一张对照图；旧版本还在
    let (o, _) = answer(&state, &env, &conv, "和日本比呢", None, &model);
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    let sys = model.requests().last().unwrap().system.clone();
    assert!(sys.iter().any(|b| b.text.starts_with(prompt::REPORT_MARK) && b.text.contains(&card.uid)), "系统提示里有那一句");
    assert_eq!(results_of(&o, "report_read").len(), 1);
    assert_eq!(o.report.as_ref().map(|k| k.version), Some(3));
    let (all, v3) = state.with_db(|c| Ok((report::render::view(c, &card.uid, Some(2))?, report::render::view(c, &card.uid, None)?))).unwrap();
    assert_eq!(v3.versions.iter().map(|v| v.version).collect::<Vec<_>>(), [1, 2, 3]);
    assert_ne!(all.doc, v3.doc);
    assert!(v3.doc.blocks.iter().any(|b| matches!(b, report::Block::Heading { text, .. } if text.contains("和日本比"))));
    assert!(v3.doc.blocks.iter().any(|b| matches!(b, report::Block::Figure { kind: report::FigureKind::Compare, .. })));
    assert!(!all.doc.blocks.iter().any(|b| matches!(b, report::Block::Figure { kind: report::FigureKind::Compare, .. })), "第 2 版没变");
    assert!(results_of(&o, "web_search").is_empty() && results_of(&o, "delegate").is_empty(), "追问只改报告，不重跑调查");
}

/// 不问三题不开搜：读进技能以后先调 web_search、派「搜」「查」被拒（不算打转、不占子代理的名额、没碰联网）；
/// 题数不够不算；答了三题放行；点「跳过」也放行
#[test]
fn searching_waits_for_three_answered_questions() {
    let (_dir, state, conv) = fixture("survey-gate");
    let cancel = AtomicBool::new(false);
    let env = Surveyed { inner: chat_env(&state, &conv, &cancel), answer: None, searched: Mutex::default(), asked: Mutex::new(0) };
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&state.paths.root, 30.0, Default::default());
    meter.now = || NOW.into();
    let sink = |_e: Event| {};
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let tb = Toolbox::main();
    let you = Message::user("（今天是 2026-12-05。）\n（站主用了 /research:survey：这一回先照下面这份技能做。）\n技能 research:survey……\n\n青年失业率");
    let calls = vec![
        ("1".to_string(), "web_search".to_string(), json!({ "query": "青年失业率" })),
        ("2".to_string(), "delegate".to_string(), json!({ "kind": "search", "title": "搜", "task": "青年失业率" })),
        ("3".to_string(), "delegate".to_string(), json!({ "kind": "find", "title": "查", "task": "青年失业率" })),
        ("4".to_string(), "calculate".to_string(), json!({ "expression": "1+1" })),
    ];
    let run = |msgs: &[Message]| {
        let mut out = Outcome::default();
        let r = tb.run_all(&ctx, &calls, msgs, &mut out);
        (r, out.subagents)
    };
    let (r, subagents) = run(std::slice::from_ref(&you));
    for x in &r[..3] {
        assert!(x.is_error && x.gated && x.output.starts_with("先用 ASK 卡问站主至少三个问题（范围、口径和时间、拿来做什么）"), "{}", x.output);
    }
    assert_eq!((r[3].output.as_str(), subagents), ("C1 = 1+1 = 2", 0));
    assert!(env.searched.lock().unwrap().is_empty());
    let card = |id: &str, n: usize| Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: id.into(), name: "ask_user".into(), input: json!({ "questions": (0..n).map(|i| json!({ "question": format!("第 {i} 题"), "header": "h", "options": ["a", "b"] })).collect::<Vec<_>>() }), signature: None }] };
    let said = |id: &str, out: &str| Message { role: Who::User, parts: vec![Part::ToolResult { call_id: id.into(), output: out.into(), is_error: false, images: vec![] }] };
    // 两题不够
    let two = vec![you.clone(), card("a", 2), said("a", "站主回答了：〈h〉第 0 题 → a")];
    assert!(run(&two).0[0].gated);
    // 三题答了：放行（web_search 到了环境；「查」真派出去了）
    let three = vec![you.clone(), card("b", 3), said("b", "站主回答了：〈h〉第 0 题 → a")];
    let (r, subagents) = run(&three);
    assert!(r.iter().all(|x| !x.gated), "{:?}", r.iter().map(|x| &x.output).collect::<Vec<_>>());
    assert_eq!(env.searched.lock().unwrap().first().map(String::as_str), Some("青年失业率"), "主对话的 web_search 到了环境（「搜」的子代理也会搜）");
    assert_eq!(subagents, 2);
    assert_eq!(r[3].output, "C1 = 1+1 = 2", "这一批还没存，接着这段对话已有的编号（还没有）");
    // 点了「跳过」：一题的卡也放行
    let skipped = vec![you.clone(), card("c", 1), said("c", harness::ask::SKIPPED)];
    assert!(!run(&skipped).0[0].gated);
    // 已经有报告（追问）：不拦
    state
        .with_db(|c| report::write(c, &conv, &json!({ "action": "new", "title": "t", "short": "s", "blocks": [{ "type": "para", "text": "p" }] }), &report::Seen::default(), &Default::default(), NOW))
        .unwrap();
    assert!(!run(std::slice::from_ref(&you)).0[0].gated);

    // 一整回：问不了站主（App 外面）就停在卡上，不开搜
    let (dir2, state2, conv2) = fixture("survey-gate-run");
    let env2 = Surveyed { inner: chat_env(&state2, &conv2, &cancel), answer: None, searched: Mutex::default(), asked: Mutex::new(0) };
    let (o, _) = answer(&state2, &env2, &conv2, "青年失业率怎么算", Some("/research"), &model);
    assert_eq!(*env2.asked.lock().unwrap(), 1);
    assert!(results_of(&o, "delegate").is_empty() && env2.searched.lock().unwrap().is_empty());
    assert!(o.text.contains("问不了站主"), "{}", o.text);
    drop(dir2);
}

/// 超花钱门槛出卡：问过三题以后主对话自己调 web_search 走的就是 App 里原来的那条路（`ChatEnv::web_search` 超门槛出
/// `AskCard::spend`，「搜」的子代理超门槛不搜、报告里写明，见 `tests_tasks::search_over_the_threshold_does_not_search_and_says_so`）；
/// 这里核：问之前一次都没到环境（没出花钱的卡、没花钱），问过以后到了
#[test]
fn no_spend_card_before_the_questions() {
    let (_dir, state, conv) = fixture("survey-spend");
    let cancel = AtomicBool::new(false);
    let env = Surveyed { inner: chat_env(&state, &conv, &cancel), answer: Some(three()), searched: Mutex::default(), asked: Mutex::new(0) };
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    // 不听话的模型：读进技能就直接搜，被拒以后问三题，再搜
    let brain: crate::gateway::mock::Brain = Box::new(|req: &crate::gateway::Request| {
        use crate::gateway::mock::Turn;
        let results: Vec<String> = req.messages.iter().flat_map(|m| m.parts.iter()).filter_map(|p| if let Part::ToolResult { output, .. } = p { Some(output.clone()) } else { None }).collect();
        match results.len() {
            0 => Turn::call("web_search", json!({ "query": "青年失业率" })),
            1 => Turn::call("ask_user", json!({ "questions": [
                { "question": "范围？", "header": "范围", "options": ["a", "b"] },
                { "question": "口径？", "header": "口径", "options": ["a", "b"] },
                { "question": "用途？", "header": "用途", "options": ["a", "b"] }
            ] })),
            2 => Turn::call("web_search", json!({ "query": "青年失业率" })),
            _ => Turn::text("好。"),
        }
    });
    let model = MockModel::with_brain(spec, brain);
    let (o, _) = answer(&state, &env, &conv, "青年失业率怎么算", Some("/research"), &model);
    let searched = results_of(&o, "web_search");
    assert!(searched[0].1 && searched[0].0.starts_with("先用 ASK 卡"), "{searched:?}");
    assert!(searched[1].0.contains("测试里不联网"), "{searched:?}");
    assert_eq!(env.searched.lock().unwrap().len(), 1, "只有问过以后那一次到了环境");
}

/// 「先问」拦下以后还原样再调：照常算打转，几轮就收，不一直跑到轮数上限（每轮都是一次付费的模型调用）
#[test]
fn calling_a_gated_tool_over_and_over_is_a_loop() {
    let (_dir, state, conv) = fixture("survey-gate-loop");
    let cancel = AtomicBool::new(false);
    let env = Surveyed { inner: chat_env(&state, &conv, &cancel), answer: Some(three()), searched: Mutex::default(), asked: Mutex::new(0) };
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let brain: crate::gateway::mock::Brain = Box::new(|req: &crate::gateway::Request| {
        use crate::gateway::mock::Turn;
        if req.no_tools { Turn::text("先不搜了。") } else { Turn::call("web_search", json!({ "query": "青年失业率" })) }
    });
    let model = MockModel::with_brain(spec, brain);
    let (o, _) = answer(&state, &env, &conv, "青年失业率怎么算", Some("/research"), &model);
    assert_eq!(o.ending, Ending::Looping, "{:?}", o.note);
    assert!(model.requests().len() <= harness::LOOP_STOP as usize + 1, "{} 次", model.requests().len());
    assert!(env.searched.lock().unwrap().is_empty());
}

/// 同一批里先读后写：`report_write` 看得到同一批里已经跑完的读（还没并进对话）
#[test]
fn a_report_can_cite_what_the_same_batch_just_read() {
    let (_dir, state, conv) = fixture("survey-batch");
    let cancel = AtomicBool::new(false);
    let env = Surveyed { inner: chat_env(&state, &conv, &cancel), answer: None, searched: Mutex::default(), asked: Mutex::new(0) };
    let p: i64 = state.with_db(|c| c.query_row("SELECT MIN(id) FROM passages", [], |r| r.get(0)).map_err(crate::common::err)).unwrap();
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&state.paths.root, 30.0, Default::default());
    meter.now = || NOW.into();
    let sink = |_e: Event| {};
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let report = json!({ "action": "new", "title": "青年失业率", "short": format!("2023 年 6 月是 21.3% [P{p}]。"), "blocks": [{ "type": "para", "text": format!("旧口径 21.3% [P{p}]。") }] });
    let calls = vec![("1".to_string(), "kb_search".to_string(), json!({ "query": "青年失业率" })), ("2".to_string(), "report_write".to_string(), report)];
    let asked = Message { role: Who::Assistant, parts: calls.iter().map(|(id, n, i)| Part::ToolCall { call_id: id.clone(), name: n.clone(), input: i.clone(), signature: None }).collect() };
    let r = Toolbox::main().run_all(&ctx, &calls, &[Message::user("写报告"), asked], &mut Outcome::default());
    assert!(r[0].output.contains(&format!("[P{p}]")), "{}", r[0].output);
    assert!(!r[1].is_error && r[1].output.starts_with("报告 "), "{}", r[1].output);
}
