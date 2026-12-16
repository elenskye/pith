//! 导图小窗的 AI（3.4.0 第 6 期）：假模型走四样（初始化、对话、点评、批量），工具箱只有站主定的那几件，
//! 对话不进库，外部 Agent 用 `pith_map_edit` 的 `sources` 挂原文。

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::ai::{self, MapEnv, Place, Room, Rooms};
use crate::AppState;
use crate::db::tests::{TempDir, temp_dir};
use crate::gateway::mock::{MockModel, Turn};
use crate::gateway::{Message, Part, Request, catalog, meter::Meter};
use crate::harness::perms::Level;
use crate::harness::tools::{Env, Toolbox};
use crate::harness::{Ctx, Ending, Event, Limits, Outcome};
use crate::kb::{passages, store};
use crate::local::{LocalModels, Mode};
use crate::paths::DataPaths;
use crate::pith_tools::{Client, Origin, access::{self, Setting}};

const NOW: &str = "2026-12-16T10:00:00.000Z";
const MODEL: &str = "deepseek/deepseek-flash";
const MAP: &str = "读书";

struct Fixture {
    _dir: TempDir,
    state: AppState,
    /// 挂着的那份原文里的段落编号（P..）
    passage: String,
    /// 没挂的另一份原文的 key
    other: String,
}

fn material(c: &rusqlite::Connection, title: &str, text: &str) -> Result<(String, i64), String> {
    let m = store::material_add(c, &store::Material { kind: "full".into(), title: title.into(), ..Default::default() }, NOW)?;
    passages::write(c, m.id, &[passages::Block {
        role: "body".into(),
        key: "1.1".into(),
        unit_key: "1".into(),
        unit_label: "第一章".into(),
        text: text.into(),
        page: Some("3".into()),
        ..Default::default()
    }])?;
    let id: i64 = c.query_row("SELECT id FROM passages WHERE material_id = ?1", [m.id], |r| r.get(0)).map_err(crate::common::err)?;
    Ok((crate::graph::source_key(None, &m.uid), id))
}

/// 一张挂着一份原文的导图「读书」，另有一份没挂的原文
fn fixture(name: &str) -> Fixture {
    let dir = temp_dir(name);
    let mut state = AppState::init(DataPaths::new(dir.join("data")));
    state.local = Arc::new(LocalModels::new(Mode::Off, state.studio().llm()));
    let studio = state.studio();
    let (key, passage, other) = state
        .with_db(|c| {
            let (key, id) = material(c, "抽样资料", "试访用来检查抽样框覆盖。")?;
            let (other, _) = material(c, "国富论", "分工受市场范围的限制。")?;
            Ok((key, id, other))
        })
        .unwrap();
    let maps = studio.root.join("Maps").join(MAP);
    std::fs::create_dir_all(&maps).unwrap();
    std::fs::write(maps.join("content.json"), format!(
        r##"[{{"id":"sheet1","class":"sheet","title":"画布 1","rootTopic":{{"id":"root01","class":"topic","title":"国富论","structureClass":"org.xmind.ui.logic.right","children":{{"attached":[{{"id":"kid001","class":"topic","title":"分工","children":{{"attached":[{{"id":"kid002","class":"topic","title":"制针工场"}}]}}}},{{"id":"kid003","class":"topic","title":"市场"}}]}}}},"pith":{{"sources":["{key}"]}}}}]"##
    )).unwrap();
    state.with_db(|c| crate::studio_index::sync(c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false)).unwrap();
    Fixture { _dir: dir, state, passage: format!("P{passage}"), other }
}

fn content(state: &AppState) -> String {
    std::fs::read_to_string(state.studio().root.join("Maps").join(MAP).join("content.json")).unwrap()
}

/// App 里的环境，只是没有 Tauri：没有对话、没有闸门
fn chat_env<'a>(state: &'a AppState, cancel: &'a AtomicBool) -> crate::chat::env::ChatEnv<'a> {
    crate::chat::env::ChatEnv {
        state,
        app: None,
        conversation: None,
        cancel,
        backfill: Box::new(|| {}),
        make_web: Box::new(|_| unreachable!("这里不联网")),
        web: std::sync::OnceLock::new(),
        silent_web: std::sync::OnceLock::new(),
        make_engine: Box::new(|| unreachable!("小窗没有引擎工具")),
        engine: std::sync::OnceLock::new(),
        project: None,
        files: None,
        gate: None,
        undo: None,
        pen: Mutex::new(None),
        file_write: Mutex::new(()),
        title: String::new(),
    }
}

fn toolbox(state: &AppState, writes: bool) -> Toolbox {
    Toolbox::for_map(crate::chat::run::pith_on(state), &crate::chat::perms::load(state), writes)
}

/// 最后一个工具结果的字
fn last_result(req: &Request) -> Option<(String, bool)> {
    req.messages.last()?.parts.iter().rev().find_map(|p| match p {
        Part::ToolResult { output, is_error, .. } => Some((output.clone(), *is_error)),
        _ => None,
    })
}

/// 读图结果第一行里的 rev
fn rev_of(read: &str) -> String {
    read.lines().next().unwrap().trim_start_matches("rev ").split('（').next().unwrap().to_string()
}

/// 跑一句：小窗的整条路（记下、实时、收尾），交回这一回和小窗里看得到的
fn say(state: &AppState, room: &Room, text: &str, tb: &Toolbox, brain: crate::gateway::mock::Brain) -> (Outcome, ai::View, Meter) {
    let place = ai::place_of(state, MAP, 1).unwrap();
    let cancel = AtomicBool::new(false);
    let env = MapEnv { inner: chat_env(state, &cancel), place: &place };
    let model = MockModel::with_brain(catalog::model(MODEL).unwrap(), brain);
    let meter = Meter::new(&state.paths.root, 30.0);
    let (history, _stop) = room.begin(text, Message::user(text)).unwrap();
    let sink = |e: Event| room.event(e);
    let ctx = Ctx { model: &model, effort: None, meter: &meter, conversation: None, env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let out = ai::run_turn(&ctx, &place, tb, "站主的提示词", history);
    room.finish(Ok(out.clone()));
    (out, room.view(), meter)
}

/// 第 1 条：初始化：假模型照那一句读图、整份交回，图上多出主题、带原文编号；只写一次、对话不进库（5）
#[test]
fn init_reads_then_edits_and_nothing_is_stored() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let f = fixture("map-ai-init");
    let place = ai::place_of(&f.state, MAP, 1).unwrap();
    assert_eq!((place.map.as_str(), place.sheet, place.title.as_str(), place.sources.clone()), (MAP, 1, "画布 1", vec!["抽样资料".to_string()]));
    let text = ai::init_text("读书笔记", "第 1–3 章", &place).unwrap();
    assert!(text.contains("「读书笔记」") && text.contains("第 1–3 章") && text.contains("「抽样资料」") && text.contains("pith-maps"), "{text}");
    assert!(ai::init_text("小说", "", &place).is_err());
    let p = f.passage.clone();
    let brain = Box::new(move |req: &Request| {
        assert!(req.system[0].text.contains("导图「读书」第 1 张画布「画布 1」"), "{}", req.system[0].text);
        assert!(req.system[0].text.contains("1. 抽样资料"));
        assert_eq!(req.system[1].text, "站主的提示词");
        match last_result(req) {
            None => Turn::call("pith_map_read", json!({ "map": MAP })),
            Some((out, _)) if out.starts_with("rev ") => Turn::call("pith_map_edit", json!({
                "map": MAP, "rev": rev_of(&out),
                "markdown": format!("# 国富论 ^root01\n- 分工 ^kid001\n  - 制针工场 ^kid002\n- 市场 ^kid003\n- 试访 [{p}]\n  > 检查抽样框\n  - 抽样框覆盖\n"),
            })),
            Some((out, err)) => {
                assert!(!err, "{out}");
                Turn::text("初版写好了：加了「试访」一枝。")
            }
        }
    });
    let room = Room::default();
    let (out, view, meter) = say(&f.state, &room, &text, &toolbox(&f.state, true), brain);
    assert_eq!(out.ending, Ending::Done, "{:?}", out.note);
    let after = content(&f.state);
    assert!(after.contains("试访") && after.contains("抽样框覆盖"), "{after}");
    assert!(after.contains(&format!("\"refs\":[\"{}\"]", f.passage)) || after.contains(&f.passage), "{after}");
    let logs = crate::notes::log_list(&f.state.studio(), 10).unwrap();
    assert_eq!(logs.len(), 1);
    assert_eq!(view.messages.len(), 2);
    assert_eq!((view.messages[0].who, view.messages[1].who), ("you", "ai"));
    assert_eq!(view.messages[1].writes, 1, "写了一次图");
    assert!(view.live.is_none());
    assert_eq!(view.messages[1].text, "初版写好了：加了「试访」一枝。");
    // 记账：用途 map_ai，不挂对话
    let calls = meter.ledger.all().unwrap();
    assert!(!calls.is_empty() && calls.iter().all(|c| c.purpose == "map_ai" && c.conversation.is_none()));
    // 5. 不存：库里没有对话，Chats/Pith/ 里没有文件
    let n: i64 = f.state.with_db(|c| c.query_row("SELECT COUNT(*) FROM conversations", [], |r| r.get(0)).map_err(crate::common::err)).unwrap();
    assert_eq!(n, 0);
    let chats = f.state.studio().chats("Pith");
    assert!(std::fs::read_dir(&chats).map_or(true, |d| d.count() == 0), "{}", chats.display());
}

/// 第 2 条：对话：工具箱只有站主定的那几件；假模型搜原文、读原文回答；delegate 调不到
#[test]
fn chat_uses_only_the_map_toolbox() {
    let f = fixture("map-ai-chat");
    let expected = ["calculate", "pith_map_read", "pith_map_edit", "pith_map_patch", "pith_map_search", "pith_read_source", "pith_web_search", "pith_search", "pith_read", "pith_skills"];
    let tb = toolbox(&f.state, true);
    let mut names: Vec<String> = tb.tools().into_iter().map(|t| t.name).collect();
    names.sort();
    let mut want: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(names, want);
    for missing in ["delegate", "ask_user", "update_plan", "chat_preset", "project_init", "pith_library_search", "pith_save_note", "pith_web_fetch", "pdf_read"] {
        assert!(!tb.has(missing), "{missing}");
    }
    let p = f.passage.clone();
    let brain = Box::new(move |req: &Request| {
        let mut sent: Vec<&str> = req.tools.iter().map(|t| t.name.as_str()).collect();
        sent.sort();
        let mut want = expected.to_vec();
        want.sort();
        assert_eq!(sent, want, "发给模型的工具");
        match last_result(req) {
            None => Turn::calls(vec![("pith_map_search", json!({ "map": MAP, "q": "抽样框" })), ("delegate", json!({ "role": "worker", "task": "x", "title": "x" }))]),
            Some((out, _)) if out.contains("没有叫 delegate") => {
                let results: Vec<(String, bool)> = req.messages.last().unwrap().parts.iter().filter_map(|p| match p {
                    Part::ToolResult { output, is_error, .. } => Some((output.clone(), *is_error)),
                    _ => None,
                }).collect();
                assert!(results[0].0.contains(&format!("[{p}]")), "{:?}", results[0]);
                assert!(results[1].1, "delegate 调不到");
                Turn::call("pith_read_source", json!({ "passage": p }))
            }
            Some((out, err)) => {
                assert!(!err && out.contains("试访"), "{out}");
                Turn::text(format!("试访是检查抽样框的 [{p}]。"))
            }
        }
    });
    let room = Room::default();
    let before = content(&f.state);
    let (out, view, _) = say(&f.state, &room, "试访做什么用？", &tb, brain);
    assert_eq!(out.ending, Ending::Done, "{:?}", out.note);
    assert!(out.text.contains(&f.passage));
    assert_eq!(view.messages[1].writes, 0);
    assert_eq!(content(&f.state), before);
    // 接着问：对话只往后追加（站主两句、模型和工具结果夹在中间）
    let sent = room.sent_len();
    assert!(sent >= 6, "{sent}");
    let (_, view, _) = say(&f.state, &room, "再说一遍", &tb, Box::new(|req: &Request| {
        assert!(req.messages.len() >= 7, "带着上一回");
        Turn::text("好。")
    }));
    assert_eq!(view.messages.len(), 4);

    // Pith 列：改动单调成 Ask、联网关掉 → 小窗里都没有（写工具照子代理只给 Auto）
    access::set(&f.state, "pith", "pith_map_patch", Setting::Permission(Level::Ask)).unwrap();
    access::set(&f.state, "pith", "pith_web_search", Setting::Switch(false)).unwrap();
    let tb = toolbox(&f.state, true);
    assert!(!tb.has("pith_map_patch") && !tb.has("pith_web_search"));
    assert!(tb.has("pith_map_edit"));
    // 默认（没设过）Pith 家的改动单是开着的、Auto
    assert!(crate::pith_tools::access::defaults(crate::pith_tools::Family::Pith).iter().any(|s| s.name == "pith_map_patch"));
    assert_eq!(crate::harness::perms::level_of(&Default::default(), "pith_map_patch", crate::harness::perms::Undo::Studio), Level::Auto);
}

/// 第 3 条：点评：发「点评这张图」，没有写工具，硬要改也改不了，图不变
#[test]
fn review_never_changes_the_map() {
    let f = fixture("map-ai-review");
    let tb = toolbox(&f.state, false);
    assert!(!tb.has("pith_map_edit") && !tb.has("pith_map_patch"));
    assert!(tb.has("pith_map_read") && tb.has("pith_map_search"));
    let before = content(&f.state);
    let brain = Box::new(|req: &Request| {
        assert!(req.messages.iter().any(|m| m.text().contains(ai::REVIEW)));
        assert!(req.system[0].text.contains("只说不改"));
        match last_result(req) {
            None => Turn::call("pith_map_read", json!({ "map": MAP })),
            Some((out, _)) if out.starts_with("rev ") => Turn::call("pith_map_edit", json!({ "map": MAP, "rev": rev_of(&out), "markdown": "# 改掉" })),
            Some((out, err)) => {
                assert!(err && out.contains("没有叫 pith_map_edit"), "{out}");
                Turn::text("结构清楚；「市场」一枝没挂原文编号。")
            }
        }
    });
    let room = Room::default();
    let (out, view, _) = say(&f.state, &room, ai::REVIEW, &tb, brain);
    assert_eq!(out.ending, Ending::Done);
    assert_eq!(content(&f.state), before);
    assert_eq!(view.messages[1].writes, 0);
    assert!(crate::notes::log_list(&f.state.studio(), 10).unwrap().is_empty());
}

/// 第 4 条：批量：一张改动单改一批字号，写一次、Studio 日志一条；日志撤回后图回原样
#[test]
fn batch_patch_writes_once_and_undoes_as_one() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let f = fixture("map-ai-batch");
    let before = content(&f.state);
    let brain = Box::new(|req: &Request| match last_result(req) {
        None => Turn::call("pith_map_read", json!({ "map": MAP })),
        Some((out, _)) if out.starts_with("rev ") => {
            let ops: Vec<Value> = ["kid001", "kid002", "kid003"].iter().map(|t| json!({ "op": "set", "topic": t, "field": "style.fo:font-size", "value": "18pt" })).collect();
            Turn::call("pith_map_patch", json!({ "map": MAP, "rev": rev_of(&out), "ops": ops }))
        }
        Some((out, err)) => {
            assert!(!err, "{out}");
            Turn::text("三个主题都改成 18pt 了。")
        }
    });
    let room = Room::default();
    let (out, view, _) = say(&f.state, &room, "子主题字号都改成 18", &toolbox(&f.state, true), brain);
    assert_eq!(out.ending, Ending::Done, "{:?}", out.note);
    let after = content(&f.state);
    assert_eq!(after.matches("18pt").count(), 3, "{after}");
    assert_eq!(view.messages[1].writes, 1);
    let studio = f.state.studio();
    let logs = crate::notes::log_list(&studio, 10).unwrap();
    assert_eq!(logs.len(), 1);
    assert!(logs[0].can_undo);
    assert!(crate::notes::log_undo(&f.state.paths.root, &studio, &logs[0].entry.id).unwrap());
    assert_eq!(content(&f.state), before);
}

/// 小窗只改眼前这张画布；联网要站主确认时那一句换成「到首页对话里做」
#[test]
fn map_env_keeps_to_this_sheet_and_sends_confirmations_home() {
    struct Fake;
    impl Env for Fake {
        fn pith(&self, name: &str, _: &Value, _: bool, _: &str) -> Result<crate::pith_tools::Out, crate::pith_tools::ToolError> {
            if name == "pith_web_search" {
                return Err(crate::pith_tools::ToolError { kind: "rejected".into(), message: "联网搜索这一次要站主确认（一次超过 $3），这里问不了站主，没有调用：请站主在 Pith 里做。".into(), hint: String::new(), retry: false, details: None });
            }
            Ok(crate::pith_tools::Out { text: "好".into(), data: json!({}) })
        }
    }
    let place = Place { map: MAP.into(), sheet: 1, title: "画布 1".into(), sources: Vec::new() };
    let env = MapEnv { inner: Fake, place: &place };
    for bad in [json!({ "map": "别的图", "markdown": "" }), json!({ "map": MAP, "sheet": 2, "markdown": "" }), json!({ "map": "新图", "create": true, "markdown": "" })] {
        let e = env.pith("pith_map_edit", &bad, false, "m").unwrap_err();
        assert!(e.message.contains("只改眼前这张图"), "{}", e.message);
    }
    assert!(env.pith("pith_map_patch", &json!({ "map": MAP, "sheet": 1, "ops": [] }), false, "m").is_ok());
    assert!(env.pith("pith_map_read", &json!({ "map": "别的图" }), false, "m").is_ok(), "读别的图可以");
    let e = env.pith("pith_web_search", &json!({ "query": "x" }), false, "m").unwrap_err();
    assert!(e.message.ends_with(ai::ELSEWHERE), "{}", e.message);
}

/// 一间一次只答一句；没发出去的那句不留在给模型的对话里；清掉以后迟到的收尾不接上；进别的间清掉这一间
#[test]
fn rooms_answer_one_at_a_time_and_forget_on_clear() {
    let room = Room::default();
    room.begin("一", Message::user("一")).unwrap();
    assert!(room.begin("二", Message::user("二")).is_err(), "还在答");
    room.event(Event::Text("半句".into()));
    room.event(Event::Change(crate::harness::perms::Row { tool: "pith_map_patch".into(), ..Default::default() }));
    room.event(Event::Change(crate::harness::perms::Row { tool: "pith_save_note".into(), ..Default::default() }));
    let live = room.view().live.unwrap();
    assert_eq!((live.text.as_str(), live.writes), ("半句", 1));
    room.finish(Err("没有密钥".into()));
    assert_eq!(room.sent_len(), 0, "出错的那句不留");
    let v = room.view();
    assert_eq!(v.messages[1].ending, Some(Ending::Error));
    assert_eq!(v.messages[1].note.as_deref(), Some("没有密钥"));

    let rooms = Rooms::default();
    let a = rooms.enter(MAP, "sheet1");
    a.begin("问", Message::user("问")).unwrap();
    let b = rooms.enter(MAP, "sheet2");
    assert!(rooms.get(MAP, "sheet1").is_none(), "换画布清掉");
    a.finish(Ok(Outcome { turns: vec![Message::user("x")], text: "迟到".into(), ..Default::default() }));
    assert!(a.view().messages.len() == 1, "清掉以后不接上");
    rooms.clear(Some((MAP, "sheet2")));
    assert!(rooms.get(MAP, "sheet2").is_none());
    assert!(b.begin("再问", Message::user("再问")).is_err());
}

/// 第 7 条：外部 Agent 挂原文：`pith_map_search` 不带 q 列出能挂的（带 key），`pith_map_edit` 的 `sources` 挂上，
/// 认不得的 key 整份退回，外部 MCP 清单里看得到这个参数
#[test]
fn outside_agents_can_hang_sources() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let f = fixture("map-ai-hang");
    let ctx = crate::pith_tools::Ctx::outside(&f.state, Client::new("Claude-AI"), Origin::Local);
    let listed = crate::pith_tools::call("pith_map_search", &json!({ "map": MAP }), &ctx).unwrap();
    assert!(listed.text.contains(&f.other) && listed.text.contains("（已挂）"), "{}", listed.text);
    let rows = listed.data["sources"].as_array().unwrap();
    assert!(rows.iter().any(|r| r["key"] == f.other.as_str() && r["attached"] == false));
    assert!(rows.iter().any(|r| r["title"] == "抽样资料" && r["attached"] == true));

    let read = crate::pith_tools::call("pith_map_read", &json!({ "map": MAP }), &ctx).unwrap();
    let rev = read.data["rev"].as_str().unwrap().to_string();
    let md = read.data["markdown"].as_str().unwrap().to_string();
    let before = content(&f.state);
    let bad = crate::pith_tools::call("pith_map_edit", &json!({ "map": MAP, "rev": rev, "markdown": md, "sources": ["item:没有这本"] }), &ctx).unwrap_err();
    assert_eq!(bad.kind, "rejected");
    assert!(bad.message.contains("item:没有这本"), "{}", bad.message);
    assert_eq!(content(&f.state), before, "整份没写");

    let done = crate::pith_tools::call("pith_map_edit", &json!({ "map": MAP, "rev": rev, "markdown": md, "sources": [f.other] }), &ctx).unwrap();
    assert_eq!(done.data["attached"], 1, "{}", done.text);
    let read = crate::pith_tools::call("pith_map_read", &json!({ "map": MAP }), &ctx).unwrap();
    let keys: Vec<&str> = read.data["sources"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[1], f.other, "挂在已挂的后面");
    // 再挂一次：已挂的不重复、没变不写
    let again = crate::pith_tools::call("pith_map_edit", &json!({ "map": MAP, "rev": read.data["rev"], "markdown": read.data["markdown"], "sources": [f.other] }), &ctx).unwrap();
    assert_eq!(again.data["attached"], 0);
    // 新建时挂在第一张画布
    let made = crate::pith_tools::call("pith_map_edit", &json!({ "map": "新书", "create": true, "markdown": "# 新书\n- 一\n", "sources": [f.other] }), &ctx).unwrap();
    let made = crate::pith_tools::call("pith_map_read", &json!({ "map": made.data["map"] }), &ctx).unwrap();
    assert_eq!(made.data["sources"][0]["key"], f.other.as_str());

    // 外部 MCP 的清单里有这个参数（pith_map_edit 外部默认给）
    let catalogs = crate::pith_tools::engine::Catalogs::new(&f.state);
    let mut client = Client::new("Claude-AI");
    let list = crate::pith_tools::mcp::request(&f.state, &catalogs, Origin::Local, &mut client, "tools/list", &json!({}), None).unwrap();
    let tools = list["tools"].as_array().unwrap();
    let edit = tools.iter().find(|t| t["name"] == "pith_map_edit").unwrap();
    assert_eq!(edit["inputSchema"]["properties"]["sources"]["type"], "array");
    let search = tools.iter().find(|t| t["name"] == "pith_map_search").unwrap();
    assert!(!search["inputSchema"]["required"].as_array().unwrap().contains(&json!("q")));
}

/// 开发版的模拟脑子也认小窗：初始化读图、找原文、加一枝；点评只说不改
#[test]
fn the_dev_brain_walks_the_map_window() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let f = fixture("map-ai-dev-brain");
    let place = ai::place_of(&f.state, MAP, 1).unwrap();
    let room = Room::default();
    let before = content(&f.state);
    let review = crate::harness::prompt::user_text(ai::REVIEW, "2026-12-16", None, None);
    let (out, view, _) = say(&f.state, &room, &review, &toolbox(&f.state, false), crate::harness::brain::brain());
    assert_eq!(out.ending, Ending::Done, "{:?}", out.note);
    assert!(out.text.contains("没有改"), "{}", out.text);
    assert_eq!(content(&f.state), before);
    assert_eq!(view.messages[1].writes, 0);
    let init = crate::harness::prompt::user_text(&ai::init_text("读书笔记", "", &place).unwrap(), "2026-12-16", None, None);
    let (out, view, _) = say(&f.state, &room, &init, &toolbox(&f.state, true), crate::harness::brain::brain());
    assert_eq!(out.ending, Ending::Done, "{:?}", out.note);
    assert!(content(&f.state).contains("初版（模拟）"));
    assert_eq!(view.messages[3].writes, 1);
}
