//! 对话、提示词、知识库（fresh）。升级、导出恢复带上这几张表：`transfer/tests.rs` 的 rich_library 调 `sample`。

use rusqlite::Connection;
use serde_json::json;

use super::{env, run};
use super::store;
use crate::gateway::presets::{self, Slot};
use crate::kb::store::{self as kbs, Material};
use crate::db::tests::memory_db;

const NOW: &str = "2026-11-25T10:00:00.000Z";

/// 样本：一个知识库和一份原文材料、一段对话（问了一句、有回答）、改过的提示词和对话默认预设
pub(crate) fn sample(c: &Connection) {
    kbs::material_add(c, &Material { kind: "full".into(), title: "Stigler 1951 原文".into(), body: "行业年轻时，企业什么都自己做；分工受市场范围限制。".into(), ..Default::default() }, NOW).unwrap();
    let conv = store::create(c, "斯密为什么说分工受市场范围限制？", NOW).unwrap();
    store::add_message(c, &conv, "you", &json!({ "text": "斯密为什么说分工受市场范围限制？" }), NOW).unwrap();
    let reply = json!({ "steps": [{ "agent": "think", "text": "想了想" }, { "agent": "write", "text": "写好了" }], "paragraphs": ["因为分工靠交换。"], "cites": [], "transcript": [{ "role": "assistant", "parts": [{ "type": "text", "text": "因为分工靠交换。" }] }] });
    store::add_message(c, &conv, store::ASSISTANT, &reply, NOW).unwrap();
    store::set_chat_prompt(c, "只挑最要紧的。").unwrap();
    presets::set_slot(c, Slot::Chat, "ember").unwrap();
    // 2.0.0 第 15 期：这段对话换过的预设
    store::set_preset(c, &conv, Some("qwen")).unwrap();
}

#[test]
fn a_fresh_library_has_no_roles_and_can_edit_the_chat_prompt() {
    let c = memory_db();
    assert!(crate::transfer::columns(&c, "roles").unwrap().is_empty());
    assert_eq!(store::chat_prompt(&c).unwrap(), store::DEFAULT_PROMPT);
    assert_eq!(store::set_chat_prompt(&c, " 说话再短一点 ").unwrap(), "说话再短一点");
    assert_eq!(store::chat_prompt(&c).unwrap(), "说话再短一点");
    assert_eq!(store::set_chat_prompt(&c, "").unwrap(), store::DEFAULT_PROMPT);
    assert_eq!(store::set_chat_prompt(&c, store::DEFAULT_PROMPT).unwrap(), store::DEFAULT_PROMPT);
    assert_eq!(crate::metadata::setting(&c, store::PROMPT_KEY).unwrap().as_deref(), Some(""));
}

#[test]
fn history_replays_what_was_sent_and_the_transcripts() {
    use crate::gateway::{Message, Part, Role as Who};
    let c = memory_db();
    let uid = store::create(&c, "分工", NOW).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    // 站主这一句：给人看的和发给模型的分开存
    let you = run::you_body(&c, &std::env::temp_dir(), &conv, "分工受什么限制？", "2026-11-26", None).unwrap();
    assert_eq!(you["text"], "分工受什么限制？");
    assert!(you.get("role").is_none());
    let sent = you["sent"].as_str().unwrap();
    assert!(sent.starts_with("（今天是 2026-11-26。）") && sent.ends_with("分工受什么限制？"));
    store::add_message(&c, &uid, "you", &you, NOW).unwrap();
    // Pith 的一回：问了一张问题卡（停在工具结果上）
    let turns = vec![
        Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: "c1".into(), name: "ask_user".into(), input: json!({ "question": "哪一个？" }), signature: None }] },
        Message { role: Who::User, parts: vec![Part::ToolResult { call_id: "c1".into(), output: "问题卡已经给站主了。".into(), is_error: false, loaded: Vec::new(), images: vec![] }] },
    ];
    store::add_message(&c, &uid, "pith", &json!({ "paragraphs": [], "transcript": turns }), NOW).unwrap();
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

/// 测试里直接连一个库时 Pith 自有工具的几个读的：文献库、原文（和 `pith_tools` 交回的同一种写法）
pub(super) fn db_pith(db: &std::sync::Mutex<Connection>, name: &str, input: &serde_json::Value) -> Result<crate::pith_tools::Out, crate::pith_tools::ToolError> {
    let input = crate::pith_tools::prepare(name, input, "mock")?;
    let fail = |e: String| crate::pith_tools::ToolError { kind: "rejected".into(), message: e, hint: String::new(), retry: false, details: None };
    let q = input["q"].as_str().unwrap_or_default();
    let (text, data) = match name {
        "pith_library_search" => {
            let limit = input["limit"].as_u64().unwrap_or(10) as usize;
            let c = db.lock().unwrap();
            let hits = env::with_pdfs(&c, q, env::search_library(&c, q, limit).map_err(fail)?).map_err(fail)?;
            let items: Vec<serde_json::Value> = hits.iter().map(|h| serde_json::json!({ "id": h.id })).collect();
            (crate::pith_tools::library::hits_text(q, &hits), serde_json::json!({ "items": items }))
        }
        "pith_library_item" => (env::describe_item(&db.lock().unwrap(), input["id"].as_i64().unwrap_or_default()).map_err(fail)?, serde_json::json!({})),
        "pith_search" => {
            let local = crate::local::LocalModels::new(crate::local::Mode::Off, std::path::PathBuf::from("/nonexistent"));
            // 和 `pith_search` 只要原文时同一种写法
            let found = crate::kb::retrieve::search(db, &local, q, input["limit"].as_u64().unwrap_or(10) as usize).map_err(fail)?;
            let mut text = String::from("## 原文（用 pith_read_source）\n\n");
            let mut hits = Vec::new();
            for hit in found.hits {
                let (line, data, _) = crate::pith_tools::source_entry(hit);
                text.push_str(&line);
                text.push('\n');
                hits.push(data);
            }
            if hits.is_empty() {
                text = "没有找到相关内容。".into();
            } else {
                text.push_str(crate::kb::retrieve::CITE_HINT.trim_start());
            }
            (text, serde_json::json!({ "hits": hits }))
        }
        "pith_read_source" => {
            let req = crate::kb::read::Req {
                passage: input["passage"].as_str().and_then(crate::kb::read::handle),
                material: input["material"].as_i64(),
                chapter: input["chapter"].as_str().map(str::to_string),
                scope: input["scope"].as_str().unwrap_or("context").into(),
                around: input["around"].as_i64().unwrap_or(2),
                translation: input["translation"].as_bool().unwrap_or(false),
            };
            (crate::kb::read::read_with_pages(&db.lock().unwrap(), &req, None).map_err(fail)?.0, serde_json::json!({}))
        }
        _ => return Err(fail(format!("测试里没有 {name}。"))),
    };
    Ok(crate::pith_tools::Out { text, data })
}

impl crate::harness::tools::Env for DbEnv {
    fn pith(&self, name: &str, input: &serde_json::Value, _interactive: bool, _api_model: &str) -> Result<crate::pith_tools::Out, crate::pith_tools::ToolError> {
        db_pith(&self.0, name, input)
    }
}

#[test]
fn two_turns_with_the_dev_brain_replay_cleanly() {
    use crate::gateway::{catalog, meter::Meter, mock::MockModel};
    use crate::harness::{self, Ctx, Ending, Limits, prompt, tools::Toolbox};
    let c = memory_db();
    assert!(crate::transfer::columns(&c, "roles").unwrap().is_empty());
    let item = crate::edit::item_create(&c, "book", None).unwrap();
    crate::edit::items_set_field(&c, &[item], "title", "An Inquiry into the Nature and Causes of the Wealth of Nations").unwrap();
    crate::search::rebuild(&c).ok();
    kbs::material_add(&c, &Material { kind: "file".into(), title: "读书笔记".into(), body: "Wealth of Nations 讲什么：分工、交换和市场。".into(), ..Default::default() }, NOW).unwrap();
    let uid = store::create(&c, "分工", NOW).unwrap();
    let env = DbEnv(std::sync::Mutex::new(c));
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, harness::brain::brain());
    let mut meter = Meter::new(&crate::db::tests::temp_dir("chat-two-turns"), 30.0);
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sink = |_e: harness::Event| {};
    let instructions = store::chat_prompt(&env.0.lock().unwrap()).unwrap();
    let mut histories = Vec::new();
    let mut turns = Vec::new();
    for (n, q) in ["Wealth of Nations 讲什么？", "(120-100)/100 是多少"].iter().enumerate() {
        {
            let c = env.0.lock().unwrap();
            let conv = store::get(&c, &uid).unwrap();
            let you = run::you_body(&c, &std::env::temp_dir(), &conv, q, "2026-11-26", None).unwrap();
            store::add_message(&c, &uid, "you", &you, NOW).unwrap();
        }
        let conv = store::get(&env.0.lock().unwrap(), &uid).unwrap();
        let history = run::history(&conv);
        histories.push(history.clone());
        let ctx = Ctx { model: &model, effort: Some("medium"), meter: &meter, conversation: Some(&uid), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
        let o = harness::run(&ctx, &prompt::system(&instructions), &Toolbox::main(), history, "chat");
        assert_eq!(o.ending, Ending::Done, "第 {} 句", n + 1);
        assert!(o.text.contains("模拟回答"));
        turns.push(o.turns.clone());
        let cites = crate::kb::cite::cites(&env.0.lock().unwrap(), &crate::kb::cite::handles(&o.text)).unwrap();
        let body = run::reply_body(&o, spec.label, &cites, &[]);
        store::add_message(&env.0.lock().unwrap(), &uid, store::ASSISTANT, &body, NOW).unwrap();
        assert!(o.steps.iter().any(|s| s.agent == "search" && s.text.starts_with("在原文和 Studio 里找")), "{:?}", o.steps);
        if n == 0 {
            // 真的查了库里的那一条；知识库里找到的那一段换成了 [1]、页边注是它
            assert!(o.steps.iter().any(|s| s.agent == "lib" && s.text.contains("1 条")), "{:?}", o.steps);
            assert_eq!(cites.len(), 1, "{}", o.text);
            assert!(cites[0].text.contains("Wealth of Nations") && cites[0].kind == "本机文件");
            assert!(body["paragraphs"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains("[1]")));
        } else {
            assert!(o.steps.iter().any(|s| s.agent == "compute" && s.text.contains("= 0.2")), "{:?}", o.steps);
        }
    }
    // 第二句发出去时：第一句（原样）+ 第一回的全部（原样）+ 第二句，只往后追加
    let mut expected = histories[0].clone();
    expected.extend(turns[0].clone());
    assert_eq!(histories[1][..expected.len()], expected[..]);
    assert_eq!(histories[1].len(), expected.len() + 1);
    assert_eq!(store::get(&env.0.lock().unwrap(), &uid).unwrap().messages.last().unwrap().author, "pith");
    assert!(histories[1].last().unwrap().text().ends_with("(120-100)/100 是多少"));
}

#[test]
fn reply_body_has_paragraphs_cards_and_the_transcript() {
    use crate::harness::{AskCard, Asked, Ending, Outcome, Step};
    let o = Outcome {
        text: "第一段。\n\n  第二段 **要点**。\n\n".into(),
        steps: vec![Step::new("think", "想了想")],
        asks: vec![Asked { card: AskCard::parse(&json!({ "question": "先看哪一个？", "options": ["斯密"] })).unwrap(), call_id: "c1".into(), answer: None, retired: false }],
        waiting: true,
        ending: Ending::Asked,
        cost_usd: 0.012,
        ..Default::default()
    };
    let b = run::reply_body(&o, "Claude Sonnet 5.5", &[], &[]);
    assert_eq!(b["paragraphs"], json!(["第一段。", "第二段 **要点**。"]));
    assert_eq!(b["asks"][0]["card"]["questions"][0]["options"][0]["label"], "斯密");
    assert_eq!(b["waiting"], true);
    assert_eq!(b["ending"], "asked");
    assert!(b["transcript"].is_array());
}

#[test]
fn conversation_messages_stage_and_link() {
    let c = memory_db();
    let uid = store::create(&c, "  一个很长很长的问题，  超过四十个字的话标题要截短，不然对话历史里放不下，所以要截短一点才好看  ", NOW).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    assert!(conv.title.ends_with("……") && conv.title.chars().count() == 42);
    for i in 0..6 {
        store::add_message(&c, &uid, "you", &json!({ "text": i }), &format!("2026-11-25T10:00:0{i}.000Z")).unwrap();
    }
    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(conv.messages.iter().map(|m| m.position).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
    assert_eq!(conv.stage, 1, "照料多了就长");
    assert_eq!(conv.updated_at, "2026-11-25T10:00:05.000Z");

    // 旧对话存着的技能照样读得出来
    c.execute("UPDATE conversations SET skill = 'format', ref_uid = 'RUN1' WHERE uid = ?1", [&uid]).unwrap();
    assert_eq!(store::get(&c, &uid).unwrap().skill.as_deref(), Some("format"));
    store::rename(&c, &uid, "改个名").unwrap();
    assert_eq!(store::get(&c, &uid).unwrap().title, "改个名");
    store::delete(&c, &uid).unwrap();
    assert!(store::get(&c, &uid).is_err());
}

#[test]
fn sample_round_trips() {
    let c = memory_db();
    sample(&c);
    assert_eq!(store::list(&c).unwrap().len(), 1);
    assert_eq!(kbs::materials(&c).unwrap().len(), 1);
    assert_eq!(store::chat_prompt(&c).unwrap(), "只挑最要紧的。");
    assert_eq!(store::effective_preset(&c, None).unwrap(), "ember");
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
pub(super) fn waiting_conv(c: &Connection) -> (String, crate::gateway::Message) {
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
        Part::ToolResult { call_id: "a1".into(), output: crate::harness::ask::PLACEHOLDER.into(), is_error: false, loaded: Vec::new(), images: vec![] },
        Part::ToolResult { call_id: "c1".into(), output: "1+1 = 2".into(), is_error: false, loaded: Vec::new(), images: vec![] },
    ];
    let uid = store::create(c, "分工", NOW).unwrap();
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
    let id = store::add_message_id(c, &uid, "pith", &run::reply_body(&o, "模拟", &[], &[]), NOW).unwrap();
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
fn resuming_old_tool_calls_discards_process_text() {
    use crate::gateway::{Message, Part, Role};
    let toolbox = crate::harness::tools::Toolbox::for_chat(false);
    let text = |s: &str| Message { role: Role::Assistant, parts: vec![Part::Text { text: s.into() }] };
    let r = run::Resume {
        message: 1,
        results: Message::user("站主回答了。"),
        asked: crate::harness::Asked { card: Default::default(), call_id: "ask".into(), answer: None, retired: false },
    };
    for tool in ["kb_search", "kb_read", "library_search", "library_item", "web_search", "web_fetch", "web_find", "load_skill"] {
        let call = Message { role: Role::Assistant, parts: vec![
            Part::Text { text: "接下来读资料。".into() },
            Part::ToolCall { call_id: "old".into(), name: tool.into(), input: json!({}), signature: None },
        ] };
        let old = json!({"transcript": [text("我先查一下。"), call]});
        let next = crate::harness::Outcome { turns: vec![text("这是结论。")], ..Default::default() };
        assert_eq!(run::resumed(&old, &r, next, &toolbox).text, "这是结论。", "{tool}");
    }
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
    let uid = store::create(&c, "分工", NOW).unwrap();
    store::add_message(&c, &uid, "pith", &json!({ "paragraphs": ["你想从哪个方向看？"], "ask": { "question": "先看哪一个？", "options": ["斯密", "Stigler"] }, "ending": "asked" }), NOW).unwrap();
    let conv = run::for_ui(store::get(&c, &uid).unwrap(), false);
    assert_eq!(conv.messages[0].body["ask"]["options"][1], "Stigler");
    assert!(conv.pending.is_none());
}

// ---------- 卡的号和闸门（第 5–6 期审核 F1、F3、F4）----------

fn gate_of<'a>(conv: &str, toolbox: &'a crate::harness::tools::Toolbox) -> (env::ChatGate<'a>, std::sync::Arc<std::sync::Mutex<run::LiveView>>, run::Slot) {
    let view = std::sync::Arc::new(std::sync::Mutex::new(run::LiveView::default()));
    let slot: run::Slot = std::sync::Arc::new(std::sync::Mutex::new(None));
    (env::ChatGate { conv: conv.into(), view: view.clone(), signal: slot.clone(), message: std::sync::Mutex::new(None), label: "模拟".into(), toolbox, earlier: Default::default() }, view, slot)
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
    let card = AskCard::confirm("撤销", "文件又被改过，照样撤吗？", &[("允许", ""), ("不要", "")]);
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
        app: None,
        conversation: Some("没有这段对话".into()),
        cancel: &cancel,
        backfill: Box::new(|| {}),
        make_web: Box::new(|_| unreachable!()),
        web: std::sync::OnceLock::new(),
        silent_web: std::sync::OnceLock::new(),
        make_engine: Box::new(|| unreachable!()),
        engine: std::sync::OnceLock::new(),
        project: None,
        files: None,
        gate: Some(gate),
        undo: None,
        pen: std::sync::Mutex::new(None),
        file_write: Default::default(),
        deck_entries: Default::default(),
        title: String::new(),
    };
    let mut card = AskCard::parse(&json!({ "questions": [{ "question": "先看哪一个？", "header": "方向", "multiSelect": false, "options": [{ "label": "斯密", "description": "" }, { "label": "Stigler", "description": "" }] }] })).unwrap();
    card.stamp();
    let reply = env.ask(&Gate { card: &card, call_id: "a1", out: &Outcome::default(), results: &[] });
    assert!(matches!(&reply, Reply::Unavailable(why) if why.contains("没存下来")), "{reply:?}");
    assert!(view.lock().unwrap().ask.is_none());
}

/// 退出时没等到收尾的一回：已经写出来的存成一条「停了」的回答；它的线程回头结束了不再存一遍
#[test]
fn a_run_cut_off_by_quitting_keeps_what_it_had_written() {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};
    let c = memory_db();
    let uid = store::create(&c, "分工", NOW).unwrap();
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
    assert!(last.body.get("note").is_none(), "界面只画结束词");
    // 这一回已经有存下的那条（最后一条不是站主的）：不再加；还回去以后线程自己能存
    assert_eq!(run::save_half(&c, &left[0], NOW), Ok(false));
    left[0].give_back();
    assert_eq!(runs.abandon().len(), 1);
    // 什么都没写出来的不存
    let empty = store::create(&c, "空", NOW).unwrap();
    store::add_message(&c, &empty, "you", &json!({ "text": "在吗" }), NOW).unwrap();
    let runs = run::Runs::default();
    runs.watch(&empty, Arc::default(), Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
    assert_eq!(run::save_half(&c, &runs.abandon()[0], NOW), Ok(false));
}
