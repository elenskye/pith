//! `pith_report_bibtex`：引用集合和排版一致、键对错了不悄悄用、对不上的不编字段、写文件的几条规矩。
use serde_json::{Value, json};

use super::bibtex::{Written, run};
use super::*;
use crate::AppState;
use crate::db::tests::{TempDir, temp_dir};
use crate::edit;
use crate::import::formats::{Format, parse};
use crate::paths::DataPaths;

pub(super) const NAME: &str = "信任研究";

pub(super) fn setup(name: &str) -> (TempDir, AppState, PathBuf) {
    let tmp = temp_dir(name);
    let state = AppState::init(DataPaths::new(tmp.join("data")));
    let dir = state.studio().root.join("Reports").join(NAME);
    fs::create_dir_all(&dir).unwrap();
    (tmp, state, dir)
}

pub(super) fn add(state: &AppState, item_type: &str, author: &str, fields: Value) -> i64 {
    state.with_db(|c| {
        let id = edit::item_create(c, item_type, None)?;
        let creators = match author.split_once(", ") {
            Some((family, given)) => json!([{"role": "author", "family": family, "given": given}]),
            None if author.is_empty() => json!([]),
            None => json!([{"role": "author", "literal": author}]),
        };
        edit::item_update(c, id, &serde_json::from_value(json!({"fields": fields, "creators": creators})).unwrap())?;
        Ok(id)
    }).unwrap()
}

fn go(state: &AppState) -> Written {
    run(state, NAME, "测试", "", &crate::notes::NEVER).unwrap()
}

/// 正文引用每个键一次，写出 .bib
pub(super) fn with_refs(state: &AppState, dir: &Path, refs: &[(&str, &str)]) -> (Written, String) {
    let body: String = refs.iter().map(|(key, _)| format!("说法 [@{key}]。")).collect();
    fs::write(dir.join("01.md"), format!("# 引言\n\n{body}\n")).unwrap();
    fs::write(dir.join("参考文献.md"), refs.iter().map(|(key, entry)| format!("[@{key}] {entry}\n\n")).collect::<String>()).unwrap();
    let out = go(state);
    let text = fs::read_to_string(state.studio().root.join(&out.path)).unwrap();
    assert_eq!(parse(Format::Bibtex, &text).unwrap().records.len(), refs.len(), "{text}");
    (out, text)
}

pub(super) fn matched(out: &Written) -> Vec<(&str, i64)> {
    out.matched.iter().map(|m| (m.key.as_str(), m.id)).collect()
}

#[test]
fn cited_like_the_typesetter() {
    let (_tmp, state, dir) = setup("report-bib-cited");
    let first = add(&state, "journalArticle", "张三", json!({"title": "流动人口的社会信任", "publicationTitle": "社会学研究", "date": "2019"}));
    add(&state, "book", "李四", json!({"title": "代码里引的书", "date": "2018"}));
    fs::write(dir.join("大纲.md"), "- [乙](02.md)\n- [甲](01.md)\n").unwrap();
    fs::write(dir.join("01.md"), "# 甲\n\n`[@li2018]` 不算，$[@li2018]$ 不算，图也算：\n\n![图 [@wang2020]](images/没有.png)\n\n```\n[@li2018]\n```\n").unwrap();
    fs::write(dir.join("02.md"), "# 乙\n\n先引 [@zhang2019, 12]。\n").unwrap();
    fs::write(dir.join("草稿.md"), "# 草稿\n\n大纲没列 [@li2018]\n").unwrap();
    fs::write(dir.join("参考文献.md"), "- [@li2018] 李四. 代码里引的书[M]. 2018.\n- [@wang2020] 王五. *没入库的* 一篇[J]. 某刊, 2020(1): 1-2.\n- [@zhang2019] 张三. 流动人口的社会信任[J]. 社会学研究, 2019.\n").unwrap();
    let out = go(&state);
    assert_eq!((out.path.as_str(), out.total), ("Reports/信任研究/信任研究.bib", 2));
    assert_eq!(matched(&out), [("zhang2019", first)]);
    assert_eq!(out.unmatched[0].key, "wang2020");
    assert!(out.notices.iter().any(|n| n.contains("li2018") && n.contains("未被引用")), "{:?}", out.notices);
    let text = fs::read_to_string(dir.join("信任研究.bib")).unwrap();
    assert!(text.starts_with("@article{zhang2019,"), "{text}");
    assert!(text.ends_with("@misc{wang2020,\n\ttitle = {{王五. 没入库的 一篇[J]. 某刊, 2020(1): 1-2.}},\n}\n"), "没对上的只有著录文字\n{text}");
    assert!(!text.contains("li2018"));

    fs::write(dir.join("02.md"), "# 乙\n\n[@nope2000] [@zhang 2019]\n").unwrap();
    let Err(Rejected::Problems(found)) = run(&state, NAME, "测试", "", &crate::notes::NEVER) else { panic!("缺的键要退回") };
    assert!(found.len() == 2 && found.iter().all(|p| p.kind == "cite" && p.file == "02.md"), "{found:?}");
    fs::write(dir.join("02.md"), "# 乙\n\n没有引用\n").unwrap();
    fs::write(dir.join("01.md"), "# 甲\n").unwrap();
    assert!(matches!(run(&state, NAME, "测试", "", &crate::notes::NEVER), Err(Rejected::Refused(_))));
    assert_eq!(fs::read_to_string(dir.join("信任研究.bib")).unwrap(), text, "退回时不动已有的");
}

#[test]
fn a_key_that_points_elsewhere_is_not_trusted() {
    let (_tmp, state, dir) = setup("report-bib-wrong-key");
    let trust = add(&state, "journalArticle", "张三", json!({"title": "社会信任", "date": "2019"}));
    let evidence = add(&state, "journalArticle", "张三", json!({"title": "社会信任：流动人口的证据", "date": "2019"}));
    let doi = add(&state, "journalArticle", "Lindqvist, Mara", json!({"title": "Civic attitudes in panels", "date": "2021", "DOI": "10.5555/RL.0001"}));
    add(&state, "preprint", "Okafor, Daniel", json!({"title": "Attrition and weights in panels", "date": "2020", "DOI": "10.5555/pre.1"}));
    add(&state, "book", "李四", json!({"title": "中国社会调查手册", "date": "2015", "extra": "Citation Key: handbook"}));
    add(&state, "book", "Reed, Ann", json!({"title": "Handbook of synthetic surveys", "date": "2015"}));
    let search = add(&state, "book", "Reed, Ann", json!({"title": "In search of sampling frames", "date": "2015"}));
    add(&state, "book", "国家统计局", json!({"title": "中国统计年鉴2018", "date": "2018"}));

    let (out, text) = with_refs(&state, &dir, &[
        // 同一个键，著录是同年同作者的另一篇
        ("zhang2019", "张三. 社会信任：流动人口的证据[J]. 某刊, 2019."),
        // 键现算不出来，DOI 对得上（大小写不同）
        ("civic", "Lindqvist, M. (2021). Civic attitudes. https://doi.org/10.5555/rl.0001."),
        // 键对上、题名也一样，但 DOI 是另一篇（正式发表的）
        ("okafor2020", "Okafor, D. (2020). Attrition and weights in panels. Journal, 1. doi:10.5555/final.9"),
        // 键指到所在的那本书
        ("handbook", "王五. 抽样框的设计// 李四. 中国社会调查手册. 北京: 某社, 2015: 1-20."),
        ("chapter", "Vance, N. (2015). Frames. In Reed, A. (Ed.), Handbook of synthetic surveys (pp. 1–20). Example Press."),
        ("in-title", "Reed, A. (2015). In search of sampling frames. Example Press."),
        // 只差年份的年鉴
        ("guojiatongji2018", "国家统计局. 中国统计年鉴2019[M]. 北京, 2019."),
        // 按题名找到
        ("trust-a", "张三. 社会信任[J]. 某刊, 2019."),
        // 库里有同名的词，但作者不是
        ("other", "赵六. 中国社会调查手册[M]. 2003."),
    ]);
    // 四个字的题名在别处也可能出现，但作者对得上
    assert_eq!(matched(&out), [("zhang2019", evidence), ("civic", doi), ("in-title", search), ("trust-a", trust)], "{text}");
    assert_eq!(out.unmatched.iter().map(|u| u.key.as_str()).collect::<Vec<_>>(), ["okafor2020", "handbook", "chapter", "guojiatongji2018", "other"]);
    assert!(out.unmatched[1].reason.contains("中国社会调查手册") && out.unmatched[4].reason == "文献库里没有。", "{:?}", out.unmatched);
    assert!(out.notices.iter().any(|n| n.starts_with("zhang2019：") && n.contains("《社会信任：流动人口的证据》")), "换了条目要说：{:?}", out.notices);
    assert!(text.contains("@article{civic,") && text.contains("@article{trust-a,"), "键用稿子里的\n{text}");
    // 差一个字的不用，说是哪条；回收站里的、年份不同的用，也说
    state.with_db(|c| edit::trash(c, &[edit::Target::item(trust)])).unwrap();
    let (out, _) = with_refs(&state, &dir, &[
        ("lindqvist2021", "Lindqvist, M. (2021). Civic attitude in panels. Journal of X."),
        ("zhang2019", "张三. 社会信任[J]. 某刊, 2020."),
    ]);
    assert_eq!(matched(&out), [("zhang2019", trust)]);
    assert!(out.unmatched[0].reason.contains("《Civic attitudes in panels》差一两个字"), "{:?}", out.unmatched);
    assert!(out.notices.iter().any(|n| n.starts_with("zhang2019：") && n.contains("回收站") && n.contains("2019")), "{:?}", out.notices);

    // 库里两条一样的：分不清就不猜
    for _ in 0..2 {
        add(&state, "book", "Reed, Ann", json!({"title": "The art of sampling", "date": "1999"}));
    }
    let (out, _) = with_refs(&state, &dir, &[("sampling", "Reed, A. (1999). The art of sampling. Example Press.")]);
    assert!(out.unmatched[0].reason.contains("2 条题名相同"), "{:?}", out.unmatched);
}

#[test]
fn keys_bibtex_cannot_hold_are_sent_back() {
    let (_tmp, state, dir) = setup("report-bib-bad-key");
    fs::write(dir.join("01.md"), "# 甲\n\n[@o'neil] [@Zhang] [@zhang] [@张三2019]\n").unwrap();
    fs::write(dir.join("参考文献.md"), "[@o'neil] 甲\n\n[@Zhang] 乙\n\n[@zhang] 丙\n\n[@张三2019] 丁\n").unwrap();
    let Err(Rejected::Problems(found)) = run(&state, NAME, "测试", "", &crate::notes::NEVER) else { panic!() };
    assert_eq!(found.iter().map(|p| p.line).collect::<Vec<_>>(), [1, 5], "{found:?}");
}

#[test]
fn rewrites_its_own_file_and_leaves_edited_ones() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_tmp, state, dir) = setup("report-bib-write");
    add(&state, "book", "张三", json!({"title": "社会信任研究", "date": "2019"}));
    let refs = [("zhang2019", "张三. 社会信任研究[M]. 2019.")];
    let (out, text) = with_refs(&state, &dir, &refs);
    let undo = out.log_id.clone().unwrap();
    let studio = state.studio();
    let logs = || notes::log_list(&studio, 20).unwrap();
    assert!(logs()[0].can_undo && logs()[0].entry.path == out.path);
    assert_eq!(notes::log::entries(&studio).unwrap().len(), 1);

    let again = go(&state);
    assert!(again.log_id.is_none() && again.path == out.path, "一样的不重写、不记日志");
    let (more, longer) = with_refs(&state, &dir, &[refs[0], ("li2020", "李四. 没有的[M]. 2020.")]);
    assert_eq!(more.path, out.path);
    assert!(more.log_id.is_some() && longer != text, "自己写的直接覆盖");
    notes::log_undo(&state.paths.root, &studio, more.log_id.as_ref().unwrap()).unwrap();
    assert_eq!(fs::read_to_string(dir.join("信任研究.bib")).unwrap(), text, "撤回到上一次");
    assert_eq!(go(&state).path, out.path, "撤销过的还认得是自己写的");

    let edited = format!("% 站主加的\n{text}");
    fs::write(dir.join("信任研究.bib"), &edited).unwrap();
    for _ in 0..2 {
        let out = go(&state);
        assert_eq!(out.path, "Reports/信任研究/信任研究 (2).bib");
        assert!(out.notices[0].contains("信任研究.bib") && out.notices[0].contains("没动"), "{:?}", out.notices);
        assert_eq!(fs::read_to_string(dir.join("信任研究.bib")).unwrap(), edited);
    }
    assert!(!dir.join("信任研究 (3).bib").exists());

    fs::remove_file(dir.join("信任研究 (2).bib")).unwrap();
    fs::write(dir.join("信任研究.bib"), &longer).unwrap();
    assert_eq!(go(&state).log_id, None, "手改成正好一样的，不用另存");
    fs::remove_file(dir.join("信任研究.bib")).unwrap();
    with_refs(&state, &dir, &refs);
    let last = logs().into_iter().find(|l| l.can_undo).unwrap();
    notes::log_undo(&state.paths.root, &studio, &last.entry.id).unwrap();
    assert!(!dir.join("信任研究.bib").exists(), "头一次写的撤掉就没了");
    assert_ne!(last.entry.id, undo);
}
