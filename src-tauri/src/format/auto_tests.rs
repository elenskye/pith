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
pub(super) fn p(style: &str, ppr: &str, rpr: &str, text: &str) -> String {
    let style = if style.is_empty() { String::new() } else { format!(r#"<w:pStyle w:val="{style}"/>"#) };
    format!(r#"<w:p><w:pPr>{style}{ppr}</w:pPr><w:r><w:rPr>{rpr}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

pub(super) const CENTER: &str = r#"<w:jc w:val="center"/>"#;
pub(super) const BIG: &str = r#"<w:b/><w:sz w:val="32"/>"#;
const BOLD: &str = r#"<w:b/><w:sz w:val="24"/>"#;
pub(super) const BODY: &str = r#"<w:sz w:val="24"/>"#;
const LONG: &str = "这是一段用来测试的正文，写得长一些，好让程序看得出它是正文而不是标题，里面没有任何真实的内容。";
pub(super) const SECT: &str = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="851" w:footer="992" w:gutter="0"/></w:sectPr></w:pPr></w:p>"#;
pub(super) const TABLE: &str = r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>格子</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;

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

/// 编号和字之间是制表符的一段
fn tabbed(style: &str, ppr: &str, rpr: &str, number: &str, text: &str) -> String {
    let xml = p(style, ppr, rpr, number);
    xml.replace("</w:t></w:r>", &format!("</w:t></w:r><w:r><w:rPr>{rpr}</w:rPr><w:tab/><w:t>{text}</w:t></w:r>"))
}

pub(super) const AUTO_NUMBER: &str = r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#;

/// 在样式表里加一个段落样式（样式 ID 和名字一样）
fn add_style(pkg: &mut Package, name: &str) {
    let xml = pkg.get_str("word/styles.xml").unwrap();
    let style = format!(r#"<w:style w:type="paragraph" w:customStyle="1" w:styleId="{name}"><w:name w:val="{name}"/><w:rPr><w:sz w:val="24"/></w:rPr></w:style></w:styles>"#);
    pkg.set("word/styles.xml", xml.replace("</w:styles>", &style).into_bytes());
}

fn auto(paras: &[String]) -> (Outline, Draft, Plan) {
    plan(&thesis(paras), &assemble("示例", &sample_reqs()))
}

fn text_at(a: &Option<engine_word::plan::Anchor>) -> Option<String> {
    a.as_ref().map(|a| a.text.clone())
}

/// 编号后面是制表符的标题、图题表题、文献（Pith 自己的书目就是「[1]⇥…」）：引擎认段时看不到制表符，两边都要对得上
#[test]
fn a_tab_after_the_number_is_recognised() {
    let (o, d, plan) = auto(&[
        p("", CENTER, BIG, "摘要"),
        body(),
        tabbed("", CENTER, BIG, "第1章", "绪论"),
        tabbed("", "", BOLD, "1.1", "研究背景"),
        body(),
        tabbed("", CENTER, BODY, "表 2.1", "样本构成"),
        TABLE.into(),
        tabbed("", CENTER, BIG, "第2章", "方法"),
        body(),
        p("", CENTER, BIG, "参考文献"),
        tabbed("", "", BODY, "[1]", "作者甲. 合成题名[J]. 合成刊名, 2020, 1(1): 1-2."),
        tabbed("", "", BODY, "[2]", "作者乙. 另一个题名[M]. 某地: 某社, 2021."),
    ]);
    assert_eq!(texts(&o, &plan, "heading 1"), ["摘要", "第1章\t绪论", "第2章\t方法", "参考文献"], "{:?}", d.unsure);
    assert_eq!(texts(&o, &plan, "heading 2"), ["1.1\t研究背景"]);
    assert_eq!(texts(&o, &plan, "caption"), ["表 2.1\t样本构成"]);
    assert_eq!(texts(&o, &plan, "bibliography").len(), 2);
    assert!(d.unsure.is_empty(), "{:?}", d.unsure);
    // 引擎看到的字没有制表符
    assert_eq!(plan.rule_for("第1章绪论").as_deref(), Some("heading 1"));
    assert_eq!(plan.rule_for("[1]作者甲. 合成题名[J]. 合成刊名, 2020, 1(1): 1-2.").as_deref(), Some("bibliography"));
}

/// 加粗的小点不是标题：一级标题用 Word 自动编号的（编号不在字里）、没编号的、在摘要里的、连着全加粗的
#[test]
fn bold_points_are_never_chapters() {
    let points = |sep: bool| -> Vec<String> {
        ["1. 数据清洗", "2. 变量构造", "3. 稳健检验"].iter().flat_map(|t| if sep { vec![p("", "", BOLD, t), body()] } else { vec![p("", "", BOLD, t)] }).collect()
    };
    let cases: Vec<(&str, Vec<String>, Vec<&str>)> = vec![
        ("自动编号的一级标题", vec![p("1", AUTO_NUMBER, "", "引言"), body(), p("1", AUTO_NUMBER, "", "研究方法"), body()], vec!["引言", "研究方法"]),
        ("没编号的一级标题", vec![p("1", "", "", "引言"), body(), p("1", "", "", "研究方法"), body()], vec!["引言", "研究方法"]),
        ("没样式没编号的一级标题", vec![p("", CENTER, BIG, "引言"), body(), p("", CENTER, BIG, "研究方法"), body()], vec!["引言"]),
        ("摘要里", vec![p("", CENTER, BIG, "摘要"), body()], vec!["摘要"]),
        ("加粗的摘要里", vec![p("", "", BOLD, "摘要"), body()], vec!["摘要"]),
        ("加粗的前言里", vec![p("", "", BOLD, "前言"), body()], vec!["前言"]),
    ];
    let chapters = [p("", CENTER, BIG, "1 绪论"), p("", "", BOLD, "1.1 背景"), body(), p("", CENTER, BIG, "2 方法"), body()];
    for (name, head, want) in cases {
        for sep in [true, false] {
            let mut paras = head.clone();
            paras.extend(points(sep));
            let tail = head.len() == 2;
            if tail {
                paras.extend(chapters.clone());
            }
            let (o, d, plan) = auto(&paras);
            let mut want = want.clone();
            if tail {
                want.extend(["1 绪论", "2 方法"]);
                assert_eq!(texts(&o, &plan, "heading 2"), ["1.1 背景"], "{name}");
                assert_eq!(text_at(&d.layout.body_start).as_deref(), Some(if name.contains("前言") { "前言" } else { "1 绪论" }), "{name}");
            }
            assert_eq!(texts(&o, &plan, "heading 1"), want, "{name} {sep}：{:?}", d.unsure);
            assert!(d.unsure.iter().any(|u| u.text.contains("变量构造")), "{name}");
        }
    }
}

/// 章标题只是加粗、和正文一样大：从「1 引言」起、下面接着「1.1」、或和「参考文献」一个样子的才认
#[test]
fn chapters_that_are_only_bold_need_a_witness() {
    let (o, _, plan) = auto(&[p("", "", BOLD, "1 引言"), body(), p("", "", BOLD, "1. 贡献一"), body(), p("", "", BOLD, "2. 贡献二"), body(), p("", "", BOLD, "2 方法"), body()]);
    let h1 = texts(&o, &plan, "heading 1");
    assert!(h1.contains(&"1 引言".into()) && !h1.iter().any(|t| t.contains("贡献")), "{h1:?}");
    let (o, _, plan) = auto(&[p("", "", BOLD, "一、问题的提出"), body(), p("", "", BOLD, "二、研究方法"), body(), p("", "", BOLD, "参考文献"), p("", "", BODY, "[1] 作者甲. 合成题名[J]. 合成刊名, 2020.")]);
    assert_eq!(texts(&o, &plan, "heading 1"), ["一、问题的提出", "二、研究方法", "参考文献"]);
    let (o, _, plan) = auto(&[p("", "", BOLD, "1 研究背景"), p("", "", BOLD, "1.1 现状"), body(), p("", "", BOLD, "2 数据"), body()]);
    assert_eq!(texts(&o, &plan, "heading 1"), ["1 研究背景", "2 数据"]);
    assert_eq!(texts(&o, &plan, "heading 2"), ["1.1 现状"]);
    let (o, d, plan) = auto(&[body(), p("", "", BOLD, "1. 准备材料"), body(), p("", "", BOLD, "2. 清洗数据"), body()]);
    assert!(texts(&o, &plan, "heading 1").is_empty());
    assert_eq!(d.unsure.len(), 2);
}

/// 「第1章」下面加粗的「一、」：每章都从头数的是节，只在一章里出现的多半是小点
#[test]
fn bold_sections_repeat_in_every_chapter() {
    let points = || vec![p("", "", BOLD, "一、甲"), body(), p("", "", BOLD, "二、乙"), body()];
    let chapter = |t: &str| p("", CENTER, BIG, t);
    let mut paras = vec![chapter("第一章 绪论")];
    paras.extend(points());
    paras.extend([chapter("第二章 方法"), body()]);
    let (o, d, plan) = auto(&paras);
    assert!(texts(&o, &plan, "heading 2").is_empty());
    assert!(d.unsure.iter().any(|u| u.text == "一、甲"));
    paras.extend([p("", "", BOLD, "一、丙"), body(), p("", "", BOLD, "二、丁"), body()]);
    let (o, _, plan) = auto(&paras);
    assert_eq!(texts(&o, &plan, "heading 2"), ["一、甲", "二、乙", "一、丙", "二、丁"]);
}

/// 一两处别的编号混进来，不影响全篇的标题
#[test]
fn a_stray_number_does_not_break_the_levels() {
    let arabic = |stray: &[&str]| {
        let mut v = vec![p("", CENTER, BIG, "1 引言"), p("", "", BOLD, "1.1 背景"), body()];
        v.extend(stray.iter().flat_map(|t| [p("", "", BOLD, t), body()]));
        v.extend([p("", "", BOLD, "1.2 问题"), body(), p("", CENTER, BIG, "2 方法"), p("", "", BOLD, "2.1 数据"), body()]);
        v
    };
    for stray in [&["一、核心假设"][..], &["一、核心假设", "二、边界条件"], &["第3章 的内容"]] {
        let (o, d, plan) = auto(&arabic(stray));
        assert_eq!(texts(&o, &plan, "heading 1"), ["1 引言", "2 方法"], "{stray:?} {:?}", d.unsure);
        assert_eq!(texts(&o, &plan, "heading 2"), ["1.1 背景", "1.2 问题", "2.1 数据"]);
        assert_eq!(text_at(&d.layout.body_start).as_deref(), Some("1 引言"));
        assert!(d.unsure.iter().any(|u| u.text.chars().take(3).eq(stray[0].chars().take(3))), "{:?}", d.unsure);
    }
    let (o, d, plan) = auto(&[
        p("", CENTER, BIG, "一、绪论"), p("", "", BOLD, "（一）研究背景"), body(), p("", "", BOLD, "3.5 万人参与调查"), body(), p("", "", BOLD, "（二）研究问题"), body(),
        p("", CENTER, BIG, "二、方法"), p("", "", BOLD, "（一）数据"), body(), p("", CENTER, BIG, "三、结论"), body(),
    ]);
    assert_eq!(texts(&o, &plan, "heading 1"), ["一、绪论", "二、方法", "三、结论"], "{:?}", d.unsure);
    assert_eq!(texts(&o, &plan, "heading 2"), ["（一）研究背景", "（二）研究问题", "（一）数据"]);
    // 章用了标题样式、写「第一章」，节没用样式
    let (o, _, plan) = auto(&[p("1", "", "", "第一章 绪论"), p("", "", BIG, "一、背景"), body(), p("", "", BIG, "二、问题"), body(), p("", "", BOLD, "2.5 亿元投入"), body(), p("1", "", "", "第二章 方法"), body()]);
    assert_eq!(texts(&o, &plan, "heading 2"), ["一、背景", "二、问题"]);
}

/// 正文从第一章起：后面表格里的「合计⇥100」、放在文末的英文摘要不影响；自动编号的第一章也认
#[test]
fn the_body_starts_at_the_first_chapter() {
    let total = TABLE.replace("<w:t>格子</w:t>", "<w:t>合计</w:t><w:tab/><w:t>100</w:t>");
    let (_, d, _) = auto(&[
        p("", CENTER, BIG, "摘要"), body(),
        p("", CENTER, BIG, "目录"), tabbed("", "", BODY, "1 引言", "1"), tabbed("", "", BODY, "2 方法", "2"),
        p("", CENTER, BIG, "1 引言"), body(), total, body(), p("", "", BODY, "取值为 1, 2……10"),
        p("", CENTER, BIG, "2 方法"), body(),
        p("", CENTER, BIG, "参考文献"), p("", "", BODY, "[1] 作者甲. 合成题名[J]. 合成刊名, 2020."),
        p("", CENTER, BIG, "Abstract"), body(),
    ]);
    assert_eq!((text_at(&d.layout.front_start).as_deref(), text_at(&d.layout.body_start).as_deref()), (Some("摘要"), Some("1 引言")));
    assert_eq!(d.layout.body_start.unwrap().paragraph, 6);

    let (_, d, _) = auto(&[p("1", "", "", "摘要"), body(), p("1", AUTO_NUMBER, "", "研究背景与意义"), body(), p("1", AUTO_NUMBER, "", "研究方法"), body(), p("1", AUTO_NUMBER, "", "参考文献")]);
    assert_eq!(text_at(&d.layout.body_start).as_deref(), Some("研究背景与意义"));
    // 编号写在标题样式里、段落上看不到的
    let mut pkg = thesis(&[p("1", "", "", "摘要"), body(), p("1", "", "", "研究背景与意义"), body(), p("1", "", "", "研究方法"), body()]);
    let xml = pkg.get_str("word/styles.xml").unwrap();
    let at = xml.find(r#"w:styleId="1""#).unwrap();
    let ppr = at + xml[at..].find("<w:pPr>").unwrap() + "<w:pPr>".len();
    pkg.set("word/styles.xml", format!("{}{AUTO_NUMBER}{}", &xml[..ppr], &xml[ppr..]).into_bytes());
    let (_, d, _) = plan(&pkg, &assemble("示例", &sample_reqs()));
    assert_eq!(text_at(&d.layout.body_start).as_deref(), Some("研究背景与意义"));
    // 前言在目录前面的是前置部分，在目录后面的是正文
    let toc = [p("", CENTER, BIG, "目录"), tabbed("", "", BODY, "第1章 绪论", "1")];
    let preface = [p("", CENTER, BIG, "前言"), body()];
    let chapter = [p("", CENTER, BIG, "第1章 绪论"), body()];
    let (_, d, _) = auto(&[&preface[..], &toc, &chapter].concat());
    assert_eq!(text_at(&d.layout.body_start).as_deref(), Some("第1章 绪论"));
    let (_, d, _) = auto(&[&toc[..], &preface, &chapter].concat());
    assert_eq!(text_at(&d.layout.body_start).as_deref(), Some("前言"));
}

/// 封面、声明里的表格不排三线表；学号、导师都在表格里的也认得出是封面
#[test]
fn cover_and_statement_tables_are_left_alone() {
    let info = TABLE.replace("格子", "学号：20260001");
    let (_, d, plan) = auto(&[
        p("", CENTER, r#"<w:sz w:val="44"/>"#, "某某大学"),
        p("", CENTER, r#"<w:sz w:val="32"/>"#, "一个合成的题目"),
        info,
        p("", CENTER, BIG, "摘要"), body(),
        p("", CENTER, BIG, "1 引言"), body(), TABLE.into(),
        p("", CENTER, BIG, "原创性声明"), p("", "", BODY, "本人声明所呈交的论文是本人独立完成的。"), TABLE.into(),
    ]);
    assert_eq!(text_at(&d.layout.front_start).as_deref(), Some("摘要"));
    assert_eq!(d.skip_tables.iter().map(|t| t.table).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(plan.layout.skip_tables, [1, 3]);
    // 没有摘要、整篇一节的，不因为末尾有声明就整节护住；声明分两页的，从第一页起；后面还有致谢的不从这里断开，写进「其他情况」
    let end = |more: &[String]| auto(&[&[p("", CENTER, BIG, "1 引言"), body(), p("", CENTER, BIG, "2 方法"), body(), p("", CENTER, BIG, "原创性声明"), body(), p("", CENTER, BIG, "使用授权书"), body()], more].concat()).1;
    assert_eq!(text_at(&end(&[]).layout.back_start).as_deref(), Some("原创性声明"));
    assert!(end(&[]).protect_sections.is_empty());
    let d = end(&[p("", CENTER, BIG, "致谢"), body()]);
    assert!(d.layout.back_start.is_none() && d.observations.iter().any(|o| o.paragraphs == [5]), "{:?}", d.observations);
    let (_, d, _) = auto(&[p("", CENTER, BIG, "某某大学"), p("", CENTER, BIG, "硕士论文"), p("", CENTER, BIG, "摘要"), body(), p("", CENTER, BIG, "1 引言"), body()]);
    assert_eq!(text_at(&d.layout.front_start).as_deref(), Some("摘要"));
}

/// 参考文献到附录、成果、简历为止；带编号的「6 参考文献」也认
#[test]
fn references_end_where_the_next_part_begins() {
    let entry = || p("", "", BODY, "[1] 作者甲. 合成题名[J]. 合成刊名, 2020, 1(1): 1-2.");
    for title in ["附录A 调查问卷", "附录1 变量表", "攻读硕士学位期间发表的学术论文", "在学期间研究成果", "个人简历", "作者简介"] {
        for look in [BIG, BODY] {
            let (o, _, plan) = auto(&[
                p("", CENTER, BIG, "1 引言"), body(), p("", CENTER, BIG, "参考文献"), entry(),
                p("", "", look, title), p("", "", BODY, "1. 您的年龄是多少，请在下面填写"), p("", "", BODY, "2020 年在某大学学习，参加过一些合成的研究项目，写过一些合成的报告。"),
            ]);
            assert_eq!(texts(&o, &plan, "bibliography").len(), 1, "{title}");
        }
    }
    // 换了一节、又不像文献的，也到此为止
    let (o, _, plan) = auto(&[p("", CENTER, BIG, "1 引言"), body(), p("", CENTER, BIG, "参考文献"), entry(), SECT.into(), p("", "", BODY, "2020 年在某大学学习，参加过一些合成的研究项目，写过一些合成的报告。")]);
    assert_eq!(texts(&o, &plan, "bibliography").len(), 1);
    for (one, last) in [("1 引言", "2 参考文献"), ("第1章 引言", "第2章 参考文献"), ("一、引言", "二、参考文献"), ("1 引言", "参考文献（References）")] {
        let (o, d, plan) = auto(&[p("", CENTER, BIG, one), body(), p("", CENTER, BIG, last), entry()]);
        assert_eq!(texts(&o, &plan, "heading 1"), [one, last], "{:?}", d.unsure);
        assert_eq!(texts(&o, &plan, "bibliography").len(), 1, "{last}");
        assert_eq!(text_at(&d.layout.body_start).as_deref(), Some(one));
    }
}

/// 名字里带「正文」的不都是正文
#[test]
fn styles_named_after_the_body_are_not_all_body() {
    for (name, want) in [("正文1", true), ("正文文本", true), ("论文正文", true), ("正文标题1", false), ("摘要正文", false), ("表格正文", false), ("脚注正文", false), ("参考文献正文", false), ("引文正文", false)] {
        let mut pkg = thesis(&[p("", CENTER, BIG, "1 引言"), body(), p(name, "", "", LONG)]);
        add_style(&mut pkg, name);
        let (_, _, plan) = plan(&pkg, &assemble("示例", &sample_reqs()));
        assert_eq!(plan.style_map.contains_key(name), want, "{name}");
    }
    // 表格里也用的不动
    let mut pkg = thesis(&[p("", CENTER, BIG, "1 引言"), body(), p("正文1", "", "", LONG), TABLE.replace("<w:p><w:r><w:t>格子</w:t></w:r></w:p>", &p("正文1", "", "", "格子"))]);
    add_style(&mut pkg, "正文1");
    let (_, d, plan) = plan(&pkg, &assemble("示例", &sample_reqs()));
    assert!(plan.style_map.is_empty() && d.observations.iter().any(|o| o.text.contains("正文1")), "{:?}", d.observations);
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
        println!("  排版 {:.1} 秒；保真问题 {}，规范核对 {} 项：不符 {}、未核对 {}；照规范排了 {} 段", start.elapsed().as_secs_f64(), r.fidelity_problems, r.spec_checks, r.spec_failed, r.spec_unchecked, r.styled);
        println!("  只检查项 {:?}", r.checks.iter().map(|c| (c.requirement.as_str(), c.ok)).collect::<Vec<_>>());
        assert!(r.delivered && !r.report_md.contains("需映射的样式已不再使用 | ✗"));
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

/// 有一项无效就整份退回、说清哪一项；保护的分节在程序认的上面增减；样式映射到自己是「不动」
#[test]
fn a_draft_adds_to_the_automatic_protection_and_is_refused_when_wrong() {
    let mut paras = vec![SECT.to_string()];
    paras.insert(0, p("", CENTER, BIG, "某某大学硕士论文"));
    paras.extend([p("", CENTER, BIG, "摘要"), body(), p("", CENTER, BIG, "1 引言"), body(), p("a", "", "", LONG), TABLE.into(), SECT.into(), p("", CENTER, BIG, "2 方法"), body()]);
    let mut pkg = thesis(&paras);
    add_style(&mut pkg, "正文1");
    let xml = pkg.get_str("word/document.xml").unwrap().replace(r#"w:pStyle w:val="a""#, r#"w:pStyle w:val="正文1""#);
    pkg.set("word/document.xml", xml.into_bytes());
    let assembled = assemble("示例", &sample_reqs());
    let (o, base, _) = plan(&pkg, &assembled);
    let over = |v: serde_json::Value| super::planner::overlay(base.clone(), &v, &o, &assembled.spec.structure);
    let sections = |d: &Draft| d.to_plan("").unwrap().protect_sections;
    assert_eq!(sections(&base), [1]);
    assert_eq!(sections(&over(serde_json::json!({ "protect_sections": [{ "section": 3 }] })).unwrap()), [1, 3]);
    assert!(sections(&over(serde_json::json!({ "protect_sections": [{ "section": 1, "protect": false }] })).unwrap()).is_empty());
    let skipped = |v: serde_json::Value| over(v).unwrap().to_plan("").unwrap().layout.skip_tables;
    assert_eq!(skipped(serde_json::json!({ "skip_tables": [{ "table": 1 }] })), [1]);
    assert!(skipped(serde_json::json!({ "skip_tables": [{ "table": 1, "skip": false }] })).is_empty());

    assert!(base.style_map.iter().any(|m| m.from == "正文1"));
    assert!(over(serde_json::json!({ "style_map": [{ "from": "正文1", "to": "正文1" }] })).unwrap().style_map.is_empty());

    for (bad, word) in [
        (serde_json::json!({ "protect_sections": [{ "section": 99 }] }), "99"),
        (serde_json::json!({ "layout": { "body_start": 999 } }), "999"),
        (serde_json::json!({ "skip_tables": [{ "table": 7 }] }), "7"),
        (serde_json::json!({ "style_map": [{ "from": "没有这个", "to": "body" }] }), "没有这个"),
    ] {
        let e = over(bad).unwrap_err();
        assert!(e.contains(word) && !e.contains("已去掉"), "{e}");
    }
}

#[test]
fn a_trailing_abstract_cannot_be_the_cover_boundary() {
    let (o, d, plan) = auto(&[p("", CENTER, BIG, "1 引言"), body(), p("", CENTER, BIG, "2 方法"), body(), p("", CENTER, BIG, "Abstract"), body()]);
    assert_eq!(text_at(&d.layout.body_start).as_deref(), Some("1 引言"));
    assert!(d.layout.front_start.is_none());
    assert_eq!(texts(&o, &plan, "heading 1"), ["1 引言", "2 方法", "Abstract"]);
}

#[test]
fn a_statement_does_not_swallow_an_unstyled_appendix_or_a_single_section() {
    let (_, d, _) = auto(&[body(), body(), p("", CENTER, BIG, "原创性声明"), body(), TABLE.into(), p("", "", BODY, "附录A 问卷"), TABLE.into()]);
    assert!(d.protect_sections.is_empty());
    assert_eq!(d.skip_tables.iter().map(|t| t.table).collect::<Vec<_>>(), [1]);
    assert!(d.layout.back_start.is_none());
}

#[test]
fn bold_lists_do_not_borrow_evidence_from_other_headings() {
    for first in [p("", CENTER, BIG, "摘要"), p("1", AUTO_NUMBER, "", "引言"), body()] {
        let (o, d, plan) = auto(&[first, body(), p("", "", BOLD, "1. 数据清洗"), body(), p("", "", BOLD, "2. 编码"), body(), p("", "", BOLD, "参考文献")]);
        assert!(!texts(&o, &plan, "heading 1").iter().any(|t| t.contains("数据清洗")), "{:?}", d.unsure);
        assert!(d.unsure.iter().any(|u| u.text.contains("数据清洗")));
    }
}

#[test]
fn two_decimals_do_not_cancel_chinese_chapters() {
    let (o, _, plan) = auto(&[p("", CENTER, BIG, "一、绪论"), body(), p("", "", BOLD, "1.1 万人参与"), body(), p("", "", BOLD, "3.5 万人报名"), body(), p("", CENTER, BIG, "二、方法"), body()]);
    assert_eq!(texts(&o, &plan, "heading 1"), ["一、绪论", "二、方法"]);
    assert!(texts(&o, &plan, "heading 2").is_empty());
}

#[test]
fn invalid_layout_cannot_remove_a_boundary() {
    let pkg = unstyled();
    let assembled = assemble("示例", &sample_reqs());
    let (o, base, _) = plan(&pkg, &assembled);
    for bad in [
        serde_json::json!({"layout":{"body_start":-1}}),
        serde_json::json!({"layout":{"toc_at":-1}}),
        serde_json::json!({"layout":{"total_labels":["合计", " "]}}),
        serde_json::json!({"observations":[{"text":"核对","paragraphs":[999]}]}),
        serde_json::json!({"protect_sections":[{"section":1,"protect":false},{"section":1}]}),
    ] {
        assert!(super::planner::overlay(base.clone(), &bad, &o, &assembled.spec.structure).is_err(), "{bad}");
    }
}

#[test]
fn numbered_cover_precedes_body() {
    for section in [true, false] {
        for abstract_page in [true, false] {
            let mut paras = vec![TABLE.replace("格子", "作者：张三"), p("1", AUTO_NUMBER, "", "我国农村居民就业研究")];
            if section { paras.push(SECT.into()) }
            if abstract_page { paras.extend([p("", CENTER, BIG, "摘要"), body()]) }
            paras.extend([p("1", AUTO_NUMBER, "", "绪论"), body()]);
            let (_, d, _) = auto(&paras);
            if section || abstract_page {
                assert_eq!(text_at(&d.layout.body_start).as_deref(), Some("绪论"));
                assert!(d.layout.toc_at.as_ref().is_none_or(|a| a.text == "绪论"));
                assert_eq!(d.protect_sections.len(), usize::from(section));
            } else {
                assert!(d.layout.body_start.is_none() && d.layout.toc_at.is_none());
                assert!(d.observations.iter().any(|o| o.text.contains("封面")));
            }
        }
    }
}
