//! Word 外直接改 .docx 里的 Pith 引文：行内内容控件 + 书目控件 + Custom XML 数据部件。
//! 只改我们自己的控件内容与数据部件；其余部件按原压缩字节复制（`package`），其余 XML 按原字节写回（`xml`）。
//! 写完用 `check`（另一套解析器）核对：控件以外的文字、域、其他部件都没变，引文与书目就是计划里的样子。

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};

use super::check;
use super::order::{self, Event, NoteKey, NoteKind};
use super::plan::{plan_refresh, referenced_items, DocCitation, Library, Plan, Render};
use super::store::{self, DocStore, StoreError, STORE_NS};
use super::{citation_id, is_bibliography, is_ours, merge_runs, runs_signature, Run};
use engine_word::package::Package;
use crate::xml::{self, escape_text, unescape, El, Node, XmlDoc};
use crate::NS_W;

pub const DOCUMENT: &str = "word/document.xml";
const DOC_RELS: &str = "word/_rels/document.xml.rels";
pub(crate) const CONTENT_TYPES: &str = "[Content_Types].xml";
const PKG_REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL_CUSTOM_XML: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml";
const REL_CUSTOM_XML_PROPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXmlProps";
const CT_ITEM_PROPS: &str = "application/vnd.openxmlformats-officedocument.customXmlProperties+xml";
const DS_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/customXml";

// 保留原有字体、字号、语言，去掉会被引文格式覆盖的属性；按 schema 顺序重建 rPr
const KEEP_RPR: &[&str] = &["rStyle", "rFonts", "color", "sz", "szCs", "lang"];
const RPR_ORDER: &[&str] = &["rStyle", "rFonts", "b", "bCs", "i", "iCs", "smallCaps", "color", "sz", "szCs", "u", "vertAlign", "lang"];

pub(crate) fn q(w: &str, local: &str) -> String {
    if w.is_empty() { local.to_string() } else { format!("{w}:{local}") }
}

pub(crate) fn is_w(el: &El, w: &str, local: &str) -> bool {
    el.prefix() == w && el.local() == local
}

/// 内容控件的 tag（sdtPr/tag/@w:val）
pub(crate) fn tag_of(sdt: &El, w: &str) -> String {
    sdt.child(&q(w, "sdtPr")).and_then(|p| p.child(&q(w, "tag"))).and_then(|t| t.attr(&q(w, "val"))).map(unescape).unwrap_or_default()
}

pub(crate) fn note_reference(el: &El, w: &str) -> Option<NoteKey> {
    if el.prefix() != w {
        return None;
    }
    Some((NoteKind::reference(el.local())?, el.attr(&q(w, "id"))?.parse().ok()?))
}

/// 替换控件的内容会丢掉其中的控件、注码或文本框，读入时就拒绝。
fn validate_controls(el: &El, w: &str, key: Option<NoteKey>, index: &mut usize) -> Result<(), String> {
    for c in el.els() {
        if is_w(c, w, "txbxContent") {
            continue;
        }
        if is_w(c, w, "sdt") {
            let tag = tag_of(c, w);
            if is_ours(&tag) {
                let citation = citation_id(&tag).is_some();
                if c.has_descendant(&|e| e.prefix() == w && matches!(e.local(), "sdt" | "footnoteReference" | "endnoteReference" | "footnoteRef" | "endnoteRef" | "txbxContent")) {
                    return Err(order::nested_control_error(key, citation.then_some(*index)));
                }
                *index += usize::from(citation);
                continue;
            }
        }
        validate_controls(c, w, key, index)?;
    }
    Ok(())
}

/// 文档顺序的引文和注码；不进自己的控件。
fn collect_citations(el: &El, w: &str, index: &mut usize, out: &mut Vec<Event<(usize, DocCitation)>>) {
    for c in el.els() {
        if is_w(c, w, "txbxContent") {
            continue;
        }
        if is_w(c, w, "sdt") {
            let tag = tag_of(c, w);
            if citation_id(&tag).is_some() {
                let runs = c.child(&q(w, "sdtContent")).map(|ct| read_runs(ct, w)).unwrap_or_default();
                out.push(Event::Item((*index, DocCitation { tag, signature: Some(runs_signature(&runs)) })));
                *index += 1;
                continue;
            }
            if is_bibliography(&tag) {
                continue;
            }
        }
        if let Some(key) = note_reference(c, w) {
            out.push(Event::Reference(key));
        }
        collect_citations(c, w, index, out);
    }
}

fn for_each_sdt_mut(el: &mut El, w: &str, f: &mut dyn FnMut(&mut El)) {
    for c in el.els_mut() {
        if is_w(c, w, "txbxContent") {
            continue;
        }
        if is_w(c, w, "sdt") {
            let ours = is_ours(&tag_of(c, w));
            f(c);
            if ours {
                continue;
            }
        }
        for_each_sdt_mut(c, w, f);
    }
}

fn flag(rpr: Option<&El>, w: &str, local: &str) -> bool {
    rpr.and_then(|p| p.child(&q(w, local))).is_some_and(|e| !matches!(e.attr(&q(w, "val")), Some("0" | "false" | "off" | "none")))
}

fn text_children(el: &El) -> String {
    el.children.iter().filter_map(|n| if let Node::Raw(r) = n { Some(unescape(r)) } else { None }).collect()
}

/// 把 w:r 读成带格式的片段（正文文字、上下标、斜体、粗体、小型大写、下划线）
pub(crate) fn read_runs(container: &El, w: &str) -> Vec<Run> {
    fn walk(el: &El, w: &str, out: &mut Vec<Run>) {
        for c in el.els() {
            if !is_w(c, w, "r") {
                walk(c, w, out);
                continue;
            }
            let rpr = c.child(&q(w, "rPr"));
            let mut text = String::new();
            for e in c.els() {
                match e.local() {
                    "t" if e.prefix() == w => text.push_str(&text_children(e)),
                    "tab" if e.prefix() == w => text.push('\t'),
                    "br" | "cr" if e.prefix() == w => text.push('\n'),
                    _ => {}
                }
            }
            let va = rpr.and_then(|p| p.child(&q(w, "vertAlign"))).and_then(|e| e.attr(&q(w, "val")));
            out.push(Run {
                text,
                italic: flag(rpr, w, "i"),
                bold: flag(rpr, w, "b"),
                sup: va == Some("superscript"),
                sub: va == Some("subscript"),
                small_caps: flag(rpr, w, "smallCaps"),
                underline: flag(rpr, w, "u"),
            });
        }
    }
    let mut out = Vec::new();
    walk(container, w, &mut out);
    merge_runs(out)
}

fn first_run(el: &El, w: &str) -> Option<El> {
    for c in el.els() {
        if is_w(c, w, "r") {
            return Some(c.clone());
        }
        if let Some(r) = first_run(c, w) {
            return Some(r);
        }
    }
    None
}

fn build_rpr(w: &str, base: Option<&El>, run: &Run) -> El {
    let mut parts: BTreeMap<&str, El> = BTreeMap::new();
    if let Some(base) = base {
        for name in KEEP_RPR {
            if let Some(e) = base.child(&q(w, name)) {
                parts.insert(name, e.clone());
            }
        }
    }
    let mut mk = |name: &'static str, val: Option<&str>| {
        let mut e = El::new(q(w, name));
        if let Some(v) = val {
            e.set_attr(&q(w, "val"), &xml::clean(v));
        }
        parts.insert(name, e);
    };
    if run.bold {
        mk("b", None);
        mk("bCs", None);
    }
    if run.italic {
        mk("i", None);
        mk("iCs", None);
    }
    if run.small_caps {
        mk("smallCaps", None);
    }
    if run.underline {
        mk("u", Some("single"));
    }
    if run.sup {
        mk("vertAlign", Some("superscript"));
    } else if run.sub {
        mk("vertAlign", Some("subscript"));
    }
    let mut rpr = El::new(q(w, "rPr"));
    for name in RPR_ORDER {
        if let Some(e) = parts.remove(name) {
            rpr.children.push(Node::El(e));
        }
    }
    rpr
}

pub(crate) fn build_run(w: &str, base: Option<&El>, run: &Run) -> El {
    let mut r = El::new(q(w, "r"));
    let rpr = build_rpr(w, base, run);
    if !rpr.children.is_empty() {
        r.children.push(Node::El(rpr));
    }
    let mut piece = String::new();
    let flush = |piece: &mut String, r: &mut El| {
        if !piece.is_empty() {
            let mut t = El::new(q(w, "t")).with_attr("xml:space", "preserve");
            t.children.push(Node::Raw(escape_text(piece)));
            r.children.push(Node::El(t));
            piece.clear();
        }
    };
    for ch in run.text.chars() {
        match ch {
            '\t' => {
                flush(&mut piece, &mut r);
                r.children.push(Node::El(El::new(q(w, "tab"))));
            }
            '\n' => {
                flush(&mut piece, &mut r);
                r.children.push(Node::El(El::new(q(w, "br"))));
            }
            c => piece.push(c),
        }
    }
    flush(&mut piece, &mut r);
    r
}

fn set_tag(sdt: &mut El, w: &str, tag: &str) {
    if let Some(t) = sdt.child_mut(&q(w, "sdtPr")).and_then(|p| p.child_mut(&q(w, "tag"))) {
        t.set_attr(&q(w, "val"), &xml::clean(tag));
    }
}

/// 改写行内引文控件的内容（保留第一个 run 的字体、字号、语言）
fn set_inline(sdt: &mut El, w: &str, runs: &[Run], retag: Option<&str>) {
    if let Some(tag) = retag {
        set_tag(sdt, w, tag);
    }
    let Some(content) = sdt.child_mut(&q(w, "sdtContent")) else { return };
    let base = first_run(content, w).and_then(|r| r.child(&q(w, "rPr")).cloned());
    content.children = runs.iter().map(|r| Node::El(build_run(w, base.as_ref(), r))).collect();
}

/// 改写块级书目控件：每条一段，悬挂缩进；段落样式与段前段后沿用原来第一段
fn set_block(sdt: &mut El, w: &str, entries: &[Vec<Run>], hanging_pt: f64) {
    let Some(content) = sdt.child_mut(&q(w, "sdtContent")) else { return };
    let first_p = content.els().find(|e| is_w(e, w, "p")).cloned();
    let base_ppr = first_p.as_ref().and_then(|p| p.child(&q(w, "pPr")).cloned());
    let base_rpr = first_p.as_ref().and_then(|p| first_run(p, w)).and_then(|r| r.child(&q(w, "rPr")).cloned());
    let keep = |name: &str| base_ppr.as_ref().and_then(|p| p.child(&q(w, name)).cloned());
    let (style, spacing) = (keep("pStyle"), keep("spacing"));
    content.children = entries
        .iter()
        .map(|runs| {
            let mut ppr = El::new(q(w, "pPr"));
            for e in [style.clone(), spacing.clone()].into_iter().flatten() {
                ppr.children.push(Node::El(e));
            }
            if hanging_pt > 0.0 {
                let tw = ((hanging_pt * 20.0).round() as i64).to_string();
                ppr.children.push(Node::El(El::new(q(w, "ind")).with_attr(&q(w, "left"), &tw).with_attr(&q(w, "hanging"), &tw)));
            }
            let mut p = El::new(q(w, "p"));
            if !ppr.children.is_empty() {
                p.children.push(Node::El(ppr));
            }
            for r in runs {
                p.children.push(Node::El(build_run(w, base_rpr.as_ref(), r)));
            }
            Node::El(p)
        })
        .collect();
}

// ---------- 数据部件 ----------

/// 文档里的 Pith 数据部件（编号、部件名、`updated`；读不懂的 `updated` 当空）。
fn store_parts(pkg: &Package) -> Vec<(String, u32, String)> {
    pkg.names()
        .into_iter()
        .filter_map(|n| n.strip_prefix("customXml/item").and_then(|r| r.strip_suffix(".xml")).and_then(|d| d.parse::<u32>().ok()).map(|i| (i, n)))
        .filter_map(|(i, n)| {
            let text = store::part_text(pkg, n).filter(|s| store::is_store(s))?;
            Some((store::parse(&text).map(|s| s.updated).unwrap_or_default(), i, n.to_string()))
        })
        .collect()
}

/// 有效的那一份。平常只有一份；宏先加新的再删旧的，旧的没删掉时会有两份：取 `updated` 最新的，
/// 一样新取编号大的（宏读的是最后一份，就是它刚加的那份）。
fn store_part(pkg: &Package) -> Option<String> {
    store_parts(pkg).into_iter().max().map(|(_, _, name)| name)
}

pub fn read_store(pkg: &Package) -> Option<Result<DocStore, StoreError>> {
    store_part(pkg).map(|p| store::parse(&store::part_text(pkg, &p).unwrap_or_default()))
}

fn guid_from(seed: &str) -> String {
    let h = Sha256::digest(seed.as_bytes());
    let x: String = h.iter().take(16).map(|b| format!("{b:02X}")).collect();
    format!("{{{}-{}-{}-{}-{}}}", &x[0..8], &x[8..12], &x[12..16], &x[16..20], &x[20..32])
}

fn rels_root(pkg: &Package, path: &str) -> Result<XmlDoc, String> {
    match pkg.get_str(path) {
        Ok(s) => xml::parse(&s).map_err(|e| e.to_string()),
        Err(_) => xml::parse(&format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="{PKG_REL_NS}"></Relationships>"#)).map_err(|e| e.to_string()),
    }
}

fn write_store(pkg: &mut Package, store: &DocStore) -> Result<(), String> {
    let xml_bytes = store::serialize(store).into_bytes();
    // 多出来的旧部件写成同一份：不管哪边读哪一份，读到的都一样。
    let parts = store_parts(pkg);
    if !parts.is_empty() {
        for (_, _, part) in parts {
            pkg.set(&part, xml_bytes.clone());
        }
        return Ok(());
    }
    let mut n = 1;
    while pkg.get(&format!("customXml/item{n}.xml")).is_some() || pkg.get(&format!("customXml/itemProps{n}.xml")).is_some() {
        n += 1;
    }
    let item = format!("customXml/item{n}.xml");
    pkg.set(&item, xml_bytes);
    pkg.set(
        &format!("customXml/itemProps{n}.xml"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?><ds:datastoreItem ds:itemID="{}" xmlns:ds="{DS_NS}"><ds:schemaRefs><ds:schemaRef ds:uri="{STORE_NS}"/></ds:schemaRefs></ds:datastoreItem>"#,
            guid_from(&format!("{item}\u{0}{}", store.updated))
        )
        .into_bytes(),
    );
    pkg.set(
        &format!("customXml/_rels/item{n}.xml.rels"),
        format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="{PKG_REL_NS}"><Relationship Id="rId1" Type="{REL_CUSTOM_XML_PROPS}" Target="itemProps{n}.xml"/></Relationships>"#).into_bytes(),
    );
    // 文档主体 → customXml
    let mut rels = rels_root(pkg, DOC_RELS)?;
    let used: BTreeSet<String> = rels.root.els().filter_map(|e| e.attr("Id").map(str::to_string)).collect();
    let mut rid = 1;
    while used.contains(&format!("rIdPith{rid}")) {
        rid += 1;
    }
    let p = rels.root.prefix().to_string();
    let rel = El::new(q(&p, "Relationship")).with_attr("Id", &format!("rIdPith{rid}")).with_attr("Type", REL_CUSTOM_XML).with_attr("Target", &format!("../{item}"));
    rels.root.children.push(Node::El(rel));
    pkg.set(DOC_RELS, rels.to_xml().into_bytes());
    // 内容类型
    let mut ct = xml::parse(&pkg.get_str(CONTENT_TYPES).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let p = ct.root.prefix().to_string();
    if !ct.root.els().any(|e| e.local() == "Default" && e.attr("Extension").is_some_and(|x| x.eq_ignore_ascii_case("xml"))) {
        let d = El::new(q(&p, "Default")).with_attr("Extension", "xml").with_attr("ContentType", "application/xml");
        ct.root.children.insert(0, Node::El(d));
    }
    let o = El::new(q(&p, "Override")).with_attr("PartName", &format!("/customXml/itemProps{n}.xml")).with_attr("ContentType", CT_ITEM_PROPS);
    ct.root.children.push(Node::El(o));
    pkg.set(CONTENT_TYPES, ct.to_xml().into_bytes());
    Ok(())
}

// ---------- 整个文档 ----------

struct NotePart {
    kind: NoteKind,
    original: String,
    doc: XmlDoc,
    w: String,
}

fn note_key(el: &El, w: &str, kind: NoteKind) -> Option<NoteKey> {
    if !is_w(el, w, kind.element()) || !matches!(el.attr(&q(w, "type")), None | Some("normal")) {
        return None;
    }
    Some((kind, el.attr(&q(w, "id"))?.parse().ok()?))
}

pub struct CiteDoc {
    pub pkg: Package,
    pub(crate) doc: XmlDoc,
    pub(crate) w: String,
    original: String,
    notes: Vec<NotePart>,
}

pub fn open(bytes: &[u8]) -> Result<CiteDoc, String> {
    let pkg = Package::read(bytes).map_err(|e| e.to_string())?;
    let doc = xml::parse(&pkg.get_str(DOCUMENT).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let w = doc.prefix_of(NS_W).ok_or("document.xml 没有声明 WordprocessingML 命名空间")?;
    validate_controls(&doc.root, &w, None, &mut 0)?;
    let mut notes = Vec::new();
    for kind in NoteKind::ALL {
        let part = kind.part();
        if pkg.get(part).is_some() {
            let doc = xml::parse(&pkg.get_str(part).map_err(|e| e.to_string())?).map_err(|e| format!("{part}：{e}"))?;
            let w = doc.prefix_of(NS_W).ok_or_else(|| format!("{part} 没有声明 WordprocessingML 命名空间"))?;
            // 读取与转换共用入口；注 ID 必须唯一，才能建立阅读顺序映射。
            let mut ids = BTreeSet::new();
            for note in doc.root.els().filter(|e| is_w(e, &w, kind.element())) {
                if let Some(id) = note.attr(&q(&w, "id")).and_then(|id| id.parse::<i64>().ok())
                    && !ids.insert(id)
                {
                    return Err(order::duplicate_note_error(kind, id));
                }
                if let Some(key) = note_key(note, &w, kind) {
                    validate_controls(note, &w, Some(key), &mut 0)?;
                }
            }
            notes.push(NotePart { kind, original: doc.to_xml(), doc, w });
        }
    }
    Ok(CiteDoc { pkg, original: doc.to_xml(), doc, w, notes })
}

impl CiteDoc {
    pub fn store(&self) -> Option<Result<DocStore, StoreError>> {
        read_store(&self.pkg)
    }

    /// 物理顺序遍历正文与普通注；注的键供阅读顺序排序用。
    pub(crate) fn for_each_story_mut(&mut self, mut f: impl FnMut(Option<NoteKey>, &mut El, &str)) {
        f(None, &mut self.doc.root, &self.w);
        for part in &mut self.notes {
            for note in part.doc.root.els_mut() {
                if let Some(key) = note_key(note, &part.w, part.kind) {
                    f(Some(key), note, &part.w);
                }
            }
        }
    }

    /// 阅读顺序的引文及它们在各部件遍历时的序号。
    fn ordered_citations(&self) -> Vec<(usize, DocCitation)> {
        let mut index = 0;
        let mut body = Vec::new();
        collect_citations(&self.doc.root, &self.w, &mut index, &mut body);
        let mut notes = BTreeMap::new();
        for part in &self.notes {
            for note in part.doc.root.els() {
                if let Some(key) = note_key(note, &part.w, part.kind) {
                    let mut events = Vec::new();
                    collect_citations(note, &part.w, &mut index, &mut events);
                    notes.insert(key, events.into_iter().filter_map(|event| match event {
                        Event::Item(c) => Some(c),
                        Event::Reference(_) => None,
                    }).collect());
                }
            }
        }
        order::reading_order(body, notes).0
    }

    pub fn citations(&self) -> Vec<DocCitation> {
        self.ordered_citations().into_iter().map(|(_, citation)| citation).collect()
    }

    /// 按阅读顺序生成的计划，按物理位置改写各部件。
    pub fn apply(&mut self, plan: &Plan) -> Result<(), String> {
        let ordered = self.ordered_citations();
        let updates: BTreeMap<usize, _> = plan.citations.iter().filter(|u| u.changed).map(|u| ordered.get(u.index).map(|c| (c.0, u)).ok_or("刷新计划中的引文位置不在文档里")).collect::<Result<_, _>>()?;
        let paragraphs = plan.bibliography.paragraphs();
        let mut index = 0;
        self.for_each_story_mut(|key, root, w| {
            for_each_sdt_mut(root, w, &mut |sdt| {
                let tag = tag_of(sdt, w);
                if citation_id(&tag).is_some() {
                    if let Some(u) = updates.get(&index) {
                        set_inline(sdt, w, &u.runs, u.retag.as_deref());
                    }
                    index += 1;
                } else if key.is_none() && is_bibliography(&tag) {
                    set_block(sdt, w, &paragraphs, plan.bibliography.hanging_indent_pt);
                }
            });
        });
        write_store(&mut self.pkg, &plan.store)
    }

    pub fn into_bytes(mut self) -> Result<Vec<u8>, String> {
        let xml = self.doc.to_xml();
        if xml != self.original {
            self.pkg.set(DOCUMENT, xml.into_bytes());
        }
        for part in self.notes {
            let xml = part.doc.to_xml();
            if xml != part.original {
                self.pkg.set(part.kind.part(), xml.into_bytes());
            }
        }
        self.pkg.write().map_err(|e| e.to_string())
    }
}

pub struct Refreshed {
    pub bytes: Vec<u8>,
    pub plan: Plan,
}

/// 刷新（可同时切换样式）。`library` 按 uid 取文献库里的最新 CSL-JSON。
/// 写完立即独立核对；核对不通过就报错，不交付。
pub fn refresh(
    bytes: &[u8],
    style: Option<&str>,
    library: Library,
    render: &dyn Render,
    new_id: &mut dyn FnMut() -> String,
    now: &str,
) -> Result<Refreshed, String> {
    let mut d = open(bytes)?;
    let before = check::read_package(&d.pkg)?;
    let mut store = match d.store() {
        None => return Err("文档里没有 Pith 引文数据".into()),
        Some(Err(e)) => return Err(e.zh()),
        Some(Ok(s)) => s,
    };
    if let Some(s) = style {
        store.style = s.to_string();
    }
    let doc = d.citations();
    let lib = library(&referenced_items(&doc, &store))?;
    let plan = plan_refresh(&doc, &store, &lib, render, new_id, now)?;
    d.apply(&plan)?;
    let out = d.into_bytes()?;
    let after = check::read(&out)?;
    let mut problems = check::outside_changed(&before, &after);
    problems.extend(check::against_plan(&after, &plan));
    if !problems.is_empty() {
        return Err(format!("写入后核对没通过，没有交付：{}", problems.join("；")));
    }
    Ok(Refreshed { bytes: out, plan })
}
