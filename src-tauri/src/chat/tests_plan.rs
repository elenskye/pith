//! 2.0.0 第 11 期：任务清单、`@` 旧对话（`decisions/0061` 第 11 期的测试清单）。一回之内清旧工具结果的在 `harness::clear`。

use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use serde_json::json;

use super::tests::DbEnv;
use super::{compact, evidence, refs, run, store};
use crate::db::tests::memory_db;
use crate::gateway::{Message, Part, Role as Who, catalog, meter::Meter, mock::MockModel};
use crate::harness::{self, Ctx, Ending, Event, Limits, PlanItem, prompt, tools::Toolbox};
use crate::kb::store::{self as kbs, Material};

const NOW: &str = "2026-12-05T10:00:00.000Z";

/// 带一个对话 uid 的环境：`conversation_read` 照 App 里的走 `refs::read`
struct RefEnv {
    db: DbEnv,
    me: String,
}

impl crate::harness::tools::Env for RefEnv {
    fn library_search(&self, query: &str, limit: usize) -> Result<Vec<crate::harness::tools::LibHit>, String> {
        self.db.library_search(query, limit)
    }
    fn library_item(&self, id: i64) -> Result<String, String> {
        self.db.library_item(id)
    }
    fn kb_search(&self, query: &str, limit: usize, vision: bool) -> Result<crate::harness::tools::KbFound, String> {
        self.db.kb_search(query, limit, vision)
    }
    fn kb_read(&self, req: &crate::harness::tools::KbRead) -> Result<String, String> {
        self.db.kb_read(req)
    }
    fn kb_chapter(&self, passage: i64) -> Result<(String, String), String> {
        self.db.kb_chapter(passage)
    }
    fn web_search(&self, query: &str, limit: usize) -> Result<(String, usize), String> {
        self.db.web_search(query, limit)
    }
    fn web_fetch(&self, ask: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        self.db.web_fetch(ask)
    }
    fn conversation_read(&self, uid: &str) -> Result<(String, String), String> {
        let c = self.db.0.lock().unwrap();
        refs::read(&c, &store::get(&c, &self.me)?, uid)
    }
}

fn kb_with_note(c: &Connection) -> i64 {
    let kb = kbs::kb_create(c, "读书", "", NOW).unwrap();
    kbs::material_add(c, &Material { kb, kind: "note".into(), title: "读书笔记".into(), body: "分工受市场范围的限制，市场太小，人就不会专做一行。".into(), ..Default::default() }, NOW).unwrap();
    c.query_row("SELECT MIN(id) FROM passages", [], |r| r.get(0)).unwrap()
}

/// 用开发版的脑子答一回，收下发出来的事件
fn answer(env: &RefEnv, uid: &str, q: &str, refs: &[refs::Ref]) -> (harness::Outcome, Vec<Event>) {
    {
        let c = env.db.0.lock().unwrap();
        let conv = store::get(&c, uid).unwrap();
        let you = run::you_body_with(&c, &std::env::temp_dir(), &conv, q, "pith", "2026-12-05", None, None, refs).unwrap();
        store::add_message(&c, uid, "you", &you, NOW).unwrap();
    }
    let conv = store::get(&env.db.0.lock().unwrap(), uid).unwrap();
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&crate::db::tests::temp_dir("chat-plan"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let events = Mutex::new(Vec::new());
    let sink = |e: Event| events.lock().unwrap().push(e);
    let role = store::role_get(&env.db.0.lock().unwrap(), "pith").unwrap();
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &meter, conversation: Some(uid), env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let o = harness::run(&ctx, &prompt::system(&role), &Toolbox::main(), run::history(&conv), "chat");
    let cites = crate::kb::cite::cites(&env.db.0.lock().unwrap(), &crate::kb::cite::handles(&o.text)).unwrap();
    let body = run::reply_body(&o, spec.label, None, &cites);
    run::save_reply(&env.db.0.lock().unwrap(), uid, "pith", None, &body, NOW).unwrap();
    (o, events.into_inner().unwrap())
}

#[test]
fn the_plan_ticks_one_item_at_a_time_and_stays_out_of_the_ledger() {
    let c = memory_db();
    kb_with_note(&c);
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    let env = RefEnv { db: DbEnv(Mutex::new(c)), me: uid.clone() };
    let (o, events) = answer(&env, &uid, "分几步找一找分工受什么限制", &[]);
    assert_eq!(o.ending, Ending::Done);
    let plans: Vec<Vec<PlanItem>> = events.into_iter().filter_map(|e| if let Event::Plan(p) = e { Some(p) } else { None }).collect();
    assert_eq!(plans.len(), 4, "列一次、勾三次");
    for p in &plans {
        assert!(p.iter().filter(|i| i.status == "in_progress").count() <= 1, "{p:?}");
    }
    assert_eq!(plans[0][0].status, "in_progress");
    assert!(o.plan.iter().all(|i| i.status == "completed") && o.plan.len() == 3);
    assert!(o.text.contains("三步都做完了"), "{}", o.text);
    // 状态行里没有「列清单」这一格
    assert!(!o.steps.iter().any(|s| s.text.is_empty()), "{:?}", o.steps);
    // 存下的回答带清单；证据账里没有它
    let c = env.db.0.lock().unwrap();
    let conv = store::get(&c, &uid).unwrap();
    let last = conv.messages.last().unwrap();
    assert_eq!(last.body["plan"].as_array().unwrap().len(), 3);
    let ledger = evidence::list(&c, &uid).unwrap();
    assert!(!ledger.is_empty() && ledger.iter().all(|e| e.tool != "update_plan"), "{ledger:?}");
}

/// 一段以前的对话：问了一句、读了一段、引了它、做了一张交付卡
fn old_conversation(c: &Connection, p: i64) -> String {
    let uid = store::create(c, "斯密为什么说分工受市场范围限制", "pith", &[], None, None, NOW).unwrap();
    store::add_message(c, &uid, "you", &json!({ "text": "斯密为什么说分工受市场范围限制？", "role": "pith", "sent": "x" }), NOW).unwrap();
    let turns = vec![
        Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: "k".into(), name: "kb_search".into(), input: json!({ "query": "分工" }), signature: None }] },
        Message { role: Who::User, parts: vec![Part::ToolResult { call_id: "k".into(), output: format!("[P{p}] 分工受市场范围的限制"), is_error: false, images: vec![] }] },
        Message { role: Who::Assistant, parts: vec![Part::Text { text: format!("因为市场小就养不起专做一行的人 [P{p}]。") }] },
    ];
    let body = json!({ "paragraphs": ["因为市场小就养不起专做一行的人 [1]。"], "transcript": turns, "delivery": { "kind": "note", "title": "市场范围", "desc": "一句话", "body": "市场越大，分工越细。" } });
    run::save_reply(c, &uid, "pith", None, &body, NOW).unwrap();
    uid
}

#[test]
fn only_named_conversations_can_be_read_and_their_citations_still_open() {
    let c = memory_db();
    let p = kb_with_note(&c);
    let old = old_conversation(&c, p);
    let other = old_conversation(&c, p);
    let me = store::create(&c, "接着聊", "pith", &[], None, None, NOW).unwrap();
    let before: Vec<(i64, String)> = c.prepare("SELECT id, body FROM messages ORDER BY id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();

    // 没点名：读不了（不是翻全部历史的口子）
    store::add_message(&c, &me, "you", &json!({ "text": "上次那个", "sent": "上次那个" }), NOW).unwrap();
    assert!(refs::read(&c, &store::get(&c, &me).unwrap(), &old).unwrap_err().contains("只能读站主"));

    // 点名了：站主的原话、最后的回答（原来的编号）、交付卡、证据账
    let named = refs::Ref { kind: "chat".into(), uid: old.clone(), title: "斯密为什么说分工受市场范围限制".into() };
    let conv = store::get(&c, &me).unwrap();
    let you = run::you_body_with(&c, &std::env::temp_dir(), &conv, "接着上次的说", "pith", "2026-12-05", None, None, std::slice::from_ref(&named)).unwrap();
    assert!(you["sent"].as_str().unwrap().contains(&format!("uid: {old}")) && you["refs"][0]["uid"] == old.as_str());
    store::add_message(&c, &me, "you", &you, NOW).unwrap();
    let (title, text) = refs::read(&c, &store::get(&c, &me).unwrap(), &old).unwrap();
    assert_eq!(title, "斯密为什么说分工受市场范围限制");
    assert!(text.contains("1. 斯密为什么说分工受市场范围限制？"), "{text}");
    assert!(text.contains(&format!("养不起专做一行的人 [P{p}]")), "回答里是原来的编号：{text}");
    assert!(text.contains("### 市场范围") && text.contains("市场越大，分工越细"));
    assert!(text.contains("证据账") && text.contains(&format!("[P{p}]")));
    assert!(!crate::kb::cite::cites(&c, &crate::kb::cite::handles(&text)).unwrap().is_empty(), "带进来的编号点得开");
    // 另一段没点名的照样读不了；只读：库里一行没变
    assert!(refs::read(&c, &store::get(&c, &me).unwrap(), &other).is_err());
    let after: Vec<(i64, String)> = c.prepare("SELECT id, body FROM messages WHERE conversation_id <> (SELECT id FROM conversations WHERE uid = ?1) ORDER BY id").unwrap().query_map([&me], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
    assert_eq!(after, before);

    // 点名的删了：说一句删了
    store::delete(&c, &old).unwrap();
    assert!(refs::read(&c, &store::get(&c, &me).unwrap(), &old).unwrap_err().contains("已经删了"));
}

/// `@` 旧对话：证据账和站主的原话、最后的回答一样只看那段对话看着的那一支；换回原来那一支才列它读过的
#[test]
fn a_named_conversation_lists_only_the_evidence_of_the_branch_it_shows() {
    let c = memory_db();
    let p = kb_with_note(&c);
    let old = old_conversation(&c, p);
    let first = store::get(&c, &old).unwrap().messages[0].position;
    store::add_variant(&c, &old, first, "换个问法", &json!({ "text": "换个问法", "role": "pith", "sent": "换个问法" }), NOW).unwrap();
    run::save_reply(&c, &old, "pith", None, &json!({ "paragraphs": ["没读原文的回答"] }), NOW).unwrap();
    assert!(evidence::list(&c, &old).unwrap().iter().any(|e| e.key == format!("P{p}")), "库里的账还记着那一支读的");
    let me = store::create(&c, "接着聊", "pith", &[], None, None, NOW).unwrap();
    let named = refs::Ref { kind: "chat".into(), uid: old.clone(), title: "斯密为什么说分工受市场范围限制".into() };
    let conv = store::get(&c, &me).unwrap();
    let you = run::you_body_with(&c, &std::env::temp_dir(), &conv, "接着上次的说", "pith", "2026-12-05", None, None, std::slice::from_ref(&named)).unwrap();
    store::add_message(&c, &me, "you", &you, NOW).unwrap();
    let read = || refs::read(&c, &store::get(&c, &me).unwrap(), &old).unwrap().1;
    let text = read();
    assert!(text.contains("换个问法") && text.contains("没读原文的回答"), "{text}");
    assert!(!text.contains("证据账") && !text.contains(&format!("[P{p}]")), "丢掉的那一支读的不列：{text}");
    store::show_variant(&c, &old, first).unwrap();
    let text = read();
    assert!(text.contains("证据账") && text.contains(&format!("[P{p}]")), "{text}");
}

/// 项目里的对话 `@` 别的项目的对话：照样读得到，照样只读（两个项目、两段对话一行没变）
#[test]
fn a_project_conversation_reads_another_projects_conversation_read_only() {
    use crate::project::store as projects;
    let c = memory_db();
    let p = kb_with_note(&c);
    let made = |name: &str, slug: &str| projects::insert(&c, &projects::New { name: name.into(), slug: slug.into(), kind: Some("research".into()), root: format!("/fixture/Studio/{slug}"), ..Default::default() }, NOW).unwrap();
    let (a, b) = (made("论文", "thesis"), made("读书会", "wn-club"));
    let old = old_conversation(&c, p);
    projects::set_conversation(&c, &old, Some(&b)).unwrap();
    let me = store::create(&c, "写论文", "pith", &[], None, None, NOW).unwrap();
    projects::set_conversation(&c, &me, Some(&a)).unwrap();
    let rows = |c: &Connection| -> Vec<(i64, String)> { c.prepare("SELECT id, body FROM messages WHERE conversation_id = (SELECT id FROM conversations WHERE uid = ?1) ORDER BY id").unwrap().query_map([&old], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect() };
    let projects_of = |c: &Connection| (projects::of_conversation(c, &old).unwrap().map(|p| p.uid), projects::of_conversation(c, &me).unwrap().map(|p| p.uid), projects::list(c).unwrap().len());
    let (before, owners) = (rows(&c), projects_of(&c));

    let named = refs::Ref { kind: "chat".into(), uid: old.clone(), title: "斯密为什么说分工受市场范围限制".into() };
    let conv = store::get(&c, &me).unwrap();
    let you = run::you_body_with(&c, &std::env::temp_dir(), &conv, "接着那边的说", "pith", "2026-12-05", None, Some("（项目的环境）"), std::slice::from_ref(&named)).unwrap();
    store::add_message(&c, &me, "you", &you, NOW).unwrap();
    let (_, text) = refs::read(&c, &store::get(&c, &me).unwrap(), &old).unwrap();
    assert!(text.contains(&format!("养不起专做一行的人 [P{p}]")) && text.contains("证据账"), "{text}");
    assert_eq!(rows(&c), before, "那段对话一行没变");
    assert_eq!(projects_of(&c), owners, "两段对话还在各自的项目里");
    assert_eq!(owners, (Some(b), Some(a), 2));
}

#[test]
fn the_dev_brain_reads_the_named_conversation_with_the_tool() {
    let c = memory_db();
    let p = kb_with_note(&c);
    let old = old_conversation(&c, p);
    let me = store::create(&c, "接着聊", "pith", &[], None, None, NOW).unwrap();
    let env = RefEnv { db: DbEnv(Mutex::new(c)), me: me.clone() };
    let named = refs::Ref { kind: "chat".into(), uid: old, title: "斯密为什么说分工受市场范围限制".into() };
    let (o, _) = answer(&env, &me, "接着上次的说", &[named]);
    assert!(o.steps.iter().any(|s| s.agent == "read" && s.text.starts_with("读了以前的「斯密")), "{:?}", o.steps);
    assert!(o.text.contains("读了那一段") && o.text.contains(&format!("[P{p}]")), "{}", o.text);
}

#[test]
fn compaction_hands_open_plan_items_to_the_writer_but_does_not_keep_the_plan_verbatim() {
    let c = memory_db();
    let uid = store::create(&c, "长", "pith", &[], None, None, NOW).unwrap();
    for n in 0..3 {
        store::add_message(&c, &uid, "you", &json!({ "text": format!("第{n}问"), "sent": format!("第{n}问") }), NOW).unwrap();
        let plan = json!([{ "content": "读第二篇综述", "status": if n == 2 { "in_progress" } else { "completed" } }, { "content": "写对照表", "status": "pending" }]);
        let turns = vec![Message { role: Who::Assistant, parts: vec![Part::Text { text: format!("第{n}答") }] }];
        run::save_reply(&c, &uid, "pith", None, &json!({ "paragraphs": [format!("第{n}答")], "transcript": turns, "plan": plan }), NOW).unwrap();
    }
    store::add_message(&c, &uid, "you", &json!({ "text": "第三问", "sent": "第三问" }), NOW).unwrap();
    let seen: Arc<Mutex<String>> = Arc::default();
    let s2 = seen.clone();
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(
        spec,
        Box::new(move |req| {
            *s2.lock().unwrap() = req.messages.iter().map(Message::text).collect::<Vec<_>>().join("\n");
            crate::gateway::mock::Turn::text("## 目标\n弄清。\n## 还没做的\n照清单。")
        }),
    );
    let mut meter = Meter::new(&crate::db::tests::temp_dir("compact-plan"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let w = compact::Writer { model: &model, meter: &meter, cancel: &cancel };
    let db = Mutex::new(c);
    assert!(compact::compact(&db, &uid, &w, 1, &|_: &str| false).unwrap().is_some());
    let input = seen.lock().unwrap().clone();
    // 压到的最后一回（第 2 问那回）清单两项都没做完
    assert!(input.contains("任务清单还没做完的：读第二篇综述；写对照表"), "{input}");
    let c = db.into_inner().unwrap();
    let block = &store::get(&c, &uid).unwrap().summaries[0].block;
    assert!(!block.contains("读第二篇综述") && !block.contains("写对照表"), "清单不原样留：{block}");
}

/// 每次读都交回很长的一段（一回之内清旧工具结果用）
struct FatEnv;

impl crate::harness::tools::Env for FatEnv {
    fn library_search(&self, _: &str, _: usize) -> Result<Vec<crate::harness::tools::LibHit>, String> {
        Ok(Vec::new())
    }
    fn library_item(&self, _: i64) -> Result<String, String> {
        Err("没有".into())
    }
    fn kb_search(&self, _: &str, _: usize, _: bool) -> Result<crate::harness::tools::KbFound, String> {
        Err("没有".into())
    }
    fn kb_read(&self, req: &crate::harness::tools::KbRead) -> Result<String, String> {
        Ok(format!("[P{}] {}", req.passage.unwrap_or(0), "长".repeat(8_000)))
    }
    fn kb_chapter(&self, _: i64) -> Result<(String, String), String> {
        Err("没有".into())
    }
    fn web_search(&self, _: &str, _: usize) -> Result<(String, usize), String> {
        Err("没有".into())
    }
    fn web_fetch(&self, _: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        Err("没有".into())
    }
}

#[test]
fn a_long_round_clears_old_tool_results_past_the_price_step_and_keeps_the_transcript() {
    // Haiku 过 10 万整条换价：读 30 次、每次八千字（一章的上限上下），中途要清
    let spec = catalog::model("anthropic/claude-haiku-5-5").unwrap();
    assert_eq!(harness::clear::step_of(spec), 100_000);
    let sent: Arc<Mutex<Vec<String>>> = Arc::default();
    let s2 = sent.clone();
    let model = MockModel::with_brain(
        spec,
        Box::new(move |req| {
            let all = req.messages.iter().flat_map(|m| &m.parts).map(|p| if let Part::ToolResult { output, .. } = p { output.clone() } else { String::new() }).collect::<String>();
            s2.lock().unwrap().push(all);
            let reads = req.messages.iter().flat_map(|m| &m.parts).filter(|p| matches!(p, Part::ToolCall { .. })).count();
            if reads < 30 { crate::gateway::mock::Turn::call("kb_read", json!({ "passage": format!("P{}", reads + 1) })) } else { crate::gateway::mock::Turn::text(format!("读完了 [P1] [P30]，共 {reads} 段。")) }
        }),
    );
    let mut meter = Meter::new(&crate::db::tests::temp_dir("chat-clear"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sink = |_e: Event| {};
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &meter, conversation: None, env: &FatEnv, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let role = store::role_get(&memory_db(), "pith").unwrap();
    let o = harness::run(&ctx, &prompt::system(&role), &Toolbox::subagent(), vec![Message::user("把这三十段都读一遍")], "chat");
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    let cleared = o.steps.iter().filter(|s| s.text.starts_with("腾了地方")).count();
    assert!(cleared >= 1, "{:?}", o.steps);
    // 每一行写的是那一次新收起的份数：没有「收起 0 份」，加起来不超过读过的段数
    let each: Vec<usize> = o.steps.iter().filter_map(|s| s.text.strip_prefix("腾了地方：收起 ")?.split(' ').next()?.parse().ok()).collect();
    assert!(each.iter().all(|n| *n > 0) && each.iter().sum::<usize>() <= 30, "{each:?}");
    let sent = sent.lock().unwrap();
    let last = sent.last().unwrap();
    assert!(last.contains("〔较早的这份 kb_read 结果已从上下文里收起") && last.contains("[P1]"), "清掉的带着编号");
    // 每次发出去的都在台阶以下（估的，留一成余量）；清过的下一次照样清着（水位只往前走）
    for (a, b) in sent.iter().zip(sent.iter().skip(1)) {
        let n = |s: &str| s.matches("〔较早的这份").count();
        assert!(n(b) >= n(a));
    }
    assert!(sent.iter().all(|s| crate::agent::usage::estimate_tokens(s) < 100_000), "没有一次过台阶");
    // 存下的 transcript 原样：每份结果都是全文
    let full = o.turns.iter().flat_map(|m| &m.parts).filter(|p| matches!(p, Part::ToolResult { output, .. } if output.chars().count() > 8_000)).count();
    assert_eq!(full, 30);
    assert!(cleared <= 6, "成批清、不每轮清：{cleared}");
}
