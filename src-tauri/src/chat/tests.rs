//! 对话、角色、知识库（fresh）。升级、导出恢复带上这几张表：`transfer/tests.rs` 的 rich_library 调 `sample`。

use rusqlite::Connection;
use serde_json::json;

use super::{env, run};
use super::store::{self, Role};
use crate::kb::store::{self as kbs, Material};
use crate::db::tests::memory_db;

const NOW: &str = "2026-11-25T10:00:00.000Z";

/// 样本：一个知识库、两份材料（一份指回调查）、一段对话（问了一句、存了回答）、一个改过的内置角色、一个新建的角色
pub(crate) fn sample(c: &Connection) {
    let kb = kbs::kb_create(c, "读《国富论》", "斯密 1776", NOW).unwrap();
    kbs::material_add(c, &Material { kb: kb.clone(), kind: "excerpt".into(), title: "Stigler 1951 的摘抄".into(), body: "行业年轻时，企业什么都自己做；分工受市场范围限制。".into(), stage: 1, ..Default::default() }, NOW).unwrap();
    let conv = store::create(c, "斯密为什么说分工受市场范围限制？", "companion", std::slice::from_ref(&kb), None, None, NOW).unwrap();
    store::add_message(c, &conv, "you", &json!({ "text": "斯密为什么说分工受市场范围限制？" }), NOW).unwrap();
    let reply = json!({ "steps": [{ "agent": "think", "text": "想了想" }, { "agent": "write", "text": "写好了" }], "paragraphs": ["因为分工靠交换。"], "cites": [], "transcript": [{ "role": "assistant", "parts": [{ "type": "text", "text": "因为分工靠交换。" }] }] });
    store::add_message(c, &conv, "companion", &reply, NOW).unwrap();
    // 2.0.0 第 13 期：一件做完的后台的活
    let ask = crate::harness::crew::TaskAsk { kind: crate::harness::crew::Crewed::Read, title: "读 Stigler".into(), task: "读 Stigler 1951".into(), ask: "任务：读 Stigler 1951".into() };
    super::tasks::insert(c, &conv, "T-sample", &ask, NOW).unwrap();
    super::tasks::land(c, "T-sample", &super::tasks::Done { status: "done", report: "行业年轻时企业什么都自己做。".into(), note: String::new(), cost_usd: 0.01, steps: Vec::new() }, NOW).unwrap();
    kbs::material_add(c, &Material { kb, kind: "answer".into(), title: "分工受市场范围限制".into(), body: "演示".into(), conversation: Some(conv), ..Default::default() }, NOW).unwrap();
    store::role_save(c, &Role { name: "审稿人".into(), mark: "审".into(), line: "只挑最要紧的".into(), ..store::role_get(c, "reviewer").unwrap() }, NOW).unwrap();
    store::role_save(c, &Role { uid: String::new(), name: "导师".into(), mark: String::new(), line: "看大方向".into(), prompt: String::new(), model: "step".into(), avatar: String::new(), builtin: false, edited: false }, NOW).unwrap();
    // 2.0.0 第 15 期：这段对话换过的预设
    store::set_preset(c, &conv_of(c, "companion"), Some("qwen")).unwrap();
}

fn conv_of(c: &Connection, role: &str) -> String {
    c.query_row("SELECT uid FROM conversations WHERE role_uid = ?1 ORDER BY id LIMIT 1", [role], |r| r.get(0)).unwrap()
}

#[test]
fn roles_builtin_edit_reset_and_custom() {
    let c = memory_db();
    let names: Vec<String> = store::roles_list(&c).unwrap().into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["Picky", "伴读", "审稿人", "编辑", "编码"]);

    let edited = store::role_save(&c, &Role { line: "说话再短一点".into(), ..store::role_get(&c, "reviewer").unwrap() }, NOW).unwrap();
    assert!(edited.builtin && edited.edited);
    assert_eq!(store::roles_list(&c).unwrap().len(), 5, "改内置的不多出一个");

    // 预设必填（第 15 期）：空的、没有的存不了；内置的没设过的是「日常」
    let blank = Role { uid: String::new(), name: "导师".into(), mark: String::new(), line: String::new(), prompt: String::new(), model: String::new(), avatar: String::new(), builtin: false, edited: false };
    assert_eq!(store::role_save(&c, &blank, NOW).unwrap_err(), "角色要挑一个预设。");
    assert_eq!(store::role_save(&c, &Role { model: "没有的".into(), ..blank.clone() }, NOW).unwrap_err(), "没有这个预设。");
    assert_eq!(store::roles_list(&c).unwrap().len(), 5, "存不了的没存进去");
    assert!(store::roles_list(&c).unwrap().iter().all(|r| r.model == crate::gateway::presets::DAILY));
    let mine = store::role_save(&c, &Role { model: "step".into(), ..blank }, NOW).unwrap();
    assert_eq!(mine.model, "step");
    assert_eq!(mine.mark, "导", "没给头像字就用名字的第一个字");
    assert!(!mine.builtin);
    assert_eq!(store::roles_list(&c).unwrap().last().unwrap().uid, mine.uid);
    assert!(store::role_save(&c, &Role { name: " ".into(), ..mine.clone() }, NOW).is_err());

    store::role_delete(&c, "reviewer").unwrap();
    let back = store::role_get(&c, "reviewer").unwrap();
    assert!(!back.edited && back.line == "专挑刺", "内置的删掉就是改回默认");
    store::role_delete(&c, &mine.uid).unwrap();
    assert!(store::role_get(&c, &mine.uid).is_err());
}

#[test]
fn history_replays_what_was_sent_and_the_transcripts() {
    use crate::gateway::{Message, Part, Role as Who};
    let c = memory_db();
    let kb = kbs::kb_create(&c, "读《国富论》", "", NOW).unwrap();
    let uid = store::create(&c, "分工", "pith", std::slice::from_ref(&kb), None, None, NOW).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    // 站主这一句：给人看的和发给模型的分开存；@ 请了别的角色就在开头说
    let you = run::you_body(&c, &std::env::temp_dir(), &conv, "分工受什么限制？", "reviewer", "2026-11-26", None).unwrap();
    assert_eq!(you["text"], "分工受什么限制？");
    let sent = you["sent"].as_str().unwrap();
    assert!(sent.starts_with("（今天是 2026-11-26；这一问勾了知识库：读《国富论》。）") && sent.contains("「审稿人」") && sent.ends_with("分工受什么限制？"));
    store::add_message(&c, &uid, "you", &you, NOW).unwrap();
    // Pith 的一回：问了一张问题卡（停在工具结果上）
    let turns = vec![
        Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: "c1".into(), name: "ask_user".into(), input: json!({ "question": "哪一个？" }), signature: None }] },
        Message { role: Who::User, parts: vec![Part::ToolResult { call_id: "c1".into(), output: "问题卡已经给站主了。".into(), is_error: false, images: vec![] }] },
    ];
    store::add_message(&c, &uid, "reviewer", &json!({ "paragraphs": [], "transcript": turns }), NOW).unwrap();
    // 1.0.x 的演示回答不进
    store::add_message(&c, &uid, "pith", &json!({ "mock": true, "paragraphs": ["演示"] }), NOW).unwrap();
    store::add_message(&c, &uid, "you", &json!({ "text": "斯密", "sent": "（今天是 2026-11-26。）\n\n斯密" }), NOW).unwrap();
    let h = run::history(&store::get(&c, &uid).unwrap());
    assert_eq!(h.len(), 3);
    assert_eq!(h[0].text(), sent);
    // 回答问题卡的那一句并进工具结果那一条（几家都认）
    assert_eq!(h[2].role, Who::User);
    assert!(matches!(&h[2].parts[0], Part::ToolResult { .. }));
    assert_eq!(h[2].text(), "（今天是 2026-11-26。）\n\n斯密");

    // 给界面的：去掉只给模型看的
    let ui = run::for_ui(store::get(&c, &uid).unwrap(), true);
    assert!(ui.running);
    assert!(ui.messages.iter().all(|m| m.body.get("sent").is_none() && m.body.get("transcript").is_none()));
}

/// 文献库查询给 Agent 用（测试里直接连一个库）
pub(super) struct DbEnv(pub(super) std::sync::Mutex<Connection>);

impl crate::harness::tools::Env for DbEnv {
    fn library_search(&self, query: &str, limit: usize) -> Result<Vec<crate::harness::tools::LibHit>, String> {
        env::search_library(&self.0.lock().unwrap(), query, limit)
    }
    fn library_item(&self, id: i64) -> Result<String, String> {
        env::describe_item(&self.0.lock().unwrap(), id)
    }
    fn kb_search(&self, query: &str, limit: usize, _vision: bool) -> Result<crate::harness::tools::KbFound, String> {
        let local = crate::local::LocalModels::new(crate::local::Mode::Off, std::path::PathBuf::from("/nonexistent"));
        env::kb_search_in(&self.0, &local, &[], query, limit, || {})
    }
    fn kb_read(&self, req: &crate::harness::tools::KbRead) -> Result<String, String> {
        crate::kb::read::read(&self.0.lock().unwrap(), req)
    }
    fn kb_chapter(&self, passage: i64) -> Result<(String, String), String> {
        crate::kb::read::chapter_for_subagent(&self.0.lock().unwrap(), passage, false)
    }
    fn web_search(&self, _query: &str, _limit: usize) -> Result<(String, usize), String> {
        Err("测试里不联网".into())
    }
    fn web_fetch(&self, _ask: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        Err("测试里不联网".into())
    }
}

#[test]
fn two_turns_with_the_dev_brain_replay_cleanly() {
    use crate::gateway::{catalog, meter::Meter, mock::MockModel};
    use crate::harness::{self, Ctx, Ending, Limits, prompt, tools::Toolbox};
    let c = memory_db();
    let item = crate::edit::item_create(&c, "book", None).unwrap();
    crate::edit::items_set_field(&c, &[item], "title", "An Inquiry into the Nature and Causes of the Wealth of Nations").unwrap();
    crate::search::rebuild(&c).ok();
    let kb = kbs::kb_create(&c, "读书", "", NOW).unwrap();
    kbs::material_add(&c, &Material { kb, kind: "note".into(), title: "读书笔记".into(), body: "Wealth of Nations 讲什么：分工、交换和市场。".into(), ..Default::default() }, NOW).unwrap();
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    let env = DbEnv(std::sync::Mutex::new(c));
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&crate::db::tests::temp_dir("chat-two-turns"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sink = |_e: harness::Event| {};
    let role = store::role_get(&env.0.lock().unwrap(), "pith").unwrap();
    let mut histories = Vec::new();
    let mut turns = Vec::new();
    for (n, q) in ["Wealth of Nations 讲什么？", "(120-100)/100 是多少"].iter().enumerate() {
        {
            let c = env.0.lock().unwrap();
            let conv = store::get(&c, &uid).unwrap();
            let you = run::you_body(&c, &std::env::temp_dir(), &conv, q, "pith", "2026-11-26", None).unwrap();
            store::add_message(&c, &uid, "you", &you, NOW).unwrap();
        }
        let conv = store::get(&env.0.lock().unwrap(), &uid).unwrap();
        let history = run::history(&conv);
        histories.push(history.clone());
        let ctx = Ctx { model: &model, effort: Some("medium"), strong: None, meter: &meter, conversation: Some(&uid), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
        let o = harness::run(&ctx, &prompt::system(&role), &Toolbox::main(), history, "chat");
        assert_eq!(o.ending, Ending::Done, "第 {} 句", n + 1);
        assert!(o.text.contains("模拟回答"));
        assert!(o.delivery.is_some());
        turns.push(o.turns.clone());
        let cites = crate::kb::cite::cites(&env.0.lock().unwrap(), &crate::kb::cite::handles(&o.text)).unwrap();
        let body = run::reply_body(&o, spec.label, None, &cites);
        store::add_message(&env.0.lock().unwrap(), &uid, "pith", &body, NOW).unwrap();
        assert!(o.steps.iter().any(|s| s.agent == "search" && s.text.starts_with("在知识库里找")), "{:?}", o.steps);
        if n == 0 {
            // 真的查了库里的那一条；知识库里找到的那一段换成了 [1]、页边注是它
            assert!(o.steps.iter().any(|s| s.agent == "lib" && s.text.contains("1 条")), "{:?}", o.steps);
            assert_eq!(cites.len(), 1, "{}", o.text);
            assert!(cites[0].text.contains("Wealth of Nations") && cites[0].kind == "笔记");
            assert!(body["paragraphs"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains("[1]")));
            assert!(body["delivery"]["body"].as_str().unwrap().contains("出处：\n[1] 《读书笔记》"));
        } else {
            assert!(o.steps.iter().any(|s| s.agent == "compute" && s.text.contains("= 0.2")), "{:?}", o.steps);
        }
    }
    // 第二句发出去时：第一句（原样）+ 第一回的全部（原样）+ 第二句，只往后追加
    let mut expected = histories[0].clone();
    expected.extend(turns[0].clone());
    assert_eq!(histories[1][..expected.len()], expected[..]);
    assert_eq!(histories[1].len(), expected.len() + 1);
    assert!(histories[1].last().unwrap().text().ends_with("(120-100)/100 是多少"));
}

#[test]
fn reply_body_has_paragraphs_cards_and_the_transcript() {
    use crate::harness::{AskCard, Asked, Delivery, Ending, Outcome, Step};
    let o = Outcome {
        text: "第一段。\n\n  第二段 **要点**。\n\n".into(),
        steps: vec![Step::new("think", "想了想")],
        asks: vec![Asked { card: AskCard::parse(&json!({ "question": "先看哪一个？", "options": ["斯密"] })).unwrap(), call_id: "c1".into(), answer: None, retired: false }],
        waiting: true,
        delivery: Some(Delivery { kind: "concept".into(), title: "分工".into(), desc: "一句话".into(), body: String::new(), url: String::new() }),
        ending: Ending::Asked,
        cost_usd: 0.012,
        ..Default::default()
    };
    let b = run::reply_body(&o, "Claude Sonnet 5.5", Some(("kb1", "读《国富论》")), &[]);
    assert_eq!(b["paragraphs"], json!(["第一段。", "第二段 **要点**。"]));
    assert_eq!(b["asks"][0]["card"]["questions"][0]["options"][0]["label"], "斯密");
    assert_eq!(b["waiting"], true);
    assert_eq!(b["delivery"]["meta"], "概念卡 • Claude Sonnet 5.5");
    assert_eq!(b["delivery"]["kb"]["name"], "读《国富论》");
    assert_eq!(b["ending"], "asked");
    assert!(b["transcript"].is_array());
}

#[test]
fn conversation_messages_stage_and_link() {
    let c = memory_db();
    let uid = store::create(&c, "  一个很长很长的问题，  超过四十个字的话标题要截短，不然对话历史里放不下，所以要截短一点才好看  ", "pith", &[], None, None, NOW).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    assert!(conv.title.ends_with("……") && conv.title.chars().count() == 42);
    for i in 0..6 {
        store::add_message(&c, &uid, "you", &json!({ "text": i }), &format!("2026-11-25T10:00:0{i}.000Z")).unwrap();
    }
    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(conv.messages.iter().map(|m| m.position).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
    assert_eq!(conv.stage, 1, "照料多了就长");
    assert_eq!(conv.updated_at, "2026-11-25T10:00:05.000Z");

    store::link(&c, &uid, "research", "RUN1", NOW).unwrap();
    assert_eq!(store::by_ref(&c, "research", "RUN1").unwrap(), Some(uid.clone()));
    assert_eq!(store::ensure_for_ref(&c, "research", "RUN1", "x", NOW).unwrap(), uid);
    store::rename(&c, &uid, "改个名").unwrap();
    assert_eq!(store::get(&c, &uid).unwrap().title, "改个名");
    store::delete(&c, &uid).unwrap();
    assert!(store::get(&c, &uid).is_err());
    assert!(store::link(&c, &uid, "research", "RUN1", NOW).is_err());
}

#[test]
fn history_lists_old_runs_until_they_get_a_conversation() {
    let dir = crate::db::tests::temp_dir("chat-history");
    let c = memory_db();
    let q = crate::research::store::question_create(&c, research_engine::fixture::QUESTION, "2026-11-12T08:59:00.000Z").unwrap();
    let first = crate::research::store::tests::investigate(&c, q, "01JRESEARCHRUN000000000001", 1, None);
    crate::research::store::tests::investigate(&c, q, "01JRESEARCHRUN000000000002", 2, Some(&first));
    let item = crate::edit::item_create(&c, "book", None).unwrap();
    crate::concept::tests::sample(&c, &dir, item);

    let list = store::list(&c).unwrap();
    let research: Vec<_> = list.iter().filter(|s| s.skill.as_deref() == Some("research")).collect();
    assert_eq!(research.len(), 1, "一个问题一条");
    assert_eq!(research[0].ref_uid.as_deref(), Some("01JRESEARCHRUN000000000002"), "连最新的那次");
    assert!(research[0].uid.is_none());
    let concept = list.iter().filter(|s| s.skill.as_deref() == Some("concept")).count();
    assert!(concept >= 1);

    let uid = store::ensure_for_ref(&c, "research", "01JRESEARCHRUN000000000002", &research[0].title, NOW).unwrap();
    let list = store::list(&c).unwrap();
    let research: Vec<_> = list.iter().filter(|s| s.skill.as_deref() == Some("research")).collect();
    assert_eq!(research.len(), 1, "有了对话就不再重复列");
    assert_eq!(research[0].uid.as_deref(), Some(uid.as_str()));

    // 能种进知识库的：两份文本、做完的调查、研究的卡片
    let cand = kbs::candidates(&c).unwrap();
    assert_eq!(cand.iter().filter(|m| m.kind == "full").count(), 2);
    assert_eq!(cand.iter().filter(|m| m.kind == "report").count(), 1);
    assert!(cand.iter().any(|m| m.kind == "concept" && m.source_ref.as_deref().is_some_and(|r| r.contains('#'))));
}

#[test]
fn sample_round_trips() {
    let c = memory_db();
    sample(&c);
    assert_eq!(store::list(&c).unwrap().len(), 1);
    assert_eq!(kbs::materials(&c, None).unwrap().len(), 2);
    assert_eq!(store::roles_list(&c).unwrap().len(), 6, "自带的五个加样本里的一个");
}

#[test]
fn code_fences_keep_their_blank_lines() {
    let t = "改成这样：\n\n```python\nimport csv\n\n\nprint(1)\n```\n\n好了。\n\n~~~\na\n\nb\n~~~";
    assert_eq!(super::run::paragraphs(t), ["改成这样：", "```python\nimport csv\n\n\nprint(1)\n```", "好了。", "~~~\na\n\nb\n~~~"]);
    // 没收尾的围栏：后面整段都算代码
    assert_eq!(super::run::paragraphs("看：\n\n```\nx\n\ny"), ["看：", "```\nx\n\ny"]);
    assert_eq!(super::run::paragraphs("一段\n\n\n两段"), ["一段", "两段"]);
}

// ---------- 等着的 ASK 卡（2.0.0 第 5 期）----------

/// 一段停在 ASK 卡上的对话（闸门存下的样子）：站主一句、停在那次调用的一条、`chat_asks` 一行
fn waiting_conv(c: &Connection) -> (String, crate::gateway::Message) {
    use crate::gateway::{Message, Part, Role as Who};
    use crate::harness::{AskCard, Asked, Ending, Outcome, Step};
    let card = AskCard::parse(&json!({ "questions": [{ "question": "先看哪一个？", "header": "方向", "multiSelect": false, "options": [{ "label": "斯密", "description": "" }, { "label": "Stigler", "description": "" }] }] })).unwrap();
    let call = Message {
        role: Who::Assistant,
        parts: vec![
            Part::Text { text: "先问一句。".into() },
            Part::ToolCall { call_id: "a1".into(), name: "ask_user".into(), input: json!({}), signature: None },
            Part::ToolCall { call_id: "c1".into(), name: "calculate".into(), input: json!({ "expression": "1+1" }), signature: None },
        ],
    };
    let results = vec![
        Part::ToolResult { call_id: "a1".into(), output: crate::harness::ask::PLACEHOLDER.into(), is_error: false, images: vec![] },
        Part::ToolResult { call_id: "c1".into(), output: "1+1 = 2".into(), is_error: false, images: vec![] },
    ];
    let uid = store::create(c, "分工", "pith", &[], None, None, NOW).unwrap();
    store::add_message(c, &uid, "you", &json!({ "text": "分工", "sent": "（今天是 2026-12-03。）\n\n分工" }), NOW).unwrap();
    let o = Outcome {
        turns: vec![call.clone()],
        steps: vec![Step::new("think", "想了想"), Step::new("ask", "问你：方向")],
        asks: vec![Asked { card: card.clone(), call_id: "a1".into(), answer: None, retired: false }],
        waiting: true,
        ending: Ending::Asked,
        cost_usd: 0.01,
        text: "先问一句。".into(),
        ..Default::default()
    };
    let id = store::add_message_id(c, &uid, "pith", &run::reply_body(&o, "模拟", None, &[]), NOW).unwrap();
    store::pending_put(c, &uid, &store::Pending { message: id, call_id: "a1".into(), card: serde_json::to_value(&card).unwrap(), results: serde_json::to_value(&results).unwrap() }, NOW).unwrap();
    (uid, call)
}

#[test]
fn a_waiting_card_survives_a_restart_and_resumes_into_the_same_message() {
    use crate::gateway::{Message, Part, Role as Who};
    use crate::harness::Step;
    use crate::harness::ask::{Answer, Picked};
    let dir = crate::db::tests::temp_dir("chat-ask-restart");
    let path = dir.join("library.db");
    let (uid, call) = {
        let mut c = crate::db::open(&path).unwrap();
        crate::db::migrate(&mut c, crate::db::MIGRATIONS, &dir.join("backups")).unwrap();
        waiting_conv(&c)
    };
    // 退出再开：卡片还在
    let c = crate::db::open(&path).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(conv.pending.as_ref().unwrap()["questions"][0]["header"], "方向");
    assert_eq!(conv.messages[1].body["waiting"], true);
    // 答了：从那个工具结果接着开一回；同一批别的工具的结果原样
    let p = store::pending_get(&c, &uid).unwrap().unwrap();
    let r = run::resume_of(&p, Some(Answer { skipped: false, items: vec![Picked { picked: vec!["斯密".into()], ..Default::default() }], ..Default::default() })).unwrap();
    let out = |i: usize| match &r.results.parts[i] {
        Part::ToolResult { output, .. } => output.clone(),
        _ => panic!(),
    };
    assert_eq!(out(0), "站主回答了：〈方向〉先看哪一个？ → 斯密");
    assert_eq!(out(1), "1+1 = 2");
    // 给模型看的对话：站主那句 → 停下的那次调用 → 补上的结果（和一口气答完的一样，缓存的前缀不变）
    let mut past = run::history(&conv);
    past.push(r.results.clone());
    assert_eq!(past.len(), 3);
    assert_eq!(past[1], call);
    // 接着开的一回并进同一条消息：对话、状态行、钱接上
    let more = crate::harness::Outcome { turns: vec![Message { role: Who::Assistant, parts: vec![Part::Text { text: "从斯密讲起。".into() }] }], steps: vec![Step::new("think", "想了想"), Step::new("write", "写好了")], cost_usd: 0.02, ..Default::default() };
    let (_, old) = store::message_body(&c, p.message).unwrap();
    let o = run::resumed(&old, &r, more, &crate::harness::tools::Toolbox::for_chat(false));
    assert_eq!(o.turns.len(), 3);
    assert_eq!(o.turns[1], r.results);
    assert_eq!(o.steps.len(), 4);
    assert!((o.cost_usd - 0.03).abs() < 1e-9);
    assert_eq!(o.asks.len(), 1);
    assert!(o.asks[0].answer.is_some());
    assert_eq!(o.text, "从斯密讲起。");
}

#[test]
fn a_new_message_retires_the_waiting_card() {
    use crate::gateway::Part;
    let c = memory_db();
    let (uid, _) = waiting_conv(&c);
    run::retire_in(&c, &uid, NOW).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    assert!(conv.pending.is_none() && store::pending_get(&c, &uid).unwrap().is_none());
    let body = &conv.messages[1].body;
    assert_eq!(body["waiting"], false);
    assert_eq!(body["asks"][0]["retired"], true);
    // 旧卡还画得出来
    assert_eq!(body["asks"][0]["card"]["questions"][0]["question"], "先看哪一个？");
    // 那一条的对话补全了：下一句接在结果后面（并成一条）
    store::add_message(&c, &uid, "you", &json!({ "text": "换个问题", "sent": "换个问题" }), NOW).unwrap();
    let h = run::history(&store::get(&c, &uid).unwrap());
    assert_eq!(h.len(), 3);
    assert!(matches!(&h[2].parts[0], Part::ToolResult { output, .. } if output == crate::harness::ask::RETIRED));
    assert!(h[2].text().contains("换个问题"));
    // 没有等着的卡：什么都不做
    run::retire_in(&c, &uid, NOW).unwrap();
    // 删对话连卡一起删
    let (other, _) = waiting_conv(&c);
    store::delete(&c, &other).unwrap();
    assert_eq!(c.query_row("SELECT COUNT(*) FROM chat_asks", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn old_question_cards_still_come_back() {
    // 2.0.0 以前存的问题卡（question + options）原样留在 body 里给界面画
    let c = memory_db();
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    store::add_message(&c, &uid, "pith", &json!({ "paragraphs": ["你想从哪个方向看？"], "ask": { "question": "先看哪一个？", "options": ["斯密", "Stigler"] }, "ending": "asked" }), NOW).unwrap();
    let conv = run::for_ui(store::get(&c, &uid).unwrap(), false);
    assert_eq!(conv.messages[0].body["ask"]["options"][1], "Stigler");
    assert!(conv.pending.is_none());
}

// ---------- 卡的号和闸门（第 5–6 期审核 F1、F3、F4）----------

fn gate_of<'a>(conv: &str, toolbox: &'a crate::harness::tools::Toolbox) -> (env::ChatGate<'a>, std::sync::Arc<std::sync::Mutex<run::LiveView>>, run::Slot) {
    let view = std::sync::Arc::new(std::sync::Mutex::new(run::LiveView::default()));
    let slot: run::Slot = std::sync::Arc::new(std::sync::Mutex::new(None));
    (env::ChatGate { conv: conv.into(), author: "pith".into(), view: view.clone(), signal: slot.clone(), message: std::sync::Mutex::new(None), label: "模拟".into(), kb: None, toolbox, guests_saved: std::sync::Mutex::new(0) }, view, slot)
}

/// 等到闸门挂出卡，交回卡的号
fn shown(runs: &run::Runs, conv: &str) -> String {
    for _ in 0..200 {
        if let Some(card) = runs.view(conv).and_then(|v| v.ask) {
            return card.id;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("卡没挂出来");
}

#[test]
fn an_answer_only_reaches_the_card_it_was_given_for() {
    use crate::harness::AskCard;
    use crate::harness::ask::{Answer, Picked};
    use std::sync::atomic::AtomicBool;
    let toolbox = crate::harness::tools::Toolbox::for_chat(false);
    let (gate, view, slot) = gate_of("c1", &toolbox);
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let runs = run::Runs::default();
    runs.watch("c1", view.clone(), slot.clone(), cancel.clone());
    let pick = |l: &str| Answer { skipped: false, items: vec![Picked { picked: vec![l.into()], ..Default::default() }], ..Default::default() };
    // 没在等：不交
    assert_eq!(runs.signal("c1", run::Signal::Answer(pick("早了")), None), Ok(false));
    // 上一张卡迟到的回答还在槽里：新卡进门先清掉，不算到它头上
    *slot.lock().unwrap() = Some(run::Signal::Answer(pick("上一张的")));
    let card = AskCard::confirm("出沙箱", "让它联网吗？", &[("允许", ""), ("不要", "")]);
    std::thread::scope(|s| {
        let waiting = s.spawn(|| gate.wait(&card, &cancel));
        let id = shown(&runs, "c1");
        assert!(!id.is_empty(), "发卡时填了号");
        assert!(slot.lock().unwrap().is_none());
        // 答的是别的卡（连点两下、界面上还是旧卡）：不认，卡照样等着
        assert_eq!(runs.signal("c1", run::Signal::Answer(pick("不要")), Some("别的号")), Err(run::CARD_GONE.to_string()));
        assert!(runs.view("c1").unwrap().ask.is_some());
        assert_eq!(runs.signal("c1", run::Signal::Answer(pick("允许")), Some(&id)), Ok(true));
        assert_eq!(waiting.join().unwrap(), Some(run::Signal::Answer(pick("允许"))));
        // 答完卡收了：同一个回答再来一次（连点）不会留到下一张卡
        assert_eq!(runs.signal("c1", run::Signal::Answer(pick("允许")), Some(&id)), Ok(false));
        assert!(runs.view("c1").unwrap().ask.is_none() && slot.lock().unwrap().is_none());
    });
    // 存着的卡（点过停、重开过）：号对不上的不认、卡还在；旧数据里没有号的卡照样能答
    let c = memory_db();
    let (uid, _) = waiting_conv(&c);
    assert_eq!(run::take_pending(&c, &uid, pick("斯密"), Some("别的号")).unwrap_err(), run::CARD_GONE);
    let mut p = store::pending_get(&c, &uid).unwrap().unwrap();
    p.card["id"] = json!("K1");
    store::pending_put(&c, &uid, &p, NOW).unwrap();
    assert_eq!(run::take_pending(&c, &uid, pick("斯密"), Some("K0")).unwrap_err(), run::CARD_GONE);
    assert!(store::pending_get(&c, &uid).unwrap().is_some());
    assert!(run::take_pending(&c, &uid, pick("斯密"), Some("K1")).is_ok());
    assert_eq!(run::take_pending(&c, &uid, pick("斯密"), Some("K1")).unwrap_err(), run::CARD_GONE);
    let (old, _) = waiting_conv(&c);
    assert!(run::take_pending(&c, &old, pick("斯密"), None).is_ok());
}

/// Pith 自己出的确认卡等着时站主直接说了别的：这一回跟着停，不当成「不要」接着做
#[test]
fn a_confirm_card_passed_over_stops_the_run() {
    use crate::harness::AskCard;
    use std::sync::atomic::{AtomicBool, Ordering};
    let toolbox = crate::harness::tools::Toolbox::for_chat(false);
    let (gate, view, slot) = gate_of("c2", &toolbox);
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let runs = run::Runs::default();
    runs.watch("c2", view, slot, cancel.clone());
    let card = AskCard::confirm("高危命令", "真的要跑吗？", &[("跑", ""), ("不跑", "")]);
    std::thread::scope(|s| {
        let waiting = s.spawn(|| gate.decide(&card, &cancel));
        shown(&runs, "c2");
        assert_eq!(runs.signal("c2", run::Signal::Retire, None), Ok(true));
        assert_eq!(waiting.join().unwrap(), None);
    });
    assert!(cancel.load(Ordering::SeqCst));
    assert!(runs.view("c2").unwrap().ask.is_none());
}

/// 卡存不下来（这里：对话不在了）：不挂出去等，按「问不了」交回模型
#[test]
fn a_card_that_cannot_be_kept_is_not_shown() {
    use crate::harness::ask::{Gate, Reply};
    use crate::harness::tools::Env;
    use crate::harness::{AskCard, Outcome};
    let (_dir, state, ..) = crate::concept::tests::library_with_books("chat-ask-keep");
    let toolbox = crate::harness::tools::Toolbox::for_chat(false);
    let (gate, view, _slot) = gate_of("没有这段对话", &toolbox);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let env = env::ChatEnv {
        state: &state,
        kbs: Vec::new(),
        conversation: Some("没有这段对话".into()),
        cancel: &cancel,
        backfill: Box::new(|| {}),
        make_web: Box::new(|| unreachable!()),
        web: std::sync::OnceLock::new(),
        make_engine: Box::new(|| unreachable!()),
        engine: std::sync::OnceLock::new(),
        project: None,
        files: None,
        skills: Vec::new(),
        gate: Some(gate),
        make_guest: None,
        undo: None,
        pen: std::sync::Mutex::new(None),
        title: String::new(),
        crew: None,
        layer: None,
        spawn: None,
        starter: None,
    };
    let mut card = AskCard::parse(&json!({ "questions": [{ "question": "先看哪一个？", "header": "方向", "multiSelect": false, "options": [{ "label": "斯密", "description": "" }, { "label": "Stigler", "description": "" }] }] })).unwrap();
    card.stamp();
    let reply = env.ask(&Gate { card: &card, call_id: "a1", out: &Outcome::default(), results: &[] });
    assert!(matches!(&reply, Reply::Unavailable(why) if why.contains("没存下来")), "{reply:?}");
    assert!(view.lock().unwrap().ask.is_none());
}

/// `FILE-n` 的范围：项目里的对话没勾库，落到项目引用的库，不是「全部」
#[test]
fn file_scope_falls_back_to_the_projects_knowledge_bases() {
    let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(run::file_scope(&[], Some(&v(&["a", "b"]))), v(&["a", "b"]));
    assert_eq!(run::file_scope(&v(&["c", "a"]), Some(&v(&["a", "b"]))), v(&["c", "a", "b"]));
    assert_eq!(run::file_scope(&v(&["c"]), None), v(&["c"]));
    assert!(run::file_scope(&[], None).is_empty() && run::file_scope(&[], Some(&[])).is_empty(), "都空着才是全部");
}

/// 退出时没等到收尾的一回：已经写出来的存成一条「停了」的回答；它的线程回头结束了不再存一遍
#[test]
fn a_run_cut_off_by_quitting_keeps_what_it_had_written() {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};
    let c = memory_db();
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    store::add_message(&c, &uid, "you", &json!({ "text": "分工是什么" }), NOW).unwrap();
    let runs = run::Runs::default();
    let view = Arc::new(Mutex::new(run::LiveView { text: "分工是把一件活拆开。\n\n第二段写到一半".into(), ..Default::default() }));
    runs.watch(&uid, view.clone(), Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
    let left = runs.abandon();
    assert_eq!(left.len(), 1);
    assert!(runs.abandon().is_empty(), "存的那一下只给一次");
    assert_eq!(run::save_half(&c, &left[0], NOW), Ok(true));
    let conv = store::get(&c, &uid).unwrap();
    let last = conv.messages.last().unwrap();
    assert_eq!(last.author, "pith");
    assert_eq!(last.body["ending"], json!(crate::harness::Ending::Stopped));
    assert_eq!(last.body["paragraphs"].as_array().unwrap().len(), 2);
    assert!(last.body["note"].as_str().unwrap().contains("退出"));
    // 这一回已经有存下的那条（最后一条不是站主的）：不再加；还回去以后线程自己能存
    assert_eq!(run::save_half(&c, &left[0], NOW), Ok(false));
    left[0].give_back();
    assert_eq!(runs.abandon().len(), 1);
    // 什么都没写出来的不存
    let empty = store::create(&c, "空", "pith", &[], None, None, NOW).unwrap();
    store::add_message(&c, &empty, "you", &json!({ "text": "在吗" }), NOW).unwrap();
    let runs = run::Runs::default();
    runs.watch(&empty, Arc::default(), Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
    assert_eq!(run::save_half(&c, &runs.abandon()[0], NOW), Ok(false));
}
