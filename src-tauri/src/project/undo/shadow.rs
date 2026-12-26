//! 影子仓库：排除规则、拍快照、差异、恢复与引用清理。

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

/// 钉进小树里的一份内容
pub(super) enum Blob<'a> {
    New(&'a [u8]),
    /// 影子仓库里已有的，编号
    Kept(String),
}

#[cfg(test)]
thread_local! {
    /// 这个线程起过几次 git
    pub(crate) static RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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

    pub(super) fn git(&self) -> Command {
        let mut c = bare(&self.dir);
        c.current_dir(&self.root).env("GIT_WORK_TREE", &self.root);
        c
    }

    /// 这个对象（树）还在影子仓库里
    pub(super) fn has(&self, id: &str) -> bool {
        !id.is_empty() && self.run(&["cat-file", "-e", &format!("{id}^{{tree}}")]).is_ok()
    }

    pub(super) fn run(&self, args: &[&str]) -> Result<String, String> {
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
        self.drop_old_spellings()?;
        let tree = self.run(&["write-tree"])?.trim().to_string();
        if tree.is_empty() {
            return Err("快照出错：没拍到。".into());
        }
        self.pin(&tree, label)?;
        Ok((tree, nested))
    }

    fn case_collisions<'a>(paths: impl Iterator<Item = &'a str>) -> std::collections::HashSet<&'a str> {
        let mut same = std::collections::HashMap::new();
        let mut collisions = std::collections::HashSet::new();
        for path in paths {
            if let Some(other) = same.insert(path.to_lowercase(), path) {
                collisions.extend([other, path]);
            }
        }
        collisions
    }

    // 不分大小写的卷上，路径能打开也未必有这个拼法。
    fn exact_spelling(
        &self,
        path: &str,
        dirs: &mut std::collections::HashMap<PathBuf, std::collections::HashSet<std::ffi::OsString>>,
    ) -> Result<bool, String> {
        let mut dir = self.root.clone();
        for name in path.split('/') {
            if !dirs.contains_key(&dir) {
                let names = std::fs::read_dir(&dir).map_err(|e| e.to_string())?
                    .map(|entry| entry.map(|e| e.file_name()))
                    .collect::<Result<_, _>>().map_err(|e| e.to_string())?;
                dirs.insert(dir.clone(), names);
            }
            if !dirs[&dir].contains(std::ffi::OsStr::new(name)) {
                return Ok(false);
            }
            dir.push(name);
        }
        Ok(true)
    }

    /// 只改了大小写的改名：不分大小写的卷上旧名字也打得开，`add` 会把两个拼写都留在暂存区。
    /// 磁盘上没有这个写法的去掉。不清空暂存区重来：那要把整个文件夹重读一遍
    fn drop_old_spellings(&self) -> Result<(), String> {
        let listed = self.run(&["ls-files", "-z"])?;
        let collisions = Self::case_collisions(listed.split('\0').filter(|p| !p.is_empty()));
        if collisions.is_empty() { return Ok(()) }
        let mut dirs = std::collections::HashMap::new();
        let mut gone = Vec::new();
        for path in collisions {
            if !self.exact_spelling(path, &mut dirs)? {
                gone.push(path);
            }
        }
        if !gone.is_empty() {
            self.feed(&["update-index", "--force-remove", "-z", "--stdin"], gone.join("\0").as_bytes())?;
        }
        Ok(())
    }

    /// 留一个提交、一个 ref 钉住这棵树
    fn pin(&self, tree: &str, label: &str) -> Result<(), String> {
        let commit = self.run(&["commit-tree", tree, "-m", label])?;
        let name = format!("refs/pith/{}-{}", now_ms(), REFS.fetch_add(1, Ordering::SeqCst));
        self.run(&["update-ref", &name, commit.trim()]).map(|_| ())
    }

    /// 喂标准输入跑一条，交回标准输出
    fn feed(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
        self.feed_in(None, args, input)
    }

    /// 同 [`Shadow::feed`]。`index`：换一份暂存区，不动拍整个文件夹用的那份
    fn feed_in(&self, index: Option<&Path>, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
        use std::io::Write;
        let mut git = self.git();
        if let Some(index) = index {
            git.env("GIT_INDEX_FILE", index);
        }
        let mut child = git.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("git 起不来：{e}"))?;
        let mut stdin = child.stdin.take().ok_or("git 起不来。")?;
        // 边喂边读，两头的管道都不会堵住；喂到一半它自己退了的，看退出码
        let out = std::thread::scope(|s| {
            s.spawn(move || { let _ = stdin.write_all(input); });
            child.wait_with_output()
        }).map_err(|e| format!("git 起不来：{e}"))?;
        if !out.status.success() {
            return Err(format!("快照出错（git {}）：{}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(out.stdout)
    }

    /// 临时的一份暂存区里摆好文件，交回写成的树
    fn tree_of(&self, args: &[&str], input: &[u8]) -> Result<String, String> {
        let index = self.dir.join(format!("index.part-{}-{}", std::process::id(), REFS.fetch_add(1, Ordering::SeqCst)));
        let tree = self.feed_in(Some(&index), args, input).and_then(|_| self.feed_in(Some(&index), &["write-tree"], b""));
        let _ = std::fs::remove_file(&index);
        Ok(String::from_utf8_lossy(&tree?).trim().to_string())
    }

    /// 几棵小树一次写好、各自钉住，交回它们的编号。每棵只有列出的那几个文件；棵数再多也只起两次 git
    pub(super) fn pin_each(&self, trees: &[(&str, Vec<(&str, Blob)>)]) -> Result<Vec<String>, String> {
        let at = now_ms();
        let names: Vec<String> = trees.iter().map(|_| format!("refs/pith/{at}-{}", REFS.fetch_add(1, Ordering::SeqCst))).collect();
        let mut input = Vec::new();
        for (name, (label, files)) in names.iter().zip(trees) {
            input.extend(format!("commit {name}\ncommitter Pith <snapshot@pith.local> {} +0000\ndata {}\n{label}\n", at / 1000, label.len()).bytes());
            for (path, blob) in files {
                let path = path.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
                match blob {
                    Blob::Kept(id) => input.extend(format!("M 100644 {id} \"{path}\"\n").bytes()),
                    Blob::New(bytes) => {
                        input.extend(format!("M 100644 inline \"{path}\"\ndata {}\n", bytes.len()).bytes());
                        input.extend(*bytes);
                        input.push(b'\n');
                    }
                }
            }
        }
        input.extend(b"done\n");
        self.feed(&["fast-import", "--quiet", "--done"], &input)?;
        let kept = self.run(&["for-each-ref", "--format=%(refname) %(tree)", "refs/pith/"])?;
        let kept: std::collections::HashMap<&str, &str> = kept.lines().filter_map(|l| l.split_once(' ')).collect();
        names.iter().map(|name| kept.get(name.as_str()).map(|tree| tree.to_string()).ok_or_else(|| "快照出错：没拍到。".into())).collect()
    }

    /// 只拍这几个文件现在的样子。留着的里面已经有一样的、还没到该清的一半，就不再拍
    pub(super) fn pin_files(&self, files: &[(&str, String)]) -> Result<(), String> {
        // 只用和索引核过的字节，编辑器随时可能替换原文件。
        let mut input = Vec::new();
        for (i, (_, text)) in files.iter().enumerate() {
            let mark = i + 1;
            input.extend(format!("blob\nmark :{mark}\ndata {}\n", text.len()).bytes());
            input.extend(text.as_bytes());
            input.extend(format!("\nget-mark :{mark}\n").bytes());
        }
        input.extend(b"done\n");
        let blobs = self.feed(&["fast-import", "--quiet", "--done"], &input)?;
        let hashes = std::str::from_utf8(&blobs).map_err(|e| e.to_string())?;
        if hashes.lines().count() != files.len() {
            return Err("章节没拍全。".into());
        }
        let mut entries = Vec::new();
        for ((path, _), hash) in files.iter().zip(hashes.lines()) {
            entries.extend(format!("100644 {hash}\t{path}\0").bytes());
        }
        let tree = self.tree_of(&["update-index", "-z", "--index-info"], &entries)?;
        let recent = now_ms().saturating_sub(super::super::sweep::KEEP_DAYS * super::super::sweep::DAY_MS / 2);
        let kept = self.run(&["for-each-ref", "--format=%(refname) %(tree)", "refs/pith/"])?;
        let same = |line: &str| line.split_once(' ').is_some_and(|(name, t)| {
            t == tree && name.strip_prefix("refs/pith/").and_then(|n| n.split('-').next()?.parse::<u64>().ok()).is_some_and(|at| at > recent)
        });
        if kept.lines().any(same) { Ok(()) } else { self.pin(&tree, "base") }
    }

    /// 这几个文件各自以前拍过的里面，最近的一份内容合 `same`（第几个文件, 内容）的。文件、版本再多也只起三次 git
    pub(super) fn earlier(&self, paths: &[&str], same: impl Fn(usize, &[u8]) -> bool) -> Result<Vec<Option<String>>, String> {
        let mut found = vec![None; paths.len()];
        let trees = self.run(&["for-each-ref", "--sort=-refname", "--format=%(tree)", "refs/pith/"])?;
        let mut seen = std::collections::HashSet::new();
        let trees: Vec<&str> = trees.lines().filter(|tree| seen.insert(*tree)).collect();
        // 名字里有换行的问不了
        let asked: Vec<(usize, &str)> = paths.iter().copied().enumerate().filter(|(_, path)| !path.contains('\n')).collect();
        if trees.is_empty() || asked.is_empty() {
            return Ok(found);
        }
        let input: String = asked.iter().flat_map(|(_, path)| trees.iter().map(move |tree| format!("{tree}:{path}\n"))).collect();
        let kept = self.feed(&["cat-file", "--batch-check=%(objecttype) %(objectname)"], input.as_bytes())?;
        let kept = String::from_utf8_lossy(&kept);
        let kept: Vec<&str> = kept.lines().collect();
        // 内容问一份取一份，找到就不往更早的取
        let mut child = self.git().args(["cat-file", "--batch"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("git 起不来：{e}"))?;
        let (mut ask, mut answer) = (child.stdin.take().ok_or("git 起不来。")?, std::io::BufReader::new(child.stdout.take().ok_or("git 起不来。")?));
        let mut read = |blob: &str| -> std::io::Result<Option<Vec<u8>>> {
            use std::io::{BufRead, Read, Write};
            ask.write_all(format!("{blob}\n").as_bytes())?;
            let mut head = String::new();
            answer.read_line(&mut head)?;
            if head.trim_end().ends_with(" missing") {
                return Ok(None);
            }
            let size: usize = head.trim_end().rsplit(' ').next().and_then(|n| n.parse().ok()).ok_or_else(|| std::io::Error::other("没读到内容"))?;
            let mut bytes = vec![0; size + 1];
            answer.read_exact(&mut bytes)?;
            bytes.pop();
            Ok(Some(bytes))
        };
        let mut look = || -> std::io::Result<()> {
            for ((i, _), lines) in asked.iter().zip(kept.chunks(trees.len())) {
                let mut seen = std::collections::HashSet::new();
                for blob in lines.iter().filter_map(|l| l.strip_prefix("blob ")).filter(|b| seen.insert(*b)) {
                    if read(blob)?.is_some_and(|bytes| same(*i, &bytes)) {
                        found[*i] = Some(blob.to_string());
                        break;
                    }
                }
            }
            Ok(())
        };
        let looked = look();
        drop(ask);
        drop(answer);
        let _ = child.wait();
        looked.map_err(|e| format!("快照出错（git cat-file）：{e}"))?;
        Ok(found)
    }

    /// 记下现在快照不拍的东西（拍「之前」的时候）
    pub(super) fn record_pre(&self, at: u64) {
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

    pub(super) fn blob_at(&self, tree: &str, path: &str) -> Option<String> {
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

    /// 只有确实不存在才按缺文件算。目录、读失败、文件和链接互换都不能强撤。
    pub(super) fn drifted(&self, before: &str, after: Option<&str>, changes: &[Change]) -> Result<Vec<String>, String> {
        use std::collections::{HashMap, HashSet};
        use std::os::unix::ffi::OsStrExt;
        let paths: HashSet<_> = changes.iter().map(|c| c.path.as_str()).collect();
        let mut expected = HashMap::new();
        let mut blobs = String::new();
        let mut links = Vec::new();
        for tree in std::iter::once(before).chain(after) {
            let listing = self.run(&["ls-tree", "-rzt", tree])?;
            for entry in listing.split_terminator('\0') {
                let (info, path) = entry.split_once('\t').ok_or("快照读不了，没撤。")?;
                if !paths.contains(path) { continue }
                let (mode, id) = info.split_once(" blob ").ok_or("快照类型不对，没撤。")?;
                blobs.push_str(id);
                blobs.push('\n');
                if mode == "120000" {
                    links.push(id.to_owned());
                }
                expected.insert((tree, path.to_owned()), (mode == "120000", id.to_owned()));
            }
        }
        let checked = self.feed(&["cat-file", "--batch-check=%(objecttype)"], blobs.as_bytes())?;
        if checked.split_inclusive(|b| *b == b'\n').count() != expected.len()
            || checked.split_inclusive(|b| *b == b'\n').any(|line| line != b"blob\n")
        {
            return Err("快照读不了，没撤。".into());
        }
        // 链接比目标字节，不能沿链接去读所指的文件。
        let mut targets = HashMap::new();
        let batch = if links.is_empty() { Vec::new() } else {
            self.feed(&["cat-file", "--batch"], links.join("\n").as_bytes())?
        };
        let mut rest = batch.as_slice();
        for id in links {
            let end = rest.iter().position(|b| *b == b'\n').ok_or("快照读不了，没撤。")?;
            let size = std::str::from_utf8(&rest[..end]).ok()
                .and_then(|h| h.split_whitespace().last()?.parse::<usize>().ok())
                .ok_or("快照读不了，没撤。")?;
            let (body, tail) = rest[end + 1..].split_at_checked(size).ok_or("快照读不了，没撤。")?;
            targets.insert(id, body);
            rest = tail.get(1..).ok_or("快照读不了，没撤。")?;
        }
        let mut dirs = HashMap::new();
        let collisions = Self::case_collisions(paths.iter().copied());
        let mut drift = Vec::new();
        let mut files = Vec::new();
        let mut input = String::new();
        for c in changes {
            let path = &c.path;
            let full = self.root.join(path);
            let fail = |e: std::io::Error| format!("{path} 读不了，没撤：{e}");
            let old = expected.get(&(before, path.clone()));
            let new = after.and_then(|t| expected.get(&(t, path.clone())));
            if after.is_some() && old.is_none() && new.is_none() {
                return Err(format!("{path} 快照读不了，没撤。"));
            }
            let meta = match std::fs::symlink_metadata(&full) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if old.is_some() && (after.is_none() || new.is_some()) {
                        drift.push(path.clone());
                    }
                    continue;
                }
                Err(e) => return Err(fail(e)),
            };
            // 改名又改了内容时，按实际拼法核一次，别拿新内容再跟旧拼法比。
            if collisions.contains(path.as_str()) && !self.exact_spelling(path, &mut dirs)? {
                continue;
            }
            let mut entries = old.into_iter().chain(new);
            if !(meta.is_file() || meta.is_symlink()) || entries.clone().any(|(link, _)| *link != meta.is_symlink()) {
                return Err(format!("{path} 类型变了，没撤。"));
            }
            if meta.is_symlink() {
                let target = std::fs::read_link(&full).map_err(fail)?;
                if !entries.any(|(_, id)| targets[id] == target.as_os_str().as_bytes()) {
                    drift.push(path.clone());
                }
            } else {
                files.push((path, old, new));
                // --stdin-paths 每行一个名字，双引号内按 Git 的 C 引号规则转义。
                input.push('"');
                input.push_str(&path.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"));
                input.push_str("\"\n");
            }
        }
        if !files.is_empty() {
            let bytes = self.feed(&["hash-object", "--stdin-paths"], input.as_bytes())?;
            let hashes = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
            let mut ids = hashes.lines();
            for (path, old, new) in files {
                let hash = ids.next().ok_or("文件读不了，没撤。")?;
                if !old.into_iter().chain(new).any(|(_, id)| id == hash) {
                    drift.push(path.clone());
                }
            }
        }
        Ok(drift)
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
        use std::collections::{HashMap, HashSet};
        use std::os::unix::fs::MetadataExt;
        let back: Vec<_> = changes.iter().filter(|c| c.kind != "create").map(|c| c.path.as_str()).collect();
        let added: Vec<_> = changes.iter().filter(|c| c.kind == "create").collect();
        let mut protected = HashSet::new();
        if !added.is_empty() && !back.is_empty() {
            // 逐级核对目录项。硬链接也能同号，但两个拼法都在磁盘上。
            let mut names = HashMap::new();
            for c in &added {
                let mut prefix = PathBuf::new();
                for part in c.path.split('/') {
                    prefix.push(part.to_lowercase());
                    names.insert(prefix.clone(), part);
                }
            }
            let mut seen = HashSet::new();
            for path in &back {
                let mut dir = self.root.clone();
                let mut prefix = PathBuf::new();
                for part in path.split('/') {
                    prefix.push(part.to_lowercase());
                    let old = dir.join(part);
                    if seen.insert(old.clone())
                        && let Some(&new) = names.get(&prefix)
                        && new != part
                        && let Ok(m) = std::fs::symlink_metadata(&old)
                        && std::fs::symlink_metadata(dir.join(new)).is_ok_and(|n| (n.dev(), n.ino()) == (m.dev(), m.ino()))
                    {
                        let entries = std::fs::read_dir(&dir).map_err(|e| e.to_string())?
                            .map(|entry| entry.map(|e| e.file_name()))
                            .collect::<Result<HashSet<_>, _>>().map_err(|e| e.to_string())?;
                        if entries.contains(std::ffi::OsStr::new(new)) && !entries.contains(std::ffi::OsStr::new(part)) {
                            std::fs::rename(dir.join(new), &old).map_err(|e| format!("改不回 {path}：{e}"))?;
                        }
                    }
                    dir = old;
                }
            }
        }
        if !back.is_empty() {
            self.feed(&["restore", "--source", tree, "--worktree", "--pathspec-from-file=-", "--pathspec-file-nul"], back.join("\0").as_bytes())?;
        }
        // 恢复可能新建目录项，移走前再核一遍。
        if !added.is_empty() {
            for path in back {
                let m = std::fs::symlink_metadata(self.root.join(path)).map_err(|e| format!("{path} 读不了：{e}"))?;
                protected.insert((m.dev(), m.ino()));
            }
        }
        let pre = self.pre(since);
        let trash = self.trash_dir(since);
        let (mut returned, mut trashed) = (Vec::new(), 0usize);
        let mut dirs = HashMap::new();
        for c in added {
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
                let meta = std::fs::symlink_metadata(&full).map_err(|e| e.to_string())?;
                // 旧路径的别名缺少独立目录项；真正新增的硬链接仍要移走。
                if protected.contains(&(meta.dev(), meta.ino())) && !self.exact_spelling(&c.path, &mut dirs)? {
                    continue;
                }
                let size = meta.len();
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
pub(super) fn reachable(root: &Path, rel: &str, studio: Option<&crate::studio::Studio>) -> bool {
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
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) => return false,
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

pub(super) fn now_ms() -> u64 {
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
    #[cfg(test)]
    RUNS.set(RUNS.get() + 1);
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
            "core.ignorecase=false",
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
