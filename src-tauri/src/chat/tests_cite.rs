//! 引用编号整段对话连着编（2.0.3）：两条回答引同一段是同一个号、新的接着编；重答的另一支各算各的；正在写的和存下的一样；
//! 站主写的 [3]；光秃秃的 [3]；老对话补编号。

use rusqlite::Connection;
use serde_json::{Value, json};

use super::numbers::{self, Turn};
use super::{run, store};
use crate::db::tests::memory_db;
use crate::gateway::{Message, Part, Role as Who};
use crate::harness::Outcome;
use crate::kb::cite::{self, Handle};
use crate::kb::store::{self as kbs, Material};

const NOW: &str = "2026-12-07T10:00:00.000Z";

/// 五份材料各一段（编号）
fn passages(c: &Connection) -> Vec<i64> {
    ["分工靠交换。", "市场小就分不细。", "水运把市场扩大。", "行业年轻时什么都自己做。", "别针厂一天做四万八千枚。"]
        .iter()
        .enumerate()
        .map(|(i, body)| {
            let m = kbs::material_add(c, &Material { kind: "full".into(), title: format!("笔记 {i}"), body: body.to_string(), ..Default::default() }, NOW).unwrap();
            crate::kb::passages::all(c, m.id).unwrap().into_iter().find(|p| p.role == "body").unwrap().id
        })
        .collect()
}

fn said(text: &str) -> Vec<Message> {
    vec![Message { role: Who::Assistant, parts: vec![Part::Text { text: text.into() }] }]
}

/// 这一支最后一条消息的 id
fn b_id(c: &Connection, uid: &str) -> i64 {
    store::get(c, uid).unwrap().messages.last().unwrap().id
}

/// 照 App 的路子存一条回答：这一支的表、查库给号、换好正文
fn answer(c: &Connection, uid: &str, text: &str) -> Value {
    let conv = store::get(c, uid).unwrap();
    let mut turn = Turn::of(&conv.messages, None);
    let cites = turn.cites(c, text).unwrap();
    let o = Outcome { text: text.into(), turns: said(text), ..Default::default() };
    let body = run::reply_body(&o, "模拟", &cites, &turn.kept());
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
    let uid = store::create(&c, "分工", NOW).unwrap();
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
}

#[test]
fn a_retried_branch_numbers_along_its_own_ancestors() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", NOW).unwrap();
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
    let uid = store::create(&c, "分工", NOW).unwrap();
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

/// 反方意见（3.4.0 第 4 期）和正文共一张表：正文先编、反方接着编；反方里正文没出现的号也进 `cites`，存下的反方换成 [n]，
/// 和正在写时（`live_all`）一样
#[test]
fn rebuttals_share_the_numbers_with_the_answer() {
    use crate::harness::confront::Rebuttal;
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", NOW).unwrap();
    ask(&c, &uid, "一问");
    answer(&c, &uid, &format!("[P{}]", p[0]));
    ask(&c, &uid, "二问");
    let text = format!("推荐 A [P{}]，旧的 [P{}]。", p[1], p[0]);
    let rebuttal = format!("样本太小 [P{}]，又见 [P{}]。", p[2], p[1]);
    let o = Outcome {
        text: text.clone(),
        turns: said(&text),
        rebuttals: vec![Rebuttal { round: 1, model: "neon".into(), text: rebuttal.clone(), ..Default::default() }],
        ..Default::default()
    };
    let all = super::body::cite_text(&o);
    assert!(all.starts_with(&text) && all.ends_with(&rebuttal), "正文在前、反方接着：{all}");
    let turn = Turn::of(&store::get(&c, &uid).unwrap().messages, None);
    let live = turn.live_all(&[&text, &rebuttal], &[]);
    let mut turn = Turn::load(&c, &uid, None).unwrap();
    let cites = turn.cites(&c, &all).unwrap();
    let body = run::reply_body(&o, "模拟", &cites, &[]);
    assert_eq!(self::text(&body), "推荐 A [2]，旧的 [1]。");
    assert_eq!(body["rebuttals"][0]["text"], "样本太小 [3]，又见 [2]。", "反方里的号照 cites 换");
    assert_eq!(ns(&body), [(format!("P{}", p[1]), 2), (format!("P{}", p[0]), 1), (format!("P{}", p[2]), 3)], "只在反方里出现的号也在 cites 里");
    assert_eq!(live, [self::text(&body), body["rebuttals"][0]["text"].as_str().unwrap().to_string()], "正在写时和存下的一样");
}

#[test]
fn the_number_the_user_writes_is_spelled_out_for_the_model() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", NOW).unwrap();
    ask(&c, &uid, "一问");
    answer(&c, &uid, &format!("[P{}] [P{}] [P{}]", p[0], p[1], p[2]));
    let data = std::env::temp_dir().join("pith-tests-cite-alias");
    let conv = store::get(&c, &uid).unwrap();
    let body = run::you_body(&c, &data, &conv, "展开 [3]，还有 [9] 和 [3]", "2026-12-07", None).unwrap();
    let sent = body["sent"].as_str().unwrap();
    assert!(sent.ends_with(&format!("（站主说的 [3] 是 [P{}]。）", p[2])), "{sent}");
    assert!(!sent.contains("[9] 是"), "表里没有的号不管");
    assert_eq!(body["text"], "展开 [3]，还有 [9] 和 [3]", "站主看到的原样");
    let plain = run::you_body(&c, &data, &conv, "接着说", "2026-12-07", None).unwrap();
    assert!(!plain["sent"].as_str().unwrap().contains("站主说的"));
}

#[test]
fn a_bare_number_is_drawn_only_when_the_user_just_used_it() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", NOW).unwrap();
    ask(&c, &uid, "一问");
    answer(&c, &uid, &format!("[P{}] [P{}] [P{}]", p[0], p[1], p[2]));
    // 站主这一句写了 [3]：模型照写的 [3] 画成那一段，新的接着编
    ask(&c, &uid, "展开 [3]");
    let b = answer(&c, &uid, &format!("你说的 [3] 讲水运，另见 [P{}]。论文自己的 [7] 不动。", p[3]));
    // 模型自己写的 [7] 不是编号：存成 \[7]，界面照字面画成 [7]（不然和换好的号分不出来，会画成上标）
    assert_eq!(text(&b), "你说的 [3] 讲水运，另见 [4]。论文自己的 \\[7] 不动。");
    let live = Turn::of(&store::get(&c, &uid).unwrap().messages, Some(b_id(&c, &uid))).live(&format!("你说的 [3] 讲水运，另见 [P{}]。论文自己的 [7] 不动。", p[3]), &[]);
    assert_eq!(live, text(&b), "正在写时和存下的一样");
    assert_eq!(ns(&b), [(format!("P{}", p[2]), 3), (format!("P{}", p[3]), 4)]);
    // 站主这一句没写：光秃秃的 [2] 原样，不当成那一段
    ask(&c, &uid, "接着说");
    let d = answer(&c, &uid, "文献 [2] 说过。");
    assert_eq!(text(&d), "文献 \\[2] 说过。", "这个号在表里也不当成那一段");
    assert!(ns(&d).is_empty());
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
    let mut b = run::reply_body(&o, "模拟", &cites, &[]);
    for x in b["cites"].as_array_mut().unwrap() {
        x.as_object_mut().unwrap().remove("handle");
    }
    b
}

#[test]
fn old_conversations_are_renumbered_once_and_odd_ones_are_left_alone() {
    let c = memory_db();
    let p = passages(&c);
    let uid = store::create(&c, "分工", NOW).unwrap();
    ask(&c, &uid, "一问");
    store::add_message(&c, &uid, "pith", &old_body(&c, &format!("[P{}] [P{}]", p[0], p[1])), NOW).unwrap();
    ask(&c, &uid, "二问");
    let second = old_body(&c, &format!("[P{}] 和 [P{}]", p[2], p[0]));
    assert_eq!(text(&second), "[1] 和 [2]");
    store::add_message(&c, &uid, "pith", &second, NOW).unwrap();
    // 存下的正文和原文对不上的（改过、拼法不明）：不动，号照样占着
    let mut odd = old_body(&c, &format!("[P{}]", p[2]));
    odd["paragraphs"] = json!(["别处改过的 [1]"]);
    store::add_message(&c, &uid, "pith", &odd, NOW).unwrap();
    ask(&c, &uid, "三问");
    store::add_message(&c, &uid, "pith", &old_body(&c, &format!("[P{}]", p[1])), NOW).unwrap();

    assert_eq!(numbers::backfill(&c, &uid).unwrap(), 3);
    let ms: Vec<Value> = store::get(&c, &uid).unwrap().messages.into_iter().filter(|m| m.author != "you").map(|m| m.body).collect();
    assert_eq!(text(&ms[0]), "[1] [2]");
    assert_eq!(text(&ms[1]), "[3] 和 [1]");
    assert_eq!(ns(&ms[1]), [(format!("P{}", p[2]), 3), (format!("P{}", p[0]), 1)]);
    assert_eq!(text(&ms[2]), "别处改过的 [1]", "对不上的不动");
    assert!(ms[2]["cites"][0].get("handle").is_none());
    assert_eq!(text(&ms[3]), "[2]");
    // 只做一次；之后新的接着编（不撞老的号）
    assert_eq!(numbers::backfill(&c, &uid).unwrap(), 0);
    ask(&c, &uid, "四问");
    let next = answer(&c, &uid, &format!("[P{}] [P{}]", p[2], p[4]));
    assert_eq!(text(&next), "[3] [4]");
    // 删对话连带删记号
    store::delete(&c, &uid).unwrap();
    let left: i64 = c.query_row("SELECT COUNT(*) FROM settings WHERE key = ?1", [numbers::mark_key(&uid)], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}

#[test]
fn bare_numbers_the_model_wrote_itself_are_escaped() {
    // 不是站主这一回写过的号：前面加反斜杠；已经加过的、链接、代码里的、编号（[P7]）、紧挨在字母后面的不动
    assert_eq!(cite::escape_bare("即番茄[2]」，见 [3] 和 [12]。", &[3]), "即番茄\\[2]」，见 [3] 和 \\[12]。");
    assert_eq!(cite::escape_bare("\\[2] [P7] a[1] `x [4]` [5](https://a.b)", &[]), "\\[2] [P7] a[1] `x [4]` [5](https://a.b)");
    assert_eq!(cite::escape_bare("没有方括号", &[]), "没有方括号");
}

#[test]
fn bare_numbers_and_aliases_are_read_without_touching_other_brackets() {
    assert_eq!(cite::bare("看 [3] 和 [12]，[P4] 不算，[3] 重复，[] 和 [1234567] 不算"), [3, 12]);
    let a = [(3, Handle::P(7))];
    assert_eq!(cite::with_aliases("看 [3]，[4] 不动", &a), "看 [P7]，[4] 不动");
    assert_eq!(Handle::parse("W45"), Some(Handle::W(45)));
    for wrong in ["X1", "P08", "P0", "P-1", "P+1", "P", "P1a"] {
        assert_eq!(Handle::parse(wrong), None, "{wrong}");
    }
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
    let uid = store::create(&c, "分工", NOW).unwrap();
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
    let ok = store::create(&c, "网页", NOW).unwrap();
    ask(&c, &ok, "一问");
    store::add_message(&c, &ok, "pith", &old_body(&c, &format!("[P{}]，又见 [W{a}, W{b}]", p[0])), NOW).unwrap();
    assert_eq!(numbers::backfill(&c, &ok).unwrap(), 1);
    let m = store::get(&c, &ok).unwrap().messages.pop().unwrap().body;
    assert_eq!(ns(&m), [(format!("P{}", p[0]), 1), (format!("W{a}"), 2), (format!("W{b}"), 3)]);
    // 一处同时引两个网页、其中一块后来不在库里了：认不准是哪一块，整条不动
    let odd = store::create(&c, "网页二", NOW).unwrap();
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
    let uid = store::create(&c, "分工", NOW).unwrap();
    ask(&c, &uid, "一问");
    answer(&c, &uid, &format!("[P{}] [P{}] [P{}]", p[0], p[1], p[2]));
    ask(&c, &uid, "展开 [3]");
    assert_eq!(Turn::of(&store::get(&c, &uid).unwrap().messages, None).aliases, [(3, Handle::P(p[2]))]);
    answer(&c, &uid, "好。");
    // 站主那句已经答过：它的 [3] 不算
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
