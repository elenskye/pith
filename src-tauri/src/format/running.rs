//! 核对每节实际引用的页眉页脚。旧部件即使已经不用，也会留在包里。
use engine_word::structure::P_ORDER;
use engine_word::{
    NS_R, NS_W,
    package::{Package, relationships},
    verify, xml,
};
use roxmltree::Document;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Clone)]
pub(super) struct Story {
    path: String,
    text: String,
    fields: Vec<String>,
    borders: Vec<Option<bool>>,
    active: bool,
}

type Sections = Vec<BTreeMap<(&'static str, String), Story>>;

pub(super) fn read(pkg: &Package) -> Result<Sections, String> {
    let paths: BTreeMap<_, _> = relationships(pkg, "word/_rels/document.xml.rels")
        .into_iter()
        .filter(|(_, ty, _, mode)| {
            mode != "External" && (ty.ends_with("/header") || ty.ends_with("/footer"))
        })
        .map(|(id, _, target, _)| {
            (
                id,
                if let Some(path) = target.strip_prefix('/') {
                    path.into()
                } else {
                    format!("word/{target}")
                },
            )
        })
        .collect();
    let src = pkg
        .get_str("word/document.xml")
        .map_err(|e| e.to_string())?;
    let doc = Document::parse(&src).map_err(|e| e.to_string())?;
    let settings = pkg.get_str("word/settings.xml").unwrap_or_default();
    let duplex = Document::parse(&settings).is_ok_and(|d| {
        d.root_element().children().any(|n| {
            n.has_tag_name((NS_W, "evenAndOddHeaders"))
                && !matches!(n.attribute((NS_W, "val")), Some("0" | "false" | "off"))
        })
    });
    // Word 默认把横线放在 Header 样式上。显式 nil 优先于继承的边框。
    let styles = pkg.get_str("word/styles.xml").unwrap_or_default();
    let style_doc = Document::parse(&styles).ok();
    let mut style_rules = BTreeMap::new();
    if let Some(styles) = &style_doc {
        for style in styles
            .root_element()
            .children()
            .filter(|n| n.has_tag_name((NS_W, "style")))
        {
            let Some(id) = style.attribute((NS_W, "styleId")) else {
                continue;
            };
            let base = style
                .children()
                .find(|n| n.has_tag_name((NS_W, "basedOn")))
                .and_then(|n| n.attribute((NS_W, "val")));
            let border = style
                .children()
                .find(|n| n.has_tag_name((NS_W, "pPr")))
                .and_then(|pr| pr.children().find(|n| n.has_tag_name((NS_W, "pBdr"))))
                .and_then(|b| b.children().find(|n| n.has_tag_name((NS_W, "bottom"))))
                .and_then(|b| b.attribute((NS_W, "val")));
            style_rules.insert(id, (base, border));
        }
    }
    let mut current: BTreeMap<(&str, String), Story> = BTreeMap::new();
    let mut sections = Vec::new();
    for sect in doc.descendants().filter(|n| {
        n.has_tag_name((NS_W, "sectPr"))
            && n.parent()
                .is_some_and(|p| p.has_tag_name((NS_W, "body")) || p.has_tag_name((NS_W, "pPr")))
    }) {
        for reference in sect.children().filter(|n| n.is_element()) {
            let kind = match reference.tag_name().name() {
                "headerReference" => "页眉",
                "footerReference" => "页脚",
                _ => continue,
            };
            let side = reference.attribute((NS_W, "type")).unwrap_or("default");
            let mut s = Story::default();
            if let Some(path) = reference
                .attribute((NS_R, "id"))
                .and_then(|id| paths.get(id))
                && let Ok(src) = pkg.get_str(path)
            {
                let story = verify::story_of(&src).map_err(|e| e.to_string())?;
                s.path = path.clone();
                s.text = story.text;
                s.fields = story.field_codes;
                let part = Document::parse(&src).map_err(|e| e.to_string())?;
                for p in part.descendants().filter(|n| n.has_tag_name((NS_W, "p"))) {
                    if !p.descendants().any(|n| {
                        (n.has_tag_name((NS_W, "t")) && !n.text().unwrap_or("").trim().is_empty())
                            || n.has_tag_name((NS_W, "instrText"))
                            || n.has_tag_name((NS_W, "fldSimple"))
                    }) {
                        continue;
                    }
                    let mut node = Some(p);
                    for tag in ["pPr", "pBdr", "bottom"] {
                        node = node.and_then(|parent| {
                            parent.children().find(|n| n.has_tag_name((NS_W, tag)))
                        });
                    }
                    let mut val = node.and_then(|n| n.attribute((NS_W, "val")));
                    let mut style = p
                        .children()
                        .find(|n| n.has_tag_name((NS_W, "pPr")))
                        .and_then(|pr| pr.children().find(|n| n.has_tag_name((NS_W, "pStyle"))))
                        .and_then(|n| n.attribute((NS_W, "val")));
                    for _ in 0..style_rules.len() {
                        if val.is_some() {
                            break;
                        }
                        let Some(&(base, border)) = style.and_then(|id| style_rules.get(id)) else {
                            break;
                        };
                        val = border;
                        style = base;
                    }
                    s.borders.push(val.map(|v| !matches!(v, "none" | "nil")));
                }
            }
            current.insert((kind, side.into()), s);
        }
        let first = sect.children().any(|n| {
            n.has_tag_name((NS_W, "titlePg"))
                && !matches!(n.attribute((NS_W, "val")), Some("0" | "false" | "off"))
        });
        for ((_, side), story) in &mut current {
            story.active = match side.as_str() {
                "first" => first,
                "even" => duplex,
                _ => true,
            };
        }
        sections.push(current.clone());
    }
    Ok(sections)
}

/// 只有页码的页脚（「3」「- 3 -」「第 3 页 共 9 页」）按规范重排，不算原稿的内容
fn only_page_number(s: &Story) -> bool {
    let number = |code: &String| {
        let word = code.split_whitespace().next().unwrap_or("").to_uppercase();
        matches!(word.as_str(), "PAGE" | "NUMPAGES" | "SECTIONPAGES")
    };
    let rest = |c: char| {
        !(c.is_ascii_digit()
            || c.is_whitespace()
            || c.is_ascii_punctuation()
            || "ivxlcdmIVXLCDM第页共—–·－／ⅠⅡⅢⅣⅤⅥⅦⅧⅨⅩ".contains(c))
    };
    !s.path.is_empty() && s.fields.iter().all(number) && !s.text.contains(rest)
}

pub(super) fn needs_original_footer(sections: &Sections, keep_header: bool) -> bool {
    sections.iter().flatten().any(|(&(kind, ref side), s)| {
        // 生成页码也会清掉「首页不同」，并重设全局奇偶页开关：留着的首页、偶数页页眉就丢了
        let special = keep_header && side != "default" && s.active;
        let filled = !s.text.trim().is_empty() || !s.fields.is_empty();
        (kind == "页脚" && (s.path.is_empty() || filled) && !only_page_number(s))
            || (special && kind == "页眉" && (s.path.is_empty() || filled))
    })
}

pub(super) fn rule(
    pkg: &mut Package,
    sections: &Sections,
    want: bool,
    plan: &engine_word::plan::Plan,
) -> Result<BTreeSet<String>, String> {
    let mut changed_parts = BTreeSet::new();
    let shared: BTreeSet<_> = sections
        .iter()
        .enumerate()
        .filter(|(i, _)| plan.is_protected(i + 1))
        .flat_map(|(_, sec)| sec.values().map(|s| &s.path))
        .collect();
    for (i, section) in sections.iter().enumerate() {
        for (&(kind, _), s) in section {
            if kind != "页眉"
                || !s.active
                || s.borders.is_empty()
                || changed_parts.contains(&s.path)
                || shared.contains(&s.path)
                || plan.is_protected(i + 1)
            {
                continue;
            }
            if s.borders.iter().all(|b| b.unwrap_or(false) == want) {
                continue;
            }
            let mut doc = xml::parse(&pkg.get_str(&s.path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            let w = doc.prefix_of(NS_W).ok_or("页眉缺少命名空间")?;
            // 表格、内容控件内的边框不一定是页眉横线。
            let mut changed = false;
            for p in doc.root.els_mut().filter(|e| e.local() == "p") {
                if !p.has_descendant(&|n| {
                    matches!(n.local(), "instrText" | "fldSimple")
                        || (n.local() == "t"
                            && n.children
                                .iter()
                                .any(|c| matches!(c,xml::Node::Raw(t) if !t.trim().is_empty())))
                }) {
                    continue;
                }
                let pr = p.ensure_child(&format!("{w}:pPr"), &w, &["pPr"]);
                let borders = pr.ensure_child(&format!("{w}:pBdr"), &w, P_ORDER);
                let name = format!("{w}:bottom");
                let val = format!("{w}:val");
                if let Some(v) = borders.child(&name).and_then(|b| b.attr(&val))
                    && want != matches!(v, "nil" | "none")
                {
                    continue;
                }
                let mut bottom =
                    xml::El::new(name).with_attr(&val, if want { "single" } else { "nil" });
                if want {
                    bottom.set_attr(&format!("{w}:sz"), "4");
                    bottom.set_attr(&format!("{w}:color"), "auto");
                }
                borders.put_child(
                    bottom,
                    &w,
                    &["top", "left", "bottom", "right", "between", "bar"],
                );
                changed = true;
            }
            if changed {
                pkg.set(&s.path, doc.to_xml().into_bytes());
                changed_parts.insert(s.path.clone());
            }
        }
    }
    Ok(changed_parts)
}

pub(super) fn check(
    before: &Sections,
    after: &Sections,
    mapping: &BTreeMap<usize, usize>,
    protected: &BTreeMap<usize, usize>,
    keep_header: bool,
    keep_footer: bool,
) -> Vec<verify::Problem> {
    let mut problems = vec![];
    for (&new, &old) in mapping {
        let Some(section) = before.get(old - 1) else {
            continue;
        };
        for (key, s) in section {
            let &(kind, ref side) = key;
            let keep = if kind == "页眉" {
                keep_header
            } else {
                keep_footer
            };
            if (!protected.contains_key(&new) && !keep)
                || (s.text.trim().is_empty() && s.fields.is_empty())
            {
                continue;
            }
            let got = after.get(new - 1).and_then(|sec| sec.get(key));
            if !got.is_some_and(|a| {
                a.text == s.text && a.fields == s.fields && (!s.active || a.active)
            }) {
                problems.push(verify::Problem {
                    part: s.path.clone(),
                    kind: format!("{kind}内容丢失或改变"),
                    detail: format!("第 {new} 节 {side} 的{kind}与原稿第 {old} 节不符"),
                });
            }
        }
    }
    problems
}

pub(super) fn matches_rule(
    sections: &Sections,
    want: bool,
    protected: &BTreeMap<usize, usize>,
) -> bool {
    let mut found = false;
    for (i, sec) in sections.iter().enumerate() {
        if protected.contains_key(&(i + 1)) {
            continue;
        }
        for (&(kind, _), s) in sec {
            if kind != "页眉" || !s.active || s.borders.is_empty() {
                continue;
            }
            found = true;
            if s.borders.iter().any(|b| b.unwrap_or(false) != want) {
                return false;
            }
        }
    }
    found || !want
}
