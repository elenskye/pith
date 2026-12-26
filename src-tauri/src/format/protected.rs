//! 引擎只接受整节保护。把零散的保护段按原顺序放进临时的一节，
//! 交给引擎冻结样式差值。核对时从成品重新取段，走引擎独立的外观核对。
use std::collections::BTreeSet;

use engine_word::para_map::ParaMap;
use engine_word::{NS_W, format, package::Package, plan::Plan, spec::Spec, verify, xml};
use roxmltree::Document;

const MAIN: &str = "word/document.xml";

/// 段号从 1 起。只取最外层段落，里面的文本框随整段走。
fn selected(pkg: &Package, keep: &BTreeSet<usize>) -> Result<Package, String> {
    let text = pkg.get_str(MAIN).map_err(|e| e.to_string())?;
    let doc = Document::parse(&text).map_err(|e| e.to_string())?;
    let mut part = xml::parse(&text).map_err(|e| e.to_string())?;
    let w = part.prefix_of(NS_W).ok_or("正文缺少 Word 命名空间。")?;
    let body = part.root.child_mut(&format!("{w}:body")).ok_or("缺少正文。")?;
    body.children.clear();
    for (i, p) in doc.descendants().filter(|p| p.has_tag_name((NS_W, "p"))).enumerate() {
        if !keep.contains(&(i + 1)) || p.ancestors().skip(1).any(|a| a.has_tag_name((NS_W, "p"))) {
            continue;
        }
        let mut para = xml::parse(&text[p.range()]).map_err(|e| e.to_string())?.root;
        if let Some(pp) = para.child_mut(&format!("{w}:pPr")) {
            pp.remove_children(&format!("{w}:sectPr"));
        }
        body.children.push(xml::Node::El(para));
    }
    body.children.push(xml::Node::El(xml::El::new(format!("{w}:sectPr"))));
    let mut copy = pkg.clone();
    copy.set(MAIN, part.to_xml().into_bytes());
    Ok(copy)
}

pub(super) fn restore(before: &Package, after: &mut Package, keep: &BTreeSet<usize>, map: &ParaMap, plan: &Plan, spec: &Spec) -> Result<(), String> {
    if keep.is_empty() && plan.protect_sections.is_empty() {
        return Ok(());
    }
    let text = after.get_str(MAIN).map_err(|e| e.to_string())?;
    let mut doc = xml::parse(&text).map_err(|e| e.to_string())?;
    let w = doc.prefix_of(NS_W).ok_or("正文缺少 Word 命名空间。")?;
    let kept: BTreeSet<_> = keep.iter().copied().filter(|&i| map.old_to_new(i).is_some()).collect();
    let mut frozen = selected(before, &kept)?;
    if !kept.is_empty() {
        let mut freeze = plan.clone();
        freeze.layout = Default::default();
        freeze.protect_sections = vec![1];
        let mut styles = spec.clone();
        styles.structure = Default::default();
        styles.page = Default::default();
        format::apply_with_plan(&mut frozen, &styles, &freeze).map_err(|e| e.to_string())?;
    }
    let source = xml::parse(&frozen.get_str(MAIN).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let body = format!("{w}:body");
    let mut paras = source.root.child(&body).ok_or("缺少正文。")?.els().filter(|e| e.local() == "p");
    let sect = format!("{w}:sectPr");
    let ppr = format!("{w}:pPr");
    let p_tag = format!("{w}:p");
    let mut index = 0;
    let mut stack = vec![&mut doc.root];
    while let Some(el) = stack.pop() {
        if el.name == p_tag {
            index += 1;
            if map.new_to_old(index).is_some_and(|i| kept.contains(&i)) {
                let boundary = el.child_mut(&ppr).and_then(|pp| pp.child(&sect)).cloned();
                let mut para = paras.next().ok_or("保留段落与原稿对不上。")?.clone();
                // 目录链接指向引擎加在标题首尾的书签，恢复外观时也要留下。
                if spec.structure.toc.is_some()
                    && let Some(mark) = el.els().find(|e| e.local() == "bookmarkStart"
                        && e.attr(&format!("{w}:name")).is_some_and(|name| name.starts_with("_Toc")))
                    && !para.els().any(|e| e.attr(&format!("{w}:name")) == mark.attr(&format!("{w}:name")) && e.local() == "bookmarkStart")
                    && let Some(end) = el.els().find(|e| e.local() == "bookmarkEnd" && e.attr(&format!("{w}:id")) == mark.attr(&format!("{w}:id")))
                {
                    let at = usize::from(para.child(&ppr).is_some());
                    para.children.insert(at, xml::Node::El(mark.clone()));
                    para.children.push(xml::Node::El(end.clone()));
                }
                *el = para;
                if let Some(s) = boundary {
                    el.ensure_child(&ppr, &w, &["pPr"]).put_child(s, &w, engine_word::structure::P_ORDER);
                }
            }
        }
        stack.extend(el.children.iter_mut().rev().filter_map(|node| match node {
            xml::Node::El(child) if child.local() != "pPrChange" => Some(child),
            _ => None,
        }));
    }
    if paras.next().is_some() {
        return Err("保留段落与原稿对不上。".into());
    }
    // 页眉、页码可能在前面加分节符。按原来的分节符所在段找，不能按输出节号猜。
    if !plan.protect_sections.is_empty() {
        let old_text = before.get_str(MAIN).map_err(|e| e.to_string())?;
        let old = xml::parse(&old_text).map_err(|e| e.to_string())?;
        let old_body = old.root.child(&body).ok_or("缺少正文。")?;
        let new_body = doc.root.child_mut(&body).ok_or("缺少正文。")?;
        // 分节符只在正文顶层段上，段号还要数进表格、文本框和目录里的段。
        let tree = Document::parse(&text).map_err(|e| e.to_string())?;
        let top = tree.descendants().filter(|p| p.has_tag_name((NS_W, "p"))).enumerate()
            .filter(|(_, p)| p.parent().is_some_and(|n| n.has_tag_name((NS_W, "body"))))
            .map(|(i, _)| i + 1);
        let original = Document::parse(&old_text).map_err(|e| e.to_string())?;
        let old_top = original.descendants().filter(|p| p.has_tag_name((NS_W, "p"))).enumerate()
            .filter(|(_, p)| p.parent().is_some_and(|n| n.has_tag_name((NS_W, "body"))));
        let mut old_paras = old_top.zip(old_body.els().filter(|e| e.name == p_tag))
            .filter_map(|((i, _), p)| map.old_to_new(i + 1).map(|n| (n, p)));
        let mut section = 1;
        for (n, b) in top.zip(new_body.els_mut().filter(|e| e.name == p_tag)) {
            if map.inserted(n) {
                continue;
            }
            let (j, a) = old_paras.next().ok_or("分节段落与原稿对不上。")?;
            if n != j {
                return Err("分节符所在段与原稿对不上。".into());
            }
            if let Some(original) = a.child(&ppr).and_then(|pp| pp.child(&sect)) {
                if plan.is_protected(section) {
                    let pp = b.ensure_child(&ppr, &w, &["pPr"]);
                    pp.put_child(original.clone(), &w, engine_word::structure::P_ORDER);
                }
                section += 1;
            } else if plan.is_protected(section) && let Some(pp) = b.child_mut(&ppr) {
                pp.remove_children(&sect);
            }
        }
        if plan.is_protected(section) {
            new_body.remove_children(&sect);
            if let Some(last) = old_body.child(&sect) {
                new_body.children.push(xml::Node::El(last.clone()));
            }
        }
    }
    after.set(MAIN, doc.to_xml().into_bytes());
    Ok(())
}

pub(super) fn verify(before: &Package, after: &Package, keep: &BTreeSet<usize>, map: &ParaMap) -> Result<Vec<verify::Problem>, String> {
    if keep.is_empty() {
        return Ok(Vec::new());
    }
    let mut plan = Plan::default();
    plan.protect_sections.push(1);
    let numbers: Vec<_> = keep.iter().copied().filter(|&i| map.old_to_new(i).is_some()).collect();
    let old = numbers.iter().copied().collect();
    let new = numbers.iter().filter_map(|&i| map.old_to_new(i)).collect();
    let mut issues = verify::check_protected(&selected(before, &old)?, &selected(after, &new)?, &plan).map_err(|e| e.to_string())?;
    for issue in &mut issues {
        if let Some((_, tail)) = issue.detail.split_once("节第 ")
            && let Some((n, detail)) = tail.split_once(" 个受保护段落")
            && let Ok(i) = n.parse::<usize>()
            && let Some(number) = numbers.get(i.saturating_sub(1))
        {
            issue.detail = format!("¶{number}{detail}");
        }
    }
    Ok(issues)
}
