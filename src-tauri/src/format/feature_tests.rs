//! 规范里后加的几样各走一遍「规范 → 计划 → 应用 → 核对」：全文字数、四线表和合计线、脚注分隔线、表注、编号公式、
//! 目录、双面对称页边距，以及一步排完的 `extra`、`draft`。

use std::path::{Path, PathBuf};

use engine_word::package::Package;
use engine_word::samples as fixture;
use serde_json::{Value, json};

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
    let (out, _, _) = applied("format-words", fixture::build_extras(), json!([set("body", "size", "12pt")]), &checks, json!({}));
    let c = &out.data["checks"];
    assert_eq!((c[0]["value"].as_str(), c[0]["ok"].as_bool()), (Some("204 字"), Some(true)), "和 Word 自己数的一样");
    assert_eq!(c[1]["ok"], false);
    assert_eq!(c[2]["ok"], Value::Null, "没写范围的只报数");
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
    assert_eq!(far.style.to_lowercase(), "normal");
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

/// 引擎还接不上的两样：不排一半，说清楚关哪一条
#[test]
fn unsupported_settings_are_refused_with_the_requirement_to_turn_off() {
    for (name, settings, word) in [("format-toc-off", json!([set("toc_build", "depth", "2")]), "目录"), ("format-mirror-off", json!([set("page", "mirror_margins", true)]), "对称")] {
        let Err(ToolErr::Rejected(e)) = apply(name, fixture::build_extras(), settings, &[], json!({})) else { panic!("{name}") };
        assert!(e.contains(word) && e.contains("A1"), "{e}");
    }
}

/// 目录：引擎公开「排版前段号 → 排版后段号」以后去掉 `ignore`（`paragraphs::paragraph_map`、`apply::check_supported`）
#[test]
#[ignore = "等引擎公开段号对应"]
fn a_missing_toc_is_generated_before_the_body() {
    let toc = json!([set("toc_build", "depth", "2"), set("toc_build", "title", "目  录"), set("body", "size", "12pt"), set("body", "align", "both")]);
    let (_, pkg, report) = applied("format-toc", fixture::build_extras(), toc, &[], json!({}));
    let o = engine_word::outline::read(&pkg).unwrap();
    let title = at(&pkg, "目  录");
    assert!(o.paragraphs[title + 1].style.eq_ignore_ascii_case("toc 1"));
    assert!(title < o.paragraphs.iter().position(|p| p.text == "1 引言").unwrap());
    assert!(report.contains("目录"));
}

/// 双面对称页边距：引擎有 `Page.mirror_margins` 以后去掉 `ignore`
#[test]
#[ignore = "等引擎加对称页边距"]
fn mirrored_margins_are_written_to_settings() {
    let (_, pkg, _) = applied("format-mirror", fixture::build_extras(), json!([set("page", "mirror_margins", true)]), &[], json!({}));
    assert!(pkg.get_str("word/settings.xml").unwrap().contains("mirrorMargins"));
}
