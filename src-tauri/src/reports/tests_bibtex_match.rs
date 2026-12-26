//! 著录和文献库对条目：键只是候选，作者、题名、DOI 才算数；分不清就退回，不悄悄用错。
use rusqlite::params;
use serde_json::json;

use super::tests_bibtex::{add, matched, setup, with_refs};
use crate::edit::{self, Target};

fn unmatched(out: &super::bibtex::Written) -> Vec<&str> {
    out.unmatched.iter().map(|u| u.key.as_str()).collect()
}

fn noticed(out: &super::bibtex::Written, key: &str, word: &str) -> bool {
    out.notices.iter().any(|n| n.starts_with(&format!("{key}：")) && n.contains(word))
}

#[test]
fn a_reassigned_key_does_not_change_the_author() {
    let (_tmp, state, dir) = setup("bib-match-moved-key");
    let trust = add(&state, "book", "张三", json!({"title": "社会信任", "date": "2019"}));
    let fair = add(&state, "book", "张四", json!({"title": "教育公平", "date": "2019"}));
    let refs = [("zhang2019", "张三. 社会信任[M]. 2019."), ("zhang2019a", "张四. 教育公平[M]. 2019.")];
    let (out, _) = with_refs(&state, &dir, &refs);
    assert_eq!((matched(&out), out.notices.len()), (vec![("zhang2019", trust), ("zhang2019a", fair)], 0));
    // 后来的一本自带这个键，题名也一样，别的键都往后挪
    let other = add(&state, "book", "赵六", json!({"title": "社会信任", "date": "2019", "extra": "Citation Key: zhang2019"}));
    let (out, _) = with_refs(&state, &dir, &refs);
    assert_eq!(matched(&out), [("zhang2019", trust), ("zhang2019a", fair)]);
    assert!(noticed(&out, "zhang2019", "键") && noticed(&out, "zhang2019a", "键"), "{:?}", out.notices);
    // 原来那本永久删了：不拿赵六的顶
    state.with_db(|c| c.execute("DELETE FROM items WHERE id = ?1", [trust]).map(|_| ()).map_err(crate::common::err)).unwrap();
    let (out, _) = with_refs(&state, &dir, &refs);
    assert_eq!((matched(&out), unmatched(&out)), (vec![("zhang2019a", fair)], vec!["zhang2019"]));
    assert!(out.unmatched[0].reason.contains("社会信任"), "{:?}", out.unmatched);
    // 改了年份，键跟着变，著录还认得出
    state.with_db(|c| edit::item_update(c, fair, &serde_json::from_value(json!({"fields": {"date": "2020"}})).unwrap()).map(|_| ())).unwrap();
    let (out, _) = with_refs(&state, &dir, &refs[1..]);
    assert_eq!(matched(&out), [("zhang2019a", fair)]);
    assert!(noticed(&out, "zhang2019a", "2020") && other > fair);
}

#[test]
fn names_must_agree() {
    let (_tmp, state, dir) = setup("bib-match-names");
    let one = add(&state, "book", "van der Berg, Jan-Erik", json!({"title": "Frames and weights", "date": "2010"}));
    let muller = add(&state, "book", "Müller, Zoë", json!({"title": "Quotas in practice", "date": "2011"}));
    let split = add(&state, "book", "李, 四", json!({"title": "抽样与加权", "date": "2012"}));
    let foreign = add(&state, "book", "[美] 约翰·史密斯", json!({"title": "民意测验史", "date": "2013"}));
    let bank = add(&state, "report", "World Bank", json!({"title": "Synthetic development report", "date": "2014"}));
    let rule = add(&state, "standard", "", json!({"title": "信息与文献 参考文献著录规则", "number": "GB/T 7714—2015", "date": "2015"}));
    let (out, _) = with_refs(&state, &dir, &[
        ("a", "van der Berg, J.-E. (2010). Frames and weights. Example Press."),
        ("b", "J. E. van der Berg, Frames and weights, Example Press, 2010."),
        ("c", "Muller Z. Quotas in practice. Example Press; 2011."),
        ("d", "李四著. 抽样与加权[M]. 北京: 某社, 2012."),
        ("e", "约翰·史密斯. 民意测验史[M]. 王五, 译. 北京: 某社, 2013."),
        ("f", "World Bank. (2014). *Synthetic development report*. Washington, DC."),
        ("g", "信息与文献 参考文献著录规则: GB/T 7714—2015[S]. 北京: 中国标准出版社, 2015."),
        ("h", "李四（2012）《抽样与加权》，某社。"),
        ("i", "Müller, Z. K. (2011). Quotas in practice. Example Press."),
        ("j", "Müller ZK. Quotas in practice. Example Press; 2011."),
        ("x1", "van der Berg, P. (2010). Frames and weights. Example Press."),
        ("x2", "李四海. 抽样与加权[M]. 2012."),
        ("x3", "李四, 王五. 抽样与加权[M]. 2012."),
        ("x4", "Müller, Zora. Quotas in practice. 2011."),
        ("x6", "Müller, K. Z. Quotas in practice. 2011."),
        ("x5", "World Health Organization. (2014). Synthetic development report."),
    ]);
    assert_eq!(matched(&out), [("a", one), ("b", one), ("c", muller), ("d", split), ("e", foreign), ("f", bank), ("g", rule), ("h", split), ("i", muller), ("j", muller), ("x3", split)]);
    // x3：库里只填了第一作者，放宽了照用
    assert!(noticed(&out, "x3", "作者比库里多"));
    assert_eq!(unmatched(&out), ["x1", "x2", "x4", "x6", "x5"]);
}

#[test]
fn a_doi_beats_the_key() {
    let (_tmp, state, dir) = setup("bib-match-doi");
    let alex = add(&state, "journalArticle", "Smith, Alex", json!({"title": "Trial outcomes", "date": "2021"}));
    let jane = add(&state, "journalArticle", "Smith, Jane", json!({"title": "Trial outcomes", "date": "2021", "DOI": "10.5555/final"}));
    let draft = add(&state, "preprint", "Okafor, Daniel", json!({"title": "Attrition in panels", "date": "2020"}));
    let done = add(&state, "journalArticle", "Okafor, Daniel", json!({"title": "Attrition in panels", "date": "2020", "DOI": "10.5555/done"}));
    let alone = add(&state, "preprint", "Vance, Noor", json!({"title": "Attention to trust", "date": "2020"}));
    let (out, _) = with_refs(&state, &dir, &[
        ("smith2021", "Smith, J. (2021). Trial outcomes. DOI:10.5555/final"),
        ("okafor2020", "Okafor, D. (2020). Attrition in panels. https://doi.org/10.5555/done"),
        ("vance2020", "Vance, N. (2020). Attention to trust. https://doi.org/10.5555/unknown"),
        // DOI 抄成了别人的
        ("mixed", "Reed, A. (2019). Weights for surveys. https://doi.org/10.5555/done"),
        ("same-author", "Okafor, D. (2019). Weights for surveys. https://doi.org/10.5555/done"),
        // 没写 DOI，只有首字母能分
        ("smith2021a", "Smith, A. (2021). Trial outcomes."),
    ]);
    assert_eq!(matched(&out), [("smith2021", jane), ("okafor2020", done), ("vance2020", alone), ("smith2021a", alex)]);
    assert_eq!(unmatched(&out), ["mixed", "same-author"]);
    assert!(out.unmatched.iter().all(|u| u.reason.contains("DOI") && u.reason.contains("Attrition in panels")), "{:?}", out.unmatched);
    assert!(noticed(&out, "vance2020", "DOI") && draft < done, "{:?}", out.notices);
}

#[test]
fn old_and_linked_dois_are_read_whole() {
    const OLD: &str = "10.1002/(SICI)1097-0258(19980815)17:15<1661::AID-SIM968>3.0.CO;2-2";
    let (_tmp, state, dir) = setup("bib-match-old-doi");
    let old = add(&state, "journalArticle", "Reed, Ann", json!({"title": "Sampling weights revisited", "date": "1998", "DOI": OLD}));
    let round = add(&state, "journalArticle", "Hale, Iris", json!({"title": "Quota samples", "date": "2019", "DOI": "10.5555/foo(2019)"}));
    let encoded = crate::metadata::net::doi_url(OLD);
    let refs: Vec<(String, String)> = [
        format!("Reed A. Weights. doi:{OLD}."), format!("Reed A. Weights. [DOI]({encoded})."), format!("Reed A. Weights. {encoded}"), format!("Reed A. Weights. <{encoded}>"),
        "Hale I. Quota (DOI:10.5555/foo(2019)).".into(), "Hale I. Quota. [链接](https://doi.org/10.5555/FOO(2019)).".into(),
        "Hale I. Quota，DOI：10.5555/foo(2019)。".into(),
    ].into_iter().enumerate().map(|(i, r)| (format!("k{i}"), r.replace("Weights.", "Sampling weights.").replace("Quota", "Quota samples"))).collect();
    let refs: Vec<(&str, &str)> = refs.iter().map(|(k, r)| (k.as_str(), r.as_str())).collect();
    let (out, _) = with_refs(&state, &dir, &refs);
    assert_eq!(out.matched.iter().map(|m| m.id).collect::<Vec<_>>(), [old, old, old, old, round, round, round], "{:?}", out.unmatched);
}

#[test]
fn journals_and_hosts_are_not_the_title() {
    let (_tmp, state, dir) = setup("bib-match-journal");
    add(&state, "book", "李四", json!({"title": "环境保护", "date": "2015"}));
    add(&state, "book", "Reed, Ann", json!({"title": "Survey methods", "date": "2015"}));
    let trust = add(&state, "book", "张三", json!({"title": "社会信任", "date": "2015"}));
    let entries = [
        "李四. 网上调查[J]. 环境保护, 2015.",
        "王五. 网上调查[J]. 环境保护, 2015.",
        "李四. 网上调查. 环境保护, 2015.",
        "李四（2015）《网上调查》，《环境保护》第 3 期。",
        "Reed, A. (2015). Online panels. *Survey methods*, 12(3), 1–20.",
        "Reed A. Online panels. Survey methods. 2015;12(3):1-20.",
        "Reed, Ann. \"Online panels.\" Survey methods 12, no. 3 (2015).",
        // 题名更长的是另一篇
        "张三. 社会信任: 流动人口的证据[J]. 某刊, 2015.",
        "张三. 流动人口的证据: 社会信任[J]. 某刊, 2015.",
        "张三（2015）《社会信任》研究. 某刊.",
    ];
    for key in ["li2015", "reed2015", "zhang2015", "x"] {
        let keys: Vec<String> = (0..entries.len()).map(|i| if i == 0 { key.into() } else { format!("e{i}") }).collect();
        for turn in 0..entries.len() {
            let refs: Vec<(&str, &str)> = keys.iter().enumerate().map(|(i, k)| (k.as_str(), entries[(i + turn) % entries.len()])).collect();
            let (out, _) = with_refs(&state, &dir, &refs);
            assert_eq!(matched(&out), [], "{key} {}", entries[turn]);
        }
    }
    let (out, _) = with_refs(&state, &dir, &[("a", "张三. 社会信任[M]. 北京: 某社, 2015."), ("b", "张三，《社会信任》，某社，2015。"), ("c", "张三. 社会信任. 北京: 某社, 2015.")]);
    assert_eq!(matched(&out), [("a", trust), ("b", trust), ("c", trust)]);
}

#[test]
fn an_item_without_authors_needs_the_key_and_a_reminder() {
    let (_tmp, state, dir) = setup("bib-match-no-author");
    let gazette = add(&state, "webpage", "", json!({"title": "某年国民经济统计公报", "date": "2024"}));
    for (key, entry, id) in [
        ("k", "国家统计局. 某年国民经济统计公报[EB/OL]. (2024-02-29).", Some(gazette)),
        ("k", "Smith, J. A. (2024). 某年国民经济统计公报. https://example.org", Some(gazette)),
        ("other", "国家统计局. 某年国民经济统计公报[EB/OL]. (2024-02-29).", None),
        ("k", "王五. 网上调查[J]. 某年国民经济统计公报, 2024.", None),
        ("k", "王五. 网上调查. 某年国民经济统计公报, 2024.", None),
        ("k", "Lee P. Online panels. 某年国民经济统计公报, 2024;3(1).", None),
        ("k", "Lee, P. (2024). Online panels. 某年国民经济统计公报, 3(1).", None),
    ] {
        let extra = json!({"extra": "Citation Key: k"});
        state.with_db(|c| edit::item_update(c, gazette, &serde_json::from_value(json!({"fields": extra})).unwrap()).map(|_| ())).unwrap();
        let (out, _) = with_refs(&state, &dir, &[(key, entry)]);
        assert_eq!(out.matched.first().map(|m| m.id), id, "{key} {entry} {:?}", out.unmatched);
        assert!(id.is_none() || noticed(&out, key, "没有作者"), "{:?}", out.notices);
    }
}

#[test]
fn a_nearly_equal_title_is_sent_back_by_name() {
    let (_tmp, state, dir) = setup("bib-match-nearly");
    add(&state, "journalArticle", "Mann, Lee", json!({"title": "Clinical efficacy of treatment in adults", "date": "2024"}));
    add(&state, "journalArticle", "张三", json!({"title": "流动人口社会信任的变迁", "date": "2019"}));
    add(&state, "journalArticle", "张四", json!({"title": "社会信任", "date": "2018"}));
    for (key, entry, reason) in [
        ("mann2024", "Other. Clinical efficacy of treatment in infants. 2024.", "键对上的是"),
        ("mann2024", "Mann, L. (2024). Clinical efficacy of treatment in infants. J. Trials.", "键对上的是"),
        ("mann2024", "Other, P. (2024). Clinical efficacy of treatments in adults. J. Trials.", "键对上的是"),
        ("mann2024", "Mann, L. (2024). Clinical efficacy of treatments in adults. J. Trials.", "《Clinical efficacy of treatment in adults》差一两个字"),
        ("elsewhere", "Mann, L. (2024). Clinical efficacy of treatments in adults. J. Trials.", "文献库里没有"),
        ("zhang2019", "张三. 流动人口社会信任的变化[J]. 某刊, 2019.", "《流动人口社会信任的变迁》差一两个字"),
        ("zhang2019", "张三. 流动人口社会资本的变化[J]. 某刊, 2019.", "键对上的是"),
        ("zhang2018", "张四. 社会资本[J]. 某刊, 2018.", "键对上的是"),
    ] {
        let (out, _) = with_refs(&state, &dir, &[(key, entry)]);
        assert!(matched(&out).is_empty() && out.unmatched[0].reason.contains(reason), "{entry} {:?}", out.unmatched);
    }
}

/// 题名归一以后一样、只差 `+`、`#` 的是另一篇；DOI 相同的照用但提醒
#[test]
fn signs_after_a_word_tell_titles_apart() {
    let (_tmp, state, dir) = setup("bib-match-signs");
    let plus = add(&state, "journalArticle", "Smith, John", json!({"title": "Learning C++", "date": "2024"}));
    let done = add(&state, "journalArticle", "Reed, Ann", json!({"title": "Notes on F#", "date": "2020", "DOI": "10.5555/fs"}));
    let cells = add(&state, "journalArticle", "Hale, Iris", json!({"title": "Counting CD4<sup>+</sup> cells", "date": "2021"}));
    let salt = add(&state, "journalArticle", "Vance, Noor", json!({"title": "Trust + turnout in panels", "date": "2022"}));
    let (out, _) = with_refs(&state, &dir, &[
        ("smith2024", "Smith, J. Learning C#[J]. Example Journal, 2024."),
        ("c-plain", "Smith, J. (2024). Learning C. Example Journal."),
        ("c-sharp", "Smith, J. (2024). Learning C#. Example Journal."),
        ("c-plus", "Smith, J. Learning C++[J]. Example Journal, 2024."),
        ("c-plus-apa", "Smith, J. (2024). Learning C++. Example Journal."),
        ("c-plus-wide", "Smith, J. Learning C＋＋[J]. Example Journal, 2024."),
        ("same-doi", "Reed, A. (2020). Notes on F. https://doi.org/10.5555/fs"),
        ("cells", "Hale I. Counting CD4+ cells. Example Journal. 2021."),
        // 两边空着的加号只是「和」
        ("salt", "Vance, N. Trust & turnout in panels[J]. Example Journal, 2022."),
    ]);
    assert_eq!(matched(&out), [("c-plus", plus), ("c-plus-apa", plus), ("c-plus-wide", plus), ("same-doi", done), ("cells", cells), ("salt", salt)], "{:?}", out.unmatched);
    assert_eq!(unmatched(&out), ["smith2024", "c-plain", "c-sharp"]);
    assert!(out.unmatched[0].reason.contains("《Learning C++》"), "{:?}", out.unmatched);
    assert!(noticed(&out, "same-doi", "不完全一样"), "{:?}", out.notices);
    // 两种都在库里：各对各的
    let sharp = add(&state, "journalArticle", "Smith, John", json!({"title": "Learning C#", "date": "2024"}));
    let (out, _) = with_refs(&state, &dir, &[("smith2024", "Smith, J. Learning C#[J]. Example Journal, 2024."), ("x", "Smith, J. Learning C++[J]. Example Journal, 2024.")]);
    assert_eq!(matched(&out), [("smith2024", sharp), ("x", plus)], "{:?}", out.unmatched);
}

#[test]
fn a_merged_item_gives_way_to_the_one_kept() {
    let (_tmp, state, dir) = setup("bib-match-merged");
    let old = add(&state, "book", "高一", json!({"title": "分层抽样手册", "date": "2017"}));
    let kept = add(&state, "book", "高一", json!({"title": "分层抽样手册：理论与实践", "date": "2017", "DOI": "10.5555/kept", "publisher": "示例社"}));
    let last = add(&state, "book", "高一", json!({"title": "分层抽样手册（合订）", "date": "2017"}));
    let refs = [("gao2017", "高一. 分层抽样手册[M]. 2017.")];
    state.with_db(|c| edit::items_merge(c, kept, &[old]).map(|_| ())).unwrap();
    let (out, text) = with_refs(&state, &dir, &refs);
    assert_eq!(matched(&out), [("gao2017", kept)]);
    assert!(text.contains("@book{gao2017,") && text.contains("10.5555/kept"), "{text}");
    assert!(noticed(&out, "gao2017", "合并") && !noticed(&out, "gao2017", "回收站"), "{:?}", out.notices);
    // 再并一次，接着跟
    state.with_db(|c| edit::items_merge(c, last, &[kept]).map(|_| ())).unwrap();
    assert_eq!(matched(&with_refs(&state, &dir, &refs).0), [("gao2017", last)]);
    // 恢复出来就是它自己；互相替代的不死循环
    state.with_db(|c| {
        edit::trash(c, &[Target::item(last)])?;
        let uid: String = c.query_row("SELECT uid FROM items WHERE id = ?1", [last], |r| r.get(0)).map_err(crate::common::err)?;
        c.execute("INSERT INTO item_relations (item_id, predicate, object) VALUES (?1, 'dc:replaces', ?2)", params![old, format!("researchlab:item:{uid}")]).map_err(crate::common::err)
    }).unwrap();
    let (out, _) = with_refs(&state, &dir, &refs);
    assert_eq!(matched(&out), [("gao2017", old)]);
    assert!(noticed(&out, "gao2017", "回收站"));
}

/// `pith_citation` 给的键、给的 brief 原样写进稿子，排版和导出都认得
#[test]
fn keys_and_briefs_from_pith_citation_go_all_the_way() {
    let (_tmp, state, dir) = setup("bib-match-through");
    let mut ids = vec![
        add(&state, "book", "Brown, Ann", json!({"title": "Immigration"})),
        add(&state, "book", "张三", json!({"title": "信任"})),
        add(&state, "computerProgram", "Diaz, Lee", json!({"title": "surveykit", "date": "2023"})),
        add(&state, "webpage", "", json!({"title": "统计公报", "date": "2024"})),
    ];
    for (i, key) in ["x*y*z", "a$b$c", "_lead_", "a:_b_", "p<q>r", "t`u`v", "m|n", "civic_2021", "s&amp;t", "*", "x*yz"].iter().enumerate() {
        ids.push(add(&state, "book", "Reed, Ann", json!({"title": format!("Volume {i} of notes"), "date": "2001", "extra": format!("Citation Key: {key}")})));
    }
    let ctx = crate::pith_tools::Ctx::outside(&state, crate::pith_tools::Client::new("claude-ai"), crate::pith_tools::Origin::Local);
    let given = crate::pith_tools::call("pith_citation", &json!({"ids": ids, "format": "brief"}), &ctx).unwrap().data;
    let refs: Vec<(String, String)> = ids.iter().zip(given["items"].as_array().unwrap())
        .map(|(id, brief)| (given["keys"][id.to_string()].as_str().unwrap().to_string(), brief.as_str().unwrap().to_string())).collect();
    assert!(refs.iter().any(|(k, _)| k == "civic_2021"), "{refs:?}");
    let refs: Vec<(&str, &str)> = refs.iter().map(|(k, r)| (k.as_str(), r.as_str())).collect();
    let (out, _) = with_refs(&state, &dir, &refs);
    assert_eq!(out.matched.iter().map(|m| m.id).collect::<Vec<_>>(), ids, "{:?}", out.unmatched);
    assert!(!out.notices.iter().any(|n| n.contains("未被引用")), "{:?}", out.notices);
    let mut problems = Vec::new();
    let mut media = Default::default();
    let studio = state.studio();
    let made = super::layout::manuscript(&studio, &super::data::DataScope::studio_only(&studio), &dir.canonicalize().unwrap(), "x", &Default::default(), &mut media, &mut problems);
    assert!(problems.is_empty(), "{problems:?}");
    let shown = format!("{:?}", made.sections);
    assert!(!shown.contains("[@") && shown.contains(&format!("[{}]", ids.len())), "{shown}");
}

/// 技能里给的参考文献例子照抄就能用
#[test]
fn the_example_in_the_skills_reads_as_two() {
    let (_tmp, state, dir) = setup("bib-match-skill");
    for skill in [include_str!("../pith_tools/skills/pith-survey.md"), include_str!("../pith_tools/skills/pith-lit-review.md")] {
        let block = skill.split("```").find(|b| b.starts_with("markdown") && b.contains("[@smith2021]")).unwrap();
        let refs: Vec<&str> = block.lines().skip(1).map(|l| l.strip_prefix("  ").unwrap_or(l)).collect();
        std::fs::write(dir.join("参考文献.md"), refs.join("\n")).unwrap();
        std::fs::write(dir.join("01.md"), "# 甲\n\n[@zhang2019] [@smith2021]\n").unwrap();
        let out = super::bibtex::run(&state, super::tests_bibtex::NAME, "测试", "", &crate::notes::NEVER).unwrap();
        assert_eq!(unmatched(&out), ["zhang2019", "smith2021"]);
    }
}

/// 边读边改：一次导出里的作者、题名、键出自同一刻
#[test]
fn one_export_reads_one_moment() {
    let (tmp, state, dir) = setup("bib-match-snapshot");
    let id = add(&state, "book", "Reed, Ann", json!({"title": "Alpha volume one", "date": "2001"}));
    for n in 0..300 {
        add(&state, "book", "Hale, Iris", json!({"title": format!("Filler {n}"), "date": "2002"}));
    }
    std::fs::write(dir.join("01.md"), "# 甲\n\n[@k] [@late]\n").unwrap();
    std::fs::write(dir.join("参考文献.md"), "[@k] Reed, A. (2001). Alpha volume one.\n\n[@late] Late, B. (2003). Something late.\n").unwrap();
    let db = state.with_db(|c| Ok(c.path().unwrap().to_string())).unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            let c = rusqlite::Connection::open(&db).unwrap();
            c.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
            let mut n = 0;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                n += 1;
                // 作者和题名总是一起换；另有一条忽有忽无
                let (family, title) = if n % 2 == 0 { ("Reed", "Alpha volume one") } else { ("Bell", "Beta volume two") };
                c.execute_batch(&format!("BEGIN IMMEDIATE;
                    UPDATE creators SET family = '{family}' WHERE item_id = {id}; UPDATE items SET title = '{title}' WHERE id = {id}; UPDATE item_fields SET value = '{title}' WHERE item_id = {id} AND field = 'title';
                    DELETE FROM items WHERE uid = 'late';
                    {} COMMIT;", if n % 2 == 0 { "INSERT INTO items (uid, item_type, title, extra, created_at, updated_at) VALUES ('late', 'book', 'Something late', 'Citation Key: late', '', '');" } else { "" })).unwrap();
            }
        });
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for _ in 0..40 {
                super::bibtex::run(&state, super::tests_bibtex::NAME, "测试", "", &crate::notes::NEVER).unwrap();
                let report = std::fs::read_to_string(dir.join("信任研究.bib")).unwrap();
                crate::bibtex::export_to(&state, &tmp.join("一条.bib"), vec![id], None).unwrap();
                let one = std::fs::read_to_string(tmp.join("一条.bib")).unwrap();
                for text in [report, one] {
                    assert!(!(text.contains("Bell, Ann") && text.contains("title = {Alpha")) && !(text.contains("Reed, Ann") && text.contains("title = {Beta")), "{text}");
                    assert!(!text.contains("title = {Beta") || text.contains("@book{bell2001,"), "键也是同一刻的 {text}");
                }
            }
        }));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        result.unwrap();
    });
    drop(tmp);
}

#[test]
fn reads_a_reference_like_a_library_title() {
    for raw in ["Trust & turnout—in ASEAN: 50% of {what}?", "《中国　流动人口》报告（第２版），Ｖｏｌ．3", " ..a..B  c", "", "——", "İstanbul ΑΒΓ ß ǅ", "基于ASEAN数据的2019年研究", "e\u{301}t\u{e9} 10.5555/x_y"] {
        assert_eq!(super::bib_match::normalized(raw), crate::text::title_norm(raw), "{raw}");
    }
}

/// 严格的一条都没有时放宽作者：库里没填全的；一律提醒
#[test]
fn a_library_with_fewer_authors_still_matches() {
    let (_tmp, state, dir) = setup("bib-loose-fewer");
    let han = add(&state, "journalArticle", "张三", json!({"title": "城市步道的使用", "date": "2019"}));
    let latin = add(&state, "journalArticle", "Reed, Ann", json!({"title": "Walking in cities", "date": "2020"}));
    let (out, _) = with_refs(&state, &dir, &[
        ("a", "张三, 李四, 王五. 城市步道的使用[J]. 某刊, 2019."),
        ("b", "张三、欧阳明和李四（2019）《城市步道的使用》，某刊。"),
        ("c", "Reed, A., Hale, I., & van der Berg, J.-E. (2020). Walking in cities. Some Journal, 1(2), 3-4."),
        ("d", "Reed A, Hale I, et al. Walking in cities. Some Journal. 2020."),
        ("e", "Reed, Ann, and Iris Hale. \"Walking in cities.\" Some Journal (2020)."),
        // 第一作者是别人、多出来的在前面、多的不像人名、年份差一、题名多几个字
        ("x1", "张四, 张三. 城市步道的使用[J]. 某刊, 2019."),
        ("x2", "李四, 张三, 王五. 城市步道的使用[J]. 某刊, 2019."),
        ("x3", "张三, 环境保护, 城市步道的使用, 2019."),
        ("x4", "张三, 李四. 城市步道的使用[J]. 某刊, 2018."),
        ("x5", "张三, 李四. 城市步道的使用研究[J]. 某刊, 2019."),
        ("x6", "张三, 李四. 城市步道的使用[J]. 某刊."),
        ("x7", "Reed, B., & Hale, I. (2020). Walking in cities. Some Journal."),
        ("x8", "Reed, A., Online panels, Walking in cities, 2020."),
        ("x9", "Reed, Bob, Hale, Iris. Walking in cities. 2020."),
    ]);
    assert_eq!(matched(&out), [("a", han), ("b", han), ("c", latin), ("d", latin), ("e", latin)], "{:?}", out.unmatched);
    assert_eq!(unmatched(&out), ["x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8", "x9"]);
    assert!(["a", "b", "c", "d", "e"].iter().all(|k| noticed(&out, k, "作者比库里多")), "{:?}", out.notices);
}

#[test]
fn one_institution_under_two_names() {
    let (_tmp, state, dir) = setup("bib-loose-body");
    let ministry = add(&state, "report", "教育部", json!({"title": "全国教育事业统计公报", "date": "2020"}));
    let team = add(&state, "report", "国家统计局城市社会经济调查司", json!({"title": "城市统计年鉴", "date": "2021"}));
    let who = add(&state, "report", "World Health Organization", json!({"title": "World health statistics", "date": "2022"}));
    let oecd = add(&state, "report", "OECD", json!({"title": "Education at a glance", "date": "2021"}));
    let person = add(&state, "book", "张三", json!({"title": "基层治理笔记", "date": "2021"}));
    let (out, _) = with_refs(&state, &dir, &[
        ("a", "中华人民共和国教育部. 全国教育事业统计公报[R]. 2020."),
        ("b", "城市社会经济调查司编. 城市统计年鉴[M]. 北京: 某社, 2021."),
        ("c", "WHO. (2022). World health statistics. Geneva."),
        ("d", "Organisation for Economic Co-operation and Development. (2021). Education at a glance. Paris."),
        ("x1", "北京市教育局. 全国教育事业统计公报[R]. 2020."),
        ("x2", "调查司. 城市统计年鉴[M]. 2021."),
        ("x3", "WTO. (2022). World health statistics. Geneva."),
        ("x4", "李四, 中国教育部. 全国教育事业统计公报[R]. 2020."),
        ("x5", "中国张三. 基层治理笔记[M]. 2021."),
        ("x6", "中华人民共和国教育部. 全国教育事业统计公报[R]. 2021."),
    ]);
    assert_eq!(matched(&out), [("a", ministry), ("b", team), ("c", who), ("d", oecd)], "{:?}", out.unmatched);
    assert_eq!(unmatched(&out), ["x1", "x2", "x3", "x4", "x5", "x6"]);
    assert!(["a", "b", "c", "d"].iter().all(|k| noticed(&out, k, "写法不同")) && person > 0, "{:?}", out.notices);
}

/// 去了国名才像后缀的是别家机构；三个大写字母也可能是一个人的首字母
#[test]
fn a_namesake_institution_is_not_the_same_one() {
    let (_tmp, state, dir) = setup("bib-loose-namesake");
    add(&state, "report", "中国社会科学院", json!({"title": "经济社会发展报告", "date": "2021"}));
    add(&state, "report", "南京农业大学", json!({"title": "乡村治理调查报告", "date": "2021"}));
    let unit = add(&state, "report", "中国社会科学院社会学研究所", json!({"title": "社会心态调查报告", "date": "2021"}));
    let imf = add(&state, "report", "International Monetary Fund", json!({"title": "World economic outlook", "date": "2021"}));
    add(&state, "book", "Ann Marie Smith", json!({"title": "Gardens by the river", "date": "2020"}));
    let literals = |c: &mut rusqlite::Connection| c.query_row("SELECT count(*) FROM creators WHERE literal IS NOT NULL", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err);
    assert_eq!(state.with_db(literals).unwrap(), 5);
    let (out, _) = with_refs(&state, &dir, &[
        ("a", "社会学研究所. 社会心态调查报告[R]. 2021."),
        ("b", "IMF. (2021). World economic outlook. Washington, DC."),
        ("x1", "上海社会科学院. 经济社会发展报告[R]. 2021."),
        ("x2", "中国农业大学. 乡村治理调查报告[R]. 2021."),
        ("x3", "AMS. (2020). Gardens by the river. Boston."),
    ]);
    assert_eq!(matched(&out), [("a", unit), ("b", imf)], "{:?}", out.unmatched);
    assert_eq!(unmatched(&out), ["x1", "x2", "x3"]);
}

/// 西文作者整个存在一栏里的，多出作者时也要连名带姓对上
#[test]
fn a_one_column_name_still_needs_its_given_name() {
    let (_tmp, state, dir) = setup("bib-loose-literal");
    let one = add(&state, "journalArticle", "Ann Reed", json!({"title": "Walking in cities", "date": "2020"}));
    let (out, _) = with_refs(&state, &dir, &[
        ("a", "Reed, A., & Hale, I. (2020). Walking in cities. Some Journal."),
        ("b", "Ann Reed and Iris Hale. Walking in cities. Some Journal, 2020."),
        ("x1", "Reed, Bob J. (2020). Walking in cities. Some Journal."),
        ("x2", "Reed, Bob J., and Carol Hale. (2020). Walking in cities. Some Journal."),
    ]);
    assert_eq!(matched(&out), [("a", one), ("b", one)], "{:?}", out.unmatched);
    assert_eq!(unmatched(&out), ["x1", "x2"]);
}

#[test]
fn han_names_match_their_pinyin() {
    let (_tmp, state, dir) = setup("bib-loose-pinyin");
    let one = add(&state, "journalArticle", "Zhang, Xiaoming", json!({"title": "社区步道的使用", "date": "2019"}));
    let shan = add(&state, "journalArticle", "Tianfang Shan", json!({"title": "评书的听众", "date": "2018"}));
    let two = add(&state, "journalArticle", "Yuchi, Gong", json!({"title": "门神的来历", "date": "2017"}));
    let lv = add(&state, "journalArticle", "吕小布", json!({"title": "Horses and halberds", "date": "2016"}));
    let (out, _) = with_refs(&state, &dir, &[
        ("a", "张晓明. 社区步道的使用[J]. 某刊, 2019."),
        ("b", "单田芳. 评书的听众[J]. 某刊, 2018."),
        ("c", "尉迟恭. 门神的来历[J]. 某刊, 2017."),
        ("d", "Lyu, X. B. (2016). Horses and halberds. Some Journal."),
        ("e", "Lü Xiaobu. Horses and halberds. Some Journal, 2016."),
        ("f", "Xiao-Bu Lv. Horses and halberds. Some Journal, 2016."),
        // 同姓不同名；别人在前；年份差一
        ("x1", "张晓红. 社区步道的使用[J]. 某刊, 2019."),
        ("x2", "李四, 张晓明. 社区步道的使用[J]. 某刊, 2019."),
        ("x3", "张晓明. 社区步道的使用[J]. 某刊, 2020."),
    ]);
    assert_eq!(matched(&out), [("a", one), ("b", shan), ("c", two), ("e", lv), ("f", lv)], "{:?}", out.unmatched);
    // 只有首字母的不算：同姓的太多
    assert_eq!(unmatched(&out), ["d", "x1", "x2", "x3"]);
    assert!(["a", "b", "c", "e", "f"].iter().all(|k| noticed(&out, k, "拼音")), "{:?}", out.notices);
}

/// 严格的对得上就不看放宽的；放宽了有两条就不挑
#[test]
fn loosening_is_the_last_resort() {
    let (_tmp, state, dir) = setup("bib-loose-last");
    let fields = json!({"title": "城市步道的使用", "date": "2019"});
    let short = add(&state, "journalArticle", "张三", fields.clone());
    let pinyin = add(&state, "journalArticle", "Zhang, San", fields.clone());
    let refs = [("a", "张三. 城市步道的使用[J]. 某刊, 2019.")];
    let (out, _) = with_refs(&state, &dir, &refs);
    assert_eq!((matched(&out), out.notices.len()), (vec![("a", short)], 0));
    // 严格的那条没了，剩两条都说得通
    state.with_db(|c| {
        edit::trash(c, &[Target::item(short)])?;
        c.execute("DELETE FROM items WHERE id = ?1", [short]).map(|_| ()).map_err(crate::common::err)
    }).unwrap();
    assert_eq!(matched(&with_refs(&state, &dir, &refs).0), [("a", pinyin)]);
    add(&state, "journalArticle", "San Zhang", fields);
    let (out, _) = with_refs(&state, &dir, &refs);
    assert!(matched(&out).is_empty() && out.unmatched[0].reason.contains("分不出"), "{:?}", out.unmatched);
}
