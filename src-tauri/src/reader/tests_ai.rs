//! 原文阅读器的 AI 侧栏（3.4.0 第 8 期）：每句附的眼前这一页、工具箱没有写工具、对话不进库、离开这份原文就清掉、
//! 记账用途、和导图小窗同时只开一间。「阅读」格退回「对话」格的测试在 `gateway::presets`。

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::ai::{self, ReaderEnv, Source, Spot};
use crate::AppState;
use crate::aside::{CLOSED, Room, Rooms};
use crate::db::tests::{TempDir, temp_dir};
use crate::gateway::mock::{MockModel, Turn};
use crate::gateway::{Message, Part, Request, catalog, meter::Meter};
use crate::harness::tools::Toolbox;
use crate::harness::{Ctx, Ending, Event, Limits, Outcome};
use crate::kb::{passages, store};
use crate::local::{LocalModels, Mode};
use crate::paths::DataPaths;

const NOW: &str = "2026-12-16T10:00:00.000Z";
const MODEL: &str = "deepseek/deepseek-flash";
const BOOK: &str = "T-book";
const ATTACHMENT: i64 = 41;

struct Fixture {
    _dir: TempDir,
    state: AppState,
    book: i64,
    pdf: i64,
}

fn block(unit: &str, label: &str, key: &str, text: &str, page: Option<&str>, pdf_page: Option<i64>) -> passages::Block {
    passages::Block {
        role: "body".into(),
        key: key.into(),
        unit_key: unit.into(),
        unit_label: label.into(),
        text: text.into(),
        page: page.map(Into::into),
        pdf_page,
        ..Default::default()
    }
}

/// 一本书（两章，原文层里的材料）、一份 PDF 附件（两页）
fn fixture(name: &str) -> Fixture {
    let dir = temp_dir(name);
    let mut state = AppState::init(DataPaths::new(dir.join("data")));
    *state.local.get_mut().unwrap() = Arc::new(LocalModels::new(Mode::Off, state.studio().llm()));
    let (book, pdf) = state
        .with_db(|c| {
            let b = store::material_add(c, &store::Material {
                kind: "full".into(), title: "国富论".into(), source_kind: Some("concept_text".into()), source_ref: Some(BOOK.into()), ..Default::default()
            }, NOW)?;
            passages::write(c, b.id, &[
                block("1", "第一章 论分工", "1", "劳动生产力上最大的增进，是分工的结果。", Some("3"), None),
                block("1", "第一章 论分工", "2", "制针工场里十八道工序分给十八个人。", Some("4"), None),
                block("1", "第一章 论分工", "3", "分工<b>提高</b>熟练程度。", Some("5"), None),
                block("2", "第二章 论分工的原由", "4", "分工起因于交换的倾向。", Some("9"), None),
            ])?;
            let p = store::material_add(c, &store::Material {
                kind: "full".into(), title: "抽样手册".into(), source_kind: Some(crate::kb::pdf::SOURCE.into()), source_ref: Some(ATTACHMENT.to_string()), ..Default::default()
            }, NOW)?;
            passages::write(c, p.id, &[
                block("", "", "", "第一页讲抽样框。", Some("i"), Some(1)),
                block("", "", "", "第二页讲试访。", Some("1"), Some(2)),
                block("", "", "", "第二页还讲回访。", Some("1"), Some(2)),
            ])?;
            Ok((b.id, p.id))
        })
        .unwrap();
    Fixture { _dir: dir, state, book, pdf }
}

/// （段落序号, P 编号）照顺序
fn rows(state: &AppState, material: i64) -> Vec<(i64, i64)> {
    state.with_db(|c| Ok(passages::all(c, material)?.into_iter().map(|p| (p.seq, p.id)).collect())).unwrap()
}

/// 那一块里的 JSON（顺带核对尖括号转义了）
fn parsed(block: &str) -> Value {
    let inner = block.strip_prefix("<reading>\n").unwrap().strip_suffix("\n</reading>").unwrap();
    assert!(!inner.contains('<') && !inner.contains('>'), "{inner}");
    serde_json::from_str(inner).unwrap()
}

fn book() -> Source {
    Source { text: Some(BOOK.into()), ..Default::default() }
}

fn pdf() -> Source {
    Source { attachment: Some(ATTACHMENT), ..Default::default() }
}

/// 书：从看得见的第一段读到章末，带编号、页码；选中的字带上；首页给目录
#[test]
fn book_block_reads_from_the_visible_paragraph_to_the_chapter_end() {
    let f = fixture("reader-ai-book");
    let r = rows(&f.state, f.book);
    let spot = Spot { first: Some(r[1].0), last: Some(r[2].0), page: None, selection: Some("  十八道工序 ".into()) };
    let block = f.state.with_db(|c| ai::reading_block(c, &book(), &spot)).unwrap();
    let v = parsed(&block);
    assert_eq!(v["source"], json!({ "title": "国富论", "kind": "书", "material": f.book }));
    assert_eq!(v["at"], json!({ "chapter": "第一章 论分工", "visible": format!("P{}–P{}", r[1].1, r[2].1) }));
    assert_eq!(v["selection"], "十八道工序");
    let ids: Vec<&str> = v["passages"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [format!("P{}", r[1].1), format!("P{}", r[2].1)], "不往前、不跨到下一章");
    assert_eq!(v["passages"][1]["text"], "分工<b>提高</b>熟练程度。", "转义的字照样读回原文");
    assert_eq!(v["passages"][0]["page"], "4");
    assert!(v.get("more").is_none());
    let uid = f.state.with_db(|c| ai::material_uid(c, &book())).unwrap();
    assert_eq!(uid, f.state.with_db(|c| store::by_source(c, "concept_text", BOOK)).unwrap(), "界面拿它认回答里的编号是不是这一份的");
    // 首页：没有段落，给目录
    let home = parsed(&f.state.with_db(|c| ai::reading_block(c, &book(), &Spot::default())).unwrap());
    assert_eq!(home["at"]["place"], "书的首页");
    assert_eq!(home["chapters"].as_array().unwrap().len(), 2);
    assert_eq!(home["chapters"][1]["first"], format!("P{}", r[3].1));
    assert!(home.get("passages").is_none() && home.get("selection").is_none());
}

/// 书：太长截在 6000 字，标 more
#[test]
fn book_block_stops_at_the_cap() {
    let f = fixture("reader-ai-cap");
    let long = "长".repeat(ai::PAGE_CHARS - 3);
    f.state.with_db(|c| {
        passages::write(c, f.book, &[block("1", "第一章", "1", &long, None, None), block("1", "第一章", "2", "再一段，超了。", None, None)])
    }).unwrap();
    let r = rows(&f.state, f.book);
    let v = parsed(&f.state.with_db(|c| ai::reading_block(c, &book(), &Spot { first: Some(r[0].0), ..Default::default() })).unwrap());
    assert_eq!(v["passages"].as_array().unwrap().len(), 1);
    assert_eq!(v["more"], true);
}

/// PDF：只附眼前这一页（物理页码），页标签和物理页不同时给标签
#[test]
fn pdf_block_reads_the_current_page() {
    let f = fixture("reader-ai-pdf");
    let r = rows(&f.state, f.pdf);
    let v = parsed(&f.state.with_db(|c| ai::reading_block(c, &pdf(), &Spot { page: Some(2), ..Default::default() })).unwrap());
    assert_eq!(v["source"], json!({ "title": "抽样手册", "kind": "PDF", "material": f.pdf }));
    assert_eq!(v["at"], json!({ "page": 2, "label": "1" }));
    let texts: Vec<&str> = v["passages"].as_array().unwrap().iter().map(|p| p["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["第二页讲试访。", "第二页还讲回访。"]);
    assert_eq!(v["passages"][0]["id"], format!("P{}", r[1].1));
    // 没读出字的页、没进原文层的 PDF：段落空着
    let empty = parsed(&f.state.with_db(|c| ai::reading_block(c, &pdf(), &Spot { page: Some(9), ..Default::default() })).unwrap());
    assert_eq!(empty["passages"], json!([]));
    let gone = parsed(&f.state.with_db(|c| ai::reading_block(c, &Source { attachment: Some(999), ..Default::default() }, &Spot { page: Some(1), ..Default::default() })).unwrap());
    assert_eq!(gone["source"]["material"], Value::Null);
    assert_eq!(gone["passages"], json!([]));
}

fn toolbox(state: &AppState) -> Toolbox {
    Toolbox::for_reader(crate::chat::run::pith_on(state), &crate::chat::perms::load(state))
}

/// 工具箱：calculate、读原文、笔记只读、联网三件、读技能；没有任何写工具，不派子代理、不问站主
#[test]
fn toolbox_has_no_write_tools() {
    let f = fixture("reader-ai-tools");
    let tb = toolbox(&f.state);
    let mut names: Vec<String> = tb.tools().into_iter().map(|t| t.name).collect();
    names.sort();
    let mut want = vec!["calculate", "load_tools", "pith_read_source", "pith_search", "pith_read", "pith_web_search", "pith_web_fetch", "pith_web_find", "pith_skills"];
    want.sort();
    assert_eq!(names, want);
    for spec in crate::pith_tools::manifest() {
        if crate::pith_tools::access::writes(spec) {
            assert!(!tb.has(&spec.name), "{}", spec.name);
        }
    }
    for missing in ["delegate", "ask_user", "update_plan", "chat_preset", "pith_save_note", "pith_map_edit", "pith_report_write", "pith_library_tag"] {
        assert!(!tb.has(missing), "{missing}");
    }
    // 笔记只读：找只找笔记、空着不列材料，读只读 Notes/
    let s = ai::notes_only("pith_search", &json!({ "q": "分工", "kinds": ["source", "note"] })).unwrap();
    assert_eq!(s["kinds"], json!(["note"]));
    assert!(ai::notes_only("pith_search", &json!({ "q": " " })).is_err());
    assert!(ai::notes_only("pith_read", &json!({ "target": "Projects/草稿.md" })).is_err());
    assert!(ai::notes_only("pith_read", &json!({ "target": "Notes/分工.md" })).is_ok());
    assert_eq!(ai::notes_only("pith_read_source", &json!({ "passage": "P1" })).unwrap(), json!({ "passage": "P1" }));
}

fn chat_env<'a>(state: &'a AppState, cancel: &'a AtomicBool, room: &'a Room, history: &[Message]) -> crate::chat::env::ChatEnv<'a> {
    let seen = Arc::new(engine_web::SeenUrls::new());
    for text in crate::aside::seen_texts(history) { seen.add_text(&text); }
    crate::chat::env::ChatEnv {
        state,
        app: None,
        conversation: None,
        cancel,
        backfill: Box::new(|| {}),
        make_web: Box::new(move |_| crate::web::mock_real(
            &state.paths.root, seen.clone(), Arc::new(crate::net::Fixtures { round: 1 }),
            Arc::new(crate::web::MockKeys), None,
        ).billed_as(ai::PURPOSE_READER_AI).search_in_memory(room.numbers.clone())),
        web: std::sync::OnceLock::new(),
        silent_web: std::sync::OnceLock::new(),
        make_engine: Box::new(|| unreachable!("侧栏没有引擎工具")),
        engine: std::sync::OnceLock::new(),
        project: None,
        files: None,
        gate: None,
        undo: None,
        pen: Mutex::new(None),
        file_write: Mutex::new(()),
        deck_entries: Default::default(),
        title: String::new(),
    }
}

/// 跑一句：侧栏的整条路（附上眼前这一页、记下、实时、收尾）
fn say(state: &AppState, room: &Room, text: &str, at: &Spot, brain: crate::gateway::mock::Brain) -> (Outcome, crate::aside::View, Meter) {
    let block = state.with_db(|c| ai::reading_block(c, &book(), at)).unwrap();
    let (history, cancel) = room.begin(text, Message::user(ai::sent_text(text, &block))).unwrap();
    let env = ReaderEnv { inner: chat_env(state, &cancel, room, &history) };
    let model = MockModel::with_brain(catalog::model(MODEL).unwrap(), brain);
    let meter = Meter::new(&state.paths.root, 30.0);
    let sink = |e: Event| room.event(e);
    let ctx = Ctx { model: &model, effort: None, meter: &meter, conversation: None, env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let out = ai::run_turn(&ctx, &toolbox(state), "站主的提示词", history);
    room.finish(Ok(out.clone()));
    (out, room.view(), meter)
}

/// 开发版的模拟模型：读眼前这一段、引它的编号；记账用途 reader_ai；对话不进库、Chats/Pith/ 没有文件；气泡只显示站主的话
#[test]
fn mock_brain_answers_from_the_page_and_nothing_is_stored() {
    let f = fixture("reader-ai-mock");
    let r = rows(&f.state, f.book);
    let room = Room::default();
    let at = Spot { first: Some(r[0].0), last: Some(r[1].0), ..Default::default() };
    let brain = crate::harness::brain::brain();
    let (out, view, meter) = say(&f.state, &room, "这一章在讲什么？", &at, brain);
    assert_eq!(out.ending, Ending::Done, "{:?}", out.note);
    assert!(out.text.contains(&format!("[P{}]", r[0].1)), "{}", out.text);
    assert!(out.steps.iter().any(|s| s.agent == "read"), "{:?}", out.steps);
    assert_eq!(view.messages.len(), 2);
    assert_eq!(view.messages[0].text, "这一章在讲什么？", "气泡里不露 <reading>");
    let calls = meter.ledger.all().unwrap();
    assert!(!calls.is_empty() && calls.iter().all(|c| c.purpose == ai::PURPOSE_READER_AI && c.conversation.is_none()));
    let n: i64 = f.state.with_db(|c| c.query_row("SELECT COUNT(*) FROM conversations", [], |r| r.get(0)).map_err(crate::common::err)).unwrap();
    assert_eq!(n, 0);
    let chats = f.state.studio().chats("Pith");
    assert!(std::fs::read_dir(&chats).map_or(true, |d| d.count() == 0), "{}", chats.display());
}

/// 给模型的：系统提示讲规矩、<reading> 跟在站主那句后面；笔记以外的读不了，读原文不限哪一份
#[test]
fn model_sees_the_reading_block_and_notes_stay_read_only() {
    let f = fixture("reader-ai-send");
    let r = rows(&f.state, f.book);
    let other = rows(&f.state, f.pdf)[0].1;
    let room = Room::default();
    let brain = Box::new(move |req: &Request| {
        assert!(req.system[0].text.contains("<reading>") && req.system[0].text.contains("[P12]"));
        assert_eq!(req.system[1].text, "站主的提示词");
        let last = req.messages.iter().rev().find(|m| m.role == crate::gateway::Role::User && !m.text().is_empty()).unwrap().text();
        let results: Vec<(String, bool)> = req.messages.last().unwrap().parts.iter().filter_map(|p| match p {
            Part::ToolResult { output, is_error, .. } => Some((output.clone(), *is_error)),
            _ => None,
        }).collect();
        if results.is_empty() {
            assert!(last.contains("这句什么意思") && last.contains("<reading>") && last.contains("制针工场"), "{last}");
            return Turn::calls(vec![
                ("pith_read", json!({ "target": "Projects/草稿.md" })),
                ("pith_read_source", json!({ "passage": format!("P{other}") })),
            ]);
        }
        assert!(results[0].1 && results[0].0.contains("只读 Notes/"), "{:?}", results[0]);
        assert!(!results[1].1 && results[1].0.contains("抽样框"), "{:?}", results[1]);
        Turn::text("好。")
    });
    let at = Spot { first: Some(r[1].0), selection: Some("十八道工序".into()), ..Default::default() };
    let (out, _, _) = say(&f.state, &room, "这句什么意思", &at, brain);
    assert_eq!(out.ending, Ending::Done, "{:?}", out.note);
}

/// 同时只开一间：侧栏开着时开导图小窗就关掉侧栏，反过来也一样；离开这份原文（换书、清掉）不再认
#[test]
fn one_room_across_map_and_reader() {
    let rooms = Rooms::default();
    let bind = |s: &Source| crate::aside::bind_of(&["reader", "book", s.text.as_deref().unwrap()]);
    rooms.enter("r".into(), bind(&book())).unwrap();
    let (room, _, stop) = rooms.start("r", &bind(&book()), "问", Message::user("问")).unwrap();
    assert_eq!(rooms.start("r", &bind(&Source { text: Some("别的书".into()), ..Default::default() }), "问", Message::user("问")).err().as_deref(), Some(CLOSED), "换书不认");
    rooms.open("m".into(), "读书".into(), "sheet1".into()).unwrap();
    assert!(stop.load(std::sync::atomic::Ordering::SeqCst), "开导图小窗叫停侧栏那一回");
    assert_eq!(rooms.get("r").err().as_deref(), Some(CLOSED));
    room.finish(Ok(Outcome { text: "迟到".into(), ..Default::default() }));
    rooms.finished();
    assert_eq!(room.view(), crate::aside::View::default());
    rooms.enter("r2".into(), bind(&book())).unwrap();
    assert_eq!(rooms.get("m").err().as_deref(), Some(CLOSED), "开侧栏关掉导图小窗");
    rooms.clear("r2");
    assert_eq!(rooms.get("r2").err().as_deref(), Some(CLOSED), "离开就清掉");
    assert_eq!(rooms.count(), 0);
}


#[test]
fn new_web_tools_load_and_stay_in_this_room() {
    let f = fixture("reader-ai-new-web");
    let room = Room::default();
    let names = crate::harness::tools::ASIDE_WEB_TOOLS;
    let counts = || f.state.with_db(|c| c.query_row(
        "SELECT (SELECT COUNT(*) FROM web_pages), (SELECT COUNT(*) FROM web_blocks), (SELECT COUNT(*) FROM kb_materials)",
        [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
    ).map_err(crate::common::err)).unwrap();
    let before = counts();
    let brain = Box::new(move |req: &Request| {
        let results: Vec<_> = req.messages.last().unwrap().parts.iter().filter_map(|p| match p {
            Part::ToolResult { output, is_error, .. } => Some((output, *is_error)),
            _ => None,
        }).collect();
        if results.is_empty() {
            let loader = req.tools.iter().find(|t| t.name == "load_tools").unwrap();
            for name in names {
                assert!(loader.description.contains(name));
                assert!(!req.tools.iter().any(|t| t.name == name));
            }
            assert!(!loader.description.contains("pith_web_paper_pdf"));
            return Turn::call("load_tools", json!({"names": names}));
        }
        for name in names { assert!(req.tools.iter().any(|t| t.name == name)); }
        if results[0].0.contains("已加载") {
            return Turn::calls(vec![
                ("pith_web_paper", json!({"ids": ["W4390000001", "W4390000002"]})),
                ("pith_web_citations", json!({"id": "W4390000001", "max_results": 1})),
                ("pith_web_crawl", json!({"url": "https://fixture.example.invalid/", "limit": 2})),
                ("pith_web_map", json!({"url": "https://fixture.example.invalid/", "limit": 2})),
            ]);
        }
        if results.len() == 4 {
            for (output, err) in &results {
                assert!(!err && !output.contains("[W"), "{output}");
            }
            assert!(results[0].0.contains("Youth Unemployment"), "{results:?}");
            assert!(results[1].0.contains("page 改为 2"), "{results:?}");
            assert!(results[2].0.contains("失业率为 5.1%"), "{results:?}");
            assert!(results[3].0.contains("https://fixture.example.invalid/stats/"), "{results:?}");
            return Turn::calls(vec![
                ("pith_web_fetch", json!({"url":"https://fixture.example.invalid/stats/bulletin-2024.html"})),
                ("pith_web_find", json!({"url":"https://fixture.example.invalid/stats/bulletin-2024.html", "query":"unemployment"})),
            ]);
        }
        assert_eq!(results.len(), 2);
        for (output, err) in &results { assert!(!err && !output.contains("[W"), "{output}"); }
        Turn::text("好。")
    });
    let (out, _, meter) = say(&f.state, &room, "查 https://fixture.example.invalid/", &Spot::default(), brain);
    assert_eq!(out.ending, Ending::Done, "{:?}", out.note);
    assert_eq!(counts(), before);
    assert!(!f.state.paths.root.join("cache/text").exists());
    assert!(!f.state.studio().root.join("Sources/Web").exists() ||
        std::fs::read_dir(f.state.studio().root.join("Sources/Web")).unwrap().count() == 0);
    let calls = meter.ledger.all().unwrap();
    for note in ["web_citations", "web_crawl", "web_map"] {
        assert!(calls.iter().any(|c| c.note.as_deref() == Some(note) && c.purpose == ai::PURPOSE_READER_AI && c.conversation.is_none() && c.cost_usd > 0.0), "{calls:?}");
    }
    // 同一窗下一问恢复加载记录；两件 Tavily 工具越过 24 小时门槛和月上限都不能调用。
    f.state.with_db(|c| crate::metadata::put_setting(c, crate::agent::BUDGET_KEY, Some("30"))).unwrap();
    meter.ledger.append(&crate::agent::usage::Call {
        at: crate::text::now_iso(), purpose: ai::PURPOSE_READER_AI.into(), provider: "tavily".into(), kind: "search".into(),
        searches: 1, model: String::new(), tokens: Default::default(), cost_usd: 20.0, estimated: false,
        mock: false, note: None, request_id: None, conversation: None,
    }).unwrap();
    for (budget, expected) in [("30", crate::aside::ELSEWHERE), ("1", "超过月度上限")] {
        f.state.with_db(|c| crate::metadata::put_setting(c, crate::agent::BUDGET_KEY, Some(budget))).unwrap();
        let brain = Box::new(move |req: &Request| {
            let results: Vec<_> = req.messages.last().unwrap().parts.iter().filter_map(|p| match p {
                Part::ToolResult { output, is_error, .. } => Some((output, *is_error)),
                _ => None,
            }).collect();
            if results.is_empty() {
                assert!(req.tools.iter().any(|t| t.name == "pith_web_map"));
                return Turn::calls(vec![
                    ("pith_web_crawl", json!({"url": "https://fixture.example.invalid/", "limit": 2})),
                    ("pith_web_map", json!({"url": "https://fixture.example.invalid/", "limit": 2})),
                ]);
            }
            assert_eq!(results.len(), 2);
            assert!(results.iter().all(|(text, err)| *err && text.contains(expected)), "{results:?}");
            Turn::text("好。")
        });
        let (out, _, _) = say(&f.state, &room, "再查", &Spot::default(), brain);
        assert_eq!(out.ending, Ending::Done, "{:?}", out.note);
        if budget == "30" { assert_eq!(out.steps.iter().filter(|s| s.text == "要确认 · 到首页").count(), 2); }
    }
    let charged = meter.ledger.all().unwrap();
    for note in ["web_crawl", "web_map"] {
        assert_eq!(charged.iter().filter(|c| c.note.as_deref() == Some(note)).count(), 1);
    }
    assert_eq!(counts(), before);

    // 设置里的开关同时拿掉目录项和已加载工具。
    crate::pith_tools::access::set(&f.state, "pith", "pith_web_map", crate::pith_tools::access::Setting::Switch(false)).unwrap();
    let mut tb = toolbox(&f.state);
    assert_eq!(tb.preload(&["pith_web_map".into()]), ["pith_web_map"]);
    assert!(!tb.has("pith_web_map"));
}
