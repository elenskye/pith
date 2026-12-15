//! 把填好的前置页接到引擎生成的正文前面。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::ops::Range;

use engine_word::{
    Document, NS_R, NS_W,
    package::{Package, relationships},
    read::ReadOptions,
    xml::{self, El, Node as XmlNode, XmlDoc, escape_attr, escape_text, unescape},
};
use roxmltree::Node;

const TYPES: &str = "[Content_Types].xml";
const NS_WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

fn body<'a, 'i>(tree: &'a roxmltree::Document<'i>) -> Result<Node<'a, 'i>, String> {
    tree.root_element().children().find(|n| n.has_tag_name((NS_W, "body")))
        .ok_or_else(|| "Word 没有正文。".into())
}

fn blocks<'a, 'i>(body: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    body.children().filter(Node::is_element).take_while(|n| !n.has_tag_name((NS_W, "sectPr")))
}

fn has_content(body: Node<'_, '_>) -> bool {
    blocks(body).any(|block| {
        !block.has_tag_name((NS_W, "p")) || block.descendants().any(|n| {
            n.is_element() && match n.tag_name().name() {
                "t" => n.text().is_some_and(|s| !s.trim().is_empty()),
                "p" | "r" | "pPr" | "rPr" | "bookmarkStart" | "bookmarkEnd"
                | "commentRangeStart" | "commentRangeEnd" | "commentReference" => false,
                "sectPr" | "pageBreakBefore" => true,
                _ => !n.ancestors().any(|p| p.has_tag_name((NS_W, "pPr")) || p.has_tag_name((NS_W, "rPr"))),
            }
        })
    })
}

pub fn has_front(template_bytes: &[u8]) -> bool {
    let Ok(doc) = Document::open(template_bytes) else { return false };
    let Ok(src) = doc.package().get_str(doc.main_part()) else { return false };
    roxmltree::Document::parse(&src).is_ok_and(|tree| body(&tree).is_ok_and(has_content))
}

pub fn prepend_front(generated: &[u8], front_doc: &[u8]) -> Result<Vec<u8>, String> {
    let err = |e: engine_word::Error| format!("拼不了前置页：{e}");
    let parse = |e: roxmltree::Error| format!("前置页或正文的 XML 有误：{e}");
    let front = Document::open(front_doc).map_err(err)?;
    let front_src = front.package().get_str(front.main_part()).map_err(err)?;
    let front_tree = roxmltree::Document::parse(&front_src).map_err(parse)?;
    let front_body = body(&front_tree)?;
    if !has_content(front_body) {
        return Ok(generated.to_vec());
    }
    let generated = Document::open(generated).map_err(err)?;
    let expected = front.read(&ReadOptions::ALL).map_err(err)?.total
        + generated.read(&ReadOptions::ALL).map_err(err)?.total;
    let main = generated.main_part().to_owned();
    let mut generated = generated.into_package();
    let mut dst = generated.get_str(&main).map_err(err)?;
    let dst_tree = roxmltree::Document::parse(&dst).map_err(parse)?;
    let dst_body = body(&dst_tree)?;
    let insert = dst_body.children().find(Node::is_element)
        .map(|n| n.range().start).ok_or("生成的 Word 没有正文块。")?;

    let bookmark = |n: Node<'_, '_>| n.has_tag_name((NS_W, "bookmarkStart")) || n.has_tag_name((NS_W, "bookmarkEnd"));
    let ids = |n: Node<'_, '_>| n.attribute((NS_W, "id")).and_then(|id| id.parse::<i64>().ok());
    let used: Vec<_> = dst_body.descendants().filter(|n| bookmark(*n)).filter_map(ids).collect();
    let incoming: Vec<_> = blocks(front_body).flat_map(|n| n.descendants())
        .filter(|n| bookmark(*n)).filter_map(ids).collect();
    let shift = if incoming.iter().any(|id| used.contains(id)) {
        used.iter().max().unwrap() - incoming.iter().min().unwrap() + 1
    } else {
        0
    };
    let names = |node: Node<'_, '_>| node.is_element()
        && node.has_tag_name((NS_W, "bookmarkStart"));
    let mut used_names: BTreeSet<_> = dst_body.descendants().filter(|n| names(*n))
        .chain(blocks(front_body).flat_map(|n| n.descendants()).filter(|n| names(*n)))
        .filter_map(|n| n.attribute((NS_W, "name")).map(str::to_ascii_lowercase)).collect();
    let dst_names: BTreeSet<_> = dst_body.descendants().filter(|n| names(*n))
        .filter_map(|n| n.attribute((NS_W, "name")).map(str::to_ascii_lowercase)).collect();
    let mut bookmark_names = BTreeMap::new();
    for node in blocks(front_body).flat_map(|n| n.descendants()).filter(|n| names(*n)) {
        if let Some(old) = node.attribute((NS_W, "name")).map(str::to_ascii_lowercase)
            && dst_names.contains(&old) && !bookmark_names.contains_key(&old)
        {
            let new = (1..).map(|i| format!("PithFrontBookmark{i}"))
                .find(|name| used_names.insert(name.to_ascii_lowercase())).unwrap();
            bookmark_names.insert(old, new);
        }
    }
    let mut instructions = BTreeMap::new();
    let mut fields = Vec::<Vec<Node<'_, '_>>>::new();
    if !bookmark_names.is_empty() {
        for node in blocks(front_body).flat_map(|n| n.descendants()) {
            if node.has_tag_name((NS_W, "fldChar")) {
                match node.attribute((NS_W, "fldCharType")) {
                    Some("begin") => fields.push(Vec::new()),
                    Some("end") => {
                        if let Some(parts) = fields.pop() {
                            let instruction: String = parts.iter().filter_map(Node::text).collect();
                            if let Some(value) = rename_instruction(&instruction, &bookmark_names) {
                                for (idx, part) in parts.iter().enumerate() {
                                    if let Some(text) = part.first_child().filter(Node::is_text) {
                                        instructions.insert(text.range().start, (text.range(), if idx == 0 {
                                            escape_text(&value)
                                        } else {
                                            String::new()
                                        }));
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            } else if node.has_tag_name((NS_W, "instrText"))
                && let Some(parts) = fields.last_mut()
            {
                parts.push(node);
            }
        }
    }

    let (style_ids, defaults) = preserve_styles(front.package(), &mut generated)?;
    let mut drawing_id = dst_body.descendants().filter(|n| n.has_tag_name((NS_WP, "docPr")))
        .filter_map(|n| n.attribute("id")?.parse::<u64>().ok()).max().unwrap_or(0);

    let rel_path = rels_path(&main);
    let mut rels = rels_xml(&generated, &rel_path)?;
    let mut types = xml::parse(&generated.get_str(TYPES).map_err(err)?).map_err(err)?;
    let front_types = front.package().get_str(TYPES).map_err(err)?;
    let front_types = roxmltree::Document::parse(&front_types).map_err(parse)?;
    let front_rels = relationships(front.package(), &rels_path(front.main_part()));
    let mut renamed = BTreeMap::new();
    let mut copied = BTreeMap::new();
    let mut prefix = String::new();
    let raw = xml::parse(&front_src).map_err(err)?;
    let raw_body = raw.root.els().find(|el| el.local() == "body").ok_or("Word 没有正文。")?;
    for (block, raw_block) in blocks(front_body).zip(raw_body.els()) {
        // 前置页这一版不出页眉页脚。批注的部件和标记也不带过去。
        let discard = |n: Node<'_, '_>| {
            n.tag_name().namespace() == Some(NS_W) && match n.tag_name().name() {
                "commentRangeStart" | "commentRangeEnd" | "commentReference" => true,
                "headerReference" | "footerReference" => n.parent().is_some_and(|p| p.has_tag_name((NS_W, "sectPr"))),
                _ => false,
            }
        };
        let mut changes: Vec<(Range<usize>, String)> = Vec::new();
        for node in block.descendants().filter(Node::is_element) {
            if node.ancestors().skip(1).any(discard) {
                continue;
            }
            if discard(node) {
                changes.push((node.range(), String::new()));
                continue;
            }
            if node.has_tag_name((NS_W, "instrText"))
                && let Some(text) = node.first_child()
                && let Some(change) = instructions.get(&text.range().start)
            {
                changes.push(change.clone());
            }
            if node.tag_name().namespace() == Some(NS_W) {
                let info = match node.tag_name().name() {
                    "p" => Some(("paragraph", "pPr", "pStyle")),
                    "r" => Some(("character", "rPr", "rStyle")),
                    "tbl" => Some(("table", "tblPr", "tblStyle")),
                    _ => None,
                };
                if let Some((kind, props, style)) = info
                    && let Some(id) = defaults.get(kind)
                {
                    let pr = node.children().find(|n| n.has_tag_name((NS_W, props)));
                    if !pr.is_some_and(|pr| pr.children().any(|n| n.has_tag_name((NS_W, style)))) {
                        let prefix = node.lookup_prefix(NS_W).filter(|s| !s.is_empty()).unwrap_or("w");
                        let style = format!(r#"<{prefix}:{style} {prefix}:val="{}"/>"#, escape_attr(id));
                        let (container, child) = if let Some(pr) = pr {
                            (pr, style)
                        } else {
                            (node, format!("<{prefix}:{props}>{style}</{prefix}:{props}>"))
                        };
                        let range = container.range();
                        let start = container.first_child().map(|n| n.range().start)
                            .unwrap_or_else(|| {
                                let raw = &front_src[range.clone()];
                                if raw.ends_with("/>") {
                                    range.end - 2
                                } else {
                                    range.start + raw.rfind("</").unwrap()
                                }
                            });
                        if &front_src[start..range.end] == "/>" {
                            let name = front_src[range.start + 1..start].split_ascii_whitespace().next().unwrap();
                            changes.push((start..range.end, format!(">{child}</{name}>")));
                        } else {
                            changes.push((start..start, child));
                        }
                    }
                }
            }
            for attr in node.attributes() {
                let value = if attr.namespace() == Some(NS_R) {
                    let old = attr.value();
                    if !renamed.contains_key(old) {
                        let (_, kind, target, mode) = front_rels.iter().find(|r| r.0 == old)
                            .ok_or_else(|| format!("前置页缺少关系 {old}。"))?;
                        let id = (1..).map(|i| format!("rIdFront{i}"))
                            .find(|id| !rels.root.els().any(|el| el.attr("Id") == Some(id))).unwrap();
                        let target = if mode == "External" {
                            target.clone()
                        } else {
                            let part = part_target(front.main_part(), target);
                            let part = copy_part(&part, front.package(), &front_types, &mut generated, &mut types, &mut copied)?;
                            relative_target(&main, &part)
                        };
                        add_rel(&mut rels, &id, kind, &target, mode);
                        renamed.insert(old, id);
                    }
                    renamed[old].clone()
                } else if attr.namespace() == Some(NS_W)
                    && ((names(node) && attr.name() == "name")
                        || (node.has_tag_name((NS_W, "hyperlink")) && attr.name() == "anchor"))
                    && let Some(value) = bookmark_names.get(&attr.value().to_ascii_lowercase())
                {
                    value.clone()
                } else if node.has_tag_name((NS_W, "fldSimple")) && attr.namespace() == Some(NS_W)
                    && attr.name() == "instr"
                    && let Some(value) = rename_instruction(attr.value(), &bookmark_names)
                {
                    value
                } else if matches!(node.tag_name().name(), "pStyle" | "rStyle" | "tblStyle")
                    && node.tag_name().namespace() == Some(NS_W) && attr.namespace() == Some(NS_W)
                    && attr.name() == "val" && let Some(value) = style_ids.get(attr.value())
                {
                    value.clone()
                } else if shift != 0 && bookmark(node) && attr.namespace() == Some(NS_W) && attr.name() == "id" {
                    let id = ids(node).ok_or("前置页书签编号有误。")?;
                    (id + shift).to_string()
                } else if node.has_tag_name((NS_WP, "docPr")) && attr.name() == "id" {
                    drawing_id += 1;
                    drawing_id.to_string()
                } else {
                    continue;
                };
                changes.push((attr.range_value(), escape_attr(&value)));
            }
        }

        // 每个块补上和生成稿不同的继承命名空间，避免前缀丢失或互相覆盖。
        let range = block.range();
        let tag_end = front_src[range.start..].find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>').unwrap() + range.start;
        let mut inherited = String::new();
        let mut seen_ns = BTreeSet::new();
        for ns in block.namespaces() {
            if ns.name() == Some("xml") || !seen_ns.insert(ns.name()) {
                continue;
            }
            if dst_body.lookup_namespace_uri(ns.name()) == Some(ns.uri()) {
                continue;
            }
            let attr = match ns.name() {
                Some(name) => format!("xmlns:{name}"),
                None => "xmlns".into(),
            };
            if raw_block.attr(&attr).is_none() {
                let _ = write!(inherited, r#" {attr}="{}""#, escape_attr(ns.uri()));
            }
        }
        // Word 的扩展属性仍照模板的兼容标记处理。
        if block.attribute((MC, "Ignorable")).is_none()
            && let Some(value) = block.ancestors().skip(1).find_map(|n| n.attribute((MC, "Ignorable")))
        {
            let _ = write!(inherited, r#" xmlns:pithMc="{MC}" pithMc:Ignorable="{}""#, escape_attr(value));
        }
        if !inherited.is_empty() {
            changes.push((tag_end..tag_end, inherited));
        }
        changes.sort_by_key(|(range, _)| (range.start, range.end));
        let mut start = range.start;
        for (range, replacement) in changes {
            prefix.push_str(&front_src[start..range.start]);
            prefix.push_str(&replacement);
            start = range.end;
        }
        prefix.push_str(&front_src[start..range.end]);
    }
    dst.insert_str(insert, &prefix);
    generated.set(&main, dst.into_bytes());
    generated.set(&rel_path, rels.to_xml().into_bytes());
    generated.set(TYPES, types.to_xml().into_bytes());
    let bytes = generated.write().map_err(err)?;
    let read = Document::open(&bytes).and_then(|doc| doc.read(&ReadOptions::ALL)).map_err(err)?;
    if read.total != expected {
        return Err(format!("拼完前置页段数不对，应有 {expected} 段，读到 {} 段。", read.total));
    }
    Ok(bytes)
}

fn rename_instruction(instruction: &str, names: &BTreeMap<String, String>) -> Option<String> {
    let mut words = instruction.split_whitespace();
    let command = words.next()?.to_ascii_uppercase();
    let target = match command.as_str() {
        "REF" | "PAGEREF" | "NOTEREF" | "GOTOBUTTON" => words.next()?,
        "HYPERLINK" => {
            words.by_ref().find(|word| word.eq_ignore_ascii_case(r"\l"))?;
            words.next()?
        }
        _ => return None,
    };
    let name = target.trim_matches('"');
    let replacement = names.get(&name.to_ascii_lowercase())?;
    let start = name.as_ptr() as usize - instruction.as_ptr() as usize;
    let mut updated = instruction.to_string();
    updated.replace_range(start..start + name.len(), replacement);
    Some(updated)
}

type StyleIds = BTreeMap<String, String>;

// 把前置页用到的原样式分出副本，保留原来的继承关系及直接格式。
fn preserve_styles(front: &Package, generated: &mut Package) -> Result<(StyleIds, StyleIds), String> {
    const STYLES: &str = "word/styles.xml";
    let Some(src) = front.get(STYLES) else { return Ok(Default::default()) };
    let err = |e: engine_word::Error| format!("保留前置页样式失败：{e}");
    let original = xml::parse(std::str::from_utf8(src).map_err(|_| "模板样式不是 UTF-8。")?).map_err(err)?;
    let mut styled = xml::parse(&generated.get_str(STYLES).map_err(err)?).map_err(err)?;
    let prefix = original.prefix_of(NS_W).ok_or("模板样式缺少 Word 命名空间。")?;
    let kval = |name: &str| format!("{prefix}:{name}");
    let (id, val) = (kval("styleId"), kval("val"));
    let styles = |tree: &XmlDoc, id: &str| -> StyleIds {
        tree.root.els().filter(|el| el.local() == "style").filter_map(|el| {
            let part = XmlDoc {
                prolog: String::new(), epilog: String::new(), root: el.clone(), ns: Default::default(),
            };
            Some((unescape(el.attr(id)?), part.to_xml()))
        }).collect()
    };
    let source = styles(&original, &id);
    let target = styles(&styled, &id);
    let entries: Vec<_> = original.root.els().filter(|el| el.local() == "style")
        .filter_map(|el| Some((unescape(el.attr(&id)?), el))).collect();
    let mut preserve: BTreeSet<_> = source.iter().filter(|(id, xml)| target.get(*id) != Some(*xml))
        .map(|(id, _)| id.clone()).collect();
    loop {
        let inherited: Vec<_> = entries.iter().filter(|(_, el)| {
            el.child(&kval("basedOn")).and_then(|n| n.attr(&val)).is_some_and(|base| preserve.contains(&unescape(base)))
        }).map(|(id, _)| id.clone()).collect();
        let old_len = preserve.len();
        preserve.extend(inherited);
        if preserve.len() == old_len {
            break;
        }
    }
    if preserve.is_empty() {
        return Ok(Default::default());
    }
    let mut numbers = (1..).map(|i| format!("PithFrontStyle{i}"))
        .filter(|id| !target.contains_key(id) && !source.contains_key(id));
    let mut ids = StyleIds::new();
    for id in preserve {
        ids.insert(id, numbers.next().unwrap());
    }
    let mut defaults = StyleIds::new();
    for (old_id, el) in entries {
        let Some(new_id) = ids.get(&old_id) else { continue };
        let mut clone = el.clone();
        clone.set_attr(&id, new_id);
        if clone.remove_attr(&kval("default"))
            && matches!(el.attr(&kval("default")), Some("1" | "true" | "on"))
            && let Some(kind) = el.attr(&kval("type"))
        {
            defaults.insert(kind.into(), new_id.clone());
        }
        for child in clone.els_mut() {
            if matches!(child.local(), "basedOn" | "next" | "link")
                && let Some(mapped) = child.attr(&val).and_then(|v| ids.get(&unescape(v)))
            {
                child.set_attr(&val, mapped);
            }
            if child.local() == "name" {
                child.set_attr(&val, &format!("前置页 {}", unescape(child.attr(&val).unwrap_or(&old_id))));
            }
        }
        for (name, uri) in &original.ns {
            if styled.ns.get(name) != Some(uri) {
                let attr = if name.is_empty() { "xmlns".into() } else { format!("xmlns:{name}") };
                clone.set_attr(&attr, uri);
            }
        }
        styled.root.children.push(XmlNode::El(clone));
    }
    generated.set(STYLES, styled.to_xml().into_bytes());
    Ok((ids, defaults))
}

fn rels_path(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, name)) => format!("{dir}/_rels/{name}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

fn part_target(owner: &str, target: &str) -> String {
    let dir = owner.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut parts: Vec<_> = if target.starts_with('/') || dir.is_empty() { Vec::new() } else { dir.split('/').collect() };
    for piece in target.split('/') {
        match piece {
            "" | "." => {}
            ".." => { parts.pop(); }
            _ => parts.push(piece),
        }
    }
    parts.join("/")
}

fn relative_target(owner: &str, part: &str) -> String {
    let from: Vec<_> = owner.rsplit_once('/').map_or("", |(dir, _)| dir).split('/').filter(|s| !s.is_empty()).collect();
    let to: Vec<_> = part.split('/').filter(|s| !s.is_empty()).collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out: Vec<_> = vec![".."; from.len() - common];
    out.extend_from_slice(&to[common..]);
    out.join("/")
}

fn rels_xml(pkg: &Package, path: &str) -> Result<XmlDoc, String> {
    const EMPTY: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#;
    let src = pkg.get(path).map(std::str::from_utf8).transpose().map_err(|_| "关系部件不是 UTF-8。")?;
    xml::parse(src.unwrap_or(EMPTY)).map_err(|e| format!("关系部件有误：{e}"))
}

fn add_rel(rels: &mut XmlDoc, id: &str, kind: &str, target: &str, mode: &str) {
    let prefix = rels.root.prefix();
    let name = if prefix.is_empty() { "Relationship".into() } else { format!("{prefix}:Relationship") };
    let mut entry = El::new(name).with_attr("Id", id).with_attr("Type", kind).with_attr("Target", target);
    if !mode.is_empty() {
        entry.set_attr("TargetMode", mode);
    }
    rels.root.children.push(XmlNode::El(entry));
}

fn copy_part(
    part: &str, source: &Package, source_types: &roxmltree::Document<'_>,
    target: &mut Package, types: &mut XmlDoc, copied: &mut BTreeMap<String, String>,
) -> Result<String, String> {
    if let Some(mapped) = copied.get(part) {
        return Ok(mapped.clone());
    }
    let data = source.get(part).ok_or_else(|| format!("前置页缺少部件 {part}。"))?;
    let part_name = format!("/{part}");
    let (stem, ext) = part.rsplit_once('.').unwrap_or((part, ""));
    let content_type = source_types.root_element().children()
        .find(|n| n.has_tag_name("Override") && n.attribute("PartName") == Some(&part_name))
        .or_else(|| source_types.root_element().children().find(|n| {
            n.has_tag_name("Default") && n.attribute("Extension").is_some_and(|e| e.eq_ignore_ascii_case(ext))
        })).and_then(|n| n.attribute("ContentType"))
        .ok_or_else(|| format!("前置页部件 {part} 没有内容类型。"))?;
    let available = |name: &str| target.get(name).is_none() && target.get(&rels_path(name)).is_none();
    let name = if available(part) { part.into() } else {
        (1..).map(|i| {
            if ext.is_empty() { format!("{stem}-front{i}") } else { format!("{stem}-front{i}.{ext}") }
        }).find(|name| available(name)).unwrap()
    };
    target.set(&name, data.to_vec());
    copied.insert(part.into(), name.clone());
    // 按部件登记类型，源模板用 Default 时也不会改变生成稿里同扩展名部件的类型。
    let prefix = types.root.prefix();
    let tag = if prefix.is_empty() { "Override".into() } else { format!("{prefix}:Override") };
    types.root.children.push(XmlNode::El(El::new(tag)
        .with_attr("PartName", &format!("/{name}")).with_attr("ContentType", content_type)));

    // 比如图表也可能有自己的关系，保留其关系编号，重定向包内目标。
    let path = rels_path(part);
    if source.get(&path).is_some() {
        let mut rels = rels_xml(target, &rels_path(&name))?;
        for (id, kind, dest, mode) in relationships(source, &path) {
            let dest = if mode == "External" { dest } else {
                let dest = part_target(part, &dest);
                let dest = copy_part(&dest, source, source_types, target, types, copied)?;
                relative_target(&name, &dest)
            };
            add_rel(&mut rels, &id, &kind, &dest, &mode);
        }
        target.set(&rels_path(&name), rels.to_xml().into_bytes());
    }
    Ok(name)
}
