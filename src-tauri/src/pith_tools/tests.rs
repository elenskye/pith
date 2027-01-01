use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::db::tests::{TempDir, temp_dir};
use crate::kb::{passages, read, store};
use crate::local::{LocalModels, Mode};
use crate::paths::DataPaths;
use crate::{Studio, studio_index};

const MODEL: &str = "claude-opus-4-1";
const FIRST: &str = "n-20261201-0001";
const SECOND: &str = "n-20261201-0002";
const NOW: &str = "2026-12-01T00:00:00.000Z";

pub(super) fn fixture(name: &str, mode: Mode) -> (TempDir, AppState) {
    let dir = temp_dir(name);
    let mut state = AppState::init(DataPaths::new(dir.join("data")));
    *state.local.get_mut().unwrap() = Arc::new(LocalModels::new(mode, state.studio().llm()));
    (dir, state)
}

/// 打开联网补全，每个 DOI 都查得到（录好的 Crossref 回应，题名里带着那个 DOI）；`10.5555/none` 查不到
pub(super) fn online(state: &AppState) {
    use crate::metadata::net::{Http, NetError, Response};
    struct Crossref;
    impl Http for Crossref {
        fn get(&self, url: &str, _accept: &str, _contact: bool) -> Result<Response, NetError> {
            let doi = url.strip_prefix("https://doi.org/").map_or_else(|| "10.5555/none".into(), crate::import::commands::percent_decode);
            let body = json!({"type": "journal-article", "title": format!("合成的一篇 {doi}"), "author": [{"given": "Jane", "family": "Doe"}], "issued": {"date-parts": [[2024]]}, "DOI": doi}).to_string();
            let status = if doi == "10.5555/none" { 404 } else { 200 };
            Ok(Response { status, body, url: "https://api.crossref.org/v1/works/x/transform".into(), retry_after: None })
        }
    }
    *state.intake.net.lock().unwrap() = Some(Arc::new(Crossref));
    state.with_db(|c| crate::metadata::put_setting(c, "metadata.enabled", Some("1"))).unwrap();
}

pub(super) fn context(state: &AppState) -> Ctx<'_> {
    Ctx::outside(state, Client::new("Claude-AI"), Origin::Local)
}

/// 例子里写着从 `pith_read` 读的 rev，换成盘上现在的
pub(super) fn example_revs(state: &AppState, args: &mut Value) {
    for (key, of) in [("rev", "new"), ("keep_rev", "keep"), ("drop_rev", "drop")] {
        if args[key] == "<从 pith_read 读到的 rev>" {
            args[key] = rev_of(state, args[of].as_str().unwrap()).into();
        }
    }
}

pub(super) fn rev_of(state: &AppState, target: &str) -> String {
    call("pith_read", &json!({"target": target}), &context(state)).unwrap().data["rev"].as_str().unwrap().into()
}

fn draft(claim: &str, body: &str) -> String {
    format!("---\nclaim: {claim}\nconfidence: 高\n---\n## 结论\n{body}\n## 依据\n试访记录。")
}

fn tracked(studio: &Studio) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    for tree in studio_index::TREES {
        studio_index::collect(studio, tree, &mut files).unwrap();
    }
    files
        .into_iter()
        .map(|(rel, (abs, _))| (rel, fs::read(abs).unwrap()))
        .collect()
}

#[test]
fn family_names_and_slugs() {
    for (raw, family, slug, label) in [
        ("Claude-AI", Family::Claude, "claude", "Claude"),
        ("ChatGPT Desktop", Family::ChatGpt, "chatgpt", "ChatGPT"),
        ("openAI", Family::ChatGpt, "chatgpt", "ChatGPT"),
        ("Codex CLI", Family::ChatGpt, "chatgpt", "ChatGPT"),
        ("Gemini CLI", Family::Gemini, "gemini", "Gemini"),
        ("Gemini Antigravity", Family::Agy, "agy", "AGY"),
        ("AGY", Family::Agy, "agy", "AGY"),
        ("Muse Code", Family::Muse, "muse", "Muse"),
        ("agy-cli", Family::Agy, "agy", "AGY"),
        ("my_muse_client", Family::Muse, "muse", "Muse"),
        ("mychatgptbridge", Family::ChatGpt, "chatgpt", "ChatGPT"),
        ("MuseScore", Family::Other, "other", "其他"),
        ("museum-agent", Family::Other, "other", "其他"),
        ("amuse-mcp", Family::Other, "other", "其他"),
        ("pedagogy-helper", Family::Other, "other", "其他"),
        ("autophagy-tool", Family::Other, "other", "其他"),
        ("local-agent-mode-pith", Family::Claude, "claude", "Claude"),
        ("local-agent-mode-codex-notes", Family::Claude, "claude", "Claude"),
        ("Pith", Family::Other, "other", "其他"),
    ] {
        let client = Client::new(raw);
        assert_eq!(client.name, raw.to_lowercase());
        assert_eq!(client.family, family);
        assert_eq!(family.slug(), slug);
        assert_eq!(family.label(), label);
    }
    assert_eq!(
        (Family::Pith.slug(), Family::Pith.label()),
        ("pith", "Pith")
    );
}

#[test]
fn library_write_describes_undo_for_each_mcp_origin() {
    let (_dir, state) = fixture("mcp-library-undo", Mode::Off);
    let item = state.with_db(|c| crate::edit::item_create(c, "book", None)).unwrap();
    for (origin, title) in [(Origin::Cloud, "云端改的书"), (Origin::Local, "本机改的书")] {
        let ctx = Ctx::outside(&state, Client::new("claude-ai"), origin);
        let args = json!({"changes": [{"id": item, "field": "title", "value": title}]});
        let done = call("pith_library_update", &args, &ctx).unwrap();
        assert!(done.text.contains("能在 Pith 里 ⌘Z 撤销"), "{}", done.text);
        assert_eq!(done.data["undo"], "能在 Pith 里 ⌘Z 撤销");
        assert_eq!(done.data["changed"], 1);
        assert_eq!(call("pith_library_update", &args, &ctx).unwrap().data["undo"], "无改动");
        state.with_db(|c| {
            let done = crate::edit::undo::undo(c, &mut state.history.lock().unwrap())?;
            assert_eq!(done.label.as_deref(), Some("Claude · 改条目"), "提示里带调用方");
            assert_ne!(crate::library::item_get(c, item)?.title.as_deref(), Some(title));
            Ok(())
        }).unwrap();
    }
    // 认不出是哪家的写「MCP」
    let ctx = Ctx::outside(&state, Client::new("some-tool"), Origin::Cloud);
    call("pith_library_update", &json!({"changes": [{"id": item, "field": "title", "value": "别家改的书"}]}), &ctx).unwrap();
    let done = crate::edit::commands::step_back(&state, false).unwrap();
    assert_eq!(done.label.as_deref(), Some("MCP · 改条目"));
    for name in LIBRARY_WRITES {
        let spec = spec(name).unwrap();
        let details = spec.details.as_deref().unwrap();
        assert!(details.contains("站主能在 Pith 里 ⌘Z 撤销") && !details.contains("不进 Pith 的撤销"), "{name}");
        assert_eq!(spec.result_schema["properties"]["undo"]["type"], "string", "{name}");
    }
}

/// 本机 MCP 是另一个进程（这里用两个 `AppState` 指同一个库）：它改的库记进 `library_steps`，
/// App 撤销时收进来、照真实的先后撤，值和检索索引都回去
#[test]
fn local_mcp_library_edits_undo_in_the_app_in_order() {
    use crate::edit::commands::step_back;
    let (_dir, app) = fixture("mcp-library-undo-apart", Mode::Off);
    let mcp = AppState::open_for_tools(app.paths.clone()).unwrap();
    let ctx = Ctx::outside(&mcp, Client::new("claude-ai"), Origin::Local);
    let steps = |s: &AppState| s.with_db(|c| c.query_row("SELECT COUNT(*) FROM library_steps", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap();
    let title = |id: i64| app.with_db(|c| crate::library::item_get(c, id)).unwrap().title.unwrap_or_default();
    let found = |q: &str| app.with_db(|c| crate::search::query(c, q)).unwrap().map_or(0, |m| m.len());
    let a = crate::undoable(&app, "新建条目", |c| {
        let id = crate::edit::item_create(c, "book", None)?;
        let patch = serde_json::from_value::<crate::edit::ItemPatch>(json!({ "fields": { "title": "国富论" } })).unwrap();
        Ok((id, crate::edit::item_update(c, id, &patch)?))
    })
    .unwrap();
    assert_eq!(found("国富论"), 1);

    // MCP 改 → 记进表（App 那一摞还没有）→ App 撤销：值回去、检索也回去，表空了
    let set = |value: &str| json!({"changes": [{"id": a, "field": "title", "value": value}]});
    assert_eq!(call("pith_library_update", &set("国民财富的性质和原因"), &ctx).unwrap().data["undo"], "能在 Pith 里 ⌘Z 撤销");
    assert_eq!(steps(&app), 1);
    let caller: String = app.with_db(|c| c.query_row("SELECT caller FROM library_steps", [], |r| r.get(0)).map_err(crate::common::err)).unwrap();
    assert_eq!(caller, "Claude");
    assert!(mcp.history.lock().unwrap().undo_labels().is_empty(), "MCP 进程自己不留");
    assert_eq!(found("国民财富"), 1);
    assert_eq!(step_back(&app, false).unwrap().label.as_deref(), Some("Claude · 改条目"));
    assert_eq!(title(a), "国富论");
    assert_eq!((found("国富论"), found("国民财富")), (1, 0), "检索索引也回去");
    assert_eq!(steps(&app), 0, "收进来就删");
    // 重做也照常
    assert_eq!(step_back(&app, true).unwrap().label.as_deref(), Some("Claude · 改条目"));
    assert_eq!(title(a), "国民财富的性质和原因");

    // App 步、MCP 步、App 步交错：逐步撤，照真实的先后
    crate::undoable(&app, "加标签", |c| Ok(((), crate::edit::tags_add(c, &[crate::edit::Target::item(a)], "经济学")?))).unwrap();
    call("pith_library_tag", &json!({"items": [a], "add": ["古典"]}), &ctx).unwrap();
    crate::undoable(&app, "批量改", |c| Ok(((), crate::edit::items_set_field(c, &[a], "date", "1776")?))).unwrap();
    let order: Vec<String> = (0..4).map(|_| step_back(&app, false).unwrap().label.unwrap()).collect();
    assert_eq!(order, ["批量改", "Claude · 加减标签", "加标签", "Claude · 改条目"]);
    let tags = app.with_db(|c| crate::library::item_get(c, a)).unwrap().tags;
    assert!(tags.is_empty(), "{tags:?}");
    assert_eq!(title(a), "国富论");

    // MCP 步之后 App 又改了同一条（不记撤销的写入）：撤 MCP 那步整步不做
    call("pith_library_update", &set("被 MCP 改过"), &ctx).unwrap();
    app.with_db(|c| crate::edit::items_set_field(c, &[a], "title", "App 又改过").map(|_| ())).unwrap();
    let e = step_back(&app, false).unwrap_err();
    assert!(e.contains("撤不回"), "{e}");
    assert_eq!(title(a), "App 又改过");
    assert_eq!(steps(&app), 0);
}

/// 本机 MCP 加的文献：逐条结果照给的先后；App 里 ⌘Z 撤得掉、搜不到了；原样再调一次不重复建
#[test]
fn papers_added_by_the_local_mcp_undo_in_the_app() {
    use crate::edit::commands::step_back;
    let (_dir, app) = fixture("mcp-library-add", Mode::Off);
    let mcp = AppState::open_for_tools(app.paths.clone()).unwrap();
    online(&mcp);
    let ctx = Ctx::outside(&mcp, Client::new("claude-ai"), Origin::Local);
    let count = |sql: &str| app.with_db(|c| c.query_row(sql, [], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap();
    let args = json!({"ids": ["10.5555/none", "10.5555/ok.1", "随便一句", "https://doi.org/10.5555/OK.1", "10.5555/ok.2"]});
    let out = call("pith_library_add", &args, &ctx).unwrap();
    let r = out.data["results"].as_array().unwrap();
    let status = |r: &[serde_json::Value]| r.iter().map(|l| l["status"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(status(r), ["not_found", "added", "invalid", "exists", "added"]);
    assert_eq!((&out.data["changed"], &out.data["undo"]), (&json!(2), &json!("能在 Pith 里 ⌘Z 撤销")));
    assert_eq!((&r[1]["title"], &r[1]["authors"], &r[1]["year"]), (&json!("合成的一篇 10.5555/ok.1"), &json!("Doe"), &json!(2024)));
    assert!(r[1]["item"].is_i64() && r[3]["item"] == r[1]["item"], "同一批的重复指到新建的那条：{r:?}");
    let title: String = app.with_db(|c| crate::library::item_get(c, r[4]["item"].as_i64().unwrap())).unwrap().title.unwrap();
    assert_eq!(title, "合成的一篇 10.5555/ok.2");
    // 没收到结果再调一次
    let again = call("pith_library_add", &args, &ctx).unwrap();
    assert_eq!(status(again.data["results"].as_array().unwrap()), ["not_found", "exists", "invalid", "exists", "exists"]);
    assert_eq!((&again.data["changed"], &again.data["undo"]), (&json!(0), &json!("无改动")));
    assert_eq!((count("SELECT COUNT(*) FROM items"), count("SELECT COUNT(*) FROM library_steps")), (2, 1));
    // 一次调用一步
    assert_eq!(step_back(&app, false).unwrap().label.as_deref(), Some("Claude · 加文献"));
    for t in ["items", "item_fields", "creators", "field_sources", "library_steps"] {
        assert_eq!(count(&format!("SELECT COUNT(*) FROM {t}")), 0, "{t}");
    }
    assert_eq!(app.with_db(|c| crate::search::query(c, "合成的一篇")).unwrap().map_or(0, |m| m.len()), 0);
}

/// 整库恢复：本机 MCP 记下的步（备份里也有）对不上新库，恢复以后表是空的、App 那一摞也是空的
#[test]
fn restoring_the_library_clears_the_local_mcp_steps() {
    let (_dir, app) = fixture("mcp-library-undo-restore", Mode::Off);
    let mcp = AppState::open_for_tools(app.paths.clone()).unwrap();
    let ctx = Ctx::outside(&mcp, Client::new("claude-ai"), Origin::Local);
    let a = app.with_db(|c| crate::edit::item_create(c, "book", None)).unwrap();
    let set = |value: &str| json!({"changes": [{"id": a, "field": "title", "value": value}]});
    call("pith_library_update", &set("备份前改的"), &ctx).unwrap();
    let backup = app.with_db(|c| crate::backup::snapshot(c, &app.paths.backups, "manual")).unwrap();
    call("pith_library_update", &set("备份后改的"), &ctx).unwrap();
    let steps = || app.with_db(|c| c.query_row("SELECT COUNT(*) FROM library_steps", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap();
    assert_eq!(steps(), 2);
    let name = backup.file_name().unwrap().to_string_lossy().into_owned();
    app.replace_library(crate::transfer::prepare_backup(&app.paths.backups, &name).unwrap()).unwrap();
    assert_eq!(steps(), 0);
    assert_eq!(crate::edit::commands::step_back(&app, false).unwrap().label, None, "没有可撤的");
    assert_eq!(app.with_db(|c| crate::library::item_get(c, a)).unwrap().title.as_deref(), Some("备份前改的"));
}

#[test]
fn errors_are_returned_even_if_a_tool_has_no_matching_declaration() {
    for spec in manifest() {
        for (kind, error) in [
            ("stale", Failure::Stale),
            ("invalid_args", Failure::Invalid("参数细节".into())),
            ("not_found", Failure::Missing),
            ("rejected", Failure::Rejected("拒绝原因".into())),
            ("edited", Failure::Edited("改过了".into())),
            ("locked", Failure::Locked("开着".into())),
            ("report_problems", Failure::ReportProblems(Vec::new())),
            ("failed", Failure::Failed("内部错误".into())),
        ] {
            let received = tool_error(spec, error, false);
            assert_eq!(received.kind, kind);
            assert!(!received.message.is_empty() && !received.hint.is_empty(), "{}: {kind}", spec.name);
            if let Some(declared) = spec.errors.iter().find(|e| e.kind == kind) {
                assert_eq!(received.retry, declared.retry);
            } else {
                assert!(!received.retry);
            }
            if kind == "rejected" {
                assert_eq!(received.message, "拒绝原因");
            }
            if kind == "failed" {
                assert!(received.message.contains("内部错误"), "{}", spec.name);
            }
        }
    }
}

#[test]
fn oversized_text_and_duplicate_word_versions_return_rejected() {
    let (_dir, state) = fixture("pith-rejected", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    let file = fs::File::create(studio.projects().join("大.txt")).unwrap();
    file.set_len((8 << 20) + 1).unwrap();
    let error = call("pith_read", &json!({"target": "Projects/大.txt"}), &ctx).unwrap_err();
    assert_eq!(error.kind, "rejected");
    assert!(error.retry && error.message.contains("txt_read"));
    let dir = studio.root.join("Reports/报告");
    fs::create_dir_all(&dir).unwrap();
    for name in ["报告-v1.docx", "报告-v01.docx"] {
        fs::write(dir.join(name), "").unwrap();
    }
    let error = call("pith_report_typeset", &json!({"folder": "Reports/报告", "template": "模板"}), &ctx).unwrap_err();
    assert_eq!(error.kind, "rejected");
    assert!(error.retry && error.message.contains("有多个 v1"));
}

pub(super) fn example_data(state: &AppState) {
    let studio = state.studio();
    crate::reports::tests::example_report(&studio);
    fs::copy(studio.skills().join("pith-thesis/毕业论文.dotx"), studio.projects().join("论文.dotx")).unwrap();
    // 排版工具的样例规范、论文与计划
    let spec_text = include_str!("../../fixtures/agent/示例规范.txt");
    fs::write(studio.projects().join("示例规范.txt"), spec_text).unwrap();
    let thesis_path = studio.projects().join("示例论文.docx");
    fs::write(&thesis_path, engine_word::samples::build_real_like().write().unwrap()).unwrap();
    let sample_reqs: Vec<crate::format::extract::RawRequirement> =
        serde_json::from_value(serde_json::from_str::<serde_json::Value>(include_str!("../../fixtures/agent/requirements.mock.json")).unwrap()["requirements"].clone()).unwrap();
    let sample_docs = crate::format::extract::load_docs(&[studio.projects().join("示例规范.txt")]).unwrap();
    let validated_reqs = crate::format::extract::validate_requirements(sample_reqs, &sample_docs).unwrap();
    crate::format::store::save_spec(&studio, &crate::format::store::SavedSpec {
        name: "示例规范".into(),
        saved_at: NOW.into(),
        docs: sample_docs.iter().map(crate::format::extract::DocMeta::from).collect(),
        requirements: validated_reqs.clone(),
        problems: Vec::new(),
        legacy_id: None,
    }, &crate::notes::NEVER).unwrap();
    let thesis = crate::format::planner::read_thesis(&thesis_path).unwrap();
    let sample_draft = crate::format::planner::parse_value(&json!({
        "summary": "示例计划",
        "style_map": [{ "from": "Normal (Web)", "to": "normal", "reason": "正文" }],
        "paragraph_rules": [{ "pattern": "^(图|表)\\s*\\d+(\\s|：)", "max_chars": 40, "style": "caption", "reason": "题注" }],
        "protect_sections": [],
        "layout": { "front_start": 0, "body_start": 0, "back_start": 0, "reason": "" },
        "skip_tables": [],
        "observations": []
    }), &thesis.outline, &Default::default()).unwrap();
    crate::format::store::save_plan(&state.paths.root, &crate::format::store::SavedPlan {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".into(),
        created_at: NOW.into(),
        spec_name: "示例规范".into(),
        thesis_path: thesis_path.display().to_string(),
        thesis_ref: Some("Projects/示例论文.docx".into()),
        spec_requirements: Some(validated_reqs),
        thesis_rel: Some("Projects/示例论文.docx".into()),
        thesis_name: thesis.name,
        thesis_sha256: thesis.sha256,
        draft: sample_draft,
    }, &crate::notes::NEVER).unwrap();
    for (id, claim) in [(FIRST, "分层抽样"), (SECOND, "简单抽样")] {
        fs::write(studio.notes().join(format!("{claim}.md")), format!(
            "---\nid: {id}\nclaim: {claim}\nconfidence: 高\ncreated: \"{NOW}\"\nedits: 1\n---\n## 结论\n抽样方法。\n## 依据\n试访记录。"
        )).unwrap();
    }
    fs::write(
        studio.chats("Claude").join("未整理对话样例.md"),
        "## 用户\n早期讨论。",
    )
    .unwrap();
    state
        .with_db(|c| {
            let id = crate::edit::item_create(c, "book", None)?;
            assert_eq!(id, 1);
            let docs = crate::edit::item_update(
                c,
                id,
                &serde_json::from_value(json!({
                    "fields": {"title": "抽样手册", "date": "2024", "language": "zh-CN"},
                    "creators": [{"role": "author", "literal": "林青"}]
                }))
                .unwrap(),
            )?;
            crate::search::update(c, &docs)?;
            // 看标注的样例：一份 PDF 上一条高亮、一条手绘，加一条条目笔记
            c.execute_batch(&format!(
                r##"INSERT INTO files (sha256, size, ext, created_at) VALUES ('5a', 1, 'pdf', '{NOW}');
                INSERT INTO attachments (id, uid, item_id, kind, sha256, status, title, content_type, created_at, updated_at) VALUES (1, 'att-1', 1, 'stored', '5a', 'ok', '抽样手册.pdf', 'application/pdf', '{NOW}', '{NOW}');
                INSERT INTO annotations (uid, attachment_id, kind, page_index, page_label, position, sort_key, text, comment, color, created_at, updated_at) VALUES
                  ('an-1', 1, 'highlight', 6, '3', '{{"pageIndex":6,"rects":[[1,1,2,2]]}}', '00006|000001|00010', '抽样框覆盖不全。', '和试访对得上', '#ffd400', '{NOW}', '{NOW}'),
                  ('an-2', 1, 'ink', 8, '5', '{{"pageIndex":8,"paths":[[1,1,2,2]]}}', '00008|000000|00010', NULL, NULL, '#ff6666', '{NOW}', '{NOW}');
                INSERT INTO notes (uid, item_id, title, html, created_at, updated_at) VALUES ('no-1', 1, '读后', '<h1>读后</h1><p>访员培训 &amp; 试访都要写进方法。</p>', '{NOW}', '{NOW}');"##
            )).map_err(crate::common::err)?;
            let material = store::material_add(
                c,
                &store::Material {
                    kind: "full".into(),
                    title: "抽样资料".into(),
                    ..Default::default()
                },
                NOW,
            )?;
            let blocks = [passages::Block {
                role: "body".into(),
                key: "1.1".into(),
                unit_key: "1".into(),
                unit_label: "第一章".into(),
                text: "试访用来检查抽样框覆盖。".into(),
                page: Some("3".into()),
                pdf_page: Some(7),
                ..Default::default()
            }];
            passages::write(c, material.id, &blocks)?;
            // 导图工具的样例：一张挂着这份材料的导图（3.2.0 第 8 期）
            let maps = studio.root.join("Maps/读书");
            fs::create_dir_all(&maps).unwrap();
            c.execute("UPDATE kb_materials SET item_id = ?1 WHERE id = ?2", [id, material.id]).map_err(crate::common::err)?;
            let key = &crate::graph::source_nodes(c)?[&material.id];
            fs::write(maps.join("content.json"), format!(
                r##"[{{"id":"sheet1","class":"sheet","title":"画布 1","rootTopic":{{"id":"root01","class":"topic","title":"国富论","structureClass":"org.xmind.ui.logic.right","children":{{"attached":[{{"id":"kid001","class":"topic","title":"分工","style":{{"id":"st1","properties":{{"fo:color":"#333333"}}}},"children":{{"attached":[{{"id":"kid002","class":"topic","title":"制针工场"}}]}}}},{{"id":"kid003","class":"topic","title":"市场"}}]}}}},"pith":{{"sources":["{key}"]}}}}]"##
            )).unwrap();
            studio_index::sync(
                c,
                &studio,
                &studio_index::TREES.map(str::to_string),
                false,
                false,
            )?;
            Ok(())
        })
        .unwrap();
}

/// engine-core 1.7.0 起顶层的 `file` 必须标进 `files`（要换真路径的本机文件）。Pith 工具的 `file` 是 Studio 文件夹里的
/// 文件名，不换路径、运行时也不看 `files`；核对清单时替它标上
fn checkable(specs: &[engine_core::tool::ToolSpec]) -> Vec<engine_core::tool::ToolSpec> {
    let mut specs = specs.to_vec();
    for spec in &mut specs {
        if spec.params["properties"]["file"]["type"] == "string" && !spec.files.iter().any(|f| f == "file") {
            spec.files.push("file".into());
            // 标了的要有例子用到
            if spec.examples.iter().all(|e| e.args.get("file").is_none()) {
                let mut example = spec.examples.last().unwrap().clone();
                example.args["file"] = json!("引言.md");
                spec.examples.push(example);
            }
        }
    }
    specs
}

#[test]
fn report_write_creates_updates_and_undoes_one_markdown() {
    let report_specs: Vec<_> = ["pith_report_write", "pith_report_typeset", "pith_report_readback", "pith_report_templates", "pith_report_check", "pith_report_bibtex", "pith_report_fork", "pith_report_round"]
        .into_iter()
        .map(|name| spec(name).unwrap().clone())
        .collect();
    let names: Vec<_> = report_specs.iter().map(|s| s.name.as_str()).collect();
    engine_core::tool::check_all(&checkable(&report_specs), &names).unwrap();
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, state) = fixture("pith-report-write", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    let folder = "Reports/抽样";
    let path = studio.root.join("Reports/抽样/大纲.md");
    let mut rev = String::new();
    for markdown in ["# 初稿", "# 改稿", "# 改稿"] {
        let out = call("pith_report_write", &json!({
            "folder": folder, "file": "大纲.md", "markdown": markdown, "rev": rev, "model": "GPT-6.2-SOL"
        }), &ctx).unwrap();
        rev = out.data["rev"].as_str().unwrap().into();
        assert_eq!(call("pith_read", &json!({"target": "Reports/抽样/大纲.md"}), &ctx).unwrap().data["rev"], rev);
        assert_eq!(out.data["path"], "Reports/抽样/大纲.md");
        assert_eq!(fs::read_to_string(&path).unwrap(), markdown);
    }
    let logs = notes::log_list(&studio, 10).unwrap();
    assert_eq!(logs.len(), 2);
    assert_eq!(logs[0].entry.action, "update");
    assert_eq!(logs[1].entry.action, "create");
    for row in &logs {
        assert_eq!(row.entry.kind, "report");
        assert_eq!(row.entry.model, "gpt-6.2-sol");
        assert_eq!(row.entry.path, "Reports/抽样/大纲.md");
        assert!(row.can_undo);
        assert_eq!(row.entry.hashes.len(), 1);
    }
    notes::log_undo(&state.paths.root, &studio, &logs[0].entry.id).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "# 初稿");
    notes::log_undo(&state.paths.root, &studio, &logs[1].entry.id).unwrap();
    assert!(!path.exists());

    let outside = tmp.join("外边.md");
    fs::write(&outside, "原样").unwrap();
    std::os::unix::fs::symlink(&outside, &path).unwrap();
    std::os::unix::fs::symlink(&*tmp, studio.root.join("Reports/外边")).unwrap();
    for (folder, file) in [
        ("Reports/抽样", "大纲.md"), ("Reports/外边", "外边.md"),
        ("Reports/../外边", "大纲.md"), ("Projects/抽样", "大纲.md"), ("抽样", "大纲.md"),
        ("Reports/抽样", ".pith/record.md"), ("Reports/抽样", "images/图.md"),
        ("Reports/抽样", "../外边.md"), ("Reports/抽样", "章.docx"), ("Reports/抽样", " .md"),
    ] {
        let error = call("pith_report_write", &json!({
            "folder": folder, "file": file, "markdown": "不该写", "model": MODEL
        }), &ctx).unwrap_err();
        assert_eq!(error.kind, "invalid_args", "{folder}/{file}");
    }
    assert_eq!(fs::read_to_string(outside).unwrap(), "原样");
}

#[test]
fn report_typeset_returns_new_file_or_all_problems() {
    let (_dir, state) = fixture("pith-report-typeset", Mode::Off);
    let dir = crate::reports::tests::example_report(&state.studio());
    let args = json!({"folder":"Reports/抽样报告", "template":"测试模板"});
    let ctx = context(&state);
    let out = call("pith_report_typeset", &args, &ctx).unwrap();
    assert_eq!(out.data["path"], "Reports/抽样报告/抽样报告-v1.docx");
    assert_eq!(out.data["version"], 1);
    assert!(state.studio().root.join(out.data["path"].as_str().unwrap()).is_file());

    fs::write(dir.join("01.md"), "## 开头\n\n[@nope]").unwrap();
    let error = call("pith_report_typeset", &args, &ctx).unwrap_err();
    assert_eq!(error.kind, "report_problems");
    let details = error.details.unwrap();
    let issues = details["problems"].as_array().unwrap();
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0]["file"], "01.md");
    assert_eq!(issues[0]["line"], 1);
    assert_eq!(issues[0]["kind"], "heading");
    assert_eq!(issues[1]["kind"], "cite");
    assert!(!dir.join("抽样报告-v2.docx").exists());
}

#[test]
fn report_check_reads_registered_projects_only_on_this_mac() {
    let check_spec = spec("pith_report_check").unwrap();
    engine_core::tool::check_all(std::slice::from_ref(check_spec), &["pith_report_check"]).unwrap();
    // 单件预算（工具规范）：按需加载的不过 1000 token
    for spec in [check_spec, spec("pith_report_typeset").unwrap(), spec("pith_report_fork").unwrap(), spec("pith_report_round").unwrap()] {
        let shown = spec.render(engine_core::tool::Detail::Full);
        let weight = engine_core::tool::estimate(&json!({"name": shown.name, "description": shown.description, "parameters": shown.params}).to_string());
        let most = if spec.name == "pith_report_round" { 500 } else { 1000 };
        assert!(weight <= most, "{} 单件超预算：{weight}", spec.name);
    }
    let mut result = check_spec.clone();
    result.params = check_spec.result_schema.clone();
    assert!(!access::writes(check_spec));

    let (home, state) = fixture("pith-report-check", Mode::Off);
    let dir = crate::reports::tests::example_report(&state.studio());
    let project = home.canonicalize().unwrap().join("study");
    fs::create_dir_all(project.join("outputs")).unwrap();
    let data = project.join("outputs/metrics.json");
    fs::write(&data, r#"{"schema": 1, "metrics": {"jobs.rate": {"value": 0.0534, "decimals": 1, "format": "percent", "label": "失业率"}}}"#).unwrap();
    fs::write(dir.join("大纲.md"), format!("---\n数据: {}\n---\n- [一](01.md)\n", data.display())).unwrap();
    fs::write(dir.join("01.md"), "# 抽样\n\n失业率为 {{m:jobs.rate}}。\n\n去年的失业率为 7.9%。\n\n失业率为 6.4%。").unwrap();
    let args = json!({"folder": "抽样报告"});
    let local = context(&state);
    // 没登记的外部文件夹
    let out = call("pith_report_check", &args, &local).unwrap();
    assert_eq!((&out.data["total"], &out.data["findings"][0]["kind"]), (&json!(1), &json!("data")), "{}", out.text);
    let add = |c: &mut rusqlite::Connection| crate::project::store::insert(c, &crate::project::store::New {
        name: "研究".into(), slug: "study".into(), root: project.to_string_lossy().into_owned(), ..Default::default()
    }, NOW);
    state.with_db(add).unwrap();
    let out = call("pith_report_check", &args, &local).unwrap();
    assert_eq!(out.data["counts"], json!({"miscopied": 1}), "{}", out.text);
    assert_eq!(out.data["findings"][0]["expect"], "5.3%");
    assert!(out.text.contains("[抄错] 01.md:7："), "{}", out.text);
    result.prepare_args(&out.data).unwrap();
    let typeset = json!({"folder": "抽样报告", "template": "测试模板"});
    // 云端只认 Studio 里的
    let cloud = Ctx::outside(&state, Client::new("Claude-AI"), Origin::Cloud);
    let out = call("pith_report_check", &args, &cloud).unwrap();
    assert!(out.data["findings"][0]["message"].as_str().unwrap().contains("云端"), "{}", out.text);
    assert_eq!(call("pith_report_typeset", &typeset, &cloud).unwrap_err().kind, "report_problems");
    // 本机照样排出来，提醒写进给模型看的字
    let out = call("pith_report_typeset", &typeset, &local).unwrap();
    assert!(out.text.contains("有 1 处要核对") && out.text.contains("01.md:7："), "{}", out.text);
    assert_eq!(out.data["notices"].as_array().unwrap().len(), 2);
}

#[test]
fn report_round_tool_opens_one_and_check_reads_it() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-report-round", Mode::Off);
    crate::reports::tests::example_report(&state.studio());
    let ctx = context(&state);
    let sub = "Reports/抽样报告-submission";
    call("pith_report_fork", &json!({"folder": "抽样报告"}), &ctx).unwrap();
    let args = json!({"folder": sub, "platform": "cnki", "date": "2026-05-13"});
    assert_eq!(call("pith_report_round", &args, &ctx).unwrap_err().kind, "rejected");
    call("pith_report_typeset", &json!({"folder": sub, "template": "测试模板"}), &ctx).unwrap();
    let out = call("pith_report_round", &args, &ctx).unwrap();
    let fits = |name: &str, data: &serde_json::Value| {
        let mut result = spec(name).unwrap().clone();
        result.params = result.result_schema.clone();
        result.prepare_args(data).unwrap();
    };
    fits("pith_report_round", &out.data);
    let path = format!("{sub}/rounds/2026-05-13-cnki-1");
    assert_eq!((&out.data["path"], &out.data["chapters"]), (&json!(path), &json!(1)));
    assert!(out.text.contains(&path) && out.text.contains("locate"), "{}", out.text);
    assert_eq!(call("pith_report_round", &args, &ctx).unwrap_err().kind, "rejected");

    let folder = state.studio().root.join(&path);
    let info: serde_json::Value = serde_json::from_slice(&fs::read(folder.join("round.json")).unwrap()).unwrap();
    let marked = json!({"schema": 1, "round": info["name"], "platform": "cnki", "chapters": {"01.md": info["chapters"][0]["sha256"]}, "marks": [{"file": "01.md", "line": 1, "end_line": 1}]});
    fs::write(folder.join("marked.json"), marked.to_string()).unwrap();
    fs::write(state.studio().root.join(sub).join("01.md"), "# 抽样\n\n试访的记录。").unwrap();
    let out = call("pith_report_check", &json!({"folder": sub}), &ctx).unwrap();
    fits("pith_report_check", &out.data);
    assert_eq!(out.data["rounds"], json!({
        "path": "rounds/2026-05-13-cnki-1", "version": 1, "marked": 1, "status": "issues",
        "reports": [{"path": "rounds/2026-05-13-cnki-1", "platform": "cnki", "version": 1, "marked": 1, "stale": 0}],
    }));
    assert_eq!(out.data["counts"], json!({"unmarked": 1}), "{}", out.text);

    // 手改过、读回了，写进来的章节有问题：照声明的错误说，带上哪里不对
    let word = state.studio().root.join(sub).join("抽样报告-submission-v1.docx");
    let doc = engine_word::Document::open(&fs::read(&word).unwrap()).unwrap();
    let para = doc.read(&engine_word::read::ReadOptions::ALL).unwrap().paras.into_iter().rfind(|p| !p.plain.is_empty()).unwrap();
    let changed = engine_word::edit::apply(&doc, &[engine_word::edit::Edit {
        place: engine_word::edit::In::Body, note: None, id: None, section: None, kind: None,
        para: para.para, starts_with: para.plain.chars().take(2).collect(), text: "站主改过的一段。".into(),
    }]).unwrap().bytes;
    fs::write(&word, changed).unwrap();
    call("pith_report_readback", &json!({"folder": sub}), &ctx).unwrap();
    fs::write(state.studio().root.join(sub).join("01.md"), "# 抽样\n\n站主改过的一段 [@没有]。").unwrap();
    let error = call("pith_report_round", &json!({"folder": sub, "platform": "fanyu", "edited": true}), &ctx).unwrap_err();
    assert_eq!((error.kind.as_str(), error.retry), ("report_problems", true));
    assert!(!error.details.unwrap()["problems"].as_array().unwrap().is_empty());
}

#[test]
fn report_readback_tool_handles_edited_locked_and_continuation() {
    let (_dir, state) = fixture("pith-report-readback", Mode::Off);
    let dir = crate::reports::tests::example_report(&state.studio());
    fs::write(dir.join("01.md"), "# 抽样\n\n第一段原话。\n\n第二段原话。").unwrap();
    let ctx = context(&state);

    let out = call("pith_report_typeset", &json!({"folder":"Reports/抽样报告", "template":"测试模板"}), &ctx).unwrap();
    let v1_path = state.studio().root.join(out.data["path"].as_str().unwrap());

    // 放锁文件：排版返回 locked，读回照常读
    let lock = dir.join("~$报告-v1.docx");
    fs::write(&lock, b"lock").unwrap();
    let locked = call("pith_report_typeset", &json!({"folder":"抽样报告", "template":"测试模板"}), &ctx).unwrap_err();
    assert_eq!(locked.kind, "locked");
    assert_eq!(locked.message, "先在 Word 里保存并关掉 v1。");
    let rb_locked = call("pith_report_readback", &json!({"folder":"抽样报告"}), &ctx).unwrap();
    assert_eq!(rb_locked.data["same_content"], true);
    fs::remove_file(&lock).unwrap();

    // 站主改两段字
    let bytes = fs::read(&v1_path).unwrap();
    let doc = engine_word::Document::open(&bytes).unwrap();
    let reading = doc.read(&engine_word::read::ReadOptions::ALL).unwrap();
    let p1 = reading.paras.iter().find(|p| p.plain == "第一段原话。").unwrap().para;
    let p2 = reading.paras.iter().find(|p| p.plain == "第二段原话。").unwrap().para;
    let edited = engine_word::edit::apply(&doc, &[
        engine_word::edit::Edit {
            place: engine_word::edit::In::Body, note: None, id: None, section: None, kind: None,
            para: p1, starts_with: "第一段".into(), text: "第一段新话。".into(),
        },
        engine_word::edit::Edit {
            place: engine_word::edit::In::Body, note: None, id: None, section: None, kind: None,
            para: p2, starts_with: "第二段".into(), text: "第二段新话。".into(),
        },
    ]).unwrap().bytes;
    fs::write(&v1_path, &edited).unwrap();

    // 排版退回 edited
    let err = call("pith_report_typeset", &json!({"folder":"抽样报告", "template":"测试模板"}), &ctx).unwrap_err();
    assert_eq!(err.kind, "edited");
    assert_eq!(err.message, "v1 站主改过，先读回。");
    assert!(err.hint.contains("pith_report_readback"));

    // 读回 + limit/after 续取
    let page1 = call("pith_report_readback", &json!({"folder":"抽样报告", "limit": 1}), &ctx).unwrap();
    assert_eq!(page1.data["same_content"], false);
    assert_eq!(page1.data["truncated"], true);
    assert_eq!(page1.data["text"].as_array().unwrap().len(), 1);
    assert_eq!(page1.data["text"][0]["chapter"], "01.md");
    let blocked = call("pith_report_typeset", &json!({"folder":"抽样报告", "template":"测试模板"}), &ctx).unwrap_err();
    assert_eq!(blocked.kind, "edited");

    let next = page1.data["next"][0].clone();
    assert_eq!(next["files"].as_str().unwrap().len(), 16);
    let changed = engine_word::edit::apply(&engine_word::Document::open(&edited).unwrap(), &[
        engine_word::edit::Edit {
            place: engine_word::edit::In::Body, note: None, id: None, section: None, kind: None,
            para: p2, starts_with: "第二段".into(), text: "第二段更新的话。".into(),
        },
    ]).unwrap().bytes;
    fs::write(&v1_path, &changed).unwrap();
    let stale = call("pith_report_readback", &json!({"folder":"抽样报告", "after": next}), &ctx).unwrap_err();
    assert!(stale.message.contains("从头读回"));
    fs::write(&v1_path, &edited).unwrap();
    let page2 = call("pith_report_readback", &json!({"folder":"抽样报告", "limit": 1, "after": next}), &ctx).unwrap();
    assert_eq!(page2.data["truncated"], false);
    assert_eq!(page2.data["text"].as_array().unwrap().len(), 1);
    assert_eq!(page2.data["text"][0]["chapter"], "01.md");

    // 读回后再次排版放行，出 v2
    let v2 = call("pith_report_typeset", &json!({"folder":"抽样报告", "template":"测试模板"}), &ctx).unwrap();
    assert_eq!(v2.data["version"], 2);
}

#[test]
fn report_write_says_when_the_word_falls_behind_and_check_finds_citations() {
    let (_dir, state) = fixture("pith-report-word", Mode::Off);
    let dir = crate::reports::tests::example_report(&state.studio());
    let ctx = context(&state);
    let write = |markdown: &str, rev: Option<&str>| {
        let mut args = json!({"folder": "Reports/抽样报告", "file": "01.md", "markdown": markdown, "model": "gpt-6.2-sol"});
        if let Some(rev) = rev {
            args["rev"] = json!(rev);
        }
        call("pith_report_write", &args, &ctx).unwrap()
    };
    let rev = crate::notes::form::rev(&fs::read_to_string(dir.join("01.md")).unwrap());
    // 没排过不用说
    let out = write("# 抽样\n\n第二稿。\n", Some(&rev));
    assert!(out.data["word"]["state"] == "none" && !out.text.contains("Word"), "{}", out.text);
    call("pith_report_typeset", &json!({"folder": "抽样报告", "template": "测试模板"}), &ctx).unwrap();
    let out = write("# 抽样\n\n第三稿 [@a]，访谈 37 人。\n", out.data["rev"].as_str());
    assert!(out.data["word"]["state"] == "behind" && out.text.contains("最新的 Word v1 落后于现在的稿子：改了 01.md。"), "{}", out.text);

    let valid = |name: &str, data: &serde_json::Value| {
        let mut result = spec(name).unwrap().clone();
        result.params = result.result_schema.clone();
        result.prepare_args(data).unwrap();
    };
    valid("pith_report_write", &out.data);
    let cites = call("pith_report_check", &json!({"folder": "抽样报告", "scope": "cites"}), &ctx).unwrap();
    assert!(cites.data["counts"]["missing"] == 1 && cites.data["word"]["state"] == "behind", "{}", cites.text);
    valid("pith_report_check", &cites.data);
    let numbers = call("pith_report_check", &json!({"folder": "抽样报告"}), &ctx).unwrap();
    assert!(numbers.data["scope"] == "numbers" && numbers.data["numbers"]["status"] == "unchecked", "{}", numbers.text);
    valid("pith_report_check", &numbers.data);
    fs::write(dir.join("参考文献.md"), "[@a] 著录甲\n").unwrap();
    let typeset = call("pith_report_typeset", &json!({"folder": "抽样报告", "template": "测试模板"}), &ctx).unwrap();
    assert!(typeset.text.contains("数字没核：") && typeset.data["numbers"]["total"] == 1 && !typeset.text.contains("列在下面"), "{}", typeset.text);
    valid("pith_report_typeset", &typeset.data);
    let read = call("pith_report_readback", &json!({"folder": "抽样报告"}), &ctx).unwrap();
    assert!(read.text.starts_with("读回的 v2 就是现在的 Markdown 排的。"), "{}", read.text);

    // 正文一个数都没有，验收却对不上：照样先说
    fs::write(dir.join("metrics.json"), r#"{"schema": 1, "metrics": {}}"#).unwrap();
    fs::write(dir.join("大纲.md"), format!("---\n数据: Reports/抽样报告/metrics.json\n验收: {}\n---\n- [一](01.md)\n", "a".repeat(64))).unwrap();
    fs::write(dir.join("01.md"), "# 抽样\n\n第四稿。\n").unwrap();
    let typeset = call("pith_report_typeset", &json!({"folder": "抽样报告", "template": "测试模板"}), &ctx).unwrap();
    assert!(typeset.data["numbers"]["total"] == 0 && typeset.text.contains("\n数字有要看的，列在下面。正文里没有要核的数。\n- 数据 "), "{}", typeset.text);
}

#[test]
fn report_templates_tools_list_derive_and_reject_native_skill_writes() {
    let (_dir, state) = fixture("pith-report-templates", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    let listed = call("pith_report_templates", &json!({}), &ctx).unwrap();
    let native = pith_word::report::templates::NATIVE[0].2;
    assert!(listed.text.contains(&format!("| 毕业论文 | 原生 | {native} |")), "{}", listed.text);
    assert_eq!(listed.data["templates"].as_array().unwrap().len(), 3);
    assert!(listed.text.contains("| 英文报告 | 原生 | 1 |"), "{}", listed.text);
    let survey = call("pith_skills", &json!({"name": "pith-survey"}), &ctx).unwrap();
    assert!(survey.data["content"].as_str().unwrap().contains("## 英文报告"));
    assert!(survey.data["files"].as_array().unwrap().contains(&json!("英文报告.dotx")));
    let source = studio.projects().join("论文.dotx");
    fs::copy(studio.skills().join("pith-thesis/毕业论文.dotx"), &source).unwrap();
    let out = call("pith_report_templates", &json!({
        "action": "derive", "base": "毕业论文", "name": "毕业论文-示例", "source": "Projects/论文.dotx"
    }), &ctx).unwrap();
    assert_eq!(out.data["path"], "Skills/pith-thesis/毕业论文-示例.dotx");
    assert!(studio.root.join(out.data["path"].as_str().unwrap()).is_file());

    for native_skill in ["pith-thesis", "pith-survey"] {
        let body = format!("---\nname: {native_skill}\n---\n改过的正文。");
        let error = call("pith_save_skill", &json!({"name": native_skill, "body": body}), &ctx).unwrap_err();
        assert_eq!(error.kind, "rejected");
        assert_eq!(error.message, "原生模板的技能改不了。");
        assert_eq!(crate::chat::handbook::save_user(&state.paths.root, &studio, native_skill, &body, None).unwrap_err(), error.message);
        assert_eq!(crate::chat::handbook::set_icon(&state.paths.root, &studio, native_skill, "book").unwrap_err(), error.message);
        assert_eq!(crate::chat::handbook::delete_user(&state, native_skill).unwrap_err(), error.message);
    }
}

#[test]
fn specs_and_examples() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let implemented: Vec<_> = IMPLEMENTED.iter().map(|entry| entry.0).collect();
    engine_core::tool::check_all(&checkable(manifest()), &implemented).unwrap();
    assert_eq!(spec("pith_skills").unwrap().title, "读技能");
    for example in &spec("pith_read_source").unwrap().examples {
        if let Some(passage) = example.args.get("passage") {
            assert!(passage.as_str().is_some_and(|id| id.starts_with('P')));
        }
    }
    let (_dir, state) = fixture("pith-tools-examples", Mode::Off);
    example_data(&state);
    online(&state);
    let ctx = context(&state);
    let studio = state.studio();

    // 每个工具都从同一套样例文件起步，避免合并示例影响其他工具。
    for spec in manifest() {
        let mut output = spec.clone();
        output.params = output.result_schema.clone();
        let before = notes::log_list(&studio, 200).unwrap().len();
        for example in &spec.examples {
            let mut args = example.args.clone();
            if args["rev"] == "<从 pith_map_read 复制的 rev>" {
                let map = call("pith_map_read", &json!({"map": args["map"]}), &ctx).unwrap();
                args["rev"] = map.data["rev"].clone();
            }
            example_revs(&state, &mut args);
            let result = call(&spec.name, &args, &ctx);
            if let Some(kind) = &example.expect.error {
                let error = result.unwrap_err();
                assert_eq!(&error.kind, kind, "{}", spec.name);
                assert!(
                    spec.errors
                        .iter()
                        .any(|declared| declared.kind == error.kind)
                );
            } else {
                let out = result.unwrap_or_else(|e| panic!("{}: {e:?}", spec.name));
                if let Some(needle) = &example.expect.contains {
                    assert!(out.text.contains(needle), "{}: {}", spec.name, out.text);
                }
                for (k, v) in example.expect.data.iter().flatten() {
                    assert_eq!(&out.data[k], v, "{}", spec.name);
                }
                output.prepare_args(&out.data).unwrap();
            }
        }
        let added = notes::log_list(&studio, 200).unwrap().len() - before;
        // 排版留着：后面读回的例子要读这一版
        for row in notes::log_list(&studio, added).unwrap().into_iter().filter(|row| row.entry.action != "typeset") {
            assert!(row.can_undo);
            notes::log_undo(&state.paths.root, &studio, &row.entry.id).unwrap();
        }
    }

    let stale = call("pith_map_edit", &json!({
        "map": "读书",
        "rev": "旧稿",
        "markdown": "# 国富论"
    }), &ctx).unwrap_err();
    assert_eq!(stale.kind, "stale");
    assert_eq!(stale.message, "导图在你读了以后改过，先重新读。");
    let state_doc = crate::maps::create(
        &state.paths.root,
        &studio,
        "没有原文",
        r#"[{"id":"sheet","rootTopic":{"id":"root","title":"空"}}]"#,
    ).unwrap();
    let search = call("pith_map_search", &json!({"map":state_doc.name,"q":"抽样"}), &ctx).unwrap();
    assert_eq!(search.data, json!({"hits":[],"reason":"这张导图没挂原文。"}));

    let numeric = call("pith_read_source", &json!({"passage": 1}), &ctx).unwrap();
    assert!(numeric.text.contains("1.1 · 第 3 页 · 物理第 7 页"));
    // 空着搜列材料：清单也在结构化数据里（有的客户端只给模型看这一份）
    let list = call("pith_search", &json!({"q":""}), &ctx).unwrap();
    assert!(!list.text.is_empty());
    assert_eq!(list.data["note"], json!(list.text));
    let hits = call("pith_search", &json!({"q":"抽样","limit":2}), &ctx).unwrap();
    assert_eq!(hits.data["hits"][0]["kind"], "note");
    assert_eq!(hits.data["hits"][1]["via"], "keyword");
}

#[test]
fn read_source_keeps_focus_and_resumes_at_next_passage() {
    let (_dir, state) = fixture("pith-read-continuation", Mode::Off);
    let (material, ids) = state.with_db(|c| {
        let material = store::material_add(c, &store::Material {
            kind: "full".into(), title: "长章".into(), ..Default::default()
        }, NOW)?.id;
        let blocks = ["长".repeat(read::CHAPTER_BUDGET + 100), "目标段。".into(), "最后一段。".into()]
            .map(|text| passages::Block {
                role: "body".into(), unit_key: "1".into(), unit_label: "第一章".into(),
                text, ..Default::default()
            });
        passages::write(c, material, &blocks)?;
        let ids: Vec<_> = passages::all(c, material)?.iter().map(|p| format!("P{}", p.id)).collect();
        Ok((material, ids))
    }).unwrap();
    let ctx = context(&state);
    let read = |args| call("pith_read_source", &args, &ctx).unwrap();
    let uid: String = state.with_db(|c| c.query_row("SELECT uid FROM kb_materials WHERE id=?1", [material], |r| r.get(0)).map_err(crate::common::err)).unwrap();
    let page = call("pith_read", &json!({"target": format!("source:{uid}"), "limit": 1}), &ctx).unwrap();
    assert_eq!(page.data["next_offset"], 1);
    assert_eq!(page.data["next_passage"], ids[1]);
    let focused = read(json!({"passage": ids[1]}));
    assert!(focused.text.contains(&format!("[{}]", ids[1])));
    assert!(!focused.text.contains(&format!("[{}]", ids[0])));

    let first = read(json!({"material": material, "chapter": "第一章"}));
    assert!(first.text.contains(&format!("[{}]", ids[0])));
    assert!(!first.text.contains(&format!("[{}]", ids[1])));
    assert_eq!(first.data["next_passage"], ids[1]);
    assert!(first.text.contains("next_passage") && first.text.contains("chapter"));
    let mut spec = spec("pith_read_source").unwrap().clone();
    spec.params = spec.result_schema.clone();
    spec.prepare_args(&first.data).unwrap();

    let rest = read(json!({"passage": first.data["next_passage"], "scope": "chapter"}));
    assert!(!rest.text.contains(&format!("[{}]", ids[0])));
    assert!(rest.text.contains(&format!("[{}]", ids[1])));
    assert!(rest.text.contains(&format!("[{}]", ids[2])));
    assert!(rest.data.get("next_passage").is_none());
}

#[test]
fn similar_with_local_vectors_and_keyword_fallback() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    for (name, mode) in [
        ("pith-tools-sim-mock", Mode::Mock),
        ("pith-tools-sim-off", Mode::Off),
    ] {
        let (_dir, state) = fixture(name, mode);
        let ctx = context(&state);
        let save = |claim| {
            call(
                "pith_save_note",
                &json!({ "markdown": draft(claim, "抽样调查记录。"), "model": MODEL }),
                &ctx,
            )
            .unwrap()
        };
        let claim = "青年失业率统计口径变更";
        let first = save(claim);
        let second = save("青年失业率统计口径变更。");
        assert_eq!(
            second.data["similar"][0],
            json!({"id": first.data["id"], "claim": claim})
        );
        assert!(second.text.contains("已有相似笔记"));
        assert!(second.text.contains("pith_merge_notes"));
        let vectors: i64 = state
            .with_db(|c| {
                c.query_row("SELECT COUNT(*) FROM search.studio_vecs", [], |r| r.get(0))
                    .map_err(crate::common::err)
            })
            .unwrap();
        assert_eq!(vectors, if matches!(mode, Mode::Mock) { 2 } else { 0 });
    }
}

/// 没有编号的笔记当相似笔记时交回路径，列表里照样带它的那一句
#[test]
fn similar_notes_without_ids_keep_their_claims() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-tools-sim-idless", Mode::Off);
    let studio = state.studio();
    fs::create_dir_all(studio.notes()).unwrap();
    let claim = "人口普查的抽样误差估计";
    fs::write(studio.notes().join("外面放的.md"), format!("---\nclaim: {claim}\n---\n## 结论\n按地区分层。\n")).unwrap();
    let c = studio_index::open(&state.paths.root).unwrap();
    studio_index::sync(&c, &studio, &studio_index::TREES.map(str::to_string), false, true).unwrap();
    let saved = call("pith_save_note", &json!({ "markdown": draft(claim, "按地区分层。"), "model": MODEL }), &context(&state)).unwrap();
    assert_eq!(saved.data["similar"][0], json!({ "id": "Notes/外面放的.md", "claim": claim }), "{}", saved.text);
    assert!(saved.text.contains(&format!("Notes/外面放的.md · {claim}")));
}

#[test]
fn writes_log_once_and_undo_restores_bytes() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-tools-undo", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    let logs = || notes::log_list(&studio, 100).unwrap();
    let check = |ctx: &Ctx<'_>, tool, args, kind, action| {
        let before = tracked(&studio);
        let count = logs().len();
        let out = call(tool, &args, ctx).unwrap();
        let rows = logs();
        assert_eq!(rows.len(), count + 1, "{tool}");
        let row = &rows[0];
        assert_eq!((&*row.entry.kind, &*row.entry.action), (kind, action));
        assert!(row.can_undo, "{row:?}");
        assert_ne!(tracked(&studio), before);
        notes::log_undo(&state.paths.root, &studio, &row.entry.id).unwrap();
        assert_eq!(tracked(&studio), before, "{tool}");
        assert!(logs()[1].undone, "{tool}");
        out
    };

    let keep_args = json!({"markdown": draft("分层抽样", "用分层。"),"model": MODEL});
    check(&ctx, "pith_save_note", keep_args.clone(), "note", "save");
    let save = |args| call("pith_save_note", &args, &ctx).unwrap();
    let keep = save(keep_args).data;
    let drop = save(json!({"markdown":draft("简单抽样", "不用分层。"),"model":MODEL})).data;
    let keep_id = keep["id"].as_str().unwrap();
    let drop_id = drop["id"].as_str().unwrap();
    let linked = studio.notes().join("另一个记录.md");
    fs::write(&linked, format!("---\nclaim: 另一个记录\nsupersedes: {drop_id}\n---\n链接 [[简单抽样|原说法]] [[{drop_id}]] [[分层抽样]] [[Notes/简单抽样#结论]] [[Notes/简单抽样.md|全名]] [[{drop_id}#依据]]\n")).unwrap();

    check(
        &ctx,
        "pith_save_note",
        json!({"id":keep_id,"rev":keep["rev"],"markdown":draft("分层覆盖", "补充结论。"),"model":MODEL}),
        "note",
        "update",
    );
    let merged = check(
        &ctx,
        "pith_merge_notes",
        json!({"keep":keep_id,"keep_rev":keep["rev"],"drop":drop_id,"drop_rev":drop["rev"],"markdown":draft("合并抽样", "更新结论。"),"model":MODEL}),
        "note",
        "merge",
    );
    assert_eq!(merged.data["changed"], json!(["Notes/另一个记录.md"]));
    let supersede = json!({"new":keep_id,"old":drop_id,"rev":keep["rev"]});
    check(
        &ctx,
        "pith_supersede",
        supersede.clone(),
        "note",
        "supersede",
    );

    let before = tracked(&studio);
    call("pith_supersede", &supersede, &ctx).unwrap();
    let after = tracked(&studio);
    let keep_path = keep["path"].as_str().unwrap();
    let drop_path = drop["path"].as_str().unwrap();
    assert_eq!(before[drop_path], after[drop_path]);
    let (head, body) =
        notes::markdown::split_head(std::str::from_utf8(&after[keep_path]).unwrap()).unwrap();
    let yaml = notes::markdown::yaml(head).unwrap();
    assert_eq!(yaml["supersedes"].as_str(), Some(drop_id));
    assert_eq!(yaml["edits"].as_i64(), Some(2));
    assert_eq!(
        notes::markdown::split_head(std::str::from_utf8(&before[keep_path]).unwrap())
            .unwrap()
            .1,
        body
    );

    call("pith_merge_notes", &json!({"keep":keep_id,"keep_rev":rev_of(&state, keep_id),"drop":drop_id,"drop_rev":drop["rev"],"markdown":draft("合并抽样", "更新结论。"),"model":MODEL}), &ctx).unwrap();
    let rewritten = fs::read_to_string(linked).unwrap();
    let (head, _) = notes::markdown::split_head(&rewritten).unwrap();
    assert_eq!(
        notes::markdown::yaml(head).unwrap()["supersedes"].as_str(),
        Some(keep_id)
    );
    assert!(rewritten.contains(&format!(
        "[[合并抽样|原说法]] [[{keep_id}]] [[合并抽样]] [[Notes/合并抽样#结论]] [[Notes/合并抽样.md|全名]] [[{keep_id}#依据]]"
    )));
    assert!(!studio.root.join(drop_path).exists());
    assert!(crate::studio_watch::self_write(&studio, drop_path, None));

    let skill = json!({"name":"sampling-skill", "body":"---\nname: sampling-skill\n---\n先试访。"});
    check(&ctx, "pith_save_skill", skill.clone(), "skill", "save");
    let saved = call("pith_save_skill", &skill, &ctx).unwrap();
    assert_eq!(call("pith_skills", &json!({"name":"sampling-skill"}), &ctx).unwrap().data["rev"], saved.data["rev"]);
    let again = json!({"name":"sampling-skill", "body":"---\nname: sampling-skill\n---\n再记误差。"});
    let refused = call("pith_save_skill", &again, &ctx).unwrap_err();
    assert_eq!(refused.kind, "conflict");
    assert!(refused.message.contains(saved.data["rev"].as_str().unwrap()), "{}", refused.message);
    check(
        &ctx,
        "pith_save_skill",
        json!({"name":"sampling-skill", "rev":saved.data["rev"], "body":"---\nname: sampling-skill\n---\n再记误差。"}),
        "skill",
        "update",
    );
    // `check` 撤回了，这里真存一次
    let mut with_rev = again.clone();
    with_rev["rev"] = saved.data["rev"].clone();
    call("pith_save_skill", &with_rev, &ctx).unwrap();
    let stale = json!({"name":"sampling-skill", "rev":saved.data["rev"], "body":"---\nname: sampling-skill\n---\n另一家写的。"});
    let refused = call("pith_save_skill", &stale, &ctx).unwrap_err();
    assert_eq!(refused.kind, "conflict");
    let changes = refused.details.unwrap()["changes"].to_string();
    assert!(changes.contains("再记误差。") && changes.contains("先试访。"), "{changes}");
    call("pith_save_skill", &again, &ctx).expect("同样内容再交认回");

    for client in [
        Client::new("Gemini Antigravity"),
        Client::new("another-app"),
    ] {
        let ctx = Ctx::outside(&state, client, Origin::Local);
        let args = json!({"title":"抽样对话","summary":"你好","model":MODEL});
        let out = check(&ctx, "pith_save_chat", args.clone(), "chat", "save");
        assert!(
            out.data["path"]
                .as_str()
                .unwrap()
                .starts_with(&format!("Chats/{}/", ctx.client.family.folder()))
        );
        let first = call("pith_save_chat", &args, &ctx).unwrap();
        let count = logs().len();
        let duplicate = call(
            "pith_save_chat",
            &json!({"title":"另一个标题","summary":"\n \t\n你好\n \n","model":MODEL}),
            &ctx,
        )
        .unwrap();
        assert_eq!(
            duplicate.data,
            json!({"id":first.data["id"],"path":first.data["path"],"duplicate":true,"updated":false,"warnings":[],"rev":first.data["rev"]})
        );
        assert_eq!(logs().len(), count);
        let second = call(
            "pith_save_chat",
            &json!({"title":"抽样对话","summary":"再见","model":MODEL}),
            &ctx,
        )
        .unwrap();
        let path = second.data["path"].as_str().unwrap();
        assert!(path.ends_with(" (2).md"));
        let markdown = fs::read_to_string(studio.root.join(path)).unwrap();
        let (head, _) = notes::markdown::split_head(&markdown).unwrap();
        let fields = notes::markdown::yaml(head).unwrap();
        assert_eq!(fields["title"].as_str(), Some("抽样对话"));
        assert_eq!(fields["client"].as_str(), Some(ctx.client.name.as_str()));
        let saved = fields["saved"].as_str().unwrap();
        assert!(path.contains(&saved[..10]));

        assert!(crate::studio_watch::self_write(
            &studio,
            path,
            Some(crate::kb::index::sig(&markdown))
        ));
        let found = call(
            "pith_search",
            &json!({"q":"再见","kinds":["chat"],"limit":30}),
            &ctx,
        )
        .unwrap();
        assert!(
            found.data["hits"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hit| hit["target"] == path)
        );
    }
}

/// 不是 UTF-8 的摘要比不准版本：不给能接着写的 rev，原字节不动
#[test]
fn a_chat_that_is_not_utf8_is_not_overwritten() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-chat-bytes", Mode::Off);
    let ctx = context(&state);
    let saved = call("pith_save_chat", &json!({ "title": "抽样", "summary": "问了抽样。", "model": MODEL }), &ctx).unwrap();
    let file = state.studio().abs(saved.data["path"].as_str().unwrap()).unwrap();
    let mut bytes = fs::read(&file).unwrap();
    bytes.extend(b"\xc4\xe3\n");
    fs::write(&file, &bytes).unwrap();
    let rev = notes::form::rev(&String::from_utf8_lossy(&bytes));
    let failed = call("pith_save_chat", &json!({ "id": saved.data["id"], "rev": rev, "title": "抽样", "summary": "又问了分层。", "model": MODEL }), &ctx).unwrap_err();
    assert_eq!(failed.kind, "rejected");
    assert!(failed.message.contains("UTF-8") && failed.details.is_none(), "{failed:?}");
    // 坏在头部、正文一样的，也不当存过的认回
    let mut bytes = fs::read(&file).unwrap();
    bytes.truncate(bytes.len() - 3);
    let at = bytes.windows(4).position(|w| w == b"\n---").unwrap();
    bytes.splice(at..at, *b"\nnote: \xc4\xe3");
    fs::write(&file, &bytes).unwrap();
    let failed = call("pith_save_chat", &json!({ "title": "抽样", "summary": "问了抽样。", "model": MODEL }), &ctx).unwrap_err();
    assert!(failed.kind == "rejected" && failed.message.contains("UTF-8"), "{failed:?}");
    assert_eq!(fs::read(&file).unwrap(), bytes);
}

#[test]
fn chat_summaries_use_global_ids_and_update_with_undo() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-chat-summaries", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    let day = crate::text::local_day(&crate::text::now_iso()).replace('-', "");
    let other = format!("c-{day}-0040");
    let pith_file = studio.chats("Pith").join("Pith.md");
    let pith_markdown = format!("---\nid: \"{other}\"\n---\nPith 全文");
    fs::write(&pith_file, &pith_markdown).unwrap();
    fs::write(
        studio.chats("Claude").join("旧文件.md"),
        "抽样问题 [P12]、[W3]、[P12]、[C2]。",
    )
    .unwrap();
    fs::write(
        studio.notes().join("原有笔记.md"),
        format!("---\nid: {FIRST}\n---\n记录。"),
    )
    .unwrap();
    let save = |args| call("pith_save_chat", &args, &ctx);
    let initial = save(json!({
        "title": "抽样/讨论", "summary": "\n抽样问题 [P12]、[W3]、[P12]、[C2]。\n \n",
        "model": "CLAUDE-OPUS-5-5", "started": "2026-12-13T09:10+08:00",
        "notes": [FIRST, SECOND], "link": "https://example.org/chats/1"
    }))
    .unwrap();
    let id = format!("c-{day}-0041");
    assert_eq!(initial.data["id"], id);
    assert_eq!(initial.data["updated"], false);
    assert_eq!(
        initial.data["warnings"],
        json!([format!("找不到笔记 {SECOND}，请核对编号。")])
    );
    assert!(initial.text.starts_with(&format!("已存对话 {id} · ")));
    let old = studio.abs(initial.data["path"].as_str().unwrap()).unwrap();
    assert!(
        old.file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with(" 抽样讨论.md")
    );
    let initial_text = fs::read_to_string(&old).unwrap();
    let (head, _) = notes::markdown::split_head(&initial_text).unwrap();
    let fields = notes::markdown::yaml(head).unwrap();
    let updated = fields["updated"].as_str().unwrap();
    assert_eq!(
        initial_text,
        format!(
            "---\nid: \"{id}\"\ntitle: \"抽样/讨论\"\nclient: \"claude-ai\"\nmodel: \"claude-opus-5-5\"\nstarted: \"2026-12-13T09:10+08:00\"\nsaved: \"{updated}\"\nupdated: \"{updated}\"\nsources: [\"P12\",\"W3\"]\nnotes: [\"{FIRST}\",\"{SECOND}\"]\nlink: \"https://example.org/chats/1\"\n---\n\n抽样问题 [P12]、[W3]、[P12]、[C2]。\n"
        )
    );

    let old_saved = "2000-01-02T10:02+08:00";
    let previous = initial_text.replace(
        &format!("saved: \"{updated}\""),
        &format!("saved: \"{old_saved}\""),
    );
    fs::write(&old, &previous).unwrap();
    let by_link = save(json!({
        "title": "新标题", "summary": "补充试访结果。", "model": "认不出的模型", "rev": notes::form::rev(&previous),
        "link": "https://example.org/chats/1"
    }))
    .unwrap();
    assert_eq!(
        by_link.data,
        json!({
            "id": id, "path": initial.data["path"],
            "duplicate": false, "updated": true, "warnings": [], "rev": rev_of(&state, &id)
        })
    );
    assert!(by_link.text.starts_with(&format!("已更新对话 {id} · ")));
    let text = fs::read_to_string(&old).unwrap();
    assert!(text.contains("title: \"新标题\"\n"));
    assert!(text.contains(&format!("saved: \"{old_saved}\"\nupdated: ")));
    assert!(text.contains("model: \"认不出的模型\"\n"));
    // 这次没给的 started 沿用旧的，写出的笔记新旧合在一起
    assert!(text.contains(&format!("sources: []\nnotes: [\"{FIRST}\",\"{SECOND}\"]\nlink: ")), "{text}");
    assert!(text.contains("started: \"2026-12-13T09:10+08:00\"\n"));
    let log = notes::log_list(&studio, 1).unwrap().pop().unwrap();
    assert_eq!(
        (&*log.entry.kind, &*log.entry.action, &*log.entry.model),
        ("chat", "update", "认不出的模型")
    );
    notes::log_undo(&state.paths.root, &studio, &log.entry.id).unwrap();
    assert_eq!(fs::read_to_string(&old).unwrap(), previous);

    let update = json!({
        "id": id, "title": "按编号改标题", "summary": "改按编号更新。", "model": MODEL, "rev": notes::form::rev(&previous),
        "link": "https://example.org/chats/2"
    });
    let by_id = save(update.clone()).unwrap();
    assert_eq!(by_id.data["path"], initial.data["path"]);
    assert_eq!(by_id.data["updated"], true);
    assert!(fs::read_to_string(&old).unwrap().contains("title: \"按编号改标题\"\n"));
    assert_eq!(save(update).unwrap().data, by_id.data);
    let dup = save(json!({"title":"别的标题","summary":"改按编号更新。","model":MODEL})).unwrap();
    assert_eq!(dup.data["id"], id);
    assert_eq!(dup.data["duplicate"], true);

    // 正文里自己写的 updated 也是正文，只改它也得写进去
    for day in ["一", "二"] {
        save(json!({"id":id,"title":"示例","summary":format!("```yaml\nupdated: 周{day}\n```"),"model":MODEL})).unwrap();
        assert!(fs::read_to_string(&old).unwrap().contains(&format!("updated: 周{day}\n")));
    }

    let args = json!({"id":other,"title":"标题","summary":"内容","model":MODEL});
    let rejected = save(args.clone()).unwrap_err();
    assert_eq!(rejected.kind, "rejected");
    assert!(rejected.message.contains("由 Pith 自己存"), "{}", rejected.message);
    // 带了 rev 也不行；读的时候也不给
    let mut with_rev = args.clone();
    with_rev["rev"] = notes::form::rev(&pith_markdown).into();
    assert_eq!(save(with_rev).unwrap_err().kind, "rejected");
    assert!(call("pith_read", &json!({"target": "Chats/Pith/Pith.md"}), &ctx).unwrap().data.get("rev").is_none());
    let pith = Ctx {
        client: Client::pith(),
        ..ctx
    };
    assert_eq!(
        call("pith_save_chat", &args, &pith).unwrap_err().kind,
        "rejected"
    );
    let copied = call("pith_save_chat", &json!({"title":"手动摘要","summary":"另存的摘要。","model":MODEL}), &pith).unwrap();
    let path = copied.data["path"].as_str().unwrap();
    assert!(path.starts_with("Chats/Pith/") && path != "Chats/Pith/Pith.md");
    assert_eq!(fs::read_to_string(pith_file).unwrap(), pith_markdown);
    fs::write(
        studio.chats("Muse").join("尾号.md"),
        format!("---\nid: c-{day}-9999\n---\n内容"),
    )
    .unwrap();
    let overflow = json!({"title":"标题","summary":"新摘要","model":MODEL});
    let error = save(overflow).unwrap_err();
    assert_eq!(error.kind, "rejected");
    assert!(error.message.contains("编号已用完"));
}

#[test]
fn chat_ids_are_not_reused_after_undo_or_deletion() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-chat-serial", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    let day = crate::text::local_day(&crate::text::now_iso()).replace('-', "");
    let save = |summary| call("pith_save_chat", &json!({
        "title": "抽样对话", "summary": summary, "model": MODEL
    }), &ctx).unwrap().data;
    let first = save("第一次存。");
    assert_eq!(first["id"], format!("c-{day}-0001"));
    let log = notes::log_list(&studio, 1).unwrap().pop().unwrap();
    notes::log_undo(&state.paths.root, &studio, &log.entry.id).unwrap();
    assert!(!studio.root.join(first["path"].as_str().unwrap()).exists());

    let second = save("撤回后另存。");
    assert_eq!(second["id"], format!("c-{day}-0002"));
    fs::remove_file(studio.root.join(second["path"].as_str().unwrap())).unwrap();
    assert_eq!(save("删除后另存。")["id"], format!("c-{day}-0003"));
}

#[test]
fn chat_updates_reject_links_to_other_chats() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-chat-link-conflict", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    let first = call("pith_save_chat", &json!({
        "title": "先存对话", "summary": "第一份摘要。", "model": MODEL,
        "link": "https://example.org/chats/first"
    }), &ctx).unwrap();
    for (index, family) in ["Claude", "Gemini"].into_iter().enumerate() {
        let path = format!("Chats/{family}/链接已有归属.md");
        let link = format!("https://example.org/chats/{index}");
        fs::write(studio.root.join(&path), format!("---\nlink: {link}\n---\n另一份摘要。")).unwrap();
        let before = tracked(&studio);
        let error = call("pith_save_chat", &json!({
            "id": first.data["id"], "title": "改了标题", "summary": "更新摘要。",
            "model": MODEL, "link": link
        }), &ctx).unwrap_err();
        assert_eq!(error.kind, "rejected");
        assert!(error.message.contains(&path));
        assert_eq!(tracked(&studio), before);
        assert_eq!(notes::log_list(&studio, 10).unwrap().len(), 1);
    }
}

#[test]
fn skills_list_and_read_only_real_files() {
    use std::os::unix::fs::symlink;
    let (dir, state) = fixture("pith-skills", Mode::Off);
    let studio = state.studio();
    let root = studio.skills();
    let ctx = context(&state);
    let folder = root.join("pith-curate");
    let content = fs::read_to_string(folder.join("SKILL.md")).unwrap();
    assert!(content.contains("把交回的 `next_offset` 填进下次的 `offset`"));
    assert!(content.contains("[[Chats/Claude/2026-12-13 标题]]"));
    fs::create_dir(folder.join("references")).unwrap();
    fs::write(folder.join("references/outline.md"), "提纲").unwrap();
    symlink(folder.join("SKILL.md"), folder.join("linked.md")).unwrap();
    symlink(&folder, root.join("linked-skill")).unwrap();
    fs::create_dir(root.join("linked-file")).unwrap();
    symlink(folder.join("SKILL.md"), root.join("linked-file/SKILL.md")).unwrap();
    fs::create_dir(root.join(".hidden")).unwrap();
    fs::write(root.join(".hidden/SKILL.md"), "隐藏").unwrap();
    for (name, content) in [
        ("aa-broken-utf8", &b"\xff"[..]),
        ("aa-broken-yaml", &b"---\nname: [unclosed\n---\nbody"[..]),
        ("aa-unclosed-header", &b"---\nname: aa-unclosed-header\nbody"[..]),
        ("aa-bad-name", &b"---\nname: UpperCase\n---\nbody"[..]),
        ("UpperCase", &b"---\nname: lowercase\n---\nbody"[..]),
    ] {
        fs::create_dir(root.join(name)).unwrap();
        fs::write(root.join(name).join("SKILL.md"), content).unwrap();
    }
    for (name, size) in [("aa-too-large", 64 * 1024 + 1), ("z-at-limit", 64 * 1024)] {
        fs::create_dir(root.join(name)).unwrap();
        fs::write(root.join(name).join("SKILL.md"), "a".repeat(size)).unwrap();
    }

    let skills = call("pith_skills", &json!({}), &ctx).unwrap();
    let list = skills.data["skills"].as_array().unwrap();
    // 原生报告模板的两个技能与原生排版技能启动时就种好了
    assert_eq!(list.len(), 16);
    assert_eq!(list[0]["name"], "pith-curate");
    assert_eq!(list[0]["title"], "整理脉");
    assert!(
        list[0]["description"]
            .as_str()
            .unwrap()
            .starts_with("整理一轮脉")
    );
    assert_eq!(list[0]["path"], "Skills/pith-curate/SKILL.md");
    assert_eq!(list[1]["name"], "pith-deai");
    assert_eq!(list[2]["name"], "pith-dedup");
    assert_eq!(list[3]["name"], "pith-empirical");
    assert_eq!(list[4]["name"], "pith-format");
    assert_eq!(list[5]["name"], "pith-format-spec");
    assert_eq!(list[6]["name"], "pith-forms");
    assert_eq!(list[7]["name"], "pith-lab");
    assert_eq!(list[8]["name"], "pith-lit-review");
    assert_eq!(list[9]["name"], "pith-maps");
    assert_eq!(list[10]["name"], "pith-ppt");
    assert_eq!(list[11]["name"], "pith-review");
    assert_eq!(list[12]["name"], "pith-scripts");
    assert_eq!(list[13]["name"], "pith-survey");
    assert_eq!(list[14]["name"], "pith-thesis");
    assert_eq!(list[15]["name"], "z-at-limit");
    for item in list {
        let read = call("pith_skills", &json!({"name":item["name"]}), &ctx).unwrap();
        assert_eq!(read.data["path"], item["path"]);
    }
    assert!(skills.text.starts_with("- pith-curate · 整理脉："));
    assert!(skills.text.ends_with("读全文用 pith_skills，name=<名字>"));
    let read = call("pith_skills", &json!({"name":"pith-curate"}), &ctx).unwrap();
    assert_eq!(
        read.data,
        json!({
            "name": "pith-curate", "path": "Skills/pith-curate/SKILL.md",
            "content": content, "files": ["references/outline.md"], "rev": notes::form::rev(&content)
        })
    );
    for (name, error) in [
        ("../pith-curate", "invalid_args"),
        ("UpperCase", "invalid_args"),
        ("linked-skill", "not_found"),
        ("aa-broken-utf8", "not_found"),
        ("aa-broken-yaml", "not_found"),
        ("aa-too-large", "not_found"),
        ("missing", "not_found"),
    ] {
        assert_eq!(
            call("pith_skills", &json!({"name":name}), &ctx)
                .unwrap_err()
                .kind,
            error
        );
    }

    let pref = call("pith_skills", &json!({"name":"pith-ppt","file":"偏好.md"}), &ctx).unwrap();
    assert_eq!(pref.data["content"], include_str!("skills/pith-ppt-preferences.md"));
    let read = call("pith_skills", &json!({"name":"pith-curate","file":"references/outline.md"}), &ctx).unwrap();
    assert_eq!(read.data["content"], "提纲");
    fs::write(folder.join(".hidden.md"), "hidden").unwrap();
    fs::write(folder.join("large.txt"), "x".repeat(crate::skills::SKILL_MAX as usize + 1)).unwrap();
    for file in ["../pith-format/SKILL.md", "/tmp/test.md", "linked.md", ".hidden.md", "large.txt", "SKILL.md"] {
        assert!(call("pith_skills", &json!({"name":"pith-curate","file":file}), &ctx).is_err(), "{file}");
    }
    assert!(call("pith_skills", &json!({"file":"偏好.md"}), &ctx).is_err());
    let moved = dir.join("skills");
    fs::rename(&root, &moved).unwrap();
    symlink(moved, root).unwrap();
    let empty = call("pith_skills", &json!({}), &ctx).unwrap();
    assert_eq!(empty.text, "Studio 里还没有技能。");
    assert_eq!(empty.data, json!({"skills":[]}));
}

#[test]
fn invalid_arguments_and_unsafe_read_paths() {
    use std::os::unix::fs::symlink;
    let (dir, state) = fixture("pith-tools-args", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    let outside = dir.join("outside.md");
    fs::write(&outside, "不可见").unwrap();
    symlink(&outside, studio.notes().join("外面.md")).unwrap();
    symlink(&*dir, studio.notes().join("外面目录")).unwrap();
    let before = tracked(&studio);

    for spec in manifest() {
        let error = call(&spec.name, &json!(true), &ctx).unwrap_err();
        assert_eq!(error.kind, "invalid_args");
        assert!(spec.errors.iter().any(|e| e.kind == error.kind));
    }
    for (tool, args) in [
        ("pith_save_note", json!({"markdown": draft("抽样", "")})),
        ("pith_save_chat", json!({"title": 42, "summary": "对话", "model": MODEL})),
        ("pith_save_chat", json!({"title": "标题", "summary": "对话"})),
        ("pith_save_chat", json!({"title": "标题", "markdown": "对话", "model": MODEL})),
        ("pith_save_chat", json!({"title": ".../","summary":"对话","model":MODEL})),
        ("pith_save_chat", json!({"title": "标题","summary":" \n\t","model":MODEL})),
        ("pith_save_chat", json!({"title": "标题","summary":"对话","model":MODEL,"started":"昨天"})),
        ("pith_save_chat", json!({"title": "标题","summary":"对话","model":MODEL,"started":"now"})),
        ("pith_save_chat", json!({"title": "标题","summary":"对话","model":MODEL,"started":"2026-02-29T09:10:00Z"})),
        ("pith_save_chat", json!({"title": "标题","summary":"对话","model":MODEL,"link":"https://example.org/a b"})),
        ("pith_save_chat", json!({"title": "标题","summary":"对话","model":MODEL,"link":"https://"})),
        ("pith_save_chat", json!({"title": "标题","summary":"对话","model":MODEL,"notes":["n-1-1"]})),
        ("pith_search", json!({"q":"抽样","limit":31})),
        ("pith_read", json!({"target":"Notes/外面.md","limit":40001})),
        ("pith_citation", json!({"ids":vec![1; 51]})),
        ("pith_read_source", json!({"passage":"P1","material":1})),
    ] {
        assert_eq!(call(tool, &args, &ctx).unwrap_err().kind, "invalid_args");
    }
    for summary in ["字".repeat(3001), "a ".repeat(2001), "1".repeat(8001)] {
        let args = json!({"title":"标题","summary":summary,"model":MODEL});
        assert_eq!(call("pith_save_chat", &args, &ctx).unwrap_err().kind, "rejected");
    }
    let missing = json!({"title":"标题","summary":"内容","model":MODEL,"id":"c-20000101-0001"});
    assert_eq!(call("pith_save_chat", &missing, &ctx).unwrap_err().kind, "not_found");
    for target in [
        "../outside.md",
        ".pith/log.jsonl",
        "Projects/私有.docx",
        "Projects/.pith/project.json",
        "Library/1/paper.md",
        "Sources/raw.md",
        "Notes/../outside.md",
        "Skills/other.md",
    ] {
        assert_eq!(
            call("pith_read", &json!({"target":target}), &ctx)
                .unwrap_err()
                .kind,
            "invalid_args"
        );
    }
    for target in [
        "Notes/外面.md",
        "Notes/外面目录/outside.md",
        "Notes/没有.md",
    ] {
        assert_eq!(
            call("pith_read", &json!({"target":target}), &ctx)
                .unwrap_err()
                .kind,
            "not_found"
        );
    }
    assert_eq!(tracked(&studio), before);
    assert!(notes::log_list(&studio, 100).unwrap().is_empty());
    assert!(!state.paths.root.join("snapshots").exists());
}

#[test]
fn unsorted_chats_ignore_note_links_and_page_by_chars() {
    let (_dir, state) = fixture("pith-tools-unsorted", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    for (folder, name, head, body) in [
        ("Claude", "按标题", "date: 2000-01-01", "链接用文件名"),
        ("Claude", "按路径", "date: 2000-01-02", "链接用相对路径"),
        (
            "Claude",
            "后面的",
            "saved: \"2000-01-02T00:00+08:00\"",
            "后面的对话",
        ),
        ("Claude", "前面的", "date: 2000-01-01", "这里有😀和汉字"),
        ("Claude", "有开始时间", "started: 2000-01-02\ndate: 2000-01-01\nsaved: 2000-01-01", "用开始时间"),
        ("Claude", "没日期", "title: 没日期的", "最后按修改时间"),
        ("Muse", "另一家", "date: 1999-12-01", "另一家的对话"),
    ] {
        fs::write(
            studio.chats(folder).join(format!("{name}.md")),
            format!("---\n{head}\n---\n{body}"),
        )
        .unwrap();
    }
    fs::write(
        studio.notes().join("Links.md"),
        "已经整理 [[按标题|复盘]] 和 [[Chats/Claude/按路径.md]]。",
    )
    .unwrap();
    let out = call("pith_unsorted_chats", &json!({"family":"claude"}), &ctx).unwrap();
    let chats = out.data["chats"].as_array().unwrap();
    assert_eq!(
        chats
            .iter()
            .map(|c| c["title"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["前面的", "后面的", "有开始时间", "没日期的"]
    );
    assert_eq!(chats[0]["date"], "2000-01-01");
    assert_eq!(chats[2]["date"], "2000-01-02");
    assert_eq!(
        chats[0]["size"],
        "---\ndate: 2000-01-01\n---\n这里有😀和汉字".chars().count()
    );
    let all = call("pith_unsorted_chats", &json!({"limit":1}), &ctx).unwrap();
    assert_eq!(all.data["chats"][0]["title"], "另一家");

    let target = &chats[0]["path"];
    let offset = "---\ndate: 2000-01-01\n---\n这里有".chars().count();
    let page = call(
        "pith_read",
        &json!({"target":target,"offset":offset,"limit":2}),
        &ctx,
    )
    .unwrap();
    assert_eq!(page.data["content"], "😀和");
    assert_eq!(page.data["next_offset"], offset + 2);
    assert!(page.text.contains("继续用 pith_read"));
}

#[test]
fn unsorted_chats_resolve_links_across_folders() {
    let (_dir, state) = fixture("pith-unsorted-link-paths", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    fs::create_dir(studio.chats("Gemini").join("归档")).unwrap();
    for path in [
        "Claude/按路径.md",
        "Claude/按短名.md",
        "Claude/同名.md",
        "Gemini/归档/同名.md",
        "Claude/同名可区分.md",
        "Gemini/归档/同名可区分.md",
    ] {
        fs::write(studio.root.join("Chats").join(path), "对话。\n").unwrap();
    }
    fs::write(
        studio.notes().join("Links.md"),
        "[[Chats/Claude/按路径.md#讨论|按路径]] [[按短名#讨论]] [[同名|有歧义]]\n\
         [[同名可区分]] [[Chats/Gemini/归档/同名可区分#结论|仅 Gemini]]",
    ).unwrap();

    for (family, expected) in [
        ("claude", vec!["Chats/Claude/同名.md", "Chats/Claude/同名可区分.md"]),
        ("gemini", vec!["Chats/Gemini/归档/同名.md"]),
    ] {
        let out = call("pith_unsorted_chats", &json!({"family": family}), &ctx).unwrap();
        let mut paths: Vec<_> = out.data["chats"].as_array().unwrap().iter()
            .map(|chat| chat["path"].as_str().unwrap()).collect();
        paths.sort_unstable();
        assert_eq!(paths, expected);
    }
}

#[test]
fn read_allows_project_text_files_and_rejects_symlinks_and_binary() {
    let read_spec = [spec("pith_read").unwrap().clone()];
    engine_core::tool::check_all(&read_spec, &["pith_read"]).unwrap();
    let (tmp, state) = fixture("pith-read-projects", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    let dir = studio.projects().join("排版测试");
    fs::create_dir_all(dir.join(".pith")).unwrap();
    fs::write(dir.join("论文 报告.md"), "# 排版报告\n\n保真 0 处问题。").unwrap();
    fs::write(dir.join("说明.txt"), "普通文本").unwrap();
    fs::write(dir.join("论文.docx"), b"PK\x03\x04").unwrap();
    fs::write(dir.join(".pith/project.json"), "{}").unwrap();
    let outside = tmp.join("外边.md");
    fs::write(&outside, "不该读").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, dir.join("外链.md")).unwrap();
        std::os::unix::fs::symlink(&*tmp, dir.join("外链目录")).unwrap();
    }

    let md = call("pith_read", &json!({"target":"Projects/排版测试/论文 报告.md","offset":0,"limit":5}), &ctx).unwrap();
    assert_eq!(md.data["path"], "Projects/排版测试/论文 报告.md");
    assert_eq!(md.data["content"], "# 排版报");
    assert_eq!(md.data["next_offset"], 5);
    let txt = call("pith_read", &json!({"target":"Projects/排版测试/说明.txt"}), &ctx).unwrap();
    assert_eq!(txt.data["content"], "普通文本");

    for bad in [
        "Projects/排版测试/论文.docx",
        "Projects/排版测试/.pith/project.json",
        "Projects/../outside.md",
    ] {
        assert_eq!(call("pith_read", &json!({"target":bad}), &ctx).unwrap_err().kind, "invalid_args", "{bad}");
    }
    #[cfg(unix)]
    for linked in [
        "Projects/排版测试/外链.md",
        "Projects/排版测试/外链目录/外边.md",
    ] {
        assert_eq!(call("pith_read", &json!({"target":linked}), &ctx).unwrap_err().kind, "not_found", "{linked}");
    }
}

#[test]
fn tools_only_use_local_services() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/pith_tools");
    for directory in [root.clone(), root.join("specs")] {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let source = fs::read_to_string(&path).unwrap();
                // 引擎转发复用月上限和图片编码；自有工具不接网关。
                if path.file_name().is_none_or(|name| name != "engine.rs") {
                    assert!(!source.contains(&["gate", "way"].concat()), "{}", path.display());
                }
                for forbidden in [
                    ["make", "_model"].concat(),
                    ["default", "_model"].concat(),
                ] {
                    assert!(
                        !source.contains(&forbidden),
                        "{}: {forbidden}",
                        path.display()
                    );
                }
            }
        }
    }
}

#[test]
fn new_web_tools_keep_snapshots_and_numbered_results() {
    let (_dir, state) = fixture("web-tools-new", Mode::Off);
    let ctx = context(&state);
    for (tool, args, kind) in [
        ("pith_web_paper", json!({"ids": ["W4390000001"]}), "search"),
        ("pith_web_citations", json!({"id": "W4390000001", "max_results": 1}), "search"),
        ("pith_web_paper_pdf", json!({"id": "W4390000001"}), "pdf"),
        ("pith_web_crawl", json!({"url": "https://fixture.example.invalid/"}), "markdown"),
    ] {
        let out = call(tool, &args, &ctx).unwrap();
        let handles = crate::kb::cite::leading(&out.text);
        assert!(!handles.is_empty(), "{tool}: {}", out.text);
        for h in handles {
            let crate::kb::cite::Handle::W(id) = h else { panic!("{h}") };
            let (block, page) = state.with_db(|c| crate::web::store::block(c, id)).unwrap().unwrap();
            assert_eq!(page.kind, kind, "{tool}");
            assert!(state.studio().abs(page.path.as_deref().unwrap()).unwrap().is_file());
            if kind == "pdf" { assert!(block.page.is_some()); }
            if kind != "search" {
                let continued = call("pith_web_fetch", &json!({"url": page.final_url, "from": format!("W{id}")}), &ctx).unwrap();
                assert!(continued.text.contains(&format!("[W{id}]")), "{}", continued.text);
            }
        }
        if tool == "pith_web_citations" {
            assert_eq!(out.data["next_page"], 2);
            assert!(out.text.contains("page 改为 2"));
        }
    }
    let before = state.with_db(|c| c.query_row("SELECT count(*) FROM web_pages", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap();
    let mapped = call("pith_web_map", &json!({"url": "https://fixture.example.invalid/"}), &ctx).unwrap();
    assert_eq!(mapped.data["count"], 2);
    assert!(crate::kb::cite::leading(&mapped.text).is_empty());
    let after = state.with_db(|c| c.query_row("SELECT count(*) FROM web_pages", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap();
    assert_eq!(before, after);
}

#[test]
fn folder_hits_are_grouped_before_limits_and_readable() {
    let (_dir, state) = fixture("pith-deck-search", Mode::Off);
    let studio = state.studio();
    for (path, body) in [
        ("Decks/研究汇报/大纲.md", "# 内容\n共同主题 研究材料 特有大纲 [[Notes/原笔记]]"),
        ("Decks/研究汇报/设计说明.md", "# 标题\n共同主题 研究材料"),
        ("Reports/研究报告/01.md", "# 绪论\n共同主题 研究材料"),
        ("Reports/研究报告/02.md", "# 结论\n共同主题 研究材料"),
        ("Notes/原笔记.md", "# 原笔记\n[[研究汇报]] [[Decks/研究汇报]] [[Decks/研究汇报/设计说明.md]]"),
        ("Notes/普通.md", "# 普通\n研究汇报"),
        ("Notes/通名.md", "# 通名\n[[大纲]] [[设计说明]]"),
    ] {
        let file = studio.root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, body).unwrap();
    }
    // 多章节报告不能挤掉另一份稿的候选。
    for i in 3..35 {
        fs::write(studio.root.join(format!("Reports/研究报告/{i}.md")), "# 共同主题\n共同主题 研究材料").unwrap();
    }
    state.with_db(|c| studio_index::sync(c, &studio, &studio_index::TREES.map(str::to_string), false, true)).unwrap();
    let query = |q, limit| state.with_db(|c| studio_index::query(c, &studio, q, limit)).unwrap();
    let hits = query("共同主题", 18);
    assert_eq!(hits.len(), 2);
    assert_eq!(query("研究报告", 18)[0].title, "研究报告");
    let ctx = context(&state);
    let search = |q: &str, limit| call("pith_search", &json!({"q":q,"limit":limit}), &ctx).unwrap();
    let hits = search("共同主题", 2).data["hits"].as_array().unwrap().clone();
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().any(|h| h["key"] == "Decks/研究汇报"));
    assert!(hits.iter().any(|h| h["key"] == "Reports/研究报告"));
    let hit = &search("研究汇报", 1).data["hits"][0];
    assert_eq!(hit["kind"], "deck");
    assert_eq!(hit["tool"], "pith_read");
    let hit = &search("特有大纲", 1).data["hits"][0];
    assert_eq!(hit["path"], "Decks/研究汇报/大纲.md");
    assert!(call("pith_read", &json!({"target":hit["path"]}), &ctx).unwrap().text.contains("特有大纲"));
    let graph = state.with_db(|c| crate::graph::build(c, &studio)).unwrap();
    assert!(graph.edges.iter().any(|e| e.from == "Decks/研究汇报" && e.to == "Notes/原笔记.md"));
    assert!(graph.edges.iter().any(|e| e.from == "Notes/原笔记.md" && e.to == "Decks/研究汇报"));
    assert!(!graph.edges.iter().any(|e| e.from == "Notes/通名.md" && e.to == "Decks/研究汇报"));
    let found = call("pith_activate", &json!({"q":"共同主题","limit":10}), &ctx).unwrap();
    let hits = found.data["hits"].as_array().unwrap();
    for key in ["Decks/研究汇报", "Reports/研究报告"] {
        let found: Vec<_> = hits.iter().filter(|h| h["key"] == key).collect();
        assert_eq!(found.len(), 1, "{hits:?}");
        assert!(found[0]["target"].as_str().unwrap().ends_with(".md"));
        assert_eq!(found[0]["tool"], "pith_read");
    }
}

#[test]
fn deck_style_snapshot_conflict_preserves_owner_content() {
    if !crate::project::undo::git_for_tests() { return; }
    let (_dir, state) = fixture("deck-style-conflict", Mode::Off);
    let ctx = context(&state);
    let studio = state.studio();
    for (args, target) in [
        (json!({"action":"prefer","text":"模型偏好","model":MODEL}), studio.skills().join("pith-ppt/偏好.md")),
        (json!({"action":"derive","file":"Skills/pith-ppt/templates/Pith 默认.pptx","name":"派生","model":MODEL}),
            studio.skills().join("pith-ppt/templates/派生.pptx")),
    ] {
        let target2 = target.clone();
        crate::project::undo::BEFORE_CAPTURE.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || fs::write(target2, "站主保存").unwrap()));
        });
        let before = crate::notes::log::entries(&studio).unwrap().len();
        assert!(call("pith_deck_style", &args, &ctx).is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "站主保存");
        assert_eq!(crate::notes::log::entries(&studio).unwrap().len(), before);
    }
}

#[test]
fn source_only_search_does_not_query_studio() {
    let (_dir, state) = fixture("source-only-no-studio", Mode::Off);
    state.with_db(|c| c.execute_batch("DROP TABLE search.studio_fts").map_err(crate::common::err)).unwrap();
    let ctx = context(&state);
    assert!(call("pith_search", &json!({"q":"抽样","kinds":["source"]}), &ctx).is_ok());
}

#[test]
fn deck_style_and_import_reject_nonregular_project_source() {
    struct ProjectSource(std::path::PathBuf);
    impl Host for ProjectSource {
        fn web(&self) -> &crate::web::Web { unreachable!() }
        fn cancel(&self) -> &std::sync::atomic::AtomicBool {
            static NEVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            &NEVER
        }
        fn resolve(&self, _: &str) -> Result<(std::path::PathBuf, Option<String>), crate::format::tools::ToolErr> {
            Ok((self.0.clone(), None))
        }
    }
    let (dir, state) = fixture("deck-special-source", Mode::Off);
    let pipe = dir.join("来源.pptx");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let host = ProjectSource(pipe);
    let mut ctx = context(&state);
    ctx.host = Some(&host);
    for (tool, args) in [
        ("pith_deck_style", json!({"action":"derive","file":"来源.pptx","name":"派生","model":MODEL})),
        ("pith_deck_publish", json!({"action":"import","file":"来源.pptx","deck":"导入","model":MODEL})),
    ] {
        assert!(call(tool, &args, &ctx).unwrap_err().message.contains("普通文件"));
    }
}

/// 撞上别人的改动：文字和结构化数据都说清现在是哪一版、谁改的、改了哪几行；调用日志只记原因
#[test]
fn conflicts_say_who_changed_what() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-conflict", Mode::Off);
    let (claude, chatgpt) = (context(&state), Ctx::outside(&state, Client::new("codex-mcp-client"), Origin::Local));
    let first = call("pith_save_note", &json!({"markdown": draft("抽样", "甲稿"), "model": MODEL}), &claude).unwrap().data;
    let edit = |body: &str, rev: &Value| {
        let mut args = json!({"id": first["id"], "markdown": draft("抽样", body), "model": "gpt-6"});
        if !rev.is_null() { args["rev"] = rev.clone(); }
        args
    };
    let second = call("pith_save_note", &edit("乙稿", &first["rev"]), &chatgpt).unwrap().data;
    let error = call("pith_save_note", &edit("丙稿", &first["rev"]), &claude).unwrap_err();
    assert_eq!((error.kind.as_str(), error.retry), ("conflict", true));
    let details = error.details.clone().unwrap();
    assert_eq!((&details["kind"], &details["target"], &details["path"], &details["rev"]), (&json!("conflict"), &first["id"], &first["path"], &second["rev"]));
    assert_eq!((&details["by"], &details["changes"]), (&json!("codex-mcp-client · gpt-6"), &json!(["-甲稿", "+乙稿"])));
    assert!(details["at"].as_str().is_some_and(|at| at.len() > 10) && details.get("also").is_none());
    let text = error_text(&error);
    for part in [first["id"].as_str().unwrap(), second["rev"].as_str().unwrap(), "codex-mcp-client · gpt-6", "pith_read", "\n-甲稿\n+乙稿"] {
        assert!(text.contains(part), "{part}：{text}");
    }
    let error = call("pith_save_note", &edit("丙稿", &Value::Null), &claude).unwrap_err();
    assert!(error.kind == "conflict" && error.details.unwrap()["changes"].is_null() && error.message.contains(second["rev"].as_str().unwrap()));

    let catalogs = super::engine::Catalogs::new(&state);
    let params = json!({"name": "pith_save_note", "arguments": edit("丙稿", &first["rev"])});
    let reply = super::mcp::request(&state, &catalogs, Origin::Local, &mut Client::new("claude-ai"), "tools/call", &params, None, None).unwrap();
    assert_eq!(reply["isError"], true);
    assert_eq!(reply["structuredContent"]["details"]["changes"], json!(["-甲稿", "+乙稿"]));
    let log = fs::read_to_string(state.paths.root.join("logs/mcp.jsonl")).unwrap();
    assert!(log.contains("后来又改过") && !log.contains("甲稿"), "{log}");
}

/// 换一家接着聊：编号加 rev 就更新原来那份，别的都留着；没带、过时的退回
#[test]
fn another_client_continues_a_chat_with_its_rev() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-chat-relay", Mode::Off);
    let studio = state.studio();
    let other = Ctx::outside(&state, Client::new("my-script"), Origin::Local);
    let (chatgpt, claude) = (Ctx::outside(&state, Client::new("chatgpt"), Origin::Cloud), context(&state));
    for (name, id) in [("甲", FIRST), ("乙", SECOND)] {
        fs::write(studio.notes().join(format!("{name}.md")), format!("---\nid: {id}\n---\n记录。")).unwrap();
    }
    let link = "https://example.org/chats/9";
    let first = call("pith_save_chat", &json!({"title": "抽样", "summary": "第一段。", "model": MODEL, "started": "2026-12-13", "link": link, "notes": [FIRST]}), &other).unwrap().data;
    let (id, path) = (first["id"].as_str().unwrap(), first["path"].as_str().unwrap());
    assert!(path.starts_with("Chats/Other/"));
    let disk = || fs::read_to_string(studio.root.join(path)).unwrap();
    let head = || notes::markdown::yaml(notes::markdown::split_head(&disk()).unwrap().0).unwrap();
    let original = disk();
    assert!(!original.contains("families"));
    assert_eq!(rev_of(&state, path), first["rev"].as_str().unwrap());
    let count = || { let mut files = BTreeMap::new(); studio_index::collect(&studio, "Chats", &mut files).unwrap(); files.len() };
    let files = count();
    let args = |summary: &str, rev: &Value| {
        let mut args = json!({"id": id, "title": "接着聊", "summary": summary, "model": "gpt-6", "notes": [SECOND]});
        if !rev.is_null() { args["rev"] = rev.clone(); }
        args
    };

    // 没带、编的：不写，说清是谁存的、现在的 rev
    for rev in [Value::Null, json!("0")] {
        let error = call("pith_save_chat", &args("第二段。", &rev), &chatgpt).unwrap_err();
        let details = error.details.unwrap();
        assert_eq!((error.kind.as_str(), &details["target"], &details["rev"]), ("conflict", &first["id"], &first["rev"]));
        assert!(!rev.is_null() || error.message.contains("是 Other 存的"), "{}", error.message);
    }
    // 只给了链接、链接是别家那份的：不另存一份
    let error = call("pith_save_chat", &json!({"title": "接着聊", "summary": "第二段。", "model": "gpt-6", "link": link}), &chatgpt).unwrap_err();
    assert!(error.kind == "conflict" && error.message.contains(id) && error.message.contains("要续接就带"), "{}", error.message);
    assert_eq!((disk(), count()), (original.clone(), files));

    let mut next = args("第二段。", &first["rev"]);
    next["link"] = json!("https://example.org/chats/mine");
    let second = call("pith_save_chat", &next, &chatgpt).unwrap().data;
    assert_eq!((&second["id"], &second["path"], &second["updated"]), (&first["id"], &first["path"], &json!(true)));
    assert!(second["warnings"][0].as_str().unwrap().contains("照原来的"));
    let (fields, old) = (head(), notes::markdown::yaml(notes::markdown::split_head(&original).unwrap().0).unwrap());
    for key in ["id", "saved", "started", "link"] {
        assert_eq!(fields[key], old[key], "{key}");
    }
    let list = |fields: &yaml_rust2::Yaml, key: &str| fields[key].as_vec().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!((list(&fields, "notes"), list(&fields, "families")), (vec![FIRST.to_string(), SECOND.into()], vec!["Other".to_string(), "ChatGPT".into()]));
    assert_eq!((fields["client"].as_str(), fields["model"].as_str(), fields["title"].as_str()), (Some("chatgpt"), Some("gpt-6"), Some("接着聊")));
    // 回话丢了照原样再来：认回，不多记一笔
    let logs = || notes::log_list(&studio, 100).unwrap();
    let written = logs().len();
    assert_eq!(call("pith_save_chat", &next, &chatgpt).unwrap().data["rev"], second["rev"]);
    assert_eq!(logs().len(), written);

    // 存它的那一家：别家接着写过，也要带 rev
    let error = call("pith_save_chat", &args("盖回去。", &Value::Null), &other).unwrap_err();
    assert!(error.kind == "conflict" && error.message.contains("ChatGPT 接着写过"), "{}", error.message);
    let error = call("pith_save_chat", &args("盖回去。", &first["rev"]), &other).unwrap_err();
    assert!(error.details.unwrap()["changes"].as_array().unwrap().contains(&json!("+第二段。")));
    let third = call("pith_save_chat", &args("第三段。", &second["rev"]), &other).unwrap().data;
    assert_eq!(list(&head(), "families"), ["ChatGPT", "Other"]);
    // 最后一次又是自己写的，不带也行
    call("pith_save_chat", &args("第四段。", &Value::Null), &other).unwrap();
    assert_eq!(call("pith_save_chat", &args("第五段。", &third["rev"]), &claude).unwrap_err().kind, "conflict");

    // 两种头部都照常搜得到、列得出；改动一步步撤得回去
    let found = call("pith_search", &json!({"q": "第四段", "kinds": ["chat"]}), &claude).unwrap();
    assert_eq!(found.data["hits"][0]["path"], path);
    assert_eq!(rev_of(&state, id), rev_of(&state, path));
    let chats = call("pith_unsorted_chats", &json!({"family": "other"}), &claude).unwrap();
    assert_eq!((&chats.data["chats"][0]["path"], &chats.data["chats"][0]["date"]), (&first["path"], &json!("2026-12-13")));
    for row in logs().iter().filter(|row| row.entry.action == "update") {
        assert!(notes::log_undo(&state.paths.root, &studio, &row.entry.id).unwrap());
    }
    assert_eq!(disk(), original);
}

/// 空白的 rev 就是没带，改笔记、待办、合并、取代、对话都一样
#[test]
fn a_blank_rev_is_no_rev() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-blank-rev", Mode::Off);
    let (ctx, other) = (context(&state), Ctx::outside(&state, Client::new("chatgpt"), Origin::Cloud));
    let save = |text: &str| call("pith_save_note", &json!({"markdown": text, "model": MODEL}), &ctx).unwrap().data;
    let todo = "---\nform: todo\ntitle: 清单\n---\n- [ ] 甲事\n- [ ] 乙事\n";
    let (a, b, list) = (save(&draft("甲", "稿")), save(&draft("乙", "稿")), save(todo));
    let chat = call("pith_save_chat", &json!({"title": "抽样", "summary": "第一段。", "model": MODEL}), &ctx).unwrap().data;
    let before = tracked(&state.studio());
    for blank in ["", " \n"] {
        for (name, args, ctx) in [
            ("pith_save_note", json!({"id": a["id"], "rev": blank, "markdown": draft("甲", "新稿"), "model": MODEL}), &ctx),
            ("pith_save_note", json!({"id": list["id"], "rev": blank, "markdown": todo.replace("- [ ] 甲事\n", ""), "model": MODEL}), &ctx),
            ("pith_merge_notes", json!({"keep": a["id"], "keep_rev": a["rev"], "drop": b["id"], "drop_rev": blank, "markdown": draft("甲", "新稿"), "model": MODEL}), &ctx),
            ("pith_supersede", json!({"new": a["id"], "old": b["id"], "rev": blank}), &ctx),
            ("pith_save_chat", json!({"id": chat["id"], "rev": blank, "title": "抽样", "summary": "第二段。", "model": MODEL}), &other),
        ] {
            let error = call(name, &args, ctx).unwrap_err();
            assert!(error.kind == "conflict" && error.message.contains("要带 rev") || name == "pith_merge_notes" && error.kind == "conflict", "{name}：{}", error.message);
            assert!(!error.message.contains("找不到你读的那版"), "{name}：{}", error.message);
        }
    }
    assert_eq!(tracked(&state.studio()), before);
    // 本家自己存的，空白也照没带的放行
    call("pith_save_chat", &json!({"id": chat["id"], "rev": "", "title": "抽样", "summary": "第二段。", "model": MODEL}), &ctx).unwrap();
}

/// 本家不带 rev 只盖得掉自己最后存的那一版：外面改过的、撤回过的、日志里认不出的都要 rev
#[test]
fn a_chat_changed_elsewhere_needs_a_rev_even_from_its_own_client() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-chat-outside", Mode::Off);
    let studio = state.studio();
    let ctx = context(&state);
    let save = |summary: &str, id: &Value, rev: &Value| {
        let mut args = json!({"title": "抽样", "summary": summary, "model": MODEL, "link": "https://example.org/chats/5"});
        for (key, value) in [("id", id), ("rev", rev)] { if !value.is_null() { args[key] = value.clone(); } }
        call("pith_save_chat", &args, &ctx)
    };
    let none = Value::Null;
    let first = save("第一段。", &none, &none).unwrap().data;
    let second = save("第二段。", &none, &none).unwrap().data;
    let (id, file) = (&first["id"], studio.root.join(first["path"].as_str().unwrap()));
    let refused = |by: &str| {
        let disk = fs::read_to_string(&file).unwrap();
        for id in [id, &none] {
            let error = save("旧稿。", id, &none).unwrap_err();
            assert!(error.kind == "conflict" && error.message.contains("不是 Claude 最后存的那一版") && error.message.contains(by), "{}", error.message);
        }
        assert_eq!(fs::read_to_string(&file).unwrap(), disk);
    };
    let written = fs::read_to_string(&file).unwrap();
    fs::write(&file, written.replace("第二段。", "站主改的。")).unwrap();
    refused("Pith 以外");
    // 内容一样的照样认回
    assert_eq!(save("站主改的。", id, &none).unwrap().data["rev"], rev_of(&state, id.as_str().unwrap()));
    fs::write(&file, &written).unwrap();
    assert_eq!(rev_of(&state, id.as_str().unwrap()), second["rev"]);
    assert!(notes::log_undo(&state.paths.root, &studio, &notes::log_list(&studio, 1).unwrap()[0].entry.id).unwrap());
    refused("Pith 里的撤回");
    let third = save("第三段。", id, &first["rev"]).unwrap().data;
    save("第四段。", id, &none).unwrap();
    // 日志没了：认不出是谁最后写的
    fs::remove_file(studio.root.join(".pith/log.jsonl")).unwrap();
    refused("claude-ai");
    assert_eq!(save("第五段。", id, &third["rev"]).unwrap_err().kind, "conflict");
    save("第五段。", id, &rev_of(&state, id.as_str().unwrap()).into()).unwrap();
}

/// 摘要挪进了子文件夹：照样续接，也撤得回
#[test]
fn a_chat_in_a_subfolder_can_be_undone() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-chat-subfolder", Mode::Off);
    let studio = state.studio();
    let other = Ctx::outside(&state, Client::new("chatgpt"), Origin::Cloud);
    let first = call("pith_save_chat", &json!({"title": "抽样", "summary": "第一段。", "model": MODEL}), &context(&state)).unwrap().data;
    let to = "Chats/Claude/2026/抽样讨论.md";
    fs::create_dir(studio.root.join("Chats/Claude/2026")).unwrap();
    fs::rename(studio.root.join(first["path"].as_str().unwrap()), studio.root.join(to)).unwrap();
    let before = fs::read_to_string(studio.root.join(to)).unwrap();
    let next = call("pith_save_chat", &json!({"id": first["id"], "rev": first["rev"], "title": "抽样", "summary": "第二段。", "model": MODEL}), &other).unwrap().data;
    assert_eq!(next["path"], to);
    let row = &notes::log_list(&studio, 1).unwrap()[0];
    assert!(row.can_undo && notes::log_undo(&state.paths.root, &studio, &row.entry.id).unwrap());
    assert_eq!(fs::read_to_string(studio.root.join(to)).unwrap(), before);
}

/// 链接是 Pith 自己那份的：不另存，也不叫人去续接
#[test]
fn a_link_owned_by_pith_is_not_saved_again() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-chat-sealed-link", Mode::Off);
    let studio = state.studio();
    fs::create_dir_all(studio.chats("Pith")).unwrap();
    let link = "https://example.org/chats/pith";
    fs::write(studio.chats("Pith").join("自己的.md"), format!("---\nid: c-20261213-0001\nsaved: 2026-12-13T08:00+08:00\nlink: {link}\n---\n\n摘要。\n")).unwrap();
    let before = tracked(&studio);
    let args = json!({"title": "抽样", "summary": "第一段。", "model": MODEL, "link": link});
    let error = call("pith_save_chat", &args, &context(&state)).unwrap_err();
    assert_eq!((error.kind.as_str(), &error.details), ("rejected", &None));
    assert!(error.message.contains("Chats/Pith/自己的.md") && error.message.contains("去掉 link") && !error.message.contains("rev"), "{}", error.message);
    assert_eq!(tracked(&studio), before);
}

/// 写的那一刻摘要被外面改了：报冲突，外面的留着
#[test]
fn a_chat_changed_while_writing_is_a_conflict() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-chat-raced", Mode::Off);
    let ctx = context(&state);
    let first = call("pith_save_chat", &json!({"title": "抽样", "summary": "第一段。", "model": MODEL}), &ctx).unwrap().data;
    let file = state.studio().root.join(first["path"].as_str().unwrap());
    let outside = fs::read_to_string(&file).unwrap().replace("第一段。", "站主改的。");
    let (at, text) = (file.clone(), outside.clone());
    notes::AFTER_SNAPSHOT.with(|hook| *hook.borrow_mut() = Some(Box::new(move || fs::write(at, text).unwrap())));
    let error = call("pith_save_chat", &json!({"id": first["id"], "rev": first["rev"], "title": "抽样", "summary": "第二段。", "model": MODEL}), &ctx).unwrap_err();
    let details = error.details.unwrap();
    assert_eq!((error.kind.as_str(), &details["rev"], &details["changes"]), ("conflict", &json!(notes::form::rev(&outside)), &json!(["-第一段。", "+站主改的。"])));
    assert_eq!(fs::read_to_string(&file).unwrap(), outside);
}

/// 调用日志留着原因，不带候选的标题、题目原文
#[test]
fn the_call_log_leaves_titles_out() {
    let (_dir, state) = fixture("pith-log-titles", Mode::Off);
    fs::write(state.studio().notes().join("分层抽样能改善覆盖.md"), format!("---\nid: {FIRST}\nclaim: 分层抽样能改善覆盖\n---\n正文")).unwrap();
    let c = studio_index::open(&state.paths.root).unwrap();
    studio_index::sync(&c, &state.studio(), &studio_index::TREES.map(str::to_string), false, true).unwrap();
    let catalogs = super::engine::Catalogs::new(&state);
    let ask = |name: &str, args: Value| {
        let reply = super::mcp::request(&state, &catalogs, Origin::Local, &mut Client::new("claude-ai"), "tools/call", &json!({"name": name, "arguments": args}), None, None).unwrap();
        assert_eq!(reply["isError"], true);
        reply["content"][0]["text"].as_str().unwrap().to_string()
    };
    assert!(ask("pith_read", json!({"target": "分层抽样能改善覆盖吗"})).contains("· 分层抽样能改善覆盖"));
    let survey = "---\nform: survey\ntitle: 回访\n---\n## 一\n### 私密的题\n- [ ] 好\n- [ ] 差\n";
    assert!(ask("pith_save_note", json!({"markdown": survey, "model": MODEL})).contains("「私密的题」没写题型"));
    ask("pith_save_note", json!({"markdown": "---\nclaim: 甲\nconfidence: 高\n---\n正文", "model": MODEL}));
    let log = fs::read_to_string(state.paths.root.join("logs/mcp.jsonl")).unwrap();
    for (has, part) in [(false, "改善覆盖"), (false, "私密"), (true, "最像的几份没列"), (true, "请先搜索"), (true, "「…」没写题型"), (true, "缺少「结论」和「依据」")] {
        assert_eq!(log.contains(part), has, "{part}：{log}");
    }
}

/// 读笔记、待办时给出的版本，改稿时带回去就认
#[test]
fn a_rev_from_reading_goes_back_with_the_edit() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, state) = fixture("pith-note-rev", Mode::Off);
    let ctx = context(&state);
    let todo = |mark: &str| format!("---\nform: todo\ntitle: 搬家\n---\n- [{mark}] 测短信\n");
    let save = |id: Option<&Value>, rev: Option<&Value>, text: &str| {
        let mut args = json!({"markdown": text, "model": MODEL});
        if let Some(id) = id { args["id"] = id.clone(); }
        if let Some(rev) = rev { args["rev"] = rev.clone(); }
        call("pith_save_note", &args, &ctx)
    };
    for (first, second) in [(draft("抽样", "甲"), draft("抽样", "乙")), (todo(" "), todo("x"))] {
        let id = save(None, None, &first).unwrap().data["id"].clone();
        let read = || call("pith_read", &json!({"target": id, "limit": 10}), &ctx).unwrap();
        let (page, whole) = (read(), read().data["rev"].clone());
        assert!(page.text.contains(whole.as_str().unwrap()));
        save(Some(&id), Some(&whole), &second).unwrap();
        assert_ne!(read().data["rev"], whole);
    }
    let text = fs::read_to_string(state.studio().notes().join("搬家.md")).unwrap();
    assert!(text.contains("- [x] 测短信"));
    let id = save(None, None, &draft("另一篇", "甲")).unwrap().data["id"].clone();
    assert_eq!(save(Some(&id), Some(&json!("0")), &draft("另一篇", "乙")).unwrap_err().kind, "conflict");
    // 别的种类不给
    fs::create_dir_all(state.studio().root.join("Projects")).unwrap();
    fs::write(state.studio().root.join("Projects/a.md"), "正文").unwrap();
    assert!(call("pith_read", &json!({"target": "Projects/a.md"}), &ctx).unwrap().data.get("rev").is_none());
}

#[test]
fn save_note_suggests_only_missing_handles() {
    use crate::web::store::{NewBlock, NewPage, save};
    let (_dir, state) = fixture("note-unlinked", Mode::Off);
    let mut body = String::new();
    state.with_db(|c| {
        for i in 1..=7 {
            let url = format!("https://example.org/{i}");
            let id = save(c, &NewPage { url: &url, final_url: &url, kind: "html", title: "报告",
                blocks: ["heading", "body"].iter().map(|r| NewBlock { role: r.to_string(), text: "样本".into(), ..Default::default() }).collect(),
                ..Default::default()
            }, None)?;
            crate::kb::store::plant_web(c, id, "2026-12-15T00:00:00Z")?;
            body.push_str(&format!("{url} "));
        }
        Ok(())
    }).unwrap();
    let ctx = context(&state);
    let saved = call("pith_save_note", &json!({"model": MODEL, "markdown": draft("样本来源", &format!("{body} [W2]"))}), &ctx).unwrap();
    assert!(saved.text.contains("这几份原文在库里，正文里补上编号能直接点开"));
    assert_eq!(saved.data["unlinked"].as_array().unwrap().len(), 5);
    assert_eq!(saved.data["unlinked"][0], json!({"title":"报告", "handle":"W4", "url":"https://example.org/2"}));
    let linked = call("pith_save_note", &json!({"model": MODEL, "markdown": draft("已引", "https://example.org/1 [W1]")}), &ctx).unwrap();
    assert!(linked.data.get("unlinked").is_none());
}
