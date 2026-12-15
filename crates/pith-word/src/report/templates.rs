//! 两套原生报告模板。包里只写固定内容，生成的字节可以直接比较。

use std::fmt::Write;

use engine_word::{NS_R, NS_W, package::Package};

pub const NATIVE: [(&str, &str, u32); 2] = [
    ("毕业论文", "pith-thesis", 1),
    ("事实调研", "pith-survey", 1),
];

const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
pub const TEMPLATE_MAIN: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CUSTOM: &str = "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties";
const VT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
const FLUSH: &str = r#"<w:ind w:firstLineChars="0" w:firstLine="0"/>"#;
const DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const A4: &str = r#"<w:pgSz w:w="11906" w:h="16838"/>"#;

pub fn native(name: &str) -> Option<Vec<u8>> {
    let (_, folder, version) = NATIVE.iter().find(|entry| entry.0 == name)?;
    let thesis = *folder == "pith-thesis";
    let left = if thesis { 1701 } else { 1417 };
    let margins = format!(
        r#"{A4}<w:pgMar w:top="1417" w:right="1417" w:bottom="1417" w:left="{left}" w:header="850" w:footer="992" w:gutter="0"/>"#
    );
    let front = if thesis { cover(&margins) } else { "<w:p/>".into() };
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
        r#"{DECL}<w:document xmlns:w="{NS_W}" xmlns:r="{NS_R}"><w:body>{front}<w:sectPr><w:headerReference w:type="default" r:id="rId2"/><w:footerReference w:type="default" r:id="rId3"/>{margins}<w:pgNumType w:start="1"/><w:cols w:space="425"/><w:docGrid w:type="lines" w:linePitch="312"/></w:sectPr></w:body></w:document>"#
    ).into_bytes());
    pkg.set("word/settings.xml", format!(
        r#"{DECL}<w:settings xmlns:w="{NS_W}"><w:zoom w:percent="100"/><w:defaultTabStop w:val="420"/><w:characterSpacingControl w:val="compressPunctuation"/><w:compat><w:spaceForUL/><w:balanceSingleByteDoubleByteWidth/><w:doNotLeaveBackslashAlone/><w:ulTrailSpace/><w:doNotExpandShiftReturn/><w:adjustLineHeightInTable/><w:useFELayout/><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#
    ).into_bytes());
    pkg.set("word/fontTable.xml", format!(
        r#"{DECL}<w:fonts xmlns:w="{NS_W}"><w:font w:name="Times New Roman"><w:panose1 w:val="02020603050405020304"/><w:charset w:val="00"/><w:family w:val="roman"/><w:pitch w:val="variable"/></w:font><w:font w:name="宋体"><w:altName w:val="SimSun"/><w:panose1 w:val="02010600030101010101"/><w:charset w:val="86"/><w:family w:val="auto"/><w:pitch w:val="variable"/></w:font><w:font w:name="黑体"><w:altName w:val="SimHei"/><w:panose1 w:val="02010609060101010101"/><w:charset w:val="86"/><w:family w:val="modern"/><w:pitch w:val="fixed"/></w:font><w:font w:name="楷体"><w:altName w:val="KaiTi"/><w:panose1 w:val="02010609060101010101"/><w:charset w:val="86"/><w:family w:val="modern"/><w:pitch w:val="fixed"/></w:font></w:fonts>"#
    ).into_bytes());
    // 不写时间，同样的代码生成同样的字节。
    pkg.set("docProps/core.xml", format!(
        r#"{DECL}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>{name}</dc:title><dc:creator>Pith</dc:creator></cp:coreProperties>"#
    ).into_bytes());
    pkg.set("docProps/app.xml", format!(
        r#"{DECL}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="{VT}"><Template>Normal.dotm</Template><TotalTime>0</TotalTime><ScaleCrop>false</ScaleCrop><LinksUpToDate>false</LinksUpToDate><SharedDoc>false</SharedDoc><HyperlinksChanged>false</HyperlinksChanged><Application>Pith</Application><DocSecurity>0</DocSecurity></Properties>"#
    ).into_bytes());
    pkg.set("word/styles.xml", styles(thesis, 11906 - left - 1417).into_bytes());
    let (align, border, instruction) = if thesis {
        ("center", border("000000"), " STYLEREF 1 ")
    } else {
        ("right", String::new(), " STYLEREF &quot;Title&quot; ")
    };
    pkg.set("word/header1.xml", format!(
        r#"{DECL}<w:hdr xmlns:w="{NS_W}"><w:p><w:pPr><w:pStyle w:val="Header"/>{border}<w:jc w:val="{align}"/></w:pPr>{}</w:p></w:hdr>"#,
        field(instruction, ""),
    ).into_bytes());
    pkg.set("word/footer1.xml", format!(
        r#"{DECL}<w:ftr xmlns:w="{NS_W}"><w:p><w:pPr><w:pStyle w:val="Footer"/></w:pPr>{}</w:p></w:ftr>"#,
        field(" PAGE ", "1"),
    ).into_bytes());
    let (cite, title) = if thesis { ("sup", "no") } else { ("plain", "yes") };
    let mut props = format!(r#"{DECL}<Properties xmlns="{CUSTOM}" xmlns:vt="{VT}">"#);
    for (index, (key, value)) in [
        ("PithTemplate", name), ("PithVersion", &version.to_string()),
        ("PithCite", cite), ("PithTitle", title),
    ].into_iter().enumerate() {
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
        r#"<w:r><w:fldChar w:fldCharType="begin" w:dirty="true"/></w:r><w:r><w:instrText xml:space="preserve">{instruction}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{shown}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#
    )
}

fn border(color: &str) -> String {
    format!(r#"<w:pBdr><w:bottom w:val="single" w:sz="4" w:space="4" w:color="{color}"/></w:pBdr>"#)
}

fn font(east: &str, size: u32, color: &str, bold: bool) -> String {
    let bold = if bold { "<w:b/><w:bCs/>" } else { "" };
    format!(r#"<w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="{east}" w:cs="Times New Roman"/>{bold}<w:color w:val="{color}"/><w:sz w:val="{size}"/><w:szCs w:val="{size}"/>"#)
}

fn styles(thesis: bool, width: u32) -> String {
    let (size, line, after, ink, two_chars) = if thesis {
        (24, 360, 0, "000000", 480)
    } else {
        (21, 300, 120, "1F1F1F", 420)
    };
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
        &format!(r#"<w:spacing w:after="{after}" w:line="{line}" w:lineRule="auto"/><w:ind w:firstLineChars="200" w:firstLine="{two_chars}"/><w:jc w:val="both"/>"#),
        &font("宋体", size, ink, false));
    let (title_border, title_after, title_align) = if thesis {
        (String::new(), 0, "center")
    } else {
        (border("1F4E79"), 240, "left")
    };
    style("Title", "Title",
        &format!(r#"{title_border}<w:spacing w:after="{title_after}"/>{FLUSH}<w:jc w:val="{title_align}"/>"#),
        &font("黑体", 44, ink, false));

    for level in 1..=6 {
        let (size, before, after) = match (thesis, level) {
            (true, 1) => (32, 480, 360),
            (false, 1) => (32, 360, 160),
            (_, 2) => (28, 240, 120),
            (true, _) => (24, 120, 120),
            (false, _) => (21, 120, 80),
        };
        let page = if thesis && level == 1 { "<w:pageBreakBefore/>" } else { "" };
        let align = if thesis && level == 1 { "center" } else { "left" };
        let color = if !thesis && level == 1 { "1F4E79" } else { ink };
        let outline = level - 1;
        style(&format!("Heading{level}"), &format!("heading {level}"),
            &format!(r#"<w:keepNext/><w:keepLines/>{page}<w:spacing w:before="{before}" w:after="{after}"/>{FLUSH}<w:jc w:val="{align}"/><w:outlineLvl w:val="{outline}"/>"#),
            &font("黑体", size, color, !thesis && level >= 3));
    }

    style("Caption", "caption", &format!(r#"{FLUSH}<w:jc w:val="center"/>"#),
        &if thesis { font("宋体", 21, ink, false) } else { font("黑体", 18, ink, false) });
    let (toc_page, toc_spacing, toc_size, toc_align) = if thesis {
        ("<w:pageBreakBefore/>", r#"<w:spacing w:before="480" w:after="360"/>"#, 32, "center")
    } else {
        ("", r#"<w:spacing w:before="240" w:after="120"/>"#, 28, "left")
    };
    style("TOCHeading", "TOC Heading",
        &format!(r#"<w:keepNext/>{toc_page}{toc_spacing}{FLUSH}<w:jc w:val="{toc_align}"/><w:outlineLvl w:val="9"/>"#),
        &font("黑体", toc_size, ink, false));
    for level in 1..=3 {
        let chars = (level - 1) * 200;
        let left_twips = (level - 1) * two_chars;
        style(&format!("TOC{level}"), &format!("toc {level}"),
            &format!(r#"<w:tabs><w:tab w:val="right" w:leader="dot" w:pos="{width}"/></w:tabs><w:ind w:left="{left_twips}" w:leftChars="{chars}" w:firstLineChars="0" w:firstLine="0"/><w:jc w:val="left"/>"#),
            &font("宋体", size, ink, false));
    }
    let single = format!(r#"<w:spacing w:after="0" w:line="240" w:lineRule="auto"/>{FLUSH}"#);
    style("FootnoteText", "footnote text", &single, &font("宋体", 18, ink, false));
    style("FootnoteReference", "footnote reference", "", r#"<w:vertAlign w:val="superscript"/>"#);
    // 引擎表格里的字用「表格文字」（按名字对上）；不带正文的首行缩进
    style("TableText", "表格文字",
        &format!(r#"<w:spacing w:before="20" w:after="20" w:line="240" w:lineRule="auto"/>{FLUSH}<w:jc w:val="left"/>"#),
        &font("宋体", if thesis { 21 } else { 18 }, ink, false));
    style("ListParagraph", "List Paragraph", FLUSH, "");
    style("Quote", "Quote",
        &format!(r#"<w:ind w:left="{two_chars}" w:leftChars="200" w:right="{two_chars}" w:rightChars="200" w:firstLineChars="0" w:firstLine="0"/>"#),
        &font("楷体", size, ink, false));
    style("Hyperlink", "Hyperlink", "", r#"<w:u w:val="single"/>"#);
    let gray = if thesis { ink } else { "595959" };
    for (id, name, align) in [("Header", "header", if thesis { "center" } else { "right" }), ("Footer", "footer", "center")] {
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
