//! 提交稿：复制得全、终稿一个字节不动、能撤、不进索引、基准认得出改动、核对只读。对照的细则在 `against.rs`。

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::SystemTime;

use engine_word::Document;
use serde_json::json;

use super::fork::Forked;
use super::tests::{NAME, TEMPLATE, fixture};
use super::*;
use crate::db::tests::TempDir;
use crate::notes::{log_list, log_undo};

pub(super) const SUB: &str = "抽样报告-submission";
pub(super) const METRICS: &str = r#"{"schema": 1, "metrics": {"jobs.rate": {"value": 0.0534, "decimals": 1, "format": "percent", "label": "失业率"}}}"#;

type Hook = Box<dyn FnOnce()>;
thread_local! {
    /// 拼好提交稿、再核终稿之前跑一次
    pub(super) static BEFORE_RECHECK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    /// 排版时：Word 拼好了、还没发布
    pub(super) static BEFORE_PUBLISH: RefCell<Option<Hook>> = const { RefCell::new(None) };
    /// 撤销时：头一遍看过没动过、还没挪走
    pub(super) static BEFORE_MOVE: RefCell<Option<Hook>> = const { RefCell::new(None) };
    /// 撤销时：挪开了、还没再核
    pub(super) static AFTER_MOVE: RefCell<Option<Hook>> = const { RefCell::new(None) };
    /// 建的时候：刚发布、还没记日志；跑过它，日志就记不上
    pub(super) static AFTER_PUBLISH: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

pub(super) fn put(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// 带大纲、数据、术语、子文件夹里的章、图、参考文献的一份，旁边放些不该带走的
pub(super) fn full(name: &str) -> (TempDir, Studio, PathBuf) {
    let (tmp, studio, dir) = fixture(name);
    let png = engine_word::samples::png_image(120, 60, None);
    put(&studio.root.join("Projects/study/outputs/metrics.json"), METRICS);
    put(&dir.join("大纲.md"), "---\ntitle: 就业与信任\n数据: Projects/study/outputs/metrics.json\n术语: 社会信任、失业率\n---\n- [一](01.md)\n- [二](正文/02.md)\n- [文献](参考文献.md)\n");
    put(&dir.join("01.md"), "# 引言\r\n\r\n失业率为 {{m:jobs.rate}} [@a]。社会信任在下降。\r\n");
    put(&dir.join("正文/02.md"), "# 结果\n\n见图。\n\n![图一](images/深/a.png)\n\n![图二](figs/b.png)\n");
    put(&dir.join("参考文献.md"), "[@a] 张三. 社会信任. 2019.\n");
    put(&dir.join("images/深/a.png"), &png);
    put(&dir.join("images/没用到.bin"), b"\0\xffraw");
    put(&dir.join("figs/b.png"), &png);
    for extra in ["文献对比.md", "正文/检索记录.md", "抽样报告.bib", "figs/没用到.png", ".草稿.md", "images/.DS_Store", "images/~$图.docx"] {
        put(&dir.join(extra), "不带走");
    }
    (tmp, studio, dir)
}

pub(super) fn go(tmp: &Path, studio: &Studio, folder: &str) -> Result<Forked, Rejected> {
    fork::run(tmp, studio, &DataScope::studio_only(studio), folder, "测试", "test-model", &Cancel::new())
}

pub(super) fn refused(tmp: &Path, studio: &Studio, folder: &str) -> String {
    match go(tmp, studio, folder).unwrap_err() {
        Rejected::Refused(why) => why,
        other => panic!("{other:?}"),
    }
}

pub(super) fn check(studio: &Studio, folder: &str) -> check::Checked {
    check::run(studio, &DataScope::studio_only(studio), folder, 0).unwrap()
}

/// 每个文件的（SHA-256, 修改时间）、每个文件夹的修改时间
pub(super) fn tree(dir: &Path) -> BTreeMap<String, (Option<String>, SystemTime)> {
    fn walk(dir: &Path, rel: &str, out: &mut BTreeMap<String, (Option<String>, SystemTime)>) {
        out.insert(format!("{rel}/"), (None, dir.metadata().unwrap().modified().unwrap()));
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let rel = format!("{rel}/{}", path.file_name().unwrap().to_str().unwrap());
            if path.symlink_metadata().unwrap().is_dir() {
                walk(&path, &rel, out);
            } else {
                out.insert(rel, (base::sha(&path), path.symlink_metadata().unwrap().modified().unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, "", &mut out);
    out
}

fn names(dir: &Path) -> Vec<String> {
    tree(dir).into_keys().filter(|name| !name.ends_with('/')).map(|name| name[1..].to_string()).collect()
}

pub(super) fn no_stage(studio: &Studio) {
    let left: Vec<_> = fs::read_dir(studio.root.join("Reports")).unwrap().map(|e| e.unwrap().file_name()).filter(|n| n.to_string_lossy().starts_with('.')).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn fork_copies_everything_used_and_never_touches_the_final() {
    let (tmp, studio, dir) = full("fork-copies");
    typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let before = tree(&dir);
    assert!(before.contains_key("/.pith/record.json"));
    let out = go(&tmp, &studio, "Reports/抽样报告").unwrap();
    assert_eq!((out.path.as_str(), out.from.as_str(), out.chapters, out.pictures), ("Reports/抽样报告-submission", "Reports/抽样报告", 2, 3));
    assert!(out.notices.is_empty(), "{:?}", out.notices);
    assert_eq!(tree(&dir), before, "终稿的字节和修改时间都不变");

    let sub = studio.root.join(&out.path);
    let copied = ["01.md", "figs/b.png", "images/没用到.bin", "images/深/a.png", "参考文献.md", "大纲.md", "正文/02.md"];
    let texts = ["01.md", "metrics.json", "参考文献.md", "大纲.md", "正文/02.md"];
    let mut want: Vec<String> = copied.iter().map(|f| f.to_string()).chain(texts.iter().map(|f| format!(".pith/base/{f}"))).collect();
    want.push(".pith/base.json".into());
    want.sort();
    assert_eq!(names(&sub), want);
    for file in copied {
        assert_eq!(fs::read(sub.join(file)).unwrap(), fs::read(dir.join(file)).unwrap(), "{file}");
        assert!(!sub.join(file).metadata().unwrap().permissions().readonly(), "{file}");
    }
    assert!(want.iter().filter(|f| f.starts_with(".pith/")).all(|f| sub.join(f).metadata().unwrap().permissions().readonly()));
    assert_eq!(fs::read_to_string(sub.join(".pith/base/metrics.json")).unwrap(), METRICS);
    let base = base::open(&sub).unwrap().unwrap().base;
    assert_eq!((base.from.as_str(), &base.terms, &base.chapters), ("Reports/抽样报告", &vec!["社会信任".to_string(), "失业率".into()], &vec!["01.md".to_string(), "正文/02.md".into()]));
    assert_eq!(base.files.keys().map(String::as_str).collect::<Vec<_>>(), copied);
    assert_eq!(base.data.unwrap().path, "Projects/study/outputs/metrics.json");
    no_stage(&studio);

    // 能直接排出 Word；没写题目的用终稿的名字，另见下面
    let word = typeset(&studio, SUB, TEMPLATE, &Cancel::new()).unwrap();
    assert_eq!((word.path.as_str(), word.pictures, word.citations), ("Reports/抽样报告-submission/抽样报告-submission-v1.docx", 2, 1));
    assert!(word.reminders.iter().all(|r| !r.contains("基准")), "{:?}", word.reminders);
    assert_eq!(tree(&dir), before);
}

#[test]
fn fork_without_an_outline_keeps_the_final_title() {
    let (tmp, studio, dir) = fixture("fork-no-outline");
    put(&dir.join("02.md"), "# 其二\n\n一段。");
    let out = go(&tmp, &studio, NAME).unwrap();
    assert_eq!((out.chapters, out.pictures), (2, 0));
    assert!(out.notices.iter().any(|n| n.contains("术语")), "{:?}", out.notices);
    assert_eq!(log_list(&studio, 1).unwrap()[0].entry.path, "Reports/抽样报告-submission/01.md");
    let word = typeset(&studio, SUB, TEMPLATE, &Cancel::new()).unwrap();
    let doc = Document::open(&fs::read(studio.root.join(word.path)).unwrap()).unwrap();
    let lines: Vec<String> = doc.outline().unwrap().paragraphs.iter().map(|p| p.text.clone()).collect();
    assert!(lines.iter().any(|line| line == NAME) && !lines.iter().any(|line| line.contains("submission")), "{lines:?}");
    assert!(check(&studio, SUB).notices.iter().any(|n| n.contains("术语")));
}

#[test]
fn fork_is_undone_only_while_untouched() {
    let (tmp, studio, _dir) = full("fork-undo");
    let out = go(&tmp, &studio, NAME).unwrap();
    let sub = studio.root.join(&out.path);
    let row = &log_list(&studio, 1).unwrap()[0];
    assert_eq!((row.entry.id.as_str(), row.entry.kind.as_str(), row.entry.action.as_str(), row.can_undo), (out.log_id.as_str(), "report", "fork", true));
    assert_eq!((row.entry.client.as_str(), row.entry.model.as_str()), ("测试", "test-model"));

    let undo = || log_undo(&tmp, &studio, &out.log_id);
    let keep = fs::read(sub.join("01.md")).unwrap();
    // 改过、多了、少了，各列出那个文件，什么都不动
    put(&sub.join("01.md"), "改过");
    put(&sub.join("新章.md"), "多的");
    fs::rename(sub.join("figs/b.png"), tmp.join("b.png")).unwrap();
    let before = tree(&sub);
    let why = undo().unwrap_err();
    for file in ["01.md", "新章.md", "figs/b.png"] {
        assert!(why.contains(&format!("{}/{file}", out.path)), "{why}");
    }
    assert!(!why.contains("大纲.md"), "{why}");
    assert_eq!(tree(&sub), before);
    put(&sub.join("01.md"), &keep);
    fs::remove_file(sub.join("新章.md")).unwrap();
    fs::rename(tmp.join("b.png"), sub.join("figs/b.png")).unwrap();

    // 排过版也是动过；那次排版先撤掉就又能撤
    let word = typeset(&studio, SUB, TEMPLATE, &Cancel::new()).unwrap();
    let log_id = log_typeset(&studio, &word, "测试", "").unwrap();
    let why = undo().unwrap_err();
    assert!(why.contains(&word.path) && !why.contains(".pith"), "{why}");
    assert!(log_undo(&tmp, &studio, &log_id).unwrap());
    put(&sub.join(".DS_Store"), "访达");
    assert!(undo().unwrap());
    assert!(!sub.exists());
    assert_eq!(names(&tmp.join("Trash").join(SUB)).iter().filter(|f| !f.starts_with(".pith/")).count(), 8);
    assert!(!undo().unwrap(), "撤过的不再撤");

    // 撤了能重建；旧的那条撤不到新的这份
    let again = go(&tmp, &studio, NAME).unwrap();
    assert_ne!(again.log_id, out.log_id);
    assert!(sub.is_dir());
}

#[test]
fn undoing_an_old_fork_leaves_a_later_one_alone() {
    let (tmp, studio, _dir) = full("fork-rebuilt");
    let first = go(&tmp, &studio, NAME).unwrap();
    let sub = studio.root.join(&first.path);
    fs::remove_dir_all(&sub).unwrap();
    // 日志的时刻只到秒
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let second = go(&tmp, &studio, NAME).unwrap();
    assert!(log_undo(&tmp, &studio, &first.log_id).unwrap_err().contains("重建"));
    assert!(sub.is_dir());
    assert!(log_undo(&tmp, &studio, &second.log_id).unwrap());
}

#[test]
fn fork_refuses_what_it_should() {
    let (tmp, studio, dir) = full("fork-refuses");
    let out = go(&tmp, &studio, NAME).unwrap();
    assert!(refused(&tmp, &studio, NAME).contains("已经有"));
    assert!(refused(&tmp, &studio, SUB).contains("本身就是提交稿"));
    assert!(matches!(go(&tmp, &studio, "没有"), Err(Rejected::Missing)));
    assert!(matches!(go(&tmp, &studio, "../外边"), Err(Rejected::Invalid)));
    assert!(log_undo(&tmp, &studio, &out.log_id).unwrap());
    let sub = studio.root.join(&out.path);
    fs::create_dir(&sub).unwrap();
    assert!(refused(&tmp, &studio, NAME).contains("不是 Pith 建的"));
    fs::remove_dir(&sub).unwrap();

    // 缺章、坏图、键不对，一次列全
    let good = fs::read_to_string(dir.join("大纲.md")).unwrap();
    put(&dir.join("大纲.md"), format!("{good}- [三](03.md)\n"));
    put(&dir.join("01.md"), "# 引言\n\n{{m:nope}}\n\n![没有](images/none.png)\n");
    let Err(Rejected::Problems(problems)) = go(&tmp, &studio, NAME) else { panic!() };
    assert_eq!(problems.iter().map(|p| (p.file.as_str(), p.kind)).collect::<Vec<_>>(), [("01.md", "placeholder"), ("01.md", "image"), ("大纲.md", "layout")]);
    // 数据读不了
    put(&dir.join("大纲.md"), good.replace("metrics.json", "没有.json"));
    put(&dir.join("01.md"), "# 引言\n\n一段。");
    let Err(Rejected::Problems(problems)) = go(&tmp, &studio, NAME) else { panic!() };
    assert_eq!(problems.iter().map(|p| p.kind).collect::<Vec<_>>(), ["data"]);
    put(&dir.join("大纲.md"), &good);

    // 软链接：图、章都不跟
    let outside = tmp.join("外边.md");
    put(&outside, "# 外边");
    std::os::unix::fs::symlink(&outside, dir.join("images/链接.png")).unwrap();
    let Err(Rejected::Problems(problems)) = go(&tmp, &studio, NAME) else { panic!() };
    assert_eq!(problems.iter().map(|p| (p.file.as_str(), p.kind)).collect::<Vec<_>>(), [("images/链接.png", "image")]);
    fs::remove_file(dir.join("images/链接.png")).unwrap();
    put(&dir.join("大纲.md"), format!("{good}- [三](别名.md)\n"));
    put(&dir.join("真身.md"), "# 三\n\n一段。");
    std::os::unix::fs::symlink(dir.join("真身.md"), dir.join("别名.md")).unwrap();
    assert!(refused(&tmp, &studio, NAME).contains("软链接"));
    put(&dir.join("大纲.md"), &good);

    // 拼到一半终稿被改
    let chapter = dir.join("正文/02.md");
    let text = fs::read_to_string(&chapter).unwrap();
    let (at, new) = (chapter.clone(), format!("{text}\n又写一段。\n"));
    BEFORE_RECHECK.set(Some(Box::new(move || fs::write(at, new).unwrap())));
    assert!(refused(&tmp, &studio, NAME).contains("终稿变了"));
    assert!(!sub.exists());
    no_stage(&studio);

    // 日志记不下：不留下半份
    fs::rename(studio.root.join(".pith/log.jsonl"), tmp.join("log")).unwrap();
    fs::create_dir(studio.root.join(".pith/log.jsonl")).unwrap();
    assert!(matches!(go(&tmp, &studio, NAME), Err(Rejected::Failed(_))));
    assert!(!sub.exists());
    no_stage(&studio);
}

#[test]
fn fork_waits_for_unread_word_edits() {
    let (tmp, studio, dir) = full("fork-word");
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let path = studio.root.join(&v1.path);
    let lock = dir.join(format!("~${}", path.file_name().unwrap().to_str().unwrap().chars().skip(2).collect::<String>()));
    put(&lock, "");
    assert!(matches!(go(&tmp, &studio, NAME), Err(Rejected::Locked(1))));
    fs::remove_file(lock).unwrap();

    let mut pkg = engine_word::package::Package::read(&fs::read(&path).unwrap()).unwrap();
    let xml = pkg.get_str("word/document.xml").unwrap().replace("见图。", "见下图。");
    pkg.set("word/document.xml", xml.into_bytes());
    fs::write(&path, pkg.write().unwrap()).unwrap();
    let before = tree(&dir);
    assert!(matches!(go(&tmp, &studio, NAME), Err(Rejected::Edited(1))));
    assert_eq!(tree(&dir), before);
    let text = fs::read_to_string(dir.join(".pith/record.json")).unwrap();
    // 读回以后放行
    let args = readback::ReadbackArgs { version: None, limit: None, after: None };
    readback::run(&studio, NAME, &args, &Cancel::new()).unwrap();
    assert_ne!(fs::read_to_string(dir.join(".pith/record.json")).unwrap(), text);
    let out = go(&tmp, &studio, NAME).unwrap();
    assert!(log_undo(&tmp, &studio, &out.log_id).unwrap());

    // 站主放进来的旧稿没有记录：照样复制，说一声；坏记录不改名
    fs::remove_dir_all(dir.join(".pith")).unwrap();
    let out = go(&tmp, &studio, NAME).unwrap();
    assert!(out.notices.iter().any(|n| n.contains("v1 没有排版记录")), "{:?}", out.notices);
    assert!(!dir.join(".pith").exists());
    assert!(log_undo(&tmp, &studio, &out.log_id).unwrap());
    put(&dir.join(".pith/record.json"), "{坏");
    let before = tree(&dir);
    assert!(go(&tmp, &studio, NAME).unwrap().notices[0].contains("坏了"));
    assert_eq!(tree(&dir), before);
}

#[test]
fn check_compares_with_the_base_and_writes_nothing() {
    let (tmp, studio, dir) = full("fork-check");
    let out = go(&tmp, &studio, NAME).unwrap();
    let sub = studio.root.join(&out.path);
    typeset(&studio, SUB, TEMPLATE, &Cancel::new()).unwrap();
    let (whole, lock) = (tree(&studio.root), studio.root.join(".pith/reports.lock"));
    let found = check(&studio, SUB);
    assert_eq!(tree(&studio.root), whole, "核对不写任何文件");
    assert!(lock.is_file());
    assert_eq!(found.base.as_ref().unwrap().from, "Reports/抽样报告");
    assert!(found.text().starts_with("数字核过，没发现问题。") && found.text().contains(" 建）：没有问题。"), "{}", found.text());
    assert_eq!(found.base.as_ref().unwrap().status, "clean");
    // 终稿自己的核对照旧
    let own = check(&studio, NAME);
    assert!(own.base.is_none() && !own.text().contains("基准"), "{}", own.text());

    // 终稿后来改了：改过的、删掉的、新加的都列出来，仍拿基准比
    put(&dir.join("01.md"), "# 引言\n\n重写。");
    fs::remove_file(dir.join("figs/b.png")).unwrap();
    let outline = fs::read_to_string(dir.join("大纲.md")).unwrap();
    put(&dir.join("大纲.md"), format!("{outline}- [三](03.md)\n"));
    put(&dir.join("03.md"), "# 三\n\n新的。");
    put(&studio.root.join("Projects/study/outputs/metrics.json"), METRICS.replace("0.0534", "0.0634"));
    let found = check(&studio, SUB);
    let drift = found.notices.iter().find(|n| n.contains("终稿 Reports/抽样报告")).unwrap();
    for file in ["01.md", "figs/b.png", "大纲.md", "03.md"] {
        assert!(drift.contains(file), "{drift}");
    }
    assert!(!drift.contains("参考文献.md"), "{drift}");
    assert!(found.notices.iter().any(|n| n.contains("数据文件和建提交稿时的不一样")), "{:?}", found.notices);
    assert!(found.base.is_some());
    fs::rename(&dir, tmp.join("挪走")).unwrap();
    assert!(check(&studio, SUB).notices.iter().any(|n| n.contains("不在了")));

    // 图换过、没了，是要改的；排版不拦，提醒一句
    put(&sub.join("images/没用到.bin"), "换了");
    let found = check(&studio, SUB);
    assert_eq!((found.findings[0].kind, found.findings[0].file.as_str(), found.counts["frozen"]), ("frozen", "images/没用到.bin", 1));
    assert!(found.text().contains("不该改的改了 1"), "{}", found.text());
    fs::remove_file(sub.join("images/没用到.bin")).unwrap();
    let word = typeset(&studio, SUB, TEMPLATE, &Cancel::new()).unwrap();
    assert!(word.reminders.iter().any(|r| r.contains("对照基准有 1 处要改")), "{:?}", word.reminders);
    assert!(word.notices.iter().any(|r| r.contains("对照基准有 1 处要改")));
}

#[test]
fn a_tampered_base_is_never_compared() {
    let (tmp, studio, _dir) = full("fork-tampered");
    let out = go(&tmp, &studio, NAME).unwrap();
    let pith = studio.root.join(&out.path).join(".pith");
    let json = fs::read_to_string(pith.join("base.json")).unwrap();
    let cases = [
        ("base/01.md", "# 引言\n\n改过。".to_string()), ("base/metrics.json", "{}".into()), ("base.json", "{".into()),
        ("base.json", json.replace("社会信任", "信任")), ("base.json", json.replace("\"schema\": 1", "\"schema\": 2")),
    ];
    for (file, bad) in cases {
        let path = pith.join(file);
        let good = fs::read(&path).unwrap();
        let swap = |bytes: &[u8]| {
            fs::remove_file(&path).unwrap();
            fs::write(&path, bytes).unwrap();
        };
        swap(bad.as_bytes());
        let found = check(&studio, SUB);
        assert!(found.base.is_none() && found.notices.iter().any(|n| n.contains("基准") && n.contains("没法对照")), "{file}：{:?}", found.notices);
        assert!(!found.text().contains("对照 Reports/"));
        assert!(log_undo(&tmp, &studio, &out.log_id).unwrap_err().contains("base.json"));
        swap(&good);
    }
    assert!(check(&studio, SUB).base.is_some());
}

#[test]
fn check_text_keeps_added_citations_apart() {
    let finding = |kind| numbers::Finding { kind, file: "01.md".into(), line: 3, excerpt: String::new(), message: "说明。".into(), key: None, expect: None, write: None };
    let checked = |kinds: &[&'static str]| {
        let mut counts = BTreeMap::new();
        for kind in kinds {
            *counts.entry(*kind).or_default() += 1;
        }
        check::Checked {
            folder: SUB.into(), scope: "numbers", data: None, sha256: None, acceptance: None, word: Default::default(), version: None,
            numbers: check::Numbers::new(Ok(()), Default::default(), kinds.contains(&"unbound")),
            base: Some(check::Origin { from: NAME.into(), at: String::new(), status: "clean" }), rounds: None,
            total: kinds.len(), offset: 0, next_offset: None, truncated: false, counts, findings: kinds.iter().map(|kind| finding(kind)).collect(), notices: Vec::new(),
        }
    };
    let only = checked(&["cite_added"]).text();
    assert!(only.starts_with("数字核过，没发现问题。") && only.contains(" 建）：没有问题。\n另有多出的引用 1 处，只是提醒，不算错。\n"), "{only}");
    assert!(only.contains("\n- [多出的引用] 01.md:3："), "{only}");
    let mut mixed = checked(&["lost", "frozen", "unbound", "cite_added", "cite_added"]);
    let text = mixed.text();
    assert!(text.starts_with("数字有 1 处要看：该绑没绑 1。") && text.contains("建）：有 2 处要看：不该改的改了 1、少了 1。\n另有多出的引用 2 处"), "{text}");
    mixed.halve();
    assert!(mixed.findings.iter().all(|f| f.kind != "cite_added"));
    assert!(checked(&["unbound"]).text().contains(" 建）：没有问题。\n"));
    for kind in ["lost", "extra", "cite_added", "paragraph", "frozen"] {
        assert!(!numbers::kind_name(kind).is_empty());
    }
}

#[test]
fn terms_accept_several_spellings_and_stay_off_the_cover() {
    let (_tmp, studio, dir) = fixture("fork-terms");
    let root = dir.canonicalize().unwrap();
    let read = |head: &str| {
        let mut problems = Vec::new();
        let md = format!("---\n题目: 甲\n{head}\n---\n- [一](01.md)\n");
        let terms = layout::outline(&root, Some(&md), &mut problems).terms;
        (terms, problems)
    };
    for head in ["术语: [社会信任, 政治信任]", "术语:\n  - 社会信任\n  - 政治信任\n  - 社会信任", "术语: 社会信任、政治信任", "术语: 社会信任，政治信任、", "术语: 社会信任, 政治信任", "\"术语\": 社会信任；政治信任"] {
        let (terms, problems) = read(head);
        assert_eq!(terms, ["社会信任", "政治信任"], "{head}");
        assert!(problems.is_empty(), "{head}：{problems:?}");
    }
    assert_eq!(read("术语:\n  - social trust\n  - 2,4-D").0, ["social trust", "2,4-D"]);
    assert_eq!(read("术语:").0, Vec::<String>::new());
    for head in ["术语: 2019", "术语: [甲, 3]", "术语:\n  甲: 乙", "术语: [[甲]]"] {
        let (_, problems) = read(head);
        assert_eq!(problems.iter().map(|p| (p.file.as_str(), p.line, p.kind)).collect::<Vec<_>>(), [("大纲.md", 3, "layout")], "{head}");
    }
    // 终稿照常能排，不当封面字段
    put(&dir.join("大纲.md"), "---\n题目: 甲\n术语: 社会信任、政治信任\n---\n- [一](01.md)\n");
    let model = layout::manuscript(&studio, &DataScope::studio_only(&studio), &root, NAME, &BTreeMap::new(), &mut BTreeMap::new(), &mut Vec::new());
    assert_eq!(model.fields.keys().map(String::as_str).collect::<Vec<_>>(), ["title", "题目"]);
    assert!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()).is_ok());
}

#[test]
fn submissions_stay_out_of_the_index_but_read_by_path() {
    let (tmp, state, dir) = super::tests_bibtex::setup("fork-index");
    let studio = state.studio();
    let data = &state.paths.root;
    put(&dir.join("大纲.md"), "---\ntitle: 流动人口\n术语: 社会信任\n---\n- [一](01.md)\n");
    put(&dir.join("01.md"), "# 引言\n\n流动人口的社会信任量表。");
    let scope = DataScope::studio_only(&studio);
    let out = fork::run(data, &studio, &scope, super::tests_bibtex::NAME, "测试", "", &Cancel::new()).unwrap();
    let sub = studio.root.join(&out.path);
    put(&sub.join("01.md"), "# 引言\n\n外来人口的社会信任量表，独家改法。");

    let sync = |scopes: &[&str], external| state.with_db(|c| {
        let _guard = WriteGuard::take(&studio)?;
        crate::studio_index::sync(c, &studio, &scopes.iter().map(|s| s.to_string()).collect::<Vec<_>>(), external, false)
    }).unwrap();
    let rows = || state.with_db(|c| Ok(crate::graph::studio_files(c, &studio)?.into_keys().filter(|p| p.starts_with("Reports/")).collect::<Vec<_>>())).unwrap();
    let own = ["Reports/信任研究/01.md".to_string(), "Reports/信任研究/大纲.md".into()];
    // 整棵树、文件夹、里面的文件都一样
    let (folder, file) = (out.path.as_str(), format!("{}/01.md", out.path));
    for scopes in [vec!["Reports"], vec![folder], vec![file.as_str()]] {
        sync(&scopes, true);
        assert_eq!(rows(), own, "{scopes:?}");
    }
    let graph = state.with_db(|c| crate::graph::build(c, &studio)).unwrap();
    let graph = serde_json::to_string(&graph).unwrap();
    assert!(graph.contains("Reports/信任研究") && !graph.contains("submission"), "{graph}");
    let ctx = crate::pith_tools::Ctx::outside(&state, crate::pith_tools::Client::new("Claude"), crate::pith_tools::Origin::Local);
    let call = |tool: &str, args: serde_json::Value| crate::pith_tools::call(tool, &args, &ctx).unwrap();
    let hits = call("pith_search", json!({"q": "社会信任量表"}));
    assert!(hits.text.contains("Reports/信任研究") && !hits.text.contains("submission"), "{}", hits.text);
    assert!(!call("pith_search", json!({"q": "独家改法"})).text.contains("Reports/"));
    assert!(!call("pith_activate", json!({"q": "社会信任量表独家改法"})).text.contains("submission"));
    // 按路径读得到，终稿也在
    assert!(call("pith_read", json!({"target": file})).text.contains("独家改法"));
    assert!(call("pith_read", json!({"target": "Reports/信任研究/01.md"})).text.contains("流动人口"));
    // 经工具写提交稿也不进
    if crate::project::undo::git_for_tests() {
        let rev = call("pith_read", json!({"target": file})).data["rev"].clone();
        call("pith_report_write", json!({"folder": folder, "file": "01.md", "markdown": "# 引言\n\n又改。", "rev": rev, "model": "test-model"}));
        assert_eq!(rows(), own);
    }

    // 基准没了变回普通报告，出现了又收走；收走不记成删掉
    let logged = || log_list(&studio, 100).unwrap().into_iter().filter(|r| r.entry.action == "external" && r.entry.deleted).count();
    fs::rename(sub.join(".pith/base.json"), tmp.join("base.json")).unwrap();
    sync(&[folder], true);
    assert_eq!(rows().len(), 4);
    fs::rename(tmp.join("base.json"), sub.join(".pith/base.json")).unwrap();
    sync(&[folder], true);
    assert_eq!(rows(), own);
    assert_eq!(logged(), 0);
    // 链接不算基准
    fs::rename(sub.join(".pith/base.json"), tmp.join("base.json")).unwrap();
    std::os::unix::fs::symlink(tmp.join("base.json"), sub.join(".pith/base.json")).unwrap();
    sync(&["Reports"], true);
    assert_eq!(rows().len(), 4);
}

#[test]
fn left_over_stages_are_cleared() {
    let (_tmp, studio, dir) = fixture("fork-stages");
    let reports = dir.parent().unwrap();
    let stage = reports.join(format!(".fork-{}.pith-report.tmp", crate::common::new_uid().unwrap()));
    put(&stage.join(".pith/base.json"), "{}");
    for keep in [".fork-别的.pith-report.tmp", ".别的"] {
        put(&reports.join(keep).join("a.md"), "留着");
    }
    fork::clear_stages(&studio).unwrap();
    assert!(!stage.exists() && dir.is_dir() && reports.join(".fork-别的.pith-report.tmp/a.md").is_file() && reports.join(".别的/a.md").is_file());
}

/// 少一个引用、改一个数字、少一段：各说得出是哪一段，别的段不受牵连；终稿后来改了照旧拿基准比
#[test]
fn check_points_at_the_paragraph_that_lost_something() {
    let (tmp, studio, dir) = full("fork-points");
    put(&dir.join("01.md"), "# 引言\n\n失业率为 {{m:jobs.rate}} [@a]。\n\n样本有 1204 人，来自三个城市。\n\n社会信任在下降。\n\n最后一段照旧。\n");
    go(&tmp, &studio, NAME).unwrap();
    let sub = studio.root.join("Reports").join(SUB);
    let good = fs::read_to_string(sub.join("01.md")).unwrap();
    assert_eq!(check(&studio, SUB).total, 0);

    put(&sub.join("01.md"), good.replace(" [@a]", "").replace("1204", "1240").replace("社会信任在下降。\n\n", ""));
    // 终稿这时也丢了同一个引用：基准没变，照样报
    put(&dir.join("01.md"), good.replace(" [@a]", ""));
    let out = check(&studio, SUB);
    let found: Vec<_> = out.findings.iter().map(|f| (f.kind, f.file.as_str(), f.line)).collect();
    // 少掉的那段记在它前一段的行上
    assert_eq!(found, [("lost", "01.md", 3), ("paragraph", "01.md", 5), ("lost", "01.md", 5)], "{out:?}");
    for (finding, word) in out.findings.iter().zip(["[@a]", "社会信任", "1240"]) {
        assert!(finding.message.contains(word), "{finding:?}");
    }
    assert!(out.notices.iter().any(|n| n.contains("01.md") && n.contains("改过")), "{:?}", out.notices);
    // 排版照排，只提醒
    let typed = typeset(&studio, SUB, TEMPLATE, &Cancel::new()).unwrap();
    assert!(typed.reminders.iter().any(|r| r.contains("对照基准有 3 处")), "{:?}", typed.reminders);
}

/// 已有的提交稿：基准坏了、是从别的终稿建的，都不能叫人接着用
#[test]
fn an_existing_submission_is_verified_before_it_is_reused() {
    let (tmp, studio, dir) = full("fork-reuse");
    let out = go(&tmp, &studio, NAME).unwrap();
    assert!(refused(&tmp, &studio, NAME).contains("接着用它"));
    let sub = studio.root.join(&out.path);
    let kept = sub.join(".pith/base/01.md");
    let good = fs::read(&kept).unwrap();
    fs::remove_file(&kept).unwrap();
    for folder in [NAME, SUB] {
        let why = refused(&tmp, &studio, folder);
        assert!(why.contains("基准坏了") && !why.contains("接着用"), "{why}");
    }
    fs::write(&kept, good).unwrap();
    // 另一份同名的终稿：提交稿不是它的
    fs::rename(&dir, dir.with_file_name("旧稿")).unwrap();
    fs::rename(&sub, dir.with_file_name("新稿-submission")).unwrap();
    fs::rename(dir.with_file_name("旧稿"), dir.with_file_name("新稿")).unwrap();
    let why = refused(&tmp, &studio, "新稿");
    assert!(why.contains("Reports/抽样报告") && !why.contains("接着用"), "{why}");
}

/// 挪开以后原处又冒出同名的：放不回去就说清东西在哪；重开时能放回就放回，不当垃圾清
#[test]
fn a_submission_set_aside_is_never_lost() {
    let (tmp, studio, _dir) = full("fork-aside");
    let out = go(&tmp, &studio, NAME).unwrap();
    let sub = studio.root.join(&out.path);
    let id = &out.log_id;
    AFTER_MOVE.set(Some(Box::new({
        let (sub, aside) = (sub.clone(), sub.with_file_name(format!(".unfork-{id}.pith-report.tmp")).join(SUB));
        move || {
            fs::write(aside.join("01.md"), "刚存的").unwrap();
            put(&sub.join("占着.md"), "别的程序建的");
        }
    })));
    let why = log_undo(&tmp, &studio, id).unwrap_err();
    let aside = format!("Reports/.unfork-{id}.pith-report.tmp/{SUB}");
    assert!(why.contains(&aside), "{why}");
    assert_eq!(fs::read_to_string(studio.root.join(&aside).join("01.md")).unwrap(), "刚存的");
    // 原处占着：重开也不动它
    fork::clear_stages(&studio).unwrap();
    assert!(studio.root.join(&aside).is_dir());
    fs::remove_dir_all(&sub).unwrap();
    fork::clear_stages(&studio).unwrap();
    assert_eq!(fs::read_to_string(sub.join("01.md")).unwrap(), "刚存的");
    no_stage(&studio);
}

/// 改名发布以后、日志写上之前断电：再建时补记，能接着用，也能撤
#[test]
fn a_submission_without_its_log_line_gets_one() {
    let (tmp, studio, _dir) = full("fork-unlogged");
    let out = go(&tmp, &studio, NAME).unwrap();
    let forks = || log_list(&studio, 100).unwrap().into_iter().filter(|row| row.entry.action == "fork").collect::<Vec<_>>();
    let log = studio.root.join(".pith/log.jsonl");
    let text = fs::read_to_string(&log).unwrap();
    fs::write(&log, text.lines().filter(|line| !line.contains("\"fork\"")).map(|line| format!("{line}\n")).collect::<String>()).unwrap();
    assert!(forks().is_empty());
    let why = refused(&tmp, &studio, NAME);
    assert!(why.contains("接着用它") && why.contains("补"), "{why}");
    assert!(!refused(&tmp, &studio, NAME).contains("补"));
    let rows = forks();
    assert_eq!((rows.len(), rows[0].can_undo, rows[0].entry.path.as_str()), (1, true, "Reports/抽样报告-submission/大纲.md"));
    assert!(log_undo(&tmp, &studio, &rows[0].entry.id).unwrap());
    assert!(!studio.root.join(&out.path).exists());
}

#[test]
fn fork_can_be_cancelled_up_to_the_last_moment() {
    let (tmp, studio, _dir) = full("fork-cancel");
    let cancel = Cancel::new();
    let late = cancel.clone();
    BEFORE_RECHECK.set(Some(Box::new(move || late.cancel())));
    let out = fork::run(&tmp, &studio, &DataScope::studio_only(&studio), NAME, "测试", "", &cancel);
    assert!(matches!(&out, Err(Rejected::Failed(why)) if why.contains("取消")), "{out:?}");
    assert!(!studio.root.join("Reports").join(SUB).exists());
    no_stage(&studio);
}

/// 看过没动过、挪走之前又存了一笔：放回原处、报冲突
#[test]
fn a_late_save_is_not_swept_into_the_trash() {
    let (tmp, studio, _dir) = full("fork-late-save");
    let out = go(&tmp, &studio, NAME).unwrap();
    let sub = studio.root.join(&out.path);
    let at = sub.join("01.md");
    BEFORE_MOVE.set(Some(Box::new({ let at = at.clone(); move || fs::write(at, "刚存的").unwrap() })));
    let why = log_undo(&tmp, &studio, &out.log_id).unwrap_err();
    assert!(why.contains("01.md"), "{why}");
    assert_eq!(fs::read_to_string(&at).unwrap(), "刚存的");
    no_stage(&studio);
}

#[test]
fn files_added_beside_the_originals_count_as_touched() {
    let (tmp, studio, _dir) = full("fork-base-extra");
    let out = go(&tmp, &studio, NAME).unwrap();
    let extra = studio.root.join(&out.path).join(".pith/base/正文/我的.md");
    put(&extra, "站主放的");
    let why = log_undo(&tmp, &studio, &out.log_id).unwrap_err();
    assert!(why.contains(".pith/base/正文/我的.md"), "{why}");
    fs::remove_file(extra).unwrap();
    assert!(log_undo(&tmp, &studio, &out.log_id).unwrap());
}

/// 建完提交稿数据又变了：照排，列出稿子用到、填出来不一样的
#[test]
fn typeset_lists_numbers_that_moved_since_the_base() {
    let (tmp, studio, dir) = fixture("fork-moved-numbers");
    let metrics = |shift: f64, unused: f64| {
        let keys: Vec<String> = (1..=7).map(|n| format!(r#""k{n}": {{"value": {}}}"#, n as f64 + shift)).collect();
        format!(r#"{{"schema": 1, "metrics": {{{}, "same": {{"value": 9}}, "unused": {{"value": {unused}}}}}}}"#, keys.join(", "))
    };
    let file = studio.root.join("Projects/m.json");
    put(&file, metrics(0.0, 1.0));
    put(&dir.join("大纲.md"), "---\n数据: Projects/m.json\n---\n- [一](01.md)\n");
    put(&dir.join("01.md"), format!("# 引言\n\n{}同 {{{{m:same}}}}。", (1..=7).map(|n| format!("数 {{{{m:k{n}}}}}，")).collect::<String>()));
    go(&tmp, &studio, NAME).unwrap();
    let moved = |lines: &[String]| lines.iter().filter(|line| line.contains("从「")).cloned().collect::<Vec<_>>();
    // 没用到的变了、用到的没变：不提哪个数
    put(&file, metrics(0.0, 2.0));
    assert!(moved(&typeset(&studio, SUB, TEMPLATE, &Cancel::new()).unwrap().reminders).is_empty());
    assert!(check(&studio, SUB).notices.iter().any(|n| n.contains("数据文件和建提交稿时的不一样") && n.contains("没变")));
    put(&file, metrics(0.5, 2.0));
    let word = typeset(&studio, SUB, TEMPLATE, &Cancel::new()).unwrap();
    let told = moved(&word.reminders);
    assert_eq!(told.len(), 1, "{:?}", word.reminders);
    assert!(told[0].contains("「k1」从「1」变成「1.5」") && told[0].contains("7 个") && told[0].contains("重新通读"), "{told:?}");
    assert!(!told[0].contains("k6") && !told[0].contains("same") && !told[0].contains("unused"), "{told:?}");
    assert_eq!(moved(&word.notices), told);
    let found = check(&studio, SUB);
    let said = |found: &check::Checked| found.findings.iter().filter(|f| f.kind == "moved").map(|f| f.message.clone()).collect::<Vec<_>>();
    let all = said(&found);
    assert!(all.len() == 7 && all[0].contains("「k1」从「1」变成「1.5」") && all[6].contains("「k7」从「7」变成「7.5」"), "{all:?}");
    assert!(found.notices.iter().any(|n| n.contains("数据文件和建提交稿时的不一样") && n.contains("7 个") && !n.contains("没变")), "{:?}", found.notices);
    // 只是提醒，不算要改的
    assert!(found.text().contains("没发现问题") && found.text().contains("数据变过 7 处"), "{}", found.text());
    // 用到的键没了、成了模拟数据：不能说没变
    put(&file, metrics(0.0, 1.0).replace(r#""k1": {"value": 1}, "#, "").replace(r#""k2": {"value": 2}"#, r#""k2": {"value": 2, "simulated": true}"#));
    let found = check(&studio, SUB);
    let all = said(&found);
    assert!(all.len() == 2 && all[0].contains("「k1」原来是「1」，现在的数据里没有") && all[1].contains("「k2」原来是「2」，现在是模拟数据"), "{all:?}");
    assert!(!found.notices.iter().any(|n| n.contains("没变")));
    put(&file, metrics(0.5, 2.0));
    // 终稿自己排不提
    assert!(moved(&typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap().reminders).is_empty());
}

#[test]
fn check_says_what_it_compares_with_on_its_own_line() {
    let (tmp, studio, dir) = full("fork-check-head");
    go(&tmp, &studio, NAME).unwrap();
    let head = |text: String| text.lines().nth(1).unwrap().to_string();
    let found = check(&studio, SUB);
    let day = crate::text::local_day(&found.base.as_ref().unwrap().at);
    assert_eq!(head(found.text()), format!("对照 Reports/抽样报告（{day} 建）：没有问题。"));
    assert!(!check(&studio, NAME).text().contains("对照"));
    // 终稿改了名：照基准比，说一声
    fs::rename(&dir, dir.with_file_name("改了名")).unwrap();
    let found = check(&studio, SUB);
    assert_eq!(head(found.text()), format!("对照 Reports/抽样报告（{day} 建）：没有问题。"));
    assert!(found.notices.iter().any(|n| n.contains("不在了")));
}

/// 日志没记上要撤回时，发布后别人写进来的不能跟着删
#[test]
fn a_failed_log_never_takes_later_edits_with_it() {
    let (tmp, studio, _dir) = full("fork-log-fails");
    let sub = studio.root.join("Reports").join(SUB);
    AFTER_PUBLISH.set(Some(Box::new(|| {})));
    assert!(matches!(go(&tmp, &studio, NAME), Err(Rejected::Failed(why)) if why.contains("没建")));
    assert!(!sub.exists());
    no_stage(&studio);
    AFTER_PUBLISH.set(Some(Box::new({ let at = sub.join("01.md"); move || fs::write(at, "刚存的").unwrap() })));
    let out = go(&tmp, &studio, NAME);
    assert!(matches!(&out, Err(Rejected::Failed(why)) if why.contains("01.md") && why.contains(&format!("Reports/{SUB}"))), "{out:?}");
    assert_eq!(fs::read_to_string(sub.join("01.md")).unwrap(), "刚存的");
    no_stage(&studio);
    // 再建时补记
    assert!(refused(&tmp, &studio, NAME).contains("补"));
}

/// 撤销挪开的：编号对得上日志、基准好的提交稿才搬回，别的原样不动
#[test]
fn only_a_known_submission_is_put_back() {
    let (tmp, studio, dir) = full("fork-put-back");
    let out = go(&tmp, &studio, NAME).unwrap();
    let sub = studio.root.join(&out.path);
    let held = |id: &str| dir.with_file_name(format!(".unfork-{id}.pith-report.tmp"));
    let ours = held(&out.log_id);
    let stays = |name: &Path| {
        let before = tree(&studio.root.join("Reports"));
        fork::clear_stages(&studio).unwrap();
        assert_eq!(tree(&studio.root.join("Reports")), before, "{}", name.display());
    };
    // 不认识的编号、名字不对的
    let unknown = held(&crate::common::new_uid().unwrap());
    put(&unknown.join("别的报告/01.md"), "别人的");
    put(&ours.join("别的报告/01.md"), "别人的");
    stays(&unknown);
    // 基准坏了的
    fs::rename(&sub, ours.join(SUB)).unwrap();
    let kept = ours.join(SUB).join(".pith/base/01.md");
    let good = fs::read(&kept).unwrap();
    fs::remove_file(&kept).unwrap();
    stays(&ours);
    fs::write(&kept, good).unwrap();
    // 软链接的
    fs::rename(ours.join(SUB), tmp.join("真的")).unwrap();
    std::os::unix::fs::symlink(tmp.join("真的"), ours.join(SUB)).unwrap();
    fork::clear_stages(&studio).unwrap();
    assert!(!sub.exists() && ours.join(SUB).is_symlink());
    fs::remove_file(ours.join(SUB)).unwrap();
    fs::rename(tmp.join("真的"), ours.join(SUB)).unwrap();
    // 好的搬回，旁边别的留着
    fork::clear_stages(&studio).unwrap();
    assert!(sub.join("01.md").is_file() && ours.join("别的报告/01.md").is_file());
    fs::remove_dir_all(&unknown).unwrap();
    fs::remove_dir_all(&ours).unwrap();

    // 启动时没轮到恢复的，再建之前补上
    fs::create_dir(&ours).unwrap();
    fs::rename(&sub, ours.join(SUB)).unwrap();
    assert!(refused(&tmp, &studio, NAME).contains("接着用它"));
    assert!(sub.join("01.md").is_file());
    no_stage(&studio);
}
