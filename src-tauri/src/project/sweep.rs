//! 数据目录里只增不减的几样，超过 [`KEEP_DAYS`] 天的自动清（2.0.0）：
//!
//! - `snapshots/<项目>/trash/<回>/`：撤销时挪进来的文件。多久了看这一回文件夹里最新的东西（文件夹自己在撤销那一刻建，
//!   比名字里的时刻稳：名字是那一回拍「之前」的时刻，撤销可能晚很多天）。
//! - `snapshots/<项目>/<影子仓库>/pre/<时刻>.json`：看修改时间。
//! - 影子仓库的 `refs/pith/*`：看名字里的时刻（拍的时候写的，见 `undo::pinned`）；删了以后 `git gc` 清掉没人指着的对象。
//! - `runs/<对话>/` 落盘的命令输出：看修改时间；文件删光、自己也旧了的文件夹删掉（刚建、还没写进文件的不删）。
//! - 项目已经不在库里的 `snapshots/<项目>/`：里面最新的东西也超过保留天数才整份删。
//!
//! 一个项目的影子仓库、`trash/`、`pre/` 只在拿到这个项目的「笔」（`workers::try_take`）时清：有一回正在改文件、正在撤销，
//! 这次跳过、下次再清。只在 `数据目录/snapshots`、`数据目录/runs` 里面删，删之前确认上一层的真路径还在里面；
//! 软链接只删链接本身，不进去。App 启动后在后台跑一次，开着的话每 24 小时再跑一次（[`start`]）。

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 保留天数
pub const KEEP_DAYS: u64 = 30;
pub const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// 清理拿笔时用的对话名（站主这时点撤销，看到的是「清理旧快照」正在改）
const SWEEPER: &str = "pith-sweep";
const SWEEPER_TITLE: &str = "清理旧快照";
/// 清对象时，这么久以内写的留着（同时有一回正在拍）
const GRACE_SECS: u64 = 60 * 60;
/// 开着的话多久再跑一次
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// 清了什么（日志和测试用）
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// 删掉的 `trash/<回>/`
    pub trash: usize,
    /// 删掉的 `pre/*.json`
    pub pre: usize,
    /// 删掉的快照引用
    pub refs: usize,
    /// 删掉的 `runs/` 里的文件
    pub runs: usize,
    /// 整份删掉的（不在库里的）项目快照
    pub projects: usize,
    /// 腾出来的字节
    pub bytes: u64,
    /// 有一回正在改文件、这次跳过的项目
    pub skipped: Vec<String>,
}

impl Report {
    pub fn is_empty(&self) -> bool {
        self.trash + self.pre + self.refs + self.runs + self.projects == 0
    }
}

/// 启动以后在后台线程里跑一次，之后每 24 小时一次。`live` 交回库里的项目 uid（在库锁里取、取完就放开）；取不到这次不清
pub fn start(data: PathBuf, live: impl Fn() -> Result<Vec<String>, String> + Send + 'static) {
    let _ = std::thread::Builder::new().name("pith-sweep".into()).spawn(move || {
        loop {
            match live() {
                Ok(uids) => {
                    let r = sweep(&data, &uids, SystemTime::now());
                    if !r.is_empty() || !r.skipped.is_empty() {
                        eprintln!("清理旧快照和输出：{r:?}");
                    }
                }
                Err(e) => eprintln!("清理旧快照：读不到项目（{e}），这次不清。"),
            }
            std::thread::sleep(EVERY);
        }
    });
}

/// 清一次。`live`：库里的项目 uid
pub fn sweep(data: &Path, live: &[String], now: SystemTime) -> Report {
    let mut r = Report::default();
    let cutoff = now.checked_sub(Duration::from_millis(KEEP_DAYS * DAY_MS)).unwrap_or(UNIX_EPOCH);
    if let Some(base) = inside(data, "snapshots") {
        snapshots(&base, live, now, cutoff, &mut r);
    }
    if let Some(base) = inside(data, "runs") {
        runs(&base, cutoff, &mut r);
    }
    r
}

/// `data/<name>` 的真路径：它是数据目录里的真文件夹（不是软链接）才交回
fn inside(data: &Path, name: &str) -> Option<PathBuf> {
    let p = data.join(name);
    let m = std::fs::symlink_metadata(&p).ok()?;
    if !m.is_dir() {
        return None;
    }
    let real = p.canonicalize().ok()?;
    (real == data.canonicalize().ok()?.join(name)).then_some(real)
}

fn ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// 自己（不跟软链接）的修改时间
fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::symlink_metadata(p).ok()?.modified().ok()
}

/// 这里面最新的东西的修改时间（文件夹往里走，软链接只看链接本身）
fn newest(p: &Path) -> Option<SystemTime> {
    let m = std::fs::symlink_metadata(p).ok()?;
    let mut t = m.modified().ok()?;
    if m.is_dir() {
        for e in std::fs::read_dir(p).ok()?.flatten() {
            if let Some(c) = newest(&e.path()) {
                t = t.max(c);
            }
        }
    }
    Some(t)
}

/// 占了多少字节（不跟软链接）
fn size(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if !m.is_dir() {
        return m.len();
    }
    std::fs::read_dir(p).map(|d| d.flatten().map(|e| size(&e.path())).sum()).unwrap_or(0)
}

fn old(p: &Path, cutoff: SystemTime) -> bool {
    newest(p).is_some_and(|t| t < cutoff)
}

fn real_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// 删一样东西：上一层的真路径在 `base` 里面才删；文件夹整个删（`remove_dir_all` 不跟软链接），别的（文件、软链接）只删它本身。
/// 交回腾出来的字节；没删成交回 None
fn remove(base: &Path, p: &Path) -> Option<u64> {
    let name = p.file_name()?;
    if name == "." || name == ".." {
        return None;
    }
    let parent = p.parent()?.canonicalize().ok()?;
    if !parent.starts_with(base) {
        return None;
    }
    let p = parent.join(name);
    let m = std::fs::symlink_metadata(&p).ok()?;
    let n = size(&p);
    let done = if m.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
    done.ok().map(|_| n)
}

fn children(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(p).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn snapshots(base: &Path, live: &[String], now: SystemTime, cutoff: SystemTime, r: &mut Report) {
    for project in children(base) {
        let Some(uid) = project.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        // 只认项目 uid 起名的文件夹：别的不是这里写的，不碰
        if !real_dir(&project) || !crate::common::is_uid(&uid) {
            continue;
        }
        let Ok(_pen) = super::workers::try_take(&uid, SWEEPER, SWEEPER_TITLE) else {
            r.skipped.push(uid);
            continue;
        };
        if !live.contains(&uid) && old(&project, cutoff) {
            if let Some(n) = remove(base, &project) {
                r.projects += 1;
                r.bytes += n;
            }
            continue;
        }
        one_project(base, &project, now, cutoff, r);
    }
}

/// 一个项目（拿着它的笔）：`trash/` 里旧的几回、各影子仓库旧的 `pre/` 和引用
fn one_project(base: &Path, project: &Path, now: SystemTime, cutoff: SystemTime, r: &mut Report) {
    let trash = project.join("trash");
    if real_dir(&trash) {
        for round in children(&trash) {
            if old(&round, cutoff)
                && let Some(n) = remove(base, &round)
            {
                r.trash += 1;
                r.bytes += n;
            }
        }
        if children(&trash).is_empty() {
            let _ = std::fs::remove_dir(&trash);
        }
    }
    for shadow in children(project) {
        if shadow == trash || !real_dir(&shadow) || !shadow.join("HEAD").is_file() {
            continue;
        }
        let pre = shadow.join("pre");
        if real_dir(&pre) {
            for f in children(&pre) {
                if old(&f, cutoff)
                    && let Some(n) = remove(base, &f)
                {
                    r.pre += 1;
                    r.bytes += n;
                }
            }
        }
        if !super::undo::available() {
            continue;
        }
        let Ok(refs) = super::undo::pinned(&shadow) else { continue };
        let gone: Vec<String> = refs.into_iter().filter(|(_, at)| *at < ms(cutoff)).map(|(n, _)| n).collect();
        if gone.is_empty() {
            continue;
        }
        let was = size(&shadow);
        let grace = (ms(now) / 1000).saturating_sub(GRACE_SECS);
        match super::undo::unpin(&shadow, &gone, grace) {
            Ok(()) => {
                r.refs += gone.len();
                r.bytes += was.saturating_sub(size(&shadow));
            }
            Err(e) => eprintln!("清理旧快照：{e}"),
        }
    }
}

/// `runs/`：旧的文件删掉；文件夹删光了、自己也旧了（清之前的修改时间）就删掉
fn runs(base: &Path, cutoff: SystemTime, r: &mut Report) {
    for p in children(base) {
        runs_entry(base, &p, cutoff, r);
    }
}

fn runs_entry(base: &Path, p: &Path, cutoff: SystemTime, r: &mut Report) {
    if real_dir(p) {
        let was_old = mtime(p).is_some_and(|t| t < cutoff);
        for c in children(p) {
            runs_entry(base, &c, cutoff, r);
        }
        if was_old && children(p).is_empty() {
            let _ = remove(base, p);
        }
        return;
    }
    if mtime(p).is_some_and(|t| t < cutoff)
        && let Some(n) = remove(base, p)
    {
        r.runs += 1;
        r.bytes += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::undo::{self, Recorder, Undone};
    use std::process::Command;

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// 改修改时间：往里走，先改里面再改自己；软链接用 `touch -h` 改链接本身
    fn age(p: &Path, days: u64) {
        let t = SystemTime::now() - DAY * days as u32;
        let m = std::fs::symlink_metadata(p).unwrap();
        if m.is_symlink() {
            let stamp = touch_stamp(t);
            assert!(Command::new("touch").args(["-h", "-t", &stamp]).arg(p).status().unwrap().success());
            return;
        }
        if m.is_dir() {
            for c in children(p) {
                age(&c, days);
            }
        }
        std::fs::File::open(p).unwrap().set_modified(t).unwrap();
    }

    /// `touch -t` 的时刻（本地时区的 [[CC]YY]MMDDhhmm）：用 `date -r` 换算，不加依赖
    fn touch_stamp(t: SystemTime) -> String {
        let secs = t.duration_since(UNIX_EPOCH).unwrap().as_secs();
        let out = Command::new("date").args(["-r", &secs.to_string(), "+%Y%m%d%H%M"]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn shadow_of(data: &Path, project: &str, root: &Path) -> PathBuf {
        undo::Shadow::dir_of(data, project, root)
    }

    /// 把现在影子仓库里的引用全改成 `days` 天前拍的，对象也改旧（像真放了这么久）
    fn age_refs(dir: &Path, days: u64) {
        let at = ms(SystemTime::now() - DAY * days as u32);
        for (i, (name, _)) in undo::pinned(dir).unwrap().into_iter().enumerate() {
            let id = String::from_utf8(undo::bare(dir).args(["rev-parse", &name]).output().unwrap().stdout).unwrap();
            let new = format!("refs/pith/{at}-{i}");
            assert!(undo::bare(dir).args(["update-ref", &new, id.trim()]).status().unwrap().success());
            assert!(undo::bare(dir).args(["update-ref", "-d", &name]).status().unwrap().success());
        }
        age(&dir.join("objects"), days);
    }

    fn exists(dir: &Path, id: &str) -> bool {
        undo::bare(dir).args(["cat-file", "-e", id]).status().unwrap().success()
    }

    #[test]
    fn old_snapshots_trash_pre_and_runs_go_new_ones_stay() {
        if !undo::git_for_tests() {
            return;
        }
        let data = crate::db::tests::temp_dir("sweep-data");
        let proj = crate::db::tests::temp_dir("sweep-proj");
        let root = proj.canonicalize().unwrap();
        let live = vec!["SW000000000000000000000000".to_string()];
        write(&root.join("a.txt"), "first\n");
        // 一回（31 天前）：first → second
        let rec = Recorder::new(&data, "SW000000000000000000000000", vec![root.clone()]);
        rec.ensure();
        write(&root.join("a.txt"), "second\n");
        let old_round = rec.finish().unwrap();
        let shadow = shadow_of(&data, "SW000000000000000000000000", &root);
        age_refs(&shadow, 31);
        age(&shadow.join("pre"), 31);
        // 一回（新近）：second → third\r\n
        let rec = Recorder::new(&data, "SW000000000000000000000000", vec![root.clone()]);
        rec.ensure();
        write(&root.join("a.txt"), "third\r\n");
        let new_round = rec.finish().unwrap();
        // trash 里 31 天前、29 天前的两回；pre 里 29 天的一份
        let trash = data.join("snapshots/SW000000000000000000000000/trash");
        write(&trash.join("100/abc/old.md"), "old");
        write(&trash.join("200/abc/young.md"), "young");
        age(&trash.join("100"), 31);
        age(&trash.join("200"), 29);
        write(&shadow.join("pre/5.json"), "{}");
        age(&shadow.join("pre/5.json"), 29);
        // runs：31 天的、29 天的；一个只有旧文件的对话文件夹
        let runs = data.join("runs");
        write(&runs.join("c1/old.log"), "o");
        write(&runs.join("c1/young.log"), "y");
        write(&runs.join("c2/old.log"), "o");
        age(&runs.join("c1/old.log"), 31);
        age(&runs.join("c1/young.log"), 29);
        age(&runs.join("c2"), 31);
        let refs_before = undo::pinned(&shadow).unwrap().len();
        let first_before = old_round.folders[0].before.clone();
        assert!(exists(&shadow, &first_before));

        let r = sweep(&data, &live, SystemTime::now());
        assert_eq!((r.trash, r.runs, r.projects), (1, 2, 0), "{r:?}");
        assert!(r.pre >= 1 && r.refs >= 2 && r.bytes > 0 && r.skipped.is_empty(), "{r:?}");
        assert!(!trash.join("100").exists() && trash.join("200/abc/young.md").exists());
        assert!(shadow.join("pre/5.json").exists());
        assert!(!runs.join("c1/old.log").exists() && runs.join("c1/young.log").exists());
        assert!(!runs.join("c2").exists(), "删光了的旧文件夹删掉");
        assert_eq!(undo::pinned(&shadow).unwrap().len(), refs_before - r.refs);
        assert!(!exists(&shadow, &first_before), "被清的引用指着的对象没了");

        // 31 天前那一回：交回那句话，工作区一点没动
        assert_eq!(undo::undo(&data, &old_round, false), Err(undo::expired()));
        assert_eq!(std::fs::read(root.join("a.txt")).unwrap(), b"third\r\n");
        // 新近的那一回照样撤销，逐字节回来
        assert_eq!(undo::undo(&data, &new_round, false).unwrap(), Undone::Done(1));
        assert_eq!(std::fs::read(root.join("a.txt")).unwrap(), b"second\n");

        // 跑两次结果一样
        let again = sweep(&data, &live, SystemTime::now());
        assert!(again.is_empty() && again.bytes == 0, "{again:?}");
        assert!(trash.join("200/abc/young.md").exists() && runs.join("c1/young.log").exists());
    }

    #[test]
    fn projects_gone_from_the_library_go_only_when_all_old_and_busy_ones_wait() {
        let data = crate::db::tests::temp_dir("sweep-gone");
        let snaps = data.join("snapshots");
        write(&snaps.join("GA000000000000000000000000/abcd/HEAD"), "ref: refs/heads/main\n");
        write(&snaps.join("GA000000000000000000000000/trash/1/x/f.md"), "f");
        write(&snaps.join("GB000000000000000000000000/abcd/HEAD"), "ref: refs/heads/main\n");
        write(&snaps.join("GB000000000000000000000000/abcd/pre/9.json"), "{}");
        age(&snaps.join("GA000000000000000000000000"), 31);
        age(&snaps.join("GB000000000000000000000000"), 31);
        // 不是项目 uid 起名的文件夹不是这里写的：再旧也不碰
        write(&snaps.join("notes/x.txt"), "x");
        age(&snaps.join("notes"), 31);
        write(&snaps.join("GB000000000000000000000000/trash/2/x/f.md"), "new");
        // 有对话拿着笔的项目：这次跳过
        write(&snaps.join("BZ000000000000000000000000/trash/3/x/f.md"), "f");
        age(&snaps.join("BZ000000000000000000000000"), 31);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let pen = crate::project::workers::take("BZ000000000000000000000000", "conv-busy", "甲", &cancel, &|_| ()).unwrap();
        let live = vec!["BZ000000000000000000000000".to_string()];
        let r = sweep(&data, &live, SystemTime::now());
        assert_eq!(r.projects, 1, "{r:?}");
        assert!(!snaps.join("GA000000000000000000000000").exists());
        assert!(snaps.join("notes/x.txt").exists());
        assert!(snaps.join("GB000000000000000000000000/trash/2/x/f.md").exists(), "没全过期的留着");
        assert!(!snaps.join("GB000000000000000000000000/abcd/pre/9.json").exists(), "留着的项目里旧的 pre 照样清");
        assert_eq!(r.skipped, vec!["BZ000000000000000000000000".to_string()]);
        assert!(snaps.join("BZ000000000000000000000000/trash/3/x/f.md").exists());
        drop(pen);
        let r = sweep(&data, &live, SystemTime::now());
        assert_eq!((r.trash, r.skipped.len()), (1, 0), "{r:?}");
        assert!(!snaps.join("BZ000000000000000000000000/trash/3").exists());
    }

    #[test]
    fn symlinks_are_removed_not_followed() {
        let data = crate::db::tests::temp_dir("sweep-link");
        let outside = crate::db::tests::temp_dir("sweep-link-outside");
        write(&outside.join("keep/a.txt"), "keep");
        write(&outside.join("b.txt"), "keep");
        age(&outside, 31);
        let trash = data.join("snapshots/SK000000000000000000000000/trash/1");
        std::fs::create_dir_all(&trash).unwrap();
        std::os::unix::fs::symlink(outside.join("keep"), trash.join("link")).unwrap();
        age(&data.join("snapshots/SK000000000000000000000000"), 31);
        let runs = data.join("runs");
        std::fs::create_dir_all(runs.join("c")).unwrap();
        std::os::unix::fs::symlink(outside.join("b.txt"), runs.join("c/link.log")).unwrap();
        std::os::unix::fs::symlink(outside.join("keep"), runs.join("whole")).unwrap();
        age(&runs, 31);
        let r = sweep(&data, &["SK000000000000000000000000".to_string()], SystemTime::now());
        assert_eq!((r.trash, r.runs), (1, 2), "{r:?}");
        assert!(!trash.exists() && !runs.join("c/link.log").is_symlink() && !runs.join("whole").is_symlink());
        assert_eq!(std::fs::read_to_string(outside.join("keep/a.txt")).unwrap(), "keep", "外面的没动");
        assert_eq!(std::fs::read_to_string(outside.join("b.txt")).unwrap(), "keep");
    }

    #[test]
    fn a_symlinked_runs_or_snapshots_folder_is_left_alone() {
        let data = crate::db::tests::temp_dir("sweep-linkbase");
        let outside = crate::db::tests::temp_dir("sweep-linkbase-out");
        write(&outside.join("c/old.log"), "o");
        write(&outside.join("p/trash/1/f"), "o");
        age(&outside, 31);
        std::os::unix::fs::symlink(&*outside, data.join("runs")).unwrap();
        std::os::unix::fs::symlink(&*outside, data.join("snapshots")).unwrap();
        let r = sweep(&data, &[], SystemTime::now());
        assert!(r.is_empty(), "{r:?}");
        assert!(outside.join("c/old.log").exists() && outside.join("p/trash/1/f").exists());
    }
}
