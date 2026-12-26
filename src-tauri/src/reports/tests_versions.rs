//! 成品 Word 的认法：文件夹改了名、复制过、重建过，都照排版记录认。

use super::readback::ReadbackArgs;
use super::tests::{NAME, TEMPLATE, fixture, rev_of};
use super::tests_fork::{BEFORE_PUBLISH, BEFORE_RECHECK, SUB, check, full, go, put, refused, tree};
use super::*;
use crate::notes::{log_list, log_undo};

fn sort(studio: &Studio, folder: &str) -> Result<Typeset, Rejected> {
    typeset(studio, folder, TEMPLATE, &Cancel::new())
}

/// 站主在 Word 里改了字
fn edit(path: &Path, from: &str, to: &str) {
    let mut pkg = engine_word::package::Package::read(&fs::read(path).unwrap()).unwrap();
    let xml = pkg.get_str("word/document.xml").unwrap();
    assert!(xml.contains(from), "{from}");
    pkg.set("word/document.xml", xml.replace(from, to).into_bytes());
    fs::write(path, pkg.write().unwrap()).unwrap();
}

fn read_back(studio: &Studio, folder: &str) -> serde_json::Value {
    readback::run(studio, folder, &ReadbackArgs::default(), &Cancel::new()).unwrap().data
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() { copy_tree(&path, &target) } else { fs::copy(&path, &target).map(|_| ()).unwrap() }
    }
}

#[test]
fn a_renamed_report_still_knows_its_word() {
    let (tmp, studio, dir) = fixture("versions-renamed");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    sort(&studio, NAME).unwrap();
    let new = dir.with_file_name("新名");
    fs::rename(&dir, &new).unwrap();
    let old = new.join("抽样报告-v1.docx");
    edit(&old, "原来的话", "站主的话");
    // 没读回的照样拦
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(1))));
    assert!(matches!(go(&tmp, &studio, "新名"), Err(Rejected::Edited(1))));
    assert_eq!(latest(&studio, "Reports/新名"), Some(old.clone()));
    let read = read_back(&studio, "新名");
    assert_eq!((read["version"].as_u64(), read["file"].as_str()), (Some(1), Some("Reports/新名/抽样报告-v1.docx")));
    assert!(read.to_string().contains("站主的话"));
    // 接着编号、用新名字，旧的不改名
    let v2 = sort(&studio, "新名").unwrap();
    assert_eq!(v2.path, "Reports/新名/新名-v2.docx");
    assert!(old.is_file());
    assert_eq!(latest(&studio, "Reports/新名"), Some(new.join("新名-v2.docx")));
    assert!(log_undo(&tmp, &studio, &log_typeset(&studio, &v2, "测试", "").unwrap()).unwrap());
    assert_eq!(sort(&studio, "新名").unwrap().path, "Reports/新名/新名-v3.docx");

    // 改回原来的名字：最新的还是 v3
    fs::rename(&new, &dir).unwrap();
    edit(&dir.join("新名-v3.docx"), "原来的话", "又改");
    assert!(matches!(sort(&studio, NAME), Err(Rejected::Edited(3))));
    read_back(&studio, NAME);
    assert_eq!(sort(&studio, NAME).unwrap().version, 4);
}

/// 站主从旧名字的那版另存的更高一版，改名后也认得
#[test]
fn a_copy_saved_under_the_old_name_is_still_the_newest() {
    let (_tmp, studio, dir) = fixture("versions-saved-as");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    sort(&studio, NAME).unwrap();
    fs::copy(dir.join("抽样报告-v1.docx"), dir.join("抽样报告-v2.docx")).unwrap();
    edit(&dir.join("抽样报告-v2.docx"), "原来的话", "另存改的");
    fs::rename(&dir, dir.with_file_name("新名")).unwrap();
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(2))));
    assert_eq!(read_back(&studio, "新名")["compared_with"], 1);
    assert_eq!(sort(&studio, "新名").unwrap().version, 3);
}

/// 改名后又从旧名字那版另存了更高的一版：登记过的，再改也照样拦，默认读回的也是它
#[test]
fn a_registered_copy_under_the_old_name_is_checked_again() {
    let (tmp, studio, dir) = fixture("versions-saved-again");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    sort(&studio, NAME).unwrap();
    let new = dir.with_file_name("新名");
    fs::rename(&dir, &new).unwrap();
    sort(&studio, "新名").unwrap();
    let copy = new.join("抽样报告-v3.docx");
    fs::copy(new.join("抽样报告-v1.docx"), &copy).unwrap();
    edit(&copy, "原来的话", "另存改的");
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(3))));
    read_back(&studio, "新名");
    edit(&copy, "另存改的", "又改了");
    assert_eq!(latest(&studio, "新名"), Some(copy.clone()));
    let out = sort(&studio, "新名");
    assert!(matches!(out, Err(Rejected::Edited(3))), "{out:?}");
    assert!(matches!(go(&tmp, &studio, "新名"), Err(Rejected::Edited(3))));
    assert!(check(&studio, "新名").notices.iter().any(|n| n.contains("v3") && n.contains("没读回")));
    // 早先的记录没记借了哪份，照样认得
    let mut known = record::load(&new).unwrap().unwrap();
    known.get_mut(3).unwrap().pristine_from = None;
    record::save_record(&new, &known).unwrap();
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(3))));
    let read = read_back(&studio, "新名");
    assert!(read["version"] == 3 && read["compared_with"] == 1 && read.to_string().contains("又改了"), "{read}");
    // 排版中途又存的一笔也拦得住
    BEFORE_PUBLISH.set(Some(Box::new({ let copy = copy.clone(); move || edit(&copy, "又改了", "刚存的") })));
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(3))));
    read_back(&studio, "新名");
    assert_eq!(sort(&studio, "新名").unwrap().path, "Reports/新名/新名-v4.docx");
}

/// 原稿的留底没了：没登记的另存稿不当成早先的旧稿放行，说清哪份、怎么办；原样复制的照样过
#[test]
fn an_unrecorded_copy_without_its_pristine_is_not_an_old_draft() {
    let (tmp, studio, dir) = fixture("versions-copy-lost-pristine");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    sort(&studio, NAME).unwrap();
    let new = dir.with_file_name("新名");
    fs::rename(&dir, &new).unwrap();
    let copy = new.join("抽样报告-v3.docx");
    fs::copy(new.join("抽样报告-v1.docx"), &copy).unwrap();
    fs::remove_file(new.join(".pith/pristine/抽样报告-v1.docx")).unwrap();
    // 一个字节没动
    go(&tmp, &studio, "新名").unwrap();
    fs::remove_dir_all(new.with_file_name("新名-submission")).unwrap();
    let clean = fs::read(&copy).unwrap();
    edit(&copy, "原来的话", "另存改的");
    let says = |why: &str| why.contains("抽样报告-v3.docx") && why.contains("留底") && why.contains("挪走");
    let out = sort(&studio, "新名");
    assert!(matches!(&out, Err(Rejected::Refused(why)) if says(why)), "{out:?}");
    assert!(matches!(go(&tmp, &studio, "新名"), Err(Rejected::Refused(why)) if says(&why)));
    let read = readback::run(&studio, "新名", &ReadbackArgs::default(), &Cancel::new()).map(|out| out.data);
    assert!(matches!(&read, Err(Rejected::Refused(why)) if says(why)), "{read:?}");
    assert!(check(&studio, "新名").notices.iter().any(|n| n.contains("没法核对") && says(n)));
    // 照着挪走就能往下排
    let aside = tmp.join("挪走.docx");
    fs::rename(&copy, &aside).unwrap();
    assert_eq!(sort(&studio, "新名").unwrap().version, 2);

    // 原样复制的排过一次就登记了，以后再改照样拦
    fs::write(&copy, clean).unwrap();
    fs::remove_dir_all(new.join(".pith/pristine")).unwrap();
    assert_eq!(sort(&studio, "新名").unwrap().version, 4);
    fs::remove_file(new.join("新名-v4.docx")).unwrap();
    edit(&copy, "原来的话", "另存改的");
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(3))));
}

/// 复制出来的一份有同样的记录：各看各文件夹里的
#[test]
fn a_copied_report_only_looks_at_its_own_files() {
    let (_tmp, studio, dir) = fixture("versions-copied");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    sort(&studio, NAME).unwrap();
    let copy = dir.with_file_name("副本");
    copy_tree(&dir, &copy);
    edit(&copy.join("抽样报告-v1.docx"), "原来的话", "副本里改的");
    assert_eq!(sort(&studio, NAME).unwrap().path, "Reports/抽样报告/抽样报告-v2.docx");
    assert!(matches!(sort(&studio, "副本"), Err(Rejected::Edited(1))));
    read_back(&studio, "副本");
    assert_eq!(sort(&studio, "副本").unwrap().path, "Reports/副本/副本-v2.docx");
    // 副本里的那版删了，不去原来那份里找
    fs::remove_file(copy.join("副本-v2.docx")).unwrap();
    fs::remove_file(copy.join("抽样报告-v1.docx")).unwrap();
    assert_eq!(latest(&studio, "Reports/副本"), None);
    assert_eq!(sort(&studio, "副本").unwrap().version, 3);
}

/// 改名后从 v1 重排过的旧稿（3.7.0 以前）：v1 才是最新排的，编号接最大的
#[test]
fn a_report_restarted_at_v1_by_older_versions_is_sorted_out() {
    let (_tmp, studio, dir) = fixture("versions-restarted");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    sort(&studio, NAME).unwrap();
    sort(&studio, NAME).unwrap();
    let new = dir.with_file_name("新名");
    fs::rename(&dir, &new).unwrap();
    let mut known = record::load(&new).unwrap().unwrap();
    let mut entry = known.get(2).unwrap().clone();
    (entry.version, entry.file, entry.typeset_at) = (1, "新名-v1.docx".into(), "2099-01-01T00:00:00Z".into());
    known.upsert(entry);
    record::save_record(&new, &known).unwrap();
    fs::copy(new.join(".pith/pristine/抽样报告-v2.docx"), new.join(".pith/pristine/新名-v1.docx")).unwrap();
    fs::copy(new.join("抽样报告-v2.docx"), new.join("新名-v1.docx")).unwrap();
    edit(&new.join("新名-v1.docx"), "原来的话", "改过");
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(1))));
    assert_eq!(read_back(&studio, "新名")["file"], "Reports/新名/新名-v1.docx");
    // 旧名字的 v2 是 Pith 排的，准知道不是最新的，动过也不拦
    edit(&new.join("抽样报告-v2.docx"), "原来的话", "旧稿上改的");
    assert_eq!(sort(&studio, "新名").unwrap().version, 3);
}

/// 改名前有登记过的另存稿、改名后从 v1 重排（3.7.0 以前）：最新的是重排的那版，两份改了都拦
#[test]
fn a_registered_copy_does_not_hide_a_restarted_version() {
    let (_tmp, studio, dir) = fixture("versions-restarted-copy");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    sort(&studio, NAME).unwrap();
    sort(&studio, NAME).unwrap();
    fs::copy(dir.join("抽样报告-v2.docx"), dir.join("抽样报告-v3.docx")).unwrap();
    edit(&dir.join("抽样报告-v3.docx"), "原来的话", "另存改的");
    read_back(&studio, NAME);
    let new = dir.with_file_name("新名");
    fs::rename(&dir, &new).unwrap();
    let mut known = record::load(&new).unwrap().unwrap();
    let mut entry = known.get(2).unwrap().clone();
    (entry.version, entry.file, entry.typeset_at) = (1, "新名-v1.docx".into(), "2099-01-01T00:00:00Z".into());
    known.upsert(entry);
    record::save_record(&new, &known).unwrap();
    for at in ["", ".pith/pristine/"] {
        fs::copy(new.join(".pith/pristine/抽样报告-v2.docx"), new.join(format!("{at}新名-v1.docx"))).unwrap();
    }
    assert_eq!(latest(&studio, "新名"), Some(new.join("新名-v1.docx")));
    edit(&new.join("新名-v1.docx"), "原来的话", "改过");
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(1))));
    read_back(&studio, "新名");
    edit(&new.join("抽样报告-v3.docx"), "另存改的", "又改了");
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(3))));
}

/// 早先登记的另存稿，原稿那条记录又被改名后重排的 v1 换掉了：看不出它是另存的，也要拦
#[test]
fn a_restarted_version_that_replaced_the_original_record_hides_nothing() {
    let (tmp, studio, dir) = fixture("versions-restarted-replaced");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    sort(&studio, NAME).unwrap();
    fs::copy(dir.join("抽样报告-v1.docx"), dir.join("抽样报告-v2.docx")).unwrap();
    edit(&dir.join("抽样报告-v2.docx"), "原来的话", "另存改的");
    read_back(&studio, NAME);
    let new = dir.with_file_name("新名");
    fs::rename(&dir, &new).unwrap();
    let mut known = record::load(&new).unwrap().unwrap();
    known.get_mut(2).unwrap().pristine_from = None;
    let mut entry = known.get(1).unwrap().clone();
    (entry.file, entry.typeset_at) = ("新名-v1.docx".into(), "2099-01-01T00:00:00Z".into());
    known.upsert(entry);
    record::save_record(&new, &known).unwrap();
    for at in ["", ".pith/pristine/"] {
        fs::copy(new.join(".pith/pristine/抽样报告-v1.docx"), new.join(format!("{at}新名-v1.docx"))).unwrap();
    }
    fs::remove_file(new.join("抽样报告-v1.docx")).unwrap();
    let copy = new.join("抽样报告-v2.docx");
    edit(&copy, "另存改的", "又改了");
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(2))));
    assert!(matches!(go(&tmp, &studio, "新名"), Err(Rejected::Edited(2))));
    assert!(check(&studio, "新名").notices.iter().any(|n| n.contains("v2") && n.contains("没读回")));
    let args = ReadbackArgs { version: Some(2), ..Default::default() };
    let read = readback::run(&studio, "新名", &args, &Cancel::new()).unwrap().data;
    assert!(read["compared_with"] == 1 && read.to_string().contains("又改了"), "{read}");
    // 它自己的时间、章节还在；读回了这份，新名那份改了照样拦
    let known = record::load(&new).unwrap().unwrap();
    let entry = known.get(2).unwrap();
    assert!(!entry.typeset_at.is_empty() && !entry.chapters.is_empty() && entry.pristine_from.as_deref() == Some("抽样报告-v1.docx"));
    let first = new.join("新名-v1.docx");
    let clean = fs::read(&first).unwrap();
    edit(&first, "原来的话", "新名改的");
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(1))));
    fs::write(&first, clean).unwrap();
    assert_eq!(sort(&studio, "新名").unwrap().version, 3);
}

/// 另存稿的原稿丢了留底、更早的还在：不拿更早的顶替。一字没动的认原稿那版，改过的说不准，退回
#[test]
fn a_copy_is_not_compared_with_an_older_pristine() {
    let (_tmp, studio, dir) = fixture("versions-copy-skipped-pristine");
    put(&dir.join("01.md"), "# 引言\n\n三个城市。");
    sort(&studio, NAME).unwrap();
    put(&dir.join("01.md"), "# 引言\n\n三座城市。");
    sort(&studio, NAME).unwrap();
    let copy = dir.join("抽样报告-v3.docx");
    fs::copy(dir.join("抽样报告-v2.docx"), &copy).unwrap();
    fs::remove_file(dir.join(".pith/pristine/抽样报告-v2.docx")).unwrap();
    let record = record::load(&dir).unwrap().unwrap();
    let found = |version| record::origin(&dir, NAME, version, "抽样报告-v3.docx", &record, &Cancel::new());
    assert_eq!(found(3).unwrap().unwrap().lower, Some(2));
    edit(&copy, "三座城市", "三座大城市");
    assert!(matches!(found(3), Err(Rejected::Refused(why)) if why.contains("挪走")));
    // 登记过的（早先的记录没写借谁的）也一样：认得出是 v2，留底没了就不比
    let mut known = record.clone();
    let mut entry = known.get(2).unwrap().clone();
    (entry.version, entry.file) = (3, "抽样报告-v3.docx".into());
    known.upsert(entry);
    let old = record::origin(&dir, NAME, 3, "抽样报告-v3.docx", &known, &Cancel::new()).unwrap().unwrap();
    assert!(old.lower == Some(2) && old.pristine.is_none());
    // 照着它又另存的：一字没动的认 v2 的章节；v2 的留底在，改过的也照 v2 比
    let next = dir.join("抽样报告-v4.docx");
    fs::copy(dir.join("抽样报告-v2.docx"), &next).unwrap();
    let fourth = || record::origin(&dir, NAME, 4, "抽样报告-v4.docx", &known, &Cancel::new());
    assert_eq!(fourth().unwrap().unwrap().lower, Some(2));
    // 没丢的照旧
    fs::write(dir.join(".pith/pristine/抽样报告-v2.docx"), fs::read(dir.join("抽样报告-v2.docx")).unwrap()).unwrap();
    edit(&next, "三座城市", "三座小城市");
    let found = fourth().unwrap().unwrap();
    assert!(found.lower == Some(2) && found.pristine.is_some());
    fs::remove_file(next).unwrap();
    assert!(matches!(sort(&studio, NAME), Err(Rejected::Edited(3))));
}

/// 没有记录的旧文件照原来的认法：只认现在的名字
#[test]
fn files_without_a_record_go_by_the_folder_name() {
    let (_tmp, studio, dir) = fixture("versions-no-record");
    sort(&studio, NAME).unwrap();
    fs::remove_dir_all(dir.join(".pith")).unwrap();
    assert!(latest(&studio, NAME).is_some());
    let new = dir.with_file_name("新名");
    fs::rename(&dir, &new).unwrap();
    assert_eq!(latest(&studio, "新名"), None);
    assert_eq!(sort(&studio, "新名").unwrap().version, 1);
}

/// 核对时说一声哪份 Word 改过没读回：自己的和终稿的，都不写
#[test]
fn check_mentions_unread_word_edits() {
    let (tmp, studio, dir) = full("versions-check-unread");
    sort(&studio, NAME).unwrap();
    go(&tmp, &studio, NAME).unwrap();
    let unread = |folder: &str| check(&studio, folder).notices.into_iter().filter(|n| n.contains("没读回")).collect::<Vec<_>>();
    sort(&studio, SUB).unwrap();
    assert!(unread(SUB).is_empty() && unread(NAME).is_empty());
    edit(&dir.join("抽样报告-v1.docx"), "见图。", "见下图。");
    assert_eq!(unread(NAME).len(), 1);
    assert!(unread(SUB).len() == 1 && unread(SUB)[0].contains("终稿"), "{:?}", unread(SUB));
    edit(&studio.root.join("Reports").join(SUB).join(format!("{SUB}-v1.docx")), "见图。", "见这张图。");
    let before = tree(&studio.root);
    assert_eq!(unread(SUB).len(), 2);
    assert_eq!(tree(&studio.root), before);
    read_back(&studio, NAME);
    read_back(&studio, SUB);
    assert!(unread(SUB).is_empty());
}

/// 文件夹删了重建、又排出同名的 v1：旧日志撤不到新的上
#[test]
fn an_old_typeset_log_never_undoes_a_rebuilt_file() {
    let (tmp, studio, dir) = fixture("versions-rebuilt");
    let logged = || typeset_logged(&tmp, &studio, &DataScope::studio_only(&studio), NAME, TEMPLATE, &Cancel::new(), |out| log_typeset(&studio, out, "测试", "")).unwrap();
    let (first, old) = logged();
    let chapter = fs::read(dir.join("01.md")).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    put(&dir.join("01.md"), chapter);
    let (second, new) = logged();
    assert_eq!(first.path, second.path);
    let why = log_undo(&tmp, &studio, &old).unwrap_err();
    assert!(why.contains("重排"), "{why}");
    assert!(studio.root.join(&second.path).is_file());
    // 早先的记录没有标识：照原样撤
    let mut known = record::load(&dir).unwrap().unwrap();
    let json = serde_json::to_string(&known).unwrap();
    assert!(json.contains(&new), "记录里有这次排版的标识：{json}");
    known = serde_json::from_str(&json.replace(&format!("\"log\":\"{new}\","), "").replace(&format!(",\"log\":\"{new}\""), "")).unwrap();
    record::save_record(&dir, &known).unwrap();
    assert!(log_undo(&tmp, &studio, &old).unwrap());
    assert!(!studio.root.join(&second.path).exists());
}

/// 子文件夹里的章：大纲链到的、已经在的才写得了
#[test]
fn write_reaches_linked_chapters_in_subfolders() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, dir) = full("versions-write-sub");
    let folder = format!("Reports/{NAME}");
    let go_write = |file: &str, md: &str| write(&tmp, &studio, &folder, file, md, rev_of(&studio, &folder, file).as_deref(), "测试", "", &notes::NEVER);
    let was = fs::read_to_string(dir.join("正文/02.md")).unwrap();
    let (path, id) = go_write("正文/02.md", "# 结果\n\n新的。").unwrap();
    assert_eq!(path, format!("{folder}/正文/02.md"));
    assert_eq!(fs::read_to_string(dir.join("正文/02.md")).unwrap(), "# 结果\n\n新的。");
    assert!(log_list(&studio, 1).unwrap()[0].can_undo);
    assert!(log_undo(&tmp, &studio, &id.unwrap()).unwrap());
    assert_eq!(fs::read_to_string(dir.join("正文/02.md")).unwrap(), was);

    let outline = fs::read_to_string(dir.join("大纲.md")).unwrap();
    let outside = tmp.join("外边");
    put(&outside.join("a.md"), "外边的");
    std::os::unix::fs::symlink(&outside, dir.join("链接")).unwrap();
    std::os::unix::fs::symlink(outside.join("a.md"), dir.join("正文/别名.md")).unwrap();
    put(&dir.join(".pith/base/x.md"), "Pith 的");
    put(&dir.join("大纲.md"), format!("{outline}- [三](正文/没有.md)\n- [四](链接/a.md)\n- [五](正文/别名.md)\n- [六](.pith/base/x.md)\n"));
    let before = tree(&dir);
    // 没链到、没有的、经软链接的、Pith 自己的、绕出去的
    for file in ["正文/检索记录.md", "正文/没有.md", "新文件夹/a.md", "链接/a.md", "正文/别名.md", ".pith/base/x.md", ".pith/record.json", "正文/../01.md", "../a.md", "/etc/a.md", "正文//02.md", "正文/", "images/深/a.png"] {
        let out = go_write(file, "不该写进去");
        assert!(matches!(&out, Err(Rejected::Refused(_))), "{file}：{out:?}");
    }
    assert_eq!(tree(&dir), before);
    assert_eq!(fs::read_to_string(outside.join("a.md")).unwrap(), "外边的");
    // 最外层照旧能新建
    assert!(go_write("附录.md", "# 附录").is_ok());
}

/// 一次列不下的翻着看，一条不漏
#[test]
fn check_pages_through_every_finding() {
    let (_tmp, state, dir) = super::tests_bibtex::setup("versions-check-pages");
    let lines: String = (0..230).map(|n| format!("第 {{{{m:no{n}}}}} 个。\n\n")).collect();
    put(&dir.join("大纲.md"), "- [一](01.md)\n");
    put(&dir.join("01.md"), format!("# 引言\n\n{lines}"));
    let ctx = crate::pith_tools::Ctx::outside(&state, crate::pith_tools::Client::new("Claude"), crate::pith_tools::Origin::Local);
    let (mut seen, mut offset, mut pages) = (std::collections::BTreeSet::new(), 0, 0);
    loop {
        let out = crate::pith_tools::call("pith_report_check", &serde_json::json!({"folder": super::tests_bibtex::NAME, "offset": offset}), &ctx).unwrap();
        assert_eq!(out.data["total"], 230);
        for finding in out.data["findings"].as_array().unwrap() {
            assert!(seen.insert(finding["line"].as_u64().unwrap()));
        }
        pages += 1;
        let next = out.data.get("next_offset").and_then(serde_json::Value::as_u64);
        assert_eq!(out.data["truncated"], next.is_some());
        let Some(next) = next else { break };
        assert_eq!(next as usize, seen.len());
        assert!(out.text.contains(&format!("还有 {} 处", 230 - next)) && out.text.contains(&format!("offset 填 {next}")), "{}", out.text);
        offset = next;
    }
    assert!(seen.len() == 230 && pages >= 3, "{pages}");
    let past = crate::pith_tools::call("pith_report_check", &serde_json::json!({"folder": super::tests_bibtex::NAME, "offset": 999}), &ctx).unwrap();
    assert!(past.data["findings"].as_array().unwrap().is_empty() && past.data["truncated"] == false);
}

/// 新旧两个名字各有一份 v1、都可能是最新的：退回，列出文件名
#[test]
fn two_names_with_one_number_are_refused() {
    let (tmp, studio, dir) = fixture("versions-same-number");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    sort(&studio, NAME).unwrap();
    let new = dir.with_file_name("新名");
    fs::rename(&dir, &new).unwrap();
    fs::copy(new.join("抽样报告-v1.docx"), new.join("新名-v1.docx")).unwrap();
    edit(&new.join("新名-v1.docx"), "原来的话", "另存改的");
    let both = |why: &str| why.contains("抽样报告-v1.docx") && why.contains("新名-v1.docx");
    let sorted = sort(&studio, "新名");
    assert!(matches!(&sorted, Err(Rejected::Refused(why)) if both(why)), "{sorted:?}");
    assert!(matches!(go(&tmp, &studio, "新名"), Err(Rejected::Refused(why)) if both(&why)));
    let read = readback::run(&studio, "新名", &ReadbackArgs::default(), &Cancel::new()).map(|out| out.data);
    assert!(matches!(&read, Err(Rejected::Refused(why)) if both(why)), "{read:?}");
    assert!(check(&studio, "新名").notices.iter().any(|n| n.contains("没法核对") && both(n)));

    // 照提示只留下改过的那份：拿同号的那份留底比，照样拦、照样读得回
    fs::remove_file(new.join("抽样报告-v1.docx")).unwrap();
    assert!(check(&studio, "新名").notices.iter().any(|n| n.contains("没读回")));
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(1))));
    assert!(matches!(go(&tmp, &studio, "新名"), Err(Rejected::Edited(1))));
    let pristine = new.join(".pith/pristine/抽样报告-v1.docx");
    let kept = fs::read(&pristine).unwrap();
    // 留底也没了：不能当没有记录的旧稿放行
    fs::remove_file(&pristine).unwrap();
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Refused(why)) if why.contains("新名-v1.docx")));
    assert!(matches!(go(&tmp, &studio, "新名"), Err(Rejected::Refused(_))));
    assert!(check(&studio, "新名").notices.iter().any(|n| n.contains("没法核对")));
    fs::write(&pristine, kept).unwrap();
    let read = read_back(&studio, "新名");
    assert!(read["file"] == "Reports/新名/新名-v1.docx" && read.to_string().contains("另存改的"));
    assert_eq!(sort(&studio, "新名").unwrap().path, "Reports/新名/新名-v2.docx");
}

/// 另存稿先借同名的留底：新名-v3 是从新名-v1 来的，不是旧名字的 v2
#[test]
fn a_saved_copy_borrows_from_its_own_name_first() {
    let (_tmp, studio, dir) = fixture("versions-borrow-name");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    sort(&studio, NAME).unwrap();
    sort(&studio, NAME).unwrap();
    let new = dir.with_file_name("新名");
    fs::rename(&dir, &new).unwrap();
    for at in ["", ".pith/pristine/"] {
        fs::copy(new.join(format!("{at}抽样报告-v1.docx")), new.join(format!("{at}新名-v1.docx"))).unwrap();
    }
    fs::copy(new.join("新名-v1.docx"), new.join("新名-v3.docx")).unwrap();
    edit(&new.join("新名-v3.docx"), "原来的话", "另存改的");
    assert_eq!(read_back(&studio, "新名")["compared_with"], 1);
}

/// 没登记的另存稿靠 v1 的留底：撤销 v1 时留底和旧名都留着
#[test]
fn undoing_a_typeset_keeps_what_an_unrecorded_copy_needs() {
    let (tmp, studio, dir) = fixture("versions-undo-borrowed");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    let v1 = sort(&studio, NAME).unwrap();
    let id = log_typeset(&studio, &v1, "测试", "").unwrap();
    fs::copy(dir.join("抽样报告-v1.docx"), dir.join("抽样报告-v5.docx")).unwrap();
    edit(&dir.join("抽样报告-v5.docx"), "原来的话", "另存改的");
    assert!(log_undo(&tmp, &studio, &id).unwrap());
    assert!(!dir.join("抽样报告-v1.docx").exists());
    fs::rename(&dir, dir.with_file_name("新名")).unwrap();
    assert!(matches!(sort(&studio, "新名"), Err(Rejected::Edited(5))));
    assert_eq!(read_back(&studio, "新名")["compared_with"], 1);
}

/// 没法核对 Word 的，核对时说出来
#[test]
fn check_says_when_the_word_cannot_be_verified() {
    let (_tmp, studio, dir) = fixture("versions-unverifiable");
    sort(&studio, NAME).unwrap();
    let said = || check(&studio, NAME).notices.into_iter().filter(|n| n.contains("没法核对")).collect::<Vec<_>>();
    assert!(said().is_empty());
    let record = dir.join(".pith/record.json");
    let good = fs::read(&record).unwrap();
    fs::write(&record, "{").unwrap();
    assert!(said().len() == 1 && said()[0].contains("版本记录坏了"), "{:?}", said());
    fs::write(&record, good).unwrap();
    // 留底读不了
    let kept = dir.join(".pith/pristine/抽样报告-v1.docx");
    fs::remove_file(&kept).unwrap();
    fs::create_dir(&kept).unwrap();
    assert!(said().len() == 1 && said()[0].contains("原样副本"), "{:?}", said());
    // 记录、留底都没有
    fs::remove_dir_all(dir.join(".pith")).unwrap();
    assert!(said().len() == 1 && said()[0].contains("v1"), "{:?}", said());
}

/// 写章时外部编辑器又存了一笔：不盖，退回
#[test]
fn write_never_covers_a_save_it_did_not_read() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, _dir) = full("versions-write-race");
    go(&tmp, &studio, NAME).unwrap();
    for folder in [NAME, SUB] {
        for file in ["01.md", "正文/02.md", "新的.md"] {
            let at = studio.root.join("Reports").join(folder).join(file);
            crate::notes::AFTER_SNAPSHOT.set(Some(Box::new({ let at = at.clone(); move || fs::write(at, "外面刚存的").unwrap() })));
            let out = write(&tmp, &studio, &format!("Reports/{folder}"), file, "Agent 写的", rev_of(&studio, &format!("Reports/{folder}"), file).as_deref(), "测试", "", &notes::NEVER);
            assert!(matches!(&out, Err(Rejected::Failed(_))), "{folder}/{file}：{out:?}");
            assert_eq!(fs::read_to_string(&at).unwrap(), "外面刚存的", "{folder}/{file}");
            // 重读以后写得进
            assert!(write(&tmp, &studio, &format!("Reports/{folder}"), file, "Agent 写的", rev_of(&studio, &format!("Reports/{folder}"), file).as_deref(), "测试", "", &notes::NEVER).is_ok());
        }
    }
}

/// 已有的章：没读过、读的是旧的都不盖；一字不差的再存一次照样认
#[test]
fn write_asks_for_the_revision_it_replaces() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, dir) = fixture("versions-write-rev");
    let folder = format!("Reports/{NAME}");
    let go = |md: &str, seen: Option<&str>| write(&tmp, &studio, &folder, "01.md", md, seen, "测试", "", &notes::NEVER);
    put(&dir.join("01.md"), "# 引言\n\n初稿。");
    assert!(matches!(go("# 引言\n\nAgent 改的。", None), Err(Rejected::Refused(why)) if why.contains("已经有了")));
    let seen = rev_of(&studio, &folder, "01.md");
    put(&dir.join("01.md"), "# 引言\n\n站主改的。");
    assert!(matches!(go("# 引言\n\nAgent 改的。", seen.as_deref()), Err(Rejected::Refused(why)) if why.contains("后来又改过")));
    assert_eq!(fs::read_to_string(dir.join("01.md")).unwrap(), "# 引言\n\n站主改的。");
    assert!(go("# 引言\n\nAgent 改的。", rev_of(&studio, &folder, "01.md").as_deref()).unwrap().1.is_some());
    // 没收到结果又发一次，带的是旧的 rev
    assert!(go("# 引言\n\nAgent 改的。", seen.as_deref()).unwrap().1.is_none());
}

/// 两个旧名字的同号留底都像原稿：定不了就退回
#[test]
fn an_ambiguous_origin_is_refused() {
    let (_tmp, studio, dir) = fixture("versions-ambiguous");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    sort(&studio, NAME).unwrap();
    // 记录里还用过「乙」这个名字，号码登记到了 v9
    let mut known = record::load(&dir).unwrap().unwrap();
    let mut other = known.get(1).unwrap().clone();
    (other.version, other.file) = (9, "乙-v9.docx".into());
    let mut third = other.clone();
    (third.version, third.file) = (1, "丙-v1.docx".into());
    known.upsert(other);
    known.upsert(third);
    record::save_record(&dir, &known).unwrap();
    let kept = dir.join(".pith/pristine");
    fs::rename(kept.join("抽样报告-v1.docx"), kept.join("乙-v1.docx")).unwrap();
    fs::copy(kept.join("乙-v1.docx"), kept.join("乙-v2.docx")).unwrap();
    fs::copy(kept.join("乙-v1.docx"), kept.join("丙-v2.docx")).unwrap();
    fs::rename(dir.join("抽样报告-v1.docx"), dir.join("抽样报告-v2.docx")).unwrap();
    edit(&dir.join("抽样报告-v2.docx"), "原来的话", "改过");
    let out = sort(&studio, NAME);
    assert!(matches!(&out, Err(Rejected::Refused(why)) if why.contains("乙-v2.docx") && why.contains("丙-v2.docx")), "{out:?}");
    assert!(check(&studio, NAME).notices.iter().any(|n| n.contains("没法核对")));
}

/// 比旧数据和读回照同一份原稿：新名-v3 是从新名-v1 来的，不拿旧名字的 v2 的数比
#[test]
fn outdated_numbers_come_from_the_same_origin_as_readback() {
    let (_tmp, studio, dir) = fixture("versions-outdated-origin");
    let metrics = |n: u32| put(&studio.root.join("Projects/m.json"), format!(r#"{{"schema": 1, "metrics": {{"k": {{"value": {n}}}}}}}"#));
    put(&dir.join("大纲.md"), "---\n数据: Projects/m.json\n---\n- [一](01.md)\n");
    put(&dir.join("01.md"), "# 引言\n\n数 {{m:k}}。");
    metrics(11);
    sort(&studio, NAME).unwrap();
    metrics(22);
    sort(&studio, NAME).unwrap();
    let new = dir.with_file_name("新名");
    fs::rename(&dir, &new).unwrap();
    // 早先改名后从 v1 重排过
    let mut known = record::load(&new).unwrap().unwrap();
    let mut first = known.get(1).unwrap().clone();
    first.file = "新名-v1.docx".into();
    known.upsert(first);
    record::save_record(&new, &known).unwrap();
    fs::rename(new.join(".pith/pristine/抽样报告-v1.docx"), new.join(".pith/pristine/新名-v1.docx")).unwrap();
    fs::rename(new.join("抽样报告-v1.docx"), new.join("新名-v3.docx")).unwrap();
    metrics(33);
    let found = check(&studio, "新名");
    let old: Vec<_> = found.findings.iter().filter(|f| f.kind == "outdated").map(|f| f.message.as_str()).collect();
    assert!(old.len() == 1 && old[0].contains("「11」") && old[0].contains("「33」"), "{old:?}");
    assert_eq!(read_back(&studio, "新名")["compared_with"], 1);
}

/// 把文件或文件夹改成等价的另一种写法（合成的 é ↔ 拆开的 é）：先挪开再挪回，磁盘上才真换
fn respell(from: &Path, to: &Path) {
    let aside = from.with_file_name("挪开");
    fs::rename(from, &aside).unwrap();
    fs::rename(&aside, to).unwrap();
}

/// 同一个名字的两种 Unicode 写法是一份：没读回的照样拦，编号、撤销、提交稿都接得上
#[test]
fn a_name_spelled_with_decomposed_accents_is_the_same_report() {
    let (tmp, studio, old) = fixture("versions-nfd");
    let (nfc, nfd) = ("Caf\u{e9}", "Cafe\u{301}");
    let dir = old.with_file_name(nfc);
    fs::rename(&old, &dir).unwrap();
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    let v1 = sort(&studio, nfc).unwrap();
    let log = log_typeset(&studio, &v1, "测试", "").unwrap();
    let word = dir.join(format!("{nfd}-v1.docx"));
    respell(&dir.join(format!("{nfc}-v1.docx")), &word);
    assert_eq!(latest(&studio, nfc), Some(word.clone()));
    // 没动过的：核对不多说
    assert!(check(&studio, nfc).notices.iter().all(|n| !n.contains("v1")), "{:?}", check(&studio, nfc).notices);
    let clean = fs::read(&word).unwrap();
    edit(&word, "原来的话", "站主的话");
    assert!(matches!(go(&tmp, &studio, nfc), Err(Rejected::Edited(1))));
    assert!(matches!(sort(&studio, nfc), Err(Rejected::Edited(1))));
    let read = read_back(&studio, nfc);
    assert!(read.get("compared_with").is_none() && read["text"][0]["chapter"] == "01.md", "{read}");
    go(&tmp, &studio, nfc).unwrap();
    // 报告文件夹自己换了写法：还是那份终稿的提交稿
    respell(&dir, &dir.with_file_name(nfd));
    assert!(refused(&tmp, &studio, nfd).contains("接着用它"));
    assert_eq!(sort(&studio, nfd).unwrap().version, 2);
    fs::write(&word, clean).unwrap();
    assert!(log_undo(&tmp, &studio, &log).unwrap());
    assert!(!word.exists());
}

/// 建提交稿、排版的中途站主在 Word 里存了一笔：发布前再核一次，停下来
#[test]
fn a_word_saved_midway_stops_the_fork_and_the_typeset() {
    let (tmp, studio, dir) = fixture("versions-midway");
    put(&dir.join("01.md"), "# 引言\n\n原来的话。");
    let word = studio.root.join(sort(&studio, NAME).unwrap().path);
    let clean = fs::read(&word).unwrap();
    let late = || Some(Box::new({ let word = word.clone(); move || edit(&word, "原来的话", "刚存的话") }) as Box<dyn FnOnce()>);

    BEFORE_RECHECK.set(late());
    let out = go(&tmp, &studio, NAME);
    assert!(matches!(out, Err(Rejected::Edited(1))), "{out:?}");
    assert!(!studio.root.join("Reports").join(SUB).exists());
    super::tests_fork::no_stage(&studio);

    fs::write(&word, clean).unwrap();
    BEFORE_PUBLISH.set(late());
    let out = sort(&studio, NAME);
    assert!(matches!(out, Err(Rejected::Edited(1))), "{out:?}");
    assert!(!dir.join("抽样报告-v2.docx").exists() && !dir.join(".pith/pristine/抽样报告-v2.docx").exists());
    // 读回以后照常
    read_back(&studio, NAME);
    assert_eq!(sort(&studio, NAME).unwrap().version, 2);
    assert!(go(&tmp, &studio, NAME).unwrap().notices.iter().all(|n| !n.contains("Word")));
}

/// 正在排版时撤不了写章，免得排进去的和核对的不是同一稿；排完再撤照常
#[test]
fn a_chapter_write_is_not_undone_while_the_report_is_busy() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, dir) = fixture("versions-undo-busy");
    let folder = format!("Reports/{NAME}");
    let was = fs::read_to_string(dir.join("01.md")).unwrap();
    let (_, id) = write(&tmp, &studio, &folder, "01.md", "# 引言\n\n新写的。", rev_of(&studio, &folder, "01.md").as_deref(), "测试", "", &notes::NEVER).unwrap();
    let id = id.unwrap();
    let busy = ReportGuard::take(&studio).unwrap();
    let out = log_undo(&tmp, &studio, &id);
    assert!(matches!(&out, Err(why) if why.contains("等一下再撤")), "{out:?}");
    assert_eq!(fs::read_to_string(dir.join("01.md")).unwrap(), "# 引言\n\n新写的。");
    drop(busy);
    assert!(log_undo(&tmp, &studio, &id).unwrap());
    assert_eq!(fs::read_to_string(dir.join("01.md")).unwrap(), was);
}
