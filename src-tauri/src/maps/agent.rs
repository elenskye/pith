//! Agent 读、改导图（3.2.0 第 8 期）：`pith_map_read`、`pith_map_edit`（Markdown）、`pith_map_patch`（改动单）背后的事。
//! 改都在写锁里读正本、合并、整份写回（`notes::commit_files` 拍快照、记日志，日志里「撤销这一回」）。

use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use serde_json::Value;

use super::ojson::Json;
use super::{
    MapDoc, ReadError, entry_by, markdown, patch, sources, stamp, tree, unique_name, validate,
    validate_sheets, write_by,
};
use crate::Studio;
use crate::notes::WriteGuard;

pub use super::markdown::Changes;
pub use super::patch::OpError;

/// 新导图能用的结构（中心主题的 structureClass）
const STRUCTURES: [(&str, &str); 8] = [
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
    pub id: String,
    /// 第几张（从 1 起）
    pub sheet: usize,
    pub sheets: Vec<String>,
    /// 挂着的原文（key），顺序就是编号
    pub sources: Vec<String>,
    pub markdown: String,
    pub rev: String,
}

fn load(
    studio: &Studio,
    name: &str,
    sheet: Option<usize>,
    allow_legacy: bool,
) -> Result<(MapDoc, Json, usize), ReadError> {
    let doc = match super::read(studio, name) {
        Ok(mut doc) => {
            doc.name = super::actual_name(studio, &doc.name)?;
            doc
        }
        Err(ReadError::Missing) if allow_legacy => {
            // 顶层单个 JSON 只供读取，已有文件夹正本优先。
            let name = super::clean_name(name).map_err(ReadError::Invalid)?;
            let failed = |e| ReadError::Failed(format!("读不了导图：{e}"));
            let entries = match std::fs::read_dir(super::dir(studio)) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(ReadError::Missing),
                Err(e) => return Err(failed(e)),
            };
            let file = entries.flatten().find(|e| {
                let path = e.path();
                path.file_stem().is_some_and(|n| n == name.as_str())
                    && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("json"))
                    && e.file_type().is_ok_and(|t| t.is_file())
            }).ok_or(ReadError::Missing)?;
            let rel = format!("Maps/{}", file.file_name().to_string_lossy());
            let (path, meta) = super::checked(studio, &rel, false).map_err(failed)?.ok_or(ReadError::Missing)?;
            let mut content = String::new();
            super::open_checked(&path, &meta).and_then(|mut f| f.read_to_string(&mut content)).map_err(failed)?;
            MapDoc { name, stamp: stamp(&content), content }
        }
        Err(e) => return Err(e),
    };
    let sheets = validate(&doc.content).map_err(ReadError::Failed)?;
    let n = sheets.as_arr().expect("校验过").len();
    let i = sheet.unwrap_or(1);
    if i == 0 || i > n {
        return Err(ReadError::Invalid(format!("这张导图只有 {n} 张画布。")));
    }
    Ok((doc, sheets, i - 1))
}

fn rev(studio: &Studio, doc: &MapDoc, sheet: &Json, i: usize) -> String {
    let path = super::dir(studio).join(&doc.name);
    stamp(&format!("{}\0{}:{i}:{}", path.display(), doc.stamp, tree::id(sheet)))
}

fn titles(sheets: &Json) -> Vec<String> {
    sheets
        .as_arr()
        .into_iter()
        .flatten()
        .map(|s| tree::title(s).to_string())
        .collect()
}

pub fn read(studio: &Studio, name: &str, sheet: Option<usize>) -> Result<Sheet, ReadError> {
    let (doc, sheets, i) = load(studio, name, sheet, true)?;
    let s = &sheets.as_arr().expect("校验过")[i];
    Ok(Sheet {
        rev: rev(studio, &doc, s, i),
        map: doc.name,
        id: tree::id(s).to_string(),
        sheet: i + 1,
        sheets: titles(&sheets),
        sources: sources::attached(s),
        markdown: markdown::render(s),
    })
}

pub fn attached(
    studio: &Studio,
    name: &str,
    sheet: Option<usize>,
) -> Result<Vec<String>, ReadError> {
    let (_, sheets, i) = load(studio, name, sheet, true)?;
    Ok(sources::attached(&sheets.as_arr().expect("校验过")[i]))
}

pub struct Target<'a> {
    pub name: &'a str,
    pub sheet: Option<usize>,
    pub rev: Option<&'a str>,
    pub(crate) scope: Option<&'a super::ai::Scope<'a>>,
}

#[derive(Debug)]
pub enum ChangeError {
    Read(ReadError),
    Stale,
    Failed(String),
}

/// 改一张画布：`f` 交回改过的画布；没变就不写
fn change<E>(
    data: &Path,
    studio: &Studio,
    target: Target<'_>,
    author: (&str, &str),
    stop: &AtomicBool,
    f: impl FnOnce(&Json) -> Result<Json, E>,
    wrap: impl Fn(ChangeError) -> E,
) -> Result<Option<String>, E> {
    let fail = |e| wrap(ChangeError::Failed(e));
    let _guard = WriteGuard::take_unless(studio, stop).map_err(fail)?;
    let (doc, mut sheets, i) =
        load(studio, target.name, target.sheet, false).map_err(|e| wrap(ChangeError::Read(e)))?;
    let list = sheets.as_arr_mut().expect("校验过");
    if let Some(scope) = target.scope {
        scope.check_sheet(&doc.name, tree::id(&list[i])).map_err(|e| wrap(ChangeError::Read(ReadError::Invalid(e))))?;
    }
    if target
        .rev
        .is_some_and(|old| old != rev(studio, &doc, &list[i], i))
    {
        return Err(wrap(ChangeError::Stale));
    }
    let next = f(&list[i])?;
    if next == list[i] {
        return Ok(None);
    }
    list[i] = next;
    validate_sheets(&sheets).map_err(fail)?;
    let text = sheets.dump();
    let entry = entry_by(&doc.name, "edit", author).map_err(fail)?;
    let log_id = entry.id.clone();
    if target.scope.is_some_and(|scope| scope.cancel.load(Ordering::SeqCst)) {
        return Err(wrap(ChangeError::Read(ReadError::Invalid("停了。".into()))));
    }
    write_by(
        data,
        studio,
        &doc.name,
        &text,
        true,
        entry,
        true,
        stop,
    )
    .map_err(fail)?;
    if let Some(scope) = target.scope {
        scope.room.wrote(stamp(&text));
    }
    Ok(Some(log_id))
}

#[derive(Debug)]
pub enum EditError {
    /// 交回的 Markdown 有错（每处带行号）
    Rejected(Vec<String>),
    Change(ChangeError),
}

/// 照 Markdown 改一张画布，交回改了几处、写没写（测试用；工具走 [`edit_attaching`]）
#[cfg(test)]
pub fn edit(
    data: &Path,
    studio: &Studio,
    target: Target<'_>,
    md: &str,
    author: (&str, &str),
) -> Result<(Changes, Option<String>), EditError> {
    edit_attaching(data, studio, target, md, &[], author, &crate::notes::NEVER).map(|(c, _, log)| (c, log))
}

/// 画布上挂原文（3.4.0 第 6 期，外部 Agent 跑初始化用）：`keys` 追加在已挂的后面，已挂的不重复。交回新挂了几本
fn attach(sheet: &mut Json, keys: &[String]) -> usize {
    let mut list = sources::attached(sheet);
    let before = list.len();
    for k in keys {
        if !list.contains(k) {
            list.push(k.clone());
        }
    }
    let added = list.len() - before;
    if added > 0 {
        tree::set_pith(sheet, "sources", Some(Json::Arr(list.into_iter().map(Json::str).collect())));
    }
    added
}

/// 照 Markdown 改一张画布，顺带挂上 `keys` 这几本原文（调用的一方先核过能挂）。交回改了几处、新挂了几本、写没写
pub fn edit_attaching(
    data: &Path,
    studio: &Studio,
    target: Target<'_>,
    md: &str,
    keys: &[String],
    author: (&str, &str),
    stop: &AtomicBool,
) -> Result<(Changes, usize, Option<String>), EditError> {
    if target.rev.is_none() {
        return Err(EditError::Change(ChangeError::Read(ReadError::Invalid(
            "请交回读取这张画布时的 rev。".into(),
        ))));
    }
    let mut out = Changes::default();
    let mut attached = 0;
    let written = change(
        data,
        studio,
        target,
        author,
        stop,
        |s| {
            let (mut next, c) = markdown::merge(s, md).map_err(EditError::Rejected)?;
            attached = attach(&mut next, keys);
            out = c;
            Ok(next)
        },
        EditError::Change,
    )?;
    Ok((out, attached, written))
}

/// 照 Markdown 新建一张导图；名字撞了加「 2」。交回导图名（测试用；工具走 [`create_attaching`]）
#[cfg(test)]
pub fn create(
    data: &Path,
    studio: &Studio,
    name: &str,
    md: &str,
    structure: Option<&str>,
    palette: Option<&str>,
    author: (&str, &str),
) -> Result<(String, Changes, String), EditError> {
    create_attaching(data, studio, name, md, structure, palette, &[], author, &crate::notes::NEVER)
}

/// 新建，第一张画布挂上 `keys` 这几本原文（调用的一方先核过能挂）
#[allow(clippy::too_many_arguments)]
pub fn create_attaching(
    data: &Path,
    studio: &Studio,
    name: &str,
    md: &str,
    structure: Option<&str>,
    palette: Option<&str>,
    keys: &[String],
    author: (&str, &str),
    stop: &AtomicBool,
) -> Result<(String, Changes, String), EditError> {
    let fail = |e| EditError::Change(ChangeError::Failed(e));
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
    let mut sheet = Json::Obj(vec![
        ("id".into(), Json::str(tree::new_id())),
        ("class".into(), Json::str("sheet")),
        ("title".into(), Json::str("画布 1")),
        ("rootTopic".into(), root),
    ]);
    if let Some(palette) = palette {
        if !matches!(palette, "ink" | "branches") {
            return Err(EditError::Rejected(vec![
                "配色只能是 ink 或 branches。".into(),
            ]));
        }
        tree::set_pith(&mut sheet, "palette", Some(Json::str(palette)));
    }
    let (mut sheet, changes) = markdown::merge(&sheet, md).map_err(EditError::Rejected)?;
    attach(&mut sheet, keys);
    let sheets = Json::Arr(vec![sheet]);
    validate_sheets(&sheets).map_err(fail)?;
    let text = sheets.dump();
    let _guard = WriteGuard::take_unless(studio, stop).map_err(fail)?;
    let name = unique_name(studio, name).map_err(fail)?;
    let entry = entry_by(&name, "create", author).map_err(fail)?;
    let log_id = entry.id.clone();
    write_by(
        data,
        studio,
        &name,
        &text,
        false,
        entry,
        true,
        stop,
    )
    .map_err(fail)?;
    Ok((name, changes, log_id))
}

#[derive(Debug)]
pub enum PatchError {
    Rejected(Vec<OpError>),
    Change(ChangeError),
}

/// 照改动单改一张画布：有一条不行整单不要；交回写没写（全是不改的操作时不写）
pub fn patch(
    data: &Path,
    studio: &Studio,
    target: Target<'_>,
    ops: &[Value],
    author: (&str, &str),
    stop: &AtomicBool,
) -> Result<Option<String>, PatchError> {
    change(
        data,
        studio,
        target,
        author,
        stop,
        |s| patch::apply(s, ops).map_err(PatchError::Rejected),
        PatchError::Change,
    )
}
