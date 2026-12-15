//! 各家客户端的开关、调用次数和最近连接。

use std::collections::HashMap;

use engine_core::tool::{Cost, ToolSpec, Writes};
use rusqlite::{Connection, params};
use serde::Serialize;

use super::{Family, manifest, mcp, spec};
use crate::{AppState, common::err, studio, text::now_iso};

pub(crate) fn paid(spec: &ToolSpec) -> bool {
    matches!(spec.cost, Cost::Metered { .. })
}

/// 外部各家默认关着、站主在设置里打开才给的工具：改导图的改动单（3.2.0 第 8 期，外部 Agent 默认只拿 Markdown 那个）、
/// 改文献库的六个（3.4.0 第 2 期）。花钱的（`pith_web_search`）也默认关着，见 [`enabled`]
const OPT_IN: [&str; 7] = [
    "pith_map_patch",
    "pith_library_update",
    "pith_library_tag",
    "pith_library_collect",
    "pith_library_merge",
    "pith_library_trash",
    "pith_library_complete",
];

/// Pith 自己的对话默认关着的：存对话摘要是给外部各家的（Pith 自己的对话存全文）
const PITH_OFF: [&str; 1] = ["pith_save_chat"];

/// 默认：外部各家不给花钱的和 [`OPT_IN`]；Pith 自己的对话除了 [`PITH_OFF`] 全给（写的经对话的权限，花钱的经对话的确认卡）
fn enabled(spec: &ToolSpec, family: Family, setting: Option<bool>) -> bool {
    let name = spec.name.as_str();
    setting.unwrap_or_else(|| {
        if family == Family::Pith {
            !PITH_OFF.contains(&name)
        } else {
            !paid(spec) && !OPT_IN.contains(&name)
        }
    })
}

/// 会改东西的（MCP 的 `readOnlyHint`）：交回新文件的，和改文献库的
pub(crate) fn writes(spec: &ToolSpec) -> bool {
    spec.effects.writes != Writes::None || super::LIBRARY_WRITES.contains(&spec.name.as_str())
}

/// 没读设置时这一家开着的（工具箱的默认；App 里照设置取 [`enabled_tools`]）
pub(crate) fn defaults(family: Family) -> Vec<&'static ToolSpec> {
    manifest().iter().filter(|spec| enabled(spec, family, None)).collect()
}

/// 这一家开着的 Pith 自有工具：MCP 列给这一家的、Pith 自己的对话里给模型的（`Family::Pith`）都是这一份
pub(crate) fn enabled_tools(
    c: &Connection,
    family: Family,
) -> Result<Vec<&'static ToolSpec>, String> {
    let mut stmt = c
        .prepare("SELECT tool, enabled FROM tool_access WHERE family = ?1")
        .map_err(err)?;
    let settings = stmt
        .query_map([family.slug()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
        })
        .map_err(err)?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(err)?;
    Ok(manifest()
        .iter()
        .filter(|spec| enabled(spec, family, settings.get(&spec.name).copied()))
        .collect())
}

pub(super) fn allow_call(c: &Connection, family: Family, spec: &ToolSpec) -> Result<bool, String> {
    // 和开关的读写由同一条 SQL 串行，接受这次调用的同时计数。
    c.execute(
        "INSERT INTO tool_calls (family, tool, calls, last_at)
         SELECT ?1, ?2, 1, ?3
         WHERE COALESCE((SELECT enabled FROM tool_access WHERE family = ?1 AND tool = ?2), ?4) <> 0
         ON CONFLICT(family, tool) DO UPDATE SET calls = calls + 1, last_at = excluded.last_at",
        params![family.slug(), spec.name, now_iso(), enabled(spec, family, None)],
    )
    .map(|count| count != 0)
    .map_err(err)
}

pub(super) fn record_client(c: &Connection, family: Family, name: &str) -> Result<(), String> {
    c.execute(
        "INSERT INTO tool_clients (family, name, first_at, last_at) VALUES (?1, ?2, ?3, ?3)
         ON CONFLICT(family) DO UPDATE SET name = excluded.name, last_at = excluded.last_at",
        params![family.slug(), name, now_iso()],
    )
    .map_err(err)?;
    Ok(())
}

#[derive(Serialize)]
pub struct Matrix {
    families: Vec<FamilyRow>,
    tools: Vec<ToolRow>,
    command: String,
}

#[derive(Serialize)]
struct FamilyRow {
    slug: &'static str,
    label: &'static str,
    seen: bool,
    client: Option<String>,
}

#[derive(Serialize)]
struct ToolRow {
    name: &'static str,
    title: &'static str,
    paid: bool,
    cells: Vec<Cell>,
}

#[derive(Serialize)]
struct Cell {
    family: &'static str,
    enabled: bool,
    calls: i64,
}

fn matrix(c: &Connection, data: &std::path::Path) -> Result<Matrix, String> {
    let mut clients = c
        .prepare("SELECT family, name FROM tool_clients")
        .map_err(err)?;
    let clients = clients
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(err)?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(err)?;
    let kinds: Vec<Family> = Family::ALL.into_iter().filter(|f| *f != Family::Pith).collect();
    let families: Vec<_> = kinds
        .iter()
        .map(|&f| FamilyRow {
            slug: f.slug(),
            label: f.label(),
            seen: clients.contains_key(f.slug()),
            client: clients.get(f.slug()).cloned(),
        })
        .collect();
    let mut settings = c
        .prepare(
            "SELECT family, tool, enabled, COALESCE(calls, 0)
         FROM tool_access FULL OUTER JOIN tool_calls USING (family, tool)",
        )
        .map_err(err)?;
    let settings = settings
        .query_map([], |r| {
            Ok((
                (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                (r.get::<_, Option<bool>>(2)?, r.get::<_, i64>(3)?),
            ))
        })
        .map_err(err)?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(err)?;
    let tools = manifest()
        .iter()
        .map(|spec| ToolRow {
            name: &spec.name,
            title: &spec.title,
            paid: paid(spec),
            cells: families
                .iter()
                .zip(&kinds)
                .map(|(f, &family)| {
                    let (setting, calls) = settings
                        .get(&(f.slug.into(), spec.name.clone()))
                        .copied()
                        .unwrap_or_default();
                    Cell {
                        family: f.slug,
                        enabled: enabled(spec, family, setting),
                        calls,
                    }
                })
                .collect(),
        })
        .collect();
    let command = mcp::wrapper_path(&studio::resolve(c, data))?
        .to_string_lossy()
        .into_owned();
    Ok(Matrix {
        families,
        tools,
        command,
    })
}

#[tauri::command(async)]
pub fn pith_tools_matrix(state: tauri::State<AppState>) -> Result<Matrix, String> {
    state.with_db(|c| matrix(c, &state.paths.root))
}

#[tauri::command(async)]
pub fn pith_tools_set(
    state: tauri::State<AppState>,
    family: String,
    tool: String,
    enabled: bool,
) -> Result<Matrix, String> {
    set(&state, &family, &tool, enabled)
}

pub(super) fn set(
    state: &AppState,
    family: &str,
    tool: &str,
    enabled: bool,
) -> Result<Matrix, String> {
    if !Family::ALL
        .iter()
        .any(|f| *f != Family::Pith && f.slug() == family)
        || spec(tool).is_none()
    {
        return Err("找不到这个客户端或工具。".into());
    }
    state.with_db(|c| {
        c.execute(
            "INSERT INTO tool_access (family, tool, enabled) VALUES (?1, ?2, ?3)
             ON CONFLICT(family, tool) DO UPDATE SET enabled = excluded.enabled",
            params![family, tool, enabled],
        )
        .map_err(err)?;
        matrix(c, &state.paths.root)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metered_tools_default_off() {
        let mut spec = manifest()[0].clone();
        assert!(enabled(&spec, Family::Claude, None));
        assert!(!enabled(&spec, Family::Claude, Some(false)));
        spec.cost = Cost::Metered {
            service: "test".into(),
            unit: "page".into(),
            usd_per_unit: 0.01,
        };
        assert!(!enabled(&spec, Family::Claude, None));
        assert!(enabled(&spec, Family::Claude, Some(true)));
    }

    #[test]
    fn map_patch_is_opt_in_for_outside_agents() {
        let patch = spec("pith_map_patch").unwrap();
        let edit = spec("pith_map_edit").unwrap();
        for family in Family::ALL.into_iter().filter(|f| *f != Family::Pith) {
            assert!(!enabled(patch, family, None));
            assert!(enabled(patch, family, Some(true)));
            assert!(enabled(edit, family, None));
        }
        assert!(enabled(patch, Family::Pith, None));
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE tool_access (family TEXT, tool TEXT, enabled INTEGER, PRIMARY KEY (family, tool));").unwrap();
        let names: Vec<_> = enabled_tools(&c, Family::Claude).unwrap().into_iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"pith_map_edit") && !names.contains(&"pith_map_patch"));
    }

    #[test]
    fn write_flag_comes_from_manifest() {
        let mut tool = spec("pith_save_chat").unwrap().clone();
        assert!(writes(&tool));
        tool.effects.writes = Writes::None;
        assert!(!writes(&tool));
    }
}
