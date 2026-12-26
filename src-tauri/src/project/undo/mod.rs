//! 快照和「撤销这一回」。源自 Peck 的 `snapshot.rs`、`harness/extras.rs`，照 Pith 改写。
//!
//! - **影子仓库**：每个能改的文件夹一份 bare 仓库，放在 `数据目录/snapshots/<项目 uid>/<文件夹的摘要>/`，用
//!   `GIT_DIR=影子仓库`、`GIT_WORK_TREE=文件夹` 拍，项目自己的 `.git`（index、提交、stash）一样都不碰。
//!   守项目的 `.gitignore`（每一层的）；另外不拍不可能是成果的缓存目录（[`shadow::CACHE_DIRS`]）、
//!   自带 `.git` 的子文件夹（嵌套仓库：git 只肯记一个指针，里面的文件拍不到）。什么算「不拍」只有 [`ignored`] 一处说了算。
//!   不读站主的全局 gitignore、不认项目的 `.gitattributes`（换行、filter 都不转，写回的字节和原来一样）。
//!   这一处不进每天的备份和整库导出。
//! - **一回**：这一回第一次要改文件（引擎改文件、撤销）之前拍「之前」（[`Recorder::ensure`]），
//!   这一回结束时拍「之后」（[`Recorder::finish`]），改了什么记进回答的 body（`undo`）。
//! - **撤销**：改过的文件回到「之前」：改的和删的写回原样；这一回新建的**不删**，挪进 `数据目录/snapshots/<项目>/trash/<回>/`
//!   （从不拍的地方挪过来的认得出就挪回原处）；别的文件不动。撤销绝不删掉这一回开始之前就在盘上的东西：拍「之前」时把当时不拍的
//!   路径记一份（[`shadow::Pre`]），「之后」里落在这些路径上的「新文件」（这一回改了 `.gitignore` 才冒出来的）不算这一回新建的。
//!   做完以后这些文件又被别人改过（站主、外面的 Agent、后面几回），先列出来问站主（[`Undone::Conflict`]）；
//!   已经回到「之前」的不算，撤到一半停下的可以接着撤。
//!   撤销之前也拍一份，撤销本身也能再撤销（算在那一回里）。
//! - **清理**：超过 30 天的引用、`trash/`、`pre/` 由 `sweep` 清掉；那一回再撤销交回 [`expired`]，一个文件都不动。
//! - 机器上没有能用的 `git`：不拍（[`available`] 为假，项目浮层里一个标记），回答下面没有「撤销」。

use std::path::{Path, PathBuf};
#[cfg(test)]
use std::process::Command;

mod outside;
mod shadow;
mod recorder;

pub(crate) use outside::{Outside, baseline, outside};
pub use shadow::*;
pub use recorder::*;

/// 那一回的快照已经被清理（`sweep`）清掉时撤销交回的话
pub fn expired() -> String {
    format!("这一回超过 {} 天，快照已经清掉，撤销不了。", super::sweep::KEEP_DAYS)
}

/// 快照放过了保留的天数：清理随时会清，撤不了。不靠快照撤的（排版、演示、提交稿）`at` 是 0，不过期
pub(crate) fn outdated(r: &Round) -> bool {
    let old = now_ms().saturating_sub(super::sweep::KEEP_DAYS * super::sweep::DAY_MS);
    r.folders.iter().any(|f| f.at != 0 && f.at < old)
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
/// `studio`：现在的 Studio（撤销不动封着的 `Decks/`）；每个文件动之前按真身再核一遍还在快照的文件夹里，越界就整回不撤
pub fn undo(data: &Path, studio: Option<&crate::studio::Studio>, r: &Round, force: bool) -> Result<Undone, String> {
    undo_noting(data, studio, r, force).map(|(u, _)| u)
}

/// 这一回改过的文件现在全是「之前」的样子：文件已经撤过，不用再动。快照不在了交回假，由 [`undo`] 说明
pub(crate) fn already_back(data: &Path, r: &Round) -> Result<bool, String> {
    if !available() {
        return Ok(false);
    }
    for f in &r.folders {
        if !Shadow::dir_of(data, &r.project, Path::new(&f.root)).join("HEAD").is_file() {
            return Ok(false);
        }
        let s = Shadow::open(data, &r.project, Path::new(&f.root))?;
        if !s.has(&f.before) || !s.has(&f.after) {
            return Ok(false);
        }
        let changes = s.round_changes(&f.before, &f.after, f.at)?;
        if changes.is_empty() || !s.drifted(&f.before, None, &changes)?.is_empty() {
            return Ok(false);
        }
    }
    Ok(!r.folders.is_empty())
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
    let mut drifted = Vec::new();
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
        if !out.is_empty() {
            let paths = out.into_iter().map(|c| shown(c.path)).collect::<Vec<_>>();
            return Err(format!("{} 已不在项目能改的文件夹里或路径类型变了，没撤。", paths.join("、")));
        }
        // 已经是「之前」的样子的（上次撤到一半停下、自己先改回去了）不算别人又改过
        drifted.extend(s.drifted(&f.before, Some(&f.after), &changes)?.into_iter().map(shown));
        plan.push((s, f, changes));
    }
    if !drifted.is_empty() && !force {
        return Ok((Undone::Conflict(drifted), Vec::new()));
    }
    for (s, _, _) in &plan {
        s.tree("before-undo").map_err(|e| format!("撤销前没拍成快照，没撤：{e}"))?;
    }
    let (mut n, mut notes) = (0, Vec::new());
    for (s, f, changes) in &plan {
        notes.extend(s.restore(&f.before, changes, f.at, studio)?);
        n += changes.len();
    }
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

    /// 撤销前按真身再核：新建的文件所在的文件夹换成指向 Decks 的软链接，整回不撤（强制也不撤）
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
        // 和别的文件一起：整回不动
        let rec = Recorder::new(&data, "p-decks", vec![root.clone()]);
        rec.ensure();
        write(&root, "two/A-v1.pptx", "deck");
        write(&root, "other.txt", "o");
        let round = rec.finish().unwrap();
        swap("two");
        let err = undo_noting(&data, Some(&studio), &round, true).unwrap_err();
        assert!(err.contains("two/A-v1.pptx"));
        assert!(root.join("other.txt").exists());
        assert_eq!(std::fs::read_to_string(studio.decks().join("A/A-v1.pptx")).unwrap(), "deck");
    }

    #[test]
    fn broken_safety_snapshot_blocks_restore() {
        if !git_for_tests() { return }
        let data = crate::db::tests::temp_dir("undo-pin-data");
        let root = crate::db::tests::temp_dir("undo-pin").canonicalize().unwrap();
        write(&root, "a.md", "a");
        let rec = Recorder::new(&data, "pin", vec![root.clone()]);
        rec.ensure();
        write(&root, "a.md", "b");
        let round = rec.finish().unwrap();
        let dir = Shadow::dir_of(&data, "pin", &root);
        std::fs::create_dir(dir.join("index.lock")).unwrap();
        assert!(undo(&data, None, &round, true).is_err());
        assert_eq!(std::fs::read_to_string(root.join("a.md")).unwrap(), "b");
    }

    #[test]
    fn directory_blocks_the_whole_round() {
        if !git_for_tests() { return }
        let data = crate::db::tests::temp_dir("undo-type-data");
        let root = crate::db::tests::temp_dir("undo-type").canonicalize().unwrap();
        write(&root, "old.md", "old");
        write(&root, "a.md", "a");
        let rec = Recorder::new(&data, "type", vec![root.clone()]);
        rec.ensure();
        std::fs::remove_file(root.join("old.md")).unwrap();
        write(&root, "a.md", "b");
        let round = rec.finish().unwrap();
        write(&root, "old.md/new.md", "new");
        assert!(undo(&data, None, &round, true).is_err());
        assert_eq!(std::fs::read_to_string(root.join("a.md")).unwrap(), "b");
        assert!(root.join("old.md/new.md").is_file());
    }

    #[test]
    fn undo_batches_file_checks() {
        if !git_for_tests() { return }
        let data = crate::db::tests::temp_dir("undo-many-data");
        let folder = crate::db::tests::temp_dir("undo-many");
        let root = folder.canonicalize().unwrap();
        let mut counts = Vec::new();
        for n in [1, 20, 65] {
            for i in 0..n { write(&root, &format!("{i}.md"), "a"); }
            let rec = Recorder::new(&data, "many", vec![root.clone()]);
            rec.ensure();
            for i in 0..n { write(&root, &format!("{i}.md"), "b"); }
            let round = rec.finish().unwrap();
            shadow::RUNS.set(0);
            undo(&data, None, &round, false).unwrap();
            counts.push(shadow::RUNS.get());
        }
        assert!(counts[0] > 0 && counts.iter().all(|&n| n == counts[0]), "{counts:?}");
    }

    #[test]
    fn undo_moves_new_hard_links_away() {
        if !git_for_tests() { return }
        let data = crate::db::tests::temp_dir("undo-link-data");
        let folder = crate::db::tests::temp_dir("undo-link");
        let root = folder.canonicalize().unwrap();
        write(&root, "Draft/Intro.md", "original");
        write(&root, "stable.md", "same");
        let rec = Recorder::new(&data, "link", vec![root.clone()]);
        rec.ensure();
        write(&root, "Draft/Intro.md", "edit");
        let original = root.join("Draft/Intro.md");
        std::fs::hard_link(&original, root.join("new.md")).unwrap();
        std::fs::hard_link(root.join("stable.md"), root.join("copy.md")).unwrap();
        std::fs::rename(root.join("Draft"), root.join("draft")).unwrap();
        let original = root.join("draft/Intro.md");
        let other = root.join("draft/intro.md");
        if !other.exists() {
            std::fs::hard_link(&original, &other).unwrap();
        }
        let round = rec.finish().unwrap();
        assert!(matches!(undo(&data, None, &round, false).unwrap(), Undone::Done(_)));
        assert_eq!(std::fs::read_to_string(root.join("Draft/Intro.md")).unwrap(), "original");
        assert!(!root.join("new.md").exists());
        assert!(!root.join("copy.md").exists());
        assert_eq!(std::fs::read_to_string(root.join("stable.md")).unwrap(), "same");
        assert!(!std::fs::read_dir(root.join("Draft")).unwrap().any(|e| e.unwrap().file_name() == "intro.md"));
    }

    #[test]
    fn undo_restores_directory_and_file_case() {
        if !git_for_tests() { return }
        let data = crate::db::tests::temp_dir("undo-parent-data");
        let folder = crate::db::tests::temp_dir("undo-parent");
        let root = folder.canonicalize().unwrap();
        write(&root, "Draft/Sub/Intro.md", "intro");
        write(&root, "Draft/Next.md", "next");
        let rec = Recorder::new(&data, "parent", vec![root.clone()]);
        rec.ensure();
        for (a, b) in [("Draft", "draft"), ("draft/Sub", "draft/sub"), ("draft/sub/Intro.md", "draft/sub/intro.md")] {
            std::fs::rename(root.join(a), root.join(b)).unwrap();
        }
        let round = rec.finish().unwrap();
        undo(&data, None, &round, false).unwrap();
        for name in ["Draft","Draft/Sub","Draft/Sub/Intro.md","Draft/Next.md"] {
            let path = root.join(name);
            assert!(std::fs::read_dir(path.parent().unwrap()).unwrap().any(|e| e.unwrap().file_name() == path.file_name().unwrap()), "{name}");
        }
    }

    #[test]
    fn undo_keeps_distinct_case_directories_separate() {
        if !git_for_tests() { return }
        let data = crate::db::tests::temp_dir("undo-distinct-data");
        let folder = crate::db::tests::temp_dir("undo-distinct");
        let root = folder.canonicalize().unwrap();
        write(&root, "Draft/a.md", "A");
        if root.join("draft").exists() { return }
        write(&root, "draft/a.md", "B");
        let rec = Recorder::new(&data, "distinct", vec![root.clone()]);
        rec.ensure();
        std::fs::remove_file(root.join("Draft/a.md")).unwrap();
        write(&root, "draft/b.md", "C");
        let round = rec.finish().unwrap();
        undo(&data, None, &round, false).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("Draft/a.md")).unwrap(), "A");
        assert_eq!(std::fs::read_to_string(root.join("draft/a.md")).unwrap(), "B");
        assert!(!root.join("draft/b.md").exists());
    }

    #[test]
    fn case_rename_restores_original_spelling() {
        if !git_for_tests() { return }
        let data = crate::db::tests::temp_dir("undo-case-data");
        let root = crate::db::tests::temp_dir("undo-case").canonicalize().unwrap();
        write(&root, "Intro.md", "intro");
        let rec = Recorder::new(&data, "case", vec![root.clone()]);
        rec.ensure();
        std::fs::rename(root.join("Intro.md"), root.join("intro.md")).unwrap();
        let round = rec.finish().unwrap();
        assert_eq!(round.files.len(), 2, "{round:?}");
        undo(&data, None, &round, false).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("Intro.md")).unwrap(), "intro");
        assert_eq!(std::fs::read_dir(root).unwrap().next().unwrap().unwrap().file_name(), "Intro.md");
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

    /// 撤到一半停下、或者站主先自己改回去了几个：已经是「之前」的不算又被改过，接着撤得完；真被改过的照样先问
    #[test]
    fn undo_goes_on_when_some_files_are_already_back() {
        if !git_for_tests() {
            return;
        }
        let data = crate::db::tests::temp_dir("undo-half-data");
        let dir = crate::db::tests::temp_dir("undo-half-proj");
        let root = dir.canonicalize().unwrap();
        write(&root, "a.txt", "a");
        write(&root, "b.txt", "b");
        let rec = Recorder::new(&data, "p-half", vec![root.clone()]);
        rec.ensure();
        write(&root, "a.txt", "a2");
        write(&root, "b.txt", "b2");
        write(&root, "new.txt", "new");
        let round = rec.finish().unwrap();
        write(&root, "a.txt", "a");
        std::fs::remove_file(root.join("new.txt")).unwrap();
        write(&root, "b.txt", "别人写的");
        assert_eq!(undo(&data, None, &round, false).unwrap(), Undone::Conflict(vec!["b.txt".into()]));
        assert_eq!(std::fs::read_to_string(root.join("b.txt")).unwrap(), "别人写的");
        write(&root, "b.txt", "b2");
        assert!(matches!(undo(&data, None, &round, false).unwrap(), Undone::Done(_)));
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "a");
        assert_eq!(std::fs::read_to_string(root.join("b.txt")).unwrap(), "b");
        assert!(!root.join("new.txt").exists());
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
