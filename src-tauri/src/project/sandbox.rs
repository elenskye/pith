//! 沙箱（2.0.0 第 6 期，`decisions/0055`、`0056`）：项目里的命令在 macOS 的 `sandbox-exec` 里跑。
//! 源自 Peck 的 `harness/tools/bash.rs`（规则、环境）、`process.rs`（进程组），照 Pith 改写：同步的（没有 tokio），没有三档权限。
//!
//! 规则（Apple 的 SBPL，后面的规则优先）：默认全放开（读、联网、起进程），只管写，另外挡几样：
//! - **能写**：项目里能改的文件夹、这条命令的临时目录、Pith 给的 HOME（`$TMPDIR/pith-sandbox/<项目>/home`）、
//!   系统临时目录、`~/.cargo` 的下载缓存。装依赖用的缓存（npm、pip、conda 的 `~/.conda/pkgs`）在那个 HOME 里。
//! - **不能写**：Pith 的数据目录（这一个和 `~/Pith`、`~/Pith Dev`）、`~/Zotero`、别的项目的文件夹、项目里只读的文件夹、
//!   各个能改的文件夹里的 `.git`（[`Mode::Commit`] 那一条除外：只做 `git add`、`git commit` 的能写 `.git`，`config`、`hooks`、`info` 不能）。
//! - **不能读**：Pith 的数据目录（这一段对话落盘的输出除外）、`~/Zotero`、推送用的凭据（`~/.ssh`、`~/.git-credentials`、
//!   `~/.config/gh`、`~/.netrc`……），连不上 ssh-agent，钥匙串的三个服务也挡（站主 2026-12-03 定：挡掉凭据）。
//! - 不让开 App（`open -a`）、不让发 Apple Events：那两条路跑起来的东西在沙箱外、也不在进程组里。
//!
//! [`Mode::Outside`]（站主在卡上点了「允许」）：上面的「能写」放开到整个盘，别的照旧——数据目录、Zotero、`.git`、凭据、钥匙串都还挡着。
//!
//! 环境：站主登录 shell 的那份（conda、node、cargo 都在，App 打开时在后台读一次），去掉名字像密钥、令牌、密码的变量、
//! `SSH_AUTH_SOCK` 和 `PITH_` 开头的；`CI=1`、`PAGER=cat`、`NO_COLOR=1`，stdin 接空。跑完、超时、点停都结束整个进程组。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 平常：只写项目能改的文件夹和临时目录
    Project,
    /// 只做提交的那一条（`risk::plain_commit`）：另外能写 `.git`
    Commit,
    /// 站主批了「出沙箱跑」：哪里都能写，硬边界照旧
    Outside,
}

/// 沙箱要知道的地方（都是真身）
#[derive(Debug, Clone, Default)]
pub struct Fences {
    /// 项目里能改的文件夹（第一个是主文件夹）
    pub writable: Vec<PathBuf>,
    /// 项目里只读的文件夹
    pub read_only: Vec<PathBuf>,
    /// 不能写也不能读的：数据目录、`~/Pith`、`~/Pith Dev`、`~/Zotero`
    pub sealed: Vec<PathBuf>,
    /// 不能写的：别的项目的文件夹
    pub others: Vec<PathBuf>,
    /// 不能读的凭据（文件或文件夹）
    pub secrets: Vec<PathBuf>,
    /// 封起来的地方里照样能读的：这段对话落盘的输出
    pub readable: Vec<PathBuf>,
    /// 命令的 HOME（Pith 给的，按项目一份）
    pub home: PathBuf,
    /// 站主自己的 `~/.cargo`（有的话）：只放开下载缓存
    pub cargo: Option<PathBuf>,
}

/// 推送用的凭据（相对家目录）
pub const SECRETS: [&str; 8] = [
    ".ssh",
    ".git-credentials",
    ".config/git/credentials",
    ".config/gh",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".docker/config.json",
];

fn real(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

impl Fences {
    /// 照这个 Pith 的数据目录、家目录填好硬边界（项目的文件夹另填）
    pub fn new(data: &Path, home: &Path, sandbox_home: PathBuf) -> Fences {
        let sealed = [
            real(data),
            real(&home.join("Pith")),
            real(&home.join("Pith Dev")),
            real(&home.join("Zotero")),
        ];
        let mut out = Fences {
            home: sandbox_home,
            ..Default::default()
        };
        for s in sealed {
            if !out.sealed.contains(&s) {
                out.sealed.push(s);
            }
        }
        out.secrets = SECRETS.iter().map(|s| home.join(s)).collect();
        out.cargo = Some(home.join(".cargo"))
            .filter(|c| c.is_dir())
            .map(|c| real(&c));
        out
    }
}

fn sb(path: &Path) -> String {
    serde_json::Value::String(path.to_string_lossy().into_owned()).to_string()
}

fn escape_regex(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "\\.^$|?*+()[]{}".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// 这个文件夹下面任何一层的 `.git`：SBPL 的正则。路径里有引号就不写这条
fn nested_git(dir: &Path) -> Option<String> {
    let s = dir.to_string_lossy();
    (!s.contains('"')).then(|| format!("(regex #\"^{}/(.+/)?\\.git(/|$)\")", escape_regex(&s)))
}

/// 这个文件夹的 git 目录：`.git` 是文件夹就是它；是文件（worktree）就是它指的那个，加上共用的那个
fn git_dirs(dir: &Path) -> Vec<PathBuf> {
    let dot = dir.join(".git");
    if dot.is_dir() {
        return dot.canonicalize().into_iter().collect();
    }
    let Some(gitdir) = std::fs::read_to_string(&dot)
        .ok()
        .and_then(|t| t.trim().strip_prefix("gitdir:").map(|g| dir.join(g.trim())))
    else {
        return vec![];
    };
    let common = std::fs::read_to_string(gitdir.join("commondir"))
        .ok()
        .map(|c| gitdir.join(c.trim()));
    [Some(gitdir), common]
        .into_iter()
        .flatten()
        .filter_map(|d| d.canonicalize().ok())
        .collect()
}

/// 钥匙串的三个服务：命令碰不到钥匙串（不挡的话起 Chrome 这类程序系统会连弹「Keychain Not Found」）
pub const KEYCHAIN: &str = "(deny mach-lookup (global-name \"com.apple.SecurityServer\") (global-name \"com.apple.securityd\") (global-name \"com.apple.securityd.xpc\"))";
/// ssh-agent：系统的（launchd 给的套接字）和常见的几家（1Password、Secretive 的 `agent.sock`）
pub const AGENTS: &str = "(deny network-outbound (remote unix-socket (path-regex #\"^/private/tmp/com\\.apple\\.launchd\\.[^/]+/Listeners$\" #\"agent\\.sock$\" #\"ssh-agent\")))";

/// 沙箱规则。`temp` 是这条命令的临时目录
pub fn profile(f: &Fences, temp: &Path, mode: Mode) -> String {
    let mut p = String::from("(version 1)(allow default)");
    if mode == Mode::Outside {
        p.push_str("(allow file-write*)");
    } else {
        p.push_str("(deny file-write*)");
        let mut w = vec![
            format!("(subpath {})", sb(temp)),
            "(subpath \"/dev\")".into(),
            format!("(subpath {})", sb(&f.home)),
            "(subpath \"/private/tmp\")".into(),
            "(subpath \"/private/var/folders\")".into(),
        ];
        w.extend(f.writable.iter().map(|d| format!("(subpath {})", sb(d))));
        p.push_str(&format!("(allow file-write* {})", w.join(" ")));
        if let Some(cargo) = f
            .cargo
            .as_ref()
            .filter(|c| !c.to_string_lossy().contains('"'))
        {
            p.push_str(&format!("(allow file-write* (subpath {}) (subpath {}) (regex #\"^{}/\\.(package-cache|package-cache-mutate|global-cache)\"))", sb(&cargo.join("registry")), sb(&cargo.join("git")), escape_regex(&cargo.to_string_lossy())));
        }
    }
    // 硬边界：封起来的地方不能写也不能读，别的项目不能写，凭据不能读
    let sealed: Vec<String> = f
        .sealed
        .iter()
        .map(|d| format!("(subpath {})", sb(d)))
        .collect();
    if !sealed.is_empty() {
        p.push_str(&format!(
            "(deny file-write* {0})(deny file-read* {0})",
            sealed.join(" ")
        ));
    }
    let others: Vec<String> = f
        .others
        .iter()
        .map(|d| format!("(subpath {})", sb(d)))
        .collect();
    if !others.is_empty() {
        p.push_str(&format!("(deny file-write* {})", others.join(" ")));
    }
    let secrets: Vec<String> = f
        .secrets
        .iter()
        .map(|d| format!("(subpath {})", sb(d)))
        .collect();
    if !secrets.is_empty() {
        p.push_str(&format!(
            "(deny file-read* file-write* {})",
            secrets.join(" ")
        ));
    }
    // 项目在数据目录下面时（开发版的 `~/Pith Dev/Studio/`）：项目的文件夹和这段对话落盘的输出照样能读、能改的照样能写
    let mut reopen: Vec<String> = f
        .writable
        .iter()
        .chain(&f.read_only)
        .chain(&f.readable)
        .map(|d| format!("(subpath {})", sb(d)))
        .collect();
    reopen.push(format!("(subpath {})", sb(temp)));
    p.push_str(&format!("(allow file-read* {})", reopen.join(" ")));
    // 只读的文件夹不能写（它们在临时目录这类本来能写的地方时也挡住）；再放开能改的（「工」划的几块在只读的主文件夹里面）
    let read_only: Vec<String> = f.read_only.iter().map(|d| format!("(subpath {})", sb(d))).collect();
    if !read_only.is_empty() {
        p.push_str(&format!("(deny file-write* {})", read_only.join(" ")));
    }
    let writable: Vec<String> = f
        .writable
        .iter()
        .map(|d| format!("(subpath {})", sb(d)))
        .chain([format!("(subpath {})", sb(temp))])
        .collect();
    p.push_str(&format!("(allow file-write* {})", writable.join(" ")));
    // `.git` 只读
    let mut locked: Vec<String> = Vec::new();
    for d in &f.writable {
        locked.push(format!("(subpath {})", sb(&d.join(".git"))));
        locked.extend(nested_git(d));
        for g in git_dirs(d) {
            locked.push(format!("(subpath {})", sb(&g)));
        }
    }
    if !locked.is_empty() {
        p.push_str(&format!("(deny file-write* {})", locked.join(" ")));
    }
    if mode == Mode::Commit {
        for dir in f.writable.iter().flat_map(|d| git_dirs(d)) {
            p.push_str(&format!("(allow file-write* (subpath {}))", sb(&dir)));
            p.push_str(&format!(
                "(deny file-write* (literal {}) (literal {}) (subpath {}) (subpath {}))",
                sb(&dir.join("config")),
                sb(&dir.join("config.worktree")),
                sb(&dir.join("hooks")),
                sb(&dir.join("info"))
            ));
        }
    }
    p.push_str(KEYCHAIN);
    p.push_str(AGENTS);
    p.push_str("(deny lsopen)(deny appleevent-send)");
    p
}

// ---------- 环境 ----------

/// 名字像 Key、令牌、密码的变量不带进命令；`SSH_AUTH_SOCK` 也去掉
pub fn looks_secret(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    if n == "SSH_AUTH_SOCK" || n == "SSH_AGENT_PID" || n.starts_with("PITH_") {
        return true;
    }
    [
        "KEY",
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "CREDENTIAL",
        "_AUTH",
        "AUTH_",
        "COOKIE",
        "SESSION",
        "PRIVATE",
        "DATABASE_URL",
    ]
    .iter()
    .any(|w| n.contains(w))
        || ["_PASS", "_PAT", "_DSN", "_PWD"]
            .iter()
            .any(|w| n.ends_with(w))
}

const ENV_MARK: &str = "__PITH_ENV_7c1e__";
const ENV_WAIT: Duration = Duration::from_secs(8);
const ENV_SKIP: [&str; 5] = ["PWD", "OLDPWD", "SHLVL", "_", "TERM"];

fn parse_env(raw: &[u8]) -> Option<Vec<(String, String)>> {
    let mark = ENV_MARK.as_bytes();
    let find = |hay: &[u8]| hay.windows(mark.len()).position(|w| w == mark);
    let start = find(raw)? + mark.len();
    let end = start + find(&raw[start..])?;
    let vars: Vec<(String, String)> = raw[start..end]
        .split(|b| *b == 0)
        .filter_map(|entry| {
            let (k, v) = std::str::from_utf8(entry).ok()?.split_once('=')?;
            (!k.is_empty()
                && !ENV_SKIP.contains(&k)
                && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .then(|| (k.to_string(), v.to_string()))
        })
        .collect();
    vars.iter().any(|(k, _)| k == "PATH").then_some(vars)
}

/// 站主登录 shell 的环境（读一次）。读不出来是 None：用 App 自己的
fn login_env() -> &'static Option<Vec<(String, String)>> {
    static ENV: OnceLock<Option<Vec<(String, String)>>> = OnceLock::new();
    ENV.get_or_init(|| {
        if cfg!(test) {
            return None;
        }
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| Path::new(s).is_file())
            .unwrap_or_else(|| "/bin/zsh".into());
        let script = format!("printf %s {ENV_MARK}; /usr/bin/env -0; printf %s {ENV_MARK}");
        let mut child = Command::new(shell)
            .args(["-l", "-i", "-c", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut stdout = child.stdout.take()?;
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut raw = Vec::new();
            let _ = stdout.read_to_end(&mut raw);
            let _ = tx.send(raw);
        });
        let raw = rx.recv_timeout(ENV_WAIT).ok();
        if raw.is_none() {
            let _ = child.kill();
        }
        let _ = child.wait();
        parse_env(&raw?)
    })
}

/// App 打开时在后台先读一遍，第一条命令就不用等
pub fn warm() {
    std::thread::spawn(|| {
        let _ = login_env();
    });
}

/// 命令的环境：去掉像密钥的
pub fn command_env() -> Vec<(String, String)> {
    let base: Vec<(String, String)> = login_env()
        .clone()
        .unwrap_or_else(|| std::env::vars().collect());
    base.into_iter().filter(|(k, _)| !looks_secret(k)).collect()
}

// ---------- 跑 ----------

/// 内存里最多收这么多输出（再多的只数字节）
pub const KEEP_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Ran {
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub cancelled: bool,
    /// stdout 和 stderr 按到达顺序合在一起
    pub output: String,
    pub duration: Duration,
}

impl Ran {
    /// 像是被沙箱拦了（写到不让写的地方）
    pub fn denied(&self) -> bool {
        cfg!(target_os = "macos")
            && self.exit_code != Some(0)
            && !self.timed_out
            && !self.cancelled
            && (self.output.contains("Operation not permitted")
                || self.output.contains("Read-only file system"))
    }

    /// 被挡的是写 `.git`
    pub fn denied_git(&self) -> bool {
        self.output.lines().any(|l| {
            (l.contains("Operation not permitted") || l.contains("Read-only file system"))
                && (l.contains(".git/") || l.contains("/.git"))
        })
    }
}

fn kill_group(pgid: u32) {
    for sig in ["-TERM", "-KILL"] {
        let _ = Command::new("/bin/kill")
            .args([sig, "--", &format!("-{pgid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// 跑一条命令。`cwd` 已经查过在项目里；超时、`cancel` 变 true 都结束整个进程组
pub fn run(
    f: &Fences,
    command: &str,
    cwd: &Path,
    mode: Mode,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Ran, String> {
    run_with(f, command, cwd, mode, timeout, cancel, &mut |_| {})
}

/// 同 [`run`]，输出边到边交给 `on`（后台命令用，2.0.0 第 8 期）
pub fn run_with(
    f: &Fences,
    command: &str,
    cwd: &Path,
    mode: Mode,
    timeout: Duration,
    cancel: &AtomicBool,
    on: &mut dyn FnMut(&[u8]),
) -> Result<Ran, String> {
    // 没有沙箱就不跑：别的系统交回不支持，不在沙箱外悄悄跑
    if !cfg!(target_os = "macos") {
        return Err("这台机器上没有沙箱（只支持 macOS），不能跑命令。".into());
    }
    if !cwd.is_dir() {
        return Err("工作目录不是文件夹。".into());
    }
    std::fs::create_dir_all(&f.home).map_err(|e| format!("建不了命令的 HOME：{e}"))?;
    let home = real(&f.home);
    let temp = home
        .parent()
        .unwrap_or(&home)
        .join(format!("tmp-{}", crate::common::new_uid()?));
    std::fs::create_dir_all(&temp).map_err(|e| e.to_string())?;
    let temp = real(&temp);
    let env = command_env();
    let real_home = crate::project::home();
    let mut cmd = Command::new("/usr/bin/sandbox-exec");
    cmd.args(["-p", &profile(f, &temp, mode), "/bin/sh", "-c", command]);
    cmd.current_dir(cwd)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .env("HOME", &home)
        .env("TMPDIR", &temp)
        .env("CI", "1")
        .env("PAGER", "cat")
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("NO_COLOR", "1")
        .env("TERM", "dumb")
        .env("COREPACK_ENABLE_AUTO_PIN", "0")
        .env("PITH_SANDBOX", "seatbelt")
        // Python 不在终端里会攒着输出不写：后台命令要边出边读（dev server 的地址）
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cargo) = &f.cargo {
        cmd.env("CARGO_HOME", cargo);
    }
    if real_home.join(".rustup").is_dir() {
        cmd.env("RUSTUP_HOME", real_home.join(".rustup"));
    }
    // git 认得出是谁提交（HOME 是 Pith 给的，读不到站主的 ~/.gitconfig）：指到站主自己的那份，沙箱里只能读
    if let Some(global) = [
        real_home.join(".gitconfig"),
        real_home.join(".config/git/config"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    {
        cmd.env("GIT_CONFIG_GLOBAL", global);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    if cancel.load(Ordering::SeqCst) {
        let _ = std::fs::remove_dir_all(&temp);
        return Err("已停止，命令没起。".into());
    }
    let started = Instant::now();
    let mut child = cmd.spawn().map_err(|e| format!("命令起不来：{e}"))?;
    let pgid = child.id();
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let pump = |mut r: Box<dyn Read + Send>, tx: mpsc::Sender<Vec<u8>>| {
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 16 * 1024];
            loop {
                match r.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
        })
    };
    let mut pumps = Vec::new();
    if let Some(o) = child.stdout.take() {
        pumps.push(pump(Box::new(o), tx.clone()));
    }
    if let Some(e) = child.stderr.take() {
        pumps.push(pump(Box::new(e), tx.clone()));
    }
    drop(tx);
    let mut kept: Vec<u8> = Vec::new();
    let mut dropped = 0usize;
    let mut take = |bytes: Vec<u8>, kept: &mut Vec<u8>| {
        on(&bytes);
        let room = KEEP_BYTES.saturating_sub(kept.len());
        kept.extend_from_slice(&bytes[..bytes.len().min(room)]);
        dropped += bytes.len().saturating_sub(room);
    };
    let (mut timed_out, mut cancelled) = (false, false);
    let exit = loop {
        while let Ok(b) = rx.try_recv() {
            take(b, &mut kept);
        }
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {}
            Err(_) => break None,
        }
        if cancel.load(Ordering::SeqCst) {
            cancelled = true;
            break None;
        }
        if started.elapsed() >= timeout {
            timed_out = true;
            break None;
        }
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(b) => take(b, &mut kept),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                std::thread::sleep(Duration::from_millis(10))
            }
        }
    };
    // 命令退出了也一样：后台起的子进程不留；剩下的输出再收一小会儿
    kill_group(pgid);
    let _ = child.kill();
    let exit = exit.or_else(|| child.wait().ok());
    let grace = Instant::now();
    while grace.elapsed() < Duration::from_millis(500) {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(b) => take(b, &mut kept),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) => {}
        }
    }
    let _ = std::fs::remove_dir_all(&temp);
    let mut output = String::from_utf8_lossy(&kept).into_owned();
    if dropped > 0 {
        output.push_str(&format!("\n[还有 {} KB 输出太多，没收下]", dropped / 1024));
    }
    Ok(Ran {
        exit_code: if timed_out || cancelled {
            None
        } else {
            exit.and_then(|s| s.code())
        },
        timed_out,
        cancelled,
        output,
        duration: started.elapsed(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_and_pith_variables_stay_out_of_the_environment() {
        for k in [
            "OPENAI_API_KEY",
            "GITHUB_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "DB_PASSWORD",
            "NPM_AUTH_TOKEN",
            "SMTP_PASS",
            "GH_PAT",
            "SENTRY_DSN",
            "DATABASE_URL",
            "MYSQL_PWD",
            "SSH_AUTH_SOCK",
            "PITH_DATA_DIR",
            "PITH_REAL_MODEL",
        ] {
            assert!(looks_secret(k), "{k}");
        }
        for k in ["PATH", "HOME", "LANG", "NVM_DIR", "CONDA_PREFIX", "MANPATH"] {
            assert!(!looks_secret(k), "{k}");
        }
        assert!(command_env().iter().all(|(k, _)| !looks_secret(k)));
    }

    #[test]
    fn the_profile_fences_data_zotero_other_projects_and_git() {
        let f = Fences {
            writable: vec![PathBuf::from("/u/proj")],
            read_only: vec![PathBuf::from("/u/ref")],
            sealed: vec![PathBuf::from("/u/Pith Dev"), PathBuf::from("/u/Zotero")],
            others: vec![PathBuf::from("/u/other")],
            secrets: vec![PathBuf::from("/u/.ssh")],
            readable: vec![PathBuf::from("/u/Pith Dev/runs/c1")],
            home: PathBuf::from("/t/home"),
            cargo: None,
        };
        let p = profile(&f, Path::new("/t/tmp-1"), Mode::Project);
        assert!(p.contains("(allow default)") && !p.contains("deny network*"));
        let last_deny = &p[p.rfind("(deny file-write*").unwrap()..];
        assert!(last_deny.contains("/u/proj/.git"));
        // 只读的先挡，能改的后放开（「工」划的几块在只读的主文件夹里面）
        let ro = p.find("(deny file-write* (subpath \"/u/ref\"))").unwrap();
        assert!(p[ro..].contains("(allow file-write* (subpath \"/u/proj\")"));
        assert!(p.contains("(deny file-write* (subpath \"/u/Pith Dev\") (subpath \"/u/Zotero\"))(deny file-read* (subpath \"/u/Pith Dev\")"));
        assert!(p.contains("(deny file-write* (subpath \"/u/other\"))"));
        assert!(p.contains("(deny file-read* file-write* (subpath \"/u/.ssh\"))"));
        assert!(p.contains(KEYCHAIN) && p.contains("Listeners"));
        let out = profile(&f, Path::new("/t/tmp-1"), Mode::Outside);
        assert!(
            out.contains("(allow file-write*)")
                && out.contains("/u/Zotero")
                && out.contains("/u/proj/.git")
                && out.contains(KEYCHAIN)
        );
    }
}
