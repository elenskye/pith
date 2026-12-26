//! 引文写入（0-B 移植）的测试：合成文档 + 不依赖 citeproc 的确定性排版器。
//! 样式本身（citeproc-js 排出的文字）由前端 `src/cite/` 的测试负责。

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use pith_word::cite::check::{self, Snapshot};
use pith_word::cite::docx::{self, refresh};
use pith_word::cite::fixture::{self, NumberedRender, NOW};
use pith_word::cite::plan::{plan_refresh, DocCitation, Issue, Render, RenderRequest, Rendered};
use pith_word::cite::store::{self, DocStore, STORE_NS};
use pith_word::cite::{runs_text, CITE_PREFIX, EMPTY_BIBLIOGRAPHY};
use engine_word::package::Package;
use serde_json::Value;

const LATER: &str = "2026-11-11T08:00:00Z";

fn ids() -> impl FnMut() -> String {
    let n = Cell::new(0);
    move || {
        n.set(n.get() + 1);
        format!("new-{}", n.get())
    }
}

fn refreshed(bytes: &[u8]) -> (Vec<u8>, pith_word::cite::plan::Plan) {
    let r = refresh(bytes, None, &fixture::lookup, &NumberedRender, &mut ids(), LATER).unwrap();
    (r.bytes, r.plan)
}

fn texts(s: &Snapshot) -> Vec<String> {
    s.citations.iter().map(|(_, r)| runs_text(r)).collect()
}

fn doc_xml(bytes: &[u8]) -> String {
    Package::read(bytes).unwrap().get_str("word/document.xml").unwrap()
}

fn with_doc_xml(bytes: &[u8], f: impl Fn(String) -> String) -> Vec<u8> {
    let mut pkg = Package::read(bytes).unwrap();
    let xml = f(pkg.get_str("word/document.xml").unwrap());
    pkg.set("word/document.xml", xml.into_bytes());
    pkg.write().unwrap()
}

#[test]
fn seed_refresh_writes_citations_bibliography_and_snapshots() {
    let seed = fixture::seed("gbt7714-2015-numeric", true);
    let (out, plan) = refreshed(&seed);
    let s = check::read(&out).unwrap();
    assert_eq!(texts(&s), ["[1]", "[2:17,3]", "[4,5]", "[6,7]"]);
    assert!(s.citations.iter().all(|(t, r)| t.starts_with(CITE_PREFIX) && r.iter().all(|x| x.sup)));
    assert_eq!(s.bibliographies.len(), 1);
    assert_eq!(s.bibliographies[0].len(), 7);
    assert_eq!(s.bibliographies[0][2], "[3]\tHalvorsen. The architecture of evidence.");
    assert!(plan.issues.is_empty());
    assert_eq!(plan.bibliography.hanging_indent_pt, 28.0, "顺序编码：编号列宽 (3+1)*7");
    let store = s.store.clone().unwrap().unwrap();
    assert_eq!(store.items.len(), 7, "文献快照写进文档");
    assert_eq!((store.updated.as_str(), store.style.as_str()), (LATER, "gbt7714-2015-numeric"));
    // 悬挂缩进、斜体写进去了
    let xml = doc_xml(&out);
    assert!(xml.contains(r#"<w:ind w:left="560" w:hanging="560"/>"#));
    assert!(xml.contains("<w:i/><w:iCs/>"));
    // 独立核对：用同样的数据重新排一遍，逐处一致；Zotero 域没动
    let before = check::read(&seed).unwrap();
    assert!(check::outside_changed(&before, &s).is_empty());
    let v = check::verify(&out, &fixture::lookup, &NumberedRender).unwrap();
    assert!(v.ok, "{:?}", v.problems);
    assert_eq!(v.zotero.citations, 1);
    assert_eq!(v.zotero.digest, check::zotero_fields(&before.fields).digest);
}

#[test]
fn second_refresh_changes_nothing_but_the_timestamp() {
    let (once, _) = refreshed(&fixture::seed("apa", false));
    let (twice, plan) = refreshed(&once);
    assert!(plan.citations.iter().all(|u| !u.changed), "文字已经对了，不再改写");
    assert_eq!(texts(&check::read(&once).unwrap()), texts(&check::read(&twice).unwrap()));
}

#[test]
fn switching_style_is_recorded_in_the_document() {
    let (once, _) = refreshed(&fixture::seed("apa", false));
    let r = refresh(&once, Some("chicago-author-date"), &fixture::lookup, &NumberedRender, &mut ids(), LATER).unwrap();
    assert_eq!(check::read(&r.bytes).unwrap().store.unwrap().unwrap().style, "chicago-author-date");
}

/// 复制粘贴产生的重复引文：后一处分配新 ID，数据跟着复制一份
#[test]
fn duplicated_citations_get_new_ids() {
    let seed = with_doc_xml(&fixture::seed("apa", false), |x| {
        let start = x.find("<w:sdt>").unwrap();
        let end = x[start..].find("</w:sdt>").unwrap() + start + "</w:sdt>".len();
        let copy = x[start..end].to_string();
        x.replacen("。</w:t></w:r></w:p>", &format!("。</w:t></w:r>{copy}</w:p>"), 1)
    });
    let (out, plan) = refreshed(&seed);
    assert!(plan.issues.contains(&Issue::Duplicate { index: 3 }), "{:?}", plan.issues);
    let s = check::read(&out).unwrap();
    assert_eq!(s.citations.len(), 5);
    assert_eq!(s.citations[3].0, "pith:cite:new-1");
    assert_eq!(runs_text(&s.citations[3].1), runs_text(&s.citations[0].1), "同一处引文，文字相同");
    assert!(s.store.unwrap().unwrap().citations.contains_key("new-1"));
}

/// 没有数据的控件（从别的文档粘贴来的）跳过并报告；文献库里没有的文献用文档快照
#[test]
fn missing_data_and_library_fallback() {
    let seed = with_doc_xml(&fixture::seed("apa", false), |x| x.replace("pith:cite:seed-d", "pith:cite:pasted"));
    let (out, plan) = refreshed(&seed);
    assert!(matches!(plan.issues.as_slice(), [Issue::NoData { index: 3, .. }]));
    let s = check::read(&out).unwrap();
    assert_eq!(runs_text(&s.citations[3].1), "[…]", "跳过的不改");
    assert_eq!(s.bibliographies[0].len(), 5);
    let v = check::verify(&out, &fixture::lookup, &NumberedRender).unwrap();
    assert!(!v.ok && v.problems.iter().any(|p| p.contains("缺少它的数据")));

    // 换电脑：文献库是空的，靠文档里的快照照样刷新
    let empty = |_: &BTreeSet<String>| -> Result<BTreeMap<String, Value>, String> { Ok(BTreeMap::new()) };
    let r = refresh(&out, Some("ieee"), &empty, &NumberedRender, &mut ids(), LATER).unwrap();
    assert_eq!(check::read(&r.bytes).unwrap().bibliographies[0].len(), 5);
}

/// 有人手改了引文文字：核对报出来
#[test]
fn verify_reports_tampering() {
    let (out, _) = refreshed(&fixture::seed("apa", false));
    let tampered = with_doc_xml(&out, |x| x.replacen("[1]", "[9]", 1));
    let v = check::verify(&tampered, &fixture::lookup, &NumberedRender).unwrap();
    assert!(!v.ok);
    assert_eq!(v.citations.iter().filter(|c| !c.ok).count(), 1);
    assert!(v.problems[0].contains("[9]"));
}

/// 引文控件原来的字体、字号、语言保留；原来的斜体等会被引文格式覆盖的属性去掉
#[test]
fn keeps_fonts_of_the_original_run() {
    let seed = with_doc_xml(&fixture::seed("apa", false), |x| {
        x.replacen(
            r#"<w:r><w:t xml:space="preserve">[…]</w:t></w:r>"#,
            r#"<w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:eastAsia="宋体"/><w:i/><w:sz w:val="21"/><w:lang w:eastAsia="zh-CN"/></w:rPr><w:t xml:space="preserve">[…]</w:t></w:r>"#,
            1,
        )
    });
    let xml = doc_xml(&refreshed(&seed).0);
    assert!(xml.contains(r#"<w:rPr><w:rFonts w:ascii="Times New Roman" w:eastAsia="宋体"/><w:sz w:val="21"/><w:vertAlign w:val="superscript"/><w:lang w:eastAsia="zh-CN"/></w:rPr><w:t xml:space="preserve">[1]</w:t>"#), "{xml}");
}

#[test]
fn refuses_documents_without_or_with_newer_data() {
    let plain = fixture::seed("apa", false);
    let mut pkg = Package::read(&plain).unwrap();
    pkg.set("customXml/item1.xml", br#"<x/>"#.to_vec());
    let e = refresh(&pkg.write().unwrap(), None, &fixture::lookup, &NumberedRender, &mut ids(), LATER).err().unwrap();
    assert!(e.contains("没有 Pith 引文数据"), "{e}");
    let mut pkg = Package::read(&plain).unwrap();
    let newer = pkg.get_str("customXml/item1.xml").unwrap().replace(r#"version="1""#, r#"version="9""#);
    pkg.set("customXml/item1.xml", newer.into_bytes());
    let e = refresh(&pkg.write().unwrap(), None, &fixture::lookup, &NumberedRender, &mut ids(), LATER).err().unwrap();
    assert!(e.contains("更新版本"), "{e}");
}

/// 没有数据部件的文档：写数据时新建部件、关系与内容类型，Word 能找到它
#[test]
fn creates_the_data_part_when_missing() {
    let mut pkg = Package::read(&fixture::seed("apa", false)).unwrap();
    let mut slim = Package::new();
    for name in pkg.names().into_iter().filter(|n| !n.starts_with("customXml/")).map(str::to_string).collect::<Vec<_>>() {
        let data = pkg.get(&name).unwrap().to_vec();
        let data = if name == "word/_rels/document.xml.rels" {
            String::from_utf8(data).unwrap().replace(r#"<Relationship Id="rIdData" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml" Target="../customXml/item1.xml"/>"#, "").into_bytes()
        } else {
            data
        };
        slim.set(&name, data);
    }
    pkg = Package::read(&slim.write().unwrap()).unwrap();
    let bytes = pkg.write().unwrap();
    let mut d = docx::open(&bytes).unwrap();
    assert!(d.store().is_none());
    let mut s = DocStore::new("apa", NOW);
    s.citations.insert("seed-a".into(), pith_word::cite::CitationData::new(vec![pith_word::cite::CiteItemRef::new("rl-item-0001")], NOW));
    let lib = fixture::library();
    let plan = plan_refresh(&d.citations(), &s, &lib, &NumberedRender, &mut ids(), LATER).unwrap();
    d.apply(&plan).unwrap();
    let out = d.into_bytes().unwrap();
    let after = Package::read(&out).unwrap();
    assert!(after.get_str("word/_rels/document.xml.rels").unwrap().contains(r#"Id="rIdPith1""#));
    assert!(after.get_str("[Content_Types].xml").unwrap().contains("/customXml/itemProps1.xml"));
    assert!(after.get_str("customXml/itemProps1.xml").unwrap().contains(STORE_NS));
    let snap = check::read(&out).unwrap();
    assert!(check::against_plan(&snap, &plan).is_empty());
    assert!(check::outside_changed(&check::read(&bytes).unwrap(), &snap).is_empty());
    assert_eq!(snap.citations.iter().filter(|(_, r)| runs_text(r) != "[…]").count(), 1, "只有有数据的那处被改写");
}

/// 引擎的合成论文（脚注、页眉、图片、修订、域……）：加入 Pith 引文后刷新只动正文与数据部件
#[test]
fn refresh_on_a_rich_document_touches_only_citations() {
    let mut pkg = engine_word::samples::build();
    let seed = Package::read(&fixture::seed("apa", false)).unwrap();
    for part in ["customXml/item1.xml", "customXml/itemProps1.xml"] {
        pkg.set(part, seed.get(part).unwrap().to_vec());
    }
    let xml = pkg.get_str(docx::DOCUMENT).unwrap().replacen("</w:p>", &format!("{}</w:p>", fixture::cite("seed-a", 9000) + &fixture::cite("seed-b", 9001)), 1);
    pkg.set(docx::DOCUMENT, xml.into_bytes());
    let bytes = pkg.write().unwrap();
    let (out, plan) = refreshed(&bytes);
    assert_eq!(plan.citations.len(), 2);
    let (a, b) = (check::read(&bytes).unwrap(), check::read(&out).unwrap());
    assert!(check::outside_changed(&a, &b).is_empty());
    let changed: Vec<&String> = b.parts.iter().filter(|(k, v)| a.parts.get(*k) != Some(v)).map(|(k, _)| k).collect();
    assert_eq!(changed, ["customXml/item1.xml", "word/document.xml"]);
    // 排版器的保真校验也认：除引文控件内的文字外一切不变
    let snap = |b: &[u8]| engine_word::verify::snapshot(&Package::read(b).unwrap()).unwrap();
    let (sa, sb) = (snap(&bytes), snap(&out));
    for part in sa.stories.keys().filter(|p| *p != "word/document.xml") {
        assert_eq!(sa.stories[part], sb.stories[part], "{part}");
    }
}

/// 排版器出错（比如样式文件坏了）：整个刷新失败，不写半截
#[test]
fn render_errors_abort_the_refresh() {
    struct Broken;
    impl Render for Broken {
        fn render(&self, _: &RenderRequest) -> Result<Rendered, String> {
            Err("样式文件坏了".into())
        }
    }
    let e = refresh(&fixture::seed("apa", false), None, &fixture::lookup, &Broken, &mut ids(), LATER).err().unwrap();
    assert_eq!(e, "样式文件坏了");
}

#[test]
fn empty_documents_get_the_placeholder_bibliography() {
    let seed = fixture::seed("apa", false);
    let d = docx::open(&seed).unwrap();
    let s = DocStore::new("apa", NOW);
    let doc: Vec<DocCitation> = Vec::new();
    let plan = plan_refresh(&doc, &s, &BTreeMap::new(), &NumberedRender, &mut ids(), LATER).unwrap();
    assert_eq!(runs_text(&plan.bibliography.paragraphs()[0]), EMPTY_BIBLIOGRAPHY);
    assert_eq!(plan.bibliography.hanging_indent_pt, 0.0);
    assert_eq!(d.citations().len(), 4);
    assert!(store::is_store(&store::serialize(&s)));
}

// ---------- Zotero 转换（Word 外） ----------

use pith_word::cite::convert::{self, Options};
use pith_word::cite::zotero::ItemKey;

fn style_for_uri(uri: &str) -> Option<String> {
    match uri {
        "http://www.zotero.org/styles/apa" => Some("apa".into()),
        "http://www.zotero.org/styles/china-national-standard-gb-t-7714-2015-numeric" => Some("gbt7714-2015-numeric".into()),
        _ => None,
    }
}

fn resolve(k: &ItemKey) -> Option<String> {
    fixture::zotero_resolve(k)
}

fn convert_doc(bytes: &[u8]) -> Result<convert::Converted, String> {
    let o = Options { resolve: &resolve, style_for_uri: &style_for_uri, default_style: "gbt7714-2015-numeric", library: &fixture::lookup, render: &NumberedRender, now: LATER };
    convert::convert(bytes, &o, &mut ids())
}

#[test]
fn zotero_inspect_finds_citations_bibliography_and_style() {
    let f = convert::inspect(&fixture::zotero_doc("http://www.zotero.org/styles/apa")).unwrap();
    assert_eq!(f.codes.len(), 4, "修订里的那处不算能转换的");
    assert!(f.codes.iter().all(|c| c.trim_start().starts_with("ADDIN ZOTERO_ITEM")));
    assert_eq!(f.fields, 6, "5 处引文 + 1 个书目");
    assert!(f.bibliography);
    assert_eq!(f.bibliography_texts, ["[1]\tLindqvist M, Okafor D. Civic attitudes.", "[2]\t王晓明, 李华. 合成数据中的政治效能感测量.", "[3]\tHalvorsen I. The architecture of evidence."]);
    assert_eq!(f.zotero_style.as_deref(), Some("http://www.zotero.org/styles/apa"));
    assert!(!f.has_pith && !f.note_style);
}

#[test]
fn zotero_convert_replaces_fields_and_keeps_everything_else() {
    let src = fixture::zotero_doc("http://www.zotero.org/styles/apa");
    let c = convert_doc(&src).unwrap();
    let r = &c.report;
    assert_eq!(r.style, "apa", "按 Zotero 的样式对应");
    assert!(r.style_note.is_none());
    assert_eq!((r.stats.citations, r.stats.converted, r.stats.items, r.stats.in_library, r.stats.from_document, r.stats.missing), (4, 4, 5, 4, 1, 0));
    assert!(r.bibliography);
    assert_eq!(r.left, 1, "修订里的那处原样留着");
    assert_eq!(r.same_citations, 2);
    assert_eq!(r.citation_diffs.iter().map(|d| (d.zotero.as_str(), d.pith.as_str())).collect::<Vec<_>>(), [("[2,3]", "[2:17,3]"), ("[1]", "[1:3]")]);
    assert_eq!(r.zotero_entries, 3);
    let s = check::read(&c.bytes).unwrap();
    assert_eq!(texts(&s), ["[1]", "[2:17,3]", "[4]", "[1:3]"]);
    assert!(s.citations.iter().all(|(t, runs)| t.starts_with(CITE_PREFIX) && runs.iter().all(|x| x.sup)));
    assert_eq!(s.bibliographies.len(), 1);
    assert_eq!(s.bibliographies[0].len(), 4);
    // 别的域、修订里的 Zotero 引文、书目后面的分页符都还在
    assert!(s.fields.iter().any(|f| f.code == "PAGE"));
    assert_eq!(s.fields.iter().filter(|f| f.code.contains("ZOTERO")).count(), 1);
    let xml = doc_xml(&c.bytes);
    assert!(xml.contains(r#"<w:br w:type="page"/>"#));
    assert!(xml.contains(r#"<w:pStyle w:val="Bibliography"/><w:spacing w:line="400" w:lineRule="exact"/>"#), "书目沿用原来的段落样式与行距");
    assert!(xml.contains(r#"w:eastAsia="SimSun""#), "沿用原来的字体");
    // 数据部件：库里没有的那条用文档自带的数据
    let store = s.store.clone().unwrap().unwrap();
    assert_eq!(store.style, "apa");
    assert_eq!(store.items["zotero-u-SYNTH006"]["title"], fixture::library()["rl-item-0006"]["title"]);
    assert!(store.items.contains_key("rl-item-0001"));
    assert_eq!(store.citations.len(), 4);
    // 独立核对：Pith 再核对一遍一致；再刷新什么都不变；Zotero 的文档设置不动
    assert!(check::verify(&c.bytes, &fixture::lookup, &NumberedRender).unwrap().ok);
    let (_, plan) = refreshed(&c.bytes);
    assert!(plan.citations.iter().all(|u| !u.changed));
    let before = Package::read(&src).unwrap();
    let after = Package::read(&c.bytes).unwrap();
    assert_eq!(before.get("docProps/custom.xml"), after.get("docProps/custom.xml"));
}

#[test]
fn zotero_convert_with_an_unknown_style_uses_the_default() {
    let c = convert_doc(&fixture::zotero_doc("http://www.zotero.org/styles/nature")).unwrap();
    assert_eq!(c.report.style, "gbt7714-2015-numeric");
    assert!(c.report.style_note.as_deref().unwrap().contains("nature"));
}

#[test]
fn zotero_convert_refuses_documents_without_zotero_and_converts_once() {
    let plain = fixture::seed("apa", false);
    assert_eq!(convert_doc(&plain).err().as_deref(), Some("文档里没有 Zotero 引文"));
    let once = convert_doc(&fixture::zotero_doc("http://www.zotero.org/styles/apa")).unwrap().bytes;
    // 只剩修订里那处：结构特殊，没法转换
    assert!(convert_doc(&once).err().unwrap().contains("结构特殊"));
}

/// 文档里已经有 Pith 引文与书目：沿用 Pith 的样式，不再加第二个书目
#[test]
fn zotero_convert_into_a_pith_document() {
    let (pith, _) = refreshed(&fixture::seed("chicago-author-date", false));
    let mixed = with_doc_xml(&pith, |x| {
        x.replacen("<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>参考文献</w:t>", &format!("<w:p>{}</w:p><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>参考文献</w:t>", fixture::zotero_citation("zX", &[("rl-item-0002", None)], "[9]")), 1)
    });
    let c = convert_doc(&mixed).unwrap();
    assert_eq!(c.report.style, "chicago-author-date");
    assert!(c.report.style_note.is_some() && !c.report.bibliography);
    let s = check::read(&c.bytes).unwrap();
    assert_eq!(s.citations.len(), 5);
    assert_eq!(s.bibliographies.len(), 1);
}

// ---------- 脚注 / 尾注 ----------

const FOOTNOTES: &str = "word/footnotes.xml";
const ENDNOTES: &str = "word/endnotes.xml";

fn add_notes(pkg: &mut Package, kind: &str, notes: &str) {
    let part = format!("word/{kind}s.xml");
    pkg.set(&part, format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:{kind}s xmlns:w="{}">{notes}</w:{kind}s>"#, pith_word::NS_W).into_bytes());
    let rels = pkg.get_str("word/_rels/document.xml.rels").unwrap().replace("</Relationships>", &format!(r#"<Relationship Id="rId{kind}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}s" Target="{kind}s.xml"/></Relationships>"#));
    pkg.set("word/_rels/document.xml.rels", rels.into_bytes());
    let ct = pkg.get_str("[Content_Types].xml").unwrap().replace("</Types>", &format!(r#"<Override PartName="/{part}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}s+xml"/></Types>"#));
    pkg.set("[Content_Types].xml", ct.into_bytes());
}

fn notes_seed() -> Vec<u8> {
    let mut pkg = Package::read(&fixture::seed("apa", false)).unwrap();
    let xml = pkg.get_str(docx::DOCUMENT).unwrap()
        .replace("。早期研究依赖问卷</w:t></w:r>", r#"。早期研究依赖问卷</w:t></w:r><w:r><w:endnoteReference w:id="2"/><w:footnoteReference w:id="2"/></w:r>"#)
        .replace("，后来出现了基于合成数据的方法</w:t></w:r>", r#"，后来出现了基于合成数据的方法</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r>"#)
        .replace("多作者研究常见于方法学期刊</w:t></w:r>", r#"多作者研究常见于方法学期刊</w:t></w:r><w:r><w:endnoteReference w:id="1"/></w:r>"#);
    pkg.set(docx::DOCUMENT, xml.into_bytes());
    let cite = fixture::cite;
    // 注的 XML 顺序故意和注码出现顺序不同（同一个 run 里尾注的注码在前，就先排尾注）；特殊注虽然放了控件，也应整个跳过。
    add_notes(&mut pkg, "footnote", &format!(r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r>{}</w:p></w:footnote><w:footnote w:id="1"><w:p><w:r><w:footnoteRef/><w:t>脚注一</w:t></w:r>{}</w:p></w:footnote><w:footnote w:id="2" w:type="normal"><w:p><w:r><w:footnoteRef/><w:t>脚注二</w:t></w:r>{}</w:p><w:p>{}</w:p></w:footnote>"#,
        cite("seed-a", 31), cite("foot-one", 32), cite("foot-two-a", 33), cite("foot-two-b", 34)));
    add_notes(&mut pkg, "endnote", &format!(r#"<w:endnote w:id="1"><w:p><w:r><w:endnoteRef/><w:t>尾注一</w:t></w:r>{}</w:p></w:endnote><w:endnote w:id="2"><w:p><w:r><w:endnoteRef/><w:t>尾注二</w:t></w:r>{}</w:p></w:endnote>"#,
        cite("end-one", 35), cite("end-two", 36)));
    // 每个部件的命名空间前缀可能不同。
    let xml = pkg.get_str(ENDNOTES).unwrap().replace("w:", "n:").replace("xmlns:w=", "xmlns:n=");
    pkg.set(ENDNOTES, xml.into_bytes());
    let mut store = docx::read_store(&pkg).unwrap().unwrap();
    for (id, item) in [("foot-one", "rl-item-0007"), ("foot-two-a", "rl-item-0004"), ("foot-two-b", "rl-item-0002"), ("end-one", "rl-item-0006"), ("end-two", "rl-item-0005")] {
        store.citations.insert(id.into(), pith_word::cite::CitationData::new(vec![pith_word::cite::CiteItemRef::new(item)], NOW));
    }
    pkg.set("customXml/item1.xml", store::serialize(&store).into_bytes());
    pkg.write().unwrap()
}

#[test]
fn notes_in_reading_order_and_refresh_all_three_parts() {
    let seed = notes_seed();
    let tags: Vec<String> = ["seed-a", "end-two", "foot-two-a", "foot-two-b", "seed-b", "foot-one", "seed-c", "end-one", "seed-d"].iter().map(|id| format!("{CITE_PREFIX}{id}")).collect();
    assert_eq!(docx::open(&seed).unwrap().citations().iter().map(|c| c.tag.clone()).collect::<Vec<_>>(), tags);
    assert_eq!(check::read(&seed).unwrap().citations.iter().map(|c| c.0.clone()).collect::<Vec<_>>(), tags);
    let (out, plan) = refreshed(&seed);
    assert!(plan.issues.is_empty());
    let snap = check::read(&out).unwrap();
    assert_eq!(texts(&snap), ["[1]", "[2]", "[3]", "[4]", "[5:17,4]", "[6]", "[2,7]", "[7]", "[6,3]"]);
    assert_eq!(snap.bibliographies[0].len(), 7);
    assert!(check::verify(&out, &fixture::lookup, &NumberedRender).unwrap().ok);
    let before = Package::read(&seed).unwrap();
    let after = Package::read(&out).unwrap();
    for part in [docx::DOCUMENT, FOOTNOTES, ENDNOTES] {
        assert_ne!(before.get(part), after.get(part), "{part}");
    }
    for part in before.names().into_iter().filter(|p| ![docx::DOCUMENT, FOOTNOTES, ENDNOTES, "customXml/item1.xml"].contains(p)) {
        assert_eq!(before.get(part), after.get(part), "{part}");
    }
    assert!(after.get_str(FOOTNOTES).unwrap().contains(&fixture::cite("seed-a", 31)), "分隔符里的控件没动");
    assert!(after.get_str(ENDNOTES).unwrap().contains("<n:vertAlign n:val=\"superscript\"/>"));
    // 只改坏脚注的一处文字，检查能指出阅读顺序中的第 3 处；刷新只改脚注部件。
    let mut tampered = Package::read(&out).unwrap();
    let xml = tampered.get_str(FOOTNOTES).unwrap().replacen("[3]", "[99]", 1);
    tampered.set(FOOTNOTES, xml.into_bytes());
    // 合法但非惯常的结束标签写法，未改写的尾注仍须原字节保留。
    let xml = tampered.get_str(ENDNOTES).unwrap().replace("</n:p>", "</n:p >");
    tampered.set(ENDNOTES, xml.into_bytes());
    let bad = tampered.write().unwrap();
    let report = check::verify(&bad, &fixture::lookup, &NumberedRender).unwrap();
    assert!(!report.ok);
    assert_eq!(report.citations.iter().filter(|c| !c.ok).map(|c| c.index).collect::<Vec<_>>(), [2]);
    let repaired = Package::read(&refreshed(&bad).0).unwrap();
    assert_eq!(repaired.get(FOOTNOTES), after.get(FOOTNOTES));
    assert_eq!(repaired.get(docx::DOCUMENT), tampered.get(docx::DOCUMENT));
    assert_eq!(repaired.get(ENDNOTES), tampered.get(ENDNOTES));

    let xml = tampered.get_str(FOOTNOTES).unwrap().replace("脚注二", "脚注被改");
    tampered.set(FOOTNOTES, xml.into_bytes());
    assert!(!check::outside_changed(&snap, &check::read_package(&tampered).unwrap()).is_empty());
}

#[test]
fn two_store_parts_read_the_newer_and_end_up_the_same() {
    // 宏先加新的数据部件再删旧的；旧的没删掉时两份并存，两边都要认新的那份
    let mut pkg = Package::read(&fixture::seed("apa", false)).unwrap();
    let current = docx::read_store(&pkg).unwrap().unwrap();
    let mut stale = current.clone();
    stale.updated = "2000-01-01T00:00:00Z".into();
    stale.citations.clear();
    pkg.set("customXml/item9.xml", store::serialize(&stale).into_bytes());
    assert_eq!(docx::read_store(&pkg).unwrap().unwrap().citations.len(), current.citations.len(), "编号大的那份更旧，不取它");
    let (out, _) = refreshed(&pkg.write().unwrap());
    let after = Package::read(&out).unwrap();
    assert_eq!(after.get("customXml/item1.xml"), after.get("customXml/item9.xml"), "写回以后两份一样");
    assert!(check::verify(&out, &fixture::lookup, &NumberedRender).unwrap().ok);
    // 一样新时取编号大的（宏读最后一份）
    let mut pkg = Package::read(&fixture::seed("apa", false)).unwrap();
    let mut other = current.clone();
    other.citations.clear();
    pkg.set("customXml/item9.xml", store::serialize(&other).into_bytes());
    assert!(docx::read_store(&pkg).unwrap().unwrap().citations.is_empty());
}

#[test]
fn repeated_note_references_and_orphaned_notes() {
    let mut pkg = Package::read(&notes_seed()).unwrap();
    let xml = pkg.get_str(docx::DOCUMENT).unwrap().replace(r#"<w:endnoteReference w:id="1"/>"#, r#"<w:footnoteReference w:id="2"/>"#);
    pkg.set(docx::DOCUMENT, xml.into_bytes());
    let (out, _) = refreshed(&pkg.write().unwrap());
    let report = check::verify(&out, &fixture::lookup, &NumberedRender).unwrap();
    assert_eq!(report.citations.len(), 8, "重复出现的注码不会重复处理注");
    assert!(report.citations.iter().all(|c| c.ok && c.tag != "pith:cite:end-one"), "没有注码的注 Word 不显示，里面的引文不编号");
    let note = |p: &Package| {
        let xml = p.get_str(ENDNOTES).unwrap();
        let from = xml.find("尾注一").unwrap();
        xml[from..from + xml[from..].find(":endnote>").unwrap()].to_string()
    };
    assert_eq!(note(&pkg), note(&Package::read(&out).unwrap()), "没有注码的注原样不动");
    assert!(!report.ok && report.problems.len() == 1 && report.problems[0].contains("尾注 1"));
}

#[test]
fn zotero_conversion_in_body_footnotes_and_endnotes() {
    let mut pkg = Package::read(&fixture::zotero_doc("http://www.zotero.org/styles/apa")).unwrap();
    let xml = pkg.get_str(docx::DOCUMENT).unwrap()
        .replace("。早期研究依赖问卷</w:t></w:r>", r#"。早期研究依赖问卷</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r>"#)
        .replace("只在文档里有数据的文献</w:t></w:r>", r#"只在文档里有数据的文献</w:t></w:r><w:r><w:endnoteReference w:id="1"/></w:r>"#);
    pkg.set(docx::DOCUMENT, xml.into_bytes());
    let z = fixture::zotero_citation;
    add_notes(&mut pkg, "footnote", &format!(r#"<w:footnote w:id="1"><w:p><w:r><w:footnoteRef/><w:t>脚注内容</w:t></w:r>{}</w:p><w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> ADDIN ZOTERO_BIBL </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>注内书目</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:footnote>"#,
        z("zFoot", &[("rl-item-0004", None)], "[2]")));
    add_notes(&mut pkg, "endnote", &format!(r#"<w:endnote w:id="1"><w:p><w:r><w:endnoteRef/><w:t>尾注内容</w:t></w:r>{}</w:p></w:endnote>"#,
        z("zEnd", &[("rl-item-0005", None)], "[5]")));
    let src = pkg.write().unwrap();
    let found = convert::inspect(&src).unwrap();
    assert_eq!(found.codes.len(), 6);
    assert!(found.codes[1].contains("zFoot") && found.codes[3].contains("zEnd"));
    assert_eq!(found.fields, 9);
    let c = convert_doc(&src).unwrap();
    assert_eq!(c.report.stats.converted, 6);
    assert_eq!(c.report.left, 2, "正文修订里的引文和注内书目保留");
    let snap = check::read(&c.bytes).unwrap();
    assert_eq!(texts(&snap), ["[1]", "[2]", "[3:17,4]", "[5]", "[6]", "[1:3]"]);
    assert_eq!(snap.bibliographies.len(), 1);
    assert!(check::verify(&c.bytes, &fixture::lookup, &NumberedRender).unwrap().ok);
    let after = Package::read(&c.bytes).unwrap();
    for part in [docx::DOCUMENT, FOOTNOTES, ENDNOTES] {
        assert_ne!(pkg.get(part), after.get(part));
    }
    assert!(after.get_str(FOOTNOTES).unwrap().contains("ADDIN ZOTERO_BIBL"));
    assert!(after.get_str(FOOTNOTES).unwrap().contains("脚注内容"));
    assert!(after.get_str(ENDNOTES).unwrap().contains("尾注内容"));
    assert_eq!(pkg.get("docProps/custom.xml"), after.get("docProps/custom.xml"));
}

#[test]
fn duplicated_id_in_note_is_retagged_in_reading_order() {
    let mut pkg = Package::read(&notes_seed()).unwrap();
    let xml = pkg.get_str(FOOTNOTES).unwrap().replace("pith:cite:foot-two-a", "pith:cite:seed-b");
    pkg.set(FOOTNOTES, xml.into_bytes());
    let (out, plan) = refreshed(&pkg.write().unwrap());
    assert!(plan.issues.contains(&Issue::Duplicate { index: 4 }));
    let snap = check::read(&out).unwrap();
    assert_eq!(snap.citations[2].0, "pith:cite:seed-b");
    assert_eq!(snap.citations[4].0, "pith:cite:new-1");
    assert_eq!(snap.citations[2].1, snap.citations[4].1);
    assert!(doc_xml(&out).contains("pith:cite:new-1"));
    assert!(check::verify(&out, &fixture::lookup, &NumberedRender).unwrap().ok);
}

#[test]
fn converts_when_zotero_citations_are_only_in_notes() {
    let mut pkg = Package::read(&fixture::seed("apa", false)).unwrap();
    let xml = pkg.get_str(docx::DOCUMENT).unwrap().replace("。早期研究依赖问卷</w:t></w:r>", r#"。早期研究依赖问卷</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r>"#);
    pkg.set(docx::DOCUMENT, xml.into_bytes());
    let mixed_run = fixture::zotero_citation("zMixed", &[("rl-item-0005", None)], "[8]").replacen("<w:fldChar", "<w:footnoteRef/><w:fldChar", 1);
    add_notes(&mut pkg, "footnote", &format!(r#"<w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r>{}</w:p><w:p>{mixed_run}</w:p></w:footnote>"#, fixture::zotero_citation("zFoot", &[("rl-item-0004", None)], "[2]")));
    let src = pkg.write().unwrap();
    let f = convert::inspect(&src).unwrap();
    assert_eq!(f.codes.len(), 1);
    assert!(!f.bibliography && f.has_pith);
    let c = convert_doc(&src).unwrap();
    assert_eq!(c.report.stats.converted, 1);
    assert_eq!(c.report.left, 1, "混有注码的域不转换");
    assert!(Package::read(&c.bytes).unwrap().get_str(FOOTNOTES).unwrap().contains(&mixed_run));
    let snap = check::read(&c.bytes).unwrap();
    assert_eq!(texts(&snap), ["[1]", "[2]", "[3:17,4]", "[5,6]", "[7,2]"]);
    assert!(check::verify(&c.bytes, &fixture::lookup, &NumberedRender).unwrap().ok);
}

#[test]
fn nested_controls_and_note_marks_abort_refresh_and_check() {
    for (kind, part) in [("", docx::DOCUMENT), ("footnote", FOOTNOTES), ("endnote", ENDNOTES)] {
        for (inner, reason) in [
            (fixture::cite("seed-b", 91), "内容控件"),
            (r#"<w:sdt><w:sdtPr><w:tag w:val="other"/></w:sdtPr><w:sdtContent><w:r><w:t>其他控件</w:t></w:r></w:sdtContent></w:sdt>"#.into(), "内容控件"),
            (r#"<w:r><w:footnoteReference w:id="1"/></w:r>"#.into(), "注码"),
            (r#"<w:r><w:endnoteReference w:id="1"/></w:r>"#.into(), "注码"),
            ("<w:r><w:footnoteRef/></w:r>".into(), "注码"),
            ("<w:r><w:endnoteRef/></w:r>".into(), "注码"),
            ("<w:r><w:pict><w:txbxContent><w:p><w:r><w:t>框内文字</w:t></w:r></w:p></w:txbxContent></w:pict></w:r>".into(), "文本框"),
        ] {
            for bibliography in [false, true] {
                let mut pkg = Package::read(&fixture::seed("apa", false)).unwrap();
                let outer = fixture::cite("seed-a", 90);
                let outer = if bibliography { outer.replace("pith:cite:seed-a", "pith:bibliography") } else { outer };
                let outer = outer.replace("</w:sdtContent>", &format!("{inner}</w:sdtContent>"));
                if kind.is_empty() {
                    let xml = pkg.get_str(part).unwrap().replacen(&fixture::cite("seed-b", 12), &outer, 1);
                    pkg.set(part, xml.into_bytes());
                } else {
                    add_notes(&mut pkg, kind, &format!(r#"<w:{kind} w:id="1"><w:p>{outer}</w:p></w:{kind}>"#));
                }
                let bytes = pkg.write().unwrap();
                let location = if bibliography { "书目控件" } else if kind.is_empty() { "第 2 处引文" } else { "第 1 处引文" };
                let err = refresh(&bytes, None, &fixture::lookup, &NumberedRender, &mut ids(), LATER).err().expect("必须拒绝刷新");
                assert!(err.contains(location) && err.contains(reason), "{part}: {err}");
                assert_eq!(docx::open(&bytes).err().as_deref(), Some(err.as_str()));
                assert_eq!(check::read(&bytes).err().as_deref(), Some(err.as_str()));
                assert_eq!(check::verify(&bytes, &fixture::lookup, &NumberedRender).err().as_deref(), Some(err.as_str()));
            }
        }
    }
}

#[test]
fn duplicate_note_ids_are_rejected_by_all_readers() {
    for (kind, name) in [("footnote", "脚注"), ("endnote", "尾注")] {
        for note_type in ["normal", "separator"] {
            let mut pkg = Package::read(&fixture::seed("apa", false)).unwrap();
            let first = fixture::cite("seed-a", 91) + &fixture::zotero_citation("zFirst", &[("rl-item-0001", None)], "[1]");
            let second = fixture::cite("seed-b", 92) + &fixture::zotero_citation("zSecond", &[("rl-item-0002", None)], "[2]");
            add_notes(&mut pkg, kind, &format!(r#"<w:{kind} w:id="1" w:type="{note_type}"><w:p>{first}</w:p></w:{kind}><w:{kind} w:id="1"><w:p>{second}</w:p></w:{kind}>"#));
            let bytes = pkg.write().unwrap();
            let expected = format!("{name}编号 1 重复，无法安全更新");
            assert_eq!(docx::open(&bytes).err().as_deref(), Some(expected.as_str()));
            assert_eq!(refresh(&bytes, None, &fixture::lookup, &NumberedRender, &mut ids(), LATER).err().as_deref(), Some(expected.as_str()));
            assert_eq!(check::read(&bytes).err().as_deref(), Some(expected.as_str()));
            assert_eq!(check::verify(&bytes, &fixture::lookup, &NumberedRender).err().as_deref(), Some(expected.as_str()));
            assert_eq!(convert::inspect(&bytes).err().as_deref(), Some(expected.as_str()));
            assert_eq!(convert_doc(&bytes).err().as_deref(), Some(expected.as_str()));
        }
    }
}

#[test]
fn textboxes_are_ignored_and_preserved_but_table_citations_are_processed() {
    let mut pkg = Package::read(&notes_seed()).unwrap();
    let nested = fixture::cite("seed-a", 91).replace("</w:sdtContent>", &format!("{}</w:sdtContent>", fixture::cite("seed-b", 92)));
    let bib = r#"<w:sdt><w:sdtPr><w:tag w:val="pith:bibliography"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>框内书目</w:t></w:r></w:p></w:sdtContent></w:sdt>"#;
    let zotero_bib = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> ADDIN ZOTERO_BIBL </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>框内 Zotero 书目</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    let textbox = format!(r#"<w:r><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml"><v:textbox><w:txbxContent><w:p>{nested}{}<w:r><w:footnoteReference w:id="1"/></w:r></w:p>{bib}<w:p>{zotero_bib}</w:p></w:txbxContent></v:textbox></v:shape></w:pict></w:r>"#,
        fixture::zotero_citation("zBox", &[("rl-item-0007", None)], "[99]"));
    let n_textbox = textbox.replace("w:", "n:");
    let table = format!("<w:tbl><w:tr><w:tc><w:p>{}{}</w:p></w:tc></w:tr></w:tbl>", fixture::cite("seed-a", 93), fixture::zotero_citation("zTable", &[("rl-item-0007", None)], "[99]"));
    for (part, needle, box_xml) in [
        (docx::DOCUMENT, "</w:p>", textbox.as_str()),
        (FOOTNOTES, "</w:p></w:footnote><w:footnote w:id=\"2\"", textbox.as_str()),
        (ENDNOTES, "</n:p>", n_textbox.as_str()),
    ] {
        let xml = pkg.get_str(part).unwrap().replacen(needle, &format!("{box_xml}{needle}"), 1);
        let xml = if part == docx::DOCUMENT { xml.replace("<w:sectPr>", &format!("{table}<w:sectPr>")) } else { xml };
        pkg.set(part, xml.into_bytes());
    }
    let bytes = pkg.write().unwrap();
    let expected: Vec<String> = ["seed-a", "end-two", "foot-two-a", "foot-two-b", "seed-b", "foot-one", "seed-c", "end-one", "seed-d", "seed-a"].iter().map(|id| format!("{CITE_PREFIX}{id}")).collect();
    assert_eq!(docx::open(&bytes).unwrap().citations().iter().map(|c| c.tag.clone()).collect::<Vec<_>>(), expected);
    let before = check::read(&bytes).unwrap();
    assert_eq!(before.citations.iter().map(|c| c.0.clone()).collect::<Vec<_>>(), expected);
    assert_eq!(before.bibliographies.len(), 1);
    let found = convert::inspect(&bytes).unwrap();
    assert_eq!(found.fields, 1);
    assert_eq!(found.codes.len(), 1);
    assert!(found.codes[0].contains("zTable") && !found.bibliography);

    let (out, plan) = refreshed(&bytes);
    assert_eq!(plan.citations.len(), 10);
    assert_eq!(texts(&check::read(&out).unwrap()), ["[1]", "[2]", "[3]", "[4]", "[5:17,4]", "[6]", "[2,7]", "[7]", "[6,3]", "[1]"]);
    let converted = convert_doc(&bytes).unwrap();
    assert_eq!(converted.report.stats.converted, 1);
    assert_eq!(converted.report.left, 0);
    assert_eq!(converted.plan.citations.len(), 11);
    assert_eq!(texts(&check::read(&converted.bytes).unwrap()).last().unwrap(), "[8]");
    for result in [&out, &converted.bytes] {
        let after = Package::read(result).unwrap();
        for (part, box_xml) in [(docx::DOCUMENT, &textbox), (FOOTNOTES, &textbox), (ENDNOTES, &n_textbox)] {
            assert!(after.get_str(part).unwrap().contains(box_xml), "{part} 的文本框被改了");
        }
        assert!(check::verify(result, &fixture::lookup, &NumberedRender).unwrap().ok);
    }

    let tampered = with_doc_xml(&out, |xml| xml.replace("框内书目", "框内书目被改"));
    assert!(!check::outside_changed(&check::read(&out).unwrap(), &check::read(&tampered).unwrap()).is_empty());

    // 文本框即使落在一个 Zotero 引文域的显示结果里，也不能随域一起删掉。
    let field = fixture::zotero_citation("zA", &[("rl-item-0001", None)], "[1]");
    let mut mixed = field.clone();
    mixed.insert_str(mixed.rfind("<w:r>").unwrap(), &textbox);
    let bytes = with_doc_xml(&fixture::zotero_doc("http://www.zotero.org/styles/apa"), |xml| xml.replace(&field, &mixed));
    let converted = convert_doc(&bytes).unwrap();
    assert_eq!(converted.report.stats.converted, 3);
    assert_eq!(converted.report.left, 2);
    assert!(doc_xml(&converted.bytes).contains(&mixed));
}

/// 没有注码的注里只有 Zotero 域：也要逐注报告是哪条
#[test]
fn orphaned_notes_with_only_zotero_fields_are_reported_one_by_one() {
    let mut pkg = Package::read(&notes_seed()).unwrap();
    let z = fixture::zotero_citation;
    let xml = pkg.get_str(FOOTNOTES).unwrap().replace("</w:footnotes>", &format!(
        r#"<w:footnote w:id="7"><w:p>{}</w:p></w:footnote><w:footnote w:id="8"><w:p>{}</w:p></w:footnote><w:footnote w:id="9"><w:p><w:r><w:t>没有引文</w:t></w:r></w:p></w:footnote></w:footnotes>"#,
        z("zSeven", &[("rl-item-0004", None)], "[1]"), z("zEight", &[("rl-item-0005", None)], "[2]")));
    pkg.set(FOOTNOTES, xml.into_bytes());
    let xml = pkg.get_str(ENDNOTES).unwrap().replace("</n:endnotes>", &format!(r#"<n:endnote n:id="7"><n:p>{}</n:p></n:endnote></n:endnotes>"#, z("zEnd", &[("rl-item-0005", None)], "[2]").replace("w:", "n:")));
    pkg.set(ENDNOTES, xml.into_bytes());
    let (out, _) = refreshed(&pkg.write().unwrap());
    let report = check::verify(&out, &fixture::lookup, &NumberedRender).unwrap();
    assert!(!report.ok);
    assert_eq!(report.problems.len(), 3, "{:?}", report.problems);
    for (problem, note) in report.problems.iter().zip(["脚注 7 ", "脚注 8 ", "尾注 7 "]) {
        assert!(problem.starts_with(note) && problem.contains("Zotero"), "{problem}");
    }
}

/// 没法重新排版（缺数据部件、数据版本太新、排版器出错）时，已经发现的问题照样一起交回
#[test]
fn verify_merges_every_problem_when_it_cannot_render() {
    struct Broken;
    impl Render for Broken {
        fn render(&self, _: &RenderRequest) -> Result<Rendered, String> {
            Err("样式文件坏了".into())
        }
    }
    let mut pkg = Package::read(&notes_seed()).unwrap();
    // 尾注 1 没了注码，书目多出一份
    let xml = pkg.get_str(docx::DOCUMENT).unwrap().replace(r#"<w:endnoteReference w:id="1"/>"#, "")
        .replace("<w:sectPr>", r#"<w:sdt><w:sdtPr><w:tag w:val="pith:bibliography"/></w:sdtPr><w:sdtContent><w:p/></w:sdtContent></w:sdt><w:sectPr>"#);
    pkg.set(docx::DOCUMENT, xml.into_bytes());
    let good = pkg.write().unwrap();
    let store = pkg.get_str("customXml/item1.xml").unwrap();
    pkg.set("customXml/item1.xml", b"<x/>".to_vec());
    let missing = pkg.write().unwrap();
    pkg.set("customXml/item1.xml", store.replace(r#"version="1""#, r#"version="9""#).into_bytes());
    let newer = pkg.write().unwrap();
    for (bytes, render, cause) in [(&missing, &NumberedRender as &dyn Render, "没有 Pith 引文数据"), (&newer, &NumberedRender, "更新版本"), (&good, &Broken, "样式文件坏了")] {
        let report = check::verify(bytes, &fixture::lookup, render).unwrap();
        assert!(!report.ok);
        for part in ["尾注 1 ", cause, "书目控件应有 1 个，实际 2 个"] {
            assert_eq!(report.problems.iter().filter(|p| p.contains(part)).count(), 1, "{part}: {:?}", report.problems);
        }
    }
    let report = check::verify(&good, &|_| Err("文献库打不开".into()), &NumberedRender).unwrap();
    assert!(report.problems.iter().any(|p| p.contains("尾注 1 ")) && report.problems.iter().any(|p| p.contains("文献库打不开")));
}

/// 没有注码的注（不转）和正常的注域代码一样、显示的字不同：核对要认实际转换的那处
#[test]
fn converts_the_right_one_of_two_identical_zotero_codes() {
    let mut pkg = Package::read(&fixture::zotero_doc("http://www.zotero.org/styles/apa")).unwrap();
    let xml = pkg.get_str(docx::DOCUMENT).unwrap().replace("。早期研究依赖问卷</w:t></w:r>", r#"。早期研究依赖问卷</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r>"#);
    pkg.set(docx::DOCUMENT, xml.into_bytes());
    let field = fixture::zotero_citation("zSame", &[("rl-item-0004", None)], "[2]");
    let orphan = field.replace("<w:t>[2]</w:t>", "<w:t>[8]</w:t>");
    add_notes(&mut pkg, "footnote", &format!(r#"<w:footnote w:id="1"><w:p>{orphan}</w:p></w:footnote><w:footnote w:id="2"><w:p>{field}</w:p></w:footnote>"#));
    let c = convert_doc(&pkg.write().unwrap()).unwrap();
    assert_eq!((c.report.stats.converted, c.report.left), (5, 2), "没有注码的注和修订里的各留一处");
    assert_eq!(c.report.notes.iter().filter(|n| n.starts_with("脚注 1 ")).count(), 1, "{:?}", c.report.notes);
    let notes = Package::read(&c.bytes).unwrap().get_str(FOOTNOTES).unwrap();
    assert!(notes.contains(&orphan) && !notes.contains(&field));
}

/// 书目域前面同一段里有引文域：引文换掉以后书目才认得出来，核对的位置要跟着变
#[test]
fn converts_a_bibliography_right_after_a_citation() {
    let src = with_doc_xml(&fixture::zotero_doc("http://www.zotero.org/styles/apa"), |x| {
        let at = x.find(r#"<w:pStyle w:val="Bibliography"/>"#).unwrap();
        let at = at + x[at..].find("</w:pPr>").unwrap() + "</w:pPr>".len();
        format!("{}{}{}", &x[..at], fixture::zotero_citation("zLead", &[("rl-item-0002", None)], "[3]"), &x[at..])
    });
    let c = convert_doc(&src).unwrap();
    assert!(c.report.bibliography);
    assert_eq!((c.report.stats.converted, c.report.left), (5, 1));
}

// ---------- 交稿副本 ----------

use pith_word::cite::flatten::{flatten, FlattenError};

const HEADER: &str = "word/header1.xml";

/// 正文、注、表格、文本框、页眉里都有引文，有书目，另有别人的控件、别人的数据部件
fn everywhere() -> Vec<u8> {
    let (bytes, _) = refreshed(&notes_seed());
    let mut pkg = Package::read(&bytes).unwrap();
    let nested = fixture::cite("seed-a", 71).replace("</w:sdtContent>", &format!("{}</w:sdtContent>", fixture::cite("seed-b", 72).replace("[…]", "[内]")));
    let other = format!(r#"<w:sdt><w:sdtPr><w:tag w:val="other"/></w:sdtPr><w:sdtContent><w:r><w:t>别人的控件</w:t></w:r>{}</w:sdtContent></w:sdt>"#, fixture::cite("seed-c", 73));
    let textbox = format!(r#"<w:r><w:pict><w:txbxContent><w:p>{nested}</w:p></w:txbxContent></w:pict></w:r>"#);
    let table = format!("<w:tbl><w:tr><w:tc><w:p>{}</w:p></w:tc></w:tr></w:tbl>", fixture::cite("seed-d", 74));
    let xml = pkg.get_str(docx::DOCUMENT).unwrap().replace("<w:sectPr>", &format!("<w:p>{other}{textbox}</w:p>{table}<w:sectPr>"));
    pkg.set(docx::DOCUMENT, xml.into_bytes());
    pkg.set(HEADER, format!(r#"<?xml version="1.0" encoding="UTF-8"?><x:hdr xmlns:x="{}"><x:p>{}</x:p></x:hdr>"#, pith_word::NS_W, fixture::cite("seed-a", 75).replace("w:", "x:")).into_bytes());
    pkg.set("customXml/item5.xml", br#"<b:Sources xmlns:b="urn:other"/>"#.to_vec());
    pkg.write().unwrap()
}

fn paragraphs(xml: &str) -> Vec<String> {
    let doc = roxmltree::Document::parse(xml).unwrap();
    let is = |n: &roxmltree::Node, l: &str| n.has_tag_name((pith_word::NS_W, l));
    doc.descendants().filter(|n| is(n, "p")).map(|p| p.descendants().filter(|n| is(n, "t")).filter_map(|t| t.text()).collect()).collect()
}

/// 控件和数据部件都没了，字、格式、别人的东西一样不少
#[test]
fn final_copy_keeps_the_text_and_drops_every_trace_of_pith() {
    let fields = r#"<w:p><w:bookmarkStart w:id="79" w:name="eq_test"/><w:fldSimple w:instr=" SEQ Equation "><w:r><w:t>1</w:t></w:r></w:fldSimple><w:bookmarkEnd w:id="79"/></w:p><w:p><w:fldSimple w:instr=" REF eq_test "><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p>"#;
    let src = with_doc_xml(&everywhere(), |doc| doc.replacen("<w:body>", &format!("<w:body>{fields}"), 1));
    let before = Package::read(&src).unwrap();
    let after = Package::read(&flatten(&src).unwrap()).unwrap();
    for part in [docx::DOCUMENT, FOOTNOTES, ENDNOTES, HEADER] {
        let (a, b) = (before.get_str(part).unwrap(), after.get_str(part).unwrap());
        assert!(a.contains("pith:cite:") && !b.contains("pith:"), "{part}");
        assert_eq!(paragraphs(&a), paragraphs(&b), "{part}");
        for tag in ["vertAlign", ":i/>", "hanging=", "footnoteReference", "endnoteReference", "sectPr"] {
            assert_eq!(a.matches(tag).count(), b.matches(tag).count(), "{part} {tag}");
        }
    }
    let doc = after.get_str(docx::DOCUMENT).unwrap();
    assert!(doc.contains(" SEQ Equation ") && doc.contains(" REF eq_test "));
    assert_eq!(doc.matches("<w:sdt>").count(), 1, "别人的控件留着");
    assert!(doc.contains(r#"<w:tag w:val="other"/>"#) && doc.contains("[内]"));
    assert_eq!(before.names().into_iter().filter(|n| after.get(n).is_none()).collect::<Vec<_>>(), ["customXml/item1.xml", "customXml/itemProps1.xml", "customXml/_rels/item1.xml.rels"]);
    assert!(after.names().iter().all(|n| !after.get_str(n).unwrap().contains(STORE_NS)));
    assert_eq!(before.get("customXml/item5.xml"), after.get("customXml/item5.xml"));
    let rels = after.get_str("word/_rels/document.xml.rels").unwrap();
    assert!(!rels.contains("customXml") && rels.contains("rIdSettings") && rels.contains("footnotes.xml"));
    let ct = after.get_str("[Content_Types].xml").unwrap();
    assert!(!ct.contains("itemProps1") && ct.contains("/word/settings.xml"));
    // 再做一次：已经没有 Pith 的东西
    assert_eq!(flatten(&after.write().unwrap()), Err(FlattenError::NoPith));
}

/// 两份数据部件都去掉；Word 自己重写过的属性部件里没有命名空间，也跟着去掉
#[test]
fn final_copy_drops_leftover_data_parts() {
    let mut pkg = Package::read(&everywhere()).unwrap();
    pkg.set("customXml/item9.xml", pkg.get("customXml/item1.xml").unwrap().to_vec());
    pkg.set("customXml/itemProps9.xml", br#"<ds:datastoreItem ds:itemID="{8E2F0D52-6A43-4C11-9D5E-0F00C0FFEE09}" xmlns:ds="http://schemas.openxmlformats.org/officeDocument/2006/customXml"><ds:schemaRefs/></ds:datastoreItem>"#.to_vec());
    pkg.set("customXml/_rels/item9.xml.rels", pkg.get_str("customXml/_rels/item1.xml.rels").unwrap().replace("itemProps1", "itemProps9").into_bytes());
    let after = Package::read(&flatten(&pkg.write().unwrap()).unwrap()).unwrap();
    assert_eq!(after.names().into_iter().filter(|n| n.starts_with("customXml/")).collect::<Vec<_>>(), ["customXml/item5.xml"]);
}

/// 别家的部件里提到 Pith 的命名空间：不是我们的数据，留着；没有主人的 Pith 属性部件去掉
#[test]
fn final_copy_knows_its_own_data_by_the_root_element() {
    let mut pkg = Package::read(&everywhere()).unwrap();
    let broken = format!("<note>{STORE_NS}");
    pkg.set("customXml/item8.xml", broken.clone().into_bytes());
    let notes = format!(r#"<x:notes xmlns:x="urn:other" about="{STORE_NS}"><x:citations/></x:notes>"#);
    let props = pkg.get_str("customXml/itemProps1.xml").unwrap();
    pkg.set("customXml/item6.xml", notes.clone().into_bytes());
    // 别家的部件用的属性部件，里面恰好也写着我们的命名空间
    pkg.set("customXml/itemProps6.xml", props.clone().into_bytes());
    pkg.set("customXml/_rels/item6.xml.rels", pkg.get_str("customXml/_rels/item1.xml.rels").unwrap().replace("itemProps1", "itemProps6").into_bytes());
    pkg.set("customXml/itemProps7.xml", props.clone().into_bytes());
    let after = Package::read(&flatten(&pkg.write().unwrap()).unwrap()).unwrap();
    assert_eq!(after.names().into_iter().filter(|n| n.starts_with("customXml/")).collect::<Vec<_>>(), ["customXml/item5.xml", "customXml/item8.xml", "customXml/item6.xml", "customXml/itemProps6.xml", "customXml/_rels/item6.xml.rels"]);
    assert_eq!(after.get_str("customXml/item6.xml").unwrap(), notes);
    assert_eq!(after.get_str("customXml/item8.xml").unwrap(), broken);
    assert_eq!(flatten(&after.write().unwrap()), Err(FlattenError::NoPith));
    // 只剩一个孤立的属性部件也清得掉
    let mut left = after.clone();
    left.set("customXml/itemProps8.xml", props.into_bytes());
    assert!(Package::read(&flatten(&left.write().unwrap()).unwrap()).unwrap().get("customXml/itemProps8.xml").is_none());
    // 刷新也不把别家的当成数据
    assert!(docx::read_store(&after).is_none());
}

/// Windows 的 Word 把数据部件存成 UTF-16：读得到、刷新得了、去得掉
#[test]
fn data_parts_in_utf16_are_ours_too() {
    let wide = |s: &str| {
        let s = s.replace("UTF-8", "UTF-16");
        [0xFEFFu16].into_iter().chain(s.encode_utf16()).flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
    };
    let mut pkg = Package::read(&everywhere()).unwrap();
    let store = docx::read_store(&pkg).unwrap().unwrap();
    for part in ["customXml/item1.xml", "customXml/itemProps1.xml"] {
        let text = pkg.get_str(part).unwrap();
        pkg.set(part, wide(&text));
    }
    assert_eq!(docx::read_store(&pkg).unwrap().unwrap(), store);
    let bytes = pkg.write().unwrap();
    let after = Package::read(&flatten(&bytes).unwrap()).unwrap();
    assert_eq!(after.names().into_iter().filter(|n| n.starts_with("customXml/")).collect::<Vec<_>>(), ["customXml/item5.xml"]);
    let (out, _) = refreshed(&bytes);
    let out = Package::read(&out).unwrap();
    assert_eq!(out.names().into_iter().filter(|n| n.starts_with("customXml/item") && !n.contains("Props")).count(), 2, "写回原来那份，不另加");
    let plain = Package::read(&refreshed(&everywhere()).0).unwrap();
    assert_eq!(docx::read_store(&out).unwrap().unwrap(), docx::read_store(&plain).unwrap().unwrap(), "和 UTF-8 的刷新出来一样");
}

/// Word 真会写出来的结构：文本框的两个分支、修订里外的控件、跨过控件边界的书签
#[test]
fn final_copy_handles_what_word_writes() {
    const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
    let boxed = |n| format!("<w:txbxContent><w:p>{}</w:p></w:txbxContent>", fixture::cite("seed-a", n));
    let shape = format!(
        r#"<w:p><w:r><mc:AlternateContent xmlns:mc="{MC}"><mc:Choice Requires="wps"><w:drawing><wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:txbx>{}</wps:txbx></wps:wsp></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml"><v:textbox>{}</v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"#,
        boxed(81),
        boxed(81)
    );
    let mark = |kind: &str, id: u32, inner: &str| format!(r#"<w:{kind} w:id="{id}" w:author="Someone" w:date="2026-11-01T00:00:00Z">{inner}</w:{kind}>"#);
    // 整处引文是修订插入的；引文里面的字改过
    let inserted = mark("ins", 90, &fixture::cite("seed-b", 82));
    let inner = mark("del", 91, "<w:r><w:delText>[旧]</w:delText></w:r>") + &mark("ins", 92, "<w:r><w:t>[新]</w:t></w:r>");
    let edited = fixture::cite("seed-c", 83).replace("</w:sdtContent>", &format!("{inner}</w:sdtContent>"));
    // 书签从引文里开始、到引文外结束，另一个反过来
    let marked = format!(
        r#"<w:bookmarkStart w:id="95" w:name="into"/>{}<w:bookmarkEnd w:id="96"/>"#,
        fixture::cite("seed-d", 84).replace("</w:sdtContent>", r#"<w:bookmarkEnd w:id="95"/><w:bookmarkStart w:id="96" w:name="out"/></w:sdtContent>"#)
    );
    let src = with_doc_xml(&fixture::seed("apa", true), |x| x.replace("<w:sectPr>", &format!("{shape}<w:p>{inserted}{edited}{marked}</w:p><w:sectPr>")));
    let (a, b) = (Package::read(&src).unwrap().get_str(docx::DOCUMENT).unwrap(), Package::read(&flatten(&src).unwrap()).unwrap().get_str(docx::DOCUMENT).unwrap());
    assert!(a.matches("pith:cite:seed-a").count() >= 2 && !b.contains("pith:") && !b.contains("<w:sdt>"));
    assert_eq!(paragraphs(&a), paragraphs(&b));
    for tag in ["<mc:Choice", "<mc:Fallback", "<w:txbxContent>", "<w:ins ", "<w:del ", "<w:delText", "<w:bookmarkStart", "<w:bookmarkEnd"] {
        assert_eq!(a.matches(tag).count(), b.matches(tag).count(), "{tag}");
        assert!(b.contains(tag), "{tag}");
    }
    let order = ["w:name=\"into\"", "<w:bookmarkEnd w:id=\"95\"", "w:name=\"out\"", "<w:bookmarkEnd w:id=\"96\""].map(|t| b.find(t).unwrap_or_else(|| panic!("{t}")));
    assert!(order.is_sorted(), "书签的头尾次序没变");
}

#[test]
fn final_copy_refuses_what_it_cannot_do() {
    let plain = {
        let mut pkg = Package::read(&fixture::seed("apa", false)).unwrap();
        for part in ["customXml/item1.xml", "customXml/itemProps1.xml", "customXml/_rels/item1.xml.rels"] {
            pkg.remove(part);
        }
        pkg.set(docx::DOCUMENT, format!(r#"<w:document xmlns:w="{}"><w:body><w:p><w:r><w:t>pith:cite:x</w:t></w:r></w:p></w:body></w:document>"#, pith_word::NS_W).into_bytes());
        pkg.write().unwrap()
    };
    assert_eq!(flatten(&plain), Err(FlattenError::NoPith), "正文里写着这几个字不算");
    assert_eq!(flatten(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1]), Err(FlattenError::NotDocx));
    assert_eq!(flatten(b"plain text"), Err(FlattenError::NotDocx));
    let strict = with_doc_xml(&fixture::seed("apa", false), |x| x.replace(pith_word::NS_W, "http://purl.oclc.org/ooxml/wordprocessingml/main"));
    let unsupported = with_doc_xml(&strict, |x| x.replace("11906", "21unknown"));
    assert!(matches!(flatten(&unsupported), Err(FlattenError::Damaged(e)) if e.contains("Strict") && e.contains("另存")));
    let broken = with_doc_xml(&fixture::seed("apa", false), |x| x.replacen("</w:p>", "", 1));
    assert!(matches!(flatten(&broken), Err(FlattenError::Damaged(_))));
}

/// Zotero 引文里的前缀、后缀、省作者转过来还在，也排进引文
#[test]
fn zotero_affixes_survive_conversion() {
    let src = with_doc_xml(&fixture::zotero_doc("http://www.zotero.org/styles/apa"), |x| {
        let one = fixture::zotero_citation("zC", &[("rl-item-0006", None)], "[4]");
        let items = r#"{"id":1,"uris":["http://zotero.org/users/9999/items/SYNTH002"],"prefix":"see ","suffix":" ff.","suppress-author":true}"#;
        let code = format!(r#" ADDIN ZOTERO_ITEM CSL_CITATION {{"citationID":"zC","properties":{{"plainCitation":"(see 2018 ff.)"}},"citationItems":[{items}]}} "#);
        let f = |k: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{k}"/></w:r>"#);
        let new = format!(r#"{}<w:r><w:instrText xml:space="preserve">{}</w:instrText></w:r>{}<w:r><w:t>(see 2018 ff.)</w:t></w:r>{}"#, f("begin"), code.replace('&', "&amp;"), f("separate"), f("end"));
        assert!(x.contains(&one));
        x.replace(&one, &new)
    });
    let snap = check::read(&convert_doc(&src).unwrap().bytes).unwrap();
    assert_eq!(texts(&snap)[2], "[see 3 ff.]");
    let store = snap.store.unwrap().unwrap();
    let item = store.citations.values().flat_map(|c| &c.items).find(|i| i.suppress).unwrap();
    assert_eq!((item.id.as_str(), item.prefix.as_deref(), item.suffix.as_deref()), ("rl-item-0002", Some("see "), Some(" ff.")));
}

/// 真实文件（只读）：`PITH_DOCX_DIR` 下每份有 Pith 引文的 .docx 都做一份副本，写到 `PITH_DOCX_OUT`
#[test]
#[ignore]
fn final_copy_of_real_files() {
    let dir = std::env::var("PITH_DOCX_DIR").expect("请设置 PITH_DOCX_DIR");
    let out = std::path::PathBuf::from(std::env::var("PITH_DOCX_OUT").expect("请设置 PITH_DOCX_OUT"));
    let mut n = 0;
    for e in std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "docx")) {
        let src = std::fs::read(e.path()).unwrap();
        match flatten(&src) {
            Ok(copy) => {
                std::fs::write(out.join(e.file_name()), copy).unwrap();
                n += 1;
            }
            Err(err) => assert_eq!(err, FlattenError::NoPith, "{:?}", e.file_name()),
        }
    }
    assert!(n > 0);
    println!("{n} 份");
}

#[test]
fn strict_final_copy_reopens_with_styles_and_citations() {
    let (bytes, _) = refreshed(&fixture::seed("apa", false));
    let mut pkg = Package::read(&bytes).unwrap();
    let before = pkg.get_str(docx::DOCUMENT).unwrap();
    assert!(before.contains("pith:cite:"));
    pkg.set("word/styles.xml", format!(r#"<w:styles xmlns:w="{}"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:rPr><w:sz w:val="11pt"/></w:rPr></w:style></w:styles>"#, pith_word::NS_W).into_bytes());
    let rels = pkg.get_str("word/_rels/document.xml.rels").unwrap().replace("</Relationships>", r#"<Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#);
    pkg.set("word/_rels/document.xml.rels", rels.into_bytes());
    let ct = pkg.get_str("[Content_Types].xml").unwrap().replace("</Types>", r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#);
    pkg.set("[Content_Types].xml", ct.into_bytes());
    for part in pkg.names().into_iter().filter(|n| n.ends_with(".xml") || n.ends_with(".rels")).map(str::to_owned).collect::<Vec<_>>() {
        let mut text = pkg.get_str(&part).unwrap();
        for group in ["wordprocessingml", "officeDocument"] {
            text = text.replace(&format!("http://schemas.openxmlformats.org/{group}/2006/"), &format!("http://purl.oclc.org/ooxml/{group}/"));
        }
        pkg.set(&part, text.into_bytes());
    }
    let out = flatten(&pkg.write().unwrap()).unwrap();
    let doc = engine_word::Document::open(&out).unwrap();
    let pkg = doc.package();
    assert!(pkg.changed_parts().is_empty());
    let body = pkg.get_str(docx::DOCUMENT).unwrap();
    assert_eq!(paragraphs(&before), paragraphs(&body));
    assert!(!body.contains("pith:") && docx::read_store(pkg).is_none());
    assert!(pkg.get_str("word/styles.xml").unwrap().contains(r#"w:val="22""#));
    assert!(pkg.get_str("word/settings.xml").unwrap().contains(pith_word::NS_W));
    assert_eq!(flatten(&out), Err(FlattenError::NoPith));
}
