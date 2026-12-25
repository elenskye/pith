//! 「数据」、占位符、排版记录、核对。只用合成的稿件和临时目录。

use std::collections::BTreeMap;

use engine_word::Document;

use super::data::DataScope;
use super::tests::{NAME, TEMPLATE, fixture, no_output, problems};
use super::*;
use crate::db::tests::TempDir;
use crate::project::roots::Fence;

const METRICS: &str = r#"{"schema": 1, "metrics": {
    "jobs.rate": {"value": 0.0534, "decimals": 2, "format": "percent", "label": "失业率"},
    "jobs.part": {"value": 0.6127, "decimals": 1, "format": "percent", "label": "劳动参与率"},
    "income_mean": {"value": 52340.6, "decimals": 0, "format": "grouped", "unit": " 元", "label": "平均收入"},
    "pop": {"value": 3.561, "decimals": 2, "unit": "万人", "label": "常住人口"},
    "edu.p_value": {"value": 0.0234, "format": "p", "label": "教育年限的 p 值"},
    "sex.p": {"value": 0.00002, "format": "p"},
    "half": {"value": 1.005, "decimals": 2},
    "loss": {"value": -3.25, "decimals": 1},
    "odd": {"value": 5, "unit": " <b>*星*</b> [@x] $y$"},
    "fake": {"value": 1.5, "simulated": true}
}}"#;

/// 带数据的一份报告；`chapter` 是 `01.md`
fn report(name: &str, chapter: &str) -> (TempDir, Studio, PathBuf) {
    let (tmp, studio, dir) = fixture(name);
    put(&studio.root.join("Projects/study/outputs/metrics.json"), METRICS);
    put(&dir.join("大纲.md"), "---\ntitle: 就业\n数据: Projects/study/outputs/metrics.json\n---\n- [一](01.md)\n");
    put(&dir.join("01.md"), chapter);
    (tmp, studio, dir)
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn run(studio: &Studio) -> Typeset {
    typeset(studio, NAME, TEMPLATE, &Cancel::new()).unwrap()
}

fn lines(studio: &Studio, out: &Typeset) -> Vec<String> {
    let doc = Document::open(&fs::read(studio.root.join(&out.path)).unwrap()).unwrap();
    doc.outline().unwrap().paragraphs.iter().map(|p| p.text.clone()).collect()
}

fn check(studio: &Studio) -> check::Checked {
    check::run(studio, &DataScope::studio_only(studio), NAME, 0).unwrap()
}

fn has(lines: &[String], text: &str) {
    assert!(lines.iter().any(|line| line == text), "{text:?} 不在 {lines:#?}");
}

/// 文件夹里每个文件的字节和每个文件夹
fn tree(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(tree(&path));
            out.insert(path, None);
        } else {
            out.insert(path.clone(), Some(fs::read(path).unwrap()));
        }
    }
    out
}

#[test]
fn placeholders_are_filled_everywhere_but_code_math_and_links() {
    let chapter = "# 失业率 {{m:jobs.rate}}\n\n\
        全市失业率为 {{m:jobs.rate}}，平均收入 **{{m:income_mean}}** [@a]，常住 {{m:pop}} [@a]。\n\n\
        *{{m:income_mean}}* 和 _{{m:income_mean|值}}_，舍入 {{m:half}}，负数 {{m:loss}}，教育显著（p {{m:edu.p_value}}），性别 p {{m:sex.p}}。\n\n\
        原样 {{m:odd}}。转义 \\{{m:income_mean}}。\n\n\
        代码 `{{m:income_mean|值}}`，[链接 {{m:pop}}](https://example.com/{{m:income_mean}})。\n\n\
        ```\n{{m:income_mean}} a_b {{m:jobs.rate|值}}\n```\n\n\
        - 一项 {{m:jobs.rate}}\n\n> 引一句 {{m:jobs.part}}\n\n\
        | 指标 | 值（%） | 元 |\n| --- | --- | --- |\n| 失业 | {{m:jobs.rate|值}} | {{m:income_mean\\|值}} |\n| p | {{m:edu.p_value|值}} | {{m:sex.p|值}} |\n| 码 | `{{m:jobs.rate\\|值}}` | {{m:jobs.rate}} |\n\n\
        ![图一 失业率 {{m:jobs.rate}}](images/a.png)\n\n公式 $x = {{m:half}}$。\n\n带注[^n]。\n\n[^n]: 注里的 {{m:half}}。\n";
    let (_tmp, studio, dir) = report("metrics-fill", chapter);
    put(&dir.join("参考文献.md"), "[@a] 著录甲\n");
    fs::create_dir(dir.join("images")).unwrap();
    fs::write(dir.join("images/a.png"), engine_word::samples::png_image(40, 20, None)).unwrap();
    let out = run(&studio);
    let got = lines(&studio, &out);
    for text in [
        "失业率 5.34%",
        "全市失业率为 5.34%，平均收入 52,341 元 [1]，常住 3.56万人[1]。",
        "52,341 元 和 52,341，舍入 1.01，负数 -3.3，教育显著（p = 0.023），性别 p < 0.001。",
        "原样 5 <b>*星*</b> [@x] $y$。转义 {{m:income_mean}}。",
        "代码 {{m:income_mean|值}}，链接 3.56万人。",
        "{{m:income_mean}} a_b {{m:jobs.rate|值}}",
        "一项 5.34%", "引一句 61.3%",
        "5.34", "52,341", "0.023", "<0.001", "{{m:jobs.rate|值}}", "5.34%",
        "图一 失业率 5.34%",
    ] {
        has(&got, text);
    }
    let doc = Document::open(&fs::read(studio.root.join(&out.path)).unwrap()).unwrap();
    let rels = doc.package().get_str("word/_rels/document.xml.rels").unwrap();
    assert!(rels.contains("income_mean"), "{rels}");
    assert!(doc.package().get_str("word/footnotes.xml").unwrap().contains("1.01"));
    // 公式里的只提醒
    assert_eq!(out.reminders.len(), 1, "{:?}", out.reminders);
    assert!(out.reminders[0].contains("01.md 第 ") && out.warnings.contains(&out.reminders[0]));

    let record = record::load(&dir).unwrap().unwrap();
    let data = record.get(1).unwrap().data.clone().unwrap();
    assert_eq!(data.path, "Projects/study/outputs/metrics.json");
    assert_eq!(data.sha256, zotero_import::util::sha256_hex(METRICS.as_bytes()));
    assert_eq!(data.filled["jobs.rate"], "5.34%");
    assert_eq!(data.filled["jobs.rate|值"], "5.34");
    assert_eq!(data.filled["sex.p|值"], "<0.001");
    // 公式、代码、转义里的不算填过；`half` 在正文里填过
    assert_eq!(data.filled.len(), 13, "{:?}", data.filled);
}

/// `<网址>` 显示的字就是地址，里面的不填；转义的方括号不是引用
#[test]
fn bare_addresses_stay_and_escaped_brackets_are_not_citations() {
    let (_tmp, studio, _) = report("metrics-autolink", "# 一\n\n见 <https://example.com/{{m:income_mean}}>。\n\n\\[@示例, {{m:jobs.rate}}]\n");
    let text = lines(&studio, &run(&studio)).join("\n");
    assert!(text.contains("https://example.com/{{m:income_mean}}"), "{text}");
    assert!(text.contains("[@示例, 5.34%]"), "{text}");
}

#[test]
fn every_bad_placeholder_is_listed_and_nothing_is_written() {
    let (_tmp, studio, dir) = report("metrics-bad", "# 甲\n\n{{m:nope}} 和 {{m:jobs.rate|百分}}。\n\n| a |\n| --- |\n| {{m:gone.key|值}} |\n\n{{ m:half }}、{{m：half}}、{{m:half。\n\n{{m:fake}} [@a, {{m:half}}]\n");
    put(&dir.join("参考文献.md"), "[@a] 著录 {{m:half}}\n");
    put(&dir.join("大纲.md"), "---\ntitle: \"{{m:half}}\"\n数据: Projects/study/outputs/metrics.json\n---\n- [一](01.md)\n");
    let issues = problems(&studio, TEMPLATE);
    let got: Vec<_> = issues.iter().map(|p| (p.file.as_str(), p.line, p.kind, p.key.as_deref())).collect();
    assert_eq!(got, [
        ("01.md", 3, "placeholder", Some("nope")), ("01.md", 3, "placeholder", None),
        ("01.md", 7, "placeholder", Some("gone.key")),
        ("01.md", 9, "placeholder", None), ("01.md", 9, "placeholder", None), ("01.md", 9, "placeholder", None),
        ("01.md", 11, "simulated", Some("fake")), ("01.md", 11, "placeholder", None),
        ("参考文献.md", 1, "placeholder", None), ("大纲.md", 2, "placeholder", None),
    ], "{issues:#?}");
    no_output(&dir);
    // 核对列的是同一批
    let checked = check(&studio);
    assert_eq!(checked.total, got.len(), "{:#?}", checked.findings);
    assert_eq!((checked.counts["placeholder"], checked.counts["simulated"]), (9, 1));

    put(&dir.join("大纲.md"), "- [一](01.md)\n");
    put(&dir.join("01.md"), "# 甲\n\n{{m:half}}\n");
    fs::remove_file(dir.join("参考文献.md")).unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert!(issues.len() == 1 && issues[0].message.contains("没写「数据」"), "{issues:?}");
    // 没写「数据」、没有占位符：照旧排，记录里没有数据
    put(&dir.join("01.md"), "# 甲\n\n失业率为 5.43%。\n");
    let out = run(&studio);
    assert!(out.notices.is_empty() && out.reminders.is_empty());
    assert!(!fs::read_to_string(dir.join(".pith/record.json")).unwrap().contains("\"data\""));
    let checked = check(&studio);
    assert_eq!((checked.total, checked.data.is_none()), (0, true));
    assert!(checked.text().contains("没有数据可对"));
}

#[test]
fn data_is_configuration_not_a_field() {
    let (_tmp, studio, dir) = report("metrics-config", "# 甲\n\n{{m:half}}\n");
    let mut issues = Vec::new();
    let model = layout::manuscript(&studio, &DataScope::studio_only(&studio), &dir.canonicalize().unwrap(), NAME,
        &BTreeMap::new(), &mut BTreeMap::new(), &mut issues);
    assert!(issues.is_empty(), "{issues:?}");
    assert!(!model.fields.contains_key("数据"));
    assert_eq!(layout::outline_values(&dir.canonicalize().unwrap()), ["就业"]);
    for (value, count) in [("", 0), ("[a, b]", 1), ("12", 1)] {
        put(&dir.join("大纲.md"), &format!("---\ntitle: 就业\n数据: {value}\n---\n- [一](01.md)\n"));
        put(&dir.join("01.md"), "# 甲\n\n正文。\n");
        let checked = check(&studio);
        assert_eq!(checked.total, count, "{value}: {:?}", checked.findings);
        assert!(checked.findings.iter().all(|f| (f.kind, f.file.as_str(), f.line) == ("data", "大纲.md", 3)));
    }
}

#[test]
fn broken_data_files_name_every_key() {
    let (_tmp, studio, dir) = report("metrics-broken", "# 甲\n\n{{m:half}} {{m:other}}\n");
    let file = studio.root.join("Projects/study/outputs/metrics.json");
    put(&file, "{\"schema\": 1, \"metrics\": {\n\"half\": {\"value\": 1},\n\"half\": {\"value\": 2},\n\"Bad\": {\"value\": 1}\n}}");
    let issues = problems(&studio, TEMPLATE);
    // 数据坏了就不再逐处报占位符
    assert_eq!(issues.iter().map(|p| (p.file.as_str(), p.line, p.kind)).collect::<Vec<_>>(),
        [("Projects/study/outputs/metrics.json", 3, "data"), ("Projects/study/outputs/metrics.json", 4, "data")], "{issues:?}");
    fs::remove_file(&file).unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!((issues.len(), issues[0].file.as_str(), issues[0].line), (1, "大纲.md", 3));
    no_output(&dir);
}

#[test]
fn data_paths_stay_in_the_studio_or_a_registered_project() {
    use std::os::unix::fs::symlink;
    let (tmp, studio, dir) = report("metrics-paths", "# 甲\n\n{{m:half}}\n");
    let home = tmp.join("home").to_path_buf();
    let base = tmp.canonicalize().unwrap();
    for folder in ["home/Work/study", "home/Work/other", "home/Zotero/x", "home/Work/study/.pith", "app"] {
        put(&base.join(folder).join("metrics.json"), METRICS);
    }
    let root = studio.root.canonicalize().unwrap();
    put(&root.join(".pith/metrics.json"), METRICS);
    put(&root.join("Projects/study/.pith/metrics.json"), METRICS);
    fs::create_dir_all(root.join("Projects/study/folder")).unwrap();
    symlink(base.join("home/Work/other/metrics.json"), root.join("Projects/study/link.json")).unwrap();
    symlink(base.join("home/Work/other"), root.join("Projects/study/linked")).unwrap();
    symlink(base.join("home/Work/other/metrics.json"), base.join("home/Work/study/link.json")).unwrap();
    symlink(base.join("home/Work/other"), base.join("home/Work/moved")).unwrap();
    let study = base.join("home/Work/study").to_string_lossy().into_owned();
    let folders = vec![study.clone(), base.join("home/Work/moved").to_string_lossy().into_owned(), base.join("home/Zotero/x").to_string_lossy().into_owned()];
    let scope = |cloud: bool| DataScope::new(Fence::new(&home, &base.join("app"), &studio.root), if cloud { Vec::new() } else { folders.clone() }, cloud);
    let read = |path: &str, cloud: bool| scope(cloud).read(&studio, path);

    for ok in ["Projects/study/outputs/metrics.json", &format!("{study}/metrics.json"), "~/Work/study/metrics.json"] {
        assert_eq!(read(ok, false).unwrap(), METRICS.as_bytes(), "{ok}");
    }
    let inside = root.join("Projects/study/outputs/metrics.json").to_string_lossy().into_owned();
    for (bad, needle) in [
        ("Projects/study/.pith/metrics.json", "不能指到"),
        (".pith/metrics.json", "不能指到"),
        ("Projects/study/link.json", "不能指到"),
        ("Projects/study/linked/metrics.json", "不能指到"),
        ("../home/Work/study/metrics.json", ".."),
        ("Projects/./study/outputs/metrics.json/../metrics.json", ".."),
        ("Projects/study/folder", "指到一个文件"),
        ("Projects/none.json", "找不到"),
        (inside.as_str(), "写成 Projects/study/outputs/metrics.json"),
        // 没登记的、登记以后换成链接的、链接指出去的、项目自己的 .pith、Zotero
        ("~/Work/other/metrics.json", "不在 Pith 的项目文件夹里"),
        ("~/Work/moved/metrics.json", "不在 Pith 的项目文件夹里"),
        ("~/Work/study/link.json", "不在 Pith 的项目文件夹里"),
        ("~/Work/study/.pith/metrics.json", "不能指到"),
        ("~/Zotero/x/metrics.json", "不能指到"),
        ("~/Work/study/none.json", "找不到"),
    ] {
        let error = read(bad, false).unwrap_err();
        assert!(error.contains(needle), "{bad}：{error}");
    }
    // 云端只认 Studio 里的
    assert!(read("Projects/study/outputs/metrics.json", true).is_ok());
    assert!(read("~/Work/study/metrics.json", true).unwrap_err().contains("云端"));
    // 太大的不读
    fs::write(root.join("Projects/big.json"), vec![b' '; 4 * 1024 * 1024 + 1]).unwrap();
    assert!(read("Projects/big.json", false).unwrap_err().contains("太大"));

    // 从大纲走一遍：登记过的排得出来，记的是大纲里写的路径
    put(&dir.join("大纲.md"), "---\n数据: ~/Work/study/metrics.json\n---\n- [一](01.md)\n");
    let run = |cloud| typeset_inner(&studio, &scope(cloud), NAME, TEMPLATE, &Cancel::new(), &templates::NATIVE, |_, _| Ok(()));
    assert!(matches!(run(true), Err(Rejected::Problems(p)) if p[0].kind == "data"));
    run(false).unwrap();
    assert_eq!(record::load(&dir).unwrap().unwrap().versions[0].data.as_ref().unwrap().path, "~/Work/study/metrics.json");
}

#[test]
fn hand_written_numbers_are_reminders_not_errors() {
    let (_tmp, studio, _dir) = report("metrics-remind", "# 甲\n\n失业率为 5.43%。\n\n劳动参与率为 61.3%。\n\n失业率为 61.3%。\n\n在表 3 和 2023 年，见 [@a]。\n");
    put(&studio.root.join("Reports").join(NAME).join("参考文献.md"), "[@a] 著录甲\n");
    let out = run(&studio);
    assert_eq!(out.reminders.len(), 4, "{:?}", out.reminders);
    assert_eq!(out.notices, out.reminders);
    assert!(out.reminders[0].contains("3 处") && out.reminders[0].contains("pith_report_check"));
    assert!(out.reminders[1].starts_with("01.md:3：这里说的是失业率"));
    has(&lines(&studio, &out), "失业率为 5.43%。");
    let checked = check(&studio);
    let got: Vec<_> = checked.findings.iter().map(|f| (f.kind, f.line, f.key.as_deref().unwrap())).collect();
    assert_eq!(got, [("miscopied", 3, "jobs.rate"), ("unbound", 5, "jobs.part"), ("swapped", 7, "jobs.rate")]);

    // 条数封顶，总数照给
    let many = "失业率为 5.43%。\n\n".repeat(130);
    put(&studio.root.join("Reports").join(NAME).join("01.md"), &format!("# 甲\n\n{many}见 [@a]。\n"));
    let out = run(&studio);
    assert!(out.reminders.len() == 6 && out.reminders[0].contains("130 处"));
    let checked = check(&studio);
    assert!(checked.truncated && checked.total == 130 && checked.findings.len() == 100);
}

#[test]
fn changed_data_shows_up_as_an_outdated_word() {
    let (_tmp, studio, dir) = report("metrics-outdated", "# 甲\n\n{{m:jobs.rate}}、{{m:jobs.rate|值}}、{{m:half}}、{{m:pop}}\n");
    run(&studio);
    let checked = check(&studio);
    assert_eq!((checked.total, checked.version, checked.data.as_deref()), (0, Some(1), Some("Projects/study/outputs/metrics.json")));
    let file = studio.root.join("Projects/study/outputs/metrics.json");
    // 空白变了、没填过的键变了：不算
    put(&file, &METRICS.replace("0.6127", "0.7 "));
    assert_eq!(check(&studio).total, 0);
    put(&file, &METRICS.replace("0.0534", "0.0612").replace("\"half\"", "\"half2\""));
    put(&dir.join("01.md"), "# 甲\n\n{{m:jobs.rate}}\n");
    let checked = check(&studio);
    let got: Vec<_> = checked.findings.iter().map(|f| (f.kind, f.key.as_deref().unwrap(), f.expect.as_deref())).collect();
    assert_eq!(got, [("outdated", "half", None), ("outdated", "jobs.rate", Some("6.12%")), ("outdated", "jobs.rate", Some("6.12"))]);
    assert_eq!(checked.findings[1].file, format!("{NAME}-v1.docx"));
    assert!(checked.findings[1].message.contains("「5.34%」") && checked.text().contains("[旧数据]"));
    // 站主另存的 v2 没有记录：比的是 v1 填的数
    fs::copy(dir.join(format!("{NAME}-v1.docx")), dir.join(format!("{NAME}-v2.docx"))).unwrap();
    let checked = check(&studio);
    assert_eq!((checked.version, checked.total), (Some(2), 3));
    // 重排以后就对上了
    run(&studio);
    assert_eq!(check(&studio).total, 0);
}

#[test]
fn checking_never_touches_the_folder() {
    let (tmp, studio, dir) = report("metrics-readonly", "# 甲\n\n失业率为 5.43%，{{m:half}}。\n");
    let before = tree(&tmp);
    assert_eq!(check(&studio).total, 1);
    assert!(!studio.root.join(".pith").exists() && !dir.join(".pith").exists());
    assert_eq!(tree(&tmp), before);

    run(&studio);
    let record = dir.join(".pith/record.json");
    for bad in ["{\"versions\": [", "7"] {
        fs::write(&record, bad).unwrap();
        let before = tree(&tmp);
        let checked = check(&studio);
        assert!(checked.notices.iter().any(|n| n.contains("版本记录坏了")), "{:?}", checked.notices);
        assert_eq!(checked.version, None);
        assert_eq!(tree(&tmp), before);
        assert!(!dir.join(".pith/record.json.bad").exists());
    }
    assert!(matches!(check::run(&studio, &DataScope::studio_only(&studio), "没有", 0), Err(Rejected::Missing)));
    assert!(matches!(check::run(&studio, &DataScope::studio_only(&studio), "../x", 0), Err(Rejected::Invalid)));
}

#[test]
fn records_from_before_data_still_read() {
    let (_tmp, studio, dir) = report("metrics-old-record", "# 甲\n\n{{m:half}}\n");
    run(&studio);
    let path = dir.join(".pith/record.json");
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    json["versions"][0].as_object_mut().unwrap().remove("data").unwrap();
    fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    assert_eq!(record::peek(&dir).unwrap().unwrap().versions[0].data, None);
    let checked = check(&studio);
    assert_eq!((checked.total, checked.version), (0, None));
    assert_eq!(run(&studio).version, 2);
    let record = record::load(&dir).unwrap().unwrap();
    assert!(record.get(1).unwrap().data.is_none() && record.get(2).unwrap().data.is_some());
    // 记录没了，从留底补出来的那版没有数据
    fs::remove_file(&path).unwrap();
    assert_eq!(run(&studio).version, 3);
    let record = record::load(&dir).unwrap().unwrap();
    assert!(record.get(3).unwrap().data.is_some());
    assert!(record.versions.iter().filter(|v| v.version < 3).all(|v| v.data.is_none()));
}

/// 排不进 Word 的字不能悄悄没了：表格多出来的格子、图题里的公式和脚注
#[test]
fn text_word_would_lose_is_sent_back() {
    let (_tmp, studio, dir) = report("metrics-dropped", "|指标|值|\n|---|---|\n|失业率|{{m:jobs.rate}}|补充 {{m:fake}} 999 |\n|甲|乙||\n|甲 \\| 乙|`a\\|b`|\n");
    let found = problems(&studio, TEMPLATE);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].line == 3 && found[0].message.contains("补充 {{m:fake}} 999"), "{found:#?}");
    no_output(&dir);
    assert!(check(&studio).text().contains("补充 {{m:fake}} 999"));

    fs::write(dir.join("a.png"), engine_word::samples::png_image(40, 20, None)).unwrap();
    put(&dir.join("01.md"), "![回归 $R^2$ 为 {{m:half}}](a.png)\n\n![趋势[^n]](a.png)\n\n[^n]: 注。\n");
    let found: Vec<_> = problems(&studio, TEMPLATE).into_iter().map(|p| (p.line, p.kind, p.message)).collect();
    assert!(matches!(&found[..], [(1, "image", math), (3, "image", note)] if math.contains("$R^2$") && note.contains("[^n]")), "{found:#?}");

    // 被切断的公式、没认成表格的表格：各说一次。代码里的、写成 `\$` 的、认出来的不说
    put(&dir.join("01.md"), "$$\na\n- b\n$$\n\n- 条目\n| 甲 | 乙 |\n|---|---|\n| 1 | 2 |\n\n|丙|丁|\n|---|---|---|\n|3|4|\n");
    let found: Vec<_> = problems(&studio, TEMPLATE).into_iter().map(|p| (p.line, p.message)).collect();
    assert!(matches!(&found[..], [(1, a), (8, b), (12, c)] if a.contains("公式") && b.contains("表格") && c.contains("表格")), "{found:#?}");
    put(&dir.join("01.md"), "$$\na = b\n$$\n\n行内 $$x$$ 的。\\$\\$ 是字。`$$`\n\n```\n$$\n|a|b|\n|---|---|\n```\n\n|丙|丁|\n|---|---|\n|3|4|\n\n甲 | 乙\n");
    run(&studio);
    // 用短横线表示缺的值，照样是认出来的表格，在引用、列表、脚注里也一样
    put(&dir.join("01.md"), "|甲|乙|\n|---|---|\n| - | - |\n|1|2|\n\n> |甲|乙|\n> |---|---|\n> |--|--|\n\n- 条目\n\n  |甲|乙|\n  |---|---|\n  | - | - |\n\n价 \\$$5。[^n]\n\n[^n]: 注。\n\n    |甲|乙|\n    |---|---|\n    | - | - |\n");
    run(&studio);
}

/// 图题里挂了脚注，图不管怎么写都会变成一串字：引用式的、图题跨行的也退回；图题外的脚注不算
#[test]
fn a_footnote_in_any_caption_is_sent_back() {
    let (_tmp, studio, dir) = report("metrics-caption-notes", "");
    fs::write(dir.join("a.png"), engine_word::samples::png_image(40, 20, None)).unwrap();
    let write = |body: &str| put(&dir.join("01.md"), &format!("{body}\n\n[img]: a.png\n\n[^a]: 说明。\n\n[^b]: 又一条。\n"));
    for (body, expected) in [
        ("![图注[^a]][img]", &[(1, "[^a]")][..]),
        ("![图注[^a]\n续文](a.png)", &[(1, "[^a]")]),
        ("![图注\n续[^a]文\n[又]续[^b]][img]", &[(2, "[^a]"), (3, "[^b]")]),
        ("> ![图注[^a]\n> 续文][img]", &[(1, "[^a]")]),
        ("前文[^b]。![图注[^a]](a.png)", &[(1, "[^a]")]),
    ] {
        write(body);
        let found: Vec<_> = problems(&studio, TEMPLATE).into_iter().map(|p| (p.line, p.kind, p.message)).collect();
        assert!(found.len() == expected.len() && found.iter().zip(expected).all(|((line, kind, message), (at, note))|
            line == at && *kind == "image" && message.contains("挂不了脚注") && message.contains(note)), "{body}\n{found:#?}");
    }
    for body in ["![图注][img]\n\n正文[^a]，见[链接](https://example.org)[^b]。", "真的![见注[^a]]，再看[链接](https://example.org)。", "真的![见注[^a]][^b]", "数组[甲[^a]](见下)"] {
        write(body);
        run(&studio);
    }
    // 链接的文字也一样，整条链接会变成一串字
    for link in ["(https://example.org)", "[Data Site]", "(data.html)", "(docs/data.html#sec)", "(.gitignore)", "(data.csv?raw=1)", "[单子]", "(../附录.md \"附录\")"] {
        write(&format!("前文。\n\n见[说明[^a]]{link}[^b]。\n\n[data  site]: https://example.org\n\n- [单子]: https://example.org"));
        let found: Vec<_> = problems(&studio, TEMPLATE).into_iter().map(|p| (p.line, p.kind, p.message)).collect();
        assert!(found.len() == 1 && found[0].0 == 3 && found[0].1 == "layout" && found[0].2.contains("链接的文字里挂不了脚注 [^a]"), "{link} {found:#?}");
    }
    // 括号里是普通的字，代码块里的不是地址
    for link in ["(.05 ≤ p < .10)", "(见下)", "[乙]"] {
        write(&format!("前文。\n\n见甲组[甲[^a]]{link}[^b]。\n\n```\n[乙]: https://example.org\n```"));
        run(&studio);
    }
}

/// 图题里有占位符、引用时，旁边的实体照样是那个字
#[test]
fn a_caption_with_a_value_keeps_the_words_around_it() {
    let (_tmp, studio, dir) = report("metrics-caption", "![A&amp;B 的 R² 为 {{m:half}} &lt; 2，见 [@a]](a.png)");
    put(&dir.join("参考文献.md"), "[@a] 甲文献。\n");
    fs::write(dir.join("a.png"), engine_word::samples::png_image(40, 20, None)).unwrap();
    let out = run(&studio);
    let shown = lines(&studio, &out);
    assert!(shown.iter().any(|line| line.contains("A&B 的 R² 为 1.01 < 2，见[1]")), "{shown:#?}");
}
