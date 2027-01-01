use std::collections::BTreeMap;

use engine_word::{Document, images, package::Package};

use super::*;
use crate::db::tests::{TempDir, temp_dir};

pub(super) const NAME: &str = "抽样报告";
pub(super) const TEMPLATE: &str = "测试模板";

pub(super) fn write_template(studio: &Studio, skill: &str, title: &str) -> PathBuf {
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

pub(super) fn fixture(name: &str) -> (TempDir, Studio, PathBuf) {
    let tmp = temp_dir(name);
    let studio = Studio::new(tmp.join("Studio"));
    let dir = example_report(&studio);
    (tmp, studio, dir)
}

/// 现在盘上那份的 rev，没有就 `None`
pub(super) fn rev_of(studio: &Studio, folder: &str, file: &str) -> Option<String> {
    fs::read_to_string(studio.root.join(folder).join(file)).ok().map(|text| crate::notes::form::rev(&text))
}

pub(super) fn problems(studio: &Studio, template: &str) -> Vec<Problem> {
    match typeset(studio, NAME, template, &Cancel::new()).unwrap_err() {
        Rejected::Problems(problems) => problems,
        other => panic!("{other:?}"),
    }
}

pub(super) fn no_output(dir: &Path) {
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
    // 叹号后面跟引用不当图片；双链在 Word 里不显示，退回
    let bang = "显著![@nope]。";
    let wiki = "见 [[Notes/某篇笔记]]。";
    for (text, kinds) in [(cite, vec!["cite"]), (pics, vec!["image"; 3]), (headings, vec!["heading"]), (bang, vec!["cite"]), (wiki, vec!["link"])] {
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
    // 手放一个更高版号：不是 Pith 排的，读不了也先退回读回；内容和 v3 一样才放行
    let v7 = dir.join(format!("{NAME}-v7.DOCX"));
    fs::write(&v7, b"existing").unwrap();
    assert_eq!(latest(&studio, NAME), Some(v7.clone()));
    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(7))));
    let v3 = fs::read(dir.join(format!("{NAME}-v3.docx"))).unwrap();
    fs::write(&v7, &v3).unwrap();
    assert_eq!(run().version, 8);
    assert_eq!(latest(&studio, NAME), Some(dir.join(format!("{NAME}-v8.docx"))));
    assert_eq!(fs::read(v7).unwrap(), v3);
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
    fs::write(dir.join("01.md"), "# 后写一章\n\n再引 [@c]，合引 [@c; @a; @b]。\n\n![图一 取样示意](images/wide.png)\n").unwrap();
    fs::write(dir.join("03.md"), "# 附章\n\n尾段。\n").unwrap();
    fs::write(dir.join("参考文献.md"), "- [@a] *著录甲*\n- [@z] 著录丁\n- [@c] 著录丙\n\n[@b] 著录乙\n").unwrap();
    fs::create_dir(dir.join("images")).unwrap();
    fs::write(dir.join("images/wide.png"), engine_word::samples::png_image(1200, 600, None)).unwrap();

    let mut issues = Vec::new();
    let model = layout::manuscript(&studio, &DataScope::studio_only(&studio), &dir.canonicalize().unwrap(), NAME, &BTreeMap::new(), &mut BTreeMap::new(), &mut issues);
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
    let mut messages = vec!["图片要单独成段。", "读不出图片像素。", "读不出图片像素。", "图片须为 PNG、JPEG 或 GIF。"];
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
        let dir = skills.join(folder);
        let path = dir.join(format!("{name}.dotx"));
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
    // 改成可写、内容也不同：不是 Pith 放的那份，另起名字留着
    assert_eq!(fs::read_to_string(dir.join("毕业论文（原来的）.dotx")).unwrap(), "改坏了");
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
fn reports_native_upgrade_keeps_the_users_own_files() {
    use std::os::unix::fs::PermissionsExt;

    let (_tmp, studio, _) = fixture("reports-native-keep");
    let dir = studio.skills().join("pith-survey");
    fs::create_dir_all(&dir).unwrap();
    let english = dir.join("英文报告.dotx");
    let skill = dir.join("SKILL.md");
    let survey = dir.join("事实调研.dotx");
    // 站主自己放的同名模板和技能（可写），另有一份已经叫「（原来的）」的
    let mine = pith_word::report::templates::native("毕业论文").unwrap();
    fs::write(&english, &mine).unwrap();
    fs::write(&skill, "站主自己的技能").unwrap();
    fs::write(dir.join("英文报告（原来的）.dotx"), "更早留下的").unwrap();
    // Pith 以前放的旧版（只读）：直接换，不留
    fs::write(&survey, "旧版原生模板").unwrap();
    fs::set_permissions(&survey, fs::Permissions::from_mode(0o444)).unwrap();
    templates::ensure_native(&studio).unwrap();

    for (path, name) in [(&english, "英文报告"), (&survey, "事实调研")] {
        assert_eq!(fs::read(path).unwrap(), pith_word::report::templates::native(name).unwrap());
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o444);
    }
    assert_eq!(fs::read_to_string(&skill).unwrap(), include_str!("../pith_tools/skills/pith-survey.md"));
    assert_eq!(fs::read(dir.join("英文报告（原来的）2.dotx")).unwrap(), mine);
    assert_eq!(fs::read_to_string(dir.join("英文报告（原来的）.dotx")).unwrap(), "更早留下的");
    let kept_skill = dir.join("SKILL（原来的）.md");
    assert_eq!(fs::read_to_string(&kept_skill).unwrap(), "站主自己的技能");
    assert_eq!(kept_skill.metadata().unwrap().permissions().mode() & 0o777, 0o644, "留下的那份权限照旧");
    assert!(!dir.join("事实调研（原来的）.dotx").exists());
    let names = |dir: &Path| {
        let mut all: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        all.sort();
        all
    };
    let before = names(&dir);
    assert!(!before.iter().any(|n| n.starts_with('.')), "{before:?}");
    // 留下的 .dotx 照普通模板列出来
    let list = templates::list(&studio);
    assert!(list.iter().any(|t| t.name == "英文报告（原来的）2" && !t.native && !t.broken));
    assert!(list.iter().any(|t| t.name == "英文报告" && t.native));
    // 再来一次不再多出副本
    templates::ensure_native(&studio).unwrap();
    assert_eq!(names(&dir), before);

    // 内容和内置的一样、只是权限改过：改回只读，不留副本
    fs::set_permissions(&english, fs::Permissions::from_mode(0o644)).unwrap();
    templates::ensure_native(&studio).unwrap();
    assert_eq!(english.metadata().unwrap().permissions().mode() & 0o777, 0o444);
    assert_eq!(names(&dir), before);
}

#[test]
fn reports_native_ledger_decides_old_versions() {
    use std::os::unix::fs::PermissionsExt;

    let (_tmp, studio, _) = fixture("reports-native-ledger");
    let dir = studio.skills().join("pith-survey");
    fs::create_dir_all(&dir).unwrap();
    let english = dir.join("英文报告.dotx");
    let survey = dir.join("事实调研.dotx");
    let readonly = |p: &Path| fs::set_permissions(p, fs::Permissions::from_mode(0o444)).unwrap();
    // 站主自己的英文报告本来就是只读：这一版新增的路径，有不同内容的一律留
    fs::write(&english, "站主只读的模板").unwrap();
    readonly(&english);
    // 没有记录的老路径只读旧版：当 Pith 的旧版换掉
    fs::write(&survey, "3.5.0 的原生模板").unwrap();
    readonly(&survey);
    templates::ensure_native(&studio).unwrap();
    assert_eq!(fs::read_to_string(dir.join("英文报告（原来的）.dotx")).unwrap(), "站主只读的模板");
    assert!(!dir.join("事实调研（原来的）.dotx").exists());
    let placed: BTreeMap<String, String> = serde_json::from_slice(&fs::read(studio.root.join(".pith/placed.json")).unwrap()).unwrap();
    for (name, folder, _) in templates::NATIVE {
        let hex = |b: &[u8]| { use sha2::Digest; sha2::Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect::<String>() };
        assert_eq!(placed[&format!("Skills/{folder}/{name}.dotx")], hex(&pith_word::report::templates::native(name).unwrap()));
        assert!(placed.contains_key(&format!("Skills/{folder}/SKILL.md")));
    }
    // 账上记着、哈希对得上的旧版（这里伪造成可写的）：直接换，不留
    let fake_old = b"Pith \xe6\x94\xbe\xe8\xbf\x87\xe7\x9a\x84\xe6\x97\xa7\xe7\x89\x88".to_vec();
    let mut ledger = placed.clone();
    { use sha2::Digest; ledger.insert("Skills/pith-survey/英文报告.dotx".into(), sha2::Sha256::digest(&fake_old).iter().map(|x| format!("{x:02x}")).collect()); }
    fs::write(studio.root.join(".pith/placed.json"), serde_json::to_vec(&ledger).unwrap()).unwrap();
    fs::remove_file(&english).unwrap();
    fs::write(&english, &fake_old).unwrap();
    templates::ensure_native(&studio).unwrap();
    assert!(!dir.join("英文报告（原来的）2.dotx").exists());
    assert_eq!(fs::read(&english).unwrap(), pith_word::report::templates::native("英文报告").unwrap());
    // 账坏了不崩，照没有记录处理
    fs::write(studio.root.join(".pith/placed.json"), "不是 JSON").unwrap();
    templates::ensure_native(&studio).unwrap();
    assert!(serde_json::from_slice::<BTreeMap<String, String>>(&fs::read(studio.root.join(".pith/placed.json")).unwrap()).is_ok());
}

#[test]
fn reports_english_native_and_derived_typeset_and_readback() {
    use std::os::unix::fs::PermissionsExt;

    let (_tmp, studio, dir) = fixture("reports-english");
    let skill = studio.skills().join("pith-survey");
    fs::create_dir(&skill).unwrap();
    fs::write(skill.join("SKILL.md"), "旧版原生技能").unwrap();
    fs::set_permissions(skill.join("SKILL.md"), fs::Permissions::from_mode(0o444)).unwrap();
    templates::ensure_native(&studio).unwrap();
    assert_eq!(fs::read_to_string(skill.join("SKILL.md")).unwrap(), include_str!("../pith_tools/skills/pith-survey.md"));
    let native = skill.join("英文报告.dotx");
    let props = templates::template_props(&fs::read(&native).unwrap());
    assert_eq!(props["PithLang"], "en");
    assert_eq!(props["PithCite"], "plain");
    assert_eq!(props["PithTitle"], "yes");
    assert!(templates::list(&studio).iter().any(|t| t.name == "英文报告" && t.native && !t.broken && t.version == Some(1)));

    fs::create_dir(studio.projects()).unwrap();
    let source = Path::new("Projects/style.docx");
    // 来源没有自定义属性时也应继承原生语言。
    let template = create::docx(&Doc::default(), &create::Options { template: Some(fs::read(native).unwrap()), ..Default::default() }).unwrap().bytes;
    assert!(!templates::template_props(&template).contains_key("PithLang"));
    fs::write(studio.root.join(source), template).unwrap();
    let derived = templates::derive(&studio, "英文报告", "英文报告-Sample", source).unwrap();
    let derived_bytes = fs::read(studio.skills().join(&derived.folder).join("英文报告-Sample.dotx")).unwrap();
    assert_eq!(templates::template_props(&derived_bytes)["PithLang"], "en");

    let outline = "---\ntitle: Library survey\n---\n- Contents\n- [Findings](01.md)\n- [References](参考文献.md)\n";
    fs::write(dir.join("大纲.md"), outline).unwrap();
    fs::write(dir.join("01.md"), "# Findings\n\nResearch [@a] supports this. `sample`\n\n## Observations\n\n> A quotation.\n\n![Figure 1. Survey results](images/chart.png)\n\nTable 1. Counts\n\n| Group | Count |\n| --- | --- |\n| A | 3 |").unwrap();
    fs::write(dir.join("参考文献.md"), "[@a] Smith, J. (2025). *Research methods*. Example Press.").unwrap();
    fs::create_dir(dir.join("images")).unwrap();
    fs::write(dir.join("images/chart.png"), engine_word::samples::png_image(32, 16, None)).unwrap();

    for (template, marker) in [("英文报告", "Contents"), ("英文报告-Sample", "tAbLe Of CoNtEnTs"), ("事实调研", "CONTENTS")] {
        fs::write(dir.join("大纲.md"), outline.replace("- Contents", &format!("- {marker}"))).unwrap();
        let out = typeset(&studio, NAME, template, &Cancel::new()).unwrap();
        assert_eq!((out.pictures, out.citations), (1, 1));
        let path = studio.root.join(&out.path);
        let bytes = fs::read(&path).unwrap();
        let doc = Document::open(&bytes).unwrap();
        let read = doc.read(&ReadOptions::ALL).unwrap();
        let english = template != "事实调研";
        let (toc, refs) = if english { ("Contents", "References") } else { ("目录", "参考文献") };
        assert_eq!(read.paras[0].plain, "Library survey");
        assert!(read.paras.iter().any(|p| p.plain == toc && p.style == "TOC Heading"));
        let reference_heading = read.paras.iter().find(|p| p.plain == refs && p.heading == 1).unwrap();
        assert!(read.paras.iter().any(|p| p.plain == "Research [1] supports this. sample"));
        assert!(read.paras.iter().any(|p| p.plain == "Figure 1. Survey results"));
        assert!(read.paras.iter().any(|p| p.plain == "[1] Smith, J. (2025). Research methods. Example Press."));
        assert_eq!(read.tables.len(), 1);
        let rec = record::load(&dir).unwrap().unwrap();
        let reference_range = rec.get(out.version).unwrap().chapter_ranges.iter().find(|r| r.file == "参考文献.md").unwrap();
        assert_eq!(reference_range.start, reference_heading.para);
        if english {
            let main = doc.package().get_str(doc.main_part()).unwrap();
            assert!(main.contains(r#"name="Picture 1""#));
            assert!(!main.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)), "{main}");
            let style_xml = doc.package().get_str("word/styles.xml").unwrap();
            let tree = roxmltree::Document::parse(&style_xml).unwrap();
            let normal = tree.descendants().find(|n| n.has_tag_name("style") && n.attribute((NS_W, "styleId")) == Some("Normal")).unwrap();
            let ind = normal.descendants().find(|n| n.has_tag_name("ind")).unwrap();
            assert_eq!(ind.attribute((NS_W, "firstLine")), Some("0"));
            assert!(ind.attribute((NS_W, "firstLineChars")).is_none());
            assert!(normal.descendants().any(|n| n.has_tag_name("spacing") && n.attribute((NS_W, "after")) == Some("160")));
            let settings = doc.package().get_str("word/settings.xml").unwrap();
            assert!(!settings.contains("compressPunctuation") && !settings.contains("useFELayout"));
            let edited = edit_para_text(&bytes, reference_heading.para, "References", "Sources", false);
            fs::write(&path, edited).unwrap();
            let rb = readback::run(&studio, NAME, &Default::default(), &Cancel::new()).unwrap();
            let changes = rb.data["text"].as_array().unwrap();
            assert!(changes.iter().any(|t| t["before"] == "References" && t["chapter"] == "参考文献.md"), "{rb:?}");
            assert!(changes.iter().any(|t| t["after"] == "Sources"), "{rb:?}");
        }
    }
}

#[test]
fn reports_english_empty_toc_is_localized() {
    let (_tmp, studio, dir) = fixture("reports-english-empty-toc");
    fs::write(dir.join("大纲.md"), "- 目录\n- [Body](01.md)").unwrap();
    fs::write(dir.join("01.md"), r#"A paragraph without a heading. name="图片 1""#).unwrap();
    let out = typeset(&studio, NAME, "英文报告", &Cancel::new()).unwrap();
    let doc = Document::open(&fs::read(studio.root.join(out.path)).unwrap()).unwrap();
    let text = doc.text().unwrap();
    assert!(text.contains("Contents") && text.contains("No headings"), "{text}");
    assert!(!text.contains("没有标题"));
    assert!(text.contains(r#"name="图片 1""#));
    // 著录文字里的图片也不能退化成引擎的中文行内占位。
    fs::write(dir.join("参考文献.md"), "[@a] ![Source image](image.png)").unwrap();
    let issues = problems(&studio, "英文报告");
    assert!(issues.iter().any(|p| p.file == "参考文献.md" && p.kind == "image"));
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
    for name in ["毕业论文", "事实调研"] {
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
    for name in ["毕业论文", "事实调研"] {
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
        assert!(entry.fingerprint.starts_with(record::FINGERPRINT_PREFIX), "{}", entry.fingerprint);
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
    let orig_sha = zotero_import::util::sha256_hex(&orig_bytes);

    // 改 docProps/core.xml 模拟原样另存（文件指纹变、内容指纹不变）
    let mut pkg = Package::read(&orig_bytes).unwrap();
    let core = pkg.get_str("docProps/core.xml").unwrap_or_else(|_| {
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"/>"#.into()
    });
    let modified_core = format!("{core}<!-- resaved 2026-12-15T13:30:00Z -->");
    pkg.set("docProps/core.xml", modified_core.into_bytes());
    let resaved = pkg.write().unwrap();
    let new_sha = zotero_import::util::sha256_hex(&resaved);
    assert_ne!(new_sha, orig_sha);
    fs::write(&path, &resaved).unwrap();

    let mut rec = record::load(&dir).unwrap().unwrap();
    rec.get_mut(1).unwrap().fingerprint = "wfp2:old".into();
    record::save_record(&dir, &rec).unwrap();

    // 排版放行并更新 v1 记录里的 sha256
    let v2 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert_eq!(v2.version, 2);
    let rec = record::load(&dir).unwrap().unwrap();
    assert_eq!(rec.get(1).unwrap().sha256, new_sha);
    assert_eq!(rec.get(1).unwrap().same_as.as_deref(), Some(new_sha.as_str()));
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

    let mut rec = record::load(&dir).unwrap().unwrap();
    let entry = rec.get_mut(1).unwrap();
    entry.fingerprint = "wfp2:old".into();
    entry.read_back = Some(engine_word::readback::fingerprint(&Document::open(&edited).unwrap(), &Cancel::new()).unwrap().value);
    entry.reading = Some(record::Reading {
        original_sha: zotero_import::util::sha256_hex(&orig),
        user_sha: zotero_import::util::sha256_hex(&edited),
        next: Vec::new(),
    });
    record::save_record(&dir, &rec).unwrap();
    let migrated = record::load(&dir).unwrap().unwrap();
    assert!(migrated.get(1).unwrap().read_back.is_none());
    assert!(migrated.get(1).unwrap().reading.is_none());
    assert!(migrated.get(1).unwrap().fingerprint.starts_with(record::FINGERPRINT_PREFIX));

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

    // 正文仍继承 Normal 的新行距，封面和声明保留原来继承的行距。
    let styled = Document::open(&styled_bytes).unwrap();
    let read = styled.read(&ReadOptions::ALL).unwrap();
    let first_chapter = read.paras.iter().find(|p| p.plain == "第一章").unwrap().para;
    assert!(first_chapter > 1);
    assert!(!diff.format.iter().any(|item| item.para < first_chapter
        && item.changes.iter().any(|change| change.prop == "line_spacing" || change.prop == "size")), "{:?}", diff.format);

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
    for name in ["毕业论文", "事实调研"] {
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
        assert_ne!(zotero_import::util::sha256_hex(&resaved), zotero_import::util::sha256_hex(&orig_bytes));
        fs::write(&v1_path, &resaved).unwrap();

        // 读回判定内容一致
        let rb = readback::run(&studio, report, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap();
        assert_eq!(rb.data["same_content"], true, "{rb:?}");

        // 排版放行，出 v2
        let v2 = typeset(&studio, report, name, &Cancel::new()).unwrap();
        assert_eq!(v2.version, 2);
    }
}

#[test]
fn reports_outline_link_fragments_and_alias_duplicates_are_reported() {
    let (_tmp, studio, dir) = fixture("reports-outline-fragments");
    fs::write(dir.join("02.md"), "# 第二章").unwrap();
    fs::write(dir.join("大纲.md"), "- [第一章](01.md)\n- [第二章](02.md#结果)\n- [重复](./01.md)").unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!(issues.len(), 2, "{issues:?}");
    assert_eq!(issues[0].line, 2);
    assert!(issues[0].message.contains("片段"));
    assert_eq!(issues[1].line, 3);
    assert!(issues[1].message.contains("重复"));
    no_output(&dir);
}

#[test]
fn reports_validate_nonempty_references_and_rendered_heading_depth() {
    let (_tmp, studio, dir) = fixture("reports-heading-bibliography");
    fs::write(dir.join("01.md"), "# 一级\n\n> ## 引用里的二级\n\n### 三级\n\n引文 [@a]。").unwrap();
    fs::write(dir.join("参考文献.md"), "- [@a]\n").unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!(issues.len(), 2, "{issues:?}");
    assert!(issues.iter().any(|p| p.kind == "heading" && p.line == 5));
    assert!(issues.iter().any(|p| p.kind == "cite" && p.message.contains("缺少著录")));
}

#[test]
fn reports_reject_undefined_images_and_files_with_only_dimensions() {
    let (_tmp, studio, dir) = fixture("reports-image-decode");
    fs::create_dir(dir.join("images")).unwrap();
    let png = engine_word::samples::png_image(2, 2, None);
    fs::write(dir.join("images/bad.png"), &png[..33]).unwrap();
    fs::write(dir.join("01.md"), "# 第一章\n\n![没有定义][图一]\n\n![坏图](images/bad.png)\n\n`![例子][示例]`").unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!(issues.len(), 2, "{issues:?}");
    assert_eq!(issues[0].line, 3);
    assert!(issues[0].message.contains("找不到定义"));
    assert_eq!(issues[1].line, 5);
    assert!(issues[1].message.contains("无法解码"));
}

#[cfg(target_os = "macos")]
#[test]
fn reports_decode_complete_jpeg_and_gif() {
    let (_tmp, studio, dir) = fixture("reports-jpeg-gif");
    fs::create_dir(dir.join("images")).unwrap();
    for (name, bytes) in engine_word::samples::sample_images() {
        fs::write(dir.join("images").join(name), bytes).unwrap();
    }
    fs::write(dir.join("01.md"), "# 第一章\n\n![照片](images/photo.jpg)\n\n![动图](images/anim.gif)").unwrap();
    assert_eq!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap().pictures, 2);
}

#[test]
fn reports_reject_misspelled_format_key_and_ambiguous_paragraph_prefix() {
    let (_tmp, studio, dir) = fixture("reports-format-ambiguity");
    fs::write(dir.join("01.md"), "# 第一章\n\n同样段首甲。\n\n同样段首乙。").unwrap();
    fs::write(dir.join("大纲.md"), "---\n格式备注:\n  - 样式: 正文\n    字号: 四号\n---\n").unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!(issues[0].line, 2);
    assert!(issues[0].message.contains("写成「格式」"));
    fs::write(dir.join("大纲.md"), "---\n格式:\n  - 段落: 同样段首\n    字号: 四号\n---\n").unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!(issues[0].line, 3);
    assert!(issues[0].message.contains("对上了 2 段"));
    no_output(&dir);
    // 目录条目和标题同字：只对上标题
    fs::write(dir.join("01.md"), "# 第一章\n\n正文。").unwrap();
    fs::write(dir.join("大纲.md"), "---\n格式:\n  - 段落: 第一章\n    字号: 四号\n---\n- 目录\n- [甲](01.md)\n").unwrap();
    let out = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert!(out.notices.iter().all(|n| !n.contains("没对上")), "{:?}", out.notices);
}

#[test]
fn reports_readback_uses_actual_toc_and_table_paragraphs_and_locates_insertions() {
    let (_tmp, studio, dir) = fixture("reports-rendered-chapter-ranges");
    fs::write(dir.join("大纲.md"), "- 目录\n- [甲](01.md)\n- [乙](02.md)\n- [丙](03.md)").unwrap();
    fs::write(dir.join("01.md"), "# 第一章\n\n| 表头 |\n| --- |\n| 表末 |").unwrap();
    fs::write(dir.join("02.md"), "# 第二章\n\n独有前文。\n\n独有后文。").unwrap();
    fs::write(dir.join("03.md"), "# 第三章\n\n第三章末段。").unwrap();
    let made = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let path = studio.root.join(made.path);
    let bytes = fs::read(&path).unwrap();
    let doc = Document::open(&bytes).unwrap();
    let read = doc.read(&ReadOptions::ALL).unwrap();
    let record = record::load(&dir).unwrap().unwrap();
    let ranges = &record.get(1).unwrap().chapter_ranges;
    assert_eq!(ranges.len(), 3);
    for (range, text) in ranges.iter().zip(["表末", "独有后文。", "第三章末段。"]) {
        let para = read.paras.iter().find(|p| p.plain == text).unwrap().para;
        assert_eq!(range.end, para);
    }
    let start = read.paras.iter().find(|p| p.heading == 1 && p.plain == "第二章").unwrap().para;
    assert_eq!(ranges[1].start, start);
    let mut pkg = doc.into_package();
    let xml = pkg.get_str("word/document.xml").unwrap();
    let insertion = "<w:p><w:r><w:t>新增整段。</w:t></w:r></w:p>";
    let xml = xml.replace("独有前文。</w:t></w:r></w:p>", &format!("独有前文。</w:t></w:r></w:p>{insertion}"))
        .replace("独有后文。</w:t></w:r></w:p>", "独有后文。</w:t></w:r></w:p><w:p><w:r><w:t>章界新增。</w:t></w:r></w:p>")
        .replace("第三章末段。", "第三章末段已改。");
    pkg.set("word/document.xml", xml.into_bytes());
    fs::write(path, pkg.write().unwrap()).unwrap();
    let out = readback::run(&studio, NAME, &Default::default(), &Cancel::new()).unwrap();
    let text = out.data["text"].as_array().unwrap();
    let item = |after: &str| text.iter().find(|entry| entry["after"] == after).unwrap();
    assert_eq!(item("新增整段。")["chapter"], "02.md");
    assert_eq!(item("章界新增。")["chapter_note"], "新增段落的章节不明确。");
    assert_eq!(item("第三章末段已改。")["chapter"], "03.md");
}

#[cfg(unix)]
#[test]
fn reports_native_restoration_never_mutates_a_shared_inode() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let (_tmp, studio, _) = fixture("reports-native-hardlink");
    templates::ensure_native(&studio).unwrap();
    let original = studio.skills().join("pith-thesis/毕业论文.dotx");
    let other = original.with_file_name("派生.dotx");
    let native = fs::read(&original).unwrap();
    fs::hard_link(&original, &other).unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o644)).unwrap();
    templates::ensure_native(&studio).unwrap();
    assert_eq!(fs::read(&other).unwrap(), native);
    assert_eq!(other.metadata().unwrap().permissions().mode() & 0o777, 0o644);
    assert_ne!(original.metadata().unwrap().ino(), other.metadata().unwrap().ino());

    fs::remove_file(&original).unwrap();
    fs::hard_link(&other, &original).unwrap();
    fs::write(&other, "旧模板").unwrap();
    templates::ensure_native(&studio).unwrap();
    assert_eq!(fs::read(&original).unwrap(), native);
    assert_eq!(fs::read(&other).unwrap(), "旧模板".as_bytes());
}

#[cfg(unix)]
#[test]
fn reports_readback_does_not_follow_record_paths_or_pristine_symlinks() {
    let (tmp, studio, dir) = fixture("reports-readback-escape");
    let made = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let pristine = dir.join(".pith/pristine");
    let record_path = dir.join(".pith/record.json");
    let filename = format!("{NAME}-v1.docx");
    let outside = tmp.join("外边.docx");
    fs::copy(studio.root.join(made.path), &outside).unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&record_path).unwrap()).unwrap();
    for path in [outside.to_str().unwrap(), "../../../../外边.docx"] {
        value["versions"][0]["file"] = serde_json::json!(path);
        fs::write(&record_path, serde_json::to_vec(&value).unwrap()).unwrap();
        let out = readback::run(&studio, NAME, &Default::default(), &Cancel::new()).unwrap();
        assert_eq!(out.data["same_content"], true);
        let repaired = record::load(&dir).unwrap().unwrap();
        assert_eq!(repaired.get(1).unwrap().file, filename);
    }
    fs::remove_file(pristine.join(&filename)).unwrap();
    std::os::unix::fs::symlink(&outside, pristine.join(&filename)).unwrap();
    assert!(matches!(readback::run(&studio, NAME, &Default::default(), &Cancel::new()), Err(Rejected::Failed(_))));
    fs::remove_file(pristine.join(&filename)).unwrap();
    fs::remove_dir(&pristine).unwrap();
    fs::copy(&outside, tmp.join(&filename)).unwrap();
    std::os::unix::fs::symlink(&*tmp, pristine).unwrap();
    assert!(matches!(readback::run(&studio, NAME, &Default::default(), &Cancel::new()), Err(Rejected::Failed(_))));
}

#[test]
fn reports_recovers_missing_or_bad_records_without_bypassing_edited_check() {
    for state in ["missing", "broken", "missing-version"] {
        let (_tmp, studio, dir) = fixture("reports-record-recovery");
        let made = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
        let path = studio.root.join(made.path);
        let mut pkg = Package::read(&fs::read(&path).unwrap()).unwrap();
        let xml = pkg.get_str("word/document.xml").unwrap().replace("试访记录。", "站主改过的记录。");
        pkg.set("word/document.xml", xml.into_bytes());
        fs::write(&path, pkg.write().unwrap()).unwrap();
        let record_path = dir.join(".pith/record.json");
        match state {
            "missing" => fs::remove_file(&record_path).unwrap(),
            "broken" => fs::write(&record_path, b"{").unwrap(),
            _ => fs::write(&record_path, b"{\"versions\":[]}").unwrap(),
        }
        assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(1))), "{state}");
        let out = readback::run(&studio, NAME, &Default::default(), &Cancel::new()).unwrap();
        assert_eq!(out.data["same_content"], false);
        assert!(out.text.contains("站主改过的记录"));
        assert!(record::load(&dir).unwrap().unwrap().get(1).unwrap().read_back.is_some());
        assert_eq!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap().version, 2);
    }
}

#[test]
fn reports_never_publish_without_pristine_and_keep_version_numbers_reserved() {
    let (_tmp, studio, dir) = fixture("reports-version-publish");
    let pith = dir.join(".pith");
    fs::create_dir(&pith).unwrap();
    fs::write(pith.join("pristine"), "同名文件").unwrap();
    assert!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()).is_err());
    assert!(latest(&studio, NAME).is_none());
    assert_eq!(fs::read_to_string(pith.join("pristine")).unwrap(), "同名文件");
    fs::remove_file(pith.join("pristine")).unwrap();
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let v2 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    fs::remove_file(studio.root.join(v2.path)).unwrap();
    let backup = pith.join(format!("pristine/{NAME}-v2.docx"));
    let bytes = fs::read(&backup).unwrap();
    let record_path = pith.join("record.json");
    let mut record = record::load(&dir).unwrap().unwrap();
    record.versions.retain(|entry| entry.version != 2);
    record::save_record(&dir, &record).unwrap();
    let v3 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert_eq!(v3.version, 3);
    assert_eq!(fs::read(backup).unwrap(), bytes);
    fs::remove_file(studio.root.join(v3.path)).unwrap();
    fs::remove_file(pith.join(format!("pristine/{NAME}-v3.docx"))).unwrap();
    assert!(record_path.exists());
    assert!(studio.root.join(v1.path).exists());
    assert_eq!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap().version, 4);
}

#[test]
fn reports_padded_version_names_are_consistent_and_duplicates_refused() {
    let (_tmp, studio, dir) = fixture("reports-padded-version");
    let made = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let padded = format!("{NAME}-v01.DOCX");
    fs::rename(studio.root.join(made.path), dir.join(&padded)).unwrap();
    fs::rename(dir.join(format!(".pith/pristine/{NAME}-v1.docx")), dir.join(".pith/pristine").join(&padded)).unwrap();
    let args = readback::ReadbackArgs { version: Some(1), ..Default::default() };
    let out = readback::run(&studio, NAME, &args, &Cancel::new()).unwrap();
    assert_eq!(out.data["version"], 1);
    assert_eq!(out.data["file"], format!("Reports/{NAME}/{padded}"));
    assert_eq!(latest(&studio, NAME).unwrap().file_name().unwrap(), padded.as_str());
    fs::copy(dir.join(&padded), dir.join(format!("{NAME}-v1.docx"))).unwrap();
    assert!(matches!(readback::run(&studio, NAME, &args, &Cancel::new()), Err(Rejected::Refused(m)) if m.contains("多个 v1")));
    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Refused(m)) if m.contains("多个 v1")));
}

#[test]
fn reports_concurrent_typeset_and_readback_keep_all_version_records() {
    let (_tmp, studio, dir) = fixture("reports-concurrent-records");
    let pair = std::thread::scope(|scope| {
        let a = scope.spawn(|| typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap().version);
        let b = scope.spawn(|| typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap().version);
        [a.join().unwrap(), b.join().unwrap()]
    });
    assert!(matches!(pair, [1, 2] | [2, 1]));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let args = readback::ReadbackArgs { version: Some(1), ..Default::default() };
            readback::run(&studio, NAME, &args, &Cancel::new()).unwrap();
        });
        scope.spawn(|| assert_eq!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap().version, 3));
    });
    let record = record::load(&dir).unwrap().unwrap();
    assert_eq!(record.versions.iter().map(|entry| entry.version).collect::<Vec<_>>(), [1, 2, 3]);
}

fn two_chapters(dir: &Path) {
    fs::write(dir.join("大纲.md"), "---\n题目: 另存测试\n---\n- [第一章](01-绪论.md)\n- [第二章](02-结果.md)\n").unwrap();
    fs::write(dir.join("01-绪论.md"), "# 第一章 绪论\n\n这是第一章的原始正文。").unwrap();
    fs::write(dir.join("02-结果.md"), "# 第二章 结果\n\n这是第二章的原始正文。").unwrap();
}

#[test]
fn reports_saved_as_a_new_version_is_read_back_against_the_last_pristine() {
    let (_tmp, studio, dir) = fixture("reports-saved-as");
    two_chapters(&dir);
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let orig = fs::read(studio.root.join(&v1.path)).unwrap();
    let reading = Document::open(&orig).unwrap().read(&ReadOptions::ALL).unwrap();
    let para = reading.paras.iter().find(|p| p.plain == "这是第二章的原始正文。").unwrap().para;
    // 站主改完「另存为」v2：没有留底，跟 v1 的留底比
    let edited = edit_para_text(&orig, para, "这是第二章", "这是第二章的另存正文。", false);
    fs::write(dir.join(format!("{NAME}-v2.docx")), &edited).unwrap();
    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(2))));

    let rb = readback::run(&studio, NAME, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap();
    assert_eq!(rb.data["version"], 2);
    assert_eq!(rb.data["compared_with"], 1);
    assert!(rb.text.contains("跟 v1 的留底比"), "{}", rb.text);
    let changes = rb.data["text"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["after"], "这是第二章的另存正文。");
    assert_eq!(changes[0]["chapter"], "02-结果.md");

    // 读回以后放行，出 v3；v2 原样留着
    assert_eq!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap().version, 3);
    assert_eq!(fs::read(dir.join(format!("{NAME}-v2.docx"))).unwrap(), edited);
}

#[test]
fn reports_a_saved_copy_keeps_its_paginated_baseline_after_undoing_typeset() {
    for legacy in [false, true] {
        let (tmp, studio, dir) = fixture("reports-borrowed-undo");
        two_chapters(&dir);
        typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
        fs::write(dir.join("01-绪论.md"), "# 第一章 绪论\n\n第一章的新段落。\n\n这是第一章的原始正文。").unwrap();
        let v2 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
        let log_id = log_typeset(&studio, &v2, "Pith", "test-model").unwrap();
        let orig = fs::read(studio.root.join(&v2.path)).unwrap();
        let mut pkg = Package::read(&orig).unwrap();
        let xml = pkg.get_str("word/document.xml").unwrap()
            .replace("这是第一章的原始正文。", "这是第一章的另存正文。")
            .replace("这是第二章的原始正文。", "这是第二章的另存正文。");
        pkg.set("word/document.xml", xml.into_bytes());
        fs::write(dir.join(format!("{NAME}-v3.docx")), pkg.write().unwrap()).unwrap();
        let mut args = readback::ReadbackArgs { version: Some(3), limit: Some(1), ..Default::default() };
        let first = readback::run(&studio, NAME, &args, &Cancel::new()).unwrap();
        assert_eq!(first.data["compared_with"], 2);
        assert_eq!(first.data["text"][0]["chapter"], "01-绪论.md");
        args.after = Some(first.data["next"].as_array().unwrap().first().unwrap().clone());
        if legacy {
            let mut rec = record::load(&dir).unwrap().unwrap();
            rec.get_mut(3).unwrap().pristine_from = None;
            record::save_record(&dir, &rec).unwrap();
        }
        assert!(crate::notes::log_undo(&tmp, &studio, &log_id).unwrap());
        assert!(!studio.root.join(&v2.path).exists());
        let following = readback::run(&studio, NAME, &args, &Cancel::new()).unwrap();
        assert_eq!(following.data["compared_with"], 2);
        assert_eq!(following.data["text"][0]["after"], "这是第二章的另存正文。");
        assert_eq!(following.data["text"][0]["chapter"], "02-结果.md");
        args.after = None;
        assert_eq!(readback::run(&studio, NAME, &args, &Cancel::new()).unwrap().data["compared_with"], 2);
    }
}

#[test]
fn reports_unreadable_latest_word_is_returned_as_edited() {
    let (_tmp, studio, _dir) = fixture("reports-unreadable");
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    fs::write(studio.root.join(&v1.path), b"saved by another app").unwrap();
    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(1))));
    // 读回说清原因
    let err = readback::run(&studio, NAME, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap_err();
    assert!(matches!(err, Rejected::Refused(_)), "{err:?}");
}

#[test]
fn reports_typeset_can_be_undone_only_while_the_word_is_untouched() {
    let (tmp, studio, dir) = fixture("reports-undo-typeset");
    typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let v2 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let id = log_typeset(&studio, &v2, "Pith", "test-model").unwrap();
    let file = format!("{NAME}-v2.docx");
    assert!(crate::notes::log_undo(&tmp, &studio, &id).unwrap());
    assert!(!dir.join(&file).exists());
    assert!(!dir.join(".pith/pristine").join(&file).exists());
    assert!(tmp.join("Trash").read_dir().unwrap().count() == 1);
    let rec = record::load(&dir).unwrap().unwrap();
    assert!(rec.get(2).is_none() && rec.get(1).is_some());
    // 撤过的不再撤；版号不再用
    assert!(!crate::notes::log_undo(&tmp, &studio, &id).unwrap());
    let v3 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert_eq!(v3.version, 3);

    // 站主动过的不删，交回原因
    let id = log_typeset(&studio, &v3, "Pith", "test-model").unwrap();
    let path = studio.root.join(&v3.path);
    let mut bytes = fs::read(&path).unwrap();
    bytes.extend_from_slice(b"\0");
    fs::write(&path, &bytes).unwrap();
    let err = crate::notes::log_undo(&tmp, &studio, &id).unwrap_err();
    assert!(err.contains(&v3.path), "{err}");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(record::load(&dir).unwrap().unwrap().get(3).is_some());
}

/// 排好了但 Studio 日志记不下（撤不了）：刚发布的这一版撤回（Word 进废纸篓、留底和记录删掉），报失败；版号不再用
#[test]
fn reports_typeset_is_withdrawn_when_the_undo_log_cannot_be_written() {
    let (tmp, studio, dir) = fixture("reports-typeset-log-fails");
    let err = typeset_logged(&tmp, &studio, &DataScope::studio_only(&studio), NAME, TEMPLATE, &Cancel::new(), |_| Err("磁盘满".into())).unwrap_err();
    let Rejected::Failed(message) = err else { panic!("{err:?}") };
    assert!(message.contains("v1") && message.contains("磁盘满") && message.contains("已撤回"), "{message}");
    let file = format!("{NAME}-v1.docx");
    assert!(!dir.join(&file).exists());
    assert!(!dir.join(".pith/pristine").join(&file).exists());
    assert_eq!(tmp.join("Trash").read_dir().unwrap().count(), 1);
    assert!(record::load(&dir).unwrap().unwrap_or_default().get(1).is_none());
    // 记得下：交回日志编号，日志能撤
    let (out, id) = typeset_logged(&tmp, &studio, &DataScope::studio_only(&studio), NAME, TEMPLATE, &Cancel::new(), |out| log_typeset(&studio, out, "Pith", "test-model")).unwrap();
    assert_eq!(out.version, 2, "撤回的版号不再用");
    assert!(studio.root.join(&out.path).is_file());
    assert!(crate::notes::log_undo(&tmp, &studio, &id).unwrap());
    assert!(!studio.root.join(&out.path).exists());
}

/// 撤版时 Word 挪不进废纸篓：报告记录改回原样（读回状态、章段号都在），Word 留着；能挪了再撤照常
#[test]
fn reports_undo_keeps_the_record_when_the_word_cannot_be_trashed() {
    let (tmp, studio, dir) = fixture("reports-undo-trash-fails");
    typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let v2 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let id = log_typeset(&studio, &v2, "Pith", "test-model").unwrap();
    let record_file = dir.join(".pith/record.json");
    let before = fs::read(&record_file).unwrap();
    // 废纸篓的位置被一个文件占着：建不了
    fs::write(tmp.join("Trash"), b"").unwrap();
    assert!(crate::notes::log_undo(&tmp, &studio, &id).is_err());
    assert!(studio.root.join(&v2.path).is_file());
    assert_eq!(fs::read(&record_file).unwrap(), before, "记录改回原样");
    assert!(record::load(&dir).unwrap().unwrap().get(2).is_some_and(|e| !e.chapter_ranges.is_empty()));
    fs::remove_file(tmp.join("Trash")).unwrap();
    assert!(crate::notes::log_undo(&tmp, &studio, &id).unwrap());
    assert!(!studio.root.join(&v2.path).exists());
    assert!(record::load(&dir).unwrap().unwrap().get(2).is_none());
}

#[test]
fn reports_reject_malformed_citations_bibliographies_and_html() {
    let (_tmp, studio, dir) = fixture("reports-malformed");
    let chapter = dir.join("01.md");
    fs::write(dir.join("参考文献.md"), "[@a] 文献甲。\n").unwrap();
    // 写错的引用带行号退回，不原样排进 Word
    for (text, line) in [("引 [@smith 2020]。", 1), ("正文。\n\n引 [@a; b]。", 3), ("引 [@ a]。", 1)] {
        fs::write(&chapter, format!("{text}\n\n再引 [@a]。")).unwrap();
        let issues = problems(&studio, TEMPLATE);
        assert_eq!(issues.iter().map(|p| (p.line, p.kind)).collect::<Vec<_>>(), [(line, "cite")], "{issues:?}");
        no_output(&dir);
    }
    // HTML 块、行内 HTML、注释都退回；<br> 放行
    fs::write(&chapter, "<!-- 待补 -->\n\n上标 <sup>2</sup>，换行<br>这里 [@a]。\n\n<div>\n块\n</div>\n").unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!(issues.iter().map(|p| (p.line, p.kind)).collect::<Vec<_>>(),
        [(1, "layout"), (3, "layout"), (3, "layout"), (5, "layout")], "{issues:?}");
    // 参考文献写成普通编号列表：一条也认不出，退回
    fs::write(&chapter, "正文。").unwrap();
    fs::write(dir.join("参考文献.md"), "# 参考文献\n\n1. 作者甲. 标题[M]. 2025.\n2. 作者乙. 标题[J]. 2024.\n").unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!(issues.iter().map(|p| (p.file.as_str(), p.line, p.kind)).collect::<Vec<_>>(), [("参考文献.md", 3, "cite")], "{issues:?}");
    // 键写错的著录也退回
    fs::write(dir.join("参考文献.md"), "[@a b] 文献甲。\n\n[@c] 文献丙。\n").unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!(issues.iter().map(|p| (p.file.as_str(), p.line, p.kind)).collect::<Vec<_>>(), [("参考文献.md", 1, "cite")], "{issues:?}");
}

#[test]
fn reports_dollar_prices_stay_text() {
    let (_tmp, studio, dir) = fixture("reports-dollars");
    fs::write(dir.join("01.md"), "# 价格\n\n每千次 $3/$5，另一家 $2 到 $4。").unwrap();
    let out = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let doc = Document::open(&fs::read(studio.root.join(out.path)).unwrap()).unwrap();
    let text = doc.text().unwrap();
    assert!(text.contains("每千次 $3/$5，另一家 $2 到 $4。"), "{text}");
}

/// 正文里每段的纯文字（只看 w:t）
fn para_plain(p: &engine_word::xml::El) -> String {
    p.els().filter(|e| e.local() == "r")
        .flat_map(|r| r.els().filter(|e| e.local() == "t"))
        .flat_map(|t| t.children.iter())
        .filter_map(|n| match n { engine_word::xml::Node::Raw(s) => Some(s.as_str()), _ => None })
        .collect()
}

/// 删掉 `drop` 这几段，在 `before` 那段前面插一段 `text`（照着 `before` 的样子）
fn restructure(bytes: &[u8], drop: &[&str], before: &str, text: &str) -> Vec<u8> {
    use engine_word::xml::Node;
    let mut pkg = Package::read(bytes).unwrap();
    let xml = pkg.get_str("word/document.xml").unwrap();
    let mut doc = engine_word::xml::parse(&xml).unwrap();
    let body = doc.root.els_mut().find(|e| e.local() == "body").unwrap();
    body.children.retain(|n| !matches!(n, Node::El(p) if p.local() == "p" && drop.contains(&para_plain(p).as_str())));
    let at = body.children.iter().position(|n| matches!(n, Node::El(p) if p.local() == "p" && para_plain(p) == before)).unwrap();
    let Node::El(mut new) = body.children[at].clone() else { unreachable!() };
    drop_rest(&mut new);
    let run = new.els_mut().find(|e| e.local() == "r").unwrap();
    run.els_mut().find(|e| e.local() == "t").unwrap().children = vec![Node::Raw(text.into())];
    body.children.insert(at, Node::El(new));
    pkg.set("word/document.xml", doc.to_xml().into_bytes());
    pkg.write().unwrap()
}

/// 只留第一个 run
fn drop_rest(p: &mut engine_word::xml::El) {
    use engine_word::xml::Node;
    let mut seen = false;
    p.children.retain(|n| match n {
        Node::El(e) if e.local() == "r" => !std::mem::replace(&mut seen, true),
        _ => true,
    });
}

/// 修订模式下删掉第一章几段、在第二章开头插一段：引擎给新增段的段号和留底锚点同一套，新增那段标第二章
#[test]
fn reports_readback_places_a_tracked_insertion_after_tracked_deletions() {
    let (_tmp, studio, dir) = fixture("reports-tracked-move");
    fs::write(dir.join("大纲.md"), "---\n题目: 修订定章\n---\n- [第一章](01-绪论.md)\n- [第二章](02-结果.md)\n").unwrap();
    fs::write(dir.join("01-绪论.md"), "# 第一章 绪论\n\n第一章甲段。\n\n第一章乙段。\n\n第一章丙段。\n\n第一章丁段。\n\n第一章戊段。").unwrap();
    fs::write(dir.join("02-结果.md"), "# 第二章 结果\n\n第二章原始正文。").unwrap();
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let path = studio.root.join(&v1.path);
    let orig = fs::read(&path).unwrap();
    let changed = restructure(&orig, &["第一章乙段。", "第一章丙段。", "第一章丁段。"], "第二章原始正文。", "第二章新插的一段。");
    let opts = engine_word::compare::Options { track_formats: false, author: "Elen".into(), date: "2026-12-16T08:00:00Z".into() };
    let tracked = engine_word::compare::run(&Document::open(&orig).unwrap(), &Document::open(&changed).unwrap(), &opts).unwrap();
    assert!(tracked.revisions > 0);
    fs::write(&path, &tracked.bytes).unwrap();

    let rb = readback::run(&studio, NAME, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap();
    let added = rb.data["text"].as_array().unwrap().iter()
        .find(|item| item["kind"] == "added" && item["after"].as_str().is_some_and(|s| s.contains("新插")))
        .unwrap_or_else(|| panic!("{:#}", rb.data["text"]));
    assert_eq!(added["chapter"], "02-结果.md", "{added:#}");
}

#[test]
fn reports_readback_maps_title_edits_to_the_outline() {
    let (_tmp, studio, dir) = fixture("reports-title-edit");
    two_chapters(&dir);
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let path = studio.root.join(&v1.path);
    let orig = fs::read(&path).unwrap();
    let reading = Document::open(&orig).unwrap().read(&ReadOptions::ALL).unwrap();
    let title = reading.paras.iter().find(|p| p.plain == "另存测试").unwrap().para;
    fs::write(&path, edit_para_text(&orig, title, "另存", "另存测试改题", false)).unwrap();
    let rb = readback::run(&studio, NAME, &readback::ReadbackArgs::default(), &Cancel::new()).unwrap();
    let changes = rb.data["text"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0]["chapter"], "大纲.md");
}

#[test]
fn reports_number_citations_in_captions_and_reject_wiki_links_there() {
    let (_tmp, studio, dir) = fixture("reports-captions");
    fs::create_dir(dir.join("images")).unwrap();
    fs::write(dir.join("images/a.png"), engine_word::samples::png_image(40, 20, None)).unwrap();
    fs::write(dir.join("参考文献.md"), "[@a] 文献甲。\n").unwrap();
    fs::write(dir.join("01.md"), "# 图\n\n![图一 取自 [[Notes/某篇]]](images/a.png)\n").unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!(issues.iter().map(|p| (p.line, p.kind)).collect::<Vec<_>>(), [(3, "link")], "{issues:?}");
    fs::write(dir.join("参考文献.md"), "[@a] 文献甲，见 [[Notes/某篇]]。\n").unwrap();
    fs::write(dir.join("01.md"), "# 图\n\n![图一 取样 [@a]](images/a.png)\n").unwrap();
    let issues = problems(&studio, TEMPLATE);
    assert_eq!(issues.iter().map(|p| (p.file.as_str(), p.kind)).collect::<Vec<_>>(), [("参考文献.md", "link")], "{issues:?}");
    // 只在图题里引用的那条照样编号，不报「未被引用」
    fs::write(dir.join("参考文献.md"), "[@a] 文献甲。\n").unwrap();
    let out = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    assert!(out.notices.is_empty(), "{:?}", out.notices);
    let text = Document::open(&fs::read(studio.root.join(out.path)).unwrap()).unwrap().text().unwrap();
    assert!(text.contains("图一 取样[1]"), "{text}");
}

#[test]
fn reports_gate_detects_table_width_and_picture_size() {
    let (_tmp, studio, dir) = fixture("reports-layout-gate");
    fs::create_dir(dir.join("images")).unwrap();
    fs::write(dir.join("images/a.png"), engine_word::samples::png_image(400, 200, None)).unwrap();
    fs::write(dir.join("01.md"), "# 章节\n\n| 甲 | 乙 |\n| --- | --- |\n| 1 | 2 |\n\n![图片](images/a.png)").unwrap();
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let path = studio.root.join(v1.path);
    let original = fs::read(&path).unwrap();
    let digits = regex::Regex::new(r#"\d+"#).unwrap();
    for pattern in [r#"<w:gridCol w:w="\d+""#, r#"<wp:extent cx="\d+""#] {
        let mut pkg = Package::read(&original).unwrap();
        let xml = pkg.get_str("word/document.xml").unwrap();
        let re = regex::Regex::new(pattern).unwrap();
        let found = re.find(&xml).unwrap();
        let changed = digits.replace(found.as_str(), "123456");
        let modified = xml.replacen(found.as_str(), &changed, 1);
        pkg.set("word/document.xml", modified.into_bytes());
        let edited = pkg.write().unwrap();
        fs::write(&path, &edited).unwrap();
        // 旧记录把站主改过的文件误记成原样。
        let mut rec = record::load(&dir).unwrap().unwrap();
        rec.get_mut(1).unwrap().sha256 = zotero_import::util::sha256_hex(&edited);
        record::save_record(&dir, &rec).unwrap();
        assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(1))), "{pattern}");
        assert!(!record::retire(&_tmp, &dir, path.file_name().unwrap().to_str().unwrap(), 1).unwrap());
        assert_eq!(fs::read(&path).unwrap(), edited);
    }
}

#[test]
fn reports_gate_waits_for_twenty_one_changes_and_remembers_file_sha() {
    let (_tmp, studio, dir) = fixture("reports-readback-21");
    let text = (1..=21).map(|n| format!("第 {n} 段原文。")).collect::<Vec<_>>().join("\n\n");
    fs::write(dir.join("01.md"), format!("# 抽样\n\n{text}")).unwrap();
    let v1 = typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap();
    let path = studio.root.join(v1.path);
    let mut pkg = Package::read(&fs::read(&path).unwrap()).unwrap();
    let xml = pkg.get_str("word/document.xml").unwrap().replace("段原文。", "段修订。");
    pkg.set("word/document.xml", xml.into_bytes());
    let edited = pkg.write().unwrap();
    fs::write(&path, &edited).unwrap();
    // 已有旧指纹的记录也要重新读回。
    let mut rec = record::load(&dir).unwrap().unwrap();
    rec.get_mut(1).unwrap().read_back = Some(engine_word::readback::fingerprint(&Document::open(&edited).unwrap(), &Cancel::new()).unwrap().value);
    record::save_record(&dir, &rec).unwrap();
    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(1))));
    let mut out = readback::run(&studio, NAME, &readback::ReadbackArgs { limit: Some(20), ..Default::default() }, &Cancel::new()).unwrap();
    assert_eq!(out.data["text"].as_array().unwrap().len(), 20);
    assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(1))));
    while let Some(after) = out.data["next"].as_array().unwrap().first().cloned() {
        let args = readback::ReadbackArgs { limit: Some(20), after: Some(after), ..Default::default() };
        assert!(readback::read(&studio, &DataScope::studio_only(&studio), NAME, &args, &Cancel::default(), || false).is_err());
        assert!(matches!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()), Err(Rejected::Edited(1))));
        out = readback::run(&studio, NAME, &args, &Cancel::new()).unwrap();
    }
    let rec = record::load(&dir).unwrap().unwrap();
    assert_eq!(rec.get(1).unwrap().read_back, Some(zotero_import::util::sha256_hex(&edited)));
    assert_eq!(typeset(&studio, NAME, TEMPLATE, &Cancel::new()).unwrap().version, 2);
}

/// 坏记录另存的那份是指向别处（Decks 成品、记录）的软链接或硬链接：只换掉这个名字，链接指的文件原样
#[test]
fn broken_record_backup_never_writes_through_links() {
    use std::os::unix::fs::MetadataExt;
    let tmp = temp_dir("report-bad-link");
    let dir = tmp.join("R");
    fs::create_dir_all(dir.join(".pith")).unwrap();
    fs::write(dir.join(".pith/record.json"), b"{broken").unwrap();
    let victim = tmp.join("A-v1.pptx");
    let bad = dir.join(".pith/record.json.bad");
    fs::write(&victim, b"deck").unwrap();
    std::os::unix::fs::symlink(&victim, &bad).unwrap();
    assert!(record::load(&dir).unwrap().is_none());
    assert_eq!(fs::read(&victim).unwrap(), b"deck");
    assert!(fs::symlink_metadata(&bad).unwrap().is_file());
    assert_eq!(fs::read(&bad).unwrap(), b"{broken");
    fs::remove_file(&bad).unwrap();
    fs::hard_link(&victim, &bad).unwrap();
    assert!(record::load(&dir).unwrap().is_none());
    assert_eq!(fs::read(&victim).unwrap(), b"deck");
    assert_eq!(fs::read(&bad).unwrap(), b"{broken");
    assert_eq!(fs::metadata(&victim).unwrap().nlink(), 1);
}

/// 这个线程用掉的 CPU 时间：别的测试占着机器时不算在内。被测的要全在本线程里算
pub(super) fn cpu() -> std::time::Duration {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY：只往 `t` 里写
    assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) }, 0);
    std::time::Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}
