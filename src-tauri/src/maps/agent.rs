//! Agent 读、改导图（3.2.0 第 8 期）：`pith_map_read`、`pith_map_edit`（Markdown）、`pith_map_patch`（改动单）背后的事。
//! 改都在写锁里读正本、合并、整份写回（`notes::commit_files` 拍快照、记日志，日志里「撤销这一回」）。

use std::fs;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use super::ojson::Json;
use super::{
    CONTENT, MapInfo, clean_name, dir, entry_by, folder, markdown, patch, sources, tree, validate,
    write_by,
};
use crate::Studio;
use crate::notes::WriteGuard;

pub use super::markdown::Changes;
pub use super::patch::OpError;

/// 新导图能用的结构（中心主题的 structureClass）
pub const STRUCTURES: [(&str, &str); 8] = [
    ("right", "org.xmind.ui.logic.right"),
    ("left", "org.xmind.ui.logic.left"),
    ("map", "org.xmind.ui.map.unbalanced"),
    ("org", "org.xmind.ui.org-chart.down"),
    ("brace", "org.xmind.ui.brace.right"),
    ("time", "org.xmind.ui.timeline.through.vertical"),
    ("timeline", "org.xmind.ui.timeline.horizontal"),
    ("fish", "org.xmind.ui.fishbone.leftHeaded"),
];

#[derive(Debug, Serialize)]
pub struct Sheet {
    pub map: String,
    /// 第几张（从 1 起）
    pub sheet: usize,
    pub sheets: Vec<String>,
    /// 挂着的原文（key），顺序就是编号
    pub sources: Vec<String>,
    pub markdown: String,
}

fn load(studio: &Studio, name: &str) -> Result<(String, Json), String> {
    let name = clean_name(name)?;
    let text = fs::read_to_string(folder(studio, &name)?.join(CONTENT))
        .map_err(|_| format!("没有叫「{name}」的导图。"))?;
    validate(&text)?;
    Ok((text.clone(), Json::parse(&text)?))
}

fn pick(sheets: &Json, sheet: Option<usize>) -> Result<usize, String> {
    let n = sheets.as_arr().map_or(0, Vec::len);
    let i = sheet.unwrap_or(1);
    if i == 0 || i > n {
        return Err(format!("没有第 {i} 张画布：这张导图有 {n} 张。"));
    }
    Ok(i - 1)
}

fn titles(sheets: &Json) -> Vec<String> {
    sheets
        .as_arr()
        .into_iter()
        .flatten()
        .map(|s| tree::title(s).to_string())
        .collect()
}

pub fn list(studio: &Studio) -> Result<Vec<MapInfo>, String> {
    super::list(studio)
}

pub fn read(studio: &Studio, name: &str, sheet: Option<usize>) -> Result<Sheet, String> {
    let (_, sheets) = load(studio, name)?;
    let i = pick(&sheets, sheet)?;
    let s = &sheets.as_arr().expect("validate 查过")[i];
    Ok(Sheet {
        map: clean_name(name)?,
        sheet: i + 1,
        sheets: titles(&sheets),
        sources: sources::attached(s),
        markdown: markdown::render(s),
    })
}

/// 改一张画布：`f` 交回改过的画布；没变就不写
fn change<E>(
    data: &Path,
    studio: &Studio,
    name: &str,
    sheet: Option<usize>,
    client: &str,
    f: impl FnOnce(&Json) -> Result<Json, E>,
    wrap: impl Fn(String) -> E,
) -> Result<bool, E> {
    let name = clean_name(name).map_err(&wrap)?;
    let _guard = WriteGuard::take(studio).map_err(&wrap)?;
    let (_, mut sheets) = load(studio, &name).map_err(&wrap)?;
    let i = pick(&sheets, sheet).map_err(&wrap)?;
    let list = sheets.as_arr_mut().expect("validate 查过");
    let next = f(&list[i])?;
    if next == list[i] {
        return Ok(false);
    }
    list[i] = next;
    let text = sheets.dump();
    validate(&text).map_err(&wrap)?;
    write_by(
        data,
        studio,
        &name,
        &text,
        true,
        entry_by(&name, "edit", client).map_err(&wrap)?,
    )
    .map_err(&wrap)?;
    Ok(true)
}

#[derive(Debug)]
pub enum EditError {
    /// 交回的 Markdown 有错（每处带行号）
    Rejected(Vec<String>),
    Failed(String),
}

/// 照 Markdown 改一张画布，交回改了几处、写没写
pub fn edit(
    data: &Path,
    studio: &Studio,
    name: &str,
    sheet: Option<usize>,
    md: &str,
    client: &str,
) -> Result<(Changes, bool), EditError> {
    let mut out = Changes::default();
    let written = change(
        data,
        studio,
        name,
        sheet,
        client,
        |s| {
            let (next, c) = markdown::merge(s, md).map_err(EditError::Rejected)?;
            out = c;
            Ok(next)
        },
        EditError::Failed,
    )?;
    Ok((out, written))
}

/// 照 Markdown 新建一张导图；名字撞了加「 2」。交回导图名
pub fn create(
    data: &Path,
    studio: &Studio,
    name: &str,
    md: &str,
    structure: Option<&str>,
    client: &str,
) -> Result<String, EditError> {
    let base = clean_name(name).map_err(EditError::Failed)?;
    let class = match structure {
        None => STRUCTURES[0].1,
        Some(s) => STRUCTURES
            .iter()
            .find(|(k, _)| *k == s)
            .map(|(_, c)| *c)
            .ok_or_else(|| {
                EditError::Rejected(vec![format!(
                    "没有「{s}」这种结构：{}。",
                    STRUCTURES.map(|(k, _)| k).join("、")
                )])
            })?,
    };
    let mut root = tree::new_topic(&tree::new_id(), "中心主题");
    root.set("structureClass", Json::str(class));
    let sheet = Json::Obj(vec![
        ("id".into(), Json::str(tree::new_id())),
        ("class".into(), Json::str("sheet")),
        ("title".into(), Json::str("画布 1")),
        ("rootTopic".into(), root),
    ]);
    let (sheet, _) = markdown::merge(&sheet, md).map_err(EditError::Rejected)?;
    let text = Json::Arr(vec![sheet]).dump();
    let _guard = WriteGuard::take(studio).map_err(EditError::Failed)?;
    let mut name = base.clone();
    let mut n = 1;
    while fs::symlink_metadata(dir(studio).join(&name)).is_ok() {
        n += 1;
        name = clean_name(&format!("{base} {n}")).map_err(EditError::Failed)?;
    }
    write_by(
        data,
        studio,
        &name,
        &text,
        false,
        entry_by(&name, "create", client).map_err(EditError::Failed)?,
    )
    .map_err(EditError::Failed)?;
    Ok(name)
}

#[derive(Debug)]
pub enum PatchError {
    Rejected(Vec<OpError>),
    Failed(String),
}

/// 照改动单改一张画布：有一条不行整单不要；交回写没写（全是不改的操作时不写）
pub fn patch(
    data: &Path,
    studio: &Studio,
    name: &str,
    sheet: Option<usize>,
    ops: &[Value],
    client: &str,
) -> Result<bool, PatchError> {
    change(
        data,
        studio,
        name,
        sheet,
        client,
        |s| patch::apply(s, ops).map_err(PatchError::Rejected),
        PatchError::Failed,
    )
}
