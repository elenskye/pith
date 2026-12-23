//! 实验页用的命令：一览、打开、改名、删、导出。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use serde::Serialize;
use serde_json::Value;
use tauri::State;

use super::{CANVAS, LabError, Pair, Problem, Refused, TREE, anchor, check, net, snap, spec};
use crate::notes::{self, LogEntry, Saved, WriteGuard};
use crate::{AppState, Studio};

const GONE: &str = "这个实验不在了。";
const HTML_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Serialize)]
pub struct LabInfo {
    /// 没有的是空的
    pub(super) id: String,
    pub(super) name: String,
    pub(super) title: String,
    pub(super) kind: Option<String>,
    /// 两份里较晚的
    pub(super) modified: String,
}

#[derive(Debug, Serialize)]
pub struct LabDoc {
    pub(super) name: String,
    pub(super) rev: String,
    pub(super) title: String,
    pub(super) goal: String,
    /// 过了检查才有这两份：声明是检查器认出来的规整样子（去了首尾空白、归了档），外壳和检查器用的才是同一组；代码是原样字节
    pub(super) spec: Option<String>,
    pub(super) canvas: Option<String>,
    pub(super) problems: Vec<Problem>,
}

fn said(error: LabError) -> String {
    match error {
        LabError::Missing => GONE.into(),
        LabError::Stale => "实验刚改过。".into(),
        LabError::Invalid(e) | LabError::Failed(e) => e,
        _ => "没做成，请重试。".into(),
    }
}

/// 磁盘上的名字；名字不合规、没有、只剩空文件夹的都是不在
fn find(studio: &Studio, name: &str) -> Result<Option<String>, String> {
    let name = match super::actual(studio, name) {
        Ok(Some(name)) => name,
        Ok(None) | Err(LabError::Invalid(_)) => return Ok(None),
        Err(e) => return Err(said(e)),
    };
    let empty = matches!(Pair::load(studio, &name), Ok(pair) if pair.is_empty());
    Ok((!empty).then_some(name))
}

/// 声明里的一句话，没过检查的也尽量取
fn word(spec: Option<&str>, key: &str) -> String {
    let json: Value = spec.and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
    json[key].as_str().unwrap_or_default().trim().to_string()
}

fn or_name(title: String, name: &str) -> String {
    if title.trim().is_empty() { name.into() } else { title }
}

fn spec_text(studio: &Studio, name: &str) -> Option<String> {
    super::part(studio, name, check::SPEC, spec::SPEC_BYTES).ok().flatten()
}

pub(super) fn entries(studio: &Studio) -> Result<Vec<LabInfo>, String> {
    let mut all: Vec<(SystemTime, LabInfo)> = super::list(studio).map_err(said)?.into_iter().map(|lab| {
        let at = [check::SPEC, CANVAS].iter()
            .filter_map(|file| fs::symlink_metadata(studio.lab().join(&lab.name).join(file)).ok()?.modified().ok())
            .max().unwrap_or(SystemTime::UNIX_EPOCH);
        let kind = matches!(lab.kind.as_str(), "tune" | "steps" | "rounds").then_some(lab.kind);
        (at, LabInfo { id: lab.id, title: or_name(lab.title, &lab.name), kind, modified: crate::text::iso_of(at), name: lab.name })
    }).collect();
    all.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.name.cmp(&y.name)));
    Ok(all.into_iter().map(|(_, lab)| lab).collect())
}

fn why(refused: Refused) -> String {
    match refused {
        Refused::Busy => "别的实验还在检查，等一会再打开。".into(),
        Refused::Outdated => "Pith 更新过，请重开 Pith。".into(),
        Refused::Stopped => "检查停了。".into(),
        Refused::Failed(e) => {
            eprintln!("实验没查成：{e}");
            "检查器没跑起来。".into()
        }
    }
}

pub(super) fn open(data: &Path, studio: &Studio, name: &str, cancel: &AtomicBool) -> Result<LabDoc, String> {
    let name = find(studio, name)?.ok_or(GONE)?;
    let one = |message: String| vec![Problem { file: String::new(), line: 0, message }];
    let (rev, spec, canvas, problems) = match super::read(data, studio, &name, cancel) {
        Ok(opened) => (opened.rev, opened.spec, opened.canvas, opened.report.map_or_else(|e| one(why(e)), |r| r.problems)),
        // 太大、不是文字的：一览里有，打开说为什么
        Err(LabError::Invalid(e)) => (String::new(), spec_text(studio, &name), None, one(e)),
        Err(e) => return Err(said(e)),
    };
    let (title, goal) = (or_name(word(spec.as_deref(), "title"), &name), word(spec.as_deref(), "goal"));
    let spec = spec.filter(|_| problems.is_empty()).and_then(|text| spec::parse(&text).ok()).map(|spec| spec.text());
    let canvas = canvas.filter(|_| spec.is_some());
    Ok(LabDoc { name, rev, title, goal, spec, canvas, problems })
}

/// `spec`：声明的原文，题目和编号从里面取（记下编号，改了名旧链接还找得到）
fn entry(name: &str, folder: &str, spec: Option<&str>, action: &str) -> Result<LogEntry, String> {
    let title = or_name(word(spec, "title"), folder);
    let id = spec.and_then(|t| serde_json::from_str(t).ok()).and_then(|spec| net::id_of(&spec));
    Ok(LogEntry {
        id: crate::common::new_uid()?, at: crate::text::now_iso(), action: action.into(), kind: "lab".into(),
        path: rel(name, check::SPEC), note: id, title, client: "pith".into(), model: String::new(),
        deleted: action == "delete", skill_manual: None, round: None, undoes: None, hashes: Default::default(),
    })
}

/// 调用方持有写锁。范围给文件夹：只差大小写的改名，旧拼法也当已经不在
fn reindex(data: &Path, studio: &Studio, names: &[&str]) {
    let paths: Vec<_> = names.iter().map(|name| format!("{TREE}/{name}")).collect();
    if let Err(e) = crate::studio_index::open(data).and_then(|c| crate::studio_index::sync(&c, studio, &paths, false, false)) {
        eprintln!("实验没建好索引：{e}");
    }
}

fn rel(name: &str, file: &str) -> String {
    format!("{TREE}/{name}/{file}")
}

/// 改名：整个文件夹挪过去（不拍快照，日志里记一行）。`spec.json` 不动，编号不变
pub(super) fn rename(data: &Path, studio: &Studio, name: &str, to: &str) -> Result<String, String> {
    let to = to.trim();
    super::good_name(to).map_err(|_| "名字用英文：字母或数字开头，只用字母、数字、空格、- _，最多 64 个。")?;
    let _guard = WriteGuard::take(studio)?;
    let name = find(studio, name)?.ok_or(GONE)?;
    if name == to {
        return Ok(name);
    }
    let from = studio.lab().join(&name);
    // 撤掉新建以后剩的空文件夹不占名字；里面有东西的删不掉
    if let Some(other) = super::names(studio).map_err(said)?.into_iter().find(|n| *n != name && n.eq_ignore_ascii_case(to))
        && fs::remove_dir(studio.lab().join(other)).is_err()
    {
        return Err("已经有这个名字的实验。".into());
    }
    let mut journal = notes::log::open(studio)?;
    let mut log = entry(to, &name, spec_text(studio, &name).as_deref(), "rename")?;
    for (file, most) in [(check::SPEC, spec::SPEC_BYTES), (CANVAS, super::CANVAS_BYTES)] {
        // 缺的、读不出文字的不记
        if let Ok(Some(text)) = super::part(studio, &name, file, most) {
            log.hashes.insert(rel(&name, file), None);
            log.hashes.insert(rel(to, file), Some(crate::kb::index::sig(&text)));
        }
    }
    fs::rename(&from, studio.lab().join(to)).map_err(|e| format!("改不了名：{e}"))?;
    for (path, hash) in &log.hashes {
        crate::studio_watch::wrote(studio, path, *hash);
    }
    notes::log::append(&mut journal, &log).map_err(|_| "实验已改名，日志没写成。")?;
    reindex(data, studio, &[&name, to]);
    Ok(to.into())
}

/// 删：整个文件夹放进废纸篓
pub(super) fn remove(data: &Path, studio: &Studio, name: &str) -> Result<(), String> {
    let _guard = WriteGuard::take(studio)?;
    let Some(name) = find(studio, name)? else { return Ok(()) };
    let mut journal = notes::log::open(studio)?;
    let mut log = entry(&name, &name, spec_text(studio, &name).as_deref(), "delete")?;
    log.hashes = [check::SPEC, CANVAS].map(|file| (rel(&name, file), None)).into();
    crate::originals::Trash::for_data(data).put(&studio.lab().join(&name))?;
    for path in log.hashes.keys() {
        crate::studio_watch::wrote(studio, path, None);
    }
    notes::log::append(&mut journal, &log).map_err(|_| "实验已移到废纸篓，日志没写成。")?;
    reindex(data, studio, &[&name]);
    Ok(())
}

pub(super) fn export(studio: &Studio, path: &Path, html: &str) -> Result<(), String> {
    if !path.is_absolute() || !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("html")) {
        return Err("请选一个 .html 的位置。".into());
    }
    if html.len() > HTML_BYTES {
        return Err(format!("导出的文件超过 {} MB。", HTML_BYTES / 1024 / 1024));
    }
    if studio.in_lab(path) {
        return Err("别存进 WonderLab，请换个位置。".into());
    }
    crate::maps::package::write_atomic(path, html.as_bytes())
}

// ---------------- 命令 ----------------

#[tauri::command(async)]
pub fn labs_list(state: State<AppState>) -> Result<Vec<LabInfo>, String> {
    entries(&state.studio())
}

/// 没有检查记录的会当场查，要几秒
#[tauri::command]
pub async fn lab_read(state: State<'_, AppState>, name: String) -> Result<LabDoc, String> {
    let (data, studio) = (state.paths.root.clone(), state.studio());
    tauri::async_runtime::spawn_blocking(move || open(&data, &studio, &name, &AtomicBool::new(false))).await.map_err(crate::common::err)?
}

#[tauri::command(async)]
pub fn lab_rename(state: State<AppState>, name: String, to: String) -> Result<String, String> {
    rename(&state.paths.root, &state.studio(), &name, &to)
}

#[tauri::command(async)]
pub fn lab_delete(state: State<AppState>, name: String) -> Result<(), String> {
    remove(&state.paths.root, &state.studio(), &name)
}

#[tauri::command(async)]
pub fn lab_export(state: State<AppState>, path: PathBuf, html: String) -> Result<(), String> {
    export(&state.studio(), &path, &html)
}

/// 存一篇快照笔记。`rev` 是打开时交回的那个；`step`、`round` 这个实验用不到就不看
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn lab_snapshot(state: State<AppState>, name: String, rev: String, insight: String, values: Value, step: Option<u64>, round: Option<u64>) -> Result<Saved, String> {
    let studio = state.studio();
    let name = find(&studio, &name)?.ok_or(GONE)?;
    snap::save(&state.paths.root, &studio, (&name, &rev), &insight, &values, (step, round), &state.local()).map_err(said)
}

/// 笔记变了发的是 `studio-changed`
#[tauri::command(async)]
pub fn lab_snapshots(state: State<AppState>, name: String) -> Result<Vec<snap::Snapshot>, String> {
    let studio = state.studio();
    let name = find(&studio, &name)?.ok_or(GONE)?;
    snap::of(&studio, &name).map_err(said)
}

/// 打开时（`rev`）的第 `index` 条出处（从 0 起）现在该打开什么
#[tauri::command(async)]
pub fn lab_anchor(state: State<AppState>, name: String, rev: String, index: usize) -> Result<anchor::Spot, String> {
    let studio = state.studio();
    let name = find(&studio, &name)?.ok_or(GONE)?;
    let spec = snap::opened(&studio, &name, &rev).map_err(said)?;
    anchor::find(&state, &studio, spec.anchor.get(index).ok_or_else(|| said(LabError::Stale))?)
}
