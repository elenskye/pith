//! 小实验（WonderLab，3.6.0）：`Studio/WonderLab/<名>/` 里的 `spec.json`（声明）和 `canvas.js`（算和画）。
//! 写进去之前无窗口跑一遍（[`check`]），不过就整份退回。检查过的记录放数据目录，按两份的内容认，实验文件夹里放什么都不影响。

mod anchor;
mod check;
mod child;
pub mod commands;
mod jsc;
pub(crate) mod net;
mod snap;
pub(crate) mod spec;
mod svg;
pub(crate) mod twins;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read, Seek, Write as _};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::Studio;
use crate::notes::{self, LogEntry, WriteGuard};
pub(crate) use check::{Problem, Refused, Report};
pub use child::main as check_main;
use jsc::CANVAS;
use spec::{Spec, Wrong};

const RUNNER: &str = include_str!("../../../src/lab/runner.js");
pub(crate) const TREE: &str = "WonderLab";
const CANVAS_BYTES: usize = 128 * 1024;
/// 检查记录留这么多份，再多清掉最旧的
const RECORDS: usize = 500;
/// 隔这么久没再交，「第几次没过」从头数
const TRIES_FOR: u64 = 3600;

#[derive(Debug)]
pub(crate) enum LabError {
    Missing,
    Invalid(String),
    /// 已经有这个实验，没带 `rev`
    Taken(String),
    Stale,
    /// 没过检查，什么都没写；`tries`：连续第几次
    NotPassed { tries: u32, report: Report },
    Check(Refused),
    Failed(String),
}

impl From<String> for LabError {
    fn from(e: String) -> Self {
        Self::Failed(e)
    }
}

/// 各段先写长度再写内容，拼法不会撞
fn sha(parts: &[&str]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn good_name(name: &str) -> Result<(), LabError> {
    let good = name.len() <= 64 && name.starts_with(|c: char| c.is_ascii_alphanumeric()) && !name.ends_with(' ')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b" _-".contains(&b));
    if good { Ok(()) } else {
        Err(LabError::Invalid("name 用英文：字母或数字开头，只用字母、数字、空格、- _，最多 64 个；中文题目写在 spec 的 title".into()))
    }
}

/// 磁盘上真有的文件夹名：先认一字不差的，没有再不分大小写地认（分大小写的盘上 `Foo`、`foo` 是两个）
fn actual(studio: &Studio, name: &str) -> Result<Option<String>, LabError> {
    good_name(name)?;
    let names = names(studio)?;
    Ok(names.iter().find(|n| *n == name).or_else(|| names.iter().find(|n| n.eq_ignore_ascii_case(name))).cloned())
}

fn names(studio: &Studio) -> Result<Vec<String>, LabError> {
    let failed = |e: std::io::Error| LabError::Failed(format!("读不了 WonderLab：{e}"));
    if crate::studio_index::current(studio, TREE).map_err(failed)?.is_none() {
        return Ok(Vec::new());
    }
    let mut out: Vec<String> = fs::read_dir(studio.lab()).map_err(failed)?.flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| good_name(n).is_ok()).collect();
    out.sort();
    Ok(out)
}

/// 磁盘上的一份，没有是 `None`
fn part(studio: &Studio, name: &str, file: &str, most: usize) -> Result<Option<String>, LabError> {
    let failed = |e: std::io::Error| LabError::Failed(format!("读不了 {file}：{e}"));
    let Some((path, meta)) = crate::studio_index::current(studio, &format!("{TREE}/{name}/{file}")).map_err(failed)? else {
        return Ok(None);
    };
    if !meta.is_file() {
        return Err(LabError::Invalid(format!("{file} 不是文件")));
    }
    let mut bytes = Vec::new();
    fs::File::open(path).map_err(failed)?.take(most as u64 + 1).read_to_end(&mut bytes).map_err(failed)?;
    if bytes.len() > most {
        return Err(LabError::Invalid(format!("{file} 超过 {} KB", most / 1024)));
    }
    String::from_utf8(bytes).map(Some).map_err(|_| LabError::Invalid(format!("{file} 不是 UTF-8 文字")))
}

/// 磁盘上的一对，缺的是 `None`
#[derive(Debug, Clone, Default, PartialEq)]
struct Pair {
    spec: Option<String>,
    canvas: Option<String>,
}

impl Pair {
    fn load(studio: &Studio, name: &str) -> Result<Self, LabError> {
        Ok(Self { spec: part(studio, name, check::SPEC, spec::SPEC_BYTES)?, canvas: part(studio, name, CANVAS, CANVAS_BYTES)? })
    }

    fn is_empty(&self) -> bool {
        self.spec.is_none() && self.canvas.is_none()
    }

    /// 哪个 Studio、哪个实验、两份的原样字节
    fn rev(&self, studio: &Studio, name: &str) -> String {
        let text = |p: &Option<String>| p.as_ref().map_or("-".to_string(), |t| format!("+{t}"));
        sha(&[&studio.root.to_string_lossy(), name, &text(&self.spec), &text(&self.canvas)])[..16].into()
    }
}

// ---------------- 检查记录 ----------------

fn said(wrong: Vec<Wrong>) -> Report {
    let problems = wrong.into_iter().map(|w| Problem::spec(if w.at.is_empty() { w.message } else { format!("{}：{}", w.at, w.message) })).collect();
    Report { problems, notices: Vec::new() }
}

/// 这一对查过没有；没有就当场查。`text` 是真落盘（或磁盘上）的那份字
fn examine(data: &Path, spec: &Spec, text: &str, canvas: &str, cancel: &AtomicBool) -> Result<Report, Refused> {
    let key = sha(&[check::version(), &spec::API.to_string(), text, canvas]);
    let dir = data.join("lab/checks");
    let path = dir.join(format!("{key}.json"));
    if let Some(report) = fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Report>(&b).ok()) {
        return Ok(report);
    }
    let verdict = check::check(data, spec, canvas, cancel)?;
    if verdict.settled && let Err(e) = keep(&dir, &path, &verdict.report) {
        eprintln!("实验的检查记录没存下：{e}");
    }
    Ok(verdict.report)
}

fn keep(dir: &Path, path: &Path, report: &Report) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut old: Vec<_> = fs::read_dir(dir)?.flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if old.len() >= RECORDS {
        old.sort();
        for (_, path) in &old[..=old.len() - RECORDS] {
            let _ = fs::remove_file(path);
        }
    }
    let new = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&new, serde_json::to_vec(report)?)?;
    fs::rename(new, path)
}

/// 连续第几次没过（`passed` 就清零）。只给模型看，不拦
fn tries(data: &Path, studio: &Studio, name: &str, passed: bool) -> std::io::Result<u32> {
    let dir = data.join("lab");
    fs::create_dir_all(&dir)?;
    let mut file = OpenOptions::new().create(true).truncate(false).read(true).write(true).custom_flags(libc::O_NOFOLLOW).open(dir.join("tries.json"))?;
    // 描述符在调用期间有效；关闭时锁自动放开。
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut text = String::new();
    let _ = file.read_to_string(&mut text);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut all: BTreeMap<String, (u32, u64)> = serde_json::from_str(&text).unwrap_or_default();
    all.retain(|_, (_, at)| now.saturating_sub(*at) < TRIES_FOR);
    let key = sha(&[&studio.root.to_string_lossy(), &name.to_ascii_lowercase()])[..16].to_string();
    let count = if passed {
        all.remove(&key);
        0
    } else {
        let count = all.get(&key).map_or(1, |(n, _)| n + 1);
        all.insert(key, (count, now));
        count
    };
    file.set_len(0)?;
    file.rewind()?;
    file.write_all(&serde_json::to_vec(&all)?)?;
    Ok(count)
}

// ---------------- 读 ----------------

#[derive(Debug, Serialize)]
pub(crate) struct Brief {
    pub id: String,
    pub name: String,
    pub title: String,
    pub kind: String,
    /// 认是不是同一个：编号，没有编号的是内容版本；读不出来的是空的，认不了
    #[serde(skip)]
    pub mark: String,
}

/// 全部实验（空文件夹不算）
pub(crate) fn list(studio: &Studio) -> Result<Vec<Brief>, LabError> {
    let mut out = Vec::new();
    for name in names(studio)? {
        // 太大、不是文字的照样列出来，打开时说。两份分开读：代码坏了，编号还在声明里
        let read = |file, most| match part(studio, &name, file, most) {
            Err(LabError::Failed(e)) => Err(LabError::Failed(e)),
            text => Ok(text.ok()),
        };
        let (spec, canvas) = (read(check::SPEC, spec::SPEC_BYTES)?, read(CANVAS, CANVAS_BYTES)?);
        let whole = spec.is_some() && canvas.is_some();
        let pair = Pair { spec: spec.flatten(), canvas: canvas.flatten() };
        if whole && pair.is_empty() {
            continue;
        }
        let json: Value = pair.spec.as_deref().and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
        let text = |key: &str| json[key].as_str().unwrap_or_default().to_string();
        let mark = net::id_of(&json).unwrap_or_else(|| if whole { pair.rev(studio, &name) } else { String::new() });
        out.push(Brief { id: text("id"), title: text("title"), kind: text("kind"), mark, name });
    }
    Ok(out)
}

#[derive(Debug)]
pub(crate) struct Opened {
    pub name: String,
    pub rev: String,
    pub spec: Option<String>,
    pub canvas: Option<String>,
    /// 这两份的检查结果；没查成是为什么
    pub report: Result<Report, Refused>,
}

/// 打开一个：交回的就是查过的那一份字节
pub(crate) fn read(data: &Path, studio: &Studio, name: &str, cancel: &AtomicBool) -> Result<Opened, LabError> {
    // 拿着写锁读这一对，不会读到别处写了一半的；查的时候已经放开
    let (name, pair) = {
        let _guard = notes::WriteGuard::take(studio).map_err(LabError::Failed)?;
        let name = actual(studio, name)?.ok_or(LabError::Missing)?;
        let pair = Pair::load(studio, &name)?;
        (name, pair)
    };
    if pair.is_empty() {
        return Err(LabError::Missing);
    }
    let rev = pair.rev(studio, &name);
    let lacks = |file: &str| Report { problems: vec![Problem { file: file.into(), line: 0, message: "没有这份文件".into() }], notices: Vec::new() };
    let report = match (&pair.spec, &pair.canvas) {
        (Some(text), Some(canvas)) => match spec::parse(text) {
            Ok(spec) => examine(data, &spec, text, canvas, cancel),
            Err(wrong) => Ok(said(wrong)),
        },
        (None, _) => Ok(lacks(check::SPEC)),
        (_, None) => Ok(lacks(CANVAS)),
    };
    Ok(Opened { name, rev, spec: pair.spec, canvas: pair.canvas, report })
}

// ---------------- 写 ----------------

pub(crate) struct Draft<'a> {
    pub name: &'a str,
    pub spec: Option<&'a Value>,
    pub canvas: Option<&'a str>,
    pub rev: Option<&'a str>,
}

/// 日志里这个实验最后的编号
pub(crate) fn logged_id(studio: &Studio, name: &str) -> Option<String> {
    let spec = format!("{TREE}/{name}/{}", check::SPEC);
    let log = notes::log::entries(studio).ok()?;
    let last = log.iter().rev().find(|e| e.kind == "lab" && (e.path == spec || e.hashes.contains_key(&spec)))?;
    // 删了、改名走了的：后来放在这里的是另一个
    if last.path != spec || last.hashes.get(&spec) == Some(&None) { None } else { last.note.clone() }
}

/// 索引（没有就日志）里这个实验最后的编号
pub(crate) fn last_id(data: &Path, studio: &Studio, name: &str) -> Option<String> {
    let spec = format!("{TREE}/{name}/{}", check::SPEC);
    let indexed: Option<String> = crate::studio_index::open(data).ok().and_then(|c| {
        c.query_row("SELECT note FROM search.studio_files WHERE root = ?1 AND path = ?2", [studio.root.to_string_lossy().as_ref(), &spec], |r| r.get(0)).ok()?
    });
    indexed.or_else(|| logged_id(studio, name))
}

/// 改之前那份声明的编号。写坏了的从字面上认，再对索引、日志记的；对不上、别的实验也在用的不猜
fn kept_id(data: &Path, studio: &Studio, name: &str, old: &str) -> Result<Option<String>, LabError> {
    static ID: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r#""id"\s*:\s*"([^"]*)""#).unwrap());
    if let Some(spec) = serde_json::from_str::<Value>(old).ok().filter(Value::is_object) {
        return Ok(net::id_of(&spec));
    }
    let seen = ID.captures_iter(old).map(|c| c[1].to_string()).find(|id| crate::common::is_uid(id));
    let last = last_id(data, studio, name);
    let id = seen.clone().or(last.clone());
    if (seen.is_some() && last.is_some() && seen != last) || (id.is_some() && list(studio)?.iter().any(|lab| lab.name != name && Some(&lab.id) == id.as_ref())) {
        return Err(LabError::Invalid("spec.json 写坏了，认不准它原来的编号，没有写。换个名字新建一个".into()));
    }
    Ok(id)
}

#[derive(Debug)]
pub(crate) struct Written {
    pub name: String,
    pub id: String,
    pub rev: String,
    pub spec: Spec,
    pub created: bool,
    /// 真改了的文件
    pub changed: Vec<&'static str>,
    pub notices: Vec<String>,
    pub log_id: Option<String>,
}

/// 新建或改：先在锁外查，过了再拿写锁，核对这段时间没人动过，一次提交。
/// `studio` 每次现取：检查的工夫里站主可能换了 Studio 的位置
pub(crate) fn write(data: &Path, studio: impl Fn() -> Studio, draft: &Draft<'_>, who: (&str, &str), cancel: &AtomicBool) -> Result<Written, LabError> {
    let home = studio();
    let found = actual(&home, draft.name)?;
    let name = found.clone().unwrap_or_else(|| draft.name.to_string());
    let before = if found.is_some() { Pair::load(&home, &name)? } else { Pair::default() };
    match draft.rev {
        None if !before.is_empty() => return Err(LabError::Taken(name)),
        Some(_) if before.is_empty() => return Err(LabError::Missing),
        Some(rev) if rev != before.rev(&home, &name) => return Err(LabError::Stale),
        _ => {}
    }
    let not_passed = |report: Report| {
        let tries = tries(data, &home, &name, false).unwrap_or_else(|e| {
            eprintln!("实验第几次没过没记下：{e}");
            1
        });
        LabError::NotPassed { tries, report }
    };

    // 定下要落盘的两份字：查的、算记录的、写的都是它
    let mut report = Report::default();
    let new_id = crate::common::new_uid()?;
    // 还没换成编号的副本，趁这回换
    let own = |id: &String| twins::copied(&home, &name, id).map(|copied| !copied);
    let parsed = match (draft.spec, &before.spec) {
        (Some(given), old) => {
            let mut given = given.clone();
            if let Some(map) = given.as_object_mut() {
                // 编号由 Pith 发，一直不变；交来的不算
                let id = match old.as_deref().map(|text| kept_id(data, &home, &name, text)).transpose()?.flatten() {
                    Some(old) if own(&old)? => old,
                    _ => new_id.clone(),
                };
                map.insert("id".into(), id.into());
            }
            anchor::settle(&home, &mut given);
            spec::check(&given).map(|spec| {
                let text = spec.text();
                (spec, text)
            })
        }
        // 手写的那份没有编号：趁这回补上，spec.json 也跟着写
        (None, Some(old)) => match spec::parse(old) {
            Ok(spec) if !spec.id.is_empty() && own(&spec.id)? => Ok((spec, old.clone())),
            parsed => parsed.map(|mut spec| {
                spec.id = new_id.clone();
                let text = spec.text();
                (spec, text)
            }),
        },
        (None, None) => return Err(LabError::Invalid("还没有 spec.json，要交 spec".into())),
    };
    let canvas = match (draft.canvas, &before.canvas) {
        (Some(text), _) => text.to_string(),
        (None, Some(old)) => old.clone(),
        (None, None) => return Err(LabError::Invalid("还没有 canvas.js，要交 canvas".into())),
    };
    if canvas.len() > CANVAS_BYTES || canvas.contains('\0') {
        report.problems.push(Problem::canvas(0, format!("要是不超过 {} KB 的文字", CANVAS_BYTES / 1024)));
    }
    let (spec, text) = match parsed {
        Ok((_, text)) if text.len() > spec::SPEC_BYTES => {
            report.problems.push(Problem::spec(format!("超过 {} KB", spec::SPEC_BYTES / 1024)));
            return Err(not_passed(report));
        }
        Ok((spec, _)) if draft.spec.is_some() && spec.scene.is_empty() => {
            report.problems.push(Problem::spec("scene 没写：两三句说清谁、在哪、碰到什么事，没学过的人也看得懂"));
            return Err(not_passed(report));
        }
        Ok(done) if report.problems.is_empty() => done,
        Ok(_) => return Err(not_passed(report)),
        Err(wrong) => {
            report.problems.splice(0..0, said(wrong).problems);
            return Err(not_passed(report));
        }
    };
    let report = examine(data, &spec, &text, &canvas, cancel).map_err(LabError::Check)?;
    if !report.problems.is_empty() {
        return Err(not_passed(report));
    }

    let after = Pair { spec: Some(text), canvas: Some(canvas) };
    let mut done = Written {
        rev: after.rev(&home, &name), id: spec.id.clone(), spec, created: before.is_empty(),
        changed: Vec::new(), notices: report.notices, log_id: None, name,
    };
    {
        let _guard = WriteGuard::take(&home)?;
        if studio().root != home.root || actual(&home, draft.name)? != found || (found.is_some() && Pair::load(&home, &done.name)? != before) {
            return Err(LabError::Stale);
        }
        // 有检查记录的不跑检查器，等锁的工夫也可能点了停
        if cancel.load(Ordering::SeqCst) {
            return Err(LabError::Check(Refused::Stopped));
        }
        let action = if done.created { "create" } else if done.id == new_id { "number" } else { "update" };
        commit(data, &home, &before, &after, &mut done, action, who)?;
    }
    if let Err(e) = tries(data, &home, &done.name, true) {
        eprintln!("实验第几次没过没清零：{e}");
    }
    Ok(done)
}

/// 调用方持有写锁，磁盘上刚核对过还是 `before`
fn commit(data: &Path, studio: &Studio, before: &Pair, after: &Pair, done: &mut Written, action: &str, (client, model): (&str, &str)) -> Result<(), LabError> {
    let dir = studio.lab().join(&done.name);
    let mut writes = Vec::new();
    let mut beside = Vec::new();
    for (file, old, new) in [(check::SPEC, &before.spec, &after.spec), (CANVAS, &before.canvas, &after.canvas)] {
        let (target, text) = (dir.join(file), new.clone().unwrap_or_default());
        if old.as_ref() == Some(&text) {
            beside.push((target, text));
            continue;
        }
        done.changed.push(file);
        writes.push(notes::Write { old: old.as_ref().map(|_| target.clone()), target, text: Some(text), expected: Some(old.clone()) });
    }
    if writes.is_empty() {
        return Ok(());
    }
    let mut made = Vec::new();
    let result = crate::studio::real_dirs_noting(&studio.root, &format!("{TREE}/{}", done.name), &mut made).and_then(|_| {
        let entry = LogEntry {
            id: crate::common::new_uid()?, at: crate::text::now_iso(), action: action.into(), kind: "lab".into(),
            path: format!("{TREE}/{}/{}", done.name, check::SPEC), note: Some(done.id.clone()), title: done.spec.title.clone(), client: client.into(), model: model.into(),
            deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes: Default::default(),
        };
        done.log_id = Some(entry.id.clone());
        notes::commit_files_beside(data, studio, &dir, &writes, &beside, entry, true, &crate::notes::NEVER).map_err(String::from)
    });
    if let Err(e) = result {
        done.log_id = None;
        // 只收自己刚建的空文件夹
        for dir in made.iter().rev() {
            if let Err(e) = fs::remove_dir(dir) && !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty) {
                eprintln!("空文件夹没清掉 {}：{e}", dir.display());
            }
        }
        return Err(if e.contains("请先读最新原文") || e.contains("目标文件已存在") { LabError::Stale } else { LabError::Failed(e) });
    }
    Ok(())
}
