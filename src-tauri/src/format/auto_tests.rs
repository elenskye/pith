//! 自动出计划的测试：合成论文，和真实论文上人手确认过的计划比（`#[ignore]`，只打印段数）。

use std::collections::BTreeMap;
use std::path::PathBuf;

use engine_word::outline::Outline;
use engine_word::package::Package;
use engine_word::plan::Plan;
use engine_word::{outline, samples as fixture};

use super::auto;
use super::extract::{Assembled, assemble};
use super::planner::Draft;
use super::tests::sample_reqs;

/// 一段：样式 ID、段落属性、run 属性、文字
fn p(style: &str, ppr: &str, rpr: &str, text: &str) -> String {
    let style = if style.is_empty() { String::new() } else { format!(r#"<w:pStyle w:val="{style}"/>"#) };
    format!(r#"<w:p><w:pPr>{style}{ppr}</w:pPr><w:r><w:rPr>{rpr}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

const CENTER: &str = r#"<w:jc w:val="center"/>"#;
const BIG: &str = r#"<w:b/><w:sz w:val="32"/>"#;
const BOLD: &str = r#"<w:b/><w:sz w:val="24"/>"#;
const BODY: &str = r#"<w:sz w:val="24"/>"#;
const LONG: &str = "这是一段用来测试的正文，写得长一些，好让程序看得出它是正文而不是标题，里面没有任何真实的内容。";
const SECT: &str = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="851" w:footer="992" w:gutter="0"/></w:sectPr></w:pPr></w:p>"#;
const TABLE: &str = r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>格子</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;

pub(super) fn thesis(body: &[String]) -> Package {
    let mut pkg = fixture::build();
    let doc = pkg.get_str("word/document.xml").unwrap();
    let (head, _) = doc.split_once("<w:body>").unwrap();
    let end = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="851" w:footer="992" w:gutter="0"/></w:sectPr>"#;
    pkg.set("word/document.xml", format!("{head}<w:body>{}{end}</w:body></w:document>", body.concat()).into_bytes());
    pkg
}

fn body() -> String {
    p("", "", BODY, LONG)
}

/// 一篇完全没用标题样式的论文：封面单独一节、摘要、三章、图表、参考文献、致谢、声明
pub(super) fn unstyled() -> Package {
    thesis(&[
        p("", CENTER, r#"<w:sz w:val="44"/>"#, "某某大学本科毕业论文"),
        p("", "", r#"<w:sz w:val="32"/>"#, "学    号：20260001"),
        SECT.into(),
        p("", CENTER, BIG, "摘  要"),
        body(),
        p("", "", BODY, "关键词：合成；测试"),
        p("", CENTER, BIG, "第1章 绪论"),
        p("", "", BOLD, "1.1 研究背景"),
        body(),
        p("", "", BOLD, "1.2 研究问题"),
        body(),
        // 正文里的列表：编号和章的写法不同，不能当标题
        p("", "", BODY, "1. 第一条"),
        p("", "", BODY, "2. 第二条"),
        p("", CENTER, BIG, "第2章 方法"),
        p("", "", BOLD, "2.1 数据"),
        body(),
        p("", "", BOLD, "2.3 跳了号的"),
        body(),
        p("", "", BODY, "2.2 没加粗的"),
        body(),
        p("", CENTER, BODY, "表 2.1 样本构成"),
        TABLE.into(),
        p("", "", BODY, "表 2.1 展示了样本构成"),
        body(),
        p("", CENTER, BIG, "第3章 结论"),
        body(),
        p("", CENTER, BIG, "参考文献"),
        p("", "", BODY, "[1] 作者甲. 合成题名[J]. 合成刊名, 2020, 1(1): 1-2."),
        p("", "", BODY, "[2] 作者乙. 另一个题名[M]. 某地: 某社, 2021."),
        p("", CENTER, BIG, "致  谢"),
        body(),
        p("", CENTER, BIG, "学位论文原创性声明"),
        p("", "", BODY, "本人声明所呈交的论文是本人独立完成的。"),
    ])
}

pub(super) fn plan(pkg: &Package, assembled: &Assembled) -> (Outline, Draft, Plan) {
    let o = outline::read(pkg).unwrap();
    let d = auto::draft(pkg, &o, assembled).unwrap();
    let plan = d.to_plan("自动").unwrap();
    (o, d, plan)
}

/// 照计划每段排成什么样式（受保护的除外）
fn roles(o: &Outline, plan: &Plan) -> BTreeMap<usize, String> {
    o.paragraphs.iter().filter(|p| !p.is_empty() && !plan.is_protected(p.section)).map(|p| {
        let name = p.style.to_lowercase();
        (p.index, plan.rule_for(&p.text).or_else(|| plan.style_map.get(&name).cloned()).unwrap_or(name))
    }).collect()
}

fn texts(o: &Outline, plan: &Plan, role: &str) -> Vec<String> {
    roles(o, plan).into_iter().filter(|(_, r)| r == role).map(|(n, _)| o.paragraphs[n - 1].text.trim().to_string()).collect()
}

#[test]
fn headings_without_styles_are_recognised_only_with_evidence() {
    let (o, d, plan) = plan(&unstyled(), &assemble("示例", &sample_reqs()));
    assert_eq!(texts(&o, &plan, "heading 1"), ["摘  要", "第1章 绪论", "第2章 方法", "第3章 结论", "参考文献", "致  谢"]);
    assert_eq!(texts(&o, &plan, "heading 2"), ["1.1 研究背景", "1.2 研究问题", "2.1 数据"]);
    assert_eq!(texts(&o, &plan, "caption"), ["表 2.1 样本构成"]);
    assert_eq!(texts(&o, &plan, "bibliography").len(), 2);
    let unsure: Vec<&str> = d.unsure.iter().map(|u| u.text.as_str()).collect();
    assert!(unsure.iter().any(|t| t.starts_with("2.3 跳了号")), "{unsure:?}");
    assert!(unsure.iter().any(|t| t.starts_with("2.2 没加粗")), "{unsure:?}");
    assert!(unsure.iter().any(|t| t.starts_with("表 2.1 展示")), "{unsure:?}");
    assert_eq!(d.protect_sections.iter().map(|p| p.section).collect::<Vec<_>>(), [1]);
    let at = |a: &Option<engine_word::plan::Anchor>| a.as_ref().map(|a| a.text.clone());
    assert_eq!(at(&d.layout.front_start).as_deref(), Some("摘  要"));
    assert_eq!(at(&d.layout.body_start).as_deref(), Some("第1章 绪论"));
    assert_eq!(at(&d.layout.back_start).as_deref(), Some("学位论文原创性声明"));
}

/// 认错正文当标题是最坏的错：正文里带编号的加粗短句、碰巧接上章号的列表项都不算
#[test]
fn numbered_lines_in_the_body_are_never_headings() {
    let pkg = thesis(&[
        p("", CENTER, BIG, "1 引言"),
        body(),
        p("", CENTER, BIG, "2 方法"),
        p("", "", BOLD, "1. 先准备"),
        body(),
        p("", "", BOLD, "2. 再执行"),
        body(),
        p("", "", BOLD, "3. 后检查"),
        body(),
        p("", "", BODY, "3.5 万人参加了调查"),
        p("", "", BOLD, "2026 年的数据"),
        p("", "", BODY, "（一）没有加粗的条目"),
        p("", CENTER, BIG, "3 结果"),
        body(),
    ]);
    let (o, d, plan) = plan(&pkg, &assemble("示例", &sample_reqs()));
    let h1 = texts(&o, &plan, "heading 1");
    assert_eq!(&h1[..2], ["1 引言", "2 方法"]);
    assert!(h1.iter().all(|t| !t.contains("准备") && !t.contains("执行") && !t.contains("检查")), "{h1:?}");
    assert!(texts(&o, &plan, "heading 2").is_empty());
    assert!(d.unsure.iter().any(|u| u.text.contains("先准备")), "{:?}", d.unsure);
}

/// 用了样式的：章用标题 2、节用标题 3 的整体提一级；粘贴来的正文样式归到正文；手打的图题认成图题
#[test]
fn shifted_levels_and_pasted_styles_are_mapped() {
    let pkg = thesis(&[
        p("1", CENTER, "", "论文的题目"),
        p("2", "", "", "摘要"),
        body(),
        p("2", "", "", "1 引言"),
        body(),
        p("2", "", "", "2 方法"),
        p("3", "", "", "2.1 数据"),
        body(),
    ]);
    let (o, d, plan) = plan(&pkg, &assemble("示例", &sample_reqs()));
    assert_eq!(plan.style_map.get("heading 2").map(String::as_str), Some("heading 1"));
    assert_eq!(plan.style_map.get("heading 3").map(String::as_str), Some("heading 2"));
    assert!(!plan.style_map.contains_key("heading 1"));
    assert!(d.unsure.iter().any(|u| u.text == "论文的题目"));
    assert_eq!(d.layout.front_start.as_ref().map(|a| a.paragraph), Some(1), "题目和摘要在同一页，不从中间断开");
    assert_eq!(texts(&o, &plan, "heading 1").len(), 4);

    let (o, d, _plan) = self::plan(&fixture::build_real_like(), &assemble("示例", &sample_reqs()));
    assert_eq!(d.style_map.iter().map(|m| (m.from.as_str(), m.to.as_str())).collect::<Vec<_>>(), [("Normal (Web)", "normal"), ("p1", "normal")]);
    assert_eq!(texts(&o, &_plan, "caption"), ["图1   示例图"]);
    assert_eq!(d.protect_sections.iter().map(|p| p.section).collect::<Vec<_>>(), [1]);
}

/// 已经用好样式的论文：不多动，分区认得出
#[test]
fn a_well_styled_thesis_keeps_its_styles() {
    let (o, d, plan) = plan(&fixture::build_thesis_like(), &assemble("示例", &sample_reqs()));
    assert!(d.style_map.is_empty(), "{:?}", d.style_map);
    assert_eq!(texts(&o, &plan, "caption"), ["表 1.1 变量的描述统计"]);
    assert_eq!(texts(&o, &plan, "heading 2").len(), 3);
    let at = |a: &Option<engine_word::plan::Anchor>| a.as_ref().map(|a| a.text.clone());
    assert_eq!((at(&d.layout.front_start), at(&d.layout.body_start), at(&d.layout.back_start)), (Some("摘  要".into()), Some("1 引言".into()), Some("原创性声明".into())));
    assert!(d.unsure.is_empty(), "{:?}", d.unsure);
    assert!(d.layout.toc_at.is_none());
}

/// 同样的字还出现在页眉里：引擎按文字认会连页眉一起改，这段不排
#[test]
fn text_repeated_in_headers_is_left_alone() {
    let mut pkg = unstyled();
    let part = engine_word::package::story_parts(&pkg).into_iter().find(|p| p.contains("header")).unwrap();
    let xml = pkg.get_str(&part).unwrap();
    let at = xml.rfind("</w:hdr>").unwrap();
    pkg.set(&part, format!("{}<w:p><w:r><w:t>第2章 方法</w:t></w:r></w:p>{}", &xml[..at], &xml[at..]).into_bytes());
    let (o, d, plan) = plan(&pkg, &assemble("示例", &sample_reqs()));
    assert!(!texts(&o, &plan, "heading 1").contains(&"第2章 方法".to_string()));
    assert!(d.unsure.iter().any(|u| u.text == "第2章 方法"), "{:?}", d.unsure);
}

/// 真实论文（只读、不进 Git）：和人手确认过的计划逐段比，只打印段数，不打印论文的字。手动跑：
/// `PITH_REAL_THESIS=<real-thesis 文件夹> cargo test -p pith auto_plan_on_real -- --ignored --nocapture`
#[test]
#[ignore]
fn auto_plan_on_real_theses() {
    let dir = std::env::var("PITH_REAL_THESIS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../local/samples/real-thesis"));
    for (doc, manual) in [("毕业论文_终稿.docx", "final.plan.json"), ("毕业论文_完整稿_1.0.docx", "draft.plan.json")] {
        let pkg = Package::read(&std::fs::read(dir.join("src").join(doc)).unwrap()).unwrap();
        let hand = Plan::from_json(&std::fs::read_to_string(dir.join(manual)).unwrap()).unwrap();
        let (o, d, auto) = plan(&pkg, &assemble("示例", &sample_reqs()));
        let (a, b) = (roles(&o, &auto), roles(&o, &hand));
        let mut diff: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
        for n in a.keys().chain(b.keys()).collect::<std::collections::BTreeSet<_>>() {
            let get = |m: &BTreeMap<usize, String>| m.get(n).cloned().unwrap_or_else(|| "受保护".into());
            if get(&a) != get(&b) {
                diff.entry((get(&b), get(&a))).or_default().push(*n);
            }
        }
        println!("{manual}：非空段 {}，不同 {} 段（人手 → 自动：段号）{diff:?}", o.paragraphs.iter().filter(|p| !p.is_empty()).count(), diff.values().map(Vec::len).sum::<usize>());
        println!("  保护 人手 {:?} 自动 {:?}；分区 {:?}/{:?}/{:?}；没把握 {:?}；观察 {}", hand.protect_sections, auto.protect_sections,
            d.layout.front_start.as_ref().map(|a| a.paragraph), d.layout.body_start.as_ref().map(|a| a.paragraph), d.layout.back_start.as_ref().map(|a| a.paragraph),
            d.unsure.iter().map(|u| (u.paragraph, u.reason.as_str())).collect::<Vec<_>>(), d.observations.len());
        // 一步排完：写进临时目录，论文只读
        let (_dir, studio, data) = super::tests::make_studio("format-auto-real");
        super::tests::sample_spec(&studio, "示例规范");
        let copy = studio.projects().join("论文.docx");
        std::fs::copy(dir.join("src").join(doc), &copy).unwrap();
        let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
        let ctx = super::tests::direct_ctx(&studio, &data, &resolve);
        let start = std::time::Instant::now();
        let (r, _) = super::tools::format_once(&ctx, &copy, "示例规范", &[], None).unwrap();
        println!("  排版 {:.1} 秒；保真问题 {}，规范核对 {}/{}，照规范排了 {} 段", start.elapsed().as_secs_f64(), r.fidelity_problems, r.spec_checks - r.spec_failed, r.spec_checks, r.styled);
        assert!(r.delivered);
        assert!(diff.keys().all(|(hand, auto)| !auto.starts_with("heading") || hand.starts_with("heading")), "把别的认成了标题");
    }
}

/// 同一个文件夹里别的几稿：只看程序多认了哪些段（段号、字数、原样式、排成什么），不打印文字
#[test]
#[ignore]
fn auto_plan_over_every_real_draft() {
    let dir = std::env::var("PITH_REAL_THESIS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../local/samples/real-thesis"));
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join("src")).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "docx")).collect();
    files.sort();
    for (i, file) in files.iter().enumerate() {
        let pkg = Package::read(&std::fs::read(file).unwrap()).unwrap();
        let (o, d, auto) = plan(&pkg, &assemble("示例", &sample_reqs()));
        let made: Vec<_> = roles(&o, &auto).into_iter().filter(|(n, r)| *r != o.paragraphs[n - 1].style.to_lowercase() && r != "normal").map(|(n, r)| (n, o.paragraphs[n - 1].chars(), o.paragraphs[n - 1].style.clone(), r)).collect();
        println!("第 {} 份：{} 段，认出 {made:?}；样式 {:?}；没把握 {}", i + 1, o.paragraphs.len(), auto.style_map, d.unsure.len());
        assert!(made.iter().all(|(_, chars, _, r)| !r.starts_with("heading") || *chars <= 50));
    }
}

/// 模型写的草稿盖在程序认的上面：写了的听它的，没写的照旧；分界接不上的退回
#[test]
fn a_draft_from_the_model_overrides_the_automatic_one() {
    let pkg = unstyled();
    let assembled = assemble("示例", &sample_reqs());
    let (o, base, _) = plan(&pkg, &assembled);
    let st = &assembled.spec.structure;
    let body = base.layout.body_start.clone();
    let value = serde_json::json!({ "paragraph_rules": [{ "pattern": "^2\\.3 跳了号的$", "style": "heading2" }, { "pattern": "^1\\.1 研究背景$", "style": "body" }], "layout": { "back_start": 0, "duplex": true } });
    let merged = super::planner::overlay(base.clone(), &value, &o, st).unwrap();
    let plan = merged.to_plan("合并").unwrap();
    let h2 = texts(&o, &plan, "heading 2");
    assert!(h2.contains(&"2.3 跳了号的".into()) && !h2.contains(&"1.1 研究背景".into()) && h2.contains(&"2.1 数据".into()), "{h2:?}");
    assert!(merged.unsure.iter().all(|u| !u.text.starts_with("2.3")) && merged.unsure.len() + 1 == base.unsure.len());
    assert_eq!(merged.protect_sections, base.protect_sections);
    assert_eq!(merged.layout.body_start, body);
    assert!(merged.layout.back_start.is_none() && merged.layout.duplex);
    let bad = serde_json::json!({ "layout": { "front_start": body.unwrap().paragraph + 5 } });
    assert!(super::planner::overlay(base, &bad, &o, st).unwrap_err().contains("接不上"));
}
