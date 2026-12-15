use std::collections::BTreeMap;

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
    assert!(dir.join(".pith/record.json").is_file());
    assert!(dir.read_dir().unwrap().all(|entry| {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        !name.starts_with('.') || name == ".pith"
    }));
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
    // 中文后面的空格吞掉（加粗里的引用前面那格在加粗外，留着）
    position("先引 [1,2]，再定位[2]12。");
    position("再引[3]，合引[1-3]。");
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

#[test]
fn reports_restore_native_templates_and_leave_other_files() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let (tmp, studio, _) = fixture("reports-seed");
    templates::ensure_native(&studio).unwrap();
    let skills = studio.skills();
    for (name, folder, _) in templates::NATIVE {
        let path = skills.join(folder).join(format!("{name}.dotx"));
        assert_eq!(fs::read(&path).unwrap(), pith_word::report::templates::native(name).unwrap());
        for file in [path, skills.join(folder).join("SKILL.md")] {
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o444);
        }
    }
    let dir = skills.join("pith-thesis");
    let thesis = dir.join("毕业论文.dotx");
    let skill = dir.join("SKILL.md");
    let expected_skill = fs::read(&skill).unwrap();
    let other = dir.join("毕业论文-旧版.dotx");
    fs::write(&other, "派生模板的字节").unwrap();
    fs::set_permissions(&thesis, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(&thesis, "改坏了").unwrap();
    fs::remove_file(&skill).unwrap();
    templates::ensure_native(&studio).unwrap();
    assert_eq!(fs::read(&thesis).unwrap(), pith_word::report::templates::native("毕业论文").unwrap());
    assert_eq!(fs::read(&skill).unwrap(), expected_skill);
    for file in [&thesis, &skill] {
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o444);
    }
    assert_eq!(fs::read_to_string(&other).unwrap(), "派生模板的字节");
    assert!(templates::list(&studio).iter().any(|info| info.name == "毕业论文-旧版" && info.broken));

    fs::remove_file(&skill).unwrap();
    let outside = tmp.join("SKILL.md");
    fs::write(&outside, "外部文件").unwrap();
    symlink(&outside, &skill).unwrap();
    assert!(templates::ensure_native(&studio).is_err());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "外部文件");
    assert!(skill.symlink_metadata().unwrap().is_symlink());
}

#[test]
fn reports_derive_records_base_and_warns_after_upgrade() {
    use std::os::unix::fs::symlink;

    let (_tmp, studio, _) = fixture("reports-derive");
    fs::create_dir(studio.projects()).unwrap();
    let source = Path::new("Projects/样式.docx");
    let bytes = create::docx(&Doc::default(), &create::Options::default()).unwrap().bytes;
    fs::write(studio.root.join(source), &bytes).unwrap();
    assert!(templates::derive(&studio, "毕业论文", "自定义", source).is_err());
    assert!(templates::derive(&studio, "未知", "未知-学校", source).is_err());
    assert!(templates::derive(&studio, "毕业论文", "毕业论文-学校", &studio.root.join(source)).is_err());
    let link = Path::new("Projects/链接.docx");
    symlink(studio.root.join(source), studio.root.join(link)).unwrap();
    assert!(templates::derive(&studio, "毕业论文", "毕业论文-学校", link).is_err());

    let another = studio.skills().join("test-skill/毕业论文-校名.dotx");
    fs::write(&another, "已有同名").unwrap();
    assert!(templates::derive(&studio, "毕业论文", "毕业论文-校名", source).unwrap_err().contains("已经有"));
    assert_eq!(fs::read_to_string(&another).unwrap(), "已有同名");
    let name = "毕业论文-示例";
    let derived = templates::derive(&studio, "毕业论文", name, source).unwrap();
    let path = studio.skills().join(&derived.folder).join(format!("{name}.dotx"));
    let converted = fs::read(path).unwrap();
    assert_eq!(fs::read(studio.root.join(source)).unwrap(), bytes);
    assert!(templates::derive(&studio, "毕业论文", name, source).is_err());
    let props = templates::template_props(&converted);
    assert_eq!(&props["PithCite"], "sup");
    assert_eq!(&props["PithTitle"], "no");
    assert!(!props.contains_key("PithTemplate") && !props.contains_key("PithVersion"));
    let pkg = Package::read(&converted).unwrap();
    assert!(pkg.get_str("[Content_Types].xml").unwrap().contains(pith_word::report::templates::TEMPLATE_MAIN));
    let list = templates::list(&studio);
    let info = list.iter().find(|info| info.name == name).unwrap();
    assert_eq!(info.base.as_deref(), Some("毕业论文"));
    let base = templates::NATIVE[0].2;
    assert_eq!(info.base_version, Some(base));
    assert!(!info.native && !info.outdated && !info.broken);
    let mut natives = templates::NATIVE;
    natives[0].2 = base + 1;
    let list = templates::list_with_versions(&studio, &natives);
    assert!(list.iter().any(|info| info.name == name && info.outdated));
    let out = typeset_with_versions(&studio, NAME, name, &Cancel::new(), &natives).unwrap();
    assert_eq!(out.notices, [format!("毕业论文-示例 派生自 毕业论文 第 {base} 版，原生已到第 {} 版", base + 1)]);
}

fn sample_drafts(studio: &Studio, student_id: Option<&str>) {
    let thesis = studio.root.join("Reports/毕业论文样本");
    fs::create_dir_all(thesis.join("images")).unwrap();
    let student = student_id.map_or(String::new(), |id| format!("学号: '{id}'\n"));
    fs::write(thesis.join("大纲.md"), format!("---\n题目: 社区阅读空间的使用研究\n英文题目: Use of Community Reading Spaces\n学校: 示例大学\n学位: 硕士\n作者: 林青\n{student}学院: 人文学院\n专业: 图书情报\n导师: 周宁\n日期: 2026年12月\n---\n- [摘要](摘要.md)\n- [Abstract](Abstract.md)\n- 目录\n- [第1章 绪论](01.md)\n- [第2章 观察结果](02.md)\n- [参考文献](参考文献.md)\n- [致谢](致谢.md)\n")).unwrap();
    fs::write(thesis.join("摘要.md"), "# 摘要\n\n本文用虚构的社区阅读空间说明如何设计一项现场观察。结果以时段为单位呈现，供复核记录时使用。\n\n**关键词**：社区阅读空间；现场观察；时段").unwrap();
    fs::write(thesis.join("Abstract.md"), "# Abstract\n\nThis sample uses a fictional community reading space to demonstrate how to design and report a structured observation study.\n\n**Keywords**: reading space, observation, time slots").unwrap();
    fs::write(thesis.join("01.md"), "# 第1章 绪论\n\n本文关注同一阅览空间在不同时段的使用差异。观察方案参考了调查方法的分层设计 [@liu]。\n\n## 1.1 记录方法\n\n每隔三十分钟记录一次座席使用情况，另记可能影响客流的活动 [@yuan, 24]。\n\n![图 1-1 分区示意（模拟）](images/zones.png)\n\n### 1.1.1 样本范围\n\n观察覆盖工作日和周末。不同日期采用同一张登记表。").unwrap();
    fs::write(thesis.join("images/zones.png"), engine_word::samples::png_image(512, 192, Some(3779))).unwrap();
    fs::write(thesis.join("02.md"), "# 第2章 观察结果\n\n模拟记录中，晚间的阅读区座席使用率高于上午。延长开放时段之前，应补做同一时段的重复观察 [@liu; @sun]。\n\n## 2.1 局限\n\n模拟记录用于演示文档排版，不能据此估计真实客流。").unwrap();
    fs::write(thesis.join("致谢.md"), "# 致谢\n\n感谢参与模拟观察方案讨论的同学。").unwrap();

    let survey = studio.root.join("Reports/事实调研样本");
    fs::create_dir_all(&survey).unwrap();
    fs::write(survey.join("大纲.md"), "---\n题目: 社区借阅点开放时段调研\n---\n- [结论](01.md)\n- [观察记录](02.md)\n- [核实范围](03.md)\n- [参考文献](参考文献.md)\n").unwrap();
    fs::write(survey.join("01.md"), "# 结论\n\n三处模拟点位的周末开放情况有差异。对外发布时应分别列明各点位的开放时间 [@liu]。").unwrap();
    fs::write(survey.join("02.md"), "# 观察记录\n\n下表用于演示记录口径，时段取自虚构示例 [@yuan, 24]。\n\n| 点位 | 周六 | 周日 |\n| --- | --- | --- |\n| 东区 | 09:00–17:00 | 09:00–17:00 |\n| 南区 | 10:00–16:00 | 休息 |\n| 北区 | 休息 | 10:00–16:00 |").unwrap();
    fs::write(survey.join("03.md"), "# 核实范围\n\n时段只用于示范，节假日开放安排需要另查 [@liu; @sun]。").unwrap();
    for dir in [thesis, survey] {
        fs::write(dir.join("参考文献.md"), "[@liu] 刘书. 社区图书服务观察方法[M]. 示例出版社, 2024（虚构）.\n\n[@yuan] 袁文. 阅读空间记录手册[M]. 示例出版社, 2025（虚构）.\n\n[@sun] 孙宁. 开放时段与读者使用[J]. 示例期刊, 2026, 4(2): 10–19（虚构）.").unwrap();
    }
}

#[test]
fn reports_typeset_both_native_templates() {
    let tmp = temp_dir("reports-native");
    let studio = Studio::new(tmp.join("Studio"));
    sample_drafts(&studio, None);
    for (name, _, _) in templates::NATIVE {
        let out = typeset(&studio, &format!("{name}样本"), name, &Cancel::new()).unwrap();
        let doc = Document::open(&fs::read(studio.root.join(&out.path)).unwrap()).unwrap();
        let read = doc.read(&ReadOptions::ALL).unwrap();
        assert_eq!(out.paragraphs, read.total);
        assert_eq!(out.citations, 3);
        let main = doc.package().get_str(doc.main_part()).unwrap();
        let tree = roxmltree::Document::parse(&main).unwrap();
        let cited = tree.descendants().find(|n| n.has_tag_name("r") &&
            n.children().any(|t| t.has_tag_name("t") && t.text() == Some("[1]"))).unwrap();
        let sup = cited.descendants().any(|n| n.has_tag_name("vertAlign") && n.attribute((engine_word::NS_W, "val")) == Some("superscript"));
        if name == "毕业论文" {
            let pos = |text| read.paras.iter().position(|p| p.plain == text).unwrap();
            assert!(pos("社区阅读空间的使用研究") < pos("作者：林青"));
            assert!(pos("作者：林青") < pos("原创性声明"));
            assert!(pos("原创性声明") < pos("摘要"));
            assert!(pos("摘要") < read.paras.iter().rposition(|p| p.plain == "第1章 绪论").unwrap());
            assert!(out.notices.iter().any(|s| s == "封面没填：学号"));
            assert!(sup);
            let sections: Vec<_> = tree.descendants().filter(|n| n.has_tag_name("sectPr")).collect();
            assert_eq!(sections.len(), 2);
            let boundary = sections[0].parent().unwrap().parent().unwrap();
            assert!(boundary.next_siblings().filter(|n| n.has_tag_name("p")).any(|n| {
                n.descendants().any(|t| t.has_tag_name("t") && t.text() == Some("摘要"))
            }));
            assert!(!sections[0].children().any(|n| matches!(n.tag_name().name(), "headerReference" | "footerReference")));
        } else {
            assert_eq!(read.paras[0].plain, "社区借阅点开放时段调研");
            assert_eq!(read.paras[0].style, "Title");
            assert_eq!(read.tables.len(), 1);
            assert!(out.notices.is_empty());
            assert!(!sup);
        }
    }
}

#[test]
#[ignore = "手工生成给 Word 验收的两份样稿"]
fn reports_export_p2_samples() {
    let tmp = temp_dir("reports-p2-samples");
    let studio = Studio::new(tmp.join("Studio"));
    sample_drafts(&studio, Some("2026000123"));
    let output = Path::new(env!("CARGO_MANIFEST_DIR")).join("../local/tmp/p2-samples");
    fs::create_dir_all(&output).unwrap();
    for (name, _, _) in templates::NATIVE {
        let report = format!("{name}样本");
        let out = typeset(&studio, &report, name, &Cancel::new()).unwrap();
        assert!(out.notices.is_empty(), "{:?}", out.notices);
        fs::copy(studio.root.join(out.path), output.join(format!("{report}-v1.docx"))).unwrap();
    }
}

fn edit_para_text(bytes: &[u8], para: usize, starts_with: &str, text: &str, track: bool) -> Vec<u8> {
    let doc = Document::open(bytes).unwrap();
    let edits = [engine_word::edit::Edit {
        place: engine_word::edit::In::Body,
        note: None,
        id: None,
        section: None,
        kind: None,
        para,
        starts_with: starts_with.into(),
        text: text.into(),
    }];
    let opts = engine_word::edit::Options {
        track: track.then(|| engine_word::edit::Track {
            author: "Elen".into(),
            date: "2026-12-15T12:00:00Z".into(),
        }),
    };
    let out = engine_word::edit::apply_with(&doc, &edits, &opts).unwrap();
    assert!(out.rejected.is_empty(), "{:?}", out.rejected);
    out.bytes
}

fn edit_para_size(bytes: &[u8], para_plain: &str, size_half_pt: &str) -> Vec<u8> {
    let mut pkg = Package::read(bytes).unwrap();
    let xml = pkg.get_str("word/document.xml").unwrap();
    let mut doc = engine_word::xml::parse(&xml).unwrap();
    let body = doc.root.els_mut().find(|e| e.local() == "body").unwrap();
    let mut changed = false;
    for p in body.els_mut().filter(|e| e.local() == "p") {
        let plain: String = p.els().filter(|e| e.local() == "r")
            .flat_map(|r| r.els().filter(|e| e.local() == "t"))
            .flat_map(|t| t.children.iter())
            .filter_map(|n| match n { engine_word::xml::Node::Raw(s) => Some(s.as_str()), _ => None })
            .collect();
        if plain == para_plain {
            for r in p.els_mut().filter(|e| e.local() == "r") {
                if !r.els().any(|e| e.local() == "rPr") {
                    r.children.insert(0, engine_word::xml::Node::El(engine_word::xml::El::new("w:rPr")));
                }
                let rpr = r.els_mut().find(|e| e.local() == "rPr").unwrap();
                rpr.put_child(engine_word::xml::El::new("w:sz").with_attr("w:val", size_half_pt), "w", &["rFonts", "b", "bCs", "color", "sz", "szCs"]);
                rpr.put_child(engine_word::xml::El::new("w:szCs").with_attr("w:val", size_half_pt), "w", &["rFonts", "b", "bCs", "color", "sz", "szCs"]);
            }
            changed = true;
            break;
        }
    }
    assert!(changed, "找不到段落「{para_plain}」");
    pkg.set("word/document.xml", doc.to_xml().into_bytes());
    pkg.write().unwrap()
}

#[test]
fn reports_keep_pristine_copies_and_complete_records_across_versions() {
    use std::os::unix::fs::MetadataExt;

    let (_tmp, studio, dir) = fixture("reports-pristine-records");
    fs::write(dir.join("大纲.md"), "---\n题目: 留底测试\n---\n- [第一章](01.md)\n- [第二章](02.md)\n- [参考文献](参考文献.md)\n").unwrap();
    fs::write(dir.join("01.md"), "# 第一章\n\n第一章正文 [@a]。").unwrap();
    fs::write(dir.join("02.md"), "# 第二章\n\n第二章正文。").unwrap();
    fs::write(dir.join("参考文献.md"), "[@a] 甲文献。").unwrap();

    // 连排三次：v1、v2、v3
    for v in 1..=3u64 {
        let out = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
        assert_eq!(out.version, v);
        let outer = dir.join(format!("{NAME}-v{v}.docx"));
        let pristine = dir.join(format!(".pith/pristine/{NAME}-v{v}.docx"));
        assert!(pristine.is_file());
        assert_eq!(fs::read(&outer).unwrap(), fs::read(&pristine).unwrap());
        // 独立副本，不能是硬链接
        assert_ne!(fs::metadata(&outer).unwrap().ino(), fs::metadata(&pristine).unwrap().ino());
    }
    let rec = record::load(&dir).unwrap().unwrap();
    assert_eq!(rec.versions.len(), 3);
    for (idx, entry) in rec.versions.iter().enumerate() {
        let v = (idx + 1) as u64;
        assert_eq!(entry.version, v);
        assert_eq!(entry.file, format!("{NAME}-v{v}.docx"));
        assert_eq!(entry.sha256.len(), 64);
        assert!(entry.fingerprint.starts_with("wfp2:"), "{}", entry.fingerprint);
        assert_eq!(entry.template, TEMPLATE);
        assert_eq!(entry.base, None);
        assert_eq!(entry.base_version, None);
        assert!(entry.chapters.contains_key("大纲.md"));
        assert!(entry.chapters.contains_key("01.md"));
        assert!(entry.chapters.contains_key("02.md"));
        assert!(entry.chapters.contains_key("参考文献.md"));
        assert_eq!(entry.chapter_ranges.len(), 3);
        assert!(!entry.typeset_at.is_empty());
        assert!(entry.read_back.is_none());
    }

    // 派生模板记录 base 与 base_version
    fs::create_dir_all(studio.projects()).unwrap();
    fs::copy(studio.skills().join("pith-thesis/毕业论文.dotx"), studio.projects().join("派生源.dotx")).unwrap();
    templates::derive(&studio, "毕业论文", "毕业论文-留底", Path::new("Projects/派生源.dotx")).unwrap();
    let v4 = typeset(&studio, NAME, "毕业论文-留底", &Cancel::new()).unwrap();
    assert_eq!(v4.version, 4);
    let rec = record::load(&dir).unwrap().unwrap();
    let entry4 = rec.get(4).unwrap();
    assert_eq!(entry4.template, "毕业论文-留底");
    assert_eq!(entry4.base.as_deref(), Some("毕业论文"));
    assert_eq!(entry4.base_version, Some(templates::NATIVE[0].2));
}

#[test]
fn reports_allow_resave_and_update_file_hash() {
    let (_tmp, studio, dir) = fixture("reports-resave");
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let path = studio.root.join(&v1.path);
    let orig_bytes = fs::read(&path).unwrap();
    let orig_sha = record::sha256_hex(&orig_bytes);

    // 改 docProps/core.xml 模拟原样另存（文件指纹变、内容指纹不变）
    let mut pkg = Package::read(&orig_bytes).unwrap();
    let core = pkg.get_str("docProps/core.xml").unwrap_or_else(|_| {
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"/>"#.into()
    });
    let modified_core = format!("{core}<!-- resaved 2026-12-15T13:30:00Z -->");
    pkg.set("docProps/core.xml", modified_core.into_bytes());
    let resaved = pkg.write().unwrap();
    let new_sha = record::sha256_hex(&resaved);
    assert_ne!(new_sha, orig_sha);
    fs::write(&path, &resaved).unwrap();

    // 排版放行并更新 v1 记录里的 sha256
    let v2 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert_eq!(v2.version, 2);
    let rec = record::load(&dir).unwrap().unwrap();
    assert_eq!(rec.get(1).unwrap().sha256, new_sha);
}

#[test]
fn reports_reject_edited_text_and_readback_maps_chapters_and_allows_next_typeset() {
    let (_tmp, studio, dir) = fixture("reports-edit-readback");
    fs::write(dir.join("大纲.md"), "---\n题目: 读回测试\n---\n- [第一章](01-绪论.md)\n- [第二章](02-结果.md)\n- [参考文献](参考文献.md)\n").unwrap();
    fs::write(dir.join("01-绪论.md"), "# 第一章 绪论\n\n这是第一章的原始正文。").unwrap();
    fs::write(dir.join("02-结果.md"), "# 第二章 结果\n\n这是第二章的原始正文。").unwrap();
    fs::write(dir.join("参考文献.md"), "[@a] 作者甲. 文献标题[M]. 2025.").unwrap();

    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let v1_path = studio.root.join(&v1.path);
    let orig = fs::read(&v1_path).unwrap();
    let doc = Document::open(&orig).unwrap();
    let reading = doc.read(&ReadOptions::ALL).unwrap();
    let ch2_para = reading.paras.iter().find(|p| p.plain == "这是第二章的原始正文。").unwrap().para;

    // 站主改第二章里的一个字
    let edited = edit_para_text(&orig, ch2_para, "这是第二章", "这是第二章的修改正文。", false);
    fs::write(&v1_path, &edited).unwrap();

    // 排版退回 Edited(1)
    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(1))));

    // 读回：列出文字改动并对回 02-结果.md
    let rb = readback::run(&studio, NAME, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap();
    assert_eq!(rb.data["same_content"], false);
    assert_eq!(rb.data["version"], 1);
    let text_changes = rb.data["text"].as_array().unwrap();
    assert_eq!(text_changes.len(), 1);
    assert_eq!(text_changes[0]["old_para"], ch2_para);
    assert_eq!(text_changes[0]["before"], "这是第二章的原始正文。");
    assert_eq!(text_changes[0]["after"], "这是第二章的修改正文。");
    assert_eq!(text_changes[0]["chapter"], "02-结果.md");
    assert!(rb.text.contains("02-结果.md"));

    // 读回后再排：放行，出 v2
    let v2 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert_eq!(v2.version, 2);

    // 模拟读回 v2 之后站主又改了 v2：应再次退回
    let v2_path = studio.root.join(&v2.path);
    let v2_orig = fs::read(&v2_path).unwrap();
    let v2_edit1 = edit_para_text(&v2_orig, ch2_para, "这是第二章", "这是第二章的一改正文。", false);
    fs::write(&v2_path, &v2_edit1).unwrap();
    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(2))));
    readback::run(&studio, NAME, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap();
    // 读回后又改了一次
    let v2_edit2 = edit_para_text(&v2_edit1, ch2_para, "这是第二章", "这是第二章的二改正文。", false);
    fs::write(&v2_path, &v2_edit2).unwrap();
    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(2))));
}

#[test]
fn reports_reject_edited_font_size_and_readback_lists_before_after() {
    let (_tmp, studio, dir) = fixture("reports-font-size");
    fs::write(dir.join("01.md"), "# 标题\n\n要改字号的段落。").unwrap();
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let v1_path = studio.root.join(&v1.path);
    let orig = fs::read(&v1_path).unwrap();
    // 改成 16 磅（32 half-pt）
    let edited = edit_para_size(&orig, "要改字号的段落。", "32");
    fs::write(&v1_path, &edited).unwrap();

    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(1))));

    let rb = readback::run(&studio, NAME, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap();
    assert_eq!(rb.data["same_content"], false);
    let fmt = rb.data["format"].as_array().unwrap();
    assert!(!fmt.is_empty(), "{rb:?}");
    let size_change = fmt.iter()
        .flat_map(|item| item["changes"].as_array().into_iter().flatten())
        .find(|c| c["prop"] == "size")
        .expect("应列出字号改动");
    assert_ne!(size_change["before"], size_change["after"]);
    assert_eq!(size_change["after"], "16 磅");
}

#[test]
fn reports_readback_lists_tracked_revisions_separately() {
    let (_tmp, studio, dir) = fixture("reports-tracked-revisions");
    fs::write(dir.join("01.md"), "# 绪论\n\n原稿句子。").unwrap();
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let v1_path = studio.root.join(&v1.path);
    let orig = fs::read(&v1_path).unwrap();
    let doc = Document::open(&orig).unwrap();
    let reading = doc.read(&ReadOptions::ALL).unwrap();
    let para = reading.paras.iter().find(|p| p.plain == "原稿句子。").unwrap().para;

    let tracked = edit_para_text(&orig, para, "原稿", "修订后的句子。", true);
    fs::write(&v1_path, &tracked).unwrap();

    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(1))));

    let rb = readback::run(&studio, NAME, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap();
    assert_eq!(rb.data["same_content"], false);
    assert_eq!(rb.data["revision_view"], "accepted");
    let revs = rb.data["revisions"].as_array().unwrap();
    assert!(!revs.is_empty(), "{rb:?}");
    assert_eq!(rb.data["counts"]["revisions"].as_u64().unwrap() as usize, revs.len());
    assert_eq!(rb.data["text"][0]["chapter"], "01.md");
}

#[test]
fn reports_legacy_without_pristine_typesets_normally_and_refuses_readback() {
    let (_tmp, studio, dir) = fixture("reports-legacy");
    // 老报告：只有 v1.docx，没有 .pith/
    let bytes = create::docx(&Doc::default(), &create::Options::default()).unwrap().bytes;
    fs::write(dir.join(format!("{NAME}-v1.docx")), &bytes).unwrap();

    // 读回退回「这一版没有留底，没法读回。」
    let err = readback::run(&studio, NAME, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap_err();
    assert!(matches!(err, Rejected::Refused(ref msg) if msg == "这一版没有留底，没法读回。"), "{err:?}");

    // 排版放行，出 v2 并建好留底
    let v2 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert_eq!(v2.version, 2);
    assert!(dir.join(format!(".pith/pristine/{NAME}-v2.docx")).is_file());

    // 删掉 .pith 后依然放行，出 v3
    fs::remove_dir_all(dir.join(".pith")).unwrap();
    let v3 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert_eq!(v3.version, 3);
}

#[test]
fn reports_lock_file_blocks_typeset_but_allows_readback() {
    let (_tmp, studio, dir) = fixture("reports-lock");
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert_eq!(v1.version, 1);

    // 同目录放 Word 锁文件（去掉前两字加 ~$）
    let lock = dir.join("~$报告-v1.docx");
    fs::write(&lock, b"word lock").unwrap();

    // 排版退回 Locked(1)
    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Locked(1))));
    // 读回照常读磁盘上的
    let rb = readback::run(&studio, NAME, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap();
    assert_eq!(rb.data["same_content"], true);

    // 关掉 Word（删除锁文件）后排版恢复
    fs::remove_file(&lock).unwrap();
    let v2 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert_eq!(v2.version, 2);
}

#[test]
fn reports_format_notes_apply_style_and_paragraph_and_reject_invalid() {
    let (_tmp, studio, dir) = fixture("reports-format-notes");
    fs::write(dir.join("01.md"), "# 第一章\n\n普通正文段落。\n\n特殊强调段落需要改格式。").unwrap();

    // 先排一份不带格式备注的基线，便于用 readback 直接核对有效格式改动
    fs::write(dir.join("大纲.md"), "---\n题目: 格式备注测试\n---\n- [第一章](01.md)\n").unwrap();
    let base = typeset(&studio, NAME, "毕业论文", &Cancel::new()).unwrap();
    let base_bytes = fs::read(studio.root.join(&base.path)).unwrap();

    // 写错的格式备注：排版前全部列出退回
    fs::write(dir.join("大纲.md"), concat!(
        "---\n",
        "题目: 格式备注测试\n",
        "格式:\n",
        "  - 样式: 正文\n",
        "    字号: 超级大\n",
        "    不存在属性: 123\n",
        "  - 段落: 特殊强调\n",
        "    样式: 正文\n",
        "    加粗: 也许\n",
        "---\n",
        "- [第一章](01.md)\n",
    )).unwrap();
    let issues = problems(&studio, "毕业论文");
    assert!(issues.iter().all(|p| p.kind == "format"), "{issues:?}");
    assert!(issues.len() >= 3, "{issues:?}");
    assert!(!dir.join(format!("{NAME}-v2.docx")).exists());

    // 合法的样式级 + 单段 + 没对上的单段（不挡、提醒）
    fs::write(dir.join("大纲.md"), concat!(
        "---\n",
        "题目: 格式备注测试\n",
        "格式:\n",
        "  - 样式: 正文\n",
        "    字号: 五号\n",
        "    行距: 1.5 倍\n",
        "    首行缩进: 0 字符\n",
        "    段前: 6 磅\n",
        "    段后: 6 磅\n",
        "  - 段落: \"特殊强调段落\"\n",
        "    字号: 四号\n",
        "    字体: 黑体\n",
        "    加粗: 是\n",
        "    对齐: 居中\n",
        "  - 段落: \"根本找不到的段首\"\n",
        "    加粗: 是\n",
        "---\n",
        "- [第一章](01.md)\n",
    )).unwrap();
    let out = typeset(&studio, NAME, "毕业论文", &Cancel::new()).unwrap();
    assert_eq!(out.version, 2);
    assert!(out.notices.iter().any(|n| n.contains("根本找不到的段首") && n.contains("没对上")), "{:?}", out.notices);

    let styled_bytes = fs::read(studio.root.join(&out.path)).unwrap();
    let diff = engine_word::readback::run(
        &Document::open(&base_bytes).unwrap(),
        &Document::open(&styled_bytes).unwrap(),
        &engine_word::readback::Options::default(),
        &Cancel::new(),
    ).unwrap();
    // 样式级：Normal 样式改成了五号（10.5 磅）、段前 6 磅、段后 6 磅、首行缩进 0
    let normal = diff.styles.iter().find(|s| s.id == "Normal").expect("Normal 样式应有改动");
    let has_style = |prop: &str, after: &str| {
        normal.changes.iter().any(|c| c.prop == prop && c.after.contains(after))
    };
    assert!(has_style("size", "10.5"), "{:?}", normal.changes);
    assert!(has_style("space_before", "6 磅"), "{:?}", normal.changes);
    assert!(has_style("space_after", "6 磅"), "{:?}", normal.changes);
    assert!(has_style("indent_first", "0"), "{:?}", normal.changes);

    // 单段：「特殊强调段落需要改格式。」直接格式生效：14 磅（四号）、黑体、加粗、居中
    let special = diff.format.iter()
        .find(|f| f.text.starts_with("特殊强调段落"))
        .expect("单段格式备注应生效");
    let has_para = |prop: &str, after: &str| {
        special.changes.iter().any(|c| c.prop == prop && c.after.contains(after))
    };
    assert!(has_para("size", "14"), "{:?}", special.changes);
    assert!(has_para("font_east_asia", "黑体"), "{:?}", special.changes);
    assert!(has_para("bold", "加粗"), "{:?}", special.changes);
    assert!(has_para("align", "居中"), "{:?}", special.changes);
}

#[test]
#[ignore = "需要本机 Microsoft Word；借 Word 原样打开再另存，验证放行"]
fn reports_real_word_resave_passes_check() {
    use std::time::Duration;
    use engine_core::office;

    const QUIET: &str = r#"tell application "Microsoft Word"
with timeout of 30 seconds
set a to display alerts
set display alerts to alerts none
if a is alerts all then return "all"
if a is alerts message box then return "message box"
return "none"
end timeout
end tell"#;
    const SCRIPT: &str = r#"on run argv
set docName to item 1 of argv
set outPath to item 2 of argv
with timeout of 240 seconds
tell application "Microsoft Word"
  repeat 600 times
    if (exists document docName) then exit repeat
    delay 0.2
  end repeat
  if not (exists document docName) then return "missing"
  save as document docName file name outPath file format format document
  return "ok"
end tell
end timeout
end run"#;

    let tmp = temp_dir("reports-real-word-resave");
    let studio = Studio::new(tmp.join("Studio"));
    sample_drafts(&studio, Some("2026000123"));
    for (name, _, _) in templates::NATIVE {
        let report_name = format!("{name}样本");
        let report = report_name.as_str();
        let v1 = typeset(&studio, report, name, &Cancel::new()).unwrap();
        let v1_path = studio.root.join(&v1.path);
        let orig_bytes = fs::read(&v1_path).unwrap();
        // 排出来的和 Word 另存的都留在 local/tmp/report-resave/，方便看 Word 改了什么
        let keep = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../local/tmp/report-resave").join(name);
        fs::create_dir_all(&keep).unwrap();
        fs::write(keep.join("original.docx"), &orig_bytes).unwrap();

        let cancel = Cancel::new();
        let mut slot = office::Slot::take(office::App::Word, &cancel).unwrap();
        let was = slot.script(QUIET, &[], Duration::from_secs(45)).unwrap();
        let resaved = (|| -> Result<Vec<u8>, String> {
            let path = slot.put("docx", &orig_bytes).map_err(|e| e.to_string())?;
            let saved = slot.reserve("docx");
            slot.renamed(&saved);
            slot.open(&path).map_err(|e| e.to_string())?;
            let name = office::Slot::name(&path);
            let said = slot
                .script(SCRIPT, &[name.as_str(), &saved.to_string_lossy()], Duration::from_secs(300))
                .map_err(|e| e.to_string())?;
            if said != "ok" {
                return Err(format!("Word 里没有这份文档（{said}）"));
            }
            slot.read(&saved).map_err(|e| e.to_string())
        })();
        let level = match was.as_str() {
            "all" => "alerts all",
            "message box" => "alerts message box",
            _ => "alerts none",
        };
        if level != "alerts none" {
            let _ = slot.script(
                &format!("tell application \"Microsoft Word\"\nwith timeout of 10 seconds\nset display alerts to {level}\nend timeout\nend tell"),
                &[],
                Duration::from_secs(15),
            );
        }
        let resaved = resaved.unwrap();
        fs::write(keep.join("resaved.docx"), &resaved).unwrap();
        assert_ne!(record::sha256_hex(&resaved), record::sha256_hex(&orig_bytes));
        fs::write(&v1_path, &resaved).unwrap();

        // 读回判定内容一致
        let rb = readback::run(&studio, report, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap();
        assert_eq!(rb.data["same_content"], true, "{rb:?}");

        // 排版放行，出 v2
        let v2 = typeset(&studio, report, name, &Cancel::new()).unwrap();
        assert_eq!(v2.version, 2);
    }
}
