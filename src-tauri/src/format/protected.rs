//! 冻结保留原稿的继承关系。段号照 outline，分节只看 body 直属段和末节。
use std::collections::{BTreeMap, BTreeSet};

use engine_word::para_map::ParaMap;
use engine_word::structure::{P_ORDER, SECT_ORDER};
use engine_word::{NS_W, package::Package, verify::Problem, xml::{self, El}};
use roxmltree::{Document, Node};

const MAIN: &str = "word/document.xml";
const STYLES: &str = "word/styles.xml";
const GEOMETRY: [&str; 3] = ["pgSz", "pgMar", "cols"];

fn part(pkg: &Package, name: &str) -> Result<xml::XmlDoc, String> {
    xml::parse(&pkg.get_str(name).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// 两边同一遍历。外段已换回时仍数里面的段，但不再取原段。两个兼容分支各占自己的段号。
pub(super) fn walk(el: &mut El, tag: &str, index: &mut usize, inside: bool, visit: &mut impl FnMut(usize, &mut El, bool) -> bool) {
    let mut covered = inside;
    if el.name == tag {
        *index += 1;
        covered |= visit(*index, el, inside);
    }
    for child in el.els_mut() {
        walk(child, tag, index, covered, visit);
    }
}

pub(super) fn restore(before: &Package, after: &mut Package, keep: &BTreeSet<usize>, map: &ParaMap, sections: &BTreeMap<usize, usize>) -> Result<(), String> {
    if keep.is_empty() && sections.is_empty() {
        return Ok(());
    }
    let mut old = part(before, MAIN)?;
    let mut new = part(after, MAIN)?;
    let w = new.prefix_of(NS_W).ok_or("正文缺少 Word 命名空间。")?;
    let (body, p, pp, sect) = (format!("{w}:body"), format!("{w}:p"), format!("{w}:pPr"), format!("{w}:sectPr"));
    let a = old.root.child_mut(&body).ok_or("缺少正文。")?;
    let b = new.root.child_mut(&body).ok_or("缺少正文。")?;
    let mut paras = BTreeMap::new();
    let mut count = 0;
    walk(a, &p, &mut count, false, &mut |i, el, inside| {
        if !inside && keep.contains(&i) && let Some(n) = map.old_to_new(i) {
            paras.insert(n, el.clone());
            return true;
        }
        false
    });
    let mut total = 0;
    walk(b, &p, &mut total, false, &mut |n, el, inside| {
        if inside { return false }
        let Some(mut original) = paras.remove(&n) else { return false };
        // 目录链接和分区由引擎生成；它们不属于段落外观。
        let (name, id) = (format!("{w}:name"), format!("{w}:id"));
        for mark in el.els().filter(|e| e.local() == "bookmarkStart" && e.attr(&name).is_some_and(|s| s.starts_with("_Toc"))) {
            if !original.els().any(|e| e.local() == "bookmarkStart" && e.attr(&name) == mark.attr(&name))
                && let Some(end) = el.els().find(|e| e.local() == "bookmarkEnd" && e.attr(&id) == mark.attr(&id))
            {
                original.children.insert(usize::from(original.child(&pp).is_some()), xml::Node::El(mark.clone()));
                original.children.push(xml::Node::El(end.clone()));
            }
        }
        if let Some(boundary) = el.child(&pp).and_then(|pr| pr.child(&sect)) {
            original.ensure_child(&pp, &w, &["pPr"]).put_child(boundary.clone(), &w, P_ORDER);
        }
        *el = original;
        true
    });
    if !paras.is_empty() || count + map.edits().iter().map(|e| e.added).sum::<usize>() != total + map.edits().iter().map(|e| e.removed).sum::<usize>() {
        return Err("保留段落与原稿对不上。".into());
    }
    if !sections.is_empty() {
        let old_sections: Vec<_> = a.els().filter(|e| e.name == p)
            .filter_map(|e| e.child(&pp)?.child(&sect)).map(Some).chain([a.child(&sect)]).collect();
        let ends = b.els_mut().filter_map(|el| {
            if el.name == sect { Some(el) }
            else if el.name == p { el.child_mut(&pp)?.child_mut(&sect) }
            else { None }
        });
        for (i, end) in ends.enumerate() {
            let Some(&section) = sections.get(&(i + 1)) else { continue };
            // 声明等独立节显式指定的页眉页脚优先。没有引用时沿用分区生成的空部件，避免继承正文。
            if let Some(original) = old_sections[section - 1] {
                for kind in ["headerReference", "footerReference"] {
                    let tag = format!("{w}:{kind}");
                    if original.child(&tag).is_some() {
                        end.remove_children(&tag);
                        let at = end.children.iter().take_while(|n| matches!(n, xml::Node::El(e) if kind == "footerReference" && e.local() == "headerReference")).count();
                        end.children.splice(at..at, original.els().filter(|e| e.name == tag).cloned().map(xml::Node::El));
                    }
                }
            }
            for key in GEOMETRY {
                let tag = format!("{w}:{key}");
                end.remove_children(&tag);
                if let Some(original) = old_sections[section - 1].and_then(|s| s.child(&tag)) {
                    end.put_child(original.clone(), &w, SECT_ORDER);
                }
            }
        }
    }
    after.set(MAIN, new.to_xml().into_bytes());
    Ok(())
}

fn child<'a, 's>(n: Node<'a, 's>, tag: &str) -> Option<Node<'a, 's>> {
    n.children().find(|c| c.has_tag_name((NS_W, tag)))
}

fn val<'a>(n: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    child(n, tag)?.attribute((NS_W, "val"))
}

fn definitions<'a>(doc: &'a Document<'_>) -> BTreeMap<&'a str, Node<'a, 'a>> {
    doc.root_element().children().filter(|n| n.has_tag_name((NS_W, "style")))
        .filter_map(|n| Some((n.attribute((NS_W, "styleId"))?, n))).collect()
}

fn default_id<'a>(styles: &BTreeMap<&'a str, Node<'a, 'a>>, kind: &str) -> Option<&'a str> {
    styles.iter().find(|(_, s)| s.attribute((NS_W, "type")) == Some(kind)
        && matches!(s.attribute((NS_W, "default")), Some("1" | "on" | "true"))).map(|(&id, _)| id)
}

fn source<'s>(n: Node<'_, 's>) -> &'s str {
    &n.document().input_text()[n.range()]
}

fn original_label<'a>(id: &str, name: &'a str) -> Option<&'a str> {
    id.strip_prefix("PithOriginal")?.parse::<usize>().ok()?;
    name.strip_prefix("Pith Original ")
}

/// 只认 Pith 生成的 ID 和名称，避免把用户的同名样式当成排版角色。
pub(super) fn role(id: &str, name: &str) -> Option<&'static str> {
    let matches = |name: &str, base: &str| name == base || name.strip_prefix(base)
        .and_then(|s| s.strip_prefix(' ')).is_some_and(|s| s.parse::<usize>().is_ok());
    if id.strip_prefix("PithFormat").is_some_and(|n| n.parse::<usize>().is_ok()) && matches(name, "Pith Body") {
        return Some("normal");
    }
    let label = original_label(id, name)?.to_lowercase();
    super::planner::ROLES.iter().map(|&(key, _)| key).find(|key| matches(&label, key))
}

/// 默认段落样式保留默认身份，表格里的优先级才不变。其他样式把原名留给正文、目录和章名域。
pub(super) fn isolate(before: &Package, after: &mut Package, keep: &BTreeSet<usize>, rep: &mut engine_word::format::Report, mixed: &[usize], parts: &BTreeSet<String>, titles: &BTreeSet<usize>) -> Result<Option<String>, String> {
    if keep.is_empty() && parts.is_empty() { return Ok(None) }
    let original = before.get_str(STYLES).map_err(|e| e.to_string())?;
    let formatted = after.get_str(STYLES).map_err(|e| e.to_string())?;
    let a = Document::parse(&original).map_err(|e| e.to_string())?;
    let b = Document::parse(&formatted).map_err(|e| e.to_string())?;
    let (old, new) = (definitions(&a), definitions(&b));
    let default = default_id(&old, "paragraph");
    let mut styles = part(after, STYLES)?;
    let sw = styles.prefix_of(NS_W).ok_or("样式缺少 Word 命名空间。")?;
    let key = format!("{sw}:styleId");
    let defaults = format!("{sw}:docDefaults");
    styles.root.remove_children(&defaults);
    if let Some(d) = child(a.root_element(), "docDefaults") {
        let d = xml::parse(source(d)).map_err(|e| e.to_string())?;
        styles.root.put_child(d.root, &sw, &["docDefaults", "latentStyles", "style"]);
    }

    // 先排父样式。自己没改、父样式改了的，也要把 basedOn 接回原来的链。
    let main = before.get_str(MAIN).map_err(|e| e.to_string())?;
    let body = Document::parse(&main).map_err(|e| e.to_string())?;
    let mut roots = BTreeSet::from_iter(default);
    let mut headings = Vec::new();
    let mut cover_styles = BTreeSet::new();
    for (i, para) in body.descendants().filter(|p| p.has_tag_name((NS_W, "p"))).enumerate() {
        if !keep.contains(&(i + 1)) { continue }
        if let Some(id) = child(para, "pPr").and_then(|pr| val(pr, "pStyle")) {
            roots.insert(id);
            // 正文级的封面题名不能继续沿用内置标题名，否则更新域时会被收进目录。
            if titles.contains(&(i + 1)) && Some(id) != default {
                // 自定义标题可能沿 basedOn 继承大纲；封面单独复制到提供级别的那一层。
                let mut at = Some(id);
                while let Some(base) = at && Some(base) != default && cover_styles.insert(base)
                    && let Some(&style) = old.get(base) {
                    if child(style, "pPr").and_then(|pr| val(pr, "outlineLvl")).is_some() { break }
                    at = val(style, "basedOn");
                }
            }
            if !para.ancestors().any(|n| n.has_tag_name((NS_W, "txbxContent")))
                && para.descendants().any(|n| n.has_tag_name((NS_W, "t")) && n.text().is_some_and(|t| !t.trim().is_empty())) {
                headings.push(id);
            }
        }
        roots.extend(para.descendants().filter(|e| e.has_tag_name((NS_W, "rStyle"))).filter_map(|e| e.attribute((NS_W, "val"))));
    }
    let stories = parts.iter().map(|path| before.get_str(path).map_err(|e| e.to_string())).collect::<Result<Vec<_>, _>>()?;
    let docs = stories.iter().map(|s| Document::parse(s).map_err(|e| e.to_string())).collect::<Result<Vec<_>, _>>()?;
    for doc in &docs {
        roots.extend(doc.descendants().filter(|n| matches!(n.tag_name().name(), "pStyle" | "rStyle" | "tblStyle"))
            .filter_map(|n| n.attribute((NS_W, "val"))));
    }
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    for id in roots {
        let mut at = Some(id);
        let start = order.len();
        while let Some(id) = at && seen.insert(id) && let Some(&s) = old.get(id) {
            order.push(id);
            at = val(s, "basedOn");
        }
        order[start..].reverse();
    }
    let mut taken: BTreeSet<_> = new.iter().flat_map(|(id, n)| [id.to_lowercase(), val(*n, "name").unwrap_or("").to_lowercase()]).collect();
    let mut copies = BTreeMap::<&str, String>::new();
    let mut body_style = None;
    let mut title_copies = BTreeMap::<&str, String>::new();
    // 同一个标题样式也可能给冻结的正文章名用。正文副本保留大纲。
    for (id, cover) in order.iter().map(|&id| (id, false))
        .chain(order.iter().filter(|id| cover_styles.contains(**id)).map(|&id| (id, true))) {
        let origin = old[id];
        let Some(&active) = new.get(id) else { continue };
        let parent = val(origin, "basedOn").and_then(|base| title_copies.get(base).filter(|_| cover).or_else(|| copies.get(base)));
        if !cover && parent.is_none() && source(origin) == source(active) { continue }
        let is_body = Some(id) == default;
        let mut copy = xml::parse(source(origin)).map_err(|e| e.to_string())?.root;
        // 引擎给带磅值缩进的样式补零，也会改到上次生成的副本。原 Normal 已恢复，副本也原样放回。
        if let Some(name) = val(origin, "name") && original_label(id, name).is_some() && parent.is_none() {
            let target = styles.root.els_mut().find(|e| e.attr(&key) == Some(id)).ok_or("缺少原稿样式。")?;
            *target = copy;
            rep.own_indent_styles.retain(|s| s != name);
            continue;
        }
        let (prefix, label) = if is_body {
            let target = styles.root.els_mut().find(|e| e.attr(&key) == Some(id)).ok_or("缺少默认段落样式。")?;
            std::mem::swap(target, &mut copy);
            if let Some((&other, node)) = new.iter().find(|(other, node)| {
                node.attribute((NS_W, "customStyle")) == Some("1")
                    && val(**node, "name").and_then(|n| role(other, n)) == Some("normal")
                    && ["basedOn", "pPr", "rPr"].iter().all(|k| child(**node, k).map(source) == child(active, k).map(source))
            }) {
                body_style = Some((other.to_string(), val(*node, "name").unwrap().to_string()));
                continue;
            }
            copy.remove_attr(&format!("{sw}:default"));
            copy.set_attr(&format!("{sw}:customStyle"), "1");
            ("PithFormat", "Pith Body".to_string())
        } else {
            if let Some(parent) = parent {
                copy.child_mut(&format!("{sw}:basedOn")).unwrap().set_attr(&format!("{sw}:val"), parent);
            }
            let name = val(origin, "name").filter(|n| n.is_ascii()).unwrap_or("Style");
            ("PithOriginal", format!("Pith Original {name}"))
        };
        // Word 的目录也读样式大纲。保留字号、编号等属性，只取消副本的标题级别。
        if cover && let Some(pr) = copy.child_mut(&format!("{sw}:pPr")) {
            pr.remove_children(&format!("{sw}:outlineLvl"));
        }
        for tag in ["aliases", "link", "next"] {
            copy.remove_children(&format!("{sw}:{tag}"));
        }
        let mut number = 1;
        while taken.contains(&format!("{prefix}{number}").to_lowercase()) { number += 1 }
        let copy_id = format!("{prefix}{number}");
        let mut title = label.clone();
        let mut suffix = 2;
        while taken.contains(&title.to_lowercase()) {
            title = format!("{label} {suffix}");
            suffix += 1;
        }
        taken.extend([copy_id.to_lowercase(), title.to_lowercase()]);
        copy.set_attr(&key, &copy_id);
        copy.ensure_child(&format!("{sw}:name"), &sw, &["name"]).set_attr(&format!("{sw}:val"), &title);
        styles.root.children.push(xml::Node::El(copy));
        rep.styles_created.push(title.clone());
        if cover {
            title_copies.insert(id, copy_id);
        } else if is_body {
            body_style = Some((copy_id, title));
        } else {
            copies.insert(id, copy_id);
        }
    }
    if !copies.is_empty() || !title_copies.is_empty() {
        for code in engine_word::verify::story_of(&main).map_err(|e| e.to_string())?.field_codes {
            if !engine_word::toc::is_main_toc(&code) { continue }
            let rule = engine_word::toc::rule_of(&code);
            if !rule.outline && headings.iter().any(|id| (copies.contains_key(id) || title_copies.contains_key(id))
                && val(old[id], "name").is_some_and(|name| rule.level(name, None).is_some())) {
                rep.notes.push("原目录按样式收录了冻结标题，更新目录后这些标题可能不再出现。".into());
                break;
            }
        }
    }
    if body_style.is_some() || !copies.is_empty() || !title_copies.is_empty() {
        let mut doc = part(after, MAIN)?;
        let w = doc.prefix_of(NS_W).ok_or("正文缺少 Word 命名空间。")?;
        let (p, pp, ps, v) = (format!("{w}:p"), format!("{w}:pPr"), format!("{w}:pStyle"), format!("{w}:val"));
        walk(&mut doc.root, &p, &mut 0, false, &mut |n, el, _| {
            let original = rep.para_map.new_to_old(n);
            if original.is_some_and(|i| keep.contains(&i)) {
                let title = original.is_some_and(|i| titles.contains(&i));
                let mut nodes = vec![el];
                while let Some(node) = nodes.pop() {
                    if node.prefix() == w && matches!(node.local(), "pStyle" | "rStyle")
                        && let Some(raw) = node.attr(&v)
                        {
                        let id = xml::unescape(raw);
                        let cover = title && node.local() == "pStyle";
                        if let Some(id) = title_copies.get(id.as_str()).filter(|_| cover).or_else(|| copies.get(id.as_str())) {
                            node.set_attr(&v, id);
                        }
                    }
                    nodes.extend(node.els_mut().filter(|e| e.name != p));
                }
            } else if let Some((id, _)) = &body_style
                && original.is_none_or(|i| mixed.binary_search(&i).is_err())
                && el.child(&pp).and_then(|pr| pr.child(&ps)).and_then(|s| s.attr(&v)).or(default) == default
            {
                el.ensure_child(&pp, &w, &["pPr"]).ensure_child(&ps, &w, P_ORDER).set_attr(&v, id);
            }
            false
        });
        after.set(MAIN, doc.to_xml().into_bytes());
    }
    if !copies.is_empty() {
        for path in parts {
            let mut doc = part(after, path)?;
            let w = doc.prefix_of(NS_W).ok_or("部件缺少 Word 命名空间。")?;
            let v = format!("{w}:val");
            let mut changed = false;
            let mut nodes = vec![&mut doc.root];
            while let Some(node) = nodes.pop() {
                if node.prefix() == w && matches!(node.local(), "pStyle" | "rStyle" | "tblStyle")
                    && let Some(id) = node.attr(&v).and_then(|s| copies.get(xml::unescape(s).as_str())) {
                    node.set_attr(&v, id);
                    changed = true;
                }
                nodes.extend(node.els_mut());
            }
            if changed { after.set(path, doc.to_xml().into_bytes()) }
        }
    }
    after.set(STYLES, styles.to_xml().into_bytes());
    Ok(body_style.map(|(_, title)| title))
}

/// 引擎按名字核对规范。只在核对样式的内存副本里对齐角色名，属性一律从成品读。
pub(super) fn body_view(after: &Package, body: &str) -> Result<Package, String> {
    let mut pkg = after.clone();
    let mut styles = part(after, STYLES)?;
    let w = styles.prefix_of(NS_W).ok_or("样式缺少 Word 命名空间。")?;
    let v = format!("{w}:val");
    for style in styles.root.els_mut() {
        let Some(name) = style.child_mut(&format!("{w}:name")) else { continue };
        let Some(value) = name.attr(&v) else { continue };
        let value = xml::unescape(value);
        if value.eq_ignore_ascii_case("normal") {
            name.set_attr(&v, "");
        } else if value == body {
            name.set_attr(&v, "Normal");
        }
    }
    pkg.set(STYLES, styles.to_xml().into_bytes());
    Ok(pkg)
}

/// 只把 pStyle、rStyle 的 ID 拿出来跟踪，属性其余部分和每个 run 的位置都要对得上。
fn properties<'a>(p: Node<'a, '_>) -> (Vec<String>, Vec<&'a str>) {
    let mut refs = Vec::new();
    let props = child(p, "pPr").into_iter().flat_map(|e| e.children())
        .filter(|c| c.is_element() && !c.has_tag_name((NS_W, "sectPr"))).map(Some)
        .chain(p.descendants().filter(|r| r.has_tag_name((NS_W, "r"))).map(|r| child(r, "rPr")))
        .map(|node| {
            let Some(e) = node else { return String::new() };
            let mut xml = source(e).to_string();
            let offset = e.range().start;
            let mut ranges = Vec::new();
            for n in e.descendants().filter(|n| n.has_tag_name((NS_W, "pStyle")) || n.has_tag_name((NS_W, "rStyle"))) {
                if let Some(attr) = n.attribute_node((NS_W, "val")) {
                    refs.push(attr.value());
                    ranges.push(attr.range_value());
                }
            }
            for r in ranges.into_iter().rev() {
                xml.replace_range(r.start - offset..r.end - offset, "");
            }
            xml
        }).collect();
    (props, refs)
}

/// 不推算字号、缩进。独立读回段落及标记、每个 run 和完整的样式定义，核对继承的输入。
pub(super) fn verify(before: &Package, after: &Package, keep: &BTreeSet<usize>, map: &ParaMap, sections: &BTreeMap<usize, usize>, parts: &BTreeSet<String>) -> Result<Vec<Problem>, String> {
    let mut problems = Vec::new();
    if keep.is_empty() && sections.is_empty() && parts.is_empty() { return Ok(problems) }
    let mut fail = |part: &str, detail: String| problems.push(Problem { part: part.into(), kind: "保护区域外观变化".into(), detail });
    let sx = before.get_str(STYLES).map_err(|e| e.to_string())?;
    let sy = after.get_str(STYLES).map_err(|e| e.to_string())?;
    let (a, b) = (Document::parse(&sx).map_err(|e| e.to_string())?, Document::parse(&sy).map_err(|e| e.to_string())?);
    let old = definitions(&a);
    let new = definitions(&b);
    if child(a.root_element(), "docDefaults").map(source) != child(b.root_element(), "docDefaults").map(source) {
        fail(STYLES, "文档默认值改变".into());
    }
    if before.get("word/numbering.xml") != after.get("word/numbering.xml") {
        fail("word/numbering.xml", "编号定义改变".into());
    }
    let mut ids = Vec::new();
    let mut title_pairs = BTreeSet::new();
    for kind in ["paragraph", "character", "table"] {
        let id = default_id(&old, kind);
        if id != default_id(&new, kind) {
            fail(STYLES, format!("默认样式 {kind} 改变"));
        }
        ids.extend(id.map(|id| (id, id)));
    }
    let x = before.get_str(MAIN).map_err(|e| e.to_string())?;
    let y = after.get_str(MAIN).map_err(|e| e.to_string())?;
    let (dx, dy) = (Document::parse(&x).map_err(|e| e.to_string())?, Document::parse(&y).map_err(|e| e.to_string())?);
    if !sections.is_empty() {
        let geometry = |doc: &Document| {
            let body = child(doc.root_element(), "body").unwrap();
            body.children().filter(|n| n.has_tag_name((NS_W, "p")))
                .filter_map(|n| child(child(n, "pPr")?, "sectPr")).map(Some)
                .chain([child(body, "sectPr")])
                .map(|s| GEOMETRY.map(|k| s.and_then(|n| child(n, k)).map(|v| source(v).to_string())))
                .collect::<Vec<_>>()
        };
        let (old_pages, new_pages) = (geometry(&dx), geometry(&dy));
        for (&n, &i) in sections {
            if old_pages.get(i - 1) != new_pages.get(n - 1) {
                fail(MAIN, format!("第 {n} 节的纸张、方向、页边距或栏改变"));
            }
        }
    }
    let paras = |n: &Node| n.has_tag_name((NS_W, "p"));
    let out: Vec<_> = dy.descendants().filter(paras).collect();
    for (i, p) in dx.descendants().filter(paras).enumerate() {
        if !keep.contains(&(i + 1)) { continue }
        let Some(n) = map.old_to_new(i + 1) else { continue };
        let q = *out.get(n - 1).ok_or("缺少保留段落。")?;
        // 行列位置由正文保真和段号核对。三线表允许改边框，不允许换文字的条件格式。
        let conditions = |p: Node| {
            let mut settings = Vec::new();
            for a in p.ancestors() {
                let pr = match a.tag_name().name() {
                    "tbl" => "tblPr", "tr" => "trPr", "tc" => "tcPr", _ => continue,
                };
                settings.push(a.tag_name().name().to_string());
                if let Some(pr) = child(a, pr) {
                    for tag in ["tblStyle", "tblLook", "tblStyleRowBandSize", "tblStyleColBandSize", "cnfStyle", "gridSpan", "vMerge"] {
                        if let Some(e) = child(pr, tag) { settings.push(source(e).to_string()) }
                    }
                }
            }
            settings
        };
        if conditions(p) != conditions(q) {
            fail(MAIN, format!("¶{} 所在表格的样式或条件改变", i + 1));
        }
        if let Some(pr) = child(p, "pPr") && val(pr, "outlineLvl") == Some("9") {
            let mut pair = val(pr, "pStyle").zip(child(q, "pPr").and_then(|pr| val(pr, "pStyle")));
            while let Some((id, other)) = pair && title_pairs.insert((id, other))
                && let (Some(&s), Some(&t)) = (old.get(id), new.get(other)) {
                if child(s, "pPr").and_then(|pr| val(pr, "outlineLvl")).is_some() { break }
                pair = val(s, "basedOn").zip(val(t, "basedOn"));
            }
        }
        let (props, refs) = properties(p);
        let (other_props, other_refs) = properties(q);
        if props != other_props || refs.len() != other_refs.len() {
            fail(MAIN, format!("¶{} 的段落属性、段落标记或字符格式改变", i + 1));
        }
        ids.extend(refs.into_iter().zip(other_refs));
        for table in p.ancestors().filter(|e| e.has_tag_name((NS_W, "tbl"))) {
            ids.extend(child(table, "tblPr").and_then(|pr| val(pr, "tblStyle")).map(|id| (id, id)));
        }
    }
    // 从成品重读直接属性，样式引用跟正文一起沿继承链核对。
    let mut stories = Vec::new();
    for path in parts {
        let Some(data) = after.get(path) else {
            fail(path, "缺少原稿部件".into());
            continue;
        };
        stories.push((path, before.get_str(path).map_err(|e| e.to_string())?, String::from_utf8_lossy(data)));
    }
    let mut docs = Vec::new();
    for (path, x, y) in &stories {
        docs.push((path, Document::parse(x).map_err(|e| e.to_string())?, Document::parse(y).map_err(|e| e.to_string())?));
    }
    for (path, a, b) in &docs {
        let left: Vec<_> = a.descendants().filter(paras).map(properties).collect();
        let right: Vec<_> = b.descendants().filter(paras).map(properties).collect();
        if left.len() != right.len() { fail(path, "段落数改变".into()) }
        for ((props, refs), (other, targets)) in left.into_iter().zip(right) {
            if props != other || refs.len() != targets.len() {
                fail(path, "段落或字符格式改变".into());
            }
            ids.extend(refs.into_iter().zip(targets));
        }
    }
    let mut seen = BTreeSet::new();
    while let Some((id, other)) = ids.pop() {
        if !seen.insert((id, other)) { continue }
        let (Some(&s), Some(&t)) = (old.get(id), new.get(other)) else {
            if id != other || old.contains_key(id) != new.contains_key(other) {
                fail(STYLES, format!("样式 {id} 缺失或改变"));
            }
            continue;
        };
        // 同名同 ID 必须原样保留。副本只去掉原样式的名字、别名、链接和下一段设置。
        let attrs = |n: Node| n.attributes().filter(|a| !(a.namespace() == Some(NS_W) && a.name() == "styleId"))
            .map(|a| (a.namespace().unwrap_or_default().to_string(), a.name().to_string(), a.value().to_string())).collect::<Vec<_>>();
        let settings = |n: Node| n.children().filter(Node::is_element).filter(|c| c.tag_name().namespace() != Some(NS_W)
            || !matches!(c.tag_name().name(), "name" | "aliases" | "link" | "next" | "basedOn"))
            .map(|e| source(e).to_string()).collect::<Vec<_>>();
        let mut expected = settings(s);
        if id != other && title_pairs.contains(&(id, other))
            && let Some(pr) = child(s, "pPr")
            && let Some(level) = child(pr, "outlineLvl")
            && let Some(properties) = expected.iter_mut().find(|x| *x == source(pr)) {
            let offset = pr.range().start;
            properties.replace_range(level.range().start - offset..level.range().end - offset, "");
        }
        let changed = if id == other { source(s) != source(t) } else { attrs(s) != attrs(t) || expected != settings(t) };
        if changed {
            fail(STYLES, format!("样式 {id} 的定义改变"));
        }
        match (val(s, "basedOn"), val(t, "basedOn")) {
            (Some(base), Some(now)) => ids.push((base, now)),
            (None, None) => {}
            _ => fail(STYLES, format!("样式 {id} 的继承关系改变")),
        }
    }
    Ok(problems)
}
