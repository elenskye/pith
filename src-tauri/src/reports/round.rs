//! 送检轮次 `rounds/<日期>-<平台>-<第几轮>/`：`pith_report_round` 建，里面 `sent/` 是送检那一版的各章原文。
//! 报告原件、`marked.json`（标出的段）、`changes.json`（改法）后来放进去；[`latest`] 读它们，供核对「只改标出的段」。

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path};

use engine_word::Cancel;
use serde::{Deserialize, Serialize};
use zotero_import::util::sha256_hex;

use super::against::Sent;
use super::layout::{OUTLINE, REFERENCES};
use super::record::{self, Origin, VersionRecord};
use super::{Names, Rejected, ReportGuard, base, fork, report_folder, select_version, version_files};
use crate::Studio;
use crate::notes::{self, WriteGuard};
use crate::project::undo::{self, Undone};

/// 相对报告文件夹
const DIR: &str = "rounds";
const FILE: &str = "round.json";
const SENT: &str = "sent";
const MARKED: &str = "marked.json";
const CHANGES: &str = "changes.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Round {
    schema: u32,
    name: String,
    at: String,
    date: String,
    platform: String,
    number: u64,
    /// 送的是哪一版 Word
    version: u64,
    word: String,
    /// 照大纲的先后，不含大纲和参考文献
    chapters: Vec<Chapter>,
    /// 那一版填的数：`键` 或 `键|值` → 填出来的样子
    filled: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Chapter {
    file: String,
    sha256: String,
}

pub(crate) struct Ask<'a> {
    pub(crate) folder: &'a str,
    pub(crate) platform: &'a str,
    /// 省了是最新一版
    pub(crate) version: Option<u64>,
    /// 省了是今天
    pub(crate) date: Option<&'a str>,
    /// 同一版同一天又送了一次
    pub(crate) again: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct Opened {
    /// `Reports/<名>/rounds/<轮次>`
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) version: u64,
    pub(crate) chapters: usize,
    pub(crate) notices: Vec<String>,
    #[serde(skip)]
    pub(crate) log_id: String,
}

fn is_platform(name: &str) -> bool {
    name.len() <= 24 && name.split('-').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

fn is_date(date: &str) -> bool {
    date.bytes().enumerate().all(|(at, b)| if matches!(at, 4 | 7) { b == b'-' } else { b.is_ascii_digit() }) && notes::form::is_date(date)
}

/// `<日期>-<平台>-<第几轮>` 拆成（平台, 第几轮）
fn split_name(name: &str) -> Option<(&str, u64)> {
    let rest = name.get(..10).filter(|date| is_date(date)).and_then(|_| name.get(10..)?.strip_prefix('-'))?;
    let (platform, number) = rest.rsplit_once('-')?;
    Some((platform, number.parse().ok()?))
}

pub(crate) fn run(data: &Path, studio: &Studio, ask: &Ask<'_>, client: &str, model: &str, cancel: &Cancel) -> Result<Opened, Rejected> {
    report_folder(studio, ask.folder, false)?;
    let refuse = |why: String| Err(Rejected::Refused(why));
    if !is_platform(ask.platform) {
        return refuse(format!("平台「{}」要写英文短名：小写字母、数字、连字符，最长 24 位，如 cnki、fanyu。", ask.platform));
    }
    let today = crate::text::local_day(&crate::text::now_iso());
    let date = ask.date.unwrap_or(&today);
    if !is_date(date) {
        return refuse(format!("日期「{date}」要写成 YYYY-MM-DD，照报告上的检测日期。"));
    }
    let _report = ReportGuard::take(studio)?;
    let (name, dir) = report_folder(studio, ask.folder, false)?;
    match base::open(&dir) {
        None => return refuse(format!("Reports/{name} 不是提交稿：先用 pith_report_fork 建提交稿，排版送检的都用提交稿。")),
        Some(Err(why)) => return refuse(format!("{why}，请站主看过再定。")),
        Some(Ok(_)) => {}
    }

    let mut notices = Vec::new();
    let (version, word, chapters, filled) = sent_version(&dir, name, ask.version, &mut notices, cancel)?;

    let _guard = WriteGuard::take(studio).map_err(Rejected::Failed)?;
    let home = dir.join(DIR);
    let folders = folders(&dir).map_err(|_| Rejected::Refused(format!("Reports/{name}/{DIR} 不是实际的文件夹，请站主看过再定。")))?;
    let mut last = folders.iter().filter_map(|folder| split_name(folder)).filter(|(platform, _)| *platform == ask.platform).map(|(_, n)| n).max().unwrap_or(0);
    for (folder, round) in folders.iter().filter_map(|folder| Some((folder, read(&home.join(folder)).ok()??))).filter(|(_, round)| round.platform == ask.platform) {
        last = last.max(round.number);
        if !ask.again && round.date == date && round.version == version {
            return refuse(format!("v{version} {date} 在 {} 的这一轮已经开过：Reports/{name}/{DIR}/{folder}，接着用它。真的又送了一次，填 again: true。", ask.platform));
        }
    }
    let number = last.checked_add(1).ok_or_else(|| Rejected::Refused("轮次编号已用尽。".into()))?;
    let round = Round {
        schema: 1, name: format!("{date}-{}-{number}", ask.platform), at: crate::text::now_iso(), date: date.into(),
        platform: ask.platform.into(), number, version, word,
        chapters: chapters.iter().map(|(file, text)| Chapter { file: file.clone(), sha256: sha256_hex(text.as_bytes()) }).collect(), filled,
    };
    let folder = home.join(&round.name);
    let json = serde_json::to_string_pretty(&round).map_err(|_| Rejected::Failed("生成不了 round.json。".into()))?;
    // `round.json` 放最后：有它才算一轮
    let new = |target, text| notes::Write { old: None, target, text: Some(text), expected: Some(None) };
    let writes: Vec<_> = chapters.into_iter().map(|(file, text)| new(folder.join(SENT).join(file), text)).chain([new(folder.join(FILE), json)]).collect();
    let path = format!("Reports/{name}/{DIR}/{}", round.name);
    let entry = notes::LogEntry {
        id: crate::common::new_uid().map_err(Rejected::Failed)?, at: round.at.clone(), action: "round".into(), kind: "report".into(),
        path: format!("{path}/{FILE}"), note: None, title: name.into(), client: client.into(), model: model.into(),
        deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes: Default::default(),
    };
    let log_id = entry.id.clone();
    if let Err(e) = notes::commit_files(data, studio, &dir, &writes, entry, true) {
        // 文件已经收走，剩空的文件夹
        prune(&folder);
        let _ = fs::remove_dir(&home);
        return Err(Rejected::Failed(e));
    }
    Ok(Opened { path, name: round.name, version, chapters: round.chapters.len(), notices, log_id })
}

/// 各章照先后：（文件, 原文）
type Texts = Vec<(String, String)>;

/// 送检那一版：（版号, Word 文件名, 照先后的各章和原文, 填的数）
type Version = (u64, String, Texts, BTreeMap<String, String>);

fn sent_version(dir: &Path, name: &str, wanted: Option<u64>, notices: &mut Vec<String>, cancel: &Cancel) -> Result<Version, Rejected> {
    let known = record::peek(dir).map_err(|why| Rejected::Refused(format!("{why}，取不到各版的章节。请站主看过再定，或再排一版、拿新的去送检。")))?.unwrap_or_default();
    let names = Names { name, record: &known };
    let Some((version, path)) = select_version(dir, names, wanted)? else {
        let mut all: Vec<u64> = version_files(dir, names)?.into_iter().map(|(version, _)| version).collect();
        all.sort_unstable();
        all.dedup();
        return Err(Rejected::Refused(match wanted {
            Some(wanted) if !all.is_empty() => format!("没有 v{wanted}，现有 {}。", all.iter().map(|v| format!("v{v}")).collect::<Vec<_>>().join("、")),
            _ => "这份提交稿还没排过版：先用 pith_report_typeset 排出来，拿排出来的 Word 去送检。".into(),
        }));
    };
    let word = path.file_name().and_then(|file| file.to_str()).ok_or(Rejected::Invalid)?;
    let origin = record::origin(dir, name, version, word, &known, cancel)?.filter(|origin| !origin.entry.chapters.is_empty());
    let Some(Origin { entry, pristine, lower }) = origin else {
        return Err(Rejected::Refused(format!("v{version} 没有排版记录，看不出它的章节是什么样。再排一版，拿新的去送检。")));
    };
    let texts = texts(dir, lower.unwrap_or(version), &entry).map_err(|files| Rejected::Refused(format!(
        "v{version} 的章节原文没留下，{} 后来又改过，取不到送检的那一版。改回那时的样子再来，或再排一版、拿新的去送检。", files.join("、"),
    )))?;
    if let Some(lower) = lower {
        notices.push(format!("v{version} 是另存的，不是 Pith 排的，存的是 v{lower} 排版时的章节。"));
    }
    let bytes = fs::read(&path).map_err(|_| Rejected::Failed(format!("读不了 v{version} 的 Word 文件。")))?;
    let same = record::untouched(&entry, pristine.as_deref(), &sha256_hex(&bytes))
        || pristine.is_some_and(|pristine| record::same_content(&pristine, &bytes, cancel));
    if cancel.is_cancelled() {
        return Err(Rejected::Failed("已取消。".into()));
    }
    if !same {
        notices.push(format!("v{version} 的 Word 排完以后又改过，送检的字和这里存的可能不完全一样。"));
    }
    Ok((version, word.into(), texts, entry.data.map(|data| data.filled).unwrap_or_default()))
}

/// 这一版各章的原文：先取排版时留的，再看现在的章节是不是没变过。取不到的列出来
fn texts(dir: &Path, version: u64, entry: &VersionRecord) -> Result<Texts, Vec<String>> {
    // 段落范围照排版的先后；空的章没有范围，排在后面
    let mut files: Vec<&String> = entry.chapter_ranges.iter().map(|range| &range.file).chain(entry.chapters.keys()).collect();
    let mut seen = HashSet::new();
    files.retain(|file| !matches!(file.as_str(), OUTLINE | REFERENCES) && seen.insert(*file));
    let kept = record::sent_dir(dir, version);
    let (mut out, mut lost) = (Vec::new(), Vec::new());
    for file in files {
        let text = entry.chapters.get(file).filter(|_| is_inside(file)).and_then(|sha256| {
            [&kept, dir].iter().find_map(|root| base::original(&root.join(file), sha256)).and_then(|bytes| String::from_utf8(bytes).ok())
        });
        match text {
            Some(text) => out.push((file.clone(), text)),
            None => lost.push(file.clone()),
        }
    }
    if lost.is_empty() { Ok(out) } else { Err(lost) }
}

fn is_inside(file: &str) -> bool {
    !file.is_empty() && Path::new(file).components().all(|part| matches!(part, Component::Normal(_)))
}

/// `rounds/` 下的文件夹名，排好；没有 `rounds/` 是空的
fn folders(dir: &Path) -> std::io::Result<Vec<String>> {
    let home = dir.join(DIR);
    match home.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Ok(meta) if meta.is_dir() => {}
        _ => return Err(ErrorKind::NotADirectory.into()),
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(home)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() && let Ok(name) = entry.file_name().into_string() && !name.starts_with('.') {
            out.push(name);
        }
    }
    out.sort();
    Ok(out)
}

/// 实际文件才读；不在是 `None`
fn read_file(path: &Path) -> Result<Option<Vec<u8>>, ()> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Ok(meta) if meta.is_file() => fs::read(path).map(Some).map_err(|_| ()),
        _ => Err(()),
    }
}

fn read(folder: &Path) -> Result<Option<Round>, &'static str> {
    let Some(bytes) = read_file(&folder.join(FILE)).map_err(|()| "round.json 读不了")? else { return Ok(None) };
    let round: Round = serde_json::from_slice(&bytes).map_err(|_| "round.json 坏了")?;
    if round.schema != 1 {
        return Err("round.json 是更新的 Pith 写的");
    }
    Ok(Some(round))
}

/// 空的文件夹一层层收掉，有东西的留着
fn prune(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            prune(&entry.path());
        }
    }
    let _ = fs::remove_dir(folder);
}

fn walk(folder: &Path, rel: &str, out: &mut Vec<String>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = format!("{rel}/{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            walk(&entry.path(), &path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

/// 撤销开一轮（`notes::log_undo` 调，已拿着笔记写锁）：后来放进了别的（报告、记录）就不撤，免得剩一个没有 `round.json` 的壳
pub(crate) fn undo(data: &Path, studio: &Studio, entry: &notes::LogEntry, round: &undo::Round) -> Result<Undone, String> {
    let (_, dir) = report_folder(studio, notes::log::folder_of(&entry.path), false).map_err(|_| "报告文件夹不在了，撤不了。")?;
    let Some(_guard) = ReportGuard::try_take(studio).map_err(|_| "报告锁拿不到。")? else {
        return Err("正在排版或读回，等一下再撤。".into());
    };
    let name = entry.path.split('/').nth(3).ok_or("报告日志的位置有误。")?;
    let (home, rel) = (dir.join(DIR), format!("{DIR}/{name}"));
    let folder = home.join(name);
    let mut now = Vec::new();
    if folder.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        walk(&folder, &rel, &mut now).map_err(|e| format!("读不了这一轮：{e}"))?;
    }
    let (junk, now): (Vec<_>, Vec<_>) = now.into_iter().partition(|file| file.ends_with("/.DS_Store"));
    let mut later: Vec<String> = now.into_iter().filter(|file| !round.files.iter().any(|ours| ours.path == *file)).collect();
    if !later.is_empty() {
        later.sort();
        let report = notes::log::folder_of(&entry.path);
        return Ok(Undone::Conflict(later.into_iter().map(|file| format!("{report}/{file}")).collect()));
    }
    let done = undo::undo(data, Some(studio), round, false)?;
    if matches!(done, Undone::Done(_)) {
        for file in junk {
            let _ = fs::remove_file(dir.join(file));
        }
        prune(&folder);
        let _ = fs::remove_dir(home);
    }
    Ok(done)
}

/// `pith_report_write` 往提交稿的 `rounds/` 里写：只收已经开过的轮次里、正好这一层的 `.md`，交回盘上的相对路径。
/// 不归这里管的交回 `None`，照章节的规矩
pub(super) fn record_file(dir: &Path, file: &str) -> Option<Result<String, Rejected>> {
    let mut parts = file.split('/');
    if !parts.next().is_some_and(|first| first.eq_ignore_ascii_case(DIR)) || !base::exists(dir) {
        return None;
    }
    let refuse = |why: String| Some(Err(Rejected::Refused(why)));
    let (Some(round), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
        return refuse(format!("{DIR}/ 里只能写某一轮的记录，如 {DIR}/<轮次>/record.md；「{file}」不收，送检版和别的不改。"));
    };
    let place = dir.canonicalize().ok().and_then(|root| fork::place(&root, &format!("{DIR}/{round}/{FILE}")).ok());
    match place.as_deref().and_then(|place| place.strip_suffix(FILE)) {
        Some(folder) => Some(Ok(format!("{folder}{name}"))),
        None => refuse(format!("没有 {DIR}/{round} 这一轮：先用 pith_report_round 开，用它交回的名字。")),
    }
}

// ---------- 核对用 ----------

#[derive(Deserialize)]
struct Marked {
    schema: u32,
    /// 文件 → 定位时 `sent/` 里那份的 SHA-256
    chapters: BTreeMap<String, String>,
    marks: Vec<Mark>,
}

#[derive(Deserialize)]
struct Mark {
    file: String,
    line: usize,
    end_line: usize,
}

#[derive(Deserialize)]
struct Changes {
    changes: Vec<Change>,
}

#[derive(Deserialize)]
struct Change {
    file: String,
    line: usize,
    #[serde(default)]
    owner: bool,
}

/// 核对拿来比的那几轮
pub(super) struct Latest {
    pub(super) sent: Sent,
    /// 用了哪几轮的清单（`rounds/<轮次>`）；一份都没有是空的
    pub(super) used: Vec<String>,
    pub(super) version: u64,
    /// 标出几段
    pub(super) marked: usize,
}

/// 最近一轮和送了同一版的别的轮次。只读；用不了的、没查的写进 `notices`
pub(super) fn latest(dir: &Path, notices: &mut Vec<String>) -> Option<Latest> {
    let folders = match folders(dir) {
        Ok(folders) => folders,
        Err(_) => {
            notices.push(format!("{DIR}/ 读不了，没查只改标出的段。"));
            return None;
        }
    };
    let home = dir.join(DIR);
    let mut good: Vec<(String, Round, Texts)> = Vec::new();
    // 用不了的：（文件夹, 开的时刻）
    let mut bad: Vec<(String, Option<String>)> = Vec::new();
    for folder in folders {
        let round = match read(&home.join(&folder)) {
            Ok(None) => continue,
            Ok(Some(round)) => round,
            Err(why) => {
                notices.push(format!("{DIR}/{folder} 用不了：{why}。"));
                bad.push((folder, None));
                continue;
            }
        };
        let text = |chapter: &Chapter| Some(&chapter.file).filter(|file| is_inside(file))
            .and_then(|file| base::original(&home.join(&folder).join(SENT).join(file), &chapter.sha256))
            .and_then(|bytes| String::from_utf8(bytes).ok()).map(|text| (chapter.file.clone(), text)).ok_or_else(|| chapter.file.clone());
        match round.chapters.iter().map(text).collect::<Result<Vec<_>, _>>() {
            Ok(texts) => good.push((folder, round, texts)),
            Err(file) => {
                notices.push(format!("{DIR}/{folder} 用不了：{SENT}/{file} 不在了或被改过。"));
                bad.push((folder, Some(round.at)));
            }
        }
    }
    good.sort_by(|(_, a, _), (_, b, _)| (&a.at, a.version, a.number).cmp(&(&b.at, b.version, b.number)));
    let (_, last, texts) = good.last()?;
    // 坏的那轮更晚：拿早先的比会满篇误报
    if let Some((folder, _)) = bad.iter().find(|(folder, at)| match at {
        Some(at) => *at > last.at,
        None => folder.get(..10).is_none_or(|date| date >= last.date.as_str()),
    }) {
        notices.push(format!("最近一轮 {DIR}/{folder} 用不了，没查只改标出的段。"));
        return None;
    }

    let mut out = Latest { sent: Sent { chapters: texts.clone(), ..Default::default() }, used: Vec::new(), version: last.version, marked: 0 };
    let mut marks: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    let mut waiting = Vec::new();
    for (folder, round, texts) in good.iter().filter(|(_, round, _)| round.chapters == last.chapters) {
        let place = format!("{DIR}/{folder}");
        match marked(&home.join(folder), round, texts) {
            Ok(list) => {
                out.used.push(place.clone());
                list.into_iter().for_each(|mark| marks.entry(mark.file).or_default().push((mark.line, mark.end_line)));
            }
            Err(why) => waiting.push(format!("{place} {why}")),
        }
        match read_file(&home.join(folder).join(CHANGES)).map(|bytes| bytes.map(|bytes| serde_json::from_slice::<Changes>(&bytes))) {
            Ok(None) => {}
            Ok(Some(Ok(list))) => for change in list.changes.into_iter().filter(|change| change.owner) {
                out.sent.owner.entry(change.file).or_default().push(change.line);
            },
            _ => notices.push(format!("{place}/{CHANGES} 读不懂，没认站主要改的段。")),
        }
    }
    if out.used.is_empty() {
        notices.push(format!("{}，没查只改标出的段。", waiting.join("；")));
        return Some(out);
    }
    notices.extend(waiting.into_iter().map(|why| format!("{why}，照别的轮次标出的段查。")));
    // 两家标了同一段的合成一段
    for list in marks.values_mut() {
        list.sort_unstable();
        list.dedup_by(|next, last| {
            let same = next.0 <= last.1;
            if same {
                last.1 = last.1.max(next.1);
            }
            same
        });
        out.marked += list.len();
    }
    out.sent.marks = Some(marks);
    Some(out)
}

/// 标出的段；还没有、坏了、和 `sent/` 对不上的说为什么
fn marked(folder: &Path, round: &Round, texts: &[(String, String)]) -> Result<Vec<Mark>, String> {
    let bad = |why: &str| format!("的标出清单（{MARKED}）{why}");
    let bytes = read_file(&folder.join(MARKED)).map_err(|()| bad("读不了"))?.ok_or_else(|| format!("还没有标出的清单（{MARKED}）"))?;
    let marked: Marked = serde_json::from_slice(&bytes).map_err(|_| bad("坏了"))?;
    if marked.schema != 1 {
        return Err(bad("是更新的脚本写的"));
    }
    let same = |(file, sha256): (&String, &String)| round.chapters.iter().any(|chapter| chapter.file == *file && chapter.sha256 == *sha256);
    let fits = |mark: &Mark| marked.chapters.contains_key(&mark.file) && 1 <= mark.line && mark.line <= mark.end_line
        && texts.iter().any(|(file, text)| *file == mark.file && mark.end_line <= text.lines().count());
    if !marked.chapters.iter().all(same) || !marked.marks.iter().all(fits) {
        return Err(bad(&format!("和 {SENT}/ 对不上")));
    }
    Ok(marked.marks)
}
