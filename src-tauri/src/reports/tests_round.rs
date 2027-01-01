//! 送检轮次：排版时留各章原文、开一轮、撤得干净；只改标出的段；`rounds/` 里只写得了记录。

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::check::Checked;
use super::numbers::Finding;
use super::round::{Ask, Opened};
use super::tests::{NAME, TEMPLATE, fixture, rev_of};
use super::tests_fork::{METRICS, SUB, check, go, put, tree};
use super::*;
use crate::db::tests::TempDir;
use crate::notes::{log_list, log_undo};

const ONE: &str = "01-绪论.md";
const TWO: &str = "正文/02-结果.md";

const FIRST: &str = "# 绪论

平台用工把劳动过程拆成一个个订单，劳动者因此失去了对节奏的控制 [@a]。

本文使用三个城市的访谈资料，讨论平台规则怎样改变骑手的日常安排。

已有研究多从收入出发，较少注意到等待时间的分配问题 [@b]。

站点的调度员在高峰期承担了大部分协调工作，这一点常被忽略。
";

const SECOND: &str = "# 结果

样本共有 1,240 名骑手，平均每天在线 9.5 小时，失业率为 {{m:jobs.rate}}。

| 城市 | 人数 |
| --- | --- |
| 甲 | 620 |
| 乙 | 380 |

有 41.7% 的受访者说自己经常在商圈里等单，等待并不计入工时。

- 等待时间集中在午后两点到四点。
- 夜间的等待主要出现在郊区站点。

各站点的访谈安排见表 2-1，站点的位置见图 3.4，访谈提纲在第 4 章。
";

/// 有终稿、提交稿，提交稿排过 v1
fn sent(name: &str) -> (TempDir, Studio, PathBuf) {
    let (tmp, studio, dir) = fixture(name);
    fs::remove_file(dir.join("01.md")).unwrap();
    put(&studio.root.join("Projects/study/outputs/metrics.json"), METRICS);
    put(&dir.join("大纲.md"), format!("---\ntitle: 等待的劳动\n数据: Projects/study/outputs/metrics.json\n---\n- [一]({ONE})\n- [二]({TWO})\n- [文献](参考文献.md)\n"));
    put(&dir.join(ONE), FIRST);
    put(&dir.join(TWO), SECOND);
    put(&dir.join("参考文献.md"), "[@a] 张三. 平台用工. 2019.\n\n[@b] 李四. 骑手收入. 2020.\n");
    go(&tmp, &studio, NAME).unwrap();
    sort(&studio).unwrap();
    let sub = studio.root.join("Reports").join(SUB);
    (tmp, studio, sub)
}

fn sort(studio: &Studio) -> Result<Typeset, Rejected> {
    typeset(studio, SUB, TEMPLATE, &Cancel::new())
}

fn ask(platform: &str) -> Ask<'_> {
    Ask { folder: SUB, platform, version: None, date: Some("2026-05-13"), again: false, edited: false }
}

fn start(tmp: &Path, studio: &Studio, ask: Ask<'_>) -> Result<Opened, Rejected> {
    round::run(tmp, studio, &data::DataScope::studio_only(studio), &ask, "测试", "test-model", &Cancel::new())
}

fn refused(result: Result<Opened, Rejected>) -> String {
    match result.unwrap_err() {
        Rejected::Refused(why) => why,
        other => panic!("{other:?}"),
    }
}

/// 照 `(原来, 现在)` 改，每处正好出现一次
fn edit(path: &Path, edits: &[(&str, &str)]) {
    let md = edits.iter().fold(fs::read_to_string(path).unwrap(), |md, (from, to)| {
        assert_eq!(md.matches(from).count(), 1, "{from}");
        md.replacen(from, to, 1)
    });
    fs::write(path, md).unwrap();
}

/// 有这几个字的是第几行
fn line(md: &str, words: &str) -> usize {
    md.lines().position(|line| line.contains(words)).unwrap() + 1
}

/// 写标出的清单：（文件, 送检版里那一段有的字）
fn mark(sub: &Path, round: &str, marks: &[(&str, &str)]) {
    let folder = sub.join("rounds").join(round);
    let info: Value = serde_json::from_slice(&fs::read(folder.join("round.json")).unwrap()).unwrap();
    let chapters: BTreeMap<&str, &str> = info["chapters"].as_array().unwrap().iter().map(|c| (c["file"].as_str().unwrap(), c["sha256"].as_str().unwrap())).collect();
    let marks: Vec<Value> = marks.iter().map(|(file, words)| {
        let at = line(&fs::read_to_string(folder.join("sent").join(file)).unwrap(), words);
        json!({"file": file, "line": at, "end_line": at, "rate": 0.8})
    }).collect();
    let list = json!({"schema": 1, "round": round, "platform": info["platform"], "chapters": chapters, "marks": marks, "unlocated": []});
    fs::write(folder.join("marked.json"), list.to_string()).unwrap();
}

fn of<'a>(checked: &'a Checked, kind: &str) -> Vec<&'a Finding> {
    checked.findings.iter().filter(|finding| finding.kind == kind).collect()
}

/// 要改的几种（不算提醒），带行号
fn wrong(checked: &Checked) -> Vec<(&'static str, usize)> {
    checked.findings.iter().filter(|f| !["cite_added", "borrowed", "kept", "moved", "unbound"].contains(&f.kind)).map(|f| (f.kind, f.line)).collect()
}

fn files(dir: &Path) -> Vec<String> {
    tree(dir).into_keys().filter(|name| !name.ends_with('/')).collect()
}

#[test]
fn typesetting_a_submission_keeps_what_it_read() {
    let (tmp, studio, sub) = sent("round-kept");
    let kept = sub.join(".pith/sent/v1");
    let record: Value = serde_json::from_slice(&fs::read(sub.join(".pith/record.json")).unwrap()).unwrap();
    let hashes = &record["versions"][0]["chapters"];
    for file in [ONE, TWO] {
        assert_eq!(fs::read(kept.join(file)).unwrap(), fs::read(sub.join(file)).unwrap());
        assert_eq!(hashes[file].as_str(), base::sha(&kept.join(file)).as_deref());
    }
    assert_eq!(files(&kept).len(), 2, "大纲和参考文献不留");
    // 终稿不留
    typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert!(!studio.root.join("Reports").join(NAME).join(".pith/sent").exists());
    if !crate::project::undo::git_for_tests() {
        return;
    }
    // 撤掉的那一版跟着删，别的版留着
    let word = sort(&studio).unwrap();
    assert!(sub.join(".pith/sent/v2").is_dir());
    assert!(log_undo(&tmp, &studio, &log_typeset(&studio, &word, "测试", "").unwrap()).unwrap());
    assert!(!sub.join(".pith/sent/v2").exists() && kept.is_dir());
    assert!(sort(&studio).unwrap().path.ends_with("-v3.docx"));
}

#[test]
fn a_submission_undone_to_nothing_can_still_be_taken_back() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, dir) = fixture("round-fork-undo");
    put(&dir.join("01.md"), "# 引言\n\n一段。");
    let forked = go(&tmp, &studio, NAME).unwrap();
    let word = sort(&studio).unwrap();
    assert!(log_undo(&tmp, &studio, &log_typeset(&studio, &word, "测试", "").unwrap()).unwrap());
    assert!(log_undo(&tmp, &studio, &forked.log_id).unwrap());
    assert!(!studio.root.join("Reports").join(SUB).exists());
}

#[test]
fn texts_that_cannot_be_kept_stop_the_typeset() {
    let (_tmp, studio, sub) = sent("round-keep-fails");
    fs::remove_dir_all(sub.join(".pith/sent")).unwrap();
    fs::write(sub.join(".pith/sent"), "占着").unwrap();
    let before = files(&sub);
    assert!(matches!(sort(&studio), Err(Rejected::Failed(_))));
    assert_eq!(files(&sub), before, "没留下半份");
    fs::remove_file(sub.join(".pith/sent")).unwrap();
    assert!(sort(&studio).unwrap().path.ends_with("-v2.docx"));
}

#[test]
fn a_round_holds_the_version_that_was_sent() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-opens");
    let last = tree(&studio.root.join("Reports").join(NAME));
    edit(&sub.join(ONE), &[("三个城市", "三座城市")]);
    sort(&studio).unwrap();
    edit(&sub.join(ONE), &[("三座城市", "几座城市")]);

    let out = start(&tmp, &studio, Ask { version: Some(1), ..ask("cnki") }).unwrap();
    assert_eq!((out.name.as_str(), out.version, out.chapters), ("2026-05-13-cnki-1", 1, 2));
    assert_eq!(out.path, format!("Reports/{SUB}/rounds/2026-05-13-cnki-1"));
    assert!(out.notices.is_empty(), "{:?}", out.notices);
    let folder = sub.join("rounds/2026-05-13-cnki-1");
    assert_eq!(fs::read_to_string(folder.join("sent").join(ONE)).unwrap(), FIRST);
    assert_eq!(fs::read_to_string(folder.join("sent").join(TWO)).unwrap(), SECOND);
    let info: Value = serde_json::from_slice(&fs::read(folder.join("round.json")).unwrap()).unwrap();
    assert_eq!((&info["schema"], &info["number"], &info["version"]), (&json!(1), &json!(1), &json!(1)));
    assert_eq!((&info["platform"], &info["date"], &info["word"]), (&json!("cnki"), &json!("2026-05-13"), &json!(format!("{SUB}-v1.docx"))));
    assert_eq!(info["chapters"].as_array().unwrap().iter().map(|c| c["file"].as_str().unwrap()).collect::<Vec<_>>(), [ONE, TWO], "照大纲的先后");
    assert_eq!(info["filled"]["jobs.rate"], "5.3%");

    // 省了版本是最新一版；第几轮照平台数
    let next = start(&tmp, &studio, ask("cnki")).unwrap();
    assert_eq!((next.name.as_str(), next.version), ("2026-05-13-cnki-2", 2));
    assert!(fs::read_to_string(sub.join("rounds/2026-05-13-cnki-2/sent").join(ONE)).unwrap().contains("三座城市"));
    assert_eq!(start(&tmp, &studio, ask("fanyu")).unwrap().name, "2026-05-13-fanyu-1");
    assert_eq!(fs::read_to_string(folder.join("sent").join(ONE)).unwrap(), FIRST, "先开的没动");

    // 同一版同一天同一平台：退回，指着开过的
    let why = refused(start(&tmp, &studio, Ask { version: Some(1), ..ask("cnki") }));
    assert!(why.contains("rounds/2026-05-13-cnki-1") && why.contains("again"), "{why}");
    assert_eq!(start(&tmp, &studio, Ask { version: Some(1), again: true, ..ask("cnki") }).unwrap().name, "2026-05-13-cnki-3");
    // 换一天接着数
    assert_eq!(start(&tmp, &studio, Ask { date: Some("2026-05-20"), ..ask("cnki") }).unwrap().name, "2026-05-20-cnki-4");
    assert_eq!(tree(&studio.root.join("Reports").join(NAME)), last, "终稿不动");
}

#[test]
fn a_round_can_be_taken_back_whole() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-undo");
    let before = files(&sub);
    let out = start(&tmp, &studio, ask("cnki")).unwrap();
    let row = log_list(&studio, 5).unwrap().into_iter().find(|row| row.entry.id == out.log_id).unwrap();
    assert!(row.can_undo && row.entry.action == "round");
    // 放进了别的：不撤，什么都不少
    let report = sub.join("rounds/2026-05-13-cnki-1/report.pdf");
    fs::write(&report, "报告").unwrap();
    let held = files(&sub);
    assert!(log_undo(&tmp, &studio, &out.log_id).is_err());
    assert_eq!(files(&sub), held);
    fs::remove_file(&report).unwrap();
    assert!(log_undo(&tmp, &studio, &out.log_id).unwrap());
    assert_eq!(files(&sub), before);
    assert!(!sub.join("rounds").exists(), "不剩空壳");
    // 撤一轮不碰别的轮
    let one = start(&tmp, &studio, ask("cnki")).unwrap();
    let two = start(&tmp, &studio, ask("fanyu")).unwrap();
    assert!(log_undo(&tmp, &studio, &two.log_id).unwrap());
    assert!(studio.root.join(&one.path).join("round.json").is_file() && !studio.root.join(&two.path).exists());
}

#[test]
fn rounds_that_cannot_be_opened_say_why() {
    let (tmp, studio, dir) = fixture("round-refused");
    assert!(refused(start(&tmp, &studio, Ask { folder: NAME, ..ask("cnki") })).contains("pith_report_fork"));
    assert!(matches!(start(&tmp, &studio, Ask { folder: "没有", ..ask("cnki") }), Err(Rejected::Missing)));
    put(&dir.join("01.md"), "# 引言\n\n一段。");
    go(&tmp, &studio, NAME).unwrap();
    assert!(refused(start(&tmp, &studio, ask("cnki"))).contains("pith_report_typeset"));
    sort(&studio).unwrap();
    for platform in ["", "CNKI", "知网", "a--b", "-a", "a/b", "..", "abcdefghijklmnopqrstuvwxyz"] {
        assert!(refused(start(&tmp, &studio, ask(platform))).contains("平台"), "{platform}");
    }
    for date in ["2026-13-01", "2026-02-30", "2026/05/13", "26-5-13", "+026-05-13"] {
        assert!(refused(start(&tmp, &studio, Ask { date: Some(date), ..ask("cnki") })).contains("YYYY-MM-DD"), "{date}");
    }
    assert!(refused(start(&tmp, &studio, Ask { version: Some(7), ..ask("cnki") })).contains("现有 v1"));
    // 早先排的没留原文：章节没变过还取得到，变了就退回
    let sub = studio.root.join("Reports").join(SUB);
    fs::remove_dir_all(sub.join(".pith/sent")).unwrap();
    if crate::project::undo::git_for_tests() {
        assert_eq!(start(&tmp, &studio, ask("cnki")).unwrap().chapters, 1);
    }
    edit(&sub.join("01.md"), &[("一段", "两段")]);
    assert!(refused(start(&tmp, &studio, ask("fanyu"))).contains("01.md"));
    assert!(!sub.join("rounds/2026-05-13-fanyu-1").exists());
    let base = sub.join(".pith/base.json");
    fs::remove_file(&base).unwrap();
    fs::write(&base, "{}").unwrap();
    assert!(refused(start(&tmp, &studio, ask("fanyu"))).contains("基准"));
}

#[test]
fn a_word_changed_after_typesetting_is_mentioned() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-word-changed");
    let word = sub.join(format!("{SUB}-v1.docx"));
    let mut pkg = engine_word::package::Package::read(&fs::read(&word).unwrap()).unwrap();
    let xml = pkg.get_str("word/document.xml").unwrap();
    assert!(xml.contains("访谈资料"));
    pkg.set("word/document.xml", xml.replace("访谈资料", "访谈记录").into_bytes());
    let bytes = pkg.write().unwrap();
    // 另存成 v2 的：借 v1 的章节
    fs::write(sub.join(format!("{SUB}-v2.docx")), &bytes).unwrap();
    let out = start(&tmp, &studio, ask("cnki")).unwrap();
    assert_eq!(out.version, 2);
    assert!(out.notices.iter().any(|n| n.contains("另存") && n.contains("v1")), "{:?}", out.notices);
    assert!(out.notices.iter().any(|n| n.contains("v2 的 Word 排完以后又改过")), "{:?}", out.notices);
    assert_eq!(fs::read_to_string(studio.root.join(&out.path).join("sent").join(ONE)).unwrap(), FIRST);
    fs::write(&word, &bytes).unwrap();
    let out = start(&tmp, &studio, Ask { version: Some(1), ..ask("cnki") }).unwrap();
    assert!(out.notices.len() == 1 && ["v1 的 Word 排完以后又改过", "pith_report_readback", "edited: true"].iter().all(|part| out.notices[0].contains(part)), "{:?}", out.notices);
}

#[test]
fn only_marked_paragraphs_may_change() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-check");
    let last = tree(&studio.root.join("Reports").join(NAME));
    let plain = serde_json::to_string(&check(&studio, SUB)).unwrap();
    assert!(!plain.contains("rounds"));
    let round = start(&tmp, &studio, ask("cnki")).unwrap().name;

    // 还没有清单：不查，说一声
    edit(&sub.join(ONE), &[("常被忽略", "容易被忽略")]);
    let checked = check(&studio, SUB);
    assert!(checked.rounds.is_none() && wrong(&checked).is_empty(), "{:?}", checked.findings);
    assert!(checked.notices.iter().any(|n| n.contains("还没有标出的清单（marked.json），没查只改标出的段")), "{:?}", checked.notices);

    mark(&sub, &round, &[(ONE, "平台用工把"), (TWO, "41.7%")]);
    let checked = check(&studio, SUB);
    assert_eq!(wrong(&checked), [("unmarked", line(FIRST, "调度员"))], "{:?}", checked.findings);
    let rounds = checked.rounds.as_ref().unwrap();
    assert_eq!((rounds.path.clone(), rounds.version, rounds.marked, rounds.reports.len()), (format!("rounds/{round}"), 1, 2, 1));
    let used = &rounds.reports[0];
    assert_eq!((used.path.clone(), used.platform.as_str(), used.version, used.marked, used.stale), (format!("rounds/{round}"), "cnki", 1, 2, 0));
    let text = checked.text();
    assert_eq!(text.lines().nth(2), Some(format!("照 rounds/{round}（cnki，v1）查只改标出的段：标出 2 段，没标出的改了 1 处。").as_str()), "{text}");
    assert_eq!((checked.base.as_ref().unwrap().status, rounds.status), ("clean", "issues"));
    assert!(text.contains(" 建）：没有问题。") && text.contains(&format!("送检版第 {} 行", line(FIRST, "调度员"))), "{text}");
    assert!(sort(&studio).unwrap().reminders.iter().any(|r| r.contains("报告没标出的有 1 处")));

    // 站主点头的只提醒
    let changes = sub.join("rounds").join(&round).join("changes.json");
    fs::write(&changes, json!({"changes": [{"file": ONE, "line": line(FIRST, "调度员"), "owner": true}, {"file": ONE, "line": 3, "methods": ["句式"]}]}).to_string()).unwrap();
    let checked = check(&studio, SUB);
    assert!(wrong(&checked).is_empty(), "{:?}", checked.findings);
    assert_eq!(of(&checked, "kept").len(), 1);
    assert!(checked.text().contains("另有站主要改的 1 处，只是提醒，不算错。"), "{}", checked.text());
    fs::write(&changes, "坏的").unwrap();
    let checked = check(&studio, SUB);
    assert_eq!(wrong(&checked).len(), 1);
    assert!(checked.notices.iter().any(|n| n.contains("changes.json 读不懂")), "{:?}", checked.notices);
    fs::remove_file(&changes).unwrap();
    fs::write(sub.join(ONE), FIRST).unwrap();

    // 标出的段随便改字；丢了引用照样要改
    edit(&sub.join(ONE), &[("平台用工把劳动过程拆成一个个订单，劳动者因此失去了对节奏的控制", "订单把劳动切成零碎的片段，做多快、什么时候停，劳动者自己说了不算")]);
    assert!(wrong(&check(&studio, SUB)).is_empty());
    edit(&sub.join(ONE), &[(" [@a]", "")]);
    assert_eq!(wrong(&check(&studio, SUB)), [("lost", 3)]);
    fs::write(sub.join(ONE), FIRST).unwrap();

    // 行尾空白、换行符不算；标题、表格、列表也是块
    fs::write(sub.join(TWO), SECOND.replace("工时。\n", "工时。  \n").replace('\n', "\r\n")).unwrap();
    assert!(wrong(&check(&studio, SUB)).is_empty(), "{:?}", check(&studio, SUB).findings);
    fs::write(sub.join(TWO), SECOND).unwrap();
    edit(&sub.join(TWO), &[("郊区站点", "郊外站点")]);
    assert_eq!(wrong(&check(&studio, SUB)), [("unmarked", line(SECOND, "郊区站点"))]);
    fs::write(sub.join(TWO), SECOND).unwrap();
    edit(&sub.join(TWO), &[("# 结果", "# 发现")]);
    let checked = check(&studio, SUB);
    assert!(wrong(&checked).contains(&("unmarked", 1)), "{:?}", checked.findings);
    fs::write(sub.join(TWO), SECOND).unwrap();

    // 整段没了、多了：对照基准说过的不重复
    edit(&sub.join(ONE), &[("站点的调度员在高峰期承担了大部分协调工作，这一点常被忽略。\n", "")]);
    assert_eq!(wrong(&check(&studio, SUB)).iter().map(|(kind, _)| *kind).collect::<Vec<_>>(), ["paragraph"]);
    fs::write(sub.join(ONE), format!("{FIRST}\n天气也会影响接单，雨天的取消次数明显变多。\n")).unwrap();
    assert_eq!(wrong(&check(&studio, SUB)).iter().map(|(kind, _)| *kind).collect::<Vec<_>>(), ["paragraph"]);
    fs::write(sub.join(ONE), FIRST).unwrap();
    assert!(wrong(&check(&studio, SUB)).is_empty());
    assert_eq!(tree(&studio.root.join("Reports").join(NAME)), last, "终稿不动");
}

/// 第一层改过再送检，拿到报告后又变回终稿的样子：对照基准看不出，要照送检版说
#[test]
fn going_back_to_the_final_is_still_a_change() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-back");
    let extra = "\n天气也会影响接单，雨天的取消次数明显变多。\n";
    edit(&sub.join(ONE), &[("常被忽略", "容易被忽略")]);
    fs::write(sub.join(TWO), format!("{SECOND}{extra}")).unwrap();
    sort(&studio).unwrap();
    let round = start(&tmp, &studio, ask("cnki")).unwrap().name;
    mark(&sub, &round, &[(ONE, "平台用工把")]);
    let checked = check(&studio, SUB);
    assert!(of(&checked, "unmarked").is_empty(), "{:?}", checked.findings);
    fs::write(sub.join(ONE), FIRST).unwrap();
    fs::write(sub.join(TWO), SECOND).unwrap();
    let checked = check(&studio, SUB);
    let found = of(&checked, "unmarked");
    assert_eq!(found.iter().map(|f| f.file.as_str()).collect::<Vec<_>>(), [ONE, TWO], "{:?}", checked.findings);
    assert_eq!(found[0].line, line(FIRST, "调度员"));
    assert!(found[1].message.contains("没了"), "{}", found[1].message);
}

#[test]
fn numbers_from_elsewhere_in_the_final_are_only_mentioned() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-borrowed");
    let round = start(&tmp, &studio, ask("cnki")).unwrap().name;
    mark(&sub, &round, &[(ONE, "三个城市")]);
    let with = |more: &str| {
        fs::write(sub.join(ONE), FIRST.replace("日常安排。", &format!("日常安排{more}。"))).unwrap();
        check(&studio, SUB)
    };
    let at = line(FIRST, "三个城市");
    // 另一章的正文、表格里有的，占位符
    for more in ["，样本共有 1,240 名骑手", "，甲城有 620 人", "，失业率为 {{m:jobs.rate}}", "，41.7% 的人经常等单", "，见表 2-1", "，见表2–1 和图 3.4", "（图 3.4）", "，详见第 4 章"] {
        let checked = with(more);
        assert!(wrong(&checked).is_empty(), "{more} {:?}", checked.findings);
        let found = of(&checked, "borrowed");
        assert_eq!((found.len(), found[0].line), (1, at), "{more}");
        assert!(checked.text().contains("另有终稿别处有的 1 处，只是提醒，不算错。"), "{}", checked.text());
    }
    // 终稿没有的、单位不一样的
    for more in ["，样本共有 1,250 名骑手", "，等待 9.5 分钟", "，约 41.8% 的人", "，见表 2-2", "（图 3.5）", "，见图 2-1", "（图 4.3、4.4）", "，详见第 2 章"] {
        let checked = with(more);
        assert_eq!(wrong(&checked), [("extra", at)], "{more} {:?}", checked.findings);
        assert!(of(&checked, "borrowed").is_empty(), "{more}");
    }
    // 一样有、一样没有：各说各的
    let checked = with("，样本共有 1,240 名骑手，回访了 77 人");
    assert_eq!((wrong(&checked), of(&checked, "borrowed").len()), (vec![("extra", at)], 1), "{:?}", checked.findings);

    // 换掉了原来的数：原来的照样是少了
    fs::write(sub.join(ONE), FIRST).unwrap();
    mark(&sub, &round, &[(ONE, "三个城市"), (TWO, "1,240 名")]);
    edit(&sub.join(TWO), &[("1,240 名骑手", "380 名骑手")]);
    let checked = check(&studio, SUB);
    assert_eq!((wrong(&checked), of(&checked, "borrowed").len()), (vec![("lost", 3)], 1), "{:?}", checked.findings);
    fs::write(sub.join(TWO), SECOND).unwrap();

    // 没标出的段里多出来：照旧是错
    edit(&sub.join(ONE), &[("常被忽略", "被 1,240 名骑手忽略")]);
    let found: Vec<_> = wrong(&check(&studio, SUB)).into_iter().map(|(kind, _)| kind).collect();
    assert_eq!(found, ["extra", "unmarked"]);

    // 下一轮：上一轮放进来的还在，那段这次没标出，仍只提醒
    with("，样本共有 1,240 名骑手");
    sort(&studio).unwrap();
    let next = start(&tmp, &studio, Ask { date: Some("2026-05-20"), ..ask("cnki") }).unwrap().name;
    let checked = check(&studio, SUB);
    assert!(wrong(&checked).is_empty() && of(&checked, "borrowed").len() == 1, "没有清单时也认 {:?}", checked.findings);
    mark(&sub, &next, &[(ONE, "平台用工把")]);
    let checked = check(&studio, SUB);
    assert!(wrong(&checked).is_empty() && of(&checked, "borrowed").len() == 1, "{:?}", checked.findings);
}

#[test]
fn reports_on_the_same_version_count_together() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-union");
    let one = start(&tmp, &studio, ask("cnki")).unwrap().name;
    let two = start(&tmp, &studio, ask("fanyu")).unwrap().name;
    mark(&sub, &one, &[(ONE, "平台用工把"), (ONE, "三个城市")]);
    edit(&sub.join(ONE), &[("三个城市", "三座城市"), ("较少注意到", "很少注意到")]);
    let checked = check(&studio, SUB);
    assert_eq!(wrong(&checked), [("unmarked", line(FIRST, "较少注意到"))]);
    assert!(checked.notices.iter().any(|n| n.contains(&two) && n.contains("还没有标出的清单")), "{:?}", checked.notices);
    // 两家标了同一段只算一段
    mark(&sub, &two, &[(ONE, "较少注意到"), (ONE, "三个城市")]);
    let checked = check(&studio, SUB);
    assert!(wrong(&checked).is_empty(), "{:?}", checked.findings);
    let rounds = checked.rounds.unwrap();
    assert_eq!((rounds.reports.len(), rounds.marked), (2, 3));
}

#[test]
fn lists_that_do_not_fit_are_not_used() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-bad-lists");
    let round = start(&tmp, &studio, ask("cnki")).unwrap().name;
    let folder = sub.join("rounds").join(&round);
    edit(&sub.join(ONE), &[("常被忽略", "容易被忽略")]);
    let skipped = |why: &str| {
        let checked = check(&studio, SUB);
        assert!(checked.rounds.is_none() && of(&checked, "unmarked").is_empty(), "{why}");
        assert!(checked.notices.iter().any(|n| n.contains(why)), "{why} {:?}", checked.notices);
    };
    fs::write(folder.join("marked.json"), "{").unwrap();
    skipped("坏了");
    mark(&sub, &round, &[(ONE, "平台用工把")]);
    let good = fs::read_to_string(folder.join("marked.json")).unwrap();
    let sha = base::sha(&folder.join("sent").join(ONE)).unwrap();
    // 少一章、多一章、别的轮次、别的平台、跨了几块、字段不齐
    let with = |change: &dyn Fn(&mut Value)| {
        let mut list: Value = serde_json::from_str(&good).unwrap();
        change(&mut list);
        fs::write(folder.join("marked.json"), list.to_string()).unwrap();
    };
    with(&|list| { list["chapters"].as_object_mut().unwrap().remove(TWO); });
    skipped("对不上");
    with(&|list| list["chapters"]["03.md"] = json!("0"));
    skipped("对不上");
    with(&|list| list["round"] = json!("2026-05-13-cnki-9"));
    skipped("别的轮次");
    with(&|list| list["platform"] = json!("fanyu"));
    skipped("别的轮次");
    with(&|list| list["marks"][0]["end_line"] = json!(5));
    skipped("第 3–5 行不是正好一段");
    with(&|list| list["marks"][0] = json!({"file": TWO, "line": 5, "end_line": 7}));
    skipped("对不上");
    // 只和最后一块有一段相交：超出了行数、起止不是块的边界
    let last = FIRST.lines().count();
    with(&|list| list["marks"][0] = json!({"file": ONE, "line": last, "end_line": 999}));
    skipped("对不上");
    with(&|list| list["marks"][0] = json!({"file": ONE, "line": last - 1, "end_line": last}));
    skipped("对不上");
    with(&|list| { list.as_object_mut().unwrap().remove("round"); });
    skipped("坏了");
    fs::write(folder.join("marked.json"), good.replace(&sha, &"0".repeat(64))).unwrap();
    skipped("对不上");
    fs::write(folder.join("marked.json"), good.replace("\"end_line\":3", "\"end_line\":300")).unwrap();
    skipped("对不上");
    fs::write(folder.join("marked.json"), &good).unwrap();
    assert_eq!(of(&check(&studio, SUB), "unmarked").len(), 1);
    // 送检版被改过、`round.json` 坏了：这一轮不用
    edit(&folder.join("sent").join(ONE), &[("访谈资料", "访谈记录")]);
    skipped("不在了或被改过");
    fs::write(folder.join("round.json"), "{}").unwrap();
    skipped("round.json 坏了");
}

#[test]
fn only_records_can_be_written_into_a_round() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-write");
    let folder = format!("Reports/{SUB}");
    let save = |folder: &str, file: &str, md: &str| write(&tmp, &studio, folder, file, md, rev_of(&studio, folder, file).as_deref(), "测试", "test-model", &notes::NEVER);
    let refused = |folder: &str, file: &str| match save(folder, file, "改").unwrap_err() {
        Rejected::Refused(why) => why,
        other => panic!("{file} {other:?}"),
    };
    assert!(refused(&folder, "rounds/2026-05-13-cnki-1/record.md").contains("pith_report_round"));
    let round = start(&tmp, &studio, ask("cnki")).unwrap().name;
    let file = format!("rounds/{round}/record.md");
    assert_eq!(save(&folder, &file, "# 第一轮\n").unwrap().0, format!("{folder}/{file}"));
    let (_, log) = save(&folder, &file, "# 第一轮\n\n总比 12%。\n").unwrap();
    assert!(fs::read_to_string(sub.join(&file)).unwrap().contains("12%"));
    assert!(log_undo(&tmp, &studio, &log.unwrap()).unwrap());
    assert_eq!(fs::read_to_string(sub.join(&file)).unwrap(), "# 第一轮\n");

    // 送检版不能改，大纲链到也不行
    let before = files(&sub.join("rounds"));
    let sent = format!("rounds/{round}/sent/{ONE}");
    edit(&sub.join("大纲.md"), &[(&format!("- [一]({ONE})"), &format!("- [一]({sent})"))]);
    for file in [sent.clone(), sent.replacen("rounds", "Rounds", 1), format!("rounds/{round}/sent/新.md"), format!("rounds/{round}/deep/x.md"), "rounds/没有/record.md".into(), "rounds/record.md".into()] {
        refused(&folder, &file);
    }
    refused(&folder, &format!("rounds/{round}/marked.json"));
    assert_eq!(files(&sub.join("rounds")), before);
    assert_eq!(fs::read_to_string(sub.join(&sent)).unwrap(), FIRST);
    // 不是提交稿的照旧
    put(&studio.root.join("Reports").join(NAME).join("rounds/a/round.json"), "{}");
    assert!(refused(&format!("Reports/{NAME}"), "rounds/a/record.md").contains("大纲"));
}

/// 换掉 Word 里的几个字，像站主手改过
fn retouch(word: &Path, from: &str, to: &str) {
    let mut pkg = engine_word::package::Package::read(&fs::read(word).unwrap()).unwrap();
    let xml = pkg.get_str("word/document.xml").unwrap();
    assert!(xml.contains(from), "{from}");
    pkg.set("word/document.xml", xml.replace(from, to).into_bytes());
    fs::write(word, pkg.write().unwrap()).unwrap();
}

fn info(sub: &Path, round: &str) -> Value {
    serde_json::from_slice(&fs::read(sub.join("rounds").join(round).join("round.json")).unwrap()).unwrap()
}

/// `.pith/sent` 换成指到外面的链接：外面那份 `v<N>/` 不能删
#[cfg(unix)]
#[test]
fn kept_texts_behind_a_link_are_not_ours_to_delete() {
    let (tmp, studio, sub) = sent("round-linked-texts");
    let outside = tmp.join("outside");
    let swap = |version: &str| {
        let _ = fs::remove_dir_all(sub.join(".pith/sent"));
        put(&outside.join(version).join("稿.md"), "外面的");
        std::os::unix::fs::symlink(&outside, sub.join(".pith/sent")).unwrap();
    };
    // 排版留不下原文，退回去
    swap("v2");
    let before = files(&sub);
    assert!(matches!(sort(&studio), Err(Rejected::Failed(_))));
    assert_eq!(files(&sub), before);
    assert_eq!(fs::read_to_string(outside.join("v2/稿.md")).unwrap(), "外面的");
    if !crate::project::undo::git_for_tests() {
        return;
    }
    // 撤销一版
    fs::remove_file(sub.join(".pith/sent")).unwrap();
    let word = sort(&studio).unwrap();
    let log = log_typeset(&studio, &word, "测试", "").unwrap();
    assert!(word.path.ends_with("-v2.docx"));
    swap("v2");
    assert!(log_undo(&tmp, &studio, &log).unwrap());
    assert_eq!(fs::read_to_string(outside.join("v2/稿.md")).unwrap(), "外面的");
}

/// 整个 `rounds/` 换成指到外面的链接：撤不了，外面的不动
#[cfg(unix)]
#[test]
fn a_round_behind_a_link_is_not_taken_back() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-linked-undo");
    let out = start(&tmp, &studio, ask("cnki")).unwrap();
    let outside = tmp.join("outside");
    fs::rename(sub.join("rounds"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, sub.join("rounds")).unwrap();
    let before = files(&outside);
    assert!(log_undo(&tmp, &studio, &out.log_id).is_err());
    assert_eq!(files(&outside), before);
}

#[test]
fn chapters_keep_the_order_of_the_outline() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-order");
    // 空的章没有段落范围，夹在中间
    let blank = "空.md";
    put(&sub.join(blank), "");
    edit(&sub.join("大纲.md"), &[(&format!("- [一]({ONE})\n- [二]({TWO})"), &format!("- [二]({TWO})\n- [空]({blank})\n- [一]({ONE})"))]);
    sort(&studio).unwrap();
    let order = |round: &str| info(&sub, round)["chapters"].as_array().unwrap().iter().map(|c| c["file"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let one = start(&tmp, &studio, ask("cnki")).unwrap();
    assert_eq!(order(&one.name), [TWO, blank, ONE]);

    // 早先的记录没有 `order`：大纲没动过，照大纲
    let path = sub.join(".pith/record.json");
    let mut record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for entry in record["versions"].as_array_mut().unwrap() {
        entry.as_object_mut().unwrap().remove("order").unwrap();
    }
    fs::write(&path, record.to_string()).unwrap();
    let two = start(&tmp, &studio, ask("fanyu")).unwrap();
    assert_eq!(order(&two.name), [TWO, blank, ONE]);
    assert!(two.notices.is_empty() && info(&sub, &two.name).get("unordered").is_none(), "{:?}", two.notices);

    // 又调回终稿的先后：照送检版说
    mark(&sub, &two.name, &[(ONE, "平台用工把")]);
    edit(&sub.join("大纲.md"), &[(&format!("- [二]({TWO})\n- [空]({blank})\n- [一]({ONE})"), &format!("- [一]({ONE})\n- [空]({blank})\n- [二]({TWO})"))]);
    let checked = check(&studio, SUB);
    assert_eq!(of(&checked, "unmarked").iter().map(|f| f.file.as_str()).collect::<Vec<_>>(), ["大纲.md"], "{:?}", checked.findings);

    // 大纲变过以后才开的：认不出那时的先后，不查调序
    let three = start(&tmp, &studio, ask("other")).unwrap();
    assert!(three.notices.iter().any(|n| n.contains("先后")), "{:?}", three.notices);
    assert_eq!(info(&sub, &three.name)["unordered"], true);
    mark(&sub, &three.name, &[(ONE, "平台用工把")]);
    let checked = check(&studio, SUB);
    assert!(checked.rounds.is_some() && of(&checked, "unmarked").is_empty(), "{:?}", checked.findings);
}

/// 早一版的报告后到：标出的段在新送检版里一字没变的还能改，变了的不算，也不要求改回旧样子
#[test]
fn a_late_report_counts_where_nothing_changed() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-late");
    let late = start(&tmp, &studio, ask("fanyu")).unwrap().name;
    let old = start(&tmp, &studio, ask("cnki")).unwrap().name;
    mark(&sub, &old, &[(ONE, "调度员")]);
    // 照知网改了一段，又在前面加了一段，再送知网
    edit(&sub.join(ONE), &[("已有研究多从收入出发", "以往的研究多从收入出发"), ("# 绪论\n", "# 绪论\n\n先说几句题外的话。\n")]);
    sort(&studio).unwrap();
    let new = start(&tmp, &studio, Ask { date: Some("2026-05-20"), ..ask("cnki") }).unwrap().name;
    mark(&sub, &new, &[(ONE, "平台用工把")]);
    mark(&sub, &late, &[(ONE, "三个城市"), (ONE, "较少注意到"), (TWO, "41.7%")]);

    let checked = check(&studio, SUB);
    assert!(of(&checked, "unmarked").is_empty(), "后来改的不用改回去 {:?}", checked.findings);
    let rounds = checked.rounds.as_ref().unwrap();
    assert_eq!((rounds.path.clone(), rounds.version, rounds.marked), (format!("rounds/{new}"), 2, 3));
    let used: Vec<_> = rounds.reports.iter().map(|used| (used.platform.as_str(), used.version, used.marked, used.stale)).collect();
    assert_eq!(used, [("cnki", 2, 1, 0), ("fanyu", 1, 2, 1)]);
    assert!(checked.notices.iter().any(|n| n.contains(&late) && n.contains("3 段里有 1 段")), "{:?}", checked.notices);

    // 映射过来的能改；改过的那段、上一轮知网标出的那段都不再算
    let now = fs::read_to_string(sub.join(ONE)).unwrap();
    edit(&sub.join(ONE), &[("三个城市", "三座城市"), ("以往的研究", "过去的研究"), ("常被忽略", "容易被忽略")]);
    edit(&sub.join(TWO), &[("经常在商圈里等单", "常常在商圈里等单")]);
    let found: Vec<_> = of(&check(&studio, SUB), "unmarked").iter().map(|f| (f.file.clone(), f.line)).collect();
    assert_eq!(found, [(ONE.to_string(), line(&now, "以往的研究")), (ONE.to_string(), line(&now, "调度员"))]);

    // 迟到那一轮里站主要改的段也跟过来
    let owned = json!({"changes": [{"file": ONE, "line": line(FIRST, "调度员"), "owner": true}]});
    fs::write(sub.join("rounds").join(&late).join("changes.json"), owned.to_string()).unwrap();
    let checked = check(&studio, SUB);
    assert_eq!((of(&checked, "unmarked").len(), of(&checked, "kept").len()), (1, 1), "{:?}", checked.findings);
}

/// 字没变、填的数变了也是变了；同一版但数不一样的两轮不能直接合
#[test]
fn a_new_number_makes_the_paragraph_a_new_one() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-late-number");
    let late = start(&tmp, &studio, ask("fanyu")).unwrap().name;
    mark(&sub, &late, &[(TWO, "失业率为"), (TWO, "41.7%")]);
    let metrics = studio.root.join("Projects/study/outputs/metrics.json");
    let fresh = METRICS.replace("0.0534", "0.0544");
    assert_ne!(fresh, METRICS);
    fs::write(&metrics, fresh).unwrap();
    sort(&studio).unwrap();
    let new = start(&tmp, &studio, ask("cnki")).unwrap().name;
    assert_ne!(info(&sub, &late)["filled"], info(&sub, &new)["filled"]);
    assert_eq!(info(&sub, &late)["chapters"], info(&sub, &new)["chapters"]);
    mark(&sub, &new, &[]);
    let rounds = check(&studio, SUB).rounds.unwrap();
    assert_eq!(rounds.reports.iter().map(|used| (used.platform.as_str(), used.marked, used.stale)).collect::<Vec<_>>(), [("cnki", 0, 0), ("fanyu", 1, 1)]);
}

/// 一样的段有几处：看同章、前后；分不清的不算
#[test]
fn repeated_paragraphs_are_told_apart_by_their_neighbours() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-twins");
    let twin = "数据来源见附录。";
    let first = format!("# 绪论\n\n甲的一段，讲的是等待。\n\n{twin}\n\n乙的一段，讲的是站点。\n\n{twin}\n");
    fs::write(sub.join(ONE), &first).unwrap();
    sort(&studio).unwrap();
    let late = start(&tmp, &studio, ask("fanyu")).unwrap().name;
    mark(&sub, &late, &[(ONE, twin)]);
    let used = |checked: &Checked| checked.rounds.as_ref().unwrap().reports.iter().find(|used| used.platform == "fanyu").map(|used| (used.marked, used.stale)).unwrap();
    // 只在末尾加一段：第一处的前后都没变
    fs::write(sub.join(ONE), format!("{first}\n末尾新加的一段。\n")).unwrap();
    sort(&studio).unwrap();
    let new = start(&tmp, &studio, ask("cnki")).unwrap().name;
    mark(&sub, &new, &[]);
    assert_eq!(used(&check(&studio, SUB)), (1, 0));
    edit(&sub.join(ONE), &[(&format!("等待。\n\n{twin}"), "等待。\n\n数据从哪来见附录。")]);
    assert!(of(&check(&studio, SUB), "unmarked").is_empty());
    // 前后都换了：分不清
    fs::write(sub.join(ONE), format!("# 绪论\n\n丙的一段。\n\n{twin}\n\n丁的一段。\n\n{twin}\n\n戊的一段。\n")).unwrap();
    sort(&studio).unwrap();
    let new = start(&tmp, &studio, Ask { date: Some("2026-05-20"), ..ask("cnki") }).unwrap().name;
    mark(&sub, &new, &[]);
    assert_eq!(used(&check(&studio, SUB)), (0, 1));
}

/// 坏的一轮看编号：比最近的好轮新就不查，更早的不碍事
#[test]
fn a_broken_round_matters_only_when_it_is_the_latest() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-broken");
    // 第 2 轮的检测日期比第 1 轮早：先后看编号
    let one = start(&tmp, &studio, Ask { date: Some("2026-05-20"), ..ask("cnki") }).unwrap().name;
    let two = start(&tmp, &studio, ask("cnki")).unwrap().name;
    assert!(two < one && two.ends_with("-2"));
    for round in [&one, &two] {
        mark(&sub, round, &[(ONE, "平台用工把")]);
    }
    edit(&sub.join(ONE), &[("常被忽略", "容易被忽略")]);
    let found = || {
        let checked = check(&studio, SUB);
        (checked.rounds.as_ref().map(|rounds| rounds.path.clone()), of(&checked, "unmarked").len(), checked.notices.join("\n"))
    };
    let file = |round: &str| sub.join("rounds").join(round).join("round.json");
    let good = |round: &str| fs::read(file(round)).unwrap();
    let (first, second) = (good(&one), good(&two));

    fs::write(file(&one), "{}").unwrap();
    let (path, wrong, notices) = found();
    assert_eq!((path, wrong), (Some(format!("rounds/{two}")), 1));
    assert!(!notices.contains(&one), "{notices}");
    fs::write(file(&one), &first).unwrap();

    fs::write(file(&two), "{}").unwrap();
    let (path, wrong, notices) = found();
    assert_eq!((path, wrong), (None, 0));
    assert!(notices.contains(&two) && notices.contains("没查只改标出的段"), "{notices}");
    // 只剩 `sent/` 的也算坏的
    fs::remove_file(file(&two)).unwrap();
    let (path, _, notices) = found();
    assert!(path.is_none() && notices.contains(&two), "{notices}");
    fs::write(file(&two), &second).unwrap();
    assert_eq!(found().0, Some(format!("rounds/{two}")));
}

#[test]
fn tables_are_checked_row_by_row() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-rows");
    let words = SECOND.replace("| 甲 | 620 |", "| 甲城的骑手站点 | 620 |").replace("| 乙 | 380 |", "| 乙城的骑手站点 | 380 |");
    // 终稿一起改，只看标没标出
    fs::remove_dir_all(&sub).unwrap();
    put(&studio.root.join("Reports").join(NAME).join(TWO), &words);
    go(&tmp, &studio, NAME).unwrap();
    sort(&studio).unwrap();
    let round = start(&tmp, &studio, ask("cnki")).unwrap().name;
    mark(&sub, &round, &[(TWO, "甲城")]);
    let after = |from: &str, to: &str| {
        fs::write(sub.join(TWO), &words).unwrap();
        edit(&sub.join(TWO), &[(from, to)]);
        let checked = check(&studio, SUB);
        of(&checked, "unmarked").iter().map(|f| f.line).collect::<Vec<_>>()
    };
    assert!(after("甲城的骑手", "甲城的配送员").is_empty());
    assert_eq!(after("乙城的骑手", "乙城的配送员"), [line(&words, "乙城")]);
    assert_eq!(after("| 城市 |", "| 所在城市 |"), [line(&words, "| 城市")]);
    // 站主要改的也是一行一行认
    let owned = json!({"changes": [{"file": TWO, "line": line(&words, "乙城"), "owner": true}]});
    fs::write(sub.join("rounds").join(&round).join("changes.json"), owned.to_string()).unwrap();
    assert!(after("乙城的骑手", "乙城的配送员").is_empty());
    assert_eq!(after("| 城市 |", "| 所在城市 |"), [line(&words, "| 城市")]);
    // 多出来的数：标出的那一行里只提醒，没标出的照旧
    fs::write(sub.join(TWO), &words).unwrap();
    edit(&sub.join(TWO), &[("甲城的骑手站点", "甲城的骑手站点 1,240 名")]);
    let checked = check(&studio, SUB);
    assert_eq!((of(&checked, "extra").len(), of(&checked, "borrowed").len()), (0, 1), "{:?}", checked.findings);
    fs::write(sub.join(TWO), &words).unwrap();
    edit(&sub.join(TWO), &[("乙城的骑手站点", "乙城的骑手站点 1,240 名")]);
    let checked = check(&studio, SUB);
    assert_eq!((of(&checked, "extra").len(), of(&checked, "borrowed").len()), (1, 0), "{:?}", checked.findings);
}

/// 在 Word 里手改过再送检：读回、写进章节，存现在的
#[test]
fn a_hand_edited_word_is_kept_as_it_was_read_back() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-edited");
    let edited = |platform| Ask { edited: true, ..ask(platform) };
    assert!(refused(start(&tmp, &studio, edited("cnki"))).contains("不用填 edited"));
    let word = sub.join(format!("{SUB}-v1.docx"));
    retouch(&word, "访谈资料", "访谈记录");
    assert!(refused(start(&tmp, &studio, edited("cnki"))).contains("pith_report_readback"));
    readback::run(&studio, SUB, &Default::default(), &Cancel::new()).unwrap();
    assert!(refused(start(&tmp, &studio, edited("cnki"))).contains("还没写进 Markdown"));
    edit(&sub.join(ONE), &[("访谈资料", "访谈记录")]);
    // 数据在排版以后变过
    let metrics = studio.root.join("Projects/study/outputs/metrics.json");
    fs::write(&metrics, METRICS.replace("0.0534", "0.0544")).unwrap();
    let out = start(&tmp, &studio, edited("cnki")).unwrap();
    assert_eq!((out.version, out.chapters), (1, 2));
    assert!(out.notices.len() == 1 && out.notices[0].contains("5.3%") && out.notices[0].contains("5.4%"), "{:?}", out.notices);
    let info = info(&sub, &out.name);
    assert_eq!((&info["edited"], &info["filled"]["jobs.rate"]), (&json!(true), &json!("5.4%")));
    let kept = sub.join("rounds").join(&out.name).join("sent").join(ONE);
    assert!(fs::read_to_string(&kept).unwrap().contains("访谈记录"));
    assert_eq!(info["chapters"][0]["sha256"].as_str(), base::sha(&kept).as_deref());

    // 读回以后又改过：再读一次
    retouch(&word, "访谈记录", "访谈笔记");
    assert!(refused(start(&tmp, &studio, edited("fanyu"))).contains("pith_report_readback"));
    // 又排了一版：早先那版不收
    readback::run(&studio, SUB, &Default::default(), &Cancel::new()).unwrap();
    sort(&studio).unwrap();
    assert!(refused(start(&tmp, &studio, Ask { version: Some(1), ..edited("fanyu") })).contains("只收最新一版（v2）"));
}

/// 大纲本来就链到 `rounds/` 下的章照旧能写；真正的轮次里只收记录
#[test]
fn chapters_the_outline_links_under_rounds_can_be_written() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-own-chapters");
    let round = start(&tmp, &studio, ask("cnki")).unwrap().name;
    let own = ["rounds/01.md", "rounds/访谈/02.md", "rounds/访谈/深/03.md", "rounds/访谈/sent/04.md"];
    let links: String = own.iter().map(|file| format!("- [章]({file})\n")).collect();
    edit(&sub.join("大纲.md"), &[("- [文献]", &format!("{links}- [文献]"))]);
    let save = |file: &str| write(&tmp, &studio, &format!("Reports/{SUB}"), file, "# 章\n\n一段。\n", rev_of(&studio, &format!("Reports/{SUB}"), file).as_deref(), "测试", "test-model", &notes::NEVER);
    for file in own {
        put(&sub.join(file), "# 章\n");
        save(file).unwrap();
        assert!(fs::read_to_string(sub.join(file)).unwrap().contains("一段"), "{file}");
    }
    assert!(matches!(save("rounds/访谈/没链.md"), Err(Rejected::Refused(_))));
    // 缺了 `round.json` 的轮次，送检版照样不能改
    let kept = format!("rounds/{round}/sent/{ONE}");
    edit(&sub.join("大纲.md"), &[("- [文献]", &format!("- [章]({kept})\n- [文献]"))]);
    fs::remove_file(sub.join("rounds").join(&round).join("round.json")).unwrap();
    assert!(matches!(save(&kept), Err(Rejected::Refused(_))));
    assert_eq!(fs::read_to_string(sub.join(&kept)).unwrap(), FIRST);
}

/// 甲章那段改掉了，乙章同时换成一样的字：不把甲的标记给乙
#[test]
fn a_mark_never_moves_to_another_chapter() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-other-chapter");
    let (x, y, z) = ("等待的时间没有报酬，平台也不记录。", "没有单子的时候，骑手只能白白耗着。", "站点的分布和商圈并不重合。");
    let set = |one: &str, two: &str| {
        fs::write(sub.join(ONE), format!("# 甲\n\n{one}\n")).unwrap();
        fs::write(sub.join(TWO), format!("# 乙\n\n{two}\n")).unwrap();
        sort(&studio).unwrap();
    };
    set(x, z);
    let late = start(&tmp, &studio, ask("fanyu")).unwrap().name;
    mark(&sub, &late, &[(ONE, x)]);
    set(y, x);
    let new = start(&tmp, &studio, ask("cnki")).unwrap().name;
    mark(&sub, &new, &[]);
    let used = || check(&studio, SUB).rounds.unwrap().reports.into_iter().find(|used| used.platform == "fanyu").map(|used| (used.marked, used.stale)).unwrap();
    assert_eq!(used(), (0, 1));
    fs::write(sub.join(TWO), format!("# 乙\n\n{y}\n")).unwrap();
    assert_eq!(of(&check(&studio, SUB), "unmarked").len(), 1);

    // 甲章整个换了文件名：还认得
    let moved = "正文/甲.md";
    fs::write(sub.join(ONE), format!("# 甲\n\n{x}\n")).unwrap();
    fs::rename(sub.join(ONE), sub.join(moved)).unwrap();
    edit(&sub.join("大纲.md"), &[(ONE, moved)]);
    fs::write(sub.join(TWO), format!("# 乙\n\n{z}\n")).unwrap();
    sort(&studio).unwrap();
    let new = start(&tmp, &studio, Ask { date: Some("2026-05-20"), ..ask("cnki") }).unwrap().name;
    mark(&sub, &new, &[]);
    assert_eq!(used(), (1, 0));
}

/// 段数没变就按位置对：标出的段和相邻没标出的段一起重写，各算各的
#[test]
fn chapters_with_the_same_shape_are_matched_by_position() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-position");
    let round = start(&tmp, &studio, ask("cnki")).unwrap().name;
    mark(&sub, &round, &[(ONE, "三个城市")]);
    // 标出的第二段改得认不出，没标出的第三段换成它原来的字
    let two = "本文使用三个城市的访谈资料，讨论平台规则怎样改变骑手的日常安排。";
    let three = "已有研究多从收入出发，较少注意到等待时间的分配问题 [@b]。";
    fs::write(sub.join(ONE), FIRST.replace(three, "\u{0}").replace(two, "谁来决定一天怎么过，要看系统怎么派活。").replace('\u{0}', two)).unwrap();
    let found: Vec<_> = of(&check(&studio, SUB), "unmarked").iter().map(|f| f.line).collect();
    assert_eq!(found, [line(FIRST, "已有研究")]);
}

/// 名字被占了就往后数，不顺着链接写到外面
#[cfg(unix)]
/// 脚注按标签认：两条定义互换了标签，正文引到的就是另一条
#[test]
fn footnotes_that_trade_labels_are_noticed() {
    let (tmp, studio, dir) = fixture("round-notes");
    let md = "甲组[^a]。乙组[^b]。\n\n[^a]: 治疗有效。\n\n[^b]: 治疗无效。\n";
    put(&dir.join(ONE), md);
    go(&tmp, &studio, NAME).unwrap();
    sort(&studio).unwrap();
    let sub = studio.root.join("Reports").join(SUB);
    let round = start(&tmp, &studio, ask("cnki")).unwrap();
    mark(&sub, &round.name, &[]);
    put(&sub.join(ONE), "甲组[^a]。乙组[^b]。\n\n[^b]: 治疗有效。\n\n[^a]: 治疗无效。\n");
    assert_eq!(wrong(&check(&studio, SUB)), [("unmarked", 3), ("unmarked", 5)]);
    // 只换先后、标签跟着走的不算
    put(&sub.join(ONE), "甲组[^a]。乙组[^b]。\n\n[^b]: 治疗无效。\n\n[^a]: 治疗有效。\n");
    assert_eq!(wrong(&check(&studio, SUB)), []);
}

/// 包住整段的删除线、加粗也是改了
#[test]
fn marks_around_a_whole_paragraph_are_changes() {
    let (tmp, studio, sub) = sent("round-strike");
    let round = start(&tmp, &studio, ask("cnki")).unwrap();
    mark(&sub, &round.name, &[]);
    let text = fs::read_to_string(sub.join(ONE)).unwrap();
    for around in ["~~", "**", "*"] {
        edit(&sub.join(ONE), &[("本文使用", &format!("{around}本文使用")), ("日常安排。", &format!("日常安排。{around}"))]);
        assert_eq!(wrong(&check(&studio, SUB)), [("unmarked", line(&text, "本文使用"))], "{around}");
        put(&sub.join(ONE), &text);
    }
    assert_eq!(wrong(&check(&studio, SUB)), []);
}

#[test]
fn a_taken_name_is_never_written_through() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-taken");
    let outside = tmp.join("outside");
    fs::create_dir_all(outside.join("空")).unwrap();
    fs::create_dir(sub.join("rounds")).unwrap();
    let name = |n: usize| sub.join(format!("rounds/2026-05-13-cnki-{n}"));
    std::os::unix::fs::symlink(&outside, name(1)).unwrap();
    std::os::unix::fs::symlink(tmp.join("没有"), name(2)).unwrap();
    fs::write(name(3), "占着").unwrap();
    let out = start(&tmp, &studio, ask("cnki")).unwrap();
    assert_eq!(out.name, "2026-05-13-cnki-4");
    assert!(files(&outside).is_empty());
    assert!(!tmp.join("没有").exists());
    assert!(log_undo(&tmp, &studio, &out.log_id).unwrap());
    assert!(outside.join("空").is_dir() && name(1).symlink_metadata().is_ok() && fs::read_to_string(name(3)).unwrap() == "占着");
}

/// 自己排的那一版留底丢了：开轮存的还是它自己的章节，不借旧版的；读不回，说清楚，记录不动
#[test]
fn a_version_without_its_pristine_keeps_its_own_chapters() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-lost-pristine");
    edit(&sub.join(ONE), &[("访谈资料", "访谈记录")]);
    sort(&studio).unwrap();
    fs::remove_file(sub.join(format!(".pith/pristine/{SUB}-v2.docx"))).unwrap();
    let out = start(&tmp, &studio, ask("cnki")).unwrap();
    assert!(out.version == 2 && out.notices.is_empty(), "{:?}", out.notices);
    assert!(fs::read_to_string(studio.root.join(&out.path).join("sent").join(ONE)).unwrap().contains("访谈记录"));

    let record = sub.join(".pith/record.json");
    let before = fs::read(&record).unwrap();
    let read = readback::run(&studio, SUB, &Default::default(), &Cancel::new());
    assert!(matches!(&read, Err(Rejected::Refused(why)) if why.contains("v2 的留底不在了")), "{:?}", read.map(|out| out.text));
    assert_eq!(fs::read(&record).unwrap(), before);

    // Word 又改过：存的照旧是自己的，不叫人去读回；填 edited 也读不回
    let word = sub.join(format!("{SUB}-v2.docx"));
    let clean = fs::read(&word).unwrap();
    retouch(&word, "访谈记录", "访谈笔记");
    let out = start(&tmp, &studio, ask("fanyu")).unwrap();
    assert!(out.notices.len() == 1 && out.notices[0].contains("留底也不在了") && !out.notices[0].contains("pith_report_readback"), "{:?}", out.notices);
    assert!(refused(start(&tmp, &studio, Ask { edited: true, ..ask("fanyu") })).contains("留底也不在了"));
    assert!(matches!(sort(&studio), Err(Rejected::Edited(2))));
    // 没改过的照常往下排
    fs::write(&word, clean).unwrap();
    assert_eq!(sort(&studio).unwrap().version, 3);

    // 登记过的另存稿，借的那份留底丢了：存的还是原稿那一版的章节
    let copy = sub.join(format!("{SUB}-v4.docx"));
    fs::copy(sub.join(format!("{SUB}-v3.docx")), &copy).unwrap();
    retouch(&copy, "访谈记录", "访谈笔记");
    readback::run(&studio, SUB, &Default::default(), &Cancel::new()).unwrap();
    fs::remove_file(sub.join(format!(".pith/pristine/{SUB}-v3.docx"))).unwrap();
    edit(&sub.join(ONE), &[("访谈记录", "访谈材料")]);
    let out = start(&tmp, &studio, ask("vip")).unwrap();
    assert!(out.version == 4 && out.notices[0].contains("存的是 v3 排版时的章节"), "{:?}", out.notices);
    assert!(fs::read_to_string(studio.root.join(&out.path).join("sent").join(ONE)).unwrap().contains("访谈记录"));
}

/// 留底丢了的那一版和前一版内容一样：撤前一版时，不把它记成从前一版另存的
#[test]
fn undoing_a_version_never_claims_a_later_one_as_its_copy() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-undo-same");
    let v2 = sort(&studio).unwrap();
    let log = log_typeset(&studio, &v2, "测试", "").unwrap();
    sort(&studio).unwrap();
    fs::remove_file(sub.join(format!(".pith/pristine/{SUB}-v3.docx"))).unwrap();
    assert!(log_undo(&tmp, &studio, &log).unwrap());
    let known = record::load(&sub).unwrap().unwrap();
    assert!(known.get(2).is_none() && known.get(3).unwrap().pristine_from.is_none());
    let out = start(&tmp, &studio, ask("cnki")).unwrap();
    assert!(out.version == 3 && out.notices.is_empty(), "{:?}", out.notices);
}

/// 只改了大纲、参考文献：站主在 Word 里改的还没写进章节，照样拦；章调了先后算写回了
#[test]
fn an_outline_edit_does_not_count_as_writing_back() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (tmp, studio, sub) = sent("round-outline-only");
    retouch(&sub.join(format!("{SUB}-v1.docx")), "访谈资料", "访谈记录");
    readback::run(&studio, SUB, &Default::default(), &Cancel::new()).unwrap();
    let edited = || start(&tmp, &studio, Ask { edited: true, ..ask("cnki") });
    edit(&sub.join("大纲.md"), &[("等待的劳动", "劳动")]);
    edit(&sub.join("参考文献.md"), &[("骑手收入", "骑手的收入")]);
    assert!(refused(edited()).contains("还没写进 Markdown"));
    assert!(!sub.join("rounds").exists());
    edit(&sub.join("大纲.md"), &[(&format!("- [一]({ONE})\n- [二]({TWO})"), &format!("- [二]({TWO})\n- [一]({ONE})"))]);
    assert_eq!(edited().unwrap().chapters, 2);
}

/// 排到一半盘上的章变了：提醒说的是排进 Word 的那一稿
#[test]
fn typeset_reminders_describe_the_draft_that_was_typeset() {
    let (_tmp, studio, sub) = sent("round-reminders-draft");
    edit(&sub.join(ONE), &[("控制 [@a]", "控制")]);
    let chapter = sub.join(ONE);
    super::tests_fork::BEFORE_PUBLISH.set(Some(Box::new(move || fs::write(chapter, FIRST).unwrap())));
    let out = sort(&studio).unwrap();
    assert!(out.reminders.iter().any(|r| r.contains("对照基准有 1 处要改")), "{:?}", out.reminders);
    // 反过来：排的是对得上的，不替后来的改动说话
    let chapter = sub.join(ONE);
    super::tests_fork::BEFORE_PUBLISH.set(Some(Box::new(move || edit(&chapter, &[("控制 [@a]", "控制")]))));
    let out = sort(&studio).unwrap();
    assert!(out.reminders.iter().all(|r| !r.contains("对照基准")), "{:?}", out.reminders);
}
