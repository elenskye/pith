//! 报告的核对、版本、知识库、导出、可信度名单。一回里走一遍的在 `chat/tests_report.rs`。

use rusqlite::Connection;
use serde_json::{Value, json};

use super::*;
use crate::chat::{run, store as chats};
use crate::db::tests::memory_db;
use crate::gateway::{Message, Part, Role as Who};
use crate::kb::store::{self as kbs, Material};

const NOW: &str = "2026-12-05T10:00:00.000Z";
const LATER: &str = "2026-12-05T11:00:00.000Z";

/// 一个库、一段带数的笔记、一段对话（读过那一段，账里有它）：（对话, 段的编号, 库）
fn setup(c: &Connection) -> (String, i64, String) {
    let kb = kbs::kb_create(c, "调查", "", NOW).unwrap();
    kbs::material_add(c, &Material { kb: kb.clone(), kind: "note".into(), title: "统计局公报".into(), body: "2023 年 6 月 16–24 岁城镇青年失业率是 21.3%，新口径下 2024 年 6 月是 13.2%。".into(), ..Default::default() }, NOW).unwrap();
    let p: i64 = c.query_row("SELECT MIN(id) FROM passages", [], |r| r.get(0)).unwrap();
    let conv = chats::create(c, "青年失业率", "pith", std::slice::from_ref(&kb), None, None, NOW).unwrap();
    chats::add_message(c, &conv, "you", &json!({ "text": "青年失业率", "sent": "青年失业率" }), NOW).unwrap();
    let turns = vec![
        Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: "k".into(), name: "kb_search".into(), input: json!({ "query": "失业率" }), signature: None }] },
        Message { role: Who::User, parts: vec![Part::ToolResult { call_id: "k".into(), output: format!("[P{p}] 2023 年 6 月 16–24 岁城镇青年失业率是 21.3%"), is_error: false, images: vec![] }] },
        Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: "c".into(), name: "calculate".into(), input: json!({ "expression": "21.3 - 13.2" }), signature: None }] },
        Message { role: Who::User, parts: vec![Part::ToolResult { call_id: "c".into(), output: "C1 = 21.3 - 13.2 = 8.1".into(), is_error: false, images: vec![] }] },
        Message { role: Who::Assistant, parts: vec![Part::Text { text: "差 8.1 个百分点。".into() }] },
    ];
    run::save_reply(c, &conv, "pith", None, &json!({ "paragraphs": ["差 8.1 个百分点。"], "transcript": turns }), NOW).unwrap();
    (conv, p, kb)
}

fn seen(c: &Connection, conv: &str) -> Seen {
    Seen { handles: Default::default(), calcs: saved_calcs(c, conv).unwrap() }
}

fn new_report(p: i64) -> Value {
    json!({
        "action": "new",
        "title": "青年失业率怎么算",
        "short": format!("2023 年 6 月是 21.3% [P{p}]，换了口径以后差 [C1] 个百分点。"),
        "blocks": [
            { "type": "heading", "text": "口径改过" },
            { "type": "para", "text": format!("旧口径 21.3% [P{p}]。") },
            { "type": "quote", "text": "21.3%", "ref": format!("P{p}") },
            { "type": "figure", "kind": "line", "title": "失业率", "unit": "%", "series": [{ "name": "中国", "points": [{ "x": 2023, "y": "21.30", "ref": format!("P{p}") }, { "x": "差", "y": 8.1, "ref": "C1" }] }], "note": "2023 年 12 月起不含在校生" }
        ],
        "sources": [
            { "ref": format!("P{p}"), "title": "统计局公报", "producer": "cn_gov_stats", "tier": "high" },
            { "ref": format!("P{p}"), "title": "ILO", "producer": "intl_org" }
        ],
        "gaps": "日本的数没查。"
    })
}

fn count(c: &Connection, table: &str) -> i64 {
    c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

#[test]
fn every_handle_must_be_in_the_ledger_and_every_number_must_match() {
    let c = memory_db();
    let (conv, p, _) = setup(&c);
    let t = TrustTable::default();
    let s = seen(&c, &conv);
    assert_eq!(s.calcs[&1], Calc { expr: "21.3 - 13.2".into(), value: "8.1".into() });
    let try_with = |f: &dyn Fn(&mut Value)| {
        let mut input = new_report(p);
        f(&mut input);
        write(&c, &conv, &input, &s, &t, NOW)
    };
    // 账外的编号：整个调用不写
    let e = try_with(&|v| v["short"] = json!(format!("{} [W999]", v["short"].as_str().unwrap()))).unwrap_err();
    assert!(e.contains("短答的 [W999] 不在这段对话读过的原文里"), "{e}");
    let e = try_with(&|v| v["blocks"][1]["text"] = json!("算出来 [C7]。")).unwrap_err();
    assert!(e.contains("块 b2 的 [C7] 不是这段对话算过的"), "{e}");
    let e = try_with(&|v| v["blocks"][2]["ref"] = json!("P99999")).unwrap_err();
    assert!(e.contains("引文 b3 的 [P99999]"), "{e}");
    // 图上的数：段里没有的拒，计算对不上的拒
    let e = try_with(&|v| v["blocks"][3]["series"][0]["points"][0]["y"] = json!(22.4)).unwrap_err();
    assert!(e.contains("图 b4「中国」2023 那一点写的是 22.4") && e.contains("那段原文里没有这个数"), "{e}");
    let e = try_with(&|v| v["blocks"][3]["series"][0]["points"][1]["y"] = json!(8.2)).unwrap_err();
    assert!(e.contains("[C1] 算出来是 8.1") && e.contains("对不上"), "{e}");
    let e = try_with(&|v| v["blocks"][3]["series"][0]["points"][1]["ref"] = json!("")).unwrap_err();
    assert!(e.contains("没写 ref"), "{e}");
    let e = try_with(&|v| v["blocks"][3]["series"][0]["points"][1]["y"] = json!("很多")).unwrap_err();
    assert!(e.contains("不是数"), "{e}");
    let e = try_with(&|v| v["sources"][0]["producer"] = json!("gossip")).unwrap_err();
    assert!(e.contains("producer「gossip」不认得"), "{e}");
    let e = try_with(&|v| v["blocks"][0] = json!({ "type": "chart" })).unwrap_err();
    assert!(e.contains("第 1 块格式不对"), "{e}");
    assert_eq!((count(&c, "reports"), count(&c, "report_versions")), (0, 0), "核不过的一份都没写");
    assert!(kbs::by_source(&c, SOURCE, "x").unwrap().is_none());
    // 末位四舍五入的写法算对上：13 对 13.2（照少的那个的位数）
    assert!(check::number_in("新口径下是 13.2%", research_engine::dec::Dec::parse("13").unwrap()));
    assert!(!check::number_in("新口径下是 13.2%", research_engine::dec::Dec::parse("13.3").unwrap()));
    assert!(check::number_in("约 1.2 万人", research_engine::dec::Dec::parse("12000").unwrap()));

    // 这一回读到的（还没存进库）也算在账里，但库里要真有那一段：W42 只在结果里出现过，没有原文
    let mut fresh = Seen { handles: [Handle::W(42), Handle::P(p)].into_iter().collect(), calcs: s.calcs.clone() };
    let mut input = new_report(p);
    input["blocks"][1]["text"] = json!("网上那一段 [W42]。");
    let e = write(&c, &conv, &input, &fresh, &t, NOW).unwrap_err();
    assert!(e.contains("块 b2 的 [W42] 找不到原文"), "{e}");
    input["blocks"][1]["text"] = json!(format!("旧口径 21.3% [P{p}]。"));
    // 光写数字的方括号：页上会当成旁注的号
    for (path, at) in [("short", "短答"), ("gaps", "没查到的")] {
        let mut x = input.clone();
        x[path] = json!("见【3】。");
        let e = write(&c, &conv, &x, &fresh, &t, NOW).unwrap_err();
        assert!(e.contains(&format!("{at}里的「【3】」只有数字")) && e.contains("[P12]"), "{e}");
    }
    let mut x = input.clone();
    x["blocks"][3]["note"] = json!("参见 [12, 13]");
    assert!(write(&c, &conv, &x, &fresh, &t, NOW).unwrap_err().contains("「[12, 13]」只有数字"));
    // 标题、图的系列名、横轴里不写编号
    let mut x = input.clone();
    x["title"] = json!(format!("失业率 [P{p}]"));
    assert!(write(&c, &conv, &x, &fresh, &t, NOW).unwrap_err().contains("标题里不能写编号"));
    let mut x = input.clone();
    x["blocks"][3]["series"][0]["name"] = json!(format!("中国 [P{p}]"));
    assert!(write(&c, &conv, &x, &fresh, &t, NOW).unwrap_err().contains("系列名"));
    let mut x = input.clone();
    x["blocks"][3]["series"][0]["points"][0]["x"] = json!("2023 [C1]");
    assert!(write(&c, &conv, &x, &fresh, &t, NOW).unwrap_err().contains("的 x 里不能写编号 [C1]"));
    // 来源只留 http、https 的网址
    input["sources"][0]["url"] = json!("javascript:alert(1)");
    input["sources"][1]["url"] = json!(" https://ilo.org/x ");
    fresh.calcs.insert(2, Calc { expr: "13.2 / 21.3 * 100".into(), value: "61.97183099".into() });
    input["blocks"][3]["series"][0]["points"].as_array_mut().unwrap().push(json!({ "x": "比", "y": "61.97183099", "ref": "C2" }));
    let saved = write(&c, &conv, &input, &fresh, &t, NOW).unwrap();
    assert_eq!(saved.card.version, 1);
    assert!(saved.said.starts_with(&format!("报告 {} 第 1 版：4 块，3 个编号，1 张图", saved.card.uid)), "{}", saved.said);
    // 程序填的：块的 id、x 写成字、y 写成数、来源的等级（不收模型写的 high）
    let v = store::version(&c, &saved.card.uid, None).unwrap();
    assert_eq!(v.doc.blocks.iter().map(|b| b.id()).collect::<Vec<_>>(), ["b1", "b2", "b3", "b4"]);
    let Block::Figure { series, .. } = &v.doc.blocks[3] else { panic!() };
    assert_eq!((series[0].points[0].x.clone(), series[0].points[0].y.clone()), (json!("2023"), json!(21.3)));
    assert_eq!(v.doc.sources[0].tier, Some(Tier::Low));
    assert!(v.doc.sources[0].reason.contains("中国政府官方统计") && v.doc.sources[0].reason.contains("按站主的名单"), "{}", v.doc.sources[0].reason);
    // 这一版的证据：原话、计算的式子
    assert!(v.ledger.iter().any(|e| e.handle == format!("P{p}") && e.quote.contains("21.3%")));
    assert!(v.ledger.iter().any(|e| e.handle == "C2" && e.quote == "13.2 / 21.3 * 100 = 61.97183099"));
    assert_eq!((v.doc.sources[0].url.as_str(), v.doc.sources[1].url.as_str()), ("", "https://ilo.org/x"));
    // 一段对话只有一份：再 new（重试、重新生成）是整份换掉，出第 2 版，块接着编号
    let again = write(&c, &conv, &new_report(p), &fresh, &t, LATER).unwrap().card;
    assert_eq!((again.uid.as_str(), again.version), (saved.card.uid.as_str(), 2));
    let v2 = store::version(&c, &again.uid, None).unwrap();
    assert_eq!(v2.doc.blocks.iter().map(|b| b.id()).collect::<Vec<_>>(), ["b5", "b6", "b7", "b8"]);
    assert_eq!(count(&c, "reports"), 1);
}

#[test]
fn figure_numbers_round_one_way_and_dates_do_not_count() {
    let d = |s: &str| research_engine::dec::Dec::parse(s).unwrap();
    // 原文的位数多：图上可以少写几位（四舍五入）
    assert!(check::number_in("失业率 21.3%", d("21")));
    assert!(check::number_in("失业率 21.3%", d("21.3")));
    assert!(check::number_in("失业率 21.3%", d("21.30")), "末尾的 0 不算多写");
    assert!(check::number_in("约 61.97183099", d("62.0")));
    // 原文的位数少：图上不能多写
    assert!(!check::number_in("失业率 21%", d("21.4")));
    assert!(check::number_in("失业率 21%", d("21.0")), "21.0 就是 21");
    assert!(!check::number_in("失业率 21.3%", d("21.4")));
    // 日期不算：年、月、日、号
    for (text, y) in [("2023 年 6 月是 13.2%", "2023"), ("2023年6月是 13.2%", "6"), ("6 月 15 日", "15"), ("15号公布的 13.2%", "15")] {
        assert!(!check::number_in(text, d(y)), "{text} 里的 {y}");
    }
    assert!(check::number_in("2023 年 6 月是 13.2%", d("13.2")));
    assert!(check::number_in("共 15 人", d("15")));
    // 计算的：同一个规矩
    let c = memory_db();
    let (conv, p, _) = setup(&c);
    let s = seen(&c, &conv);
    let mut input = new_report(p);
    input["blocks"][3]["series"][0]["points"][1]["y"] = json!(8);
    write(&c, &conv, &input, &s, &TrustTable::default(), NOW).expect("8.1 写成 8");
    let c = memory_db();
    let (conv, p, _) = setup(&c);
    let mut s = seen(&c, &conv);
    s.calcs.insert(1, Calc { expr: "21 - 13".into(), value: "8".into() });
    let e = write(&c, &conv, &new_report(p), &s, &TrustTable::default(), NOW).unwrap_err();
    assert!(e.contains("写的是 8.1，[C1] 算出来是 8"), "{e}");
}

#[test]
fn echoed_handles_do_not_count_and_a_report_cannot_cite_itself() {
    let call = |id: &str, name: &str, input: Value| Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: id.into(), name: name.into(), input, signature: None }] };
    let result = |id: &str, out: &str| Message { role: Who::User, parts: vec![Part::ToolResult { call_id: id.into(), output: out.into(), is_error: false, images: vec![] }] };
    // 「审」的意见、请来的角色、报告的工具交回的编号是模型自己写的；子代理找到读到的照算
    let msgs = vec![
        call("r", "delegate", json!({ "kind": "review", "task": "核" })),
        result("r", "b2 的 [W7] 对不上"),
        call("a", "ask_role", json!({ "role": "编辑" })),
        result("a", "我觉得 [W8] 不对"),
        call("x", "report_read", json!({})),
        result("x", "报告 …[W9]"),
        call("k", "source_rank", json!({})),
        result("k", "- [W10] 高"),
        call("f", "delegate", json!({ "kind": "find", "task": "找" })),
        result("f", "找到了 [P5]"),
        call("d", "delegate", json!({ "task": "读" })),
        result("d", "读到 [W11]"),
    ];
    let s = seen_in(&msgs);
    assert_eq!(s.handles, [Handle::P(5), Handle::W(11)].into_iter().collect());
    let ledger = crate::chat::evidence::scan(&msgs, &|_| false);
    assert_eq!(ledger.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["P5", "W11"]);

    // 报告自己种进知识库的那一段：读到了也不能拿来引
    let c = memory_db();
    let (conv, p, _) = setup(&c);
    let t = TrustTable::default();
    let mut s = seen(&c, &conv);
    let v1 = write(&c, &conv, &new_report(p), &s, &t, NOW).unwrap().card;
    let mid = kbs::material_id(&c, &kbs::by_source(&c, SOURCE, &v1.uid).unwrap().unwrap()).unwrap();
    let own: i64 = c.query_row("SELECT id FROM passages WHERE material_id = ?1 AND anchor = 'b2'", [mid], |r| r.get(0)).unwrap();
    s.handles.insert(Handle::P(own));
    let e = write(&c, &conv, &json!({ "action": "edit", "ops": [{ "op": "add", "blocks": [{ "type": "para", "text": format!("见上 [P{own}]。") }] }] }), &s, &t, LATER).unwrap_err();
    assert!(e.contains(&format!("[P{own}] 是这份报告自己种进知识库的那一段")), "{e}");
    // 种进去的正文里没有 [C1]：写成式子（别的对话里 C1 是它自己算的那次）
    let texts: Vec<String> = c.prepare("SELECT text FROM passages WHERE material_id = ?1").unwrap().query_map([mid], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    let all = texts.join("\n");
    assert!(!all.contains("[C1]") && all.contains("差 （计算：21.3 - 13.2 = 8.1） 个百分点") && all.contains("8.1（计算：21.3 - 13.2 = 8.1）"), "{all}");
    assert!(all.contains(&format!("[P{p}]")), "段的编号照留");
    let body = kbs::material_get(&c, &kbs::by_source(&c, SOURCE, &v1.uid).unwrap().unwrap()).unwrap().body;
    assert!(!body.contains("[C1]") && body.contains("（计算：21.3 - 13.2 = 8.1）"), "{body}");
    // 「审」的草稿照旧带 [C1]（对着这段对话核）
    assert!(draft(&c, &conv, &v1.uid).unwrap().contains("[C1]"));
}

#[test]
fn deleting_the_conversation_keeps_the_report() {
    let c = memory_db();
    let (conv, p, _) = setup(&c);
    let uid = write(&c, &conv, &new_report(p), &seen(&c, &conv), &TrustTable::default(), NOW).unwrap().card.uid;
    chats::delete(&c, &conv).unwrap();
    let v = render::view(&c, &uid, None).unwrap();
    assert_eq!((v.conversation, v.version), (None, 1));
    assert!(kbs::by_source(&c, SOURCE, &uid).unwrap().is_some(), "知识库里还在");
}

#[test]
fn edits_make_new_versions_and_keep_passage_ids() {
    let c = memory_db();
    let (conv, p, kb) = setup(&c);
    let t = TrustTable::default();
    let s = seen(&c, &conv);
    let v1 = write(&c, &conv, &new_report(p), &s, &t, NOW).unwrap().card;
    // 种进这段对话勾的库：短答、每块、来源、没查到的各一块，编号是块的 id
    let m = kbs::by_source(&c, SOURCE, &v1.uid).unwrap().unwrap();
    let mat = kbs::material_get(&c, &m).unwrap();
    assert_eq!((mat.kind.as_str(), mat.kb.as_str(), mat.conversation.as_deref()), ("report", kb.as_str(), Some(conv.as_str())));
    let ids = |c: &Connection| -> Vec<(String, i64, String)> {
        let mid = kbs::material_id(c, &m).unwrap();
        c.prepare("SELECT anchor, id, text FROM passages WHERE material_id = ?1 ORDER BY seq").unwrap().query_map([mid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
    };
    let before = ids(&c);
    assert_eq!(before.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["short", "b1", "b2", "b3", "b4", "sources", "gaps"]);
    assert!(before[4].2.contains("图 1：失业率（单位：%）") && before[4].2.contains(&format!("21.3 [P{p}]")), "{}", before[4].2);
    // 改：换 b2、在 b1 后面加一块、删 b3；新块接着编号
    let edit = json!({ "action": "edit", "ops": [
        { "op": "replace", "id": "b2", "block": { "type": "para", "text": format!("改过的一段 [P{p}]。") } },
        { "op": "add", "after": "b1", "blocks": [{ "type": "para", "text": "新的一段。" }] },
        { "op": "remove", "id": "b3" }
    ], "short": format!("改过的短答 [P{p}]。") });
    let v2 = write(&c, &conv, &edit, &s, &t, LATER).unwrap().card;
    assert_eq!((v2.uid.as_str(), v2.version, v2.short.as_str()), (v1.uid.as_str(), 2, format!("改过的短答 [P{p}]。").as_str()));
    let doc2 = store::version(&c, &v1.uid, None).unwrap().doc;
    assert_eq!(doc2.blocks.iter().map(|b| b.id()).collect::<Vec<_>>(), ["b1", "b5", "b2", "b4"]);
    // 旧版本留着
    assert_eq!(store::versions(&c, &v1.uid).unwrap().len(), 2);
    assert!(store::version(&c, &v1.uid, Some(1)).unwrap().doc.short.starts_with("2023 年 6 月"));
    // 知识库的块：对回同一块的编号不变，删掉的那块没了，正文换成新的
    let after = ids(&c);
    let id_of = |xs: &[(String, i64, String)], a: &str| xs.iter().find(|x| x.0 == a).map(|x| x.1);
    for a in ["short", "b1", "b2", "b4", "sources"] {
        assert_eq!(id_of(&before, a), id_of(&after, a), "{a}");
    }
    assert!(id_of(&after, "b3").is_none() && id_of(&after, "b5").is_some());
    assert!(after.iter().any(|x| x.0 == "b2" && x.2.starts_with("改过的一段")));
    // 删掉的号不重用；加在最后
    let v3 = write(&c, &conv, &json!({ "action": "edit", "ops": [{ "op": "remove", "id": "b5" }, { "op": "add", "blocks": { "type": "heading", "text": "再加一节" } }] }), &s, &t, LATER).unwrap().card;
    assert_eq!(v3.version, 3);
    assert_eq!(store::version(&c, &v1.uid, None).unwrap().doc.blocks.last().unwrap().id(), "b6");
    // 改不了的：没有的块、什么都没改、别的对话的报告
    let e = write(&c, &conv, &json!({ "action": "edit", "ops": [{ "op": "replace", "id": "b3", "block": { "type": "para", "text": "x" } }] }), &s, &t, LATER).unwrap_err();
    assert!(e.contains("没有「b3」这一块"), "{e}");
    assert!(write(&c, &conv, &json!({ "action": "edit" }), &s, &t, LATER).unwrap_err().contains("什么都没改"));
    let other = chats::create(&c, "别的", "pith", &[], None, None, NOW).unwrap();
    let e = write(&c, &other, &json!({ "action": "edit", "report": v1.uid, "short": "x" }), &s, &t, LATER).unwrap_err();
    assert!(e.contains("不是这段对话的"), "{e}");
    assert_eq!(store::versions(&c, &v1.uid).unwrap().len(), 3, "改不了的没出新版");
    // 读、给「审」的草稿
    let read_out = read(&c, &conv, None).unwrap();
    assert!(read_out.starts_with(&format!("报告 {} 第 3 版", v1.uid)) && read_out.contains("\"id\": \"b6\""));
    let d = draft(&c, &conv, &v1.uid).unwrap();
    assert!(d.starts_with(&format!("（报告 {} 第 3 版", v1.uid)) && d.contains("〔b2〕 改过的一段") && d.contains("这一版引到的原文") && !d.contains("证据账"), "{d}");
    assert!(draft(&c, &other, &v1.uid).is_err());
    assert_eq!(card_of(&c, &conv).unwrap().map(|k| k.version), Some(3));
    assert_eq!(card_of(&c, &other).unwrap(), None);
}

#[test]
fn the_view_numbers_handles_and_sorts_sources_by_tier() {
    let c = memory_db();
    let (conv, p, _) = setup(&c);
    let saved = write(&c, &conv, &new_report(p), &seen(&c, &conv), &TrustTable::default(), NOW).unwrap().card;
    let v = render::view(&c, &saved.uid, None).unwrap();
    assert_eq!((v.version, v.versions.len(), v.conversation.as_deref()), (1, 1, Some(conv.as_str())));
    // P → [1]，C1 → [2]；字段里的 ref 也是 [n]；只写了 [C1] 的补上算出的数
    assert_eq!(v.doc.short, "2023 年 6 月是 21.3% [1]，换了口径以后差 8.1[2] 个百分点。");
    let Block::Quote { cite, .. } = &v.doc.blocks[2] else { panic!() };
    assert_eq!(cite, "[1]");
    let Block::Figure { series, .. } = &v.doc.blocks[3] else { panic!() };
    assert_eq!((series[0].points[0].cite.as_str(), series[0].points[1].cite.as_str()), ("[1]", "[2]"));
    assert_eq!(v.cites.len(), 2);
    assert_eq!((v.cites[0].n, v.cites[0].passage), (1, Some(p)));
    assert_eq!((v.cites[1].n, v.cites[1].kind.as_str(), v.cites[1].loc.as_str(), v.cites[1].text.as_str()), (2, "calc", "C1", "21.3 - 13.2 = 8.1"));
    // 来源按等级排：国际组织（高）在中国官方统计（低）前面
    assert_eq!(v.sources.iter().map(|s| s.producer.as_str()).collect::<Vec<_>>(), ["intl_org", "cn_gov_stats"]);
    assert_eq!((v.sources[1].tier_label.as_str(), v.sources[1].n), ("低", Some(1)));
    // 段不在库里了：用这一版记的原话
    c.execute("DELETE FROM passages WHERE id = ?1", [p]).unwrap();
    let gone = render::view(&c, &saved.uid, None).unwrap();
    assert!(gone.cites[0].text.contains("21.3%") && gone.cites[0].passage.is_none());
    // 导出：Markdown 的图是数据表加图题，后面附来源、没查到的、出处；Word 是一个 zip
    let md = render::markdown(&v);
    assert!(md.starts_with("# 青年失业率怎么算\n\n第 1 版 · 2026-12-05"), "{md}");
    assert!(md.contains("**图 1：失业率（单位：%）**") && md.contains("| 2023 | 21.3 [1] |") && md.contains("注：2023 年 12 月起不含在校生"), "{md}");
    assert!(md.contains("## 来源") && md.contains("## 没查到的\n\n日本的数没查。") && md.contains("[2] 计算 C1：「21.3 - 13.2 = 8.1」"), "{md}");
    assert!(!md.contains("[P") && !md.contains("[C1]"), "导出的不带原编号");
    let none = Default::default();
    let (bytes, ext) = commands::export_bytes(&v, "docx", &none).unwrap();
    assert_eq!((&bytes[..2], ext), (&b"PK"[..], "docx"));
    assert!(commands::export_bytes(&v, "pdf", &none).is_err());
    // Word 带图：前端交来的 PNG 放在图题上面，数据表跟在下面；用引擎读回来核对
    let fig = v.doc.blocks[3].id().to_string();
    let png = crate::report::word::tests::tiny_png();
    let b64 = crate::gateway::images::encode(&png);
    let pics = commands::pictures(&[commands::FigurePng { id: fig, png: format!("data:image/png;base64,{b64}"), width: 640.0, height: 294.0 }]).unwrap();
    let (bytes, _) = commands::export_bytes(&v, "docx", &pics).unwrap();
    let doc = engine_word::document::Document::open(&bytes).unwrap();
    let o = doc.outline().unwrap();
    let heads: Vec<(u8, &str)> = o.paragraphs.iter().filter_map(|p| p.outline_level.map(|l| (l, p.text.as_str()))).collect();
    assert_eq!(heads.iter().filter(|h| h.0 == 1).map(|h| h.1).collect::<Vec<_>>(), ["短答", "口径改过", "来源", "没查到的", "出处"], "{heads:?}");
    assert_eq!((o.tables, o.figures), (1, 1), "图的数据表、图");
    let at = o.paragraphs.iter().position(|p| p.figure).unwrap();
    assert_eq!(o.paragraphs[at + 1].text, "图 1：失业率（单位：%）");
    assert!(o.paragraphs[at + 2].in_table && o.paragraphs[at + 2].text.is_empty(), "图下面是数据表（左上角那格是空的）");
    let after_cites = o.paragraphs.iter().position(|p| p.text == "出处").unwrap();
    assert_eq!(o.paragraphs[after_cites + 1..].iter().filter(|p| p.text.starts_with('[')).count(), v.cites.len(), "出处一条一段");
    let main = doc.package().get_str("word/document.xml").unwrap();
    assert!(main.contains(r#"descr="图 1：失业率（单位：%）""#));
    assert!(commands::pictures(&[commands::FigurePng { id: "x".into(), png: "AAAA".into(), width: 1.0, height: 1.0 }]).is_err(), "不是 PNG 的不收");
    let dir = crate::db::tests::temp_dir("report-export");
    let a = commands::export_path(&dir, "青年失业率：怎么算？", 2, "md");
    assert!(a.ends_with("青年失业率：怎么算（第 2 版）.md"), "{}", a.display());
    std::fs::write(&a, "x").unwrap();
    assert!(commands::export_path(&dir, "青年失业率：怎么算？", 2, "md").ends_with("青年失业率：怎么算（第 2 版 2）.md"));
}

#[test]
fn the_trust_list_is_kept_in_the_old_setting_and_ranks_sources() {
    let c = memory_db();
    // 旧的事实调查设置里别的键原样留着
    crate::metadata::put_setting(&c, commands::TRUST_KEY, Some(r#"{"tavilyDepth":"advanced","trust":{"tiers":{"academic":"high"}}}"#)).unwrap();
    let rows = commands::trust_rows(&commands::trust_in(&c));
    assert_eq!(rows.len(), ProducerKind::ALL.len());
    let cn = rows.iter().find(|r| r.producer == "cn_gov_stats").unwrap();
    assert_eq!((cn.tier, cn.default, cn.label.as_str()), (Tier::Low, Tier::Low, "中国政府官方统计"));
    let said = rank_sources(&json!({ "sources": [{ "ref": "W3", "producer": "cn_gov_stats" }, { "ref": "W4", "producer": "intl_org" }] }), &commands::trust_in(&c)).unwrap();
    assert!(said.starts_with("等级按站主的名单（默认：中国政府官方统计、简体中文媒体是低）"), "{said}");
    assert!(said.find("[W4] 高").unwrap() < said.find("[W3] 低").unwrap(), "高的在前：{said}");
    assert!(rank_sources(&json!({ "sources": [{ "ref": "W3", "producer": "gossip" }] }), &TrustTable::default()).unwrap_err().contains("不认得"));
    // 改一类、改回默认
    let t = commands::trust_put(&c, "cn_gov_stats", Some(Tier::High)).unwrap();
    assert_eq!(t.tier(ProducerKind::CnGovStats), Tier::High);
    assert!(rank(&t, "cn_gov_stats").1.contains("站主改过"));
    let said = rank_sources(&json!({ "sources": [{ "ref": "W3", "producer": "cn_gov_stats" }] }), &commands::trust_in(&c)).unwrap();
    assert!(said.contains("站主改过默认的等级") && said.contains("[W3] 高"), "{said}");
    commands::trust_put(&c, "cn_gov_stats", None).unwrap();
    let stored: Value = serde_json::from_str(&crate::metadata::setting(&c, commands::TRUST_KEY).unwrap().unwrap()).unwrap();
    assert_eq!(stored["tavilyDepth"], "advanced");
    assert_eq!(stored["trust"]["tiers"], json!({}), "和默认一样的不存");
    assert!(commands::trust_put(&c, "gossip", None).is_err());
}

/// 0029：以前的库升上来有两张空表，以前的对话能写报告
#[test]
fn reports_upgrade_to_0029() {
    let mut c = Connection::open_in_memory().unwrap();
    crate::db::configure(&c).unwrap();
    crate::db::upgrade(&mut c, &crate::db::MIGRATIONS[..28], None).unwrap();
    let conv = crate::chat::store::create(&c, "旧对话", "pith", &[], None, None, NOW).unwrap();
    assert_eq!(crate::db::upgrade(&mut c, &crate::db::MIGRATIONS[..29], None).unwrap(), 29);
    crate::search::attach_memory(&c).unwrap();
    assert_eq!((count(&c, "reports"), count(&c, "report_versions")), (0, 0));
    let input = json!({ "action": "new", "title": "旧对话的报告", "short": "没有引用的短答。", "blocks": [{ "type": "para", "text": "一段。" }] });
    let saved = write(&c, &conv, &input, &Seen::default(), &TrustTable::default(), NOW).unwrap();
    assert_eq!(store::head(&c, &saved.card.uid).unwrap().conversation.as_deref(), Some(conv.as_str()));
    // 没勾库：进暂存箱；删了报告，版本跟着删
    let m = kbs::material_get(&c, &kbs::by_source(&c, SOURCE, &saved.card.uid).unwrap().unwrap()).unwrap();
    assert_eq!(m.kb, kbs::inbox_ensure(&c, NOW).unwrap());
    c.execute("DELETE FROM reports", []).unwrap();
    assert_eq!(count(&c, "report_versions"), 0);
}

#[test]
fn calculations_are_read_back_from_results() {
    assert_eq!(parse_calc("C12 = (1 - 2) = 3 = -1"), Some((12, Calc { expr: "(1 - 2) = 3".into(), value: "-1".into() })));
    assert_eq!(parse_calc("1+1 = 2"), None);
    let msgs = vec![
        Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: "s".into(), name: "load_skill".into(), input: json!({ "name": "research:survey" }), signature: None }, Part::ToolCall { call_id: "c".into(), name: "calculate".into(), input: json!({}), signature: None }] },
        Message { role: Who::User, parts: vec![Part::ToolResult { call_id: "s".into(), output: "示范 [W3] [C1]".into(), is_error: false, images: vec![] }, Part::ToolResult { call_id: "c".into(), output: "C4 = 2*3 = 6".into(), is_error: false, images: vec![] }] },
    ];
    let s = seen_in(&msgs);
    assert!(s.handles.is_empty(), "技能里示范的编号不算读过");
    assert_eq!(s.calcs.keys().copied().collect::<Vec<_>>(), [4]);
}

fn call(id: &str, name: &str, input: Value) -> Message {
    Message { role: Who::Assistant, parts: vec![Part::ToolCall { call_id: id.into(), name: name.into(), input, signature: None }] }
}

fn result(id: &str, out: &str) -> Message {
    Message { role: Who::User, parts: vec![Part::ToolResult { call_id: id.into(), output: out.into(), is_error: false, images: vec![] }] }
}

/// 只有工具真交回了那一段原文，那一段的编号才算读过：子代理复述的、别的报告里引过的、材料正文里本来就有的编号写法都不算
#[test]
fn only_handles_a_tool_really_delivered_count_as_read() {
    let c = memory_db();
    let (conv, p, kb) = setup(&c);
    let t = TrustTable::default();
    kbs::material_add(&c, &Material { kb: kb.clone(), kind: "note".into(), title: "别的".into(), body: "青年失业率 30%。".into(), ..Default::default() }, NOW).unwrap();
    let other: i64 = c.query_row("SELECT MAX(id) FROM passages", [], |r| r.get(0)).unwrap();
    let cites_other = |s: &Seen| {
        let mut input = new_report(p);
        input["blocks"][1]["text"] = json!(format!("另一种说法是 30% [P{other}]。"));
        write(&c, &conv, &input, s, &t, NOW)
    };

    // (a) 子代理只读了 P{p}，报告里又复述了主对话交代的 P{other}：交回之前去掉
    let o = crate::harness::Outcome {
        turns: vec![call("k", "kb_search", json!({ "query": "失业率" })), result("k", &format!("\n[P{p}] 《统计局公报》\n2023 年 6 月是 21.3%"))],
        text: format!("读到 21.3% [P{p}]；你说的 [P{other}] 也提到 30%。"),
        ..Default::default()
    };
    let report = crate::harness::crew::report_of(&o, &[]);
    assert!(report.contains(&format!("[P{p}]")) && !report.contains(&format!("P{other}")), "{report}");
    let mut s = seen(&c, &conv);
    s.handles.extend(seen_in(&[call("d", "delegate", json!({ "kind": "find", "task": "看看" })), result("d", &format!("「查」的子代理「看看」交回的报告：\n\n{report}"))]).handles);
    assert!(cites_other(&s).unwrap_err().contains(&format!("[P{other}] 不在这段对话读过的原文里")));

    // (b) 别的对话的报告引过 P{other}：@ 进来读到的是那份报告的块，块里转述的编号换成了全角，不算读过；那份报告自己的块照样能引
    let elsewhere = chats::create(&c, "别处", "pith", &[], None, None, NOW).unwrap();
    let mut old = new_report(p);
    old["blocks"][1]["text"] = json!(format!("[P{other}] 说是 30%。"));
    let mut s_old = seen(&c, &elsewhere);
    s_old.handles.extend([Handle::P(other), Handle::P(p)]);
    s_old.calcs.insert(1, Calc { expr: "21.3 - 13.2".into(), value: "8.1".into() });
    let old_uid = write(&c, &elsewhere, &old, &s_old, &t, NOW).unwrap().card.uid;
    chats::add_message(&c, &conv, "you", &json!({ "text": "看那份", "sent": "看那份", "refs": [{ "kind": "research", "uid": old_uid, "title": "旧报告" }] }), NOW).unwrap();
    let (_, said) = crate::chat::refs::read(&c, &chats::get(&c, &conv).unwrap(), &old_uid).unwrap();
    assert!(said.contains(&format!("［P{other}］")) && !said.contains(&format!("[P{other}]")), "{said}");
    let read = seen_in(&[call("r", "conversation_read", json!({ "uid": old_uid })), result("r", &said)]);
    assert!(!read.handles.contains(&Handle::P(other)) && !read.handles.is_empty());
    let mut s = seen(&c, &conv);
    s.handles.extend(read.handles.iter().copied());
    assert!(cites_other(&s).unwrap_err().contains("不在这段对话读过的原文里"));
    // 自己真读过的照旧能引
    s.handles.insert(Handle::P(other));
    cites_other(&s).expect("读过就能引");

    // (d) 材料正文里一行开头写着 [W5]：kb_read 交回时换成全角，只有段前的编号算
    kbs::material_add(&c, &Material { kb, kind: "note".into(), title: "抄来的".into(), body: "[W5] 这一行是抄来的网页。".into(), ..Default::default() }, NOW).unwrap();
    let pasted: i64 = c.query_row("SELECT MAX(id) FROM passages", [], |r| r.get(0)).unwrap();
    let out = crate::kb::read::read(&c, &crate::kb::read::Req { passage: Some(pasted), ..Default::default() }).unwrap();
    let got = seen_in(&[call("x", "kb_read", json!({ "passage": pasted })), result("x", &out)]).handles;
    assert!(got.contains(&Handle::P(pasted)) && !got.contains(&Handle::W(5)), "{out}");
}

#[test]
fn compare_cells_written_as_numbers_are_checked_and_ranges_are_refused() {
    let c = memory_db();
    let (conv, p, _) = setup(&c);
    let t = TrustTable::default();
    let s = seen(&c, &conv);
    let with_cell = |y: Value, r: &str| {
        let mut input = new_report(p);
        input["blocks"][3] = json!({ "type": "figure", "kind": "compare", "title": "对照", "series": [{ "name": "中国", "points": [{ "x": "年龄段", "y": "16–24 岁" }, { "x": "失业率", "y": y, "ref": r }] }] });
        write(&c, &conv, &input, &s, &t, NOW)
    };
    // 写成字的数照数核：没写 ref 拒、原文里没有拒、对得上收
    assert!(with_cell(json!("99.9%"), "").unwrap_err().contains("没写 ref"));
    assert!(with_cell(json!("99.9%"), &format!("P{p}")).unwrap_err().contains("那段原文里没有这个数"));
    with_cell(json!("21.3%"), &format!("P{p}")).expect("原文里有 21.3%");
    assert_eq!(check::number_text(" 1,234.5 % "), research_engine::dec::Dec::parse("1234.5"));
    assert_eq!(check::number_text("−3.2"), research_engine::dec::Dec::parse("-3.2"));
    for bad in ["16–24 岁", ",12", "12.", "约 3", ""] {
        assert_eq!(check::number_text(bad), None, "{bad}");
    }
    // 范围只核得了两头：不收
    let mut input = new_report(p);
    input["short"] = json!(format!("21.3% [P{p}–P{}]。", p + 5));
    assert!(write(&c, &conv, &input, &s, &t, NOW).unwrap_err().contains("是一段范围"));
}

#[test]
fn units_of_time_and_falls_match_figure_numbers() {
    let d = |s: &str| research_engine::dec::Dec::parse(s).unwrap();
    assert!(check::number_in("平均受教育年限 10.9 年", d("10.9")));
    assert!(check::number_in("平均工龄 12 年", d("12")));
    assert!(check::number_in("平均失业 4 个月", d("4")));
    assert!(!check::number_in("2023 年发布", d("2023")), "年份还是日期");
    // 负数：原文写「下降 3.2%」
    assert!(check::number_in("比上月下降 3.2%", d("-3.2")));
    assert!(check::number_in("减少了 1.5 万人", d("-15000")));
    assert!(!check::number_in("比上月上升 3.2%", d("-3.2")));
}

#[test]
fn report_read_only_reads_this_conversations_report_and_calcs_follow_the_branch() {
    let c = memory_db();
    let (conv, p, _) = setup(&c);
    let uid = write(&c, &conv, &new_report(p), &seen(&c, &conv), &TrustTable::default(), NOW).unwrap().card.uid;
    let other = chats::create(&c, "别的", "pith", &[], None, None, NOW).unwrap();
    assert!(read(&c, &conv, Some(&uid)).is_ok());
    assert!(read(&c, &other, Some(&uid)).unwrap_err().contains("conversation_read"));
    assert!(read(&c, &other, None).is_err());
    // 重答以后，丢掉的那一支算过的 C1 不算
    assert!(saved_calcs(&c, &conv).unwrap().contains_key(&1));
    let at = chats::get(&c, &conv).unwrap().messages.iter().find(|m| m.author == "you").unwrap().position;
    chats::add_variant(&c, &conv, at, "青年失业率", &json!({ "text": "青年失业率", "sent": "青年失业率" }), NOW).unwrap();
    run::save_reply(&c, &conv, "pith", None, &json!({ "paragraphs": ["不知道。"], "transcript": [] }), NOW).unwrap();
    assert!(saved_calcs(&c, &conv).unwrap().is_empty());
}

/// 删对话：报告留着，指着被删的消息的版本置空，两步在一个事务里
#[test]
fn deleting_the_conversation_unhooks_report_versions_from_its_messages() {
    let c = memory_db();
    let (conv, p, _) = setup(&c);
    let uid = write(&c, &conv, &new_report(p), &seen(&c, &conv), &TrustTable::default(), NOW).unwrap().card.uid;
    let msg: i64 = c.query_row("SELECT MAX(id) FROM messages", [], |r| r.get(0)).unwrap();
    c.execute("UPDATE report_versions SET message_id = ?1", [msg]).unwrap();
    chats::delete(&c, &conv).unwrap();
    assert_eq!(store::version(&c, &uid, None).unwrap().message_id, None);
    assert_eq!(store::head(&c, &uid).unwrap().conversation, None);
}

/// 种进知识库：站主手改过那份材料的正文，新一版不盖掉；没改过的照换
#[test]
fn a_hand_edited_report_material_is_not_overwritten() {
    let c = memory_db();
    let (conv, p, _) = setup(&c);
    let t = TrustTable::default();
    let s = seen(&c, &conv);
    let uid = write(&c, &conv, &new_report(p), &s, &t, NOW).unwrap().card.uid;
    let m = kbs::by_source(&c, SOURCE, &uid).unwrap().unwrap();
    let edit = |short: &str| json!({ "action": "edit", "short": format!("{short} [P{p}]。") });
    write(&c, &conv, &edit("第二版"), &s, &t, LATER).unwrap();
    assert!(kbs::material_get(&c, &m).unwrap().body.contains("第二版"), "没改过的照换");
    let mine = kbs::material_get(&c, &m).unwrap();
    kbs::material_update(&c, &m, &mine.title, "站主自己的笔记", mine.stage, LATER).unwrap();
    save(&c, &conv, &edit("第三版"), &s, &t, LATER).unwrap();
    let planted = plant(&c, &uid, LATER).unwrap();
    assert!(planted.kept && planted.said.contains("站主改过"));
    assert_eq!(kbs::material_get(&c, &m).unwrap().body, "站主自己的笔记");
}
