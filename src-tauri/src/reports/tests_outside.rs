//! 外面改了报告的章节：配得上快照的能撤，配不上的照记；连着改的只列最近一次，前面的一份都不丢。

use super::tests::{NAME, fixture};
use super::*;
use crate::db::tests::TempDir;
use crate::notes::log::LogRow;
use crate::notes::{log_list, log_undo};
use crate::studio_index;

struct Desk {
    tmp: TempDir,
    studio: Studio,
    dir: PathBuf,
}

impl Desk {
    /// 一份两章的报告，App 刚启动：索引对过，基线拍过
    fn new(name: &str) -> Option<Desk> {
        if !undo::git_for_tests() {
            return None;
        }
        let (tmp, studio, dir) = fixture(name);
        let desk = Desk { tmp, studio, dir };
        desk.put("01.md", "# 引言\n\n甲\n");
        desk.put("正文/02.md", "# 结果\n\n甲\n");
        desk.start();
        desk.baseline();
        Some(desk)
    }
    fn put(&self, file: &str, text: &str) {
        fs::create_dir_all(self.dir.join(file).parent().unwrap()).unwrap();
        fs::write(self.dir.join(file), text).unwrap();
    }
    fn read(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.dir.join(file)).ok()
    }
    fn start(&self) {
        studio_index::sync(&studio_index::open(&self.tmp).unwrap(), &self.studio, &studio_index::TREES.map(str::to_string), false, true).unwrap();
    }
    fn baseline(&self) {
        let chapters = studio_index::chapters(&studio_index::open(&self.tmp).unwrap(), &self.studio).unwrap();
        undo::baseline(&self.tmp, &self.studio, &chapters, || false);
    }
    /// 盯盘那一下
    fn seen(&self) {
        studio_index::sync_outside(&studio_index::open(&self.tmp).unwrap(), &self.tmp, &self.studio, &["Reports".into()]).unwrap();
    }
    fn rows(&self) -> Vec<LogRow> {
        log_list(&self.studio, 100).unwrap().into_iter().filter(|r| r.entry.kind == "report" && r.entry.action == "external").collect()
    }
    fn undo(&self, row: &LogRow) -> Result<bool, String> {
        log_undo(&self.tmp, &self.studio, &row.entry.id)
    }
    fn pins(&self) -> usize {
        undo::pinned(&undo::Shadow::dir_of(&self.tmp, undo::STUDIO, &self.dir)).unwrap().len()
    }
}

#[test]
fn a_chapter_changed_outside_can_be_put_back() {
    let Some(desk) = Desk::new("outside-undo") else { return };
    desk.put("01.md", "# 引言\n\n乙\n");
    desk.put("新章.md", "# 新\n");
    fs::remove_file(desk.dir.join("正文/02.md")).unwrap();
    desk.seen();
    let rows = desk.rows();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r.can_undo && r.entry.round.as_ref().unwrap().files.len() == 1), "{rows:?}");
    // 只管自己那一章：别的章后来又改了，照样撤
    for (file, back) in [("01.md", Some("# 引言\n\n甲\n")), ("新章.md", None), ("正文/02.md", Some("# 结果\n\n甲\n"))] {
        let row = rows.iter().find(|r| r.entry.path.ends_with(file)).unwrap();
        assert!(desk.undo(row).unwrap(), "{file}");
        assert_eq!(desk.read(file).as_deref(), back);
    }
    // 撤完盯盘再看一眼：不当成外面又改了
    desk.seen();
    assert_eq!(log_list(&desk.studio, 100).unwrap().iter().filter(|r| r.entry.action == "external").count(), 3);
    // 改过以后又改了的，先问
    desk.put("01.md", "# 引言\n\n丙\n");
    desk.seen();
    let row = desk.rows().remove(0);
    desk.put("01.md", "# 引言\n\n丁\n");
    assert!(desk.undo(&row).unwrap_err().contains("后来又改过"));
}

#[test]
fn a_burst_shows_once_and_loses_nothing() {
    let Some(desk) = Desk::new("outside-burst") else { return };
    for text in ["乙", "丙", "丁"] {
        desk.put("01.md", text);
        desk.seen();
    }
    desk.put("正文/02.md", "另一章");
    desk.seen();
    let listed = || desk.rows().into_iter().filter(|r| r.entry.path.ends_with("01.md") && !r.undone).collect::<Vec<_>>();
    // 撤掉最近的，前一次就露出来，一步步退回到最早
    for back in ["丙", "乙", "# 引言\n\n甲\n"] {
        let rows = listed();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(desk.undo(&rows[0]).unwrap());
        assert_eq!(desk.read("01.md").unwrap(), back);
    }
    assert!(listed().is_empty());
    assert_eq!(desk.read("正文/02.md").unwrap(), "另一章");
}

/// 只存了一下、内容没变的：不记、不拍；基线没变也不再拍
#[test]
fn nothing_is_kept_when_nothing_changed() {
    let Some(desk) = Desk::new("outside-same") else { return };
    let pins = desk.pins();
    assert_eq!(pins, 1);
    desk.put("01.md", "# 引言\n\n甲\n");
    desk.seen();
    desk.baseline();
    assert_eq!((desk.rows().len(), desk.pins()), (0, pins));
}

/// 没拍到「之前」的（App 没开着时改的、去抖的工夫里改了两次的中间那份）：照记，不拿别的顶
#[test]
fn a_change_without_its_before_has_no_undo() {
    let Some(desk) = Desk::new("outside-missed") else { return };
    desk.put("01.md", "关着时改的");
    desk.start();
    assert!(desk.rows().is_empty());
    desk.put("01.md", "基线还没拍就又改了");
    desk.seen();
    let rows = desk.rows();
    assert!(rows.len() == 1 && !rows[0].can_undo, "{rows:?}");
    // 从这里起又接得上
    desk.put("01.md", "再改");
    desk.seen();
    let rows = desk.rows();
    assert!(rows[0].can_undo);
    desk.undo(&rows[0]).unwrap();
    assert_eq!(desk.read("01.md").unwrap(), "基线还没拍就又改了");
}

/// 外面刚改、盯盘还没记，Pith 就接着写：外面那次先记下，两次都撤得回去
#[test]
fn pith_writing_right_after_keeps_both() {
    let Some(desk) = Desk::new("outside-then-pith") else { return };
    desk.put("01.md", "外面改的");
    write(&desk.tmp, &desk.studio, &format!("Reports/{NAME}"), "01.md", "Pith 写的", Some(&notes::form::rev("外面改的")), "测试", "m", &notes::NEVER).map_err(|e| format!("{e:?}")).unwrap();
    desk.seen();
    let rows: Vec<_> = log_list(&desk.studio, 100).unwrap().into_iter().filter(|r| r.entry.path.ends_with("01.md")).collect();
    assert_eq!(rows.iter().map(|r| r.entry.action == "external").collect::<Vec<_>>(), [false, true], "{rows:?}");
    for (row, back) in rows.iter().zip(["外面改的", "# 引言\n\n甲\n"]) {
        desk.undo(row).unwrap();
        assert_eq!(desk.read("01.md").unwrap(), back);
    }
}

/// 一次改了几十章：git 都在写事务外面起，起几次和有几章无关；写不进库的整批退回，再来一遍一条不多一条不少
#[test]
fn many_chapters_at_once_do_not_hold_the_index() {
    let Some(desk) = Desk::new("outside-many") else { return };
    let name = |i: usize| if i.is_multiple_of(2) { format!("章 {i:02}.md") } else { format!("正文/\"{i:02}\".md") };
    for i in 0..40 {
        desk.put(&name(i), &format!("# 第 {i} 章\n\n甲\n"));
    }
    desk.start();
    desk.baseline();
    for i in 0..40 {
        desk.put(&name(i), &format!("# 第 {i} 章\n\n乙\n"));
    }
    let pins = desk.pins();
    let c = studio_index::open(&desk.tmp).unwrap();
    let sync = || {
        let before = undo::RUNS.get();
        let clock = std::time::Instant::now();
        let done = studio_index::sync_outside(&c, &desk.tmp, &desk.studio, &["Reports".into()]);
        eprintln!("40 章：{:?}，git {} 次", clock.elapsed(), undo::RUNS.get() - before);
        (done, undo::RUNS.get() - before)
    };
    // 别的连接正写着库：卡在开写事务那一步，快照这时已经全拍好了
    let other = studio_index::open(&desk.tmp).unwrap();
    other.execute_batch("BEGIN; DELETE FROM search.studio_vecs;").unwrap();
    c.busy_timeout(std::time::Duration::ZERO).unwrap();
    let (blocked, runs) = sync();
    assert!(blocked.is_err());
    assert_eq!(desk.pins(), pins + 80);
    assert!(desk.rows().is_empty());
    other.execute_batch("ROLLBACK").unwrap();
    let (done, again) = sync();
    done.unwrap();
    assert!(runs <= 6 && again == runs, "写事务里还起了 git：{runs}、{again}");
    desk.seen();
    let rows = desk.rows();
    assert_eq!(rows.len(), 40);
    assert!(rows.iter().all(|r| r.can_undo && r.entry.round.as_ref().unwrap().files.len() == 1));
    // 一章一份：撤一章不带上别的
    for i in [6, 7] {
        let row = rows.iter().find(|r| r.entry.path.ends_with(&name(i))).unwrap();
        assert!(desk.undo(row).unwrap());
        assert_eq!(desk.read(&name(i)).unwrap(), format!("# 第 {i} 章\n\n甲\n"));
    }
    assert_eq!(desk.read(&name(8)).unwrap(), "# 第 8 章\n\n乙\n");
}

/// 日志记不上：索引一起退回，好了再来照样每章一条、能撤
#[test]
fn a_log_that_cannot_be_written_puts_the_whole_batch_back() {
    let Some(desk) = Desk::new("outside-nolog") else { return };
    desk.put("01.md", "乙");
    desk.put("正文/02.md", "乙");
    let log = desk.studio.root.join(".pith/log.jsonl");
    let kept = fs::read(&log).unwrap_or_default();
    let _ = fs::remove_file(&log);
    fs::create_dir(&log).unwrap();
    let sync = || studio_index::sync_outside(&studio_index::open(&desk.tmp).unwrap(), &desk.tmp, &desk.studio, &["Reports".into()]);
    assert!(sync().is_err());
    fs::remove_dir(&log).unwrap();
    fs::write(&log, kept).unwrap();
    sync().unwrap();
    sync().unwrap();
    let rows = desk.rows();
    assert!(rows.len() == 2 && rows.iter().all(|r| r.can_undo), "{rows:?}");
}

/// 整个报告文件夹改名：合成一条，旧名新名都在里面，没有快照；之后在新文件夹里改的接得上
#[test]
fn a_renamed_report_folder_is_one_entry_with_both_names() {
    let Some(desk) = Desk::new("outside-rename") else { return };
    let new = desk.dir.with_file_name("新名字");
    fs::rename(&desk.dir, &new).unwrap();
    desk.seen();
    let rows = desk.rows();
    assert!(rows.len() == 1 && !rows[0].can_undo, "{rows:?}");
    let hashes = &rows[0].entry.hashes;
    assert_eq!((hashes.values().filter(|h| h.is_none()).count(), hashes.values().filter(|h| h.is_some()).count()), (2, 2));
    fs::write(new.join("01.md"), "改名以后改的").unwrap();
    desk.seen();
    let row = desk.rows().remove(0);
    assert!(row.can_undo);
    desk.undo(&row).unwrap();
    assert_eq!(fs::read_to_string(new.join("01.md")).unwrap(), "# 引言\n\n甲\n");
}

/// Studio 的快照也只留 30 天：旧的清掉，日志里那几条不再给撤；一章再久没动，留着的最后一份「之前」不能清
#[test]
fn old_shots_go_but_every_chapter_keeps_one_to_go_back_to() {
    use crate::project::sweep::{self, tests::{age, age_refs}};
    use std::time::SystemTime;
    let Some(desk) = Desk::new("outside-sweep") else { return };
    let shadow = undo::Shadow::dir_of(&desk.tmp, undo::STUDIO, &desk.dir);
    write(&desk.tmp, &desk.studio, &format!("Reports/{NAME}"), "01.md", "第二稿", Some(&notes::form::rev("# 引言\n\n甲\n")), "测试", "m", &notes::NEVER).map_err(|e| format!("{e:?}")).unwrap();
    desk.start();
    let mine = |desk: &Desk| log_list(&desk.studio, 100).unwrap().into_iter().find(|r| r.entry.action == "update").unwrap();
    assert!(mine(&desk).can_undo);

    // 过了 31 天：引用、`pre/`、撤销挪走的都旧了，日志里的时刻也是
    age_refs(&shadow, 31);
    age(&shadow.join("pre"), 31);
    let trash = desk.tmp.join("snapshots/studio/trash/1");
    fs::create_dir_all(&trash).unwrap();
    fs::write(trash.join("旧.md"), "旧").unwrap();
    age(&trash, 31);
    let log = desk.studio.root.join(".pith/log.jsonl");
    let aged: String = fs::read_to_string(&log).unwrap().lines().map(|line| {
        let mut entry: serde_json::Value = serde_json::from_str(line).unwrap();
        for folder in entry["round"]["folders"].as_array_mut().into_iter().flatten() {
            folder["at"] = serde_json::json!(folder["at"].as_u64().unwrap() - 31 * sweep::DAY_MS);
        }
        format!("{entry}\n")
    }).collect();
    fs::write(&log, aged).unwrap();
    let old = desk.pins();

    // 正在写、这个影子仓库没拍成基线：都不动
    let held = WriteGuard::take(&desk.studio).unwrap();
    let busy = sweep::studio(&desk.tmp, &desk.studio, &[], SystemTime::now());
    assert!(busy.is_empty() && !busy.skipped.is_empty(), "{busy:?}");
    drop(held);
    assert_eq!(sweep::studio(&desk.tmp, &desk.studio, std::slice::from_ref(&shadow), SystemTime::now()).refs, 0);
    assert_eq!(desk.pins(), old);

    // 盯盘每天的那一下：先拍基线，再清旧的
    desk.baseline();
    let done = sweep::studio(&desk.tmp, &desk.studio, &[], SystemTime::now());
    assert_eq!((done.refs, done.skipped.len()), (old, 0), "{done:?}");
    assert!(done.pre > 0 && !trash.exists(), "{done:?}");
    assert!(desk.pins() > 0);
    let row = mine(&desk);
    assert!(!row.can_undo);
    assert!(desk.undo(&row).unwrap_err().contains("超过 30 天"));
    assert_eq!(desk.read("01.md").unwrap(), "第二稿");

    // 31 天没动过的两章，外面改了照样撤得回
    desk.put("01.md", "外面改的");
    desk.put("正文/02.md", "外面改的");
    desk.seen();
    let rows = desk.rows();
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert!(row.can_undo && desk.undo(row).unwrap(), "{row:?}");
    }
    assert_eq!((desk.read("01.md").unwrap(), desk.read("正文/02.md").unwrap()), ("第二稿".into(), "# 结果\n\n甲\n".into()));
}

#[test]
fn external_chapter_undo_restores_parent_spelling() {
    let Some(desk) = Desk::new("outside-directory-case") else { return };
    desk.put("Draft/Intro.md", "初稿");
    desk.start();
    desk.baseline();
    fs::rename(desk.dir.join("Draft"), desk.dir.join("draft")).unwrap();
    desk.seen();
    let rows = desk.rows();
    assert_eq!(rows.len(), 1);
    assert!(desk.undo(&rows[0]).unwrap());
    assert_eq!(desk.read("Draft/Intro.md").as_deref(), Some("初稿"));
    assert!(fs::read_dir(&desk.dir).unwrap().any(|e| e.unwrap().file_name() == "Draft"));
}

#[test]
fn a_renamed_chapter_goes_back_in_one_step() {
    let Some(desk) = Desk::new("outside-chapter-rename") else { return };
    fs::rename(desk.dir.join("01.md"), desk.dir.join("正文/序.md")).unwrap();
    desk.seen();
    let rows = desk.rows();
    assert_eq!(rows.len(), 1);
    let entry = &rows[0].entry;
    assert_eq!(entry.hashes.len(), 2);
    assert_eq!(entry.round.as_ref().unwrap().files.len(), 2);
    assert!(desk.undo(&rows[0]).unwrap());
    assert_eq!(desk.read("01.md").unwrap(), "# 引言\n\n甲\n");
    assert!(desk.read("正文/序.md").is_none());
}

#[test]
fn sweep_keeps_the_indexed_copy_while_a_save_is_pending() {
    use crate::project::sweep;
    let Some(desk) = Desk::new("outside-pending") else { return };
    let dir = undo::Shadow::dir_of(&desk.tmp, undo::STUDIO, &desk.dir);
    sweep::tests::age_refs(&dir, 31);
    desk.put("01.md", "还没进索引");
    let chapters = studio_index::chapters(&studio_index::open(&desk.tmp).unwrap(), &desk.studio).unwrap();
    let skip = undo::baseline(&desk.tmp, &desk.studio, &chapters, || false);
    let cleaned = sweep::studio(&desk.tmp, &desk.studio, &skip, std::time::SystemTime::now());
    assert_eq!(cleaned.refs, 0);
    desk.seen();
    assert!(desk.undo(&desk.rows()[0]).unwrap());
    assert_eq!(desk.read("01.md").unwrap(), "# 引言\n\n甲\n");
}

/// 一章是快照不收的（忽略的），别的章照样拍基线
#[test]
fn an_ignored_chapter_does_not_block_the_others() {
    let Some(desk) = Desk::new("outside-ignored") else { return };
    desk.put(".gitignore", "草稿.md\n");
    desk.put("草稿.md", "# 草稿\n");
    desk.put("新章.md", "# 新\n");
    desk.start();
    let chapters = studio_index::chapters(&studio_index::open(&desk.tmp).unwrap(), &desk.studio).unwrap();
    assert!(chapters.iter().any(|(path, _)| path.ends_with("草稿.md")));
    assert!(undo::baseline(&desk.tmp, &desk.studio, &chapters, || false).is_empty());
    desk.put("新章.md", "外面改的");
    desk.seen();
    let rows = desk.rows();
    assert!(desk.undo(rows.iter().find(|r| r.entry.path.ends_with("新章.md")).unwrap()).unwrap());
    assert_eq!(desk.read("新章.md").unwrap(), "# 新\n");
}

#[test]
fn baseline_keeps_exact_indexed_bytes() {
    let Some(desk) = Desk::new("outside-exact") else { return };
    desk.put("extra.md", "abc\r\n");
    desk.start();
    let chapters = studio_index::chapters(&studio_index::open(&desk.tmp).unwrap(), &desk.studio).unwrap();
    let changed = std::cell::Cell::new(false);
    undo::baseline(&desk.tmp, &desk.studio, &chapters, || {
        if changed.replace(true) {
            desk.put("extra.md", "new");
        }
        false
    });
    assert_eq!(desk.read("extra.md").unwrap(), "new");
    desk.seen();
    assert!(desk.undo(&desk.rows()[0]).unwrap());
    assert_eq!(desk.read("extra.md").unwrap(), "abc\r\n");
}
