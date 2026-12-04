//! 高危命令（2.0.0 第 6 期，`decisions/0055`、`0056`）。源自 Peck 的 `harness/risk.rs`，照 Pith 改写：只留两类。
//!
//! - **改 Git 历史、推送、在沙箱外起进程**（`push`、`rebase`、`reset --hard`、`commit --amend`、强制的 `checkout`、`launchctl`……）：
//!   直接拒，告诉模型由站主来做。
//! - **删了救不回来的**：删整个项目（主文件夹、挂的文件夹）、删 `.git`、`git clean -x`、删快照里没有的（被忽略的）文件、
//!   看不出要删哪些的（目标里有变量、命令替换，经 `xargs`）；出了沙箱（`assess_with` 的 `outside`）删项目外面的也算。
//!   一张 ASK 卡「允许 / 不要」。构建、缓存目录（`node_modules`、`target`、`.venv`……）能重新生成，不问。
//!
//! **这是黑名单，挡的是常见写法，不是保证**：变量拼出来的命令、函数、脚本文件、`python -c`、管道喂给 shell 的都看不出。
//! 真正的边界是沙箱（`sandbox`）：项目的 `.git` 只读、凭据读不到、推送的地址被换掉。
//!
//! 提交是另一条路（[`commit_plan`]）：整条命令只有 `git add`、`git commit` 这几样时，Pith 自己拆出每一步、不经 shell 一条条起
//! （`shell::run_plan`），所以这里的解析和 shell 理解得不一样也没关系：跑的就是这里解析出来的。

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 推送、改 Git 历史、在沙箱外起进程：直接拒
    History,
    /// 删整个项目、`.git`、被忽略的文件、看不出删哪些：快照里没有，撤销不回来，要问
    Wipe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Risk {
    pub kind: Kind,
    /// 是哪一段命令
    pub segment: String,
    /// 为什么（接在「这条命令」后面读得通的半句）
    pub reason: &'static str,
}

pub const PUSH: &str = "会推送或改 Git 的历史";
pub const ESCAPE: &str = "会在沙箱外面起进程";
pub const WHOLE: &str = "会删掉整个项目的文件夹或它的 .git";
pub const UNSEEN: &str = "会删掉快照里没有的文件";
pub const UNKNOWN: &str = "看不出它要删哪些";
pub const BEYOND: &str = "出了沙箱，会删项目外面的东西";

/// 能重新生成的构建、缓存目录（源自 Peck 的 `BUILD_DIRS`）：删它们不问。快照不拍的是窄一些的 `undo::CACHE_DIRS`
pub const BUILD_DIRS: [&str; 24] = [
    "target",
    "node_modules",
    "dist",
    "build",
    "out",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".vite",
    ".cache",
    ".parcel-cache",
    "coverage",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".venv",
    "venv",
    "env",
    ".gradle",
    "DerivedData",
    ".tox",
    ".ipynb_checkpoints",
];

const SHELLS: [&str; 6] = ["sh", "bash", "zsh", "dash", "fish", "ksh"];
/// 命令替换在外面那一段里留下的记号
const SUBST: &str = "$SUBST";

// ---------- 拆成一段段 ----------

struct Heredoc {
    delim: String,
    /// `<<-`：正文和结束行开头的 tab 不算
    strip: bool,
    /// 分隔符带引号：正文里的 `$(…)` 不展开
    quoted: bool,
    /// 喂给 shell 的（`bash <<EOF`）：正文就是命令
    script: bool,
}

struct Scanner {
    chars: Vec<char>,
    i: usize,
    out: Vec<String>,
    pending: Vec<Heredoc>,
}

impl Scanner {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += 1;
        Some(c)
    }

    fn flush(&mut self, cur: &mut String) {
        let s = cur.trim();
        if !s.is_empty() {
            self.out.push(s.to_string());
        }
        cur.clear();
    }

    /// 双引号里：只有 `$(…)`、反引号是命令
    fn dquote(&mut self, cur: &mut String, until_end: bool) {
        while let Some(c) = self.next() {
            match c {
                '"' if !until_end => {
                    cur.push(c);
                    return;
                }
                '\\' => {
                    cur.push(c);
                    if let Some(n) = self.next() {
                        cur.push(n);
                    }
                }
                '$' if self.peek() == Some('(') => {
                    self.i += 1;
                    self.scan(Some(')'));
                    cur.push_str(SUBST);
                }
                '`' => {
                    self.scan(Some('`'));
                    cur.push_str(SUBST);
                }
                _ => cur.push(c),
            }
        }
    }

    /// `<<` 后面的分隔符
    fn heredoc_start(&mut self, cur: &str) -> Option<Heredoc> {
        let strip = self.peek() == Some('-');
        if strip {
            self.i += 1;
        }
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.i += 1;
        }
        let (mut delim, mut quoted) = (String::new(), false);
        while let Some(c) = self.peek() {
            match c {
                '\'' | '"' => {
                    quoted = true;
                    self.i += 1;
                    while let Some(n) = self.next() {
                        if n == c {
                            break;
                        }
                        delim.push(n);
                    }
                }
                '\\' => {
                    quoted = true;
                    self.i += 1;
                    if let Some(n) = self.next() {
                        delim.push(n);
                    }
                }
                c if c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '<' | '>') => break,
                _ => {
                    delim.push(c);
                    self.i += 1;
                }
            }
        }
        if delim.is_empty() {
            return None;
        }
        let script = strip_wrappers(&words(cur)).words.first().is_some_and(|w| SHELLS.contains(&base(w).to_ascii_lowercase().as_str()));
        Some(Heredoc { delim, strip, quoted, script })
    }

    /// 换行以后：把等着的 heredoc 正文读走。写进文件的正文（`cat > README <<'EOF'`）不是命令，不看；
    /// 喂给 shell 的照命令看；分隔符没加引号的，正文里的 `$(…)` 照样会跑，只看那几处
    fn heredoc_bodies(&mut self) {
        for h in std::mem::take(&mut self.pending) {
            let mut body = String::new();
            while self.i < self.chars.len() {
                let end = self.chars[self.i..].iter().position(|c| *c == '\n').map_or(self.chars.len(), |n| self.i + n);
                let line: String = self.chars[self.i..end].iter().collect();
                self.i = (end + 1).min(self.chars.len());
                let shown = if h.strip { line.trim_start_matches('\t') } else { line.as_str() };
                if shown == h.delim {
                    break;
                }
                body.push_str(shown);
                body.push('\n');
            }
            if h.script {
                self.out.extend(segments(&body));
            } else if !h.quoted && (body.contains("$(") || body.contains('`')) {
                let mut inner = Scanner { chars: body.chars().collect(), i: 0, out: Vec::new(), pending: Vec::new() };
                inner.dquote(&mut String::new(), true);
                self.out.extend(inner.out);
            }
        }
    }

    fn scan(&mut self, close: Option<char>) {
        let mut cur = String::new();
        while let Some(c) = self.next() {
            match c {
                '\'' => {
                    cur.push(c);
                    while let Some(n) = self.next() {
                        cur.push(n);
                        if n == '\'' {
                            break;
                        }
                    }
                }
                '"' => {
                    cur.push(c);
                    self.dquote(&mut cur, false);
                }
                '\\' => match self.next() {
                    Some('\n') | None => {}
                    Some(n) => {
                        cur.push(c);
                        cur.push(n);
                    }
                },
                '#' if cur.is_empty() || cur.ends_with(char::is_whitespace) => {
                    while self.peek().is_some_and(|n| n != '\n') {
                        self.i += 1;
                    }
                }
                '\n' => {
                    self.flush(&mut cur);
                    self.heredoc_bodies();
                }
                ';' | '|' => self.flush(&mut cur),
                '&' => {
                    if cur.ends_with('>') || self.peek() == Some('>') {
                        cur.push(c);
                    } else {
                        self.flush(&mut cur);
                    }
                }
                '<' if self.peek() == Some('<') => {
                    self.i += 1;
                    if self.peek() == Some('<') {
                        self.i += 1;
                        cur.push_str("<<<");
                    } else if let Some(h) = self.heredoc_start(&cur) {
                        self.pending.push(h);
                    }
                }
                '<' | '>' | '$' if self.peek() == Some('(') => {
                    self.i += 1;
                    self.scan(Some(')'));
                    cur.push_str(SUBST);
                }
                '`' => {
                    if close == Some('`') {
                        break;
                    }
                    self.scan(Some('`'));
                    cur.push_str(SUBST);
                }
                '(' => {
                    self.flush(&mut cur);
                    self.scan(Some(')'));
                }
                ')' => {
                    self.flush(&mut cur);
                    if close == Some(')') {
                        return;
                    }
                }
                _ => cur.push(c),
            }
        }
        self.flush(&mut cur);
    }
}

/// 按 shell 的规矩拆成一段段简单命令：引号里的不拆；`;`、`&&`、`||`、`|`、`&`、换行、括号断开；
/// `$(…)`、反引号、`<(…)` 里的另成一段（双引号里的也是），外面那一段在原处留一个 `$SUBST`；
/// heredoc 的正文不当命令（喂给 shell 的除外）
pub fn segments(command: &str) -> Vec<String> {
    let mut s = Scanner { chars: command.chars().collect(), i: 0, out: Vec::new(), pending: Vec::new() };
    s.scan(None);
    s.out
}

/// 一段简单命令拆成词（去掉引号）
pub fn words(segment: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let mut chars = segment.chars();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some('"') if c == '\\' => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            Some(_) => cur.push(c),
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    started = true;
                }
                '\\' => {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                        started = true;
                    }
                }
                c if c.is_whitespace() => {
                    if started || !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                    started = false;
                }
                _ => {
                    cur.push(c);
                    started = true;
                }
            },
        }
    }
    if started || !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// `NAME=值`
fn assignment(w: &str) -> bool {
    w.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// 包在真正的命令前面的：（名字, 后面带一个值的选项, 选项之后还要跳过几个词）
const WRAPPERS: [(&str, &[&str], usize); 17] = [
    ("sudo", &["-u", "-g", "-h", "-p", "-C", "-D", "-R", "-T", "-U", "-r", "-t"], 0),
    ("doas", &["-u", "-C"], 0),
    ("env", &["-u", "-C", "-P", "-S"], 0),
    ("command", &[], 0),
    ("builtin", &[], 0),
    ("exec", &["-a"], 0),
    ("nohup", &[], 0),
    ("time", &["-f", "-o"], 0),
    ("nice", &["-n"], 0),
    ("ionice", &["-c", "-n", "-p"], 0),
    ("timeout", &["-s", "-k", "--signal", "--kill-after"], 1),
    ("gtimeout", &["-s", "-k", "--signal", "--kill-after"], 1),
    ("xcrun", &["--sdk", "--toolchain"], 0),
    ("arch", &["-e"], 0),
    ("stdbuf", &["-i", "-o", "-e"], 0),
    ("caffeinate", &["-t", "-w"], 0),
    ("xargs", &["-I", "-n", "-P", "-L", "-d", "-E", "-s", "-J", "-R", "-S"], 0),
];

struct Stripped {
    words: Vec<String>,
    /// 经 `xargs`：后面还要接上看不见的参数
    xargs: bool,
}

/// 去掉 `FOO=1`、`env -u X`、`nice -n 5`、`timeout 9`、`xargs` 这类前缀，返回真正的命令词
fn strip_wrappers(words: &[String]) -> Stripped {
    let (mut i, mut xargs) = (0, false);
    while i < words.len() {
        let w = words[i].as_str();
        if assignment(w) && i + 1 < words.len() {
            i += 1;
            continue;
        }
        if matches!(w, "do" | "then" | "else" | "elif" | "if" | "while" | "until" | "!" | "{") {
            i += 1;
            continue;
        }
        let name = base(w).to_ascii_lowercase();
        let Some((_, valued, after)) = WRAPPERS.iter().find(|(n, _, _)| *n == name) else {
            break;
        };
        xargs |= name == "xargs";
        i += 1;
        while i < words.len() && words[i].starts_with('-') && words[i] != "-" {
            let takes = valued.contains(&words[i].as_str());
            let done = words[i] == "--";
            i += if takes { 2 } else { 1 };
            if done {
                break;
            }
        }
        i += after;
    }
    Stripped { words: words[i.min(words.len())..].to_vec(), xargs }
}

/// 长选项和 git 认的前缀（`--hard`、`--har`；`--force=x`）
fn long(arg: &str, full: &str, min: usize) -> bool {
    let name = arg.split('=').next().unwrap_or(arg);
    name.len() >= min && full.starts_with(name)
}

/// 短选项（`-f`、`-fd`）里有这几个字母之一
fn short(arg: &str, any: &str) -> bool {
    arg.starts_with('-') && !arg.starts_with("--") && arg.chars().skip(1).any(|c| any.contains(c))
}

/// `git -C 目录 push` 这类：跳过全局选项，返回（子命令，后面的参数）
fn git_sub(args: &[String]) -> (&str, &[String]) {
    let mut i = 0;
    while i < args.len() {
        let w = args[i].as_str();
        if matches!(w, "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--super-prefix" | "--attr-source" | "--config-env") {
            i += 2;
        } else if w.starts_with('-') {
            i += 1;
        } else {
            return (w, &args[i + 1..]);
        }
    }
    ("", &[])
}

/// git 的高危：推送、改历史、强制的 checkout；`git clean -x`（连被忽略的一起删）。
/// 看不出子命令的（`git $x`、临时起别名、`xargs git`）按推送算
fn git_risk(args: &[String], xargs: bool) -> Option<Kind> {
    if args.windows(2).any(|w| w[0] == "-c" && w[1].to_ascii_lowercase().starts_with("alias."))
        || args.iter().any(|w| w.to_ascii_lowercase().starts_with("--config-env=alias."))
        || args.windows(2).any(|w| w[0] == "--config-env" && w[1].to_ascii_lowercase().starts_with("alias."))
    {
        return Some(Kind::History);
    }
    let (sub, rest) = git_sub(args);
    if sub.is_empty() {
        return xargs.then_some(Kind::History);
    }
    if sub.contains('$') || sub.contains('`') {
        return Some(Kind::History);
    }
    let any = |f: &dyn Fn(&str) -> bool| rest.iter().any(|w| f(w));
    let history = match sub {
        "push" | "send-pack" | "http-push" | "rebase" | "filter-branch" | "filter-repo" | "replace" | "update-ref" => true,
        "reset" => any(&|w| long(w, "--hard", 3) || long(w, "--merge", 4) || long(w, "--keep", 3)),
        "branch" => any(&|w| short(w, "DfM") || long(w, "--force", 3)),
        // `--amend` 和它的前缀（`--am`、`--amen`）；`--fixup=amend:`、`--fixup=reword:` 也是改上一笔
        "commit" => {
            any(&|w| w.starts_with("--am") || (w.starts_with("--fix") && (w.contains("amend:") || w.contains("reword:"))))
                || rest.windows(2).any(|w| w[0].starts_with("--fix") && (w[1].starts_with("amend:") || w[1].starts_with("reword:")))
        }
        "tag" => any(&|w| short(w, "df") || long(w, "--delete", 3) || long(w, "--force", 3)),
        "stash" => rest.first().is_some_and(|w| w == "drop" || w == "clear"),
        "reflog" => rest.first().is_some_and(|w| w == "expire" || w == "delete"),
        "gc" => any(&|w| w.starts_with("--prune")),
        // 强制的 checkout：没提交的改动直接丢（`0056`）
        "checkout" => any(&|w| short(w, "fB") || long(w, "--force", 3)),
        "switch" => any(&|w| short(w, "fC") || long(w, "--force", 3) || long(w, "--discard-changes", 4) || w.starts_with("--force-create")),
        "restore" => {
            let staged = any(&|w| short(w, "S") || long(w, "--staged", 4));
            let worktree = any(&|w| short(w, "W") || long(w, "--worktree", 3));
            !staged || worktree
        }
        _ => false,
    };
    if history {
        return Some(Kind::History);
    }
    (sub == "clean" && any(&|w| short(w, "xX"))).then_some(Kind::Wipe)
}

const FIND_EXEC: [&str; 4] = ["-exec", "-execdir", "-ok", "-okdir"];
/// `find` 挑文件的条件：带了这些就不是「把起点整个删掉」
const FIND_FILTERS: [&str; 14] = ["-name", "-iname", "-path", "-ipath", "-wholename", "-regex", "-iregex", "-newer", "-mtime", "-mmin", "-size", "-empty", "-user", "-perm"];
/// 删东西的命令
const DELETERS: [&str; 7] = ["rm", "rmdir", "unlink", "shred", "srm", "trash", "truncate"];
/// 在沙箱外起进程的（沙箱也不让起：`sandbox::ESCAPES`）
const ESCAPERS: [&str; 4] = ["launchctl", "at", "batch", "crontab"];

fn operands(a: &[String], valued: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let (mut all, mut skip) = (false, false);
    for w in a {
        if skip {
            skip = false;
        } else if all || !w.starts_with('-') || w == "-" {
            out.push(w.clone());
        } else if w == "--" {
            all = true;
        } else if valued.contains(&w.as_str()) {
            skip = true;
        }
    }
    out
}

/// 删东西的命令删的是哪些（`None`：不是删东西的命令）
fn delete_targets(cmd: &str, args: &[String]) -> Option<Vec<String>> {
    match cmd {
        "rm" | "rmdir" | "unlink" | "shred" | "srm" | "trash" => Some(operands(args, &[])),
        "truncate" => Some(operands(args, &["-s", "-r", "--size", "--reference"])),
        "find" => {
            let deletes = args.iter().any(|w| w == "-delete")
                || args.windows(2).any(|w| FIND_EXEC.contains(&w[0].as_str()) && DELETERS.contains(&base(&w[1]).to_ascii_lowercase().as_str()));
            let starts: Vec<String> = args.iter().take_while(|w| !w.starts_with('-') && *w != "(" && *w != "!").cloned().collect();
            deletes.then(|| if starts.is_empty() { vec![".".to_string()] } else { starts })
        }
        "rsync" if args.iter().any(|w| w.starts_with("--delete") || w.starts_with("--remove-source")) => Some(operands(args, &[]).last().cloned().into_iter().collect()),
        _ => None,
    }
}

fn normalize(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    Some(out)
}

/// 项目的样子：主文件夹（命令在这里跑）、所有文件夹、被忽略的判断
pub struct Scope<'a> {
    /// 命令的工作目录（绝对路径）
    pub cwd: &'a Path,
    /// 项目的文件夹（真身）：删它们本身、它们的 `.git` 算高危
    pub folders: &'a [PathBuf],
    /// 这个路径（绝对）快照不拍（`undo::ignored`）
    pub ignored: &'a dyn Fn(&Path) -> bool,
}

// ---------- 删的是哪些 ----------

fn has_glob(s: &str) -> bool {
    s.contains(['*', '?', '['])
}

/// 一层文件名对不对得上（`*`、`?`、`[a-z]`、`[!x]`；`*` 不配开头的点）
fn glob_match(pat: &[char], name: &[char]) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match p.first() {
            None => n.is_empty(),
            Some('*') => (0..=n.len()).any(|k| go(&p[1..], &n[k..])),
            Some('?') => !n.is_empty() && go(&p[1..], &n[1..]),
            Some('[') => {
                let Some(end) = p.iter().skip(2).position(|c| *c == ']').map(|e| e + 2) else {
                    return n.first() == Some(&'[') && go(&p[1..], &n[1..]);
                };
                let Some(c) = n.first() else { return false };
                let (neg, set) = match p.get(1) {
                    Some('!' | '^') => (true, &p[2..end]),
                    _ => (false, &p[1..end]),
                };
                let mut hit = false;
                let mut k = 0;
                while k < set.len() {
                    if k + 2 < set.len() && set[k + 1] == '-' {
                        hit |= set[k] <= *c && *c <= set[k + 2];
                        k += 3;
                    } else {
                        hit |= set[k] == *c;
                        k += 1;
                    }
                }
                hit != neg && go(&p[end + 1..], &n[1..])
            }
            Some(c) => n.first() == Some(c) && go(&p[1..], &n[1..]),
        }
    }
    if name.first() == Some(&'.') && pat.first() != Some(&'.') {
        return false;
    }
    go(pat, name)
}

/// 通配最多展开这么多项（再多就算看不出）
const GLOB_MAX: usize = 2000;

/// 把带通配的路径照盘上现有的展开。`None`：太多了
fn expand(prefix: PathBuf, comps: &[String], budget: &mut usize) -> Option<Vec<PathBuf>> {
    let Some((head, tail)) = comps.split_first() else {
        return Some(vec![prefix]);
    };
    if !has_glob(head) {
        let p = prefix.join(head);
        return if tail.is_empty() || p.is_dir() { expand(p, tail, budget) } else { Some(Vec::new()) };
    }
    let Ok(entries) = std::fs::read_dir(&prefix) else {
        return Some(Vec::new());
    };
    let pat: Vec<char> = head.chars().collect();
    let mut out = Vec::new();
    for e in entries.flatten() {
        if *budget == 0 {
            return None;
        }
        *budget -= 1;
        let name: Vec<char> = e.file_name().to_string_lossy().chars().collect();
        if glob_match(&pat, &name) && (tail.is_empty() || e.path().is_dir()) {
            out.extend(expand(e.path(), tail, budget)?);
        }
    }
    Some(out)
}

/// `{a,b}` 展开（一层层来，最多 64 个）
fn braces(word: &str) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();
    let Some(open) = chars.iter().position(|c| *c == '{') else {
        return vec![word.to_string()];
    };
    let (mut depth, mut close, mut commas) = (0, None, Vec::new());
    for (k, c) in chars.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(k);
                    break;
                }
            }
            ',' if depth == 1 => commas.push(k),
            _ => {}
        }
    }
    let (Some(close), false) = (close, commas.is_empty()) else {
        return vec![word.to_string()];
    };
    let (head, tail): (String, String) = (chars[..open].iter().collect(), chars[close + 1..].iter().collect());
    let mut cuts = vec![open];
    cuts.extend(commas);
    cuts.push(close);
    let mut out = Vec::new();
    for pair in cuts.windows(2) {
        let mid: String = chars[pair[0] + 1..pair[1]].iter().collect();
        out.extend(braces(&format!("{head}{mid}{tail}")));
        if out.len() >= 64 {
            break;
        }
    }
    out
}

/// 系统的临时目录：删它们里面的不问（项目自己在里面时先按项目算）。`/var/folders` 只认本用户的临时目录
/// （`$TMPDIR`）：它上面一层还有缓存（`C/`）这类，不算临时
fn scratch(abs: &Path) -> bool {
    let tmp = std::env::temp_dir();
    let tmp = tmp.canonicalize().unwrap_or(tmp);
    ["/tmp", "/private/tmp", "/var/tmp", "/private/var/tmp", "/dev"].iter().any(|p| abs.starts_with(p))
        || abs.starts_with(&tmp)
        || tmp.strip_prefix("/private").is_ok_and(|t| abs.starts_with(Path::new("/").join(t)))
}

/// 文件夹里有没有快照不拍的东西（最多看这么多项；缓存目录、`.DS_Store` 不算）
const INSIDE_MAX: usize = 500;

fn holds_unseen(dir: &Path, s: &Scope) -> bool {
    let mut w = ignore::WalkBuilder::new(dir);
    w.standard_filters(false).filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        e.depth() == 0 || !(name == ".git" || BUILD_DIRS.iter().any(|b| name == *b))
    });
    w.build()
        .flatten()
        .skip(1)
        .take(INSIDE_MAX)
        .any(|e| e.file_name() != ".DS_Store" && (s.ignored)(e.path()))
}

/// 一个确定的路径删了救不救得回来。`partial`：只删里面挑出来的一部分（带条件的 `find`），起点是项目本身不算删整个项目
fn concrete(abs: &Path, s: &Scope, outside: bool, partial: bool) -> Option<&'static str> {
    for f in s.folders {
        if abs == f || f.starts_with(abs) {
            return (!partial).then_some(WHOLE);
        }
        if let Ok(rel) = abs.strip_prefix(f) {
            if rel.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git")) {
                return Some(WHOLE);
            }
            let build = rel.components().any(|c| BUILD_DIRS.iter().any(|b| c.as_os_str() == *b));
            if build || !abs.exists() {
                return None;
            }
            if (s.ignored)(abs) || (!partial && abs.is_dir() && !abs.is_symlink() && holds_unseen(abs, s)) {
                return Some(UNSEEN);
            }
            return None;
        }
    }
    (outside && !scratch(abs)).then_some(BEYOND)
}

/// 命令的 HOME、临时目录开头的（`~/x`、`$TMPDIR/x`）：是 Pith 给的临时文件夹，不问
fn sandbox_place(t: &str) -> bool {
    ["~", "$HOME", "${HOME}", "$TMPDIR", "${TMPDIR}"].iter().any(|p| {
        t.strip_prefix(p).is_some_and(|rest| (rest.is_empty() || rest.starts_with('/')) && !rest.contains(['$', '`']) && !rest.split('/').any(|c| c == ".."))
    })
}

/// 一个删的目标是不是救不回来的（为什么）
fn verdict(target: &str, cwd: &Path, s: &Scope, outside: bool, partial: bool) -> Option<&'static str> {
    for t in braces(target) {
        let t = if t.len() > 1 { t.trim_end_matches('/') } else { t.as_str() };
        if t.is_empty() || sandbox_place(t) {
            continue;
        }
        if t.contains(['$', '`']) {
            return Some(UNKNOWN);
        }
        if t.starts_with('~') {
            // `~别人`：项目外面
            if outside {
                return Some(BEYOND);
            }
            continue;
        }
        let abs = if t.starts_with('/') { PathBuf::from(t) } else { cwd.join(t) };
        let Some(abs) = normalize(&abs) else { continue };
        let text = abs.to_string_lossy().into_owned();
        if !has_glob(&text) {
            if let Some(r) = concrete(&abs, s, outside, partial) {
                return Some(r);
            }
            continue;
        }
        let comps: Vec<String> = text.split('/').filter(|c| !c.is_empty()).map(str::to_string).collect();
        let first = comps.iter().position(|c| has_glob(c)).unwrap_or(0);
        let prefix: PathBuf = std::iter::once("/".to_string()).chain(comps[..first].iter().cloned()).collect();
        // 通配在项目文件夹上面：可能配到项目本身
        if s.folders.iter().any(|f| f.starts_with(&prefix) && *f != prefix) {
            return Some(UNKNOWN);
        }
        // 项目根下的 `*`、`.*`：整个项目
        if !partial && s.folders.contains(&prefix) && comps.len() == first + 1 && matches!(comps[first].as_str(), "*" | ".*" | "**") {
            return Some(WHOLE);
        }
        let mut budget = GLOB_MAX;
        match expand(prefix, &comps[first..], &mut budget) {
            None => return Some(UNKNOWN),
            Some(found) => {
                if let Some(r) = found.iter().find_map(|p| concrete(p, s, outside, partial)) {
                    return Some(r);
                }
            }
        }
    }
    None
}

/// 这个地方在项目的文件夹里
fn inside(abs: &Path, s: &Scope) -> bool {
    s.folders.iter().any(|f| abs.starts_with(f))
}

/// 看一条命令（平常的沙箱里）
pub fn assess(command: &str, s: &Scope) -> Vec<Risk> {
    assess_with(command, s, false)
}

/// 看一条命令。`outside`：出了沙箱跑（哪里都能写），删项目外面的也要问
pub fn assess_with(command: &str, s: &Scope, outside: bool) -> Vec<Risk> {
    let mut out = Vec::new();
    walk(command, s, outside, s.cwd.to_path_buf(), &mut out, 0);
    out
}

fn walk(command: &str, s: &Scope, outside: bool, mut cwd: PathBuf, out: &mut Vec<Risk>, depth: usize) {
    if depth > 4 {
        return;
    }
    let mut add = |kind: Kind, segment: &str, reason: &'static str| {
        if !out.iter().any(|r| r.kind == kind) {
            out.push(Risk { kind, segment: segment.to_string(), reason });
        }
    };
    let mut inner: Vec<(String, PathBuf)> = Vec::new();
    for segment in segments(command) {
        let raw = words(&segment);
        // 环境里起别名：`GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=alias.p … git p`
        if raw.iter().any(|w| w.starts_with("GIT_CONFIG") && w.contains('=')) {
            add(Kind::History, &segment, PUSH);
        }
        let stripped = strip_wrappers(&raw);
        let Some(first) = stripped.words.first() else {
            continue;
        };
        let cmd = base(first).to_ascii_lowercase();
        let args = &stripped.words[1..];
        if cmd == "cd" || cmd == "pushd" {
            if let Some(dir) = args.iter().find(|a| !a.starts_with('-')) {
                if dir.starts_with('/') {
                    cwd = normalize(Path::new(dir)).unwrap_or(cwd);
                } else if !dir.contains(['$', '`']) && !dir.starts_with('~') {
                    cwd = normalize(&cwd.join(dir)).unwrap_or(cwd);
                }
            }
            continue;
        }
        if SHELLS.contains(&cmd.as_str())
            && let Some(pos) = args.iter().position(|a| a == "-c" || (a.starts_with('-') && !a.starts_with("--") && a.contains('c')))
            && let Some(script) = args.get(pos + 1)
        {
            inner.push((script.clone(), cwd.clone()));
        }
        if cmd == "eval" {
            inner.push((args.join(" "), cwd.clone()));
        }
        if ESCAPERS.contains(&cmd.as_str()) {
            add(Kind::History, &segment, ESCAPE);
        }
        if DELETERS.contains(&cmd.as_str()) && stripped.xargs {
            add(Kind::Wipe, &segment, UNKNOWN);
        } else if let Some(targets) = delete_targets(&cmd, args) {
            let partial = cmd == "find" && args.iter().any(|a| FIND_FILTERS.contains(&a.as_str()));
            if let Some(reason) = targets.iter().find_map(|t| verdict(t, &cwd, s, outside, partial)) {
                add(Kind::Wipe, &segment, reason);
            }
        }
        // `: > data.db`、`cmd 2> x.log`：清空快照不拍的文件（`>>` 只往后加，不算）
        for (k, w) in raw.iter().enumerate() {
            let w = w.trim_start_matches(|c: char| c.is_ascii_digit() || c == '&');
            let target = match w {
                ">" | ">|" => raw.get(k + 1).map(String::as_str),
                _ if w.starts_with('>') && !w.starts_with(">>") && !w.starts_with(">&") => Some(w.trim_start_matches(['>', '|'])),
                _ => None,
            };
            // 写到变量、通配里的看不出是哪个文件：不问（不是删东西的命令）
            if let Some(t) = target.filter(|t| !t.is_empty() && !t.starts_with('&') && !t.contains(['$', '`', '*', '?', '[']))
                && verdict(t, &cwd, s, false, true) == Some(UNSEEN)
            {
                add(Kind::Wipe, &segment, UNSEEN);
            }
        }
        // 挪到项目外面：快照不拍的挪走了也回不来
        if cmd == "mv" {
            let ops = operands(args, &["-t", "--target-directory", "-S", "--suffix"]);
            if let Some((dest, sources)) = ops.split_last() {
                let stays = !dest.contains(['$', '`', '~'])
                    && normalize(&if dest.starts_with('/') { PathBuf::from(dest) } else { cwd.join(dest) }).is_some_and(|d| inside(&d, s));
                if !stays && let Some(reason) = sources.iter().find_map(|t| verdict(t, &cwd, s, false, false)) {
                    add(Kind::Wipe, &segment, reason);
                }
            }
        }
        if cmd == "git"
            && let Some(kind) = git_risk(args, stripped.xargs)
        {
            add(kind, &segment, if kind == Kind::History { PUSH } else { UNSEEN });
        }
    }
    for (script, at) in inner {
        walk(&script, s, outside, at, out, depth + 1);
    }
}

// ---------- 提交 ----------

/// 提交那一条里的一步
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// `cd 目录`
    Cd(String),
    /// `echo …`：照样打出来
    Echo(String),
    /// `true`、`:`
    Nothing,
    /// 一条 git：`dirs` 是 `-C` 给的目录，`args` 是查过的选项和路径，`message` 是提交说明（经 `-F -` 喂，不进参数）
    Git { dirs: Vec<String>, sub: String, args: Vec<String>, message: Option<String> },
}

/// 提交那一条拆出来的步骤：（前一步成了才跑, 这一步）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<(bool, Step)>,
}

enum Tok {
    /// （词, 引号外有没有通配）
    Word(String, bool),
    And,
    Then,
}

fn at(c: &[char], i: usize, text: &str) -> bool {
    text.chars().enumerate().all(|(k, t)| c.get(i + k) == Some(&t))
}

/// `"$(cat <<'EOF'` … `EOF` `)"`：提交说明。`i` 指在 `$` 上；交回（说明, 收尾的引号后面的位置）
fn heredoc_message(c: &[char], mut i: usize) -> Option<(String, usize)> {
    i += "$(cat <<".chars().count();
    let strip = c.get(i) == Some(&'-');
    if strip {
        i += 1;
    }
    while c.get(i) == Some(&' ') {
        i += 1;
    }
    let quote = c.get(i).copied().filter(|q| matches!(q, '\'' | '"'));
    if quote.is_some() {
        i += 1;
    }
    let mut delim = String::new();
    while let Some(ch) = c.get(i).copied().filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_') {
        delim.push(ch);
        i += 1;
    }
    if delim.is_empty() {
        return None;
    }
    if let Some(q) = quote {
        if c.get(i) != Some(&q) {
            return None;
        }
        i += 1;
    }
    while c.get(i) == Some(&' ') {
        i += 1;
    }
    if c.get(i) != Some(&'\n') {
        return None;
    }
    i += 1;
    let mut lines: Vec<String> = Vec::new();
    loop {
        if i >= c.len() {
            return None;
        }
        let end = c[i..].iter().position(|ch| *ch == '\n').map_or(c.len(), |n| i + n);
        let line: String = c[i..end].iter().collect();
        i = (end + 1).min(c.len());
        let line = if strip { line.trim_start_matches('\t').to_string() } else { line };
        if line == delim {
            break;
        }
        // 分隔符没加引号时 shell 会展开正文：有 `$`、反引号、`\` 的不认
        if quote.is_none() && line.contains(['$', '`', '\\']) {
            return None;
        }
        lines.push(line);
    }
    while c.get(i).is_some_and(|ch| ch.is_whitespace()) {
        i += 1;
    }
    (c.get(i) == Some(&')') && c.get(i + 1) == Some(&'"')).then(|| (lines.join("\n"), i + 2))
}

/// 提交那一条的分词：只认最朴素的写法。变量、命令替换、管道、`||`、后台、括号、花括号、`~`、往文件里的重定向一律不认
fn plan_tokens(command: &str) -> Option<Vec<Tok>> {
    let c: Vec<char> = command.chars().collect();
    let mut out = Vec::new();
    let (mut cur, mut started, mut glob) = (String::new(), false, false);
    let mut i = 0;
    macro_rules! flush {
        () => {
            if started {
                out.push(Tok::Word(std::mem::take(&mut cur), glob));
            }
            started = false;
            glob = false;
        };
    }
    // 重定向只认丢掉输出的：`>/dev/null`、`2>/dev/null`、`&>/dev/null`、`2>&1`、`>&2`。`i` 指在 `>` 后面
    let redirect = |mut i: usize| -> Option<usize> {
        if c.get(i) == Some(&'>') {
            i += 1;
        }
        if c.get(i) == Some(&'&') {
            return matches!(c.get(i + 1), Some('1' | '2')).then_some(i + 2);
        }
        while c.get(i) == Some(&' ') {
            i += 1;
        }
        at(&c, i, "/dev/null").then(|| i + "/dev/null".len()).filter(|n| c.get(*n).is_none_or(|ch| ch.is_whitespace() || matches!(ch, ';' | '&')))
    };
    while i < c.len() {
        let ch = c[i];
        match ch {
            ' ' | '\t' => {
                flush!();
                i += 1;
            }
            '\n' | ';' => {
                flush!();
                out.push(Tok::Then);
                i += 1;
            }
            '&' if c.get(i + 1) == Some(&'&') => {
                flush!();
                out.push(Tok::And);
                i += 2;
            }
            '&' if c.get(i + 1) == Some(&'>') => {
                flush!();
                i = redirect(i + 2)?;
            }
            '>' => {
                flush!();
                i = redirect(i + 1)?;
            }
            '0'..='9' if !started && c.get(i + 1) == Some(&'>') => i = redirect(i + 2)?,
            '\'' => {
                started = true;
                i += 1;
                loop {
                    let n = *c.get(i)?;
                    i += 1;
                    if n == '\'' {
                        break;
                    }
                    cur.push(n);
                }
            }
            '"' => {
                i += 1;
                if !started && at(&c, i, "$(cat <<") {
                    let (message, next) = heredoc_message(&c, i)?;
                    cur.push_str(&message);
                    started = true;
                    i = next;
                    continue;
                }
                started = true;
                loop {
                    let n = *c.get(i)?;
                    i += 1;
                    match n {
                        '"' => break,
                        '$' | '`' => return None,
                        '\\' => {
                            let e = *c.get(i)?;
                            i += 1;
                            match e {
                                '"' | '\\' | '$' | '`' => cur.push(e),
                                '\n' => {}
                                _ => {
                                    cur.push('\\');
                                    cur.push(e);
                                }
                            }
                        }
                        _ => cur.push(n),
                    }
                }
            }
            '\\' => {
                let n = *c.get(i + 1)?;
                i += 2;
                if n != '\n' {
                    cur.push(n);
                    started = true;
                }
            }
            '#' if !started => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            '~' if !started => return None,
            '$' | '`' | '|' | '&' | '(' | ')' | '<' | '{' | '}' => return None,
            _ => {
                glob |= matches!(ch, '*' | '?' | '[');
                cur.push(ch);
                started = true;
                i += 1;
            }
        }
    }
    if started {
        out.push(Tok::Word(cur, glob));
    }
    Some(out)
}

/// 路径：引号外带通配的交给 git 照 shell 的规矩配（`:(glob)`，`*` 不跨文件夹）
fn pathspec(word: &str, glob: bool) -> String {
    if glob { format!(":(glob){word}") } else { word.to_string() }
}

/// `git add` 的参数：选项只认白名单
fn add_args(rest: &[(String, bool)]) -> Option<Vec<String>> {
    let (mut flags, mut paths, mut all) = (Vec::new(), Vec::new(), false);
    for (w, glob) in rest {
        if all || !w.starts_with('-') {
            paths.push(pathspec(w, *glob));
        } else if *glob {
            return None;
        } else if w == "--" {
            all = true;
        } else if matches!(w.as_str(), "--all" | "--update" | "--force" | "--verbose" | "--dry-run" | "--intent-to-add" | "--ignore-errors" | "--chmod=+x" | "--chmod=-x")
            || (!w.starts_with("--") && w.len() > 1 && w.chars().skip(1).all(|c| "AufvnN".contains(c)))
        {
            flags.push(w.clone());
        } else {
            return None;
        }
    }
    if !paths.is_empty() {
        flags.push("--".into());
        flags.extend(paths);
    }
    Some(flags)
}

/// `git commit` 的参数：选项只认白名单（`--amend` 和任何没列的长选项、`-C`、`-F`、`--fixup` 都不认）。交回（参数, 提交说明）
fn commit_args(rest: &[(String, bool)]) -> Option<(Vec<String>, Option<String>)> {
    let (mut flags, mut paths, mut messages, mut all) = (Vec::new(), Vec::new(), Vec::<String>::new(), false);
    let mut i = 0;
    while let Some((w, glob)) = rest.get(i) {
        i += 1;
        if all || !w.starts_with('-') {
            paths.push(pathspec(w, *glob));
            continue;
        }
        if *glob {
            return None;
        }
        match w.as_str() {
            "--" => all = true,
            "--message" => {
                messages.push(rest.get(i)?.0.clone());
                i += 1;
            }
            "--author" | "--date" => {
                flags.push(format!("{w}={}", rest.get(i)?.0));
                i += 1;
            }
            "--all" | "--quiet" | "--verbose" | "--signoff" | "--no-signoff" | "--no-verify" | "--allow-empty" | "--allow-empty-message" | "--no-gpg-sign" => flags.push(w.clone()),
            _ if w.starts_with("--message=") => messages.push(w["--message=".len()..].to_string()),
            _ if w.starts_with("--author=") || w.starts_with("--date=") => flags.push(w.clone()),
            _ if w.starts_with("--") => return None,
            _ => {
                // 短选项簇：`-qam 说明`、`-m说明`
                let cluster: Vec<char> = w.chars().skip(1).collect();
                for (k, ch) in cluster.iter().enumerate() {
                    match ch {
                        'a' | 'q' | 'v' | 's' | 'n' => flags.push(format!("-{ch}")),
                        'm' => {
                            let attached: String = cluster[k + 1..].iter().collect();
                            if attached.is_empty() {
                                messages.push(rest.get(i)?.0.clone());
                                i += 1;
                            } else {
                                messages.push(attached);
                            }
                            break;
                        }
                        _ => return None,
                    }
                }
            }
        }
    }
    if !paths.is_empty() {
        flags.push("--".into());
        flags.extend(paths);
    }
    Some((flags, (!messages.is_empty()).then(|| messages.join("\n\n"))))
}

/// 只读的那几条 git 的参数：会写文件、起别的程序的选项不认
fn read_args(rest: &[(String, bool)]) -> Option<Vec<String>> {
    let bad = |w: &str| w.starts_with('-') && (long(w, "--output", 5) || w.starts_with("--output") || w.starts_with("--ext") || w.starts_with("--exec") || w.starts_with("--no-index") || w.starts_with("--textconv") || w.starts_with("--open-files"));
    rest.iter().map(|(w, glob)| (!*glob && !bad(w)).then(|| w.clone())).collect()
}

/// 只往前加东西的提交：整条命令只有 `git add`、`git commit`（不带 `--amend`），加上 `cd`、`echo`、`true` 和只读的
/// `git status / diff / log / show / rev-parse / ls-files`，用 `&&`、`;`、换行连着。认出来的交回一步步怎么跑：
/// Pith 自己不经 shell 一条条起（`shell::run_plan`：能写 `.git`、不跑钩子、提交说明经 stdin 喂）。
/// 不认的写法一律 `None`（照平常的命令进沙箱，`.git` 只读）：git 的全局选项只认 `-C`、`--no-pager`，选项按白名单，
/// 提交说明可以用 `"$(cat <<'EOF' … EOF\n)"` 写
pub fn commit_plan(command: &str) -> Option<Plan> {
    let mut steps: Vec<(bool, Step)> = Vec::new();
    let mut words: Vec<(String, bool)> = Vec::new();
    let (mut and, mut writes) = (false, false);
    let mut tokens = plan_tokens(command)?;
    tokens.push(Tok::Then);
    for t in tokens {
        let next_and = match t {
            Tok::Word(w, glob) => {
                words.push((w, glob));
                continue;
            }
            Tok::And => true,
            Tok::Then => false,
        };
        let w = std::mem::take(&mut words);
        let Some((first, rest)) = w.split_first() else {
            // `&&` 前面不能空着；后面可以先换行
            if next_and {
                return None;
            }
            continue;
        };
        if first.1 || assignment(&first.0) {
            return None;
        }
        let plain = |rest: &[(String, bool)]| rest.iter().all(|(_, glob)| !glob);
        let step = match first.0.as_str() {
            "cd" => match rest {
                [(dir, false)] if !dir.starts_with('-') => Step::Cd(dir.clone()),
                _ => return None,
            },
            "echo" if plain(rest) => Step::Echo(rest.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>().join(" ")),
            "true" | ":" if rest.is_empty() => Step::Nothing,
            "git" => {
                let (mut i, mut dirs) = (0, Vec::new());
                loop {
                    match rest.get(i)?.0.as_str() {
                        "-C" => {
                            dirs.push(rest.get(i + 1).filter(|(_, glob)| !glob)?.0.clone());
                            i += 2;
                        }
                        "--no-pager" | "-P" => i += 1,
                        o if o.starts_with('-') => return None,
                        _ => break,
                    }
                }
                let (sub, glob) = rest.get(i)?;
                if *glob {
                    return None;
                }
                let tail = &rest[i + 1..];
                let (args, message) = match sub.as_str() {
                    "add" => (add_args(tail)?, None),
                    "commit" => commit_args(tail)?,
                    "status" | "diff" | "log" | "show" | "rev-parse" | "ls-files" => (read_args(tail)?, None),
                    _ => return None,
                };
                writes |= matches!(sub.as_str(), "add" | "commit");
                Step::Git { dirs, sub: sub.clone(), args, message }
            }
            _ => return None,
        };
        steps.push((and, step));
        and = next_and;
    }
    writes.then_some(Plan { steps })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_with(cmd: &str, root: &Path, outside: bool) -> Vec<Kind> {
        let folders = vec![root.to_path_buf()];
        let ignored = |p: &Path| p.ends_with("secret.db") || p.ends_with("materials") || p.to_string_lossy().contains("/materials/");
        assess_with(cmd, &Scope { cwd: root, folders: &folders, ignored: &ignored }, outside).into_iter().map(|r| r.kind).collect()
    }

    fn check(cmd: &str, root: &Path) -> Vec<Kind> {
        check_with(cmd, root, false)
    }

    #[test]
    fn history_and_pushes_are_caught() {
        let root = Path::new("/p/proj");
        for cmd in [
            "git push",
            "git -C . push origin main",
            "cd x && git rebase -i HEAD~3",
            "git reset --hard HEAD~1",
            "git reset --har HEAD~1",
            "git commit --amend -m x",
            "git commit --amen -m x",
            "git commit --fixup=amend:HEAD",
            "git branch -D old",
            "sh -c 'git push'",
            "git -c alias.p=push p",
            "echo hi; git push --force",
            // 强制的 checkout（0056）
            "git checkout -f main",
            "git checkout --force main",
            "git switch --discard-changes main",
            "git switch -f main",
            "git restore src/a.rs",
            "git restore --staged --worktree a",
        ] {
            assert_eq!(check(cmd, root), vec![Kind::History], "{cmd}");
        }
        for cmd in [
            "git status",
            "git add -A && git commit -m x",
            "git commit -m 'amend: the wording'",
            "git diff",
            "git log --oneline",
            "git checkout -b x",
            "git switch -c x",
            "git restore --staged a.txt",
            "git branch -d merged",
            "git tag -a v1 -m x",
        ] {
            assert!(check(cmd, root).is_empty(), "{cmd}");
        }
    }

    /// 审核 B2：一个个绕法
    #[test]
    fn the_usual_ways_around_the_push_rule_are_caught_too() {
        let root = Path::new("/p/proj");
        for cmd in [
            "g=push; git $g origin main",
            "X=/tmp git push",
            "env -u FOO git push",
            "nice -n 5 git push",
            "xcrun git push",
            "arch -arm64 git push",
            "timeout 9 git push",
            "timeout -s KILL 9 git push",
            "GIT push",
            "/usr/bin/GIT push",
            "echo push | xargs git",
            "git --attr-source HEAD push",
            "GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=alias.p GIT_CONFIG_VALUE_0=push git p",
            "git send-pack origin main",
            "git commit -m \"$(git push)\"",
            "echo `git push`",
            "cat <(git push)",
            "bash <<EOF\ngit push\nEOF",
            "cat <<EOF\n$(git push)\nEOF",
            "launchctl submit -l x -- /bin/sh -c 'touch /tmp/x'",
            "crontab -l",
        ] {
            assert_eq!(check(cmd, root), vec![Kind::History], "{cmd}");
        }
        let r = assess("launchctl list", &Scope { cwd: root, folders: &[], ignored: &|_| false });
        assert_eq!(r[0].reason, ESCAPE);
    }

    /// 审核 B4：写进文件的正文不是命令
    #[test]
    fn heredoc_bodies_written_to_files_are_not_commands() {
        let dir = crate::db::tests::temp_dir("risk-heredoc");
        let root = dir.canonicalize().unwrap();
        for cmd in [
            "cat > README.md <<'EOF'\ngit push origin main\ngit rebase -i HEAD~3\nrm -rf .git\nEOF",
            "cat > deploy.sh <<EOF\ngit push\nEOF\nchmod +x deploy.sh",
            "cat >> notes.txt <<-EOF\n\tgit reset --hard\n\tEOF",
            "find . -name '*.pyc' -delete",
            "find . -type d -name __pycache__ -exec rm -rf {} +",
        ] {
            assert!(check(cmd, &root).is_empty(), "{cmd}");
        }
        // 正文后面的命令照样看
        assert_eq!(check("cat > a <<'EOF'\nx\nEOF\ngit push", &root), vec![Kind::History]);
    }

    #[test]
    fn wiping_the_project_git_or_ignored_files_is_caught() {
        let dir = crate::db::tests::temp_dir("risk-wipe");
        let root = dir.canonicalize().unwrap();
        std::fs::create_dir_all(root.join("materials")).unwrap();
        std::fs::write(root.join("materials/a.pdf"), "x").unwrap();
        std::fs::create_dir_all(root.join("node_modules/x")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "x").unwrap();
        std::fs::write(root.join("secret.db"), "x").unwrap();
        std::fs::write(root.join("a.txt"), "x").unwrap();
        let r = root.display().to_string();
        for cmd in [
            format!("rm -rf {r}"),
            "rm -rf .git".into(),
            "rm -rf .GIT".into(),
            "rm -rf ./*".into(),
            "cd sub && rm -rf ..".into(),
            "rm -rf materials".into(),
            "rm secret.db".into(),
            "git clean -fdx".into(),
            format!("find {r} -delete"),
            "find . -type f -delete".into(),
            "bash -c 'rm -rf .git'".into(),
            // 审核 B3
            "rm -rf \"$PWD\"".into(),
            "rm -rf $(pwd)".into(),
            "rm -rf mater*".into(),
            "rm -rf materials/*".into(),
            "cd materials && rm -rf *".into(),
            "echo materials | xargs rm -rf".into(),
            "mv materials /tmp/x".into(),
            "truncate -s 0 secret.db".into(),
            ": > secret.db".into(),
            "echo x >secret.db".into(),
            "make 2> materials/a.pdf".into(),
            "find materials -type f -exec shred {} \\;".into(),
            "rm -rf {src,materials}".into(),
            "rm s*.db".into(),
            "for f in *; do rm -rf \"$f\"; done".into(),
        ] {
            assert_eq!(check(&cmd, &root), vec![Kind::Wipe], "{cmd}");
        }
        for cmd in [
            "rm -rf node_modules",
            "rm -rf build out.txt",
            "rm a.txt",
            "rm -rf src",
            "rm -rf sr*",
            "rm *.txt",
            "rm -rf $TMPDIR/x",
            "rm -rf \"$TMPDIR\"/x ~/cache $HOME/.npm",
            "rm -rf ~/cache",
            "rm -rf /tmp/pith-x",
            "git clean -fd",
            "find . -name '*.pyc' -print",
            "mv a.txt src/b.txt",
            "mv materials/a.pdf src/",
            "echo x >> secret.db",
            "echo x > a.txt 2>&1",
            "make > \"$LOG\" 2>/dev/null",
            "echo x > new.db",
            "echo 'a > secret.db'",
        ] {
            assert!(check(cmd, &root).is_empty(), "{cmd}");
        }
    }

    /// 审核 A1：出了沙箱，删项目外面的也问
    #[test]
    fn outside_the_sandbox_deleting_beyond_the_project_asks() {
        let dir = crate::db::tests::temp_dir("risk-outside");
        let root = dir.canonicalize().unwrap();
        std::fs::write(root.join("a.txt"), "x").unwrap();
        for cmd in ["rm -rf /Users/someone/Documents/other", "rm -rf ../../elsewhere", "rm -rf ~other/x", "rm -rf \"$TARGET\"", "find /Users/someone -name '*.log' -delete"] {
            assert_eq!(check_with(cmd, &root, true), vec![Kind::Wipe], "{cmd}");
        }
        for cmd in ["rm a.txt", "rm -rf /tmp/x", "rm -rf ~/cache", "rm -rf $TMPDIR/x"] {
            assert!(check_with(cmd, &root, true).is_empty(), "{cmd}");
        }
        // 沙箱里：项目外面的本来就删不了，不问
        assert!(check("rm -rf /Users/someone/Documents/other", &root).is_empty());
        let folders = vec![root.clone()];
        let r = assess_with("rm -rf /Users/someone/x", &Scope { cwd: &root, folders: &folders, ignored: &|_| false }, true);
        assert_eq!(r[0].reason, BEYOND);
    }

    #[test]
    fn only_add_and_commit_count_as_plain_commits() {
        let plain_commit = |c: &str| commit_plan(c).is_some();
        for ok in [
            "git add -A && git commit -m \"v1.0.0: fix some problems\"",
            "cd sub && git add src/a.rs && git status --short && git commit -m 'x' 2>&1",
            "git add -A && git commit -m \"$(cat <<'EOF'\nv1.0.0: x\n\nbody\nEOF\n)\" && git log --oneline -1",
            "git commit -am 'a > b' >/dev/null",
            "git add src/*.rs 'docs/*.md' &&\n  git commit -qm x",
            "git -C sub add . ; git -C sub commit --author='A <a@b.c>' --message=x -- a.txt",
        ] {
            assert!(plain_commit(ok), "{ok}");
        }
        for bad in [
            "git status",
            "git commit --amend -m x",
            "git add . && rm -rf .git",
            "git -c core.hooksPath=/tmp/h commit -m x",
            "GIT_DIR=/tmp/x git commit -m x",
            "git commit -m \"$(rm -rf .git)\"",
            "git commit -m x > .git/config",
            "git push",
            "pnpm check && git commit -am x",
            "git commit -C HEAD~2",
            "git commit -F /etc/passwd",
            "git commit --fixup=amend:HEAD",
            "git commit --reset-author -m x",
            "git commit -m x || git push",
            "git commit -m x &",
            "git commit -m x | cat",
            "git add --pathspec-from-file=list",
            "git add -p",
            "git diff --output=.git/hooks/pre-commit && git commit -m x",
            "git log --ext-diff -p && git commit -m x",
            "(git commit -m x)",
            "git add ~/x && git commit -m x",
        ] {
            assert!(!plain_commit(bad), "{bad}");
        }
    }

    /// 审核 B1：三条靠解析绕过去的（第四条钩子的在 `shell::tests`，真跑）
    #[test]
    fn the_commit_plan_cannot_be_talked_into_rewriting_history() {
        let root = Path::new("/p/proj");
        // 长选项的前缀：git 认 `--amen`
        for cmd in ["git commit --amen -m x", "git commit --am -m x", "git commit -a --amend --no-edit"] {
            assert!(commit_plan(cmd).is_none(), "{cmd}");
            assert_eq!(check(cmd, root), vec![Kind::History], "{cmd}");
        }
        // 引号里的 `<<` 不是 heredoc：第二行照样看得见
        let three = "git commit --allow-empty -m \"a << b\"\ng=reset; git $g --hard HEAD~3\nb";
        assert!(commit_plan(three).is_none());
        assert_eq!(check(three, root), vec![Kind::History]);
        // `<<--EOF`：分隔符是 `-EOF`，不认
        let dashes = "git commit -m \"$(cat <<--EOF\nx\n-EOF\ngit reset --hard HEAD~3\nEOF\n)\"";
        assert!(commit_plan(dashes).is_none());
        // 认出来的：跑的就是解析出来的这几步，提交说明原样、不进参数
        let plan = commit_plan("cd sub && git add -A && git commit -q -m \"$(cat <<'EOF'\nv1: x\n\n$(git push) `id` 原样\nEOF\n)\" -m second").unwrap();
        assert_eq!(
            plan.steps,
            vec![
                (false, Step::Cd("sub".into())),
                (true, Step::Git { dirs: vec![], sub: "add".into(), args: vec!["-A".into()], message: None }),
                (true, Step::Git { dirs: vec![], sub: "commit".into(), args: vec!["-q".into()], message: Some("v1: x\n\n$(git push) `id` 原样\n\nsecond".into()) }),
            ]
        );
        let plan = commit_plan("git add src/*.rs 'a b.txt' && git commit -am'x y' -- '*.md'").unwrap();
        assert_eq!(
            plan.steps,
            vec![
                (false, Step::Git { dirs: vec![], sub: "add".into(), args: vec!["--".into(), ":(glob)src/*.rs".into(), "a b.txt".into()], message: None }),
                (true, Step::Git { dirs: vec![], sub: "commit".into(), args: vec!["-a".into(), "--".into(), "*.md".into()], message: Some("x y".into()) }),
            ]
        );
    }

    #[test]
    fn globs_and_braces() {
        let m = |p: &str, n: &str| glob_match(&p.chars().collect::<Vec<_>>(), &n.chars().collect::<Vec<_>>());
        assert!(m("*.db", "a.db") && m("s?c*", "secret") && m("[a-c]x", "bx") && m("[!a]x", "bx") && m(".*", ".env"));
        assert!(!m("*", ".env") && !m("*.db", "a.txt") && !m("[a-c]x", "dx"));
        assert_eq!(braces("a/{b,c}/d"), vec!["a/b/d", "a/c/d"]);
        assert_eq!(braces("{}"), vec!["{}"]);
    }
}
