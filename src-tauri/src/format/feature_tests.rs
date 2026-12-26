//! 规范里后加的几样各走一遍「规范 → 计划 → 应用 → 核对」：全文字数、四线表和合计线、脚注分隔线、表注、编号公式、
//! 目录、双面对称页边距，以及一步排完的 `extra`、`draft`。

use std::path::{Path, PathBuf};

use engine_word::package::Package;
use engine_word::samples as fixture;
use serde_json::{Value, json};

use super::auto_tests::{BIG, BODY, CENTER, SECT, p, thesis};
use super::extract::{RawRequirement, assemble, validate_requirements};
use super::store;
use super::tests::{direct_ctx, make_studio, sample_docs, sample_spec, save_reqs, w_attr, with_paragraphs, write_thesis};
use super::tools::{self, ToolErr, ToolOut};

/// 一条自动要求带这几个设置，另带几条只检查的
fn spec_of(settings: Value, checks: &[Value]) -> Vec<super::extract::Requirement> {
    let quote = json!([{ "doc": "R1", "quote": "论文一律用 A4 纸打印" }]);
    let mut raw = vec![json!({ "id": "A1", "group": "新的", "text": "几样新设置", "sources": quote, "certainty": "explicit", "handling": "auto", "settings": settings })];
    for (i, c) in checks.iter().enumerate() {
        raw.push(json!({ "id": format!("C{}", i + 1), "group": "检查", "text": "检查", "sources": quote, "certainty": "explicit", "handling": "check", "check": c }));
    }
    let raw: Vec<RawRequirement> = serde_json::from_value(json!(raw)).unwrap();
    validate_requirements(raw, &sample_docs()).unwrap()
}

fn apply(name: &str, pkg: Package, settings: Value, checks: &[Value], more: Value) -> Result<(ToolOut, Option<Package>, String), ToolErr> {
    let (_dir, studio, data) = make_studio(name);
    save_reqs(&studio, "规范", spec_of(settings, checks));
    let thesis = write_thesis(&studio.projects(), "论文.docx", pkg);
    let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
    let ctx = direct_ctx(&studio, &data, &resolve);
    let mut args = json!({ "thesis": thesis, "spec": "规范" });
    args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let out = tools::apply_plan(&args, &ctx)?;
    let read = |key: &str| std::fs::read(Path::new(out.data[key].as_str().unwrap())).unwrap();
    let pkg = Package::read(&read("outputPath")).unwrap();
    let report = String::from_utf8(read("reportPath")).unwrap();
    Ok((out, Some(pkg), report))
}

fn applied(name: &str, pkg: Package, settings: Value, checks: &[Value], more: Value) -> (ToolOut, Package, String) {
    let (out, pkg, report) = apply(name, pkg, settings, checks, more).unwrap();
    assert_eq!(out.data["fidelityProblems"], 0, "{report}");
    assert_eq!(out.data["specFailed"], 0, "{report}");
    (out, pkg.unwrap(), report)
}

fn set(target: &str, prop: &str, value: impl Into<Value>) -> Value {
    json!({ "target": target, "prop": prop, "value": value.into() })
}

/// 段落文字里含 `text` 的那段在第几段（0 起）
fn at(pkg: &Package, text: &str) -> usize {
    engine_word::outline::read(pkg).unwrap().paragraphs.iter().position(|p| p.text.contains(text)).unwrap()
}

#[test]
fn whole_document_words_are_counted_like_word() {
    let checks = [json!({ "kind": "word_count", "min": "100" }), json!({ "kind": "word_count", "max": "100" }), json!({ "kind": "word_count" })];
    let (out, _, report) = apply("format-words", fixture::build_extras(), json!([set("body", "size", "12pt")]), &checks, json!({})).unwrap();
    let c = &out.data["checks"];
    assert_eq!((c[0]["value"].as_str(), c[0]["ok"].as_bool()), (Some("204 字"), Some(true)), "和 Word 自己数的一样");
    assert_eq!(c[1]["ok"], false);
    assert_eq!(c[2]["ok"], Value::Null, "没写范围的只报数");
    assert_eq!(out.data["specFailed"], 1);
    assert_eq!(out.data["specUnchecked"], 1);
    assert!(!report.contains("全部符合"));
    assert!(report.contains("**结论：未通过**"));
    assert!(report.contains("1 项不符") && report.contains("1 项未核对"));
}

#[test]
fn total_rows_get_a_fourth_line() {
    let row_top = |pkg: &Package, text: &str| with_paragraphs(pkg, |ps| {
        let cell = ps[at(pkg, text)].parent().unwrap();
        w_attr(cell, &["tcBorders", "top"], "sz")
    });
    let four = json!([set("table", "four_line", true), set("table", "four_line_rule", "0.75pt")]);
    let (_, pkg, report) = applied("format-four", fixture::build_extras(), four.clone(), &[], json!({}));
    assert_eq!(row_top(&pkg, "合计").as_deref(), Some("6"), "合计行上面一条 0.75 磅的线");
    assert!(report.contains("四线表"), "{report}");
    // 只写四线表，三线表跟着开
    assert!(assemble("规范", &spec_of(four, &[])).spec.structure.three_line_tables == Some(true));
    // 旧规范只有三线表：合计行没有线
    let (_, pkg, _) = applied("format-three", fixture::build_extras(), json!([set("table", "three_line", true)]), &[], json!({}));
    assert!(row_top(&pkg, "合计").is_none_or(|s| s == "0"));
    // 合计行叫别的名字
    let mut renamed = fixture::build_extras();
    let xml = renamed.get_str("word/document.xml").unwrap().replace(">合计<", ">全体<");
    renamed.set("word/document.xml", xml.into_bytes());
    let named = json!([set("table", "four_line", true), set("table", "total_labels", "全体、小计")]);
    let (_, pkg, _) = applied("format-total", renamed, named, &[], json!({}));
    assert!(row_top(&pkg, "全体").is_some_and(|s| s != "0"));
}

#[test]
fn footnote_separator_is_drawn_to_length() {
    let line = json!([set("footnote_separator", "length", "5cm"), set("footnote_separator", "width", "0.5pt")]);
    let (_, pkg, report) = applied("format-separator", fixture::build_extras(), line, &[], json!({}));
    let notes = pkg.get_str("word/footnotes.xml").unwrap();
    assert!(notes.contains("w:pBdr"), "{notes}");
    assert!(report.contains("脚注分隔线"), "{report}");
    // 旧规范不写：脚注部件里的分隔线原样
    let (_, pkg, _) = applied("format-separator-none", fixture::build_extras(), json!([set("body", "size", "12pt")]), &[], json!({}));
    assert!(!pkg.get_str("word/footnotes.xml").unwrap().contains("w:pBdr"));
}

#[test]
fn only_notes_right_below_a_table_are_table_notes() {
    let note = json!([set("table_note", "size", "9pt"), set("table_note", "align", "left"), set("body", "size", "12pt"), set("body", "align", "both")]);
    let (_, pkg, _) = applied("format-note", fixture::build_extras(), note, &[], json!({}));
    let o = engine_word::outline::read(&pkg).unwrap();
    let (near, far) = (&o.paragraphs[at(&pkg, "注：数据为虚构")], &o.paragraphs[at(&pkg, "注：这一条不紧跟")]);
    assert_ne!(near.style, far.style, "紧跟表格的才是表注");
    assert_eq!(far.style, "Pith Body");
}

#[test]
fn numbered_equations_are_centered_and_pushed_right() {
    let eq = json!([set("equation", "number_right", true), set("body", "align", "both"), set("body", "first_line_indent", "2"), set("body", "size", "12pt")]);
    let skip = engine_word::outline::read(&fixture::build_extras()).unwrap().paragraphs.iter().find(|p| p.text.contains("（1.4）")).unwrap().index;
    let (_, pkg, report) = applied("format-equation", fixture::build_extras(), eq, &[], json!({ "draft": { "layout": { "skip_equations": [skip] } } }));
    with_paragraphs(&pkg, |ps| {
        let tabs = |n: usize| ps[n].descendants().filter(|x| x.has_tag_name((engine_word::NS_W, "tab")) && x.attribute((engine_word::NS_W, "val")) == Some("right")).count();
        assert!(tabs(at(&pkg, "（1.1）")) > 0, "编号靠右的制表位");
        assert_eq!(tabs(skip - 1), 0, "计划里排除的不动");
    });
    assert!(report.contains("编号公式"), "{report}");
}

/// 把 `text` 所在那段的 XML 换一换
fn edit_paragraph(pkg: &mut Package, text: &str, change: impl Fn(&str) -> String) {
    let xml = pkg.get_str("word/document.xml").unwrap();
    let hit = xml.find(text).unwrap();
    let from = xml[..hit].rfind("<w:p>").unwrap();
    let to = hit + xml[hit..].find("</w:p>").unwrap();
    pkg.set("word/document.xml", format!("{}{}{}", &xml[..from], change(&xml[from..to]), &xml[to..]).into_bytes());
}

/// 引擎排完、清过直接格式的包，和核对用的那一份
fn cleaned(pkg: &Package, settings: Value) -> (Package, super::paragraphs::DirectFormatting) {
    let mut assembled = assemble("规范", &spec_of(settings, &[]));
    let d = &mut assembled.spec.direct_formatting;
    (d.strip_paragraph_spacing, d.strip_fonts, d.strip_sizes, d.strip_colors) = (false, false, false, false);
    let plan = super::planner::Draft::default().to_plan("计划").unwrap();
    let mut after = pkg.clone();
    engine_word::format::apply_with_plan(&mut after, &assembled.spec, &plan).unwrap();
    let outline = engine_word::outline::read(pkg).unwrap();
    let direct = super::paragraphs::DirectFormatting::apply(pkg, &mut after, &outline, &plan, &assembled, &Default::default(), &Default::default()).unwrap();
    (after, direct)
}

/// 编号公式段：引擎只写对齐、缩进、制表位；段距和字照别的段清理和核对，直接居中不算有意排的
#[test]
fn numbered_equations_are_cleaned_and_checked_like_other_paragraphs() {
    let mut pkg = fixture::build_extras();
    edit_paragraph(&mut pkg, "（1.1）", |p| {
        let p = p.replace(r#"<w:jc w:val="center"/>"#, r#"<w:spacing w:before="240" w:line="480" w:lineRule="auto"/><w:jc w:val="center"/>"#);
        let run = p.rfind("<w:r>").unwrap() + "<w:r>".len();
        format!(r#"{}<w:rPr><w:color w:val="1F4E79"/><w:sz w:val="18"/></w:rPr>{}"#, &p[..run], &p[run..])
    });
    let settings = json!([set("equation", "number_right", true), set("body", "size", "12pt"), set("body", "line_spacing", "1.5")]);
    let (out, _, report) = applied("format-equation-direct", pkg.clone(), settings.clone(), &[], json!({}));
    assert!(!out.text.contains("未核对"), "{report}");
    let (after, direct) = cleaned(&pkg, settings);
    let n = at(&after, "（1.1）");
    with_paragraphs(&after, |ps| {
        assert_eq!(w_attr(ps[n], &["pPr", "spacing"], "line"), None, "规范规定了行距，旧的去掉");
        assert_eq!(w_attr(ps[n], &["pPr", "spacing"], "before").as_deref(), Some("240"), "没规定的留着");
        assert_eq!(w_attr(ps[n], &["rPr", "sz"], "val"), None, "规范规定了字号，旧的去掉");
        assert_eq!(w_attr(ps[n], &["rPr", "color"], "val").as_deref(), Some("1F4E79"));
    });
    let (problems, check, _) = direct.verify(&pkg, &after).unwrap();
    assert!(problems.is_empty() && check.ok, "{problems:?} {}", check.detail);
    for (lost, what) in [(r#" w:before="240""#, "spacing"), (r#"<w:color w:val="1F4E79"/>"#, "color")] {
        let mut bad = after.clone();
        let xml = bad.get_str("word/document.xml").unwrap();
        assert!(xml.contains(lost));
        bad.set("word/document.xml", xml.replacen(lost, "", 1).into_bytes());
        let (problems, _, _) = direct.verify(&pkg, &bad).unwrap();
        assert!(problems.iter().any(|p| p.detail.contains(&format!("第 {} 段", n + 1)) && p.detail.contains(what)), "{problems:?}");
    }
}

/// 手打点线、中间有字的公式：引擎删了空白和点线，run 仍要对得上
#[test]
fn every_kind_of_numbered_equation_is_checked() {
    let settings = json!([set("equation", "number_right", true), set("body", "size", "12pt")]);
    let mut pkg = fixture::build_equations();
    let xml = pkg.get_str("word/document.xml").unwrap().replace(r#"<w:r><w:t xml:space="preserve">"#, r#"<w:r><w:rPr><w:sz w:val="18"/></w:rPr><w:t xml:space="preserve">"#);
    pkg.set("word/document.xml", xml.into_bytes());
    let (after, direct) = cleaned(&pkg, settings);
    let (problems, check, _) = direct.verify(&pkg, &after).unwrap();
    assert!(problems.is_empty() && check.ok, "{problems:?} {}", check.detail);
}

/// 脚注分隔线：引擎只写边框和缩进，行距丢了要报；没让改的接续分隔线，丢了什么都要报
#[test]
fn separators_are_only_exempt_where_the_engine_writes() {
    let mut pkg = fixture::build_extras();
    let notes = pkg.get_str("word/footnotes.xml").unwrap().replace(r#"<w:spacing w:after="0" w:line="240" w:lineRule="auto"/>"#, r#"<w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:ind w:left="100"/>"#);
    pkg.set("word/footnotes.xml", notes.into_bytes());
    let line = json!([set("footnote_separator", "length", "5cm"), set("footnote_separator", "width", "0.5pt"), set("footnote_separator", "continuation", false), set("body", "line_spacing", "1.5")]);
    let (after, direct) = cleaned(&pkg, line);
    let xml = after.get_str("word/footnotes.xml").unwrap();
    let (problems, check, _) = direct.verify(&pkg, &after).unwrap();
    assert!(problems.is_empty() && check.ok, "{problems:?} {}", check.detail);
    assert_eq!(xml.matches(r#"w:line="240""#).count(), 2, "分隔线的行距不跟着正文变");
    let broken = |change: &dyn Fn(&str) -> String| {
        let mut bad = after.clone();
        bad.set("word/footnotes.xml", change(&xml).into_bytes());
        direct.verify(&pkg, &bad).unwrap().0.len()
    };
    let cont = xml.find("continuationSeparator").unwrap();
    assert_eq!(broken(&|x| x.replacen(r#" w:line="240""#, "", 1)), 1, "分隔线");
    assert_eq!(broken(&|x| format!("{}{}", &x[..cont], x[cont..].replacen(r#"<w:ind w:left="100"/>"#, "", 1))), 1, "接续分隔线");
}

/// 声明页在致谢后面、同一节里：声明的字不动，致谢照排；起点写在附录上时附录也照排
#[test]
fn the_statement_page_keeps_its_formatting() {
    let quirky = |text: &str| format!(r#"<w:p><w:pPr><w:spacing w:line="600" w:lineRule="exact"/><w:ind w:firstLine="482"/></w:pPr><w:r><w:rPr><w:sz w:val="21"/></w:rPr><w:t>{text}</w:t></w:r></w:p>"#);
    let title = |text: &str| format!(r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val="32"/></w:rPr><w:t>{text}</w:t></w:r></w:p>"#);
    let settings = json!([set("body", "size", "12pt"), set("body", "line_spacing", "1.5"), set("body", "first_line_indent", "2"), set("heading1", "size", "16pt")]);
    let size = |pkg: &Package, text: &str| with_paragraphs(pkg, |ps| w_attr(ps[at(pkg, text)], &["rPr", "sz"], "val"));
    let pkg = super::auto_tests::thesis(&[title("1 引言"), quirky("正文的一段。"), title("致谢"), quirky("感谢所有人。"), title("原创性声明"), quirky("本人声明如下。")]);
    let (_, after, _) = applied("format-statement", pkg.clone(), settings.clone(), &[], json!({}));
    assert_eq!((size(&after, "正文的一段"), size(&after, "感谢所有人"), size(&after, "本人声明如下")), (None, None, Some("21".into())));
    // 留下的磅值缩进不被正文新带来的「2 字符」盖掉
    let indent = |text: &str, attr: &str| with_paragraphs(&after, |ps| w_attr(ps[at(&after, text)], &["ind"], attr));
    assert_eq!((indent("本人声明如下", "firstLine"), indent("本人声明如下", "firstLineChars")), (Some("482".into()), None));
    assert_eq!((indent("正文的一段", "firstLine"), indent("正文的一段", "firstLineChars")), (None, None));
    // 自己写的计划：正文之后从附录起，附录、致谢照排，只有声明不动
    let pkg = super::auto_tests::thesis(&[title("1 引言"), quirky("正文的一段。"), title("附录A 问卷"), quirky("问卷的一段。"), title("版权使用授权书"), quirky("本人授权如下。"), title("致谢"), quirky("感谢所有人。")]);
    let draft = json!({ "draft": { "paragraph_rules": [{ "pattern": "^附录A 问卷$", "style": "heading1" }], "layout": { "body_start": 1, "back_start": 3 } } });
    let (_, after, _) = applied("format-statement-manual", pkg, settings, &[], draft);
    assert_eq!((size(&after, "问卷的一段"), size(&after, "本人授权如下"), size(&after, "感谢所有人")), (None, Some("21".into()), None));
}

/// 规范关着三线表，这一次要四线表：听这一次的
#[test]
fn an_extra_fourth_line_overrides_three_line_tables_turned_off() {
    let off = json!([set("table", "three_line", false), set("body", "size", "12pt")]);
    let reqs = spec_of(off.clone(), &[]);
    let four = |v: Value| -> Vec<super::extract::Setting> { serde_json::from_value(v).unwrap() };
    let a = super::extract::assemble_with("规范", &reqs, &four(json!([set("table", "four_line", "true")])));
    assert_eq!((a.spec.structure.three_line_tables, a.spec.structure.four_line_tables), (Some(true), Some(true)), "{:?}", a.problems);
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    assert_eq!(a.lines.iter().filter(|l| l.target == "table" && l.prop == "three_line").map(|l| l.value.as_str()).collect::<Vec<_>>().len(), 1);
    // 这一次自己两样都写了、又矛盾的，照旧说明
    let a = super::extract::assemble_with("规范", &reqs, &four(json!([set("table", "four_line", "true"), set("table", "three_line", "false")])));
    assert_eq!(a.spec.structure.four_line_tables, None);
    let (_, _, report) = applied("format-extra-four", fixture::build_extras(), off, &[], json!({ "extra": [set("table", "four_line", "true")] }));
    assert!(report.contains("四线表"), "{report}");
}

/// 没写范围的关键词个数只报数
#[test]
fn keywords_without_a_range_are_only_counted() {
    let checks = [json!({ "kind": "keywords_count" }), json!({ "kind": "keywords_count", "min": "3" })];
    let (out, _, _) = applied("format-keywords", fixture::build_extras(), json!([set("body", "size", "12pt")]), &checks, json!({}));
    assert_eq!((out.data["checks"][0]["ok"].clone(), out.data["checks"][1]["ok"].clone()), (Value::Null, json!(true)));
}

/// 文件名很长时在字的边界截断，排第二份也写得出来
#[test]
fn very_long_names_are_cut_at_a_character() {
    let (_dir, studio, data) = make_studio("format-long-name");
    save_reqs(&studio, "规范", spec_of(json!([set("body", "size", "12pt")]), &[]));
    let name = format!("a{}.docx", "论".repeat(83));
    assert_eq!(name.len(), 255);
    let thesis = write_thesis(&studio.projects(), &name, fixture::build_extras());
    let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
    let ctx = direct_ctx(&studio, &data, &resolve);
    for end in ["论（Pith 排版）.docx", "论（Pith 排版 2）.docx"] {
        let out = tools::apply_plan(&json!({ "thesis": thesis, "spec": "规范" }), &ctx).unwrap();
        assert!(out.data["outputPath"].as_str().unwrap().ends_with(end), "{}", out.data["outputPath"]);
        assert!(Path::new(out.data["reportPath"].as_str().unwrap()).exists());
    }
}

/// `extra` 只对这一次有效：盖过规范、不写回去；`draft` 盖过程序认的；`plan` 和它们不能混用
#[test]
fn one_step_takes_extra_settings_and_a_partial_draft() {
    let (_dir, studio, data) = make_studio("format-once");
    sample_spec(&studio, "示例规范");
    let thesis = write_thesis(&studio.projects(), "论文.docx", super::auto_tests::unstyled());
    let before = std::fs::read(&thesis).unwrap();
    let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
    let ctx = direct_ctx(&studio, &data, &resolve);
    let saved = store::load_spec(&studio, "示例规范").unwrap().0.requirements;
    let run = |more: Value| {
        let mut args = json!({ "thesis": thesis, "spec": "示例规范" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        tools::apply_plan(&args, &ctx)
    };
    let open = |out: &ToolOut| Package::read(&std::fs::read(out.data["outputPath"].as_str().unwrap()).unwrap()).unwrap();

    let out = run(json!({})).unwrap();
    assert_eq!(out.data["fidelityProblems"], 0);
    let unsure = out.data["unsure"].as_array().unwrap();
    assert!(unsure.iter().any(|u| u["text"].as_str().unwrap().starts_with("2.3")) && out.text.contains("没把握"));
    let report = std::fs::read_to_string(out.data["reportPath"].as_str().unwrap()).unwrap();
    assert!(report.contains("## 没把握的"));
    let style = |pkg: &Package, text: &str| engine_word::outline::read(pkg).unwrap().paragraphs[at(pkg, text)].style.to_lowercase();
    let pkg = open(&out);
    assert_eq!((style(&pkg, "第1章 绪论"), style(&pkg, "1.1 研究背景"), style(&pkg, "2.3 跳了号的"), style(&pkg, "本科毕业论文")), ("heading 1".into(), "heading 2".into(), "normal".into(), "normal".into()));

    let out = run(json!({ "extra": [set("heading1", "size", "22pt")], "draft": { "paragraph_rules": [{ "pattern": "^2\\.3 ", "style": "heading2" }] } })).unwrap();
    let pkg = open(&out);
    assert_eq!(style(&pkg, "2.3 跳了号的"), "heading 2");
    let styles = pkg.get_str("word/styles.xml").unwrap();
    let doc = roxmltree::Document::parse(&styles).unwrap();
    let h1 = doc.descendants().find(|n| n.has_tag_name((engine_word::NS_W, "name")) && n.attribute((engine_word::NS_W, "val")).is_some_and(|v| v.eq_ignore_ascii_case("heading 1"))).unwrap().parent().unwrap();
    assert_eq!(w_attr(h1, &["rPr", "sz"], "val").as_deref(), Some("44"));
    let report = std::fs::read_to_string(out.data["reportPath"].as_str().unwrap()).unwrap();
    assert!(report.contains("只对这一次有效"), "{report}");
    assert_eq!(store::load_spec(&studio, "示例规范").unwrap().0.requirements, saved, "规范没有改");
    assert_eq!(std::fs::read(&thesis).unwrap(), before);

    assert!(matches!(run(json!({ "extra": [set("heading1", "size", "很大")] })), Err(ToolErr::Rejected(_))));
    assert!(matches!(tools::apply_plan(&json!({ "plan": "x", "extra": [] }), &ctx), Err(ToolErr::Invalid(_))));
    assert!(matches!(tools::apply_plan(&json!({ "thesis": thesis }), &ctx), Err(ToolErr::Invalid(_))));
}

#[test]
fn a_missing_toc_is_generated_before_the_body() {
    let toc = json!([set("toc_build", "depth", "2"), set("toc_build", "title", "目  录"), set("body", "size", "12pt"), set("body", "align", "both")]);
    let (_, pkg, report) = applied("format-toc", fixture::build_extras(), toc, &[], json!({}));
    let o = engine_word::outline::read(&pkg).unwrap();
    let title = at(&pkg, "目  录");
    assert!(o.paragraphs[title + 1].style.eq_ignore_ascii_case("toc 1"));
    assert!(title < o.paragraphs.iter().position(|p| p.text == "1 引言").unwrap());
    assert!(report.contains("目录"));
}

#[test]
fn mirrored_margins_are_written_to_settings() {
    let (_, pkg, _) = applied("format-mirror", fixture::build_extras(), json!([set("page", "mirror_margins", true)]), &[], json!({}));
    assert!(pkg.get_str("word/settings.xml").unwrap().contains("mirrorMargins"));
}

#[test]
fn a_separator_does_not_own_alignment_or_the_other_runs() {
    let mut pkg = fixture::build_extras();
    let notes = pkg.get_str("word/footnotes.xml").unwrap().replace("<w:separator/>", r#"<w:separator/></w:r><w:r><w:rPr><w:color w:val="FF00AA"/></w:rPr><w:t>甲</w:t>"#)
        .replace(r#"<w:spacing w:after="0" w:line="240" w:lineRule="auto"/>"#, r#"<w:jc w:val="right"/>"#);
    pkg.set("word/footnotes.xml", notes.into_bytes());
    let (after, direct) = cleaned(&pkg, json!([set("footnote_separator", "length", "5cm")]));
    let xml = after.get_str("word/footnotes.xml").unwrap();
    let mut bad = after.clone();
    bad.set("word/footnotes.xml", xml.replacen(r#"<w:jc w:val="right"/>"#, "", 1).into_bytes());
    assert!(!direct.verify(&pkg, &bad).unwrap().0.is_empty());
    bad.set("word/footnotes.xml", xml.replace("<w:t>甲</w:t>", "<w:t>乙</w:t>").into_bytes());
    assert!(direct.verify(&pkg, &bad).unwrap().2 > 0);
}

#[test]
fn toc_preserves_cover_statement_and_unsure_body() {
    let before = super::auto_tests::unstyled();
    let settings = json!([set("toc_build", "depth", "2"), set("toc_build", "lang", "en"), set("body", "size", "11pt")]);
    let (_, pkg, _) = applied("format-toc-frozen", before.clone(), settings, &[], json!({}));
    let old = engine_word::outline::read(&before).unwrap();
    let new = engine_word::outline::read(&pkg).unwrap();
    let toc = at(&pkg, engine_word::lang::Lang::En.contents());
    let body = new.paragraphs.iter().rposition(|p| p.text == "第1章 绪论").unwrap();
    assert!(body > toc);
    let texts = new.paragraphs.iter().take(toc).chain(&new.paragraphs[body..]).map(|p| &p.text);
    assert!(texts.eq(old.paragraphs.iter().map(|p| &p.text)));
    with_paragraphs(&pkg, |ps| {
        for (text, size) in [("学    号", "32"), ("2.3 跳了号的", "24"), ("本人声明", "24")] {
            assert_eq!(w_attr(ps[at(&pkg, text)], &["r","rPr","sz"], "val").as_deref(), Some(size), "{text}");
        }
    });
}

#[test]
fn unsure_keeps_size() {
    let (_, pkg, _) = applied("format-unsure", super::auto_tests::unstyled(), json!([set("body","size",11)]), &[], json!({}));
    with_paragraphs(&pkg, |ps| {
        assert_eq!(w_attr(ps[at(&pkg, "2.3 跳了号的")], &["r","rPr","sz"], "val").as_deref(), Some("24"));
    });
}

#[test]
fn shared_cover_and_statement_keep_inherited_size() {
    let pkg = super::auto_tests::thesis(&[
        "本科毕业论文","学号：123456","专业：控制工程","摘要","第一章 绪论","原创性声明","本人声明内容真实。"
    ].map(|s| format!("<w:p><w:r><w:t>{s}</w:t></w:r></w:p>")));
    let before = pkg.clone();
    let (_, pkg, _) = applied("format-shared", pkg, json!([set("body","size",11)]), &[], json!({}));
    with_paragraphs(&pkg, |ps| {
        for i in [2,6] {
            assert_eq!(w_attr(ps[i], &["r","rPr","sz"], "val"), None);
        }
    });
    let keep = [3, 7].into_iter().collect();
    assert!(super::protected::verify(&before, &pkg, &keep, &Default::default(), &Default::default(), &Default::default()).unwrap().is_empty());
    let mut broken = pkg.clone();
    edit_paragraph(&mut broken, "专业：控制工程", |p| {
        p.replace("<w:r>", r#"<w:r><w:rPr><w:sz w:val="38"/></w:rPr>"#)
    });
    assert!(!super::protected::verify(&before, &broken, &keep, &Default::default(), &Default::default(), &Default::default()).unwrap().is_empty());
}

#[test]
fn protected_paper_stays_a4() {
    let (_, pkg, report) = applied("format-cover", super::auto_tests::unstyled(), json!([set("page","paper","Letter")]), &[], json!({}));
    let o = engine_word::outline::read(&pkg).unwrap();
    assert_eq!(o.sections[0].width_twips, 11906);
    assert_eq!(o.sections[1].width_twips, 12240);
    assert!(report.contains("第 1 节"));
}

#[test]
fn paper_only_keeps_styles() {
    let pkg = super::auto_tests::unstyled();
    let (_, after, _) = applied("format-page", pkg.clone(), json!([set("page","paper","A4")]), &[], json!({}));
    let styles = |p: &Package| engine_word::outline::read(p).unwrap().paragraphs.into_iter().map(|p| p.style).collect::<Vec<_>>();
    assert_eq!(styles(&after), styles(&pkg));
}

#[test]
fn header_uses_only_chapter_headings() {
    let (_, after, _) = applied("format-chapter", super::auto_tests::unstyled(),
        json!([set("header", "single_center", "{章名}")]), &[], json!({}));
    let outline = engine_word::outline::read(&after).unwrap();
    assert_eq!(outline.paragraphs[at(&after, "第1章 绪论")].style.to_lowercase(), "heading 1");
    assert_eq!(outline.paragraphs[at(&after, "1.1 研究背景")].style.to_lowercase(), "normal");
}

#[test]
fn checks_recognise_references_without_restyling() {
    let pkg = super::auto_tests::unstyled();
    let checks = [json!({"kind":"references_count","min":"2"})];
    let (out, after, _) = applied("format-refs-only", pkg, json!([set("page","paper","A4")]), &checks, json!({}));
    assert_eq!(out.data["checks"][0]["ok"], true);
    let o = engine_word::outline::read(&after).unwrap();
    assert_eq!(o.paragraphs[at(&after, "[1]")].style.to_lowercase(), "normal");
}

#[test]
fn body_size_does_not_clean_a_recognised_heading() {
    let (_, after, _) = applied("format-body-only", super::auto_tests::unstyled(), json!([set("body", "size", 11)]), &[], json!({}));
    with_paragraphs(&after, |ps| {
        let h = ps[at(&after, "1.1 研究背景")];
        assert_eq!(w_attr(h, &["r", "rPr", "sz"], "val").as_deref(), Some("24"));
    });
}

/// 规范只写了正文：表格文字、图片不套样式，也不跟着正文缩进、改行距；目录只挡住缩进
#[test]
fn body_alone_leaves_tables_figures_and_toc() {
    let reqs = json!([set("body", "first_line_indent", 2), set("body", "line_spacing_exact", "20pt")]);
    let assembled = assemble("正文", &spec_of(reqs.clone(), &[]));
    assert!(assembled.spec.figure.is_none() && assembled.spec.table_text.is_none());
    assert_eq!(assembled.lines.iter().filter(|l| l.target == "toc").map(|l| l.prop.as_str()).collect::<Vec<_>>(), ["first_line_indent"]);

    let pkg = engine_word::samples::build();
    let before = engine_word::outline::read(&pkg).unwrap();
    let alone: std::collections::BTreeSet<usize> = before.paragraphs.iter().filter(|p| p.in_table || (p.figure && p.chars() == 0)).map(|p| p.index).collect();
    assert!(before.paragraphs.iter().any(|p| p.in_table) && before.paragraphs.iter().any(|p| p.figure && p.chars() == 0));
    let (_, after, _) = applied("format-body-alone", pkg.clone(), reqs, &[], json!({}));
    let names = |p: &Package| engine_word::outline::read(p).unwrap().paragraphs.into_iter().filter(|p| alone.contains(&p.index)).map(|p| p.style).collect::<Vec<_>>();
    assert_eq!(names(&after), names(&pkg));
    assert_eq!(super::protected::verify(&pkg, &after, &alone, &Default::default(), &Default::default(), &Default::default()).unwrap().len(), 0);
}

#[test]
fn strict_with_styles_formats_without_word() {
    let (_dir, studio, data) = make_studio("strict");
    save_reqs(&studio, "规范", spec_of(json!([set("body","size",11)]), &[]));
    let mut strict = thesis(&[p("", r#"<w:ind w:start="1in"/>"#, BODY, "研究正文。")]);
    let xml = strict.get_str("word/document.xml").unwrap().replace("<w:document ", r#"<w:document w:conformance="strict" "#);
    strict.set("word/document.xml", xml.into_bytes());
    let styles = strict.get_str("word/styles.xml").unwrap().replace(r#"<w:sz w:val="44"/>"#, r#"<w:sz w:val="22pt"/>"#);
    strict.set("word/styles.xml", styles.into_bytes());
    for part in strict.names().into_iter().filter(|s| s.ends_with(".xml") || s.ends_with(".rels")).map(str::to_owned).collect::<Vec<_>>() {
        let mut xml = strict.get_str(&part).unwrap();
        for group in ["wordprocessingml", "officeDocument", "drawingml"] {
            xml = xml.replace(&format!("http://schemas.openxmlformats.org/{group}/2006/"), &format!("http://purl.oclc.org/ooxml/{group}/"));
        }
        strict.set(&part, xml.into_bytes());
    }
    let path = write_thesis(&studio.projects(), "论文.docx", strict.clone());
    let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
    let ctx = direct_ctx(&studio, &data, &resolve);
    let bytes = std::fs::read(&path).unwrap();
    let (out, _) = tools::format_once(&ctx, &path, "规范", &[], None).unwrap();
    assert!(out.delivered && out.report_md.contains("Strict") && !out.report_md.contains("借本机 Word"));
    let doc = engine_word::Document::open(&std::fs::read(out.output_path.unwrap()).unwrap()).unwrap();
    assert!(doc.package().changed_parts().is_empty());
    assert_eq!(doc.outline().unwrap().paragraphs[0].text, "研究正文。");
    let body = doc.package().get_str("word/document.xml").unwrap();
    assert!(body.contains(r#"w:left="1440""#) && body.contains(r#"w:conformance="transitional""#));
    for part in ["word/styles.xml", "word/settings.xml"] {
        let xml = doc.package().get_str(part).unwrap();
        assert!(!xml.contains("purl.oclc.org") && !xml.contains("22pt"));
    }
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    let xml = strict.get_str("word/document.xml").unwrap().replace("1in", "3unknown");
    strict.set("word/document.xml", xml.into_bytes());
    let bad = write_thesis(&studio.projects(), "无法迁移.docx", strict);
    let error = tools::format_once(&ctx, &bad, "规范", &[], None).unwrap_err().to_string();
    assert!(error.contains("Strict") && error.contains("另存为普通 .docx"), "{error}");
}

#[test]
fn statement_stops_at_normal_chapter() {
    for look in [BIG, ""] {
        let original = thesis(&[
            p("", CENTER, BIG, "原创性声明"), p("", "", BODY, "本人声明。"),
            p("", "", look, "第一章 研究背景"), p("", "", BODY, "这一段正文应该是十一磅。"),
        ]);
        let (_, after, _) = applied("statement-end", original, json!([set("body","size",11)]), &[], json!({}));
        with_paragraphs(&after, |ps| {
            assert_eq!(w_attr(ps[1], &["r","sz"], "val").as_deref(), Some("24"));
            assert_eq!(w_attr(ps[3], &["r","sz"], "val"), None);
        });
    }
}

#[test]
fn frozen_chapter_ends_abstract() {
    let original = thesis(&[
        p("", CENTER, BIG, "摘要"), p("", "", BODY, "只有四字"),
        p("", CENTER, BIG, "第一章 研究背景"), p("", "", BODY, "这部分正文不属于摘要。"),
    ]);
    let check = [json!({"kind":"abstract_zh_chars","min":10})];
    for settings in [json!([set("page","paper","A4")]), json!([set("page","paper","A4"),set("heading1","size",16)])] {
        let (out, _, _) = apply("abstract-end", original.clone(), settings, &check, json!({})).unwrap();
        assert_eq!(out.data["checks"][0]["value"], "4 字");
        assert_eq!(out.data["checks"][0]["ok"], false);
    }
}

#[test]
fn disabled_tight_heading_does_not_map() {
    let (_, after, _) = applied("tight-off", super::auto_tests::unstyled(),
        json!([set("heading2","tight_after_parent",false)]), &[], json!({}));
    assert!(engine_word::outline::read(&after).unwrap().paragraphs[7].style.eq_ignore_ascii_case("Normal"));
}

#[test]
fn cover_table_keeps_conditional_formatting() {
    let mut original = thesis(&[
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="Cover"/><w:tblLook w:firstRow="1" w:lastRow="1"/></w:tblPr><w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid>
        <w:tr><w:tc><w:p><w:r><w:t>学号：12345</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:r><w:t>专业：中文</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:r><w:t>姓名：甲</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#.into(),
        p("", CENTER, BIG, "摘要"), p("", "", BODY, "摘要正文。"), p("", CENTER, BIG, "第一章 研究背景"), p("", "", BODY, "正文。"),
    ]);
    let styles = original.get_str("word/styles.xml").unwrap().replace("</w:styles>", r#"<w:style w:type="table" w:styleId="Cover"><w:name w:val="封面信息"/><w:basedOn w:val="a1"/>
        <w:rPr><w:sz w:val="32"/></w:rPr><w:tblStylePr w:type="firstRow"><w:rPr><w:sz w:val="40"/></w:rPr></w:tblStylePr>
        <w:tblStylePr w:type="lastRow"><w:rPr><w:b/></w:rPr></w:tblStylePr></w:style></w:styles>"#);
    original.set("word/styles.xml", styles.into_bytes());
    let (out, mut after, _) = applied("cover-table", original.clone(), json!([set("body","size",11)]), &[], json!({}));
    with_paragraphs(&after, |ps| {
        for &para in &ps[..3] {
            assert_eq!(w_attr(para, &["sz"], "val"), None);
        }
    });
    assert_eq!(out.data["specUnchecked"], 0);
    let keep = [1,2,3].into_iter().collect();
    let mut changed = after.clone();
    let xml = changed.get_str("word/document.xml").unwrap().replace(r#"w:firstRow="1""#, r#"w:firstRow="0""#);
    changed.set("word/document.xml", xml.into_bytes());
    assert!(!super::protected::verify(&original, &changed, &keep, &Default::default(), &Default::default(), &Default::default()).unwrap().is_empty());
    let styles = after.get_str("word/styles.xml").unwrap().replace(r#"w:val="40""#, r#"w:val="18""#);
    after.set("word/styles.xml", styles.into_bytes());
    assert!(!super::protected::verify(&original, &after, &keep, &Default::default(), &Default::default(), &Default::default()).unwrap().is_empty());
}

#[test]
fn numbered_statement_inherits_list_indent() {
    let original = thesis(&[
        p("", CENTER, BIG, "原创性声明"),
        p("", r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#, "", "本人独立完成。"),
        p("", CENTER, BIG, "第一章 绪论"), p("", "", BODY, "正文。"),
    ]);
    let (out, mut after, _) = applied("list-statement", original.clone(), json!([set("body","first_line_indent",2)]), &[], json!({}));
    with_paragraphs(&after, |ps| {
        assert_eq!(w_attr(ps[1], &["numId"], "val").as_deref(), Some("1"));
        assert!(!ps[1].descendants().any(|n| n.has_tag_name((engine_word::NS_W, "ind"))));
    });
    assert_eq!(out.data["specUnchecked"], 0);
    let numbers = after.get_str("word/numbering.xml").unwrap().replace("420", "720");
    after.set("word/numbering.xml", numbers.into_bytes());
    assert!(!super::protected::verify(&original, &after, &[2].into_iter().collect(), &Default::default(), &Default::default(), &Default::default()).unwrap().is_empty());
}

#[test]
fn nested_cover_counts_both_textbox_branches_once() {
    let cell = r#"<w:txbxContent><w:sdt><w:sdtContent><w:tbl><w:tr><w:tc><w:p><w:fldSimple w:instr=" DOCPROPERTY Student "><w:r><w:t>学号：123</w:t></w:r></w:fldSimple></w:p></w:tc></w:tr></w:tbl></w:sdtContent></w:sdt></w:txbxContent>"#;
    let box_para = format!(r#"<w:p><w:r><mc:AlternateContent><mc:Choice Requires="w14"><w:drawing>{cell}</w:drawing></mc:Choice><mc:Fallback><w:pict>{cell}</w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"#);
    let original = thesis(&[
        box_para, p("", "", "", "导师：乙"), p("", CENTER, BIG, "摘要"), p("", "", BODY, "摘要内容。"),
        p("", CENTER, BIG, "第一章 研究背景"), p("", "", BODY, "正文内容。"),
    ]);
    let settings = json!([set("body","size",11),set("toc_build","depth",2)]);
    let (_, once, _) = applied("nested-cover", original, settings.clone(), &[], json!({}));
    let (_, twice, _) = applied("nested-cover-repeat", once.clone(), settings, &[], json!({}));
    for pkg in [&once, &twice] {
        let o = engine_word::outline::read(pkg).unwrap();
        assert_eq!(o.paragraphs.iter().filter(|p| p.text == "学号：123").count(), 2);
        assert_eq!(o.paragraphs[3].text, "导师：乙");
        assert!(o.paragraphs.iter().any(|p| p.style.eq_ignore_ascii_case("toc 1") && p.text.contains("研究背景")));
        with_paragraphs(pkg, |ps| assert_eq!(w_attr(*ps.last().unwrap(), &["r","sz"], "val"), None));
    }
    assert_eq!(once.get("word/styles.xml"), twice.get("word/styles.xml"));
}

#[test]
fn protected_back_section_keeps_zoned_references() {
    let mut original = thesis(&[
        p("", "", "", "学号：123"), p("", CENTER, BIG, "摘要"), p("", "", BODY, "摘要内容。"),
        p("", CENTER, BIG, "第一章 研究背景"), p("", "", BODY, "正文内容。"), SECT.into(),
        p("", CENTER, BIG, "原创性声明"), p("", "", "", "本人声明。"),
    ]);
    let no_refs = original.clone();
    let xml = original.get_str("word/document.xml").unwrap().replace("<w:sectPr><w:pgSz", r#"<w:sectPr><w:headerReference w:type="default" r:id="rIdHeader1"/><w:footerReference w:type="default" r:id="rIdFooter1"/><w:pgSz"#)
        .replace("</w:sectPr>", r#"<w:pgNumType w:start="8"/><w:cols w:num="2"/></w:sectPr>"#);
    original.set("word/document.xml", xml.into_bytes());
    for (source, managed) in [(&no_refs, true), (&original, true), (&original, false)] {
        let mut settings = vec![set("page","paper","Letter"), set("body","size",11)];
        if managed {
            settings.extend([set("header","single_center","论文"),set("page_number","body_format","decimal"), set("toc_build","depth",2)]);
        }
        let (_, after, report) = applied("back-refs", source.clone(), json!(settings), &[], json!({}));
        let o = engine_word::outline::read(&after).unwrap();
        let last = o.sections.last().unwrap();
        assert_eq!(last.width_twips,11906);
        assert_eq!(last.index, if managed {4} else {2});
        let xml = after.get_str("word/document.xml").unwrap();
        let tail = xml.rsplit_once("<w:sectPr>").unwrap().1;
        assert!(tail.contains("headerReference") && tail.contains("footerReference"), "{tail}");
        assert_eq!(tail.contains("w:cols"), source.get_str("word/document.xml").unwrap().contains("w:cols"));
        let own = source.get_str("word/document.xml").unwrap().contains("rIdHeader1");
        assert_eq!(tail.contains("rIdHeader1"), own);
        assert_eq!(tail.contains("rIdFooter1"), own);
        assert_eq!(tail.contains(r#"w:fmt="decimal""#), managed);
        assert!(report.contains(&format!("第 {} 节受保护",last.index)));
    }
}

#[test]
fn same_section_cover_textbox() {
    let original = thesis(&[
        r#"<w:p><w:r><w:pict><w:txbxContent><w:p><w:r><w:t>学号：123</w:t></w:r></w:p></w:txbxContent></w:pict></w:r></w:p>"#.into(),
        p("", CENTER, BIG, "摘要"), p("", "", BODY, "摘要内容。"),
        p("", CENTER, BIG, "第一章 研究背景"), p("", "", BODY, "正文内容。"),
    ]);
    let (_, after, _) = applied("textbox", original, json!([set("body","size",11)]), &[], json!({}));
    let o = engine_word::outline::read(&after).unwrap();
    assert_eq!(o.paragraphs[1].text, "学号：123");
    assert_eq!(o.paragraphs[2].text, "摘要");
    assert_eq!(o.paragraphs[5].style, "Pith Body");
}

#[test]
fn named_toc_and_linked_cover_keep_their_styles() {
    let mut original = thesis(&[
        p("CoverTitle", r#"<w:rPr><w:sz w:val="48"/></w:rPr>"#, r#"<w:rStyle w:val="TitleChar"/>"#, "某大学毕业论文"),
        p("", "", "", "学号：123"), SECT.into(),
        p("", CENTER, BIG, "摘要"), p("", "", BODY, "摘要内容。"),
        r#"<w:p><w:fldSimple w:instr=" TOC \t &quot;封面题名,1&quot; "><w:r><w:t>某大学毕业论文</w:t></w:r></w:fldSimple></w:p>"#.into(),
        p("", CENTER, BIG, "第一章 研究背景"), p("", "", BODY, "正文内容。"),
    ]);
    let styles = original.get_str("word/styles.xml").unwrap().replace("</w:styles>", r#"
        <w:style w:type="paragraph" w:styleId="PithFormat1"><w:name w:val="原有样式"/><w:basedOn w:val="a"/></w:style>
        <w:style w:type="paragraph" w:styleId="CoverTitle"><w:name w:val="封面题名"/><w:basedOn w:val="PithFormat1"/><w:link w:val="TitleChar"/></w:style>
        <w:style w:type="character" w:styleId="TitleChar"><w:name w:val="题名字符"/><w:link w:val="CoverTitle"/><w:rPr><w:sz w:val="47"/></w:rPr></w:style></w:styles>"#);
    original.set("word/styles.xml", styles.into_bytes());
    let (_, mut after, _) = applied("named-cover", original.clone(), json!([set("body","size",11)]), &[], json!({}));
    let o = engine_word::outline::read(&after).unwrap();
    assert_eq!(o.paragraphs[0].style, "封面题名");
    assert_eq!(o.paragraphs.last().unwrap().style, "Pith Body");
    let mut broken = after.clone();
    let xml = broken.get_str("word/document.xml").unwrap().replace(r#"w:val="48""#, r#"w:val="14""#);
    broken.set("word/document.xml", xml.into_bytes());
    assert!(!super::protected::verify(&original, &broken, &[1].into_iter().collect(), &Default::default(), &Default::default(), &Default::default()).unwrap().is_empty());
    let styles = after.get_str("word/styles.xml").unwrap();
    let doc = roxmltree::Document::parse(&styles).unwrap();
    let body = doc.descendants().find(|s| s.attribute((engine_word::NS_W, "styleId")) == Some("PithFormat2")).unwrap();
    assert_eq!(w_attr(body, &["sz"], "val").as_deref(), Some("22"));
    after.set("word/styles.xml", styles.replace(r#"w:val="47""#, r#"w:val="20""#).into_bytes());
    assert!(!super::protected::verify(&original, &after, &[1].into_iter().collect(), &Default::default(), &Default::default(), &Default::default()).unwrap().is_empty());
}

#[test]
fn shared_heading_keeps_named_toc_entries() {
    let original = thesis(&[
        p("1", "", "", "某大学毕业论文"), p("", "", "", "学号：123"), SECT.into(),
        p("", CENTER, BIG, "摘要"), p("", "", BODY, "摘要内容。"),
        r#"<w:p><w:fldSimple w:instr=" TOC \t &quot;heading 1,1&quot; "><w:r><w:t>某大学毕业论文</w:t></w:r></w:fldSimple></w:p>"#.into(),
        p("1", "", "", "第一章 研究背景"), p("", "", BODY, "正文内容。"),
    ]);
    let settings = json!([set("heading1","size",16),set("body","size",11),set("header","single_center","{章名}")]);
    let mut by_level = original.clone();
    let xml = by_level.get_str("word/document.xml").unwrap().replace(r#"\t &quot;heading 1,1&quot;"#, r#"\o &quot;1-3&quot; \u"#);
    by_level.set("word/document.xml", xml.into_bytes());
    let (_, by_level, note) = applied("outline-heading", by_level, settings.clone(), &[], json!({}));
    assert!(!note.contains("更新目录后这些标题"));
    let rule = engine_word::toc::rule_of(r#" TOC \o "1-3" \u "#);
    let outline = engine_word::outline::read(&by_level).unwrap();
    let entries = engine_word::toc::entries(&outline, &rule, &|_| false);
    assert!(!entries.iter().any(|entry| entry.paragraph == 1));
    let (_, once, report) = applied("named-heading", original, settings.clone(), &[], json!({}));
    assert!(report.contains("更新目录") && !report.contains("保留原样式，需人工核对"));
    let (_, twice, _) = applied("named-heading-again", once.clone(), settings, &[], json!({}));
    for after in [&once, &twice] {
        let o = engine_word::outline::read(after).unwrap();
        assert!(o.paragraphs[0].style.starts_with("Pith Original heading 1"));
        assert_eq!(o.paragraphs[0].outline_level, None);
        assert_eq!(o.paragraphs[6].style, "heading 1");
        let styles = after.get_str("word/styles.xml").unwrap();
        let doc = roxmltree::Document::parse(&styles).unwrap();
        let active = doc.descendants().find(|s| s.attribute((engine_word::NS_W,"styleId")) == Some("1")).unwrap();
        assert_eq!(w_attr(active, &["sz"],"val").as_deref(), Some("32"));
        with_paragraphs(after, |ps| assert_eq!(w_attr(ps[6], &["pStyle"],"val").as_deref(), Some("1")));
    }
    assert_eq!(once.get("word/styles.xml"), twice.get("word/styles.xml"));
}

#[test]
fn frozen_style_chain_and_character_copy_are_checked() {
    let mut original = thesis(&[
        p("", CENTER, BIG, "原创性声明"),
        p("Derived", r#"<w:rPr><w:rStyle w:val="Mark"/></w:rPr>"#, r#"<w:rStyle w:val="Mark"/>"#, "本人声明。"),
        p("1", "", "", "第一章 研究背景"), p("", "", BODY, "正文内容。"),
    ]);
    let styles = original.get_str("word/styles.xml").unwrap().replace("</w:styles>", r#"
        <w:style w:type="paragraph" w:styleId="Collision"><w:name w:val="Pith Body"/></w:style>
        <w:style w:type="paragraph" w:styleId="Derived"><w:name w:val="自定义"/><w:basedOn w:val="1"/><w:rPr><w:i/></w:rPr></w:style>
        <w:style w:type="character" w:styleId="Mark"><w:name w:val="Mark"/><w:basedOn w:val="BaseChar"/><w:rPr><w:color w:val="555555"/></w:rPr></w:style>
        <w:style w:type="character" w:styleId="BaseChar"><w:name w:val="BaseChar"/><w:rPr><w:sz w:val="39"/></w:rPr></w:style></w:styles>"#);
    original.set("word/styles.xml", styles.into_bytes());
    let mut after = original.clone();
    let styles = after.get_str("word/styles.xml").unwrap()
        .replace(r#"<w:name w:val="Normal"/>"#,r#"<w:name w:val="Normal"/><w:rPr><w:sz w:val="22"/></w:rPr>"#)
        .replace(r#"w:val="44""#,r#"w:val="32""#).replace(r#"w:val="39""#,r#"w:val="26""#);
    after.set("word/styles.xml", styles.into_bytes());
    let keep = [1,2].into_iter().collect();
    super::protected::isolate(&original, &mut after, &keep, &mut Default::default(), &[], &Default::default(), &Default::default()).unwrap();
    let o = engine_word::outline::read(&after).unwrap();
    assert_eq!(o.paragraphs[3].style, "Pith Body 2");
    assert!(o.paragraphs[1].style.is_ascii() && o.paragraphs[1].style.starts_with("Pith Original "));
    with_paragraphs(&after, |ps| {
        let ids: Vec<_> = ps[1].descendants().filter(|n| n.has_tag_name((engine_word::NS_W,"rStyle"))).map(|n| n.attribute((engine_word::NS_W,"val")).unwrap()).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids[0] != "Mark" && ids[0] == ids[1]);
    });
    let check = |pkg: &Package| super::protected::verify(&original, pkg, &keep, &Default::default(), &Default::default(), &Default::default()).unwrap();
    assert!(check(&after).is_empty());
    let styles = after.get_str("word/styles.xml").unwrap();
    for (from, to) in [(r#"w:val="39""#,r#"w:val="19""#),(r#"w:val="44""#,r#"w:val="30""#)] {
        let mut broken = after.clone();
        broken.set("word/styles.xml",styles.replace(from,to).into_bytes());
        assert!(!check(&broken).is_empty());
    }
}

#[test]
fn unsure_and_statement_headings_survive_reformatting() {
    let long = "论文题名及补充说明。".repeat(12);
    let mut original = thesis(&[
        p("1", "", "", &long), p("1", "", "", "第一章 研究背景"), p("", "", BODY, "正文内容。"),
        p("1", "", "", "原创性声明"), p("", "", BODY, "本人声明。"),
    ]);
    // 引擎给所有带悬挂缩进的样式补零，再排也会碰到已冻结的副本。
    let styles = original.get_str("word/styles.xml").unwrap().replacen(r#"<w:outlineLvl w:val="0"/>"#, r#"<w:ind w:hanging="420"/><w:outlineLvl w:val="0"/>"#, 1);
    original.set("word/styles.xml", styles.into_bytes());
    let settings = json!([set("heading1","size",16), set("body","size",11), set("body","first_line_indent",2)]);
    let (_, once, _) = applied("unsure-repeat", original, settings.clone(), &[], json!({}));
    let (_, twice, report) = applied("unsure-again", once.clone(), settings, &[], json!({}));
    assert!(report.contains("没把握的"));
    for pkg in [&once, &twice] {
        let o = engine_word::outline::read(pkg).unwrap();
        assert!(o.paragraphs[0].style.starts_with("Pith Original heading 1"));
        assert_eq!(o.paragraphs[1].style, "heading 1");
        assert_eq!(o.paragraphs[3].style, o.paragraphs[0].style);
        with_paragraphs(pkg, |ps| assert_eq!(w_attr(ps[4], &["sz"], "val").as_deref(), Some("24")));
    }
    assert_eq!(once.get("word/styles.xml"), twice.get("word/styles.xml"));
}

#[test]
fn native_seq_equation_survives_format_and_citation_refresh() {
    use engine_word::{Document, math::{self, edit}};
    use pith_word::cite::{docx, fixture::{self as citations, NumberedRender}};
    let seed = citations::seed("gbt7714-2015-numeric", false);
    let doc = Document::open(&seed).unwrap();
    let ops = serde_json::from_value::<Vec<edit::MathOp>>(json!([
        {"op":"insert","para":1,"starts_with":"Pith","latex":"x+y","number":"auto","number_mode":"seq"}
    ])).unwrap();
    let edited = edit::apply(&doc, &ops).unwrap();
    assert!(edited.rejected.is_empty(), "{:?}", edited.rejected);
    let mut pkg = Package::read(&edited.bytes).unwrap();
    pkg.set("word/styles.xml", fixture::build().get("word/styles.xml").unwrap().to_vec());
    let xml = pkg.get_str("word/document.xml").unwrap();
    let start = xml[..xml.find("SEQ Equation").unwrap()].rfind("<m:t").unwrap();
    let end = start + xml[start..].find("</m:t>").unwrap() + 6;
    let instr = xml[start..end].replace("m:t", "w:instrText");
    for input in [xml.clone(), format!("{}{instr}{}", &xml[..start], &xml[end..])] {
        pkg.set("word/document.xml", input.into_bytes());
        let outline = engine_word::outline::read(&pkg).unwrap();
        let (targets, _) = engine_word::equation_numbers::targets(&pkg, &Default::default(), &outline).unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].kind, engine_word::equation_numbers::Kind::Native);
        let owned = super::paragraphs::engine_owned(&pkg, &outline, &Default::default()).unwrap();
        assert!(owned.is_empty());
        let (out, after, _) = applied("seq-citation", pkg.clone(), json!([set("equation","number_right",true),set("body","size",11)]), &[], json!({}));
        assert_eq!(out.data["specUnchecked"], 0);
        let bytes = after.write().unwrap();
        let refreshed = docx::refresh(&bytes, None, &citations::lookup, &NumberedRender, &mut || "fresh".into(), citations::NOW).unwrap();
        assert!(refreshed.plan.issues.is_empty());
        assert_eq!(refreshed.plan.citations.len(), citations::SEED_CITATIONS.len());
        for bytes in [&bytes, &refreshed.bytes] {
            let doc = Document::open(bytes).unwrap();
            let list = math::list(&doc).unwrap();
            assert_eq!(list[0].number.as_deref(), Some("(1)"));
            assert_eq!(list[0].number_mode, Some("seq"));
            let now = doc.package().get_str("word/document.xml").unwrap();
            assert_eq!(now.matches("SEQ Equation").count(), 1);
            let before = pkg.get_str("word/document.xml").unwrap();
            let formula = |xml: &str| {
                let doc = roxmltree::Document::parse(xml).unwrap();
                let math = doc.descendants().find(|n| n.has_tag_name((engine_word::NS_M, "oMathPara"))).unwrap();
                xml[math.range()].to_string()
            };
            assert_eq!(formula(&now), formula(&before));
        }
    }
}

#[test]
fn body_keeps_other_stories() {
    for table in [false, true] {
        let mut pkg = thesis(&[p("", "", BODY, "这是一段论文正文。")]);
        if table {
            let doc = pkg.get_str("word/document.xml").unwrap();
            pkg.set("word/document.xml", doc.replace("<w:body>", &format!("<w:body>{}", super::auto_tests::TABLE)).into_bytes());
        }
        let styles = pkg.get_str("word/styles.xml").unwrap();
        pkg.set("word/styles.xml", styles.replace(r#"<w:name w:val="Normal"/>"#, r#"<w:name w:val="Normal"/><w:rPr><w:sz w:val="28"/></w:rPr>"#).into_bytes());
        let rel = "word/_rels/document.xml.rels";
        let mut parts = std::collections::BTreeSet::new();
        for (kind, tag) in [("header","hdr"),("footer","ftr"),("footnotes","footnote"),("endnotes","endnote"),("comments","comment")] {
            let file = if matches!(kind, "header" | "footer") { format!("{kind}9.xml") } else { format!("{kind}.xml") };
            let path = format!("word/{file}");
            let links = pkg.get_str(rel).unwrap();
            pkg.set(rel, links.replace("</Relationships>", &format!(r#"<Relationship Id="extra{kind}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{file}"/></Relationships>"#)).into_bytes());
            let lines = p("", "", BODY, "直接字号") + &p("", "", "", "继承字号");
            let root = if matches!(kind, "header" | "footer") { tag } else { kind };
            let content = if root == tag { lines } else { format!(r#"<w:{tag} w:id="99">{lines}</w:{tag}>"#) };
            pkg.set(&path, format!(r#"<w:{root} xmlns:w="{}">{content}</w:{root}>"#,engine_word::NS_W).into_bytes());
            parts.insert(path);
        }
        let (_, mut after, _) = applied("format-stories", pkg.clone(), json!([set("body","size",11)]), &[], json!({}));

        let styles = after.get_str("word/styles.xml").unwrap();
        let doc = roxmltree::Document::parse(&styles).unwrap();
        let normal = doc.descendants().find(|n| n.attribute((engine_word::NS_W, "default")) == Some("1") && n.attribute((engine_word::NS_W, "type")) == Some("paragraph")).unwrap();
        assert_eq!(w_attr(normal, &["rPr", "sz"], "val").as_deref(), Some("28"));
        let mut broken = after.clone();
        broken.set("word/styles.xml", styles.replace(r#"<w:sz w:val="28"/>"#, BODY).into_bytes());
        assert!(!super::protected::verify(&pkg, &broken, &Default::default(), &Default::default(), &Default::default(), &parts).unwrap().is_empty());
        for path in &parts {
            assert_eq!(pkg.get(path), after.get(path), "{path}");
            let xml = after.get_str(path).unwrap();
            after.set(path, xml.replace(BODY, BIG).into_bytes());
            assert!(super::protected::verify(&pkg,&after,&Default::default(),&Default::default(),&Default::default(), &parts).unwrap().iter().any(|e| e.part == *path));
        }
    }
}

#[test]
fn toc_excludes_numbered_cover() {
    let title = "我国农村居民就业研究";
    for (style, props) in [("1", super::auto_tests::AUTO_NUMBER), ("1", ""), ("2", ""), ("Derived", ""), ("", r#"<w:outlineLvl w:val="1"/>"#)] {
        let mut pkg = thesis(&[
            super::auto_tests::TABLE.replace("格子", "作者：张三"),
            p(style, props, "", title), SECT.into(),
            p("", CENTER, BIG, "摘要"), p("", "", BODY, "摘要文字。"),
            p("1", super::auto_tests::AUTO_NUMBER, "", "绪论"), p("", "", BODY, "正文文字。"),
        ]);
        if style == "Derived" {
            let styles = pkg.get_str("word/styles.xml").unwrap().replace("</w:styles>", r#"
                <w:style w:type="paragraph" w:styleId="Derived"><w:name w:val="校内题名"/><w:basedOn w:val="2"/>
                <w:rPr><w:sz w:val="47"/></w:rPr></w:style></w:styles>"#);
            pkg.set("word/styles.xml", styles.into_bytes());
        }
        let settings = json!([set("heading1","size",16), set("body","size",11), set("toc_build","depth",2), set("toc_build","title","目录"), set("header","single_center","{章名}")]);
        let (_, after, _) = applied("numbered-cover", pkg, settings, &[], json!({}));
        let o = engine_word::outline::read(&after).unwrap();
        assert_eq!(o.paragraphs.iter().filter(|p| p.text.contains(title)).count(), 1);
        assert_eq!(o.paragraphs[1].text, title);
        assert!(at(&after, "摘要") < at(&after, "目录"));
        assert!(o.paragraphs.iter().any(|p| p.style.eq_ignore_ascii_case("toc 1") && p.text.contains("绪论")));
        let cover = &o.paragraphs[1];
        assert!(super::auto::heading_level(&cover.style).is_none(), "{cover:?}");
        assert!(cover.outline_level.is_none(), "{cover:?}");
        let rule = engine_word::toc::rule_of(r#" TOC \o "1-3" \h \z \u "#);
        assert!(engine_word::toc::entries(&o, &rule, &|_| false).iter().all(|entry| entry.paragraph != cover.index));
    }
}

#[test]
fn short_section_end_avoids_stretching() {
    for jc in ["", r#"<w:jc w:val="both"/>"#] {
        for (text, short) in [("关键词：滨水空间；步行网络".to_owned(), true), ("正文内容。".repeat(30), false)] {
            let last = SECT.replace("<w:pPr>", &format!("<w:pPr>{jc}"))
                .replace("</w:p>", &format!("<w:r><w:t>{text}</w:t></w:r></w:p>"));
            let pkg = thesis(&[p("1", "", "", "第一章 绪论"), p("", "", BODY, "普通正文。"), last,
                p("1", "", "", "第二章 研究"), p("", "", BODY, "正文文字。")]);
            let (_, after, report) = applied("short-section", pkg, json!([set("body","size",12), set("body","align","both")]), &[], json!({}));
            let o = engine_word::outline::read(&after).unwrap();
            let para = o.paragraphs.iter().find(|p| p.text == text).unwrap();
            assert_eq!(para.align.as_deref() == Some("left"), short);
            assert_eq!(report.contains("分节符"), short);
        }
    }
}

#[test]
fn toc_alone_respects_a_numbered_cover() {
    let title = "我国农村居民就业研究";
    let settings = json!([set("toc_build", "depth", 2), set("header", "single_center", "{章名}")]);
    for boundary in [SECT, ""] {
        let pkg = thesis(&[
            super::auto_tests::TABLE.into(), p("1", super::auto_tests::AUTO_NUMBER, "", title), boundary.into(),
            p("1", super::auto_tests::AUTO_NUMBER, "", "绪论"), p("", "", BODY, "正文文字。"),
        ]);
        let (out, after, report) = apply("toc-only-cover", pkg, settings.clone(), &[], json!({})).unwrap();
        let after = after.unwrap();
        let o = engine_word::outline::read(&after).unwrap();
        assert_eq!(o.paragraphs[1].text, title);
        if boundary.is_empty() {
            assert!(report.contains("无法可靠区分"));
            assert_ne!(out.data["specFailed"], 0);
            assert!(!o.paragraphs.iter().any(super::auto::is_toc));
            assert_eq!(o.sections.len(), 1);
        } else {
            assert_eq!(out.data["specFailed"], 0, "{report}");
            assert_eq!(o.paragraphs.iter().filter(|p| p.text.contains(title)).count(), 1);
            assert!(o.paragraphs.iter().any(|p| p.style.eq_ignore_ascii_case("toc 1") && p.text.contains("绪论")));
        }
    }
}

#[test]
fn rule_only_keeps_running_text() {
    let original = fixture::build_extras();
    let (_, pkg, _) = applied(
        "rule-only",
        original.clone(),
        json!([set("header", "rule", true)]),
        &[],
        json!({}),
    );
    assert!(pkg.get_str("word/document.xml").unwrap().contains("rIdHeader1"));
    // 页眉样式已经有横线，沿用原来的线宽。
    assert_eq!(pkg.get("word/header1.xml"), original.get("word/header1.xml"));
    let mut plain = original;
    let xml = plain
        .get_str("word/header1.xml")
        .unwrap()
        .replace(r#"<w:pStyle w:val="a8"/>"#, "");
    plain.set("word/header1.xml", xml.into_bytes());
    let (_, pkg, _) = applied("rule-add", plain, json!([set("header", "rule", true)]), &[], json!({}));
    let header = pkg.get_str("word/header1.xml").unwrap();
    assert!(header.contains("合成学位论文") && header.contains("pBdr"));
}

#[test]
fn rule_preserves_fields_and_blank_paragraphs() {
    let mut pkg = fixture::build_extras();
    let header = format!(
        r#"<w:hdr xmlns:w="{}"><w:p/><w:p><w:pPr><w:pBdr><w:bottom w:val="double" w:sz="8"/></w:pBdr></w:pPr><w:r><w:t>大学</w:t></w:r><w:fldSimple w:instr=" STYLEREF 1 "><w:r><w:t>绪论</w:t></w:r></w:fldSimple></w:p></w:hdr>"#,
        engine_word::NS_W
    );
    pkg.set("word/header1.xml", header.clone().into_bytes());
    for want in [true, false] {
        let (_, after, _) = applied(
            "keep-field",
            pkg.clone(),
            json!([set("header", "rule", want)]),
            &[],
            json!({}),
        );
        let got = after.get_str("word/header1.xml").unwrap();
        assert!(got.contains("STYLEREF") && got.contains("大学") && got.contains("绪论"));
        if want {
            assert_eq!(got, header);
        } else {
            assert!(got.contains(r#"w:val="nil""#) && got.contains("<w:p/>"));
        }
    }
    let (out, _, report) = apply(
        "no-running-text",
        thesis(&[p("", "", "", "正文。")]),
        json!([set("header", "rule", true)]),
        &[],
        json!({}),
    )
    .unwrap();
    assert_eq!(out.data["specFailed"], 1);
    assert!(report.contains("横线要自己加"));
}

#[test]
fn plain_page_number_footers_are_reformatted() {
    for (text, kept) in [("第 ", false), ("- ", false), ("江湾大学 ", true)] {
        let mut pkg = fixture::build_extras();
        pkg.set(
            "word/footer1.xml",
            format!(r#"<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>{text}</w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE \\* MERGEFORMAT </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>3</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:ftr>"#).into_bytes(),
        );
        let (out, after, report) = apply("plain-footer", pkg, json!([set("page_number", "body_format", "decimal")]), &[], json!({})).unwrap();
        assert_eq!(report.contains("保留了原页脚") && report.contains("待核对"), kept, "{text}{report}");
        assert_eq!(out.data["specUnchecked"], usize::from(kept));
        assert_eq!(after.unwrap().get_str("word/document.xml").unwrap().contains("rIdFooter1"), kept, "{text}");
    }
}

#[test]
fn duplex_header_fallback_is_checked() {
    for (side, fails) in [("odd_center", false), ("even_center", true)] {
        let (out, pkg, report) = apply(
            "one-side",
            fixture::build_extras(),
            json!([set("header", side, "城市研究")]),
            &[],
            json!({"draft":{"layout":{"duplex":true}}}),
        )
        .unwrap();
        let pkg = pkg.unwrap();
        assert_eq!(out.data["specFailed"], usize::from(fails), "{report}");
        if fails {
            assert!(pkg.get_str("word/document.xml").unwrap().contains("rIdHeader1"));
        } else {
            assert!(pkg.get_str("word/document.xml").unwrap().contains(r#"w:type="even""#));
        }
    }
}

#[test]
fn unlinked_stories_fail_even_when_parts_survive() {
    let mut pkg = fixture::build_extras();
    let before = super::running::read(&pkg).unwrap();
    let xml = pkg
        .get_str("word/document.xml")
        .unwrap()
        .replace("rIdHeader1", "missing")
        .replace("rIdFooter1", "missing");
    pkg.set("word/document.xml", xml.into_bytes());
    let after = super::running::read(&pkg).unwrap();
    assert_eq!(
        super::running::check(&before, &after, &[(1, 1)].into(), &Default::default(), true, true).len(),
        2
    );
}

#[test]
fn toc_and_caption_styles_keep_fields() {
    let mut pkg = thesis(&[p("11", "", "", "河道测量"), p("a5", "", "", "图 1 河岸剖面")]);
    let xml=pkg.get_str("word/document.xml").unwrap()
        .replace("河道测量</w:t></w:r>",r#"河道测量</w:t></w:r><w:fldSimple w:instr=" PAGEREF sectionA "><w:r><w:t>5</w:t></w:r></w:fldSimple>"#)
        .replace("图 1 河岸剖面",r#"图 </w:t></w:r><w:fldSimple w:instr=" SEQ Figure "><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r><w:t> 河岸剖面"#);
    pkg.set("word/document.xml", xml.into_bytes());
    let (_, out, _) = applied(
        "partial-styles",
        pkg,
        json!([set("toc", "size", 11), set("caption", "size", 10)]),
        &[],
        json!({}),
    );
    let doc = out.get_str("word/document.xml").unwrap();
    for text in ["河道测量", "PAGEREF sectionA", "SEQ Figure", "河岸剖面"] {
        assert!(doc.contains(text));
    }
}

#[test]
#[ignore = "用真 Word 看排版，PITH_SAMPLES_OUT 指定输出目录"]
fn word_samples() {
    use std::fs;
    let dir = PathBuf::from(std::env::var_os("PITH_SAMPLES_OUT").unwrap());
    fs::create_dir_all(&dir).unwrap();
    for name in ["cover-textbox", "equations", "mirrored", "strict", "english"] {
        let english = name == "english";
        let equations = name == "equations";
        let mirrored = name == "mirrored";
        let cover = matches!(name, "cover-textbox" | "strict");
        let mut pkg = Package::new();
        let w = engine_word::NS_W;
        let r = engine_word::NS_R;
        let mut parts = vec![("styles", "styles"), ("settings", "settings")];
        let mut body = String::new();
        let mut styles = format!(
            r#"<w:styles xmlns:w="{w}"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:pPr><w:spacing w:after="160" w:line="360" w:lineRule="auto"/></w:pPr><w:rPr><w:rFonts w:ascii="Times New Roman" w:eastAsia="宋体" w:hAnsi="Times New Roman"/><w:sz w:val="24"/></w:rPr></w:style>"#
        );
        for (id, label, size) in [
            ("Heading1", "heading 1", 36),
            ("Heading2", "heading 2", 30),
            ("Heading3", "heading 3", 26),
            ("Header", "header", 19),
            ("Footer", "footer", 18),
            ("FootnoteText", "footnote text", 20),
            ("EndnoteText", "endnote text", 21),
            ("Caption", "caption", 22),
        ] {
            let mut props = String::new();
            if let Some(level) = id.strip_prefix("Heading") {
                let n = level.parse::<usize>().unwrap() - 1;
                props =
                    format!(r#"<w:keepNext/><w:spacing w:before="300" w:after="240"/><w:outlineLvl w:val="{n}"/>"#);
            }
            styles.push_str(&format!(r#"<w:style w:type="paragraph" w:styleId="{id}"><w:name w:val="{label}"/><w:basedOn w:val="Normal"/><w:pPr>{props}</w:pPr><w:rPr><w:sz w:val="{size}"/></w:rPr></w:style>"#));
        }
        styles.push_str("</w:styles>");
        pkg.set("word/styles.xml", styles.into_bytes());
        pkg.set(
            "word/settings.xml",
            format!(r#"<w:settings xmlns:w="{w}"><w:updateFields w:val="true"/></w:settings>"#).into_bytes(),
        );
        let mut settings = vec![set("body", "size", if english { 11 } else { 12 })];
        let mut more = json!({});
        let mut sect = String::new();
        if cover {
            body.push_str(r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="5200000" cy="1250000"/><wp:docPr id="1" name="学位信息"/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="5200000" cy="1250000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></wps:spPr><wps:txbx><w:txbxContent><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:sz w:val="36"/></w:rPr><w:t>江湾大学　硕士学位论文</w:t></w:r></w:p><w:p><w:r><w:t>城市与环境学院　分类号 TU984</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#);
            body += &p("Heading1", CENTER, BIG, "滨水街区慢行网络的热舒适性研究");
            body.push_str(r#"<w:tbl><w:tblPr><w:tblW w:w="8000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="5000"/></w:tblGrid>"#);
            for (label, value) in [
                ("研究生", "沈清禾"),
                ("学号", "202401208"),
                ("指导教师", "林远川 教授"),
                ("专业", "城乡规划学"),
                ("提交日期", "二〇二六年六月"),
            ] {
                body += &format!(
                    "<w:tr><w:tc>{}</w:tc><w:tc>{}</w:tc></w:tr>",
                    p("", CENTER, BODY, label),
                    p("", CENTER, BODY, value)
                );
            }
            body += "</w:tbl>";
            body += SECT;
            settings.extend([
                set("header", "single_center", "{章名}"),
                set("page_number", "front_format", "upper_roman"),
                set("page_number", "body_format", "decimal"),
                set("page_number", "align", "center"),
            ]);
        }
        if english || cover {
            settings.push(set("toc_build", "depth", 3));
            if english {
                settings.push(set("toc_build", "lang", "en"));
                more = json!({"draft":{"layout":{"toc_at":3}}});
            }
        }
        if english {
            parts.extend([
                ("footnotes", "footnotes"),
                ("endnotes", "endnotes"),
                ("header", "header1"),
            ]);
            for (note, style, text) in [
                (
                    "footnote",
                    "FootnoteText",
                    "Temperatures were recorded in degrees Celsius at pedestrian height.",
                ),
                (
                    "endnote",
                    "EndnoteText",
                    "All routes are identified by survey codes to preserve the anonymity of participants.",
                ),
            ] {
                pkg.set(&format!("word/{note}s.xml"),format!(r#"<w:{note}s xmlns:w="{w}"><w:{note} w:id="1"><w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr><w:r><w:{note}Ref/></w:r><w:r><w:t xml:space="preserve"> {text}</w:t></w:r></w:p></w:{note}></w:{note}s>"#).into_bytes());
            }
            pkg.set(
                "word/header1.xml",
                format!(
                    r#"<w:hdr xmlns:w="{w}">{}</w:hdr>"#,
                    p("Header", CENTER, "", "Urban Climate Studies   |   Riverside Paths")
                )
                .into_bytes(),
            );
            sect.push_str(r#"<w:headerReference w:type="default" r:id="header1"/>"#);
            body += &p("", CENTER, BIG, "Thermal Comfort on Riverside Walking Routes");
            body += &p("", CENTER, BODY, "A thesis by Mei Lin · Department of Urban Studies");
        } else {
            body += &p("", CENTER, BIG, "摘要");
            body += &p(
                "",
                "",
                BODY,
                "夏季滨水步道的步行距离相近，行人停留时间却相差明显。本研究以江湾老城六条样带为对象，结合移动测温、树冠投影与定点观察，比较遮阴连续性对午后步行选择的影响。结果表明，桥头和路口的短距离暴晒会抵消沿河绿带的局部降温效果。",
            );
            body += &p("", "", BODY, "关键词：滨水空间；热舒适；步行网络；树冠覆盖");
        }
        if mirrored {
            pkg.set(
                "word/settings.xml",
                format!(r#"<w:settings xmlns:w="{w}"><w:mirrorMargins/><w:evenAndOddHeaders/></w:settings>"#)
                    .into_bytes(),
            );
            settings.extend([
                set("page", "mirror_margins", true),
                set("header", "odd_right", "{章名}"),
                set("header", "even_left", "江湾大学硕士学位论文"),
            ]);
            more = json!({"draft":{"layout":{"duplex":true}}});
        }
        if equations {
            settings.extend([set("equation", "number_right", true), set("caption", "size", 10.5)]);
            parts.push(("numbering", "numbering"));
            pkg.set("word/numbering.xml",format!(r#"<w:numbering xmlns:w="{w}"><w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="singleLevel"/><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:pStyle w:val="Heading1"/><w:lvlText w:val="第%1章"/><w:lvlJc w:val="left"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#).into_bytes());
        }
        let chapters = [
            (
                "研究背景",
                "研究区与问题",
                "河岸慢行系统",
                "河道两侧的旧仓库改为公共空间后，原有货运通道逐渐承担通勤和休闲功能。沿河步道的平均宽度超过四米，但进入步道的街巷仍缺少连续树荫。",
                "Research context",
                "The river corridor",
                "Access from side streets",
                "Former warehouses now accommodate public uses. Although the promenade is wide, the streets connecting it to residential blocks have little shade.",
            ),
            (
                "观测设计",
                "样带与时段",
                "移动测温校准",
                "沿南北两岸分别选取三条长约八百米的路线。调查员每日交替改变出发方向，避免把气温随时间的变化误判为空间差异。",
                "Survey design",
                "Sampling routes",
                "Sensor calibration",
                "We selected three routes on each bank. Surveyors reversed the direction of travel on alternate days to reduce bias from rising afternoon temperatures.",
            ),
            (
                "数据处理",
                "轨迹匹配",
                "缺测值处理",
                "将轨迹投影到路网中心线后，以二十米为基本单元汇总记录。连续两次采样之间若跨过路口，则按实际行进方向分配时间。",
                "Data preparation",
                "Matching trajectories",
                "Missing observations",
                "Each track was projected onto a street centreline and divided into twenty metre intervals. We allocated time at crossings according to the observed direction of travel.",
            ),
            (
                "空间差异",
                "沿河断面",
                "桥头热暴露",
                "北岸靠近水面的区段风速较大，午后仍有行人短暂停留。桥头广场的地表温度则在十四时达到峰值，行人多沿建筑阴影绕行。",
                "Spatial contrasts",
                "River transects",
                "Exposure at crossings",
                "A breeze persisted along the northern bank. Surface temperatures on the bridge plaza peaked at two in the afternoon, when pedestrians followed the shadow of nearby buildings.",
            ),
            (
                "步行选择",
                "路径比较",
                "绕行距离",
                "受访者愿意多走一段距离以避开连续暴晒，但很少为了单个树池改变方向。带有座椅和饮水点的节点显著延长了老年组的停留时间。",
                "Route choice",
                "Paired paths",
                "Detour distance",
                "People walked farther to avoid long stretches of direct sun. A single tree rarely changed their route. Seating near water fountains encouraged longer stops.",
            ),
            (
                "敏感性分析",
                "分组检验",
                "天气条件",
                "剔除午间短时阵雨后，阴影覆盖与停留时间的关系仍然稳定。风速较高的两天，开敞路段与林下路段的差距缩小。",
                "Sensitivity analysis",
                "Subgroup estimates",
                "Weather conditions",
                "The association persisted after we excluded brief rain showers. On windy afternoons the differences between open and shaded sections narrowed.",
            ),
            (
                "规划建议",
                "节点改造",
                "树池与候行区",
                "桥头改造应优先覆盖等候信号灯的位置，在保证视距的前提下布置高分枝乔木。连续遮阴比扩大单个节点的绿化面积更能改善通行体验。",
                "Design implications",
                "Junction layouts",
                "Waiting areas",
                "At crossings, trees with raised crowns could shade waiting areas while keeping sight lines clear. Small planting sites can connect gaps in the existing canopy.",
            ),
            (
                "结论与展望",
                "主要发现",
                "季节限制",
                "样带比较提示，滨水空间的可达性还取决于通往河岸的最后一段街道。冬季日照与夏季遮阴的需求不同，后续调查需覆盖落叶前后的同一批路线。",
                "Conclusions",
                "Principal findings",
                "Seasonal limits",
                "The final approach to the river shapes access to the waterfront. A winter survey along the same routes would clarify how seasonal canopy loss affects comfort.",
            ),
        ];
        for (i, (title, sub, topic, cn, en, section, detail, para)) in chapters.iter().enumerate() {
            let n = i + 1;
            let mut props = String::from("<w:pageBreakBefore/>");
            if equations {
                props.push_str(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#);
            }
            let heading = if english {
                format!("Chapter {n}  {en}")
            } else if equations {
                title.to_string()
            } else {
                format!("第{n}章 {title}")
            };
            body += &p("Heading1", &props, "", &heading);
            body += &p("Heading2", "", "", if english { section } else { sub });
            body += &p("", "", "", if english { para } else { cn });
            body += &p("Heading3", "", "", if english { detail } else { topic });
            if english {
                body += &p(
                    "",
                    "",
                    "",
                    &format!(
                        "For transect {n}, we compared observations from the morning and afternoon at identical locations. The median difference was {:.1} degrees. We retained shaded and exposed segments in the same pair to account for local wind conditions.",
                        n as f64 * 0.3
                    ),
                );
                if i == 0 {
                    body.push_str(r#"<w:p><w:r><w:t>Measurement units and route identifiers follow the survey protocol.</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r><w:r><w:endnoteReference w:id="1"/></w:r></w:p>"#);
                }
                body += &p(
                    "",
                    "",
                    "",
                    "Field notes helped distinguish a deliberate stop from a delay at a signal. We excluded queues at the ferry terminal because departure times constrained the choice of route.",
                );
            } else {
                body += &p(
                    "",
                    "",
                    BODY,
                    &format!(
                        "以第{n}号观测点为例，十四时的黑球温度比同一断面林下高出{n}.2摄氏度。记录员在每次测量时同步标注云量、风向和过街信号状态，复核时将排队等候与主动停留分别统计。"
                    ),
                );
                body += &p(
                    "",
                    "",
                    BODY,
                    "对照同一时段的访谈记录，通勤者更关心能否连续通行，休闲步行者则更看重途中是否有树荫和可休息的座椅。两组在傍晚的路线选择趋于一致。",
                );
            }
            if equations && (2..=4).contains(&n) {
                let expr = ["ΔT=T₁−T₂", "S=Aₛ/A", "D=L−L₀"][n - 2];
                body += &format!(
                    r#"<w:p><m:oMath><m:r><m:t>{expr}</m:t></m:r></m:oMath><w:r><w:t>（{n}-1）</w:t></w:r></w:p>"#
                );
            }
            if equations && n == 3 {
                body.push_str(r#"<w:p><w:pPr><w:pStyle w:val="Caption"/></w:pPr><w:r><w:t>表 </w:t></w:r><w:fldSimple w:instr=" SEQ Table "><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r><w:t> 断面观测汇总</w:t></w:r></w:p><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>"#);
                for row in [
                    ["样带", "长度（米）", "树冠覆盖率", "停留人数"],
                    ["北岸", "820", "63%", "47"],
                    ["南岸", "795", "42%", "31"],
                ] {
                    body += "<w:tr>";
                    for cell in row {
                        body += &format!("<w:tc>{}</w:tc>", p("", CENTER, "", cell));
                    }
                    body += "</w:tr>";
                }
                body += "</w:tbl>";
                body.push_str(r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:t>居住区 → 树荫街巷 → 桥头 → 河岸步道</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Caption"/></w:pPr><w:r><w:t>图 </w:t></w:r><w:fldSimple w:instr=" SEQ Figure "><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r><w:t> 典型通行路径</w:t></w:r></w:p>"#);
            }
        }
        if mirrored {
            body += SECT;
            body += &p("", CENTER, BIG, "原创性声明");
            body += &p(
                "",
                "",
                BODY,
                "本人声明，论文中的观测记录由本人整理，引用的研究成果已逐项标明来源。",
            );
            body += &p("", "", "", "签名：沈清禾　　　　　二〇二六年六月");
            for (kind, tag, text) in [
                ("header", "hdr", "江湾大学 · 学位档案"),
                ("footer", "ftr", "原创性声明专页　存档联"),
            ] {
                for side in ["default", "even"] {
                    let file = match (kind, side) {
                        ("header", "default") => "header1",
                        ("header", _) => "header2",
                        ("footer", "default") => "footer1",
                        _ => "footer2",
                    };
                    parts.push((kind, file));
                    sect += &format!(r#"<w:{kind}Reference w:type="{side}" r:id="{file}"/>"#);
                    pkg.set(
                        &format!("word/{file}.xml"),
                        format!(r#"<w:{tag} xmlns:w="{w}">{}</w:{tag}>"#, p("", CENTER, "", text)).into_bytes(),
                    );
                }
            }
        }
        let doc = format!(
            r#"<w:document xmlns:w="{w}" xmlns:r="{r}" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><w:body>{body}<w:sectPr>{sect}<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1600" w:bottom="1440" w:left="1600" w:header="800" w:footer="800" w:gutter="0"/></w:sectPr></w:body></w:document>"#
        );
        pkg.set("word/document.xml", doc.into_bytes());
        pkg.set("_rels/.rels",format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="main" Type="{r}/officeDocument" Target="word/document.xml"/></Relationships>"#).into_bytes());
        let mut rels =
            String::from(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#);
        let mut types = String::from(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
        );
        for (kind, file) in parts {
            rels += &format!(r#"<Relationship Id="{file}" Type="{r}/{kind}" Target="{file}.xml"/>"#);
            types += &format!(
                r#"<Override PartName="/word/{file}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>"#
            );
        }
        pkg.set("word/_rels/document.xml.rels", (rels + "</Relationships>").into_bytes());
        pkg.set("[Content_Types].xml", (types + "</Types>").into_bytes());
        if name == "strict" {
            for part in &mut pkg.entries {
                let src = std::str::from_utf8(&part.data).unwrap();
                part.data = src
                    .replace(w, "http://purl.oclc.org/ooxml/wordprocessingml/main")
                    .replace(
                        "http://schemas.openxmlformats.org/officeDocument/2006/",
                        "http://purl.oclc.org/ooxml/officeDocument/",
                    )
                    .replace(
                        "http://schemas.openxmlformats.org/drawingml/2006/",
                        "http://purl.oclc.org/ooxml/drawingml/",
                    )
                    .replace("<w:document ", r#"<w:document w:conformance="strict" "#)
                    .into_bytes();
            }
        }
        fs::write(dir.join(format!("{name}-original.docx")), pkg.write().unwrap()).unwrap();
        let (out, after, report) = apply(name, pkg, json!(settings), &[], more).unwrap();
        let after = after.unwrap();
        if cover {
            let o = engine_word::outline::read(&after).unwrap();
            assert_eq!(o.paragraphs.iter().filter(|p| p.text.contains("滨水街区慢行网络的热舒适性研究")).count(), 1);
            assert!(report.contains("封面标题不进入目录和章名页眉"));
        }
        if mirrored {
            let o = engine_word::outline::read(&after).unwrap();
            assert_eq!(o.paragraphs.iter().find(|p| p.text.starts_with("关键词：")).unwrap().align.as_deref(), Some("left"));
            assert!(after.get_str("word/document.xml").unwrap().ends_with("</w:document>"));
            assert!(
                after
                    .get_str("word/document.xml")
                    .unwrap()
                    .rsplit_once("<w:sectPr>")
                    .unwrap()
                    .1
                    .contains("header1")
            );
        }
        fs::write(dir.join(format!("{name}-formatted.docx")), after.write().unwrap()).unwrap();
        fs::write(dir.join(format!("{name}-report.md")), report).unwrap();
        println!("{name}: {}", out.text);
        assert_eq!(out.data["specFailed"], 0, "{name}");
    }
}
