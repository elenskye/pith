//! 原件的名字、改名、认回来、缺失、删进废纸篓、后台扫（合成数据、临时目录）。

use super::*;
use crate::db::tests::{TempDir, memory_db, temp_dir};
use crate::edit::{self, CreatorInput, ItemPatch, Target};

struct W {
    dir: TempDir,
    c: Connection,
    studio: Studio,
}

fn world(name: &str) -> W {
    let dir = temp_dir(name);
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    W { c: memory_db(), studio, dir }
}

fn person(family: &str) -> CreatorInput {
    CreatorInput { role: "author".into(), family: Some(family.into()), given: Some("A.".into()), literal: None }
}

impl W {
    fn item(&self, title: Option<&str>, date: Option<&str>, creators: Vec<CreatorInput>) -> i64 {
        let id = edit::item_create(&self.c, "journalArticle", None).unwrap();
        self.set(id, title, date, Some(creators));
        id
    }

    fn set(&self, id: i64, title: Option<&str>, date: Option<&str>, creators: Option<Vec<CreatorInput>>) {
        let mut fields = std::collections::BTreeMap::new();
        if let Some(t) = title {
            fields.insert("title".to_string(), t.to_string());
        }
        if let Some(d) = date {
            fields.insert("date".to_string(), d.to_string());
        }
        edit::item_update(&self.c, id, &ItemPatch { fields, creators, ..Default::default() }).unwrap();
    }

    /// 一份文件挂到条目下（文件内容 `body`，原文件名 `name`）
    fn attach(&self, item: Option<i64>, name: &str, body: &str) -> i64 {
        let src = self.dir.join("src").join(name);
        std::fs::create_dir_all(src.parent().unwrap()).unwrap();
        std::fs::write(&src, body).unwrap();
        edit::attachment_add(&self.c, &self.studio, item, &src).unwrap().0
    }

    fn rel(&self, att: i64) -> String {
        self.c.query_row("SELECT path FROM attachments WHERE id = ?1", [att], |r| r.get(0)).unwrap()
    }

    fn abs(&self, att: i64) -> PathBuf {
        self.studio.abs(&self.rel(att)).unwrap()
    }

    fn status(&self, att: i64) -> String {
        self.c.query_row("SELECT status FROM attachments WHERE id = ?1", [att], |r| r.get(0)).unwrap()
    }
}

fn writable(p: &Path) {
    set_read_only(p, false);
}

#[test]
fn names_cover_missing_parts_bad_characters_and_long_titles() {
    let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(main_stem(&n(&["Smith"]), Some(2019), Some("A Study")).as_deref(), Some("Smith 2019 A Study"));
    assert_eq!(main_stem(&n(&["Smith", "Jones"]), Some(2019), Some("A Study")).as_deref(), Some("Smith & Jones 2019 A Study"));
    assert_eq!(main_stem(&n(&["Smith", "Jones", "Lee"]), Some(2019), Some("A Study")).as_deref(), Some("Smith et al. 2019 A Study"));
    assert_eq!(main_stem(&[], Some(2019), Some("A Study")).as_deref(), Some("2019 A Study"), "没有作者");
    assert_eq!(main_stem(&n(&["Smith"]), None, Some("A Study")).as_deref(), Some("Smith A Study"), "没有年份");
    assert_eq!(main_stem(&n(&["Smith"]), Some(2019), None).as_deref(), Some("Smith 2019"), "没有题名");
    assert_eq!(main_stem(&[], None, Some("国富论")).as_deref(), Some("国富论"));
    assert_eq!(main_stem(&[], Some(20190), Some("T")).as_deref(), Some("T"), "年份不像年份就不要");
    assert_eq!(main_stem(&[], None, None), None);
    assert_eq!(main_stem(&[], None, Some(" ./?* ")), None, "全是不能用的字");
    // 不能用的字、控制字符、多余空白、首尾的句点
    assert_eq!(clean("a/b\\c:d*e?f\"g<h>i|j\tk\u{0}l"), "abcdefghij k l");
    assert_eq!(clean("  ..Title.  "), "Title");
    // 太长：120 个字符；中文 3 字节一个，200 字节先到
    let long_en = "word ".repeat(60);
    let s = main_stem(&[], None, Some(&long_en)).unwrap();
    assert!(s.chars().count() <= 120 && !s.ends_with(' '), "{s}");
    let long_zh = "论".repeat(100);
    let s = main_stem(&[], None, Some(&long_zh)).unwrap();
    assert!(s.len() <= 200 && s.chars().count() == 66, "{}", s.len());
}

#[test]
fn files_land_in_item_folders_named_after_the_item() {
    let w = world("orig-names");
    let item = w.item(Some("Trade: Is It Good?"), Some("2019-05-01"), vec![person("Smith"), person("Jones")]);
    let main = w.attach(Some(item), "download (3).pdf", "%PDF main");
    assert_eq!(w.rel(main), format!("Library/{item}/Smith & Jones 2019 Trade Is It Good.pdf"));
    // 第二个附件：原文件名
    let second = w.attach(Some(item), "supplement.pdf", "%PDF other");
    assert_eq!(w.rel(second), format!("Library/{item}/supplement.pdf"));
    // 同名的：加 2
    let third = w.attach(Some(item), "supplement.pdf", "%PDF third");
    assert_eq!(w.rel(third), format!("Library/{item}/supplement 2.pdf"));
    // 没有父条目：Library/a<附件号>
    let alone = w.attach(None, "notes.txt", "独立");
    assert_eq!(w.rel(alone), format!("Library/a{alone}/notes.txt"));
    // 作者、年份、题名都没有：原文件名
    let bare = w.item(None, None, vec![]);
    let b = w.attach(Some(bare), "scan 01.pdf", "%PDF bare");
    assert_eq!(w.rel(b), format!("Library/{bare}/scan 01.pdf"));
    // 没有著者用编者
    let ed = w.item(Some("Handbook"), Some("1999"), vec![CreatorInput { role: "editor".into(), family: Some("Ng".into()), given: None, literal: None }]);
    let e = w.attach(Some(ed), "x.pdf", "%PDF ed");
    assert_eq!(w.rel(e), format!("Library/{ed}/Ng 1999 Handbook.pdf"));
    // 都只读
    for a in [main, second, third, alone, b, e] {
        assert!(std::fs::metadata(w.abs(a)).unwrap().permissions().readonly());
    }
}

#[test]
fn originals_never_land_behind_a_symlinked_folder() {
    let w = world("orig-symlink");
    let item = w.item(Some("Linked"), Some("2020"), vec![person("Smith")]);
    let elsewhere = w.dir.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let src = w.dir.join("src/a.pdf");
    std::fs::create_dir_all(src.parent().unwrap()).unwrap();
    std::fs::write(&src, "%PDF linked").unwrap();
    let empty = |d: &Path| std::fs::read_dir(d).unwrap().count() == 0;

    // Library 本身是软链接：不存
    let lib = w.studio.library();
    std::fs::remove_dir(&lib).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &lib).unwrap();
    let e = edit::attachment_add(&w.c, &w.studio, Some(item), &src).unwrap_err();
    assert!(e.contains("实际文件夹"), "{e}");
    assert!(empty(&elsewhere));
    std::fs::remove_file(&lib).unwrap();
    std::fs::create_dir(&lib).unwrap();

    // 条目文件夹是软链接：不存，也不留临时文件
    std::os::unix::fs::symlink(&elsewhere, lib.join(item.to_string())).unwrap();
    let e = edit::attachment_add(&w.c, &w.studio, Some(item), &src).unwrap_err();
    assert!(e.contains("实际文件夹"), "{e}");
    assert!(empty(&elsewhere));
    assert!(std::fs::read_dir(&lib).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(".incoming")));
    let n: i64 = w.c.query_row("SELECT COUNT(*) FROM attachments WHERE path IS NOT NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);

    // 换成实际文件夹以后照常
    std::fs::remove_file(lib.join(item.to_string())).unwrap();
    let att = w.attach(Some(item), "a.pdf", "%PDF linked");
    assert_eq!(w.rel(att), format!("Library/{item}/Smith 2020 Linked.pdf"));
    assert!(empty(&elsewhere));
}

/// 已有的条目文件夹后来换成软链接：改题名不改名、永久删除不挪走，都不碰 Studio 外面的文件
#[test]
fn a_symlinked_item_folder_is_never_renamed_into_or_trashed() {
    let w = world("orig-symlink-existing");
    let backups = w.dir.join("backups");
    std::fs::create_dir_all(&backups).unwrap();
    let bin = Trash::Folder(w.dir.join("Trash"));
    let item = w.item(Some("Old Title"), Some("2020"), vec![person("Smith")]);
    let att = w.attach(Some(item), "a.pdf", "%PDF moved out");
    let name = w.abs(att).file_name().unwrap().to_owned();
    let folder = w.studio.library().join(item.to_string());
    let outside = w.dir.join("outside");
    std::fs::rename(&folder, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &folder).unwrap();

    w.set(item, Some("New Title"), None, None);
    sync(&w.c, &w.studio, &[item]);
    assert!(!sync_one(&w.c, &w.studio, att).unwrap());
    assert!(outside.join(&name).is_file(), "名字没改");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);

    edit::trash(&w.c, &[Target::item(item)]).unwrap();
    let (report, _) = edit::delete_forever(&w.c, &backups, &w.studio, &bin, &[Target::item(item)]).unwrap();
    assert_eq!(report.files_removed, 0);
    assert!(outside.join(&name).is_file(), "没挪进废纸篓");
    assert!(folder.symlink_metadata().unwrap().is_symlink());
}

/// 网页快照的资源文件：已有的子文件夹是软链接就不放，没有的逐级建成实际文件夹
#[test]
fn snapshot_resources_never_follow_a_symlinked_subfolder() {
    let w = world("orig-beside-symlink");
    let item = w.item(Some("Page"), None, vec![]);
    let att = w.attach(Some(item), "page.html", "<html></html>");
    let main = w.abs(att);
    let src = w.dir.join("src/fig.png");
    std::fs::write(&src, "png").unwrap();
    let (sha, _) = zotero_import::util::hash_file(&src).unwrap();
    let outside = w.dir.join("outside-images");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, main.with_file_name("images")).unwrap();
    assert!(place_beside(&main, "images/fig.png", &src, &sha).unwrap_err().contains("实际文件夹"));
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    let placed = place_beside(&main, "assets/deep/fig.png", &src, &sha).unwrap().unwrap();
    assert_eq!(std::fs::read(&placed).unwrap(), b"png");
    assert!(main.with_file_name("assets").symlink_metadata().unwrap().is_dir());
}

#[test]
fn a_title_change_renames_but_a_name_the_owner_chose_stays() {
    let w = world("orig-rename");
    let item = w.item(Some("Old Title"), Some("2020"), vec![person("Doe")]);
    let a = w.attach(Some(item), "a.pdf", "%PDF a");
    w.set(item, Some("New Title"), None, None);
    sync(&w.c, &w.studio, &[item]);
    assert_eq!(w.rel(a), format!("Library/{item}/Doe 2020 New Title.pdf"));
    assert!(!w.studio.library().join(item.to_string()).join("Doe 2020 Old Title.pdf").exists());
    // 站主在 Finder 里改了名：认回来，以后改题名不再动它
    let mine = w.studio.library().join(item.to_string()).join("我的名字.pdf");
    std::fs::rename(w.abs(a), &mine).unwrap();
    assert_eq!(file(&w.c, &w.studio, a).unwrap(), Some(mine.clone()));
    w.set(item, Some("Third Title"), None, None);
    sync(&w.c, &w.studio, &[item]);
    assert_eq!(w.abs(a), mine);
    // 经命令改（after_change 那条路）：题名一样就不动
    assert!(!sync_one(&w.c, &w.studio, a).unwrap());
}

#[test]
fn moved_files_are_found_and_missing_ones_come_back() {
    let w = world("orig-find");
    let item = w.item(Some("Paper"), None, vec![person("Roe")]);
    let a = w.attach(Some(item), "p.pdf", "%PDF paper");
    let at = w.abs(a);
    // 挪到 Library 里别的地方（换了名字）：按内容认回来
    let elsewhere = w.studio.library().join("整理过").join("roe.pdf");
    std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
    std::fs::rename(&at, &elsewhere).unwrap();
    assert_eq!(file(&w.c, &w.studio, a).unwrap(), Some(elsewhere.clone()));
    assert_eq!(w.rel(a), "Library/整理过/roe.pdf");
    // 挪出 Library：缺失
    let out = w.dir.join("outside.pdf");
    std::fs::rename(&elsewhere, &out).unwrap();
    assert_eq!(file(&w.c, &w.studio, a).unwrap(), None);
    assert_eq!(w.status(a), "missing");
    assert!(crate::protocol::locate(&w.c, &w.studio, &format!("/{a}")).is_err());
    // 拿回来（放哪都行）：变回正常
    std::fs::rename(&out, &at).unwrap();
    assert_eq!(file(&w.c, &w.studio, a).unwrap(), Some(at.clone()));
    assert_eq!(w.status(a), "ok");
    // 挪走时找的是内容：同样大小、内容不同的不认
    let fake = w.studio.library().join("假的.pdf");
    std::fs::rename(&at, w.dir.join("away.pdf")).unwrap();
    std::fs::write(&fake, "%PDF papes").unwrap();
    assert_eq!(file(&w.c, &w.studio, a).unwrap(), None);
    writable(&fake);
}

#[test]
fn the_same_content_on_two_items_is_two_files() {
    let w = world("orig-same");
    let one = w.item(Some("One"), None, vec![]);
    let two = w.item(Some("Two"), None, vec![]);
    let a = w.attach(Some(one), "same.pdf", "%PDF same");
    let b = w.attach(Some(two), "same.pdf", "%PDF same");
    assert_ne!(w.abs(a), w.abs(b));
    assert!(w.abs(a).is_file() && w.abs(b).is_file());
    assert_eq!(w.c.query_row("SELECT COUNT(*) FROM files", [], |r| r.get::<_, i64>(0)).unwrap(), 1, "内容只记一条");
    // 一份不见了：不去抢另一条的那份
    let gone = w.abs(a);
    writable(&gone);
    std::fs::remove_file(&gone).unwrap();
    assert_eq!(file(&w.c, &w.studio, a).unwrap(), None);
    assert_eq!(file(&w.c, &w.studio, b).unwrap(), Some(w.abs(b)));
}

#[test]
fn deleting_forever_moves_the_file_to_the_trash_and_drops_the_folder() {
    let w = world("orig-delete");
    let backups = w.dir.join("backups");
    std::fs::create_dir_all(&backups).unwrap();
    let bin = Trash::Folder(w.dir.join("Trash"));
    let keep = w.item(Some("Keep"), None, vec![]);
    let drop = w.item(Some("Drop"), None, vec![]);
    let k = w.attach(Some(keep), "same.pdf", "%PDF same");
    let d = w.attach(Some(drop), "same.pdf", "%PDF same");
    let name = w.abs(d).file_name().unwrap().to_owned();
    edit::trash(&w.c, &[Target::item(drop)]).unwrap();
    // 进回收站：文件不动
    assert!(w.abs(d).is_file());
    let (report, _) = edit::delete_forever(&w.c, &backups, &w.studio, &bin, &[Target::item(drop)]).unwrap();
    assert_eq!(report.files_removed, 1);
    assert!(w.dir.join("Trash").join(&name).is_file());
    assert!(!w.studio.library().join(drop.to_string()).exists(), "空了的文件夹删掉");
    assert!(w.abs(k).is_file(), "同样内容的另一份不动");
    assert!(w.studio.library().is_dir());
}

#[test]
fn tests_never_use_the_system_trash() {
    let dir = temp_dir("orig-trash-guard");
    assert_eq!(Trash::for_data(&dir), Trash::Folder(dir.join("Trash")));
    let p = dir.join("x.pdf");
    std::fs::write(&p, "x").unwrap();
    // 调试构建、测试里系统废纸篓那条路是空的：放不进去，文件原样在
    assert!(Trash::System.put(&p).is_err());
    assert!(p.is_file());
}

#[test]
fn merging_moves_files_into_the_masters_folder() {
    let w = world("orig-merge");
    let master = w.item(Some("Master"), None, vec![]);
    let other = w.item(Some("Other"), None, vec![]);
    let a = w.attach(Some(other), "o.pdf", "%PDF other");
    let refs = edit::items_merge(&w.c, master, &[other]).unwrap();
    sync(&w.c, &w.studio, &items_of(&w.c, &refs));
    assert_eq!(w.rel(a), format!("Library/{master}/Master.pdf"), "并过来成了 master 的主文件");
    assert!(!w.studio.library().join(other.to_string()).exists());
}

#[test]
fn the_background_scan_finds_marks_and_renames() {
    let w = world("orig-scan");
    let item = w.item(Some("Before"), None, vec![]);
    let moved = w.attach(Some(item), "m.pdf", "%PDF moved");
    let lost = w.attach(Some(item), "l.pdf", "%PDF lost");
    let renamed_item = w.item(Some("Name"), None, vec![]);
    let r = w.attach(Some(renamed_item), "r.pdf", "%PDF rename");
    let elsewhere = w.studio.library().join("m.pdf");
    std::fs::rename(w.abs(moved), &elsewhere).unwrap();
    let lost_at = w.abs(lost);
    let out = w.dir.join("l.pdf");
    std::fs::rename(&lost_at, &out).unwrap();
    // 题名在别处改了（没经过 sync）
    w.c.execute("UPDATE items SET title = 'Name Changed' WHERE id = ?1", [renamed_item]).unwrap();
    // 没设位置：Studio 是 `<数据目录>/Studio`，正好是这里那个
    let (dir, studio) = (w.dir, w.studio);
    let db = std::sync::Mutex::new(w.c);
    let s = scan(&db, &dir).unwrap();
    assert_eq!((s.found, s.missing, s.back), (1, 1, 0), "{s:?}");
    assert_eq!(s.renamed, 1, "{s:?}");
    let c = db.into_inner().unwrap();
    let rel = |id: i64| -> String { c.query_row("SELECT path FROM attachments WHERE id = ?1", [id], |x| x.get(0)).unwrap() };
    let st = |id: i64| -> String { c.query_row("SELECT status FROM attachments WHERE id = ?1", [id], |x| x.get(0)).unwrap() };
    assert_eq!(rel(moved), "Library/m.pdf");
    assert_eq!(st(lost), "missing");
    assert_eq!(rel(r), format!("Library/{renamed_item}/Name Changed.pdf"));
    // 拿回来再扫：变回正常
    std::fs::rename(&out, &lost_at).unwrap();
    let db = std::sync::Mutex::new(c);
    assert_eq!(scan(&db, &dir).unwrap(), Scanned { back: 1, ..Default::default() });
    let _ = studio;
}
