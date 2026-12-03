//! 高危命令（2.0.0 第 6 期，`decisions/0055`、`0056`）。源自 Peck 的 `harness/risk.rs`，照 Pith 改写：只留两类。
//!
//! - **改 Git 历史、推送**（`push`、`rebase`、`reset --hard`、`commit --amend`……）：直接拒，告诉模型由站主来做。
//!   沙箱里项目的 `.git` 本来只读（只有 [`plain_commit`] 认出的「只 add、commit」那一条能写），推送用的凭据也挡在外面，
//!   这里只是先说清楚为什么不跑。
//! - **删了救不回来的**：删整个项目（主文件夹、挂的文件夹）、删 `.git`、`git clean -x`、删快照里没有的（被忽略的）文件：
//!   一张 ASK 卡「允许 / 不要」。构建、缓存目录（`node_modules`、`target`、`.venv`……）能重新生成，不问。
//!
//! 规则是黑名单，挡的是常见写法，不是安全边界；安全边界是沙箱（`sandbox`）。只看命令本身：拆成一段段简单命令，
//! `sh -c '…'`、`$(…)` 里的也拆出来看。

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 推送、改 Git 历史：直接拒
    History,
    /// 删整个项目、`.git`、被忽略的文件：快照里没有，撤销不回来，要问
    Wipe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Risk {
    pub kind: Kind,
    /// 是哪一段命令
    pub segment: String,
}

/// 能重新生成的构建、缓存目录（源自 Peck 的 `BUILD_DIRS`）：删它们不问；快照也不拍（`undo::EXCLUDE`）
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

/// 按 shell 的规矩拆：引号里的不拆；`;`、`&&`、`||`、`|`、`&`、换行、`$(`、`)`、反引号都算断开
pub fn segments(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    let push = |cur: &mut String, out: &mut Vec<String>| {
        let s = cur.trim();
        if !s.is_empty() {
            out.push(s.to_string());
        }
        cur.clear();
    };
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == '\\' && q == '"' {
                    cur.push(c);
                    if let Some(n) = chars.next() {
                        cur.push(n);
                    }
                    continue;
                }
                if c == q {
                    quote = None;
                }
                cur.push(c);
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    cur.push(c);
                }
                '\\' => {
                    cur.push(c);
                    if let Some(n) = chars.next() {
                        cur.push(n);
                    }
                }
                '#' if cur.is_empty() || cur.ends_with(char::is_whitespace) => {
                    while chars.peek().is_some_and(|n| *n != '\n') {
                        chars.next();
                    }
                }
                ';' | '\n' | '|' | '`' | ')' | '(' => push(&mut cur, &mut out),
                '&' => {
                    if cur.ends_with('>') || chars.peek() == Some(&'>') {
                        cur.push(c);
                    } else {
                        push(&mut cur, &mut out);
                    }
                }
                '$' if chars.peek() == Some(&'(') => {
                    chars.next();
                    push(&mut cur, &mut out);
                }
                _ => cur.push(c),
            },
        }
    }
    push(&mut cur, &mut out);
    out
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

/// 去掉 `FOO=1`、`env`、`command`、`nohup`、`sudo`、`xargs` 这类前缀，返回真正的命令词
fn strip_wrappers(words: &[String]) -> Vec<String> {
    let mut i = 0;
    while i < words.len() {
        let w = words[i].as_str();
        let b = base(w);
        if w.contains('=')
            && !w.starts_with('-')
            && !w.starts_with('=')
            && i < words.len() - 1
            && !w.contains('/')
        {
            i += 1;
        } else if matches!(
            w,
            "do" | "then" | "else" | "elif" | "if" | "while" | "until" | "!" | "{"
        ) {
            i += 1;
        } else if matches!(
            b,
            "sudo"
                | "doas"
                | "env"
                | "command"
                | "exec"
                | "nohup"
                | "time"
                | "nice"
                | "builtin"
                | "caffeinate"
        ) {
            i += 1;
            while i < words.len() && words[i].starts_with('-') {
                i += 1;
            }
        } else if b == "xargs" {
            i += 1;
            while i < words.len() && words[i].starts_with('-') {
                if matches!(words[i].as_str(), "-I" | "-n" | "-P" | "-L" | "-d" | "-E") {
                    i += 1;
                }
                i += 1;
            }
        } else {
            break;
        }
    }
    words[i.min(words.len())..].to_vec()
}

fn has(words: &[String], flag: &str) -> bool {
    words.iter().any(|w| w == flag)
}

/// `git -C 目录 push` 这类：跳过全局选项，返回（子命令，后面的参数）
fn git_sub(args: &[String]) -> (&str, &[String]) {
    let mut i = 0;
    while i < args.len() {
        let w = args[i].as_str();
        if matches!(w, "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace") {
            i += 2;
        } else if w.starts_with('-') {
            i += 1;
        } else {
            return (w, &args[i + 1..]);
        }
    }
    ("", &[])
}

/// git 的高危：推送、改历史；`git clean -x`（连被忽略的一起删）。临时起别名的（`git -c alias.p=push p`）看不出，按推送算
fn git_risk(args: &[String]) -> Option<Kind> {
    if args
        .windows(2)
        .any(|w| w[0] == "-c" && w[1].to_ascii_lowercase().starts_with("alias."))
        || args
            .iter()
            .any(|w| w.to_ascii_lowercase().starts_with("--config-env=alias."))
    {
        return Some(Kind::History);
    }
    let (sub, rest) = git_sub(args);
    let history = match sub {
        "push" | "rebase" | "filter-branch" | "filter-repo" | "replace" | "update-ref" => true,
        "reset" => has(rest, "--hard") || has(rest, "--merge") || has(rest, "--keep"),
        "branch" => {
            has(rest, "-D")
                || (has(rest, "--delete") && has(rest, "--force"))
                || has(rest, "-f")
                || has(rest, "--force")
        }
        "commit" => has(rest, "--amend"),
        "tag" => has(rest, "-d") || has(rest, "--delete") || has(rest, "-f"),
        "stash" => rest.first().is_some_and(|w| w == "drop" || w == "clear"),
        "reflog" => rest.first().is_some_and(|w| w == "expire" || w == "delete"),
        "gc" => rest.iter().any(|w| w.starts_with("--prune")),
        _ => false,
    };
    if history {
        return Some(Kind::History);
    }
    let ignored = |w: &String| {
        w.starts_with('-') && !w.starts_with("--") && (w.contains('x') || w.contains('X'))
    };
    (sub == "clean" && rest.iter().any(ignored)).then_some(Kind::Wipe)
}

const FIND_EXEC: [&str; 4] = ["-exec", "-execdir", "-ok", "-okdir"];
const SHELLS: [&str; 6] = ["sh", "bash", "zsh", "dash", "fish", "ksh"];

/// 删东西的命令删的是哪些（`None`：不是删东西的命令）
fn delete_targets(cmd: &str, args: &[String]) -> Option<Vec<String>> {
    let operands = |a: &[String]| -> Vec<String> {
        let mut out = Vec::new();
        let mut all = false;
        for w in a {
            if all || !w.starts_with('-') || w == "-" {
                out.push(w.clone());
            } else if w == "--" {
                all = true;
            }
        }
        out
    };
    match cmd {
        "rm" | "rmdir" | "unlink" | "shred" | "srm" | "trash" => Some(operands(args)),
        "find" => {
            let deletes = has(args, "-delete")
                || args.windows(2).any(|w| {
                    FIND_EXEC.contains(&w[0].as_str())
                        && matches!(base(&w[1]), "rm" | "rmdir" | "unlink" | "shred")
                });
            let starts: Vec<String> = args
                .iter()
                .take_while(|w| !w.starts_with('-') && *w != "(" && *w != "!")
                .cloned()
                .collect();
            deletes.then(|| {
                if starts.is_empty() {
                    vec![".".to_string()]
                } else {
                    starts
                }
            })
        }
        "rsync" if args.iter().any(|w| w.starts_with("--delete")) => {
            Some(operands(args).last().cloned().into_iter().collect())
        }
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
    /// 这个路径（绝对）被快照忽略着（被 .gitignore 忽略、不是构建缓存目录）
    pub ignored: &'a dyn Fn(&Path) -> bool,
}

/// 一个删的目标是不是救不回来的
fn wipes(target: &str, cwd: &Path, s: &Scope) -> bool {
    let t = target.trim_end_matches('/');
    // `~`、`$HOME`：命令的 HOME 是 Pith 给的临时文件夹，不算
    if t.starts_with('$') || t.starts_with('~') || t.is_empty() {
        return false;
    }
    let abs = if t.starts_with('/') {
        PathBuf::from(t)
    } else {
        cwd.join(t)
    };
    let Some(abs) = normalize(&abs) else {
        return false;
    };
    let glob = t == "*" || t.ends_with("/*") || t == ".*";
    for f in s.folders {
        if abs == *f || (glob && abs.parent() == Some(f.as_path())) || f.starts_with(&abs) {
            return true;
        }
        if let Ok(rel) = abs.strip_prefix(f) {
            if rel.components().any(|c| c.as_os_str() == ".git") {
                return true;
            }
            let build = rel
                .components()
                .any(|c| BUILD_DIRS.iter().any(|b| c.as_os_str() == *b));
            if !build && abs.exists() && (s.ignored)(&abs) {
                return true;
            }
        }
    }
    false
}

/// 看一条命令
pub fn assess(command: &str, s: &Scope) -> Vec<Risk> {
    let mut out: Vec<Risk> = Vec::new();
    let mut add = |kind: Kind, segment: &str| {
        if !out.iter().any(|r| r.kind == kind) {
            out.push(Risk {
                kind,
                segment: segment.to_string(),
            });
        }
    };
    let mut cwd = s.cwd.to_path_buf();
    for segment in segments(command) {
        let w = words(&segment);
        let cmd_words = strip_wrappers(&w);
        let Some(first) = cmd_words.first() else {
            continue;
        };
        let cmd = base(first).to_string();
        let args = &cmd_words[1..];
        if cmd == "cd" || cmd == "pushd" {
            if let Some(dir) = args.iter().find(|a| !a.starts_with('-')) {
                if dir.starts_with('/') {
                    cwd = PathBuf::from(dir);
                } else if !dir.starts_with('$') && !dir.starts_with('~') {
                    cwd = normalize(&cwd.join(dir)).unwrap_or(cwd);
                }
            }
            continue;
        }
        if SHELLS.contains(&cmd.as_str())
            && let Some(pos) = args.iter().position(|a| {
                a == "-c" || (a.starts_with('-') && !a.starts_with("--") && a.contains('c'))
            })
            && let Some(inner) = args.get(pos + 1)
        {
            for r in assess(inner, &Scope { cwd: &cwd, ..*s }) {
                add(r.kind, &r.segment);
            }
        }
        if cmd == "eval" {
            for r in assess(&args.join(" "), &Scope { cwd: &cwd, ..*s }) {
                add(r.kind, &r.segment);
            }
        }
        if let Some(targets) = delete_targets(&cmd, args)
            && targets.iter().any(|t| wipes(t, &cwd, s))
        {
            add(Kind::Wipe, &segment);
        }
        if cmd == "git"
            && let Some(kind) = git_risk(args)
        {
            add(kind, &segment);
        }
    }
    out
}

/// 只往前加东西的提交：整条命令只有 `git add`、`git commit`（不带 `--amend`），加上 `cd`、`echo` 和只读的
/// `git status / diff / log / show / rev-parse / ls-files`。这一条放进能写 `.git` 的沙箱（`config`、`hooks`、`info` 照样不能写）。
/// 不认的写法一律不算：命令替换只认 `$(cat <<'EOF' … EOF)` 写提交说明的，重定向只认丢到 `/dev/null`、`2>&1`，
/// git 的全局选项只认 `-C`、`--no-pager`。
pub fn plain_commit(command: &str) -> bool {
    let mut rest = String::new();
    let mut lines = command.lines();
    while let Some(line) = lines.next() {
        let Some(at) = line.find("<<") else {
            rest.push_str(line);
            rest.push('\n');
            continue;
        };
        let (head, from_cat) = match line.find("$(cat <<") {
            Some(c) if c + 6 == at => (&line[..c], true),
            _ => (&line[..at], false),
        };
        if !from_cat
            && segments(head)
                .last()
                .is_none_or(|s| words(s).first().map(String::as_str) != Some("git"))
        {
            return false;
        }
        let Some(delim) = heredoc_word(&line[at..]) else {
            return false;
        };
        loop {
            match lines.next() {
                None => return false,
                Some(l) if l.trim() == delim => break,
                Some(l) if l.contains("$(") || l.contains('`') => return false,
                Some(_) => {}
            }
        }
        rest.push_str(head);
        if from_cat {
            let Some(close) = lines
                .next()
                .map(str::trim_start)
                .and_then(|n| n.strip_prefix(')'))
            else {
                return false;
            };
            rest.push_str("MSG");
            rest.push_str(close);
        }
        rest.push('\n');
    }
    if ["$(", "`", "<(", ">("].iter().any(|s| rest.contains(s)) {
        return false;
    }
    let mut commits = false;
    for segment in segments(&rest) {
        if !quiet_redirects(&segment) {
            return false;
        }
        let w: Vec<String> = words(&segment)
            .into_iter()
            .filter(|w| !w.contains('>'))
            .collect();
        match w.first().map(String::as_str) {
            Some("cd" | "echo" | "true") => {}
            Some("git") => match plain_git(&w[1..]) {
                Some(writes) => commits |= writes,
                None => return false,
            },
            _ => return false,
        }
    }
    commits
}

fn heredoc_word(tail: &str) -> Option<&str> {
    let t = tail.strip_prefix("<<").filter(|t| !t.starts_with('<'))?;
    let word = t
        .trim_start_matches('-')
        .trim()
        .trim_matches(|c| c == '\'' || c == '"');
    (!word.is_empty()
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-'))
    .then_some(word)
}

fn plain_git(args: &[String]) -> Option<bool> {
    let mut i = 0;
    while let Some(w) = args.get(i) {
        match w.as_str() {
            "-C" => i += 2,
            "--no-pager" | "-P" => i += 1,
            w if w.starts_with('-') => return None,
            _ => break,
        }
    }
    let rest = args.get(i + 1..).unwrap_or_default();
    if rest.iter().any(|a| {
        a.starts_with("--output")
            || a.starts_with("--exec")
            || a == "--amend"
            || a.starts_with("--fixup=amend")
            || a.starts_with("--fixup=reword")
    }) {
        return None;
    }
    match args.get(i)?.as_str() {
        "add" | "commit" => Some(true),
        "status" | "diff" | "log" | "show" | "rev-parse" | "ls-files" => Some(false),
        _ => None,
    }
}

/// 这一段引号外的重定向都只是丢掉输出（`>/dev/null`、`2>&1`、`&>/dev/null`）
fn quiet_redirects(segment: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut bare = String::new();
    for c in segment.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None => bare.push(c),
        }
    }
    let w: Vec<&str> = bare.split_whitespace().collect();
    let mut i = 0;
    while i < w.len() {
        let t = w[i];
        if let Some(at) = t.find('>') {
            let target = &t[at + 1..];
            let target = target.trim_start_matches('>');
            let ok = |x: &str| x == "/dev/null" || x == "&1" || x == "&2";
            if target.is_empty() {
                if !w.get(i + 1).is_some_and(|n| ok(n)) {
                    return false;
                }
                i += 1;
            } else if !ok(target) {
                return false;
            }
        } else if t.contains('<') {
            return false;
        }
        i += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(cmd: &str, root: &Path) -> Vec<Kind> {
        let folders = vec![root.to_path_buf()];
        let ignored = |p: &Path| p.ends_with("secret.db") || p.ends_with("materials");
        assess(
            cmd,
            &Scope {
                cwd: root,
                folders: &folders,
                ignored: &ignored,
            },
        )
        .into_iter()
        .map(|r| r.kind)
        .collect()
    }

    #[test]
    fn history_and_pushes_are_caught() {
        let root = Path::new("/p/proj");
        for cmd in [
            "git push",
            "git -C . push origin main",
            "cd x && git rebase -i HEAD~3",
            "git reset --hard HEAD~1",
            "git commit --amend -m x",
            "git branch -D old",
            "sh -c 'git push'",
            "git -c alias.p=push p",
            "echo hi; git push --force",
        ] {
            assert_eq!(check(cmd, root), vec![Kind::History], "{cmd}");
        }
        for cmd in [
            "git status",
            "git add -A && git commit -m x",
            "git diff",
            "git log --oneline",
            "git checkout -b x",
        ] {
            assert!(check(cmd, root).is_empty(), "{cmd}");
        }
    }

    #[test]
    fn wiping_the_project_git_or_ignored_files_is_caught() {
        let dir = crate::db::tests::temp_dir("risk-wipe");
        let root = dir.canonicalize().unwrap();
        std::fs::create_dir_all(root.join("materials")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/x")).unwrap();
        std::fs::write(root.join("secret.db"), "x").unwrap();
        let r = root.display().to_string();
        for cmd in [
            format!("rm -rf {r}"),
            "rm -rf .git".into(),
            "rm -rf ./*".into(),
            "cd sub && rm -rf ..".into(),
            "rm -rf materials".into(),
            "rm secret.db".into(),
            "git clean -fdx".into(),
            format!("find {r} -delete"),
            "bash -c 'rm -rf .git'".into(),
        ] {
            assert_eq!(check(&cmd, &root), vec![Kind::Wipe], "{cmd}");
        }
        for cmd in [
            "rm -rf node_modules",
            "rm -rf build out.txt",
            "rm a.txt",
            "rm -rf $TMPDIR/x",
            "rm -rf ~/cache",
            "git clean -fd",
            "find . -name '*.pyc' -print",
        ] {
            assert!(check(cmd, &root).is_empty(), "{cmd}");
        }
    }

    #[test]
    fn only_add_and_commit_count_as_plain_commits() {
        for ok in [
            "git add -A && git commit -m \"v1.0.0: fix some problems\"",
            "cd sub && git add src/a.rs && git status --short && git commit -m 'x' 2>&1",
            "git add -A && git commit -m \"$(cat <<'EOF'\nv1.0.0: x\n\nbody\nEOF\n)\" && git log --oneline -1",
            "git commit -am 'a > b' >/dev/null",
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
        ] {
            assert!(!plain_commit(bad), "{bad}");
        }
    }
}
