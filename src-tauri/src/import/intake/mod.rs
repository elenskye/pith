//! 文献入库：拖进来的文件、文件对话框选的、盯着的文件夹、贴的 DOI / ISBN / arXiv 号 / 网址、
//! BibTeX / RIS 的每一条，都只往 `import_queue` 写一行、叫醒后台线程。
//!
//! 后台一个线程（照 `metadata::work` 的样子：联网、读模型时不拿库锁；库被整个换掉以后这一步不再写），一次做一行的一步，
//! 每步写回 `step`、`found`、`status`，App 重开从 `step` 接着来（六步：recognize → dedup → lookup → search → model → write）：
//! - **recognize**：PDF 算 sha256；DOI、arXiv（去版本号）、ISBN 从文件名、PDF 属性里找；前两页的字（没字的第一页本机识别）里找到的
//!   只当候选（可能是脚注里引的别人的），lookup 查到、查到的题名在前两页上才认。PDF 属性里像样的题名记成 `file` 来源。
//!   同一行连着进来 3 次都没认完（读这个文件让 App 崩了、卡死了）→ `failed`。
//! - **dedup**：同一份文件已在库里 → `skipped`（`same_file`）；同 DOI / arXiv / ISBN 的条目已在 → PDF 挂上那条，`done`（候选的标识不比）。
//! - **lookup**（不花钱，`metadata.enabled` 关着跳过）：DOI → doi.org；arXiv → Atom 接口（有正式 DOI 再查 DOI）；ISBN → Open Library；
//!   都没有、有可信的题名 → Crossref 按题名搜前 3 条，只认题名完全相同、第一作者或年份对得上的那条；有 DOI、填了 OpenAlex 密钥 →
//!   再按 DOI 取 OpenAlex 单篇（免费）。断网、限流 → `next_try` 往后推（1、5、15、60 分钟），先往下走到 write 用手里有的入库，回头补空的。
//!   查齐了（题名、作者、年份都有）直接去 model（它跳过），不经 search。
//! - **钥匙串还没读完**（正式版刚打开、授权框还开着；`Deps::keys_ready`）：lookup、search 不做决定，这一行原样留在这一步，5 秒后再看
//!   （不然取不到密钥会被当成没交，免费的 OpenAlex、付费搜都跳过）。
//! - **search**（先免费、再付费；只在还缺题名、作者、年份里的一样，且 `metadata.enabled` 开着时做）：拿手里最好的题名搜，没有就从前两页的字里
//!   取最像题名的一行（`title_line`），一点能搜的字都没有就跳过。
//!   c1 填了 OpenAlex 密钥 → OpenAlex 按题名搜前 5 条（已有核过的 DOI 时 DOI 不同的不算），`pick_work` 分两档：第一档和 Crossref 按题名同一个标准，
//!   认上了当 `lookup` 一层补进去（记 OpenAlex 编号和参考文献、带 DOI 的当核过的标识）；第二档（搜到的题名在第 1 页开头那一段上、
//!   用页上那一行搜的还要包含这一行）只当候选（`oa_guess`），不设 DOI、不记编号，放进给模型的 `<known>` 由模型对照第一页定。两档认上都不再付费搜。
//!   c2 没认上 → 付费联网搜（engine-web `web_search`：中文 DeepSeek、千帆后备，别的 Parallel；只用交了密钥的家，一家都没有跳过）。
//!   只给 PDF（BibTeX、RIS 的记录、贴的标识只走 OpenAlex）；模型这一步一定不会读（读过了、站主说了不读）时不搜。
//!   结果的题名、网址、摘录存进 `found.web` 给 model；不存快照、不进原文层、不编 `[W..]` 号。真接口模式才真花钱：调前按最坏情况在月上限里占额，
//!   这一次超过 $3、或最近 24 小时 `intake` 加上这次超过 $20 → `needs_you`（`spend`，停在 search；卡上是「联网搜、读第一页」两样合计，
//!   同意了接着搜、读第一页不再问，不同意两样都不做）；花费记进用量账（用途 `intake`）。搜成了先存（钱已经花了），再看是不是在退出。
//!   断网、限流（OpenAlex 或付费搜）：记 `offline` 和 `next_try`，先用手里有的入库，回头补时再搜（试 10 次为止）；月上限不够、接口出错：往 model 走。
//! - **model**（花钱）：还缺题名、作者、年份里的一样，用「导入文献库」那一格照查到的各层（`known_of`）、候选、搜到的结果和第一页补齐、规范剩下的字段
//!   （查到的编号不让改；模型给的 DOI 只收前两页上印着的；PDF 没有第一页的字、有搜到的也读）。这一次超过 $3、或最近 24 小时
//!   `intake`（含 search 花的）加上这次超过 $20 → `needs_you`（`spend`）。读不出题名 → `needs_you`（`unrecognized`）。
//!   断网、限流：不记 `model_tried`，记 `offline` 和 `next_try`，先入库、回头补时再读。
//! - 断网先入库的（lookup、search、model 哪一步断的都算）：write 以后回 lookup 等 `next_try`，回头补完还缺的再来 search、model。
//! - **write**：题名（归一）+ 年份撞上已有的 → `needs_you`（`duplicate`）。不然建条目（`source = 'intake'`）或补已有的；
//!   字段照来源的先后（`user` 永远不动；`lookup` 换得掉 `file`、`model`；`model` 换得掉 `file`），记进 `field_sources`。
//!   PDF 在库锁外先复制进文件库（原文件不动），锁里只写行。一次打开只在第一次写库前备一份（`before-intake`，和「导入前」分开留）。
//!   不进 ⌘Z（和别的导入一样，条目照常能删）。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::common::{Tx, err, new_uid};
use crate::edit::{self, CreatorInput};
use crate::gateway::Model;
use crate::gateway::meter::Meter;
use crate::metadata::net::{self, Http, NetError, Outcome, Pacer};
use crate::metadata::{FoundCreator, Identifier};
use crate::search::DocRef;
use crate::text;

pub(crate) mod identify;
mod card;
mod merge;
mod run;

pub use card::{answer, card};
use merge::merge_into;
pub use run::{http_for, start};

/// 单个文件最大多大
pub const MAX_BYTES: u64 = 200 * 1024 * 1024;
/// 存下来给模型读的前两页最多多少字
const PAGE_CHARS: usize = 4000;
/// 断网、限流以后隔多久再试（分钟）
const BACKOFF_MIN: [i64; 4] = [1, 5, 15, 60];
/// 补了这么多次还连不上：就这样了（条目已经在库里）
const MAX_ATTEMPTS: i64 = 10;
/// 文件事件偶尔会丢，十分钟兜底扫一遍。
pub(crate) const WATCH_FALLBACK: Duration = Duration::from_secs(10 * 60);
/// 看到没放稳的 PDF，六秒后再核对大小和修改时间。
const WATCH_SETTLE: Duration = Duration::from_secs(6);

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

/// 前两页的字里认到的标识：只是候选（可能是引的别人的），联网查到、题名在前两页上才认
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ids {
    pub doi: Option<String>,
    pub arxiv: Option<String>,
    pub isbn: Option<String>,
}

/// 一行认到的东西（`import_queue.found`）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Found {
    /// 信得过的标识：文件名、PDF 属性、贴的、记录给的、核过的
    pub doi: Option<String>,
    pub arxiv: Option<String>,
    pub isbn: Option<String>,
    /// 前两页的字里认到、还没核过的
    pub page_ids: Ids,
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
    /// 站主在「要你看」里答的：merge:<条目> / new / read / noread（读第一页）/ search（付费联网搜，连读第一页一起同意；
    /// 不同意记 noread）/ nosearch（3.4.0 第 5 期旧行：只不搜付费的）
    pub answer: Option<String>,
    /// 联网搜、读第一页这一次最多花多少（花钱卡上显示）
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
    /// 盯着的文件夹：文件的建立时间（认「同一个文件」用；取不到是 None）
    pub born: Option<String>,
    /// OpenAlex 单篇记录（编号和参考文献列表；写入条目时落入 `item_openalex`）
    pub openalex: Option<crate::metadata::openalex::OpenAlexRecord>,
    /// search 这一步做完了（搜了、跳过了、认上了；断网的不算，回头补时再搜）
    pub searched: bool,
    /// OpenAlex 按题名搜过了（同意花钱以后接着搜付费的那家时不再搜它）
    pub oa_searched: bool,
    /// 付费联网搜索的结果（题名、网址、摘录；给读题录的模型看，不存快照、不进原文层）
    pub web: Vec<crate::web::search::Hit>,
    /// 付费联网搜索是哪一家答的
    pub web_via: Option<String>,
    /// OpenAlex 按题名搜到、只认到第二档的那一篇（可能不是这一篇）：不当查到的，只给模型那一步当候选对照第一页看
    pub oa_guess: Option<Got>,
}

/// 界面上的一行
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntakeRow {
    pub uid: String,
    pub label: String,
    pub kind: String,
    pub status: String,
    /// 在哪一步（recognize / dedup / lookup / search / model / write / done）
    pub step: String,
    pub reason: Option<String>,
    pub error: Option<String>,
    /// 做完了也想让站主知道的一句（模型没读成为什么）
    pub note: Option<String>,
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
    /// 没有题名时用的：PDF 是去掉扩展名的文件名，别的（贴的标识、网址）就是 label 本身（DOI 里的 `/`、`.` 不当路径切）
    fn stem(&self) -> String {
        if self.kind != "pdf" {
            return self.label.clone();
        }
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

/// 后台线程的闹钟、这次打开备份过没有、盯文件夹时上次看到的样子；测试里能换掉联网
#[derive(Default)]
pub struct Runtime {
    wake: (Mutex<bool>, Condvar),
    started: AtomicBool,
    pub(crate) cancel: AtomicBool,
    /// 测试里换成录好的回应（正式用 `net::Ureq`）
    pub(crate) net: Mutex<Option<Arc<dyn Http>>>,
    /// 这次打开做过「入库前」备份了
    backed: AtomicBool,
    pub(crate) scan_requested: AtomicBool,
    /// 盯文件夹：路径 → 上次看到的（大小, 修改时间）
    pub(crate) seen: Mutex<HashMap<String, (u64, String)>>,
}

impl Runtime {
    pub(crate) fn nudge_scan(&self) {
        self.scan_requested.store(true, Ordering::SeqCst);
        self.nudge();
    }

    /// 有新的一行了、站主答了：别等
    pub fn nudge(&self) {
        let (m, cv) = &self.wake;
        if let Ok(mut w) = m.lock() {
            *w = true;
            cv.notify_all();
        }
    }

    /// 库被整个换掉（恢复）了：下一次写库前再备一份（`seen` 不动：后台看文件夹时拿着它等库锁，这里拿着库锁再去拿它会互等）
    pub fn reset(&self) {
        self.backed.store(false, Ordering::SeqCst);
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

/// 联网搜索（`web::search::plain_hits`）要的库：同样只在库没被换掉时读
impl crate::kb::Db for Guard<'_> {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        crate::metadata::Db::with(self, f)
    }
}

use crate::metadata::Db as _;

/// 做一步要用的（App 里由 `start` 造；测试里给录好的回应、模拟模型）
pub struct Deps<'a> {
    pub http: &'a dyn Http,
    /// OpenAlex 环境：有 DOI 时取单篇、还缺题录时按题名搜（None 或无密钥时不调 OpenAlex）
    pub openalex: Option<&'a dyn crate::metadata::openalex::OpenAlexEnv>,
    /// 付费联网搜索（engine-web `web_search`，花费记 `intake`）：真接口模式真调，模拟模式是模拟服务；None 不搜
    pub web: Option<&'a crate::web::Web>,
    /// 「导入文献库」那一格的模型和账本
    pub make_model: &'a dyn Fn() -> Result<(Box<dyn Model>, Meter), String>,
    /// 前两页的字（没字的第一页本机识别）
    pub read_pages: &'a dyn Fn(&Path) -> String,
    /// 现在（Unix 秒）
    pub now: &'a dyn Fn() -> i64,
    pub cancel: &'a AtomicBool,
    /// 后台读得到的密钥读完了没有（`agent::secret::cache_ready`）：没读完时 OpenAlex、付费搜索先不做决定，这一行等一会儿
    pub keys_ready: &'a dyn Fn() -> bool,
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

/// 不让收的地方（CLAUDE.md 规则 4）：`~/Zotero` 和它里面的、`~/Pith`（正式数据目录，不管现在用哪个）、`~/Pith Dev`、
/// 现在的数据目录；挪到别处的也认：往上哪一层里有 `zotero.sqlite`（Zotero 数据目录）、有 `library.db` 加 `backups/` 或 `attachments/`（Pith 数据目录）。
/// Studio 里面的照 Studio 的规矩：`Library/`、`Sources/`、`LLM/`、`CLI/` 不收，别的能收（开发版的 Studio 在数据目录里面）。
/// 符号链接解开以后再判
pub fn forbidden(path: &Path, home: &Path, data: &Path, studio: &crate::studio::Studio) -> Option<String> {
    use crate::project::roots;
    let real = roots::real(path);
    const ZOTERO: &str = "Zotero 的文献库不收。";
    const PITH: &str = "Pith 自己的数据文件夹不收。";
    if real.starts_with(roots::real(&studio.root)) {
        return studio.sealed().iter().any(|s| real.starts_with(roots::real(s))).then(|| "Studio 里放原件、模型、命令行工具的文件夹不收。".into());
    }
    for (what, base) in roots::off_limits(home) {
        if real.starts_with(&base) {
            return Some(if what == roots::ZOTERO { ZOTERO } else { PITH }.into());
        }
    }
    if real.starts_with(roots::real(data)) {
        return Some(PITH.into());
    }
    for dir in real.ancestors() {
        match data_dir_kind(dir) {
            Some(DataDir::Zotero) => return Some(ZOTERO.into()),
            Some(DataDir::Pith) => return Some(PITH.into()),
            None => {}
        }
    }
    None
}

enum DataDir {
    Zotero,
    Pith,
}

/// 按里面的东西认数据目录（前端拖进来的文件夹按同样的标志认，`src/library/intake.ts` `dataDirOf`）
fn data_dir_kind(dir: &Path) -> Option<DataDir> {
    if dir.join("zotero.sqlite").is_file() {
        Some(DataDir::Zotero)
    } else if dir.join("library.db").is_file() && (dir.join("backups").is_dir() || dir.join("attachments").is_dir()) {
        Some(DataDir::Pith)
    } else {
        None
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
            let label = r.fields.get("title").map(|t| crate::text::short(t, 80)).unwrap_or_else(|| format!("{name} 第 {} 条", i + 1));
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
                file_mtime: meta.as_ref().and_then(|m| m.modified().ok()).map(text::iso_of),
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

/// 文件夹里（往下走）的 PDF、BibTeX、RIS：跳过隐藏的、符号链接（链出去可能到 ~/Zotero）、不让收的（每进一层都查），最多 2000 个、8 层
fn walk(dir: &Path, home: &Path, data: &Path, studio: &crate::studio::Studio, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 || out.len() >= 2000 || forbidden(dir, home, data, studio).is_some() {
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
            walk(&p, home, data, studio, out, depth + 1);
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
pub fn jobs_of_paths(paths: &[String], home: &Path, data: &Path, studio: &crate::studio::Studio) -> Result<Vec<NewJob>, String> {
    let mut files = Vec::new();
    for p in paths {
        let path = PathBuf::from(p);
        if let Some(why) = forbidden(&path, home, data, studio) {
            return Err(why);
        }
        if path.is_dir() {
            walk(&path, home, data, studio, &mut files, 0);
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
    enqueue_all(c, jobs_of_paths(paths, home, data, &crate::studio::resolve(c, data))?, now)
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
    let doi = crate::import::intake::identify::find_doi(s).and_then(|d| text::normalize_doi(&d));
    let arxiv = arxiv_in(s);
    let isbn = ISBN_RE.captures_iter(s).filter_map(|c| c.get(1)).find_map(|m| crate::metadata::isbn_checked(&m.as_str().replace(' ', "")));
    (doi, arxiv, isbn)
}

// ---------------- 后台的一步 ----------------

/// 下一行能做的：在认、在补，`next_try` 到了的；在等再试的跳过，但「写」不等（断网时先入库，入了库再等）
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

/// 做一步：取下一行能做的，做它的这一步。没有能做的交回 Ok(None)；做了交回（那一行的 uid, 库里的条目变了没有）。
/// 这一步 panic 了（畸形的 PDF 让读 PDF 的库崩了）：这一行记失败，队列接着走
pub fn step(state: &AppState, deps: &Deps, pacer: &mut Pacer) -> Result<Option<(String, bool)>, String> {
    let g = Guard::new(state);
    let now = (deps.now)();
    let Some(mut j) = g.with(|c| next_job(c, &iso(now)))? else { return Ok(None) };
    let uid = j.uid.clone();
    let at = step_name(&j.step);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_step(&g, deps, pacer, &mut j, now)))
        .unwrap_or_else(|_| Err(if at == "recognize" { UNREADABLE.to_string() } else { "这一步没做成。".to_string() }));
    match r {
        Ok(changed) => Ok(Some((uid, changed))),
        Err(e) => {
            g.with(|c| save(c, &j, &Next { status: FAILED, step: step_name(&j.step), reason: None, error: Some(e.clone()), next_try: None }, &iso(now)))?;
            Ok(Some((uid, false)))
        }
    }
}

const UNREADABLE: &str = "读不了这个文件。";
/// 认一个文件最多开始几次（崩了、卡死了重开 App 又从这一步来）
const MAX_RECOGNIZE: i64 = 3;

/// 存着的步名 → 'static（认不得的从头来）
fn step_name(s: &str) -> &'static str {
    match s {
        "dedup" => "dedup",
        "lookup" => "lookup",
        "search" => "search",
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
    if j.found.wrote && ["lookup", "search", "model", "write"].contains(&step_name(&j.step)) {
        let live = match j.item_id {
            Some(i) => g.with(|c| alive(c, i))?,
            None => false,
        };
        if !live {
            j.found.offline = false;
            g.with(|c| save(c, j, &Next::go(DONE, "done"), &stamp))?;
            return Ok(false);
        }
    }
    match step_name(&j.step) {
        "recognize" => {
            // 开始前先记一次：读这个文件让 App 崩了、卡死了，重开以后不会一直在这一行上转
            if j.attempts >= MAX_RECOGNIZE {
                return Err(UNREADABLE.into());
            }
            j.attempts += 1;
            g.with(|c| save(c, j, &Next::go(READING, "recognize"), &stamp))?;
            recognize(deps, j)?;
            j.attempts = 0;
            g.with(|c| save(c, j, &Next::go(READING, "dedup"), &stamp))?;
            Ok(false)
        }
        "dedup" => dedup(g, j, &stamp),
        "lookup" => lookup(g, deps, pacer, j, now),
        "search" => search(g, deps, pacer, j, now),
        "model" => model(g, deps, j, now),
        "write" => write(g, j, now),
        _ => {
            g.with(|c| save(c, j, &Next::go(DONE, "done"), &stamp))?;
            Ok(false)
        }
    }
}

/// recognize：PDF 算 sha256、读属性和前两页、认标识；记录、标识的行这一步没什么要做
fn recognize(deps: &Deps, j: &mut Job) -> Result<(), String> {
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
            // 文件名、PDF 属性里的信得过；前两页的字里的只当候选（脚注、参考文献里引的别人的也长这样）
            let mut hay = vec![j.label.clone()];
            hay.extend(info.title.clone());
            hay.extend(info.subject.clone());
            hay.extend(info.keywords.clone());
            let (doi, arxiv, isbn) = ids_in(&hay.join("\n"));
            j.found.doi = j.found.doi.take().or(doi);
            j.found.arxiv = j.found.arxiv.take().or(arxiv).or_else(|| arxiv_bare(&j.stem()));
            j.found.isbn = j.found.isbn.take().or(isbn);
            let (doi, arxiv, isbn) = ids_in(&page);
            j.found.page_ids = Ids { doi, arxiv, isbn };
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
    Ok(())
}

fn creator_of(name: &str) -> CreatorInput {
    let f = net::split_name(name);
    CreatorInput { role: "author".into(), family: f.family, given: f.given, literal: f.literal }
}

/// ISBN-13（978 开头的）的 10 位写法
fn isbn10_of(isbn13: &str) -> Option<String> {
    let core = isbn13.strip_prefix("978").filter(|_| isbn13.len() == 13)?.get(..9)?;
    let sum: u32 = core.bytes().enumerate().map(|(i, b)| (b - b'0') as u32 * (10 - i as u32)).sum();
    let check = (11 - sum % 11) % 11;
    Some(format!("{core}{}", if check == 10 { "X".to_string() } else { check.to_string() }))
}

/// 同一个标识的条目已在库里（不在回收站）。只比信得过的标识（前两页里认到、没核过的不比）
fn by_ids(c: &Connection, f: &Found) -> Result<Option<i64>, String> {
    if let Some(d) = &f.doi
        && let Some(i) = crate::import::intake::identify::item_by_doi(c, d)?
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
        // 库里的 ISBN 照原样存（Zotero 导入的旧书常是 10 位），入库这边是 13 位：两种写法都比
        let ten = isbn10_of(i).unwrap_or_else(|| i.clone());
        let hit: Option<i64> =
            c.query_row("SELECT id FROM items WHERE deleted_at IS NULL AND isbn IN (?1, ?2) ORDER BY id LIMIT 1", params![i, ten], |r| r.get(0)).optional().map_err(err)?;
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
    let mut put = before_write(g, j)?;
    let refs = write_tx(g, j, &mut put, |c, j, put| {
        let mut refs = merge_into(c, item, j, true, None)?;
        refs.extend(attach_pdf(c, j, item, put)?);
        if let Some(oa) = &j.found.openalex {
            crate::metadata::openalex::save(c, item, oa, stamp)?;
        }
        j.item_id = Some(item);
        j.found.wrote = true;
        save(c, j, &Next::go(DONE, "done"), stamp)?;
        Ok(refs)
    })?;
    after_write(g, j, &refs);
    Ok(true)
}

/// 要挂的 PDF：库锁外面先复制进 Studio 的 `Library/`（临时文件，`originals::stage`），写库时起名字放好；
/// 放好的记着，事务没成时撤掉
pub(crate) struct Pdf {
    studio: crate::studio::Studio,
    staged: Option<crate::originals::Staged>,
    placed: Option<crate::originals::Placed>,
}

/// 写库前、库锁外面做的：备份（一次打开一次），PDF 先复制进 `Library/`（最大 200 MB，不占着库锁复制）。
/// 回头补的（已经入了库）只并字段、不再挂 PDF，不复制（拖进来的暂存文件第一遍写完就删了）
fn before_write(g: &Guard, j: &Job) -> Result<Pdf, String> {
    ensure_backup(g)?;
    let studio = g.with(|c| Ok(crate::studio::resolve(c, &g.state.paths.root)))?;
    let staged = match (j.kind.as_str(), &j.sha256, j.item_id) {
        ("pdf", Some(sha), None) => Some(crate::originals::stage(&studio, &j.path(), sha)?),
        _ => None,
    };
    Ok(Pdf { studio, staged, placed: None })
}

fn pdf_ext(j: &Job) -> String {
    crate::store::ext_for(Some(&j.label), Some("application/pdf"))
}

/// 写库的一步（一个事务）。没成：事务撤了，这一行的条目号、`wrote` 退回原样（不留指向撤掉的条目的号），
/// 这一步放进 `Library/` 的 PDF 撤掉（没放的临时文件丢掉时自己删）
fn write_tx<T>(g: &Guard, j: &mut Job, pdf: &mut Pdf, f: impl FnOnce(&Connection, &mut Job, &mut Pdf) -> Result<T, String>) -> Result<T, String> {
    let before = (j.item_id, j.found.wrote);
    let r = g.with(|c| {
        let r = (|| {
            let tx = Tx::begin(c)?;
            let out = f(&tx, j, pdf)?;
            tx.commit()?;
            Ok(out)
        })();
        if r.is_err()
            && let Some(p) = pdf.placed.take()
        {
            p.undo(&pdf.studio);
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
        // 并进已有条目时题名、作者可能补上了：原件跟着改名
        crate::originals::sync(c, &crate::studio::resolve(c, &g.state.paths.root), &crate::originals::items_of(c, refs));
        Ok(())
    });
    drop_staged(j);
}

/// 一次打开只在第一次写库前备一份（`before-intake`，自己留几份，不挤掉「导入前」的）。另开一个连接 `VACUUM INTO`，不拿库锁；
/// 备成了才记下（没备成的下次再备）
fn ensure_backup(g: &Guard) -> Result<(), String> {
    let rt = &g.state.intake;
    if rt.backed.load(Ordering::SeqCst) {
        return Ok(());
    }
    let p = &g.state.paths;
    crate::backup::snapshot_file(&p.library_db, &p.backups, crate::backup::BEFORE_INTAKE)?;
    crate::backup::prune_safety(&p.backups, crate::backup::KEEP_SAFETY)?;
    rt.backed.store(true, Ordering::SeqCst);
    Ok(())
}

fn got_of_found(f: crate::metadata::Found) -> Got {
    let creators = f.creators.into_iter().map(|c: FoundCreator| CreatorInput { role: c.role, family: c.family, given: c.given, literal: c.literal }).collect();
    Got { item_type: f.item_type, fields: f.fields, creators, detail: Some(f.source) }
}

/// 把 OpenAlex 查到的补进已有的 `Got`：只补空着的字段和作者
fn merge_got_from_openalex(dst: &mut Got, extra: crate::metadata::Found) {
    if (dst.item_type.is_empty() || dst.item_type == "document") && extra.item_type != "document" {
        dst.item_type = extra.item_type;
    }
    let has_container = crate::fields::CONTAINER_FIELDS
        .iter()
        .any(|f| dst.fields.get(*f).is_some_and(|v| !v.trim().is_empty()));
    for (k, v) in extra.fields {
        if v.trim().is_empty() {
            continue;
        }
        if crate::fields::CONTAINER_FIELDS.contains(&k.as_str()) {
            if !has_container
                && let Some(target) = crate::fields::natural_container(&dst.item_type)
            {
                dst.fields.insert(target.into(), v);
            }
            continue;
        }
        if dst.fields.get(&k).is_none_or(|cur| cur.trim().is_empty()) {
            dst.fields.insert(k, v);
        }
    }
    if dst.creators.is_empty() && !extra.creators.is_empty() {
        dst.creators = extra
            .creators
            .into_iter()
            .map(|c| CreatorInput { role: c.role, family: c.family, given: c.given, literal: c.literal })
            .collect();
    }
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

/// 前两页里认到的标识一个个查：查到的题名在前两页上才认（不然多半是脚注里引的别人的），认了就当信得过的标识，交回查到的。
/// 已经有信得过的标识、或一个都没认上：候选丢掉。断网、限流交回错（候选留着，回头补时再核）
fn verify_page_ids(http: &dyn Http, pacer: &mut Pacer, f: &mut Found) -> Result<Option<Got>, NetError> {
    let cand = std::mem::take(&mut f.page_ids);
    if f.doi.is_some() || f.arxiv.is_some() || f.isbn.is_some() {
        return Ok(None);
    }
    let tries = [
        Found { doi: cand.doi.clone(), ..Default::default() },
        Found { arxiv: cand.arxiv.clone(), ..Default::default() },
        Found { isbn: cand.isbn.clone(), ..Default::default() },
    ];
    for mut t in tries.into_iter().filter(|t| t.doi.is_some() || t.arxiv.is_some() || t.isbn.is_some()) {
        let got = match fetch(http, pacer, &mut t) {
            Ok(g) => g,
            Err(e) => {
                f.page_ids = cand;
                return Err(e);
            }
        };
        if let Some(got) = got.filter(|g| g.fields.get("title").is_some_and(|x| on_page(&f.page, x))) {
            (f.doi, f.arxiv, f.isbn) = (t.doi, t.arxiv, t.isbn);
            return Ok(Some(got));
        }
    }
    Ok(None)
}

/// 去掉空白、归一以后比（页面上的字常被换行断开）
pub(crate) fn squash(s: &str) -> String {
    text::title_norm(s).replace(' ', "")
}

/// `v` 在页面的字里（都归一、去空白以后）
pub(crate) fn on_page(page: &str, v: &str) -> bool {
    let (p, v) = (squash(page), squash(v));
    !p.is_empty() && !v.is_empty() && p.contains(&v)
}

/// 回头补（条目已经在了）查完以后去哪：核心字段还缺、还没搜过或还没读过第一页的去搜、去读（断网先入库的扫描件），不然 `then`
fn after_revisit(f: &Found, then: Next) -> Next {
    let model_left = !f.model_tried && f.answer.as_deref() != Some("noread");
    if core_missing(f) && (!f.searched || model_left) { Next::go(COMPLETING, "search") } else { then }
}

/// 第一次入库、查完以后：还缺题名、作者、年份的去 search，不缺的去 model（它自己跳过，不在 search 上停一步）
fn first_next(f: &Found) -> Next {
    Next::go(COMPLETING, if core_missing(f) { "search" } else { "model" })
}

/// 钥匙串还没读完：这一行原样留在这一步，过几秒再看
const KEYS_WAIT_SECS: i64 = 5;

fn keys_wait(now: i64, step: &'static str) -> Next {
    Next { next_try: Some(iso(now + KEYS_WAIT_SECS)), ..Next::go(COMPLETING, step) }
}

/// search、model 断网（限流）没做成：记下 `offline` 和下一次什么时候试（照断网的次数往后推，和 lookup 同一个计数），
/// 交回 `next_try`；试了太多次交回 None（就这样了，`offline` 清掉）
fn retry_later(j: &mut Job, now: i64) -> Option<String> {
    j.attempts += 1;
    if j.attempts >= MAX_ATTEMPTS {
        j.found.offline = false;
        return None;
    }
    j.found.offline = true;
    Some(iso(now + BACKOFF_MIN[(j.attempts as usize - 1).min(BACKOFF_MIN.len() - 1)] * 60))
}

/// lookup：联网补全（关着就跳过）。断网、限流：记下 next_try，先往下走（已经入库的就等着）
fn lookup(g: &Guard, deps: &Deps, pacer: &mut Pacer, j: &mut Job, now: i64) -> Result<bool, String> {
    let stamp = iso(now);
    let settings = g.with(crate::metadata::settings_get)?;
    let revisit = j.item_id.is_some();
    if settings.enabled != Some(true) {
        j.found.offline = false;
        let next = if revisit { Next::go(DONE, "done") } else { Next::go(COMPLETING, "model") };
        g.with(|c| save(c, j, &next, &stamp))?;
        return Ok(false);
    }
    // 钥匙串还没读完（正式版刚打开、授权框还开着）：先不查，等一会儿（不然按 DOI 取 OpenAlex 那段会当成没交密钥）
    if deps.openalex.is_some() && !(deps.keys_ready)() {
        g.with(|c| save(c, j, &keys_wait(now, "lookup"), &stamp))?;
        return Ok(false);
    }
    let fetched = match verify_page_ids(deps.http, pacer, &mut j.found) {
        Ok(Some(got)) => Ok(Some(got)),
        Ok(None) => fetch(deps.http, pacer, &mut j.found),
        Err(e) => Err(e),
    };
    match fetched {
        Ok(mut got) => {
            // 有 DOI 且填了 OpenAlex 密钥时，免费按 DOI 取一次单篇记录补空字段并记参考文献
            if let (Some(doi), Some(oa)) = (j.found.doi.clone(), deps.openalex)
                && let Some(key) = oa.key()
                && !deps.cancel.load(Ordering::SeqCst)
            {
                let res = crate::net::linked(deps.cancel, |cancel| {
                    crate::metadata::openalex::fetch_work(&key, settings.email.as_deref(), oa.transport(), &oa.ledger(), pacer, &doi, cancel)
                });
                match res {
                    Ok(crate::metadata::openalex::OpenAlexOutcome::Found { record, found }) => {
                        j.found.openalex = Some(record);
                        match &mut got {
                            Some(existing) => merge_got_from_openalex(existing, found),
                            None => got = Some(got_of_found(found)),
                        }
                    }
                    Ok(crate::metadata::openalex::OpenAlexOutcome::NotFound { doi }) => {
                        j.found.openalex = Some(crate::metadata::openalex::OpenAlexRecord::not_found(&doi));
                    }
                    Err(_) => {}
                }
            }
            j.found.offline = false;
            if let Some(got) = got {
                j.found.lookup = Some(got);
            }
            // 回头补的：写进已有的那一条（还缺的先搜、读第一页）；第一次：往下走（还缺的去搜，不缺的经 model 直接去写）
            let next = if revisit { after_revisit(&j.found, Next::go(COMPLETING, "write")) } else { first_next(&j.found) };
            g.with(|c| save(c, j, &next, &stamp))?;
        }
        Err(e) => {
            j.attempts += 1;
            let give_up = j.attempts >= MAX_ATTEMPTS || (matches!(e, NetError::Other(_)) && j.attempts >= 3);
            if give_up {
                // 补不成就算了：条目已经在（还缺的搜、读第一页），或往下用手里有的入库
                j.found.offline = false;
                let next = if revisit { after_revisit(&j.found, Next::go(DONE, "done")) } else { first_next(&j.found) };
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

// ---------------- search：还缺题录，先免费的 OpenAlex、再付费的联网搜索 ----------------

/// 付费联网搜索要几条（入库只要认出这一篇）
const WEB_HITS: usize = 5;
/// OpenAlex 按题名搜前几条
const OA_HITS: u64 = 5;
/// 搜索词最长多少字（引擎 `web_search` 收 1–200 字）
const QUERY_CHARS: usize = 200;
/// 前两页里找题名只看开头这么多行
const TITLE_LINES: usize = 40;
/// 从前两页认搜到的题名：归一、去空白后至少这么多字才算（太短的到处都有）
const ON_PAGE_MIN: usize = 10;

/// 题名、作者名只认第 1 页开头这么多字（再往下多半是正文、脚注、参考文献里别的文章）
const HEAD_CHARS: usize = 1500;
/// 读第一页的估价里，一条搜到的结果按这么长算（题名、网址、摘录写满）
const HIT_GUESS_CHARS: usize = 800;

/// 第 1 页开头那一段到哪为止：「Abstract」「摘要」或「References」「参考文献」起头的那一行
static HEAD_END: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?im)^[\s\[【（(]*(?:abstract\b|摘\s*要|内容提要|references\b|bibliography\b|works\s+cited\b|参\s*考\s*文\s*献)").expect("页头收尾的正则")
});
/// 中文刊头的卷期（「第 41 卷第 2 期」）
static VOL_ISSUE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"第\s*\d+\s*[卷期辑]").expect("卷期的正则"));

/// 第 1 页开头那一段：「Abstract / 摘要」之前，最多前 1500 字；「References / 参考文献」之后的不算
fn page_head(page: &str) -> String {
    let head: String = page.chars().take(HEAD_CHARS).collect();
    let cut = HEAD_END.find(&head).map_or(head.len(), |m| m.start());
    head[..cut].to_string()
}

/// 前两页的字里最像题名的一行（手里没有题名时拿来搜）。只看开头 40 行，取第一行：
/// 中文至少 8 个汉字，不然至少 3 个词、15 个字；不超过 200 字；数字不到三成；不以句号收尾；
/// 不像页眉页脚、出版信息、作者单位（网址、邮箱、DOI、arXiv、ISSN、版权、许可、卷期页、期刊会议名、出版商的样板话、大学院系、
/// 收稿日期、「Abstract」「摘要」「Keywords」「关键词」、中图分类号、基金项目这类）。只拿来搜，认不认还看搜到的（`pick_work`）
pub(crate) fn title_line(page: &str) -> Option<String> {
    const NOISE: [&str; 45] = [
        "http", "www.", "@", "doi:", "doi.org", "arxiv", "issn", "isbn", "©", "copyright", "vol.", "volume", "pp.", "no.", "journal", "proceedings", "university",
        "department", "received", "accepted", "published", "abstract", "keywords", "sciencedirect", "contents lists", "article in press", "check for updates",
        "related articles", "downloaded", "cite this", "available online", "creative commons", "license:", "licence:", "licensed under", "licenced under", "摘要",
        "关键词", "学报", "收稿", "中图分类号", "文献标志码", "文章编号", "基金项目", "作者简介",
    ];
    for line in page.lines().map(str::trim).filter(|l| !l.is_empty()).take(TITLE_LINES) {
        let chars = line.chars().count();
        let low = line.to_lowercase();
        if chars > QUERY_CHARS || NOISE.iter().any(|n| low.contains(n)) || VOL_ISSUE.is_match(line) || unit_line(line) || line.ends_with('.') || line.ends_with('。') {
            continue;
        }
        let digits = line.chars().filter(char::is_ascii_digit).count();
        if digits * 10 >= chars * 3 {
            continue;
        }
        let han = line.chars().filter(|c| is_han(*c)).count();
        let words = line.split_whitespace().filter(|w| w.chars().any(|c| c.is_alphabetic() && !is_han(c))).count();
        // 中文至少 8 个汉字；中英混排的至少 6 个汉字、带英文词、一共 10 个字（刊名的中英对照多半不到 6 个汉字）；纯英文至少 3 个词、15 个字
        if han >= 8 || (han >= 6 && words >= 1 && chars >= 10) || (han == 0 && words >= 3 && chars >= 15) {
            return Some(line.to_string());
        }
    }
    None
}

/// 中文作者单位那一行：带「大学」「学院」「研究所」这类词，并且像单位（以单位名收尾、带邮编、带逗号分隔的地名，
/// 或以作者编号开头）。只带这些词的正经题名（「中国大学通识教育改革的制度逻辑」）不算
fn unit_line(line: &str) -> bool {
    const UNITS: [&str; 5] = ["大学", "学院", "研究所", "研究院", "研究中心"];
    const ENDS: [&str; 9] = ["大学", "学院", "研究所", "研究院", "中心", "系", "实验室", "学部", "学校"];
    if !UNITS.iter().any(|u| line.contains(u)) {
        return false;
    }
    let tail = line.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ')' | '）' | ']' | '】'));
    let numbered = UNIT_NUMBER.is_match(line);
    let location = tail.rsplit_once(['，', ',', ';', '；']).is_some_and(|(unit, place)| {
        let place = place.trim();
        ENDS.iter().any(|e| unit.trim_end().ends_with(e))
            && (matches!(place, "北京" | "上海" | "天津" | "重庆" | "香港" | "澳门")
                || (place.chars().count() <= 8 && place.ends_with(['省', '市', '县', '区']) && place.chars().all(is_han)))
    });
    ENDS.iter().any(|e| tail.ends_with(e)) || POSTCODE.is_match(line) || location || numbered
}

static UNIT_NUMBER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"^(?:[0-9]{1,2}[.．、)）\s]|[(（\[【][0-9]{1,2}[)）\]】]|[*¹²³])").expect("单位编号的正则")
});

/// 中文单位行里的邮编（六位数字）
static POSTCODE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?:^|\D)\d{6}(?:\D|$)").expect("邮编的正则"));

fn is_han(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c) || ('\u{3400}'..='\u{4dbf}').contains(&c)
}

/// 拿什么搜：手里最好的题名，没有就从前两页取（`title_line`）；截到 200 字。交回（搜索词, 是不是从页上取的那一行）
fn search_title(f: &Found) -> Option<(String, bool)> {
    let (t, from_line) = match best_title(f) {
        Some(t) => (t, false),
        None => (title_line(&f.page)?, true),
    };
    Some((t.trim().chars().take(QUERY_CHARS).collect::<String>(), from_line)).filter(|(t, _)| !t.is_empty())
}

/// 付费搜索的搜索词：题名，有第一作者就带上（题名里已经整词有了的不重复），一共不超过 200 字
fn web_query(title: &str, author: Option<&str>) -> String {
    match author.map(str::trim).filter(|a| !a.is_empty() && !name_on_page(title, a)) {
        Some(a) => {
            let room = QUERY_CHARS.saturating_sub(a.chars().count() + 1);
            format!("{} {a}", title.chars().take(room).collect::<String>().trim_end())
        }
        None => title.to_string(),
    }
}

/// 名字在前两页上（拉丁字母的按整词比，免得「Doe」算在「Does」里）
fn name_on_page(page: &str, name: &str) -> bool {
    let n = text::title_norm(name);
    if n.chars().count() < 2 {
        return false;
    }
    if n.is_ascii() { format!(" {} ", text::title_norm(page)).contains(&format!(" {n} ")) } else { on_page(page, &n) }
}

/// 按题名搜到的几篇里认上的那一篇
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    /// 第一档：和 Crossref 按题名同一个标准，当查到的
    Sure(usize),
    /// 第二档：只当候选（可能是书评评的那本书、页上引的别人的），给模型对照第一页看
    Guess(usize),
}

/// 按题名搜到的几篇里认出这一篇。第一档照 Crossref 按题名那条同一个标准（`net::pick`：归一题名完全相同，第一作者的姓或年份对得上）。
/// 认不上、有第 1 页的字时第二档：搜到的题名（归一、去空白后至少 10 个字）在第 1 页开头那一段上（`page_head`），
/// 用页上取的那一行搜的还要包含这一行、长度不超过它的 3 倍；并且第一作者的姓或年份对得上、或搜到的第一作者的姓在开头那一段上
fn pick_work(cands: &[net::Candidate], f: &Found, title: &str, from_line: bool) -> Option<Pick> {
    let (fam, year) = (first_family(f), year_of(f));
    if let Some(i) = net::pick(cands, title, fam.as_deref(), year) {
        return Some(Pick::Sure(i));
    }
    let head = page_head(&f.page);
    if head.trim().is_empty() {
        return None;
    }
    let line = squash(title);
    let line_len = line.chars().count();
    cands
        .iter()
        .position(|c| {
            let t = squash(&c.title);
            let len = t.chars().count();
            let title_ok = len >= ON_PAGE_MIN && on_page(&head, &c.title);
            let tied = !from_line || (line_len > 0 && t.contains(&line) && len <= 3 * line_len);
            title_ok && tied && (net::author_or_year(c, fam.as_deref(), year) || c.first_family.as_deref().is_some_and(|n| name_on_page(&head, n)))
        })
        .map(Pick::Guess)
}

/// 已经有核过的 DOI、搜到的那篇 DOI 不一样：不是同一篇（同题的预印本和正式版、同名的另一篇），不认
fn doi_conflicts(f: &Found, w: &engine_web::openalex::Work) -> bool {
    let theirs = w.doi.as_deref().and_then(text::normalize_doi);
    matches!((&f.doi, theirs), (Some(ours), Some(theirs)) if !ours.eq_ignore_ascii_case(&theirs))
}

/// c1：OpenAlex 按题名搜（填了 OpenAlex 密钥才搜），认上的那一篇和认的是哪一档（`true` = 第一档）
fn by_openalex(
    deps: &Deps,
    pacer: &mut Pacer,
    email: Option<&str>,
    f: &Found,
    title: &str,
    from_line: bool,
) -> Result<Option<(engine_web::openalex::Work, bool)>, crate::metadata::openalex::OpenAlexError> {
    use crate::metadata::openalex;
    let Some(oa) = deps.openalex else { return Ok(None) };
    let Some(key) = oa.key() else { return Ok(None) };
    let works = crate::net::linked(deps.cancel, |c| openalex::search_works(&key, email, oa.transport(), &oa.ledger(), pacer, title, OA_HITS, c))?;
    let works: Vec<_> = works.into_iter().filter(|w| !doi_conflicts(f, w)).collect();
    let cands: Vec<net::Candidate> = works.iter().map(openalex::candidate).collect();
    Ok(pick_work(&cands, f, title, from_line).map(|p| match p {
        Pick::Sure(i) => (works[i].clone(), true),
        Pick::Guess(i) => (works[i].clone(), false),
    }))
}

/// 认上的 OpenAlex 那一篇（第一档）当查到的（`lookup` 一层）补进去：有查到的只补空的；记编号和参考文献；带 DOI 的当核过的标识
fn take_work(f: &mut Found, work: &engine_web::openalex::Work) {
    use crate::metadata::openalex;
    let found = openalex::from_work(work);
    match &mut f.lookup {
        Some(existing) => merge_got_from_openalex(existing, found),
        None => f.lookup = Some(got_of_found(found)),
    }
    let rec = openalex::record_of(work);
    if f.doi.is_none() && !rec.doi.is_empty() {
        f.doi = Some(rec.doi.clone());
    }
    if f.openalex.as_ref().is_none_or(|o| o.openalex_id.is_none()) {
        f.openalex = Some(rec);
    }
}

/// 断网、限流时先去哪一步：还没入库的先入库（`write`），已经入库的等着从 `lookup` 回头补（和 `lookup` 断网时一样）
fn offline_step(j: &Job) -> &'static str {
    if j.item_id.is_some() { "lookup" } else { "write" }
}

/// search 断网、限流：付费的、读第一页多半也做不成，先入库（已经入库的等着），`next_try` 到了回头补时再搜；
/// 试了太多次就算了，往下走
fn went_offline(g: &Guard, j: &mut Job, now: i64) -> Result<bool, String> {
    let next = match retry_later(j, now) {
        Some(t) => Next { next_try: Some(t), ..Next::go(COMPLETING, offline_step(j)) },
        None => {
            j.found.searched = true;
            Next::go(COMPLETING, "model")
        }
    };
    g.with(|c| save(c, j, &next, &iso(now)))?;
    Ok(false)
}

/// 读第一页最多花多少（付费搜的卡上和搜一起问时估：搜到的按 5 条写满算）；没有能用的模型、没字可读是 0；
/// 价目里没有这个模型的价（算出来是 0）是 None：算不出（和 `model` 那一步同一个认法）
fn model_quote(deps: &Deps, j: &Job) -> Option<f64> {
    let Ok((m, meter)) = (deps.make_model)() else { return Some(0.0) };
    let mut known = known_of(&j.found);
    let full = "x".repeat(HIT_GUESS_CHARS / 2);
    known.hits = vec![crate::web::search::Hit { title: full.clone(), url: String::new(), snippet: full }; WEB_HITS];
    let Some(req) = identify::ask_request(&j.label, &j.found.page, &known) else { return Some(0.0) };
    Some(identify::ask_worst_usd(m.as_ref(), &meter, &req)).filter(|usd| *usd > 0.0)
}

/// search：题名、作者、年份还缺（联网补全开着）。先 OpenAlex 按题名搜（免费）：第一档认上的当查到的，第二档认上的只当候选给模型看，
/// 两种都不再付费搜；认不上再付费联网搜（只给 PDF，交了密钥的那几家；模型这一步一定不会读时不搜），结果存进 `found` 给模型那一步。
/// 花钱过门槛 → `needs_you`（`spend`，同意了连读第一页一起同意）；断网、限流 → 先入库、回头补时再搜（`went_offline`）；
/// 钥匙串还没读完 → 原样等几秒。做完都去 model（不缺了 model 自己跳过）
fn search(g: &Guard, deps: &Deps, pacer: &mut Pacer, j: &mut Job, now: i64) -> Result<bool, String> {
    use crate::metadata::openalex::{self, OpenAlexError};
    use crate::web::search::HitsError;
    let stamp = iso(now);
    let to_model = |g: &Guard, j: &mut Job| g.with(|c| save(c, j, &Next::go(COMPLETING, "model"), &stamp));
    let settings = g.with(crate::metadata::settings_get)?;
    if j.found.searched || settings.enabled != Some(true) || !core_missing(&j.found) {
        to_model(g, j)?;
        return Ok(false);
    }
    // 钥匙串还没读完：取不到密钥不等于没交，先不做决定
    if !(deps.keys_ready)() {
        g.with(|c| save(c, j, &keys_wait(now, "search"), &stamp))?;
        return Ok(false);
    }
    let Some((title, from_line)) = search_title(&j.found) else {
        // 没有能搜的字
        j.found.searched = true;
        to_model(g, j)?;
        return Ok(false);
    };
    if !j.found.oa_searched {
        match by_openalex(deps, pacer, settings.email.as_deref(), &j.found, &title, from_line) {
            Ok(Some((work, sure))) => {
                if sure {
                    take_work(&mut j.found, &work);
                } else {
                    j.found.oa_guess = Some(got_of_found(openalex::from_work(&work)));
                }
                j.found.oa_searched = true;
                j.found.searched = true;
                to_model(g, j)?;
                return Ok(false);
            }
            Ok(None) => j.found.oa_searched = true,
            // 退出：这一行停在这一步，下次接着搜
            Err(_) if deps.cancel.load(Ordering::SeqCst) => return Ok(false),
            Err(OpenAlexError::Offline(_)) => return went_offline(g, j, now),
            // 密钥不对、今天的免费额度用完了（有意接着付费搜，见 docs/decisions/library.md）、别的错：这一家算搜过
            Err(_) => j.found.oa_searched = true,
        }
        if deps.cancel.load(Ordering::SeqCst) {
            // 搜完才退出：搜过的记下，下次从付费搜接着来
            g.with(|c| save(c, j, &Next::go(COMPLETING, "search"), &stamp))?;
            return Ok(false);
        }
    }
    let model_off = j.found.model_tried || j.found.answer.as_deref() == Some("noread");
    let approved = match j.found.answer.as_deref() {
        Some("nosearch") => None,
        a => Some(a == Some("search")),
    };
    let web = deps.web.filter(|_| j.kind == "pdf" && !model_off);
    let (Some(web), Some(approved)) = (web, approved) else {
        j.found.searched = true;
        to_model(g, j)?;
        return Ok(false);
    };
    let q = web_query(&title, first_family(&j.found).as_deref());
    match crate::web::search::plain_hits(web, g, &q, WEB_HITS, approved, deps.cancel) {
        // 搜成了先存（钱已经花了），这时退出也不白搜
        Ok((via, hits)) => {
            j.found.web = hits;
            j.found.web_via = Some(via);
            j.found.searched = true;
        }
        Err(_) if deps.cancel.load(Ordering::SeqCst) => return Ok(false),
        Err(HitsError::NoKey) => j.found.searched = true,
        Err(HitsError::Ask(usd)) => {
            // 一行一张卡：同意了连读第一页一起同意，卡上写两样合计；读第一页算不出就整张卡写「算不出」
            j.found.spend_usd = model_quote(deps, j).map(|m| usd + m);
            g.with(|c| save(c, j, &Next::ask("spend", "search"), &stamp))?;
            return Ok(false);
        }
        Err(HitsError::Offline(e)) => {
            j.found.note = Some(format!("联网搜索没搜成：{e}"));
            return went_offline(g, j, now);
        }
        Err(HitsError::Failed(e)) => {
            // 月上限不够、接口出错：不卡住，往下走
            j.found.note = Some(format!("联网搜索没搜成：{e}"));
            j.found.searched = true;
        }
    }
    to_model(g, j)?;
    Ok(false)
}

/// 这个 purpose 最近 24 小时花了多少
fn spent_today(meter: &Meter, now: i64) -> f64 {
    let since = iso(now - 86400);
    meter.ledger.all().unwrap_or_default().iter().filter(|c| c.purpose == crate::import::intake::identify::PURPOSE && c.at.as_str() >= since.as_str()).map(|c| c.cost_usd).sum()
}

/// 一个来源的字段写给模型看（长字段截短）
fn got_json(g: &Got) -> serde_json::Value {
    let fields: serde_json::Map<String, serde_json::Value> = g.fields.iter().filter(|(_, v)| !v.trim().is_empty()).map(|(k, v)| (k.clone(), crate::text::short(v, 600).into())).collect();
    let creators: Vec<serde_json::Value> = g
        .creators
        .iter()
        .map(|c| match (&c.family, &c.given, &c.literal) {
            (Some(f), given, _) => serde_json::json!({ "lastName": f, "firstName": given.clone().unwrap_or_default() }),
            (None, _, l) => serde_json::json!({ "lastName": l.clone().unwrap_or_default() }),
        })
        .collect();
    let mut v = serde_json::json!({ "fields": fields });
    if !g.item_type.is_empty() {
        v["itemType"] = g.item_type.clone().into();
    }
    if !creators.is_empty() {
        v["creators"] = creators.into();
    }
    v
}

/// `<known>` 里候选那一层的名字（提示里照这个说）
pub(crate) const GUESS_LAYER: &str = "候选（OpenAlex 按题名搜到，可能不是这一篇）";

/// 给模型的「已经有的」：核过的编号、查到的（doi.org、Crossref、arXiv、Open Library、OpenAlex）、导入的记录、PDF 属性各一层，
/// OpenAlex 第二档认上的候选，和付费联网搜到的结果
fn known_of(f: &Found) -> identify::Known {
    let mut layers = Vec::new();
    let ids: serde_json::Map<String, serde_json::Value> =
        [("DOI", &f.doi), ("ISBN", &f.isbn), ("arXiv", &f.arxiv)].into_iter().filter_map(|(k, v)| v.as_ref().map(|v| (k.to_string(), v.clone().into()))).collect();
    if !ids.is_empty() {
        layers.push(("ids".to_string(), serde_json::Value::Object(ids)));
    }
    for (name, g) in [("lookup", &f.lookup), ("record", &f.record), ("file", &f.file)] {
        if let Some(g) = g.as_ref().filter(|g| !g.fields.is_empty() || !g.creators.is_empty()) {
            let name = match &g.detail {
                Some(d) => format!("{name}（{d}）"),
                None => name.to_string(),
            };
            layers.push((name, got_json(g)));
        }
    }
    if let Some(t) = &f.user_title {
        layers.push(("user".into(), serde_json::json!({ "fields": { "title": t } })));
    }
    if let Some(g) = &f.oa_guess {
        layers.push((GUESS_LAYER.into(), got_json(g)));
    }
    identify::Known { layers, hits: f.web.clone() }
}

/// 模型给的 DOI 在前两页上印着（摘录、候选里抄来的可能是别的文章的）
fn doi_on_page(page: &str, doi: &str) -> bool {
    text::normalize_doi(doi).is_some_and(|d| page.to_lowercase().contains(&d.to_lowercase()))
}

/// model：还缺题名、作者、年份的，照查到的、搜到的、第一页补齐、规范（花钱的过门槛先问）。断网、限流：先入库、回头补时再读
fn model(g: &Guard, deps: &Deps, j: &mut Job, now: i64) -> Result<bool, String> {
    use crate::gateway::ErrorKind;
    let stamp = iso(now);
    let to_write = |g: &Guard, j: &mut Job| g.with(|c| save(c, j, &Next::go(COMPLETING, "write"), &stamp));
    let unrecognized = |g: &Guard, j: &mut Job| g.with(|c| save(c, j, &Next::ask("unrecognized", "write"), &stamp));
    if j.found.answer.as_deref() == Some("noread") || j.found.model_tried || !core_missing(&j.found) {
        to_write(g, j)?;
        return Ok(false);
    }
    let mut known = known_of(&j.found);
    // 「只凭搜到的结果读」只给 PDF（记录、贴的标识不付费搜，这里也不该有）
    if j.kind != "pdf" {
        known.hits.clear();
    }
    let Some(req) = identify::ask_request(&j.label, &j.found.page, &known) else {
        // 没有字可读（不是 PDF、扫描页也没认出字，也没搜到什么）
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
    let worst = crate::import::intake::identify::ask_worst_usd(m.as_ref(), &meter, &req);
    // 价目里没有这个模型的价（算出来是 0）：算不出要花多少，照规矩先问（模拟模型用的也是清单里的价）
    let quote = (worst > 0.0).then_some(worst);
    let today = spent_today(&meter, (deps.now)());
    let spend = crate::harness::perms::Spend { usd: quote, day_usd: today, ..Default::default() };
    // 在付费搜的卡上同意过（`search`）就连读第一页一起同意了
    let approved = matches!(j.found.answer.as_deref(), Some("read" | "search"));
    if !approved && spend.asks() {
        j.found.spend_usd = quote;
        g.with(|c| save(c, j, &Next::ask("spend", "model"), &stamp))?;
        return Ok(false);
    }
    match identify::ask_model(m.as_ref(), &meter, &req, deps.cancel) {
        Ok((Some(meta), _)) => {
            j.found.model_tried = true;
            let mut fields = meta.fields;
            // 核过的编号不让模型改（写入时查到的、记录给的值本来就比模型的高）；没核过的 DOI 只收前两页上印着的
            if j.found.doi.is_some() || fields.get("DOI").is_some_and(|d| !doi_on_page(&j.found.page, d)) {
                fields.remove("DOI");
            }
            if j.found.isbn.is_some() {
                fields.remove("ISBN");
            }
            j.found.model = Some(Got { item_type: meta.item_type, fields, creators: meta.creators, detail: Some(m.spec().label.to_string()) });
            // 读成了：前面没搜成、没读成的那句不留
            j.found.note = None;
        }
        Ok((None, _)) => {
            j.found.model_tried = true;
            j.found.note = Some("模型没认出题名。".into());
        }
        // 退出：停在这一步，下次接着读
        Err(e) if e.kind == ErrorKind::Cancelled => return Ok(false),
        Err(e) if matches!(e.kind, ErrorKind::Network | ErrorKind::Busy) => {
            j.found.note = Some(format!("模型没读成：{}", e.message));
            match retry_later(j, now) {
                // 先用手里有的入库（已经入库的等着），回头补时再读
                Some(t) => {
                    g.with(|c| save(c, j, &Next { next_try: Some(t), ..Next::go(COMPLETING, offline_step(j)) }, &stamp))?;
                    return Ok(false);
                }
                None => j.found.model_tried = true,
            }
        }
        Err(e) => {
            j.found.model_tried = true;
            j.found.note = Some(format!("模型没读成：{}", e.message));
        }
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
        if g.with(|c| alive(c, item))? {
            return attach_to(g, j, item, &stamp);
        }
        // 要并进的那条在站主答之前进了回收站、删了：重比一遍，还有撞上的再问，没有就另起一条
        j.found.answer = None;
        if let Some((t, y)) = dup_key(&j.found) {
            let dups = g.with(|c| title_dups(c, &t, y))?;
            if !dups.is_empty() {
                j.found.dup = dups;
                g.with(|c| save(c, j, &Next::ask("duplicate", "write"), &stamp))?;
                return Ok(false);
            }
        }
    }
    // 一个题名都没有：用文件名（或标识）。只写进条目（来源 `file`，查到的、模型读的换得掉），不记进 `found`：
    // 回头补时不拿文件名当题名去 Crossref 搜，也还算缺题名（还能读第一页）
    let fallback = best_title(&j.found).is_none().then(|| j.stem());
    let mut put = before_write(g, j)?;
    let offline = j.found.offline;
    let refs = write_tx(g, j, &mut put, |c, j, put| {
        let (item, fresh) = match j.item_id {
            Some(i) if c.query_row("SELECT 1 FROM items WHERE id = ?1", [i], |_| Ok(())).optional().map_err(err)?.is_some() => (i, false),
            _ => (create(c, j, &stamp)?, true),
        };
        let mut refs = merge_into(c, item, j, false, fallback.as_deref())?;
        if fresh {
            refs.extend(attach_pdf(c, j, item, put)?);
            add_tags(c, item, &j.found.tags)?;
        }
        if let Some(oa) = &j.found.openalex {
            crate::metadata::openalex::save(c, item, oa, &stamp)?;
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

/// 条目在、不在回收站
fn alive(c: &Connection, item: i64) -> Result<bool, String> {
    Ok(c.query_row("SELECT 1 FROM items WHERE id = ?1 AND deleted_at IS NULL", [item], |_| Ok(())).optional().map_err(err)?.is_some())
}

/// 已经复制进 `Library/` 的 PDF（`before_write`）挂在条目下、起名字放好（这条已经有同一份的不挂）
fn attach_pdf(c: &Connection, j: &Job, item: i64, pdf: &mut Pdf) -> Result<Vec<DocRef>, String> {
    if j.kind != "pdf" {
        return Ok(Vec::new());
    }
    let Some(sha) = pdf.staged.as_ref().map(|s| s.sha256.clone()) else { return Ok(Vec::new()) };
    let has: bool = c.query_row("SELECT EXISTS (SELECT 1 FROM attachments WHERE item_id = ?1 AND sha256 = ?2 AND deleted_at IS NULL)", params![item, sha], |r| r.get(0)).map_err(err)?;
    if has {
        return Ok(Vec::new());
    }
    let Some(staged) = pdf.staged.take() else { return Ok(Vec::new()) };
    let ext: Option<String> = c.query_row("SELECT ext FROM files WHERE sha256 = ?1", [&sha], |r| r.get(0)).optional().map_err(err)?;
    let (_, refs, placed) = edit::attachment_add_stored(c, &pdf.studio, Some(item), staged, &ext.unwrap_or_else(|| pdf_ext(j)), &j.label, &j.stem())?;
    pdf.placed = Some(placed);
    Ok(refs)
}

// ---------------- 界面：列表、重试、收起、要你看 ----------------

/// 一行的样子（`item_title`：入了库的条目现在的题名，一起查出来）
fn row_of(r: &rusqlite::Row) -> rusqlite::Result<IntakeRow> {
    let j = job_of(r)?;
    let item_title: Option<String> = r.get(16)?;
    let title = if j.item_id.is_some() { item_title } else { best_title(&j.found) };
    Ok(IntakeRow { uid: j.uid, label: j.label, kind: j.kind, status: j.status, step: step_name(&j.step).into(), reason: j.reason, error: r.get(13)?, note: j.found.note, item_id: j.item_id, title, updated_at: r.get(14)?, next_try: r.get(15)? })
}

/// 列一行要的：队列的列、错、时间、条目的题名（一条 JOIN，不一行行再查）
fn row_select(filter: &str) -> String {
    let cols = JOB_COLUMNS.split(", ").map(|c| format!("q.{c}")).collect::<Vec<_>>().join(", ");
    format!("SELECT {cols}, q.error, q.updated_at, q.next_try, i.title FROM import_queue q LEFT JOIN items i ON i.id = q.item_id WHERE {filter} ORDER BY q.id")
}

pub fn row(c: &Connection, uid: &str) -> Result<IntakeRow, String> {
    c.query_row(&row_select("q.uid = ?1"), [uid], row_of).optional().map_err(err)?.ok_or_else(|| "找不到这一行，可能已经收起了。".to_string())
}

/// 没做完的、要你看的、失败的、带错跳过的（认不出的 .bib 之类），加最近 10 秒内做完的（收起了的不列）
pub fn list(c: &Connection, now: i64) -> Result<Vec<IntakeRow>, String> {
    let recent = iso(now - 10);
    let mut st = c
        .prepare(&row_select(
            "COALESCE(json_extract(q.found, '$.dismissed'), 0) = 0
               AND (q.status IN ('queued', 'reading', 'completing', 'needs_you', 'failed') OR (q.status = 'skipped' AND q.error IS NOT NULL) OR q.updated_at >= ?1)",
        ))
        .map_err(err)?;
    st.query_map([recent], row_of).map_err(err)?.collect::<Result<_, _>>().map_err(err)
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

/// 最近一批入库的条目（Agent 的「补全这批」）：没有是空的
pub fn last_batch_items(c: &Connection) -> Result<Vec<i64>, String> {
    let batch: Option<i64> = c.query_row("SELECT MAX(json_extract(found, '$.batch')) FROM import_queue WHERE item_id IS NOT NULL", [], |r| r.get(0)).map_err(err)?;
    let Some(b) = batch else { return Ok(Vec::new()) };
    let mut st = c
        .prepare("SELECT DISTINCT q.item_id FROM import_queue q JOIN items i ON i.id = q.item_id WHERE json_extract(q.found, '$.batch') = ?1 AND i.deleted_at IS NULL ORDER BY q.item_id")
        .map_err(err)?;
    st.query_map([b], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

#[cfg(test)]
mod tests;
