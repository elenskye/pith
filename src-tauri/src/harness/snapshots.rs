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
    let project = Toolbox::for_chat_with(engine, true);
    let dir = crate::db::tests::temp_dir("tool-snapshots");
    let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
    let catalogs = Catalogs::new(&state);
    let mut client = Client::new("Claude");
    let mcp = mcp::request(&state, &catalogs, Origin::Local, &mut client, "tools/list", &json!({}), None).unwrap();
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
            // 现存单件超预算的工具，新增工具不得进入豁免名单。
            const EXEMPT: &[&str] = &["excel_read"];
            for t in &tools {
                let n = t["name"].as_str().unwrap();
                if n != "load_tools" && weight(t) > 500 && !EXEMPT.contains(&n) {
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
    assert_eq!(specs.len(), 39);
    for spec in specs {
        assert!(spec.summary.as_ref().is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= 30 && !s.contains('\n')), "{}", spec.name);
    }
}
