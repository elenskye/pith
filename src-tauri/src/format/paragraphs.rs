//! 段落和 run 上的直接格式：规范没规定的属性不改。
//!
//! 引擎 1.4 的 `direct_formatting` 是总开关：开着会把所有段落的直接对齐、行距、缩进和 run 的直接字体、
//! 字号、颜色一起删掉（封面居中、批准页居右就是这样丢的）。Pith 把总开关关掉，排完以后按段落套上的
//! 角色逐个属性处理：规范给这个角色规定了的属性，去掉原稿上留下的旧覆盖，让样式生效；没规定的原样保留。
//! 引擎自己写进去的值（紧跟上级标题的段前 0 等）不算旧覆盖，不动。
//!
//! 整段不动的：
//! - 封面（计划的前置部分之前）、受保护的节；
//! - 计划没给前置部分起点时，正文起点之前的段落（封面、声明、摘要）。其中目录和标题是规范管得到的，照规范排，
//!   除非原稿上也有意排过（见下一条）；
//! - 正文里原稿有意排的段落（题名、署名、封面行）：直接居中、居右、分散对齐，或直接字号比规范正文大一截。
//!
//! - 计划给了「正文之后」的起点时，那里起的声明页（致谢、附录照规范排）；
//! - 脚注分隔线、接续分隔线的段。
//!
//! 引擎自己排的段（编号公式和它的编号，见 [`engine_owned`]；规范要改的脚注分隔线，见 [`Separator`]）上，
//! 对齐、缩进和删掉的空白是引擎写的，由引擎的核对管：这几样不清、也不报丢失；段距和字照别的段清理、核对。
//!
//! 图片和文字在同一段的不按图排（引擎会给它套居中、单倍行距的图片样式），退回原来的样式并列为人工核对。
//!
//! 核对（[`DirectFormatting::verify`]）不看应用时去掉了哪些：从原稿、输出和规范重新判断每段每个属性
//! 能不能去掉；不能去掉的没了就报丢失，能去掉的还在就算残留。排版前后 run 对不上时按文字对齐，
//! 实在对不上的如实报「未核对」。
use std::collections::{BTreeMap, BTreeSet};

use engine_word::para_map::ParaMap;
use engine_word::equation_numbers::{self, Kind, is_blank, is_leader};
use engine_word::format::{FIGURE_STYLE, TABLE_NOTE_STYLE, TABLE_TEXT_STYLE};
use engine_word::outline::{self, Outline, Para};
use engine_word::package::{Package, story_parts};
use engine_word::plan::Plan;
use engine_word::spec::{Structure, same_font};
use engine_word::verify::{Check, Problem};
use engine_word::xml::{self, El};
use engine_word::{NS_M, NS_W};
use roxmltree::{Document, Node};

use super::extract::{Assembled, target_key};

/// 规范属性 → 段落属性里对应的元素和特性
const PARA_PROPS: &[(&str, &str, &[&str])] = &[
    ("align", "jc", &["val"]),
    ("line_spacing", "spacing", &["line", "lineRule"]),
    ("space_before", "spacing", &["before", "beforeLines", "beforeAutospacing"]),
    ("space_after", "spacing", &["after", "afterLines", "afterAutospacing"]),
    ("first_line_indent", "ind", &["firstLine", "firstLineChars", "hanging", "hangingChars"]),
];

/// 规范属性 → run 属性（含段落标记）里对应的元素和特性
const RUN_PROPS: &[(&str, &str, &[&str])] = &[
    ("font_east_asia", "rFonts", &["eastAsia", "eastAsiaTheme"]),
    ("font_latin", "rFonts", &["ascii", "hAnsi", "asciiTheme", "hAnsiTheme"]),
    ("size", "sz", &["val"]),
    ("size", "szCs", &["val"]),
    ("color", "color", &["val", "themeColor", "themeShade", "themeTint"]),
];

const PARA_ELEMENTS: &[&str] = &["jc", "spacing", "ind"];
/// 引擎排编号公式、脚注分隔线时重写的段落属性
const ENGINE_ELEMENTS: &[&str] = &["jc", "ind"];
const RUN_ELEMENTS: &[&str] = &["rFonts", "sz", "szCs", "color"];
/// 引擎给紧跟上级标题的标题写的段前
const TIGHT: &[&str] = &["before", "beforeLines", "beforeAutospacing"];
/// 直接字号比规范正文大这么多（磅）就算有意排的大字（封面行、题名）
const DISPLAY_SIZE_GAP_PT: f64 = 2.0;
/// 规范没给正文字号时按这个比
const DEFAULT_BODY_PT: f64 = 12.0;

/// 有意排的对齐：居中、居右、分散对齐等（两端对齐、居左不算）
fn display_align(v: &str) -> bool {
    matches!(v, "center" | "right" | "end" | "distribute" | "thaiDistribute" | "highKashida" | "mediumKashida" | "lowKashida")
}

fn word<'a, 's>(node: Node<'a, 's>, name: &str) -> Option<Node<'a, 's>> {
    node.children().find(|n| n.has_tag_name((NS_W, name)))
}

fn paragraphs<'a, 's>(doc: &'a Document<'s>) -> Vec<Node<'a, 's>> {
    doc.descendants().filter(|n| n.has_tag_name((NS_W, "p"))).collect()
}

fn value<'a>(props: Option<Node<'a, '_>>, element: &str, attr: &str) -> Option<&'a str> {
    props.and_then(|p| word(p, element)).and_then(|e| e.attribute((NS_W, attr)))
}

fn pstyle<'a>(ppr: Option<Node<'a, '_>>) -> Option<&'a str> {
    value(ppr, "pStyle", "val")
}

/// 规范属性表里这一类槽位要管的（元素, 特性）
fn tracked(slot: usize) -> impl Iterator<Item = (&'static str, &'static str)> {
    let table = if slot == 0 { PARA_PROPS } else { RUN_PROPS };
    table.iter().flat_map(|&(_, element, attrs)| attrs.iter().map(move |&a| (element, a)))
}

/// 一段的直接格式：`slots` 0 是段落属性，1 是段落标记的 run 属性，2 起是这段自己的各个 run（不含嵌套段落和公式里的）；
/// `texts` 是各个 run 的内容，排版前后按它对齐 run
struct ParaProps<'a, 's> {
    slots: Vec<Option<Node<'a, 's>>>,
    texts: Vec<String>,
}

/// run 的内容：文字照抄，制表、换行记成对应的字，图、域等别的东西各记一个占位字
fn run_text(r: Node<'_, '_>) -> String {
    let mut s = String::new();
    for c in r.children().filter(Node::is_element) {
        if c.tag_name().namespace() != Some(NS_W) {
            s.push('\u{FFFC}');
            continue;
        }
        match c.tag_name().name() {
            "rPr" | "lastRenderedPageBreak" => {}
            "t" | "delText" | "instrText" | "delInstrText" => s.extend(c.descendants().filter(Node::is_text).filter_map(|t| t.text())),
            "tab" | "ptab" => s.push('\t'),
            "br" | "cr" => s.push('\n'),
            "noBreakHyphen" => s.push('\u{2011}'),
            "softHyphen" => s.push('\u{AD}'),
            _ => s.push('\u{FFFC}'),
        }
    }
    s
}

fn para_props<'a, 's>(p: Node<'a, 's>) -> ParaProps<'a, 's> {
    fn walk<'a, 's>(n: Node<'a, 's>, out: &mut Vec<Node<'a, 's>>) {
        for c in n.children().filter(Node::is_element) {
            if c.tag_name().namespace() == Some(NS_M) || c.has_tag_name((NS_W, "p")) || c.has_tag_name((NS_W, "pPr")) {
                continue;
            }
            if c.has_tag_name((NS_W, "r")) {
                out.push(c);
            } else {
                walk(c, out);
            }
        }
    }
    let ppr = word(p, "pPr");
    let mut runs = Vec::new();
    walk(p, &mut runs);
    let mut slots = vec![ppr, ppr.and_then(|pp| word(pp, "rPr"))];
    slots.extend(runs.iter().map(|&r| word(r, "rPr")));
    ParaProps { slots, texts: runs.into_iter().map(run_text).collect() }
}

/// 原稿第 k 个 run 对到排版后的哪些 run（下标只数 run，从 0 起）。
/// `Some(空)`：没有内容的 run，不用管；`None`：对不上。
/// 先整段逐个比；不一致时按字的位置对（拆开、并起来的 run 都对得上）；整段文字也变了（引擎插了编号等）
/// 就按 run 的内容找最长公共子序列，原稿里找不到对应的 run 记对不上。
///
/// `spaced`：引擎在这段里删过空白、手打的点线，加过制表符（编号公式），这些不算文字变了
fn align_runs(old: &[String], new: &[String], spaced: bool) -> Vec<Option<Vec<usize>>> {
    if spaced && old.concat() != new.concat() {
        let trim = |texts: &[String]| texts.iter().map(|t| t.trim_matches(|c| is_blank(c) || is_leader(c)).to_string()).collect::<Vec<_>>();
        return align_runs(&trim(old), &trim(new), false);
    }
    if old == new {
        return (0..old.len()).map(|k| Some(vec![k])).collect();
    }
    if old.concat() == new.concat() {
        let spans = |texts: &[String]| {
            let mut at = 0;
            texts.iter().map(|t| {
                let start = at;
                at += t.chars().count();
                (start, at)
            }).collect::<Vec<_>>()
        };
        let (o, n) = (spans(old), spans(new));
        return o.iter().map(|&(a, b)| {
            Some(if a == b { Vec::new() } else { n.iter().enumerate().filter(|&(_, &(c, d))| c < b && a < d).map(|(j, _)| j).collect() })
        }).collect();
    }
    let (n, m) = (old.len(), new.len());
    let same = |i: usize, j: usize| !old[i].is_empty() && old[i] == new[j];
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if same(i, j) { dp[i + 1][j + 1] + 1 } else { dp[i + 1][j].max(dp[i][j + 1]) };
        }
    }
    let mut out: Vec<Option<Vec<usize>>> = old.iter().map(|t| t.is_empty().then(Vec::new)).collect();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if same(i, j) && dp[i][j] == dp[i + 1][j + 1] + 1 {
            out[i] = Some(vec![j]);
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// 样式 ID → 小写的样式名
fn style_names(pkg: &Package) -> Result<BTreeMap<String, String>, String> {
    let xml = pkg.get_str("word/styles.xml").map_err(|e| e.to_string())?;
    let doc = Document::parse(&xml).map_err(|e| e.to_string())?;
    Ok(doc.descendants().filter(|n| n.has_tag_name((NS_W, "style")))
        .filter_map(|n| {
            let id = n.attribute((NS_W, "styleId"))?;
            let name = word(n, "name")?.attribute((NS_W, "val"))?;
            let role = super::protected::role(id, name).unwrap_or(name);
            Some((id.to_string(), role.to_lowercase()))
        })
        .collect())
}

fn style_of<'m>(names: &'m BTreeMap<String, String>, id: Option<&str>) -> &'m str {
    id.map_or("normal", |id| names.get(id).map_or("", String::as_str))
}

fn is_figure(name: &str) -> bool {
    name.eq_ignore_ascii_case(FIGURE_STYLE.1)
}

fn role_of(name: &str) -> String {
    match name {
        n if is_figure(n) => "figure".into(),
        n if n.eq_ignore_ascii_case(TABLE_TEXT_STYLE.1) => "table_text".into(),
        n if n.eq_ignore_ascii_case(TABLE_NOTE_STYLE.1) => "table_note".into(),
        n if n.starts_with("toc ") => "toc".into(),
        "footnote text" | "endnote text" => "footnote".into(),
        "header" | "footer" => "header_footer".into(),
        n => target_key(n),
    }
}

/// 一段整段不动的理由
#[derive(PartialEq)]
enum Guard {
    None,
    /// 封面、前置部分、受保护的节
    Whole,
    /// 正文里原稿有意排的段落，整段不动并列进报告
    Kept,
}

/// 从规范和计划得出的判断规矩；应用和核对各自拿它对原稿、输出重新判断
struct Rules {
    /// 角色 → 规范规定了的属性
    configured: BTreeMap<String, BTreeSet<String>>,
    /// 角色 → 规范规定的对齐
    aligned: BTreeMap<String, String>,
    keep_fonts: Vec<String>,
    /// 直接字号（半磅）到这么大算有意排的大字
    display_half_points: f64,
    /// 封面到这一段之前（前置部分的起点）
    cover_end: usize,
    /// 没给前置部分起点时，正文起点之前都算前置部分
    front_end: usize,
    /// 声明和没把握的段号
    preserve: BTreeSet<usize>,
    plan: Plan,
}

impl Rules {
    fn new(plan: &Plan, assembled: &Assembled, preserve: &BTreeSet<usize>) -> Self {
        let mut configured: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for line in assembled.lines.iter().filter(|l| l.requirement.is_some()) {
            let prop = if line.prop == "line_spacing_exact" { "line_spacing" } else { line.prop.as_str() };
            configured.entry(target_key(&line.target)).or_default().insert(prop.to_string());
        }
        let aligned = assembled.lines.iter()
            .filter(|l| l.requirement.is_some() && l.prop == "align")
            .map(|l| (target_key(&l.target), l.value.clone()))
            .collect();
        let body_pt = assembled.spec.body.size_pt.unwrap_or(DEFAULT_BODY_PT);
        let layout = &plan.layout;
        let cover_end = layout.front_start.as_ref().map_or(0, |a| a.paragraph);
        let front_end = if layout.front_start.is_none() { layout.body_start.as_ref().map_or(0, |a| a.paragraph) } else { 0 };
        Self {
            configured,
            aligned,
            keep_fonts: assembled.spec.direct_formatting.keep_fonts.clone(),
            display_half_points: (body_pt + DISPLAY_SIZE_GAP_PT) * 2.0,
            cover_end,
            front_end,
            preserve: preserve.clone(),
            plan: plan.clone(),
        }
    }

    /// 原稿上有意排过：直接居中、居右、分散对齐（规范没让这个角色这样对齐），或有字的 run 直接字号比规范正文大一截。
    /// 编号公式（`owned`）的对齐由引擎重写，原来居中不算
    fn deliberate(&self, role: &str, old: &ParaProps<'_, '_>, owned: bool) -> bool {
        let align = !owned && value(old.slots[0], "jc", "val")
            .is_some_and(|v| display_align(v) && !self.aligned.get(role).is_some_and(|a| display_align(a)));
        let big = |slot: Option<Node<'_, '_>>| value(slot, "sz", "val").and_then(|v| v.parse::<f64>().ok()).is_some_and(|hp| hp >= self.display_half_points);
        let has_text = old.texts.iter().any(|t| !t.trim().is_empty());
        let sized = if has_text {
            old.texts.iter().zip(&old.slots[2..]).any(|(t, &s)| !t.trim().is_empty() && big(s))
        } else {
            big(old.slots[1])
        };
        align || sized
    }

    fn guard(&self, para: Option<&Para>, role: &str, old: &ParaProps<'_, '_>, owned: bool) -> Guard {
        if para.is_some_and(|p| self.plan.is_protected(p.section) || p.index < self.cover_end || self.preserve.contains(&p.index)) {
            return Guard::Whole;
        }
        let deliberate = self.deliberate(role, old, owned);
        if para.is_some_and(|p| p.index < self.front_end) {
            // 规范管得到前置部分里的目录和标题（摘要、Abstract 等）；别的（封面、声明、摘要正文）整段不动
            let governed = role == "toc" || role.starts_with("heading");
            return if governed && !deliberate { Guard::None } else { Guard::Whole };
        }
        if role == "body" && deliberate { Guard::Kept } else { Guard::None }
    }

    /// 规范规定了这个角色的这个属性，原稿上的值是旧覆盖、可以去掉（「关键词：」用黑体这类有意的字体除外）
    fn clearable(&self, role: &str, slot: usize, element: &str, attr: &str, old: Option<&str>) -> bool {
        let Some(props) = self.configured.get(role) else { return false };
        let table = if slot == 0 { PARA_PROPS } else { RUN_PROPS };
        let hit = table.iter().any(|(p, e, attrs)| props.contains(*p) && *e == element && attrs.contains(&attr));
        hit && !(element == "rFonts" && old.is_some_and(|v| self.keep_fonts.iter().any(|k| same_font(k, v))))
    }

    /// 引擎会给紧跟上级标题的标题写段前，这些段号上的段前不算旧覆盖
    fn tight(&self, assembled_tight: &[u8], after: &Package) -> Result<BTreeSet<usize>, String> {
        if assembled_tight.is_empty() {
            return Ok(BTreeSet::new());
        }
        let o = outline::read(after).map_err(|e| e.to_string())?;
        Ok(engine_word::structure::tight_heading_paragraphs(&o, &self.plan, assembled_tight).into_iter().collect())
    }

    /// 图文同段：计划明文给这一段改了样式（文字规则或样式映射，且引擎认得目标样式）
    fn plan_restyles(&self, text: &str, old_style: &str, after_names: &BTreeMap<String, String>) -> bool {
        let target = self.plan.rule_for(text).or_else(|| self.plan.style_map.get(old_style).cloned());
        target.is_some_and(|t| t != old_style && after_names.values().any(|n| *n == t))
    }
}

/// 按字符计的缩进，优先于磅值
const CHARS: [&str; 2] = ["firstLineChars", "hangingChars"];

/// 段落样式 ID（空的是默认段落样式）顺样式链继承到的非 0 字符缩进
fn char_indents(pkg: &Package) -> Result<BTreeSet<(String, &'static str)>, String> {
    let xml = pkg.get_str("word/styles.xml").map_err(|e| e.to_string())?;
    let doc = Document::parse(&xml).map_err(|e| e.to_string())?;
    let styles: BTreeMap<&str, Node<'_, '_>> = doc.descendants()
        .filter(|n| n.has_tag_name((NS_W, "style")) && n.attribute((NS_W, "type")) == Some("paragraph"))
        .filter_map(|n| Some((n.attribute((NS_W, "styleId"))?, n))).collect();
    let default = styles.iter().find(|(_, n)| matches!(n.attribute((NS_W, "default")), Some("1" | "true" | "on"))).map(|(&id, _)| id);
    let mut out = BTreeSet::new();
    for (name, start) in styles.keys().map(|&id| (id, Some(id))).chain([("", default)]) {
        for attr in CHARS {
            let chain = std::iter::successors(start.and_then(|id| styles.get(id)), |n| styles.get(value(Some(**n), "basedOn", "val")?)).take(20);
            if chain.filter_map(|n| value(word(*n, "pPr"), "ind", attr)).next().is_some_and(|v| v != "0") {
                out.insert((name.to_string(), attr));
            }
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Edit {
    left: bool,
    /// 图文同段退回的样式：`Some(None)` 去掉 pStyle（默认段落样式），`Some(Some(id))` 换回原来的
    restyle: Option<Option<String>>,
    /// 要去掉的旧覆盖：（输出里的槽位, 元素, 特性）
    clear: Vec<(usize, &'static str, &'static str)>,
    /// 留下的磅值缩进会被正文新带来的字符缩进盖掉：写明 0 字符
    zero_chars: Vec<&'static str>,
}

fn strip(props: &mut El, w: &str, slot: usize, edit: &Edit) {
    for &(_, element, attr) in edit.clear.iter().filter(|c| c.0 == slot) {
        let tag = format!("{w}:{element}");
        if let Some(child) = props.child_mut(&tag) {
            child.remove_attr(&format!("{w}:{attr}"));
            if child.attrs.is_empty() && child.children.is_empty() {
                props.remove_children(&tag);
            }
        }
    }
}

/// 依次交出这段自己的 run（顺序与 [`para_props`] 一致）
fn runs_mut(el: &mut El, w: &str, m: Option<&str>, f: &mut dyn FnMut(&mut El)) {
    for child in el.els_mut() {
        if Some(child.prefix()) == m || (child.prefix() == w && matches!(child.local(), "p" | "pPr")) {
            continue;
        }
        if child.prefix() == w && child.local() == "r" {
            f(child);
        } else {
            runs_mut(child, w, m, f);
        }
    }
}

fn edit_paras<'a>(el: &mut El, w: &str, m: Option<&str>, edits: &mut impl Iterator<Item = &'a Edit>) {
    if el.prefix() == w && el.local() == "p"
        && let Some(edit) = edits.next()
    {
        if let Some(ppr) = el.child_mut(&format!("{w}:pPr")) {
            match &edit.restyle {
                Some(Some(id)) => {
                    if let Some(style) = ppr.child_mut(&format!("{w}:pStyle")) {
                        style.set_attr(&format!("{w}:val"), id);
                    }
                }
                Some(None) => {
                    ppr.remove_children(&format!("{w}:pStyle"));
                }
                None => {}
            }
            strip(ppr, w, 0, edit);
            if edit.left {
                ppr.ensure_child(&format!("{w}:jc"), w, engine_word::structure::P_ORDER)
                    .set_attr(&format!("{w}:val"), "left");
            }
            if let Some(ind) = ppr.child_mut(&format!("{w}:ind")) {
                for attr in &edit.zero_chars {
                    ind.set_attr(&format!("{w}:{attr}"), "0");
                }
            }
            if let Some(mark) = ppr.child_mut(&format!("{w}:rPr")) {
                strip(mark, w, 1, edit);
            }
        }
        if edit.clear.iter().any(|c| c.0 >= 2) {
            let mut slot = 2;
            runs_mut(el, w, m, &mut |run| {
                if let Some(rpr) = run.child_mut(&format!("{w}:rPr")) {
                    strip(rpr, w, slot, edit);
                }
                slot += 1;
            });
        }
    }
    for child in el.els_mut() {
        edit_paras(child, w, m, edits);
    }
}

pub(super) struct DirectFormatting {
    pub frozen: BTreeSet<usize>,
    pub section_left: BTreeSet<usize>,
    map: ParaMap,
    stories: Vec<(String, Option<&'static str>)>,
    /// 没有单独排版要求的页眉、页脚、脚注、尾注和批注。
    pub frozen_parts: BTreeSet<String>,
    rules: Rules,
    tight_levels: Vec<u8>,
    /// 规范要排编号公式、改脚注分隔线
    equations: bool,
    separators: Separators,
    /// 正文里归规范管的非空段落（排了多少处）
    pub styled: usize,
    /// 图片和文字在同一段的段号（正文），不按图处理，列为人工核对
    pub mixed: Vec<usize>,
    pub figure_styles_reverted: usize,
    /// 去掉了旧覆盖的段落（段落属性或段落标记）和 run 个数
    pub paragraphs_cleaned: usize,
    pub runs_cleaned: usize,
    /// 原稿有意排过（居中、居右、分散对齐、大字号）而整段留着的段号（正文）
    pub kept: Vec<usize>,
}

/// 一段排版前后各是哪一段（段号从 0 起）
struct Pair<'a, 's> {
    old: usize,
    new: usize,
    old_p: Node<'a, 's>,
    new_p: Node<'a, 's>,
}

/// 一个 story 排版前后对得上的段落，和排版后一共几段
fn story_paragraphs<'a, 's>(path: &str, before: &'a Document<'s>, after: &'a Document<'s>, map: &ParaMap) -> Result<(Vec<Pair<'a, 's>>, usize), String> {
    let (old, new) = (paragraphs(before), paragraphs(after));
    let main = path == "word/document.xml";
    if !main && old.len() != new.len() {
        return Err(format!("{path} 的段落数改变，无法核对直接格式。"));
    }
    let mut pairs = Vec::new();
    for (i, &old_p) in old.iter().enumerate() {
        let Some(n) = (if main { map.old_to_new(i + 1) } else { Some(i + 1) }) else { continue };
        let new_p = *new.get(n - 1).ok_or("正文段号与排版结果不符。")?;
        pairs.push(Pair { old: i, new: n - 1, old_p, new_p });
    }
    Ok((pairs, new.len()))
}

/// 引擎自己排对齐、缩进、制表位的段（正文的段号，从 0 起）：编号公式和它的编号所在的段。Word 自己编号的公式引擎不动，不算
pub(super) fn engine_owned(original: &Package, outline: &Outline, plan: &Plan) -> Result<BTreeSet<usize>, String> {
    let (targets, _) = equation_numbers::targets(original, plan, outline).map_err(|e| e.to_string())?;
    Ok(targets.iter().filter(|t| t.kind != Kind::Native).flat_map(|t| [t.paragraph - 1, t.number_para - 1]).collect())
}

/// 规范要引擎改哪几种脚注分隔线
#[derive(Clone, Copy, Default)]
struct Separators {
    main: bool,
    continuation: bool,
}

impl Separators {
    fn new(structure: &Structure) -> Self {
        let set = structure.footnote_separator.as_ref();
        Self { main: set.is_some(), continuation: set.is_some_and(|s| s.continuation()) }
    }

    /// 脚注分隔线、接续分隔线所在的段：`Some(引擎改不改它)`。引擎写的是边框和缩进，去掉的是画线的那个 run
    fn of(&self, p: Node<'_, '_>) -> Option<bool> {
        match p.parent().filter(|f| f.has_tag_name((NS_W, "footnote")))?.attribute((NS_W, "type"))? {
            "separator" => Some(self.main),
            "continuationSeparator" => Some(self.continuation),
            _ => None,
        }
    }
}

fn sorted_parts(pkg: &Package) -> Vec<String> {
    let mut parts = story_parts(pkg);
    parts.sort();
    parts.dedup();
    parts
}

impl DirectFormatting {
    /// `after` 是引擎（总开关关着）排好的包；就地去掉规范规定了的属性上的旧覆盖。
    pub fn apply(original: &Package, after: &mut Package, outline: &Outline, plan: &Plan, assembled: &Assembled, preserve: &BTreeSet<usize>, map: &ParaMap) -> Result<Self, String> {
        let rules = Rules::new(plan, assembled, preserve);
        let tight_levels = assembled.spec.structure.tight_headings.clone();
        let tight = rules.tight(&tight_levels, after)?;
        let spec = &assembled.spec;
        let structure = &spec.structure;
        let equations = structure.equation_numbers == Some(true);
        let separators = Separators::new(structure);
        let owned = if equations { engine_owned(original, outline, plan)? } else { BTreeSet::new() };
        let (before_names, after_names) = (style_names(original)?, style_names(after)?);
        let (before_chars, after_chars) = (char_indents(original)?, char_indents(after)?);
        let mut result = Self {
            map: map.clone(),
            frozen: BTreeSet::new(),
            section_left: BTreeSet::new(),
            stories: Vec::new(),
            frozen_parts: BTreeSet::new(),
            rules,
            tight_levels,
            equations,
            separators,
            styled: 0,
            mixed: Vec::new(),
            figure_styles_reverted: 0,
            paragraphs_cleaned: 0,
            runs_cleaned: 0,
            kept: Vec::new(),
        };
        for path in sorted_parts(original) {
            let before_xml = original.get_str(&path).map_err(|e| e.to_string())?;
            // 正文规范只管主文档。按部件根元素判断，文件名可以自定义。
            let before_doc = Document::parse(&before_xml).map_err(|e| e.to_string())?;
            let target = match before_doc.root_element().tag_name().name() {
                "document" => None,
                "hdr" if spec.header_footer.is_some() || spec.structure.header.is_some() => Some("header_footer"),
                "ftr" if spec.header_footer.is_some() || spec.structure.page_numbers.is_some() => Some("header_footer"),
                "footnotes" if spec.footnote.is_some() || structure.footnote_separator.is_some() || structure.footnote_numbering.is_some() => Some("footnote"),
                "endnotes" if spec.footnote.is_some() => Some("footnote"),
                _ => {
                    after.set(&path, before_xml.into_bytes());
                    result.frozen_parts.insert(path);
                    continue;
                }
            };
            let after_xml = after.get_str(&path).map_err(|e| e.to_string())?;
            let after_doc = Document::parse(&after_xml).map_err(|e| e.to_string())?;
            let (pairs, count) = story_paragraphs(&path, &before_doc, &after_doc, map)?;
            let main = path == "word/document.xml";
            let rules = &result.rules;
            let mut edits: Vec<Edit> = (0..count).map(|_| Edit::default()).collect();
            let mut frozen_end = 0;
            for &Pair { old: i, new: at, old_p, new_p } in &pairs {
                if old_p.range().start < frozen_end {
                    result.frozen.insert(i + 1);
                    continue;
                }
                if separators.of(old_p).is_some() {
                    continue;
                }
                let owned = main && owned.contains(&i);
                let (old, new) = (para_props(old_p), para_props(new_p));
                let original_para = main.then(|| outline.paragraphs.get(i)).flatten();
                let mixed = original_para.is_some_and(|p| p.figure && p.chars() > 0);
                if mixed {
                    result.mixed.push(i + 1);
                }
                let mut edit = Edit::default();
                let mut name = style_of(&after_names, pstyle(new.slots[0]));
                let old_name = style_of(&before_names, pstyle(old.slots[0]));
                // 图文同段被套了图片样式：退回排版前的样式。计划明文给它改了样式的用计划的（引擎只给默认段落样式套图片样式）
                if mixed && is_figure(name) && !is_figure(old_name) {
                    let restyled = original_para.is_some_and(|p| rules.plan_restyles(&p.text, old_name, &after_names));
                    let restore = if restyled { None } else { pstyle(old.slots[0]).map(str::to_string) };
                    name = style_of(&after_names, restore.as_deref());
                    edit.restyle = Some(restore);
                    result.figure_styles_reverted += 1;
                }
                // 自己写着磅值缩进、没写字符缩进的段
                let ind = new.slots[0].and_then(|p| word(p, "ind"));
                let has = |attr: &str| ind.is_some_and(|n| n.attribute((NS_W, attr)).is_some());
                if (has("firstLine") || has("hanging")) && !CHARS.iter().any(|a| has(a)) {
                    let id = |id: Option<&str>| id.unwrap_or_default().to_string();
                    let (was, now) = (id(pstyle(old.slots[0])), id(edit.restyle.as_ref().map_or(pstyle(new.slots[0]), |r| r.as_deref())));
                    edit.zero_chars = CHARS.into_iter().filter(|&a| after_chars.contains(&(now.clone(), a)) && !before_chars.contains(&(was.clone(), a))).collect();
                }
                let role = role_of(name);
                if target.is_some_and(|t| role != t) { continue }
                let guard = rules.guard(original_para, &role, &old, owned);
                if guard != Guard::None {
                    if main {
                        if guard == Guard::Kept && rules.configured.contains_key(&role) {
                            result.kept.push(i + 1);
                        }
                        result.frozen.insert(i + 1);
                        frozen_end = old_p.range().end;
                    }
                    continue;
                }
                if original_para.is_some_and(|p| !p.is_empty()) && rules.configured.contains_key(&role) {
                    result.styled += 1;
                }
                // Word 会把带分节符的末行也撑满。每个字符按一字宽，另留两字余量。
                if role == "body" && spec.body.align.as_deref() == Some("both") && !owned
                    && let Some(p) = original_para.filter(|p| !p.is_empty() && !p.in_table && !p.in_textbox
                        && !p.math && !p.figure && !p.numbered && !p.text.contains(['\t', '\n']))
                    && let Some(section) = new.slots[0].and_then(|pr| word(pr, "sectPr"))
                    && !new_p.descendants().any(|n| n.has_tag_name((NS_W, "tab")) || n.has_tag_name((NS_W, "br")))
                    && word(section, "cols").and_then(|c| c.attribute((NS_W, "num"))).is_none_or(|v| v == "1")
                {
                    let width = word(section, "pgSz").and_then(|n| n.attribute((NS_W, "w")))
                        .and_then(|v| v.parse::<i64>().ok()).unwrap_or(outline.sections[p.section - 1].width_twips);
                    let margin = word(section, "pgMar");
                    let side = |key, fallback| margin.and_then(|n| n.attribute((NS_W, key)))
                        .and_then(|v| v.parse::<i64>().ok()).unwrap_or(fallback);
                    let available = width - side("left", 1800) - side("right", 1800) - side("gutter", 0);
                    let size = spec.body.size_pt.unwrap_or(DEFAULT_BODY_PT);
                    let indent = spec.body.first_line_indent_chars.unwrap_or(2.0).max(0.0);
                    if (p.text.chars().count() as f64 + indent + 2.0) * size * 20.0 <= available as f64 {
                        edit.left = true;
                        result.section_left.insert(at + 1);
                    }
                }
                let tight_para = main && tight.contains(&(at + 1));
                // 段落属性和段落标记：只去掉原稿带来、引擎没动过的值
                for slot in 0..2 {
                    for (element, attr) in tracked(slot).filter(|(e, _)| !(owned && slot == 0 && ENGINE_ELEMENTS.contains(e))) {
                        let engine_set = slot == 0 && tight_para && element == "spacing" && TIGHT.contains(&attr);
                        let was = value(old.slots[slot], element, attr);
                        if !engine_set && was.is_some() && was == value(new.slots[slot], element, attr) && rules.clearable(&role, slot, element, attr, was) {
                            edit.clear.push((slot, element, attr));
                        }
                    }
                }
                if edit.clear.iter().any(|c| c.0 == 0 && matches!(c.2, "firstLine" | "hanging")) {
                    edit.zero_chars.clear();
                }
                // run：按文字对齐，输出里的这个 run 对应的原稿 run 都带着同一个值才算旧覆盖
                let map = align_runs(&old.texts, &new.texts, owned);
                let mut sources = vec![Vec::new(); new.texts.len()];
                for (k, targets) in map.iter().enumerate() {
                    for &j in targets.iter().flatten() {
                        sources[j].push(k);
                    }
                }
                for (j, from) in sources.iter().enumerate().filter(|(_, from)| !from.is_empty()) {
                    let slot = j + 2;
                    for (element, attr) in tracked(slot) {
                        let now = value(new.slots[slot], element, attr);
                        if now.is_some() && from.iter().all(|&k| value(old.slots[k + 2], element, attr) == now) && rules.clearable(&role, slot, element, attr, now) {
                            edit.clear.push((slot, element, attr));
                        }
                    }
                }
                result.paragraphs_cleaned += usize::from(edit.clear.iter().any(|c| c.0 < 2));
                let mut runs: Vec<usize> = edit.clear.iter().map(|c| c.0).filter(|&s| s >= 2).collect();
                runs.dedup();
                result.runs_cleaned += runs.len();
                edits[at] = edit;
            }
            if edits.iter().any(|e| e.left || e.restyle.is_some() || !e.clear.is_empty() || !e.zero_chars.is_empty()) {
                let mut doc = xml::parse(&after_xml).map_err(|e| e.to_string())?;
                if let Some(w) = doc.prefix_of(NS_W) {
                    let m = doc.prefix_of(NS_M);
                    // 段落按文档顺序，与 roxmltree 的 descendants 一致
                    edit_paras(&mut doc.root, &w, m.as_deref(), &mut edits.iter());
                    after.set(&path, doc.to_xml().into_bytes());
                }
            }
            result.stories.push((path, target));
        }
        Ok(result)
    }

    /// 从写出的包独立读回，不看应用时去掉了哪些：按规范重新判断每段每个直接属性能不能去掉。
    /// 不能去掉的（规范没规定的、整段不动的段落上的）没了或变了报丢失；能去掉的还在算残留；run 对不上的报未核对。
    pub fn verify(&self, original: &Package, after: &Package) -> Result<(Vec<Problem>, Check, usize), String> {
        let rules = &self.rules;
        let outline = outline::read(original).map_err(|e| e.to_string())?;
        let tight = rules.tight(&self.tight_levels, after)?;
        let owned = if self.equations { engine_owned(original, &outline, &rules.plan)? } else { BTreeSet::new() };
        let (before_names, after_names) = (style_names(original)?, style_names(after)?);
        let mut problems = Vec::new();
        let mut left = 0;
        let mut unchecked = Vec::new();
        for (path, target) in &self.stories {
            let problem = |detail: String| Problem { part: path.clone(), kind: "段落直接格式".into(), detail };
            let before_xml = original.get_str(path).map_err(|e| e.to_string())?;
            let after_xml = after.get_str(path).map_err(|e| e.to_string())?;
            let before_doc = Document::parse(&before_xml).map_err(|e| e.to_string())?;
            let after_doc = Document::parse(&after_xml).map_err(|e| e.to_string())?;
            let Ok((pairs, _)) = story_paragraphs(path, &before_doc, &after_doc, &self.map) else {
                problems.push(problem("段落数改变".into()));
                continue;
            };
            let main = path == "word/document.xml";
            for &Pair { old: i, new: at, old_p, new_p } in &pairs {
                let separator = self.separators.of(old_p);
                let owned = main && owned.contains(&i);
                // 引擎重写了对齐、缩进的段
                let rewritten = if owned { ENGINE_ELEMENTS } else if separator == Some(true) { &["ind"][..] } else { &[] };
                let (old, new) = (para_props(old_p), para_props(new_p));
                let original_para = main.then(|| outline.paragraphs.get(i)).flatten();
                let name = style_of(&after_names, pstyle(new.slots[0]));
                // 图文同段：不能套图片样式；计划没明文改它的样式就该是原来的样式
                if let Some(p) = original_para.filter(|p| p.figure && p.chars() > 0 && !p.in_table) {
                    let old_name = style_of(&before_names, pstyle(old.slots[0]));
                    if !is_figure(old_name) {
                        let figure_problem = |detail: String| Problem { part: path.clone(), kind: "图文同段".into(), detail };
                        if is_figure(name) {
                            problems.push(figure_problem(format!("第 {} 段仍套用了图片样式", i + 1)));
                        } else if !rules.plan_restyles(&p.text, old_name, &after_names) && pstyle(new.slots[0]) != pstyle(old.slots[0]) {
                            problems.push(figure_problem(format!("第 {} 段的样式没有退回原来的", i + 1)));
                        }
                    }
                }
                let role = role_of(name);
                let free = target.is_none_or(|t| t == role) && !(main && self.frozen.contains(&(i + 1)))
                    && separator.is_none() && rules.guard(original_para, &role, &old, owned) == Guard::None;
                let tight_para = main && tight.contains(&(at + 1));
                let short_end = main && self.section_left.contains(&(at + 1));
                if short_end && (value(new.slots[0], "jc", "val") != Some("left")
                    || new.slots[0].and_then(|pr| word(pr, "sectPr")).is_none()) {
                    problems.push(problem(format!("第 {} 段分节符前的短段未左对齐", i + 1)));
                }
                let mut compare = |old_slot: usize, new_slot: usize, place: String| {
                    let elements = if old_slot == 0 { PARA_ELEMENTS } else { RUN_ELEMENTS };
                    for &element in elements.iter().filter(|e| !(old_slot == 0 && rewritten.contains(e))) {
                        if short_end && old_slot == 0 && element == "jc" { continue }
                        let Some(old_el) = old.slots[old_slot].and_then(|p| word(p, element)) else { continue };
                        let new_el = new.slots[new_slot].and_then(|p| word(p, element));
                        let mut lost = false;
                        for a in old_el.attributes() {
                            let now = new_el.and_then(|n| match a.namespace() {
                                Some(ns) => n.attribute((ns, a.name())),
                                None => n.attribute(a.name()),
                            });
                            let in_w = a.namespace() == Some(NS_W);
                            if in_w && old_slot == 0 && tight_para && element == "spacing" && TIGHT.contains(&a.name()) {
                                continue;
                            }
                            if in_w && free && rules.clearable(&role, old_slot, element, a.name(), Some(a.value())) {
                                left += usize::from(now == Some(a.value()));
                            } else {
                                lost |= now != Some(a.value());
                            }
                        }
                        if lost {
                            problems.push(problem(format!("第 {} 段{place}的 {element} 丢失或改变", i + 1)));
                        }
                    }
                };
                compare(0, 0, String::new());
                compare(1, 1, "段落标记".into());
                let map = align_runs(&old.texts, &new.texts, owned);
                let mut unaligned = false;
                for (k, targets) in map.iter().enumerate() {
                    let old_slot = k + 2;
                    match targets {
                        Some(targets) => {
                            for &j in targets {
                                compare(old_slot, j + 2, format!("第 {} 个 run ", k + 1));
                            }
                        }
                        None => {
                            let Some(props) = old.slots[old_slot] else { continue };
                            // 引擎只删掉画线的 run，分隔段里的其他文字仍要核对。
                            let removed = separator == Some(true) && props.parent().is_some_and(|r| word(r, "separator").is_some() || word(r, "continuationSeparator").is_some());
                            unaligned |= !removed && RUN_ELEMENTS.iter().any(|e| word(props, e).is_some());
                        }
                    }
                }
                if unaligned {
                    unchecked.push(if main { format!("¶{}", i + 1) } else { format!("{path} ¶{}", i + 1) });
                }
            }
        }
        let mut detail = format!("残留 {left} 处");
        if !unchecked.is_empty() {
            let shown = unchecked.iter().take(10).cloned().collect::<Vec<_>>().join("、");
            let more = if unchecked.len() > 10 { format!(" 等 {} 段", unchecked.len()) } else { String::new() };
            detail.push_str(&format!("；排版前后 run 对不上、未核对：{shown}{more}"));
        }
        let ok = left == 0;
        Ok((problems, Check { item: "直接格式：规范规定的属性无旧覆盖".into(), ok, detail }, unchecked.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::align_runs;

    fn texts(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn runs_align_by_text_when_counts_differ() {
        // 一样：逐个对
        assert_eq!(align_runs(&texts(&["甲", "乙"]), &texts(&["甲", "乙"]), false), vec![Some(vec![0]), Some(vec![1])]);
        // 拆开：原稿一个 run 对到两个
        assert_eq!(align_runs(&texts(&["甲乙", "丙"]), &texts(&["甲", "乙", "丙"]), false), vec![Some(vec![0, 1]), Some(vec![2])]);
        // 并起来：两个原稿 run 对到同一个；没内容的 run 不用管
        assert_eq!(align_runs(&texts(&["甲", "", "乙"]), &texts(&["甲乙"]), false), vec![Some(vec![0]), Some(vec![]), Some(vec![0])]);
        // 引擎插了 run：按内容对，插进来的不算
        assert_eq!(align_runs(&texts(&["公式", "\t"]), &texts(&["公式", "\t", "（1）"]), false), vec![Some(vec![0]), Some(vec![1])]);
        // 文字改了：对不上
        assert_eq!(align_runs(&texts(&["甲", "乙"]), &texts(&["甲", "丁"]), false), vec![Some(vec![0]), None]);
        // 编号公式：引擎删了空白、加了制表符
        assert_eq!(align_runs(&texts(&["   ", "  （1）"]), &texts(&["\t", "\t", "（1）"]), true), vec![Some(vec![]), Some(vec![2])]);
        assert_eq!(align_runs(&texts(&["  （1）"]), &texts(&["（1）"]), false), vec![None]);
    }
}
