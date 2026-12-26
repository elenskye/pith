//! 文献入库：拖进来的文件、文件对话框选的、盯着的文件夹、贴的 DOI / ISBN / arXiv 号 / 网址、
//! BibTeX / RIS 的每一条，都只往 `import_queue` 写一行、叫醒后台线程。
//!
//! 后台一个线程（照 `metadata::work` 的样子：联网、读模型时不拿库锁；库被整个换掉以后这一步不再写），一次做一行的一步，
//! 每步写回 `step`、`found`、`status`，App 重开从 `step` 接着来（六步：recognize → dedup → lookup → search → model → write）：
//! - **recognize**：PDF 算 sha256；DOI、arXiv（去版本号）、ISBN 从文件名、PDF 属性里找；前两页的字（没字的第一页本机识别）里找到的
//!   只当候选（可能是脚注里引的别人的），lookup 查到、查到的题名在前两页上才认。PDF 自带的题录（`embedded.rs`）洗过记成 `file` 来源，
//!   只补空的；里面的 DOI 也只当候选（可能是错的、整本期刊的），排在页上认到的前面。
//!   同一行连着进来 3 次都没认完（读这个文件让 App 崩了、卡死了）→ `failed`。
//! - **dedup**：同一份文件已在库里 → `skipped`（`same_file`）；同 DOI / arXiv / ISBN、同网址（贴的网址）的条目已在 → 附件挂上那条，`done`（候选的标识不比）。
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
//! - **write**：在写事务里再查一次同标识、同网址的：还没入库的并进那条；断网先入了库、回头才查到是另一条的 → `needs_you`（`duplicate`），
//!   答并进就整条合过去，答不是就各留各的、不再问。题名（归一）+ 年份撞上已有的 → `needs_you`（`duplicate`）。不然建条目（`source = 'intake'`）或补已有的；
//!   字段照来源的先后（`user` 永远不动；`lookup` 换得掉 `file`、`model`；`model` 换得掉 `file`），记进 `field_sources`。
//!   PDF 在库锁外先复制进文件库（原文件不动），题录里的附件和导入文件共用收法。写库失败撤掉这一步放好的文件。一次打开只在第一次写库前备一份（`before-intake`，和「导入前」分开留）。
//!   不进 ⌘Z（和别的导入一样，条目照常能删）。

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::common::err;
use crate::edit::CreatorInput;
use crate::gateway::Model;
use crate::gateway::meter::Meter;
use crate::metadata::net::Http;
use crate::text;

#[cfg(test)]
use std::collections::HashSet;
#[cfg(test)]
use crate::edit;
#[cfg(test)]
use crate::metadata::net::{self, NetError, Pacer};

pub(crate) mod add;
pub(crate) mod identify;
mod card;
mod merge;
mod run;

pub use card::{answer, card};
pub use run::{http_for, start};

mod queue;
mod worker;
mod dedup;
pub(crate) mod embedded;
mod lookup;
mod search;
mod model;
mod write;
mod rows;

pub use queue::*;
pub use worker::*;
pub use dedup::*;
pub use lookup::*;
pub use search::*;
pub use model::*;
pub use write::*;
pub use rows::*;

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
/// 看到没放稳的文件，六秒后再核对大小和修改时间。
const WATCH_SETTLE: Duration = Duration::from_secs(6);

pub const QUEUED: &str = "queued";
pub const READING: &str = "reading";
pub const COMPLETING: &str = "completing";
pub const NEEDS_YOU: &str = "needs_you";
pub const DONE: &str = "done";
pub const FAILED: &str = "failed";
pub const SKIPPED: &str = "skipped";

/// 只收这几种（别的跳过并在行上说一句）
pub(super) const EXTENSIONS: [&str; 3] = ["pdf", "bib", "ris"];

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
    /// 题名没核上的编号只供查重卡用，不能据此挂附件。
    pub unverified: Vec<Ids>,
    /// PDF 自带的题录里的 DOI（还没核过）和核对用的题名、刊名
    pub embedded: embedded::Hint,
    /// PDF 自带的题录（洗过的）、文件名
    pub file: Option<Got>,
    /// BibTeX / RIS 的这一条
    pub record: Option<Got>,
    /// 题录文件的路径（解相对附件路径；贴的或只有字节的没有路径）
    pub record_path: Option<String>,
    pub lookup: Option<Got>,
    pub model: Option<Got>,
    /// 站主在「要你看」里写的题名
    pub user_title: Option<String>,
    /// 前两页的字（给模型读）
    pub page: String,
    /// 题名年份撞上的已有条目
    pub dup: Vec<i64>,
    /// 站主说过不并进去的条目：以后不再问，也不悄悄并进去
    pub declined: Vec<i64>,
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
pub(crate) struct Job {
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
pub(crate) struct Next {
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

/// 做一步要用的（App 里由 `start` 造；测试里给录好的回应、模拟模型）
pub struct Deps<'a> {
    pub home: &'a Path,
    pub http: &'a dyn Http,
    /// OpenAlex 环境：有 DOI 时取单篇、还缺题录时按题名搜（None 或无密钥时不调 OpenAlex）
    pub openalex: Option<&'a dyn crate::metadata::openalex::OpenAlexEnv>,
    /// 付费联网搜索（engine-web `web_search`，花费记 `intake`）：真接口模式真调，模拟模式是模拟服务；None 不搜
    pub web: Option<&'a crate::web::Web>,
    /// 「导入文献库」那一格的模型和账本
    pub make_model: &'a dyn Fn() -> Result<(Box<dyn Model>, Meter), String>,
    /// 前两页的字（没字的第一页本机识别）
    pub read_pages: &'a dyn Fn(&Path) -> String,
    /// PDF 自带的题录（原样的）
    pub read_embedded: &'a dyn Fn(&Path) -> embedded::Raw,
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

#[cfg(test)]
mod tests;
