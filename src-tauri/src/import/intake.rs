//! 文献入库（2.0.0 第 17 期，`decisions/0070`）：拖进来的文件、文件对话框选的、盯着的文件夹、贴的 DOI / ISBN / arXiv 号 / 网址、
//! BibTeX / RIS 的每一条，都只往 `import_queue` 写一行、叫醒后台线程。
//!
//! 后台一个线程（照 `metadata::work` 的样子：联网、读模型时不拿库锁；库被整个换掉以后这一步不再写），一次做一行的一步，
//! 每步写回 `step`、`found`、`status`，App 重开从 `step` 接着来：
//! - **recognize**：PDF 算 sha256；DOI、arXiv（去版本号）、ISBN 从文件名、PDF 属性、前两页的字（没字的第一页本机识别）里找；
//!   PDF 属性里像样的题名记成 `file` 来源。
//! - **dedup**：同一份文件已在库里 → `skipped`（`same_file`）；同 DOI / arXiv / ISBN 的条目已在 → PDF 挂上那条，`done`。
//! - **lookup**（不花钱，`metadata.enabled` 关着跳过）：DOI → doi.org；arXiv → Atom 接口（有正式 DOI 再查 DOI）；ISBN → Open Library；
//!   都没有、有可信的题名 → Crossref 按题名搜前 3 条，只认题名完全相同、第一作者或年份对得上的那条。断网、限流 → `next_try`
//!   往后推（1、5、15、60 分钟），先往下走到 write 用手里有的入库，回头补空的。
//! - **model**（花钱）：还缺题名、作者、年份里的一样，用「导入文献库」那一格读第一页。这一次超过 $0.5、或最近 24 小时
//!   `kb_import` 加上这次超过 $5 → `needs_you`（`spend`）。读不出题名 → `needs_you`（`unrecognized`）。
//! - **write**：题名（归一）+ 年份撞上已有的 → `needs_you`（`duplicate`）。不然建条目（`source = 'intake'`）或补已有的；
//!   字段照来源的先后（`user` 永远不动；`lookup` 换得掉 `file`、`model`；`model` 换得掉 `file`），记进 `field_sources`。
//!   PDF 复制进文件库（原文件不动），一批只备份一次（`before-import`）。不进 ⌘Z（和别的导入一样，条目照常能删）。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::AppState;
use crate::common::{Tx, err, new_uid};
use crate::edit::{self, By, CreatorInput, ItemPatch};
use crate::gateway::Model;
use crate::gateway::meter::Meter;
use crate::harness::ask::{Answer, AskCard};
use crate::harness::perms::{ChangeItem, Spend};
use crate::metadata::net::{self, Http, NetError, Outcome, Pacer};
use crate::metadata::{FoundCreator, Identifier};
use crate::search::DocRef;
use crate::text;

/// 单个文件最大多大
pub const MAX_BYTES: u64 = 200 * 1024 * 1024;
/// 存下来给模型读的前两页最多多少字
const PAGE_CHARS: usize = 4000;
/// 断网、限流以后隔多久再试（分钟）
const BACKOFF_MIN: [i64; 4] = [1, 5, 15, 60];
/// 补了这么多次还连不上：就这样了（条目已经在库里）
const MAX_ATTEMPTS: i64 = 10;
/// 花钱的门槛（agent-engine「花钱的规矩」）：一次、最近 24 小时
const SPEND_ONCE_USD: f64 = crate::harness::perms::SPEND_ASK_USD;
const SPEND_DAY_USD: f64 = 5.0;
/// 盯着的文件夹多久看一遍
pub const SCAN_EVERY: Duration = Duration::from_secs(20);

pub const QUEUED: &str = "queued";
pub const READING: &str = "reading";
pub const COMPLETING: &str = "completing";
pub const NEEDS_YOU: &str = "needs_you";
pub const DONE: &str = "done";
pub const FAILED: &str = "failed";
pub const SKIPPED: &str = "skipped";

/// 只收这几种（别的跳过并在行上说一句）
const EXTENSIONS: [&str; 3] = ["pdf", "bib", "ris"];

// ---------------- 存在 `found` 里的 ----------------

/// 一个来源给的字段（字段名是 Zotero 的；`title`、`date`、`container` 是虚拟名，写的时候落到这条的字段上）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Got {
    pub item_type: String,
    pub fields: BTreeMap<String, String>,
    pub creators: Vec<CreatorInput>,
    /// lookup：哪家（doi.org / crossref / arxiv / openlibrary）；model：模型名
    pub detail: Option<String>,
}

/// 一行认到的东西（`import_queue.found`）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Found {
    pub doi: Option<String>,
    pub arxiv: Option<String>,
    pub isbn: Option<String>,
    /// PDF 属性（题名能用才有）、文件名
    pub file: Option<Got>,
    /// BibTeX / RIS 的这一条
    pub record: Option<Got>,
    pub lookup: Option<Got>,
    pub model: Option<Got>,
    /// 站主在「要你看」里写的题名
    pub user_title: Option<String>,
    /// 前两页的字（给模型读）
    pub page: String,
    /// 题名年份撞上的已有条目
    pub dup: Vec<i64>,
    /// 站主在「要你看」里答的：merge:<条目> / new / read / noread
    pub answer: Option<String>,
    /// 读第一页这一次最多花多少
    pub spend_usd: Option<f64>,
    /// 一批：一起拖进来、一起贴的（Agent 的「补全这批」认它）
    pub batch: i64,
    /// 联网补全还没做成（断网、限流）
    pub offline: bool,
    pub model_tried: bool,
    /// 站主收起了（失败的、跳过的、要你看的）
    pub dismissed: bool,
    /// 已经入过库（建了或补了条目）：之后条目被删、进了回收站，回头补的不再建一条
    pub wrote: bool,
    /// BibTeX / RIS 的标签
    pub tags: Vec<String>,
    /// 说一句（模型没读成为什么）
    pub note: Option<String>,
}

/// 界面上的一行
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntakeRow {
    pub uid: String,
    pub label: String,
    pub kind: String,
    pub status: String,
    pub reason: Option<String>,
    pub error: Option<String>,
    pub item_id: Option<i64>,
    pub title: Option<String>,
    pub updated_at: String,
    /// 在等再试（断网、限流）：什么时候；界面靠它决定要不要兜底地拉
    pub next_try: Option<String>,
}

#[derive(Clone, Debug)]
struct Job {
    id: i64,
    uid: String,
    kind: String,
    source: String,
    label: String,
    staged: Option<String>,
    sha256: Option<String>,
    status: String,
    step: String,
    reason: Option<String>,
    found: Found,
    item_id: Option<i64>,
    attempts: i64,
}

impl Job {
    /// PDF 在哪：拖进来的暂存那份，别的是原路径
    fn path(&self) -> PathBuf {
        PathBuf::from(self.staged.as_deref().unwrap_or(&self.source))
    }
    fn stem(&self) -> String {
        Path::new(&self.label).file_stem().and_then(|s| s.to_str()).filter(|s| !s.trim().is_empty()).unwrap_or(&self.label).to_string()
    }
}

const JOB_COLUMNS: &str = "id, uid, kind, source, label, staged, sha256, status, step, reason, found, item_id, attempts";

fn job_of(r: &rusqlite::Row) -> rusqlite::Result<Job> {
    let found: String = r.get(10)?;
    Ok(Job {
        id: r.get(0)?,
        uid: r.get(1)?,
        kind: r.get(2)?,
        source: r.get(3)?,
        label: r.get(4)?,
        staged: r.get(5)?,
        sha256: r.get(6)?,
        status: r.get(7)?,
        step: r.get(8)?,
        reason: r.get(9)?,
        found: serde_json::from_str(&found).unwrap_or_default(),
        item_id: r.get(11)?,
        attempts: r.get(12)?,
    })
}

fn job(c: &Connection, uid: &str) -> Result<Job, String> {
    c.query_row(&format!("SELECT {JOB_COLUMNS} FROM import_queue WHERE uid = ?1"), [uid], job_of).optional().map_err(err)?.ok_or_else(|| "找不到这一行，可能已经收起了。".to_string())
}

/// 一行的新样子（写回库）
#[derive(Clone, Debug)]
struct Next {
    status: &'static str,
    step: &'static str,
    reason: Option<&'static str>,
    error: Option<String>,
    next_try: Option<String>,
}

impl Next {
    fn go(status: &'static str, step: &'static str) -> Next {
        Next { status, step, reason: None, error: None, next_try: None }
    }
    fn ask(reason: &'static str, step: &'static str) -> Next {
        Next { status: NEEDS_YOU, step, reason: Some(reason), error: None, next_try: None }
    }
}

fn save(c: &Connection, j: &Job, n: &Next, now: &str) -> Result<(), String> {
    c.execute(
        "UPDATE import_queue SET status = ?2, step = ?3, reason = ?4, error = ?5, next_try = ?6, found = ?7, item_id = ?8, attempts = ?9, sha256 = ?10, updated_at = ?11 WHERE id = ?1",
        params![j.id, n.status, n.step, n.reason, n.error, n.next_try, serde_json::to_string(&j.found).map_err(err)?, j.item_id, j.attempts, j.sha256, now],
    )
    .map_err(err)?;
    Ok(())
}

// ---------------- 运行时（AppState 里的一份） ----------------

/// 后台线程的闹钟、做过备份的批、盯文件夹时上次看到的样子；测试里能换掉联网
#[derive(Default)]
pub struct Runtime {
    wake: (Mutex<bool>, Condvar),
    started: AtomicBool,
    pub(crate) cancel: AtomicBool,
    /// 测试里换成录好的回应（正式用 `net::Ureq`）
    pub(crate) net: Mutex<Option<Arc<dyn Http>>>,
    /// 做过「导入前」备份的批
    backed: Mutex<HashSet<i64>>,
    /// 盯文件夹：路径 → 上次看到的（大小, 修改时间）
    pub(crate) seen: Mutex<HashMap<String, (u64, String)>>,
}

impl Runtime {
    /// 有新的一行了、站主答了：别等
    pub fn nudge(&self) {
        let (m, cv) = &self.wake;
        if let Ok(mut w) = m.lock() {
            *w = true;
            cv.notify_all();
        }
    }

    /// 退出：线程在下一步之前停下
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.nudge();
    }

    fn sleep(&self, d: Duration) {
        let (m, cv) = &self.wake;
        let Ok(mut w) = m.lock() else { return };
        if !*w {
            w = match cv.wait_timeout(w, d) {
                Ok((g, _)) => g,
                Err(_) => return,
            };
        }
        *w = false;
    }
}

/// 后台看到的库：这一步开始以后库被整个换掉（恢复）了，就不再读写
pub(crate) struct Guard<'a> {
    pub state: &'a AppState,
    epoch: u64,
}

impl<'a> Guard<'a> {
    pub fn new(state: &'a AppState) -> Self {
        Guard { state, epoch: state.epoch.load(Ordering::SeqCst) }
    }
}

impl crate::metadata::Db for Guard<'_> {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        self.state.with_db(|c| if self.state.epoch.load(Ordering::SeqCst) == self.epoch { f(c) } else { Err("文献库已恢复成别的版本，这一步没做".into()) })
    }
}

use crate::metadata::Db as _;

/// 做一步要用的（App 里由 `start` 造；测试里给录好的回应、模拟模型）
pub struct Deps<'a> {
    pub http: &'a dyn Http,
    /// 「导入文献库」那一格的模型和账本
    pub make_model: &'a dyn Fn() -> Result<(Box<dyn Model>, Meter), String>,
    /// 前两页的字（没字的第一页本机识别）
    pub read_pages: &'a dyn Fn(&Path) -> String,
    /// 现在（Unix 秒）
    pub now: &'a dyn Fn() -> i64,
    pub cancel: &'a AtomicBool,
}

fn iso(secs: i64) -> String {
    text::iso_from_unix(secs, 0)
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or_default()
}

// ---------------- 进队列 ----------------

/// 要进队列的一行
#[derive(Clone, Debug, Default)]
pub struct NewJob {
    pub kind: String,
    pub source: String,
    pub label: String,
    pub staged: Option<String>,
    pub watch_id: Option<i64>,
    pub file_size: Option<i64>,
    pub file_mtime: Option<String>,
    pub found: Found,
    /// 进来就是跳过的（认不出的文件）：一句为什么
    pub skip: Option<String>,
}

/// 这一批的号：还有没做完的、或一分钟内进来过的，算同一批；不然新开一批。
/// 收起了的、已经入库只在等回头补的（`wrote`）不算没做完（不然一批的号永远停在那里）
fn batch_now(c: &Connection, now: &str) -> Result<i64, String> {
    let recent = iso(text_secs(now) - 60);
    let open: Option<i64> = c
        .query_row(
            "SELECT json_extract(found, '$.batch') FROM import_queue
              WHERE COALESCE(json_extract(found, '$.dismissed'), 0) = 0
                AND (status IN ('queued', 'reading', 'needs_you') OR (status = 'completing' AND COALESCE(json_extract(found, '$.wrote'), 0) = 0) OR created_at >= ?1)
              ORDER BY id DESC LIMIT 1",
            [recent],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?
        .flatten();
    match open {
        Some(b) => Ok(b),
        None => {
            let max: Option<i64> = c.query_row("SELECT MAX(json_extract(found, '$.batch')) FROM import_queue", [], |r| r.get(0)).map_err(err)?;
            Ok(max.unwrap_or(0) + 1)
        }
    }
}

/// 库里的时间（ISO）→ Unix 秒（认不出是 0）
fn text_secs(iso: &str) -> i64 {
    let n = |a: usize, b: usize| iso.get(a..b).and_then(|s| s.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d)) = (n(0, 4), n(5, 7), n(8, 10)) else { return 0 };
    let (h, mi, s) = (n(11, 13).unwrap_or(0), n(14, 16).unwrap_or(0), n(17, 19).unwrap_or(0));
    // Howard Hinnant 的 days_from_civil
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    days * 86400 + h * 3600 + mi * 60 + s
}

/// 写进队列，交回 uid
pub fn enqueue(c: &Connection, j: NewJob, now: &str) -> Result<String, String> {
    let uid = new_uid()?;
    let mut found = j.found;
    found.batch = batch_now(c, now)?;
    let (status, step) = if j.skip.is_some() { (SKIPPED, "done") } else { (QUEUED, "recognize") };
    c.execute(
        "INSERT INTO import_queue (uid, kind, source, label, staged, watch_id, file_size, file_mtime, status, step, error, found, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13)",
        params![uid, j.kind, j.source, j.label, j.staged, j.watch_id, j.file_size, j.file_mtime, status, step, j.skip, serde_json::to_string(&found).map_err(err)?, now],
    )
    .map_err(err)?;
    Ok(uid)
}

fn ext_of(name: &str) -> String {
    Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// 不让收的地方：`~/Zotero`（Zotero 的文献库，CLAUDE.md 规则 4）和它里面的、Pith 自己的数据目录
pub fn forbidden(path: &Path, home: &Path, data: &Path) -> Option<String> {
    let real = real_path(path);
    let under = |base: &Path| real.starts_with(real_path(base));
    if under(&home.join("Zotero")) {
        return Some("~/Zotero 是 Zotero 的文献库，不从那里收文件。".into());
    }
    if under(data) {
        return Some("这是 Pith 自己的数据文件夹，不从那里收文件。".into());
    }
    None
}

/// 解开符号链接的路径（还不存在的部分照原样接在最近一层存在的后面；macOS 的 /var 是 /private/var）
fn real_path(p: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut cur = p.to_path_buf();
    loop {
        if let Ok(r) = cur.canonicalize() {
            return rest.iter().rev().fold(r, |acc: PathBuf, x| acc.join(x));
        }
        match (cur.file_name().map(|n| n.to_os_string()), cur.parent()) {
            (Some(n), Some(parent)) => {
                rest.push(n);
                cur = parent.to_path_buf();
            }
            _ => return p.to_path_buf(),
        }
    }
}

/// BibTeX / RIS 的原文 → 一条一行
pub fn records_of(name: &str, text: &str) -> Result<Vec<NewJob>, String> {
    let format = super::formats::detect_format(name, text).ok_or("认不出是 BibTeX 还是 RIS。")?;
    let parsed = super::formats::parse(format, text)?;
    if parsed.records.is_empty() {
        return Err("里面没有找到文献记录。".into());
    }
    Ok(parsed
        .records
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let label = r.fields.get("title").map(|t| crate::harness::tools::short(t, 80)).unwrap_or_else(|| format!("{name} 第 {} 条", i + 1));
            let got = got_of_record(r);
            let mut found = Found { record: Some(got), tags: r.tags.clone(), ..Default::default() };
            found.doi = r.fields.get("DOI").and_then(|d| text::normalize_doi(d));
            found.isbn = r.fields.get("ISBN").and_then(|i| text::normalize_isbn(i)).and_then(|i| text::isbn13(&i));
            let hay = ["extra", "url", "bibtex:eprint", "archiveID"].iter().filter_map(|k| r.fields.get(*k)).cloned().collect::<Vec<_>>().join("\n");
            found.arxiv = arxiv_in(&hay);
            NewJob { kind: "record".into(), source: r.raw.clone(), label, found, ..Default::default() }
        })
        .collect())
}

fn got_of_record(r: &super::formats::Record) -> Got {
    let mut fields = r.fields.clone();
    if let Some(d) = &r.date {
        fields.insert("date".into(), d.raw.clone());
    }
    let creators = r.creators.iter().map(|c| CreatorInput { role: c.role.clone(), family: c.family.clone(), given: c.given.clone(), literal: c.literal.clone() }).collect();
    Got { item_type: r.item_type.clone(), fields, creators, detail: None }
}

/// 一个文件 → 几行（PDF 一行；BibTeX / RIS 一条一行；别的一行「跳过」）
fn file_jobs(path: &Path) -> Vec<NewJob> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let skip = |why: String| vec![NewJob { kind: "file".into(), source: path.display().to_string(), label: name.clone(), skip: Some(why), ..Default::default() }];
    match ext_of(&name).as_str() {
        "pdf" => {
            let meta = std::fs::metadata(path).ok();
            vec![NewJob {
                kind: "pdf".into(),
                source: path.display().to_string(),
                label: name.clone(),
                file_size: meta.as_ref().map(|m| m.len() as i64),
                file_mtime: meta.as_ref().and_then(|m| m.modified().ok()).map(time_iso),
                ..Default::default()
            }]
        }
        "bib" | "ris" => {
            let read = std::fs::metadata(path)
                .map_err(|e| format!("读不了：{e}"))
                .and_then(|m| if m.len() > 64 * 1024 * 1024 { Err("文件太大，不像文献数据。".to_string()) } else { Ok(()) })
                .and_then(|_| std::fs::read(path).map_err(|e| format!("读不了：{e}")))
                .and_then(|b| String::from_utf8(b).map_err(|_| "不是 UTF-8 编码。".to_string()))
                .and_then(|t| records_of(&name, &t));
            match read {
                Ok(v) => v,
                Err(e) => skip(e),
            }
        }
        _ => skip("只收 PDF、BibTeX、RIS。".into()),
    }
}

pub fn time_iso(t: std::time::SystemTime) -> String {
    let d = t.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    text::iso_from_unix(d.as_secs() as i64, d.subsec_millis())
}

/// 文件夹里（往下走）的 PDF、BibTeX、RIS：跳过隐藏的、符号链接（链出去可能到 ~/Zotero），最多 2000 个、8 层
fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 || out.len() >= 2000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    // 目录项自己的类型（不跟着链接走）
    let mut entries: Vec<(PathBuf, std::fs::FileType)> = rd.filter_map(|e| e.ok()).filter_map(|e| Some((e.path(), e.file_type().ok()?))).collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (p, ft) in entries {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.starts_with('.') || ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            walk(&p, out, depth + 1);
        } else if ft.is_file() && EXTENSIONS.contains(&ext_of(&name).as_str()) {
            out.push(p);
        }
        if out.len() >= 2000 {
            return;
        }
    }
}

/// 文件对话框选的文件、文件夹 → 要进队列的几行。往下走、读 BibTeX / RIS 都在这里（不拿库锁）；
/// 选的本身是链接的照解开以后的路径查 `forbidden`
pub fn jobs_of_paths(paths: &[String], home: &Path, data: &Path) -> Result<Vec<NewJob>, String> {
    let mut files = Vec::new();
    for p in paths {
        let path = PathBuf::from(p);
        if let Some(why) = forbidden(&path, home, data) {
            return Err(why);
        }
        if path.is_dir() {
            walk(&path, &mut files, 0);
        } else if path.is_file() {
            files.push(path);
        } else {
            return Err(format!("找不到「{}」。", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone())));
        }
    }
    Ok(files.iter().flat_map(|f| file_jobs(f)).collect())
}

/// 几行一起进队列（一个事务），交回 uid
pub fn enqueue_all(c: &Connection, jobs: Vec<NewJob>, now: &str) -> Result<Vec<String>, String> {
    let tx = Tx::begin(c)?;
    let mut out = Vec::new();
    for j in jobs {
        out.push(enqueue(&tx, j, now)?);
    }
    tx.commit()?;
    Ok(out)
}

/// 文件对话框选的文件、文件夹 → 几行（交回它们的 uid）。App 里分两段：先 `jobs_of_paths`（锁外），再 `enqueue_all`
#[cfg(test)]
pub fn add_paths(c: &Connection, paths: &[String], home: &Path, data: &Path, now: &str) -> Result<Vec<String>, String> {
    enqueue_all(c, jobs_of_paths(paths, home, data)?, now)
}

/// 贴的字：BibTeX / RIS 原文一条一行；不然一个个认 DOI、arXiv、ISBN、网址
pub fn add_text(c: &Connection, input: &str, now: &str) -> Result<Vec<String>, String> {
    enqueue_all(c, jobs_of_text(input)?, now)
}

pub fn jobs_of_text(input: &str) -> Result<Vec<NewJob>, String> {
    let t = input.trim();
    if t.is_empty() {
        return Err("没有贴东西。".into());
    }
    if let Some(f) = super::formats::detect_format("", t)
        && f != super::formats::Format::CslJson
    {
        return records_of("贴的", t);
    }
    let mut out: Vec<NewJob> = Vec::new();
    let mut seen = HashSet::new();
    for tok in t.split(|c: char| c.is_whitespace() || ",，;；".contains(c)).map(|x| x.trim_matches(|c: char| "。.\"“”'‘’()（）<>《》".contains(c))) {
        if tok.is_empty() {
            continue;
        }
        let low = tok.to_ascii_lowercase();
        let job = if low.starts_with("http://") || low.starts_with("https://") {
            let (doi, arxiv, _) = ids_in(tok);
            match (doi, arxiv) {
                (Some(d), _) if low.contains("doi.org/") => Some(("doi", d)),
                (_, Some(a)) if low.contains("arxiv.org/") => Some(("arxiv", a)),
                _ => Some(("url", tok.to_string())),
            }
        } else if let Some(d) = text::normalize_doi(tok).filter(|d| d.contains('/') && d.len() > 7) {
            Some(("doi", d))
        } else if let Some(a) = arxiv_in(tok).or_else(|| arxiv_bare(tok)) {
            Some(("arxiv", a))
        } else {
            let isbn_tok = low.strip_prefix("isbn:").or_else(|| low.strip_prefix("isbn")).unwrap_or(&low).to_string();
            crate::metadata::isbn_checked(&isbn_tok).map(|i| ("isbn", i))
        };
        if let Some((kind, id)) = job
            && seen.insert(format!("{kind}:{}", id.to_lowercase()))
        {
            let mut found = Found::default();
            match kind {
                "doi" => found.doi = Some(id.clone()),
                "arxiv" => found.arxiv = Some(id.clone()),
                "isbn" => found.isbn = Some(id.clone()),
                _ => {}
            }
            let label = match kind {
                "doi" => format!("DOI {id}"),
                "arxiv" => format!("arXiv {id}"),
                "isbn" => format!("ISBN {id}"),
                _ => id.clone(),
            };
            out.push(NewJob { kind: kind.into(), source: id, label, found, ..Default::default() });
        }
    }
    if out.is_empty() {
        return Err("认不出 DOI、ISBN、arXiv 号或网址。".into());
    }
    Ok(out)
}

/// 拖进来的字节：PDF 暂存进数据目录的 intake/（入库后删），BibTeX / RIS 直接读成记录。交回要进队列的几行（不碰库：
/// 暂存、读都在库锁外面做，再 `enqueue_all`；进不了队列的暂存文件下次启动时 `sweep_staged` 删）
pub fn upload_jobs(intake_dir: &Path, name: &str, bytes: &[u8]) -> Result<Vec<NewJob>, String> {
    let name = name.trim();
    let name = Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "未命名".into());
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("「{name}」超过 200 MB，没收。"));
    }
    let ext = ext_of(&name);
    let jobs = match ext.as_str() {
        "pdf" => {
            if !bytes.starts_with(b"%PDF") && !bytes.windows(4).take(1024).any(|w| w == b"%PDF") {
                return Err(format!("「{name}」不是 PDF。"));
            }
            std::fs::create_dir_all(intake_dir).map_err(|e| format!("暂存不了：{e}"))?;
            let staged = intake_dir.join(format!("{}.pdf", new_uid()?));
            std::fs::write(&staged, bytes).map_err(|e| format!("暂存不了：{e}"))?;
            vec![NewJob { kind: "pdf".into(), source: name.clone(), label: name.clone(), staged: Some(staged.display().to_string()), file_size: Some(bytes.len() as i64), ..Default::default() }]
        }
        "bib" | "ris" => {
            let text = String::from_utf8(bytes.to_vec()).map_err(|_| format!("「{name}」不是 UTF-8 编码。"))?;
            records_of(&name, &text)?
        }
        _ => vec![NewJob { kind: "file".into(), source: name.clone(), label: name.clone(), skip: Some("只收 PDF、BibTeX、RIS。".into()), ..Default::default() }],
    };
    Ok(jobs)
}

// ---------------- 认标识 ----------------

static ARXIV_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)arxiv(?:\.org)?\s*[:/]?\s*(?:abs/|pdf/)?\s*(\d{4}\.\d{4,5}(?:v\d+)?|[a-z][a-z\-]+(?:\.[a-z]{2})?/\d{7}(?:v\d+)?)").expect("arXiv 的正则")
});
static ARXIV_BARE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(\d{4}\.\d{4,5})(v\d+)?$").expect("arXiv 号的正则"));
static ISBN_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)ISBN(?:-1[03])?\s*[:：]?\s*([0-9][0-9\- ]{8,16}[0-9Xx])").expect("ISBN 的正则"));

/// 字里的 arXiv 号（带「arXiv」字样的；新旧两种写法；去掉版本号）
pub fn arxiv_in(s: &str) -> Option<String> {
    ARXIV_RE.captures(s).and_then(|c| c.get(1)).map(|m| net::arxiv_base(m.as_str()))
}

/// 光一个新写法的号（「2301.01234v2」，文件名常这样）
fn arxiv_bare(s: &str) -> Option<String> {
    ARXIV_BARE.captures(s.trim()).and_then(|c| c.get(1)).map(|m| m.as_str().to_string())
}

/// 字里的（DOI, arXiv, ISBN）
pub fn ids_in(s: &str) -> (Option<String>, Option<String>, Option<String>) {
    let doi = crate::kb::to_library::find_doi(s).and_then(|d| text::normalize_doi(&d));
    let arxiv = arxiv_in(s);
    let isbn = ISBN_RE.captures_iter(s).filter_map(|c| c.get(1)).find_map(|m| crate::metadata::isbn_checked(&m.as_str().replace(' ', "")));
    (doi, arxiv, isbn)
}

// ---------------- 后台的一步 ----------------

/// 下一行能做的：在认、在补，`next_try` 到了的
/// 下一行能做的：在等再试的跳过，但「写」不等（断网时先入库，入了库再等）
fn next_job(c: &Connection, now: &str) -> Result<Option<Job>, String> {
    c.query_row(
        &format!("SELECT {JOB_COLUMNS} FROM import_queue WHERE status IN ('queued', 'reading', 'completing') AND (next_try IS NULL OR next_try <= ?1 OR step = 'write') ORDER BY id LIMIT 1"),
        [now],
        job_of,
    )
    .optional()
    .map_err(err)
}

/// 下一次 `next_try`（没有在等的是 None）：线程睡到那时
pub fn next_wake(c: &Connection) -> Result<Option<i64>, String> {
    let t: Option<String> = c.query_row("SELECT MIN(next_try) FROM import_queue WHERE status = 'completing' AND next_try IS NOT NULL", [], |r| r.get(0)).map_err(err)?;
    Ok(t.map(|t| text_secs(&t)))
}

/// 做一步：取下一行能做的，做它的这一步。没有能做的交回 Ok(None)；做了交回（那一行的 uid, 库里的条目变了没有）
pub fn step(state: &AppState, deps: &Deps, pacer: &mut Pacer) -> Result<Option<(String, bool)>, String> {
    let g = Guard::new(state);
    let now = (deps.now)();
    let Some(mut j) = g.with(|c| next_job(c, &iso(now)))? else { return Ok(None) };
    let uid = j.uid.clone();
    match run_step(&g, deps, pacer, &mut j, now) {
        Ok(changed) => Ok(Some((uid, changed))),
        Err(e) => {
            g.with(|c| save(c, &j, &Next { status: FAILED, step: step_name(&j.step), reason: None, error: Some(e.clone()), next_try: None }, &iso(now)))?;
            Ok(Some((uid, false)))
        }
    }
}

/// 存着的步名 → 'static（认不得的从头来）
fn step_name(s: &str) -> &'static str {
    match s {
        "dedup" => "dedup",
        "lookup" => "lookup",
        "model" => "model",
        "write" => "write",
        "done" => "done",
        _ => "recognize",
    }
}

/// 这一步：交回库里的条目变了没有
fn run_step(g: &Guard, deps: &Deps, pacer: &mut Pacer, j: &mut Job, now: i64) -> Result<bool, String> {
    let stamp = iso(now);
    if j.status == QUEUED {
        j.status = READING.into();
        g.with(|c| save(c, j, &Next::go(READING, step_name(&j.step)), &stamp))?;
    }
    // 入过库、回头补的：条目已经被删了（清空回收站时 item_id 变空）或进了回收站，就到这里，不再补、更不再建一条
    if j.found.wrote && ["lookup", "model", "write"].contains(&step_name(&j.step)) {
        let alive = match j.item_id {
            Some(i) => g.with(|c| c.query_row("SELECT 1 FROM items WHERE id = ?1 AND deleted_at IS NULL", [i], |_| Ok(())).optional().map_err(err))?.is_some(),
            None => false,
        };
        if !alive {
            j.found.offline = false;
            g.with(|c| save(c, j, &Next::go(DONE, "done"), &stamp))?;
            return Ok(false);
        }
    }
    match step_name(&j.step) {
        "recognize" => {
            recognize(g, deps, j)?;
            g.with(|c| save(c, j, &Next::go(READING, "dedup"), &stamp))?;
            Ok(false)
        }
        "dedup" => dedup(g, j, &stamp),
        "lookup" => lookup(g, deps, pacer, j, now),
        "model" => model(g, deps, j, &stamp),
        "write" => write(g, j, now),
        _ => {
            g.with(|c| save(c, j, &Next::go(DONE, "done"), &stamp))?;
            Ok(false)
        }
    }
}

/// recognize：PDF 算 sha256、读属性和前两页、认标识；记录、标识的行这一步没什么要做
fn recognize(g: &Guard, deps: &Deps, j: &mut Job) -> Result<(), String> {
    match j.kind.as_str() {
        "pdf" => {
            let path = j.path();
            let meta = std::fs::metadata(&path).map_err(|_| "找不到这个文件了。".to_string())?;
            if meta.len() > MAX_BYTES {
                return Err("文件超过 200 MB，没收。".into());
            }
            let (sha, _) = zotero_import::util::hash_file(&path).map_err(|e| format!("读不了这个文件：{e}"))?;
            j.sha256 = Some(sha);
            let doc = engine_pdf::Document::open(&path).map_err(|e| match e {
                engine_pdf::Error::Locked | engine_pdf::Error::WrongPassword => "PDF 加了打开密码，读不了。".to_string(),
                e => format!("打不开这个 PDF：{e}"),
            })?;
            let info = doc.info();
            drop(doc);
            let page = (deps.read_pages)(&path);
            let mut hay = vec![j.label.clone()];
            hay.extend(info.title.clone());
            hay.extend(info.subject.clone());
            hay.extend(info.keywords.clone());
            hay.push(page.clone());
            let all = hay.join("\n");
            let (doi, arxiv, isbn) = ids_in(&all);
            j.found.doi = j.found.doi.take().or(doi);
            j.found.arxiv = j.found.arxiv.take().or(arxiv).or_else(|| arxiv_bare(&j.stem()));
            j.found.isbn = j.found.isbn.take().or(isbn);
            let mut file = Got::default();
            if let Some(t) = info.title.as_deref().map(str::trim).filter(|t| crate::kb::files::pdf_title_usable(t)) {
                file.fields.insert("title".into(), t.to_string());
                // 题名能用时作者也照属性记（不能用的属性多半是排版软件写的）
                if let Some(a) = info.author.as_deref() {
                    file.creators = a.split([';', '；', '、']).map(str::trim).filter(|x| !x.is_empty()).map(creator_of).collect();
                }
            }
            j.found.file = Some(file);
            j.found.page = page.chars().take(PAGE_CHARS).collect();
        }
        "url" => {
            let (doi, arxiv, _) = ids_in(&j.source);
            j.found.doi = j.found.doi.take().or(doi);
            j.found.arxiv = j.found.arxiv.take().or(arxiv);
            let mut file = Got { item_type: "webpage".into(), ..Default::default() };
            file.fields.insert("url".into(), j.source.clone());
            j.found.file = Some(file);
        }
        _ => {}
    }
    let _ = g;
    Ok(())
}

fn creator_of(name: &str) -> CreatorInput {
    let f = net::split_name(name);
    CreatorInput { role: "author".into(), family: f.family, given: f.given, literal: f.literal }
}

/// 同一个标识的条目已在库里（不在回收站）
fn by_ids(c: &Connection, f: &Found) -> Result<Option<i64>, String> {
    if let Some(d) = &f.doi
        && let Some(i) = crate::kb::to_library::item_by_doi(c, d)?
    {
        return Ok(Some(i));
    }
    if let Some(a) = &f.arxiv {
        let hit: Option<i64> = c
            .query_row(
                "SELECT f.item_id FROM item_fields f JOIN items i ON i.id = f.item_id WHERE i.deleted_at IS NULL
                   AND ((f.field = 'archiveID' AND lower(f.value) = lower('arXiv:' || ?1)) OR (f.field IN ('extra', 'url') AND lower(f.value) LIKE '%' || lower(?1) || '%'))
                 ORDER BY f.item_id LIMIT 1",
                [a],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        if hit.is_some() {
            return Ok(hit);
        }
    }
    if let Some(i) = &f.isbn {
        let hit: Option<i64> = c.query_row("SELECT id FROM items WHERE deleted_at IS NULL AND isbn = ?1 ORDER BY id LIMIT 1", [i], |r| r.get(0)).optional().map_err(err)?;
        if hit.is_some() {
            return Ok(hit);
        }
    }
    Ok(None)
}

/// dedup：同一份文件 → 跳过；同一个标识 → PDF 挂上那条
fn dedup(g: &Guard, j: &mut Job, stamp: &str) -> Result<bool, String> {
    if let Some(sha) = j.sha256.clone() {
        let hit: Option<Option<i64>> = g.with(|c| {
            if let Some(att) = crate::kb::pdf::library_by_sha(c, &sha)? {
                return c.query_row("SELECT item_id FROM attachments WHERE id = ?1", [att], |r| r.get(0)).map(Some).map_err(err);
            }
            // 队列里前面同一份还在做、还没入库（入了库的看上面的附件；做完的、要你看的不算：条目可能删了，要你看的可能被收起）
            c.query_row(
                "SELECT item_id FROM import_queue WHERE sha256 = ?1 AND id < ?2 AND status IN ('queued', 'reading', 'completing') AND item_id IS NULL ORDER BY id LIMIT 1",
                params![sha, j.id],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()
            .map_err(err)
        })?;
        if let Some(item) = hit {
            j.item_id = item;
            g.with(|c| save(c, j, &Next { status: SKIPPED, step: "done", reason: Some("same_file"), error: None, next_try: None }, stamp))?;
            drop_staged(j);
            return Ok(false);
        }
    }
    if let Some(item) = g.with(|c| by_ids(c, &j.found))? {
        let changed = attach_to(g, j, item, stamp)?;
        return Ok(changed);
    }
    g.with(|c| save(c, j, &Next::go(COMPLETING, "lookup"), stamp))?;
    Ok(false)
}

/// 同一个标识的条目已在：PDF 挂上（已有同一份的不挂）、空的字段补上，这一行做完
fn attach_to(g: &Guard, j: &mut Job, item: i64, stamp: &str) -> Result<bool, String> {
    ensure_backup(g, j.found.batch)?;
    let refs = write_tx(g, j, |c, j| {
        let mut refs = merge_into(c, item, j, true)?;
        refs.extend(attach_pdf(c, &g.state.paths.attachments, j, item)?);
        j.item_id = Some(item);
        j.found.wrote = true;
        save(c, j, &Next::go(DONE, "done"), stamp)?;
        Ok(refs)
    })?;
    after_write(g, j, &refs);
    Ok(true)
}

/// 写库的一步（一个事务）。没成：事务撤了，这一行的条目号、`wrote` 退回原样（不留指向撤掉的条目的号），
/// 这一步新复制进文件库的 PDF 也删掉（撤了以后没有谁用它）
fn write_tx<T>(g: &Guard, j: &mut Job, f: impl FnOnce(&Connection, &mut Job) -> Result<T, String>) -> Result<T, String> {
    let before = (j.item_id, j.found.wrote);
    let stored = match (j.kind.as_str(), &j.sha256) {
        ("pdf", Some(sha)) => Some(g.state.paths.attachments.join(crate::store::rel_path(sha, &crate::store::ext_for(Some(&j.label), None)))),
        _ => None,
    };
    let r = g.with(|c| {
        let fresh = stored.as_ref().is_some_and(|p| !p.exists());
        let r = (|| {
            let tx = Tx::begin(c)?;
            let out = f(&tx, j)?;
            tx.commit()?;
            Ok(out)
        })();
        if r.is_err()
            && fresh
            && let Some(p) = &stored
        {
            crate::store::remove_created(&g.state.paths.attachments, std::slice::from_ref(p));
        }
        r
    });
    if r.is_err() {
        (j.item_id, j.found.wrote) = before;
    }
    r
}

fn drop_staged(j: &Job) {
    if let Some(s) = &j.staged {
        let _ = std::fs::remove_file(s);
    }
}

fn after_write(g: &Guard, j: &Job, refs: &[DocRef]) {
    let _ = g.with(|c| {
        if let Err(e) = crate::search::update(c, refs) {
            eprintln!("更新搜索索引失败：{e}");
        }
        Ok(())
    });
    drop_staged(j);
}

/// 一批只备一次（「导入前」）；备成了才记下（没备成的下次再备）
fn ensure_backup(g: &Guard, batch: i64) -> Result<(), String> {
    let done = g.state.intake.backed.lock().map(|b| b.contains(&batch)).unwrap_or(false);
    if !done {
        g.with(|c| super::backup_before(c, &g.state.paths.backups).map(|_| ()))?;
        if let Ok(mut b) = g.state.intake.backed.lock() {
            b.insert(batch);
        }
    }
    Ok(())
}

fn got_of_found(f: crate::metadata::Found) -> Got {
    let creators = f.creators.into_iter().map(|c: FoundCreator| CreatorInput { role: c.role, family: c.family, given: c.given, literal: c.literal }).collect();
    Got { item_type: f.item_type, fields: f.fields, creators, detail: Some(f.source) }
}

/// 可信的题名（只认元数据、记录、站主写的，不拿文件名）
fn trusted_title(f: &Found) -> Option<String> {
    f.user_title
        .clone()
        .or_else(|| f.record.as_ref().and_then(|r| r.fields.get("title").cloned()))
        .or_else(|| f.file.as_ref().and_then(|r| r.fields.get("title").cloned()))
        .filter(|t| !t.trim().is_empty())
}

fn first_family(f: &Found) -> Option<String> {
    [f.record.as_ref(), f.file.as_ref(), f.model.as_ref()].into_iter().flatten().find_map(|g| g.creators.first()).and_then(|c| c.family.clone().or(c.literal.clone()))
}

fn year_of(f: &Found) -> Option<i64> {
    [f.lookup.as_ref(), f.record.as_ref(), f.model.as_ref()].into_iter().flatten().find_map(|g| g.fields.get("date")).and_then(|d| text::parse_date(d).year.map(i64::from))
}

/// 联网查：DOI → arXiv（有 DOI 再查 DOI）→ ISBN → 有可信的题名时 Crossref 认 DOI。查到的交回；也会补上认到的 DOI
pub(crate) fn fetch(http: &dyn Http, pacer: &mut Pacer, f: &mut Found) -> Result<Option<Got>, NetError> {
    let mut arxiv_got: Option<Got> = None;
    if f.doi.is_none()
        && let Some(a) = f.arxiv.clone()
        && let Outcome::Found(x) = net::lookup_arxiv(http, pacer, &a)?
    {
        let g = got_of_found(x);
        if let Some(d) = g.fields.get("DOI").and_then(|d| text::normalize_doi(d)) {
            f.doi = Some(d);
        }
        arxiv_got = Some(g);
    }
    if f.doi.is_none()
        && f.isbn.is_none()
        && arxiv_got.is_none()
        && let Some(t) = trusted_title(f)
    {
        let cands = net::crossref_search(http, pacer, &t)?;
        if let Some(d) = net::crossref_pick(&cands, &t, first_family(f).as_deref(), year_of(f)) {
            f.doi = Some(d);
        }
    }
    if let Some(d) = f.doi.clone()
        && let Outcome::Found(x) = net::lookup(http, pacer, &Identifier::Doi(d))?
    {
        let mut g = got_of_found(x);
        // 查到正式发表的：arXiv 那份只补它没有的（摘要、网址）
        if let Some(a) = arxiv_got {
            for (k, v) in a.fields {
                if !["repository", "archiveID"].contains(&k.as_str()) {
                    g.fields.entry(k).or_insert(v);
                }
            }
        }
        return Ok(Some(g));
    }
    if arxiv_got.is_some() {
        return Ok(arxiv_got);
    }
    if let Some(i) = f.isbn.clone()
        && let Outcome::Found(x) = net::lookup(http, pacer, &Identifier::Isbn(i))?
    {
        return Ok(Some(got_of_found(x)));
    }
    Ok(None)
}

/// lookup：联网补全（关着就跳过）。断网、限流：记下 next_try，先往下走（已经入库的就等着）
fn lookup(g: &Guard, deps: &Deps, pacer: &mut Pacer, j: &mut Job, now: i64) -> Result<bool, String> {
    let stamp = iso(now);
    let enabled = g.with(|c| Ok(crate::metadata::settings_get(c)?.enabled == Some(true)))?;
    let revisit = j.item_id.is_some();
    if !enabled {
        j.found.offline = false;
        let next = if revisit { Next::go(DONE, "done") } else { Next::go(COMPLETING, "model") };
        g.with(|c| save(c, j, &next, &stamp))?;
        return Ok(false);
    }
    match fetch(deps.http, pacer, &mut j.found) {
        Ok(got) => {
            j.found.offline = false;
            if let Some(got) = got {
                j.found.lookup = Some(got);
            }
            // 回头补的：写进已有的那一条；第一次：往下走
            let next = if revisit { Next::go(COMPLETING, "write") } else { Next::go(COMPLETING, "model") };
            g.with(|c| save(c, j, &next, &stamp))?;
        }
        Err(e) => {
            j.attempts += 1;
            let give_up = j.attempts >= MAX_ATTEMPTS || (matches!(e, NetError::Other(_)) && j.attempts >= 3);
            if give_up {
                // 补不成就算了：条目已经在（或往下用手里有的入库）
                j.found.offline = false;
                let next = if revisit { Next::go(DONE, "done") } else { Next::go(COMPLETING, "model") };
                g.with(|c| save(c, j, &next, &stamp))?;
                return Ok(false);
            }
            j.found.offline = true;
            let wait = BACKOFF_MIN[(j.attempts as usize - 1).min(BACKOFF_MIN.len() - 1)] * 60;
            let next_try = Some(iso(now + wait));
            let next = if revisit { Next { next_try, ..Next::go(COMPLETING, "lookup") } } else { Next { next_try, ..Next::go(COMPLETING, "write") } };
            g.with(|c| save(c, j, &next, &stamp))?;
        }
    }
    Ok(false)
}

/// 手里最好的题名：站主写的 → 查到的 → 记录 → 模型 → PDF 属性
fn best_title(f: &Found) -> Option<String> {
    f.user_title
        .clone()
        .or_else(|| [f.lookup.as_ref(), f.record.as_ref(), f.model.as_ref(), f.file.as_ref()].into_iter().flatten().find_map(|g| g.fields.get("title").cloned()))
        .filter(|t| !t.trim().is_empty())
}

/// 题名、作者、年份还缺哪一样（PDF 属性的题名算有）
fn core_missing(f: &Found) -> bool {
    let layers = [f.lookup.as_ref(), f.record.as_ref(), f.file.as_ref()];
    let title = f.user_title.is_some() || layers.iter().flatten().any(|g| g.fields.get("title").is_some_and(|t| !t.trim().is_empty()));
    let creators = layers.iter().flatten().any(|g| !g.creators.is_empty());
    let year = layers.iter().flatten().any(|g| g.fields.get("date").is_some_and(|d| text::parse_date(d).year.is_some()));
    !(title && creators && year)
}

/// 这个 purpose 最近 24 小时花了多少
fn spent_today(meter: &Meter, now: i64) -> f64 {
    let since = iso(now - 86400);
    meter.ledger.all().unwrap_or_default().iter().filter(|c| c.purpose == crate::kb::to_library::PURPOSE && c.at.as_str() >= since.as_str()).map(|c| c.cost_usd).sum()
}

/// model：还缺题名、作者、年份的，读第一页（花钱的过门槛先问）
fn model(g: &Guard, deps: &Deps, j: &mut Job, stamp: &str) -> Result<bool, String> {
    let to_write = |g: &Guard, j: &mut Job| g.with(|c| save(c, j, &Next::go(COMPLETING, "write"), stamp));
    let unrecognized = |g: &Guard, j: &mut Job| g.with(|c| save(c, j, &Next::ask("unrecognized", "write"), stamp));
    if j.found.answer.as_deref() == Some("noread") || j.found.model_tried || !core_missing(&j.found) {
        to_write(g, j)?;
        return Ok(false);
    }
    let Some(req) = crate::kb::to_library::ask_request(&j.label, &j.found.page) else {
        // 没有字可读（不是 PDF、扫描页也没认出字）
        if best_title(&j.found).is_none() { unrecognized(g, j)? } else { to_write(g, j)? }
        return Ok(false);
    };
    let (m, meter) = match (deps.make_model)() {
        Ok(x) => x,
        Err(e) => {
            j.found.note = Some(e);
            j.found.model_tried = true;
            if best_title(&j.found).is_none() { unrecognized(g, j)? } else { to_write(g, j)? }
            return Ok(false);
        }
    };
    let worst = crate::kb::to_library::ask_worst_usd(m.as_ref(), &meter, &req);
    // 价目里没有这个模型的价（算出来是 0）：算不出要花多少，照规矩先问（模拟模型用的也是清单里的价）
    let quote = (worst > 0.0).then_some(worst);
    let today = spent_today(&meter, (deps.now)());
    if j.found.answer.as_deref() != Some("read") && quote.is_none_or(|w| w > SPEND_ONCE_USD || today + w > SPEND_DAY_USD) {
        j.found.spend_usd = quote;
        g.with(|c| save(c, j, &Next::ask("spend", "model"), stamp))?;
        return Ok(false);
    }
    j.found.model_tried = true;
    match crate::kb::to_library::ask_model(m.as_ref(), &meter, &j.label, &j.found.page, deps.cancel) {
        Ok((Some(meta), _)) => {
            j.found.model = Some(Got { item_type: meta.item_type, fields: meta.fields, creators: meta.creators, detail: Some(m.spec().label.to_string()) });
        }
        Ok((None, _)) => j.found.note = Some("模型没认出题名。".into()),
        Err(e) => j.found.note = Some(format!("模型没读成：{e}")),
    }
    if best_title(&j.found).is_none() { unrecognized(g, j)? } else { to_write(g, j)? }
    Ok(false)
}

/// 题名（归一）+ 年份撞上的已有条目
fn title_dups(c: &Connection, title: &str, year: Option<i64>) -> Result<Vec<i64>, String> {
    let Some(y) = year else { return Ok(Vec::new()) };
    let norm = text::title_norm(title);
    if norm.is_empty() {
        return Ok(Vec::new());
    }
    let mut st = c.prepare("SELECT id FROM items WHERE deleted_at IS NULL AND title_norm = ?1 AND year = ?2 ORDER BY id LIMIT 5").map_err(err)?;
    st.query_map(params![norm, y], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 题名年份能拿来比的（站主写的、查到的、记录、模型、PDF 属性；不拿文件名）
fn dup_key(f: &Found) -> Option<(String, Option<i64>)> {
    best_title(f).map(|t| (t, year_of(f)))
}

/// write：建条目或补已有的、挂 PDF；断网时先入库、回头补
fn write(g: &Guard, j: &mut Job, now: i64) -> Result<bool, String> {
    let stamp = iso(now);
    let merge_to = j.found.answer.as_deref().and_then(|a| a.strip_prefix("merge:")).and_then(|x| x.parse::<i64>().ok());
    if j.item_id.is_none() && merge_to.is_none() {
        // 查到 DOI 以后：同一个标识的已在
        if let Some(item) = g.with(|c| by_ids(c, &j.found))? {
            return attach_to(g, j, item, &stamp);
        }
        // 题名年份的重复：站主在重复的卡上答过（另起一条）才不比；答的是花钱的卡（读 / 不读）照样比
        if j.found.answer.as_deref() != Some("new")
            && let Some((t, y)) = dup_key(&j.found)
        {
            let dups = g.with(|c| title_dups(c, &t, y))?;
            if !dups.is_empty() {
                j.found.dup = dups;
                g.with(|c| save(c, j, &Next::ask("duplicate", "write"), &stamp))?;
                return Ok(false);
            }
        }
    }
    if let Some(item) = merge_to {
        return attach_to(g, j, item, &stamp);
    }
    // 一个题名都没有：用文件名（或标识）
    if best_title(&j.found).is_none() {
        let stem = j.stem();
        j.found.file.get_or_insert_with(Got::default).fields.insert("title".into(), stem);
    }
    ensure_backup(g, j.found.batch)?;
    let offline = j.found.offline;
    let refs = write_tx(g, j, |c, j| {
        let (item, fresh) = match j.item_id {
            Some(i) if c.query_row("SELECT 1 FROM items WHERE id = ?1", [i], |_| Ok(())).optional().map_err(err)?.is_some() => (i, false),
            _ => (create(c, j, &stamp)?, true),
        };
        let mut refs = merge_into(c, item, j, false)?;
        if fresh {
            refs.extend(attach_pdf(c, &g.state.paths.attachments, j, item)?);
            add_tags(c, item, &j.found.tags)?;
        }
        refs.push(DocRef::item(item));
        // 事务里先记上（`save` 写的就是它）；没成 `write_tx` 退回原样
        j.item_id = Some(item);
        j.found.wrote = true;
        let next = if offline { Next { next_try: next_try_of(c, j.id)?, ..Next::go(COMPLETING, "lookup") } } else { Next::go(DONE, "done") };
        save(c, j, &next, &stamp)?;
        Ok(refs)
    })?;
    after_write(g, j, &refs);
    Ok(true)
}

fn next_try_of(c: &Connection, id: i64) -> Result<Option<String>, String> {
    c.query_row("SELECT next_try FROM import_queue WHERE id = ?1", [id], |r| r.get(0)).map_err(err)
}

/// 建一条空的（类型照最可信的来源），来源记「入库」
fn create(c: &Connection, j: &Job, stamp: &str) -> Result<i64, String> {
    let f = &j.found;
    let ty = [f.record.as_ref(), f.lookup.as_ref(), f.model.as_ref(), f.file.as_ref()]
        .into_iter()
        .flatten()
        .map(|g| g.item_type.as_str())
        .find(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or(match j.kind.as_str() {
            "isbn" => "book",
            "arxiv" => "preprint",
            "url" => "webpage",
            _ => "journalArticle",
        })
        .to_string();
    let id = edit::item_create(c, &ty, None)?;
    let via = j.kind.as_str();
    let meta = serde_json::json!({ "queue": j.uid, "via": via, "raw": (j.kind == "record").then_some(&j.source) });
    c.execute("UPDATE items SET source = 'intake', source_meta = ?2, updated_at = ?3 WHERE id = ?1", params![id, meta.to_string(), stamp]).map_err(err)?;
    Ok(id)
}

fn add_tags(c: &Connection, item: i64, tags: &[String]) -> Result<(), String> {
    for t in tags.iter().filter(|t| !t.trim().is_empty()) {
        edit::tags_add(c, &[edit::Target::item(item)], t)?;
    }
    Ok(())
}

/// PDF 复制进文件库挂在条目下（这条已经有同一份的不挂）
fn attach_pdf(c: &Connection, attachments: &Path, j: &Job, item: i64) -> Result<Vec<DocRef>, String> {
    if j.kind != "pdf" {
        return Ok(Vec::new());
    }
    let path = j.path();
    if let Some(sha) = &j.sha256 {
        let has: bool = c.query_row("SELECT EXISTS (SELECT 1 FROM attachments WHERE item_id = ?1 AND sha256 = ?2 AND deleted_at IS NULL)", params![item, sha], |r| r.get(0)).map_err(err)?;
        if has {
            return Ok(Vec::new());
        }
    }
    let (_, refs) = edit::attachment_add_as(c, attachments, Some(item), &path, &j.label, &j.stem())?;
    Ok(refs)
}

/// 来源的先后：站主的最高；查到的、导入的一样高；模型；PDF 属性最低。没记来源、有值的当导入的（不换）
fn rank(source: &str) -> u8 {
    match source {
        By::USER => 9,
        By::LOOKUP | By::IMPORT => 3,
        By::MODEL => 2,
        By::FILE => 1,
        _ => 3,
    }
}

/// 这种类型收不收这个字段（导入的记录照原样收）
fn fits(item_type: &str, field: &str, source: &str) -> bool {
    source == By::IMPORT
        || crate::metadata::allowed(item_type, field)
        || ["url", "extra", "ISSN", "language", "abstractNote", "DOI", "ISBN", "publisher", "university", "reportNumber"].contains(&field)
        || (item_type == "preprint" && ["repository", "archiveID"].contains(&field))
}

/// 虚拟名（title、date、container）落到这条的字段上；这种类型没有「期刊 / 书名」的是 None
fn resolve(name: &str, ty: &str, cur: &BTreeMap<String, String>) -> Option<String> {
    Some(match name {
        "title" => crate::fields::title_field(cur).to_string(),
        "date" => crate::fields::date_field(cur).to_string(),
        n if n == "container" || crate::fields::CONTAINER_FIELDS.contains(&n) => crate::fields::container_field(ty, cur)?.to_string(),
        n => n.to_string(),
    })
}

/// 把手里各来源的字段写进条目。`fill_only`：只补空的（并进别人的条目）；不然照来源的先后换（`user` 永远不动）
fn merge_into(c: &Connection, item: i64, j: &Job, fill_only: bool) -> Result<Vec<DocRef>, String> {
    let f = &j.found;
    // 标识：PDF 里、贴的、查到的（DOI 也会在查到的字段里）
    let mut ids = Got::default();
    if let Some(d) = &f.doi {
        ids.fields.insert("DOI".into(), d.clone());
    }
    if let Some(i) = &f.isbn {
        ids.fields.insert("ISBN".into(), i.clone());
    }
    let user_title = f.user_title.as_ref().map(|t| Got { fields: BTreeMap::from([("title".to_string(), t.clone())]), ..Default::default() });
    let layers: Vec<(&Got, By)> = [
        (Some(&ids), By::of(By::FILE, None)),
        (f.file.as_ref(), By::of(By::FILE, None)),
        (f.model.as_ref(), By::of(By::MODEL, f.model.as_ref().and_then(|g| g.detail.as_deref()))),
        // 查到的和导入的一样高：同级后来的赢，记录排在后面——BibTeX / RIS 里有的字段照记录，查到的只补记录没有的
        (f.lookup.as_ref(), By::of(By::LOOKUP, f.lookup.as_ref().and_then(|g| g.detail.as_deref()))),
        (f.record.as_ref(), By::of(By::IMPORT, None)),
        (user_title.as_ref(), By::user()),
    ]
    .into_iter()
    .filter_map(|(g, b)| g.map(|g| (g, b)))
    .collect();
    let mut refs = Vec::new();
    let srcs = edit::sources(c, item)?;
    let user_any = srcs.values().any(|(s, _)| s == By::USER);
    let mut ty: String = c.query_row("SELECT item_type FROM items WHERE id = ?1", [item], |r| r.get(0)).map_err(err)?;
    // 自己建的条目：查到的类型更准就换（站主改过的条目、记录给了类型的不换）
    if !fill_only
        && !user_any
        && f.record.is_none()
        && let Some(l) = f.lookup.as_ref().filter(|l| !l.item_type.is_empty() && l.item_type != ty && l.item_type.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        refs.extend(edit::item_update_by(c, item, &ItemPatch { item_type: Some(l.item_type.clone()), ..Default::default() }, &By::of(By::LOOKUP, l.detail.as_deref()))?);
        ty = l.item_type.clone();
    }
    let cur = crate::fields::load(c, item)?;
    // 每个字段要的值：来源越高越优先（同级后来的换掉先来的）
    let mut want: BTreeMap<String, (String, By)> = BTreeMap::new();
    for (g, by) in &layers {
        for (k, v) in &g.fields {
            let v = v.trim();
            if v.is_empty() {
                continue;
            }
            let Some(real) = resolve(k, &ty, &cur) else { continue };
            if !fits(&ty, &real, by.source) {
                continue;
            }
            if want.get(&real).is_none_or(|(_, w)| rank(by.source) >= rank(w.source)) {
                want.insert(real, (v.to_string(), by.clone()));
            }
        }
    }
    let creators: Option<(&Vec<CreatorInput>, By)> = layers.iter().rev().find(|(g, _)| !g.creators.is_empty()).map(|(g, b)| (&g.creators, b.clone()));
    // 照现在的值和来源挑出要写的，按来源分组写（一组一次 `item_update_by`，来源记在 field_sources）
    let mut groups: Vec<(By, ItemPatch)> = Vec::new();
    let mut put = |by: &By, f: &mut dyn FnMut(&mut ItemPatch)| {
        let i = match groups.iter().position(|(b, _)| b == by) {
            Some(i) => i,
            None => {
                groups.push((by.clone(), ItemPatch::default()));
                groups.len() - 1
            }
        };
        f(&mut groups[i].1);
    };
    // 站主的（连站主清空的）永远不动；别的：空的补上，不是只补空的时候来源更高的换掉
    let may = |field: &str, has: bool, by: &By| -> bool {
        let ex = srcs.get(field).map(|(s, _)| rank(s));
        ex != Some(rank(By::USER)) && (!has || (!fill_only && rank(by.source) > ex.unwrap_or(3)))
    };
    for (real, (v, by)) in &want {
        let now = cur.get(real).map(|x| crate::fields::display_value(real, x)).filter(|x| !x.trim().is_empty());
        if now.as_deref() == Some(v.as_str()) {
            continue;
        }
        if may(real, now.is_some(), by) {
            put(by, &mut |p| {
                p.fields.insert(real.clone(), v.clone());
            });
        }
    }
    if let Some((list, by)) = creators {
        let has: bool = c.query_row("SELECT EXISTS (SELECT 1 FROM creators WHERE item_id = ?1)", [item], |r| r.get(0)).map_err(err)?;
        if may(edit::CREATORS, has, &by) {
            put(&by, &mut |p| p.creators = Some(list.clone()));
        }
    }
    for (by, patch) in groups {
        refs.extend(edit::item_update_by(c, item, &patch, &by)?);
    }
    Ok(refs)
}

// ---------------- 界面：列表、重试、收起、要你看 ----------------

fn row_of(c: &Connection, j: &Job, error: Option<String>, updated_at: String, next_try: Option<String>) -> Result<IntakeRow, String> {
    let title = match j.item_id {
        Some(i) => c.query_row("SELECT title FROM items WHERE id = ?1", [i], |r| r.get::<_, Option<String>>(0)).optional().map_err(err)?.flatten(),
        None => best_title(&j.found),
    };
    Ok(IntakeRow { uid: j.uid.clone(), label: j.label.clone(), kind: j.kind.clone(), status: j.status.clone(), reason: j.reason.clone(), error, item_id: j.item_id, title, updated_at, next_try })
}

pub fn row(c: &Connection, uid: &str) -> Result<IntakeRow, String> {
    let (error, at, next_try): (Option<String>, String, Option<String>) =
        c.query_row("SELECT error, updated_at, next_try FROM import_queue WHERE uid = ?1", [uid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
    row_of(c, &job(c, uid)?, error, at, next_try)
}

/// 没做完的、要你看的、失败的，加最近 10 秒内做完的（收起了的不列）
pub fn list(c: &Connection, now: i64) -> Result<Vec<IntakeRow>, String> {
    let recent = iso(now - 10);
    let mut st = c
        .prepare(&format!(
            "SELECT {JOB_COLUMNS}, error, updated_at, next_try FROM import_queue
              WHERE COALESCE(json_extract(found, '$.dismissed'), 0) = 0
                AND (status IN ('queued', 'reading', 'completing', 'needs_you', 'failed') OR updated_at >= ?1)
              ORDER BY id"
        ))
        .map_err(err)?;
    type Listed = (Job, Option<String>, String, Option<String>);
    let rows: Vec<Listed> = st.query_map([recent], |r| Ok((job_of(r)?, r.get(13)?, r.get(14)?, r.get(15)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    rows.into_iter().map(|(j, e, at, next)| row_of(c, &j, e, at, next)).collect()
}

/// 再试一次：失败的从卡住的那一步接着来；在等联网的马上再试
pub fn retry(c: &Connection, uid: &str, now: &str) -> Result<IntakeRow, String> {
    let j = job(c, uid)?;
    if ![FAILED, COMPLETING].contains(&j.status.as_str()) {
        return Err("这一行不用重试。".into());
    }
    let status = if j.status == FAILED { QUEUED } else { COMPLETING };
    c.execute("UPDATE import_queue SET status = ?2, error = NULL, next_try = NULL, attempts = 0, updated_at = ?3 WHERE id = ?1", params![j.id, status, now]).map_err(err)?;
    row(c, uid)
}

/// 收起：只收失败的、跳过的、要你看的；拖进来暂存的那份删掉
pub fn dismiss(c: &Connection, uid: &str, now: &str) -> Result<(), String> {
    let mut j = job(c, uid)?;
    if ![FAILED, SKIPPED, NEEDS_YOU].contains(&j.status.as_str()) {
        return Err("还在做的收不起来。".into());
    }
    j.found.dismissed = true;
    c.execute("UPDATE import_queue SET found = ?2, updated_at = ?3 WHERE id = ?1", params![j.id, serde_json::to_string(&j.found).map_err(err)?, now]).map_err(err)?;
    drop_staged(&j);
    Ok(())
}

/// 「要你看」的那张卡：和改库卡同一个样子（`ChangePanel` 直接画）
pub fn card(c: &Connection, uid: &str) -> Result<AskCard, String> {
    let j = job(c, uid)?;
    if j.status != NEEDS_YOU {
        return Err("这一行不用你看了。".into());
    }
    let ours = best_title(&j.found).unwrap_or_else(|| j.stem());
    let item = |id: &str, target: String, field: &str, before: Option<String>, after: Option<String>| ChangeItem { id: id.into(), target, field: field.into(), before, after, op: Value::Null };
    let mut card = AskCard { kind: crate::harness::perms::CHANGE.into(), tool: "intake".into(), ..Default::default() };
    match j.reason.as_deref() {
        Some("duplicate") => {
            card.title = format!("可能重复 · {}", crate::harness::tools::short(&ours, 24));
            for d in &j.found.dup {
                let t: Option<String> = c.query_row("SELECT title FROM items WHERE id = ?1", [d], |r| r.get(0)).optional().map_err(err)?.flatten();
                card.changes.push(item(&format!("merge:{d}"), format!("{}（条目 {d}）", crate::harness::tools::short(&t.unwrap_or_default(), 40)), "并进", None, Some(ours.clone())));
            }
            // 一项都不勾（「不要」）= 另起一条
        }
        Some("spend") => {
            let usd = j.found.spend_usd;
            card.title = format!("读第一页 · {}", crate::harness::tools::short(&j.label, 24));
            card.changes.push(item("read", j.label.clone(), "读第一页", None, Some(usd.map(|u| format!("约 ${u:.2}")).unwrap_or_else(|| "算不出".into()))));
            card.spend = Some(Spend { usd, over_budget: false, what: "读 PDF 第一页".into() });
        }
        _ => {
            // 认不出：一张普通的问题卡（写题名，或「就用文件名」）
            return Ok(AskCard {
                questions: vec![crate::harness::ask::Question {
                    question: format!("「{}」的题名", crate::harness::tools::short(&j.label, 40)),
                    header: "题名".into(),
                    multi_select: false,
                    options: vec![crate::harness::ask::Choice { label: USE_FILE_NAME.into(), description: j.stem(), preview: None }],
                }],
                ..Default::default()
            });
        }
    }
    Ok(card)
}

/// 认不出的卡上那一个选项
pub const USE_FILE_NAME: &str = "就用文件名";

/// 答了「要你看」：勾了就并进那条、一项不勾另起一条；勾了读一次、不勾不读；写的题名 / 就用文件名。答了接着做
pub fn answer(c: &Connection, uid: &str, a: &Answer, now: &str) -> Result<IntakeRow, String> {
    let mut j = job(c, uid)?;
    if j.status != NEEDS_YOU {
        return Err("这一行不用你看了。".into());
    }
    let step = match j.reason.as_deref() {
        Some("duplicate") => {
            let merge = a.checked.iter().filter_map(|k| k.strip_prefix("merge:")).filter_map(|x| x.parse::<i64>().ok()).find(|x| j.found.dup.contains(x));
            j.found.answer = Some(match merge {
                Some(x) if !a.skipped => format!("merge:{x}"),
                _ => "new".into(),
            });
            "write"
        }
        Some("spend") => {
            let read = !a.skipped && a.checked.iter().any(|k| k == "read");
            j.found.answer = Some(if read { "read" } else { "noread" }.into());
            if read { "model" } else { "write" }
        }
        _ => {
            let first = a.items.first();
            let use_file = first.is_some_and(|p| p.picked.iter().any(|x| x == USE_FILE_NAME));
            let typed = first.map(|p| if p.other.trim().is_empty() { p.note.trim() } else { p.other.trim() }).unwrap_or("").to_string();
            if typed.is_empty() || use_file {
                let stem = j.stem();
                j.found.file.get_or_insert_with(Got::default).fields.insert("title".into(), stem);
            } else {
                j.found.user_title = Some(typed);
            }
            "write"
        }
    };
    j.status = COMPLETING.into();
    save(c, &j, &Next::go(COMPLETING, step), now)?;
    row(c, uid)
}

/// 最近一批入库的条目（Agent 的「补全这批」）：没有是空的
pub fn last_batch_items(c: &Connection) -> Result<Vec<i64>, String> {
    let batch: Option<i64> = c.query_row("SELECT MAX(json_extract(found, '$.batch')) FROM import_queue WHERE item_id IS NOT NULL", [], |r| r.get(0)).map_err(err)?;
    let Some(b) = batch else { return Ok(Vec::new()) };
    let mut st = c
        .prepare("SELECT DISTINCT q.item_id FROM import_queue q JOIN items i ON i.id = q.item_id WHERE json_extract(q.found, '$.batch') = ?1 AND i.deleted_at IS NULL ORDER BY q.item_id")
        .map_err(err)?;
    st.query_map([b], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 启动时：暂存文件夹里没有行认领的文件删掉（上次退出时丢下的）
pub fn sweep_staged(c: &Connection, intake_dir: &Path) {
    let Ok(rd) = std::fs::read_dir(intake_dir) else { return };
    let mut st = match c.prepare("SELECT staged FROM import_queue WHERE staged IS NOT NULL AND status NOT IN ('done', 'skipped') AND COALESCE(json_extract(found, '$.dismissed'), 0) = 0") {
        Ok(s) => s,
        Err(_) => return,
    };
    let keep: HashSet<String> = st.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_file() && !keep.contains(&p.display().to_string()) {
            let _ = std::fs::remove_file(p);
        }
    }
}

// ---------------- App 里的后台线程 ----------------

/// 起后台线程（App 启动时一次）：做队列里的每一步、每 20 秒看一遍盯着的文件夹；每改一行发 `intake-changed`，
/// 库里的条目变了再发 `library-changed`
pub fn start(app: &tauri::AppHandle) {
    use tauri::{Emitter, Manager};
    let state = app.state::<AppState>();
    if state.intake.started.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = state.with_db(|c| {
        sweep_staged(c, &state.paths.root.join("intake"));
        Ok(())
    });
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("pith-intake".into()).spawn(move || {
        let state = app.state::<AppState>();
        let rt = &state.intake;
        let mut pacer = Pacer::default();
        let mut http: Option<(Option<String>, Arc<dyn Http>)> = None;
        let mut last_scan: Option<std::time::Instant> = None;
        let make_model = || crate::chat::run::default_model(&app);
        let read_pages = |p: &Path| crate::kb::to_library::read_first_pages(p);
        let now = now_secs;
        loop {
            if rt.cancel.load(Ordering::SeqCst) {
                break;
            }
            if last_scan.is_none_or(|t| t.elapsed() >= SCAN_EVERY) {
                let mut seen = rt.seen.lock().unwrap_or_else(|e| e.into_inner());
                match super::watch::scan(&Guard::new(&state), &mut seen, now_secs()) {
                    Ok(n) if n > 0 => {
                        let _ = app.emit("intake-changed", ());
                    }
                    Ok(_) => {}
                    Err(e) => eprintln!("看盯着的文件夹出错：{e}"),
                }
                last_scan = Some(std::time::Instant::now());
            }
            // 联网：测试换上的、或照联系邮箱造一个（邮箱变了再造）
            let net = match rt.net.lock().ok().and_then(|n| n.clone()) {
                Some(n) => n,
                None => {
                    let email = state.with_db(|c| crate::metadata::settings_get(c)).ok().and_then(|s| s.email);
                    match &http {
                        Some((e, h)) if *e == email => h.clone(),
                        _ => {
                            let h: Arc<dyn Http> = Arc::new(net::Ureq::new(email.as_deref()));
                            http = Some((email, h.clone()));
                            h
                        }
                    }
                }
            };
            let deps = Deps { http: net.as_ref(), make_model: &make_model, read_pages: &read_pages, now: &now, cancel: &rt.cancel };
            match step(&state, &deps, &mut pacer) {
                Ok(Some((_, changed))) => {
                    let _ = app.emit("intake-changed", ());
                    if changed {
                        let _ = app.emit("library-changed", ());
                        if let Some(ix) = app.try_state::<Arc<crate::pdf::index::Indexer>>() {
                            ix.nudge();
                        }
                    }
                    continue;
                }
                Ok(None) => {}
                Err(e) => eprintln!("入库出错：{e}"),
            }
            // 睡到下一次看文件夹、或下一行该再试的时候
            let until_scan = SCAN_EVERY.saturating_sub(last_scan.map(|t| t.elapsed()).unwrap_or_default());
            let until_retry = state.with_db(|c| next_wake(c)).ok().flatten().map(|t| Duration::from_secs((t - now_secs()).max(1) as u64));
            rt.sleep(until_retry.map_or(until_scan, |r| r.min(until_scan)).max(Duration::from_millis(200)));
        }
    });
    if let Err(e) = spawned {
        eprintln!("起不了入库的后台线程：{e}");
    }
}

#[cfg(test)]
#[path = "intake_tests.rs"]
mod tests;
