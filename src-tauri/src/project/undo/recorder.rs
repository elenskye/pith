//! 对话回合和 Studio 写入的前后快照。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::shadow::{Shadow, Change, now_ms, available, ignored};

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
/// 改之前拍好的一份，改完由调用方拍「之后」、记日志。
pub struct StudioWrite {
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
    Ok(Some(StudioWrite { shadow, before, at }))
}

/// 早先拍过的快照里，`paths`（`folder` 里的相对路径）哪一版的散列（`kb::index::sig`）是 `sig`，交回那一版的字。调用方持有写锁
pub(crate) fn earlier_text(data: &Path, folder: &Path, paths: &[&str], sig: i64) -> Option<String> {
    if !available() || !Shadow::dir_of(data, STUDIO, folder).join("HEAD").exists() {
        return None;
    }
    let found = std::cell::RefCell::new(None);
    Shadow::open(data, STUDIO, folder).ok()?.earlier(paths, |_, bytes| {
        let text = std::str::from_utf8(bytes).ok().filter(|text| crate::kb::index::sig(text) == sig);
        if let Some(text) = text { *found.borrow_mut() = Some(text.to_string()); }
        text.is_some()
    }).ok()?;
    found.into_inner()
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

    /// 改之前那份快照里 `path` 的字节和 `actual` 一样（删文件时核对实际挪走的就是快照里记的那份）。
    pub(crate) fn before_bytes(&self, path: &str, actual: &[u8]) -> bool {
        let Some(blob) = self.shadow.blob_at(&self.before, path) else { return false };
        self.shadow.git().args(["cat-file", "blob", &blob]).output()
            .is_ok_and(|out| out.status.success() && out.stdout == actual)
    }

    /// 核对实际拍下的字节，免得把站主同时保存的内容记成本次改动。
    pub(crate) fn captured_bytes(&self, round: &Round, path: &str, expected: &[u8]) -> bool {
        let Some(folder) = round.folders.first() else { return false };
        let Some(blob) = self.shadow.blob_at(&folder.after, path) else { return false };
        self.shadow.git().args(["cat-file", "blob", &blob]).output()
            .is_ok_and(|out| out.status.success() && out.stdout == expected)
    }
}

