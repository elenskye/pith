//! 设置里的引擎开关和用量，底和对话里的引擎工具一致。

use engine_core::callers::{Caller, CallerReport, UsageReport};
use engine_core::runtime::Engine;
use engine_core::tool::{Cost, Writes};
use serde::Serialize;

use crate::{AppState, agent, common::err, engines, plugins};

#[derive(Default, Serialize)]
pub struct Matrix {
    callers: Vec<Caller>,
    groups: Vec<Group>,
    services: Vec<Service>,
    version: Option<String>,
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
    writes: Writes,
    network: bool,
    cells: Vec<Cell>,
    usd: f64,
}

#[derive(Serialize)]
struct Cell {
    caller: String,
    on: bool,
    default: bool,
    locked: bool,
    calls: u64,
    errors: u64,
}

#[derive(Serialize)]
struct Service {
    engine: String,
    service: String,
    spent: f64,
    limit: f64,
    ask_above: f64,
}

fn merge(mut report: CallerReport, usage: UsageReport, version: String, real: bool) -> Matrix {
    let order = ["pdf", "txt", "word", "excel", "web"];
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
    let mut groups: Vec<Group> = Vec::new();
    for tool in report.tools {
        if groups
            .last()
            .is_none_or(|group| group.engine != tool.engine)
        {
            groups.push(Group {
                title: plugins::title(&plugins::of_engine(&tool.engine)),
                engine: tool.engine.clone(),
                tools: Vec::new(),
            });
        }
        let stats = usage.tools.get(&tool.name);
        let cells = report
            .callers
            .iter()
            .map(|caller| {
                let switch = tool.callers[&caller.id];
                // Pith 不给的、Pith 代调时算不了钱的：开了也用不上，锁住
                let locked = match caller.id.as_str() {
                    "pith" => !engines::app_allows(&tool.name, &tool.cost, real),
                    "pomelo" => false,
                    _ => !engines::can_bill(&tool.name, &tool.cost, real),
                };
                let counts = stats
                    .and_then(|s| s.callers.get(&caller.id))
                    .map(|w| w.last_30d)
                    .unwrap_or_default();
                Cell {
                    caller: caller.id.clone(),
                    on: switch.on && !locked,
                    default: switch.default,
                    locked,
                    calls: counts.calls,
                    errors: counts.errors,
                }
            })
            .collect();
        groups.last_mut().unwrap().tools.push(Tool {
            cells,
            usd: stats.map_or(0.0, |s| s.total.last_30d.usd),
            name: tool.name,
            title: tool.title,
            paid: matches!(tool.cost, Cost::Metered { .. }),
            writes: tool.writes,
            network: tool.network,
        });
    }
    Matrix {
        callers: report.callers,
        groups,
        services: usage
            .services
            .into_iter()
            .map(|s| Service {
                engine: s.engine,
                service: s.service,
                spent: s.last_24h_usd,
                limit: s.day_limit_usd,
                ask_above: s.ask_above_usd,
            })
            .collect(),
        version: Some(version),
        warning: report.warning,
        problem: None,
    }
}

async fn load(
    state: &AppState,
    switches: impl FnOnce(&Engine, Option<&str>) -> Result<CallerReport, String> + Send + 'static,
) -> Result<Matrix, String> {
    let real = agent::use_real_model();
    let ledger = engines::ledger_of(&state.paths.root, real);
    tauri::async_runtime::spawn_blocking(move || {
        let (engine, version) = match engines::installed() {
            Ok(found) => found,
            Err(problem) => {
                return Ok(Matrix {
                    problem: Some(problem),
                    ..Matrix::default()
                });
            }
        };
        let report = switches(&engine, ledger.as_deref())?;
        let usage = engine.usage(ledger.as_deref())?;
        Ok(merge(report, usage, version, real))
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub async fn engine_tools_matrix(state: tauri::State<'_, AppState>) -> Result<Matrix, String> {
    load(&state, Engine::callers).await
}

#[tauri::command]
pub async fn engine_tools_set(
    state: tauri::State<'_, AppState>,
    caller: String,
    target: String,
    on: bool,
) -> Result<Matrix, String> {
    load(&state, move |engine, ledger| {
        let report = engine.set_caller(&caller, &target, on, ledger)?;
        engines::refresh();
        Ok(report)
    })
    .await
}

#[tauri::command]
pub async fn engine_tools_reset(
    state: tauri::State<'_, AppState>,
    caller: Option<String>,
) -> Result<Matrix, String> {
    load(&state, move |engine, ledger| {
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
            ("web", "web_fetch"),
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
            writes: if name == "word_edit" {
                Writes::NewBytes
            } else {
                Writes::None
            },
            cost: if name == "pdf_mathpix" {
                Cost::Metered {
                    service: "Mathpix".into(),
                    unit: "page".into(),
                    usd_per_unit: 0.005,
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
            }],
        };
        let matrix = merge(report, usage, "1.3.0".into(), false);
        assert_eq!(
            matrix
                .groups
                .iter()
                .map(|g| g.engine.as_str())
                .collect::<Vec<_>>(),
            ["pdf", "txt", "word", "excel", "web", "ppt"]
        );
        assert_eq!(
            matrix.groups[1].title,
            plugins::title(&plugins::of_engine("txt"))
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
        let web = &matrix.groups[4].tools[0];
        for cells in [&paid.cells, &web.cells] {
            assert!(cells[0].locked && !cells[0].on && cells[0].default);
        }
        // 模拟时 Pith 代调不了花钱的：外部 Agent 那格也锁住；不花钱的照开关
        assert!(paid.cells[1].locked && !paid.cells[1].on);
        assert!(!web.cells[1].locked && web.cells[1].on && !web.cells[1].default);
        assert!(paid.paid && paid.network);
        assert_eq!(paid.cells[0].calls, 0);
        assert_eq!(
            (
                paid.cells[1].caller.as_str(),
                paid.cells[1].calls,
                paid.cells[1].errors
            ),
            ("claude", 7, 2)
        );
        assert_eq!(paid.usd, 1.25);
        assert_eq!(matrix.services[0].spent, 0.35);
        assert_eq!(matrix.services[0].limit, 20.0);
        assert_eq!(matrix.services[0].ask_above, 3.0);
        assert_eq!(matrix.version.as_deref(), Some("1.3.0"));
        assert_eq!(matrix.warning.as_deref(), Some("开关文件读不了。"));
    }
}
