use engine_word::{Document, images, package::Package};

use super::*;
use crate::db::tests::{TempDir, temp_dir};

const NAME: &str = "抽样报告";
const TEMPLATE: &str = "测试模板";

fn write_template(studio: &Studio, skill: &str, title: &str) -> PathBuf {
    let bytes = create::docx(&Doc::default(), &create::Options::default()).unwrap().bytes;
    let mut pkg = Package::read(&bytes).unwrap();
    pkg.set("docProps/custom.xml", format!(
        r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><property fmtid="{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}" pid="2" name="PithCite"><vt:lpwstr>sup</vt:lpwstr></property><property fmtid="{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}" pid="3" name="PithTitle"><vt:lpwstr>{title}</vt:lpwstr></property></Properties>"#,
    ).into_bytes());
    let rels = pkg.get_str("_rels/.rels").unwrap().replace("</Relationships>",
        r#"<Relationship Id="rIdCustom" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties" Target="docProps/custom.xml"/></Relationships>"#);
    pkg.set("_rels/.rels", rels.into_bytes());
    let ct = pkg.get_str("[Content_Types].xml").unwrap()
        .replace("application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml")
        .replace("</Types>",
            r#"<Override PartName="/docProps/custom.xml" ContentType="application/vnd.openxmlformats-officedocument.custom-properties+xml"/></Types>"#);
    pkg.set("[Content_Types].xml", ct.into_bytes());
    let dir = studio.skills().join(skill);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{TEMPLATE}.dotx"));
    fs::write(&path, pkg.write().unwrap()).unwrap();
    path
}

pub(crate) fn example_report(studio: &Studio) -> PathBuf {
    let dir = studio.root.join("Reports").join(NAME);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("01.md"), "# 抽样\n\n试访记录。").unwrap();
    write_template(studio, "test-skill", "yes");
    dir
}

fn fixture(name: &str) -> (TempDir, Studio, PathBuf) {
    let tmp = temp_dir(name);
    let studio = Studio::new(tmp.join("Studio"));
    let dir = example_report(&studio);
    (tmp, studio, dir)
}

fn problems(studio: &Studio, template: &str) -> Vec<Problem> {
    match typeset(studio, NAME, template, &Cancel::new()).unwrap_err() {
        Rejected::Problems(problems) => problems,
        other => panic!("{other:?}"),
    }
}

fn no_output(dir: &Path) {
    assert!(dir.read_dir().unwrap().all(|f| {
        let f = f.unwrap();
        !f.file_name().to_string_lossy().starts_with('.')
            && f.path().extension().is_none_or(|ext| !ext.eq_ignore_ascii_case("docx"))
    }));
}

#[test]
fn reports_reject_bad_drafts_and_collect_problems() {
    let (_tmp, studio, dir) = fixture("reports-reject");
    let chapter = dir.join("01.md");
    let cite = "找不到 [@nope]。";
    let pics = "![无文件](images/none.png)\n\n![上层](../x.png)\n\n![远程](http://example.com/i.png)";
    let headings = "# 开头\n\n### 跳级";
    for (text, kinds) in [(cite, vec!["cite"]), (pics, vec!["image"; 3]), (headings, vec!["heading"])] {
        fs::write(&chapter, text).unwrap();
        let issues = problems(&studio, TEMPLATE);
        assert_eq!(issues.iter().map(|p| p.kind).collect::<Vec<_>>(), kinds, "{issues:?}");
        no_output(&dir);
    }
    fs::write(&chapter, format!("{headings}\n\n{cite}\n\n{pics}")).unwrap();
    fs::write(dir.join("参考文献.md"), "[@ok] 文献甲\n\n- [@ok] 文献乙\n- [@other] 文献丙\n").unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!(issues.iter().map(|p| (p.file.as_str(), p.line, p.kind)).collect::<Vec<_>>(), [
        ("01.md", 3, "heading"), ("01.md", 5, "cite"), ("01.md", 7, "image"), ("01.md", 9, "image"),
        ("01.md", 11, "image"), ("参考文献.md", 3, "cite"),
    ]);
    assert!(issues[0].message.contains("「跳级」从 1 级跳到 3 级"));
    assert!(issues[1].message.contains("nope"));
    no_output(&dir);
}

#[test]
fn reports_allocate_versions_and_find_latest() {
    let (_tmp, studio, dir) = fixture("reports-versions");
    let run = || typeset(&studio, "Reports/抽样报告", TEMPLATE, &Cancel::new()).unwrap();
    assert!(latest(&studio, NAME).is_none());
    for v in 1..=3 {
        let out = run();
        assert_eq!(out.version, v);
        assert_eq!(out.path, format!("Reports/{NAME}/{NAME}-v{v}.docx"));
    }
    let v7 = dir.join(format!("{NAME}-v7.DOCX"));
    fs::write(&v7, b"existing").unwrap();
    assert_eq!(latest(&studio, NAME), Some(v7.clone()));
    assert_eq!(run().version, 8);
    assert_eq!(latest(&studio, NAME), Some(dir.join(format!("{NAME}-v8.docx"))));
    assert_eq!(fs::read(v7).unwrap(), b"existing");
    assert!(dir.read_dir().unwrap().all(|entry| !entry.unwrap().file_name().to_string_lossy().starts_with('.')));
}

#[test]
fn reports_read_back_order_citations_and_picture() {
    let (_tmp, studio, dir) = fixture("reports-readback");
    let outline = "---\n题目: 有序的报告\nyear: 2026\nreviewed: true\n---\n- [前章](02%20前.md)\n- 目录\n- [后章](01.md)\n- [著录](参考文献.md)\n- [附章](03.md)\n";
    fs::write(dir.join("大纲.md"), outline).unwrap();
    fs::write(dir.join("02 前.md"), "# 先写前章\n\n先引 **[@b; @a]**，再定位 [@a, 12]。\n\n行内 `[@x]`。\n\n```txt\n[@x]\n```\n").unwrap();
    fs::write(dir.join("01.md"), "# 后写一章\n\n再引 [@c]，合引 [@c; @a; @b]。\n\n![图一 取样示意](images/wide.jpg)\n").unwrap();
    fs::write(dir.join("03.md"), "# 附章\n\n尾段。\n").unwrap();
    fs::write(dir.join("参考文献.md"), "- [@a] *著录甲*\n- [@z] 著录丁\n- [@c] 著录丙\n\n[@b] 著录乙\n").unwrap();
    fs::create_dir(dir.join("images")).unwrap();
    // SOI、SOF0（1200×600）、EOI，足够读出宽高。
    let jpeg = [0xff, 0xd8, 0xff, 0xc0, 0, 11, 8, 2, 88, 4, 176, 1, 1, 0x11, 0, 0xff, 0xd9];
    fs::write(dir.join("images/wide.jpg"), jpeg).unwrap();

    let mut issues = Vec::new();
    let model = layout::manuscript(&dir.canonicalize().unwrap(), NAME, &BTreeMap::new(), &mut BTreeMap::new(), &mut issues);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(model.fields["year"], "2026");
    assert_eq!(model.fields["reviewed"], "true");
    let out = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert_eq!((out.pictures, out.citations), (1, 4));
    assert_eq!(out.notices, ["参考文献「z」未被引用。"]);
    assert_eq!(fs::read_to_string(dir.join("大纲.md")).unwrap(), outline);
    let bytes = fs::read(studio.root.join(out.path)).unwrap();
    let doc = Document::open(&bytes).unwrap();
    let outline = doc.outline().unwrap();
    let lines: Vec<_> = outline.paragraphs.iter().map(|p| p.text.as_str()).collect();
    let position = |text| lines.iter().position(|&line| line == text).unwrap_or_else(|| panic!("{text:?} 未在 {lines:?}"));
    assert_eq!(lines[0], "有序的报告");
    let toc = position("目录");
    assert!(position("先写前章") < toc);
    let later = lines.iter().rposition(|&line| line == "后写一章").unwrap();
    let refs = lines.iter().rposition(|&line| line == "参考文献").unwrap();
    let appendix = lines.iter().rposition(|&line| line == "附章").unwrap();
    assert!(toc < later && later < refs && refs < appendix);
    assert_eq!(&lines[refs + 1..refs + 5], ["[1] 著录乙", "[2] 著录甲", "[3] 著录丙", "[4] 著录丁"]);
    position("先引 [1,2]，再定位 [2]12。");
    position("再引 [3]，合引 [1-3]。");
    position("行内 [@x]。");
    position("[@x]");
    position("图一 取样示意");
    let xml = doc.package().get_str(doc.main_part()).unwrap();
    let xml = roxmltree::Document::parse(&xml).unwrap();
    let run_with = |text, style| xml.descendants().any(|run| {
        run.has_tag_name("r") && run.children().any(|t| t.has_tag_name("t") && t.text() == Some(text))
            && run.descendants().any(|prop| prop.has_tag_name(style))
    });
    assert!(run_with("[1-3]", "vertAlign"));
    assert!(run_with("[2]12", "vertAlign"));
    assert!(run_with("著录甲", "i"));
    assert!(xml.descendants().any(|n| n.has_tag_name("instrText") && n.text().is_some_and(|s| s.contains(" TOC "))));
    let pics = images::list(&doc).unwrap().images;
    assert_eq!(pics.len(), 1);
    assert_eq!(pics[0].pixels, Some([1200, 600]));
    let width = xml.descendants().find(|n| n.has_tag_name("extent")).unwrap().attribute("cx").unwrap().parse::<u64>().unwrap();
    assert_eq!(width, 425 * 12_700);
}

#[test]
fn reports_follow_natural_order_and_template_title_setting() {
    let (_tmp, studio, dir) = fixture("reports-natural");
    write_template(&studio, "test-skill", "no");
    fs::rename(dir.join("01.md"), dir.join("2.md")).unwrap();
    // PNG 1×1，含 IHDR、IDAT 和 IEND。
    let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x00\x00\x00\x00\x3a\x7e\x9b\x55\x00\x00\x00\x0aIDAT\x78\x9c\x63\x60\x00\x00\x00\x02\x00\x01\x48\xaf\xa4\x71\x00\x00\x00\x00IEND\xae\x42\x60\x82";
    fs::create_dir(dir.join("images")).unwrap();
    fs::write(dir.join("images/a.png"), png).unwrap();
    fs::write(dir.join("10.md"), "# 最后一章\n\n![](images/a.png)").unwrap();
    let out = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let doc = Document::open(&fs::read(studio.root.join(out.path)).unwrap()).unwrap();
    let outline = doc.outline().unwrap();
    assert_eq!(outline.paragraphs[0].text, "抽样");
    assert_eq!(outline.paragraphs[2].text, "最后一章");
    assert_eq!(out.pictures, 1);
    assert_eq!(images::list(&doc).unwrap().images[0].pixels, Some([1, 1]));
    assert!(!doc.text().unwrap().contains("参考文献"));
}

#[test]
fn reports_validate_templates_folders_and_links() {
    let (tmp, studio, dir) = fixture("reports-paths");
    assert_eq!(problems(&studio, "没装")[0].kind, "template");
    let duplicate = write_template(&studio, "another", "no");
    assert!(problems(&studio, TEMPLATE)[0].message.contains("多个"));
    fs::remove_file(duplicate).unwrap();
    assert!(matches!(typeset(&studio, "../x", TEMPLATE, &Cancel::new()), Err(Rejected::Invalid)));
    assert!(matches!(typeset(&studio, ".hidden", TEMPLATE, &Cancel::new()), Err(Rejected::Invalid)));
    let outside = tmp.join("outside");
    fs::create_dir(&outside).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, studio.root.join("Reports/外部")).unwrap();
        assert!(matches!(typeset(&studio, "Reports/外部", TEMPLATE, &Cancel::new()), Err(Rejected::Invalid)));
        assert!(latest(&studio, "外部").is_none());
        fs::write(outside.join("别处.md"), "# 别处").unwrap();
        std::os::unix::fs::symlink(outside.join("别处.md"), dir.join("别处.md")).unwrap();
        fs::write(dir.join("大纲.md"), "---\ntitle: x\n---\n- [缺稿](not.md)\n- [别处](别处.md)\n").unwrap();
        let issues = problems(&studio, TEMPLATE);
        assert_eq!(issues.iter().map(|p| (p.file.as_str(), p.line, p.kind)).collect::<Vec<_>>(),
            [("", 0, "layout"), ("大纲.md", 4, "layout"), ("大纲.md", 5, "layout")]);
        assert!(issues[2].message.contains("文件夹外"));
    }
    fs::write(studio.skills().join("test-skill/测试模板.dotx"), "坏模板").unwrap();
    assert!(problems(&studio, TEMPLATE).iter().any(|p| p.kind == "template"));
    no_output(&dir);
}

#[test]
fn reports_reject_inline_corrupt_and_external_images() {
    let (tmp, studio, dir) = fixture("reports-invalid-images");
    fs::create_dir(dir.join("images")).unwrap();
    fs::write(dir.join("images/short.gif"), b"GIF89a").unwrap();
    fs::write(dir.join("images/fake.jpg"), b"not a JPEG").unwrap();
    fs::write(dir.join("images/ok.gif"), b"GIF89a\x01\x00\x01\x00").unwrap();
    let mut chapter = String::from("混排 ![图](images/ok.gif)\n\n![](images/short.gif)\n\n![](images/fake.jpg)");
    let mut messages = vec!["图片要单独成段。", "读不出图片像素。", "图片须为 PNG、JPEG 或 GIF。"];
    #[cfg(unix)]
    {
        let external = tmp.join("external.gif");
        fs::write(&external, b"GIF89a\x01\x00\x01\x00").unwrap();
        std::os::unix::fs::symlink(external, dir.join("images/linked.gif")).unwrap();
        chapter.push_str("\n\n![](images/linked.gif)");
        messages.push("路径指到了报告文件夹外。");
    }
    fs::write(dir.join("01.md"), chapter).unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert!(issues.iter().all(|p| p.kind == "image"));
    assert_eq!(issues.iter().map(|p| p.message.as_str()).collect::<Vec<_>>(), messages);
    no_output(&dir);
}
