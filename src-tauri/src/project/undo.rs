//! 快照和「撤销这一回」。源自 Peck 的 `snapshot.rs`、`harness/extras.rs`，照 Pith 改写。
//!
//! - **影子仓库**：每个能改的文件夹一份 bare 仓库，放在 `数据目录/snapshots/<项目 uid>/<文件夹的摘要>/`，用
//!   `GIT_DIR=影子仓库`、`GIT_WORK_TREE=文件夹` 拍，项目自己的 `.git`（index、提交、stash）一样都不碰。
//!   守项目的 `.gitignore`（每一层的）；另外不拍不可能是成果的缓存目录（[`CACHE_DIRS`]）、
//!   自带 `.git` 的子文件夹（嵌套仓库：git 只肯记一个指针，里面的文件拍不到）。什么算「不拍」只有 [`ignored`] 一处说了算。
//!   不读站主的全局 gitignore、不认项目的 `.gitattributes`（换行、filter 都不转，写回的字节和原来一样）。
//!   这一处不进每天的备份和整库导出。
//! - **一回**：这一回第一次要改文件（引擎改文件、撤销）之前拍「之前」（[`Recorder::ensure`]），
//!   这一回结束时拍「之后」（[`Recorder::finish`]），改了什么记进回答的 body（`undo`）。
//! - **撤销**：改过的文件回到「之前」：改的和删的写回原样；这一回新建的**不删**，挪进 `数据目录/snapshots/<项目>/trash/<回>/`
//!   （从不拍的地方挪过来的认得出就挪回原处）；别的文件不动。撤销绝不删掉这一回开始之前就在盘上的东西：拍「之前」时把当时不拍的
//!   路径记一份（[`Pre`]），「之后」里落在这些路径上的「新文件」（这一回改了 `.gitignore` 才冒出来的）不算这一回新建的。
//!   做完以后这些文件又被别人改过（站主、外面的 Agent、后面几回），先列出来问站主（[`Undone::Conflict`]）。
//!   撤销之前也拍一份，撤销本身也能再撤销（算在那一回里）。
//! - **清理**：超过 30 天的引用、`trash/`、`pre/` 由 `sweep` 清掉；那一回再撤销交回 [`expired`]，一个文件都不动。
//! - 机器上没有能用的 `git`：不拍（[`available`] 为假，项目浮层里一个标记），回答下面没有「撤销」。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 快照从不拍的缓存目录（任何一层）：能重新生成、不可能是成果的。`dist/`、`build/`、`out/` 这类可能就是产出，
/// 只在项目自己的 `.gitignore` 忽略时才不拍
pub const CACHE_DIRS: [&str; 19] = [
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    "target",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".vite",
    ".cache",
    ".parcel-cache",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".gradle",
    "DerivedData",
    ".tox",
    ".ipynb_checkpoints",
];

/// 快照不拍的（除了项目的 .gitignore）：影子仓库的 `info/exclude`
pub fn excluded() -> Vec<String> {
    let mut v: Vec<String> = CACHE_DIRS.iter().map(|d| format!("{d}/")).collect();
    v.extend([".DS_Store".into(), "*.pith-*.tmp".into()]);
    v
}

/// 机器上的 git 能用（macOS 没装命令行工具时 `/usr/bin/git` 只会弹安装框）
pub fn available() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        Command::new("git")
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

/// 测试里要真的用 git：用不了就让测试不过（免得「全过」其实撤销、提交、清理一条都没测）；
/// 这台机器上确实没有的，设 `PITH_SKIP_GIT_TESTS=1` 才跳过
#[cfg(test)]
pub fn git_for_tests() -> bool {
    if std::env::var_os("PITH_SKIP_GIT_TESTS").is_some() {
        eprintln!("跳过：设了 PITH_SKIP_GIT_TESTS");
        return false;
    }
    assert!(available(), "要能用的 git 才能测（装 Xcode 命令行工具：xcode-select --install），或设 PITH_SKIP_GIT_TESTS=1 跳过。");
    true
}

/// 一个路径（绝对、在 `root` 里）快照不拍：被哪一层的 `.gitignore` 忽略着、在 [`excluded`] 里、或在自带 `.git` 的子文件夹里。
/// 引擎写回的提示（`write`）问这一处；规则和影子仓库拍的时候用的一样
pub fn ignored(root: &Path, path: &Path) -> bool {
    use ignore::Match;
    use ignore::gitignore::GitignoreBuilder;
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    if rel.as_os_str().is_empty() {
        return false;
    }
    let is_dir = path.is_dir();
    // 从深到浅：近的 .gitignore 说了算
    let mut dir = path.parent();
    while let Some(d) = dir {
        if !d.starts_with(root) {
            break;
        }
        if d != root && d.join(".git").exists() {
            return true;
        }
        let file = d.join(".gitignore");
        if file.is_file() {
            let mut b = GitignoreBuilder::new(d);
            let _ = b.add(&file);
            if let Ok(g) = b.build() {
                match g.matched_path_or_any_parents(path, is_dir) {
                    Match::Ignore(_) => return true,
                    Match::Whitelist(_) => return false,
                    Match::None => {}
                }
            }
        }
        if d == root {
            break;
        }
        dir = d.parent();
    }
    let mut b = GitignoreBuilder::new(root);
    for line in excluded() {
        let _ = b.add_line(None, &line);
    }
    b.build()
        .is_ok_and(|g| g.matched_path_or_any_parents(path, is_dir).is_ignore())
}

/// 找嵌套仓库时最多看这么多条目、这么深（大项目里不拖慢每条命令）
const NESTED_SCAN: usize = 20_000;
const NESTED_DEPTH: usize = 6;

/// 这个文件夹里自带 `.git` 的子文件夹（相对路径；根自己的不算，缓存目录里的不找，找到一个就不再往里走）
pub fn nested_repos(root: &Path) -> Vec<PathBuf> {
    let found: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let (sink, base) = (found.clone(), root.to_path_buf());
    let mut w = ignore::WalkBuilder::new(root);
    w.standard_filters(false)
        .max_depth(Some(NESTED_DEPTH))
        .filter_entry(move |e| {
            if e.depth() == 0 {
                return true;
            }
            if !e.file_type().is_some_and(|t| t.is_dir()) {
                return false;
            }
            let name = e.file_name().to_string_lossy();
            if name == ".git" || CACHE_DIRS.iter().any(|c| name == *c) {
                return false;
            }
            if e.path().join(".git").exists() {
                if let (Ok(rel), Ok(mut v)) = (e.path().strip_prefix(&base), sink.lock()) {
                    v.push(rel.to_path_buf());
                }
                return false;
            }
            true
        });
    for _ in w.build().take(NESTED_SCAN) {}
    let mut out = found.lock().map(|v| v.clone()).unwrap_or_default();
    out.sort();
    out
}

/// 一行 gitignore 规则：只匹配这一个相对路径（特殊字符转义）
fn exclude_line(rel: &Path) -> String {
    let mut out = String::from("/");
    for c in rel.to_string_lossy().chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '\\' | '!' | '#' | ' ') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('/');
    out
}

/// 一个文件夹的影子仓库
#[derive(Clone, Debug)]
pub struct Shadow {
    pub root: PathBuf,
    pub dir: PathBuf,
}

fn digest(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 改了的一个文件
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    /// 文件夹里的相对路径
    pub path: String,
    /// create（撤销时挪走）、modify、delete（撤销时写回）
    pub kind: String,
}

/// 拍「之前」那一刻快照不拍的东西（存在影子仓库的 `pre/<时刻>.json`）：撤销时靠它认出「本来就在」的
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Pre {
    /// 不拍的路径（相对；文件夹以 `/` 结尾，不往里列）
    pub ignored: Vec<String>,
    /// 其中不是缓存的那些文件：（相对路径, 大小）。最多 [`PRE_FILES`] 个
    pub files: Vec<(String, u64)>,
}

/// [`Pre::files`] 最多记这么多
const PRE_FILES: usize = 5000;

impl Pre {
    /// 这个路径当时就在不拍的地方
    pub fn covers(&self, path: &str) -> bool {
        self.ignored
            .iter()
            .any(|e| e == path || (e.ends_with('/') && path.starts_with(e.as_str())))
    }
}

static REFS: AtomicUsize = AtomicUsize::new(0);

impl Shadow {
    pub fn dir_of(data: &Path, project: &str, root: &Path) -> PathBuf {
        data.join("snapshots")
            .join(project)
            .join(digest(&root.to_string_lossy()))
    }

    pub fn open(data: &Path, project: &str, root: &Path) -> Result<Shadow, String> {
        if !root.is_dir() {
            return Err(format!("{} 不在了。", root.display()));
        }
        let dir = Self::dir_of(data, project, root);
        std::fs::create_dir_all(&dir).map_err(|e| format!("建不了快照的文件夹：{e}"))?;
        let s = Shadow {
            root: root.to_path_buf(),
            dir,
        };
        if !s.dir.join("HEAD").exists() {
            let out = Command::new("git")
                .args(["init", "--bare", "-q"])
                .arg(&s.dir)
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .output()
                .map_err(|e| format!("git 起不来：{e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "建不了快照：{}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            for (k, v) in [
                ("core.quotepath", "false"),
                ("core.autocrlf", "false"),
                ("gc.auto", "0"),
                ("core.fsmonitor", "false"),
            ] {
                let _ = s.git().args(["config", k, v]).output();
            }
        }
        let _ = std::fs::create_dir_all(s.dir.join("info"));
        s.write_exclude(&[]);
        // 项目的 .gitattributes 不算数（info/attributes 最优先）：不转换行、不过 filter，写回的字节和原来一样
        let _ = std::fs::write(
            s.dir.join("info/attributes"),
            "* -text -filter -ident -eol -working-tree-encoding\n",
        );
        Ok(s)
    }

    fn write_exclude(&self, nested: &[PathBuf]) {
        let mut lines = excluded();
        lines.extend(nested.iter().map(|n| exclude_line(n)));
        let _ = std::fs::write(self.dir.join("info/exclude"), lines.join("\n") + "\n");
    }

    fn git(&self) -> Command {
        let mut c = bare(&self.dir);
        c.current_dir(&self.root).env("GIT_WORK_TREE", &self.root);
        c
    }

    /// 这个对象（树）还在影子仓库里
    fn has(&self, id: &str) -> bool {
        !id.is_empty() && self.run(&["cat-file", "-e", &format!("{id}^{{tree}}")]).is_ok()
    }

    fn run(&self, args: &[&str]) -> Result<String, String> {
        let out = self
            .git()
            .args(args)
            .output()
            .map_err(|e| format!("git 起不来：{e}"))?;
        if !out.status.success() {
            return Err(format!(
                "快照出错（git {}）：{}",
                args.first().unwrap_or(&""),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// 拍一份：交回树的编号（留一个提交、一个 ref 钉住它）
    pub fn tree(&self, label: &str) -> Result<String, String> {
        self.tree_noting(label).map(|(t, _)| t)
    }

    /// 同 [`Shadow::tree`]，另交回没拍进去的嵌套仓库（相对路径）
    pub fn tree_noting(&self, label: &str) -> Result<(String, Vec<PathBuf>), String> {
        let _ = std::fs::remove_file(self.dir.join("index.lock"));
        let nested = nested_repos(&self.root);
        self.write_exclude(&nested);
        self.run(&["add", "-A"])?;
        let tree = self.run(&["write-tree"])?.trim().to_string();
        if tree.is_empty() {
            return Err("快照出错：没拍到。".into());
        }
        if let Ok(commit) = self.run(&["commit-tree", &tree, "-m", label]) {
            let name = format!(
                "refs/pith/{}-{}",
                now_ms(),
                REFS.fetch_add(1, Ordering::SeqCst)
            );
            let _ = self.run(&["update-ref", &name, commit.trim()]);
        }
        Ok((tree, nested))
    }

    /// 记下现在快照不拍的东西（拍「之前」的时候）
    fn record_pre(&self, at: u64) {
        let Ok(out) = self.run(&[
            "ls-files",
            "-o",
            "-i",
            "--exclude-standard",
            "--directory",
            "-z",
        ]) else {
            return;
        };
        let mut pre = Pre::default();
        for e in out.split('\0').filter(|s| !s.is_empty()) {
            pre.ignored.push(e.to_string());
            if pre.files.len() >= PRE_FILES {
                continue;
            }
            let full = self.root.join(e);
            if !e.ends_with('/') {
                if let Ok(m) = std::fs::symlink_metadata(&full)
                    && m.is_file()
                {
                    pre.files.push((e.to_string(), m.len()));
                }
                continue;
            }
            let name = Path::new(e.trim_end_matches('/'))
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if CACHE_DIRS.iter().any(|c| name == *c) || full.join(".git").exists() {
                continue;
            }
            let mut w = ignore::WalkBuilder::new(&full);
            w.standard_filters(false);
            for entry in w.build().flatten().take(PRE_FILES) {
                if pre.files.len() >= PRE_FILES {
                    break;
                }
                if entry.file_type().is_some_and(|t| t.is_file())
                    && let (Ok(rel), Ok(m)) = (entry.path().strip_prefix(&self.root), entry.metadata())
                {
                    pre.files.push((rel.to_string_lossy().into_owned(), m.len()));
                }
            }
        }
        let dir = self.dir.join("pre");
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(text) = serde_json::to_string(&pre) {
            let _ = std::fs::write(dir.join(format!("{at}.json")), text);
        }
    }

    /// 那一回拍「之前」时记的（旧的回答没有：空的）
    pub fn pre(&self, at: u64) -> Pre {
        std::fs::read_to_string(self.dir.join("pre").join(format!("{at}.json")))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// 两份之间改了哪些
    pub fn changes(&self, before: &str, after: &str) -> Result<Vec<Change>, String> {
        if before == after {
            return Ok(Vec::new());
        }
        let out = self.run(&["diff", "--no-renames", "--name-status", "-z", before, after])?;
        let mut it = out.split('\0').filter(|s| !s.is_empty());
        let mut v = Vec::new();
        while let (Some(status), Some(path)) = (it.next(), it.next()) {
            let kind = match status.chars().next() {
                Some('A') => "create",
                Some('D') => "delete",
                _ => "modify",
            };
            v.push(Change {
                path: path.to_string(),
                kind: kind.into(),
            });
        }
        Ok(v)
    }

    /// 一回改了哪些：「之后」里冒出来、其实拍「之前」时就在不拍的地方的（这一回改了 `.gitignore`），不算这一回新建的
    pub fn round_changes(&self, before: &str, after: &str, at: u64) -> Result<Vec<Change>, String> {
        let pre = self.pre(at);
        Ok(self
            .changes(before, after)?
            .into_iter()
            .filter(|c| !(c.kind == "create" && pre.covers(&c.path)))
            .collect())
    }

    fn blob_at(&self, tree: &str, path: &str) -> Option<String> {
        self.run(&[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{tree}:{path}"),
        ])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    }

    fn blob_now(&self, path: &str) -> Option<String> {
        let full = self.root.join(path);
        // 软链接：树里存的是它指到哪，不是那个文件的内容
        if full.is_symlink() {
            use std::io::Write;
            use std::os::unix::ffi::OsStrExt;
            let target = std::fs::read_link(&full).ok()?;
            let mut child = self
                .git()
                .args(["hash-object", "--stdin"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;
            child.stdin.take()?.write_all(target.as_os_str().as_bytes()).ok()?;
            let out = child.wait_with_output().ok()?;
            return out
                .status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string());
        }
        if !full.is_file() {
            return None;
        }
        let out = self
            .git()
            .args(["hash-object", "--path", path, "--"])
            .arg(&full)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// 改过的文件现在和「之后」不一样了（别人又改过）
    pub fn drifted(&self, after: &str, changes: &[Change]) -> Vec<String> {
        changes
            .iter()
            .filter(|c| self.blob_now(&c.path) != self.blob_at(after, &c.path))
            .map(|c| c.path.clone())
            .collect()
    }

    /// 这一回新建的文件挪到哪（`snapshots/<项目>/trash/<回>/<文件夹的摘要>/`）
    fn trash_dir(&self, since: u64) -> PathBuf {
        let stamp = if since == 0 { now_ms() } else { since };
        let name = self.dir.file_name().map(PathBuf::from).unwrap_or_default();
        self.dir
            .parent()
            .unwrap_or(&self.dir)
            .join("trash")
            .join(stamp.to_string())
            .join(name)
    }

    /// 这几个文件回到 `tree` 的样子：改过、删掉的写回；新建的不删——从不拍的地方挪过来的（`pre` 里有同名同大小、原处现在没有的）
    /// 挪回原处，别的挪进 [`Shadow::trash_dir`]。新建的挪走以后空下来的文件夹，只删 `since`（拍「之前」的时刻，毫秒）以后建的：
    /// 本来就在的空文件夹（项目骨架的 `docs/`、`scripts/`）留着。交回给人看的说明（挪到了哪）
    pub fn restore(&self, tree: &str, changes: &[Change], since: u64, studio: Option<&crate::studio::Studio>) -> Result<Vec<String>, String> {
        let back: Vec<&str> = changes
            .iter()
            .filter(|c| c.kind != "create")
            .map(|c| c.path.as_str())
            .collect();
        for chunk in back.chunks(64) {
            let mut args = vec!["restore", "--source", tree, "--worktree", "--"];
            args.extend(chunk);
            self.run(&args)?;
        }
        let pre = self.pre(since);
        let trash = self.trash_dir(since);
        let (mut returned, mut trashed) = (Vec::new(), 0usize);
        for c in changes.iter().filter(|c| c.kind == "create") {
            let rel = Path::new(&c.path);
            if rel.is_absolute()
                || rel
                    .components()
                    .any(|x| !matches!(x, std::path::Component::Normal(_)))
            {
                continue;
            }
            let full = self.root.join(rel);
            if full.is_file() || full.is_symlink() {
                let size = std::fs::symlink_metadata(&full).map(|m| m.len()).unwrap_or(0);
                let home = pre.files.iter().find(|(p, n)| {
                    *n == size
                        && Path::new(p).file_name() == rel.file_name()
                        && !self.root.join(p).exists()
                        && reachable(&self.root, p, studio)
                });
                let to = match home {
                    Some((p, _)) => self.root.join(p),
                    None => free(&trash.join(rel)),
                };
                move_file(&full, &to).map_err(|e| format!("挪不走 {}：{e}", c.path))?;
                match home {
                    Some((p, _)) => returned.push(format!("{} → {p}", c.path)),
                    None => trashed += 1,
                }
            }
            let mut dir = full.parent();
            while let Some(d) = dir {
                if d == self.root
                    || !d.starts_with(&self.root)
                    || since == 0
                    || born_ms(d).is_none_or(|t| t < since)
                    || std::fs::remove_dir(d).is_err()
                {
                    break;
                }
                dir = d.parent();
            }
        }
        let mut notes = Vec::new();
        if !returned.is_empty() {
            notes.push(format!(
                "这一回从快照不拍的地方挪过来的文件挪回了原处：{}。",
                returned.join("、")
            ));
        }
        if trashed > 0 {
            notes.push(format!(
                "这一回新建的 {trashed} 个文件没有删，挪到了 {}。",
                trash.display()
            ));
        }
        Ok(notes)
    }
}

/// 不重名的位置（已经有了就加 `.2`、`.3`）
fn free(p: &Path) -> PathBuf {
    let mut out = p.to_path_buf();
    let mut n = 2;
    while out.exists() || out.is_symlink() {
        let mut name = p.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{n}"));
        out = p.with_file_name(name);
        n += 1;
    }
    out
}

/// 撤销要动的这个位置还在快照的文件夹里：文件夹本身和中间各层都不是软链接，真身在文件夹里，
/// 不在封着的 `Decks/` 和 Studio 自己的 `.pith` 里（文件本身是软链接的只挪链接，不跟过去）
fn reachable(root: &Path, rel: &str, studio: Option<&crate::studio::Studio>) -> bool {
    use crate::project::roots::{real, studio_private};
    let rel = Path::new(rel);
    if rel.is_absolute() || rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return false;
    }
    if !std::fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) {
        return false;
    }
    let mut dir = root.to_path_buf();
    for part in rel.parent().into_iter().flat_map(Path::components) {
        dir.push(part);
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return false,
            Err(_) => break,
        }
    }
    let full = root.join(rel);
    let Some(name) = full.file_name() else { return false };
    let real_full = real(full.parent().unwrap_or(root)).join(name);
    real_full.starts_with(real(root))
        && studio.is_none_or(|s| !s.in_decks(&real_full) && !studio_private(&real(&s.root), &real_full))
}

/// 挪一个文件（跨盘时复制再删）
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if from.is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(from)?, to)?;
    } else {
        std::fs::copy(from, to)?;
    }
    std::fs::remove_file(from)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// 建的时刻（毫秒）：系统给不出（有的文件系统没有）就是 None，撤销时不删这个文件夹
fn born_ms(p: &Path) -> Option<u64> {
    let t = std::fs::metadata(p).ok()?.created().ok()?;
    t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis() as u64)
}

/// 对着一个影子仓库跑 git（不带工作区）：不读站主的 git 配置、不跑钩子；[`Shadow`] 拍、撤销和清理（`sweep`）都从这里起
pub(crate) fn bare(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.env("GIT_DIR", dir)
        .env_remove("GIT_WORK_TREE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("GIT_AUTHOR_NAME", "Pith")
        .env("GIT_AUTHOR_EMAIL", "snapshot@pith.local")
        .env("GIT_COMMITTER_NAME", "Pith")
        .env("GIT_COMMITTER_EMAIL", "snapshot@pith.local")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .args([
            "-c",
            "core.quotepath=false",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.excludesFile=/dev/null",
            "-c",
            "core.hooksPath=/dev/null",
        ]);
    c
}

fn bare_run(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = bare(dir).current_dir(dir).args(args).output().map_err(|e| format!("git 起不来：{e}"))?;
    if !out.status.success() {
        return Err(format!("快照出错（git {}）：{}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// 影子仓库里钉快照的引用：（名字, 拍的时刻，毫秒）。时刻取名字里的（`refs/pith/<毫秒>-<序号>`，拍的时候写的，以后不变）；
/// 名字认不出的退回提交的时间；都没有的不交回（清理不碰）
pub fn pinned(dir: &Path) -> Result<Vec<(String, u64)>, String> {
    let out = bare_run(dir, &["for-each-ref", "--format=%(refname) %(committerdate:unix)", "refs/pith/"])?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let (name, date) = l.split_once(' ')?;
            let named = name.strip_prefix("refs/pith/")?.split('-').next()?.parse::<u64>().ok();
            let at = named.or_else(|| date.trim().parse::<u64>().ok().map(|s| s * 1000))?;
            Some((name.to_string(), at))
        })
        .collect())
}

/// 删掉这几个引用，再让 git 清掉没人指着的对象。`grace_until`（秒）以后才写的对象留着：
/// 同时有一回正在拍（接着开的一回拍「之前」不拿笔），它刚写、还没钉住的对象不能被清
pub fn unpin(dir: &Path, names: &[String], grace_until: u64) -> Result<(), String> {
    use std::io::Write;
    if names.is_empty() {
        return Ok(());
    }
    let mut child = bare(dir)
        .current_dir(dir)
        .args(["update-ref", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("git 起不来：{e}"))?;
    let lines: String = names.iter().map(|n| format!("delete {n}\n")).collect();
    child.stdin.take().ok_or("git 起不来。")?.write_all(lines.as_bytes()).map_err(|e| format!("git 起不来：{e}"))?;
    let out = child.wait_with_output().map_err(|e| format!("git 起不来：{e}"))?;
    if !out.status.success() {
        return Err(format!("快照出错（git update-ref）：{}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    bare_run(dir, &["reflog", "expire", "--expire=now", "--all"])?;
    bare_run(dir, &["gc", "-q", &format!("--prune=@{grace_until} +0000")])?;
    Ok(())
}

/// 那一回的快照已经被清理（`sweep`）清掉时撤销交回的话
pub fn expired() -> String {
    format!("这一回超过 {} 天，快照已经清掉，撤销不了。", super::sweep::KEEP_DAYS)
}

/// 一回里一个文件夹的前后
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub root: String,
    pub before: String,
    pub after: String,
    /// 拍「之前」的时刻（毫秒）；旧的回答没有：撤销时不删空文件夹
    #[serde(default)]
    pub at: u64,
}

/// 一回改了什么（存进回答的 body：`undo`）
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    pub project: String,
    pub folders: Vec<Folder>,
    /// 给站主看的：主文件夹里写相对路径，挂的文件夹写完整路径
    pub files: Vec<Change>,
    #[serde(default)]
    pub undone: bool,
}

/// 一回的快照：第一次要改文件之前拍「之前」，结束时拍「之后」
pub struct Recorder {
    data: PathBuf,
    project: String,
    /// 能改的文件夹（第一个是主文件夹）
    roots: Vec<PathBuf>,
    before: Mutex<Option<Vec<(Shadow, String, u64)>>>,
    /// 没拍成的、没拍进去的（给模型看一次，它会告诉站主）
    notes: Mutex<Vec<String>>,
}

impl Recorder {
    pub fn new(data: &Path, project: &str, roots: Vec<PathBuf>) -> Recorder {
        Recorder {
            data: data.to_path_buf(),
            project: project.into(),
            roots,
            before: Mutex::new(None),
            notes: Mutex::new(Vec::new()),
        }
    }

    fn note(&self, text: String) {
        if let Ok(mut n) = self.notes.lock() {
            n.push(text);
        }
    }

    /// 拍快照时出的状况（取走就清空）：哪个文件夹没拍成、哪些嵌套仓库不在快照里
    pub fn take_notes(&self) -> Vec<String> {
        self.notes
            .lock()
            .map(|mut n| std::mem::take(&mut *n))
            .unwrap_or_default()
    }

    /// 拍一个文件夹的「之前」（拍不了记一句，不挡着干活）
    fn shoot(&self, root: &Path) -> Option<(Shadow, String, u64)> {
        let s = match Shadow::open(&self.data, &self.project, root) {
            Ok(s) => s,
            Err(e) => {
                self.note(format!("{} 没拍成快照（{e}），这一回在这里的改动撤销不了。", root.display()));
                return None;
            }
        };
        let at = now_ms();
        match s.tree_noting("before") {
            Ok((tree, nested)) => {
                if !nested.is_empty() {
                    let names: Vec<String> = nested.iter().take(5).map(|n| n.to_string_lossy().into_owned()).collect();
                    self.note(format!(
                        "{}{} 自带 .git（嵌套的仓库），不在快照里：那里面的改动撤销不了。",
                        names.join("、"),
                        if nested.len() > names.len() { format!(" 等 {} 处", nested.len()) } else { String::new() }
                    ));
                }
                s.record_pre(at);
                Some((s, tree, at))
            }
            Err(e) => {
                self.note(format!("{} 没拍成快照（{e}），这一回在这里的改动撤销不了。", root.display()));
                None
            }
        }
    }

    /// 接着开的一回：「之前」照停下那一回的；那一回没改过的文件夹现在拍
    pub fn resume(&self, r: &Round) {
        let mut shots: Vec<(Shadow, String, u64)> = r
            .folders
            .iter()
            .filter_map(|f| {
                Shadow::open(&self.data, &self.project, Path::new(&f.root))
                    .ok()
                    .map(|s| (s, f.before.clone(), f.at))
            })
            .collect();
        if available() {
            for root in &self.roots {
                if !shots.iter().any(|(s, _, _)| s.root == *root)
                    && let Some(shot) = self.shoot(root)
                {
                    shots.push(shot);
                }
            }
        }
        if let Ok(mut b) = self.before.lock() {
            *b = Some(shots);
        }
    }

    /// 要改文件之前：这一回还没拍过就拍「之前」（拍不了不挡着干活，记进 [`Recorder::take_notes`]）
    pub fn ensure(&self) {
        if !available() {
            return;
        }
        let Ok(mut b) = self.before.lock() else {
            return;
        };
        if b.is_some() {
            return;
        }
        *b = Some(self.roots.iter().filter_map(|r| self.shoot(r)).collect());
    }

    /// 拍成了所在文件夹；该文件既能进「之后」，也未在「之前」被排除。
    /// 先 [`Recorder::ensure`]；没拍过、没拍成的盖不住
    pub fn covers(&self, path: &Path) -> bool {
        let Ok(b) = self.before.lock() else { return false };
        b.as_ref()
            .and_then(|shots| shots.iter().filter(|(s, _, _)| path.starts_with(&s.root)).max_by_key(|(s, _, _)| s.root.as_os_str().len()))
            .is_some_and(|(s, before, at)| {
                if ignored(&s.root, path) {
                    return false;
                }
                let rel = path.strip_prefix(&s.root).unwrap().to_string_lossy();
                !s.pre(*at).covers(&rel) || s.blob_at(before, &rel).is_some()
            })
    }

    /// 这一回到现在改了什么（没拍过「之前」、什么都没改：None）
    pub fn finish(&self) -> Option<Round> {
        let b = self.before.lock().ok()?;
        let shots = b.as_ref()?;
        let main = self.roots.first();
        let mut round = Round {
            project: self.project.clone(),
            ..Default::default()
        };
        for (s, before, at) in shots {
            let Ok(after) = s.tree("after") else { continue };
            let changes = s.round_changes(before, &after, *at).unwrap_or_default();
            if changes.is_empty() {
                continue;
            }
            for c in &changes {
                let shown = if Some(&s.root) == main {
                    c.path.clone()
                } else {
                    s.root.join(&c.path).to_string_lossy().into_owned()
                };
                round.files.push(Change {
                    path: shown,
                    kind: c.kind.clone(),
                });
            }
            round.folders.push(Folder {
                root: s.root.to_string_lossy().into_owned(),
                before: before.clone(),
                after,
                at: *at,
            });
        }
        (!round.files.is_empty()).then_some(round)
    }
}

// ---------- Studio 下别的文件夹（3.0.0：`Skills/`；3.1.0 的 `Notes/` 接着用） ----------

/// 项目以外的 Studio 文件夹拍快照用的钥匙（影子仓库在 `数据目录/snapshots/studio/<文件夹的摘要>/`）。项目照旧用项目 uid
pub const STUDIO: &str = "studio";
/// 这几处的改动记在哪（一行一回，新的在后面），最多留几回
const STUDIO_LOG: &str = "rounds.json";
const STUDIO_KEEP: usize = 200;

/// 改之前拍好的一份：改完调 [`StudioWrite::finish`] 拍「之后」、记下这一回
pub struct StudioWrite {
    data: PathBuf,
    shadow: Shadow,
    before: String,
    at: u64,
}

/// 这个文件夹能不能拍：在 Studio 里，不是原件、本机模型、命令行工具（`studio::SEALED`）
fn snappable(studio: &crate::studio::Studio, folder: &Path) -> bool {
    folder.starts_with(&studio.root) && folder != studio.root && !studio.in_decks(folder) && !studio.sealed().into_iter().any(|o| folder.starts_with(&o))
}

/// Pith 改 Studio 下一个文件夹里的文件之前拍一份（不挡着写：机器上没有 git 交回 None，拍不成交回错，调用方记一句照样写）
pub fn before_write(data: &Path, studio: &crate::studio::Studio, folder: &Path) -> Result<Option<StudioWrite>, String> {
    if !snappable(studio, folder) {
        return Err(format!("{} 不拍快照。", folder.display()));
    }
    if !available() {
        return Ok(None);
    }
    std::fs::create_dir_all(folder).map_err(|e| format!("建不了文件夹：{e}"))?;
    let shadow = Shadow::open(data, STUDIO, folder)?;
    let at = now_ms();
    let before = shadow.tree("before")?;
    shadow.record_pre(at);
    Ok(Some(StudioWrite { data: data.to_path_buf(), shadow, before, at }))
}

fn studio_log(data: &Path) -> PathBuf {
    data.join("snapshots").join(STUDIO).join(STUDIO_LOG)
}

fn read_log(data: &Path) -> Vec<Round> {
    std::fs::read(studio_log(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_log(data: &Path, rounds: &[Round]) -> Result<(), String> {
    let at = studio_log(data);
    let tmp = at.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::create_dir_all(at.parent().ok_or("位置不对")?).map_err(|e| format!("记不下这一回：{e}"))?;
    let body = serde_json::to_vec(rounds).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, body).and_then(|_| std::fs::rename(&tmp, &at)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("记不下这一回：{e}")
    })
}

#[cfg(test)]
thread_local! {
    pub(crate) static BEFORE_CAPTURE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = std::cell::RefCell::new(None);
}

impl StudioWrite {
    /// 写完了：拍「之后」，交回快照；日志由调用方记。
    pub(crate) fn capture(&self) -> Option<Round> {
        #[cfg(test)]
        BEFORE_CAPTURE.with(|hook| {
            if let Some(hook) = hook.borrow_mut().take() { hook(); }
        });
        let after = self.shadow.tree("after").ok()?;
        let changes = self.shadow.round_changes(&self.before, &after, self.at).unwrap_or_default();
        if changes.is_empty() {
            return None;
        }
        Some(Round {
            project: STUDIO.into(),
            folders: vec![Folder { root: self.shadow.root.to_string_lossy().into_owned(), before: self.before.clone(), after, at: self.at }],
            files: changes,
            undone: false,
        })
    }

    /// 核对实际拍下的字节，免得把站主同时保存的内容记成本次改动。
    pub(crate) fn captured_bytes(&self, round: &Round, path: &str, expected: &[u8]) -> bool {
        let Some(folder) = round.folders.first() else { return false };
        let Some(blob) = self.shadow.blob_at(&folder.after, path) else { return false };
        self.shadow.git().args(["cat-file", "blob", &blob]).output()
            .is_ok_and(|out| out.status.success() && out.stdout == expected)
    }

    /// 写完了：拍「之后」并记进文件夹的撤回记录。
    pub fn finish(self) -> Option<Round> {
        let round = self.capture()?;
        let mut log = read_log(&self.data);
        log.push(round.clone());
        let extra = log.len().saturating_sub(STUDIO_KEEP);
        log.drain(..extra);
        if let Err(e) = write_log(&self.data, &log) {
            eprintln!("{e}");
        }
        Some(round)
    }
}

/// 撤销这个文件夹最近一回 Pith 的改动（`Skills/` 里存、删技能）。之后又被改过的先交回来问站主，`force` 才照样撤销
pub fn undo_last(data: &Path, studio: Option<&crate::studio::Studio>, folder: &Path, force: bool) -> Result<Undone, String> {
    let mut log = read_log(data);
    let root = folder.to_string_lossy();
    let i = log.iter().rposition(|r| !r.undone && r.folders.iter().any(|f| f.root == root)).ok_or("这里没有能撤销的改动。")?;
    let done = undo(data, studio, &log[i], force)?;
    if matches!(done, Undone::Done(_)) {
        log[i].undone = true;
        write_log(data, &log)?;
    }
    Ok(done)
}

/// 撤销的结果
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undone {
    /// 回去了几个文件
    Done(usize),
    /// 做完以后又被改过的（显示路径）：问过站主才动
    Conflict(Vec<String>),
}

/// 撤销一回。`force`：别人又改过的也一起回去（站主答应了）
/// `studio`：现在的 Studio（撤销不动封着的 `Decks/`）；每个文件动之前按真身再核一遍还在快照的文件夹里，越界的那个不撤
pub fn undo(data: &Path, studio: Option<&crate::studio::Studio>, r: &Round, force: bool) -> Result<Undone, String> {
    undo_noting(data, studio, r, force).map(|(u, _)| u)
}

/// 同 [`undo`]，另交回给人看的说明（这一回新建的文件挪到了哪）
pub fn undo_noting(data: &Path, studio: Option<&crate::studio::Studio>, r: &Round, force: bool) -> Result<(Undone, Vec<String>), String> {
    if r.undone {
        return Err("这一回已经撤销过了。".into());
    }
    if !available() {
        return Err("这台机器上的 git 用不了，没有快照。".into());
    }
    let mut plan: Vec<(Shadow, &Folder, Vec<Change>)> = Vec::new();
    let (mut drifted, mut refused) = (Vec::new(), Vec::new());
    let main = r.folders.first().map(|f| PathBuf::from(&f.root));
    // 快照被清理清掉了（影子仓库整个没了、树不在了、超过保留天数的「之前」记录没了）：一个文件都不动
    let old = now_ms().saturating_sub(super::sweep::KEEP_DAYS * super::sweep::DAY_MS);
    for f in &r.folders {
        if !Shadow::dir_of(data, &r.project, Path::new(&f.root)).join("HEAD").is_file() {
            return Err(expired());
        }
        let s = Shadow::open(data, &r.project, Path::new(&f.root))?;
        let pre_gone = f.at != 0 && f.at < old && !s.dir.join("pre").join(format!("{}.json", f.at)).is_file();
        if !s.has(&f.before) || !s.has(&f.after) || pre_gone {
            return Err(expired());
        }
        let shown = |p: String| if Some(&s.root) == main.as_ref() && r.files.iter().any(|c| c.path == p) {
            p
        } else {
            s.root.join(&p).to_string_lossy().into_owned()
        };
        let (changes, out): (Vec<Change>, Vec<Change>) = s.round_changes(&f.before, &f.after, f.at)?
            .into_iter()
            .partition(|c| reachable(&s.root, &c.path, studio));
        refused.extend(out.into_iter().map(|c| shown(c.path)));
        for p in s.drifted(&f.after, &changes) {
            drifted.push(shown(p));
        }
        plan.push((s, f, changes));
    }
    let refusal = (!refused.is_empty()).then(|| format!("{} 已不在项目能改的文件夹里（或在受保护的 Decks 里），没撤。", refused.join("、")));
    if plan.iter().all(|(_, _, c)| c.is_empty()) && let Some(text) = refusal {
        return Err(text);
    }
    if !drifted.is_empty() && !force {
        return Ok((Undone::Conflict(drifted), Vec::new()));
    }
    let (mut n, mut notes) = (0, Vec::new());
    for (s, f, changes) in &plan {
        let _ = s.tree("before-undo");
        notes.extend(s.restore(&f.before, changes, f.at, studio)?);
        n += changes.len();
    }
    notes.extend(refusal);
    Ok((Undone::Done(n), notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// 撤销前按真身再核：新建的文件所在的文件夹换成指向 Decks 的软链接，那一个不撤（强制也不撤），别的照撤
    #[test]
    fn undo_refuses_files_whose_folder_now_points_into_decks() {
        if !git_for_tests() {
            return;
        }
        let data = crate::db::tests::temp_dir("undo-decks-data");
        let dir = crate::db::tests::temp_dir("undo-decks");
        let studio = crate::studio::Studio::new(dir.canonicalize().unwrap().join("Studio"));
        studio.ensure().unwrap();
        let root = studio.projects().join("P");
        write(&root, "keep.txt", "k\n");
        write(&studio.decks(), "A/A-v1.pptx", "deck");
        let swap = |sub: &str| {
            std::fs::remove_dir_all(root.join(sub)).unwrap();
            std::os::unix::fs::symlink(studio.decks().join("A"), root.join(sub)).unwrap();
        };
        // 只有越界的那一个：整回不撤，说清是哪个
        let rec = Recorder::new(&data, "p-decks", vec![root.clone()]);
        rec.ensure();
        write(&root, "sub/A-v1.pptx", "deck");
        let round = rec.finish().unwrap();
        swap("sub");
        for force in [false, true] {
            let err = undo(&data, Some(&studio), &round, force).unwrap_err();
            assert!(err.contains("sub/A-v1.pptx") && err.contains("没撤"), "{err}");
            assert_eq!(std::fs::read_to_string(studio.decks().join("A/A-v1.pptx")).unwrap(), "deck");
        }
        // 和别的文件一起：别的照撤，越界的写进说明
        let rec = Recorder::new(&data, "p-decks", vec![root.clone()]);
        rec.ensure();
        write(&root, "two/A-v1.pptx", "deck");
        write(&root, "other.txt", "o");
        let round = rec.finish().unwrap();
        swap("two");
        let (done, notes) = undo_noting(&data, Some(&studio), &round, true).unwrap();
        assert_eq!(done, Undone::Done(1));
        assert!(!root.join("other.txt").exists());
        assert!(notes.iter().any(|n| n.contains("two/A-v1.pptx") && n.contains("没撤")), "{notes:?}");
        assert_eq!(std::fs::read_to_string(studio.decks().join("A/A-v1.pptx")).unwrap(), "deck");
    }

    #[test]
    fn undo_brings_back_deleted_removes_created_and_restores_changed() {
        if !git_for_tests() {
            return;
        }
        let data = crate::db::tests::temp_dir("undo-data");
        let dir = crate::db::tests::temp_dir("undo-proj");
        let root = dir.canonicalize().unwrap();
        write(&root, "a.txt", "a\n");
        write(&root, "gone.txt", "keep me\n");
        write(&root, ".gitignore", "secret/\n");
        write(&root, "secret/x", "s");
        write(&root, "node_modules/m.js", "m");
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        let rec = Recorder::new(&data, "p1", vec![root.clone()]);
        assert!(rec.finish().is_none(), "没拍过之前");
        rec.ensure();
        write(&root, "a.txt", "changed\n");
        std::fs::remove_file(root.join("gone.txt")).unwrap();
        write(&root, "new/dir/b.txt", "new\n");
        write(&root, "scripts/check.sh", "true\n");
        write(&root, "node_modules/m.js", "m2");
        let round = rec.finish().unwrap();
        let mut files: Vec<(String, String)> = round
            .files
            .iter()
            .map(|c| (c.path.clone(), c.kind.clone()))
            .collect();
        files.sort();
        assert_eq!(
            files,
            vec![
                ("a.txt".into(), "modify".into()),
                ("gone.txt".into(), "delete".into()),
                ("new/dir/b.txt".into(), "create".into()),
                ("scripts/check.sh".into(), "create".into())
            ]
        );
        assert!(
            data.join("snapshots/p1").is_dir() && !root.join(".git").exists(),
            "快照在数据目录里，项目里没多东西"
        );
        assert_eq!(undo(&data, None, &round, false).unwrap(), Undone::Done(4));
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "a\n");
        assert_eq!(
            std::fs::read_to_string(root.join("gone.txt")).unwrap(),
            "keep me\n"
        );
        assert!(!root.join("new").exists());
        assert!(
            root.join("scripts").is_dir() && !root.join("scripts/check.sh").exists(),
            "本来就在的空文件夹留着"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("node_modules/m.js")).unwrap(),
            "m2",
            "不拍的不动"
        );
    }

    /// 审核 D1 例一：从不拍的地方（`.gitignore` 里的 `raw/`）挪进来的文件，撤销时挪回原处，不删；这一回真新建的挪进 trash，也不删
    #[test]
    fn undo_moves_a_file_back_to_the_unsnapped_place_it_came_from() {
        if !git_for_tests() {
            return;
        }
        let data = crate::db::tests::temp_dir("undo-d1a-data");
        let dir = crate::db::tests::temp_dir("undo-d1a-proj");
        let root = dir.canonicalize().unwrap();
        write(&root, ".gitignore", "raw/\n");
        write(&root, "raw/a.pdf", "%PDF-1.7 bytes");
        write(&root, "papers/keep.md", "k");
        let rec = Recorder::new(&data, "p-d1a", vec![root.clone()]);
        rec.ensure();
        std::fs::rename(root.join("raw/a.pdf"), root.join("papers/a.pdf")).unwrap();
        write(&root, "notes.md", "new");
        let round = rec.finish().unwrap();
        let mut files: Vec<(String, String)> = round.files.iter().map(|c| (c.path.clone(), c.kind.clone())).collect();
        files.sort();
        assert_eq!(files, vec![("notes.md".into(), "create".into()), ("papers/a.pdf".into(), "create".into())]);
        let (done, notes) = undo_noting(&data, None, &round, false).unwrap();
        assert_eq!(done, Undone::Done(2));
        assert_eq!(std::fs::read_to_string(root.join("raw/a.pdf")).unwrap(), "%PDF-1.7 bytes", "挪回了原处");
        assert!(!root.join("papers/a.pdf").exists() && root.join("papers/keep.md").exists());
        assert!(!root.join("notes.md").exists());
        let trashed: Vec<PathBuf> = ignore::WalkBuilder::new(data.join("snapshots/p-d1a/trash"))
            .standard_filters(false)
            .build()
            .flatten()
            .filter(|e| e.file_name() == "notes.md")
            .map(|e| e.into_path())
            .collect();
        assert_eq!(trashed.len(), 1, "新建的挪进了 trash，没删");
        assert_eq!(std::fs::read_to_string(&trashed[0]).unwrap(), "new");
        assert!(notes.iter().any(|n| n.contains("raw/a.pdf")) && notes.iter().any(|n| n.contains("trash")), "{notes:?}");
    }

    /// 审核 D1 例二：这一回从 `.gitignore` 里删掉 `data/`，`data/` 里本来就在的文件不算这一回新建的，撤销不碰它们
    #[test]
    fn undo_after_a_gitignore_change_keeps_files_that_were_already_there() {
        if !git_for_tests() {
            return;
        }
        let data = crate::db::tests::temp_dir("undo-d1b-data");
        let dir = crate::db::tests::temp_dir("undo-d1b-proj");
        let root = dir.canonicalize().unwrap();
        write(&root, ".gitignore", "data/\n");
        write(&root, "data/x.csv", "1,2\n");
        write(&root, "data/deep/y.csv", "3,4\n");
        write(&root, "a.txt", "a");
        let rec = Recorder::new(&data, "p-d1b", vec![root.clone()]);
        rec.ensure();
        write(&root, ".gitignore", "*.log\n");
        let round = rec.finish().unwrap();
        let files: Vec<(String, String)> = round.files.iter().map(|c| (c.path.clone(), c.kind.clone())).collect();
        assert_eq!(files, vec![(".gitignore".into(), "modify".into())], "data/ 里本来就在的不算新建");
        assert_eq!(undo(&data, None, &round, false).unwrap(), Undone::Done(1));
        assert_eq!(std::fs::read_to_string(root.join(".gitignore")).unwrap(), "data/\n");
        assert_eq!(std::fs::read_to_string(root.join("data/x.csv")).unwrap(), "1,2\n");
        assert_eq!(std::fs::read_to_string(root.join("data/deep/y.csv")).unwrap(), "3,4\n");
    }

    /// 审核 D5、D6：名字里带通配字符的照字面认；CRLF、`.gitattributes` 的转换都不做，写回的字节和原来一样
    #[test]
    fn undo_restores_exact_bytes_and_literal_names() {
        if !git_for_tests() {
            return;
        }
        let data = crate::db::tests::temp_dir("undo-d56-data");
        let dir = crate::db::tests::temp_dir("undo-d56-proj");
        let root = dir.canonicalize().unwrap();
        write(&root, ".gitattributes", "* text=auto eol=lf\n*.txt ident\n");
        write(&root, "crlf.txt", "line1\r\nline2 $Id$\r\n");
        write(&root, "a[1].txt", "bracket");
        write(&root, "a1.txt", "plain");
        write(&root, "*.md", "star");
        write(&root, "x.md", "x");
        let rec = Recorder::new(&data, "p-d56", vec![root.clone()]);
        rec.ensure();
        write(&root, "crlf.txt", "changed\n");
        write(&root, "a[1].txt", "bracket changed");
        write(&root, "a1.txt", "plain changed");
        std::fs::remove_file(root.join("*.md")).unwrap();
        let round = rec.finish().unwrap();
        // x.md 不是这一回改的：之后别人改了它，撤销（写回 `*.md`）不能碰它
        write(&root, "x.md", "x untouched by the round");
        assert_eq!(undo(&data, None, &round, false).unwrap(), Undone::Done(4));
        assert_eq!(std::fs::read(root.join("crlf.txt")).unwrap(), b"line1\r\nline2 $Id$\r\n", "字节原样");
        assert_eq!(std::fs::read_to_string(root.join("a[1].txt")).unwrap(), "bracket");
        assert_eq!(std::fs::read_to_string(root.join("a1.txt")).unwrap(), "plain");
        assert_eq!(std::fs::read_to_string(root.join("*.md")).unwrap(), "star");
        assert_eq!(std::fs::read_to_string(root.join("x.md")).unwrap(), "x untouched by the round", "通配没配到别的文件");
    }

    /// 审核 D4：自带 `.git` 的子文件夹不在快照里，拍的时候说一声，别的照拍
    #[test]
    fn nested_repos_are_left_out_and_noted() {
        if !git_for_tests() {
            return;
        }
        let data = crate::db::tests::temp_dir("undo-d4-data");
        let dir = crate::db::tests::temp_dir("undo-d4-proj");
        let root = dir.canonicalize().unwrap();
        write(&root, "a.txt", "a");
        // 没有提交的空仓库：以前 `git add -A` 会整个失败
        std::fs::create_dir_all(root.join("vendor/x")).unwrap();
        let ok = Command::new("git").args(["init", "-q"]).current_dir(root.join("vendor/x")).status().unwrap();
        assert!(ok.success());
        write(&root, "vendor/x/lib.rs", "v");
        let rec = Recorder::new(&data, "p-d4", vec![root.clone()]);
        rec.ensure();
        let notes = rec.take_notes();
        assert!(notes.iter().any(|n| n.contains("vendor/x") && n.contains("嵌套")), "{notes:?}");
        assert!(ignored(&root, &root.join("vendor/x/lib.rs")));
        write(&root, "a.txt", "b");
        write(&root, "vendor/x/lib.rs", "w");
        let round = rec.finish().unwrap();
        assert_eq!(round.files, vec![Change { path: "a.txt".into(), kind: "modify".into() }]);
        // 拍过的都有 ref 钉着（D7）
        let s = Shadow::open(&data, "p-d4", &root).unwrap();
        assert!(s.run(&["for-each-ref", "refs/pith/"]).unwrap().lines().count() >= 2);
    }

    #[test]
    fn changes_made_after_the_round_are_asked_about_first() {
        if !git_for_tests() {
            return;
        }
        let data = crate::db::tests::temp_dir("undo-data2");
        let dir = crate::db::tests::temp_dir("undo-proj2");
        let root = dir.canonicalize().unwrap();
        write(&root, "a.txt", "a\n");
        let rec = Recorder::new(&data, "p2", vec![root.clone()]);
        rec.ensure();
        write(&root, "a.txt", "round\n");
        let round = rec.finish().unwrap();
        write(&root, "a.txt", "someone else\n");
        assert_eq!(
            undo(&data, None, &round, false).unwrap(),
            Undone::Conflict(vec!["a.txt".into()])
        );
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "someone else\n",
            "没问过不动"
        );
        assert_eq!(undo(&data, None, &round, true).unwrap(), Undone::Done(1));
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "a\n");
    }

    #[test]
    fn ignored_paths_follow_gitignore_and_the_exclusions() {
        let dir = crate::db::tests::temp_dir("undo-ign");
        let root = dir.canonicalize().unwrap();
        write(&root, ".gitignore", "*.db\nout/\n");
        write(&root, "x.db", "");
        write(&root, "out/a", "");
        assert!(
            ignored(&root, &root.join("x.db"))
                && ignored(&root, &root.join("out"))
                && ignored(&root, &root.join("node_modules/a.js"))
        );
        assert!(!ignored(&root, &root.join("a.txt")));
    }

    /// 快照盖不盖得住：拍成了的文件夹里、不被忽略的才算；没拍过、文件夹外的不算
    #[test]
    fn the_recorder_says_which_files_its_snapshot_covers() {
        if !git_for_tests() {
            return;
        }
        let data = crate::db::tests::temp_dir("undo-cover-data");
        let dir = crate::db::tests::temp_dir("undo-cover");
        let other = crate::db::tests::temp_dir("undo-cover-other");
        let root = dir.canonicalize().unwrap();
        write(&root, ".gitignore", "out/\n");
        write(&root, "a.txt", "a");
        write(&root, "out/r.docx", "r");
        let rec = Recorder::new(&data, "p-cover", vec![root.clone()]);
        assert!(!rec.covers(&root.join("a.txt")), "还没拍");
        rec.ensure();
        assert!(rec.covers(&root.join("a.txt")) && rec.covers(&root.join("new/b.txt")));
        assert!(!rec.covers(&root.join("out/r.docx")), "被忽略的");
        write(&root, ".gitignore", "");
        assert!(!rec.covers(&root.join("out/r.docx")), "拍之前时忽略的原件仍盖不住");
        assert!(rec.covers(&root.join("a.txt")) && rec.covers(&root.join("new/b.txt")));
        assert!(!rec.covers(&other.canonicalize().unwrap().join("x.txt")), "不在拍的文件夹里");
    }
}
