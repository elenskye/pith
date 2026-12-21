//! 原生报告模板。包里只写固定内容，生成的字节可以直接比较。

use std::fmt::Write;

use engine_word::{NS_R, NS_W, package::Package};

pub const NATIVE: [(&str, &str, u32); 3] = [
    ("毕业论文", "pith-thesis", 2),
    ("事实调研", "pith-survey", 2),
    ("英文报告", "pith-survey", 1),
];

const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
pub const TEMPLATE_MAIN: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CUSTOM: &str = "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties";
const VT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
const FLUSH: &str = r#"<w:ind w:firstLineChars="0" w:firstLine="0"/>"#;
const DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const A4: &str = r#"<w:pgSz w:w="11906" w:h="16838"/>"#;

struct Layout {
    left: u32,
    cover: bool,
    size: u32,
    line: u32,
    after: u32,
    ink: &'static str,
    indent: u32,
    normal_indent: &'static str,
    align: &'static str,
    title_border: Option<&'static str>,
    title_after: u32,
    title_align: &'static str,
    heading_font: &'static str,
    heading_bold_from: u8,
    heading1: (u32, u32, u32),
    heading3: (u32, u32, u32),
    heading1_color: &'static str,
    heading_page: &'static str,
    heading_align: &'static str,
    caption_font: &'static str,
    caption_size: u32,
    toc_spacing: &'static str,
    toc_size: u32,
    table_size: u32,
    quote_font: &'static str,
    header_color: &'static str,
    header_align: &'static str,
    header_border: Option<&'static str>,
    header_instruction: &'static str,
    cite: &'static str,
    title: &'static str,
    lang: Option<&'static str>,
}

const SURVEY: Layout = Layout {
    left: 1417, cover: false, size: 21, line: 300, after: 120, ink: "1F1F1F",
    indent: 420, normal_indent: r#"<w:ind w:firstLineChars="200" w:firstLine="420"/>"#, align: "both",
    title_border: Some("1F4E79"), title_after: 240, title_align: "left",
    heading_font: "黑体", heading_bold_from: 3, heading1: (32, 360, 160), heading3: (21, 120, 80),
    heading1_color: "1F4E79", heading_page: "", heading_align: "left",
    caption_font: "黑体", caption_size: 18,
    toc_spacing: r#"<w:spacing w:before="240" w:after="120"/>"#, toc_size: 28,
    table_size: 18, quote_font: "楷体", header_color: "595959", header_align: "right",
    header_border: None, header_instruction: " STYLEREF &quot;Title&quot; ",
    cite: "plain", title: "yes", lang: None,
};
const THESIS: Layout = Layout {
    left: 1701, cover: true, size: 24, line: 360, after: 0, ink: "000000",
    indent: 480, normal_indent: r#"<w:ind w:firstLineChars="200" w:firstLine="480"/>"#, align: "both",
    title_border: None, title_after: 0, title_align: "center",
    heading_font: "黑体", heading_bold_from: 7, heading1: (32, 480, 360), heading3: (24, 120, 120),
    heading1_color: "000000", heading_page: "<w:pageBreakBefore/>", heading_align: "center",
    caption_font: "宋体", caption_size: 21,
    toc_spacing: r#"<w:spacing w:before="480" w:after="360"/>"#, toc_size: 32,
    table_size: 21, quote_font: "楷体", header_color: "000000", header_align: "center",
    header_border: Some("000000"), header_instruction: " STYLEREF 1 ",
    cite: "sup", title: "no", lang: None,
};
const ENGLISH: Layout = Layout {
    after: 160, indent: 360, normal_indent: r#"<w:ind w:firstLine="0"/>"#, align: "left",
    heading_font: "宋体", heading_bold_from: 1, caption_font: "宋体", quote_font: "宋体",
    lang: Some("en"), ..SURVEY
};

pub fn native(name: &str) -> Option<Vec<u8>> {
    let (_, _, version) = NATIVE.iter().find(|entry| entry.0 == name)?;
    let layout = match name {
        "毕业论文" => &THESIS,
        "事实调研" => &SURVEY,
        "英文报告" => &ENGLISH,
        _ => unreachable!(),
    };
    let left = layout.left;
    let english = layout.lang == Some("en");
    let grid = if english { r#"<w:docGrid w:type="default"/>"# } else { r#"<w:docGrid w:type="lines" w:linePitch="312"/>"# };
    let margins = format!(
        r#"{A4}<w:pgMar w:top="1417" w:right="1417" w:bottom="1417" w:left="{left}" w:header="850" w:footer="992" w:gutter="0"/>"#
    );
    let front = if layout.cover { cover(&margins) } else { "<w:p/>".into() };
    let mut pkg = Package::new();
    pkg.set("[Content_Types].xml", format!(
        r#"{DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="{TEMPLATE_MAIN}"/><Override PartName="/word/styles.xml" ContentType="{CT}.styles+xml"/><Override PartName="/word/settings.xml" ContentType="{CT}.settings+xml"/><Override PartName="/word/fontTable.xml" ContentType="{CT}.fontTable+xml"/><Override PartName="/word/header1.xml" ContentType="{CT}.header+xml"/><Override PartName="/word/footer1.xml" ContentType="{CT}.footer+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/><Override PartName="/docProps/custom.xml" ContentType="application/vnd.openxmlformats-officedocument.custom-properties+xml"/></Types>"#
    ).into_bytes());
    pkg.set("_rels/.rels", format!(
        r#"{DECL}<Relationships xmlns="{RELS}"><Relationship Id="rId1" Type="{NS_R}/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/><Relationship Id="rId3" Type="{NS_R}/extended-properties" Target="docProps/app.xml"/><Relationship Id="rId4" Type="{NS_R}/custom-properties" Target="docProps/custom.xml"/></Relationships>"#
    ).into_bytes());
    pkg.set("word/_rels/document.xml.rels", format!(
        r#"{DECL}<Relationships xmlns="{RELS}"><Relationship Id="rId1" Type="{NS_R}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{NS_R}/header" Target="header1.xml"/><Relationship Id="rId3" Type="{NS_R}/footer" Target="footer1.xml"/><Relationship Id="rId4" Type="{NS_R}/settings" Target="settings.xml"/><Relationship Id="rId5" Type="{NS_R}/fontTable" Target="fontTable.xml"/></Relationships>"#
    ).into_bytes());
    pkg.set("word/document.xml", format!(
        r#"{DECL}<w:document xmlns:w="{NS_W}" xmlns:r="{NS_R}"><w:body>{front}<w:sectPr><w:headerReference w:type="default" r:id="rId2"/><w:footerReference w:type="default" r:id="rId3"/>{margins}<w:pgNumType w:start="1"/><w:cols w:space="425"/>{grid}</w:sectPr></w:body></w:document>"#
    ).into_bytes());
    let spacing = if english { "doNotCompress" } else { "compressPunctuation" };
    let compat = if english {
        "<w:doNotExpandShiftReturn/>"
    } else {
        "<w:spaceForUL/><w:balanceSingleByteDoubleByteWidth/><w:doNotLeaveBackslashAlone/><w:ulTrailSpace/><w:doNotExpandShiftReturn/><w:adjustLineHeightInTable/><w:useFELayout/>"
    };
    pkg.set("word/settings.xml", format!(
        r#"{DECL}<w:settings xmlns:w="{NS_W}"><w:zoom w:percent="100"/><w:defaultTabStop w:val="420"/><w:characterSpacingControl w:val="{spacing}"/><w:compat>{compat}<w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#
    ).into_bytes());
    let extra_fonts = if english { "" } else {
        r#"<w:font w:name="黑体"><w:altName w:val="SimHei"/><w:panose1 w:val="02010609060101010101"/><w:charset w:val="86"/><w:family w:val="modern"/><w:pitch w:val="fixed"/></w:font><w:font w:name="楷体"><w:altName w:val="KaiTi"/><w:panose1 w:val="02010609060101010101"/><w:charset w:val="86"/><w:family w:val="modern"/><w:pitch w:val="fixed"/></w:font>"#
    };
    pkg.set("word/fontTable.xml", format!(
        r#"{DECL}<w:fonts xmlns:w="{NS_W}"><w:font w:name="Times New Roman"><w:panose1 w:val="02020603050405020304"/><w:charset w:val="00"/><w:family w:val="roman"/><w:pitch w:val="variable"/></w:font><w:font w:name="宋体"><w:altName w:val="SimSun"/><w:panose1 w:val="02010600030101010101"/><w:charset w:val="86"/><w:family w:val="auto"/><w:pitch w:val="variable"/></w:font>{extra_fonts}</w:fonts>"#
    ).into_bytes());
    // 不写时间，同样的代码生成同样的字节。
    pkg.set("docProps/core.xml", format!(
        r#"{DECL}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>{name}</dc:title><dc:creator>Pith</dc:creator></cp:coreProperties>"#
    ).into_bytes());
    pkg.set("docProps/app.xml", format!(
        r#"{DECL}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="{VT}"><Template>Normal.dotm</Template><TotalTime>0</TotalTime><ScaleCrop>false</ScaleCrop><LinksUpToDate>false</LinksUpToDate><SharedDoc>false</SharedDoc><HyperlinksChanged>false</HyperlinksChanged><Application>Pith</Application><DocSecurity>0</DocSecurity></Properties>"#
    ).into_bytes());
    pkg.set("word/styles.xml", styles(layout, 11906 - left - 1417).into_bytes());
    let align = layout.header_align;
    let border = layout.header_border.map(border).unwrap_or_default();
    let instruction = layout.header_instruction;
    pkg.set("word/header1.xml", format!(
        r#"{DECL}<w:hdr xmlns:w="{NS_W}"><w:p><w:pPr><w:pStyle w:val="Header"/>{border}<w:jc w:val="{align}"/></w:pPr>{}</w:p></w:hdr>"#,
        field(instruction, ""),
    ).into_bytes());
    pkg.set("word/footer1.xml", format!(
        r#"{DECL}<w:ftr xmlns:w="{NS_W}"><w:p><w:pPr><w:pStyle w:val="Footer"/></w:pPr>{}</w:p></w:ftr>"#,
        field(" PAGE ", "1"),
    ).into_bytes());

    let mut props = format!(r#"{DECL}<Properties xmlns="{CUSTOM}" xmlns:vt="{VT}">"#);
    for (index, (key, value)) in [
        ("PithTemplate", name), ("PithVersion", &version.to_string()),
        ("PithCite", layout.cite), ("PithTitle", layout.title),
    ].into_iter().chain(layout.lang.map(|lang| ("PithLang", lang))).enumerate() {
        let _ = write!(props,
            r#"<property fmtid="{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}" pid="{}" name="{key}"><vt:lpwstr>{value}</vt:lpwstr></property>"#,
            index + 2,
        );
    }
    props.push_str("</Properties>");
    pkg.set("docProps/custom.xml", props.into_bytes());
    Some(pkg.write().expect("内置模板包应能写出"))
}

fn field(instruction: &str, result: &str) -> String {
    let shown = if result.is_empty() { String::new() } else { format!("<w:r><w:t>{result}</w:t></w:r>") };
    format!(
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve">{instruction}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{shown}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#
    )
}

fn border(color: &str) -> String {
    format!(r#"<w:pBdr><w:bottom w:val="single" w:sz="4" w:space="4" w:color="{color}"/></w:pBdr>"#)
}

fn font(east: &str, size: u32, color: &str, bold: bool) -> String {
    let bold = if bold { "<w:b/><w:bCs/>" } else { "" };
    format!(r#"<w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="{east}" w:cs="Times New Roman"/>{bold}<w:color w:val="{color}"/><w:sz w:val="{size}"/><w:szCs w:val="{size}"/>"#)
}

fn styles(layout: &Layout, width: u32) -> String {
    let Layout { size, line, after, ink, indent, normal_indent, align, title_after, title_align, .. } = *layout;
    let english = layout.lang == Some("en");
    let flush = if english { r#"<w:ind w:firstLine="0"/>"# } else { FLUSH };
    let mut xml = format!(
        r#"{DECL}<w:styles xmlns:w="{NS_W}"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Times New Roman" w:eastAsia="宋体" w:hAnsi="Times New Roman" w:cs="Times New Roman"/><w:kern w:val="2"/><w:sz w:val="{size}"/><w:szCs w:val="{size}"/><w:lang w:val="en-US" w:eastAsia="zh-CN" w:bidi="ar-SA"/></w:rPr></w:rPrDefault><w:pPrDefault/></w:docDefaults><w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/><w:unhideWhenUsed/></w:style><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>"#
    );
    let mut style = |id: &str, name: &str, para: &str, run: &str| {
        let (kind, default, based, next, qformat) = match id {
            "Normal" => ("paragraph", r#" w:default="1""#, "", "", "<w:qFormat/>"),
            "Hyperlink" | "FootnoteReference" => ("character", "", "", "", ""),
            "Title" | "TOCHeading" | "Caption" => {
                ("paragraph", "", r#"<w:basedOn w:val="Normal"/>"#, r#"<w:next w:val="Normal"/>"#, "<w:qFormat/>")
            }
            s if s.starts_with("Heading") => {
                ("paragraph", "", r#"<w:basedOn w:val="Normal"/>"#, r#"<w:next w:val="Normal"/>"#, "<w:qFormat/>")
            }
            "Quote" | "ListParagraph" => ("paragraph", "", r#"<w:basedOn w:val="Normal"/>"#, "", "<w:qFormat/>"),
            _ => ("paragraph", "", r#"<w:basedOn w:val="Normal"/>"#, "", ""),
        };
        let _ = write!(xml, r#"<w:style w:type="{kind}" w:styleId="{id}"{default}><w:name w:val="{name}"/>{based}{next}{qformat}"#);
        if !para.is_empty() {
            let _ = write!(xml, "<w:pPr>{para}</w:pPr>");
        }
        if !run.is_empty() {
            let _ = write!(xml, "<w:rPr>{run}</w:rPr>");
        }
        xml.push_str("</w:style>");
    };

    style("Normal", "Normal",
        &format!(r#"<w:spacing w:after="{after}" w:line="{line}" w:lineRule="auto"/>{normal_indent}<w:jc w:val="{align}"/>"#),
        &font("宋体", size, ink, false));
    let title_border = layout.title_border.map(border).unwrap_or_default();
    style("Title", "Title",
        &format!(r#"{title_border}<w:spacing w:after="{title_after}"/>{flush}<w:jc w:val="{title_align}"/>"#),
        &font(layout.heading_font, 44, ink, english));

    for level in 1..=6 {
        let (size, before, after) = match level {
            1 => layout.heading1,
            2 => (28, 240, 120),
            _ => layout.heading3,
        };
        let page = if level == 1 { layout.heading_page } else { "" };
        let align = if level == 1 { layout.heading_align } else { "left" };
        let color = if level == 1 { layout.heading1_color } else { ink };
        let outline = level - 1;
        style(&format!("Heading{level}"), &format!("heading {level}"),
            &format!(r#"<w:keepNext/><w:keepLines/>{page}<w:spacing w:before="{before}" w:after="{after}"/>{flush}<w:jc w:val="{align}"/><w:outlineLvl w:val="{outline}"/>"#),
            &font(layout.heading_font, size, color, level >= layout.heading_bold_from));
    }

    style("Caption", "caption", &format!(r#"{flush}<w:jc w:val="center"/>"#),
        &font(layout.caption_font, layout.caption_size, ink, false));
    let (toc_page, toc_spacing, toc_size, toc_align) = (layout.heading_page, layout.toc_spacing, layout.toc_size, layout.heading_align);
    style("TOCHeading", "TOC Heading",
        &format!(r#"<w:keepNext/>{toc_page}{toc_spacing}{flush}<w:jc w:val="{toc_align}"/><w:outlineLvl w:val="9"/>"#),
        &font(layout.heading_font, toc_size, ink, english));
    for level in 1..=3 {
        let chars = (level - 1) * 200;
        let left_twips = (level - 1) * indent;
        let toc_indent = if english {
            format!(r#"<w:ind w:left="{left_twips}" w:firstLine="0"/>"#)
        } else {
            format!(r#"<w:ind w:left="{left_twips}" w:leftChars="{chars}" w:firstLineChars="0" w:firstLine="0"/>"#)
        };
        style(&format!("TOC{level}"), &format!("toc {level}"),
            &format!(r#"<w:tabs><w:tab w:val="right" w:leader="dot" w:pos="{width}"/></w:tabs>{toc_indent}<w:jc w:val="left"/>"#),
            &font("宋体", size, ink, false));
    }
    let single = format!(r#"<w:spacing w:after="0" w:line="240" w:lineRule="auto"/>{flush}"#);
    style("FootnoteText", "footnote text", &single, &font("宋体", 18, ink, false));
    style("FootnoteReference", "footnote reference", "", r#"<w:vertAlign w:val="superscript"/>"#);
    // 引擎表格里的字用「表格文字」（按名字对上）；不带正文的首行缩进
    style("TableText", "表格文字",
        &format!(r#"<w:spacing w:before="20" w:after="20" w:line="240" w:lineRule="auto"/>{flush}<w:jc w:val="left"/>"#),
        &font("宋体", layout.table_size, ink, false));
    style("ListParagraph", "List Paragraph", flush, "");
    let quote_indent = if english {
        format!(r#"<w:ind w:left="{indent}" w:right="{indent}" w:firstLine="0"/>"#)
    } else {
        format!(r#"<w:ind w:left="{indent}" w:leftChars="200" w:right="{indent}" w:rightChars="200" w:firstLineChars="0" w:firstLine="0"/>"#)
    };
    style("Quote", "Quote", &quote_indent, &font(layout.quote_font, size, ink, false));
    style("Hyperlink", "Hyperlink", "", r#"<w:u w:val="single"/>"#);
    let gray = layout.header_color;
    for (id, name, align) in [("Header", "header", layout.header_align), ("Footer", "footer", "center")] {
        style(id, name, &format!(r#"{single}<w:jc w:val="{align}"/>"#), &font("宋体", 18, gray, false));
    }
    xml.push_str("</w:styles>");
    xml
}

fn cover(margins: &str) -> String {
    let mut body = String::new();
    let mut para = |text: &str, font_name, size, align, extra: &str, indent: &str| {
        let run = font(font_name, size, "000000", false);
        let _ = write!(body,
            r#"<w:p><w:pPr>{extra}{indent}<w:jc w:val="{align}"/></w:pPr><w:r><w:rPr>{run}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#,
        );
    };
    for _ in 0..3 {
        para("", "宋体", 24, "center", "", FLUSH);
    }
    for text in ["{{学校}}", "{{学位}}学位论文"] {
        para(text, "黑体", 52, "center", "", FLUSH);
    }
    for _ in 0..2 {
        para("", "宋体", 24, "center", "", FLUSH);
    }
    para("{{题目}}", "黑体", 44, "center", "", FLUSH);
    para("{{英文题目}}", "Times New Roman", 32, "center", "", FLUSH);
    for _ in 0..3 {
        para("", "宋体", 24, "center", "", FLUSH);
    }
    for label in ["作者", "学号", "学院", "专业", "导师", "日期"] {
        para(&format!("{label}：{{{{{label}}}}}"), "宋体", 32, "left", "",
            r#"<w:ind w:left="2700" w:firstLineChars="0" w:firstLine="0"/>"#);
    }
    para("原创性声明", "黑体", 32, "center",
        r#"<w:pageBreakBefore/><w:spacing w:after="360"/>"#, FLUSH);
    para("本人郑重声明，所呈交的学位论文是本人在导师指导下独立进行研究工作所取得的成果。除文中已经注明引用的内容外，本论文不包含任何他人已经发表或撰写的研究成果。对本文研究作出贡献的个人和集体，均已在文中明确说明。本人对本声明承担相应的法律责任。",
        "宋体", 24, "both", "", "");
    for _ in 0..2 {
        para("", "宋体", 24, "center", "", FLUSH);
    }
    para("作者签名：　　　　　　日期：　　　年　　月　　日", "宋体", 24, "right", "", FLUSH);
    let _ = write!(body, r#"<w:p><w:pPr>{FLUSH}<w:sectPr><w:type w:val="nextPage"/>{margins}<w:cols w:space="425"/><w:docGrid w:type="lines" w:linePitch="312"/></w:sectPr></w:pPr></w:p>"#);
    body
}

#[cfg(test)]
mod byte_tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn native_template_bytes() {
        for (name, expected) in [
            ("毕业论文", "68fa205d672dcb3d62fa7e75655b2fe8995f9743845adbc306673d1d1a1643d7"),
            ("事实调研", "ff7a0553d1f6331393d6b51702059648038641fabaee7f7033ba3d2307e753f9"),
        ] {
            let actual = Sha256::digest(native(name).unwrap()).iter().map(|b| format!("{b:02x}")).collect::<String>();
            assert_eq!(actual, expected, "{name}");
        }
    }
}
