//! 导图：新建撞名、存（键的先后原样、内容不对退回、别处改过退回）、日志能撤、改名删掉、图片、索引只认 content.json。

use super::*;
use crate::db::tests::temp_dir;
use crate::notes::{log_list, log_undo};
use crate::project::undo;

const SHEET: &str = r#"[{"id":"s1","class":"sheet","title":"画布 1","rootTopic":{"id":"r1","class":"topic","title":"分工","structureClass":"org.xmind.ui.logic.right","children":{"attached":[{"id":"t1","title":"市场范围 [P3]","zz":1}]}},"extra":{"b":1,"a":2}}]"#;

/// 交回的临时目录要留着：它一走，整个目录就删了
fn setup(name: &str) -> (crate::db::tests::TempDir, PathBuf, Studio) {
    let dir = temp_dir(name);
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    fs::create_dir_all(dir.join("data")).unwrap();
    {
        let data = dir.join("data");
        (dir, data, studio)
    }
}

#[test]
fn create_save_keeps_text_and_rejects_bad_or_stale() {
    let (_tmp, data, studio) = setup("maps-save");
    let a = create(&data, &studio, "国富论", SHEET).unwrap();
    let b = create(&data, &studio, "国富论", SHEET).unwrap();
    assert_eq!((a.name.as_str(), b.name.as_str()), ("国富论", "国富论 2"));
    assert!(create(&data, &studio, "../x", SHEET).is_err());
    assert!(create(&data, &studio, ".hidden", SHEET).is_err());
    assert!(create(&data, &studio, "坏的", "{}").is_err());
    assert!(create(&data, &studio, "坏的", r#"[{"id":"s"}]"#).is_err());

    let next = SHEET.replace("市场范围", "分工的限制");
    let stamp = save(&data, &studio, "国富论", &next, &a.stamp).unwrap();
    let doc = read(&studio, "国富论").unwrap();
    assert_eq!(doc.content, next, "前端交来的文字原样落盘，键的先后不动");
    assert_eq!(doc.stamp, stamp);
    // 拿旧 stamp 再存：别处改过，退回
    assert!(
        save(&data, &studio, "国富论", SHEET, &a.stamp)
            .unwrap_err()
            .contains("别处改过")
    );
    // 内容不变：不写、stamp 不变
    assert_eq!(
        save(&data, &studio, "国富论", &next, &stamp).unwrap(),
        stamp
    );

    let names: Vec<_> = list(&studio)
        .unwrap()
        .into_iter()
        .map(|m| (m.name, m.title))
        .collect();
    assert!(names.contains(&("国富论".into(), "分工".into())));
    assert_eq!(names.len(), 2);
}

#[test]
fn saves_are_logged_and_undoable() {
    if !undo::git_for_tests() {
        return;
    }
    let (_tmp, data, studio) = setup("maps-undo");
    let a = create(&data, &studio, "导图", SHEET).unwrap();
    let next = SHEET.replace("分工", "分工和市场");
    save(&data, &studio, "导图", &next, &a.stamp).unwrap();
    let rows = log_list(&studio, 10).unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| (r.entry.action.as_str(), r.entry.kind.as_str()))
            .collect::<Vec<_>>(),
        [("edit", "map"), ("create", "map")]
    );
    assert_eq!(rows[0].entry.path, "Maps/导图/content.json");
    assert!(rows[0].can_undo);
    log_undo(&data, &studio, &rows[0].entry.id).unwrap();
    assert_eq!(read(&studio, "导图").unwrap().content, SHEET);
}

#[test]
fn rename_remove_and_images() {
    let (_tmp, data, studio) = setup("maps-files");
    create(&data, &studio, "甲", SHEET).unwrap();
    create(&data, &studio, "乙", SHEET).unwrap();
    assert!(
        rename(&data, &studio, "甲", "乙")
            .unwrap_err()
            .contains("已经有")
    );
    assert_eq!(rename(&data, &studio, "甲", " 丙 ").unwrap(), "丙");
    assert!(read(&studio, "甲").is_err());
    assert_eq!(read(&studio, "丙").unwrap().content, SHEET);

    let png = b"\x89PNG\r\n\x1a\nfake";
    let src = put_image(&studio, "丙", png, "PNG").unwrap();
    assert!(src.starts_with("xap:resources/") && src.ends_with(".png"));
    assert_eq!(
        put_image(&studio, "丙", png, "png").unwrap(),
        src,
        "同一张只存一份"
    );
    assert!(put_image(&studio, "丙", png, "svg").is_err());
    assert!(put_image(&studio, "没有", png, "png").is_err());
    let file = src.trim_start_matches("xap:resources/");
    let (path, ext) = image_path(&studio, "丙", file).unwrap();
    assert_eq!(
        (fs::read(path).unwrap().as_slice(), ext.as_str()),
        (&png[..], "png")
    );
    assert!(image_path(&studio, "丙", "../content.json").is_none());
    assert!(image_path(&studio, "../x", file).is_none());

    remove(&data, &studio, "丙").unwrap();
    assert!(!studio.root.join("Maps/丙").exists());
    assert!(
        data.join("Trash").read_dir().unwrap().next().is_some(),
        "放进了（测试用的）废纸篓"
    );
    let actions: Vec<_> = log_list(&studio, 10)
        .unwrap()
        .into_iter()
        .map(|r| r.entry.action)
        .collect();
    assert_eq!(actions[..2], ["delete".to_string(), "rename".to_string()]);
}

#[test]
fn index_reads_content_json_only() {
    let (_tmp, data, studio) = setup("maps-index");
    create(&data, &studio, "分工", SHEET).unwrap();
    fs::write(
        studio.root.join("Maps/分工/metadata.json"),
        r#"{"creator":{"name":"XMind"}}"#,
    )
    .unwrap();
    assert_eq!(
        crate::studio_index::kind("Maps/分工/content.json"),
        Some("map")
    );
    assert_eq!(crate::studio_index::kind("Maps/分工/metadata.json"), None);
    assert_eq!(crate::studio_index::kind("Maps/单个.json"), Some("map"));
    let c = crate::studio_index::open(&data).unwrap();
    crate::studio_index::sync(&c, &studio, &["Maps".into()], false, false).unwrap();
    let (title, kind): (String, String) = c
        .query_row(
            "SELECT title, kind FROM search.studio_files WHERE path = 'Maps/分工/content.json'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((title.as_str(), kind.as_str()), ("分工", "map"));
    let n: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM search.studio_files WHERE path LIKE 'Maps/%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
    let body: String = c.query_row("SELECT raw FROM search.studio_fts f JOIN search.studio_files s ON s.rowid = f.rowid WHERE s.path = 'Maps/分工/content.json'", [], |r| r.get(0)).unwrap();
    assert!(body.contains("市场范围 [P3]") && !body.contains("org.xmind") && !body.contains("r1"));
    // 第 8 期：主题挂的原文编号（pith.refs）也成脉里的线
    let next = SHEET.replace(r#""zz":1"#, r#""zz":1,"pith":{"refs":["P41","x"]}"#);
    let stamp = read(&studio, "分工").unwrap().stamp;
    save(&data, &studio, "分工", &next, &stamp).unwrap();
    crate::studio_index::sync(&c, &studio, &["Maps".into()], false, false).unwrap();
    let mut cites: Vec<String> = c
        .prepare("SELECT target FROM search.studio_links WHERE path = 'Maps/分工/content.json' AND kind = 'cite' ORDER BY target")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    cites.sort();
    assert_eq!(cites, ["P3", "P41"]);
}

#[test]
fn saves_within_an_hour_count_as_one_edit() {
    let (_tmp, data, studio) = setup("maps-edits");
    let mut doc = create(&data, &studio, "图", SHEET).unwrap();
    for i in 0..3 {
        let next = SHEET.replace("分工", &format!("分工{i}"));
        doc.stamp = save(&data, &studio, "图", &next, &doc.stamp).unwrap();
    }
    let folders = ["Maps/图".to_string()].into_iter().collect();
    // 新建一次，三次存在同一个小时里算一次（跨点的小时边界时最多两次）
    let n = crate::graph::folder_edits(&studio, &folders)["Maps/图"];
    assert!((2..=3).contains(&n), "{n}");
}

// ---- .xmind 导入导出（3.2.0 第 7 期） ----

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write as _;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default();
    for (name, bytes) in entries {
        z.start_file(*name, opt).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn unzip(bytes: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    use std::io::Read as _;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..z.len())
        .filter_map(|i| {
            let mut e = z.by_index(i).unwrap();
            (!e.is_dir()).then(|| {
                let mut b = Vec::new();
                e.read_to_end(&mut b).unwrap();
                (e.name().unwrap().to_string(), b)
            })
        })
        .collect()
}

const ZEN: &str = r#"[{"id":"s1","class":"sheet","title":"画布","rootTopic":{"id":"r","class":"topic","title":"根","structureClass":"org.xmind.ui.fishbone.leftHeaded","children":{"attached":[{"id":"a","title":"甲","image":{"src":"xap:resources/aa.svg"},"boundaries":[{"id":"b","range":"(0,0)"}]},{"id":"c","title":"乙","summaries":[{"id":"m","range":"(0,1)","topicId":"z"}]}],"summary":[{"id":"z","title":"概"}]},"zz":{"keep":true}},"relationships":[{"id":"r1","end1Id":"a","end2Id":"c"}],"theme":{"x":1}}]"#;
const MANIFEST: &str = r#"{"file-entries":{"content.json":{},"metadata.json":{},"resources/aa.svg":{},"Thumbnails/thumbnail.png":{}}}"#;

fn zen_file(dir: &Path, name: &str) -> PathBuf {
    let bytes = zip_of(&[
        ("content.json", ZEN.as_bytes()),
        ("metadata.json", br#"{"creator":{"name":"Vana"}}"#),
        (
            "resources/aa.svg",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
        ),
        ("Thumbnails/thumbnail.png", b"png"),
        ("manifest.json", MANIFEST.as_bytes()),
        ("content.xml", b"<xmap-content/>"),
        ("extra/unknown.bin", b"\x00\x01"),
        ("../evil.txt", b"no"),
        ("__MACOSX/._x", b"no"),
    ]);
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn xmind_import_keeps_every_file_and_exports_the_same_package() {
    let (_tmp, data, studio) = setup("maps-xmind-zen");
    let src = zen_file(data.parent().unwrap(), "鱼骨.xmind");
    let before = fs::read(&src).unwrap();
    let rows = package::import(
        &data,
        &studio,
        &[src.clone(), src.clone(), data.join("没有.xmind")],
    );
    assert_eq!(fs::read(&src).unwrap(), before, "原文件只读");
    assert_eq!(rows[0].name.as_deref(), Some("鱼骨"));
    assert_eq!(rows[1].name.as_deref(), Some("鱼骨 2"), "撞名加「 2」");
    assert!(
        rows[2].error.is_some() && rows[2].name.is_none(),
        "出错的那张写错误、不挡别的"
    );
    let r = &rows[0];
    assert_eq!(
        (
            r.sheets,
            r.topics,
            r.images,
            r.relationships,
            r.summaries,
            r.boundaries
        ),
        (1, 4, 1, 1, 1, 1)
    );
    assert!(r.missing.is_empty());

    let folder = studio.root.join("Maps/鱼骨");
    assert_eq!(
        fs::read_to_string(folder.join("content.json")).unwrap(),
        ZEN,
        "正本一字不改"
    );
    assert!(
        folder.join("extra/unknown.bin").is_file() && folder.join("content.xml").is_file(),
        "认不得的文件也带着"
    );
    assert!(
        !studio.root.join("evil.txt").exists()
            && !studio.root.join("Maps/evil.txt").exists()
            && !folder.join("__MACOSX").exists()
    );
    assert!(
        fs::read_dir(studio.root.join("Maps"))
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().starts_with(".import")),
        "暂存文件夹不留"
    );
    // 进日志、进索引（脉上一个点）
    let log = log_list(&studio, 10).unwrap();
    assert!(
        log.iter().any(|e| e.entry.kind == "map"
            && e.entry.action == "import"
            && e.entry.title == "鱼骨")
    );
    assert_eq!(
        image_path(&studio, "鱼骨", "aa.svg")
            .map(|(_, e)| e)
            .as_deref(),
        Some("svg"),
        "XMind 的 svg 图也能显示"
    );

    // 原样导出：每个文件逐字节一样（目录项、隐藏文件、出包的路径不算）
    let out = data.join("out.xmind");
    package::export(&studio, "鱼骨", "xmind", &out, 0).unwrap();
    let mut want = unzip(&before);
    want.retain(|k, _| !k.starts_with("..") && !k.starts_with("__MACOSX"));
    assert_eq!(unzip(&fs::read(&out).unwrap()), want);

    // 加了一张图：manifest 只在末尾补那一项，别的不动
    let file = put_image(&studio, "鱼骨", b"\x89PNG", "png").unwrap();
    package::export(&studio, "鱼骨", "xmind", &out, 0).unwrap();
    let got = unzip(&fs::read(&out).unwrap());
    let manifest = String::from_utf8(got["manifest.json"].clone()).unwrap();
    let added = file.trim_start_matches("xap:");
    assert_eq!(
        manifest,
        MANIFEST.replace("{}}}", &format!("{{}},\"{added}\":{{}}}}}}"))
    );
    assert!(got.contains_key(added));
}

#[test]
fn xmind_export_writes_metadata_and_manifest_for_maps_made_in_pith() {
    let (_tmp, data, studio) = setup("maps-xmind-new");
    create(&data, &studio, "新图", SHEET).unwrap();
    put_image(&studio, "新图", b"gif", "gif").unwrap();
    let bytes = package::pack_xmind(&studio.root.join("Maps/新图")).unwrap();
    let got = unzip(&bytes);
    assert_eq!(
        String::from_utf8(got["content.json"].clone()).unwrap(),
        SHEET
    );
    let manifest: serde_json::Value = serde_json::from_slice(&got["manifest.json"]).unwrap();
    let entries = manifest["file-entries"].as_object().unwrap();
    assert!(
        entries.contains_key("content.json")
            && entries.contains_key("metadata.json")
            && entries.keys().any(|k| k.starts_with("resources/"))
    );
    let meta: serde_json::Value = serde_json::from_slice(&got["metadata.json"]).unwrap();
    assert_eq!(meta["creator"]["name"], "Pith");
    // 不认得的格式、不在的导图
    assert!(package::export(&studio, "新图", "pdf", &data.join("x.pdf"), 0).is_err());
    assert!(package::export(&studio, "没有", "xmind", &data.join("x.xmind"), 0).is_err());
}

const XMIND8: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<xmap-content xmlns="urn:xmind:xmap:xmlns:content:2.0" xmlns:fo="http://www.w3.org/1999/XSL/Format" xmlns:svg="http://www.w3.org/2000/svg" xmlns:xhtml="http://www.w3.org/1999/xhtml" xmlns:xlink="http://www.w3.org/1999/xlink" version="2.0">
<sheet id="s8"><topic id="root" structure-class="org.xmind.ui.logic.right"><title>老图</title>
<children><topics type="attached">
  <topic id="t1" branch="folded" style-id="st1" xlink:href="https://example.org"><title>甲 [P3]</title>
    <notes><plain>一段备注</plain><html><xhtml:p>一段备注</xhtml:p></html></notes>
    <marker-refs><marker-ref marker-id="symbol-question"/></marker-refs>
    <labels><label>要查</label></labels>
    <xhtml:img svg:height="40" svg:width="60" xhtml:src="xap:attachments/pic.png"/>
    <children><topics type="attached"><topic id="t3"><title>甲一</title></topic></topics></children>
  </topic>
  <topic id="t2" xlink:href="xap:attachments/doc.pdf"><title>乙</title></topic>
</topics><topics type="detached"><topic id="d1"><title>游离</title><position svg:x="120" svg:y="-40"/></topic></topics>
<topics type="summary"><topic id="sm"><title>概要</title></topic></topics></children>
<boundaries><boundary id="b1" range="(0,1)"><title>框</title></boundary></boundaries>
<summaries><summary id="su" range="(0,1)" topic-ref="sm"/></summaries>
</topic><title>第一页</title>
<relationships><relationship id="rel" end1="t1" end2="t2"><title>因为</title></relationship></relationships></sheet>
</xmap-content>"#;

#[test]
fn xmind8_old_maps_are_converted_and_list_what_did_not_come_over() {
    let (_tmp, data, studio) = setup("maps-xmind8");
    let src = data.parent().unwrap().join("old.xmind");
    fs::write(
        &src,
        zip_of(&[
            ("content.xml", XMIND8.as_bytes()),
            ("styles.xml", b"<xmap-styles/>"),
            ("attachments/pic.png", b"PNGDATA"),
            ("attachments/doc.pdf", b"%PDF"),
            ("META-INF/manifest.xml", b"<m/>"),
        ]),
    )
    .unwrap();
    let rows = package::import(&data, &studio, &[src]);
    let r = &rows[0];
    assert_eq!(r.error, None);
    assert_eq!(
        (
            r.sheets,
            r.topics,
            r.images,
            r.relationships,
            r.summaries,
            r.boundaries
        ),
        (1, 6, 1, 1, 1, 1)
    );
    assert_eq!(
        r.missing,
        vec!["样式（1 个主题）".to_string(), "附件 1 个".to_string()]
    );
    let doc = read(&studio, "old").unwrap();
    let v: serde_json::Value = serde_json::from_str(&doc.content).unwrap();
    let root = &v[0]["rootTopic"];
    assert_eq!(v[0]["title"], "第一页");
    assert_eq!(root["structureClass"], "org.xmind.ui.logic.right");
    let t1 = &root["children"]["attached"][0];
    assert_eq!(
        (
            t1["title"].as_str(),
            t1["branch"].as_str(),
            t1["href"].as_str()
        ),
        (Some("甲 [P3]"), Some("folded"), Some("https://example.org"))
    );
    assert_eq!(t1["notes"]["plain"]["content"], "一段备注");
    assert_eq!(t1["markers"][0]["markerId"], "symbol-question");
    assert_eq!(t1["labels"][0], "要查");
    assert_eq!(
        t1["image"],
        serde_json::json!({ "src": "xap:resources/pic.png", "width": 60.0, "height": 40.0 })
    );
    assert_eq!(t1["children"]["attached"][0]["title"], "甲一");
    assert!(
        root["children"]["attached"][1].get("href").is_none(),
        "附件链接不当网址"
    );
    assert_eq!(
        root["children"]["detached"][0]["position"],
        serde_json::json!({ "x": 120.0, "y": -40.0 })
    );
    assert_eq!(root["children"]["summary"][0]["title"], "概要");
    assert_eq!(root["boundaries"][0]["title"], "框");
    assert_eq!(root["summaries"][0]["topicId"], "sm");
    assert_eq!(
        v[0]["relationships"][0],
        serde_json::json!({ "id": "rel", "end1Id": "t1", "end2Id": "t2", "title": "因为" })
    );
    assert_eq!(
        fs::read(studio.root.join("Maps/old/resources/pic.png")).unwrap(),
        b"PNGDATA"
    );
    assert!(
        !studio.root.join("Maps/old/content.xml").exists(),
        "老图只导入：不带 XMind 8 的文件"
    );
    // 不是导图的包
    let bad = data.parent().unwrap().join("bad.xmind");
    fs::write(&bad, zip_of(&[("readme.txt", b"x")])).unwrap();
    assert!(
        package::import(&data, &studio, &[bad])[0]
            .error
            .as_deref()
            .unwrap()
            .contains("没有导图")
    );
}

#[test]
fn outlines_carry_the_tree_notes_links_and_markers() {
    let (_tmp, data, studio) = setup("maps-outline");
    let content = r#"[{"id":"s","class":"sheet","title":"一","rootTopic":{"id":"r","title":"国富论","notes":{"plain":{"content":"总览"}},"children":{"attached":[{"id":"a","title":"分工 [P3]","markers":[{"markerId":"symbol-question"}],"children":{"attached":[{"id":"b","title":"制针\n工场","href":"https://example.org","labels":["例"],"notes":{"plain":{"content":"十八道工序"}}}]}},{"id":"c","title":"价格 & <交换>","pith":{"refs":["P7","bad"]},"branch":"folded","markers":[{"markerId":"star-purple"}]}],"detached":[{"id":"d","title":"札记"}]}}},{"id":"s2","class":"sheet","title":"二","rootTopic":{"id":"r2","title":"第二张"}}]"#;
    create(&data, &studio, "国富论", content).unwrap();
    let md = data.join("a.md");
    package::export(&studio, "国富论", "md", &md, 0).unwrap();
    assert_eq!(
        fs::read_to_string(&md).unwrap(),
        "# 国富论\n\n> 总览\n\n## ？ 分工 [P3]\n\n- [制针 工场](https://example.org) `例`\n  > 十八道工序\n\n## ★ 价格 & <交换> [P7]\n\n## 札记\n"
    );
    package::export(&studio, "国富论", "md", &md, 1).unwrap();
    assert_eq!(
        fs::read_to_string(&md).unwrap(),
        "# 第二张\n",
        "导的是指定的那张画布"
    );
    let opml = data.join("a.opml");
    package::export(&studio, "国富论", "opml", &opml, 0).unwrap();
    let text = fs::read_to_string(&opml).unwrap();
    roxmltree::Document::parse(&text).unwrap();
    assert!(text.contains(r#"<outline text="价格 &amp; &lt;交换&gt; [P7]" _markers="star-purple"/>"#));
    assert!(
        text.contains(
            r#"<outline text="制针 工场" _note="十八道工序" url="https://example.org"/>"#
        )
    );
    let mm = data.join("a.mm");
    package::export(&studio, "国富论", "mm", &mm, 0).unwrap();
    let text = fs::read_to_string(&mm).unwrap();
    let doc = roxmltree::Document::parse(&text).unwrap();
    let nodes: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name("node"))
        .map(|n| n.attribute("TEXT").unwrap().to_string())
        .collect();
    assert_eq!(
        nodes,
        ["国富论", "分工 [P3]", "制针 工场", "价格 & <交换> [P7]", "札记"]
    );
    assert!(
        text.contains(r#"FOLDED="true""#)
            && text.contains(r#"<icon BUILTIN="help"/>"#)
            && text.contains(r#"POSITION="right""#)
    );
}

/// 站主的真图（`local/xmind/`，不进 Git）：导入再导出，每个文件逐字节一样。手动跑：
/// `cargo test --lib maps::tests::real_xmind_round_trip -- --ignored --nocapture`
#[test]
#[ignore]
fn real_xmind_round_trip() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../local/xmind");
    let (_tmp, data, studio) = setup("maps-real-xmind");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "xmind"))
        .collect();
    files.sort();
    assert!(!files.is_empty());
    let rows = package::import(&data, &studio, &files);
    let (mut topics, mut sheets) = (0, 0);
    for (path, row) in files.iter().zip(&rows) {
        assert_eq!(row.error, None, "{}", row.file);
        assert!(row.missing.is_empty(), "{}", row.file);
        let name = row.name.clone().unwrap();
        let out = data.join(format!("{name}.xmind"));
        package::export(&studio, &name, "xmind", &out, 0).unwrap();
        let mut want = unzip(&fs::read(path).unwrap());
        want.retain(|k, _| !k.ends_with('/'));
        let got = unzip(&fs::read(&out).unwrap());
        assert_eq!(
            got.keys().collect::<Vec<_>>(),
            want.keys().collect::<Vec<_>>(),
            "{name}"
        );
        for (k, v) in &want {
            assert!(got[k] == *v, "{name} 的 {k} 不一样");
        }
        // 第 8 期：保序 JSON 原样读写；每张画布转 Markdown 再原样交回，什么都不变
        let raw = String::from_utf8(want["content.json"].clone()).unwrap();
        let j = ojson::Json::parse(&raw).unwrap();
        assert!(j.dump() == raw, "{name} 的 content.json 读进来再写出去不一样");
        for sheet in j.as_arr().unwrap() {
            let md = markdown::render(sheet);
            let (back, changes) = markdown::merge(sheet, &md).unwrap_or_else(|e| panic!("{name}：{e:?}"));
            assert_eq!(changes, markdown::Changes::default(), "{name}");
            assert!(back == *sheet, "{name}：Markdown 原样交回，画布变了");
        }
        for (i, f) in [("md", "md"), ("opml", "opml"), ("mm", "mm")] {
            package::export(&studio, &name, i, &data.join(format!("{name}.{f}")), 0).unwrap();
        }
        roxmltree::Document::parse(&fs::read_to_string(data.join(format!("{name}.opml"))).unwrap())
            .unwrap();
        roxmltree::Document::parse(&fs::read_to_string(data.join(format!("{name}.mm"))).unwrap())
            .unwrap();
        println!(
            "{name}: {} 张画布、{} 个主题、{} 张图、{} 条联系线、{} 个概要、{} 个外框",
            row.sheets, row.topics, row.images, row.relationships, row.summaries, row.boundaries
        );
        (topics, sheets) = (topics + row.topics, sheets + row.sheets);
    }
    println!("一共 {} 张、{sheets} 张画布、{topics} 个主题", rows.len());
}

// ---------- 第 8 期：Agent 改导图 ----------

/// 带样式、手动位置、游离主题、联系线、概要、外框、图片和标记的一张画布
const RICH: &str = r##"[{"id":"s1","class":"sheet","title":"画布 1","rootTopic":{"id":"root-0001","class":"topic","title":"国富论","structureClass":"org.xmind.ui.logic.right","children":{"attached":[{"id":"a1111111","class":"topic","title":"分工","style":{"id":"st","properties":{"svg:fill":"#F2E8D5"}},"markers":[{"markerId":"star-purple"}],"pith":{"position":{"x":10,"y":20}},"notes":{"plain":{"content":"第一行\n第二行"}},"children":{"attached":[{"id":"b2222222","class":"topic","title":"制针工场","image":{"src":"xap:resources/a.png"}},{"id":"b3333333","class":"topic","title":"效率"}]},"summaries":[{"id":"sum-rec","range":"(0,1)","topicId":"c4444444"}],"boundaries":[{"id":"bd555555","range":"(0,1)","title":"例子"}]},{"id":"a6666666","class":"topic","title":"市场","zz":[1,2]}],"detached":[{"id":"d7777777","class":"topic","title":"札记","position":{"x":-300,"y":40}}],"summary":[]},"zzz":"留着"},"relationships":[{"id":"rel88888","end1Id":"b2222222","end2Id":"a6666666","title":"交换","controlPoints":{"0":{"x":1,"y":2}}}]}]"##;

fn rich() -> ojson::Json {
    // 概要主题放进分工的 children.summary
    let mut j = ojson::Json::parse(RICH).unwrap();
    let root = j.as_arr_mut().unwrap()[0].get_mut("rootTopic").unwrap();
    root.get_mut("children").unwrap().remove("summary");
    let a1 = &mut root.get_mut("children").unwrap().get_mut("attached").unwrap().as_arr_mut().unwrap()[0];
    a1.get_mut("children").unwrap().set("summary", ojson::Json::parse(r#"[{"id":"c4444444","class":"topic","title":"例证"}]"#).unwrap());
    j
}

#[test]
fn markdown_round_trip_keeps_ids_styles_positions_and_relationships() {
    let sheets = rich();
    let sheet = &sheets.as_arr().unwrap()[0];
    let md = markdown::render(sheet);
    assert!(md.starts_with("# 国富论 ^root-0\n"), "{md}");
    for line in ["- 分工 ^a11111\n  > 第一行\n  > 第二行\n", "  - 制针工场 ^b22222", "## 游离\n- 札记 ^d77777", "## 概要\n- ^b22222..^b33333 例证 ^c44444", "## 外框\n- ^b22222..^b33333 例子 ^bd5555", "## 联系线\n- ^b22222 -> ^a66666 交换 ^rel888"] {
        assert!(md.contains(line), "缺「{line}」：\n{md}");
    }
    // 原样交回：一字不变
    let (same, c) = markdown::merge(sheet, &md).unwrap();
    assert_eq!(c, markdown::Changes::default());
    assert_eq!(same, *sheet);

    // 改字、加原文编号、把「效率」挪到「市场」下面、加一个新主题、联系线改成指向「效率」
    let edited = md
        .replace("- 分工 ^a11111", "- 分工和专业化 [P12] ^a11111")
        .replace("  - 效率 ^b33333\n", "")
        .replace("- 市场 ^a66666\n", "- 市场 ^a66666\n  - 效率 ^b33333\n  - 价格\n")
        .replace("## 概要\n- ^b22222..^b33333 例证 ^c44444\n", "")
        .replace("- ^b22222..^b33333 例子 ^bd5555", "- ^b22222 例子 ^bd5555")
        .replace("-> ^a66666 交换", "-> ^b33333 交换");
    let (next, c) = markdown::merge(sheet, &edited).unwrap();
    // 改字 1、外框改成整枝 1、联系线换了一头 1；新加「价格」；挪了「效率」；删了概要主题
    assert_eq!(c, markdown::Changes { added: 1, changed: 3, moved: 1, removed: 1 });
    let text = next.dump();
    // 样式、手动位置、标记、图片、XMind 不认识的字段、联系线的控制点都留着
    for keep in [r##""style":{"id":"st","properties":{"svg:fill":"#F2E8D5"}}"##, r#""pith":{"position":{"x":10,"y":20},"refs":["P12"]}"#, r#""markers":[{"markerId":"star-purple"}]"#, r#""image":{"src":"xap:resources/a.png"}"#, r#""zz":[1,2]"#, r#""zzz":"留着""#, r#""position":{"x":-300,"y":40}"#, r#""controlPoints":{"0":{"x":1,"y":2}}"#, r#""title":"分工和专业化""#] {
        assert!(text.contains(keep), "缺 {keep}：{text}");
    }
    assert!(text.contains(r#""end1Id":"b2222222","end2Id":"b3333333""#), "{text}");
    // 外框整枝、概要连概要主题一起拿掉
    assert!(text.contains(r#""range":"master""#) && !text.contains("c4444444") && !text.contains("summaries"), "{text}");
    let md2 = markdown::render(&next);
    assert!(md2.contains("- 市场 ^a66666\n  - 效率 ^b33333\n  - 价格 ^"), "{md2}");
}

#[test]
fn markdown_errors_come_back_with_line_numbers_and_nothing_changes() {
    let sheets = rich();
    let sheet = &sheets.as_arr().unwrap()[0];
    let bad = "# 国富论 ^root-0\n- 分工 ^nope00\n- 市场 ^a66666\n- 又一个 ^a66666\n## 联系线\n- ^a66666 -> ^gone00\n## 杂项\n";
    let errors = markdown::merge(sheet, bad).unwrap_err();
    assert!(errors.iter().any(|e| e.starts_with("第 7 行") && e.contains("杂项")), "{errors:?}");
    let errors = markdown::merge(sheet, &bad.replace("## 杂项\n", "")).unwrap_err();
    assert!(errors.iter().any(|e| e.starts_with("第 2 行") && e.contains("^nope00")), "{errors:?}");
    assert!(errors.iter().any(|e| e.starts_with("第 4 行") && e.contains("两次")), "{errors:?}");
    assert!(errors.iter().any(|e| e.starts_with("第 6 行") && e.contains("^gone00")), "{errors:?}");
}

#[test]
fn json_patch_rejects_the_whole_list_and_returns_the_bad_op() {
    let sheets = rich();
    let sheet = &sheets.as_arr().unwrap()[0];
    let ops: Vec<serde_json::Value> = serde_json::from_str(r##"[
        {"op":"set","topic":"a11111","field":"style.fo:font-size","value":18},
        {"op":"set","topic":"a11111","field":"class","value":"x"},
        {"op":"add","topic":"a66666","value":{"title":"价格"}},
        {"op":"set","topic":"b22222","field":"style.svg:fill","value":"red"}
    ]"##).unwrap();
    let errors = patch::apply(sheet, &ops).unwrap_err();
    assert_eq!(errors.iter().map(|e| e.index).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(errors[0].op, ops[1]);
    assert!(errors[0].reason.contains("不能改 `class`"), "{}", errors[0].reason);

    let good: Vec<serde_json::Value> = serde_json::from_str(r##"[
        {"op":"set","topic":"a11111","field":"style.fo:font-size","value":18},
        {"op":"add","topic":"a66666","id":"price1","value":{"title":"价格","refs":["P3"]}},
        {"op":"move","topic":"b33333","to":"a66666","index":0},
        {"op":"link","topic":"price1","to":"b22222","title":"成本"},
        {"op":"set","topic":"d77777","field":"position","value":{"x":5,"y":6}},
        {"op":"move","topic":"d77777","to":"a66666"},
        {"op":"remove","topic":"rel888"},
        {"op":"set","topic":"root-0","field":"structure","value":"org.xmind.ui.map.unbalanced"}
    ]"##).unwrap();
    let next = patch::apply(sheet, &good).unwrap();
    let text = next.dump();
    for want in [r#""fo:font-size":"18pt""#, r#""title":"价格","pith":{"refs":["P3"]}"#, r#""end1Id":"price1","end2Id":"b2222222","title":"成本""#, r#""structureClass":"org.xmind.ui.map.unbalanced""#] {
        assert!(text.contains(want), "缺 {want}：{text}");
    }
    assert!(!text.contains("rel88888") && !text.contains("detached"), "{text}");
    // 游离的挪成附着：位置记到 pith.position
    assert!(text.contains(r#""title":"札记","pith":{"position":{"x":5,"y":6}}"#), "{text}");
    // 「效率」挪走以后分工下面只剩一个，概要和外框的范围 (0,1) 不成立了：拿掉
    assert!(!text.contains("(0,1)") && !text.contains("c4444444"), "{text}");
}

#[test]
fn agent_edits_are_written_logged_and_undoable() {
    if !undo::git_for_tests() {
        return;
    }
    let (_tmp, data, studio) = setup("maps-agent");
    let doc = create(&data, &studio, "国富论", &rich().dump()).unwrap();
    let ops: Vec<serde_json::Value> = serde_json::from_str(r#"[{"op":"set","topic":"a11111","field":"folded","value":true},{"op":"remove","topic":"nope00"}]"#).unwrap();
    assert!(matches!(agent::patch(&data, &studio, "国富论", None, &ops, "claude-ai"), Err(agent::PatchError::Rejected(e)) if e.len() == 1 && e[0].index == 1));
    assert_eq!(read(&studio, "国富论").unwrap().content, doc.content, "整单不要：一个字都没写");
    assert!(agent::patch(&data, &studio, "国富论", None, &ops[..1], "claude-ai").unwrap());
    assert!(read(&studio, "国富论").unwrap().content.contains(r#""branch":"folded""#));
    let rows = log_list(&studio, 10).unwrap();
    assert_eq!((rows[0].entry.action.as_str(), rows[0].entry.client.as_str()), ("edit", "claude-ai"));
    log_undo(&data, &studio, &rows[0].entry.id).unwrap();
    assert_eq!(read(&studio, "国富论").unwrap().content, doc.content);

    // Markdown：没改不写；改了写
    let md = agent::read(&studio, "国富论", None).unwrap().markdown;
    assert_eq!(agent::edit(&data, &studio, "国富论", None, &md, "codex").unwrap(), (agent::Changes::default(), false));
    assert_eq!(log_list(&studio, 10).unwrap().len(), rows.len() + 1);
    let (c, _) = agent::edit(&data, &studio, "国富论", None, &md.replace("- 市场 ^a66666", "- 市场 ^a66666\n  - 价格 [P9]"), "codex").unwrap();
    assert_eq!(c.added, 1);
    assert!(read(&studio, "国富论").unwrap().content.contains(r#""title":"价格","pith":{"refs":["P9"]}"#));
    assert!(agent::read(&studio, "国富论", Some(2)).is_err());

    let name = agent::create(&data, &studio, "国富论", "# 抽样\n- 分层\n", Some("fish"), "codex").unwrap();
    assert_eq!(name, "国富论 2");
    let made = read(&studio, &name).unwrap().content;
    assert!(made.contains("org.xmind.ui.fishbone.leftHeaded") && made.contains(r#""title":"分层""#), "{made}");
}
