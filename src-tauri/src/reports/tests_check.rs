//! 引用体检、数字核了多少、验收指纹、Word 落没落后。只用合成的稿件、文献和临时目录。

use serde_json::json;

use super::data::DataScope;
use super::tests::{TEMPLATE, write_template};
use super::tests_bibtex::{NAME, add, setup, with_refs};
use super::tests_fork::tree;
use super::word_state::{self, WordState};
use super::*;
use crate::AppState;

const DATA: &str = "Projects/study/metrics.json";
const METRICS: &str = r#"{"schema": 1, "metrics": {
    "jobs.rate": {"value": 0.0534, "decimals": 2, "format": "percent", "label": "失业率"},
    "edu.p": {"value": 0.0234, "format": "p", "label": "教育年限的 p 值"},
    "half": {"value": 1.5}
}}"#;

fn put(path: &Path, text: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn cites(state: &AppState, offset: usize) -> cites::Cites {
    cites::run(state, &DataScope::studio_only(&state.studio()), NAME, offset).unwrap()
}

fn row<'a>(found: &'a cites::Cites, key: &str) -> &'a cites::Row {
    found.cites.iter().find(|row| row.key == key).unwrap_or_else(|| panic!("没有 {key}：{:?}", found.cites))
}

fn check(studio: &Studio) -> check::Checked {
    check::run(studio, &DataScope::studio_only(studio), NAME, 0).unwrap()
}

fn word(studio: &Studio) -> WordState {
    word_state::of(studio, &DataScope::studio_only(studio), NAME)
}

fn sort(studio: &Studio) -> Typeset {
    typeset(studio, NAME, TEMPLATE, &Cancel::new()).unwrap()
}

/// 有数据的一份报告；`head` 是大纲头里另加的几行
fn report(name: &str, head: &str, chapter: &str) -> (crate::db::tests::TempDir, Studio, PathBuf) {
    let (tmp, state, dir) = setup(name);
    let studio = state.studio();
    write_template(&studio, "test-skill", "yes");
    put(&studio.root.join(DATA), METRICS);
    put(&dir.join("大纲.md"), format!("---\n题目: 就业\n数据: {DATA}\n{head}---\n- [一](01.md)\n"));
    put(&dir.join("01.md"), chapter);
    (tmp, studio, dir)
}

#[test]
fn every_cited_key_falls_in_one_class() {
    let (_tmp, state, dir) = setup("check-cites");
    let trust = add(&state, "journalArticle", "张三", json!({"title": "流动人口的社会信任", "publicationTitle": "社会学研究", "date": "2019"}));
    let doi = add(&state, "journalArticle", "Lindqvist, Mara", json!({"title": "Civic attitudes in panels", "date": "2021", "DOI": "10.5555/rl.1"}));
    let twins = [(); 2].map(|_| add(&state, "book", "李四", json!({"title": "社会调查的抽样方法", "date": "2015"})));
    let other = add(&state, "book", "王五", json!({"title": "城市居民的时间利用", "date": "2016"}));
    let typo = add(&state, "journalArticle", "赵六", json!({"title": "农村家庭的教育支出结构研究", "date": "2018"}));
    put(&dir.join("大纲.md"), "- [一](01.md)\n- [二](02.md)\n");
    put(&dir.join("01.md"), "# 一\n\n说 [@trust; @nope]，又 [@nope, 3]。\n\n再 [@civic]、[@twins]、[@own]、[@empty]。\n");
    put(&dir.join("02.md"), "# 二\n\n[@nope] [@same-title] [@typo] [@journal]\n\n`[@code]` 不算，[@坏 键] 写错。\n");
    put(&dir.join("参考文献.md"), "\
        [@trust] 张三. 流动人口的社会信任[J]. 社会学研究, 2019.\n\n\
        [@civic] Brandt, O. (2020). Another paper entirely. https://doi.org/10.5555/rl.1\n\n\
        [@twins] 李四. 社会调查的抽样方法[M]. 2015.\n\n\
        [@own] 某市统计局. 没入库的年度公报[R]. 2022.\n\n\
        [@same-title] 孙七. 城市居民的时间利用[M]. 2016.\n\n\
        [@typo] 赵六. 农村家庭的教育支出结构探究[J]. 某刊, 2018.\n\n\
        [@journal] 周八. 谁的时间更紧[J]. 城市居民的时间利用, 2016.\n\n\
        [@trust] 又写一遍\n\n\
        [@unused] 没人引的一条\n\n\
        [@empty]\n");
    let before = tree(&state.studio().root);
    let found = cites(&state, 0);
    assert_eq!(tree(&state.studio().root), before, "只读");

    let hit = row(&found, "trust");
    assert_eq!((hit.class, hit.id, hit.by, hit.notes.is_empty()), ("library", Some(trust), Some("题名"), true));
    // DOI 是库里的，题名作者不是；几条都像；题名一样作者不是；差一个字
    let ids = |key: &str| row(&found, key).candidates.iter().map(|c| c.id).collect::<Vec<_>>();
    for (key, want, why) in [("civic", vec![doi], "DOI"), ("twins", twins.to_vec(), "分不出"), ("same-title", vec![other], "作者对不上"), ("typo", vec![typo], "题名不完全一样")] {
        assert_eq!((row(&found, key).class, ids(key)), ("uncertain", want), "{key}");
        assert!(row(&found, key).notes[0].contains(why), "{:?}", row(&found, key));
    }
    // 没有候选是正常的；刊名和库里的书同名不算像
    for key in ["own", "journal"] {
        let own = row(&found, key);
        assert!(own.class == "report" && own.notes.is_empty() && own.candidates.is_empty(), "{own:?}");
    }
    let missing = row(&found, "nope");
    let at = |file: &str, line| cites::Place { file: file.into(), line };
    assert_eq!((missing.class, &missing.places), ("missing", &vec![at("01.md", 3), at("02.md", 3)]));
    assert!(row(&found, "empty").class == "missing" && row(&found, "empty").notes[0].contains("只有键"));
    assert_eq!(row(&found, "unused").class, "unused");
    // 键重复、写错的不挡别的，各算一处
    let wrong: Vec<_> = found.cites.iter().filter(|row| row.class == "problem").flat_map(|row| &row.places).map(|p| p.file.as_str()).collect();
    assert_eq!(wrong, ["02.md", "参考文献.md"], "{:?}", found.cites);
    assert!(!found.cites.iter().any(|row| row.key == "code"));
    assert_eq!((found.cited, found.total), (9, 12));
    let count = |class| found.counts[class];
    assert_eq!([count("missing"), count("uncertain"), count("library"), count("report"), count("unused"), count("problem")], [2, 4, 1, 2, 1, 2]);
    let text = found.text();
    assert!(text.starts_with("正文引了 9 个键，2 个缺著录，要补。另有 2 处写法问题。"), "{text}");
    assert!(text.contains("只在本报告著录 2 个，这是正常的，不算缺引用") && text.contains("- [缺著录] nope：01.md:3、02.md:3"), "{text}");
    assert!(text.contains("还没排过 Word"), "{text}");
}

#[test]
fn a_report_without_references_or_citations_is_still_examined() {
    let (_tmp, state, dir) = setup("check-cites-bare");
    put(&dir.join("01.md"), "# 一\n\n[@a] 和 [@b]。\n");
    let found = cites(&state, 0);
    assert_eq!((found.cited, found.counts["missing"], found.counts["problem"]), (2, 2, 0), "{:?}", found.cites);
    put(&dir.join("01.md"), "# 一\n\n没有引用。\n");
    let found = cites(&state, 0);
    assert!((found.cited, found.total) == (0, 0) && found.text().starts_with("正文里没有引用。"));
    assert!(matches!(cites::run(&state, &DataScope::studio_only(&state.studio()), "没有", 0), Err(Rejected::Missing)));
}

#[test]
fn hundreds_of_keys_come_in_pages() {
    let (_tmp, state, dir) = setup("check-cites-pages");
    let keys: Vec<String> = (0..450).map(|n| format!("k{n:03}")).collect();
    put(&dir.join("01.md"), format!("# 一\n\n{}\n", keys.iter().map(|k| format!("[@{k}] ")).collect::<String>()));
    put(&dir.join("参考文献.md"), keys.iter().map(|k| format!("[@{k}] 某人. 第 {k} 篇没入库的文章[J]. 2020.\n\n")).collect::<String>());
    let (mut offset, mut seen, mut pages) = (0, Vec::new(), 0);
    loop {
        let found = cites(&state, offset);
        assert_eq!((found.total, found.counts["report"]), (450, 450));
        seen.extend(found.cites.iter().map(|row| row.key.clone()));
        pages += 1;
        let Some(next) = found.next_offset else {
            assert!(!found.truncated);
            break;
        };
        assert!(found.truncated && found.text().contains(&format!("offset 填 {next}")));
        offset = next;
    }
    assert_eq!((pages, seen), (3, keys));
    let mut half = cites(&state, 0);
    half.halve();
    assert_eq!((half.cites.len(), half.next_offset), (100, Some(100)));
}

/// 多找的那一遍像的只给体检看：`.bib` 照旧说没有
#[test]
fn looking_for_lookalikes_leaves_the_bib_alone() {
    let (_tmp, state, dir) = setup("check-cites-bib");
    add(&state, "book", "王五", json!({"title": "城市居民的时间利用", "date": "2016"}));
    let (written, _) = with_refs(&state, &dir, &[("sun", "孙七. 城市居民的时间利用[M]. 2016.")]);
    assert_eq!(written.unmatched[0].reason, "文献库里没有。");
    assert_eq!(row(&cites(&state, 0), "sun").class, "uncertain");
}

#[test]
fn unchecked_numbers_are_never_called_clean() {
    let (_tmp, studio, dir) = report("check-status", "", "# 一\n\n失业率为 {{m:jobs.rate}}，教育显著（教育年限的 p 值 < 0.05）。\n");
    let state = |found: &check::Checked| {
        let n = &found.numbers;
        (n.status, n.total, n.filled, n.compared, n.unchecked)
    };
    // 占位符填的、p 的界说得通的都算核过
    let found = check(&studio);
    assert_eq!(state(&found), ("clean", 2, 1, 1, 0), "{}", found.text());
    assert!(found.text().starts_with("数字核过，没发现问题。正文 2 个数："), "{}", found.text());

    // 大部分没核到：看得出来；年份、编号不算
    put(&dir.join("01.md"), "# 一\n\n失业率为 {{m:jobs.rate}}。访谈 37 人，走访 12 个村，另有 4.7 万元，见表 3，2019 年。\n");
    let found = check(&studio);
    assert_eq!(state(&found), ("clean", 4, 1, 0, 3), "{}", found.text());
    assert!(found.text().starts_with("核到的数字没发现问题，但没核全。") && found.text().contains("没核 3 个，不算通过"), "{}", found.text());
    let typeset = sort(&studio);
    assert_eq!((typeset.numbers.status, typeset.numbers.unchecked), ("clean", 3));
    assert!(typeset.numbers.text("").contains("不算通过"));

    put(&dir.join("01.md"), "# 一\n\n访谈 37 人。\n");
    assert_eq!(state(&check(&studio)), ("unchecked", 1, 0, 0, 1));
    put(&dir.join("01.md"), "# 一\n\n失业率为 5.43%。\n");
    let found = check(&studio);
    assert_eq!(state(&found), ("issues", 1, 0, 1, 0));
    assert!(found.text().starts_with("数字有 1 处要看：抄错 1。"), "{}", found.text());
    assert_eq!(sort(&studio).numbers.status, "issues");

    // 少读了一章：核到的没问题也不算核过
    put(&dir.join("01.md"), "# 一\n\n失业率为 {{m:jobs.rate}}。\n");
    let outline = fs::read_to_string(dir.join("大纲.md")).unwrap();
    put(&dir.join("大纲.md"), format!("{outline}- [二](没有.md)\n"));
    let found = check(&studio);
    assert_eq!(state(&found), ("unchecked", 1, 1, 0, 0));
    assert!(found.text().starts_with("数字没核：大纲或章节有问题，正文可能没读全。"), "{}", found.text());
    put(&dir.join("大纲.md"), outline);
    put(&dir.join("01.md"), "# 一\n\n失业率为 5.43%。\n");

    // 数据读不了、没绑数据：没核，有问题也先说没核
    fs::remove_file(studio.root.join(DATA)).unwrap();
    let found = check(&studio);
    assert_eq!((state(&found), found.sha256.is_none(), found.acceptance.is_none()), (("unchecked", 1, 0, 0, 1), true, true));
    assert!(found.text().starts_with("数字没核：「数据」指的文件用不了。") && found.text().contains("另有 1 处要看：数据文件 1"), "{}", found.text());
    put(&dir.join("大纲.md"), "- [一](01.md)\n");
    let found = check(&studio);
    assert_eq!(state(&found), ("unchecked", 1, 0, 0, 1));
    assert!(found.text().starts_with("数字没核：大纲.md 的头里没写「数据」，没有数据可对。") && !found.text().contains("没发现问题"), "{}", found.text());
    assert_eq!(sort(&studio).numbers.status, "unchecked");
}

/// 「比过」只算真能比出对错的，而且不会多过写了几个
#[test]
fn bounds_on_p_count_as_compared_only_when_they_could_be_wrong() {
    let (_tmp, studio, dir) = report("check-bounds", "", "# 一\n");
    for (said, want) in [
        ("教育年限的 p 值 < 0.05。", ("clean", 1, 1, 0)),
        ("教育年限的 p 值 < 0.01。", ("issues", 1, 1, 0)),
        // 漏了小数点，像年份：不算写了数，也不算比过
        ("教育年限的 p 值 < 2005。", ("clean", 0, 0, 0)),
        ("教育年限的 p 值 < 2005，访谈 37 人。", ("unchecked", 1, 0, 1)),
        // 说的是别人的、哪一年的、哪一组的：不拿来比，也不说比过
        ("教育年限的 p 值 < 0.05 [@a]。", ("unchecked", 1, 0, 1)),
        ("2019 年调查里，教育年限的 p 值 < 0.05。", ("unchecked", 1, 0, 1)),
        ("女性教育年限的 p 值 < 0.05。", ("unchecked", 1, 0, 1)),
        ("教育年限的影响显著（p < 0.05）。", ("unchecked", 1, 0, 1)),
    ] {
        put(&dir.join("01.md"), format!("# 一\n\n{said}\n"));
        let numbers = check(&studio).numbers;
        assert_eq!((numbers.status, numbers.total, numbers.compared, numbers.unchecked), want, "{said}");
    }
    let cover = layout::Covered { slots: 1, filled: 1, hand: numbers::Cover { written: 0, compared: 1 } };
    assert_eq!(check::Numbers::new(Ok(()), cover, false).unchecked, 0);
}

/// 有字没读进来的不说核过；和读章无关的写法问题不算
#[test]
fn text_that_was_dropped_keeps_numbers_unchecked() {
    let fine = "# 一\n\n失业率为 {{m:jobs.rate}}。\n";
    let (_tmp, studio, dir) = report("check-partial", "", fine);
    for lost in [
        "| 指标 | 值 |\n|---|---|\n| 失业率 | {{m:jobs.rate}} | 99.9% |",
        "前一句\n| 指标 | 值 |\n|---|\n| 失业率 | 高 |",
        "<table><tr><td>99.9%</td></tr></table>",
        "<div>\n{{m:half}}\n</div>",
        "<div>p < 0.05</div>",
    ] {
        put(&dir.join("01.md"), format!("{fine}\n{lost}\n"));
        let found = check(&studio);
        assert_eq!(found.numbers.status, "unchecked", "{lost}\n{}", found.text());
        assert!(found.text().contains("正文可能没读全") && found.notices.iter().any(|n| n.starts_with("01.md:")), "{}", found.text());
    }
    for whole in ["<!-- 2023 年再补 -->", "<br>", "<div title=\"p < 0.05\">显著</div>", "| 指标 | 值 |\n|---|---|\n| 失业率 | {{m:jobs.rate}} |"] {
        put(&dir.join("01.md"), format!("{fine}\n{whole}\n"));
        assert_eq!(check(&studio).numbers.status, "clean", "{whole}");
    }
    put(&dir.join("01.md"), fine);
    let outline = fs::read_to_string(dir.join("大纲.md")).unwrap();
    let refs = "- [参考文献](参考文献.md)\n";
    put(&dir.join("参考文献.md"), "");
    for (changed, want) in [
        (outline.replace("题目: 就业", "题目: 就业\n术语: 3"), "clean"),
        (format!("{outline}{refs}{refs}"), "clean"),
        (format!("{outline}- [又一](01.md)\n"), "clean"),
        (format!("{outline}- [二](02.md)\n"), "unchecked"),
        (format!("{outline}- [二](01.md#二)\n"), "unchecked"),
    ] {
        put(&dir.join("大纲.md"), &changed);
        let found = check(&studio);
        assert_eq!(found.numbers.status, want, "{changed}\n{}", found.text());
        assert!(!found.notices.is_empty());
    }
}

#[test]
fn accepted_data_that_changes_is_an_issue() {
    let sha = zotero_import::util::sha256_hex(METRICS.as_bytes());
    let (_tmp, studio, dir) = report("check-accepted", "", "# 一\n\n失业率为 {{m:jobs.rate}}。\n");
    let status = |found: &check::Checked| found.acceptance.as_ref().unwrap().status;
    let found = check(&studio);
    assert_eq!((status(&found), found.sha256.as_deref(), found.numbers.status), ("none", Some(sha.as_str()), "clean"));
    assert!(found.notices.iter().any(|n| n.contains("没有验收记录")));
    assert!(sort(&studio).reminders.is_empty(), "没写不算问题");

    let accept = |line: &str| put(&dir.join("大纲.md"), format!("---\n题目: 就业\n数据: {DATA}\n验收: {line}\n---\n- [一](01.md)\n"));
    for line in [sha.clone(), sha.to_uppercase(), format!("\"{sha}\"")] {
        accept(&line);
        let found = check(&studio);
        assert_eq!((status(&found), found.total), ("match", 0), "{line}");
    }
    assert!(!layout::outline_values(&dir.canonicalize().unwrap()).contains(&sha), "是配置，不是封面字段");

    // 只换了空白也是另一份
    put(&studio.root.join(DATA), format!("{METRICS}\n"));
    let found = check(&studio);
    assert_eq!((status(&found), found.numbers.status, found.counts["unaccepted"]), ("mismatch", "issues", 1));
    let finding = &found.findings[0];
    assert_eq!((finding.file.as_str(), finding.line, finding.expect.as_deref()), ("大纲.md", 4, found.sha256.as_deref()));
    assert_eq!(found.acceptance.as_ref().unwrap().expected.as_deref(), Some(sha.as_str()));
    let out = sort(&studio);
    assert!(out.numbers.status == "issues" && out.reminders[0].contains("在验收以后变过"), "{:?}", out.reminders);

    // 写法不对：说清楚，排版退回
    for bad in [&sha[..63], "通过", "20270101", "[a]"] {
        accept(bad);
        let found = check(&studio);
        assert_eq!((status(&found), found.findings[0].kind, found.findings[0].line), ("invalid", "data", 4), "{bad}");
        assert!(found.findings[0].message.contains("64 位十六进制"));
        assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Problems(p)) if p[0].message.contains("「验收」")), "{bad}");
    }
    accept("");
    assert_eq!(status(&check(&studio)), "none");
}

#[test]
fn the_word_says_whether_it_is_behind() {
    let (_tmp, studio, dir) = report("check-word", "", "# 一\n\n失业率为 {{m:jobs.rate}}。\n\n![图](images/a.png)\n");
    let png = |w| engine_word::samples::png_image(w, 20, None);
    put(&dir.join("images/a.png"), png(40));
    assert_eq!(word(&studio).state, "none");
    sort(&studio);
    let before = tree(&studio.root);
    let now = word(&studio);
    assert_eq!((now.state, now.version, now.file.as_deref()), ("current", Some(1), Some("Reports/信任研究/信任研究-v1.docx")));
    assert_eq!(tree(&studio.root), before, "只读");

    // 图、章、参考文献、大纲
    put(&dir.join("images/a.png"), png(50));
    assert_eq!((word(&studio).state, word(&studio).changed), ("behind", vec!["images/a.png".to_string()]));
    put(&dir.join("images/a.png"), png(40));
    let outline = fs::read_to_string(dir.join("大纲.md")).unwrap();
    put(&dir.join("大纲.md"), outline.replace("- [一](01.md)", "- [二](02.md)"));
    put(&dir.join("02.md"), "# 二\n\n新的。\n");
    put(&dir.join("参考文献.md"), "[@a] 著录甲\n");
    let now = word(&studio);
    assert_eq!((now.state, &now.changed, &now.added), ("behind", &vec!["大纲.md".to_string()], &vec!["02.md".to_string(), "参考文献.md".into()]));
    assert_eq!(now.removed, ["01.md", "images/a.png"]);
    let text = check(&studio).text();
    assert!(text.contains("最新的 Word v1 落后于现在的稿子：改了 大纲.md；加了 02.md、参考文献.md；删了 01.md、images/a.png。"), "{text}");
    put(&dir.join("大纲.md"), &outline);
    fs::remove_file(dir.join("参考文献.md")).unwrap();
    assert_eq!(word(&studio).state, "current");

    // 数据：没填过的变了不算落后，填过的变了算；读不了就说认不出
    put(&studio.root.join(DATA), METRICS.replace("1.5", "2.5"));
    let now = word(&studio);
    assert!(now.state == "current" && now.data_changed && now.values_changed == 0 && now.line().contains("填进去的数没变"), "{now:?}");
    put(&studio.root.join(DATA), METRICS.replace("0.0534", "0.0634"));
    let now = word(&studio);
    assert!(now.state == "behind" && now.data_changed && now.values_changed == 1 && now.changed.is_empty(), "{now:?}");
    fs::remove_file(studio.root.join(DATA)).unwrap();
    assert_eq!(word(&studio).state, "unknown");
    put(&studio.root.join(DATA), METRICS);

    // 站主另存的、没有记录的：不猜
    fs::copy(dir.join("信任研究-v1.docx"), dir.join("信任研究-v2.docx")).unwrap();
    let now = word(&studio);
    assert!(now.state == "unknown" && now.version == Some(2) && now.why.as_deref().unwrap().contains("另存"), "{now:?}");
    fs::remove_file(dir.join("信任研究-v2.docx")).unwrap();
    fs::write(dir.join(".pith/record.json"), "{坏").unwrap();
    assert!(word(&studio).why.unwrap().contains("坏了"));
}

/// 早先的记录没记图：留底里有原样的才说一致
#[test]
fn records_without_pictures_fall_back_to_the_kept_copy() {
    let (_tmp, studio, dir) = report("check-word-old", "", "# 一\n\n![图](images/a.png)\n");
    put(&dir.join("images/a.png"), engine_word::samples::png_image(40, 20, None));
    sort(&studio);
    let mut known = record::load(&dir).unwrap().unwrap();
    known.get_mut(1).unwrap().pictures = None;
    record::save_record(&dir, &known).unwrap();
    assert!(!fs::read_to_string(dir.join(".pith/record.json")).unwrap().contains("pictures"));
    assert_eq!(word(&studio).state, "current");
    put(&dir.join("images/a.png"), engine_word::samples::png_image(50, 20, None));
    let now = word(&studio);
    assert!(now.state == "unknown" && now.line().contains("图换没换过看不出"), "{now:?}");
    // 图没了：重排会退回，不能说一致；读不了的说不准
    fs::remove_file(dir.join("images/a.png")).unwrap();
    let now = word(&studio);
    assert!(now.state == "behind" && now.removed == ["images/a.png"], "{now:?}");
    fs::create_dir(dir.join("images/a.png")).unwrap();
    assert_eq!(word(&studio).state, "behind");
    fs::remove_dir(dir.join("images/a.png")).unwrap();
    put(&dir.join("images/a.png"), engine_word::samples::png_image(40, 20, None));
    unreadable(&dir.join("images/a.png"), || assert_eq!(word(&studio).why.as_deref(), Some("读不了 images/a.png")));
    assert_eq!(word(&studio).state, "current");
    known.get_mut(1).unwrap().chapters.clear();
    record::save_record(&dir, &known).unwrap();
    assert!(word(&studio).why.unwrap().contains("没记下"));
}

fn unreadable(path: &Path, run: impl FnOnce()) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o0)).unwrap();
    run();
    fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
}

/// 记了图的：读不了的图不说成删了，也不去读整份留底
#[test]
fn recorded_pictures_need_no_kept_copy() {
    let (_tmp, studio, dir) = report("check-word-pictures", "", "# 一\n\n![图](images/a.png)\n\n![图](images/b.png)\n");
    for (file, wide) in [("a", 40), ("b", 50)] {
        put(&dir.join(format!("images/{file}.png")), engine_word::samples::png_image(wide, 20, None));
    }
    sort(&studio);
    unreadable(&dir.join(".pith/pristine/信任研究-v1.docx"), || {
        assert_eq!(word(&studio).state, "current");
        assert_eq!(check(&studio).word.state, "current");
    });
    unreadable(&dir.join("images/a.png"), || {
        let now = word(&studio);
        assert!(now.state == "unknown" && now.removed.is_empty() && now.line().contains("读不了 images/a.png"), "{now:?}");
        fs::remove_file(dir.join("images/b.png")).unwrap();
        let now = word(&studio);
        assert!(now.state == "behind" && now.removed == ["images/b.png"], "{now:?}");
    });
}

#[test]
fn readback_starts_with_whether_the_draft_moved_on() {
    let (_tmp, studio, dir) = report("check-readback", "", "# 一\n\n原来的话。\n");
    sort(&studio);
    let read = |version| readback::run(&studio, NAME, &readback::ReadbackArgs { version, ..Default::default() }, &Cancel::new()).unwrap();
    let first = |out: &readback::ReadbackOut| out.text.lines().next().unwrap().to_string();
    let out = read(None);
    assert!(first(&out).contains("就是现在的 Markdown 排的") && out.data["word"]["state"] == "current", "{}", out.text);
    put(&dir.join("01.md"), "# 一\n\n后来的话。\n");
    let out = read(None);
    assert_eq!(first(&out), "读回的是旧稿排出的 v1，现在的 Markdown 还没排：改了 01.md。");
    assert_eq!((&out.data["word"]["state"], &out.data["word"]["changed"]), (&json!("behind"), &json!(["01.md"])));
    sort(&studio);
    assert!(first(&read(Some(1))).starts_with("读回的是 v1，不是最新的。最新的 Word v2 和现在的稿子一致"));
}
