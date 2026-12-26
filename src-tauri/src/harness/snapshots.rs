//! 实际导出的工具定义与基础预算。PITH_SNAPSHOT_WRITE=1 cargo test harness::snapshots
use super::tools::Toolbox;
use crate::gateway::ToolSpec;
use crate::pith_tools::{Client, Origin, engine::Catalogs, mcp};
use engine_core::tool::estimate;
use serde_json::{Value, json};
use std::sync::Arc;

fn weight(spec: &Value) -> usize {
    estimate(&spec.to_string())
}

fn definitions(specs: Vec<ToolSpec>) -> Vec<Value> {
    specs.into_iter().map(|s| json!({"name": s.name, "description": s.description, "parameters": s.input_schema})).collect()
}

#[test]
fn tool_snapshots_and_budgets() {
    let Some(engine) = crate::engines::installed_for_tests(true, Some("off".into())) else { return };
    let engine = Arc::new(engine);
    let normal = Toolbox::for_chat_with(engine.clone(), false);
    let mut attached = normal.clone();
    let refs: Vec<_> = ["a.txt", "b.pdf", "c.docx", "d.xlsx"].into_iter().map(|title| crate::chat::refs::Ref {
        kind: "file".into(), uid: String::new(), title: title.into(), path: Some(format!("/tmp/{title}")), image: None,
    }).collect();
    attached.preload(&crate::chat::attach::tools(&refs));
    let attached_specs = definitions(attached.specs());
    let attached_tokens: usize = attached_specs.iter().map(weight).sum();
    assert!(attached_specs.len() <= 28 && attached_tokens <= 10_000, "附件预带超预算：{} / {attached_tokens}", attached_specs.len());
    for name in ["txt_read", "txt_find", "pdf_read", "pdf_find", "word_read", "word_find", "excel_read", "excel_find"] {
        assert!(attached_specs.iter().any(|s| s["name"] == name), "{name}");
    }
    assert!(!normal.has("excel_read") && normal.gathers("excel_read"), "读表格的按需加载");
    let mut table = normal.clone();
    let refs = [crate::chat::refs::Ref { kind: "file".into(), uid: String::new(), title: "a.xlsx".into(), path: Some("/tmp/a.xlsx".into()), image: None }];
    table.preload(&crate::chat::attach::tools(&refs));
    assert!(table.has("excel_read") && table.has("excel_find"), "附了表格就带上");
    let mut ppt = normal.clone();
    let refs = [crate::chat::refs::Ref { kind: "file".into(), uid: String::new(), title: "a.pptx".into(), path: Some("/tmp/a.pptx".into()), image: None }];
    ppt.preload(&crate::chat::attach::tools(&refs));
    let ppt_specs = definitions(ppt.specs());
    let ppt_tokens: usize = ppt_specs.iter().map(weight).sum();
    // 1.7.0 起目录多了图片、音频两组（约 200 token），每段对话都带；`chat` 自己仍在 8,000 以内，这里跟着加
    assert!(ppt_specs.len() <= 26 && ppt_tokens <= 8700, "PPT 附件预带超预算：{} / {ppt_tokens}", ppt_specs.len());
    for name in ["ppt_read", "ppt_find"] {
        assert!(ppt_specs.iter().any(|s| s["name"] == name), "{name}");
    }
    // 图片、录音各四件：单独附时照「附件」那一档，两样一起附另算
    for (titles, max_count, max_tokens) in [(&["a.png"][..], 28, 10_000), (&["a.m4a"], 28, 10_000), (&["a.png", "b.m4a"], 32, 10_500)] {
        let refs: Vec<_> = titles.iter().map(|title| crate::chat::refs::Ref {
            kind: "file".into(), uid: String::new(), title: title.to_string(), path: Some(format!("/tmp/{title}")), image: None,
        }).collect();
        let tools = crate::chat::attach::tools(&refs);
        let mut media = normal.clone();
        assert!(media.preload(&tools).is_empty());
        for vision in [true, false] {
            let specs = definitions(media.specs_for(vision));
            let tokens: usize = specs.iter().map(weight).sum();
            eprintln!("{titles:?} 看图={vision}：{} 件 / {tokens} token", specs.len());
            assert!(specs.len() <= max_count && tokens <= max_tokens, "{titles:?} 附件预带超预算：{} / {tokens}", specs.len());
            for name in &tools {
                assert_eq!(specs.iter().any(|s| s["name"] == *name), vision || name != "image_crop", "{name}");
            }
            // 单件预算照引擎的 tool-spec：常驻的 500，随附件带上的是按需的，1000
            for s in &specs {
                let name = s["name"].as_str().unwrap();
                let max = if tools.iter().any(|t| t == name) { 1000 } else { 500 };
                assert!(name == "load_tools" || weight(s) <= max, "{name} 单件超预算：{}", weight(s));
            }
        }
    }
    let project = Toolbox::for_chat_with(engine.clone(), true);
    let mut loaded = project.clone();
    let names: Vec<_> = engine.tools.iter().filter(|tool| tool.engine == "ppt").map(|tool| tool.name().to_string()).collect();
    assert_eq!(names.len(), 9);
    assert!(loaded.preload(&names).is_empty());
    let decks = ["pith_decks", "pith_deck_write", "pith_deck_readback", "pith_deck_publish", "pith_deck_style"].map(str::to_string);
    assert!(loaded.preload(&decks).is_empty());
    let mut normal_loaded = normal.clone();
    assert!(normal_loaded.preload(&names).is_empty());
    assert!(normal_loaded.preload(&decks).is_empty());
    for spec in normal_loaded.specs().iter().filter(|s| crate::decks::WRITES.contains(&s.name.as_str())) {
        assert!(spec.input_schema["properties"].get("save_as").is_none());
        if spec.name == "ppt_create" {
            assert!(spec.input_schema["required"].as_array().unwrap().contains(&json!("deck")));
        }
    }
    let loaded_specs = definitions(loaded.specs());
    assert!(names.iter().chain(decks.iter()).all(|n| loaded_specs.iter().any(|s| s["name"] == *n)));
    for spec in loaded_specs.iter().filter(|s| decks.iter().any(|n| s["name"] == *n)) {
        assert!(weight(spec) <= 1000, "{} 单件超预算", spec["name"]);
    }
    let mut with_labs = normal.clone();
    let labs = ["pith_lab_read", "pith_lab_write"].map(str::to_string);
    assert!(!definitions(normal.specs()).iter().any(|s| labs.iter().any(|n| s["name"] == *n)), "实验的两件按需加载");
    assert!(with_labs.preload(&labs).is_empty());
    let labs: Vec<Value> = definitions(with_labs.specs()).into_iter().filter(|s| labs.iter().any(|n| s["name"] == *n)).collect();
    assert!(labs.len() == 2 && labs.iter().all(|s| weight(s) <= 1000), "实验的工具单件超预算：{:?}", labs.iter().map(weight).collect::<Vec<_>>());
    eprintln!("PPT 预带：{} 件 / {ppt_tokens} token", ppt_specs.len());
    let dir = crate::db::tests::temp_dir("tool-snapshots");
    let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
    let catalogs = Catalogs::new(&state);
    let mut client = Client::new("Claude");
    let mcp = mcp::request(&state, &catalogs, Origin::Local, &mut client, "tools/list", &json!({}), None, None).unwrap();
    let outside = mcp["tools"].as_array().unwrap().iter().map(|s| json!({"name":s["name"],"description":s["description"],"parameters":s["inputSchema"]})).collect();
    let pith = crate::pith_tools::access::defaults(crate::pith_tools::Family::Pith);
    let saved = super::perms::Saved::new();
    let cases = [
        ("chat", definitions(normal.specs()), 24, 8000),
        ("project", definitions(project.specs()), 30, 9500),
        ("delegate", definitions(normal.for_delegate().specs()), 24, 8000),
        ("project_delegate", definitions(project.for_delegate().specs()), 30, 9500),
        ("map_edit", definitions(Toolbox::for_map(pith.clone(), &saved, true).specs()), 0, 0),
        ("map_review", definitions(Toolbox::for_map(pith.clone(), &saved, false).specs()), 0, 0),
        ("reader", definitions(Toolbox::for_reader(pith, &saved).specs()), 0, 0),
        ("mcp_claude", outside, 0, 0),
        ("project_ppt_loaded", loaded_specs, 0, 0),
        ("lab_loaded", labs, 0, 0),
    ];
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/harness/snapshots");
    let write = std::env::var_os("PITH_SNAPSHOT_WRITE").is_some();
    let mut counts = Vec::new();
    let mut errors = Vec::new();
    for (name, tools, max_count, max_tokens) in cases {
        let tokens: usize = tools.iter().map(weight).sum();
        counts.push((tools.len(), tokens));
        eprintln!("{name}: {} 件 / {tokens} token", tools.len());
        let rendered = serde_json::to_string_pretty(&tools).unwrap() + "\n";
        let file = path.join(format!("{name}.txt"));
        if write {
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(&file, &rendered).unwrap();
        } else {
            let expected = std::fs::read_to_string(&file).expect("PITH_SNAPSHOT_WRITE=1 先写快照");
            if rendered != expected {
                errors.push(format!("{name} 清单快照有变化"));
            }
        }
        if max_count != 0 {
            if tools.len() > max_count || tokens > max_tokens {
                errors.push(format!("{name} 超预算：{} / {tokens}", tools.len()));
            }
            for t in &tools {
                let n = t["name"].as_str().unwrap();
                if n != "load_tools" && weight(t) > 500 {
                    errors.push(format!("{name}/{n} 单件超预算：{}", weight(t)));
                }
            }
        }
    }
    assert!(counts[2].0 <= counts[0].0 && counts[2].1 <= counts[0].1);
    assert!(counts[3].0 <= counts[1].0 && counts[3].1 <= counts[1].1);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn all_pith_tools_have_summaries() {
    let specs = crate::pith_tools::manifest();
    assert_eq!(specs.len(), 52);
    for spec in specs {
        assert!(spec.summary.as_ref().is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= 30 && !s.contains('\n')), "{}", spec.name);
    }
}
