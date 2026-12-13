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
    state.local = Arc::new(LocalModels::new(mode, state.studio().llm()));
    (dir, state)
}

fn context(state: &AppState) -> Ctx<'_> {
    Ctx {
        state,
        client: Client::new("Claude-AI"),
        origin: Origin::Local,
    }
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

pub(super) fn example_data(state: &AppState) {
    let studio = state.studio();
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
            let kb = store::kb_create(c, "研究", "", NOW)?;
            let material = store::material_add(
                c,
                &store::Material {
                    kb,
                    kind: "note".into(),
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

#[test]
fn specs_and_examples() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let implemented: Vec<_> = IMPLEMENTED.iter().map(|entry| entry.0).collect();
    engine_core::tool::check_all(manifest(), &implemented).unwrap();
    let (_dir, state) = fixture("pith-tools-examples", Mode::Off);
    example_data(&state);
    let ctx = context(&state);
    let studio = state.studio();

    // 每个工具都从同一套样例文件起步，避免合并示例影响其他工具。
    for spec in manifest() {
        let mut output = spec.clone();
        output.params = output.result_schema.clone();
        let before = notes::log_list(&studio, 200).unwrap().len();
        for example in &spec.examples {
            let result = call(&spec.name, &example.args, &ctx);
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
        for row in notes::log_list(&studio, added).unwrap() {
            assert!(row.can_undo);
            notes::log_undo(&state.paths.root, &studio, &row.entry.id).unwrap();
        }
    }

    let numeric = call("pith_read_source", &json!({"passage": 1}), &ctx).unwrap();
    assert!(numeric.text.contains("1.1 · 第 3 页 · 物理第 7 页"));
    assert!(
        !state
            .with_db(|c| read::read(
                c,
                &read::Req {
                    passage: Some(1),
                    ..Default::default()
                }
            ))
            .unwrap()
            .contains("物理")
    );
    let hits = call("pith_search", &json!({"q":"抽样","limit":2}), &ctx).unwrap();
    assert_eq!(hits.data["hits"][0]["kind"], "note");
    assert_eq!(hits.data["hits"][1]["via"], "keyword");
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
    fs::write(&linked, format!("---\nclaim: 另一个记录\nsupersedes: {drop_id}\n---\n链接 [[简单抽样|原说法]] [[{drop_id}]] [[分层抽样]]\n")).unwrap();

    check(
        &ctx,
        "pith_save_note",
        json!({"id":keep_id,"markdown":draft("分层覆盖", "补充结论。"),"model":MODEL}),
        "note",
        "update",
    );
    let merged = check(
        &ctx,
        "pith_merge_notes",
        json!({"keep":keep_id,"drop":drop_id,"markdown":draft("合并抽样", "更新结论。"),"model":MODEL}),
        "note",
        "merge",
    );
    assert_eq!(merged.data["changed"], json!(["Notes/另一个记录.md"]));
    let supersede = json!({"new":keep_id,"old":drop_id});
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

    call("pith_merge_notes", &json!({"keep":keep_id,"drop":drop_id,"markdown":draft("合并抽样", "更新结论。"),"model":MODEL}), &ctx).unwrap();
    let rewritten = fs::read_to_string(linked).unwrap();
    let (head, _) = notes::markdown::split_head(&rewritten).unwrap();
    assert_eq!(
        notes::markdown::yaml(head).unwrap()["supersedes"].as_str(),
        Some(keep_id)
    );
    assert!(rewritten.contains(&format!("[[合并抽样|原说法]] [[{keep_id}]] [[合并抽样]]")));
    assert!(!studio.root.join(drop_path).exists());
    assert!(crate::studio_watch::self_write(&studio, drop_path, None));

    let skill = json!({"name":"sampling-skill", "body":"---\nname: sampling-skill\n---\n先试访。"});
    check(&ctx, "pith_save_skill", skill.clone(), "skill", "save");
    call("pith_save_skill", &skill, &ctx).unwrap();
    check(
        &ctx,
        "pith_save_skill",
        json!({"name":"sampling-skill", "body":"---\nname: sampling-skill\n---\n再记误差。"}),
        "skill",
        "update",
    );

    for client in [
        Client::new("Gemini Antigravity"),
        Client {
            name: "pith".into(),
            family: Family::Pith,
        },
        Client::new("another-app"),
    ] {
        let ctx = Ctx {
            state: &state,
            client,
            origin: Origin::Local,
        };
        let args = json!({"title":"抽样对话","markdown":"## 用户\n你好","model":MODEL});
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
            &json!({"title":"另一个标题","markdown":"## 用户\n你好"}),
            &ctx,
        )
        .unwrap();
        assert_eq!(
            duplicate.data,
            json!({"path":first.data["path"],"duplicate":true})
        );
        assert_eq!(logs().len(), count);
        let second = call(
            "pith_save_chat",
            &json!({"title":"抽样对话","markdown":"## 用户\n再见"}),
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
        ("pith_save_chat", json!({"title": 42, "markdown": "对话"})),
        ("pith_search", json!({"q":"抽样","limit":31})),
        ("pith_read", json!({"target":"Notes/外面.md","limit":40001})),
        ("pith_citation", json!({"ids":vec![1; 51]})),
        ("pith_read_source", json!({"passage":"P1","material":1})),
    ] {
        assert_eq!(call(tool, &args, &ctx).unwrap_err().kind, "invalid_args");
    }
    for target in [
        "../outside.md",
        ".pith/log.jsonl",
        "Projects/私有.md",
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
        ["前面的", "后面的", "没日期的"]
    );
    assert_eq!(chats[0]["date"], "2000-01-01");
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
