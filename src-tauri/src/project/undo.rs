//! 快照和「撤销这一回」（2.0.0 第 6 期，`decisions/0055`）。源自 Peck 的 `snapshot.rs`、`harness/extras.rs`，照 Pith 改写。
//!
//! - **影子仓库**：每个能改的文件夹一份 bare 仓库，放在 `数据目录/snapshots/<项目 uid>/<文件夹的摘要>/`，用
//!   `GIT_DIR=影子仓库`、`GIT_WORK_TREE=文件夹` 拍，项目自己的 `.git`（index、提交、stash）一样都不碰。
//!   守项目的 `.gitignore`；另外不拍能重新生成的构建、缓存目录（`risk::BUILD_DIRS`）、`materials/`、`inbox/`。
//!   这一处不进每天的备份和整库导出。
//! - **一回**：这一回第一次要改文件（写、补丁、命令、引擎改文件、撤销）之前拍「之前」（[`Recorder::ensure`]），
//!   这一回结束时拍「之后」（[`Recorder::finish`]），改了什么记进回答的 body（`undo`）。子代理只读，改不了文件。
//! - **撤销**：改过的文件回到「之前」：这一回新建的删掉、改的和删的写回原样；别的文件不动。做完以后这些文件又被别人改过
//!   （站主、外面的 Agent、后面几回），先列出来问站主（[`Undone::Conflict`]）。撤销之前也拍一份，撤销本身也能再撤销（算在那一回里）。
//! - 机器上没有能用的 `git`：不拍（[`available`] 为假，设置 › 项目里一个标记），回答下面没有「撤销」。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 快照不拍的（除了项目的 .gitignore）
pub fn excluded() -> Vec<String> {
    let mut v: Vec<String> = super::risk::BUILD_DIRS
        .iter()
        .map(|d| format!("{d}/"))
        .collect();
    v.extend(["materials/".into(), "/inbox/".into(), ".DS_Store".into()]);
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

/// 一个路径（绝对、在 `root` 里）被快照忽略着：项目的 .gitignore（根上那一份）或 [`excluded`]。高危卡用（`risk`）
pub fn ignored(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    if rel
        .components()
        .next()
        .is_some_and(|c| c.as_os_str() == "materials" || c.as_os_str() == "inbox")
    {
        return true;
    }
    let mut b = ignore::gitignore::GitignoreBuilder::new(root);
    let _ = b.add(root.join(".gitignore"));
    let Ok(g) = b.build() else { return false };
    g.matched_path_or_any_parents(path, path.is_dir())
        .is_ignore()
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
    /// create（撤销时删掉）、modify、delete（撤销时写回）
    pub kind: String,
}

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
        let _ = std::fs::write(s.dir.join("info/exclude"), excluded().join("\n") + "\n");
        Ok(s)
    }

    fn git(&self) -> Command {
        let mut c = Command::new("git");
        c.current_dir(&self.root)
            .env("GIT_DIR", &self.dir)
            .env("GIT_WORK_TREE", &self.root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "Pith")
            .env("GIT_AUTHOR_EMAIL", "snapshot@pith.local")
            .env("GIT_COMMITTER_NAME", "Pith")
            .env("GIT_COMMITTER_EMAIL", "snapshot@pith.local")
            .env_remove("GIT_INDEX_FILE")
            .stdin(Stdio::null())
            .args(["-c", "core.quotepath=false", "-c", "core.autocrlf=false"]);
        c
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

    /// 拍一份：交回树的编号（留一个提交钉住它）
    pub fn tree(&self, label: &str) -> Result<String, String> {
        let _ = std::fs::remove_file(self.dir.join("index.lock"));
        self.run(&["add", "-A"])?;
        let tree = self.run(&["write-tree"])?.trim().to_string();
        if tree.is_empty() {
            return Err("快照出错：没拍到。".into());
        }
        let _ = self.run(&["commit-tree", &tree, "-m", label]);
        Ok(tree)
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
        if !(full.is_file() || full.is_symlink()) {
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

    /// 这几个文件回到 `tree` 的样子：新建的删掉，改过、删掉的写回。新建的删掉以后空下来的文件夹，
    /// 只删 `since`（拍「之前」的时刻，毫秒）以后建的：本来就在的空文件夹（项目骨架的 `docs/`、`scripts/`）留着
    pub fn restore(&self, tree: &str, changes: &[Change], since: u64) -> Result<(), String> {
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
                std::fs::remove_file(&full).map_err(|e| format!("删不掉 {}：{e}", c.path))?;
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
        Ok(())
    }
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

/// 给「审」的改动最多这么长
pub const DIFF_BYTES: usize = 60_000;

/// 一回的快照：第一次要改文件之前拍「之前」，结束时拍「之后」
pub struct Recorder {
    data: PathBuf,
    project: String,
    /// 能改的文件夹（第一个是主文件夹）
    roots: Vec<PathBuf>,
    before: Mutex<Option<Vec<(Shadow, String, u64)>>>,
}

impl Recorder {
    pub fn new(data: &Path, project: &str, roots: Vec<PathBuf>) -> Recorder {
        Recorder {
            data: data.to_path_buf(),
            project: project.into(),
            roots,
            before: Mutex::new(None),
        }
    }

    /// 接着开的一回：「之前」照停下那一回的
    pub fn resume(&self, r: &Round) {
        let shots: Vec<(Shadow, String, u64)> = r
            .folders
            .iter()
            .filter_map(|f| {
                Shadow::open(&self.data, &self.project, Path::new(&f.root))
                    .ok()
                    .map(|s| (s, f.before.clone(), f.at))
            })
            .collect();
        if let Ok(mut b) = self.before.lock() {
            *b = Some(shots);
        }
    }

    /// 要改文件之前：这一回还没拍过就拍「之前」（拍不了不挡着干活）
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
        let shots = self
            .roots
            .iter()
            .filter_map(|r| Shadow::open(&self.data, &self.project, r).ok())
            .filter_map(|s| {
                let at = now_ms();
                s.tree("before").ok().map(|t| (s, t, at))
            })
            .collect();
        *b = Some(shots);
    }

    /// 这一回到现在的改动，写成 diff（给「审」，2.0.0 第 7 期）：太长截到 `DIFF_BYTES`
    pub fn diff(&self) -> String {
        let Ok(b) = self.before.lock() else { return String::new() };
        let Some(shots) = b.as_ref() else { return "（这一回还没改过文件。）".into() };
        let main = self.roots.first();
        let mut out = String::new();
        for (s, before, _) in shots {
            let Ok(now) = s.tree("review") else { continue };
            let Ok(d) = s.run(&["diff", "--no-renames", "--no-color", before, &now]) else { continue };
            if d.trim().is_empty() {
                continue;
            }
            if Some(&s.root) != main {
                out.push_str(&format!("# 挂的文件夹 {}\n", s.root.display()));
            }
            out.push_str(&d);
        }
        if out.trim().is_empty() {
            return "（这一回还没改过文件。）".into();
        }
        if out.len() > DIFF_BYTES {
            let mut cut = DIFF_BYTES;
            while !out.is_char_boundary(cut) {
                cut -= 1;
            }
            out.truncate(cut);
            out.push_str("\n……（改动太长，后面截掉了：要看的文件用 read_file 读）");
        }
        out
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
            let changes = s.changes(before, &after).unwrap_or_default();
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

/// 撤销的结果
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undone {
    /// 回去了几个文件
    Done(usize),
    /// 做完以后又被改过的（显示路径）：问过站主才动
    Conflict(Vec<String>),
}

/// 撤销一回。`force`：别人又改过的也一起回去（站主答应了）
pub fn undo(data: &Path, r: &Round, force: bool) -> Result<Undone, String> {
    if r.undone {
        return Err("这一回已经撤销过了。".into());
    }
    if !available() {
        return Err("这台机器上的 git 用不了，没有快照。".into());
    }
    let mut plan: Vec<(Shadow, &Folder, Vec<Change>)> = Vec::new();
    let mut drifted = Vec::new();
    let main = r.folders.first().map(|f| PathBuf::from(&f.root));
    for f in &r.folders {
        let s = Shadow::open(data, &r.project, Path::new(&f.root))?;
        let changes = s.changes(&f.before, &f.after)?;
        for p in s.drifted(&f.after, &changes) {
            drifted.push(
                if Some(&s.root) == main.as_ref() && r.files.iter().any(|c| c.path == p) {
                    p
                } else {
                    s.root.join(&p).to_string_lossy().into_owned()
                },
            );
        }
        plan.push((s, f, changes));
    }
    if !drifted.is_empty() && !force {
        return Ok(Undone::Conflict(drifted));
    }
    let mut n = 0;
    for (s, f, changes) in &plan {
        let _ = s.tree("before-undo");
        s.restore(&f.before, changes, f.at)?;
        n += changes.len();
    }
    Ok(Undone::Done(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn undo_brings_back_deleted_removes_created_and_restores_changed() {
        if !available() {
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
        assert_eq!(undo(&data, &round, false).unwrap(), Undone::Done(4));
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

    #[test]
    fn changes_made_after_the_round_are_asked_about_first() {
        if !available() {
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
            undo(&data, &round, false).unwrap(),
            Undone::Conflict(vec!["a.txt".into()])
        );
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "someone else\n",
            "没问过不动"
        );
        assert_eq!(undo(&data, &round, true).unwrap(), Undone::Done(1));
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
                && ignored(&root, &root.join("materials/a.pdf"))
        );
        assert!(!ignored(&root, &root.join("a.txt")));
    }
}
