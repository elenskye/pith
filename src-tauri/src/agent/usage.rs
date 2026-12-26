//! 用量账本与月度预算。
//!
//! 每次调用模型或搜索记一行（`数据目录/agent/usage.jsonl`，只追加）：token 数取接口返回的 `usage`，费用按单价表算，
//! 不由模型自己报。发送前按「估计的输入 + 输出上限」算最坏情况，加上本月已花的超过上限就拒绝调用。
//! 账本不在 library.db 里：恢复旧备份不会把已经花掉的钱抹掉。
//!
//! 同一本账和月度上限覆盖各个接口。每行记着是哪个接口（`provider`）、
//! 是模型调用还是搜索（`kind`），月度合计不分接口。
//!
//! Mathpix 和云端转写（百炼、OpenAI）由引擎调：钱记在引擎所有 App 共用的账本（agent-engine `CLAUDE.md`「五」「花钱的规矩」），Pith 不另记；
//! `Ledger::all` 把那里 Pith 自己名字的行（`pdf::app_name`）一起读进来，月上限、用量圈照样算到。
//! 只经 `Book::try_entries` 读：转写先记估值、再补差额，同一次请求的两行要并起来才是真花的，自己逐行加会算错。
//! 引擎账本里 Tavily 那份不读：爬站、列网址的花费和其他联网工具一样已经记在 Pith 账中。
//! 账本文件本身不删、不改。

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// v0.3 起默认 $30；设置里存过的值不动
pub const DEFAULT_BUDGET_USD: f64 = 30.0;
pub const MIN_BUDGET_USD: f64 = 1.0;
pub const MAX_BUDGET_USD: f64 = 50.0;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Call {
    /// 本地时间 2026-11-10T16:20:31
    pub at: String,
    /// 现在记的：chat、compact、chat_web、intake、map_ai、pdf_mathpix、audio_transcribe（见下面的常量）；以前的：extract、plan（旧排版）、
    /// concept、concept_search（概念研究）、research_ 开头的几种（旧事实调查，第 16 期起不再记）
    pub purpose: String,
    /// 哪个接口：anthropic / openai_compatible / tavily。v0.2 写的行没有这一项，都是 anthropic
    #[serde(default = "anthropic")]
    pub provider: String,
    /// model 模型调用 / search 搜索
    #[serde(default = "model_kind")]
    pub kind: String,
    /// 搜索次数（Tavily 是点数）；模型调用里用了自带搜索的也记在这
    #[serde(default)]
    pub searches: u64,
    pub model: String,
    pub tokens: Tokens,
    pub cost_usd: f64,
    /// 中断或出错、拿不到接口的用量时按估计记（宁多勿少）
    #[serde(default)]
    pub estimated: bool,
    /// 模拟模型：不联网、不花钱，不计入预算
    #[serde(default)]
    pub mock: bool,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub request_id: Option<String>,
    /// 1.1.0 起对话里的调用记着是哪段对话（用量明细按对话看）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
}

fn anthropic() -> String {
    PROVIDER_ANTHROPIC.into()
}

fn model_kind() -> String {
    KIND_MODEL.into()
}

pub const PROVIDER_ANTHROPIC: &str = "anthropic";
pub const KIND_MODEL: &str = "model";
pub const KIND_SEARCH: &str = "search";

pub struct Ledger {
    path: PathBuf,
    /// 引擎的几本账（共用账本里 Pith 的那几行）
    engine: [EngineBook; 3],
    app: &'static str,
}

/// 引擎的一本账，和它的行记成 Pith 账本的样子时写什么
struct EngineBook {
    book: engine_core::spend::Book,
    purpose: &'static str,
    /// 用量页按接口归：百炼的转写和阿里云的对话算同一家
    provider: &'static str,
    model: &'static str,
    note: &'static str,
}

/// 引擎账本里 Mathpix 的行
pub const PURPOSE_PDF_MATHPIX: &str = "pdf_mathpix";
/// 引擎账本里云端转写的行（百炼、OpenAI）
pub const PURPOSE_TRANSCRIBE: &str = "audio_transcribe";
/// 联网搜索和付费取页后备记进 Pith 账本的用途
pub const PURPOSE_CHAT_WEB: &str = "chat_web";
/// 导图页的 AI 小窗（3.4.0 第 6 期）：模型和它的联网搜索都记这一项，用量页显示「导图」
pub const PURPOSE_MAP_AI: &str = "map_ai";

/// 在途的占额（1.3.5 审查）：正在路上的请求按最坏情况先占着的钱，同一个数据目录一份。
/// 几段对话同时在答时，各自拿「本月已花」查一次、谁也看不见别人正在花，月上限能被冲过好几倍。
/// App 和本机 MCP 是两个进程（3.4.0 第 8 期）：占额放在账本旁边的文件里（`usage-held.jsonl`），
/// 「读已花、读各进程在途、判断、占」都在 `usage.lock` 的排他文件锁里做。查和占的地方是 [`Ledger::reserve_as`]、[`Ledger::check`]
mod flight {
    use std::fs::{self, File, OpenOptions};
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use serde::{Deserialize, Serialize};

    /// 占着超过这么久的不认（进程还在、却没放的）：最长的一次请求（模型回答的正文最多等 3 小时，`gateway::http`）的两倍
    const STALE_SECS: i64 = 2 * 3 * 60 * 60;
    /// 拿锁最多等多久（锁里只读写几个小文件）；等不到付费调用先停
    const WAIT: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(5) };

    /// 占额文件的一行
    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    pub(super) struct Held {
        /// 哪个进程占的、这个进程里第几笔
        pub pid: u32,
        pub id: u64,
        pub usd: f64,
        /// 哪一类活（算 24 小时门槛用；只占月上限的没有）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub purpose: Option<String>,
        /// 占的时间（Unix 秒）
        pub at: i64,
        /// 写不进账本的一笔（3.4.1）：整行留在这里，别的进程算月上限、24 小时门槛也看得见，进程退出也不丢；
        /// 哪个进程拿到锁、账本能写了就补记上再删。不看进程在不在、不过期，放占额（[`release`]）也不碰它
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub call: Option<super::Call>,
    }

    /// 拿着锁的占额：丢掉就放锁
    pub(super) struct Flight {
        path: PathBuf,
        held: Vec<Held>,
        _lock: File,
        _local: MutexGuard<'static, ()>,
    }

    /// 同一个进程里几条线程先在这里排队，再去拿文件锁
    static LOCAL: Mutex<()> = Mutex::new(());
    /// 放的时候没拿到锁的（自己进程的编号）：下次拿到锁时补放
    static UNRELEASED: Mutex<Vec<(PathBuf, u64)>> = Mutex::new(Vec::new());

    pub(super) fn now() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
    }

    /// （锁文件, 占额文件）：在账本旁边
    pub(super) fn files(ledger: &Path) -> (PathBuf, PathBuf) {
        let dir = ledger.parent().unwrap_or(Path::new("."));
        (dir.join("usage.lock"), dir.join("usage-held.jsonl"))
    }

    /// 进程还在（没权限发信号的也算在）
    fn alive(pid: u32) -> bool {
        if pid == std::process::id() {
            return true;
        }
        // 前提：信号 0 只查进程在不在，不发信号
        let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
        r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }

    /// 拿锁、读占额：丢掉进程已经不在的、占得太久的、自己没放成的。拿不到锁、文件坏了报错（坏文件在锁里重建）
    pub(super) fn lock(ledger: &Path) -> Result<Flight, String> {
        let local = LOCAL.lock().unwrap_or_else(|e| e.into_inner());
        let (lock_path, path) = files(ledger);
        if let Some(dir) = lock_path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("无法创建 {}：{e}", dir.display()))?;
        }
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path).map_err(|e| format!("用量账本的锁打不开（{e}），付费调用先停"))?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) if start.elapsed() < WAIT => std::thread::sleep(Duration::from_millis(10)),
                Err(fs::TryLockError::WouldBlock) => return Err("用量账本正被别的进程占着，付费调用先停，稍后再试".into()),
                Err(fs::TryLockError::Error(e)) => return Err(format!("用量账本的锁拿不到（{e}），付费调用先停")),
            }
        }
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("用量账本的占额读不了（{e}），付费调用先停")),
        };
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let read: Vec<Held> = lines.iter().filter_map(|l| serde_json::from_str(l).ok()).collect();
        let broken = read.len() != lines.len();
        let mut f = Flight { path, held: read, _lock: file, _local: local };
        let before = f.held.len();
        let mut unreleased = UNRELEASED.lock().unwrap_or_else(|e| e.into_inner());
        let (me, cutoff) = (std::process::id(), now() - STALE_SECS);
        f.held.retain(|h| h.call.is_some() || (alive(h.pid) && h.at >= cutoff && !(h.pid == me && unreleased.iter().any(|(p, id)| p == &f.path && *id == h.id))));
        if broken || f.held.len() != before {
            f.save()?;
        }
        unreleased.retain(|(p, _)| p != &f.path);
        if broken {
            return Err("用量账本的占额记录坏了，已重建；这一次付费调用先停，再试一次".into());
        }
        Ok(f)
    }

    /// 放回自己进程的一笔；拿不到锁就记下，下次拿到锁时补放
    pub(super) fn release(ledger: &Path, id: u64) {
        let done = lock(ledger).and_then(|mut f| {
            let me = std::process::id();
            f.held.retain(|h| !(h.pid == me && h.id == id && h.call.is_none()));
            f.save()
        });
        if let Err(e) = done {
            eprintln!("用量的占额没放回（{e}），下次补放");
            UNRELEASED.lock().unwrap_or_else(|e| e.into_inner()).push((files(ledger).1, id));
        }
    }

    impl Flight {
        pub(super) fn contains(&self, id: u64) -> bool {
            self.held.iter().any(|h| h.pid == std::process::id() && h.id == id && h.call.is_none())
        }

        /// 自己占着的一笔从现在重新计时；不在了是 `false`
        pub(super) fn renew(&mut self, id: u64) -> Result<bool, String> {
            let Some(held) = self.held.iter_mut().find(|h| h.pid == std::process::id() && h.id == id && h.call.is_none()) else { return Ok(false) };
            held.at = now();
            self.save()?;
            Ok(true)
        }

        /// 留在这里、还没记上账本的（哪个进程留的都算）：（进程, 编号, 那一笔）
        pub(super) fn unrecorded(&self) -> Vec<(u32, u64, super::Call)> {
            self.held.iter().filter_map(|h| h.call.clone().map(|c| (h.pid, h.id, c))).collect()
        }

        /// 补记上账本的删掉
        pub(super) fn forget(&mut self, done: &[(u32, u64)]) -> Result<(), String> {
            self.held.retain(|h| !(h.call.is_some() && done.contains(&(h.pid, h.id))));
            self.save()
        }

        /// 各进程正占着的（`purpose` 给了只算那一类的）
        pub fn held(&self, purpose: Option<&str>) -> f64 {
            self.held.iter().filter(|h| purpose.is_none_or(|p| h.purpose.as_deref() == Some(p))).map(|h| h.usd).sum()
        }

        /// 占一笔（写进文件才算占上）
        pub fn push(&mut self, held: Held) -> Result<(), String> {
            self.held.push(held);
            self.save()
        }

        /// 整份写到旁边再换过去：中途断了也不留半行
        fn save(&self) -> Result<(), String> {
            let tmp = self.path.with_extension("jsonl.tmp");
            let write = || -> std::io::Result<()> {
                let mut out = File::create(&tmp)?;
                for h in &self.held {
                    let line = serde_json::to_string(h).map_err(std::io::Error::other)?;
                    out.write_all(line.as_bytes())?;
                    out.write_all(b"\n")?;
                }
                out.sync_all()?;
                fs::rename(&tmp, &self.path)
            };
            write().map_err(|e| {
                let _ = fs::remove_file(&tmp);
                format!("用量账本的占额写不进（{e}），付费调用先停")
            })
        }
    }
}

/// 写不进账本的那几笔（磁盘满、没权限）：先写进占额文件（`flight::Held::call`，各进程看得见、退出不丢），
/// 那里也写不进才留在进程里；下一次占额时补记。
/// 有没记上的，这本账上的付费调用先停（[`Ledger::reserve_as`]、[`Ledger::check`] 报错），回答照样留着
static UNRECORDED: std::sync::Mutex<Vec<(PathBuf, Call)>> = std::sync::Mutex::new(Vec::new());

/// 本进程里占额文件的编号（占的、没记上账的共用，不会撞）
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// 占着的一笔：请求结束（记完账）时丢掉就放回
pub struct Hold {
    path: PathBuf,
    id: u64,
}

impl Hold {
    pub(crate) fn is_live(&self) -> Result<bool, String> {
        Ok(flight::lock(&self.path)?.contains(self.id))
    }

    /// 还占着就从现在重新计时（站主看卡片用掉的时间不算进这一次请求）；已经过期的交回 `false`
    pub(crate) fn renew(&self) -> Result<bool, String> {
        flight::lock(&self.path)?.renew(self.id)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        flight::release(&self.path, self.id);
    }
}

/// 占上了：（占着的, 24 小时门槛用的数）；超了月上限：（已花, 别的请求占着的）
pub type Reserved = Result<(Hold, f64), (f64, f64)>;

/// 月上限的判断（各处只用这一个）：本月已花 + 别的请求正占着的 + 这一笔最坏情况，不超过上限才发
pub fn fits(spent: f64, held: f64, worst_usd: f64, budget: f64) -> bool {
    spent + held + worst_usd <= budget
}

/// 24 小时门槛往回看多久
const DAY_SECS: i64 = 86_400;

impl Ledger {
    /// 只查不占（报价预览，`PortMeter::check`）：超了交回（已花, 别的请求占着的）
    pub fn check(&self, month: &str, worst_usd: f64, budget: f64) -> Result<Result<(), (f64, f64)>, String> {
        let mut f = flight::lock(&self.path)?;
        self.flush(&mut f)?;
        let spent = self.month_total(month)?;
        let held = f.held(None);
        Ok(if fits(spent, held, worst_usd, budget) { Ok(()) } else { Err((spent, held)) })
    }

    /// 别的请求正占着多少
    #[cfg(test)]
    pub fn in_flight(&self) -> f64 {
        flight::lock(&self.path).unwrap().held(None)
    }

    /// 查上限并占住：本月已花 + 别的请求占着的 + 这一笔最坏情况，不超过 `budget` 才占；返回（已花, 占着的）给报错用。
    /// 查和占在同一把锁里（文件锁，App 和本机 MCP 两个进程也一样），几路并行时不会都以为还有余量
    pub fn reserve(&self, month: &str, worst_usd: f64, budget: f64) -> Result<Result<Hold, (f64, f64)>, String> {
        Ok(self.reserve_as(month, worst_usd, budget, None)?.map(|(hold, _)| hold))
    }

    /// 同 [`Ledger::reserve`]，再按这一类活（`purpose`）算 24 小时门槛用的数：最近 24 小时已花的，加上同一类别的请求正占着的
    /// （不算这一笔）。读和占在同一把锁里：几路并行时后来的看得见先来的，合起来越线的那一笔会被问到。交回（占着的, 那个数）
    pub fn reserve_as(&self, month: &str, worst_usd: f64, budget: f64, purpose: Option<&str>) -> Result<Reserved, String> {
        let mut f = flight::lock(&self.path)?;
        self.flush(&mut f)?;
        let spent = self.month_total(month)?;
        let held = f.held(None);
        if !fits(spent, held, worst_usd, budget) {
            return Ok(Err((spent, held)));
        }
        let day = match purpose {
            Some(p) => self.day_total(p)? + f.held(Some(p)),
            None => 0.0,
        };
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        f.push(flight::Held { pid: std::process::id(), id, usd: worst_usd, purpose: purpose.map(str::to_string), at: flight::now(), call: None })?;
        Ok(Ok((Hold { path: self.path.clone(), id }, day)))
    }

    /// 这一类活（`purpose`）最近 24 小时已花多少（`perms::Spend` 的门槛）
    pub fn day_total(&self, purpose: &str) -> Result<f64, String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let cutoff = crate::text::iso_from_unix(now - DAY_SECS, 0);
        Ok(self.all()?.iter().filter(|c| !c.mock && c.purpose == purpose && c.at >= cutoff).map(|c| c.cost_usd).sum())
    }

    /// 这本账上还没记上的钱：占额文件里留着的（各进程的）加上只留在本进程里的
    pub fn unrecorded(&self) -> f64 {
        let held: f64 = flight::lock(&self.path).map(|f| f.unrecorded().iter().map(|(_, _, c)| c.cost_usd).sum()).unwrap_or(0.0);
        held + self.unrecorded_here()
    }

    fn unrecorded_here(&self) -> f64 {
        UNRECORDED.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(p, _)| p == &self.path).map(|(_, c)| c.cost_usd).sum()
    }

    /// 补记（拿着占额的锁）：把留在进程里的、占额文件里留着的那几笔写进账本。还写不进就报错（付费调用先停）。
    /// 写进账本以后占额文件没删成：下次会再记一遍（宁多勿少）
    fn flush(&self, f: &mut flight::Flight) -> Result<(), String> {
        let mut left = UNRECORDED.lock().unwrap_or_else(|e| e.into_inner());
        let mut err = None;
        left.retain(|(p, c)| {
            if p != &self.path || err.is_some() {
                return true;
            }
            match self.write(c) {
                Ok(()) => false,
                Err(e) => {
                    err = Some(e);
                    true
                }
            }
        });
        let pending = f.unrecorded();
        let mut done = Vec::new();
        for (pid, id, call) in &pending {
            if err.is_some() {
                break;
            }
            match self.write(call) {
                Ok(()) => done.push((*pid, *id)),
                Err(e) => err = Some(e),
            }
        }
        if !done.is_empty() {
            f.forget(&done)?;
        }
        match err {
            None => Ok(()),
            Some(e) => {
                let here: f64 = left.iter().filter(|(p, _)| p == &self.path).map(|(_, c)| c.cost_usd).sum();
                let held: f64 = f.unrecorded().iter().map(|(_, _, c)| c.cost_usd).sum();
                Err(format!("用量账本写不进（{e}），有 ${:.3} 还没记上，付费调用先停", here + held))
            }
        }
    }

    pub fn new(data_dir: &Path) -> Self {
        // 引擎和服务的名字照 engine-pdf 的 `mathpix::Options::book`（pdf/tests.rs 核对两边一样）、engine-audio 的 `docs/toolkit.md`「账本」
        let books = crate::net::ledger(data_dir);
        Ledger {
            path: data_dir.join("agent").join("usage.jsonl"),
            engine: [
                EngineBook { book: books.book("pdf", "Mathpix"), purpose: PURPOSE_PDF_MATHPIX, provider: "mathpix", model: "v3/pdf", note: "engine-pdf" },
                EngineBook { book: books.book("audio", "bailian"), purpose: PURPOSE_TRANSCRIBE, provider: "aliyun", model: "百炼转写", note: "engine-audio" },
                EngineBook { book: books.book("audio", "openai"), purpose: PURPOSE_TRANSCRIBE, provider: "openai", model: "OpenAI 转写", note: "engine-audio" },
            ],
            app: crate::pdf::app_name(),
        }
    }

    /// 引擎账本里这个 App 的行
    fn engine_calls(&self) -> Result<Vec<Call>, String> {
        let mut calls = Vec::new();
        for b in &self.engine {
            let entries = b.book.try_entries(std::time::UNIX_EPOCH)
                .map_err(|e| format!("无法读引擎的用量账本（{}）：{e}", b.provider))?;
            calls.extend(entries.into_iter().filter(|e| e.app == self.app).map(|e| Call {
                    at: crate::text::iso_from_unix(e.at as i64, 0),
                    purpose: b.purpose.into(),
                    provider: b.provider.into(),
                    kind: "convert".into(),
                    searches: e.units.max(0.0).round() as u64,
                    model: b.model.into(),
                    tokens: Tokens::default(),
                    cost_usd: e.usd,
                    estimated: e.estimated,
                    mock: false,
                    note: Some(b.note.into()),
                    request_id: None,
                    conversation: None,
                }));
        }
        Ok(calls)
    }

    /// 记一笔。写不进账本（磁盘满、没权限）不丢：这一笔先写进占额文件（各进程算上限时看得见、退出也不丢），
    /// 那里也写不进才留在进程里；照样算花过（[`Ledger::unrecorded`]），这本账上之后的付费调用先停、等补记上
    /// （[`Ledger::reserve_as`]）；调用方的回答照样留着，交回 Ok
    pub fn append(&self, call: &Call) -> Result<(), String> {
        serde_json::to_string(call).map_err(|e| e.to_string())?;
        if self.unrecorded_here() == 0.0 && self.write(call).is_ok() {
            return Ok(());
        }
        let kept = flight::lock(&self.path).and_then(|mut f| {
            self.flush(&mut f)?;
            self.write(call)
        });
        let Err(e) = kept else { return Ok(()) };
        let held = flight::lock(&self.path).and_then(|mut f| {
            let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            f.push(flight::Held { pid: std::process::id(), id, usd: call.cost_usd, purpose: Some(call.purpose.clone()), at: flight::now(), call: Some(call.clone()) })
        });
        match held {
            Ok(()) => eprintln!("用量账本写不进（{e}）：{} 的 ${:.4} 先记在占额文件里，付费调用先停", call.purpose, call.cost_usd),
            Err(h) => {
                eprintln!("用量账本写不进（{e}；{h}）：{} 的 ${:.4} 先留在进程里，付费调用先停", call.purpose, call.cost_usd);
                UNRECORDED.lock().unwrap_or_else(|e| e.into_inner()).push((self.path.clone(), call.clone()));
            }
        }
        Ok(())
    }

    /// 一行一次写完；几段对话会同时记账，进程里再加一把锁，行不会交错
    fn write(&self, call: &Call) -> Result<(), String> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(test)]
        if FAIL_WRITES.with(|f| f.get()) {
            return Err("测试里假装写不进".into());
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("无法创建 {}：{e}", dir.display()))?;
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).map_err(|e| format!("无法写用量账本 {}：{e}", self.path.display()))?;
        let line = serde_json::to_string(call).map_err(|e| e.to_string())? + "\n";
        f.write_all(line.as_bytes()).map_err(|e| format!("无法写用量账本：{e}"))
    }

    /// 读不懂的行不丢：返回错误，预算检查据此拒绝调用（账本坏了不能当成没花过钱）
    pub fn all(&self) -> Result<Vec<Call>, String> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("无法读用量账本 {}：{e}", self.path.display())),
        };
        let mut calls: Vec<Call> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
            .map(|(i, l)| serde_json::from_str(l).map_err(|e| format!("用量账本第 {} 行读不懂（{}）：{e}", i + 1, self.path.display())))
            .collect::<Result<_, _>>()?;
        let engine = self.engine_calls()?;
        if !engine.is_empty() {
            calls.extend(engine);
            calls.sort_by(|a, b| a.at.cmp(&b.at));
        }
        Ok(calls)
    }

    /// 某个月（"2026-11"）真实调用的花费合计
    pub fn month_total(&self, month: &str) -> Result<f64, String> {
        Ok(self.all()?.iter().filter(|c| !c.mock && c.at.starts_with(month)).map(|c| c.cost_usd).sum())
    }

}

/// 发送前估计 token 数（不联网：用接口数 token 就得先把内容发出去）。
/// 系数由真实调用校准：汉字和全角标点每个约 1.3 个 token，其余字符约 2 个一个 token，取偏高的值。
pub fn estimate_tokens(text: &str) -> u64 {
    let (mut wide, mut narrow) = (0u64, 0u64);
    for c in text.chars() {
        if (c as u32) >= 0x2E80 {
            wide += 1;
        } else {
            narrow += 1;
        }
    }
    (wide as f64 * WIDE_TOKENS + narrow as f64 / NARROW_CHARS_PER_TOKEN).ceil() as u64
}

#[cfg(test)]
thread_local! {
    /// 测试用：这条线程上记账都写不进
    pub(crate) static FAIL_WRITES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub const WIDE_TOKENS: f64 = 1.3;
pub const NARROW_CHARS_PER_TOKEN: f64 = 2.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;

    fn call(at: &str, cost: f64, mock: bool) -> Call {
        Call { at: at.into(), purpose: "extract".into(), provider: PROVIDER_ANTHROPIC.into(), kind: KIND_MODEL.into(), searches: 0, model: "claude-opus-5-5".into(), tokens: Tokens::default(), cost_usd: cost, estimated: false, mock, note: None, request_id: None, conversation: None }
    }

    /// 月上限只有一处判断（`fits`）：只查的（`check`）和查了占住的（`reserve`）、确认框的估计结论一样，正在路上占着的都算进去
    #[test]
    fn every_budget_check_counts_spent_and_held_the_same_way() {
        let dir = temp_dir("agent-fits");
        let l = Ledger::new(&dir);
        l.append(&call("2026-11-02T00:00:00", 4.0, false)).unwrap();
        assert!(matches!(l.check("2026-11", 1.0, 5.0), Ok(Ok(()))), "正好到上限可以");
        assert!(matches!(l.check("2026-11", 1.5, 5.0), Ok(Err((s, h))) if s == 4.0 && h == 0.0));
        let hold = l.reserve("2026-11", 0.6, 5.0).unwrap().ok().unwrap();
        assert!(matches!(l.check("2026-11", 0.5, 5.0), Ok(Err((_, h))) if (h - 0.6).abs() < 1e-9), "别的请求占着的也算");
        assert!(l.reserve("2026-11", 0.5, 5.0).unwrap().is_err());
        drop(hold);
        assert!(matches!(l.check("2026-11", 0.5, 5.0), Ok(Ok(()))));
    }

    /// 24 小时门槛：同一类正在路上的也算进去（几路并行时后来的看得见先来的），别的类不算；放回以后不算
    #[test]
    fn the_day_threshold_counts_requests_of_the_same_kind_in_flight() {
        let dir = temp_dir("agent-day-held");
        let l = Ledger::new(&dir);
        let now = crate::text::now_iso();
        let month = &now[..7];
        l.append(&Call { purpose: PURPOSE_CHAT_WEB.into(), ..call(&now, 19.0, false) }).unwrap();
        let (a, day) = l.reserve_as(month, 0.6, 50.0, Some(PURPOSE_CHAT_WEB)).unwrap().ok().unwrap();
        assert!((day - 19.0).abs() < 1e-9, "{day}");
        let (_b, day) = l.reserve_as(month, 0.6, 50.0, Some(PURPOSE_CHAT_WEB)).unwrap().ok().unwrap();
        assert!((day - 19.6).abs() < 1e-9, "先来的那一笔正在路上，也算进门槛：{day}");
        let (_c, other) = l.reserve_as(month, 0.6, 50.0, Some("intake")).unwrap().ok().unwrap();
        assert_eq!(other, 0.0, "别的类不算");
        drop(a);
        let (_d, day) = l.reserve_as(month, 0.6, 50.0, Some(PURPOSE_CHAT_WEB)).unwrap().ok().unwrap();
        assert!((day - 19.6).abs() < 1e-9, "放回的不算，还在路上的（第二笔）算：{day}");
    }

    /// 记账写不进：回答不丢（Ok），这一笔留在进程里、照样算花过；之后的付费调用先停，能写了补记上再放行
    #[test]
    fn an_unwritable_ledger_keeps_the_call_and_stops_paid_calls() {
        let dir = temp_dir("agent-ledger-stuck");
        let l = Ledger::new(&dir);
        let now = crate::text::now_iso();
        FAIL_WRITES.with(|f| f.set(true));
        assert!(l.append(&call(&now, 0.25, false)).is_ok(), "回答留着");
        assert!((l.unrecorded() - 0.25).abs() < 1e-9);
        let e = l.reserve(&now[..7], 0.01, 30.0).err().expect("付费调用先停");
        assert!(e.contains("写不进") && e.contains("$0.250"), "{e}");
        assert!(l.check(&now[..7], 0.01, 30.0).is_err());
        FAIL_WRITES.with(|f| f.set(false));
        // 能写了：补记上，放行
        assert!(l.reserve(&now[..7], 0.01, 30.0).unwrap().is_ok());
        assert_eq!(l.unrecorded(), 0.0);
        assert!((l.month_total(&now[..7]).unwrap() - 0.25).abs() < 1e-9, "补记进了账本");
    }

    /// 没记上的那一笔写在占额文件里：别的进程（这里是另一条线程、另一本账）也看得见、也停；
    /// 留下它的进程退出了也不丢，别的进程账本能写了就补记上、从占额文件里删掉
    #[test]
    fn an_unrecorded_call_is_shared_through_the_held_file() {
        let dir = temp_dir("agent-ledger-stuck-shared");
        let now = crate::text::now_iso();
        let month = now[..7].to_string();
        let l = Ledger::new(&dir);
        FAIL_WRITES.with(|f| f.set(true));
        assert!(l.append(&Call { purpose: PURPOSE_CHAT_WEB.into(), ..call(&now, 0.25, false) }).is_ok());
        FAIL_WRITES.with(|f| f.set(false));
        assert_eq!(l.unrecorded_here(), 0.0, "不只留在进程里");
        let (_, path) = flight::files(&dir.join("agent/usage.jsonl"));
        // 留下它的进程已经退出
        let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        child.wait().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let mut held: flight::Held = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(held.call.as_ref().map(|c| c.cost_usd), Some(0.25));
        held.pid = child.id();
        std::fs::write(&path, serde_json::to_string(&held).unwrap() + "\n").unwrap();
        std::thread::scope(|s| {
            s.spawn(|| {
                let other = Ledger::new(&dir);
                // 账本还写不进：另一个进程也停，报的是这一笔
                FAIL_WRITES.with(|f| f.set(true));
                let e = other.check(&month, 0.01, 30.0).expect_err("另一个进程也停");
                assert!(e.contains("$0.250"), "{e}");
                assert!((other.unrecorded() - 0.25).abs() < 1e-9);
                // 能写了：另一个进程补记上，占额文件里删掉，月上限算进去
                FAIL_WRITES.with(|f| f.set(false));
                assert!(matches!(other.check(&month, 29.8, 30.0), Ok(Err((s, h))) if (s - 0.25).abs() < 1e-9 && h == 0.0));
                assert_eq!(other.unrecorded(), 0.0);
            });
        });
        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), "");
        let all = l.all().unwrap();
        assert_eq!(all.len(), 1, "只记一次");
        assert_eq!(all[0].purpose, PURPOSE_CHAT_WEB);
    }

    /// 占额文件里写一笔（模拟别的进程）
    fn held_by(dir: &Path, pid: u32, usd: f64, at: i64) {
        let (_, path) = flight::files(&dir.join("agent/usage.jsonl"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let line = serde_json::to_string(&flight::Held { pid, id: 1, usd, purpose: Some(PURPOSE_CHAT_WEB.into()), at, call: None }).unwrap();
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        writeln!(f, "{line}").unwrap();
    }

    /// App 和本机 MCP 两个进程合起来不超月上限：别的还活着的进程占着的也算进去，24 小时门槛也算同一类的
    #[test]
    fn holds_of_another_live_process_count() {
        let dir = temp_dir("agent-held-other");
        let month = &crate::text::now_iso()[..7];
        held_by(&dir, std::os::unix::process::parent_id(), 3.0, flight::now());
        let (app, mcp) = (Ledger::new(&dir), Ledger::new(&dir));
        assert!(matches!(app.check(month, 3.0, 5.0), Ok(Err((s, h))) if s == 0.0 && h == 3.0));
        assert!(app.reserve(month, 3.0, 5.0).unwrap().is_err());
        let (_a, day) = app.reserve_as(month, 1.0, 5.0, Some(PURPOSE_CHAT_WEB)).unwrap().ok().unwrap();
        assert_eq!(day, 3.0, "别的进程同一类在途的也算进门槛");
        assert!(mcp.reserve(month, 1.5, 5.0).unwrap().is_err(), "另一本账看得见这一笔");
        assert!((mcp.in_flight() - 4.0).abs() < 1e-9);
    }

    /// 进程已经不在的、占得太久的：拿锁时收回，文件里也删掉
    #[test]
    fn holds_of_dead_processes_and_stale_ones_are_reclaimed() {
        let dir = temp_dir("agent-held-dead");
        let month = &crate::text::now_iso()[..7];
        let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        child.wait().unwrap();
        held_by(&dir, child.id(), 4.0, flight::now());
        held_by(&dir, std::os::unix::process::parent_id(), 4.0, flight::now() - 7 * 3600);
        let l = Ledger::new(&dir);
        let hold = l.reserve(month, 4.0, 5.0).unwrap().expect("死进程、过期的占额收回了");
        let (_, path) = flight::files(&dir.join("agent/usage.jsonl"));
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 1, "只剩这一笔");
        drop(hold);
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 0, "放回就删");
    }

    /// 并行占：同一时刻几路都来，合起来不超
    #[test]
    fn concurrent_reserves_never_overshoot() {
        let dir = temp_dir("agent-held-race");
        let month = crate::text::now_iso()[..7].to_string();
        let gate = std::sync::Barrier::new(8);
        let won = std::thread::scope(|s| {
            let all: Vec<_> = (0..8)
                .map(|_| s.spawn(|| {
                    let l = Ledger::new(&dir);
                    gate.wait();
                    l.reserve(&month, 1.0, 5.0).unwrap().ok()
                }))
                .collect();
            all.into_iter().map(|t| t.join().unwrap()).collect::<Vec<_>>()
        });
        assert_eq!(won.iter().filter(|h| h.is_some()).count(), 5);
        assert!((Ledger::new(&dir).in_flight() - 5.0).abs() < 1e-9);
        drop(won);
        assert_eq!(Ledger::new(&dir).in_flight(), 0.0);
    }

    /// 拿不到锁（别的进程拿着）、占额文件坏了：付费调用报错停下；坏文件在锁里重建，放不回的下次补放
    #[test]
    fn a_held_lock_or_a_broken_file_stops_paid_calls() {
        let dir = temp_dir("agent-held-lock");
        let month = &crate::text::now_iso()[..7];
        let l = Ledger::new(&dir);
        let hold = l.reserve(month, 1.0, 5.0).unwrap().ok().unwrap();
        let (lock, path) = flight::files(&dir.join("agent/usage.jsonl"));
        let other = std::fs::OpenOptions::new().write(true).open(&lock).unwrap();
        other.lock().unwrap();
        let e = l.reserve(month, 1.0, 5.0).err().expect("拿不到锁就停");
        assert!(e.contains("占着"), "{e}");
        assert!(l.check(month, 1.0, 5.0).is_err());
        drop(hold);
        other.unlock().unwrap();
        assert_eq!(l.in_flight(), 0.0, "没放成的这次补放了");
        // 文件坏了：这一次停，重建时留下读得懂的
        held_by(&dir, std::os::unix::process::parent_id(), 2.0, flight::now());
        std::fs::write(&path, format!("{{oops\n{}", std::fs::read_to_string(&path).unwrap())).unwrap();
        let e = l.reserve(month, 1.0, 5.0).err().expect("坏了就停");
        assert!(e.contains("坏了"), "{e}");
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 1);
        assert!((l.in_flight() - 2.0).abs() < 1e-9);
        assert!(l.reserve(month, 3.0, 5.0).unwrap().is_ok());
    }

    #[test]
    fn a_failed_retry_of_releasing_a_hold_keeps_it_queued() {
        let dir = temp_dir("agent-held-release-retry");
        let month = &crate::text::now_iso()[..7];
        let ledger = Ledger::new(&dir);
        let hold = ledger.reserve(month, 1.0, 2.0).unwrap().ok().unwrap();
        let (_, path) = flight::files(&dir.join("agent/usage.jsonl"));
        let tmp = path.with_extension("jsonl.tmp");
        std::fs::create_dir(&tmp).unwrap();
        drop(hold);
        assert!(ledger.reserve(month, 1.0, 1.0).is_err(), "补放写盘仍失败");
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 1);
        std::fs::remove_dir(tmp).unwrap();
        assert!(ledger.reserve(month, 1.0, 1.0).unwrap().is_ok(), "恢复写盘后应补放");
        assert_eq!(ledger.in_flight(), 0.0);
    }

    #[test]
    fn ledger_sums_real_calls_of_the_month() {
        let dir = temp_dir("agent-ledger");
        let l = Ledger::new(&dir);
        assert_eq!(l.month_total("2026-11").unwrap(), 0.0);
        l.append(&call("2026-10-31T23:59:59", 5.0, false)).unwrap();
        l.append(&call("2026-11-01T00:00:01", 0.4, false)).unwrap();
        l.append(&call("2026-11-10T12:00:00", 0.3, false)).unwrap();
        l.append(&call("2026-11-10T12:05:00", 9.0, true)).unwrap();
        assert!((l.month_total("2026-11").unwrap() - 0.7).abs() < 1e-9);
        assert_eq!(l.all().unwrap().len(), 4);
        // 账本坏了：报错，不当成 0
        std::fs::write(dir.join("agent/usage.jsonl"), "{oops\n").unwrap();
        assert!(l.month_total("2026-11").unwrap_err().contains("读不懂"));
    }

    #[test]
    fn all_providers_share_one_ledger_and_one_monthly_total() {
        let dir = temp_dir("agent-ledger-providers");
        let l = Ledger::new(&dir);
        // v0.2 写的行没有 provider / kind：读成 anthropic 的模型调用
        std::fs::create_dir_all(dir.join("agent")).unwrap();
        std::fs::write(dir.join("agent/usage.jsonl"), "{\"at\":\"2026-11-10T12:00:00\",\"purpose\":\"extract\",\"model\":\"claude-opus-5-5\",\"tokens\":{\"input\":1000,\"output\":100},\"costUsd\":0.5}\n").unwrap();
        l.append(&Call { provider: "openai_compatible".into(), model: "deepseek-flash".into(), purpose: "research_extract".into(), ..call("2026-11-12T09:00:00", 0.02, false) }).unwrap();
        l.append(&Call { provider: "tavily".into(), kind: KIND_SEARCH.into(), searches: 2, model: "tavily".into(), purpose: "research_search".into(), ..call("2026-11-12T09:00:05", 0.016, false) }).unwrap();
        let all = l.all().unwrap();
        assert_eq!(all.iter().map(|c| (c.provider.as_str(), c.kind.as_str(), c.searches)).collect::<Vec<_>>(), [("anthropic", "model", 0), ("openai_compatible", "model", 0), ("tavily", "search", 2)]);
        // 月上限对所有接口合计
        assert!((l.month_total("2026-11").unwrap() - 0.536).abs() < 1e-9);
        assert_eq!(DEFAULT_BUDGET_USD, 30.0);
    }

    /// 引擎共用账本里 Tavily 那份不读（各 App 共用，Pith 3.4.0 起不用 Tavily）；文件留着不动
    #[test]
    fn the_shared_tavily_book_is_not_counted() {
        use engine_web::engine_core::call::Usage;
        use engine_web::engine_core::spend::Entry;
        let dir = temp_dir("agent-ledger-tavily");
        let usage = Usage { service: "tavily".into(), unit: "credit".into(), units: 2.0, usd: 0.016, estimated: false };
        let book = crate::net::ledger(&dir).book("web", "tavily");
        book.record(&Entry::of(crate::pdf::app_name(), &usage)).unwrap();
        book.record(&Entry::of("Pomelo", &usage)).unwrap();
        let l = Ledger::new(&dir);
        l.append(&call(&crate::text::now_iso(), 0.5, false)).unwrap();
        assert_eq!(l.all().unwrap().len(), 1);
        assert!((l.month_total(&crate::text::now_iso()[..7]).unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(book.entries(std::time::UNIX_EPOCH).len(), 2, "账本文件不改");
    }

    #[test]
    fn unreadable_engine_book_blocks_budget_check() {
        let dir = temp_dir("usage-unreadable-engine");
        let book = crate::net::ledger(&dir).book("audio", "openai");
        let ledger = Ledger::new(&dir);
        assert!(ledger.all().unwrap().is_empty());
        std::fs::create_dir_all(book.path().unwrap()).unwrap();
        assert!(ledger.all().unwrap_err().to_lowercase().contains("openai"));
    }

    /// 云端转写的两本账：只算 Pith 的行，同一次请求的估值和补的差额（负的）并成一笔；和 Mathpix、Pith 自己记的不重
    #[test]
    fn transcription_books_count_once_with_settled_amounts() {
        use engine_core::call::Usage;
        use engine_core::spend::Entry;
        let dir = temp_dir("agent-ledger-audio");
        let month = crate::text::now_iso()[..7].to_string();
        let usage = |service: &str, unit: &str, usd: f64, estimated: bool| Usage { service: service.into(), unit: unit.into(), units: 60.0, usd, estimated };
        let books = crate::net::ledger(&dir);
        let me = crate::pdf::app_name();
        let bailian = books.book("audio", "bailian");
        // 先记估值 0.30，结清时实际只花 0.10：账本里多一行 -0.20
        bailian.begin_request("aaaaaaaaaaaaaaaa", &Entry::of(me, &usage("bailian", "second", 0.30, true))).unwrap();
        let l = Ledger::new(&dir);
        assert!((l.month_total(&month).unwrap() - 0.30).abs() < 1e-9, "没结清的照估值算");
        bailian.finish_request("aaaaaaaaaaaaaaaa", Some(&Entry::of(me, &usage("bailian", "input-token", 0.10, false)))).unwrap();
        assert!(std::fs::read_to_string(bailian.path().unwrap()).unwrap().contains("-0."), "差额是负的一行");
        // 别的 App 的不算
        bailian.begin_request("bbbbbbbbbbbbbbbb", &Entry::of("Pomelo", &usage("bailian", "second", 5.0, true))).unwrap();
        books.book("audio", "openai").record(&Entry::of(me, &usage("openai", "second", 0.05, false))).unwrap();
        books.book("pdf", "Mathpix").record(&Entry::of(me, &usage("Mathpix", "page", 0.02, false))).unwrap();
        l.append(&call(&crate::text::now_iso(), 0.5, false)).unwrap();
        assert!((l.month_total(&month).unwrap() - 0.67).abs() < 1e-9, "{}", l.month_total(&month).unwrap());
        let all = l.all().unwrap();
        let mut rows: Vec<_> = all.iter().map(|c| (c.purpose.as_str(), c.provider.as_str(), (c.cost_usd * 100.0).round() as i64)).collect();
        rows.sort_unstable();
        assert_eq!(rows, [("audio_transcribe", "aliyun", 10), ("audio_transcribe", "openai", 5), ("extract", "anthropic", 50), ("pdf_mathpix", "mathpix", 2)]);
        // 月上限照这个数拦
        assert!(l.reserve(&month, 0.34, 1.0).unwrap().is_err());
        assert!(l.reserve(&month, 0.32, 1.0).unwrap().is_ok());
    }

    #[test]
    fn token_estimate_leans_high() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("页边距"), 4);
        assert_eq!(estimate_tokens("Times New Roman"), 8);
    }
}
