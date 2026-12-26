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
    write(&desk.tmp, &desk.studio, &format!("Reports/{NAME}"), "01.md", "Pith 写的", Some(&notes::form::rev("外面改的")), "测试", "m").map_err(|e| format!("{e:?}")).unwrap();
    desk.seen();
    let rows: Vec<_> = log_list(&desk.studio, 100).unwrap().into_iter().filter(|r| r.entry.path.ends_with("01.md")).collect();
    assert_eq!(rows.iter().map(|r| r.entry.action == "external").collect::<Vec<_>>(), [false, true], "{rows:?}");
    for (row, back) in rows.iter().zip(["外面改的", "# 引言\n\n甲\n"]) {
        desk.undo(row).unwrap();
        assert_eq!(desk.read("01.md").unwrap(), back);
    }
}
