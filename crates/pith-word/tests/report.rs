use engine_word::{
    Document, NS_R, NS_W, create, images,
    neutral::{self, Block},
    package::relationships,
    read::ReadOptions,
    samples::png_image,
};
use pith_word::report::{front::{has_front, prepend_front}, templates::{NATIVE, TEMPLATE_MAIN, native}};

#[test]
fn native_templates_are_deterministic_and_readable() {
    for (name, _, _) in NATIVE {
        let bytes = native(name).unwrap();
        assert_eq!(bytes, native(name).unwrap());
        let doc = Document::open(&bytes).unwrap();
        let read = doc.read(&ReadOptions::ALL).unwrap();
        assert!(doc.package().get_str("[Content_Types].xml").unwrap().contains(TEMPLATE_MAIN));
        let styles = doc.package().get_str("word/styles.xml").unwrap();
        let styles = roxmltree::Document::parse(&styles).unwrap();
        let names: Vec<_> = styles.descendants().filter(|n| n.has_tag_name((NS_W, "name")))
            .filter_map(|n| n.attribute((NS_W, "val"))).collect();
        for style in ["Normal", "Title", "heading 1", "heading 2", "heading 3", "heading 4",
            "heading 5", "heading 6", "caption", "List Paragraph", "TOC Heading", "toc 1",
            "toc 2", "toc 3", "footnote text", "footnote reference", "header", "footer",
            "Quote", "Hyperlink"]
        {
            assert!(names.contains(&style), "{name} 缺少 {style}");
        }
        let xml = doc.package().get_str(doc.main_part()).unwrap();
        let tree = roxmltree::Document::parse(&xml).unwrap();
        let sections: Vec<_> = tree.descendants().filter(|n| n.has_tag_name((NS_W, "sectPr"))).collect();
        let last = sections.last().unwrap();
        assert!(last.children().any(|n| n.has_tag_name((NS_W, "pgNumType")) && n.attribute((NS_W, "start")) == Some("1")));
        if name == "毕业论文" {
            assert!(has_front(&bytes));
            for field in ["题目", "英文题目", "学校", "学位", "作者", "学号", "学院", "专业", "导师", "日期"] {
                assert!(read.paras.iter().any(|p| p.text.contains(&format!("{{{{{field}}}}}"))), "{field}");
            }
            assert!(read.paras.iter().any(|p| p.text == "原创性声明"));
            assert_eq!(sections.len(), 2);
            assert!(sections[0].parent().unwrap().has_tag_name((NS_W, "pPr")));
            assert!(sections[0].children().any(|n| n.has_tag_name((NS_W, "type")) && n.attribute((NS_W, "val")) == Some("nextPage")));
            assert!(!sections[0].children().any(|n| matches!(n.tag_name().name(), "headerReference" | "footerReference")));
        } else {
            assert!(!has_front(&bytes));
            assert_eq!(read.total, 1);
        }
    }
}

#[test]
fn english_template_uses_western_layout() {
    let bytes = native("英文报告").unwrap();
    let doc = Document::open(&bytes).unwrap();
    let pkg = doc.package();
    let styles_xml = pkg.get_str("word/styles.xml").unwrap();
    let styles = roxmltree::Document::parse(&styles_xml).unwrap();
    let style = |id| styles.descendants().find(|n| n.has_tag_name((NS_W, "style")) && n.attribute((NS_W, "styleId")) == Some(id)).unwrap();
    let prop = |id, tag, attr| style(id).descendants().find(|n| n.has_tag_name((NS_W, tag))).unwrap().attribute((NS_W, attr));
    for fonts in styles.descendants().filter(|n| n.has_tag_name((NS_W, "rFonts"))) {
        for attr in ["ascii", "hAnsi", "cs"] {
            assert_eq!(fonts.attribute((NS_W, attr)), Some("Times New Roman"));
        }
        assert_eq!(fonts.attribute((NS_W, "eastAsia")), Some("宋体"));
    }
    assert_eq!(prop("Normal", "ind", "firstLine"), Some("0"));
    assert_eq!(prop("Normal", "spacing", "after"), Some("160"));
    assert_eq!(prop("Normal", "jc", "val"), Some("left"));
    assert_eq!(prop("TOC2", "ind", "left"), Some("360"));
    assert_eq!(prop("TOC3", "ind", "left"), Some("720"));
    assert_eq!(prop("Quote", "ind", "left"), Some("360"));
    assert_eq!(prop("Quote", "ind", "right"), Some("360"));
    assert!(!styles_xml.contains("Chars"));
    for id in ["Title", "Heading1", "Heading2", "Heading3", "Heading4", "Heading5", "Heading6", "TOCHeading"] {
        assert!(style(id).descendants().any(|n| n.has_tag_name((NS_W, "b"))), "{id}");
    }
    let settings = pkg.get_str("word/settings.xml").unwrap();
    for forbidden in ["useFELayout", "compressPunctuation", "balanceSingleByteDoubleByteWidth"] {
        assert!(!settings.contains(forbidden), "{forbidden}");
    }
    assert!(pkg.get_str(doc.main_part()).unwrap().contains(r#"<w:docGrid w:type="default"/>"#));
    assert!(pkg.get_str("word/header1.xml").unwrap().contains(" STYLEREF &quot;Title&quot; "));
    assert_eq!(prop("Header", "jc", "val"), Some("right"));
    assert_eq!(prop("Footer", "jc", "val"), Some("center"));
}

#[test]
fn prepending_front_copies_media_and_links_and_moves_bookmarks() {
    let with_picture = |label: &str, png: Vec<u8>| {
        let mut doc = neutral::from_markdown(&format!("{label} [链接](https://example.com/?a=1&b=2)"), &[]);
        doc.blocks.push(Block::Picture {
            src: "image.png".into(), width_pt: 75.0, height_pt: 50.0, caption: None, alt: Some(label.into()),
        });
        let options = create::Options { media: [("image.png".into(), png)].into(), ..Default::default() };
        let bytes = create::docx(&doc, &options).unwrap().bytes;
        Document::open(&bytes).unwrap().into_package()
    };
    let front_png = png_image(32, 16, None);
    let body_png = png_image(16, 16, None);
    let mut front = with_picture("封面", front_png.clone());
    let mut body = with_picture("正文", body_png.clone());
    for (pack, name) in [(&mut front, "_Toc_ew1"), (&mut body, "_Toc_ew1")] {
        let xml = pack.get_str("word/document.xml").unwrap().replacen("<w:p>", &format!(
            r#"<w:p><w:bookmarkStart w:id="1" w:name="{name}"/><w:bookmarkEnd w:id="1"/>"#
        ), 1);
        pack.set("word/document.xml", xml.into_bytes());
    }
    let source_xml = front.get_str("word/document.xml").unwrap().replacen("</w:p>", concat!(
        r#"<w:hyperlink w:anchor="_Toc_ew1"/><w:fldSimple w:instr=" PAGEREF _Toc_ew1 \h "/>"#,
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> REF _Toc</w:instrText></w:r>"#,
        r#"<w:r><w:instrText xml:space="preserve">_ew1 \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
        r#"<w:commentRangeStart w:id="3"/><w:commentRangeEnd w:id="3"/><w:r><w:commentReference w:id="3"/></w:r></w:p>"#,
    ), 1);
    front.set("word/document.xml", source_xml.into_bytes());
    let xml = front.get_str("word/_rels/document.xml.rels").unwrap();
    let xml = xml.replace("Target=\"media/", "Target=\"../word/media/");
    front.set("word/_rels/document.xml.rels", xml.into_bytes());

    let bytes = prepend_front(&body.write().unwrap(), &front.write().unwrap()).unwrap();
    let doc = Document::open(&bytes).unwrap();
    let read = doc.read(&ReadOptions::ALL).unwrap();
    assert_eq!(read.total, 4);
    assert_eq!(read.paras[0].text, "封面 链接");
    assert_eq!(read.paras[2].text, "正文 链接");
    let pics = images::list(&doc).unwrap().images;
    assert_eq!(pics.iter().map(|img| img.pixels.unwrap()).collect::<Vec<_>>(), [[32, 16], [16, 16]]);
    let rels = relationships(doc.package(), "word/_rels/document.xml.rels");
    assert!(rels.iter().any(|(id, kind, dest, mode)| id.starts_with("rIdFront")
        && kind == &format!("{NS_R}/hyperlink") && dest == "https://example.com/?a=1&b=2" && mode == "External"));
    let rel_target = &rels.iter().find(|r| r.0.starts_with("rIdFront") && r.1.ends_with("/image")).unwrap().2;
    assert!(rel_target.starts_with("media/"), "期望相对路径：{rel_target}");
    let path = format!("word/{rel_target}");
    assert_eq!(doc.package().get(&path).unwrap(), front_png);
    let original = body.names().into_iter().find(|name| name.contains("/media/")).unwrap();
    assert_ne!(path, original);
    assert_eq!(doc.package().get(original).unwrap(), body_png);
    let types = doc.package().get_str("[Content_Types].xml").unwrap();
    assert!(types.contains(&format!(r#"PartName="/{path}" ContentType="image/png""#)));
    let xml = doc.package().get_str(doc.main_part()).unwrap();
    let tree = roxmltree::Document::parse(&xml).unwrap();
    for tag in ["bookmarkStart", "bookmarkEnd"] {
        let ids: Vec<_> = tree.descendants().filter(|n| n.has_tag_name((NS_W, tag)))
            .map(|n| n.attribute((NS_W, "id")).unwrap()).collect();
        assert_eq!(ids, ["2", "1"]);
    }
    let bookmarks: Vec<_> = tree.descendants().filter(|n| n.has_tag_name((NS_W, "bookmarkStart")))
        .map(|n| n.attribute((NS_W, "name")).unwrap()).collect();
    assert_eq!(bookmarks, ["PithFrontBookmark1", "_Toc_ew1"]);
    assert!(xml.contains(r#"w:anchor="PithFrontBookmark1""#));
    assert!(xml.contains(r#"PAGEREF PithFrontBookmark1 \h"#));
    assert!(xml.contains(r#"REF PithFrontBookmark1 \h"#));
    assert!(!xml.contains("w:comment"));
    assert_eq!(prepend_front(&bytes, &native("事实调研").unwrap()).unwrap(), bytes);
}

fn check_order(parent: roxmltree::Node<'_, '_>, order: &[&str], label: &str) {
    let mut last = 0;
    for child in parent.children().filter(|n| n.is_element()) {
        let name = child.tag_name().name();
        let pos = order.iter().position(|&item| item == name)
            .unwrap_or_else(|| panic!("{label} 出现未列出的子元素 <{name}>"));
        assert!(pos >= last, "{label} 的子元素 <{name}> 顺序不对（应在位置 {last} 之后，实际在 {pos}）");
        last = pos;
    }
}

#[test]
fn native_templates_match_ooxml_element_order_and_parts() {
    const PPR: &[&str] = &[
        "pStyle", "keepNext", "keepLines", "pageBreakBefore", "framePr", "widowControl",
        "numPr", "suppressLineNumbers", "pBdr", "shd", "tabs", "spacing", "ind",
        "contextualSpacing", "jc", "outlineLvl", "rPr", "sectPr",
    ];
    const RPR: &[&str] = &[
        "rStyle", "rFonts", "b", "bCs", "i", "iCs", "caps", "smallCaps", "strike",
        "color", "spacing", "w", "kern", "position", "sz", "szCs", "highlight", "u",
        "shd", "vertAlign", "lang",
    ];
    const SECT: &[&str] = &[
        "headerReference", "footerReference", "type", "pgSz", "pgMar",
        "pgNumType", "cols", "vAlign", "titlePg", "textDirection", "docGrid",
    ];
    const STYLE: &[&str] = &[
        "name", "basedOn", "next", "uiPriority", "semiHidden", "unhideWhenUsed",
        "qFormat", "pPr", "rPr", "tblPr",
    ];
    const APP: &[&str] = &[
        "Template", "TotalTime", "ScaleCrop", "LinksUpToDate", "SharedDoc",
        "HyperlinksChanged", "Application", "DocSecurity",
    ];
    const SETTINGS: &[&str] = &[
        "zoom", "defaultTabStop", "characterSpacingControl", "compat",
    ];
    const COMPAT: &[&str] = &[
        "spaceForUL", "balanceSingleByteDoubleByteWidth", "doNotLeaveBackslashAlone",
        "ulTrailSpace", "doNotExpandShiftReturn", "adjustLineHeightInTable",
        "useFELayout", "compatSetting",
    ];
    const FONT: &[&str] = &["altName", "panose1", "charset", "family", "pitch"];

    for (name, _, _) in NATIVE {
        let bytes = native(name).unwrap();
        let doc = Document::open(&bytes).unwrap();
        let pkg = doc.package();
        let ct_src = pkg.get_str("[Content_Types].xml").unwrap();
        let ct = roxmltree::Document::parse(&ct_src).unwrap();
        let overrides: Vec<_> = ct.descendants().filter(|n| n.has_tag_name("Override"))
            .filter_map(|n| n.attribute("PartName")).collect();
        for part in [
            "word/document.xml", "word/styles.xml", "word/settings.xml", "word/fontTable.xml",
            "word/header1.xml", "word/footer1.xml", "docProps/core.xml", "docProps/app.xml",
            "docProps/custom.xml",
        ] {
            assert!(pkg.get(part).is_some(), "{name} 缺少 {part}");
            assert!(overrides.contains(&format!("/{part}").as_str()), "{name} 缺少 Override /{part}");
            let src = pkg.get_str(part).unwrap();
            assert!(src.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>"), "{part}");
            let tree = roxmltree::Document::parse(&src).unwrap();
            for node in tree.descendants().filter(|n| n.is_element() && n.tag_name().namespace() == Some(NS_W)) {
                match node.tag_name().name() {
                    "pPr" => check_order(node, PPR, &format!("{name}:{part}:pPr")),
                    "rPr" => check_order(node, RPR, &format!("{name}:{part}:rPr")),
                    "sectPr" => check_order(node, SECT, &format!("{name}:{part}:sectPr")),
                    "style" => check_order(node, STYLE, &format!("{name}:{part}:style")),
                    "settings" => check_order(node, SETTINGS, &format!("{name}:{part}:settings")),
                    "compat" => check_order(node, COMPAT, &format!("{name}:{part}:compat")),
                    "font" => check_order(node, FONT, &format!("{name}:{part}:font")),
                    _ => {}
                }
            }
        }
        let app_src = pkg.get_str("docProps/app.xml").unwrap();
        let app = roxmltree::Document::parse(&app_src).unwrap();
        check_order(app.root_element(), APP, &format!("{name}:app.xml"));
        let custom_src = pkg.get_str("docProps/custom.xml").unwrap();
        let custom = roxmltree::Document::parse(&custom_src).unwrap();
        let mut pids = Vec::new();
        for prop in custom.root_element().children().filter(|n| n.is_element()) {
            assert_eq!(prop.attribute("fmtid"), Some("{D5CDD505-2E9C-101B-9397-08002B2CF9AE}"));
            pids.push(prop.attribute("pid").unwrap().parse::<u32>().unwrap());
        }
        if name == "英文报告" {
            assert_eq!(pids, [2, 3, 4, 5, 6]);
        } else {
            assert_eq!(pids, [2, 3, 4, 5]);
        }
    }
}
