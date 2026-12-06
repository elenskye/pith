//! 沙箱（2.0.0 第 6 期，`decisions/0055`、`0056`）：项目里的命令在 macOS 的 `sandbox-exec` 里跑。
//! 源自 Peck 的 `harness/tools/bash.rs`（规则、环境）、`process.rs`（进程组），照 Pith 改写：同步的（没有 tokio），没有三档权限。
//!
//! 规则（Apple 的 SBPL，后面的规则优先）：默认全放开（读、联网、起进程），只管写，另外挡几样：
//! - **能写**：项目里能改的文件夹、这条命令的临时目录、Pith 给的 HOME（`$TMPDIR/pith-sandbox/<项目>/home`）、
//!   系统临时目录、`~/.cargo` 的下载缓存。装依赖用的缓存（npm、pip、conda 的 `~/.conda/pkgs`）在那个 HOME 里。
//! - **不能写**：Pith 的数据目录（这一个和 `~/Pith`、`~/Pith Dev`）、`~/Zotero`、别的项目的文件夹和它们的沙箱 HOME、项目里只读的文件夹、
//!   各个能改的文件夹根上的 `.git` 和命令开始时已经在的嵌套仓库的 `.git`（命令自己新 clone 出来的不挡）。
//!   [`Mode::Commit`] 例外：Pith 自己起的 `git add`、`git commit`（`risk::commit_plan`，不经 shell、不跑钩子）能写根上的 `.git`，
//!   `config`、`hooks`、`info` 照样不能。
//! - **不能读**：Pith 的数据目录（这一段对话落盘的输出除外）、`~/Zotero`、凭据（[`SECRETS`]：`~/.ssh`、`~/.aws`、`~/.config/gh`、
//!   shell 的历史、引擎的账本……），连不上 ssh-agent，钥匙串的三个服务也挡（站主 2026-12-03 定：挡掉凭据）。
//! - 硬链接绕不过去：Seatbelt 对 `link` 的源也按写来查，写不了的文件链不进项目（`shell` 的测试真跑过）。
//! - 不让开 App（`open -a`）、不让发 Apple Events、不让起 `launchctl`、`at`、`crontab`：这几条路跑起来的东西在沙箱外、也不在进程组里。
//!   Coding CLI（`claude`、`codex`、`gemini` 这些）也起不了（[`ESCAPES`]）。
//! - 推送：`GIT_ASKPASS`、`SSH_ASKPASS` 指到 `false`，`url.….pushInsteadOf` 把推送的地址都换成一个不存在的（远端地址里写着令牌的也推不了）。
//!   这只挡得住经 git 走的；命令自己读 `.git/config` 里的令牌再发请求挡不住（别把令牌写在远端地址里）。
//!
//! [`Mode::Outside`]（站主在卡上点了「允许」）：上面的「能写」放开到整个盘，别的照旧——数据目录、Zotero、`.git`、凭据、钥匙串都还挡着，
//! 另外几处「以后会在沙箱外被执行」的也不能写（[`GUARDED`]：`~/.local/bin/engine`、shell 的 rc、`~/Library/LaunchAgents`、`~/.gitconfig`、Pith.app）。
//!
//! 环境：站主登录 shell 的那份（conda、node、cargo 都在，App 打开时在后台读一次），去掉名字像密钥、令牌、密码的变量、
//! `SSH_AUTH_SOCK` 和 `PITH_` 开头的；`CI=1`、`PAGER=cat`、`NO_COLOR=1`，stdin 接空。跑完、超时、点停都结束整个进程组。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::roots::real;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 平常：只写项目能改的文件夹和临时目录
    Project,
    /// 只做提交的那一条（`risk::commit_plan`，Pith 自己一条条起 git）：另外能写 `.git`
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
    /// 出了沙箱也不能写的（[`GUARDED`]）
    pub guarded: Vec<PathBuf>,
    /// 不能读的凭据里按名字认的那几处（SBPL 正则）
    pub secret_patterns: Vec<String>,
    /// 各个项目的沙箱 HOME 放在哪（`$TMPDIR/pith-sandbox`）：里面只有自己的 HOME 和临时目录能写
    pub homes: Option<PathBuf>,
}

/// 凭据（相对家目录）：读、写都挡
pub const SECRETS: [&str; 35] = [
    ".ssh",
    ".git-credentials",
    ".config/git/credentials",
    ".config/gh",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".docker/config.json",
    ".aws",
    ".config/gcloud",
    ".kube",
    ".gnupg",
    ".claude",
    ".claude.json",
    ".codex",
    ".gemini",
    ".grok",
    ".cursor",
    ".config/github-copilot",
    ".config/opencode",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".zsh_history",
    ".zsh_sessions",
    ".bash_history",
    ".bash_sessions",
    ".local/share/fish/fish_history",
    ".python_history",
    ".node_repl_history",
    ".psql_history",
    ".mysql_history",
    ".sqlite_history",
    ".lesshst",
    "Library/Keychains",
    "Library/Cookies",
];

/// 出了沙箱也不能写的（相对家目录）：以后会在沙箱外被执行、被读进环境的
pub const GUARDED: [&str; 16] = [
    ".local/bin/engine",
    ".local/bin/pith",
    ".zshrc",
    ".zshenv",
    ".zprofile",
    ".zlogin",
    ".zlogout",
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".profile",
    ".config/fish",
    ".gitconfig",
    ".config/git",
    "Library/LaunchAgents",
    "Library/LaunchDaemons",
];

impl Fences {
    /// 照这个 Pith 的数据目录、家目录填好硬边界（项目的文件夹另填）。
    /// 开发、验收的跑法用 `PITH_API_KEY_FILE` 给密钥时，那个文件也读不到（不然命令能拿着明文密钥绕过月上限直接花钱）
    pub fn new(data: &Path, home: &Path, sandbox_home: PathBuf) -> Fences {
        let key_file = std::env::var_os(crate::agent::secret::KEY_FILE_ENV).filter(|v| !v.is_empty()).map(PathBuf::from);
        Self::with_key_file(data, home, sandbox_home, key_file.as_deref())
    }

    pub(super) fn with_key_file(data: &Path, home: &Path, sandbox_home: PathBuf, key_file: Option<&Path>) -> Fences {
        let sealed = std::iter::once(real(data)).chain(super::roots::off_limits(home).into_iter().map(|(_, p)| p));
        let mut out = Fences {
            home: sandbox_home,
            ..Default::default()
        };
        for s in sealed {
            if !out.sealed.contains(&s) {
                out.sealed.push(s);
            }
        }
        // 软链接的两头都挡（`~/.ssh` 指到别处时）
        for p in SECRETS.iter().map(|s| home.join(s)).chain(key_file.map(Path::to_path_buf)) {
            let r = real(&p);
            if r != p {
                out.secrets.push(r);
            }
            out.secrets.push(p);
        }
        // 引擎的账本（`~/Library/Application Support/engine-<引擎>/`）：按名字认，以后新出的引擎也算
        let support = home.join("Library/Application Support");
        if !support.to_string_lossy().contains('"') {
            out.secret_patterns.push(format!("^{}/engine-[^/]+", escape_regex(&real(&support).to_string_lossy())));
        }
        out.guarded = GUARDED.iter().map(|s| home.join(s)).collect();
        out.guarded.push(PathBuf::from("/Applications/Pith.app"));
        out.guarded.push(home.join("Applications/Pith.app"));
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

/// 这个文件夹里现在已经在的嵌套仓库（子模块、克隆来的）的 `.git`：它们的历史也不让改。
/// 命令自己新建出来的（`git clone`、`swift build` 的 checkouts）不在这里，放行
fn nested_git(dir: &Path) -> Vec<PathBuf> {
    super::undo::nested_repos(dir).into_iter().map(|rel| dir.join(rel).join(".git")).collect()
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
/// ssh-agent：系统的（launchd 给的套接字）和常见的几家（1Password 的 `agent.sock`、Secretive 的 `socket.ssh`、gpg-agent 的 `S.gpg-agent.ssh`）
pub const AGENTS: &str = "(deny network-outbound (remote unix-socket (path-regex #\"^/private/tmp/com\\.apple\\.launchd\\.[^/]+/Listeners$\" #\"agent\\.sock$\" #\"ssh-agent\" #\"socket\\.ssh$\" #\"S\\.gpg-agent\")))";
/// 在沙箱外起进程的几个程序：不让起（`brew services` 这类也跟着用不了）。
/// Coding CLI 也不让起（规则 4：Pith 不启动 Claude Code、Codex 这些）：按程序的名字认（`codex.js`、`codex-aarch64-apple-darwin` 这类也算），
/// 软链接解开以后的真身按装在哪认（Claude Code 自己装的 `~/.local/share/claude/versions/<版本>`、npm 的包、Homebrew 的 cask）；
/// 装在那几处的文件也读不到，`node <包>/cli.js` 这样绕着起也不行
pub const ESCAPES: &str = concat!(
    "(deny process-exec (literal \"/bin/launchctl\") (literal \"/usr/bin/at\") (literal \"/usr/bin/batch\") (literal \"/usr/bin/crontab\"))",
    "(deny process-exec (regex #\"/(claude|codex|gemini|grok|muse|aider|cursor-agent|copilot|opencode)([-.][^/]*)?$\"))",
    "(deny process-exec file-read* (regex #\"/\\.local/share/claude/\" #\"/node_modules/(@anthropic-ai/claude-code|@openai/codex|@google/gemini-cli|@github/copilot|@vibe-kit/grok-cli|opencode-ai)(/|$)\" #\"/Caskroom/(claude-code|codex|gemini-cli|opencode)(/|$)\"))",
);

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
    for pattern in f.secret_patterns.iter().filter(|x| !x.contains('"')) {
        p.push_str(&format!("(deny file-read* file-write* (regex #\"{pattern}\"))"));
    }
    let guarded: Vec<String> = f.guarded.iter().map(|d| format!("(subpath {})", sb(d))).collect();
    if !guarded.is_empty() {
        p.push_str(&format!("(deny file-write* {})", guarded.join(" ")));
    }
    // 别的项目的沙箱 HOME：整块不能写，只放开自己的 HOME（这条命令的临时目录在下面放开）
    if let Some(homes) = &f.homes {
        p.push_str(&format!("(deny file-write* (subpath {}))(allow file-write* (subpath {}))", sb(homes), sb(&f.home)));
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
    // `.git` 只读：每个能改的文件夹根上的（连 worktree、子模块指的那个），和现在已经在的嵌套仓库的
    let mut locked: Vec<String> = Vec::new();
    for d in &f.writable {
        locked.push(format!("(subpath {})", sb(&d.join(".git"))));
        locked.extend(nested_git(d).iter().map(|g| format!("(subpath {})", sb(g))));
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
    p.push_str(ESCAPES);
    p.push_str("(deny lsopen)(deny appleevent-send)");
    p
}

// ---------- 环境 ----------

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

/// 读不出来以后隔这么久再试（shell 卡住时不让每条命令都等 8 秒）
const ENV_RETRY: Duration = Duration::from_secs(60);

fn read_login_env() -> Option<Vec<(String, String)>> {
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
}

/// 站主登录 shell 的环境。读出来了记住；读不出来（超时、shell 出错）是 None：用 App 自己的，过一会儿再试，不记死
fn login_env() -> Option<Vec<(String, String)>> {
    type Cache = (Option<Vec<(String, String)>>, Option<Instant>);
    static ENV: Mutex<Cache> = Mutex::new((None, None));
    let mut e = ENV.lock().unwrap_or_else(|p| p.into_inner());
    if e.0.is_none() && e.1.is_none_or(|t| t.elapsed() >= ENV_RETRY) {
        e.0 = read_login_env();
        e.1 = Some(Instant::now());
    }
    e.0.clone()
}

/// App 打开时在后台先读一遍，第一条命令就不用等
pub fn warm() {
    std::thread::spawn(|| {
        let _ = login_env();
    });
}

/// 命令的环境：去掉名字像密钥的、值像密钥的（`postgres://user:pass@…`）
pub fn command_env() -> Vec<(String, String)> {
    let base: Vec<(String, String)> = login_env().unwrap_or_else(|| std::env::vars().collect());
    base.into_iter()
        .filter(|(k, v)| !super::secrets::name_is_secret(k) && !super::secrets::value_is_secret(v))
        .collect()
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
    /// 只有 stderr 的（最后 [`ERR_KEEP`] 字节）：认「被沙箱挡了」只看这里，`echo "Operation not permitted"` 不算
    pub errors: String,
    pub duration: Duration,
}

/// stderr 另留这么多（认沙箱的拒绝用）
pub const ERR_KEEP: usize = 64 * 1024;

/// 一行像是沙箱的拒绝
fn refusal(line: &str) -> bool {
    line.contains("Operation not permitted") || line.contains("Read-only file system")
}

impl Ran {
    /// 像是被沙箱拦了（写到不让写的地方）：失败了，而且 stderr 里有拒绝的话
    pub fn denied(&self) -> bool {
        cfg!(target_os = "macos")
            && self.exit_code != Some(0)
            && !self.timed_out
            && !self.cancelled
            && self.errors.lines().any(refusal)
    }

    /// 被挡的是写 `.git`
    pub fn denied_git(&self) -> bool {
        self.errors
            .lines()
            .any(|l| refusal(l) && (l.contains(".git/") || l.contains("/.git")))
    }
}

/// 结束进程组：先 TERM，给最多 2 秒收尾（dev server 关端口、删锁文件），还在就 KILL。`reap`：顺手收掉已经退出的那个子进程
fn kill_group(pgid: u32, reap: &mut dyn FnMut()) {
    let signal = |sig: &str| {
        Command::new("/bin/kill")
            .args([sig, "--", &format!("-{pgid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if !signal("-TERM") {
        return;
    }
    let until = Instant::now() + KILL_GRACE;
    loop {
        reap();
        if !signal("-0") {
            return;
        }
        if Instant::now() >= until {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    signal("-KILL");
}

const KILL_GRACE: Duration = Duration::from_secs(2);
/// 推送的地址都换成这个（不存在）：`url.<这个>.pushInsteadOf`
const NO_PUSH: &str = "/dev/null/pith-no-push/";

/// 起什么
#[derive(Debug, Clone, Copy)]
pub enum Program<'a> {
    /// 交给 `/bin/sh -c`
    Shell(&'a str),
    /// 直接起这个程序（不经 shell），`stdin` 喂给它（提交说明）
    Exec {
        argv: &'a [String],
        stdin: Option<&'a [u8]>,
    },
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
    launch(f, Program::Shell(command), cwd, mode, timeout, cancel, on)
}

/// 不经 shell 直接起一个程序（提交那一条：`risk::commit_plan` 拆出来的 `git add`、`git commit`）
pub fn exec(
    f: &Fences,
    argv: &[String],
    stdin: Option<&[u8]>,
    cwd: &Path,
    mode: Mode,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Ran, String> {
    launch(f, Program::Exec { argv, stdin }, cwd, mode, timeout, cancel, &mut |_| {})
}

/// 站主自己的全局 git 配置（有的话）
pub fn owner_git_config() -> Option<PathBuf> {
    let home = crate::project::home();
    [home.join(".gitconfig"), home.join(".config/git/config")]
        .into_iter()
        .find(|p| p.is_file())
}

fn launch(
    f: &Fences,
    program: Program,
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
    cmd.args(["-p", &profile(f, &temp, mode)]);
    match program {
        Program::Shell(command) => cmd.args(["/bin/sh", "-c", command]),
        Program::Exec { argv, .. } => cmd.args(argv),
    };
    // 推送的地址一律换成不存在的那个。环境里原有的 GIT_CONFIG_*（`command_env` 已经去掉了 KEY 那一半）不带进来
    let env: Vec<(String, String)> = env.into_iter().filter(|(k, _)| !k.starts_with("GIT_CONFIG_")).collect();
    let mut n: usize = 0;
    let mut git_env: Vec<(String, String)> = Vec::new();
    for prefix in ["https://", "http://", "ssh://", "git://", "git@"] {
        git_env.push((format!("GIT_CONFIG_KEY_{n}"), format!("url.{NO_PUSH}.pushInsteadOf")));
        git_env.push((format!("GIT_CONFIG_VALUE_{n}"), prefix.to_string()));
        n += 1;
    }
    git_env.push(("GIT_CONFIG_COUNT".into(), n.to_string()));
    cmd.current_dir(cwd)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .envs(git_env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .env("HOME", &home)
        .env("TMPDIR", &temp)
        .env("CI", "1")
        .env("PAGER", "cat")
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "/usr/bin/false")
        .env("SSH_ASKPASS", "/usr/bin/false")
        .env("NO_COLOR", "1")
        .env("TERM", "dumb")
        .env("COREPACK_ENABLE_AUTO_PIN", "0")
        .env("PITH_SANDBOX", "seatbelt")
        // Python 不在终端里会攒着输出不写：后台命令要边出边读（dev server 的地址）
        .env("PYTHONUNBUFFERED", "1")
        .stdin(if matches!(program, Program::Exec { stdin: Some(_), .. }) { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cargo) = &f.cargo {
        cmd.env("CARGO_HOME", cargo);
    }
    if real_home.join(".rustup").is_dir() {
        cmd.env("RUSTUP_HOME", real_home.join(".rustup"));
    }
    // git 认得出是谁提交（HOME 是 Pith 给的，读不到站主的 ~/.gitconfig）：指到站主自己的那份，沙箱里只能读。
    // 提交那一条（能写 .git）没有站主的就指到空的：不读命令能写的那个 HOME 里的 .gitconfig（里面能配 filter、fsmonitor 这类会被执行的）
    match owner_git_config() {
        Some(global) => {
            cmd.env("GIT_CONFIG_GLOBAL", global);
        }
        None if mode == Mode::Commit => {
            cmd.env("GIT_CONFIG_GLOBAL", "/dev/null");
        }
        None => {}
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
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&temp);
            return Err(format!("命令起不来：{e}"));
        }
    };
    let pgid = child.id();
    if let (Program::Exec { stdin: Some(bytes), .. }, Some(mut pipe)) = (program, child.stdin.take()) {
        let bytes = bytes.to_vec();
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = pipe.write_all(&bytes);
        });
    }
    // （是不是 stderr, 这一块）
    let (tx, rx) = mpsc::channel::<(bool, Vec<u8>)>();
    let pump = |mut r: Box<dyn Read + Send>, err: bool, tx: mpsc::Sender<(bool, Vec<u8>)>| {
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 16 * 1024];
            loop {
                match r.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send((err, buf[..n].to_vec())).is_err() {
                            break;
                        }
                    }
                }
            }
        });
    };
    if let Some(o) = child.stdout.take() {
        pump(Box::new(o), false, tx.clone());
    }
    if let Some(e) = child.stderr.take() {
        pump(Box::new(e), true, tx.clone());
    }
    drop(tx);
    let mut kept: Vec<u8> = Vec::new();
    let mut errs: Vec<u8> = Vec::new();
    let mut dropped = 0usize;
    let mut take = |(err, bytes): (bool, Vec<u8>), kept: &mut Vec<u8>| {
        on(&bytes);
        if err {
            errs.extend_from_slice(&bytes);
            if errs.len() > ERR_KEEP {
                errs.drain(..errs.len() - ERR_KEEP);
            }
        }
        let room = KEEP_BYTES.saturating_sub(kept.len());
        kept.extend_from_slice(&bytes[..bytes.len().min(room)]);
        dropped += bytes.len().saturating_sub(room);
    };
    let (mut timed_out, mut cancelled) = (false, false);
    let mut exit = loop {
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
    kill_group(pgid, &mut || {
        if exit.is_none() {
            exit = child.try_wait().ok().flatten();
        }
    });
    if exit.is_none() {
        let _ = child.kill();
        exit = child.wait().ok();
    }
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
        errors: String::from_utf8_lossy(&errs).into_owned(),
        duration: started.elapsed(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::secrets::name_is_secret;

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
            assert!(name_is_secret(k), "{k}");
        }
        for k in ["PATH", "HOME", "LANG", "NVM_DIR", "CONDA_PREFIX", "MANPATH"] {
            assert!(!name_is_secret(k), "{k}");
        }
        assert!(command_env().iter().all(|(k, _)| !name_is_secret(k)));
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
            guarded: vec![PathBuf::from("/u/.zshrc")],
            homes: Some(PathBuf::from("/t")),
            ..Default::default()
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
