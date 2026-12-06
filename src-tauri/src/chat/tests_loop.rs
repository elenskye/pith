//! 2.0.0 第 10 期：证据账、上下文压缩、重答留旧版本（`decisions/0061` 第 10 期的测试清单）。

use rusqlite::Connection;
use serde_json::{Value, json};

use super::store;
use super::{compact, evidence, run};
use crate::db::tests::memory_db;
use crate::gateway::{Message, Model, Part, Role as Who};
use crate::kb::store::{self as kbs, Material};

const NOW: &str = "2026-12-04T10:00:00.000Z";

fn you(c: &Connection, uid: &str, text: &str) -> i64 {
    store::add_message_id(c, uid, "you", &json!({ "text": text, "role": "pith", "sent": text }), NOW).unwrap()
}

fn call(id: &str, name: &str, input: Value) -> Message {
    Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: id.into(), name: name.into(), input, signature: None }] }
}

fn result(id: &str, output: &str) -> Message {
    Message { role: Who::User, parts: vec![Part::ToolResult { call_id: id.into(), output: output.into(), is_error: false, images: vec![] }] }
}

fn said(text: &str) -> Message {
    Message { role: Who::Assistant, parts: vec![Part::Text { text: text.into() }] }
}

/// 一回回答：调一个工具拿到 `output`，再写 `answer`
fn reply(c: &Connection, uid: &str, tool: &str, output: &str, answer: &str) -> i64 {
    let turns = vec![call("c1", tool, json!({ "query": "x" })), result("c1", output), said(answer)];
    let body = json!({ "paragraphs": [answer], "transcript": turns, "steps": [] });
    run::save_reply(c, uid, "pith", None, &body, NOW).unwrap()
}

fn texts(conv: &store::Conversation) -> Vec<String> {
    conv.messages.iter().map(|m| m.body["text"].as_str().map(str::to_string).unwrap_or_else(|| m.body["paragraphs"][0].as_str().unwrap_or("").to_string())).collect()
}

fn no_reads(_: &str) -> bool {
    false
}

// ---------- 重答 ----------

#[test]
fn retry_keeps_the_old_versions_and_follows_the_one_shown() {
    let c = memory_db();
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    you(&c, &uid, "第一问");
    reply(&c, &uid, "kb_search", "无", "第一答");
    let q2 = you(&c, &uid, "第二问");
    reply(&c, &uid, "kb_search", "[W1] 甲支读到的", "第二答 A");
    let p2 = store::message_body(&c, q2).map(|_| ()).and_then(|_| store::get(&c, &uid)).unwrap().messages[2].position;

    // 重答两次：第二次改了那一句
    let body = |t: &str| json!({ "text": t, "role": "pith", "sent": t });
    let b = store::add_variant(&c, &uid, p2, "第二问", &body("第二问"), NOW).unwrap();
    reply(&c, &uid, "kb_search", "[W2] 乙支读到的", "第二答 B");
    let pb = store::get(&c, &uid).unwrap().messages[2].position;
    store::add_variant(&c, &uid, pb, "第二问（改过）", &body("第二问（改过）"), NOW).unwrap();
    reply(&c, &uid, "kb_search", "[W3] 丙支读到的", "第二答 C");

    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(texts(&conv), ["第一问", "第一答", "第二问（改过）", "第二答 C"]);
    let v = conv.messages[2].variants.clone().unwrap();
    assert_eq!((v.index, v.positions.len()), (3, 3));
    assert_eq!(v.positions[0], p2);
    assert!(conv.messages[0].variants.is_none(), "只重答过的那一句有几版");

    // 看第二版，接着问：接在第二版后面
    store::show_variant(&c, &uid, pb).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(texts(&conv), ["第一问", "第一答", "第二问", "第二答 B"]);
    // 给模型的只有这一支：别的支的工具结果不带进来
    let h = run::history(&conv);
    let all: String = h.iter().flat_map(|m| m.parts.iter()).map(|p| match p {
        Part::ToolResult { output, .. } => output.clone(),
        Part::Text { text } => text.clone(),
        _ => String::new(),
    }).collect();
    assert!(all.contains("乙支") && !all.contains("甲支") && !all.contains("丙支"), "{all}");
    you(&c, &uid, "第三问");
    reply(&c, &uid, "calculate", "1", "第三答");
    assert_eq!(texts(&store::get(&c, &uid).unwrap()), ["第一问", "第一答", "第二问", "第二答 B", "第三问", "第三答"]);
    // 来回看：第三版没有第三问；回到第二版，走到它最新的那一条
    let pc = v.positions[2];
    store::show_variant(&c, &uid, pc).unwrap();
    assert_eq!(store::get(&c, &uid).unwrap().messages.len(), 4);
    store::show_variant(&c, &uid, pb).unwrap();
    assert_eq!(store::get(&c, &uid).unwrap().messages.len(), 6);
    let _ = b;

    // 只能重答站主的话、看着的这一支上的
    let reply_pos = store::get(&c, &uid).unwrap().messages[1].position;
    assert!(store::add_variant(&c, &uid, reply_pos, "x", &body("x"), NOW).is_err());
    assert!(store::add_variant(&c, &uid, pc, "x", &body("x"), NOW).is_err(), "不在看着的这一支上");
}

#[test]
fn old_messages_without_parents_read_as_one_line() {
    let c = memory_db();
    let uid = store::create(&c, "老对话", "pith", &[], None, None, NOW).unwrap();
    let id = store::conv_id(&c, &uid).unwrap();
    // 第 10 期以前存的：parent_id 空着、对话没有 leaf
    for (i, (a, t)) in [("you", "问"), ("pith", "答"), ("you", "再问"), ("pith", "再答")].iter().enumerate() {
        let body = if *a == "you" { json!({ "text": t }) } else { json!({ "paragraphs": [t] }) };
        c.execute("INSERT INTO messages (conversation_id, position, author, body, created_at) VALUES (?1, ?2, ?3, ?4, ?5)", rusqlite::params![id, i as i64 + 1, a, body.to_string(), NOW]).unwrap();
    }
    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(texts(&conv), ["问", "答", "再问", "再答"]);
    // 重答第一问：新的一支从头开始
    store::add_variant(&c, &uid, 1, "问（改）", &json!({ "text": "问（改）" }), NOW).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(texts(&conv), ["问（改）"]);
    assert_eq!(conv.messages[0].variants.as_ref().unwrap().positions, [1, 5]);
    store::show_variant(&c, &uid, 1).unwrap();
    assert_eq!(texts(&store::get(&c, &uid).unwrap()), ["问", "答", "再问", "再答"]);
}

// ---------- 证据账 ----------

#[test]
fn the_ledger_records_reads_and_cites_once_and_backfills_old_conversations() {
    let c = memory_db();
    let uid = store::create(&c, "账", "pith", &[], None, None, NOW).unwrap();
    you(&c, &uid, "问");
    let turns = vec![
        call("a", "kb_search", json!({ "query": "分工" })),
        result("a", "[P5] 分工受市场范围限制。\n[P6] 别的。"),
        call("b", "web_fetch", json!({ "url": "https://example.org" })),
        result("b", "[W7] 网页的一段"),
        call("d", "read_file", json!({ "path": "notes/a.md", "start_line": 3 })),
        result("d", "第一行\n  第二行   很长"),
        call("e", "calculate", json!({ "expression": "1+1" })),
        result("e", "2"),
        said("斯密说分工受市场范围限制 [P5]。"),
    ];
    let reads = |n: &str| n == "read_file";
    let m = run::save_reply(&c, &uid, "pith", None, &json!({ "transcript": turns }), NOW).unwrap();
    evidence::record_message(&c, &uid, m, &reads, NOW).unwrap();
    let e = evidence::list(&c, &uid).unwrap();
    let keys: Vec<&str> = e.iter().map(|x| x.key.as_str()).collect();
    assert_eq!(keys, ["P5", "P6", "W7", "notes/a.md#start_line=3"], "同一段只记一笔、计算不记");
    assert!(e[0].cited && !e[1].cited && !e[2].cited);
    assert_eq!((e[3].source.as_str(), e[3].quote.as_str(), e[3].tool.as_str()), ("notes/a.md", "第一行 第二行 很长", "read_file"));

    // 下一回又读到 P6 并引了它：还是一笔，标上引过
    you(&c, &uid, "再问");
    let turns = vec![call("f", "kb_read", json!({ "passage": 6 })), result("f", "[P6] 别的。"), said("见 [P6]。")];
    let m = run::save_reply(&c, &uid, "pith", None, &json!({ "transcript": turns }), NOW).unwrap();
    evidence::record_message(&c, &uid, m, &reads, NOW).unwrap();
    let e = evidence::list(&c, &uid).unwrap();
    assert_eq!(e.len(), 4);
    assert!(e[1].cited);

    // 老对话：账是空的，打开时从存下的工具结果补
    let old = store::create(&c, "老", "pith", &[], None, None, NOW).unwrap();
    you(&c, &old, "问");
    let turns = vec![call("a", "kb_search", json!({})), result("a", "[P9] 一段"), said("答 [P9]")];
    store::add_message(&c, &old, "pith", &json!({ "transcript": turns }), NOW).unwrap();
    assert!(evidence::list(&c, &old).unwrap().is_empty());
    assert_eq!(evidence::backfill(&c, &old, &no_reads, NOW).unwrap(), 1);
    assert!(evidence::list(&c, &old).unwrap()[0].cited);
    assert_eq!(evidence::backfill(&c, &old, &no_reads, NOW).unwrap(), 0, "补过就不再补");

    // 删对话连带删账
    store::delete(&c, &uid).unwrap();
    let left: i64 = c.query_row("SELECT COUNT(*) FROM chat_evidence WHERE key = 'W7'", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}

// ---------- 压缩 ----------

/// 知识库里的几段（编号真能查到）
fn passages(c: &Connection) -> Vec<i64> {
    let kb = kbs::kb_create(c, "读书", "", NOW).unwrap();
    for (t, b) in [("分工", "分工受市场范围的限制，市场太小，人就不会专做一行。"), ("交换", "交换的倾向是分工的起因。"), ("货币", "货币让交换不必两相情愿。")] {
        kbs::material_add(c, &Material { kb: kb.clone(), kind: "note".into(), title: t.into(), body: b.into(), ..Default::default() }, NOW).unwrap();
    }
    c.prepare("SELECT id FROM passages ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

/// 一段长对话：四回，每回一个很长的工具结果（`filler` 遍）；第二回问了一张 ASK 卡
fn long_conv(c: &Connection, ps: &[i64], filler: usize) -> String {
    let uid = store::create(c, "长", "pith", &[], None, None, NOW).unwrap();
    let filler = "很长的工具结果。".repeat(filler);
    for n in 0..4 {
        you(c, &uid, &format!("第{}问：原话要一字不差", n + 1));
        let p = ps[n % ps.len()];
        let mut turns = vec![call("k", "kb_search", json!({ "query": "x" })), result("k", &format!("[P{p}] 那一段\n{filler}"))];
        let mut body = json!({ "paragraphs": [format!("第{}答 [1]", n + 1)], "steps": [] });
        if n == 1 {
            let card: crate::harness::AskCard = serde_json::from_value(json!({ "questions": [{ "question": "看国内还是国外？", "header": "范围", "options": [{ "label": "国内" }, { "label": "国外" }] }] })).unwrap();
            let answer: crate::harness::ask::Answer = serde_json::from_value(json!({ "items": [{ "picked": ["国内"] }] })).unwrap();
            body["asks"] = json!([{ "card": card, "callId": "q1", "answer": answer }]);
        }
        turns.push(said(&format!("第{}答 [P{p}]", n + 1)));
        body["transcript"] = json!(turns);
        run::save_reply(c, &uid, "pith", None, &body, NOW).unwrap();
    }
    you(c, &uid, "第五问：这一问还没答");
    uid
}

fn writer_model(text: &str) -> crate::gateway::mock::MockModel {
    let spec = crate::gateway::catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    crate::gateway::mock::MockModel::scripted(spec, vec![crate::gateway::mock::Turn::text(text)])
}

#[test]
fn compaction_keeps_the_words_answers_and_ledger_and_shrinks_the_input() {
    let c = memory_db();
    let ps = passages(&c);
    // 四回加起来过了写摘要那个模型窗口的八成
    let uid = long_conv(&c, &ps, 22_000);
    let rows_before: Vec<(i64, String)> = c.prepare("SELECT id, body FROM messages ORDER BY id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
    let before = compact::estimate_messages(&run::history(&store::get(&c, &uid).unwrap()));

    // 模型写的摘要里编了一个账上没有的编号：程序去掉
    let fake = format!("## 目标\n弄清分工。\n## 查到什么\n分工受市场限制 [P{}]，还有 [P999999]、[P{}, P888888]。\n## 还没做的\n第五问。", ps[0], ps[1]);
    let model = writer_model(&fake);
    let mut meter = crate::gateway::meter::Meter::new(&crate::db::tests::temp_dir("compact"), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let w = compact::Writer { model: &model, meter: &meter, cancel: &cancel };
    let db = std::sync::Mutex::new(c);
    let done = compact::compact(&db, &uid, &w, compact::KEEP, &no_reads).unwrap().unwrap();
    let c = db.into_inner().unwrap();

    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(conv.summaries.len(), 1);
    let s = &conv.summaries[0];
    // 盖到第三答（留第四回和第五问）
    let upto = conv.messages.iter().position(|m| m.position == s.upto).unwrap();
    assert_eq!(conv.messages[upto + 1].body["text"], "第4问：原话要一字不差");
    assert!(s.text.contains(&format!("[P{}]", ps[0])) && s.text.contains(&format!("[P{}]", ps[1])));
    assert!(!s.text.contains("999999") && !s.text.contains("888888"), "{}", s.text);

    // 给模型的：摘要块 + 第四回 + 第五问
    let h = run::history(&conv);
    let block = h[0].text();
    for n in 1..=3 {
        assert!(block.contains(&format!("第{n}问：原话要一字不差")), "站主的原话逐字还在");
    }
    assert!(block.contains("看国内还是国外？") && block.contains("国内"), "ASK 的回答还在：{block}");
    assert!(block.contains(&format!("- [P{}] 《分工》", ps[0])) && block.contains("「分工受市场范围的限制"), "证据账：引过的带出处和原话：{block}");
    assert!(!block.contains("很长的工具结果"), "工具结果不带进来");
    assert!(h.last().unwrap().text().ends_with("第五问：这一问还没答"));
    assert!(h.iter().any(|m| m.parts.iter().any(|p| matches!(p, Part::ToolResult { output, .. } if output.contains("很长的工具结果")))), "第四回原样");

    // 压之前过了窗口的八成，压完小于一半、不到八成
    let window = model.spec().context;
    assert!(compact::over(before, window), "{before} / {window}");
    assert!(done.after < done.before / 2, "{done:?}");
    assert_eq!(done.before, before);
    assert!(!compact::over(compact::estimate_messages(&h), window), "压完不到窗口的八成");
    // 库里的原消息一字没动；引用照旧点得开
    let rows_after: Vec<(i64, String)> = c.prepare("SELECT id, body FROM messages ORDER BY id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
    assert_eq!(rows_before, rows_after);
    let hs = crate::kb::cite::handles(&block);
    assert!(!crate::kb::cite::cites(&c, &hs).unwrap().is_empty());

    // 小环：各块加起来、摘要那一块
    let mut conv2 = conv.clone();
    if let Some(m) = conv2.messages.iter_mut().rev().find(|m| m.author != "you") {
        m.body["context"] = compact::context_note(200_000, 3000, 5000, true);
    }
    let me = compact::measure(&conv2).unwrap();
    assert_eq!((me.window, me.system, me.tools), (200_000, 3000, 5000));
    assert!(me.summary > 0 && me.used == me.system + me.tools + me.summary + me.chat);

    // 再压一次：留不了两句就少留，第四回也盖进去；前面的原话、回答、账照旧在新的那一块里
    let db = std::sync::Mutex::new(c);
    assert!(compact::compact(&db, &uid, &w, compact::KEEP, &no_reads).unwrap().is_some());
    let conv = store::get(&db.lock().unwrap(), &uid).unwrap();
    assert_eq!(conv.summaries.len(), 2);
    let h = run::history(&conv);
    assert_eq!(h.len(), 1, "摘要块和第五问并成一条");
    let block = h[0].text();
    for n in 1..=4 {
        assert!(block.contains(&format!("第{n}问：原话要一字不差")));
    }
    assert!(block.contains("看国内还是国外？") && block.ends_with("第五问：这一问还没答"));
    // 只剩这一问：没什么可盖的
    assert!(compact::compact(&db, &uid, &w, compact::KEEP, &no_reads).unwrap().is_none());
    let c = db.into_inner().unwrap();

    // 删对话连带删摘要
    store::delete(&c, &uid).unwrap();
    let n: i64 = c.query_row("SELECT COUNT(*) FROM chat_summaries", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
}

#[test]
fn compaction_never_covers_a_waiting_card_and_follows_the_branch() {
    let c = memory_db();
    let ps = passages(&c);
    let uid = long_conv(&c, &ps, 3000);
    // 第二回停在 ASK 卡上（还等着）：盖不过去
    let conv = store::get(&c, &uid).unwrap();
    let mut waiting = conv.clone();
    waiting.messages[3].body["waiting"] = json!(true);
    assert!(compact::cut(&waiting, compact::KEEP).is_none());
    // 等着的是最后一回（站主还没说新的）：照常盖前面的
    let mut last = conv.clone();
    last.messages.pop();
    last.messages.last_mut().unwrap().body["waiting"] = json!(true);
    let upto = compact::cut(&last, 1).unwrap();
    assert!(upto < last.messages.len() - 2);

    // 压过以后重答第一问：新的一支上没有这份摘要
    let model = writer_model("## 目标\n摘要");
    let meter = crate::gateway::meter::Meter::new(&crate::db::tests::temp_dir("compact-branch"), 30.0, Default::default());
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let w = compact::Writer { model: &model, meter: &meter, cancel: &cancel };
    let db = std::sync::Mutex::new(c);
    compact::compact(&db, &uid, &w, compact::KEEP, &no_reads).unwrap().unwrap();
    let c = db.into_inner().unwrap();
    let first = store::get(&c, &uid).unwrap().messages[0].position;
    store::add_variant(&c, &uid, first, "重来", &json!({ "text": "重来", "sent": "重来" }), NOW).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    assert!(conv.summaries.is_empty());
    assert_eq!(run::history(&conv).len(), 1);
    // 换回去：摘要又在
    let back = conv.messages[0].variants.as_ref().unwrap().positions[0];
    store::show_variant(&c, &uid, back).unwrap();
    assert_eq!(store::get(&c, &uid).unwrap().summaries.len(), 1);
}

#[test]
fn retain_drops_unknown_handles() {
    use crate::kb::cite::{Handle, retain};
    let keep = |h: Handle| matches!(h, Handle::P(1) | Handle::W(2));
    assert_eq!(retain("甲 [P1]，乙 [P9]，丙 [P1, P9, W2]。", keep), "甲 [P1]，乙 ，丙 [P1, W2]。");
    assert_eq!(retain("没有编号", keep), "没有编号");
}

// ---------- 第 18 期：审核 p10-11 ----------

/// 一回回答：读了几张页图
fn reply_with_pages(c: &Connection, uid: &str, from: usize, n: usize) {
    let img = |i: usize| crate::gateway::images::Image { media_type: "image/png".into(), sha256: format!("{i:064}"), label: format!("第 {i} 页"), data: None };
    let turns = vec![
        call("r", "pdf_render", json!({ "pages": "1" })),
        Message { role: Who::User, parts: vec![Part::ToolResult { call_id: "r".into(), output: "页图".into(), is_error: false, images: (from..from + n).map(img).collect() }] },
        said("看过了。"),
    ];
    run::save_reply(c, uid, "pith", None, &json!({ "paragraphs": ["看过了。"], "transcript": turns, "steps": [] }), NOW).unwrap();
}

/// 审核 M3：小环、压缩前后的数和自动压的判断是同一种估法（页图照真发的算：能看图的只算最近 16 张，看不了的不算）
#[test]
fn the_ring_and_compaction_count_page_images_as_sent() {
    let c = memory_db();
    let uid = store::create(&c, "页图", "pith", &[], None, None, NOW).unwrap();
    for n in 0..3 {
        you(&c, &uid, &format!("第{}问", n + 1));
        reply_with_pages(&c, &uid, n * 10, 10);
    }
    you(&c, &uid, "第四问");
    let with = |vision: bool| {
        let mut conv = store::get(&c, &uid).unwrap();
        conv.messages.iter_mut().rev().find(|m| m.author != "you").unwrap().body["context"] = compact::context_note(1_000_000, 0, 0, vision);
        conv
    };
    let pics = |ms: &[Message]| ms.iter().flat_map(|m| &m.parts).map(|p| if let Part::ToolResult { images, .. } = p { images.len() } else { 0 }).sum::<usize>();
    let all = compact::estimate_messages(&run::history(&with(true)));
    // 看得了图：30 张存着，算最近 16 张（和发请求时的 `run::sendable` 同一份）
    let sent = compact::sendable_history(&with(true), true);
    assert_eq!(pics(&sent), crate::gateway::images::MAX_PER_REQUEST);
    let ring = compact::measure(&with(true)).unwrap();
    assert_eq!(ring.chat, compact::estimate_messages(&sent));
    assert!(ring.chat + 14 * crate::gateway::images::TOKENS_PER_IMAGE <= all + 200, "{} / {all}", ring.chat);
    // 看不了图：一张都不算
    let ring = compact::measure(&with(false)).unwrap();
    assert_eq!(ring.chat, compact::estimate_messages(&run::sendable(&run::history(&with(false)), false)));
    assert!(ring.chat + 30 * crate::gateway::images::TOKENS_PER_IMAGE <= all + 400);
    // 压缩记下的前后：照写摘要的模型看不看得了图，和自动压比的是同一个数
    let model = writer_model("## 目标\n看页图");
    let meter = crate::gateway::meter::Meter::new(&crate::db::tests::temp_dir("compact-pages"), 30.0, Default::default());
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let w = compact::Writer { model: &model, meter: &meter, cancel: &cancel };
    let before = compact::estimate_messages(&compact::sendable_history(&store::get(&c, &uid).unwrap(), model.spec().vision()));
    let db = std::sync::Mutex::new(c);
    let done = compact::compact(&db, &uid, &w, 1, &no_reads).unwrap().unwrap();
    let c = db.into_inner().unwrap();
    assert_eq!(done.before, before);
    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(done.after, compact::estimate_messages(&compact::sendable_history(&conv, model.spec().vision())));
    let s = conv.summaries.last().unwrap();
    assert_eq!((s.tokens_before, s.tokens_after), (done.before as i64, done.after as i64));
    // 存下的摘要不带没人读的编号表
    let raw: String = c.query_row("SELECT summary FROM chat_summaries", [], |r| r.get(0)).unwrap();
    let v: Value = serde_json::from_str(&raw).unwrap();
    assert!(v.get("handles").is_none() && v.get("text").is_some() && v.get("block").is_some(), "{raw}");
    // 发给前端的摘要只有盖到哪、摘要
    let ui = serde_json::to_value(s).unwrap();
    assert_eq!(ui.as_object().unwrap().keys().collect::<Vec<_>>(), ["text", "upto"]);
}

/// 审核 M2：右栏、「审」、调研报告只认看着的这一支读过的；重答丢掉的那一支读的、引的不算，换回去又算
#[test]
fn only_the_branch_shown_counts_as_read() {
    let c = memory_db();
    let ps = passages(&c);
    let p = ps[0];
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    let q = you(&c, &uid, "分工是什么");
    reply(&c, &uid, "kb_search", &format!("[P{p}] 分工受市场范围的限制"), &format!("分工受限 [P{p}]。"));
    let a = store::get(&c, &uid).unwrap().messages.iter().find(|m| m.id == q).unwrap().position;
    let key = format!("P{p}");
    let listed = |c: &Connection| evidence::sources(c, &uid).unwrap().iter().flat_map(|g| g.cites.clone()).any(|x| x.key.map(|k| k.to_string()) == Some(key.clone()));
    let quoted = |c: &Connection| evidence::quotes(c, &uid, evidence::QUOTES_CHARS).unwrap().contains(&format!("[{key}]"));
    let input = json!({ "action": "new", "title": "分工", "short": "分工", "blocks": [{ "type": "para", "text": format!("分工受市场范围的限制 [P{p}]。") }] });
    let write = |c: &Connection| crate::report::write(c, &uid, &input, &crate::report::Seen::default(), &Default::default(), NOW);
    assert!(listed(&c) && quoted(&c));

    // 重答成 B 支：没读、没引
    store::add_variant(&c, &uid, a, "分工是什么", &json!({ "text": "分工是什么", "role": "pith", "sent": "分工是什么" }), NOW).unwrap();
    reply(&c, &uid, "calculate", "2", "不知道。");
    assert!(!listed(&c), "右栏不列 A 支引的");
    assert!(!quoted(&c), "「审」拿不到 A 支读的");
    let e = write(&c).unwrap_err();
    assert!(e.contains("不在这段对话读过的原文里"), "{e}");
    assert!(evidence::on_branch(&c, &uid, &no_reads).unwrap().iter().all(|e| e.key != key));
    // 库里的账（所有支）照旧在：换回去不用补
    assert!(evidence::list(&c, &uid).unwrap().iter().any(|e| e.key == key && e.cited));

    // 换回 A 支：又都算
    store::show_variant(&c, &uid, a).unwrap();
    assert!(listed(&c) && quoted(&c));
    assert!(write(&c).is_ok());
}

/// 审核 M4：重答先加新的一版、成了才撤文件；加不成（那一句不在看着的这一支上）文件不撤、对话不动
#[test]
fn retry_adds_the_version_before_undoing_files() {
    let db = std::sync::Mutex::new(memory_db());
    let data = crate::db::tests::temp_dir("retry-order");
    let (uid, first, reply_at) = {
        let c = db.lock().unwrap();
        let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
        you(&c, &uid, "第一问");
        reply(&c, &uid, "kb_search", "无", "第一答");
        let ms = store::get(&c, &uid).unwrap().messages;
        (uid, ms[0].position, ms[1].position)
    };
    let ask = |position: i64| run::Retry { position, text: "第一问（改）".into(), role: "pith".into(), command: None, env: None, refs: Vec::new() };
    let rows = |db: &std::sync::Mutex<Connection>| -> Vec<(i64, String)> { db.lock().unwrap().prepare("SELECT id, body FROM messages ORDER BY id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect() };
    let before = rows(&db);
    let undone = std::cell::Cell::new(false);
    // 加不成：撤文件那一下不调
    let e = run::retry_in(&db, &data, &uid, &ask(reply_at), "2026-12-04", NOW, || undone.set(true)).unwrap_err();
    assert!(e.contains("只能重答"), "{e}");
    assert!(!undone.get());
    assert_eq!(rows(&db), before);
    // 加得成：撤的时候新的一版已经在了
    let seen = std::cell::Cell::new(0);
    run::retry_in(&db, &data, &uid, &ask(first), "2026-12-04", NOW, || {
        let conv = store::get(&db.lock().unwrap(), &uid).unwrap();
        seen.set(conv.messages.len());
        assert_eq!(conv.messages[0].body["text"], "第一问（改）");
    })
    .unwrap();
    assert_eq!(seen.get(), 1, "撤的时候看着的是新的一版");
}

/// 审核 H1：停在 ASK 卡上的那一支换走了，再答那张卡：不认、卡收掉；两支都不写坏
#[test]
fn a_waiting_card_cannot_be_answered_from_another_branch() {
    let c = memory_db();
    let (uid, _) = super::tests::waiting_conv(&c);
    let p = store::pending_get(&c, &uid).unwrap().unwrap();
    let a = store::get(&c, &uid).unwrap().messages[0].position;
    // 停住的卡还在、站主看到另一版（旧的入口没先收卡）
    store::add_variant(&c, &uid, a, "分工（另一版）", &json!({ "text": "分工（另一版）", "sent": "分工（另一版）" }), NOW).unwrap();
    store::add_message(&c, &uid, "pith", &json!({ "paragraphs": ["B 支的回答"] }), NOW).unwrap();
    let b_rows = |c: &Connection| -> Vec<(i64, String)> { c.prepare("SELECT id, body FROM messages WHERE id <> ?1 ORDER BY id").unwrap().query_map([p.message], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect() };
    let others = b_rows(&c);
    let pick = crate::harness::ask::Answer { skipped: false, items: vec![crate::harness::ask::Picked { picked: vec!["斯密".into()], ..Default::default() }], ..Default::default() };
    let card = p.card.get("id").and_then(Value::as_str).map(str::to_string);
    assert_eq!(run::take_pending(&c, &uid, pick, card.as_deref()).unwrap_err(), run::CARD_GONE);
    assert!(store::pending_get(&c, &uid).unwrap().is_none(), "卡收掉了");
    // B 支一字没动；A 支那一条补上了这一批结果（记成没回答），对话照样成立
    assert_eq!(b_rows(&c), others);
    let (_, body) = store::message_body(&c, p.message).unwrap();
    assert_eq!(body["waiting"], false);
    let turns: Vec<Message> = serde_json::from_value(body["transcript"].clone()).unwrap();
    assert!(matches!(turns.last().unwrap().parts.first(), Some(Part::ToolResult { output, .. }) if output == crate::harness::ask::RETIRED));
    // 换回 A 支：给模型的历史里每个工具调用后面都跟着它的结果
    store::show_variant(&c, &uid, a).unwrap();
    let h = run::history(&store::get(&c, &uid).unwrap());
    let calls: Vec<String> = h.iter().flat_map(|m| &m.parts).filter_map(|p| if let Part::ToolCall { call_id, .. } = p { Some(call_id.clone()) } else { None }).collect();
    let results: Vec<String> = h.iter().flat_map(|m| &m.parts).filter_map(|p| if let Part::ToolResult { call_id, .. } = p { Some(call_id.clone()) } else { None }).collect();
    assert_eq!(calls, results);
}
