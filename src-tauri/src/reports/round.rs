//! 送检轮次 `rounds/<日期>-<平台>-<第几轮>/`：`pith_report_round` 建，里面 `sent/` 是送检那一版的各章原文。
//! 报告原件、`marked.json`（标出的段）、`changes.json`（改法）后来放进去；[`latest`] 读它们，供核对「只改标出的段」。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path};

use engine_word::Cancel;
use serde::{Deserialize, Serialize};
use zotero_import::util::sha256_hex;

use super::against::{Piece, Sent, pieces};
use super::data::DataScope;
use super::layout::{self, OUTLINE, REFERENCES};
use super::record::{self, Origin, VersionRecord};
use super::{Names, Rejected, ReportGuard, base, fork, linked_chapter, metrics, report_folder, select_version, version_files};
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
    /// 送检的 Word 手改过：章节和填的数是读回以后的，不是排版时的
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    edited: bool,
    /// `chapters` 的先后不准：早先排的，认不出那时大纲的先后
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unordered: bool,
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
    /// 送检的 Word 手改过，已经读回、写进章节：存现在的章节
    pub(crate) edited: bool,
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

pub(crate) fn run(
    data: &Path, studio: &Studio, scope: &DataScope, ask: &Ask<'_>, client: &str, model: &str, cancel: &Cancel,
) -> Result<Opened, Rejected> {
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
    let Version { version, word, texts, filled, ordered } = sent_version(studio, scope, &dir, name, ask, &mut notices, cancel)?;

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
    // 名字已经被占了（文件、链接，悬空的也算）就再往后数
    let (number, round_name) = (last..u64::MAX).map(|n| (n + 1, format!("{date}-{}-{}", ask.platform, n + 1)))
        .find(|(_, name)| home.join(name).symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound))
        .ok_or_else(|| Rejected::Refused("轮次编号已用尽。".into()))?;
    let round = Round {
        schema: 1, name: round_name, at: crate::text::now_iso(), date: date.into(),
        platform: ask.platform.into(), number, version, word,
        chapters: texts.iter().map(|(file, text)| Chapter { file: file.clone(), sha256: sha256_hex(text.as_bytes()) }).collect(), filled,
        edited: ask.edited, unordered: !ordered,
    };
    let folder = home.join(&round.name);
    let json = serde_json::to_string_pretty(&round).map_err(|_| Rejected::Failed("生成不了 round.json。".into()))?;
    // `round.json` 放最后：有它才算一轮
    let new = |target, text| notes::Write { old: None, target, text: Some(text), expected: Some(None) };
    let writes: Vec<_> = texts.into_iter().map(|(file, text)| new(folder.join(SENT).join(file), text)).chain([new(folder.join(FILE), json)]).collect();
    let path = format!("Reports/{name}/{DIR}/{}", round.name);
    let entry = notes::LogEntry {
        id: crate::common::new_uid().map_err(Rejected::Failed)?, at: round.at.clone(), action: "round".into(), kind: "report".into(),
        path: format!("{path}/{FILE}"), note: None, title: name.into(), client: client.into(), model: model.into(),
        deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes: Default::default(),
    };
    let log_id = entry.id.clone();
    // 自己建出来的文件夹才往里写、出错时才收
    match fs::create_dir(&home) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(Rejected::Failed(format!("建不了 {DIR}/：{e}"))),
        _ => {}
    }
    if let Err(e) = fs::create_dir(&folder) {
        let _ = fs::remove_dir(&home);
        return Err(Rejected::Failed(format!("建不了 {DIR}/{}：{e}", round.name)));
    }
    if let Err(e) = notes::commit_files(data, studio, &dir, &writes, entry, true, &crate::notes::NEVER) {
        // 文件已经收走，剩空的文件夹
        prune(&folder);
        let _ = fs::remove_dir(&home);
        return Err(Rejected::Failed(e.into()));
    }
    Ok(Opened { path, name: round.name, version, chapters: round.chapters.len(), notices, log_id })
}

/// 各章照先后：（文件, 原文）
type Texts = Vec<(String, String)>;

/// 送检那一版
struct Version {
    version: u64,
    /// Word 文件名
    word: String,
    texts: Texts,
    filled: BTreeMap<String, String>,
    /// `texts` 的先后准
    ordered: bool,
}

fn sent_version(
    studio: &Studio, scope: &DataScope, dir: &Path, name: &str, ask: &Ask<'_>, notices: &mut Vec<String>, cancel: &Cancel,
) -> Result<Version, Rejected> {
    let refuse = |why: String| Err(Rejected::Refused(why));
    let known = record::peek(dir).map_err(|why| Rejected::Refused(format!("{why}，取不到各版的章节。请站主看过再定，或再排一版、拿新的去送检。")))?.unwrap_or_default();
    let names = Names { name, record: &known };
    let Some((version, path)) = select_version(dir, names, ask.version)? else {
        let mut all: Vec<u64> = version_files(dir, names)?.into_iter().map(|(version, _)| version).collect();
        all.sort_unstable();
        all.dedup();
        return refuse(match ask.version {
            Some(wanted) if !all.is_empty() => format!("没有 v{wanted}，现有 {}。", all.iter().map(|v| format!("v{v}")).collect::<Vec<_>>().join("、")),
            _ => "这份提交稿还没排过版：先用 pith_report_typeset 排出来，拿排出来的 Word 去送检。".into(),
        });
    };
    if ask.edited && ask.version.is_some() && let Some((last, _)) = select_version(dir, names, None)? && last != version {
        return refuse(format!("edited 只收最新一版（v{last}）：v{version} 以后又排过，现在的章节不是它的。"));
    }
    let word = path.file_name().and_then(|file| file.to_str()).ok_or(Rejected::Invalid)?.to_string();
    let origin = record::origin(dir, name, version, &word, &known, cancel)?.filter(|origin| !origin.entry.chapters.is_empty());
    let Some(Origin { entry, pristine, lower }) = origin else {
        return refuse(format!("v{version} 没有排版记录，看不出它的章节是什么样。再排一版，拿新的去送检。"));
    };
    let file_sha = sha256_hex(&fs::read(&path).map_err(|_| Rejected::Failed(format!("读不了 v{version} 的 Word 文件。")))?);
    let same = record::untouched(&entry, pristine.as_deref(), &file_sha)
        || match (&pristine, fs::read(&path)) {
            (Some(pristine), Ok(bytes)) => record::same_content(pristine, &bytes, cancel),
            _ => false,
        };
    if cancel.is_cancelled() {
        return Err(Rejected::Failed("已取消。".into()));
    }
    // 改过、没读回，留底又丢了：读不回了
    let read = entry.read_back.as_deref() == Some(&file_sha);
    let lost = !same && !read && pristine.is_none();
    if ask.edited {
        if same {
            return refuse(format!("v{version} 的 Word 排完以后没改过字，不用填 edited。"));
        }
        if lost {
            return refuse(format!("v{version} 的 Word 改过，留底也不在了，没法读回：照着写进章节，再排一版、拿新的去送检。"));
        }
        if !read {
            return refuse(format!("v{version} 的 Word 改过，还没读回：先用 pith_report_readback 读回、写进章节，再来。"));
        }
        let (texts, filled) = present(studio, scope, dir, name, &entry, notices)?;
        return Ok(Version { version, word, texts, filled, ordered: true });
    }
    let (order, ordered) = order(dir, &entry);
    let texts = texts(dir, lower.unwrap_or(version), &entry, order).map_err(|files| Rejected::Refused(format!(
        "v{version} 的章节原文没留下，{} 后来又改过，取不到送检的那一版。改回那时的样子再来，或再排一版、拿新的去送检。", files.join("、"),
    )))?;
    if let Some(lower) = lower {
        notices.push(format!("v{version} 是另存的，不是 Pith 排的，存的是 v{lower} 排版时的章节。"));
    }
    if lost {
        notices.push(format!("v{version} 的 Word 排完以后又改过，留底也不在了，看不出改了哪里：送检的字和这里存的可能不完全一样。"));
    } else if !same {
        notices.push(format!(
            "v{version} 的 Word 排完以后又改过，送检的字和这里存的可能不完全一样。送的就是改过的，先撤销这一轮，\
             用 pith_report_readback 读回、写进章节，再填 edited: true 开（撤不了就再加 again: true）。",
        ));
    }
    if !ordered {
        notices.push(format!("v{version} 是早先排的，认不出那时章的先后，以后不查调没调过序。"));
    }
    Ok(Version { version, word, texts, filled: entry.data.map(|data| data.filled).unwrap_or_default(), ordered })
}

/// 读回、写进来以后的章节，和照现在的数据填的数
fn present(
    studio: &Studio, scope: &DataScope, dir: &Path, name: &str, entry: &VersionRecord, notices: &mut Vec<String>,
) -> Result<(Texts, BTreeMap<String, String>), Rejected> {
    let root = dir.canonicalize().map_err(|_| Rejected::Failed("读不了报告文件夹。".into()))?;
    let mut problems = Vec::new();
    let mut draft = layout::manuscript(studio, scope, &root, name, &BTreeMap::new(), &mut BTreeMap::new(), &mut problems);
    if !problems.is_empty() {
        problems.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        return Err(Rejected::Problems(problems));
    }
    // 只看存进 `sent/` 的：大纲改个标题、著录改个字不算写回了
    let now = layout::order(&draft.sections);
    let (then, ordered) = order(dir, entry);
    if chapters(&draft.chapter_hashes).eq(chapters(&entry.chapters)) && (!ordered || now == then) {
        return Err(Rejected::Refused("章节和排版时一字不差：站主在 Word 里改的还没写进 Markdown，照读回的写进去再来；改的只有封面、参考文献这类不在章节里的，不用填 edited。".into()));
    }
    let filled = draft.data.map(|data| data.filled).unwrap_or_default();
    let then = entry.data.as_ref().map(|data| &data.filled);
    let moved: Vec<String> = filled.iter().filter_map(|(slot, now)| {
        let was = then?.get(slot).filter(|was| *was != now)?;
        Some(format!("「{}」从「{was}」变成「{now}」", slot.strip_suffix("|值").unwrap_or(slot)))
    }).collect();
    if !moved.is_empty() {
        notices.push(format!("数据在排这一版以后变过：{}。这里存的是现在的数，送检的 Word 里是原来的。", moved.join("、")));
    }
    let texts = now.into_iter().filter_map(|file| draft.texts.remove(&file).map(|text| (file, text))).collect();
    Ok((texts, filled))
}

/// 只要各章的散列，不含大纲和参考文献
fn chapters(hashes: &BTreeMap<String, String>) -> impl Iterator<Item = (&String, &String)> {
    hashes.iter().filter(|(file, _)| !matches!(file.as_str(), OUTLINE | REFERENCES))
}

/// 这一版各章照大纲的先后，和准不准。早先排的没记：每章都有段落范围就照它，大纲没动过就照大纲
fn order(dir: &Path, entry: &VersionRecord) -> (Vec<String>, bool) {
    let all: BTreeSet<&str> = chapters(&entry.chapters).map(|(file, _)| file.as_str()).collect();
    let whole = |mut files: Vec<String>| {
        let mut seen = HashSet::new();
        files.retain(|file| all.contains(file.as_str()) && seen.insert(file.clone()));
        let complete = files.len() == all.len();
        (files, complete)
    };
    let recorded = whole(entry.order.clone());
    if recorded.1 {
        return recorded;
    }
    let ranges = whole(entry.chapter_ranges.iter().map(|range| range.file.clone()).collect());
    if ranges.1 {
        return ranges;
    }
    let root = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let outline = layout::read_optional(&root, OUTLINE, "layout", &mut Vec::new());
    if outline.as_deref().map(|md| sha256_hex(md.as_bytes())) == entry.chapters.get(OUTLINE).cloned() {
        let files = layout::outline(&root, outline.as_deref(), &mut Vec::new()).chapters().map(|(file, _)| file.to_string()).collect();
        let now = whole(files);
        if now.1 {
            return now;
        }
    }
    let (mut files, _) = ranges;
    let rest: Vec<String> = all.iter().filter(|file| !files.iter().any(|other| other == *file)).map(|file| file.to_string()).collect();
    files.extend(rest);
    (files, false)
}

/// 这一版各章的原文：先取排版时留的，再看现在的章节是不是没变过。取不到的列出来
fn texts(dir: &Path, version: u64, entry: &VersionRecord, files: Vec<String>) -> Result<Texts, Vec<String>> {
    let kept = record::sent_dir(dir, version);
    let (mut out, mut lost) = (Vec::new(), Vec::new());
    for file in files {
        let text = entry.chapters.get(&file).filter(|_| is_inside(&file)).and_then(|sha256| {
            [&kept, dir].iter().find_map(|root| base::original(&root.join(&file), sha256)).and_then(|bytes| String::from_utf8(bytes).ok())
        });
        match text {
            Some(text) => out.push((file, text)),
            None => lost.push(file),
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
    let _guard = ReportGuard::for_undo(studio)?;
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

/// `rounds/` 下的这个文件夹是不是一轮：有 `round.json` 的；缺了它，名字是轮次的、还有 `sent/` 的也算
fn is_round(folder: &Path, name: &str) -> bool {
    let has = |part: &str| folder.join(part).symlink_metadata().is_ok();
    has(FILE) || split_name(name).is_some() && has(SENT)
}

/// `pith_report_write` 往提交稿的 `rounds/` 里写：轮次里只收正好这一层的 `.md`，交回盘上的相对路径。
/// 不是轮次的（大纲本来就链到 `rounds/` 下的章）照章节的规矩；不归这里管的交回 `None`
pub(super) fn record_file(dir: &Path, file: &str) -> Option<Result<String, Rejected>> {
    let root = dir.canonicalize().ok()?;
    let real = fork::place(&root, file).ok();
    let file = real.as_deref().unwrap_or(file);
    let mut parts = file.split('/');
    if !parts.next().is_some_and(|first| first.eq_ignore_ascii_case(DIR)) || !base::exists(dir) {
        return None;
    }
    let (Some(round), Some(name)) = (parts.next(), parts.next()) else { return None };
    let refuse = |why: String| Some(Err(Rejected::Refused(why)));
    let missing = || refuse(format!("没有 {DIR}/{round} 这一轮：先用 pith_report_round 开，用它交回的名字。"));
    if !is_round(&root.join(DIR).join(round), round) {
        return linked_chapter(dir, file).ok().map(Ok).or_else(missing);
    }
    if parts.next().is_some() {
        return refuse(format!("{DIR}/ 里只能写某一轮的记录，如 {DIR}/<轮次>/record.md；「{file}」不收，送检版和别的不改。"));
    }
    match fork::place(&root, &format!("{DIR}/{round}/{FILE}")).ok().as_deref().and_then(|place| place.strip_suffix(FILE)) {
        Some(folder) => Some(Ok(format!("{folder}{name}"))),
        None => missing(),
    }
}

// ---------- 核对用 ----------

#[derive(Deserialize)]
struct Marked {
    schema: u32,
    round: String,
    platform: String,
    /// 文件 → 定位时 `sent/` 里那份的 SHA-256
    chapters: BTreeMap<String, String>,
    marks: Vec<Mark>,
}

/// 一块的起止行；表格一行一条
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

/// 一家的报告用了多少
#[derive(Debug, Serialize)]
pub(crate) struct Used {
    /// `rounds/<轮次>`
    pub(crate) path: String,
    pub(crate) platform: String,
    pub(crate) version: u64,
    /// 标出、还算数的几段
    pub(crate) marked: usize,
    /// 送检以后那段又改过，不再算的几段
    pub(crate) stale: usize,
}

/// 核对拿来比的送检版和各家的报告
pub(super) struct Latest {
    pub(super) sent: Sent,
    /// 送检版在哪一轮
    pub(super) path: String,
    pub(super) version: u64,
    /// 用了哪几家的清单；一份都没有是空的
    pub(super) used: Vec<Used>,
    /// 几家合起来标出几段
    pub(super) marked: usize,
}

/// 一轮的送检版，切成一处处
struct Sheet {
    folder: String,
    round: Round,
    texts: Texts,
    pieces: Vec<Vec<Piece>>,
    /// 每一处填好数以后的字，连同是哪一种块
    keys: Vec<Vec<String>>,
}

/// （第几章, 章里第几处）
type Spot = (usize, usize);

impl Sheet {
    fn open(home: &Path, folder: &str) -> Result<Self, String> {
        let round = read(&home.join(folder))?.ok_or("没有 round.json")?;
        if round.name != folder || split_name(folder) != Some((&round.platform, round.number)) {
            return Err("round.json 和文件夹的名字对不上".into());
        }
        let mut texts = Texts::new();
        for Chapter { file, sha256 } in &round.chapters {
            let text = Some(file).filter(|file| is_inside(file))
                .and_then(|file| base::original(&home.join(folder).join(SENT).join(file), sha256))
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .ok_or_else(|| format!("{SENT}/{file} 不在了或被改过"))?;
            texts.push((file.clone(), text));
        }
        let pieces: Vec<Vec<Piece>> = texts.iter().map(|(_, text)| pieces(text)).collect();
        let keys = pieces.iter().map(|pieces| pieces.iter().map(|piece| format!("{}{}", piece.kind, metrics::rendered(&piece.text, &round.filled))).collect()).collect();
        Ok(Self { folder: folder.into(), round, texts, pieces, keys })
    }

    fn chapters(&self) -> BTreeMap<&str, &str> {
        self.round.chapters.iter().map(|chapter| (chapter.file.as_str(), chapter.sha256.as_str())).collect()
    }

    /// 送的字和数都一样
    fn same(&self, other: &Self) -> bool {
        self.chapters() == other.chapters() && self.round.filled == other.round.filled
    }

    fn chapter(&self, file: &str) -> Option<usize> {
        self.texts.iter().position(|(name, _)| name == file)
    }

    /// 站主自己要改的几处
    fn owned(&self, changes: Changes) -> Vec<Spot> {
        changes.changes.into_iter().filter(|change| change.owner).filter_map(|change| Some((self.chapter(&change.file)?, change.line)))
            .flat_map(|(at, line)| self.pieces[at].iter().enumerate().filter(move |(_, piece)| (piece.line..=piece.end).contains(&line)).map(move |(n, _)| (at, n)))
            .collect()
    }

    /// 标出的几处；还没有、坏了、和 `sent/` 对不上的说为什么
    fn marked(&self, home: &Path) -> Result<Vec<Spot>, String> {
        let bad = |why: &str| format!("的标出清单（{MARKED}）{why}");
        let bytes = read_file(&home.join(&self.folder).join(MARKED)).map_err(|()| bad("读不了"))?.ok_or_else(|| format!("还没有标出的清单（{MARKED}）"))?;
        let marked: Marked = serde_json::from_slice(&bytes).map_err(|_| bad("坏了"))?;
        if marked.schema != 1 {
            return Err(bad("是更新的脚本写的"));
        }
        if marked.round != self.round.name || marked.platform != self.round.platform {
            return Err(bad("是别的轮次的"));
        }
        let chapters: BTreeMap<&str, &str> = marked.chapters.iter().map(|(file, sha256)| (file.as_str(), sha256.as_str())).collect();
        if chapters != self.chapters() {
            return Err(bad(&format!("和 {SENT}/ 对不上")));
        }
        let mut spots = Vec::new();
        for mark in &marked.marks {
            spots.extend(self.hit(mark).ok_or_else(|| bad(&format!("和 {SENT}/ 对不上：{} 第 {}–{} 行不是正好一段", mark.file, mark.line, mark.end_line)))?);
        }
        Ok(spots)
    }

    /// 一条标出的是哪一处：起止要正好是一块（表格是一行）的。几块挤在同一行（句子中间的 `$$…$$`）分不开，一起算
    fn hit(&self, mark: &Mark) -> Option<Vec<Spot>> {
        let at = self.chapter(&mark.file)?;
        let pieces = &self.pieces[at];
        pieces.iter().any(|piece| (piece.line, piece.end) == (mark.line, mark.end_line))
            .then(|| (0..pieces.len()).filter(|&n| mark.line <= pieces[n].end && pieces[n].line <= mark.end_line).map(|n| (at, n)).collect())
    }

    /// 两章的结构一样：处数、每处的种类都一样
    fn in_step(&self, at: usize, other: &Self, there: usize) -> bool {
        let shape = |pieces: &[Piece]| pieces.iter().map(|piece| (piece.kind, piece.row)).collect::<Vec<_>>();
        shape(&self.pieces[at]) == shape(&other.pieces[there])
    }

    /// `at` 这一章和另一份的 `there` 过半是一样的字
    fn alike(&self, at: usize, other: &Self, there: usize) -> bool {
        let (here, there) = (&self.keys[at], &other.keys[there]);
        let mut left: HashMap<&str, usize> = HashMap::new();
        there.iter().for_each(|key| *left.entry(key).or_default() += 1);
        let shared = here.iter().filter(|key| left.get_mut(key.as_str()).is_some_and(|n| n.checked_sub(1).map(|less| *n = less).is_some())).count();
        shared * 2 > here.len().max(there.len())
    }
}

/// 早先送检版里的一处，在 `to` 里是哪一处：字和填的数都没变才算
struct Carry<'a> {
    from: &'a Sheet,
    to: &'a Sheet,
    /// `from` 的每一章是 `to` 的哪一章
    chapters: Vec<Option<usize>>,
}

impl<'a> Carry<'a> {
    fn new(from: &'a Sheet, to: &'a Sheet) -> Self {
        // 同名的就是它；两边都没有同名的，字过半一样、只有一对才当作换了文件名
        let only = |sheet: &Sheet, other: &Sheet| (0..sheet.texts.len()).filter(|&at| other.chapter(&sheet.texts[at].0).is_none()).collect::<Vec<_>>();
        let (old, new) = (only(from, to), only(to, from));
        let renamed = |at: usize| {
            let mut there = new.iter().copied().filter(|&there| from.alike(at, to, there));
            let found = there.next().filter(|_| there.next().is_none())?;
            (old.iter().filter(|&&other| from.alike(other, to, found)).count() == 1).then_some(found)
        };
        let chapters = (0..from.texts.len()).map(|at| to.chapter(&from.texts[at].0).or_else(|| renamed(at))).collect();
        Self { from, to, chapters }
    }

    fn find(&self, (at, n): Spot) -> Option<Spot> {
        let there = self.chapters[at]?;
        let (old, new) = (&self.from.keys[at], &self.to.keys[there]);
        if self.from.in_step(at, self.to, there) {
            return (old[n] == new[n]).then_some((there, n));
        }
        // 结构变了：同一章里唯一对得上的。一样的有几处就看前后，样样不差、至少一样更像才分得清
        let near = |keys: &'a [String], n: usize| [n.checked_sub(1).map(|n| keys[n].as_str()), keys.get(n + 1).map(String::as_str)];
        let like = |a: usize, b: usize| {
            let (a, b) = (near(old, a), near(new, b));
            [a[0] == b[0], a[1] == b[1]]
        };
        let beats = |a: [bool; 2], b: [bool; 2]| a != b && a.iter().zip(b).all(|(a, b)| *a >= b);
        let same = |keys: &[String]| (0..keys.len()).filter(|&at| keys[at] == old[n]).collect::<Vec<_>>();
        let (here, places) = (same(old), same(new));
        let found = *places.iter().find(|&&at| places.iter().all(|&other| other == at || beats(like(n, at), like(n, other))))?;
        here.iter().all(|&other| other == n || beats(like(n, found), like(other, found))).then_some((there, found))
    }
}

/// 每个平台编号最大的那一轮。它坏了就整个不查：拿早先的比会满篇误报；更早的坏了不碍事
fn newest(home: &Path, folders: Vec<String>) -> Result<Vec<Sheet>, String> {
    let mut last: BTreeMap<String, (u64, String)> = BTreeMap::new();
    let mut odd = Vec::new();
    for folder in folders.into_iter().filter(|folder| is_round(&home.join(folder), folder)) {
        match split_name(&folder).map(|(platform, number)| (platform.to_string(), number)) {
            Some((platform, number)) => {
                if last.get(&platform).is_none_or(|(other, _)| number >= *other) {
                    last.insert(platform, (number, folder));
                }
            }
            None => odd.push(folder),
        }
    }
    // 名字改过的照 `round.json` 认是第几轮
    for folder in odd {
        let Ok(Some(round)) = read(&home.join(&folder)) else {
            return Err(format!("{DIR}/{folder} 用不了，也看不出是第几轮"));
        };
        if last.get(&round.platform).is_none_or(|(other, _)| round.number > *other) {
            last.insert(round.platform, (round.number, folder));
        }
    }
    last.into_values().map(|(_, folder)| Sheet::open(home, &folder).map_err(|why| format!("最近一轮 {DIR}/{folder} 用不了：{why}"))).collect()
}

/// 拿来比的是各家最近一轮里版号最大的送检版；迟到的报告标出的段，在它上面一字没变的才算。只读；没用上的写进 `notices`
pub(super) fn latest(dir: &Path, notices: &mut Vec<String>) -> Option<Latest> {
    let home = dir.join(DIR);
    let sheets = folders(dir).map_err(|_| format!("{DIR}/ 读不了")).and_then(|folders| newest(&home, folders));
    let sheets = match sheets {
        Ok(sheets) => sheets,
        Err(why) => {
            notices.push(format!("{why}，没查只改标出的段。"));
            return None;
        }
    };
    let last = sheets.iter().max_by_key(|sheet| (sheet.round.version, &sheet.round.at))?;
    let (mut marks, mut owner) = (BTreeSet::new(), BTreeSet::new());
    let (mut used, mut waiting) = (Vec::new(), Vec::new());
    for sheet in &sheets {
        let path = format!("{DIR}/{}", sheet.folder);
        let carry = (!sheet.same(last)).then(|| Carry::new(sheet, last));
        let carried = |spots: Vec<Spot>| -> BTreeSet<Spot> {
            match &carry {
                Some(carry) => spots.into_iter().filter_map(|spot| carry.find(spot)).collect(),
                // 两轮的章可能排得不一样
                None => spots.into_iter().filter_map(|(at, n)| Some((last.chapter(&sheet.texts[at].0)?, n))).collect(),
            }
        };
        match sheet.marked(&home) {
            Ok(mut spots) => {
                spots.sort_unstable();
                spots.dedup();
                let all = spots.len();
                let found = carried(spots);
                let stale = all - found.len();
                if stale > 0 {
                    notices.push(format!("{path} 送的是 v{}，标出的 {all} 段里有 {stale} 段后来改过或分不清是哪一段，不再算标出。", sheet.round.version));
                }
                used.push(Used { path: path.clone(), platform: sheet.round.platform.clone(), version: sheet.round.version, marked: found.len(), stale });
                marks.extend(found);
            }
            Err(why) => waiting.push(format!("{path} {why}")),
        }
        match read_file(&home.join(&sheet.folder).join(CHANGES)).map(|bytes| bytes.map(|bytes| serde_json::from_slice::<Changes>(&bytes))) {
            Ok(None) => {}
            Ok(Some(Ok(changes))) => owner.extend(carried(sheet.owned(changes))),
            _ => notices.push(format!("{path}/{CHANGES} 读不懂，没认站主要改的段。")),
        }
    }
    let lines = |spots: &BTreeSet<Spot>| {
        let mut out: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
        for &(at, n) in spots {
            let piece = &last.pieces[at][n];
            out.entry(last.texts[at].0.clone()).or_default().push((piece.line, piece.end));
        }
        out
    };
    let known = !used.is_empty();
    if known {
        notices.extend(waiting.into_iter().map(|why| format!("{why}，照别的轮次标出的段查。")));
    } else {
        notices.push(format!("{}，没查只改标出的段。", waiting.join("；")));
    }
    Some(Latest {
        sent: Sent {
            chapters: last.texts.clone(), ordered: !last.round.unordered, marks: known.then(|| lines(&marks)),
            owner: lines(&owner).into_iter().map(|(file, lines)| (file, lines.into_iter().map(|(line, _)| line).collect())).collect(),
        },
        path: format!("{DIR}/{}", last.folder), version: last.round.version, used, marked: marks.len(),
    })
}
