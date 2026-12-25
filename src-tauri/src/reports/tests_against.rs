//! 提交稿对照基准。稿子全是合成的。

use super::against::{Compared, Sent, Side, compare};
use super::numbers::Finding;

const REFS: &str = "# 参考文献\n\n[@wang2020] 王一. 数字经济与就业[J]. 经济研究, 2020, 55(3): 12-28.\n\n[@li_2019] 李二. 平台用工[M]. 北京: 某某出版社, 2019.\n\n[@smith] Smith J. Platform work[J]. Labour, 2018, 4(2): 1-20.\n";
const TERMS: [&str; 5] = ["双重差分", "双重差分模型", "平台用工", "AI", "调节效应"];

const CHAPTER: &str = "# 第三章 实证结果

## 3.1 基准回归

本文首先采用双重差分模型估计政策的平均效应，样本覆盖 2011—2020 年 286 个城市 [@wang2020, 15]。结果显示，处理组的就业率平均提高了 {{m:jobs.rate}}，在 1% 的水平上显著。

进一步加入控制变量以后，系数从 0.053 下降到 0.047，标准误为 0.012，说明遗漏变量并没有主导这一结果 [@li_2019; @smith]。

为了排除事前趋势的干扰，本文估计了政策实施前后各 3 期的动态效应，$\\beta_{-1}$ 及以前的系数均不显著（p > 0.1），平行趋势假设得到支持。

$$
Y_{it} = \\alpha + \\beta D_{it} + \\varepsilon_{it}
$$

- 规模较大的企业更早引入平台用工，因而受政策影响的时间也更长。
- 规模较小的企业主要依靠短期合同，调整成本比较低，约占样本的 41.7%。
- 国有企业的反应相对迟缓，这和已有研究的发现一致 [@smith, 7]。

| 变量 | 系数 | 标准误 |
| --- | --- | --- |
| 政策 | {{m:did_b|值}} | 0.012 |
| 教育年限 | 0.231 | 0.045 |
| 样本量 | 12,480 | — |

![图 3-1 动态效应](images/trend.png)

> 平台把劳动过程拆成一个个订单，劳动者因此失去了对节奏的控制。

```r
fit <- feols(y ~ d | city + year, data = df)
```

## 3.2 机制讨论

机制检验表明，政策主要通过降低搜寻成本起作用，调节效应在东部地区更加明显，数据处理脚本见 `scripts/clean.R`。
";

fn one(old: &str, new: &str) -> Compared {
    let terms: Vec<String> = TERMS.iter().map(|s| s.to_string()).collect();
    let side = |md| Side { outline: None, references: Some(REFS), chapters: vec![("03.md", md)] };
    compare(&side(old), &side(new), &terms, None)
}

/// 照 `(原来, 现在)` 改 `CHAPTER`，每处都要正好出现一次
fn edited(edits: &[(&str, &str)]) -> String {
    edits.iter().fold(CHAPTER.to_string(), |md, (from, to)| {
        assert_eq!(md.matches(from).count(), 1, "{from}");
        md.replacen(from, to, 1)
    })
}

fn after(edits: &[(&str, &str)]) -> Vec<Finding> {
    one(CHAPTER, &edited(edits)).findings
}

/// 种类、现在的稿子里那一行的开头
fn seen(new: &str, findings: &[Finding]) -> Vec<(&'static str, String)> {
    findings.iter().map(|f| (f.kind, new.lines().nth(f.line.wrapping_sub(1)).unwrap_or_default().chars().take(6).collect())).collect()
}

/// 只有一条，种类、所在的段、消息里的字都对
#[track_caller]
fn only(edits: &[(&str, &str)], kind: &str, start: &str, words: &[&str]) {
    let new = edited(edits);
    let found = one(CHAPTER, &new).findings;
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].kind, kind, "{found:#?}");
    let line = new.lines().nth(found[0].line.wrapping_sub(1)).unwrap_or_default();
    assert!(line.starts_with(start), "第 {} 行是「{line}」：{found:#?}", found[0].line);
    for word in words {
        assert!(found[0].message.contains(word), "「{word}」：{found:#?}");
    }
}

#[track_caller]
fn quiet(old: &str, new: &str) {
    let found = one(old, new);
    assert!(found.findings.is_empty(), "{new}\n{:#?}", found.findings);
}

#[test]
fn untouched_and_reworded_paragraphs_stay_quiet() {
    quiet(CHAPTER, CHAPTER);
    quiet(CHAPTER, &CHAPTER.replace('\n', "\r\n"));
    quiet(CHAPTER, &format!("\u{feff}{CHAPTER}"));
    quiet(&format!("\u{feff}{}", CHAPTER.replace('\n', "\r\n")), CHAPTER);
    // 措辞、句子重组、标点
    quiet(CHAPTER, &edited(&[
        ("本文首先采用双重差分模型估计政策的平均效应，样本覆盖 2011—2020 年 286 个城市 [@wang2020, 15]。结果显示，处理组的就业率平均提高了 {{m:jobs.rate}}，在 1% 的水平上显著。",
            "以 286 个城市 2011—2020 年的数据为样本 [@wang2020, 15]，用双重差分模型估计政策带来的平均影响：处理组就业率高出 {{m:jobs.rate}}，且通过了 1% 水平的检验。"),
        ("系数从 0.053 下降到 0.047，标准误为 0.012，说明遗漏变量并没有主导这一结果", "标准误是 0.012，系数由 0.053 降为 0.047；可见这一结果并不是遗漏变量造成的"),
        ("规模较大的企业更早引入平台用工，因而受政策影响的时间也更长。", "大企业采用平台用工的时间更早，受政策影响也就更久。"),
    ]));
    // 一段里换行的位置变了
    quiet(CHAPTER, &edited(&[("结果显示，处理组", "\n结果显示，\n处理组")]));
    assert!(one("", "").findings.is_empty());
}

#[test]
fn each_protected_item_points_at_its_own_paragraph() {
    only(&[(" [@wang2020, 15]", "")], "lost", "本文首先", &["少了引用 [@wang2020, 15]", "第 5 行"]);
    only(&[("[@wang2020, 15]", "[@wang2020, 16]")], "lost", "本文首先", &["页码", "「15」", "「16」"]);
    only(&[("[@wang2020, 15]", "[@wang2020]")], "lost", "本文首先", &["少了页码「15」"]);
    only(&[("0.047", "0.074")], "lost", "进一步加", &["数字 0.047 成了 0.074"]);
    only(&[("2011—2020", "2011—2021")], "lost", "本文首先", &["2020", "2021"]);
    only(&[("{{m:jobs.rate}}", "一成")], "lost", "本文首先", &["少了占位符 {{m:jobs.rate}}"]);
    only(&[("{{m:jobs.rate}}", "{{m:jobs.part}}")], "lost", "本文首先", &["成了 {{m:jobs.part}}"]);
    only(&[("$\\beta_{-1}$", "$\\beta_{-2}$")], "lost", "为了排除", &["公式", "成了"]);
    only(&[("调节效应在", "这种作用在")], "lost", "机制检验", &["少了术语「调节效应」"]);
    only(&[("`scripts/clean.R`", "附录")], "lost", "机制检验", &["少了代码 `scripts/clean.R`"]);
    only(&[("（p > 0.1）", "（p < 0.1）")], "lost", "为了排除", &["「>」成了「<」"]);
    only(&[("约占样本的 41.7%", "约占样本的 41.7 个百分点")], "lost", "- 规模较小", &["41.7%"]);
    // 多出来的
    only(&[("并没有主导", "并没有在 95% 的情形下主导")], "extra", "进一步加", &["多了数字 95%"]);
    only(&[("更加明显", "更加明显（{{m:jobs.part}}）")], "extra", "机制检验", &["多了占位符"]);
    only(&[("更加明显", "更加明显 [@nobody]")], "extra", "机制检验", &["[@nobody]", "参考文献.md 里还没有"]);
    only(&[("更加明显", "更加明显 [@wang2020]")], "cite_added", "机制检验", &["[@wang2020]", "终稿"]);
    // 少的、多的合成一条
    only(&[("0.053", "0.058"), ("[@li_2019; @smith]", "[@smith]"), ("主导", "在 3 个方面主导")], "lost", "进一步加", &["0.053", "[@li_2019]", "0.058、3"]);
}

#[test]
fn citations_compare_by_key_and_page() {
    quiet(CHAPTER, &edited(&[("[@li_2019; @smith]", "[@smith][@li_2019]")]));
    quiet("甲乙丙丁 [@a][@b, 3-5]。", "甲乙丙丁 [@b, 3–5; @a]。");
    // 同一个键引了两次，少一次也算
    let found = one("前半句 [@smith]，后半句 [@smith]。", "前半句，后半句 [@smith]。").findings;
    assert_eq!((found.len(), found[0].kind), (1, "lost"));
    // 断在两行的不再是引用；转义的本来就不是
    assert_eq!(one("甲乙 [@a; @b]。", "甲乙 [@a;\n@b]。").findings[0].kind, "lost");
    quiet("写法是 \\[@key]，这样写。", "这样写：\\[@key]。");
    // 引用键、页码里的数字不当手写数字
    let found = one("甲乙 [@wang2020, 15]。", "甲乙。").findings;
    assert!(!found[0].message.contains("数字"), "{found:?}");
}

#[test]
fn numbers_compare_by_value() {
    for (old, new) in [
        ("样本共 12480 个，占 5.3%。", "样本共 12,480 个，占 ５．３％。"),
        ("样本共 １２，４８０ 个。", "样本共 12480 个。"),
        ("样本共 12 480 个。", "样本共 12,480 个。"),
        ("收入 3.5 万元。", "收入 35000 元。"),
        ("总额 12.86 亿元。", "总额 12.86亿元。"),
        ("下降百分之 5.3。", "下降 5.3%。"),
        ("系数为 1.2e-5。", "系数为 1.2×10^-5。"),
        ("系数为 -0.12。", "系数为−0.12。"),
        ("系数为 -0.12。", "系数是 –0.12。"),
        ("提高 3%-5%。", "提高 3-5%。"),
        ("有 3 个原因、2 类主体。", "有三个原因、两类主体。"),
        ("有 1 个原因。", "有一个原因。"),
        ("p 值小于等于 0.05。", "p <= 0.05。"),
        ("第三章用了十二个指标。", "第 3 章用了 12 个指标。"),
        ("在 2024 年 5 月。", "在 2024-05 月。"),
        ("如 Fig. 3 所示。", "如 Fig.3 所示。"),
        ("p 值小于 0.05。", "p < 0.05。"),
        ("超过 5% 的企业。", "5% 以上的企业。"),
    ] {
        quiet(old, new);
    }
    for (old, new) in [
        ("系数为 -0.12。", "系数为 0.12。"),
        ("均值为 5.30。", "均值为 5.3。"),
        ("增长 5.3%。", "增长 5.3。"),
        ("增长 5.3%。", "增长 5.3 个百分点。"),
        ("收入 3.5 万元。", "收入 3.5 亿元。"),
        ("收入 12,480 元。", "收入 12,408 元。"),
        ("误差 10⁻⁵ 以内。", "误差 10⁻⁶ 以内。"),
        ("有 3 个原因。", "有四个原因。"),
        ("滞后 1 期以后，结果不变。", "滞后以后，结果进一步得到支持。"),
        ("见 3.2.1 节。", "见 3.2.2 节。"),
        ("p = 0.05。", "p < 0.05。"),
    ] {
        let found = one(old, new).findings;
        assert!(found.len() == 1 && found[0].kind == "lost", "{old} → {new}：{found:#?}");
    }
    // `$…$` 里的数字只算公式变了，不再报一遍数字
    let found = one("取 $a = 0.05$ 时成立。", "取 $a = 0.06$ 时成立。").findings;
    assert_eq!(found.len(), 1);
    assert!(!found[0].message.contains("数字"), "{found:?}");
    quiet("取 $a  = 5$ 时成立。", "成立的条件是 $a = 5$。");
}

#[test]
fn terms_count_once_and_long_ones_win() {
    // 说了两次的只剩一次、短词裹在长词里、大小写和空格
    quiet("双重差分好用，双重差分也简单。", "双重差分好用，也简单。");
    quiet("用双重差分估计。", "用双重差分模型估计。");
    quiet("ＡＩ 岗位和 AI 工具。", "ai工具与岗位。");
    quiet("平台用工很多。", "平台\n用工不少。");
    // 长词丢了，短词还在：点长词
    let found = one("用双重差分模型估计。", "用双重差分估计。").findings;
    assert!(found.len() == 1 && found[0].message.contains("「双重差分模型」"), "{found:?}");
    // 西文认整词
    assert_eq!(one("用 AI 写作。", "用 AIGC 写作。").findings.len(), 1);
    quiet("Said again.", "Told again.");
}

#[test]
fn paragraphs_must_pair_up() {
    let second = "进一步加入控制变量以后，系数从 0.053 下降到 0.047，标准误为 0.012，说明遗漏变量并没有主导这一结果 [@li_2019; @smith]。\n\n";
    only(&[(second, "")], "paragraph", "本文首先", &["少了一段", "第 7 行", "进一步加入控制变量"]);
    only(&[("## 3.2 机制讨论", "以上结果为后面的讨论打下了基础，也提示我们留意不同地区之间的差别。\n\n## 3.2 机制讨论")], "paragraph", "以上结果", &["多了一段"]);
    // 两段并一段、一段拆两段
    only(&[("在 1% 的水平上显著。\n\n进一步", "在 1% 的水平上显著。进一步")], "paragraph", "本文首先", &["2 段并成", "「进一步加入"]);
    only(&[("[@wang2020, 15]。结果", "[@wang2020, 15]。\n\n结果")], "paragraph", "本文首先", &["拆成了 2 段"]);
    // 三条列表并成一条
    only(&[("时间也更长。\n- 规模", "时间也更长。规模"), ("41.7%。\n- 国有", "41.7%。国有")], "paragraph", "- 规模较大", &["3 段并成"]);
    // 列表的一条写成了段落、引用块写成了自己的话
    only(&[("> 平台把", "平台把")], "paragraph", "平台把", &["引用块", "普通段落"]);
    // 对调
    let first = CHAPTER.lines().nth(4).unwrap();
    only(&[(&format!("{first}\n\n{second}"), &format!("{second}{first}\n\n"))], "paragraph", "", &["位置变了"]);
    // 换成了完全不相干的一段
    let found = after(&[("机制检验表明，政策主要通过降低搜寻成本起作用，调节效应在东部地区更加明显，数据处理脚本见 `scripts/clean.R`。",
        "未来可以沿着这个方向收集更多访谈材料，从劳动者自身的角度理解平台规则怎样改变他们的生活。")]);
    assert!(found.len() == 1 && found[0].kind == "lost" && found[0].message.contains("调节效应"), "{found:#?}");
    // 开头少一段
    let found = one("甲段说明研究的背景。\n\n乙段说明数据的来源。", "乙段说明数据的来源。").findings;
    assert!(found.len() == 1 && found[0].line == 0 && found[0].message.starts_with("开头少了一段"), "{found:?}");
}

#[test]
fn a_missing_paragraph_does_not_disturb_the_rest() {
    // 每段都改过，中间少一段、别处改错一个数、并了两段：三处各报各的
    let new = edited(&[
        ("本文首先采用双重差分模型估计政策的平均效应，", "这里先用双重差分模型估计政策平均带来多大影响，"),
        ("为了排除事前趋势的干扰，本文估计了政策实施前后各 3 期的动态效应，$\\beta_{-1}$ 及以前的系数均不显著（p > 0.1），平行趋势假设得到支持。\n\n", ""),
        ("短期合同，调整成本比较低，约占样本的 41.7%", "短期合同，调整起来不贵，约占样本的 47.1%"),
        ("机制检验表明，政策主要通过降低搜寻成本起作用", "从机制看，政策起作用主要靠降低搜寻成本"),
    ]);
    let found = one(CHAPTER, &new).findings;
    assert_eq!(seen(&new, &found), [("paragraph", "进一步加入控".into()), ("lost", "- 规模较小".into())], "{found:#?}");
}

#[test]
fn frozen_blocks() {
    only(&[("## 3.2 机制讨论", "### 3.2 机制讨论")], "frozen", "### 3.2", &["2 级变成了 3 级"]);
    only(&[("## 3.2 机制讨论", "## 3.2 机制分析")], "frozen", "## 3.2", &["终稿是「3.2 机制讨论」"]);
    only(&[("city + year", "city")], "frozen", "```r", &["代码块"]);
    only(&[("```r", "```python")], "frozen", "```python", &["代码块"]);
    only(&[("\\alpha + \\beta", "\\alpha - \\beta")], "frozen", "$$", &["独立公式"]);
    only(&[("images/trend.png", "images/other.png")], "frozen", "![图 3-1", &["图的地址"]);
    only(&[("图 3-1 动态效应", "图 3-2 动态效应")], "lost", "![图 3-2", &["图题"]);
    quiet(CHAPTER, &edited(&[("图 3-1 动态效应", "图 3-1 政策的动态影响")]));
    // 独立公式前后空不空行一样
    quiet("模型如下：\n$$\ny = x\n$$\n其中 $x$ 是自变量。", "模型写成：\n\n$$y = x$$\n\n自变量是 $x$。");
    assert_eq!(one("<div>甲</div>\n", "<div>乙</div>\n").findings[0].kind, "frozen");
}

#[test]
fn tables_guard_every_cell() {
    quiet(CHAPTER, &edited(&[("| 教育年限 |", "| 受教育的年数 |"), ("| 变量 | 系数 | 标准误 |", "| 指标 | 估计系数 | 标准误差 |")]));
    only(&[("0.231", "0.213")], "lost", "| 教育年限", &["第 3 行第 2 列", "0.231", "0.213"]);
    only(&[("{{m:did_b|值}}", "{{m:did_b}}")], "lost", "| 政策", &["第 2 行第 2 列", "{{m:did_b|值}}"]);
    quiet(CHAPTER, &edited(&[("{{m:did_b|值}}", "{{m:did_b\\|值}}")]));
    only(&[("| 教育年限 | 0.231 | 0.045 |\n", "")], "frozen", "| 变量", &["4 行 3 列变成了 3 行 3 列"]);
    // 两格的数对调
    let found = after(&[("0.231 | 0.045", "0.045 | 0.231")]);
    assert!(found.len() == 1 && found[0].message.contains("第 3 行第 3 列"), "{found:?}");
}

#[test]
fn quotes_only_remind() {
    let out = one(CHAPTER, &edited(&[("劳动者因此失去了对节奏的控制", "劳动者没法再决定自己的节奏")]));
    assert!(out.findings.is_empty(), "{:?}", out.findings);
    assert!(out.notices.len() == 1 && out.notices[0].contains("引用块"), "{:?}", out.notices);
}

fn refs(new: Option<&str>) -> Vec<Finding> {
    let side = |references| Side { outline: None, references, chapters: Vec::new() };
    compare(&side(Some(REFS)), &side(new), &[], None).findings
}

#[test]
fn references_only_grow() {
    assert!(refs(Some(&format!("{REFS}\n[@new] 新来的. 某书[M]. 2021.\n"))).is_empty());
    assert!(refs(Some(&format!("\u{feff}{}", REFS.replace('\n', "\r\n")))).is_empty());
    let found = refs(Some(&REFS.replace("12-28", "12-29")));
    assert_eq!((found.len(), found[0].kind, found[0].line), (1, "frozen", 3));
    let found = refs(Some(&REFS.replace("[@li_2019] 李二. 平台用工[M]. 北京: 某某出版社, 2019.\n\n", "")));
    assert!(found.len() == 1 && found[0].kind == "frozen" && found[0].message.contains("li_2019"), "{found:?}");
    assert_eq!(refs(None).len(), 1);
}

#[test]
fn outline_head_and_chapter_order() {
    let old = "---\ntitle: 就业\n数据: Projects/a/metrics.json\n术语: [双重差分, 平台用工]\n---\n- [一](01.md)\n- [二](02.md)\n";
    let run = |outline: &str, chapters: Vec<(&str, &str)>| {
        let base = Side { outline: Some(old), references: None, chapters: vec![("01.md", "甲段的内容。"), ("02.md", "乙段的内容。")] };
        compare(&base, &Side { outline: Some(outline), references: None, chapters }, &[], None).findings
    };
    let both = || vec![("01.md", "甲段的内容。"), ("02.md", "乙段的内容。")];
    assert!(run(old, both()).is_empty());
    assert!(run(&old.replace("[双重差分, 平台用工]", "平台用工、双重差分").replace("title: 就业", "title: \"就业\""), both()).is_empty());
    let found = run(&old.replace("a/metrics", "b/metrics"), both());
    assert_eq!((found.len(), found[0].kind, found[0].line), (1, "frozen", 3));
    let found = run(&old.replace(", 平台用工", ""), both());
    assert!(found.len() == 1 && found[0].line == 4 && found[0].message.contains("少了「平台用工」"), "{found:?}");
    let found = run(old, vec![("02.md", "乙段的内容。"), ("01.md", "甲段的内容。")]);
    assert!(found.len() == 1 && found[0].kind == "paragraph" && found[0].message.contains("先后"), "{found:?}");
    let found = run(old, vec![("01.md", "甲段的内容。"), ("03.md", "丙段。")]);
    assert_eq!(found.iter().map(|f| (f.kind, f.file.as_str())).collect::<Vec<_>>(), [("paragraph", "02.md"), ("paragraph", "03.md")]);
}

/// 二十段合成的论文腔，和逐段认真改写过的样子：句子重排、换说法、拆长句，保护项都在
const REWRITES: [(&str, &str); 20] = [
    ("近年来，随着数字技术的快速发展，平台经济已经成为推动我国就业增长的重要力量。根据国家信息中心的统计，2022 年共享经济市场交易规模约为 38,320 亿元，同比增长约 3.9% [@sic2023]。在此背景下，如何准确评估平台经济对劳动力市场的影响，具有重要的理论意义和现实意义。",
     "数字技术发展很快，平台经济这几年带动了不少就业。国家信息中心统计，共享经济市场 2022 年的交易规模约 3.832 万亿元，比上年增长约 3.9% [@sic2023]。平台经济究竟怎样影响劳动力市场，在理论和现实两方面都值得仔细估计。"),
    ("已有研究主要从就业规模和就业质量两个方面展开讨论。一方面，部分学者认为平台经济通过降低信息不对称创造了大量就业机会 [@zhang2019; @liu2020, 45]；另一方面，也有学者指出平台用工具有不稳定性，可能会降低劳动者的社会保障水平 [@chen2021]。",
     "学界讨论平台经济，大致围绕就业规模与就业质量。持乐观看法的研究强调，信息不对称减轻后就业机会明显增多 [@zhang2019][@liu2020, 45]。也有人提醒，平台用工并不稳定，劳动者得到的社会保障或许会变差 [@chen2021]。"),
    ("需要指出的是，上述研究大多基于截面数据，难以有效识别平台经济与就业之间的因果关系。同时，由于平台企业的进入并非随机，遗漏变量和反向因果问题可能会导致估计结果产生偏误。",
     "不过，这些研究用的多是截面数据，平台经济和就业谁因谁果，不容易识别出来。平台企业进入哪座城市也不是随机的，若有遗漏变量，或者因果方向相反，估计就会有偏。"),
    ("本文的边际贡献主要体现在以下三个方面。第一，本文利用网约车平台分批进入城市这一准自然实验，构造多期双重差分模型，较好地缓解了内生性问题。",
     "与已有文献相比，本文有 3 点推进。先看识别：网约车平台是分批进入各城市的，可以看成一次准自然实验，据此建立多期双重差分模型，能在较大程度上缓解内生性。"),
    ("第二，本文将城市统计年鉴与企业工商注册信息相匹配，构建了 2010—2019 年 283 个地级市的面板数据，为考察异质性影响提供了数据基础。",
     "再看数据：城市统计年鉴和企业工商注册信息匹配以后，得到 283 个地级市 2010—2019 年的面板，可以用来考察不同城市受到的影响有何差别。"),
    ("本文的被解释变量为城镇登记失业率，核心解释变量为平台进入的虚拟变量 $D_{it}$。若城市 $i$ 在第 $t$ 年及以后已有平台进入，则取值为 1，否则为 0。",
     "因变量取城镇登记失业率。核心自变量 $D_{it}$ 是虚拟变量：城市 $i$ 从第 $t$ 年起有平台进入，记为 1，其余情形记为 0。"),
    ("控制变量包括人均地区生产总值、第三产业占比、人口密度以及财政支出规模。为了缓解异方差的影响，本文对人均地区生产总值和人口密度进行了对数化处理。",
     "模型控制了人均地区生产总值、第三产业占比、人口密度和财政支出规模，其中人口密度与人均地区生产总值取对数，以减轻异方差。"),
    ("表 4.1 报告了基准回归的结果。第（1）列仅控制城市和年份固定效应，平台进入的估计系数为 -0.214，在 1% 的水平上显著；第（2）列加入控制变量以后，系数为 -0.187，仍然在 1% 的水平上显著。",
     "基准回归的结果见表 4.1。只放入城市和年份固定效应时（第（1）列），平台进入的系数是 -0.214，显著性水平为 1%；再加上控制变量（第（2）列），系数变为 -0.187，显著性水平还是 1%。"),
    ("从经济意义上来看，平台进入使得城镇登记失业率平均下降了 {{m:effect.rate}}，相当于样本均值的 {{m:effect.share}}。这一结果表明，平台经济的发展在一定程度上改善了城市的就业状况。",
     "换算成实际大小，平台进入以后城镇登记失业率平均降低 {{m:effect.rate}}，约为样本均值的 {{m:effect.share}}。可见城市的就业状况因为平台经济有所好转。"),
    ("双重差分模型的有效性依赖于平行趋势假设。图 4.2 展示了事件研究的结果，可以看出，在平台进入之前的 4 年中，各期系数均不显著异于零，说明处理组和对照组在政策之前不存在系统性差异。",
     "双重差分模型要成立，先得满足平行趋势。事件研究的结果画在图 4.2 里：平台进入前 4 年，每一期的系数和零都没有显著差别，处理组与对照组事前的走势基本一致。"),
    ("为了进一步验证基准结果的可靠性，本文进行了安慰剂检验。具体而言，随机抽取 120 个城市作为虚拟的处理组，并重复进行 500 次回归。结果显示，虚拟系数集中分布在零附近，且绝大多数 p 值大于 0.1。",
     "安慰剂检验用来看基准结果是否可靠。做法是随机抽 120 个城市假定为处理组，回归重复 500 次。得到的系数大多落在零附近，p 值绝大多数高于 0.1。"),
    ("考虑到多期双重差分可能存在的异质性处理效应问题，本文采用 Callaway 和 Sant'Anna 提出的估计方法重新进行估计 [@callaway2021, 203]，所得到的平均处理效应为 -0.176，与基准结果基本保持一致。",
     "处理效应若因城市和时间而异，多期双重差分会有偏差。换用 Callaway 与 Sant'Anna 的估计量 [@callaway2021, 203]，平均处理效应是 -0.176，和基准结果相差不大。"),
    ("异质性分析的结果表明，平台经济的就业效应在东部地区更为明显，而在中西部地区则相对较弱。造成这一现象的原因可能在于，东部地区的数字基础设施更加完善，居民对平台服务的需求也更加旺盛。",
     "分地区看，平台经济的就业效应在东部最强，中西部弱一些。东部的数字基础设施比较齐全，居民也更常使用平台服务，这或许就是差别的来源。"),
    ("从城市规模的角度来看，常住人口超过 500 万的城市中，平台进入的系数为 -0.241；而在常住人口不足 100 万的城市中，该系数仅为 -0.083，且不显著。",
     "再按城市规模分组：在常住人口 500 万以上的城市，平台进入的系数是 -0.241；在 100 万以下的城市，系数只有 -0.083，也不显著。"),
    ("机制检验的结果显示，平台进入显著提高了个体工商户的注册数量，同时降低了劳动者的平均求职时间。这意味着，降低搜寻成本和促进创业是平台经济影响就业的两条重要渠道。",
     "平台进入以后，新注册的个体工商户明显增多，劳动者找工作平均花的时间也短了。由此看，平台经济影响就业有两条渠道，一条是搜寻成本下降，一条是创业更活跃。"),
    ("然而，就业数量的增加并不必然意味着就业质量的提升。本文利用劳动力动态调查数据进行的补充分析发现，平台从业者每周平均工作 52.3 小时，高于传统行业从业者的 45.8 小时。",
     "就业多了，质量未必跟着变好。补充分析用的是劳动力动态调查数据：平台从业者平均每周工作 52.3 小时，传统行业从业者是 45.8 小时。"),
    ("此外，平台从业者参加城镇职工基本养老保险的比例仅为 21.4%，远低于全体就业人员的平均水平。因此，如何在促进就业的同时保障劳动者权益，是政策制定者需要重点关注的问题。",
     "参加城镇职工基本养老保险的平台从业者只占 21.4%，和全体就业人员的平均水平差距很大。政策既要稳住就业，也要把劳动者权益放在心上。"),
    ("基于上述研究结论，本文提出以下政策建议。首先，应当进一步完善中西部地区的数字基础设施建设，缩小地区之间的数字鸿沟，使更多的劳动者能够从平台经济的发展中受益。",
     "由这些结论可以引出几条政策建议。中西部的数字基础设施还要继续补，地区间的数字鸿沟缩小了，平台经济的好处才能惠及更多劳动者。"),
    ("其次，应当加快建立适应平台用工特点的社会保障制度，探索按单缴费、分段计算等灵活的参保方式，逐步将平台从业者纳入职业伤害保障的覆盖范围。",
     "社会保障制度也要跟上平台用工的特点，例如按单缴费、分段计算，让参保方式灵活起来，并逐步给平台从业者提供职业伤害保障。"),
    ("本文仍然存在一定的局限性。受到数据可得性的限制，本文未能对不同类型的平台进行区分，未来的研究可以结合平台企业的微观数据，对这一问题进行更加深入的探讨。",
     "本文也有不足。数据有限，各类平台没有分开讨论；以后若能拿到平台企业的微观数据，可以再往深处做。"),
];

const REWRITE_TERMS: [&str; 6] = ["双重差分", "双重差分模型", "多期双重差分", "平台经济", "平台用工", "平行趋势"];

fn rewrite(old: &[&str], new: &[&str]) -> Vec<Finding> {
    let refs: String = ["sic2023", "zhang2019", "liu2020", "chen2021", "callaway2021"].iter().map(|key| format!("[@{key}] 某某. 某文[J]. 某刊, 2020.\n\n")).collect();
    let terms: Vec<String> = REWRITE_TERMS.iter().map(|s| s.to_string()).collect();
    let (old, new) = (old.join("\n\n"), new.join("\n\n"));
    let side = |md| Side { outline: None, references: Some(&refs), chapters: vec![("04.md", md)] };
    compare(&side(&old), &side(&new), &terms, None).findings
}

#[test]
fn a_careful_rewrite_stays_quiet() {
    let (old, new): (Vec<&str>, Vec<&str>) = REWRITES.into_iter().unzip();
    let found = rewrite(&old, &new);
    assert!(found.is_empty(), "{found:#?}");
    // 稿子很短时，词的分量分不太开
    for size in 1..5 {
        for (old, new) in old.windows(size).zip(new.windows(size)) {
            let found = rewrite(old, new);
            assert!(found.is_empty(), "{found:#?}");
            if size > 2 {
                let found = rewrite(old, &[&new[..1], &new[2..]].concat());
                assert!(found.len() == 1 && found[0].kind == "paragraph" && found[0].message.contains("第 3 行"), "{found:#?}");
            }
        }
    }
}

#[test]
fn structure_changes_are_located_in_a_full_rewrite() {
    let (old, new): (Vec<&str>, Vec<&str>) = REWRITES.into_iter().unzip();
    let line = |at: usize| at * 2 + 1;
    for at in 0..new.len() {
        // 少一段
        let mut less = new.clone();
        less.remove(at);
        let found = rewrite(&old, &less);
        assert!(found.len() == 1 && found[0].kind == "paragraph" && found[0].message.contains(&format!("第 {} 行", line(at))), "少第 {at} 段：{found:#?}");
        // 换掉一个数的一位
        if let Some(n) = new[at].find("0.").or(new[at].find("2.")) {
            let digit = if new[at].as_bytes()[n + 2] == b'7' { "8" } else { "7" };
            let wrong = format!("{}{digit}{}", &new[at][..n + 2], &new[at][n + 3..]);
            let mut typo = new.clone();
            typo[at] = &wrong;
            let found = rewrite(&old, &typo);
            assert!(found.len() == 1 && found[0].kind == "lost" && found[0].line == line(at), "改第 {at} 段的数：{found:#?}");
        }
        // 从句号拆开
        let cut = new[at].find('。').unwrap() + '。'.len_utf8();
        if cut < new[at].len() {
            let (a, b) = new[at].split_at(cut);
            let mut split = new.clone();
            split.splice(at..=at, [a, b]);
            let found = rewrite(&old, &split);
            // 拆出来的那句改得一个字都对不上时，只说得出多了一段
            assert!(found.len() == 1 && found[0].message.contains("拆") && [line(at), line(at + 1)].contains(&found[0].line), "拆第 {at} 段：{found:#?}");
        }
        if at + 1 < new.len() {
            let whole = format!("{}{}", new[at], new[at + 1]);
            let mut merged = new.clone();
            merged.splice(at..at + 2, [whole.as_str()]);
            let found = rewrite(&old, &merged);
            assert!(found.len() == 1 && found[0].kind == "paragraph" && found[0].line == line(at), "并第 {at} 段：{found:#?}");
            let mut swapped = new.clone();
            swapped.swap(at, at + 1);
            let found = rewrite(&old, &swapped);
            assert!(found.len() == 1 && found[0].message.contains("位置变了") && [line(at), line(at + 1)].contains(&found[0].line), "调换第 {at} 段：{found:#?}");
        }
    }
}

/// 五万字、一章、每段都改过
#[test]
fn a_long_chapter_stays_quick() {
    let many = |side: fn(&(&'static str, &'static str)) -> &'static str| -> String {
        (0..600).map(|i| format!("{}编号 {i}。", side(&REWRITES[i % 20]))).collect::<Vec<_>>().join("\n\n")
    };
    let (old, new) = (many(|pair| pair.0), many(|pair| pair.1));
    assert!(new.chars().count() >= 50_000, "{}", new.chars().count());
    let start = std::time::Instant::now();
    let found = one(&old, &new).findings;
    let took = start.elapsed();
    assert!(found.iter().all(|f| f.kind != "paragraph"), "{found:#?}");
    assert!(took.as_secs() < 10, "{took:?}");
}

/// 三份都不一样、一段没标：多比两遍也不慢，每段正好说一次
#[test]
fn a_long_chapter_against_what_was_sent_stays_quick() {
    let many = |side: fn(&(&'static str, &'static str)) -> &'static str, tail: &str| -> String {
        (0..600).map(|i| format!("{}编号 {i}{tail}。", side(&REWRITES[i % 20]))).collect::<Vec<_>>().join("\n\n")
    };
    let (old, sent, new) = (many(|pair| pair.0, ""), many(|pair| pair.1, ""), many(|pair| pair.1, "，后来又改过"));
    let side = |md| Side { outline: None, references: Some(REFS), chapters: vec![("03.md", md)] };
    let sent = Sent { chapters: vec![("03.md".into(), sent.clone())], ordered: true, marks: Some(Default::default()), owner: Default::default() };
    let start = std::time::Instant::now();
    let found = compare(&side(&old), &side(&new), &[], Some(&sent)).findings;
    let took = start.elapsed();
    let lines: Vec<_> = found.iter().filter(|f| f.kind == "unmarked").map(|f| f.line).collect();
    assert_eq!(lines, (0..600).map(|i| i * 2 + 1).collect::<Vec<_>>());
    assert!(took.as_secs() < 20, "{took:?}");
}

/// 随便剪、随便拼都不崩；自己和自己比永远没有问题
#[test]
fn scrambled_drafts_are_survived() {
    let mut pieces: Vec<&str> = CHAPTER.split_inclusive(['。', '|', '\n', '$', '[', '{', '`']).collect();
    pieces.extend(["\u{feff}é", "1e999", "10⁻⁵", "±", "–", "-.5", "１．５％", "百分之", "1,234,", "万", "\\{{m:a}}", "[^1]", "<b>", "https://a.b/c.", "三成", "分之", "翻", "一点", "倍", "5 kg", "3-", "、", "¥", "> ", "1. ", "&amp;"]);
    let mut seed = 7usize;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    for _ in 0..150 {
        let mut draft = || -> String { (0..40).map(|_| pieces[next(pieces.len())]).collect() };
        let (a, b) = (draft(), draft());
        let same = one(&a, &a.replace('\n', "\r\n"));
        assert!(same.findings.is_empty(), "{a}\n{:#?}", same.findings);
        let lines = b.lines().count();
        assert!(one(&a, &b).findings.iter().all(|f| f.line <= lines + 1 && !f.message.is_empty()));
        // 送检版原样没动：不管和终稿差多少，都没有没标出的改动；改了的话行号照样在稿子里
        let sent = Sent { chapters: vec![("03.md".into(), a.clone())], ordered: true, marks: Some(Default::default()), owner: Default::default() };
        let since = |old: &str, new: &str| {
            let side = |md| Side { outline: None, references: Some(REFS), chapters: vec![("03.md", md)] };
            compare(&side(old), &side(new), &[], Some(&sent)).findings
        };
        let same = since(&b, &a.replace('\n', "\r\n"));
        assert!(same.iter().all(|f| f.kind != "unmarked"), "{a}\n{same:#?}");
        assert!(since(&a, &b).iter().all(|f| f.line <= lines + 1));
    }
}

#[test]
fn units_follow_their_numbers() {
    for (old, new) in [
        ("重 5 kg。", "重５千克。"), ("重 5 kg。", "重 5公斤。"), ("长 3 km。", "有 3 公里长。"), ("耗时 2 h。", "用了 2 个小时。"),
        ("每人 3 元、5 元不等。", "每人 3、5 元不等。"), ("要 3 元至 5 元。", "要 3-5 元。"), ("共 3.5 万元。", "共 35000 元。"), ("¥300 一件。", "一件 300 元。"),
        ("等了 3 个月。", "等了三个月。"), ("用了 10 年。", "用了十年。"), ("从 2.1 升至 3.5。", "由 2.1 增加到 3.5。"),
        ("访谈 30 名工人。", "访谈 30 个工人。"), ("访谈 30 名工人。", "访谈了 30 位工人。"), ("在 2020 年。", "（2020）。"), ("2010 年到 2019 年。", "2010—2019 年。"),
        ("The 12-month panel.", "A panel of 12 months."), ("占百分之 5。", "占 5%。"), ("做 5 元线性回归。", "线性回归有 5 个变量。"),
    ] {
        quiet(old, new);
    }
    for (old, new, words) in [
        ("重 5 kg。", "重 5 g。", "数字 5 的单位从「kg」成了「g」"),
        ("每件 3 元。", "每件 3 美元。", "从「元」成了「美元」"),
        ("持续 12 个月。", "持续 12 年。", "从「个月」成了「年」"),
        ("持续 12 个月。", "持续十二年。", "少了数字 12"),
        ("每件 3 元。", "每件的价钱（元）是 3。", "单位「元」没了"),
        ("收入 3.5 万元。", "收入 3.5 万美元。", "3.5 万 的单位"),
        ("接待 500 人次。", "接待 500 人。", "从「人次」成了「人」"),
        ("甲 3 元，乙 3 天。", "甲 3 元，乙 3 周。", "从「天」成了「周」"),
        ("要 3-5 元。", "要 3-5 美元。", "美元"),
        ("涨到 2 倍。", "涨到 2。", "单位「倍」没了"),
    ] {
        let found = one(old, new).findings;
        assert!(found.len() == 1 && found[0].kind == "lost" && found[0].message.contains(words), "{old} → {new}：{found:#?}");
    }
    // 少写一次的只说少了数字
    let found = one("甲 3 元，乙 3 元。", "甲 3 元。").findings;
    assert!(found.len() == 1 && !found[0].message.contains("单位"), "{found:#?}");
}

#[test]
fn spoken_shares_compare_by_value() {
    for (old, new) in [
        ("约三成受访者。", "约 30% 的受访者。"), ("约三成受访者。", "约 3 成受访者。"), ("占三成五。", "占 35%。"), ("占三成五。", "占三成半。"),
        ("占三分之一。", "占 1/3。"), ("超过一半。", "超过半数。"), ("超过一半。", "过半。"), ("占一半。", "占 50%。"), ("占五成。", "占二分之一。"),
        ("是原来的两倍。", "是原来的 2 倍。"), ("产量翻一番。", "产量翻了一番。"), ("产量翻一番。", "产量增长一倍。"), ("产量翻了一番。", "产量是原来的两倍。"),
        ("产量翻两番。", "产量翻 2 番。"), ("产量增长 100%。", "产量翻番。"), ("占百分之五。", "占 5%。"), ("占百分之二十五点三。", "占 25.3%。"),
        ("占三至五成。", "占 30%—50%。"), ("降了 1.5 倍。", "降了一点五倍。"),
        // 不是比例的，和普通汉字数词
        ("格式统一成表格，做法一成不变。", "格式都换成表格，做法没有变。"), ("其一成本高，第三成功率低。", "成本高，成功率也低。"),
        ("有一个原因，第三类主体。", "原因只有一条，主体属于第二类。"), ("三成一线城市。", "一线城市有三成。"), ("百倍努力。", "加倍努力。"),
    ] {
        quiet(old, new);
    }
    for (old, new, words) in [
        ("约三成受访者。", "约四成受访者。", "比例「三成」成了「四成」"),
        ("约三成受访者。", "约 40% 的受访者。", "少了比例「三成」；多了数字 40%"),
        ("占三成五。", "占三成。", "「三成五」"), ("占三分之一。", "占四分之一。", "「四分之一」"), ("占三分之一。", "占三分之二。", "「三分之二」"),
        ("占一半。", "占一部分。", "少了比例「一半」"), ("是原来的两倍。", "是原来的三倍。", "「三倍」"), ("增长一倍。", "增长两倍。", "「两倍」"),
        ("产量翻一番。", "产量翻两番。", "「翻两番」"), ("占 30%。", "占四成。", "少了数字 30%；多了比例「四成」"),
        ("占三四成。", "占五六成。", "「三四成」"), ("占百分之五。", "占百分之六。", "「百分之六」"), ("占三至五成。", "占二至五成。", "「二成」"),
        ("占 5.30%。", "占 5.3%。", "5.30%"),
    ] {
        let found = one(old, new).findings;
        assert!(found.len() == 1 && found[0].kind == "lost" && found[0].message.contains(words), "{old} → {new}：{found:#?}");
    }
}

/// 报了几条、都是哪种、第一条里有没有这几个字
#[track_caller]
fn told(old: &str, new: &str, kinds: &[&str], words: &str) {
    let found = one(old, new).findings;
    assert_eq!(found.iter().map(|f| f.kind).collect::<Vec<_>>(), kinds, "{old} → {new}：{found:#?}");
    assert!(found.iter().any(|f| f.message.contains(words)), "「{words}」 {old} → {new}：{found:#?}");
}

#[test]
fn spoken_numbers_are_read_whole() {
    told("共 3 个样本。", "共三十个样本。", &["lost"], "少了数字 3");
    told("共 3 个样本。", "共十三个样本。", &["lost"], "少了数字 3");
    told("共 30 个样本。", "共三十多个样本。", &["lost"], "少了数字 30");
    told("共 100 个样本。", "共数百个样本。", &["lost"], "少了数字 100");
    told("共 3 个样本，三个地区。", "共有样本，三类地区。", &["lost"], "少了数字 3");
    told("持续 3 年。", "持续三个月。", &["lost"], "少了数字 3");
    quiet("共 30 多个样本。", "样本有三十多个。");
    quiet("共 1200 个样本。", "共一千二百个样本。");
    quiet("一方面，取 1 组样本。", "取一组样本。");
    quiet("二〇二〇年起推行。", "自 2020 年推行。");
    quiet("2019—2020 年的数据。", "二〇一九年至二零二〇年的数据。");
    quiet("2019—2020 年的数据。", "二〇一九—二〇二〇年的数据。");
    told("2020 年起推行。", "二〇二一年起推行。", &["lost"], "2020");
}

/// 短段整个换成了别的，只提醒看一眼；改写过、还有相同字的不说
#[test]
fn a_short_paragraph_replaced_whole_is_mentioned() {
    let out = one("访谈对象来自三所乡村小学。", "模型估计采用稳健标准误差。");
    assert!(out.findings.is_empty() && out.notices.len() == 1 && out.notices[0].contains("几乎没有一样的字"), "{:?}", out.notices);
    assert!(one("访谈对象来自乡村的小学。", "受访者都在乡村小学任教。").notices.is_empty());
}

#[test]
fn split_digits_join_only_when_they_touch() {
    told("共 1200 人。", "共 1 组，200 人。", &["lost"], "1200");
    told("共 12345 人。", "共 12 人和 345 人。", &["lost"], "12345");
    told("共 12345 人。", "共 12、345 人。", &["lost"], "12345");
    quiet("共 1234567 人。", "共 1 234 567 人。");
    quiet("共 12，345 人。", "共 12345 人。");
}

#[test]
fn signs_beside_range_marks() {
    told("区间为 -5--3。", "区间为 -5-3。", &["lost"], "-3");
    told("区间为 -5%–-3%。", "区间为 -5%–3%。", &["lost"], "-3%");
    told("系数依次是 0.3 -0.5。", "系数依次是 0.3 0.5。", &["lost"], "-0.5");
    quiet("区间为 -5--3。", "区间为 −5~−3。");
    quiet("提高 3-5%。", "提高 3 -5%。");
    quiet("提高 3 -5%。", "提高 3 至 5%。");
    quiet("见第 3--5 页。", "见第 3-5 页。");
}

#[test]
fn footnotes_pair_by_label() {
    told("甲[^a]，乙[^b]。\n\n[^a]: 10 人\n\n[^b]: 20 人", "甲[^a]，乙[^b]。\n\n[^b]: 10 人\n\n[^a]: 20 人", &["lost", "lost"], "10 成了 20");
    // 只是先后换了，排出来一样
    quiet("甲[^a]，乙[^b]。\n\n[^a]: 10 人\n\n[^b]: 20 人", "甲[^a]，乙[^b]。\n\n[^b]: 20 人\n\n[^a]: 10 人");
    told("甲[^a]。\n\n[^a]: 见某书。\n\n[^b]: 见另一本书。", "甲[^a]。\n\n[^a]: 见某书。", &["paragraph"], "见另一本书");
}

#[test]
fn overlapping_terms_are_checked_one_by_one() {
    let terms = ["平台经济".to_string(), "经济增长".to_string()];
    let run = |old: &str, new: &str| {
        let side = |md| Side { outline: None, references: None, chapters: vec![("03.md", md)] };
        compare(&side(old), &side(new), &terms, None).findings
    };
    let found = run("平台经济增长很快。", "平台经济放缓了。");
    assert!(found.len() == 1 && found[0].message.contains("少了术语「经济增长」"), "{found:#?}");
    assert!(run("平台经济增长很快。", "平台经济带动了经济增长。").is_empty());
}

#[test]
fn markup_inside_an_item_breaks_it() {
    // 排版只认连着的一段原文
    told("甲乙 [@smith]。", "甲乙 [@**smith**]。", &["lost"], "少了引用 [@smith]");
    told("甲乙 [@smith]。", "甲乙 [\\@smith]。", &["lost"], "少了引用 [@smith]");
    told("为 {{m:n}}。", "为 {{**m**:n}}。", &["lost"], "少了占位符 {{m:n}}");
    told("![图一 [@smith]](a.png)", "![图一 [@*smith*]](a.png)", &["lost"], "少了引用 [@smith]");
    quiet("甲乙 [@smith]，为 {{m:a_b}}。", "甲乙 **[@smith]**，为 *{{m:a_b}}*。");
    // 前半截拆坏了，不连累后面那处
    quiet("甲 [@**x** 乙 [@smith]。", "乙 [@**x** 甲 [@smith]。");
}

#[test]
fn identical_paragraphs_pair_first() {
    told("甲乙甲。\n\n乙甲乙。", "乙甲乙。\n\n甲乙甲。", &["paragraph"], "位置变了");
    // 没动的那段挪到了改写过的前面：只说一次位置变了
    let (a, b) = (REWRITES[0], REWRITES[12]);
    let still = "这一句前后都一样。";
    let refs = rewrite(&[a.0, b.0, still], &[still, a.1, b.1]);
    assert!(refs.len() == 1 && refs[0].message.contains("位置变了"), "{refs:#?}");
}

#[test]
fn a_lone_rewrite_between_anchors_is_compared() {
    let old = "前面一段没有动过。\n\n受访者普遍认为收入波动较大，因此倾向于同时从事两份以上的工作，占平台用工的多数。\n\n后面一段也没有动过。";
    let new = "前面一段没有动过。\n\n赚多赚少每个月不一样，很多人索性兼职，好让日子过得稳当些。\n\n后面一段也没有动过。";
    // 保护项丢了：照丢了的报
    told(old, new, &["lost"], "平台用工");
    // 没有保护项可比（也可能是删一段、加一段无关的）：不算错，提醒看一眼
    let out = one(&old.replace("平台用工", "其中"), new);
    assert!(out.findings.is_empty(), "{:#?}", out.findings);
    assert!(out.notices.len() == 1 && out.notices[0].contains("第 3 行"), "{:?}", out.notices);
    // 在开头、结尾也一样
    let tail = |md: &str| md.split_once("\n\n").unwrap().1.to_string();
    told(&tail(old), &tail(new), &["lost"], "平台用工");
    // 旁边还少了一段，或邻居自己也对不稳：说不准谁对谁，照旧报
    let more = old.replace("后面一段", "中间另有一段讲抽样的办法，和前后两段的意思都不一样。\n\n后面一段");
    assert!(one(&more, new).findings.iter().any(|f| f.kind == "paragraph"));
}

#[test]
fn unlisted_citations_ask_for_an_entry() {
    fn side<'a>(references: &'a str, md: &'a str) -> Side<'a> {
        Side { outline: None, references: Some(references), chapters: vec![("03.md", md)] }
    }
    for refs in [REFS.to_string(), format!("{REFS}\n[@fresh]\n")] {
        let found = compare(&side(REFS, "甲乙丙丁。"), &side(&refs, "甲乙丙丁 [@fresh]。"), &[], None).findings;
        assert!(found.len() == 1 && found[0].kind == "extra", "{found:#?}");
        assert!(found[0].message.contains("先补著录") && !found[0].message.contains("删掉"), "{found:#?}");
    }
}

#[test]
fn oversized_input_ends_soon_and_says_so() {
    let many = |n: usize, word: &str| (0..n).map(|i| format!("{word}{i}。")).collect::<Vec<_>>().join("\n\n");
    let start = std::time::Instant::now();
    let found = one(&many(20_000, "甲"), &many(10_000, "乙")).findings;
    assert!(found.len() == 1 && found[0].kind == "paragraph" && found[0].message.contains("20000"), "{:#?}", &found[..found.len().min(3)]);
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    // 一段里几万个比较号
    let start = std::time::Instant::now();
    let line = |sign: &str| (0..20_000).map(|i| format!("p{sign}{i}")).collect::<Vec<_>>().join("，");
    let found = one(&line("<"), &line(">")).findings;
    assert_eq!((found.len(), found[0].kind), (1, "lost"));
    assert_eq!(one(&line("<"), &(20_000..40_000).map(|i| format!("p<{i}")).collect::<Vec<_>>().join("，")).findings.len(), 1);
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

#[test]
fn a_minus_after_a_formula_is_a_sign_or_a_range() {
    told("取值为 $x$-5。", "取值为 $x$+5。", &["lost"], "-5");
    told("取值为 $x$-5。", "取值为 $x$、5。", &["lost"], "-5");
    // 占位符后面的也可能是范围，换个写法不算
    quiet("提高 {{m:low}}-5%。", "提高 {{m:low}} 至 5%。");
    quiet("提高 {{m:low}}—5%。", "提高 {{m:low}}-5%。");
    quiet("取值为 $x$-5。", "取的值是 $x$ - 5。");
}

#[test]
fn clipped_spoken_numbers_are_not_exact() {
    told("共 103 人。", "共一百三人。", &["lost"], "103");
    told("共 1005 人。", "共一千五人。", &["lost"], "1005");
    told("共 10003 人。", "共一万三人。", &["lost"], "10003");
    quiet("共 103 人。", "共一百零三人。");
    quiet("共 135 人。", "共一百三十五人。");
    quiet("共 25000 人。", "共两万五千人。");
}

#[test]
fn bare_decimals_need_a_share_beside_them() {
    told("占一半。", "编号为 0.5。", &["lost"], "一半");
    told("占一半。", "占比不高，编号为 0.5。", &["lost"], "一半");
    quiet("占一半。", "占比为 0.5。");
    quiet("这类企业的比例是一半。", "这类企业的比例是 0.5。");
}

#[test]
fn fractions_pair_where_they_are_written() {
    told("占三分之一，另记 1/3。", "占 1/3，另记 1、3。", &["lost"], "三分之一");
    told("占三分之一。", "占 1、3。", &["lost"], "三分之一");
    quiet("占三分之一，另记 1/3。", "占 1/3，另记 1/3。");
    quiet("占三分之一，另记 1、3。", "占 1/3，另记 1、3。");
    quiet("占 1/3，另记 1、3。", "另记 1、3，占三分之一。");
}

#[test]
fn footnotes_stay_out_of_the_body() {
    // 脚注再多，也不耽误认正文里挪了位置的
    let notes = |from: usize| (from..from + 2_100).map(|i| format!("[^n{i}]: 见第 {i} 条。")).collect::<Vec<_>>().join("\n\n");
    let (a, b) = (REWRITES[0].0, REWRITES[12].0);
    let found = one(&format!("{a}\n\n{b}\n\n{}", notes(0)), &format!("{b}\n\n{a}\n\n{}", notes(5_000))).findings;
    assert!(found.len() == 3 && found[0].message.contains("位置变了"), "{:#?}", &found[..found.len().min(4)]);
    // 正文最后一段改得几乎不像，脚注又换了先后
    let old = "前面一段没有动过。\n\n受访者普遍认为收入波动较大，因此倾向于同时从事两份以上的工作，占平台用工的多数。\n\n[^a]: 甲书。\n\n[^b]: 乙书。";
    let new = "前面一段没有动过。\n\n赚多赚少每个月不一样，很多人索性兼职，好让日子过得稳当些。\n\n[^b]: 乙书。\n\n[^a]: 甲书。";
    told(old, new, &["lost"], "平台用工");
    // 脚注夹在两段中间，照样看得出并了
    let (a, b) = (REWRITES[3], REWRITES[4]);
    told(&format!("{}\n\n[^a]: 甲书。\n\n{}", a.0, b.0), &format!("{}{}\n\n[^a]: 甲书。", a.1, b.1), &["paragraph"], "2 段并成");
    // 正文末段和第一条脚注都少了，各说各的
    told("甲段没有动。\n\n乙段讲数据。\n\n[^a]: 甲书。", "甲段没有动。", &["paragraph", "paragraph"], "乙段讲数据");
}

#[test]
fn regrouped_and_closing_numbers() {
    quiet("差额为 -12345 元。", "差额为 -12 345 元。");
    quiet("差额为 -1 234 567 元。", "差额为 -1234567 元。");
    told("差额为 -12345 元。", "差额为 12 345 元。", &["lost"], "-12345");
    quiet("样本共 2。", "样本共二。");
    quiet("分组有二；样本共 10。", "分组有 2；样本共十。");
    told("取值为 1。", "这是原因之一。", &["lost"], "少了数字 1");
    told("样本共 2，都有效。", "其二，样本都有效。", &["lost"], "少了数字 2");
}

#[test]
fn a_split_points_at_the_piece_that_lost_something() {
    let old = "本文首先说明样本的来源和抽样办法，调查在三个城市进行。随后讨论平台规则怎样改变骑手的劳动时间 [@smith]。";
    let new = "本文先说明样本从哪里来、怎样抽样，调查在三个城市进行。\n\n随后讨论平台规则如何改变骑手的劳动时间。";
    let found = one(old, new).findings;
    let lost = found.iter().find(|f| f.kind == "lost").unwrap();
    assert!(lost.line == 3 && lost.message.contains("2 段合起来"), "{found:#?}");
    let found = one(&old.replace(" [@smith]", "").replace("进行。", "进行 [@smith]。"), new).findings;
    assert_eq!(found.iter().find(|f| f.kind == "lost").unwrap().line, 1, "{found:#?}");
}

#[test]
fn each_kind_in_a_table_has_its_own_line() {
    let found = after(&[("| 政策 |", "| 政策 [@smith] |"), ("0.231", "0.213"), ("| 样本量 |", "| 样本量 [@nobody] |")]);
    let line = |kind: &str| found.iter().find(|f| f.kind == kind).unwrap().line;
    let first = line("cite_added");
    assert_eq!((found.len(), line("lost"), line("extra")), (3, first + 1, first + 2), "{found:#?}");
}

#[test]
fn regrouped_numbers_keep_their_unit_and_sign() {
    for (old, new, words) in [
        ("差额为 -12345 元。", "差额为 -12 345 美元。", "数字 -12345 的单位从「元」成了「美元」"),
        ("差额为 -12 345 元。", "差额为 -12345 美元。", "数字 -12345 的单位从「元」成了「美元」"),
        ("差额为 12345 元。", "差额为 12 345 美元。", "从「元」成了「美元」"),
        ("差额为 12,345 元。", "差额为 12 345 美元。", "从「元」成了「美元」"),
        ("差额为 12 345 元。", "差额为 12,345 美元。", "从「元」成了「美元」"),
        ("差额为 12345 元。", "差额为 12，345 美元。", "从「元」成了「美元」"),
        ("共 1234567 元。", "共 1 234 567。", "单位「元」没了"),
        ("超过 12345 元。", "低于 12 345 元。", "「>」成了「<」"),
        ("超过 12 345 元。", "低于 12,345 元。", "「>」成了「<」"),
    ] {
        told(old, new, &["lost"], words);
    }
    quiet("差额超过 -12345 元。", "差额大于 -12 345 元。");
    quiet("差额超过 12 345 元。", "差额大于 12,345 元人民币。");
    // 拼掉的几截不再和别处一样的数搅在一起
    quiet("甲组 345 人，共 12345 元。", "甲组 345 人，共 12 345 元。");
}

/// 引用、占位符在原文上认，和排版一样：换了键、写成实体的都看得见
#[test]
fn citations_are_read_the_way_typesetting_reads_them() {
    told("结论 [@smith]。", "结论 [@ｓmith]。", &["extra", "lost"], "[@smith]");
    told("结论 [@smith1]。", "结论 [@smith１]。", &["extra", "lost"], "[@smith１]");
    told("结论 [@smith]。", "结论 &#91;@smith]。", &["lost"], "少了引用 [@smith]");
    told("结论 {{m:a.b}}。", "结论 {&#123;m:a.b}}。", &["lost"], "少了占位符");
    // 旁边有实体、全角字的照样认得出
    quiet("甲 &amp; 乙１２ [@smith, 7] 是 {{m:a_b|值}}。", "１２ 甲和乙 [@smith, 7]：{{m:a_b|值}}。");
}

#[test]
fn a_placeholder_keeps_the_sign_before_it() {
    told("处理组的比例低于 {{m:jobs.rate}}。", "处理组的比例高于 {{m:jobs.rate}}。", &["lost"], "占位符 {{m:jobs.rate}} 前面的「<」成了「>」");
    quiet("处理组的比例低于 {{m:jobs.rate}}。", "处理组的比例不到 {{m:jobs.rate}}。");
    quiet("处理组的比例低于 {{m:jobs.rate}}。", "处理组只有 {{m:jobs.rate}}。");
}

#[test]
fn a_minus_with_a_space_after_it_is_still_a_sign() {
    let lost = |base: &str, now: &str| assert!(!one(base, now).findings.is_empty(), "{base} → {now}");
    lost("家访[@li2020]的系数为 − 0.123。", "家访[@li2020]的系数为 0.123。");
    lost("家访[@li2020]的影响 − 0.123，方向相反。", "家访[@li2020]的影响 0.123，方向相反。");
    quiet("家访的系数为 − 0.123。", "家访的系数为 -0.123。");
    quiet("范围是 3.2 - 4.5。", "范围是 3.2–4.5。");
}

/// 终稿里的负号、指数的负号，提交稿里没了：不管怎么写、写在哪儿都要报。横线换一种写法不算
#[test]
fn a_dropped_minus_is_told_wherever_it_stands() {
    const DASHES: [&str; 8] = ["-", "−", "–", "－", "- ", "− ", "– ", "－ "];
    const VALUES: [&str; 11] = [
        "5", "0.12", ".12", "12,345", "1.2e5", "1.2E-5", "3×10^4", "3×10⁻⁴", "10^{-4}", "{{m:half}}", "{{m:half|值}}",
    ];
    // （前面的字, 后面的字, 空格的横线在这里算不算：`- ` 开头的是列表，`– ` 开头的多半也是）
    const PLACES: [(&str, &str, bool); 13] = [
        ("系数为 ", "。", true), ("系数为", "，不显著。", true), ("系数 ", "，不显著。", true), ("系数（", "）不显著。", true), ("结果如下。", " 是两组的差额。", true),
        ("家访[@smith]的影响，", " 左右。", true), ("2023 年 ", "，比上年低。", true), ("The coefficient was ", " in total.", true),
        ("| 系数 |\n| --- |\n| ", " |", true), ("| 系数 | 组 |\n| --- | --- |\n| 甲 | ", "（基准） |", true), ("- 系数为 ", "。", true),
        ("- ", "，方向相反。", false), ("", " 是两组的差额。", false),
    ];
    let mut wrong = String::new();
    for (before, after, spaced) in PLACES {
        for value in VALUES {
            for unit in ["", "%", " 元", "元", " mg/L", " 个百分点"] {
                let write = |dash: &str| format!("{before}{dash}{value}{unit}{after}");
                for dash in DASHES.into_iter().filter(|dash| spaced || !dash.ends_with(' ') || *dash == "− ") {
                    if one(&write(dash), &write("")).findings.is_empty() {
                        wrong.push_str(&format!("没报：{}\n", write(dash)));
                    }
                    let same = one(&write(dash), &write("-")).findings;
                    if !same.is_empty() {
                        wrong.push_str(&format!("误报：{} {}\n", write(dash), same[0].message));
                    }
                }
            }
        }
    }
    for (small, large) in [
        ("1.23e-3", "1.23e3"), ("1.23E−3", "1.23E3"), ("1.23e–3", "1.23e3"), ("１.２３ｅ－３", "１.２３ｅ３"), ("12,345e-3", "12,345e3"),
        ("1.23×10^-3", "1.23×10^3"), ("1.23 × 10^{−3}", "1.23 × 10^{3}"), ("1.23×10^(- 3)", "1.23×10^(3)"), ("1.23×10⁻³", "1.23×10³"),
        ("1.23×10<sup>-3</sup>", "1.23×10<sup>3</sup>"), ("10⁻³", "10³"), ("10^–3", "10^3"),
        ("{{m:half}}e-3", "{{m:half}}e3"), ("{{m:half}}×10^-3", "{{m:half}}×10^3"), ("{{m:half}} × 10⁻³", "{{m:half}} × 10³"),
    ] {
        for (before, after, _) in PLACES {
            for unit in ["", "%", "元", "mg/L", " mg/L", " 个百分点"] {
                for dash in ["", "-"] {
                    let write = |value: &str| format!("{before}{dash}{value}{unit}{after}");
                    if one(&write(small), &write(large)).findings.is_empty() {
                        wrong.push_str(&format!("没报：{}\n", write(small)));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
    told("实测浓度为 1.23e-3mg/L。", "实测浓度为 1.23e3mg/L。", &["lost"], "数字 1.23e-3 成了 1.23e3");
    told("差值为 − {{m:half}}。", "差值为 {{m:half}}。", &["lost"], "占位符 -{{m:half}} 成了 {{m:half}}");
    told("系数为负 0.12。", "系数为 0.12。", &["lost"], "-0.12");
    told("气温在 -5℃--3℃ 之间。", "气温在 -5℃-3℃ 之间。", &["lost"], "-3");
    told("差值介于 -5 个百分点--3 个百分点之间。", "差值介于 -5 个百分点-3 个百分点之间。", &["lost"], "-3");
    told("差值介于负 5 mg--3 mg 之间。", "差值介于负 5 mg-3 mg 之间。", &["lost"], "-3");
    quiet("用时 5 mg--8 mg。", "用时 5 至 8 mg。");
    told("气温 -5℃ -- -3℃。", "气温 -5℃ -- 3℃。", &["lost"], "-3");
    quiet("气温 -5℃ -- 3℃。", "气温 -5℃ 至 3℃。");
    told("气温 -5 摄氏度--3 摄氏度。", "气温 -5 摄氏度-3 摄氏度。", &["lost"], "-3");
    for unit in ["千瓦时", "英镑", "港币", "人民币"] {
        told(&format!("差 -5 {unit}--3 {unit}。"), &format!("差 -5 {unit}-3 {unit}。"), &["lost"], "-3");
    }
    told("增幅低于百分之 5。", "增幅高于百分之 5。", &["lost"], "「<」成了「>」");
    told("增幅低于负百分之 5。", "增幅高于负百分之 5。", &["lost"], "「<」成了「>」");
    for (old, new) in [("百分之 5", "百分之五"), ("百分之五", "百分之 5"), ("百分之五", "百分之五"), ("三成", "30%"), ("一半", "50%")] {
        told(&format!("增幅低于{old}。"), &format!("增幅高于{new}。"), &["lost"], "「<」成了「>」");
        quiet(&format!("增幅低于{old}。"), &format!("增幅不足{new}。"));
    }
    for (old, new, words) in [
        ("占比低于三分之一。", "占比高于 1/3。", "「<」成了「>」"), ("占比低于 1/3。", "占比高于三分之一。", "「<」成了「>」"),
        ("占比超过半数。", "占比低于半数。", "「>」成了「<」"), ("占比超过半数。", "占比低于 50%。", "「>」成了「<」"), ("占比过半。", "占比不足一半。", "「>」成了「<」"),
        // 同一个比例写了两处：只看方向真变了的那处
        ("甲组低于三成，乙组高于三成。", "甲组高于 30%，乙组高于三成。", "「<」成了「>」"),
    ] {
        told(old, new, &["lost"], words);
    }
    quiet("甲组低于三成，乙组高于三成。", "甲组低于 30%，乙组高于三成。");
    quiet("甲组低于三成，乙组高于三成。", "乙组高于 30%，甲组低于三成。");
    quiet("占比低于三分之一。", "占比不足 1/3。");
    quiet("占比超过半数。", "占比过半。");
    told("差值为负 {{m:half}}。", "差值为 {{m:half}}。", &["lost"], "占位符 -{{m:half}} 成了 {{m:half}}");
    told("差值低于 −{{m:half}}。", "差值高于 −{{m:half}}。", &["lost"], "「<」成了「>」");
    told("差额为 -¥300。", "差额为 ¥300。", &["lost"], "-300");
    told("差额为 ¥-300。", "差额为 ¥300。", &["lost"], "-300");
    quiet("差额为 -¥300。", "差额为 -300 元。");
    told("变化是 -百分之 5。", "变化是百分之 5。", &["lost"], "-5");
    told("区间为 -5—-3。", "区间为 -5—3。", &["lost"], "-3");
    quiet("实测浓度为 1.23e-3mg/L。", "实测浓度为 1.23×10⁻³ mg/L。");
}

/// 区间的横线、列表符号、编号不是负号
#[test]
fn range_marks_and_bullets_are_not_minus_signs() {
    for (old, new) in [
        ("占 3–5%。", "占 3 至 5%。"), ("占 3% - 5%。", "占 3%至 5%。"), ("占 3%–5%。", "占 3%、5%。"), ("用时 5 公里-8 公里。", "用时 5 至 8 公里。"),
        ("重 5 mg - 8 mg。", "重 5–8 mg。"), ("从 3 月-5 月。", "从 3 月到 5 月。"), ("从 2019 年-2020 年。", "从 2019 年到 2020 年。"),
        ("2023 年 5 月-2024 年。", "从 2023 年 5 月起，到 2024 年。"), ("见第 3--5 页。", "见第 3、5 页。"), ("3 元 -5 元。", "3–5 元。"),
        ("在 {{m:a}}–{{m:b}} 之间。", "在 {{m:a}} 和 {{m:b}} 之间。"), ("在 {{m:a}} - {{m:b}} 之间。", "在 {{m:a}} 至 {{m:b}} 之间。"),
        ("在 {{m:a}} 元–{{m:b}} 元之间。", "在 {{m:a}} 元到 {{m:b}} 元之间。"), ("在 3–{{m:b}} 之间。", "在 3 到 {{m:b}} 之间。"),
        ("在 {{m:a}} –{{m:b}} 之间。", "在 {{m:a}} 至 {{m:b}} 之间。"), ("在 {{m:a}}--{{m:b}} 之间。", "在 {{m:a}} 到 {{m:b}} 之间。"),
        ("- 5% 的人没有工作。\n- {{m:a}} 的人失业。", "* 5% 的人没有工作。\n* {{m:a}} 的人失业。"), ("– 5% 的人没有工作。", "5% 的人没有工作。"),
        ("COVID-19 以后，见表 2-1。", "COVID 19 以后，见表 2–1。"),
    ] {
        quiet(old, new);
    }
}

/// 网址后面紧跟着脚注：脚注不算网址的，网址长短变了也不乱
#[test]
fn a_note_right_after_a_bare_link_is_not_part_of_it() {
    let notes = "\n\n[^a]: 说明。\n\n[^b]: 又一条。";
    for text in ["数据见 https://example.org/data[^a]。", "数据见 https://example.org/data[^a][^b]，另见 https://example.org/more[^b]。"] {
        quiet(&format!("{text}{notes}"), &format!("{}{notes}", text.replace("数据见", "数据来自")));
        told(&format!("{text}{notes}"), &format!("{}{notes}", text.replace("/data", "/date")), &["lost"], "https://example.org/date");
    }
}

/// 一段里的引用、脚注对调了，只提醒；跟着原来的话一起挪的不说
#[test]
fn swapped_references_are_mentioned() {
    let notes = "\n\n[^a]: 治疗有效。\n\n[^b]: 治疗无效。";
    let out = one(&format!("甲组[^a]。乙组[^b]。{notes}"), &format!("甲组[^b]。乙组[^a]。{notes}"));
    assert!(out.findings.is_empty() && out.notices.len() == 1, "{:?} {:?}", out.findings, out.notices);
    assert!(out.notices[0].contains("第 1 行") && out.notices[0].contains("[^a]、[^b]"), "{:?}", out.notices);
    for (old, new) in [
        ("就业率上升了 [@smith]，工资却下降了 [@li_2019]。", "就业率上升了 [@li_2019]，工资却下降了 [@smith]。"),
        ("[@smith] 认为就业率上升，[@li_2019] 认为工资下降。", "[@li_2019] 认为就业率上升，[@smith] 认为工资下降。"),
        ("就业率上升了 [@smith]，工资却下降了 [@li_2019]。", "工资出现下降 [@smith]，就业率则有所上升 [@li_2019]。"),
        ("就业率上升 [@smith; @li_2019]，工资下降 [@wang2020]。", "就业率上升 [@wang2020; @li_2019]，工资下降 [@smith]。"),
        ("| 甲组[^a]。乙组[^b]。 |\n| --- |\n| 无 |", "| 甲组[^b]。乙组[^a]。 |\n| --- |\n| 无 |"),
    ] {
        let out = one(&format!("{old}{notes}"), &format!("{new}{notes}"));
        assert!(out.findings.is_empty() && out.notices.len() == 1 && out.notices[0].contains("对调"), "{old} → {new}：{:?} {:?}", out.findings, out.notices);
    }
    for (old, new) in [
        ("就业率上升了 [@smith]，工资却下降了 [@li_2019]。", "工资出现下降 [@li_2019]，就业率则有所上升 [@smith]。"),
        ("就业率上升 [@smith; @li_2019]。", "就业率有所上升 [@li_2019][@smith]。"),
        ("就业率上升了 [@smith]。工资也上升 [@smith]。", "工资上升 [@smith]。就业率也上升了 [@smith]。"),
        ("甲组[^a]。乙组[^b]。", "乙组[^b]。甲组[^a]。"),
        ("就业率上升了 [@smith]，工资却下降了 [@li_2019]。", "[@smith] 认为就业率上升，[@li_2019] 认为工资下降。"),
    ] {
        let out = one(&format!("{old}{notes}"), &format!("{new}{notes}"));
        assert!(out.findings.is_empty() && out.notices.is_empty(), "{old} → {new}：{:?} {:?}", out.findings, out.notices);
    }
}

/// 块的边界和 `text_audit.py` 共用一份：它写的行号要落在这里切出来的块上
#[test]
fn blocks_fall_where_the_shared_cases_say() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!("../../tests/text_audit/blocks.json")).unwrap();
    assert!(cases.len() >= 15);
    for case in &cases {
        let cut = super::against::outline_of(case["markdown"].as_str().unwrap());
        assert_eq!(serde_json::json!(cut), case["blocks"], "{}", case["name"]);
    }
}
