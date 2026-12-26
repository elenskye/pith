//! 交稿副本（Final Copy）：.docx 里的 Pith 引文、书目控件拆掉外壳、里面的内容原样留下，数据部件连同它的关系、内容类型去掉。
//! 只算新文件的字节，原稿不动。正文、注、页眉页脚、文本框里的都拆，套在别的控件里、互相套着的也拆。
//!
//! 写完用 roxmltree（写入用的是可编辑树）独立核对：除了拆掉的外壳，每个部件的段落文字、元素、属性都和原稿一样，
//! 别的部件逐字节一样，没有 Pith 的标签和数据留下。核对不过不交付。

use std::collections::BTreeSet;

use engine_word::package::{relationships, Package};
use roxmltree::{Document, Node as RoNode, ParsingOptions};

use super::docx::{is_w, q, tag_of, CONTENT_TYPES, DOCUMENT};
use super::is_ours;
use super::store::{is_store, part_text, STORE_NS};
use crate::xml::{self, El, Node};
use crate::NS_W;

const NS_STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
/// 旧的 .doc 和加了密码的 .docx 都是 OLE 复合文件
const OLE: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0];
const CUSTOM_XML: &str = "customXml/";

#[derive(Clone, Debug, PartialEq)]
pub enum FlattenError {
    /// 不是 .docx（旧的 .doc，或加了密码）
    NotDocx,
    /// Strict Open XML
    Strict,
    /// 文档里没有 Pith 的东西
    NoPith,
    /// 读不懂
    Damaged(String),
    /// 写出来的和原稿对不上，没有交付
    Mismatch(Vec<String>),
}

impl FlattenError {
    pub fn zh(&self) -> String {
        match self {
            Self::NotDocx => "不是 .docx（旧的 .doc 或加了密码）".into(),
            Self::Strict => "是 Strict Open XML 格式".into(),
            Self::NoPith => "文档里没有 Pith 引文".into(),
            Self::Damaged(e) => format!("文档读不懂：{e}"),
            Self::Mismatch(p) => format!("副本和原稿对不上，没有交付：{}", p.join("；")),
        }
    }

    /// Word 里的提示一律英文
    pub fn en(&self) -> String {
        match self {
            Self::NotDocx => "Final Copy needs a .docx file without a password. Save this document as Word Document (.docx) first.",
            Self::Strict => "Final Copy cannot read the Strict Open XML format. Save this document as Word Document (.docx) first.",
            Self::NoPith => "This document has no Pith citations.",
            Self::Damaged(_) => "Pith could not read this document.",
            Self::Mismatch(_) => "The copy did not match the original, so Pith did not save it.",
        }
        .into()
    }
}

/// 拆掉 `el` 里所有 Pith 控件的外壳，返回拆了几个
fn unwrap_controls(el: &mut El, w: &str) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < el.children.len() {
        let Node::El(c) = &mut el.children[i] else {
            i += 1;
            continue;
        };
        if is_w(c, w, "sdt") && is_ours(&tag_of(c, w)) {
            let inner = c.child_mut(&q(w, "sdtContent")).map(|ct| std::mem::take(&mut ct.children)).unwrap_or_default();
            el.children.splice(i..=i, inner);
            n += 1;
            // 里面可能还套着一个：从换进来的第一个接着看
            continue;
        }
        n += unwrap_controls(c, w);
        i += 1;
    }
    n
}

/// Word 的正文类部件（正文、注、页眉页脚、批注、词库……）
fn is_story(name: &str) -> bool {
    name.starts_with("word/") && name.ends_with(".xml")
}

fn folder(part: &str) -> &str {
    part.rsplit_once('/').map_or("", |(d, _)| d)
}

/// 关系里写的 Target 指的是哪个部件；`base` 是关系主人所在的文件夹
fn resolve(base: &str, target: &str) -> String {
    let mut out: Vec<&str> = if target.starts_with('/') { Vec::new() } else { base.split('/').filter(|s| !s.is_empty()).collect() };
    for s in target.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    out.join("/")
}

/// `x/_rels/y.rels` 的主人在哪个文件夹（`x`）
fn rels_base(rels: &str) -> &str {
    folder(folder(rels))
}

fn rels_of(part: &str) -> String {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    format!("{dir}/_rels/{file}.rels")
}

fn is_item(name: &str) -> bool {
    name.starts_with(CUSTOM_XML) && !name.contains("/_rels/") && !is_props(name)
}

fn is_props(name: &str) -> bool {
    name.starts_with(CUSTOM_XML) && name.rsplit_once('/').is_some_and(|(_, file)| file.starts_with("itemProps") && file.ends_with(".xml"))
}

/// 属性部件里写着它管的是 Pith 的数据
fn props_are_ours(xml: &str) -> bool {
    Document::parse(xml).is_ok_and(|d| d.descendants().any(|n| n.tag_name().name() == "schemaRef" && n.attributes().any(|a| a.name() == "uri" && a.value() == STORE_NS)))
}

/// 一份关系里指着的部件
fn targets(pkg: &Package, rels: &str) -> Vec<String> {
    let Some(doc) = part_text(pkg, rels).and_then(|x| xml::parse(&x).ok()) else { return Vec::new() };
    doc.root.els().filter(|r| r.attr("TargetMode") != Some("External")).filter_map(|r| r.attr("Target")).map(|t| resolve(rels_base(rels), t)).collect()
}

/// Pith 的数据部件，连同只给它用的属性部件和关系；数据不在了、单剩下的属性部件也算
fn data_parts(pkg: &Package) -> BTreeSet<String> {
    let names = pkg.names();
    let mut out: BTreeSet<String> = names.iter().filter(|n| is_item(n) && part_text(pkg, n).is_some_and(|s| is_store(&s))).map(|n| n.to_string()).collect();
    let rels: Vec<String> = out.iter().map(|n| rels_of(n)).filter(|r| pkg.get(r).is_some()).collect();
    let theirs: BTreeSet<String> = rels.iter().flat_map(|r| targets(pkg, r)).collect();
    out.extend(rels);
    // 别的部件还指着的属性部件留下
    let used: BTreeSet<String> = names.iter().filter(|n| n.ends_with(".rels") && !out.contains(**n)).flat_map(|n| targets(pkg, n)).collect();
    out.extend(names.iter().filter(|n| is_props(n) && !used.contains(**n)).filter(|n| theirs.contains(**n) || part_text(pkg, n).is_some_and(|s| props_are_ours(&s))).map(|n| n.to_string()));
    out
}

fn damaged(e: impl std::fmt::Display) -> FlattenError {
    FlattenError::Damaged(e.to_string())
}

pub fn flatten(bytes: &[u8]) -> Result<Vec<u8>, FlattenError> {
    if bytes.starts_with(OLE) {
        return Err(FlattenError::NotDocx);
    }
    let before = Package::read(bytes).map_err(|_| FlattenError::NotDocx)?;
    let main = before.get_str(DOCUMENT).map_err(damaged)?;
    if main.contains(NS_STRICT) {
        return Err(FlattenError::Strict);
    }
    let mut pkg = before.clone();
    let mut controls = 0;
    for name in before.names().into_iter().filter(|n| is_story(n)) {
        // 主题、字体表这类里没有控件：没有我们的标签就不解析，按原字节留着
        let Ok(text) = before.get_str(name) else { continue };
        if !text.contains("pith:") {
            continue;
        }
        let mut doc = xml::parse(&text).map_err(damaged)?;
        let Some(w) = doc.prefix_of(NS_W) else { continue };
        let n = unwrap_controls(&mut doc.root, &w);
        if n > 0 {
            controls += n;
            pkg.set(name, doc.to_xml().into_bytes());
        }
    }
    let gone = data_parts(&before);
    if controls == 0 && gone.is_empty() {
        return Err(FlattenError::NoPith);
    }
    if !gone.is_empty() {
        for name in &gone {
            pkg.remove(name);
        }
        for name in before.names().into_iter().filter(|n| n.ends_with(".rels") && !gone.contains(*n)) {
            drop_entries(&mut pkg, name, |e| e.attr("Target").is_some_and(|t| e.attr("TargetMode") != Some("External") && gone.contains(&resolve(rels_base(name), t))))?;
        }
        drop_entries(&mut pkg, CONTENT_TYPES, |e| e.attr("PartName").is_some_and(|p| gone.contains(p.trim_start_matches('/'))))?;
    }
    let out = pkg.write().map_err(damaged)?;
    let after = Package::read(&out).map_err(damaged)?;
    let problems = differences(&before, &after);
    if problems.is_empty() { Ok(out) } else { Err(FlattenError::Mismatch(problems)) }
}

/// 去掉根元素下符合条件的条目（关系、内容类型）；没有就不改这个部件
fn drop_entries(pkg: &mut Package, part: &str, drop: impl Fn(&El) -> bool) -> Result<(), FlattenError> {
    let mut doc = xml::parse(&part_text(pkg, part).ok_or_else(|| damaged(part))?).map_err(damaged)?;
    let before = doc.root.children.len();
    doc.root.children.retain(|n| !matches!(n, Node::El(e) if drop(e)));
    if doc.root.children.len() != before {
        pkg.set(part, doc.to_xml().into_bytes());
    }
    Ok(())
}

// ---------- 独立核对 ----------

fn is(n: &RoNode, local: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(NS_W) && n.tag_name().name() == local
}

fn our_control(n: &RoNode) -> bool {
    is(n, "sdt")
        && n.children()
            .find(|c| is(c, "sdtPr"))
            .and_then(|p| p.children().find(|c| is(c, "tag")))
            .and_then(|t| t.attribute((NS_W, "val")))
            .is_some_and(is_ours)
}

/// 一个部件摊平成记号：元素的头尾、属性、文字。我们的控件只留里面的内容。`paragraphs` 是各段的文字。
#[derive(Default, PartialEq)]
struct Flat {
    tokens: Vec<String>,
    paragraphs: Vec<String>,
    controls: usize,
}

impl Flat {
    fn walk(&mut self, n: RoNode) {
        for c in n.children() {
            if our_control(&c) {
                self.controls += 1;
                for content in c.children().filter(|x| is(x, "sdtContent")) {
                    self.walk(content);
                }
                continue;
            }
            if c.is_text() {
                // 外壳去掉后前后两段文字（多半是排版用的空白）会连成一个节点
                let text = c.text().unwrap_or("");
                match self.tokens.last_mut().filter(|t| t.starts_with("t:")) {
                    Some(last) => last.push_str(text),
                    None => self.tokens.push(format!("t:{text}")),
                }
                continue;
            }
            if !c.is_element() {
                continue;
            }
            if is(&c, "p") {
                // 文本框里的段落也各算一段：先占住这一段的位置
                self.paragraphs.push(own_text(c));
            }
            let mut attrs: Vec<String> = c.attributes().map(|a| format!("{}|{}={}", a.namespace().unwrap_or(""), a.name(), a.value())).collect();
            attrs.sort();
            self.tokens.push(format!("<{}|{} {}", c.tag_name().namespace().unwrap_or(""), c.tag_name().name(), attrs.join(" ")));
            self.walk(c);
            self.tokens.push(">".into());
        }
    }

    fn read(xml: &str) -> Result<Flat, String> {
        let doc = Document::parse_with_options(xml, ParsingOptions { allow_dtd: true, ..ParsingOptions::default() }).map_err(|e| e.to_string())?;
        let mut f = Flat::default();
        f.walk(doc.root());
        Ok(f)
    }
}

/// 一段自己的文字，不含文本框里另起的段落
fn own_text(p: RoNode) -> String {
    let mut out = String::new();
    for c in p.children() {
        if is(&c, "t") {
            out.push_str(c.text().unwrap_or(""));
        } else if is(&c, "tab") && is(&p, "r") {
            out.push('\t');
        } else if is(&c, "br") || is(&c, "cr") {
            out.push('\n');
        } else if c.is_element() && !is(&c, "p") {
            out.push_str(&own_text(c));
        }
    }
    out
}

/// 关系、内容类型里的条目：(整条, 指向哪个部件)
fn entries(pkg: &Package, part: &str) -> BTreeSet<(String, Option<String>)> {
    let text = part_text(pkg, part).unwrap_or_default();
    let Ok(doc) = Document::parse(&text) else { return BTreeSet::new() };
    let base = if part == CONTENT_TYPES { "" } else { rels_base(part) };
    doc.root_element()
        .children()
        .filter(|n| n.is_element())
        .map(|n| {
            let mut attrs: Vec<String> = n.attributes().map(|a| format!("{}={}", a.name(), a.value())).collect();
            attrs.sort();
            let target = n.attribute("Target").or_else(|| n.attribute("PartName")).map(|t| resolve(base, t));
            (format!("{} {}", n.tag_name().name(), attrs.join(" ")), target)
        })
        .collect()
}

fn holds_data(pkg: &Package, name: &str) -> bool {
    is_item(name) && part_text(pkg, name).is_some_and(|s| is_store(&s))
}

/// 可以去掉的部件：Pith 的数据、它的关系、关系指着的属性部件，和没有主人的 Pith 属性部件
fn removable(pkg: &Package) -> BTreeSet<String> {
    let linked = |rels: &str| relationships(pkg, rels).into_iter().map(|(_, _, target, _)| resolve(rels_base(rels), &target)).collect::<Vec<_>>();
    let mut out = BTreeSet::new();
    for name in pkg.names().into_iter().filter(|n| holds_data(pkg, n)) {
        let rels = rels_of(name);
        out.insert(name.to_string());
        out.extend(linked(&rels));
        out.insert(rels);
    }
    out.extend(orphans(pkg));
    // 别家的部件还指着的不能去
    for rels in pkg.names().into_iter().filter(|n| n.starts_with(CUSTOM_XML) && n.ends_with(".rels") && !out.contains(*n)).collect::<Vec<_>>() {
        for t in linked(rels) {
            out.remove(&t);
        }
    }
    out
}

/// 写着管 Pith 数据、却没有哪个 customXml 部件指着的属性部件
fn orphans(pkg: &Package) -> Vec<String> {
    let owned: BTreeSet<String> = pkg.names().into_iter().filter(|n| n.ends_with(".rels")).flat_map(|r| targets(pkg, r)).collect();
    pkg.names().into_iter().filter(|n| is_props(n) && !owned.contains(*n) && part_text(pkg, n).is_some_and(|s| props_are_ours(&s))).map(str::to_string).collect()
}

/// 副本和原稿的差别，除了该去掉的那些
fn differences(before: &Package, after: &Package) -> Vec<String> {
    let mut out = Vec::new();
    let kept: BTreeSet<&str> = after.names().into_iter().collect();
    let removable = removable(before);
    for name in &kept {
        if before.get(name).is_none() {
            out.push(format!("多出了部件 {name}"));
        }
        if holds_data(after, name) {
            out.push(format!("{name} 里还有 Pith 的数据"));
        }
    }
    out.extend(orphans(after).into_iter().map(|n| format!("{n} 里还有 Pith 的数据")));
    for name in before.names() {
        if !kept.contains(name) {
            if !removable.contains(name) {
                out.push(format!("部件 {name} 不见了"));
            }
            continue;
        }
        let (a, b) = (before.get(name), after.get(name));
        if is_story(name) {
            let (Ok(sa), Ok(sb)) = (before.get_str(name), after.get_str(name)) else {
                if a != b {
                    out.push(format!("部件 {name} 被改了"));
                }
                continue;
            };
            if a == b && !sb.contains("pith:") {
                continue;
            }
            match (Flat::read(&sa), Flat::read(&sb)) {
                (Ok(fa), Ok(fb)) => {
                    if fb.controls > 0 {
                        out.push(format!("{name} 里还有 Pith 控件"));
                    }
                    if fa.paragraphs != fb.paragraphs {
                        let i = fa.paragraphs.iter().zip(&fb.paragraphs).take_while(|(x, y)| x == y).count();
                        out.push(format!("{name} 第 {} 段的文字变了", i + 1));
                    } else if fa.tokens != fb.tokens {
                        out.push(format!("{name} 的格式或结构变了"));
                    }
                }
                (Err(e), _) | (_, Err(e)) => out.push(format!("{name} 解析失败：{e}")),
            }
        } else if name.ends_with(".rels") || name == CONTENT_TYPES {
            // 少掉的只能指向去掉的部件，一条也不能多、不能改
            let (ea, eb) = (entries(before, name), entries(after, name));
            let gone = |target: &Option<String>| target.as_deref().is_some_and(|t| removable.contains(t) && !kept.contains(t));
            if !eb.is_subset(&ea) || !ea.difference(&eb).all(|(_, t)| gone(t)) {
                out.push(format!("{name} 多改了条目"));
            }
        } else if a != b {
            out.push(format!("部件 {name} 被改了"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relationship_targets() {
        assert_eq!(resolve("word", "../customXml/item1.xml"), "customXml/item1.xml");
        assert_eq!(resolve("word", "/customXml/item1.xml"), "customXml/item1.xml");
        assert_eq!(resolve("customXml", "itemProps1.xml"), "customXml/itemProps1.xml");
        assert_eq!((rels_base("word/_rels/document.xml.rels"), rels_base("_rels/.rels")), ("word", ""));
        assert_eq!(rels_of("customXml/item1.xml"), "customXml/_rels/item1.xml.rels");
    }

    /// 核对自己要认得出动过的地方
    #[test]
    fn the_check_sees_changes() {
        let bytes = crate::cite::fixture::seed("apa", true);
        let before = Package::read(&bytes).unwrap();
        let good = Package::read(&flatten(&bytes).unwrap()).unwrap();
        assert!(differences(&before, &good).is_empty());
        let doc = good.get_str(DOCUMENT).unwrap();
        let with = |part: &str, text: String| {
            let mut p = good.clone();
            p.set(part, text.into_bytes());
            differences(&before, &p)
        };
        assert!(with(DOCUMENT, doc.replacen("政治效能感", "政治效能", 1))[0].contains("第 2 段"));
        assert!(with(DOCUMENT, doc.replacen("<w:b/>", "", 1))[0].contains("格式或结构"));
        assert!(!with("word/settings.xml", "<x/>".into()).is_empty());
        assert!(!with("word/extra.xml", "<x/>".into()).is_empty());
        assert!(!with("word/_rels/document.xml.rels", good.get_str("word/_rels/document.xml.rels").unwrap().replace("rIdSettings", "rIdOther")).is_empty());
        assert!(differences(&before, &before).iter().any(|p| p.contains("还有 Pith 控件")));
        assert!(differences(&before, &before).iter().any(|p| p.contains("还有 Pith 的数据")));
        let mut lost = good.clone();
        lost.remove("word/settings.xml");
        assert!(differences(&before, &lost).iter().any(|p| p.contains("不见了")));
        for e in [FlattenError::NotDocx, FlattenError::Strict, FlattenError::NoPith, FlattenError::Damaged("坏".into()), FlattenError::Mismatch(vec![])] {
            assert!(e.en().is_ascii() && !e.zh().is_empty());
        }
    }
}
