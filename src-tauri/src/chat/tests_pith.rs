//! 3.4.0 第 2 期：Pith 自己的对话和 MCP 用同一套 Pith 自有工具——同一份清单、同一份开关；
//! 对话里查到的原文编号进证据账、能看图的模型收到页图；联网的搜在对话里默认有、外部默认关，MCP 取页不限网址；
//! 旧名存的权限读成新名。

use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};

use super::{evidence, numbers::Turn, perms, run, store};
use crate::AppState;
use crate::db::tests::{TempDir, temp_dir};
use crate::gateway::mock::{MockModel, Turn as MockTurn};
use crate::gateway::{Message, Part, Role, catalog, meter::Meter};
use crate::harness::perms::Level;
use crate::harness::tools::{TOOLS, Toolbox};
use crate::harness::{self, Ctx, Ending, Limits, prompt};
use crate::paths::DataPaths;
use crate::pith_tools::{Client, Family, Origin, access::{self, Setting}, engine::Catalogs, mcp};

const NOW: &str = "2026-12-16T10:00:00.000Z";

fn app(name: &str) -> (TempDir, AppState) {
    let dir = temp_dir(name);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    (dir, state)
}

/// MCP 列给这一家的（`tools/list`，连引擎的）
fn mcp_names(state: &AppState, client: Client) -> Vec<String> {
    let catalogs = Catalogs::new(state);
    let mut client = client;
    let list = mcp::request(state, &catalogs, Origin::Local, &mut client, "tools/list", &json!({}), None, None).unwrap();
    list["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
}

/// 不在项目里的对话给模型的（App 里一样：照 Pith 这一家的开关）
fn chat_names(state: &AppState) -> Vec<String> {
    Toolbox::for_chat(false).with_pith(run::pith_on(state)).with_perms(&perms::load(state)).with_all_loaded().tools().into_iter().map(|t| t.name).collect()
}

/// 对话的清单去掉对话自留的那几件
fn shared(names: Vec<String>) -> Vec<String> {
    names.into_iter().filter(|n| !TOOLS.iter().any(|t| t.name == n.as_str())).collect()
}

#[test]
fn the_chat_and_mcp_list_the_same_pith_tools_and_one_switch_moves_both() {
    let (_dir, state) = app("pith-same-list");
    let pith = |names: Vec<String>| names.into_iter().filter(|n| n.starts_with("pith_")).collect::<std::collections::BTreeSet<_>>();
    let chat = shared(chat_names(&state));
    let listed = mcp_names(&state, Client::pith());
    assert_eq!(pith(chat.clone()), pith(listed), "Pith 自有工具：同一份、同一个顺序");
    for (tool, on) in [("pith_save_chat", false), ("pith_web_search", true), ("pith_library_update", true), ("pith_skills", true)] {
        assert_eq!(chat.iter().any(|n| n == tool), on, "{tool}");
    }
    let view = access::set(&state, "pith", "pith_web_find", Setting::Switch(false)).unwrap();
    let view = serde_json::to_value(view).unwrap();
    assert_eq!(view["families"][0]["slug"], "pith");
    let titles: Vec<_> = view["groups"].as_array().unwrap().iter().map(|g| g["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["脉", "对话和技能", "文献库", "导图", "报告和排版", "联网", "实验"]);
    let rows: Vec<&serde_json::Value> = view["groups"].as_array().unwrap().iter().flat_map(|g| g["tools"].as_array().unwrap()).collect();
    assert_eq!(rows.len(), crate::pith_tools::manifest().len() + 3, "每个工具都归了类");
    let init = view["groups"][1]["tools"].as_array().unwrap().last().unwrap();
    assert_eq!(init["name"], "project_init");
    assert_eq!(init["cells"].as_array().unwrap().len(), 1);
    assert_eq!(init["cells"][0]["level"], "ask");
    assert_eq!(init["cells"][0]["auto"], false);
    let draft = rows.iter().find(|row| row["name"] == "deck_draft").unwrap();
    assert_eq!(draft["cells"].as_array().unwrap().len(), 1);
    assert_eq!(draft["cells"][0]["level"], "auto");
    let readback = view["groups"][4]["tools"].as_array().unwrap().iter().find(|row| row["name"] == "pith_report_readback").unwrap();
    assert_eq!(readback["cells"][0]["enabled"], true);
    assert!(readback["cells"][0]["level"].is_null(), "{readback}");
    access::set(&state, "pith", "pith_report_readback", Setting::Switch(false)).unwrap();
    assert!(!chat_names(&state).iter().any(|n| n == "pith_report_readback"));
    assert!(access::set(&state, "pith", "project_init", Setting::Permission(Level::Auto)).is_err());
    assert!(access::set(&state, "pith", "pith_save_note", Setting::Switch(true)).is_err());
    access::set(&state, "pith", "pith_save_chat", Setting::Permission(Level::Auto)).unwrap();
    access::set(&state, "pith", "pith_library_update", Setting::Permission(Level::Never)).unwrap();
    access::set(&state, "pith", "project_init", Setting::Permission(Level::Never)).unwrap();
    let chat = chat_names(&state);
    for tool in ["pith_web_find", "pith_library_update", "project_init"] {
        assert!(!chat.iter().any(|n| n == tool));
    }
    assert!(chat.iter().any(|n| n == "pith_save_chat"));
    assert_eq!(pith(shared(chat)), pith(mcp_names(&state, Client::pith())));
    let outside = mcp_names(&state, Client::new("Claude"));
    for tool in ["pith_web_search", "pith_library_update", "pith_library_trash"] {
        assert!(!outside.iter().any(|n| n == tool), "{tool}");
    }
    for tool in ["pith_web_fetch", "pith_web_find", "pith_library_item"] {
        assert!(outside.iter().any(|n| n == tool), "{tool}");
    }

    let real = crate::agent::use_real_model();
    if let Some(engine) = crate::engines::installed_for_tests(real, crate::engines::ledger_of(&state.paths.root, real)) {
        let toolbox = Toolbox::for_chat_with(std::sync::Arc::new(engine), false)
            .with_pith(run::pith_on(&state)).with_perms(&perms::load(&state)).with_all_loaded();
        let set = |names: Vec<String>| names.into_iter().collect::<std::collections::BTreeSet<_>>();
        // 写演示稿的四件只在对话里给，MCP 的 Pith 这一家不写文件
        let from_chat = set(shared(toolbox.tools().into_iter().map(|t| t.name).filter(|n| !crate::decks::WRITES.contains(&n.as_str())).collect()));
        assert_eq!(from_chat, set(mcp_names(&state, Client::pith())), "同一份引擎清单下也一致");
    }
}

/// 真发出去的请求（`specs_for`，不是 `tools()`）里的 Pith 自有工具和 MCP 列给 Pith 这一家的：名字、顺序、说明、参数一样；
/// 只差对话由程序填的 `model`（请求里拿掉，MCP 照清单要）。看得了图和看不了图的模型一样
#[test]
fn the_request_and_mcp_carry_the_same_pith_tools_and_params() {
    let (_dir, state) = app("pith-same-specs");
    let toolbox = Toolbox::for_chat(true).with_pith(run::pith_on(&state)).with_perms(&perms::load(&state)).with_all_loaded();
    let catalogs = Catalogs::new(&state);
    let mut client = Client::pith();
    let list = mcp::request(&state, &catalogs, Origin::Local, &mut client, "tools/list", &json!({}), None, None).unwrap();
    let listed: Vec<&Value> = list["tools"].as_array().unwrap().iter().filter(|t| t["name"].as_str().unwrap().starts_with("pith_")).collect();
    for vision in [true, false] {
        let sent: Vec<_> = toolbox.specs_for(vision).into_iter().filter(|s| s.name.starts_with("pith_")).collect();
        assert_eq!(sent.len(), listed.len());
        for s in &sent {
            let l = listed.iter().find(|l| l["name"] == s.name).unwrap();
            let raw = crate::pith_tools::spec(&s.name).unwrap();
            let detail = if crate::harness::tools::CORE_PITH.contains(&s.name.as_str()) { engine_core::tool::Detail::Brief } else { engine_core::tool::Detail::Full };
            assert_eq!(s.description, raw.render(detail).description);
            let mut want = raw.render(detail).params;
            assert_eq!(l["description"], raw.render(engine_core::tool::Detail::Full).description);
            let filled = want["properties"].as_object_mut().is_some_and(|p| p.remove("model").is_some());
            if filled && let Some(required) = want["required"].as_array_mut() {
                required.retain(|r| r != "model");
            }
            engine_core::overrides::slim_params(&mut want);
            assert_eq!(s.input_schema, want, "{}", s.name);
        }
    }
}

#[test]
fn conversation_supplies_the_exact_model_to_studio_writes() {
    use crate::harness::tools::Env;
    let (_dir, state) = app("pith-write-model");
    let cancel = AtomicBool::new(false);
    let env = super::tests_perms::chat_env(&state, "model-test", &cancel);
    let model = "Custom-Model-2026-12-16";
    let studio = state.studio();
    let call = |name, args: Value| env.pith(name, &args, true, model).unwrap().data;
    let note = |claim| format!("---\nclaim: {claim}\nconfidence: 高\n---\n## 结论\n## 依据\n");

    let keep = call("pith_save_note", json!({"markdown": note("抽样甲")}));
    let drop = call("pith_save_note", json!({"markdown": note("抽样乙"), "model": false}));
    let merged = call("pith_merge_notes", json!({"keep": keep["id"], "keep_rev": keep["rev"], "drop": drop["id"], "drop_rev": drop["rev"], "markdown": note("抽样"), "model": "deepseek-flash"}));
    let chat = call("pith_save_chat", json!({"title": "讨论", "summary": "摘要。", "model": "deepseek-flash"}));
    call("pith_report_write", json!({"folder": "Reports/抽样", "file": "01.md", "markdown": "# 章", "model": "deepseek-flash"}));
    call("pith_save_skill", json!({"name": "sample-test", "body": "---\nname: sample-test\n---\n整理样例。"}));
    call("pith_map_edit", json!({"map": "抽样", "create": true, "markdown": "# 分层\n- 试访\n"}));
    for out in [merged, chat] {
        let text = std::fs::read_to_string(studio.abs(out["path"].as_str().unwrap()).unwrap()).unwrap();
        assert!(text.contains(&format!("model: \"{model}\"")), "{text}");
    }
    let logs = crate::notes::log_list(&studio, 20).unwrap();
    assert_eq!(logs.len(), 7);
    assert!(logs.iter().all(|r| r.entry.model == model), "{logs:?}");

    let skill = crate::notes::log::latest_undoable(&studio, "skill").unwrap().unwrap();
    assert_eq!(skill.entry.model, model);
    assert!(crate::notes::log_undo(&state.paths.root, &studio, &skill.entry.id).unwrap());
    assert!(!studio.skills().join("sample-test/SKILL.md").exists());

    access::set(&state, "pith", "pith_save_chat", Setting::Permission(Level::Auto)).unwrap();
    let toolbox = Toolbox::for_chat(false).with_pith(run::pith_on(&state)).with_perms(&perms::load(&state)).with_all_loaded();
    let inside = toolbox.specs();
    let mut client = Client::new("claude-ai");
    let catalogs = Catalogs::new(&state);
    let list = mcp::request(&state, &catalogs, Origin::Local, &mut client, "tools/list", &json!({}), None, None).unwrap();
    for name in ["pith_save_note", "pith_merge_notes", "pith_save_chat", "pith_report_write"] {
        let schema = &inside.iter().find(|s| s.name == name).unwrap().input_schema;
        assert!(schema["properties"]["model"].is_null(), "{name}");
        assert!(!schema["required"].as_array().unwrap().contains(&json!("model")));
        let schema = &list["tools"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["inputSchema"];
        assert!(schema["required"].as_array().unwrap().contains(&json!("model")));
        let args = crate::pith_tools::spec(name).unwrap().examples[0].args.clone();
        let mut args = args.as_object().unwrap().clone();
        args.remove("model");
        let ctx = crate::pith_tools::Ctx::outside(&state, client.clone(), Origin::Local);
        assert_eq!(crate::pith_tools::call(name, &Value::Object(args), &ctx).unwrap_err().kind, "invalid_args", "{name}");
    }
}

/// 对话里 `pith_search` 查到出自文献库 PDF 的一段：它的 [P..] 进证据账（引了标「引过」），能看图的模型收到那一页的页图
#[test]
fn a_chat_search_hit_enters_the_ledger_and_brings_its_page_image() {
    use engine_pdf::samples::Sample;
    let (_d, state, _item, att) = crate::pdf::tests::library_with("pith-search-page", "A Paper About Valleys", Sample::Mixed);
    crate::kb::layer::sync(&state, &state.studio(), &AtomicBool::new(false)).unwrap();
    // PDF 的正文要抽字才切段（测试里不抽）：在它的原文材料下放一段，记着出自第 1 页
    let passage: i64 = state
        .with_db(|c| {
            c.execute(
                "INSERT INTO passages (material_id, seq, text, page, attachment_id, pdf_page) SELECT id, 1, 'Glaciers carved these valleys over many thousand years.', '1', ?1, 1 FROM kb_materials WHERE source_kind = 'attachment' AND source_ref = CAST(?1 AS TEXT)",
                [att],
            )
            .map_err(|e| e.to_string())?;
            let id = c.last_insert_rowid();
            crate::kb::index::rebuild(c)?;
            Ok(id)
        })
        .unwrap();
    let word = "Glaciers".to_string();
    let conv = state.with_db(|c| store::create(c, "山谷", NOW)).unwrap();
    state.with_db(|c| store::add_message(c, &conv, "you", &json!({ "text": "山谷", "sent": "山谷" }), NOW)).unwrap();

    let cancel = AtomicBool::new(false);
    let env = super::tests_perms::chat_env(&state, &conv, &cancel);
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    assert!(spec.vision());
    let q = word.clone();
    let model = MockModel::with_brain(
        spec,
        Box::new(move |req| {
            let found = req.messages.iter().rev().find_map(|m| m.parts.iter().find_map(|p| match p {
                Part::ToolResult { output, .. } => Some(output.clone()),
                _ => None,
            }));
            match found {
                Some(out) => match crate::kb::cite::leading(&out).into_iter().next() {
                    Some(first) => MockTurn::text(format!("那一段说的是山谷 [{first}]。")),
                    None => MockTurn::text(format!("没找到：{out}")),
                },
                None => MockTurn::call("pith_search", json!({ "q": q })),
            }
        }),
    );
    let meter = Meter::new(&state.paths.root, 30.0);
    let sink = |_: harness::Event| {};
    let ctx = Ctx { model: &model, effort: Some("medium"), meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let tb = Toolbox::for_chat(false).with_pith(run::pith_on(&state)).with_all_loaded();
    let history = vec![Message { role: Role::User, parts: vec![Part::Text { text: "山谷".into() }] }];
    let o = harness::run(&ctx, &prompt::system(""), &tb, history, "chat");
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    assert!(!o.text.starts_with("没找到"), "{}", o.text);

    // 结果行首是 [P..]；页图跟着工具结果给了能看图的模型
    let result = o.turns.iter().flat_map(|m| &m.parts).find_map(|p| if let Part::ToolResult { output, images, .. } = p { Some((output.clone(), images.clone())) } else { None }).unwrap();
    assert!(result.0.lines().any(|l| l.starts_with(&format!("[P{passage}]"))), "{}", result.0);
    assert!(!result.1.is_empty(), "能看图的模型收到页图：{}", result.0);
    assert!(result.1.iter().any(|i| i.label.contains("第")), "{:?}", result.1.iter().map(|i| &i.label).collect::<Vec<_>>());

    // 存回答：引的那一段进证据账，标引过，工具记的是 pith_search
    let ev = state
        .with_db(|c| {
            let mut turn = Turn::load(c, &conv, None)?;
            let cites = turn.cites(c, &o.text)?;
            let body = run::reply_body(&o, spec.label, &cites, &[]);
            let msg = run::save_reply(c, &conv, store::ASSISTANT, None, &body, NOW)?;
            evidence::record_message(c, &conv, msg, &|_| false, NOW)?;
            evidence::list(c, &conv)
        })
        .unwrap();
    let cited: Vec<&evidence::Entry> = ev.iter().filter(|e| e.cited).collect();
    assert_eq!(cited.len(), 1, "{ev:?}");
    assert!(cited[0].key.starts_with('P') && cited[0].tool == "pith_search", "{ev:?}");
}

/// MCP 里取页不限网址（没在哪段对话里出现过也取），只在本机取；Pith 的对话里联网的搜默认有
#[test]
fn mcp_fetches_any_page_and_the_chat_has_web_search() {
    let (_dir, state) = app("pith-web-any");
    let ctx = crate::pith_tools::Ctx::outside(&state, Client::new("Claude"), Origin::Local);
    let out = crate::pith_tools::call("pith_web_fetch", &json!({ "url": "https://fixture.example.invalid/stats/bulletin-2024.html" }), &ctx).unwrap();
    assert!(out.text.contains("[W"), "{}", out.text);
    assert!(out.data["site"].as_str().is_some_and(|s| !s.is_empty()), "{}", out.data);
    // 不是 http(s) 的照旧拒
    let bad = crate::pith_tools::call("pith_web_fetch", &json!({ "url": "file:///etc/hosts" }), &ctx).unwrap_err();
    assert_eq!(bad.kind, "rejected");
    // 对话里：搜、取、找都在
    let chat = chat_names(&state);
    for tool in ["pith_web_search", "pith_web_fetch", "pith_web_find"] {
        assert!(chat.iter().any(|n| n == tool), "{tool}");
    }
    assert!(crate::pith_tools::access::defaults(Family::Pith).iter().any(|s| s.name == "pith_web_search"));
    assert!(!crate::pith_tools::access::defaults(Family::Claude).iter().any(|s| s.name == "pith_web_search"));
}

/// 3.4.0 以前存的权限是旧名（`library_update`）：读成新名，照它管；改一档存成新名、旧名不留
#[test]
fn permissions_saved_under_old_names_read_as_the_new_ones() {
    let (_dir, state) = app("pith-perm-rename");
    let old = json!({ "library_update": "never", "library_tag": "ask", "pith_library_tag": "auto" });
    state.with_db(|c| crate::metadata::put_setting(c, perms::KEY, Some(&old.to_string()))).unwrap();
    let saved = perms::load(&state);
    assert_eq!(saved.get("pith_library_update"), Some(&Level::Never));
    assert_eq!(saved.get("pith_library_tag"), Some(&Level::Auto), "新旧都有的以新名为准");
    assert!(!saved.contains_key("library_update") && !saved.contains_key("library_tag"));
    // 对话里看不到
    let tb = Toolbox::for_chat(false).with_perms(&saved).with_all_loaded();
    assert!(!tb.tools().iter().any(|t| t.name == "pith_library_update"));
    assert!(tb.tools().iter().any(|t| t.name == "pith_library_tag"));
    // 改一档：存成新名，旧名不留
    state.with_db(|c| perms::set_in(c, "pith_library_collect", Level::Ask)).unwrap();
    let stored: Value = serde_json::from_str(&state.with_db(|c| crate::metadata::setting(c, perms::KEY)).unwrap().unwrap()).unwrap();
    let keys: Vec<&str> = stored.as_object().unwrap().keys().map(String::as_str).collect();
    assert!(keys.iter().all(|k| k.starts_with("pith_") || !k.starts_with("library_")), "{keys:?}");
    assert_eq!(stored["pith_library_update"], "never");
    assert_eq!(stored["pith_library_collect"], "ask");
}

/// 服务端回报的模型和预设不一样（服务端回退）：Studio 写入记回报的那个；停在卡上、重开 App 才答的也照卡上记的
#[test]
fn studio_writes_record_the_model_the_service_reported() {
    use crate::gateway::{GateError, Delta, Model, Reply, Request, catalog::ModelSpec};
    use crate::harness::ask::{Answer, Reply as AskReply};
    struct Served(MockModel, &'static str);
    impl Model for Served {
        fn spec(&self) -> &'static ModelSpec {
            self.0.spec()
        }
        fn is_mock(&self) -> bool {
            true
        }
        fn send(&self, req: &Request, on: &mut dyn FnMut(Delta), cancel: &AtomicBool) -> Result<Reply, GateError> {
            self.0.send(req, on, cancel).map(|r| Reply { model: self.1.into(), ..r })
        }
    }
    const SERVED: &str = "claude-sonnet-5-5-fallback";
    let (_dir, state) = app("pith-served-model");
    let conv = state.with_db(|c| store::create(c, "记模型", NOW)).unwrap();
    access::set(&state, "pith", "pith_save_chat", Setting::Permission(Level::Ask)).unwrap();
    let cancel = AtomicBool::new(false);
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    assert_ne!(spec.api_model, SERVED);
    let run_with = |answer: super::tests_perms::Answering, title: &'static str| {
        let env = super::tests_perms::scripted(&state, &conv, &cancel, answer);
        let model = Served(MockModel::with_brain(spec, super::tests_perms::calls(vec![
            ("pith_save_note", json!({ "markdown": format!("---\nclaim: {title}\nconfidence: 高\n---\n## 结论\n## 依据\n") })),
            ("pith_save_chat", json!({ "title": title, "summary": format!("{title}的摘要。") })),
        ])), SERVED);
        let meter = Meter::new(&state.paths.root, 30.0);
        let sink = |_: harness::Event| {};
        let ctx = Ctx { model: &model, effort: None, meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
        let tb = Toolbox::for_chat(false).with_pith(run::pith_on(&state)).with_perms(&perms::load(&state)).with_all_loaded();
        let o = harness::run(&ctx, &prompt::system(""), &tb, vec![Message::user("存")], "chat");
        let cards = env.cards.lock().unwrap().clone();
        (o, cards)
    };
    // 当场答：两件都记回报的模型
    let (o, cards) = run_with(super::tests_perms::check(None), "回退");
    assert_eq!(o.ending, Ending::Done, "{:?}", o.note);
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].model, SERVED);
    let studio = state.studio();
    let logs = crate::notes::log_list(&studio, 20).unwrap();
    assert_eq!(logs.len(), 2, "{logs:?}");
    assert!(logs.iter().all(|r| r.entry.model == SERVED), "{logs:?}");

    // 停在卡上、重开以后才答（这时没有在跑的一轮）：照卡上记的
    let (o, cards) = run_with(Box::new(|_| AskReply::Interrupted), "重开以后");
    assert!(o.waiting);
    let env = super::tests_perms::scripted(&state, &conv, &cancel, super::tests_perms::nobody());
    let model = MockModel::with_brain(spec, super::tests_perms::calls(Vec::new()));
    let meter = Meter::new(&state.paths.root, 30.0);
    let sink = |_: harness::Event| {};
    let ctx = Ctx { model: &model, effort: None, meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let tb = Toolbox::for_chat(false).with_pith(run::pith_on(&state)).with_perms(&perms::load(&state)).with_all_loaded();
    let card = cards.last().unwrap();
    let a = Answer { kind: "change".into(), checked: card.changes.iter().map(|i| i.id.clone()).collect(), ..Default::default() };
    let (text, error, _) = harness::perms::settle(&ctx, &tb, card, &a);
    assert!(!error, "{text}");
    let logs = crate::notes::log_list(&studio, 20).unwrap();
    assert_eq!(logs.len(), 4, "{text} {:?}", logs.iter().map(|r| (&r.entry.kind, &r.entry.path)).collect::<Vec<_>>());
    assert!(logs.iter().all(|r| r.entry.model == SERVED), "{logs:?}");
}

/// 旧对话编辑后重答：3.4.0 以前的 `/format:*`、退役的项目技能不静默丢掉，给模型一句照实的话（排版指去 /pith-format）
#[test]
fn an_edited_message_with_a_retired_command_says_it_is_gone() {
    let c = crate::db::tests::memory_db();
    let dir = temp_dir("pith-gone-command");
    let uid = store::create(&c, "旧对话", NOW).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    let body = |cmd: &str| run::you_body_with(&c, &dir, &conv, "照学校的格式排一下", "2026-12-16", Some(cmd), None, &[]).unwrap();
    let format = body("/format:thesis");
    let sent = format["sent"].as_str().unwrap();
    assert!(sent.contains("/format:thesis") && sent.contains("/pith-format"), "{sent}");
    assert!(format.get("command").is_none(), "没有的命令不记成用过的");
    let skill = body("/old-project-skill");
    let sent = skill["sent"].as_str().unwrap();
    assert!(sent.contains("/old-project-skill") && sent.contains("已经没有了") && !sent.contains("/pith-format"), "{sent}");
    // 没带命令的照旧
    let plain = run::you_body_with(&c, &dir, &conv, "照学校的格式排一下", "2026-12-16", None, None, &[]).unwrap();
    assert!(!plain["sent"].as_str().unwrap().contains("已经没有了"));
}

/// 旧对话里改了名、退役的工具：续答重算时也算过程话（执行清单只认新名）
#[test]
fn old_tool_names_still_count_as_gathering_in_history() {
    let tb = Toolbox::for_chat(false);
    for old in ["format_plan", "format_apply", "library_update", "library_tag", "report_write", "write_file", "kb_add"] {
        assert!(tb.gathers(old), "{old}");
        assert!(!tb.has(old), "{old} 不在执行清单里");
    }
    assert!(!tb.gathers("update_plan"));
}

/// 一回一回往下聊，工具清单只在末尾长：附件、模型自己加载的、`undo_round` 各在第一次用到的地方，后来不挪。
/// 压缩以后从留着的那几条重新起
#[test]
fn the_tool_list_only_ever_grows_at_the_end() {
    let Some(catalog) = crate::engines::installed_for_tests(false, Some("off".into())) else { return };
    let catalog = std::sync::Arc::new(catalog);
    let (_dir, state) = app("tools-order");
    let conv = state.with_db(|c| store::create(c, "工具", NOW)).unwrap();
    let say = |author: &str, body: Value| state.with_db(|c| store::add_message_id(c, &conv, author, &body, NOW)).unwrap();
    let loads = |names: &[&str]| serde_json::to_value([
        Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: "l".into(), name: "load_tools".into(), input: json!({"names": names}), signature: None }] },
        Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "l".into(), output: "已加载".into(), is_error: false, loaded: names.iter().map(|n| n.to_string()).collect(), images: vec![] }] },
    ]).unwrap();
    let file = |name: &str| json!([{"kind": "file", "uid": "ATT-1", "title": name, "path": format!("/x/{name}")}]);
    let saved = |undone: bool| json!([{"id": "1", "tool": "pith_save_note", "summary": "", "undone": undone, "undoable": true, "undo": {"kind": "studio", "log": "a"}}]);
    let base = Toolbox::for_chat_with(catalog, false);
    let core = base.tools().len();
    let now = |resume: Option<i64>| {
        let mut toolbox = base.clone();
        run::preload(&state.with_db(|c| store::get(c, &conv)).unwrap(), resume, &mut toolbox);
        toolbox.tools().into_iter().skip(core).map(|t| t.name).collect::<Vec<_>>()
    };
    let mut before: Vec<String> = Vec::new();
    let mut grows = |added: &[&str], resume: Option<i64>| {
        let list = now(resume);
        assert_eq!(list, before.iter().map(String::as_str).chain(added.iter().copied()).collect::<Vec<_>>());
        before = list;
    };
    say("you", json!({"text": "记一条"}));
    grows(&[], None);
    // 写了笔记；下一回模型又自己加载一件，停在卡上，接着写时再加载一件
    say("pith", json!({"text": "好", "transcript": loads(&["pith_annotations"]), "changes": saved(false)}));
    say("you", json!({"text": "再看看"}));
    grows(&["pith_annotations", "undo_round"], None);
    let halfway = say("pith", json!({"text": "停", "transcript": loads(&["pith_web_map"]), "changes": saved(false)}));
    grows(&["pith_web_map"], Some(halfway));
    // 第一次附文件，前面的都不挪；撤过了也不少一件
    say("you", json!({"text": "看这张表", "refs": file("a.xlsx")}));
    grows(&["excel_read", "excel_find"], None);
    state.with_db(|c| c.execute("UPDATE messages SET body = replace(body, '\"undone\":false', '\"undone\":true')", []).map_err(crate::common::err)).unwrap();
    grows(&[], None);
    let last = say("pith", json!({"text": "看了", "transcript": loads(&["pith_web_paper_pdf"])}));
    say("you", json!({"text": "这份呢", "refs": file("b.pptx")}));
    grows(&["pith_web_paper_pdf", "ppt_read", "ppt_find"], None);
    // 压缩盖到上一条：早先加载的、早先附的都不带回来；盖掉的里面有过改动，`undo_round` 在最前
    state.with_db(|c| store::summary_add(c, &conv, last, &json!({"text": "摘要", "block": "摘要"}), 9, 1, 0.0, "m", NOW)).unwrap();
    assert_eq!(now(None), ["undo_round", "ppt_read", "ppt_find"]);
    say("pith", json!({"text": "好", "transcript": loads(&["pith_annotations"]), "changes": saved(false)}));
    say("you", json!({"text": "还有这张", "refs": file("a.xlsx")}));
    assert_eq!(now(None), ["undo_round", "ppt_read", "ppt_find", "pith_annotations", "excel_read", "excel_find"]);
}
