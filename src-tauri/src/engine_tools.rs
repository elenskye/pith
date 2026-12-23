//! 设置里的引擎开关和用量，底和对话里的引擎工具一致。

use engine_core::callers::{Caller, CallerReport, ToolSwitches, UsageReport};
use engine_core::runtime::Engine;
use engine_core::tool::Cost;
use serde::Serialize;

use crate::{AppState, agent, common::err, engines};

pub(crate) fn engine_title(engine: &str) -> &str {
    match engine {
        "pdf" => "PDF",
        "txt" => "文件",
        "word" => "Word",
        "excel" => "表格",
        "ppt" => "PPT",
        "image" => "图片",
        "audio" => "音频",
        "web" => "网页",
        _ => engine,
    }
}

#[derive(Default, Serialize)]
pub struct Matrix {
    callers: Vec<Caller>,
    groups: Vec<Group>,
    services: Vec<Service>,
    warning: Option<String>,
    problem: Option<String>,
}

#[derive(Serialize)]
struct Group {
    engine: String,
    title: String,
    tools: Vec<Tool>,
}

#[derive(Serialize)]
struct Tool {
    name: String,
    title: String,
    paid: bool,
    cells: Vec<Cell>,
}

#[derive(Serialize)]
struct Cell {
    caller: String,
    on: bool,
    locked: bool,
    /// 为什么锁着：`pith` 让给 Pith 工具，`paid` 付费不给；没锁是 null
    lock: Option<&'static str>,
    calls: u64,
}

#[derive(Serialize)]
struct Service {
    /// 给人看的名字（DeepSeek、百度千帆）
    title: String,
    engine: String,
    service: String,
    spent: f64,
    limit: f64,
}

fn lock_of(tool: &ToolSwitches, caller: &str, quote_on: bool, real: bool) -> Option<&'static str> {
    // Pomelo 自己管花钱；Pith 和代调的各家都要先报价。
    match caller {
        "pomelo" => None,
        _ if tool.name == engines::MATHPIX && !quote_on => Some("paid"),
        "pith" if engines::PITH_OWNED.contains(&tool.name.as_str()) => Some("pith"),
        "pith" => (!engines::pith_offers(&tool.name, &tool.cost, real, quote_on)).then_some("paid"),
        _ => (!engines::external_offers(&tool.name, &tool.cost, real, quote_on)).then_some("paid"),
    }
}

fn locked(tool: &ToolSwitches, caller: &str, quote_on: bool, real: bool) -> bool {
    lock_of(tool, caller, quote_on, real).is_some()
}

fn merge(
    mut report: CallerReport,
    usage: Result<UsageReport, String>,
    real: bool,
    editing: bool,
) -> Result<Matrix, String> {
    let usage = if editing { usage.ok() } else { Some(usage?) };
    let order = ["pdf", "txt", "word", "excel", "ppt", "image", "audio", "web"];
    report.tools.sort_by(|a, b| {
        let rank = |engine: &str| {
            order
                .iter()
                .position(|e| *e == engine)
                .unwrap_or(order.len())
        };
        rank(&a.engine)
            .cmp(&rank(&b.engine))
            .then(a.engine.cmp(&b.engine))
    });
    let quote = report
        .tools
        .iter()
        .find(|t| t.name == engines::MATHPIX_QUOTE)
        .map(|t| t.callers.clone());
    let mut groups: Vec<Group> = Vec::new();
    for tool in report.tools {
        if groups
            .last()
            .is_none_or(|group| group.engine != tool.engine)
        {
            groups.push(Group {
                title: engine_title(&tool.engine).into(),
                engine: tool.engine.clone(),
                tools: Vec::new(),
            });
        }
        let stats = usage.as_ref().and_then(|usage| usage.tools.get(&tool.name));
        let cells = report
            .callers
            .iter()
            .map(|caller| {
                let switch = tool.callers[&caller.id];
                let quote_on = quote
                    .as_ref()
                    .and_then(|q| q.get(&caller.id))
                    .is_some_and(|q| q.on);
                let lock = lock_of(&tool, &caller.id, quote_on, real);
                let locked = lock.is_some();
                let calls = stats
                    .and_then(|s| s.callers.get(&caller.id))
                    .map_or(0, |w| w.last_30d.calls);
                Cell {
                    caller: caller.id.clone(),
                    on: switch.on && !locked,
                    locked,
                    lock,
                    calls,
                }
            })
            .collect();
        groups.last_mut().unwrap().tools.push(Tool {
            cells,
            name: tool.name,
            title: tool.title,
            paid: matches!(tool.cost, Cost::Metered { .. }),
        });
    }
    Ok(Matrix {
        callers: report.callers,
        groups,
        services: usage
            .into_iter()
            .flat_map(|usage| usage.services)
            .map(|s| Service {
                title: crate::gateway::commands::provider_label(&s.service.to_lowercase()),
                engine: s.engine,
                service: s.service,
                spent: s.last_24h_usd,
                limit: s.day_limit_usd,
            })
            .collect(),
        warning: report.warning,
        problem: None,
    })
}

async fn load(
    state: &AppState,
    editing: bool,
    switches: impl FnOnce(&Engine, Option<&str>, bool) -> Result<CallerReport, String> + Send + 'static,
) -> Result<Matrix, String> {
    let real = agent::use_real_model();
    let ledger = engines::ledger_of(&state.paths.root, real);
    tauri::async_runtime::spawn_blocking(move || {
        let (engine, _) = match engines::installed() {
            Ok(found) => found,
            Err(problem) => {
                return Ok(Matrix {
                    problem: Some(problem),
                    ..Matrix::default()
                });
            }
        };
        let report = switches(&engine, ledger.as_deref(), real)?;
        merge(report, engine.usage(ledger.as_deref()), real, editing)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub async fn engine_tools_matrix(state: tauri::State<'_, AppState>) -> Result<Matrix, String> {
    load(&state, false, |engine, ledger, _| engine.callers(ledger)).await
}

fn set_switches(
    engine: &Engine,
    ledger: Option<&str>,
    real: bool,
    caller: &str,
    target: &str,
    on: bool,
) -> Result<CallerReport, String> {
    let report = engine.callers(ledger)?;
    if !report.callers.iter().any(|c| c.id == caller)
        || !report.tools.iter().any(|t| t.engine == target)
    {
        let report = engine.set_caller(caller, target, on, ledger)?;
        engines::refresh();
        return Ok(report);
    }
    let quote_on = report
        .tools
        .iter()
        .find(|t| t.name == engines::MATHPIX_QUOTE)
        .and_then(|t| t.callers.get(caller))
        .is_some_and(|q| q.on);
    let targets: Vec<_> = report
        .tools
        .iter()
        .filter(|t| {
            t.engine == target && !locked(t, caller, quote_on, real) && t.callers[caller].on != on
        })
        .map(|t| t.name.clone())
        .collect();
    let changed = switch_all(caller, &targets, on, |tool, on| engine.set_caller(caller, tool, on, ledger), || engine.callers(ledger));
    if !targets.is_empty() {
        engines::refresh();
    }
    Ok(changed?.unwrap_or(report))
}

/// 一格一格改；中途出错把这一轮已经改了的改回去，交回原来的错。改回之前现读一次（`now`）：
/// 只改回现在还是这次写进去的那格，别的窗口后来改过的不动；读不出就都不动（改不回去的留着，界面重读时照实显示）
fn switch_all(
    caller: &str,
    tools: &[String],
    on: bool,
    mut set: impl FnMut(&str, bool) -> Result<CallerReport, String>,
    now: impl FnOnce() -> Result<CallerReport, String>,
) -> Result<Option<CallerReport>, String> {
    let mut last = None;
    for (i, tool) in tools.iter().enumerate() {
        match set(tool, on) {
            Ok(report) => last = Some(report),
            Err(e) => {
                let done = &tools[..i];
                if done.is_empty() {
                    return Err(e);
                }
                let current = match now() {
                    Ok(report) => report,
                    Err(read) => {
                        eprintln!("读不出现在的开关，改了的没改回去：{read}");
                        return Err(e);
                    }
                };
                let mine = |tool: &str| current.tools.iter().find(|t| t.name == tool).and_then(|t| t.callers.get(caller)).is_some_and(|c| c.on == on);
                for done in done.iter().rev().filter(|t| mine(t)) {
                    if let Err(back) = set(done, !on) {
                        eprintln!("{done} 没改回去：{back}");
                    }
                }
                return Err(e);
            }
        }
    }
    Ok(last)
}

#[tauri::command]
pub async fn engine_tools_set(
    state: tauri::State<'_, AppState>,
    caller: String,
    target: String,
    on: bool,
) -> Result<Matrix, String> {
    load(&state, true, move |engine, ledger, real| {
        set_switches(engine, ledger, real, &caller, &target, on)
    })
    .await
}

#[tauri::command]
pub async fn engine_tools_reset(
    state: tauri::State<'_, AppState>,
    caller: Option<String>,
) -> Result<Matrix, String> {
    load(&state, true, move |engine, ledger, _| {
        let report = engine.reset_callers(caller.as_deref(), ledger)?;
        engines::refresh();
        Ok(report)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::callers::{
        CallerKind, Counts, ServiceUsage, SwitchCell, ToolSwitches, ToolUsage, Windows,
    };

    #[test]
    fn merges_order_switches_and_rolling_usage() {
        let callers = [
            ("pith", "Pith", CallerKind::App),
            ("claude", "Claude", CallerKind::Agent),
        ]
        .into_iter()
        .map(|(id, name, kind)| Caller {
            id: id.into(),
            name: name.into(),
            kind,
        })
        .collect();
        let tools = [
            ("ppt", "ppt_read"),
            ("audio", "audio_transcribe_cloud"),
            ("audio", "audio_read"),
            ("image", "image_ocr"),
            ("web", "web_fetch"),
            ("web", "web_tavily"),
            ("web", "web_paper"),
            ("web", "web_citations"),
            ("web", "web_paper_pdf"),
            ("web", "web_crawl"),
            ("web", "web_map"),
            ("txt", "txt_read"),
            ("excel", "excel_read"),
            ("pdf", "pdf_mathpix"),
            ("word", "word_edit"),
            ("pdf", "pdf_read"),
        ]
        .into_iter()
        .map(|(engine, name)| ToolSwitches {
            name: name.into(),
            engine: engine.into(),
            title: name.into(),
            writes: engine_core::tool::Writes::None,
            cost: if name == "pdf_mathpix" {
                Cost::Metered {
                    service: "Mathpix".into(),
                    unit: "page".into(),
                    usd_per_unit: 0.005,
                }
            } else if name == engines::CLOUD_TRANSCRIBE {
                Cost::Metered {
                    service: "bailian".into(),
                    unit: "second".into(),
                    usd_per_unit: 0.000012,
                }
            } else if engine == "web" {
                Cost::Metered {
                    service: "tavily".into(),
                    unit: "credit".into(),
                    usd_per_unit: 0.008,
                }
            } else {
                Cost::Free
            },
            network: engine == "web" || name == "pdf_mathpix",
            callers: [
                (
                    "pith".into(),
                    SwitchCell {
                        on: true,
                        default: true,
                    },
                ),
                (
                    "claude".into(),
                    SwitchCell {
                        on: true,
                        default: false,
                    },
                ),
            ]
            .into(),
        })
        .collect();
        let report = CallerReport {
            callers,
            tools,
            warning: Some("开关文件读不了。".into()),
        };
        let windows = Windows {
            last_24h: Counts {
                calls: 1,
                errors: 0,
                usd: 0.25,
            },
            last_30d: Counts {
                calls: 7,
                errors: 2,
                usd: 1.25,
            },
        };
        let usage = UsageReport {
            tools: [(
                "pdf_mathpix".into(),
                ToolUsage {
                    total: windows,
                    callers: [("claude".into(), windows)].into(),
                },
            )]
            .into(),
            callers: [("claude".into(), windows)].into(),
            services: vec![ServiceUsage {
                engine: "pdf".into(),
                service: "Mathpix".into(),
                last_24h_usd: 0.35,
                day_limit_usd: 20.0,
                ask_above_usd: 3.0,
            }, ServiceUsage {
                engine: "audio".into(),
                service: "bailian".into(),
                last_24h_usd: 0.04,
                day_limit_usd: 20.0,
                ask_above_usd: 3.0,
            }],
        };
        let matrix = merge(report, Ok(usage), false, false).unwrap();
        assert_eq!(
            matrix
                .groups
                .iter()
                .map(|g| g.engine.as_str())
                .collect::<Vec<_>>(),
            ["pdf", "txt", "word", "excel", "ppt", "image", "audio", "web"]
        );
        assert_eq!(
            matrix.groups[1].title,
            "文件"
        );
        assert_eq!(
            matrix
                .callers
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            ["pith", "claude"]
        );
        assert_eq!(matrix.groups[0].tools[1].name, "pdf_read");
        let paid = &matrix.groups[0].tools[0];
        assert_eq!(matrix.groups[4].title, "PPT");
        let web = &matrix.groups[7].tools[0];
        for cells in [&paid.cells, &web.cells] {
            assert!(cells[0].locked && !cells[0].on);
        }
        // 模拟时 Pith 代调不了花钱的：外部 Agent 那格也锁住；不花钱的照开关
        assert!(paid.cells[1].locked && !paid.cells[1].on);
        assert!(!web.cells[1].locked && web.cells[1].on);
        // 锁的原因：Pith 列让给 Pith 工具；外部各家的 web_fetch 只本机抓、不锁；web_tavily 付费锁住
        assert_eq!(web.cells[0].lock, Some("pith"));
        assert_eq!(web.cells[1].lock, None);
        assert_eq!(paid.cells[0].lock, Some("paid"));
        assert_eq!(paid.cells[1].lock, Some("paid"));
        let tavily = &matrix.groups[7].tools[1];
        assert_eq!(tavily.name, "web_tavily");
        assert!(tavily.cells[0].locked && !tavily.cells[0].on && tavily.cells[0].lock == Some("paid"));
        assert!(tavily.cells[1].locked && !tavily.cells[1].on && tavily.cells[1].lock == Some("paid"));
        for name in ["web_paper", "web_citations", "web_paper_pdf", "web_crawl", "web_map"] {
            let tool = matrix.groups[7].tools.iter().find(|tool| tool.name == name).unwrap();
            assert_eq!(tool.cells[0].lock, Some("pith"));
            assert_eq!(tool.cells[1].lock, Some("paid"));
        }
        assert_eq!((matrix.groups[5].title.as_str(), matrix.groups[6].title.as_str()), ("图片", "音频"));
        assert_eq!(matrix.services[1].title, "阿里云百炼");
        // 云端转写：Pith 那列真实接口时能开，外部各家一直锁着；本机的照开关
        let cloud = ToolSwitches { name: engines::CLOUD_TRANSCRIBE.into(), engine: "audio".into(), title: "云端转写录音".into(),
            writes: engine_core::tool::Writes::None, cost: Cost::Metered { service: "bailian".into(), unit: "second".into(), usd_per_unit: 0.000012 },
            network: true, callers: Default::default() };
        assert_eq!(["pith", "pomelo", "claude", "other"].map(|c| lock_of(&cloud, c, true, true)), [None, None, Some("paid"), Some("paid")]);
        assert_eq!(lock_of(&cloud, "pith", true, false), Some("paid"));
        assert!(matrix.groups[6].tools[0].paid && matrix.groups[6].tools[1].cells.iter().all(|c| !c.locked));
        let wire = serde_json::to_value(&matrix).unwrap();
        assert_eq!(wire["groups"][7]["tools"][0]["cells"][0]["lock"], "pith");
        assert!(wire["groups"][7]["tools"][0]["cells"][1]["lock"].is_null());
        assert_eq!(wire["groups"][7]["tools"][1]["cells"][1]["lock"], "paid");
        assert!(paid.paid);
        assert_eq!(paid.cells[0].calls, 0);
        assert_eq!((paid.cells[1].caller.as_str(), paid.cells[1].calls), ("claude", 7));
        assert_eq!(matrix.services[0].title, "Mathpix");
        assert_eq!(matrix.services[0].spent, 0.35);
        assert_eq!(matrix.services[0].limit, 20.0);
        assert_eq!(matrix.warning.as_deref(), Some("开关文件读不了。"));
    }

    /// 现在的开关：`on` 里的工具对 `caller` 是开的
    fn switches(caller: &str, all: &[&str], on: &[&str]) -> CallerReport {
        use engine_core::callers::SwitchCell;
        let tools = all.iter().map(|name| ToolSwitches {
            name: name.to_string(), engine: "pdf".into(), title: name.to_string(),
            writes: engine_core::tool::Writes::None, cost: Cost::Free, network: false,
            callers: [(caller.to_string(), SwitchCell { on: on.contains(name), default: false })].into(),
        });
        CallerReport { callers: vec![], tools: tools.collect(), warning: None }
    }

    #[test]
    fn group_switch_rolls_back_when_engine_fails_midway() {
        let tools: Vec<String> = ["a", "b", "c", "d"].map(String::from).into();
        let empty = || CallerReport { callers: vec![], tools: vec![], warning: None };
        let mut calls = Vec::new();
        let result = switch_all("pith", &tools, true, |tool, on| {
            calls.push(format!("{tool}{}", if on { "+" } else { "-" }));
            match (tool, on) {
                ("c", true) => Err("engine 出错".into()),
                ("a", false) => Err("还是出错".into()),
                _ => Ok(empty()),
            }
        }, || Ok(switches("pith", &["a", "b", "c", "d"], &["a", "b"])));
        assert_eq!(result.unwrap_err(), "engine 出错");
        assert_eq!(calls, ["a+", "b+", "c+", "b-", "a-"]);
        let mut calls = 0;
        assert!(switch_all("pith", &tools, false, |_, _| {
            calls += 1;
            Ok(empty())
        }, || unreachable!()).unwrap().is_some());
        assert_eq!(calls, 4);
        assert!(switch_all("pith", &[], true, |_, _| unreachable!(), || unreachable!()).unwrap().is_none());
    }

    /// 回滚只改回现在还是这次写进去的那格：别的窗口这时已经关掉的（a）不再动；读不出现在的开关就都不动
    #[test]
    fn group_switch_rollback_leaves_cells_changed_by_another_window() {
        let tools: Vec<String> = ["a", "b", "c"].map(String::from).into();
        let empty = || CallerReport { callers: vec![], tools: vec![], warning: None };
        let mut calls = Vec::new();
        let result = switch_all("pith", &tools, true, |tool, on| {
            calls.push(format!("{tool}{}", if on { "+" } else { "-" }));
            if (tool, on) == ("c", true) { Err("engine 出错".into()) } else { Ok(empty()) }
        }, || Ok(switches("pith", &["a", "b", "c"], &["b"])));
        assert_eq!(result.unwrap_err(), "engine 出错");
        assert_eq!(calls, ["a+", "b+", "c+", "b-"], "a 已被别的窗口关掉，不动");
        let mut calls = Vec::new();
        let result = switch_all("pith", &tools, true, |tool, on| {
            calls.push(format!("{tool}{}", if on { "+" } else { "-" }));
            if (tool, on) == ("c", true) { Err("engine 出错".into()) } else { Ok(empty()) }
        }, || Err("开关文件读不了。".into()));
        assert_eq!(result.unwrap_err(), "engine 出错");
        assert_eq!(calls, ["a+", "b+", "c+"]);
    }

    #[test]
    fn group_switch_changes_only_unlocked_cells() {
        let dir = crate::db::tests::temp_dir("engine-group-switch");
        let ledger = dir.to_str();
        let Some(catalog) = engines::installed_for_tests(false, ledger.map(str::to_owned)) else {
            return;
        };
        let engine = catalog.engine.unwrap();
        let caller = "claude";
        engine
            .set_caller(caller, "web_extract", false, ledger)
            .unwrap();
        engine
            .set_caller(caller, "web_search", false, ledger)
            .unwrap();
        let report = set_switches(&engine, ledger, true, caller, "web", true).unwrap();
        let switch = |name| {
            report
                .tools
                .iter()
                .find(|t| t.name == name)
                .unwrap()
                .callers[caller]
                .on
        };
        assert!(switch("web_extract"));
        assert!(!switch("web_search"));

        engine
            .set_caller(caller, engines::MATHPIX, true, ledger)
            .unwrap();
        let report = engine
            .set_caller(caller, engines::MATHPIX_QUOTE, false, ledger)
            .unwrap();
        let matrix = merge(report, Err("用量读不了".into()), true, true).unwrap();
        let cell = |name| {
            matrix
                .groups
                .iter()
                .flat_map(|g| &g.tools)
                .find(|t| t.name == name)
                .unwrap()
                .cells
                .iter()
                .find(|c| c.caller == caller)
                .unwrap()
        };
        assert!(cell(engines::MATHPIX).locked && !cell(engines::MATHPIX).on);
        assert!(cell("web_extract").on);
        assert_eq!(cell("web_extract").calls, 0);
        assert!(matrix.services.is_empty());
    }
}
