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
fn walk(el: &mut El, tag: &str, index: &mut usize, inside: bool, visit: &mut impl FnMut(usize, &mut El, bool) -> bool) {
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

pub(super) fn role<'a>(id: &str, name: &'a str) -> Option<&'a str> {
    let number = id.strip_prefix("PithFormat")?.parse::<usize>().ok()?;
    let label = name.strip_prefix("Pith ")?.strip_suffix(&format!(" {number}"))?;
    Some(if label == "正文" { "normal" } else { label })
}

/// 只把改过且与冻结段共用的样式分开。保留原 ID、名字和默认身份，
/// 让 Word 自己决定默认段落样式在表格里的字号和对齐优先级。
pub(super) fn isolate(before: &Package, after: &mut Package, keep: &BTreeSet<usize>, rep: &mut engine_word::format::Report, mixed: &[usize]) -> Result<BTreeMap<String, String>, String> {
    let mut names = BTreeMap::new();
    if keep.is_empty() { return Ok(names) }
    let original = before.get_str(STYLES).map_err(|e| e.to_string())?;
    let formatted = after.get_str(STYLES).map_err(|e| e.to_string())?;
    let a = Document::parse(&original).map_err(|e| e.to_string())?;
    let b = Document::parse(&formatted).map_err(|e| e.to_string())?;
    let (old, new) = (definitions(&a), definitions(&b));
    let default = default_id(&old, "paragraph");
    let mut doc = part(after, MAIN)?;
    let w = doc.prefix_of(NS_W).ok_or("正文缺少 Word 命名空间。")?;
    let (p, pp, ps, v) = (format!("{w}:p"), format!("{w}:pPr"), format!("{w}:pStyle"), format!("{w}:val"));
    let mut used = BTreeSet::new();
    let mut roots = Vec::from_iter(default);
    roots.extend(default_id(&old, "character"));
    let map = &rep.para_map;
    let frozen = |n| map.new_to_old(n).is_some_and(|i| keep.contains(&i));
    let main = after.get_str(MAIN).map_err(|e| e.to_string())?;
    let body = Document::parse(&main).map_err(|e| e.to_string())?;
    for (i, para) in body.descendants().filter(|p| p.has_tag_name((NS_W, "p"))).enumerate() {
        if frozen(i + 1) {
            roots.extend(child(para, "pPr").and_then(|pr| val(pr, "pStyle")));
            roots.extend(para.descendants().filter(|e| e.has_tag_name((NS_W, "rStyle"))).filter_map(|e| e.attribute((NS_W, "val"))));
        }
    }
    while let Some(id) = roots.pop() {
        if used.insert(id) && let Some(&s) = old.get(id) {
            roots.extend(val(s, "basedOn"));
            roots.extend(val(s, "link"));
        }
    }
    // 按名字收标题的域不能改指另一种样式。同名冲突时保留原定义，按实际值报告不符。
    let mut named = BTreeSet::new();
    for code in engine_word::verify::story_of(&main).map_err(|e| e.to_string())?.field_codes {
        if engine_word::toc::is_main_toc(&code) {
            named.extend(engine_word::toc::rule_of(&code).styles.into_iter().map(|(name, _)| name));
        }
    }
    for part in engine_word::package::story_parts(after).iter().filter(|n| n.starts_with("word/header")) {
        let xml = after.get_str(part).map_err(|e| e.to_string())?;
        for code in engine_word::verify::story_of(&xml).map_err(|e| e.to_string())?.field_codes {
            if code.split_whitespace().take(2).eq(["STYLEREF", "1"]) {
                named.insert("heading 1".into());
            }
        }
    }
    let mut styles = part(after, STYLES)?;
    let sw = styles.prefix_of(NS_W).ok_or("样式缺少 Word 命名空间。")?;
    let defaults = format!("{sw}:docDefaults");
    styles.root.remove_children(&defaults);
    if let Some(d) = child(a.root_element(), "docDefaults") {
        let d = xml::parse(source(d)).map_err(|e| e.to_string())?;
        styles.root.put_child(d.root, &sw, &["docDefaults","latentStyles","style"]);
    }
    let mut taken: BTreeSet<_> = new.iter().flat_map(|(id, n)| [id.to_lowercase(), val(*n,"name").unwrap_or("").to_lowercase()]).collect();
    let mut ids = BTreeMap::new();
    for id in used {
        let (Some(&original), Some(&s)) = (old.get(id), new.get(id)) else { continue };
        if source(original) == source(s) { continue }
        let Some(name) = val(s, "name") else { continue };
        let key = format!("{sw}:styleId");
        let Some(active) = styles.root.els_mut().find(|e| e.attr(&key) == Some(id)) else { continue };
        let mut copy = std::mem::replace(active, xml::parse(source(original)).map_err(|e| e.to_string())?.root);
        let role_name = name.to_lowercase();
        if let Some(level) = super::auto::heading_level(name) {
            rep.styles_changed.retain(|l| *l != format!("标题 {level}"));
        }
        if named.contains(&role_name) {
            rep.notes.push(format!("「{name}」同时用于冻结段和按样式取值的域，保留原样式，需人工核对。"));
            continue;
        }
        // 新样式只带格式和继承。链接、别名和下一段仍归原样式。
        copy.children.retain(|n| matches!(n, xml::Node::El(e) if matches!(e.local(), "name" | "basedOn" | "pPr" | "rPr")));
        copy.remove_attr(&format!("{sw}:default"));
        copy.set_attr(&format!("{sw}:customStyle"), "1");
        let label = if name.eq_ignore_ascii_case("normal") { "正文" } else { name };
        let same = new.iter().find(|(other, node)| {
            node.attribute((NS_W, "customStyle")) == Some("1")
                && val(**node, "name").and_then(|n| role(other, n)).is_some_and(|r| r.eq_ignore_ascii_case(name))
                && ["basedOn","pPr","rPr"].iter().all(|k| child(**node, k).map(source) == child(s, k).map(source))
        });
        if let Some((&other, node)) = same {
            names.insert(name.to_lowercase(), val(*node, "name").unwrap().to_string());
            ids.insert(id, other.to_string());
            continue;
        }
        let mut i = 1;
        let (key_id, title) = loop {
            let key_id = format!("PithFormat{i}");
            let title = format!("Pith {label} {i}");
            if !taken.contains(&key_id.to_lowercase()) && !taken.contains(&title.to_lowercase()) { break (key_id, title) }
            i += 1;
        };
        taken.extend([key_id.to_lowercase(), title.to_lowercase()]);
        copy.set_attr(&key, &key_id);
        copy.child_mut(&format!("{sw}:name")).unwrap().set_attr(&format!("{sw}:val"), &title);
        rep.styles_created.push(title.clone());
        names.insert(role_name, title);
        ids.insert(id, key_id);
        styles.root.children.push(xml::Node::El(copy));
    }
    if !ids.is_empty() {
        walk(&mut doc.root, &p, &mut 0, false, &mut |n, el, _| {
            if !frozen(n) && map.new_to_old(n).is_none_or(|i| mixed.binary_search(&i).is_err()) {
                let style = el.child(&pp).and_then(|pr| pr.child(&ps)).and_then(|s| s.attr(&v)).or(default);
                if let Some(id) = style.and_then(|s| ids.get(s)) {
                    el.ensure_child(&pp, &w, &["pPr"]).ensure_child(&ps, &w, P_ORDER).set_attr(&v, id);
                }
            }
            false
        });
        after.set(MAIN, doc.to_xml().into_bytes());
    }
    after.set(STYLES, styles.to_xml().into_bytes());
    Ok(names)
}

/// 引擎按名字核对规范。只在核对样式的内存副本里对齐角色名，属性一律从成品读。
pub(super) fn role_names(after: &Package, names: &BTreeMap<String, String>) -> Result<Package, String> {
    let mut pkg = after.clone();
    let mut styles = part(after, STYLES)?;
    let w = styles.prefix_of(NS_W).ok_or("样式缺少 Word 命名空间。")?;
    let v = format!("{w}:val");
    for style in styles.root.els_mut() {
        let Some(name) = style.child_mut(&format!("{w}:name")) else { continue };
        let Some(value) = name.attr(&v) else { continue };
        let value = xml::unescape(value);
        if names.contains_key(&value.to_lowercase()) {
            name.set_attr(&v, "");
        } else if let Some((role, _)) = names.iter().find(|(_, title)| value == title.as_str()) {
            name.set_attr(&v, role);
        }
    }
    pkg.set(STYLES, styles.to_xml().into_bytes());
    Ok(pkg)
}

/// 不推算字号、缩进。独立读回段落及标记、每个 run 和完整的样式定义，核对继承的输入。
pub(super) fn verify(before: &Package, after: &Package, keep: &BTreeSet<usize>, map: &ParaMap, sections: &BTreeMap<usize, usize>) -> Result<(Vec<Problem>, BTreeSet<&'static str>), String> {
    let mut problems = Vec::new();
    let mut pending = BTreeSet::new();
    if keep.is_empty() && sections.is_empty() { return Ok((problems, pending)) }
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
    for kind in ["paragraph", "character", "table"] {
        let id = default_id(&old, kind);
        if id != default_id(&new, kind) {
            fail(STYLES, format!("默认样式 {kind} 改变"));
        }
        ids.extend(id);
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
    let list = |n: Node| n.descendants().any(|c| c.has_tag_name((NS_W, "numPr")) && val(c, "numId") != Some("0"));
    let mut numbered = false;
    let mut table_text = false;
    let paras = |n: &Node| n.has_tag_name((NS_W, "p"));
    let out: Vec<_> = dy.descendants().filter(paras).collect();
    for (i, p) in dx.descendants().filter(paras).enumerate() {
        if !keep.contains(&(i + 1)) { continue }
        let Some(n) = map.old_to_new(i + 1) else { continue };
        let q = *out.get(n - 1).ok_or("缺少保留段落。")?;
        let props = |p: Node| child(p, "pPr").into_iter().flat_map(|e| e.children())
            .filter(|c| c.is_element() && !c.has_tag_name((NS_W, "sectPr"))).map(|c| source(c).to_string())
            .chain(p.descendants().filter(|r| r.has_tag_name((NS_W, "r"))).map(|r| child(r, "rPr").map(source).unwrap_or("").to_string())).collect::<Vec<_>>();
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
        numbered |= list(p);
        if props(p) != props(q) {
            fail(MAIN, format!("¶{} 的段落属性、段落标记或字符格式改变", i + 1));
        }
        ids.extend(p.descendants().filter(|e| e.has_tag_name((NS_W, "pStyle")) || e.has_tag_name((NS_W, "rStyle"))).filter_map(|e| e.attribute((NS_W, "val"))));
        for table in p.ancestors().filter(|e| e.has_tag_name((NS_W, "tbl"))) {
            table_text = true;
            ids.extend(child(table, "tblPr").and_then(|pr| val(pr, "tblStyle")));
        }
    }
    let mut seen = BTreeSet::new();
    while let Some(id) = ids.pop() {
        if !seen.insert(id) { continue }
        if old.get(id).copied().map(source) != new.get(id).copied().map(source) {
            fail(STYLES, format!("样式 {id} 改变"));
        }
        if let Some(s) = old.get(id) {
            numbered |= list(*s);
            if table_text && s.attribute((NS_W, "type")) == Some("table")
                && s.descendants().any(|c| c.has_tag_name((NS_W, "pPr")) || c.has_tag_name((NS_W, "rPr"))) {
                pending.insert("表格样式和条件格式的最终显示");
            }
            ids.extend(val(*s, "basedOn"));
            ids.extend(val(*s, "link"));
        }
    }
    if numbered {
        pending.insert("自动编号的缩进和对齐");
    }
    Ok((problems, pending))
}
