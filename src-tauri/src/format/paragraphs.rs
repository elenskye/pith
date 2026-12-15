//! 段落和 run 上的直接格式：规范没规定的属性不改。
//!
//! 引擎 1.4 的 `direct_formatting` 是总开关：开着会把所有段落的直接对齐、行距、缩进和 run 的直接字体、
//! 字号、颜色一起删掉（封面居中、批准页居右就是这样丢的）。Pith 把总开关关掉，排完以后按段落套上的
//! 角色逐个属性处理：规范给这个角色规定了的属性，去掉原稿上留下的旧覆盖，让样式生效；没规定的原样保留。
//! 引擎自己写进去的值（紧跟上级标题的段前 0 等）不算旧覆盖，不动。
//! 封面（计划的前置部分之前）、受保护的节、正文里原稿直接居中或居右的段落（题名、署名）整段不动。
//! 图片和文字在同一段的不按图排（引擎会给它套居中、单倍行距的图片样式），退回正文并列为人工核对。
use std::collections::{BTreeMap, BTreeSet};

use engine_word::format::{FIGURE_STYLE, TABLE_TEXT_STYLE};
use engine_word::outline::{self, Outline};
use engine_word::package::{Package, story_parts};
use engine_word::plan::Plan;
use engine_word::spec::same_font;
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
const RUN_ELEMENTS: &[&str] = &["rFonts", "sz", "szCs", "color"];
/// 引擎给紧跟上级标题的标题写的段前
const TIGHT: &[&str] = &["before", "beforeLines", "beforeAutospacing"];

fn word<'a, 's>(node: Node<'a, 's>, name: &str) -> Option<Node<'a, 's>> {
    node.children().find(|n| n.has_tag_name((NS_W, name)))
}

fn paragraphs<'a, 's>(doc: &'a Document<'s>) -> Vec<Node<'a, 's>> {
    doc.descendants().filter(|n| n.has_tag_name((NS_W, "p"))).collect()
}

/// 段落的槽位：0 是段落属性，1 是段落标记的 run 属性，2 起是这段自己的各个 run（不含嵌套段落和公式里的）
fn slots<'a, 's>(p: Node<'a, 's>) -> Vec<Option<Node<'a, 's>>> {
    fn walk<'a, 's>(n: Node<'a, 's>, out: &mut Vec<Option<Node<'a, 's>>>) {
        for c in n.children().filter(Node::is_element) {
            if c.tag_name().namespace() == Some(NS_M) || c.has_tag_name((NS_W, "p")) || c.has_tag_name((NS_W, "pPr")) {
                continue;
            }
            if c.has_tag_name((NS_W, "r")) {
                out.push(word(c, "rPr"));
            } else {
                walk(c, out);
            }
        }
    }
    let ppr = word(p, "pPr");
    let mut out = vec![ppr, ppr.and_then(|pp| word(pp, "rPr"))];
    walk(p, &mut out);
    out
}

fn value<'a>(props: Option<Node<'a, '_>>, element: &str, attr: &str) -> Option<&'a str> {
    props.and_then(|p| word(p, element)).and_then(|e| e.attribute((NS_W, attr)))
}

#[derive(Default)]
struct Edit {
    figure_to_body: bool,
    tight: bool,
    /// 排版前后这段的 run 数一致，才逐个 run 核对
    runs_aligned: bool,
    /// 要去掉的旧覆盖：（槽位, 元素, 特性）
    clear: Vec<(usize, &'static str, &'static str)>,
}

impl Edit {
    fn clears(&self, slot: usize, element: &str, attr: &str) -> bool {
        self.clear.iter().any(|&(s, e, a)| s == slot && e == element && a == attr)
    }
}

struct Story {
    path: String,
    edits: Vec<Edit>,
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

/// 依次交出这段自己的 run（顺序与 [`slots`] 一致）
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
            if edit.figure_to_body {
                ppr.remove_children(&format!("{w}:pStyle"));
            }
            strip(ppr, w, 0, edit);
            if let Some(mark) = ppr.child_mut(&format!("{w}:rPr")) {
                strip(mark, w, 1, edit);
            }
        }
        if edit.runs_aligned {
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
    stories: Vec<Story>,
    /// 图片和文字在同一段的段号（正文），不按图处理，列为人工核对
    pub mixed: Vec<usize>,
    pub figure_styles_reverted: usize,
    /// 去掉了旧覆盖的段落（段落属性或段落标记）和 run 个数
    pub paragraphs_cleaned: usize,
    pub runs_cleaned: usize,
    /// 原稿直接居中、居右而整段留着的段号（正文）
    pub kept: Vec<usize>,
}

impl DirectFormatting {
    /// `after` 是引擎（总开关关着）排好的包；就地去掉规范规定了的属性上的旧覆盖。
    pub fn apply(original: &Package, after: &mut Package, outline: &Outline, plan: &Plan, assembled: &Assembled) -> Result<Self, String> {
        let mut configured: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for line in assembled.lines.iter().filter(|l| l.requirement.is_some()) {
            let prop = if line.prop == "line_spacing_exact" { "line_spacing" } else { line.prop.as_str() };
            configured.entry(target_key(&line.target)).or_default().insert(prop);
        }
        let aligned: BTreeMap<String, &str> = assembled.lines.iter()
            .filter(|l| l.requirement.is_some() && l.prop == "align")
            .map(|l| (target_key(&l.target), l.value.as_str()))
            .collect();
        let keep_fonts = &assembled.spec.direct_formatting.keep_fonts;
        let cover_end = plan.layout.front_start.as_ref().map_or(0, |a| a.paragraph);
        let tight: BTreeSet<usize> = if assembled.spec.structure.tight_headings.is_empty() {
            BTreeSet::new()
        } else {
            let o = outline::read(after).map_err(|e| e.to_string())?;
            engine_word::structure::tight_heading_paragraphs(&o, plan, &assembled.spec.structure.tight_headings).into_iter().collect()
        };
        let styles_xml = after.get_str("word/styles.xml").map_err(|e| e.to_string())?;
        let styles = Document::parse(&styles_xml).map_err(|e| e.to_string())?;
        let style_names: BTreeMap<_, _> = styles.descendants().filter(|n| n.has_tag_name((NS_W, "style")))
            .filter_map(|n| Some((n.attribute((NS_W, "styleId"))?, word(n, "name")?.attribute((NS_W, "val"))?.to_ascii_lowercase())))
            .collect();
        let style = |props: Option<Node<'_, '_>>| props.and_then(|p| word(p, "pStyle"))
            .and_then(|s| s.attribute((NS_W, "val")))
            .map(|id| style_names.get(id).map(String::as_str).unwrap_or("")).unwrap_or("normal");
        let mut result = Self { stories: Vec::new(), mixed: Vec::new(), figure_styles_reverted: 0, paragraphs_cleaned: 0, runs_cleaned: 0, kept: Vec::new() };
        let mut parts = story_parts(original);
        parts.sort();
        parts.dedup();
        for path in parts.into_iter().filter(|p| !p.ends_with("comments.xml")) {
            let before_xml = original.get_str(&path).map_err(|e| e.to_string())?;
            let after_xml = after.get_str(&path).map_err(|e| e.to_string())?;
            let before_doc = Document::parse(&before_xml).map_err(|e| e.to_string())?;
            let after_doc = Document::parse(&after_xml).map_err(|e| e.to_string())?;
            let (before, after_paras) = (paragraphs(&before_doc), paragraphs(&after_doc));
            if before.len() != after_paras.len() {
                return Err(format!("{path} 的段落数改变，无法核对直接格式。"));
            }
            let main = path == "word/document.xml";
            let mut edits = Vec::with_capacity(before.len());
            for (i, (&old_p, &new_p)) in before.iter().zip(&after_paras).enumerate() {
                let (old, new) = (slots(old_p), slots(new_p));
                let original_para = main.then(|| outline.paragraphs.get(i)).flatten();
                let mixed = original_para.is_some_and(|p| p.figure && p.chars() > 0);
                if mixed {
                    result.mixed.push(i + 1);
                }
                let mut edit = Edit { tight: main && tight.contains(&(i + 1)), runs_aligned: old.len() == new.len(), ..Edit::default() };
                // 封面（前置部分之前）规范不会规定，直接格式全留
                if original_para.is_some_and(|p| plan.is_protected(p.section) || p.index < cover_end) {
                    edits.push(edit);
                    continue;
                }
                let mut name = style(new[0]);
                if mixed && name.eq_ignore_ascii_case(FIGURE_STYLE.1) && !style(old[0]).eq_ignore_ascii_case(FIGURE_STYLE.1) {
                    edit.figure_to_body = true;
                    result.figure_styles_reverted += 1;
                    name = "normal";
                }
                let role = match name {
                    n if n.eq_ignore_ascii_case(FIGURE_STYLE.1) => "figure".into(),
                    n if n.eq_ignore_ascii_case(TABLE_TEXT_STYLE.1) => "table_text".into(),
                    n if n.starts_with("toc ") => "toc".into(),
                    "footnote text" => "footnote".into(),
                    "header" | "footer" => "header_footer".into(),
                    n => target_key(n),
                };
                let Some(props) = configured.get(&role) else {
                    edits.push(edit);
                    continue;
                };
                // 正文段落原稿却直接居中、居右：是有意排的题名、署名，整段直接格式都留。
                // 计划认成标题、题注等角色的段落照那个角色的规范排。
                let display = |v: &str| matches!(v, "center" | "right" | "end");
                if role == "body" && value(old[0], "jc", "val").is_some_and(display) && !aligned.get(&role).is_some_and(|v| display(v)) {
                    if main {
                        result.kept.push(i + 1);
                    }
                    edits.push(edit);
                    continue;
                }
                // 只去掉原稿带来、引擎没动过的值
                let stale = |slot: usize, element: &str, attr: &str| {
                    value(old[slot], element, attr).is_some_and(|v| value(new[slot], element, attr) == Some(v))
                };
                for &(_, element, attrs) in PARA_PROPS.iter().filter(|p| props.contains(p.0)) {
                    for &attr in attrs {
                        let engine_set = edit.tight && element == "spacing" && TIGHT.contains(&attr);
                        if !engine_set && stale(0, element, attr) {
                            edit.clear.push((0, element, attr));
                        }
                    }
                }
                let run_slots = if edit.runs_aligned { 1..old.len() } else { 1..2 };
                for slot in run_slots {
                    for &(_, element, attrs) in RUN_PROPS.iter().filter(|p| props.contains(p.0)) {
                        for &attr in attrs {
                            // 「关键词：」用黑体这类有意的字体保留
                            let kept = element == "rFonts" && value(old[slot], element, attr).is_some_and(|v| keep_fonts.iter().any(|k| same_font(k, v)));
                            if !kept && stale(slot, element, attr) {
                                edit.clear.push((slot, element, attr));
                            }
                        }
                    }
                }
                result.paragraphs_cleaned += usize::from(edit.clear.iter().any(|c| c.0 < 2));
                let mut runs: Vec<usize> = edit.clear.iter().map(|c| c.0).filter(|&s| s >= 2).collect();
                runs.dedup();
                result.runs_cleaned += runs.len();
                edits.push(edit);
            }
            if edits.iter().any(|e| e.figure_to_body || !e.clear.is_empty()) {
                let mut doc = xml::parse(&after_xml).map_err(|e| e.to_string())?;
                if let Some(w) = doc.prefix_of(NS_W) {
                    let m = doc.prefix_of(NS_M);
                    // 段落按文档顺序，与 roxmltree 的 descendants 一致
                    edit_paras(&mut doc.root, &w, m.as_deref(), &mut edits.iter());
                    after.set(&path, doc.to_xml().into_bytes());
                }
            }
            result.stories.push(Story { path, edits });
        }
        Ok(result)
    }

    /// 从写出的包独立读回：规范没规定的直接属性有没有丢、改；规定了的旧覆盖还剩几处。
    pub fn verify(&self, original: &Package, after: &Package) -> Result<(Vec<Problem>, Check), String> {
        let mut problems = Vec::new();
        let mut left = 0;
        for story in &self.stories {
            let before_xml = original.get_str(&story.path).map_err(|e| e.to_string())?;
            let after_xml = after.get_str(&story.path).map_err(|e| e.to_string())?;
            let before_doc = Document::parse(&before_xml).map_err(|e| e.to_string())?;
            let after_doc = Document::parse(&after_xml).map_err(|e| e.to_string())?;
            let (before, after_paras) = (paragraphs(&before_doc), paragraphs(&after_doc));
            if before.len() != after_paras.len() || before.len() != story.edits.len() {
                problems.push(Problem { part: story.path.clone(), kind: "段落直接格式".into(), detail: "段落数改变".into() });
                continue;
            }
            for (i, ((&old_p, &new_p), edit)) in before.iter().zip(&after_paras).zip(&story.edits).enumerate() {
                let (old, new) = (slots(old_p), slots(new_p));
                let count = if !edit.runs_aligned {
                    2
                } else if old.len() == new.len() {
                    old.len()
                } else {
                    problems.push(Problem { part: story.path.clone(), kind: "段落直接格式".into(), detail: format!("第 {} 段的 run 数改变", i + 1) });
                    2
                };
                for slot in 0..count {
                    let elements = if slot == 0 { PARA_ELEMENTS } else { RUN_ELEMENTS };
                    for &element in elements {
                        let Some(old_el) = old[slot].and_then(|p| word(p, element)) else { continue };
                        let new_el = new[slot].and_then(|p| word(p, element));
                        let mut lost = false;
                        for a in old_el.attributes() {
                            let now = new_el.and_then(|n| match a.namespace() {
                                Some(ns) => n.attribute((ns, a.name())),
                                None => n.attribute(a.name()),
                            });
                            let in_w = a.namespace() == Some(NS_W);
                            if in_w && edit.clears(slot, element, a.name()) {
                                left += usize::from(now == Some(a.value()));
                            } else if !(in_w && slot == 0 && edit.tight && element == "spacing" && TIGHT.contains(&a.name())) {
                                lost |= now != Some(a.value());
                            }
                        }
                        if lost {
                            let place = match slot {
                                0 => String::new(),
                                1 => "段落标记".into(),
                                n => format!("第 {} 个 run ", n - 1),
                            };
                            problems.push(Problem { part: story.path.clone(), kind: "段落直接格式".into(), detail: format!("第 {} 段{place}的 {element} 丢失或改变", i + 1) });
                        }
                    }
                }
                if edit.figure_to_body && new[0].and_then(|p| word(p, "pStyle")).is_some() {
                    problems.push(Problem { part: story.path.clone(), kind: "图文同段".into(), detail: format!("第 {} 段仍套用了图片样式", i + 1) });
                }
            }
        }
        Ok((problems, Check { item: "直接格式：规范规定的属性无旧覆盖".into(), ok: left == 0, detail: format!("残留 {left} 处") }))
    }
}
