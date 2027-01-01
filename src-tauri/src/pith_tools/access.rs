//! 各家客户端的开关、调用次数和最近连接。

use std::collections::HashMap;

use engine_core::tool::{Cost, ToolSpec, Writes};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use super::{Family, manifest, mcp, spec};
use crate::{AppState, common::err, studio, text::now_iso};
use crate::harness::perms::{self, Level};

pub(crate) fn paid(spec: &ToolSpec) -> bool {
    matches!(spec.cost, Cost::Metered { .. })
}

/// 外部各家默认关着、站主在设置里打开才给的工具：改导图的改动单（3.2.0 第 8 期，外部 Agent 默认只拿 Markdown 那个）、
/// 改文献库的几个（3.4.0 第 2 期）。计费联网工具也默认关着，见 [`enabled`]
const OPT_IN: [&str; 8] = [
    "pith_map_patch",
    "pith_library_update",
    "pith_library_tag",
    "pith_library_collect",
    "pith_library_merge",
    "pith_library_trash",
    "pith_library_complete",
    "pith_library_add",
];

/// Pith 自己的对话默认不给、站主打开才给的只读工具：对话的工具预算留给常用的，盘点多半是外部 Agent 做
const OUTSIDE: [&str; 1] = ["pith_library_list"];

/// 普通开关的默认值。Pith 的写工具单独读权限档。
fn enabled(spec: &ToolSpec, family: Family, setting: Option<bool>) -> bool {
    let name = spec.name.as_str();
    setting.unwrap_or_else(|| {
        if family == Family::Pith {
            !OUTSIDE.contains(&name)
        } else {
            !paid(spec) && !OPT_IN.contains(&name)
        }
    })
}

/// 会改东西的（MCP 的 `readOnlyHint`）：交回新文件的，和改文献库的
pub(crate) fn writes(spec: &ToolSpec) -> bool {
    spec.effects.writes != Writes::None || super::LIBRARY_WRITES.contains(&spec.name.as_str())
}

/// 同样的参数再调一次，结果和只调一次一样：回话丢了可以放心重试。
/// 加文献再调一次会认出已在库里的。中间别人又改过的，改笔记、对话摘要、技能靠 `rev` 挡
const REPEATABLE: [&str; 6] = ["pith_save_note", "pith_save_skill", "pith_save_chat", "pith_merge_notes", "pith_supersede", "pith_library_add"];

/// MCP 的工具标注。四样都写明：规范里 `destructiveHint` 不写就当真，客户端会把存笔记也当成破坏性操作去拦。
/// 破坏性的只有撤不掉的，和文献库的合并、删除
pub(crate) fn annotations(spec: &ToolSpec) -> serde_json::Value {
    let name = spec.name.as_str();
    let writes = writes(spec);
    let lost = matches!(name, "pith_library_merge" | "pith_library_trash") || perms::managed(name) == Some(perms::Undo::None);
    serde_json::json!({
        "readOnlyHint": !writes,
        "destructiveHint": writes && lost,
        "idempotentHint": !writes && !paid(spec) || REPEATABLE.contains(&name),
        "openWorldHint": spec.effects.network,
    })
}

/// 没读设置时这一家开着的（工具箱的默认；App 里照设置取 [`enabled_tools`]）
pub(crate) fn defaults(family: Family) -> Vec<&'static ToolSpec> {
    let saved = perms::Saved::new();
    manifest().iter().filter(|spec| {
        if family == Family::Pith && let Some(undo) = perms::managed(&spec.name) {
            return perms::level_of(&saved, &spec.name, undo) != Level::Never;
        }
        enabled(spec, family, None)
    }).collect()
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
    let saved = (family == Family::Pith).then(|| crate::chat::perms::load_in(c));
    Ok(manifest()
        .iter()
        .filter(|spec| {
            if let Some(saved) = &saved && let Some(undo) = perms::managed(&spec.name) {
                return perms::level_of(saved, &spec.name, undo) != Level::Never;
            }
            enabled(spec, family, settings.get(&spec.name).copied())
        })
        .collect())
}

pub(super) fn allow_call(c: &Connection, family: Family, spec: &ToolSpec) -> Result<bool, String> {
    if family == Family::Pith && let Some(undo) = perms::managed(&spec.name) {
        return Ok(perms::level_of(&crate::chat::perms::load_in(c), &spec.name, undo) == Level::Auto);
    }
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
    groups: Vec<Group>,
    command: String,
    args: Vec<&'static str>,
}

/// 设置页里的一类工具（能整类折起来）
#[derive(Serialize)]
struct Group {
    title: &'static str,
    tools: Vec<ToolRow>,
}

/// 各类的名字，按设置页里的顺序
const GROUPS: [&str; 7] = ["脉", "对话和技能", "文献库", "导图", "报告和排版", "联网", "实验"];

/// 工具归哪一类（`GROUPS` 里的下标）：按名字的前缀分，剩下的是脉
fn group_of(name: &str) -> usize {
    const CHAT: [&str; 6] = ["pith_save_chat", "pith_unsorted_chats", "pith_save_skill", "pith_skills", "chat_preset", "project_init"];
    match name {
        n if CHAT.contains(&n) => 1,
        n if n.starts_with("pith_library_") || matches!(n, "pith_citation" | "pith_annotations") => 2,
        n if n.starts_with("pith_map_") => 3,
        n if n.starts_with("pith_report_") || n.starts_with("pith_format_") || n.starts_with("pith_deck") || n == "deck_draft" => 4,
        n if n.starts_with("pith_web_") => 5,
        n if n.starts_with("pith_lab_") => 6,
        _ => 0,
    }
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
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<Level>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto: Option<bool>,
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
    let kinds = Family::ALL;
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
    let saved = crate::chat::perms::load_in(c);
    let cell = |family: Family, name: &str, spec: Option<&ToolSpec>| {
        let slug = family.slug();
        let (setting, calls) = settings.get(&(slug.into(), name.into())).copied().unwrap_or_default();
        let permission = (family == Family::Pith).then(|| perms::managed(name)).flatten();
        let level = permission.map(|undo| perms::level_of(&saved, name, undo));
        Cell {
            family: slug,
            enabled: level.map_or_else(|| spec.is_some_and(|spec| enabled(spec, family, setting)), |l| l != Level::Never),
            calls, level,
            auto: permission.map(|undo| perms::allowed(undo, Level::Auto)),
        }
    };
    let tools = manifest().iter().map(|spec| ToolRow {
        name: &spec.name,
        title: &spec.title,
        paid: paid(spec),
        cells: kinds.iter().map(|&family| cell(family, &spec.name, Some(spec))).collect(),
    });
    // 只有 Pith 自己的对话里有的三样，排在「对话和技能」后面
    let chat = ["chat_preset", "project_init", "deck_draft"].into_iter().map(|name| ToolRow {
        name,
        title: perms::label(name),
        paid: false,
        cells: vec![cell(Family::Pith, name, None)],
    });
    let mut groups: Vec<Group> = GROUPS.iter().map(|&title| Group { title, tools: Vec::new() }).collect();
    for row in tools.chain(chat) {
        groups[group_of(row.name)].tools.push(row);
    }
    let (command, args) = mcp::launch(&studio::resolve(c, data))?;
    Ok(Matrix { families, groups, command: command.to_string_lossy().into_owned(), args })
}

#[tauri::command(async)]
pub fn pith_tools_matrix(state: tauri::State<AppState>) -> Result<Matrix, String> {
    state.with_db(|c| matrix(c, &state.paths.root))
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Setting {
    Switch(bool),
    Permission(Level),
}

#[tauri::command(async)]
pub fn pith_tools_set(
    state: tauri::State<AppState>,
    family: String,
    tool: String,
    value: Setting,
) -> Result<Matrix, String> {
    set(&state, &family, &tool, value)
}

pub(crate) fn set(
    state: &AppState,
    family: &str,
    tool: &str,
    value: Setting,
) -> Result<Matrix, String> {
    let family = Family::ALL.into_iter().find(|f| f.slug() == family).ok_or("找不到这个客户端。")?;
    let permission = family == Family::Pith && perms::managed(tool).is_some();
    state.with_db(|c| {
        match value {
            Setting::Permission(level) if permission => crate::chat::perms::set_in(c, tool, level)?,
            Setting::Switch(on) if !permission && spec(tool).is_some() => {
                c.execute(
                    "INSERT INTO tool_access (family, tool, enabled) VALUES (?1, ?2, ?3)
                     ON CONFLICT(family, tool) DO UPDATE SET enabled = excluded.enabled",
                    params![family.slug(), tool, on],
                ).map_err(err)?;
            }
            _ => return Err("找不到这个工具或设置。".into()),
        }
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
