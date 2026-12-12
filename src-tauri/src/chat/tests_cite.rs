//! 引用编号整段对话连着编（2.0.3）：两条回答引同一段是同一个号、新的接着编；重答的另一支各算各的；正在写的和存下的一样；
//! 站主写的 [3]；光秃秃的 [3]；老对话补编号；任务卡、请来的角色。

use rusqlite::Connection;
use serde_json::{Value, json};

use super::numbers::{self, Turn};
use super::{guest, run, store, tasks};
use crate::db::tests::memory_db;
use crate::gateway::{Message, Part, Role as Who};
use crate::harness::{GuestReply, Outcome};
use crate::kb::cite::{self, Handle};
use crate::kb::store::{self as kbs, Material};

const NOW: &str = "2026-12-07T10:00:00.000Z";

/// 五份材料各一段（编号）
fn passages(c: &Connection) -> Vec<i64> {
    let kb = kbs::kb_create(c, "读《国富论》", "", NOW).unwrap();
    ["分工靠交换。", "市场小就分不细。", "水运把市场扩大。", "行业年轻时什么都自己做。", "别针厂一天做四万八千枚。"]
        .iter()
        .enumerate()
        .map(|(i, body)| {
            let m = kbs::material_add(c, &Material { kb: kb.clone(), kind: "note".into(), title: format!("笔记 {i}"), body: body.to_string(), stage: 1, ..Default::default() }, NOW).unwrap();
            crate::kb::passages::all(c, m.id).unwrap().into_iter().find(|p| p.role == "body").unwrap().id
        })
        .collect()
}

fn said(text: &str) -> Vec<Message> {
    vec![Message { role: Who::Assistant, parts: vec![Part::Text { text: text.into() }] }]
}

/// 照 App 的路子存一条回答：这一支的表、查库给号、换好正文
fn answer(c: &Connection, uid: &str, text: &str) -> Value {
    let conv = store::get(c, uid).unwrap();
    let mut turn = Turn::of(&conv.messages, None);
    let cites = turn.cites(c, text).unwrap();
    let o = Outcome { text: text.into(), turns: said(text), ..Default::default() };
    let body = run::reply_body(&o, "模拟", None, &cites);
    run::save_reply(c, uid, "pith", None, &body, NOW).unwrap();
    body
}

fn ask(c: &Connection, uid: &str, text: &str) {
    store::add_message(c, uid, "you", &json!({ "text": text, "sent": text }), NOW).unwrap();
}

fn ns(body: &Value) -> Vec<(String, u64)> {
    body["cites"].as_array().unwrap().iter().map(|x| (x["handle"].as_str().unwrap_or("").to_string(), x["n"].as_u64().unwrap())).collect()
}

fn text(body: &Value) -> String {
    body["paragraphs"].as_array().unwrap().iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n")
}

#[test]
fn one_passage_keeps_one_number_and_new_ones_continue() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &uid, "分工为什么受市场限制");
    let a = answer(&c, &uid, &format!("靠交换 [P{}]，市场小分不细 [P{}]。", p[0], p[1]));
    assert_eq!(text(&a), "靠交换 [1]，市场小分不细 [2]。");
    ask(&c, &uid, "再说说水运");
    let b = answer(&c, &uid, &format!("水运 [P{}]；前面说的交换 [P{}]，又见 [P{}–P{}]。", p[2], p[0], p[3], p[4]));
    assert_eq!(text(&b), "水运 [3]；前面说的交换 [1]，又见 [4]–[5]。", "同一段是同一个号，新的接着编");
    assert_eq!(ns(&b), [(format!("P{}", p[2]), 3), (format!("P{}", p[0]), 1), (format!("P{}", p[3]), 4), (format!("P{}", p[4]), 5)]);
    // 表从存下的 cites 拼
    let t = numbers::table(&store::get(&c, &uid).unwrap().messages);
    assert_eq!(t.get(Handle::P(p[1])), Some(2));
    assert_eq!(t.handle_of(5), Some(Handle::P(p[4])));
    // 存进知识库的那一份照旧自己从 1 编
    let cites = Turn::of(&store::get(&c, &uid).unwrap().messages, None).cites(&c, &format!("水运 [P{}]", p[2])).unwrap();
    assert_eq!(cites[0].n, 3);
    let out = cite::with_sources(&format!("水运 [P{}]", p[2]), &cites);
    assert!(out.starts_with("水运 [1]") && out.contains("\n[1] "), "{out}");
}

#[test]
fn a_retried_branch_numbers_along_its_own_ancestors() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &uid, "第一问");
    answer(&c, &uid, &format!("[P{}] [P{}]", p[0], p[1]));
    ask(&c, &uid, "第二问");
    let second = store::get(&c, &uid).unwrap().messages.last().unwrap().position;
    let old = answer(&c, &uid, &format!("[P{}]", p[2]));
    assert_eq!(text(&old), "[3]");
    // 重答第二问：另一支只看自己的祖先，P(p[2]) 不在上面，新引的 p[3] 也是 3
    store::add_variant(&c, &uid, second, "第二问（改）", &json!({ "text": "第二问（改）", "sent": "第二问（改）" }), NOW).unwrap();
    let new = answer(&c, &uid, &format!("[P{}] 和 [P{}]", p[3], p[0]));
    assert_eq!(text(&new), "[3] 和 [1]");
    // 换回原来那一版：那一支的表里 3 还是 p[2]
    store::show_variant(&c, &uid, second).unwrap();
    let t = numbers::table(&store::get(&c, &uid).unwrap().messages);
    assert_eq!(t.handle_of(3), Some(Handle::P(p[2])));
}

#[test]
fn what_is_shown_while_writing_matches_what_is_saved() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &uid, "一问");
    answer(&c, &uid, &format!("[P{}]", p[0]));
    ask(&c, &uid, "二问");
    // 中间夹一个库里没有的编号：正在写时查过、不给号，后面的号不跳
    let raw = format!("新的 [P{}]，没有的 [P999999]，旧的 [P{}]，再新的 [W888888] 和 [P{}]。", p[1], p[0], p[2]);
    let turn = Turn::of(&store::get(&c, &uid).unwrap().messages, None);
    let gone: Vec<Handle> = cite::handles(&raw).into_iter().filter(|h| !cite::exists(&c, *h).unwrap()).collect();
    let live = turn.live(&raw, &gone);
    let saved = answer(&c, &uid, &raw);
    assert_eq!(live, text(&saved));
    assert_eq!(live, "新的 [2]，没有的 [P999999]，旧的 [1]，再新的 [W888888] 和 [3]。");
    // 写到一半（编号还没写完）也不出错
    assert_eq!(turn.live(&raw[..raw.find("[P999999").unwrap() + 4], &gone), "新的 [2]，没有的 [P99");
}

#[test]
fn the_number_the_user_writes_is_spelled_out_for_the_model() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &uid, "一问");
    answer(&c, &uid, &format!("[P{}] [P{}] [P{}]", p[0], p[1], p[2]));
    let data = std::env::temp_dir().join("pith-tests-cite-alias");
    let conv = store::get(&c, &uid).unwrap();
    let body = run::you_body(&c, &data, &conv, "展开 [3]，还有 [9] 和 [3]", "pith", "2026-12-07", None).unwrap();
    let sent = body["sent"].as_str().unwrap();
    assert!(sent.ends_with(&format!("（站主说的 [3] 是 [P{}]。）", p[2])), "{sent}");
    assert!(!sent.contains("[9] 是"), "表里没有的号不管");
    assert_eq!(body["text"], "展开 [3]，还有 [9] 和 [3]", "站主看到的原样");
    let plain = run::you_body(&c, &data, &conv, "接着说", "pith", "2026-12-07", None).unwrap();
    assert!(!plain["sent"].as_str().unwrap().contains("站主说的"));
}

#[test]
fn a_bare_number_is_drawn_only_when_the_user_just_used_it() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &uid, "一问");
    answer(&c, &uid, &format!("[P{}] [P{}] [P{}]", p[0], p[1], p[2]));
    // 站主这一句写了 [3]：模型照写的 [3] 画成那一段，新的接着编
    ask(&c, &uid, "展开 [3]");
    let b = answer(&c, &uid, &format!("你说的 [3] 讲水运，另见 [P{}]。论文自己的 [7] 不动。", p[3]));
    assert_eq!(text(&b), "你说的 [3] 讲水运，另见 [4]。论文自己的 [7] 不动。", "程序不改模型的话");
    assert_eq!(ns(&b), [(format!("P{}", p[2]), 3), (format!("P{}", p[3]), 4)]);
    // 站主这一句没写：光秃秃的 [2] 原样，不当成那一段
    ask(&c, &uid, "接着说");
    let d = answer(&c, &uid, "文献 [2] 说过。");
    assert_eq!(text(&d), "文献 [2] 说过。");
    assert!(ns(&d).is_empty());
}

#[test]
fn guests_and_task_cards_share_the_table() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &uid, "一问");
    answer(&c, &uid, &format!("[P{}] [P{}]", p[0], p[1]));
    ask(&c, &uid, "请审稿人看看");
    let mut turn = Turn::of(&store::get(&c, &uid).unwrap().messages, None);
    let g = GuestReply { role: "reviewer".into(), name: "审稿人".into(), text: format!("最弱的是 [P{}]，[P{}] 站得住。", p[2], p[0]), ..Default::default() };
    guest::save(&c, &uid, "pith", &[g], &mut turn, NOW).unwrap();
    let cites = turn.cites(&c, &format!("审稿人说 [P{}]，我补 [P{}]。", p[2], p[3])).unwrap();
    let o = Outcome { text: format!("审稿人说 [P{}]，我补 [P{}]。", p[2], p[3]), ..Default::default() };
    run::save_reply(&c, &uid, "pith", None, &run::reply_body(&o, "模拟", None, &cites), NOW).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    let guest = conv.messages.iter().find(|m| guest::is_guest(&m.body)).unwrap();
    assert_eq!(text(&guest.body), "最弱的是 [3]，[1] 站得住。");
    assert_eq!(text(&conv.messages.last().unwrap().body), "审稿人说 [3]，我补 [4]。");
    // 后台的活交回的报告：接着这一支编
    let ask_ = crate::harness::crew::TaskAsk { kind: crate::harness::crew::Crewed::Read, title: "读".into(), task: "读".into(), ask: "读".into(), given: Vec::new() };
    tasks::insert(&c, &uid, "T-1", &ask_, NOW).unwrap();
    tasks::land(&c, "T-1", &tasks::Done { status: "done", report: format!("读到 [P{}] 和 [P{}]。", p[4], p[1]), note: String::new(), cost_usd: 0.0, steps: Vec::new() }, NOW).unwrap();
    tasks::post_ready(&c, &uid, NOW).unwrap();
    let card = store::get(&c, &uid).unwrap().messages.into_iter().rfind(|m| m.author == tasks::AUTHOR).unwrap();
    assert_eq!(card.body["task"]["report"], "读到 [5] 和 [2]。");
    assert_eq!(ns(&card.body), [(format!("P{}", p[4]), 5), (format!("P{}", p[1]), 2)]);
}

#[test]
fn the_summary_shown_to_people_uses_the_branch_numbers() {
    let mut t = cite::Numbers::default();
    t.assign(Handle::P(12));
    t.assign(Handle::W(5));
    assert_eq!(numbers::summary_for_ui("查到 [P12, W5]，没核的 [P99]。", &t), "查到 [1][2]，没核的。");
}

/// 2.0.3 以前的存法：每条各自从 1 编，页边注没有 handle
fn old_body(c: &Connection, raw: &str) -> Value {
    let cites = cite::cites(c, &cite::handles(raw)).unwrap();
    let o = Outcome { text: raw.into(), turns: said(raw), ..Default::default() };
    let mut b = run::reply_body(&o, "模拟", None, &cites);
    for x in b["cites"].as_array_mut().unwrap() {
        x.as_object_mut().unwrap().remove("handle");
    }
    b
}

#[test]
fn old_conversations_are_renumbered_once_and_odd_ones_are_left_alone() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &uid, "一问");
    store::add_message(&c, &uid, "pith", &old_body(&c, &format!("[P{}] [P{}]", p[0], p[1])), NOW).unwrap();
    ask(&c, &uid, "二问");
    let second = old_body(&c, &format!("[P{}] 和 [P{}]", p[2], p[0]));
    assert_eq!(text(&second), "[1] 和 [2]");
    store::add_message(&c, &uid, "pith", &second, NOW).unwrap();
    // 请来的角色（said）、任务卡（said + task.report）
    let mut g = old_body(&c, &format!("[P{}]", p[3]));
    g["guest"] = json!(true);
    g["said"] = json!(format!("[P{}]", p[3]));
    store::add_message(&c, &uid, "reviewer", &g, NOW).unwrap();
    let report = format!("报告 [P{}][P{}]", p[1], p[4]);
    let rc = cite::cites(&c, &cite::handles(&report)).unwrap();
    let mut card = json!({ "task": { "report": cite::number(&report, &cite::order_of(&rc)), "status": "done" }, "cites": rc, "said": report });
    for x in card["cites"].as_array_mut().unwrap() {
        x.as_object_mut().unwrap().remove("handle");
    }
    store::add_message(&c, &uid, tasks::AUTHOR, &card, NOW).unwrap();
    // 存下的正文和原文对不上的（改过、拼法不明）：不动，号照样占着
    let mut odd = old_body(&c, &format!("[P{}]", p[2]));
    odd["paragraphs"] = json!(["别处改过的 [1]"]);
    store::add_message(&c, &uid, "pith", &odd, NOW).unwrap();
    ask(&c, &uid, "三问");
    store::add_message(&c, &uid, "pith", &old_body(&c, &format!("[P{}]", p[1])), NOW).unwrap();

    assert_eq!(numbers::backfill(&c, &uid).unwrap(), 5);
    let ms: Vec<Value> = store::get(&c, &uid).unwrap().messages.into_iter().filter(|m| m.author != "you").map(|m| m.body).collect();
    assert_eq!(text(&ms[0]), "[1] [2]");
    assert_eq!(text(&ms[1]), "[3] 和 [1]");
    assert_eq!(ns(&ms[1]), [(format!("P{}", p[2]), 3), (format!("P{}", p[0]), 1)]);
    assert_eq!(text(&ms[2]), "[4]", "请来的角色");
    assert_eq!(ms[3]["task"]["report"], "报告 [2][5]", "任务卡");
    assert_eq!(text(&ms[4]), "别处改过的 [1]", "对不上的不动");
    assert!(ms[4]["cites"][0].get("handle").is_none());
    assert_eq!(text(&ms[5]), "[2]");
    // 只做一次；之后新的接着编（不撞老的号）
    assert_eq!(numbers::backfill(&c, &uid).unwrap(), 0);
    ask(&c, &uid, "四问");
    let next = answer(&c, &uid, &format!("[P{}] [P{}]", p[2], p[4]));
    assert_eq!(text(&next), "[3] [5]");
    // 删对话连带删记号
    store::delete(&c, &uid).unwrap();
    let left: i64 = c.query_row("SELECT COUNT(*) FROM settings WHERE key = ?1", [numbers::mark_key(&uid)], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}

#[test]
fn bare_numbers_and_aliases_are_read_without_touching_other_brackets() {
    assert_eq!(cite::bare("看 [3] 和 [12]，[P4] 不算，[3] 重复，[] 和 [1234567] 不算"), [3, 12]);
    let a = [(3, Handle::P(7))];
    assert_eq!(cite::with_aliases("看 [3]，[4] 不动", &a), "看 [P7]，[4] 不动");
    assert_eq!(Handle::parse("W45"), Some(Handle::W(45)));
    assert_eq!(Handle::parse("X1"), None);
    let mut t = cite::Numbers::default();
    t.note(Some(Handle::P(1)), 1);
    t.note(Some(Handle::P(2)), 1);
    assert_eq!(t.get(Handle::P(2)), None, "号被占了不记");
    assert_eq!(t.assign(Handle::P(2)), 2);
}

#[test]
fn the_live_view_numbers_with_the_branch_table() {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &uid, "一问");
    answer(&c, &uid, &format!("[P{}] [P{}]", p[0], p[1]));
    ask(&c, &uid, "二问");
    let turn = Turn::of(&store::get(&c, &uid).unwrap().messages, None);
    let runs = run::Runs::default();
    let view = Arc::new(Mutex::new(run::LiveView { text: format!("新 [P{}]，旧 [P{}]", p[2], p[1]), turn, ..Default::default() }));
    runs.watch(&uid, view, Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
    assert_eq!(runs.view(&uid).unwrap().text, "新 [3]，旧 [2]");
}

#[test]
fn the_ring_counts_only_system_and_tools_before_anything_is_said() {
    let m = super::compact::measure_with(None, super::compact::Fixed { window: 1_000_000, vision: true, system: 3000, tools: 9000 });
    assert_eq!((m.window, m.used, m.chat, m.can_compact), (1_000_000, 12_000, 0, false));
}

#[test]
fn a_card_posted_before_the_old_conversation_is_opened_does_not_collide() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &uid, "一问");
    store::add_message(&c, &uid, "pith", &old_body(&c, &format!("[P{}] [P{}]", p[0], p[1])), NOW).unwrap();
    ask(&c, &uid, "二问");
    store::add_message(&c, &uid, "pith", &old_body(&c, &format!("[P{}] 和 [P{}]", p[2], p[0])), NOW).unwrap();
    // 升级后站主还没打开，后台的活先交回了
    let ask_ = crate::harness::crew::TaskAsk { kind: crate::harness::crew::Crewed::Read, title: "读".into(), task: "读".into(), ask: "读".into(), given: Vec::new() };
    tasks::insert(&c, &uid, "T-1", &ask_, NOW).unwrap();
    tasks::land(&c, "T-1", &tasks::Done { status: "done", report: format!("读到 [P{}] 和 [P{}]。", p[4], p[1]), note: String::new(), cost_usd: 0.0, steps: Vec::new() }, NOW).unwrap();
    tasks::post_ready(&c, &uid, NOW).unwrap();
    // 再打开：已经补过，不再动
    assert_eq!(numbers::backfill(&c, &uid).unwrap(), 0);
    let ms: Vec<Value> = store::get(&c, &uid).unwrap().messages.into_iter().filter(|m| m.author != "you").map(|m| m.body).collect();
    assert_eq!(text(&ms[0]), "[1] [2]");
    assert_eq!(text(&ms[1]), "[3] 和 [1]", "老的照样重排");
    assert_eq!(ms[2]["task"]["report"], "读到 [4] 和 [2]。", "卡接着编");
    let t = numbers::table(&store::get(&c, &uid).unwrap().messages);
    assert_eq!((t.handle_of(3), t.handle_of(4)), (Some(Handle::P(p[2])), Some(Handle::P(p[4]))), "号不撞");
}

/// 一页网页、一块
fn web_block(c: &Connection, url: &str, body: &str) -> i64 {
    let page = crate::web::store::NewPage { url, final_url: url, title: "网页", sha256: url, ext: "html", kind: "html", fetched_at: NOW, blocks: vec![crate::web::store::NewBlock { role: "body".into(), text: body.into(), ..Default::default() }], ..Default::default() };
    let id = crate::web::store::save(c, &page, None).unwrap();
    crate::web::store::blocks(c, id).unwrap()[0].id
}

#[test]
fn old_web_cites_are_renumbered_only_when_the_block_checks_out() {
    let c = memory_db();
    let p = passages(&c);
    let a = web_block(&c, "https://a.example.invalid/", "运河让市场变大。");
    let b = web_block(&c, "https://b.example.invalid/", "港口城市先富起来。");
    // 两块都在：重排
    let ok = store::create(&c, "网页", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &ok, "一问");
    store::add_message(&c, &ok, "pith", &old_body(&c, &format!("[P{}]，又见 [W{a}, W{b}]", p[0])), NOW).unwrap();
    assert_eq!(numbers::backfill(&c, &ok).unwrap(), 1);
    let m = store::get(&c, &ok).unwrap().messages.pop().unwrap().body;
    assert_eq!(ns(&m), [(format!("P{}", p[0]), 1), (format!("W{a}"), 2), (format!("W{b}"), 3)]);
    // 一处同时引两个网页、其中一块后来不在库里了：认不准是哪一块，整条不动
    let odd = store::create(&c, "网页二", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &odd, "一问");
    let body = old_body(&c, &format!("见 [W{a}, W{b}]"));
    store::add_message(&c, &odd, "pith", &body, NOW).unwrap();
    c.execute("DELETE FROM web_blocks WHERE id = ?1", [a]).unwrap();
    assert_eq!(numbers::backfill(&c, &odd).unwrap(), 0);
    assert_eq!(store::get(&c, &odd).unwrap().messages.pop().unwrap().body, body);
}

#[test]
fn an_answered_line_lends_no_aliases_to_the_next_turn() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    ask(&c, &uid, "一问");
    answer(&c, &uid, &format!("[P{}] [P{}] [P{}]", p[0], p[1], p[2]));
    ask(&c, &uid, "展开 [3]");
    assert_eq!(Turn::of(&store::get(&c, &uid).unwrap().messages, None).aliases, [(3, Handle::P(p[2]))]);
    answer(&c, &uid, "好。");
    // 后台的活做完自己接的一回：站主那句已经答过，它的 [3] 不算
    let ms = store::get(&c, &uid).unwrap().messages;
    assert!(Turn::of(&ms, None).aliases.is_empty());
    // 接着写回停在 ASK 卡上的那一条：那条不算，站主那句还没答完
    assert_eq!(Turn::of(&ms, Some(ms.last().unwrap().id)).aliases, [(3, Handle::P(p[2]))]);
}

#[test]
fn bare_numbers_skip_code_and_glued_brackets() {
    assert_eq!(cite::bare("a[1]、x[0][2]、_[4] 不算；见[3] 算，[5] 算"), [3, 5]);
    assert_eq!(cite::bare("行内 `v[6]` 和 ``[7]`` 不算，没收的 `[8] 算"), [8]);
    assert_eq!(cite::bare("前 [9]\n```python\nx = [10]\n```\n后 [11]\n~~~\n[12]"), [9, 11]);
}

#[test]
fn a_calc_number_in_the_reply_shows_the_formula() {
    let mut body = serde_json::json!({ "paragraphs": ["相差的 8.1 个百分点 [C1] 不能直接比 [2]。", "没算过的 [C9] 留着"] });
    let calcs = [(1u32, crate::chat::calcs::Calc { expr: "21.3 - 13.2".into(), value: "8.1".into() })].into_iter().collect();
    crate::chat::body::show_calcs(&mut body, &calcs);
    assert_eq!(body["paragraphs"][0], "相差的 8.1 个百分点（21.3 - 13.2 = 8.1）不能直接比 [2]。");
    assert_eq!(body["paragraphs"][1], "没算过的 [C9] 留着");
}
