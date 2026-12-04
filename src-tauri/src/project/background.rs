//! 后台命令（2.0.0 第 8 期，`decisions/0055`、`0058`）：源自 Peck 的 `harness/background.rs`，照 Pith 改成同步、一条命令一个线程。
//!
//! - **模型起的**（`bash_background` 的 `start`）：起了就回来，模型接着干活，回头 `read` 新输出、`stop`；这一回结束一起停。
//!   同一段对话同时最多 [`PER_ROUND`] 个。
//! - **留着的 dev server**（`keep: true`）：这一回结束不停，跨回合一直在，退出 Pith 才停（[`stop_all`]）；项目对话顶上一排小标记
//!   （端口、停），以后的回合 `list` 看得到、能读能停。一个项目最多 [`KEPT_PER_PROJECT`] 个。
//!
//! 沙箱、环境、进程组照 `bash_run`（`sandbox::run_with`）；不弹出沙箱的卡（这段对话「本次会话允许」过的照样出沙箱跑）。
//! 输出写进日志文件（这段对话落盘的输出那里；一行一行写，像密钥的先遮掉，最多 [`LOG_LIMIT`]），内存里留最近 [`RING`] 字节。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use super::read::Files;
use super::risk::{self, Kind};
use super::sandbox::{self, Fences, Mode};

/// 内存里每个后台命令留这么多输出
const RING: usize = 256 * 1024;
/// 日志文件最多写这么多（留着的 dev server 一直在出，不能把盘写满）
const LOG_LIMIT: usize = 64 * 1024 * 1024;
/// 没换行的输出攒到这么多就先写进日志（进度条这类一直不换行的）
const LINE_LIMIT: usize = 64 * 1024;
/// 一次读给模型的新输出最多这么多（多了留开头结尾，完整的在日志）
const READ_LIMIT: usize = 8 * 1024;
/// 模型起的最长跑这么久（这一回结束一起停，实际上碰不到）
const LONGEST: Duration = Duration::from_secs(12 * 3600);
/// 留着的不限时：退出 Pith 才停
const FOREVER: Duration = Duration::from_secs(365 * 24 * 3600);
/// 一段对话里同时在跑的、模型起的最多几个
pub const PER_ROUND: usize = 4;
/// 一个项目里同时留着的 dev server 最多几个
pub const KEPT_PER_PROJECT: usize = 4;
/// `read` 最多等几秒
pub const MAX_WAIT: u64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Running,
    Exited,
    Stopped,
}

/// 给界面的一行（项目对话顶上的小标记）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub id: String,
    pub name: String,
    pub command: String,
    pub keep: bool,
    pub status: Status,
    pub exit_code: Option<i32>,
    /// 输出里头一个本机地址
    pub url: Option<String>,
    pub port: Option<u16>,
    pub started_at: i64,
}

struct State {
    status: Status,
    exit_code: Option<i32>,
    ended_at: Option<i64>,
    url: Option<String>,
    /// 最近的输出（最多 RING）
    tail: String,
    /// 一共出了多少字节
    total: usize,
    /// 模型上次读到哪
    cursor: usize,
    /// 找地址用：还没找到地址的最后一小段输出（地址可能被拆在两段输出里）
    scan: String,
    /// 地址定了（后面跟着空白或别的结束符），不再找
    url_done: bool,
}

pub struct Bg {
    pub id: String,
    pub project: String,
    /// 起它的对话；留着的是 None（不跟回合停）
    pub owner: Option<String>,
    pub name: String,
    pub command: String,
    pub started_at: i64,
    pub log: PathBuf,
    state: Mutex<State>,
    cancel: Arc<AtomicBool>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn registry() -> &'static Mutex<Vec<Arc<Bg>>> {
    static R: OnceLock<Mutex<Vec<Arc<Bg>>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(Vec::new()))
}

type Notify = Box<dyn Fn(&str) + Send + Sync>;

/// 一个项目的后台命令变了（起、停、出了地址）：App 里发给界面（`lib.rs` 启动时设）
fn notifier() -> &'static OnceLock<Notify> {
    static N: OnceLock<Notify> = OnceLock::new();
    &N
}

pub fn on_change(f: impl Fn(&str) + Send + Sync + 'static) {
    let _ = notifier().set(Box::new(f));
}

fn changed(project: &str) {
    if let Some(f) = notifier().get() {
        f(project);
    }
}

/// 只留字符边界上的最后 `n` 个字节
fn tail_bytes(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut at = s.len() - n;
    while !s.is_char_boundary(at) {
        at += 1;
    }
    &s[at..]
}

fn head_bytes(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut at = n;
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    &s[..at]
}

/// 去掉颜色码（dev server 爱给地址上色）
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            if it.peek() == Some(&'[') {
                it.next();
                for d in it.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// 输出里头一个本机地址（localhost、127.0.0.1、0.0.0.0、[::1]、[::]，带端口）
pub fn local_url(text: &str) -> Option<String> {
    find_url(text).map(|(u, _)| u)
}

/// 同 [`local_url`]，另给「写完了没有」：地址一直到这段文字的结尾（后面可能还有半截）是 false
fn find_url(text: &str) -> Option<(String, bool)> {
    let plain = strip_ansi(text);
    let mut best: Option<(usize, String, bool)> = None;
    for host in ["http://localhost:", "http://127.0.0.1:", "http://0.0.0.0:", "http://[::1]:", "http://[::]:"] {
        let mut from = 0;
        while let Some(i) = plain[from..].find(host).map(|i| i + from) {
            from = i + host.len();
            if best.as_ref().is_some_and(|(at, ..)| *at <= i) {
                break;
            }
            let rest = &plain[i..];
            let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ',' | '>'));
            let url = rest[..end.unwrap_or(rest.len())]
                .trim_end_matches(['.', ';'])
                .replace("0.0.0.0", "localhost")
                .replace("[::]", "localhost");
            // 冒号后面要真是端口
            if port_of(&url).is_some() {
                best = Some((i, url, end.is_some()));
                break;
            }
        }
    }
    best.map(|(_, u, done)| (u, done))
}

/// 地址里的端口
pub fn port_of(url: &str) -> Option<u16> {
    let rest = url.split("://").nth(1)?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let port = authority.rsplit_once(':')?.1;
    port.bytes().all(|b| b.is_ascii_digit()).then(|| port.parse().ok())?
}

impl Bg {
    pub fn info(&self) -> Info {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Info {
            id: self.id.clone(),
            name: self.name.clone(),
            command: self.command.clone(),
            keep: self.owner.is_none(),
            status: s.status,
            exit_code: s.exit_code,
            port: s.url.as_deref().and_then(port_of),
            url: s.url.clone(),
            started_at: self.started_at,
        }
    }

    pub fn running(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).status == Status::Running
    }

    /// 来了一段输出；第一次出了本机地址时告诉界面
    fn push(&self, text: &str) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.total += text.len();
        s.tail.push_str(text);
        if s.tail.len() > RING {
            let keep = tail_bytes(&s.tail, RING).len();
            let cut = s.tail.len() - keep;
            s.tail.drain(..cut);
        }
        // 地址：一段输出可能只带来半截（`http://localhost:51` + `73/`），攒着最后一小段一起找；
        // 一直到结尾的先当它是（后面来了再改），后面跟着结束符才算定了
        let mut found = false;
        if !s.url_done {
            s.scan.push_str(text);
            match find_url(&s.scan) {
                Some((url, done)) => {
                    found = s.url.as_deref() != Some(url.as_str());
                    s.url = Some(url);
                    s.url_done = done || s.scan.len() > 4096;
                }
                None => {
                    let keep = tail_bytes(&s.scan, 64).len();
                    let cut = s.scan.len() - keep;
                    s.scan.drain(..cut);
                }
            }
            if s.url_done {
                s.scan = String::new();
            }
        }
        drop(s);
        if found {
            changed(&self.project);
        }
    }

    /// 给模型读：上次读到以后的新输出，多了留开头结尾。读完往后挪
    pub fn read_new(&self) -> String {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let fresh_bytes = s.total - s.cursor;
        let fresh = tail_bytes(&s.tail, fresh_bytes).to_string();
        let lost = fresh_bytes.saturating_sub(fresh.len());
        s.cursor = s.total;
        drop(s);
        let mut out = String::new();
        if lost > 0 {
            out.push_str(&format!("[前面还有 {} KB 没留在内存里，完整的在 {}]\n", lost / 1024 + 1, self.log.display()));
        }
        if fresh.len() > READ_LIMIT {
            out.push_str(&format!(
                "{}\n…（中间省略，完整的在 {}）…\n{}",
                head_bytes(&fresh, 2 * 1024),
                self.log.display(),
                tail_bytes(&fresh, 6 * 1024)
            ));
        } else {
            out.push_str(&fresh);
        }
        super::spill::redact(&out)
    }

    pub fn status_line(&self) -> String {
        let i = self.info();
        let ended = self.state.lock().unwrap_or_else(|e| e.into_inner()).ended_at;
        let secs = (ended.unwrap_or_else(now_ms) - i.started_at).max(0) / 1000;
        let kept = if i.keep { "留着的 dev server " } else { "" };
        let url = i.url.as_deref().map(|u| format!("，地址 {u}")).unwrap_or_default();
        match i.status {
            Status::Running => format!("{kept}「{}」在跑（{secs} 秒，id {}{url}）", i.name, i.id),
            Status::Exited => format!(
                "{kept}「{}」结束了，退出码 {}（跑了 {secs} 秒，id {}）",
                i.name,
                i.exit_code.map(|c| c.to_string()).unwrap_or_else(|| "未知".into()),
                i.id
            ),
            Status::Stopped => format!("{kept}「{}」停了（跑了 {secs} 秒，id {}）", i.name, i.id),
        }
    }

    pub fn stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// 等新输出或者结束，最多 `wait`；`cancel`（这一回点了停）也不等了
    fn wait_change(&self, wait: Duration, cancel: &AtomicBool) {
        let start = Instant::now();
        let total = || self.state.lock().unwrap_or_else(|e| e.into_inner()).total;
        let seen = total();
        while start.elapsed() < wait && self.running() && !cancel.load(Ordering::SeqCst) {
            if total() != seen {
                // 有新的了：再等一小会儿，把同一批的收齐
                std::thread::sleep(Duration::from_millis(150));
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// 起一个要的东西
pub struct Start<'a> {
    pub fences: &'a Fences,
    pub project: &'a str,
    pub conversation: &'a str,
    pub command: &'a str,
    pub cwd: PathBuf,
    pub name: String,
    pub keep: bool,
    /// 这段对话「本次会话允许」出沙箱过
    pub outside: bool,
    /// 日志放哪（这段对话落盘的输出那里，`read_file` 读得到）
    pub log_dir: PathBuf,
}

fn table() -> std::sync::MutexGuard<'static, Vec<Arc<Bg>>> {
    registry().lock().unwrap_or_else(|e| e.into_inner())
}

/// 一段一段来的输出怎么落：内存里的照字符边界接（一个字被拆在两段里不变成问号）；日志一行一行写，像密钥的先遮掉，到上限就不写了
struct Sink {
    bg: Arc<Bg>,
    file: Option<std::fs::File>,
    written: usize,
    /// 还没凑成一个字的几个字节
    carry: Vec<u8>,
    /// 还没换行的一段（等凑成整行再遮、再写）
    line: String,
}

impl Sink {
    fn open(bg: Arc<Bg>) -> Sink {
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&bg.log).ok();
        Sink { bg, file, written: 0, carry: Vec::new(), line: String::new() }
    }

    fn feed(&mut self, bytes: &[u8]) {
        self.carry.extend_from_slice(bytes);
        let buf = std::mem::take(&mut self.carry);
        let mut text = String::new();
        let mut rest: &[u8] = &buf;
        loop {
            match std::str::from_utf8(rest) {
                Ok(t) => {
                    text.push_str(t);
                    break;
                }
                Err(e) => {
                    let (good, bad) = rest.split_at(e.valid_up_to());
                    text.push_str(&String::from_utf8_lossy(good));
                    match e.error_len() {
                        // 真坏的字节：换成问号接着走
                        Some(n) => {
                            text.push('\u{fffd}');
                            rest = &bad[n..];
                        }
                        // 半个字：留到下一段
                        None => {
                            self.carry = bad.to_vec();
                            break;
                        }
                    }
                }
            }
        }
        self.take(&text);
    }

    fn take(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.bg.push(text);
        self.line.push_str(text);
        let whole = match self.line.rfind('\n') {
            Some(i) => i + 1,
            None if self.line.len() > LINE_LIMIT => self.line.len(),
            None => return,
        };
        let ready: String = self.line.drain(..whole).collect();
        self.log(&ready);
    }

    fn log(&mut self, text: &str) {
        let Some(f) = self.file.as_mut() else { return };
        let safe = super::spill::redact(text);
        if self.written + safe.len() > LOG_LIMIT {
            let _ = f.write_all(format!("\n[日志到 {} MB 了，后面的不写了]\n", LOG_LIMIT / 1024 / 1024).as_bytes());
            self.file = None;
            return;
        }
        self.written += safe.len();
        let _ = f.write_all(safe.as_bytes());
    }

    /// 结束了：剩下的半个字、没换行的最后一段也写进去
    fn finish(&mut self) {
        let left = std::mem::take(&mut self.carry);
        if !left.is_empty() {
            self.take(&String::from_utf8_lossy(&left));
        }
        let last = std::mem::take(&mut self.line);
        self.log(&last);
    }
}

pub fn start(spec: Start) -> Result<Arc<Bg>, String> {
    let short = crate::common::new_uid()?.chars().filter(char::is_ascii_alphanumeric).take(8).collect::<String>();
    let id = if spec.keep { format!("srv-{short}") } else { format!("bg-{short}") };
    std::fs::create_dir_all(&spec.log_dir).map_err(|e| format!("建不了日志的文件夹：{e}"))?;
    let log = spec.log_dir.join(format!("{id}.log"));
    let cancel = Arc::new(AtomicBool::new(false));
    let bg = Arc::new(Bg {
        id,
        project: spec.project.to_string(),
        owner: (!spec.keep).then(|| spec.conversation.to_string()),
        name: spec.name,
        command: spec.command.to_string(),
        started_at: now_ms(),
        log,
        state: Mutex::new(State { status: Status::Running, exit_code: None, ended_at: None, url: None, tail: String::new(), total: 0, cursor: 0, scan: String::new(), url_done: false }),
        cancel: cancel.clone(),
    });
    {
        // 数和登记在同一把锁里：一批里同时起几个也不会超过上限
        let mut r = table();
        let count = |f: &dyn Fn(&Bg) -> bool| r.iter().filter(|b| b.running() && f(b)).count();
        if spec.keep {
            if count(&|b| b.owner.is_none() && b.project == spec.project) >= KEPT_PER_PROJECT {
                return Err(format!("这个项目已经留着 {KEPT_PER_PROJECT} 个 dev server 了：先 stop 一个（list 看 id）。"));
            }
        } else if count(&|b| b.owner.as_deref() == Some(spec.conversation)) >= PER_ROUND {
            return Err(format!("这一回已经有 {PER_ROUND} 个后台命令在跑了：先 stop 一个。"));
        }
        r.push(bg.clone());
    }
    let fences = spec.fences.clone();
    let cwd = spec.cwd;
    let mode = if spec.outside { Mode::Outside } else { Mode::Project };
    let timeout = if spec.keep { FOREVER } else { LONGEST };
    let b = bg.clone();
    std::thread::spawn(move || {
        let mut sink = Sink::open(b.clone());
        let result = sandbox::run_with(&fences, &b.command, &cwd, mode, timeout, &cancel, &mut |bytes: &[u8]| sink.feed(bytes));
        sink.finish();
        {
            let mut s = b.state.lock().unwrap_or_else(|e| e.into_inner());
            s.ended_at = Some(now_ms());
            match result {
                Ok(r) if r.cancelled => s.status = Status::Stopped,
                Ok(r) => {
                    s.status = Status::Exited;
                    s.exit_code = r.exit_code;
                }
                Err(e) => {
                    s.status = Status::Exited;
                    let note = format!("\n[{e}]");
                    s.total += note.len();
                    s.tail.push_str(&note);
                }
            }
        }
        changed(&b.project);
    });
    changed(&bg.project);
    Ok(bg)
}

pub fn get(id: &str) -> Option<Arc<Bg>> {
    table().iter().find(|b| b.id == id).cloned()
}

/// 一个项目的后台命令：在跑的在前、新的在前；结束了的只留最近 20 个
pub fn list(project: &str) -> Vec<Arc<Bg>> {
    let mut r = table();
    let mut mine: Vec<Arc<Bg>> = r.iter().filter(|b| b.project == project).cloned().collect();
    mine.sort_by_key(|b| (!b.running(), -b.started_at));
    let old: Vec<String> = mine.iter().filter(|b| !b.running()).skip(20).map(|b| b.id.clone()).collect();
    r.retain(|b| !old.contains(&b.id));
    mine.retain(|b| !old.contains(&b.id));
    mine
}

/// 停一个，等它真停了（最多 3 秒）
pub fn stop_and_wait(b: &Bg) {
    b.stop();
    let start = Instant::now();
    while b.running() && start.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn stop_these(all: &[Arc<Bg>], wait: Duration) {
    for b in all {
        b.stop();
    }
    let start = Instant::now();
    while all.iter().any(|b| b.running()) && start.elapsed() < wait {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 这一回结束：这段对话起的都停掉（留着的不动），等它们真停（最多 3 秒）：
/// 回来以后才拍这一回「之后」的快照，还在写文件的进程不能留到快照后面
pub fn stop_owned(conversation: &str) {
    let mine: Vec<Arc<Bg>> = table().iter().filter(|b| b.owner.as_deref() == Some(conversation) && b.running()).cloned().collect();
    stop_these(&mine, Duration::from_secs(3));
}

/// 项目移除了：它的都停（连留着的），不等
pub fn stop_project(project: &str) {
    let all: Vec<Arc<Bg>> = table().iter().filter(|b| b.project == project && b.running()).cloned().collect();
    stop_these(&all, Duration::ZERO);
}

/// 退出 Pith：全停，等它们结束（最多 3 秒）
pub fn stop_all() {
    let all: Vec<Arc<Bg>> = table().iter().filter(|b| b.running()).cloned().collect();
    stop_these(&all, Duration::from_secs(3));
}

/// `bash_background` 要的
pub struct Ctx<'a> {
    pub files: &'a Files,
    pub fences: &'a Fences,
    pub project: &'a str,
    pub conversation: &'a str,
    pub outside: bool,
    pub log_dir: PathBuf,
    pub cancel: &'a AtomicBool,
    /// 真要跑之前（拍「之前」的快照）
    pub before_change: &'a dyn Fn(),
}

fn mine(c: &Ctx, input: &Value) -> Result<Arc<Bg>, String> {
    let id = input.get("id").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if id.is_empty() {
        return Err("要写 id（list 看得到）。".into());
    }
    get(id).filter(|b| seen_by(b, c.project, c.conversation)).ok_or_else(|| format!("这个项目里没有 id 是 {id} 的后台命令（list 看看）。"))
}

/// 这段对话读得到、停得了的：这个项目里留着的，加它自己这一回起的。
/// 别的对话这一回起的不算（读了会把人家的新输出读走，停了是停人家的）
fn seen_by(b: &Bg, project: &str, conversation: &str) -> bool {
    b.project == project && b.owner.as_deref().is_none_or(|o| o == conversation)
}

/// 后台命令的工具：start / read / stop / list
pub fn call(c: &Ctx, input: &Value) -> Result<String, String> {
    let action = input.get("action").and_then(Value::as_str).unwrap_or("start");
    match action {
        "start" => {
            let command = input.get("command").and_then(Value::as_str).map(str::trim).unwrap_or("");
            if command.is_empty() {
                return Err("command 是空的。".into());
            }
            let cwd = super::shell::cwd_of(c.files, input)?;
            let roots: Vec<PathBuf> = c.files.folders.iter().map(|(p, _)| p.clone()).collect();
            let main = c.files.root.clone();
            let ignored = move |p: &Path| super::undo::ignored(&main, p);
            let risks = risk::assess(command, &risk::Scope { cwd: &cwd, folders: &roots, ignored: &ignored });
            if let Some(r) = risks.iter().find(|r| matches!(r.kind, Kind::History | Kind::Wipe)) {
                return Err(format!("`{}` 不能放在后台跑（推送、改历史、删掉撤销不回来的）。要删的用 bash_run，Pith 会先问站主。", r.segment));
            }
            let keep = input.get("keep").and_then(Value::as_bool).unwrap_or(false);
            let name = input
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(40).collect())
                .unwrap_or_else(|| super::spill::head(command, 40).to_string());
            (c.before_change)();
            let b = start(Start {
                fences: c.fences,
                project: c.project,
                conversation: c.conversation,
                command,
                cwd,
                name,
                keep,
                outside: c.outside,
                log_dir: c.log_dir.clone(),
            })?;
            // 等一会儿开头的输出（dev server 的地址），最多 3 秒
            b.wait_change(Duration::from_secs(3), c.cancel);
            let first = b.read_new();
            let how = if keep {
                "留着：这一回结束不停，退出 Pith 才停；站主在项目对话顶上看得到、能停。"
            } else {
                "这一回结束时一起停。"
            };
            Ok(format!(
                "{}\n{how}要看新输出用 action=read，停用 action=stop（id {}）。完整输出在 {}。\n{}",
                b.status_line(),
                b.id,
                b.log.display(),
                if first.trim().is_empty() { "（还没有输出）".to_string() } else { format!("到现在的输出：\n{first}") }
            ))
        }
        "read" => {
            let b = mine(c, input)?;
            let wait = input.get("wait_sec").and_then(Value::as_u64).unwrap_or(0).min(MAX_WAIT);
            b.wait_change(Duration::from_secs(wait), c.cancel);
            let fresh = b.read_new();
            Ok(format!("{}\n{}", b.status_line(), if fresh.trim().is_empty() { "（没有新输出）".to_string() } else { fresh }))
        }
        "stop" => {
            let b = mine(c, input)?;
            stop_and_wait(&b);
            Ok(b.status_line())
        }
        "list" => {
            let all: Vec<Arc<Bg>> = list(c.project).into_iter().filter(|b| seen_by(b, c.project, c.conversation)).collect();
            if all.is_empty() {
                return Ok("这个项目里没有后台命令。".into());
            }
            Ok(all.iter().map(|b| format!("- {}：`{}`", b.status_line(), super::spill::head(&b.command, 200))).collect::<Vec<_>>().join("\n"))
        }
        other => Err(format!("action 只有 start、read、stop、list，没有 {other}。")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_local_address_and_its_port() {
        let u = local_url("\u{1b}[32m  ➜  Local:   http://localhost:5173/\u{1b}[0m\n").unwrap();
        assert_eq!(u, "http://localhost:5173/");
        assert_eq!(port_of(&u), Some(5173));
        assert_eq!(local_url("Serving HTTP on 0.0.0.0 port 8000 (http://0.0.0.0:8000/) ...").as_deref(), Some("http://localhost:8000/"));
        assert!(local_url("see https://example.com:443/").is_none());
        assert_eq!(strip_ansi("\u{1b}[1ma\u{1b}[0mb"), "ab");
        // 冒号后面不是端口的不算；前面有个不算的，后面真的照样找到
        assert!(local_url("http://localhost:abc/").is_none());
        assert_eq!(local_url("http://localhost:x http://127.0.0.1:3000").as_deref(), Some("http://127.0.0.1:3000"));
        assert_eq!(port_of("http://localhost:80a/"), None);
    }

    fn bg(owner: Option<&str>, log: PathBuf) -> Arc<Bg> {
        Arc::new(Bg {
            id: "bg-test".into(),
            project: "proj".into(),
            owner: owner.map(str::to_string),
            name: "t".into(),
            command: "true".into(),
            started_at: 0,
            log,
            state: Mutex::new(State { status: Status::Running, exit_code: None, ended_at: None, url: None, tail: String::new(), total: 0, cursor: 0, scan: String::new(), url_done: false }),
            cancel: Arc::new(AtomicBool::new(false)),
        })
    }

    #[test]
    fn output_split_mid_character_and_mid_address_comes_out_whole() {
        let dir = crate::db::tests::temp_dir("bg-sink");
        let b = bg(None, dir.join("a.log"));
        let mut sink = Sink::open(b.clone());
        // 「好」三个字节拆在两段里；地址拆在两段里
        let text = "你好 http://localhost:5173/ ok\n".as_bytes();
        let cut_char = "你".len() + 1;
        let cut_url = text.iter().position(|&c| c == b'5').unwrap() + 2;
        sink.feed(&text[..cut_char]);
        sink.feed(&text[cut_char..cut_url]);
        assert_eq!(b.info().url.as_deref(), Some("http://localhost:51"), "到结尾的先当它是");
        sink.feed(&text[cut_url..]);
        assert_eq!(b.info().url.as_deref(), Some("http://localhost:5173/"), "后面来了就改过来");
        assert_eq!(b.info().port, Some(5173));
        // 定了以后不再换
        sink.feed(b"http://localhost:9999/ later\n");
        assert_eq!(b.info().port, Some(5173));
        // 真坏的字节换成问号，不卡住后面的
        sink.feed(&[0xff, b'x', b'\n']);
        sink.finish();
        let read = b.read_new();
        assert!(read.starts_with("你好 http://localhost:5173/ ok\n"), "{read}");
        assert!(read.contains("\u{fffd}x"));
        assert!(std::fs::read_to_string(dir.join("a.log")).unwrap().starts_with("你好 http://localhost:5173/ ok\n"));
    }

    #[test]
    fn the_log_file_hides_secrets_even_when_a_line_arrives_in_pieces() {
        let dir = crate::db::tests::temp_dir("bg-log");
        let b = bg(None, dir.join("a.log"));
        let mut sink = Sink::open(b.clone());
        let secret = format!("sk-{}", "a1B2c3D4".repeat(5));
        let line = format!("API_KEY={secret}\nplain line\nlast without newline");
        let (one, two) = line.as_bytes().split_at(20);
        sink.feed(one);
        sink.feed(two);
        sink.finish();
        let log = std::fs::read_to_string(dir.join("a.log")).unwrap();
        assert!(!log.contains(&secret), "日志里不留密钥：{log}");
        assert!(log.contains("plain line\n") && log.ends_with("last without newline"));
        assert!(!b.read_new().contains(&secret), "给模型的也遮");
        // 到上限：写一句就不写了
        let mut full = Sink::open(bg(None, dir.join("b.log")));
        full.written = LOG_LIMIT - 4;
        full.feed(b"0123456789\n");
        full.feed(b"more\n");
        full.finish();
        let log = std::fs::read_to_string(dir.join("b.log")).unwrap();
        assert!(log.contains("后面的不写了") && !log.contains("0123456789") && !log.contains("more"));
    }

    #[test]
    fn a_round_only_sees_kept_servers_and_its_own_commands() {
        let kept = bg(None, PathBuf::from("/nowhere/k.log"));
        let own = bg(Some("conv-a"), PathBuf::from("/nowhere/o.log"));
        assert!(seen_by(&kept, "proj", "conv-b"), "留着的谁都看得到");
        assert!(seen_by(&own, "proj", "conv-a"));
        assert!(!seen_by(&own, "proj", "conv-b"), "别的对话这一回起的不算");
        assert!(!seen_by(&kept, "other", "conv-a"), "别的项目的不算");
    }
}
