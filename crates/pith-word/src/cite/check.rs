//! 独立核对：用 roxmltree（写入用的是 quick-xml 的可编辑树）读出引文、书目、域与控件以外的文字。
//! - `against_plan`：刷新后，文档是不是就是计划里的样子
//! - `outside_changed`：刷新前后，控件以外的文字、域、其他部件有没有被动过
//! - `verify`：不改文档，用当前数据重新排一遍，逐处比对

use std::collections::{BTreeMap, BTreeSet};

use roxmltree::{Document, Node, ParsingOptions};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::order::{self, Event, NoteKind};
use super::plan::{plan_refresh, referenced_items, DocCitation, Library, Plan, Render};
use super::store::{DocStore, StoreError};
use super::{citation_id, is_bibliography, is_ours, merge_runs, runs_signature, runs_text, zotero, Run, BIB_TAG, CITE_PREFIX, EMPTY_BIBLIOGRAPHY};
use engine_word::package::Package;
use crate::hex;
use crate::NS_W;

const CUSTOM_XML: &str = "customXml/";

/// 文档里的一个域（复杂域或简单域）
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Field {
    pub code: String,
    pub result: String,
}

/// 正文或一条注里按物理顺序排的 Pith 控件和域（核对 Zotero 转换的位置用）
#[derive(Clone, Debug)]
pub(crate) enum Slot {
    /// Pith 控件的 tag
    Control(String),
    /// `complex`：由 begin … end 组成的域（转换的位置只数它们）；简单域不转换
    Field { field: Field, complex: bool },
}

/// 转换了的一处 Zotero 引文域
pub(crate) struct ConvertedField {
    /// 在哪条注里；`None` 是正文
    pub story: Option<order::NoteKey>,
    /// 原文档里这条注（或正文）的第几个复杂域，从 0 起
    pub begin: usize,
    /// 换成的 Pith 引文 ID
    pub id: String,
}

pub struct Snapshot {
    /// 引文控件：(tag, 文字)
    pub citations: Vec<(String, Vec<Run>)>,
    /// 书目控件：每个控件的各段文字
    pub bibliographies: Vec<Vec<String>>,
    /// 正文、脚注与尾注里控件以外的文字（我们的控件记成 ⟦C⟧ / ⟦B⟧）
    pub outside: String,
    /// 同 `outside`，但 Zotero 引文域 / 书目域的显示结果也记成 ⟦C⟧ / ⟦B⟧（核对 Zotero 转换用）
    pub masked: String,
    pub fields: Vec<Field>,
    pub(crate) slots: BTreeMap<Option<order::NoteKey>, Vec<Slot>>,
    /// 部件名 → SHA-256
    pub parts: BTreeMap<String, String>,
    pub store: Option<Result<DocStore, StoreError>>,
    pub(crate) problems: Vec<String>,
}

fn is(n: &Node, local: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(NS_W) && n.tag_name().name() == local
}

fn wattr<'a>(n: &Node<'a, 'a>, name: &str) -> Option<&'a str> {
    n.attribute((NS_W, name))
}

fn child<'a>(n: Node<'a, 'a>, local: &str) -> Option<Node<'a, 'a>> {
    n.children().find(|c| is(c, local))
}

fn note_reference(n: Node) -> Option<order::NoteKey> {
    if n.tag_name().namespace() != Some(NS_W) {
        return None;
    }
    Some((NoteKind::reference(n.tag_name().name())?, wattr(&n, "id")?.parse().ok()?))
}

fn tag(sdt: Node) -> String {
    child(sdt, "sdtPr").and_then(|p| child(p, "tag")).and_then(|t| wattr(&t, "val")).unwrap_or("").to_string()
}

fn on(rpr: Option<Node>, local: &str) -> bool {
    rpr.and_then(|p| child(p, local)).is_some_and(|e| !matches!(wattr(&e, "val"), Some("0" | "false" | "off" | "none")))
}

fn runs_of(container: Node) -> Vec<Run> {
    let mut out = Vec::new();
    for r in container.descendants().filter(|n| is(n, "r")) {
        let rpr = child(r, "rPr");
        let mut text = String::new();
        for c in r.children().filter(|c| c.is_element() && c.tag_name().namespace() == Some(NS_W)) {
            match c.tag_name().name() {
                "t" => text.push_str(c.text().unwrap_or("")),
                "tab" => text.push('\t'),
                "br" | "cr" => text.push('\n'),
                _ => {}
            }
        }
        let va = rpr.and_then(|p| child(p, "vertAlign")).and_then(|e| wattr(&e, "val"));
        out.push(Run {
            text,
            italic: on(rpr, "i"),
            bold: on(rpr, "b"),
            sup: va == Some("superscript"),
            sub: va == Some("subscript"),
            small_caps: on(rpr, "smallCaps"),
            underline: on(rpr, "u"),
        });
    }
    merge_runs(out)
}

struct OpenField {
    code: String,
    result: String,
    in_result: bool,
    /// Zotero 域：显示结果在 `masked` 里记成的标记
    zotero: Option<&'static str>,
    /// 在这条注（或正文）的 `slots` 里排第几
    slot: usize,
}

struct Walk {
    citations: Vec<Event<(String, Vec<Run>)>>,
    story: Option<order::NoteKey>,
    bibliographies: Vec<Vec<String>>,
    outside: String,
    masked: String,
    fields: Vec<Field>,
    slots: BTreeMap<Option<order::NoteKey>, Vec<Slot>>,
    open: Vec<OpenField>,
}

impl Walk {
    fn in_zotero(&self) -> bool {
        self.open.iter().any(|f| f.in_result && f.zotero.is_some())
    }

    fn text(&mut self, s: &str) {
        self.outside.push_str(s);
        if !self.in_zotero() {
            self.masked.push_str(s);
        }
    }

    fn mark(&mut self, m: &str) {
        self.outside.push_str(m);
        self.masked.push_str(m);
    }

    /// 记一个控件或域，返回它在这条注（或正文）里排第几
    fn slot(&mut self, slot: Slot) -> usize {
        let slots = self.slots.entry(self.story).or_default();
        slots.push(slot);
        slots.len() - 1
    }

    fn node(&mut self, n: Node) -> Result<(), String> {
        for c in n.children().filter(|c| c.is_element()) {
            if is(&c, "txbxContent") {
                self.mark(&c.document().input_text()[c.range()]);
                continue;
            }
            if is(&c, "sdt") {
                let t = tag(c);
                if is_ours(&t) {
                    self.slot(Slot::Control(t.clone()));
                    let content = child(c, "sdtContent");
                    let citation = citation_id(&t).is_some();
                    if c.descendants().skip(1).any(|e| e.tag_name().namespace() == Some(NS_W) && matches!(e.tag_name().name(), "sdt" | "footnoteReference" | "endnoteReference" | "footnoteRef" | "endnoteRef" | "txbxContent")) {
                        let index = citation.then(|| self.citations.iter().filter(|e| matches!(e, Event::Item(_))).count());
                        return Err(order::nested_control_error(self.story, index));
                    }
                    if citation {
                        self.citations.push(Event::Item((t, content.map(runs_of).unwrap_or_default())));
                        self.mark("⟦C⟧");
                    } else if self.story.is_none() && is_bibliography(&t) {
                        let paras = content.map(|ct| ct.descendants().filter(|p| is(p, "p")).map(|p| runs_text(&runs_of(p))).collect()).unwrap_or_default();
                        self.bibliographies.push(paras);
                        self.mark("⟦B⟧");
                    } else if let Some(content) = content {
                        self.text(&runs_text(&runs_of(content)));
                    }
                    continue;
                }
            }
            if c.tag_name().namespace() == Some(NS_W) {
                if let Some((kind, id)) = note_reference(c) {
                    self.mark(&format!("⟦{}:{id}⟧", kind.element()));
                    if self.story.is_none() {
                        self.citations.push(Event::Reference((kind, id)));
                    }
                }
                match c.tag_name().name() {
                    "footnoteRef" | "endnoteRef" => self.mark(&format!("⟦{}⟧", c.tag_name().name())),
                    "t" => {
                        let s = c.text().unwrap_or("");
                        self.text(s);
                        if let Some(f) = self.open.last_mut().filter(|f| f.in_result) {
                            f.result.push_str(s);
                        }
                    }
                    "tab" if n.tag_name().name() == "r" => self.text("\t"),
                    "br" | "cr" if n.tag_name().name() == "r" => self.text("\n"),
                    "instrText" => {
                        if let Some(f) = self.open.last_mut() {
                            f.code.push_str(c.text().unwrap_or(""));
                        }
                    }
                    "fldChar" => match wattr(&c, "fldCharType") {
                        Some("begin") => {
                            // 域的内容到 end 才齐，先占住 begin 的位置
                            let slot = self.slot(Slot::Field { field: Field { code: String::new(), result: String::new() }, complex: true });
                            self.open.push(OpenField { code: String::new(), result: String::new(), in_result: false, zotero: None, slot });
                        }
                        Some("separate") => {
                            if let Some(f) = self.open.last_mut() {
                                f.in_result = true;
                                f.zotero = match zotero::field_kind(&f.code) {
                                    Some(zotero::FieldKind::Citation) => Some("⟦C⟧"),
                                    Some(zotero::FieldKind::Bibliography) => Some("⟦B⟧"),
                                    None => None,
                                };
                            }
                        }
                        Some("end") => {
                            if let Some(f) = self.open.pop() {
                                if let Some(m) = f.zotero.filter(|_| f.in_result)
                                    && !self.in_zotero()
                                {
                                    self.masked.push_str(m);
                                }
                                let field = Field { code: f.code.trim().to_string(), result: f.result };
                                if let Some(slot) = self.slots.get_mut(&self.story).and_then(|s| s.get_mut(f.slot)) {
                                    *slot = Slot::Field { field: field.clone(), complex: true };
                                }
                                self.fields.push(field);
                            }
                        }
                        _ => {}
                    },
                    "fldSimple" => {
                        let result = c.descendants().filter(|t| is(t, "t")).filter_map(|t| t.text()).collect();
                        let field = Field { code: wattr(&c, "instr").unwrap_or("").trim().to_string(), result };
                        self.slot(Slot::Field { field: field.clone(), complex: false });
                        self.fields.push(field);
                    }
                    _ => {}
                }
            }
            self.node(c)?;
            if is(&c, "p") {
                self.text("\n");
            }
        }
        Ok(())
    }
}

pub fn read_package(pkg: &Package) -> Result<Snapshot, String> {
    let xml = pkg.get_str(super::docx::DOCUMENT).map_err(|e| e.to_string())?;
    let doc = Document::parse_with_options(&xml, ParsingOptions { allow_dtd: true, ..ParsingOptions::default() }).map_err(|e| format!("document.xml 解析失败：{e}"))?;
    let mut w = Walk { citations: Vec::new(), story: None, bibliographies: Vec::new(), outside: String::new(), masked: String::new(), fields: Vec::new(), slots: BTreeMap::new(), open: Vec::new() };
    w.node(doc.root())?;
    let body = std::mem::take(&mut w.citations);
    let mut notes = BTreeMap::new();
    for kind in NoteKind::ALL {
        let part = kind.part();
        if pkg.get(part).is_none() {
            continue;
        }
        let xml = pkg.get_str(part).map_err(|e| e.to_string())?;
        let doc = Document::parse_with_options(&xml, ParsingOptions { allow_dtd: true, ..ParsingOptions::default() }).map_err(|e| format!("{part} 解析失败：{e}"))?;
        w.mark(&format!("⟦{part}⟧"));
        let mut ids = BTreeSet::new();
        for note in doc.root_element().children().filter(|n| is(n, kind.element())) {
            w.open.clear();
            let id = wattr(&note, "id").and_then(|id| id.parse::<i64>().ok());
            if let Some(id) = id
                && !ids.insert(id)
            {
                return Err(order::duplicate_note_error(kind, id));
            }
            if let Some(id) = id.filter(|_| matches!(wattr(&note, "type"), None | Some("normal"))) {
                w.mark(&format!("⟦{}:{id}⟧", kind.element()));
                w.story = Some((kind, id));
                w.node(note)?;
                notes.insert((kind, id), std::mem::take(&mut w.citations).into_iter().filter_map(|event| match event {
                    Event::Item(c) => Some(c),
                    Event::Reference(_) => None,
                }).collect());
            } else {
                // 特殊注整段保留，不计入引文或域。
                w.mark(&xml[note.range()]);
            }
        }
    }
    let (citations, unreferenced) = order::reading_order(body, notes);
    let problems = unreferenced.into_iter().filter_map(|(key, citations)| {
        let zotero = w.slots.get(&Some(key)).is_some_and(|s| s.iter().any(|s| matches!(s, Slot::Field { field, .. } if is_zotero(field))));
        let (what, then) = match (!citations.is_empty(), zotero) {
            (false, false) => return None,
            (true, false) => ("引文", "引文没有编号"),
            (false, true) => ("Zotero 域", "Zotero 域不转换"),
            (true, true) => ("引文和 Zotero 域", "引文没有编号，Zotero 域不转换"),
        };
        Some(format!("{} {} 含{what}但正文没有注码，Word 不显示这条注，里面的{then}", key.0.name(), key.1))
    }).collect();
    let parts = pkg.names().into_iter().map(|n| (n.to_string(), hex(&Sha256::digest(pkg.get(n).unwrap_or(&[]))))).collect();
    Ok(Snapshot { citations, bibliographies: w.bibliographies, outside: w.outside, masked: w.masked, fields: w.fields, slots: w.slots, parts, store: super::docx::read_store(pkg), problems })
}

pub fn read(bytes: &[u8]) -> Result<Snapshot, String> {
    read_package(&Package::read(bytes).map_err(|e| e.to_string())?)
}

#[derive(Clone, Debug, Serialize)]
pub struct ZoteroFields {
    pub citations: usize,
    pub bibliographies: usize,
    /// 所有 Zotero 域（代码 + 显示结果）的指纹：刷新前后应相同
    pub digest: String,
}

pub fn zotero_fields(fields: &[Field]) -> ZoteroFields {
    let z: Vec<&Field> = fields.iter().filter(|f| f.code.starts_with("ADDIN ZOTERO_")).collect();
    let joined: Vec<String> = z.iter().map(|f| format!("{}\u{0}{}", f.code, f.result)).collect();
    ZoteroFields {
        citations: z.iter().filter(|f| f.code.starts_with("ADDIN ZOTERO_ITEM")).count(),
        bibliographies: z.iter().filter(|f| f.code.starts_with("ADDIN ZOTERO_BIBL")).count(),
        digest: hex(&Sha256::digest(joined.join("\u{1}").as_bytes())),
    }
}

/// 刷新前后：控件以外的文字、域、其他部件都不该变（只允许正文、脚注、尾注、数据部件与新建数据部件要用的关系 / 内容类型变）
pub fn outside_changed(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let mut out = Vec::new();
    if before.outside != after.outside {
        out.push("引文控件以外的文字变了".into());
    }
    if before.citations.len() != after.citations.len() || before.bibliographies.len() != after.bibliographies.len() {
        out.push("引文 / 书目控件的个数变了".into());
    }
    if before.fields != after.fields {
        out.push("文档里的域（含 Zotero 引文）变了".into());
    }
    out.extend(parts_changed(before, after));
    out
}

/// 部件：只允许正文、脚注、尾注、数据部件与新建数据部件要用的关系 / 内容类型变
fn parts_changed(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let mut out = Vec::new();
    let new_store = before.store.is_none();
    let may_change = |p: &str| p == super::docx::DOCUMENT || NoteKind::ALL.iter().any(|k| p == k.part()) || p.starts_with(CUSTOM_XML) || (new_store && (p == "word/_rels/document.xml.rels" || p == "[Content_Types].xml"));
    for (p, h) in &before.parts {
        match after.parts.get(p) {
            None => out.push(format!("部件 {p} 不见了")),
            Some(h2) if h2 != h && !may_change(p) => out.push(format!("部件 {p} 被改了")),
            _ => {}
        }
    }
    for p in after.parts.keys().filter(|p| !before.parts.contains_key(*p)) {
        if !p.starts_with(CUSTOM_XML) {
            out.push(format!("多出了部件 {p}"));
        }
    }
    out
}

/// 书目紧挨着的段落分隔不算（Zotero 书目域在段落里、结束的那段还有段落标记，Pith 书目控件是块级）。
/// 书目前后的段落本身转换时不碰（只换书目域所在的那几段）。
fn normalize_masked(s: &str) -> String {
    let parts: Vec<&str> = s.split("⟦B⟧").collect();
    let n = parts.len();
    parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let p = if i > 0 { p.trim_start_matches('\n') } else { p };
            if i + 1 < n { p.trim_end_matches('\n') } else { p }
        })
        .collect::<Vec<_>>()
        .join("⟦B⟧")
}

/// 第一处不同附近的文字（报错用）
fn where_differs(a: &str, b: &str) -> String {
    let (ac, bc): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let i = ac.iter().zip(&bc).take_while(|(x, y)| x == y).count();
    let show = |v: &[char]| v[i.saturating_sub(20)..(i + 20).min(v.len())].iter().collect::<String>().replace('\n', "⏎");
    format!("第 {} 个字附近：原来「{}」，现在「{}」", i + 1, show(&ac), show(&bc))
}

fn is_zotero(f: &Field) -> bool {
    zotero::field_kind(&f.code).is_some()
}

/// Zotero 转换前后：Zotero 域以外的文字、别的域、其他部件都没变；转换了的域在原位置变成了对应的 Pith 控件，没转换的原样留着。
/// 按物理位置核对（哪条注、第几个域），不按域代码找：两处的域代码可能完全一样。
/// `bibliography`：转换了的书目域是引文换完以后正文里的第几个复杂域，从 0 起。
pub(crate) fn zotero_converted(before: &Snapshot, after: &Snapshot, converted: &[ConvertedField], bibliography: Option<usize>) -> Vec<String> {
    let mut out = Vec::new();
    let (a, b) = (normalize_masked(&before.masked), normalize_masked(&after.masked));
    if a != b {
        out.push(format!("Zotero 引文以外的文字变了（{}）", where_differs(&a, &b)));
    }
    // 从原文档的位置推出转换后该是什么样，再逐处比
    let mut expected = before.slots.clone();
    for c in converted {
        let at = before.slots.get(&c.story).and_then(|s| nth_field(s, c.begin, zotero::FieldKind::Citation));
        match at.and_then(|i| expected.get_mut(&c.story)?.get_mut(i)) {
            Some(slot) => *slot = Slot::Control(format!("{CITE_PREFIX}{}", c.id)),
            None => out.push(format!("转换的引文在原文档里找不到（{}第 {} 个域）", story_name(c.story), c.begin + 1)),
        }
    }
    if let Some(begin) = bibliography {
        let body = expected.entry(None).or_default();
        match nth_field(body, begin, zotero::FieldKind::Bibliography) {
            Some(i) => body[i] = Slot::Control(BIB_TAG.into()),
            None => out.push("转换的书目在原文档里找不到".into()),
        }
    }
    let fresh: BTreeSet<&str> = converted.iter().map(|c| c.id.as_str()).collect();
    let same = |e: &Slot, a: &Slot| match (e, a) {
        // 原来就有的引文控件刷新时可能换新 ID（重复的），换得对不对由 `against_plan` 核对
        (Slot::Control(e), Slot::Control(a)) => e == a || citation_id(e).is_some_and(|id| !fresh.contains(id)) && citation_id(a).is_some_and(|id| !fresh.contains(id)),
        (Slot::Field { field: e, .. }, Slot::Field { field: a, .. }) => e == a,
        _ => false,
    };
    let stories: BTreeSet<_> = expected.keys().chain(after.slots.keys()).copied().collect();
    for story in stories {
        let (e, a) = (expected.get(&story).map_or(&[][..], Vec::as_slice), after.slots.get(&story).map_or(&[][..], Vec::as_slice));
        if let Some(i) = (0..e.len().max(a.len())).find(|&i| !matches!((e.get(i), a.get(i)), (Some(e), Some(a)) if same(e, a))) {
            out.push(format!("{}第 {} 处域或控件和转换的位置对不上", story_name(story), i + 1));
        }
    }
    out.extend(parts_changed(before, after));
    out
}

/// 第 `begin` 个复杂域的下标；它不是 `kind` 时没有
fn nth_field(slots: &[Slot], begin: usize, kind: zotero::FieldKind) -> Option<usize> {
    let (i, slot) = slots.iter().enumerate().filter(|(_, s)| matches!(s, Slot::Field { complex: true, .. })).nth(begin)?;
    matches!(slot, Slot::Field { field, .. } if zotero::field_kind(&field.code) == Some(kind)).then_some(i)
}

fn story_name(story: Option<order::NoteKey>) -> String {
    story.map_or_else(|| "正文".into(), |(kind, id)| format!("{} {id} ", kind.name()))
}

/// 刷新后：每处改写的引文、每个书目控件、数据部件，是不是就是计划里的样子
pub fn against_plan(after: &Snapshot, plan: &Plan) -> Vec<String> {
    let mut out = Vec::new();
    for u in &plan.citations {
        let n = u.index + 1;
        match after.citations.get(u.index) {
            None => out.push(format!("第 {n} 处引文不见了")),
            Some((tag, runs)) => {
                if citation_id(tag) != Some(u.citation_id.as_str()) {
                    out.push(format!("第 {n} 处引文的 ID 不对"));
                }
                if *runs != merge_runs(u.runs.clone()) {
                    out.push(format!("第 {n} 处引文是「{}」，应为「{}」", runs_text(runs), u.text));
                }
            }
        }
    }
    let expected: Vec<String> = plan.bibliography.paragraphs().iter().map(|p| runs_text(p)).collect();
    for (i, b) in after.bibliographies.iter().enumerate() {
        if *b != expected {
            out.push(format!("第 {} 个书目与计划不一致", i + 1));
        }
    }
    match &after.store {
        Some(Ok(s)) if *s == plan.store => {}
        Some(Ok(_)) => out.push("数据部件与计划不一致".into()),
        Some(Err(e)) => out.push(format!("数据部件读不回来：{}", e.zh())),
        None => out.push("数据部件没写进去".into()),
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn line_breaks_next_to_the_bibliography_do_not_count() {
        use super::normalize_masked as n;
        assert_eq!(n("参考文献\n⟦B⟧\n\n\n附录"), "参考文献⟦B⟧附录");
        assert_eq!(n("a\n⟦B⟧b⟦C⟧\n"), "a⟦B⟧b⟦C⟧\n");
        assert_eq!(n("no bib\n"), "no bib\n");
    }

    /// 两处域代码和显示的字都一样，换掉的是另一处：核对要认出来
    #[test]
    fn zotero_check_goes_by_position_not_by_code() {
        use crate::cite::fixture;
        use engine_word::package::Package;
        let snap = |first: &str, second: &str| {
            let mut pkg = Package::read(&fixture::seed("apa", false)).unwrap();
            let xml = pkg.get_str(crate::cite::docx::DOCUMENT).unwrap().replace("<w:sectPr>", &format!("<w:p>{first}</w:p><w:p>{second}</w:p><w:sectPr>"));
            pkg.set(crate::cite::docx::DOCUMENT, xml.into_bytes());
            super::read_package(&pkg).unwrap()
        };
        let field = fixture::zotero_field();
        let control = fixture::cite("new", 90);
        let before = snap(&field, &field);
        let second = [super::ConvertedField { story: None, begin: 1, id: "new".into() }];
        assert!(super::zotero_converted(&before, &snap(&field, &control), &second, None).is_empty());
        for wrong in [snap(&control, &field), snap(&field, &fixture::cite("other", 90)), snap(&control, &control), snap(&field, &field)] {
            assert!(!super::zotero_converted(&before, &wrong, &second, None).is_empty());
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CitationCheck {
    pub index: usize,
    pub tag: String,
    pub actual: String,
    pub expected: Option<String>,
    pub ok: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BibliographyCheck {
    pub count: usize,
    pub ok: bool,
    pub expected: Vec<String>,
    pub actual: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub ok: bool,
    pub style: Option<String>,
    pub citations: Vec<CitationCheck>,
    pub bibliography: BibliographyCheck,
    pub zotero: ZoteroFields,
    pub problems: Vec<String>,
}

/// 不改文档：用文档数据（加文献库的最新数据）重新排一遍，逐处比对引文与书目。
/// 排不了（没有数据、数据太新、排版器出错）时也交回报告，把别的已发现的问题一起列上。
pub fn verify(
    bytes: &[u8],
    library: Library,
    render: &dyn Render,
) -> Result<Report, String> {
    let snap = read(bytes)?;
    let zotero = zotero_fields(&snap.fields);
    let mut problems = snap.problems.clone();
    let bib_count = snap.bibliographies.len();
    let wrong_bib_count = format!("书目控件应有 1 个，实际 {bib_count} 个");
    let actual = snap.bibliographies.first().cloned().unwrap_or_default();
    let doc: Vec<DocCitation> = snap.citations.iter().map(|(t, r)| DocCitation { tag: t.clone(), signature: Some(runs_signature(r)) }).collect();
    let planned = match &snap.store {
        None => Err("文档里没有 Pith 引文数据".to_string()),
        Some(Err(e)) => Err(e.zh()),
        Some(Ok(store)) => library(&referenced_items(&doc, store))
            .and_then(|lib| plan_refresh(&doc, store, &lib, render, &mut || "verify-new-id".to_string(), &store.updated))
            .map_err(|e| format!("没法重新排版来比对：{e}")),
    };
    let plan = match planned {
        Ok(plan) => plan,
        Err(e) => {
            problems.push(e);
            // 没用过 Pith 的文档本来就没有书目，不报
            if bib_count > 1 || (bib_count == 0 && !doc.is_empty()) {
                problems.push(wrong_bib_count);
            }
            let style = snap.store.and_then(Result::ok).map(|s| s.style);
            let bibliography = BibliographyCheck { count: bib_count, ok: false, expected: Vec::new(), actual };
            return Ok(Report { ok: false, style, citations: Vec::new(), bibliography, zotero, problems });
        }
    };
    let by_index: BTreeMap<usize, _> = plan.citations.iter().map(|u| (u.index, u)).collect();
    let citations: Vec<CitationCheck> = snap
        .citations
        .iter()
        .enumerate()
        .map(|(index, (tag, runs))| {
            let u = by_index.get(&index);
            CitationCheck { index, tag: tag.clone(), actual: runs_text(runs), expected: u.map(|u| u.text.clone()), ok: u.is_some_and(|u| !u.changed) }
        })
        .collect();
    for c in citations.iter().filter(|c| !c.ok) {
        problems.push(format!("第 {} 处引文不一致：现为「{}」，应为「{}」", c.index + 1, c.actual, c.expected.as_deref().unwrap_or("（无法生成）")));
    }
    problems.extend(plan.issues.iter().map(|i| i.zh()));
    let expected: Vec<String> = if plan.bibliography.texts.is_empty() { vec![EMPTY_BIBLIOGRAPHY.to_string()] } else { plan.bibliography.texts.clone() };
    let bib_ok = bib_count == 1 && actual == expected;
    if bib_count != 1 {
        problems.push(wrong_bib_count);
    } else if !bib_ok {
        problems.push("书目与当前引文不一致，需要刷新".into());
    }
    Ok(Report {
        ok: problems.is_empty(),
        style: Some(plan.store.style),
        citations,
        bibliography: BibliographyCheck { count: bib_count, ok: bib_ok, expected, actual },
        zotero,
        problems,
    })
}
