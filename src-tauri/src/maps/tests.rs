//! 导图：新建撞名、存（键的先后原样、内容不对退回、别处改过退回）、日志能撤、改名删掉、图片、索引只认 content.json。

use super::*;
use crate::db::tests::temp_dir;
use crate::notes::{log_list, log_undo};
use crate::project::undo;

const SHEET: &str = r#"[{"id":"s1","class":"sheet","title":"画布 1","rootTopic":{"id":"r1","class":"topic","title":"分工","structureClass":"org.xmind.ui.logic.right","children":{"attached":[{"id":"t1","title":"市场范围 [P3]","zz":1}]}},"extra":{"b":1,"a":2}}]"#;

#[test]
fn map_source_where_prefers_books_then_materials_with_passages() {
    use crate::kb::{passages, store};
    let c = crate::db::tests::memory_db();
    let now = "2026-12-16T00:00:00Z";
    let item = crate::edit::item_create(&c, "book", None).unwrap();
    let uid: String = c.query_row("SELECT uid FROM items WHERE id = ?1", [item], |r| r.get(0)).unwrap();
    let key = format!("item:{uid}");
    let empty = store::material_add(&c, &store::Material { kind: "full".into(), title: "空材料".into(), ..Default::default() }, now).unwrap();
    let excerpt = store::material_add(&c, &store::Material { kind: "full".into(), title: "有原文的材料".into(), ..Default::default() }, now).unwrap();
    c.execute("UPDATE kb_materials SET item_id = ?1 WHERE id IN (?2, ?3)", rusqlite::params![item, empty.id, excerpt.id]).unwrap();
    assert!(sources::source_where(&c, "item:missing").unwrap().is_none());
    assert_eq!(sources::source_where(&c, &key).unwrap().unwrap().material, empty.uid);
    passages::write(&c, excerpt.id, &[passages::Block { role: "body".into(), text: "只有一段。".into(), ..Default::default() }]).unwrap();
    let at = sources::source_where(&c, &key).unwrap().unwrap();
    assert_eq!((at.material, at.text, at.unit), (excerpt.uid, None, None));

    let text = concept_engine::fixture::english();
    let first = text.paragraph("I.i.1").unwrap().unit;
    assert!(text.paragraphs.iter().any(|p| p.unit < first));
    let book = crate::concept::commands::save_text_in(&c, &text, &Default::default(), None, Some(item), "map-book", None).unwrap();
    let material = store::by_source(&c, "concept_text", &book).unwrap().unwrap();
    assert_eq!(sources::source_where(&c, &key).unwrap(), Some(sources::SourceAt {
        material, text: Some(book), title: text.title, unit: Some(first as i64), translation: None,
    }));
}

#[test]
fn map_source_where_opens_the_original_with_the_attached_translation() {
    let (_dir, state, en, zh, _) = crate::concept::tests::library_with_books("map-source-translation");
    state.with_db(|c| {
        let material = crate::kb::store::by_source(c, "concept_text", &zh)?.unwrap();
        let item = crate::concept::store::text_row_get(c, &zh)?.item_id.unwrap();
        let uid: String = c.query_row("SELECT uid FROM items WHERE id = ?1", [item], |r| r.get(0)).unwrap();
        let text = crate::concept::store::text_load(c, &en)?;
        let first = text.paragraph("I.i.1").unwrap().unit;
        assert_eq!(sources::source_where(c, &format!("item:{uid}"))?, Some(sources::SourceAt {
            material, text: Some(en), title: text.title, unit: Some(first as i64), translation: Some(zh),
        }));
        Ok(())
    }).unwrap();
}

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
fn flat_agent_maps_are_read_only_and_folder_wins() {
    let (_tmp, data, studio) = setup("maps-flat-read");
    let file = dir(&studio).join("分工.json");
    fs::write(&file, SHEET).unwrap();
    let flat = agent::read(&studio, "分工", None).unwrap();
    assert!(flat.markdown.contains("市场范围"));
    let result = agent::edit(&data, &studio, agent::Target { name: "分工", sheet: None, rev: Some(&flat.rev), scope: None }, "# 新内容", ("codex", ""));
    assert!(matches!(result, Err(agent::EditError::Change(agent::ChangeError::Read(ReadError::Missing)))));
    assert_eq!(fs::read_to_string(&file).unwrap(), SHEET);
    let folder = dir(&studio).join("分工");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join(CONTENT), SHEET.replace("市场范围", "价格")).unwrap();
    assert!(agent::read(&studio, "分工", None).unwrap().markdown.contains("价格"));
}

#[test]
fn library_order_merges_new_maps_and_preserves_agent_list() {
    let (_tmp, data, studio) = setup("maps-library-order");
    let c = crate::db::tests::memory_db();
    let two_sheets = format!("[{},{}]", &SHEET[1..SHEET.len() - 1], SHEET[1..SHEET.len() - 1].replace("s1", "s2").replace("画布 1", "第二章"));
    for (name, content, seconds) in [
        ("甲", SHEET, 100),
        ("乙", &two_sheets, 400),
        ("新图", SHEET, 300),
        ("另一张新图", SHEET, 200),
    ] {
        create(&data, &studio, name, content).unwrap();
        OpenOptions::new().write(true).open(dir(&studio).join(name).join(CONTENT)).unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds)).unwrap();
    }
    set_order(&c, &studio, vec!["甲".into(), "不存在".into(), "乙".into(), "甲".into()]).unwrap();
    assert_eq!(stored_order(&c).unwrap(), ["甲", "乙"]);
    let ordered = library_list(&c, &studio).unwrap();
    assert_eq!(ordered.iter().map(|item| item.info.name.as_str()).collect::<Vec<_>>(), ["新图", "另一张新图", "甲", "乙"]);
    assert_eq!(ordered[3].sheets, ["画布 1", "第二章"]);
    let agent = list(&studio).unwrap();
    assert_eq!(agent.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["乙", "新图", "另一张新图", "甲"]);
    assert!(serde_json::to_value(&agent[0]).unwrap().get("sheets").is_none());
    assert_eq!(serde_json::to_value(&ordered[3]).unwrap()["sheets"], serde_json::json!(["画布 1", "第二章"]));
}

#[test]
fn library_order_follows_rename_and_skips_missing_maps() {
    let (_tmp, data, studio) = setup("maps-library-rename");
    let c = crate::db::tests::memory_db();
    for name in ["甲", "乙"] {
        create(&data, &studio, name, SHEET).unwrap();
    }
    set_order(&c, &studio, vec!["乙".into(), "甲".into()]).unwrap();
    let next = rename(&data, &studio, "乙", "丙").unwrap();
    rename_order(&c, "乙", &next).unwrap();
    assert_eq!(stored_order(&c).unwrap(), ["丙", "甲"]);
    assert_eq!(library_list(&c, &studio).unwrap()[0].info.name, "丙");
    fs::rename(dir(&studio).join("丙"), data.join("丙")).unwrap();
    assert_eq!(library_list(&c, &studio).unwrap()[0].info.name, "甲");
    set_order(&c, &studio, vec!["丙".into(), "甲".into()]).unwrap();
    assert_eq!(stored_order(&c).unwrap(), ["甲"]);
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
fn 导图只改大小写后索引只留新拼法() {
    let (_tmp, data, studio) = setup("maps-index-case");
    create(&data, &studio, "Book", SHEET).unwrap();
    let c = crate::studio_index::open(&data).unwrap();
    let paths = || -> Vec<String> {
        c.prepare("SELECT path FROM search.studio_files WHERE kind = 'map' ORDER BY path")
            .unwrap()
            .query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(paths(), ["Maps/Book/content.json"]);
    let insensitive = dir(&studio).join("book").is_dir();
    assert_eq!(rename(&data, &studio, "Book", "book").unwrap(), "book");
    assert_eq!(dir(&studio).join("Book").is_dir(), insensitive);
    assert_eq!(paths(), ["Maps/book/content.json"]);
    crate::studio_index::sync(&c, &studio, &["Maps".into()], false, true).unwrap();
    assert_eq!(paths(), ["Maps/book/content.json"]);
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
    let exported = data.join("新图.xmind");
    package::export(&studio, "新图", "xmind", &exported, 0).unwrap();
    let bytes = fs::read(exported).unwrap();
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
            r#"<outline text="制针 工场" _note="十八道工序" url="https://example.org" _tags="例"/>"#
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

#[test]
fn saving_replaces_the_file_in_one_step_and_leaves_no_temporary_files() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let (_tmp, data, studio) = setup("maps-atomic-save");
    let mut stamp = create(&data, &studio, "甲", SHEET).unwrap().stamp;
    let target = dir(&studio).join("甲").join(CONTENT);
    let (stop, missing) = (AtomicBool::new(false), AtomicUsize::new(0));
    std::thread::scope(|s| {
        s.spawn(|| {
            while !stop.load(Ordering::SeqCst) {
                if fs::symlink_metadata(&target).is_err() {
                    missing.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
        for i in 0..12 {
            let next = SHEET.replace("市场范围", &format!("第 {i} 版"));
            stamp = save(&data, &studio, "甲", &next, &stamp).unwrap();
        }
        stop.store(true, Ordering::SeqCst);
    });
    assert_eq!(missing.load(Ordering::SeqCst), 0, "存的时候正本一直在");
    let leftovers: Vec<_> = fs::read_dir(dir(&studio).join("甲"))
        .unwrap()
        .chain(fs::read_dir(studio.root.join(".pith")).unwrap())
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(".write-"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn outlines_carry_summaries_under_the_parent_of_their_range() {
    let (_tmp, data, studio) = setup("maps-outline-summary");
    let content = r#"[{"id":"s","rootTopic":{"id":"r","title":"根","children":{"attached":[{"id":"a","title":"甲","children":{"attached":[{"id":"b","title":"乙"},{"id":"c","title":"丙"}],"summary":[{"id":"x","title":"小结"},{"id":"y","title":"挂空"}]},"summaries":[{"id":"sx","range":"(0,1)","topicId":"x"},{"id":"sy","range":"(5,6)","topicId":"y"}]}],"summary":[{"id":"z","title":"总结"}]},"summaries":[{"id":"sz","range":"(0,0)","topicId":"z"}]}}]"#;
    create(&data, &studio, "概要", content).unwrap();
    let md = data.join("s.md");
    package::export(&studio, "概要", "md", &md, 0).unwrap();
    assert_eq!(
        fs::read_to_string(&md).unwrap(),
        "# 根\n\n## 甲\n\n- 乙\n- 丙\n- 小结\n\n## 总结\n"
    );
    let opml = data.join("s.opml");
    package::export(&studio, "概要", "opml", &opml, 0).unwrap();
    let text = fs::read_to_string(&opml).unwrap();
    let doc = roxmltree::Document::parse(&text).unwrap();
    let texts: Vec<_> = doc
        .descendants()
        .filter_map(|n| n.attribute("text"))
        .collect();
    assert_eq!(texts, ["根", "甲", "乙", "丙", "小结", "总结"]);
    let mm = data.join("s.mm");
    package::export(&studio, "概要", "mm", &mm, 0).unwrap();
    let text = fs::read_to_string(&mm).unwrap();
    let doc = roxmltree::Document::parse(&text).unwrap();
    let nodes: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name("node"))
        .map(|n| n.attribute("TEXT").unwrap())
        .collect();
    assert_eq!(nodes, ["根", "甲", "乙", "丙", "小结", "总结"]);
}

/// 站主的真图（`local/samples/xmind/`，不进 Git）：导入再导出，每个文件逐字节一样。手动跑：
/// `cargo test --lib maps::tests::real_xmind_round_trip -- --ignored --nocapture`
#[test]
#[ignore]
fn real_xmind_round_trip() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../local/samples/xmind");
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
    assert!(errors.iter().any(|e| e.starts_with("第 4 行") && e.contains("两次")), "{errors:?}");
    let errors = markdown::merge(sheet, &bad.replace("## 杂项\n", "").replace("- 又一个 ^a66666\n", "")).unwrap_err();
    assert!(errors.iter().any(|e| e.starts_with("第 5 行") && e.contains("^gone00")), "{errors:?}");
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
    // 「效率」挪走以后分工下面只剩一个：概要和外框的范围缩到剩下的那个 (0,0)，概要留着
    assert!(!text.contains("(0,1)") && text.contains(r#""range":"(0,0)""#) && text.contains("c4444444"), "{text}");
}

#[test]
fn agent_edits_are_written_logged_and_undoable() {
    if !undo::git_for_tests() {
        return;
    }
    let (_tmp, data, studio) = setup("maps-agent");
    let doc = create(&data, &studio, "国富论", &rich().dump()).unwrap();
    let ops: Vec<serde_json::Value> = serde_json::from_str(r#"[{"op":"set","topic":"a11111","field":"folded","value":true},{"op":"remove","topic":"nope00"}]"#).unwrap();
    assert!(matches!(agent::patch(&data, &studio, agent::Target { name: "国富论", sheet: None, rev: None, scope: None }, &ops, ("claude-ai", ""), &crate::notes::NEVER), Err(agent::PatchError::Rejected(e)) if e.len() == 1 && e[0].index == 1));
    assert_eq!(read(&studio, "国富论").unwrap().content, doc.content, "整单不要：一个字都没写");
    assert!(agent::patch(&data, &studio, agent::Target { name: "国富论", sheet: None, rev: None, scope: None }, &ops[..1], ("claude-ai", ""), &crate::notes::NEVER).unwrap().is_some());
    assert!(read(&studio, "国富论").unwrap().content.contains(r#""branch":"folded""#));
    let rows = log_list(&studio, 10).unwrap();
    assert_eq!((rows[0].entry.action.as_str(), rows[0].entry.client.as_str()), ("edit", "claude-ai"));
    log_undo(&data, &studio, &rows[0].entry.id).unwrap();
    assert_eq!(read(&studio, "国富论").unwrap().content, doc.content);

    // Markdown：没改不写；改了写
    let sheet = agent::read(&studio, "国富论", None).unwrap();
    let md = sheet.markdown;
    assert_eq!(agent::edit(&data, &studio, agent::Target { name: "国富论", sheet: None, rev: Some(&sheet.rev), scope: None }, &md, ("codex", "")).unwrap(), (agent::Changes::default(), None));
    assert_eq!(log_list(&studio, 10).unwrap().len(), rows.len() + 1);
    let (c, _) = agent::edit(&data, &studio, agent::Target { name: "国富论", sheet: None, rev: Some(&sheet.rev), scope: None }, &md.replace("- 市场 ^a66666", "- 市场 ^a66666\n  - 价格 [P9]"), ("codex", "")).unwrap();
    assert_eq!(c.added, 1);
    assert!(read(&studio, "国富论").unwrap().content.contains(r#""title":"价格","pith":{"refs":["P9"]}"#));
    assert!(agent::read(&studio, "国富论", Some(2)).is_err());

    let (name, counts, _) = agent::create(&data, &studio, "国富论", "# 抽样\n- 分层\n", Some("fish"), Some("branches"), ("codex", "")).unwrap();
    assert_eq!(counts.added, 1);
    assert_eq!(name, "国富论 2");
    let made = read(&studio, &name).unwrap().content;
    assert!(made.contains("org.xmind.ui.fishbone.leftHeaded") && made.contains(r#""title":"分层""#), "{made}");
}

#[test]
fn audit_map_paths_and_names() {
    use std::os::unix::fs::symlink;

    let (_tmp, data, studio) = setup("maps-audit-path");
    let outside = data.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join(CONTENT), SHEET).unwrap();
    fs::write(outside.join("图.png"), b"image").unwrap();
    let maps = dir(&studio);
    fs::create_dir_all(&maps).unwrap();
    symlink(&outside, maps.join("链接")).unwrap();
    assert!(read(&studio, "链接").is_err());
    let doc = create(&data, &studio, "Book", SHEET).unwrap();
    let folder = maps.join(&doc.name);
    symlink(&outside, folder.join(RESOURCES)).unwrap();
    assert!(put_image(&studio, "Book", b"image", "png").is_err());
    assert!(image_path(&studio, "Book", "图.png").is_none());
    fs::remove_file(folder.join(RESOURCES)).unwrap();
    fs::remove_file(folder.join(CONTENT)).unwrap();
    symlink(outside.join(CONTENT), folder.join(CONTENT)).unwrap();
    assert!(save(&data, &studio, "Book", SHEET, &doc.stamp).is_err());
    assert!(package::export(&studio, "Book", "xmind", &data.join("out"), 0).is_err());
    assert_eq!(clean_name("\u{1} 甲 \u{1}").unwrap(), "甲");
    let long = "长".repeat(80);
    create(&data, &studio, &long, SHEET).unwrap();
    let second = create(&data, &studio, &long, SHEET).unwrap();
    assert_eq!(second.name, format!("{} 2", "长".repeat(78)));
    let book = create(&data, &studio, "Book", SHEET).unwrap();
    assert_eq!(rename(&data, &studio, &book.name, "book 2").unwrap(), "book 2");
    fs::rename(&maps, data.join("Maps")).unwrap();
    symlink(data.join("Maps"), &maps).unwrap();
    assert!(create(&data, &studio, "新图", SHEET).is_err());
}

#[test]
fn audit_rejects_invalid_topic_trees() {
    let (_tmp, data, studio) = setup("maps-audit-tree");
    let doc = create(&data, &studio, "甲", SHEET).unwrap();
    for bad in [
        r#""children":{"attached":false}"#,
        r#""children":{"summary":[5]}"#,
        r#""children":{"attached":[{"id":"r"}]}"#,
        r#""children":{"attached":[{"id":""}]}"#,
        r#""summaries":[{"id":"s","topicId":"missing"}]"#,
    ] {
        let content = format!(r#"[{{"id":"s","rootTopic":{{"id":"r",{bad}}}}}]"#);
        assert!(save(&data, &studio, "甲", &content, &doc.stamp).is_err(), "{bad}");
    }
}

#[test]
fn 子主题扩展字段原样存盘且数组仍检查编号() {
    let (_tmp, data, studio) = setup("maps-children-extra");
    let original = SHEET.replace(r#""children":{"attached""#, r#""children":{"vendor":{"flag":true},"callout":[{"id":"c1","title":"旁注"}],"attached""#);
    let doc = create(&data, &studio, "分工", &original).unwrap();
    let next = original.replace("市场范围", "市场边界");
    let base = save(&data, &studio, &doc.name, &next, &doc.stamp).unwrap();
    assert_eq!(read(&studio, &doc.name).unwrap().content, next);
    let bad = next.replace(r#""id":"c1""#, r#""id":"t1""#);
    assert!(save(&data, &studio, &doc.name, &bad, &base).is_err());
    assert_eq!(read(&studio, &doc.name).unwrap().content, next);
}

#[test]
fn 导入坏包也只清按旧版命名的暂存目录() {
    use std::os::unix::fs::symlink;

    let (_tmp, data, studio) = setup("maps-import-cleanup");
    let root = dir(&studio);
    let uid = crate::common::new_uid().unwrap();
    let stage = root.join(format!(".import-{uid}.pith-map.tmp"));
    fs::create_dir_all(stage.join("unpacked")).unwrap();
    fs::write(stage.join("unpacked/正本.txt"), "残留").unwrap();
    let backup = root.join(".import-backup");
    fs::create_dir(&backup).unwrap();
    fs::write(backup.join("唯一副本.md"), "保留").unwrap();
    let lookalike = root.join(".import-backup.pith-map.tmp");
    fs::create_dir(&lookalike).unwrap();
    let file = root.join(format!(".import-{}.pith-map.tmp", crate::common::new_uid().unwrap()));
    fs::write(&file, "保留").unwrap();
    let link = root.join(format!(".import-{}.pith-map.tmp", crate::common::new_uid().unwrap()));
    symlink(&backup, &link).unwrap();

    let bad = data.join("坏包.xmind");
    fs::write(&bad, "不是压缩包").unwrap();
    assert!(package::import(&data, &studio, &[bad])[0].error.is_some());
    assert!(!stage.exists());
    assert_eq!(fs::read_to_string(backup.join("唯一副本.md")).unwrap(), "保留");
    assert!(lookalike.is_dir());
    assert_eq!(fs::read_to_string(file).unwrap(), "保留");
    assert!(fs::symlink_metadata(link).unwrap().is_symlink());
}

#[test]
fn audit_import_undo_removes_the_whole_map_and_cleans_staging() {
    if !undo::git_for_tests() {
        return;
    }
    let (_tmp, data, studio) = setup("maps-audit-import-undo");
    let stage = dir(&studio).join(format!(".import-{}.pith-map.tmp", crate::common::new_uid().unwrap()));
    fs::create_dir_all(&stage).unwrap();
    let src = zen_file(data.parent().unwrap(), "鱼骨.xmind");
    let rows = package::import(&data, &studio, &[src]);
    assert_eq!(rows[0].error, None);
    assert!(!stage.exists());
    let rows = log_list(&studio, 1).unwrap();
    assert!(rows[0].can_undo);
    log_undo(&data, &studio, &rows[0].entry.id).unwrap();
    assert!(!dir(&studio).join("鱼骨").exists());

    // 导入的文件自己先删了一个：照样撤得了；改过的才不撤
    let src = zen_file(data.parent().unwrap(), "鱼骨.xmind");
    package::import(&data, &studio, &[src]);
    let entry = log_list(&studio, 1).unwrap()[0].entry.id.clone();
    let folder = dir(&studio).join("鱼骨");
    let (content, kept) = (folder.join(CONTENT), fs::read(folder.join(CONTENT)).unwrap());
    fs::write(&content, "{}").unwrap();
    assert!(log_undo(&data, &studio, &entry).unwrap_err().contains("后来又改过"));
    fs::write(&content, kept).unwrap();
    let other = fs::read_dir(&folder).unwrap().flatten().map(|e| e.path()).find(|p| *p != content).unwrap();
    if other.is_dir() { fs::remove_dir_all(other).unwrap() } else { fs::remove_file(other).unwrap() }
    log_undo(&data, &studio, &entry).unwrap();
    assert!(!folder.exists());

    // 拍不成快照：和界面存盘一样照样导入，只是撤不了
    let blocked = data.join("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::write(blocked.join("snapshots"), "不能建快照").unwrap();
    let src = zen_file(data.parent().unwrap(), "鱼骨.xmind");
    let rows = package::import(&blocked, &studio, &[src]);
    assert_eq!(rows[0].error, None);
    assert!(dir(&studio).join(rows[0].name.as_ref().unwrap()).join(CONTENT).is_file());
    assert!(!log_list(&studio, 1).unwrap()[0].can_undo);
}

#[test]
fn 改动单把合法数字字重和字号存成字符串() {
    use serde_json::json;

    let doc = validate(SHEET).unwrap();
    let sheet = &doc.as_arr().unwrap()[0];
    let ops = [
        json!({"op":"set","topic":"r1","field":"style.fo:font-weight","value":600}),
        json!({"op":"set","topic":"r1","field":"style.fo:font-size","value":14}),
    ];
    let result = patch::apply(sheet, &ops).unwrap();
    let root = result.get("rootTopic").unwrap();
    let props = root.get("style").unwrap().get("properties").unwrap();
    assert_eq!(props.get("fo:font-weight").and_then(ojson::Json::as_str), Some("600"));
    assert_eq!(props.get("fo:font-size").and_then(ojson::Json::as_str), Some("14pt"));
    let bad = json!({"op":"set","topic":"r1","field":"style.fo:font-weight","value":650});
    assert!(patch::apply(sheet, &[bad]).is_err());
}

#[test]
fn 版本号认同图的大小写和归一别名但不能改另一张同内容图() {
    let (_tmp, data, studio) = setup("maps-rev-path");
    let first = create(&data, &studio, "Café", SHEET).unwrap();
    let second = create(&data, &studio, "副本", SHEET).unwrap();
    assert_eq!(first.stamp, second.stamp);
    let original = agent::read(&studio, &first.name, None).unwrap();
    let copy = agent::read(&studio, &second.name, None).unwrap();
    assert_ne!(original.rev, copy.rev);
    for alias in [" Café ", "café", "Cafe\u{301}", "cafe\u{301}"] {
        if dir(&studio).join(alias.trim()).is_dir() {
            let same = agent::read(&studio, alias, None).unwrap();
            assert_eq!(same.map, original.map);
            assert_eq!(same.rev, original.rev);
        } else {
            assert!(matches!(agent::read(&studio, alias, None), Err(ReadError::Missing)));
        }
    }
    let ops = [serde_json::json!({"op":"set","topic":"r1","field":"title","value":"不应写入"})];
    let target = agent::Target { name: &second.name, sheet: None, rev: Some(&original.rev), scope: None };
    assert!(matches!(agent::patch(&data, &studio, target, &ops, ("codex", ""), &crate::notes::NEVER), Err(agent::PatchError::Change(agent::ChangeError::Stale))));
    assert_eq!(read(&studio, &second.name).unwrap().content, SHEET);
}

#[test]
fn 冲突稿保留原名和嵌套资源且源图无资源时也能新建() {
    let (_tmp, data, studio) = setup("maps-duplicate");
    let source = create(&data, &studio, "原图", SHEET).unwrap();
    let empty = package::duplicate(&data, &studio, &source.name, "  原图  ", SHEET).unwrap();
    assert_eq!(empty.name, "原图 2");
    assert!(!dir(&studio).join(&empty.name).join(RESOURCES).exists());

    let original = dir(&studio).join(&source.name);
    let resources = original.join(RESOURCES);
    fs::create_dir_all(resources.join("图集")).unwrap();
    fs::write(resources.join("图集/结构.svg"), b"<svg/>").unwrap();
    fs::write(resources.join("data.bin"), [0, 255]).unwrap();
    fs::write(original.join("metadata.json"), "{}").unwrap();
    let content = SHEET.replace(r#""zz":1"#, r#""image":{"src":"xap:resources/图集/结构.svg"}"#);
    let doc = package::duplicate(&data, &studio, &source.name, "原图", &content).unwrap();
    assert_eq!(doc.name, "原图 3");
    assert_eq!(doc.content, content);
    assert_eq!(read(&studio, &doc.name).unwrap().stamp, doc.stamp);
    let (path, _, _) = open_image(&studio, &doc.name, "图集/结构.svg").unwrap();
    assert_eq!(fs::read(path).unwrap(), b"<svg/>");
    let folder = dir(&studio).join(&doc.name);
    assert_eq!(fs::read(folder.join("resources/data.bin")).unwrap(), [0, 255]);
    assert!(!folder.join("metadata.json").exists());
    let logs = log_list(&studio, 1).unwrap();
    assert_eq!(logs[0].entry.action, "create");
    assert_eq!(logs[0].entry.path, "Maps/原图 3/content.json");
    if undo::git_for_tests() {
        assert!(logs[0].can_undo);
        log_undo(&data, &studio, &logs[0].entry.id).unwrap();
        assert!(!folder.join(CONTENT).exists());
        assert!(!folder.join("resources/图集/结构.svg").exists());
        assert_eq!(fs::read(resources.join("图集/结构.svg")).unwrap(), b"<svg/>");
    }
}

/// 冲突稿带 Pith 的标记（隐藏文件，导出不带）；冲突稿建好后往原图插的图，存冲突稿时补过来；改了名就不算冲突稿
#[test]
fn 冲突稿有标记且存时从原图补图() {
    let (_tmp, data, studio) = setup("maps-conflict-mark");
    let source = create(&data, &studio, "原图", SHEET).unwrap();
    let draft = package::duplicate(&data, &studio, &source.name, "原图 冲突稿", SHEET).unwrap();
    assert_eq!(conflict_of(&studio, &draft.name).as_deref(), Some("原图"));
    assert_eq!(conflict_of(&studio, &source.name), None);
    assert_eq!(conflict_of(&studio, "../原图 冲突稿"), None);

    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    let src = put_image(&studio, &source.name, &png, "png").unwrap();
    let file = src.strip_prefix("xap:resources/").unwrap().to_string();
    assert!(open_image(&studio, &draft.name, &file).is_none());
    let content = SHEET.replace(r#""zz":1"#, &format!(r#""image":{{"src":"{src}"}}"#));
    let stamp = save(&data, &studio, &draft.name, &content, &draft.stamp).unwrap();
    let (path, _, _) = open_image(&studio, &draft.name, &file).unwrap();
    assert_eq!(fs::read(path).unwrap(), png);
    // 原图里也没有的图不补，照样存
    let missing = content.replace(&file, "0000000000.png");
    save(&data, &studio, &draft.name, &missing, &stamp).unwrap();
    assert!(open_image(&studio, &draft.name, "0000000000.png").is_none());

    let out = data.join("冲突稿.xmind");
    package::export(&studio, &draft.name, "xmind", &out, 0).unwrap();
    let zip = zip::ZipArchive::new(File::open(&out).unwrap()).unwrap();
    assert!(zip.file_names().all(|n| !n.unwrap().contains(CONFLICT_MARK)));

    let kept = rename(&data, &studio, &draft.name, "留下的图").unwrap();
    assert_eq!(conflict_of(&studio, &kept), None);
}

#[test]
fn 冲突稿遇到资源链接或超限就清掉半成品() {
    use std::os::unix::fs::symlink;

    let (_tmp, data, studio) = setup("maps-duplicate-rejected");
    let doc = create(&data, &studio, "原图", SHEET).unwrap();
    let outside = data.join("外部");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("图.svg"), b"<svg/>").unwrap();
    let original = dir(&studio).join(&doc.name);
    let resources = original.join(RESOURCES);
    for link in [&resources, &resources.join("嵌套/链接"), &resources.join("嵌套/图.svg")] {
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        let target = if link.extension().is_some() { outside.join("图.svg") } else { outside.clone() };
        symlink(target, link).unwrap();
        assert!(package::duplicate(&data, &studio, &doc.name, "冲突稿", SHEET).is_err());
        fs::remove_file(link).unwrap();
    }
    fs::write(resources.join("正常.svg"), b"<svg/>").unwrap();
    File::create(resources.join("太大.svg")).unwrap().set_len(200 * 1024 * 1024 + 1).unwrap();
    let err = package::duplicate(&data, &studio, &doc.name, "冲突稿", SHEET).unwrap_err();
    assert!(err.contains("大小上限"));
    assert!(package::duplicate(&data, &studio, &doc.name, "冲突稿", "{}").is_err());
    assert!(package::duplicate(&data, &studio, "找不到", "冲突稿", SHEET).is_err());
    assert_eq!(fs::read_dir(dir(&studio)).unwrap().count(), 1);
    assert_eq!(log_list(&studio, 10).unwrap().len(), 1);
    assert_eq!(fs::read(outside.join("图.svg")).unwrap(), b"<svg/>");
}

#[test]
fn audit_markdown_duplicate_ids_and_deep_trees() {
    let all = rich();
    let sheet = &all.as_arr().unwrap()[0];
    assert!(markdown::merge(sheet, "# 国富论\n- 撞中心 ^root-0\n").is_err());
    let md = markdown::render(sheet);
    let line = md.lines().find(|l| l.contains(" -> ")).unwrap();
    assert!(markdown::merge(sheet, &format!("{md}{line}\n")).is_err());
    let mut deep = String::from("# 深\n");
    for i in 0..super::MAX_DEPTH - 1 {
        deep.push_str(&format!("{}- 子\n", "  ".repeat(i)));
    }
    let (deepest, _) = markdown::merge(sheet, &deep).unwrap();
    validate(&ojson::Json::Arr(vec![deepest]).dump()).unwrap();
    deep.push_str(&format!("{}- 超限\n", "  ".repeat(super::MAX_DEPTH - 1)));
    assert!(markdown::merge(sheet, &deep).is_err());
}

#[test]
fn audit_markdown_literals_notes_and_new_references() {
    let sheet = ojson::Json::parse(r##"
        {"rootTopic":{"id":"root","title":"# - > 式 [P12] <br> ^abc123",
        "attributedTitle":[{"text":"字"}],
        "notes":{"plain":{"content":"首行  \n 第二行 "},"realHTML":{"content":"原样"}}}}
    "##).unwrap();
    let md = markdown::render(&sheet);
    let (back, changes) = markdown::merge(&sheet, &md).unwrap();
    assert_eq!(back, sheet);
    assert_eq!(changes, markdown::Changes::default());
    let (back, _) = markdown::merge(&sheet, &md.replace("式", "算式")).unwrap();
    let root = back.get("rootTopic").unwrap();
    assert_eq!(tree::title(root), "# - > 算式 [P12] <br> ^abc123");
    assert!(root.get("attributedTitle").is_none());
    let md = "# 根\n- 甲 ^a\n- 乙 ^b\n## 概要\n- ^a..^b 总结 ^s\n## 外框\n- ^a..^b 外\n## 联系线\n- ^a -> ^s 线\n";
    let (fresh, _) = markdown::merge(&sheet, md).unwrap();
    assert_eq!(markdown::merge(&fresh, &markdown::render(&fresh)).unwrap().0, fresh);
}

#[test]
fn audit_patch_move_and_validation() {
    let all = rich();
    let sheet = &all.as_arr().unwrap()[0];
    let moved = patch::apply(sheet, &[serde_json::json!({
        "op": "move", "topic": "b22222", "to": "a11111", "index": 0
    })]).unwrap();
    assert_eq!(&moved, sheet);
    for op in [
        serde_json::json!({"op":"set","topic":"a11111","field":"style.fo:font-size","value":"18pxpt"}),
        serde_json::json!({"op":"set","topic":"a11111","field":"style.shape-class","value":"org.xmind.topicShape.typo"}),
        serde_json::json!({"op":"add","topic":"a11111","value":{"title":"甲"},"kind":1}),
        serde_json::json!({"op":"add","topic":"a11111","value":{"title":"甲"},"id":1}),
        serde_json::json!({"op":"add","topic":"a11111","value":{"title":"甲"},"id":"sum-rec"}),
    ] {
        assert!(patch::apply(sheet, std::slice::from_ref(&op)).is_err(), "{op}");
    }
    // 真图里出现过的值都收
    for (field, value) in [
        ("style.border-line-width", serde_json::json!("0pt")),
        ("style.line-width", serde_json::json!(0)),
        ("style.line-pattern", serde_json::json!("handdrawn-solid")),
        ("style.border-line-pattern", serde_json::json!("handdrawn-dash")),
        ("style.line-class", serde_json::json!("org.xmind.branchConnection.roundedfold")),
        ("style.shape-class", serde_json::json!("org.xmind.topicShape.singlebreakangle")),
    ] {
        let op = serde_json::json!({"op":"set","topic":"a11111","field":field,"value":value});
        assert!(patch::apply(sheet, std::slice::from_ref(&op)).is_ok(), "{op}");
    }
    let op = serde_json::json!({"op":"set","topic":"a11111","field":"style.fo:font-size","value":"0pt"});
    assert!(patch::apply(sheet, std::slice::from_ref(&op)).is_err());
    let aliases = tree::aliases(&["abc de".to_string(), "abc_de".to_string()].into_iter().collect());
    assert_ne!(aliases["abc de"], aliases["abc_de"]);
}

#[test]
fn audit_agent_revision_is_checked_and_snapshot_is_required() {
    let (_tmp, data, studio) = setup("maps-audit-rev");
    let content = format!("{},{}]", SHEET.trim_end_matches(']'), SHEET.trim_matches(['[', ']']).replace("s1", "s2"));
    let doc = create(&data, &studio, "读书", &content).unwrap();
    let first = agent::read(&studio, "读书", Some(1)).unwrap();
    let target = |sheet, rev| agent::Target { name: "读书", sheet: Some(sheet), rev, scope: None };
    assert!(matches!(
        agent::edit(&data, &studio, target(2, Some(&first.rev)), &first.markdown, ("codex", "")),
        Err(agent::EditError::Change(agent::ChangeError::Stale))
    ));
    assert!(agent::edit(&data, &studio, target(1, None), &first.markdown, ("codex", "")).is_err());
    let edited = content.replace("范围", "例子");
    save(&data, &studio, "读书", &edited, &doc.stamp).unwrap();
    assert!(matches!(
        agent::edit(&data, &studio, target(1, Some(&first.rev)), &first.markdown, ("codex", "")),
        Err(agent::EditError::Change(agent::ChangeError::Stale))
    ));
    let ops = [serde_json::json!({"op":"set","topic":"r1","field":"title","value":"新字"})];
    assert!(matches!(
        agent::patch(&data, &studio, target(1, Some(&first.rev)), &ops, ("codex", ""), &crate::notes::NEVER),
        Err(agent::PatchError::Change(agent::ChangeError::Stale))
    ));
    let blocked = data.join("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::write(blocked.join("snapshots"), "不能建快照").unwrap();
    assert!(agent::patch(&blocked, &studio, target(1, None), &ops, ("codex", ""), &crate::notes::NEVER).is_err());
    assert_eq!(read(&studio, "读书").unwrap().content, edited);
    assert!(save(&blocked, &studio, "读书", &content, &stamp(&edited)).is_ok());
}

#[test]
fn audit_zip_names_and_entry_limit() {
    use std::io::Write as _;

    let (_tmp, data, studio) = setup("maps-audit-zip");
    let path = data.join("包.xmind");
    for (a, b) in [("resources/A.png", "resources/a.png"), ("A/图.png", "a/别图.png")] {
        fs::write(&path, zip_of(&[(CONTENT, ZEN.as_bytes()), (a, b"a"), (b, b"b")])).unwrap();
        assert!(package::import(&data, &studio, std::slice::from_ref(&path))[0].error.is_some());
    }
    let mut duplicate = zip_of(&[(CONTENT, ZEN.as_bytes()), ("AA.png", b"a"), ("BB.png", b"b")]);
    for i in (0..duplicate.len()).filter(|&i| duplicate[i..].starts_with(b"BB.png")).collect::<Vec<_>>() {
        duplicate[i..i + 2].copy_from_slice(b"AA");
    }
    fs::write(&path, duplicate).unwrap();
    assert!(package::import(&data, &studio, std::slice::from_ref(&path))[0].error.is_some());

    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default();
    writer.start_file(CONTENT, opt).unwrap();
    writer.write_all(ZEN.as_bytes()).unwrap();
    writer.add_symlink("resources/link.png", "aa.svg", opt).unwrap();
    for file in ["__macosx/test.png", "folder/../test.png", "/test.png"] {
        writer.start_file(file, opt).unwrap();
        writer.write_all(b"image").unwrap();
    }
    fs::write(&path, writer.finish().unwrap().into_inner()).unwrap();
    let rows = package::import(&data, &studio, std::slice::from_ref(&path));
    assert_eq!(rows[0].error, None);
    let installed = dir(&studio).join("包");
    assert_eq!(fs::read_dir(installed).unwrap().count(), 1);

    let mut large = zip_of(&[(CONTENT, ZEN.as_bytes()), ("resource.png", b"small")]);
    // 用 ZIP 的声明大小触发上限，无需实际生成大文件。
    let central = large.windows(4).rposition(|b| b == b"PK\x01\x02").unwrap();
    let size = (201_u32 * 1024 * 1024).to_le_bytes();
    large[central + 24..central + 28].copy_from_slice(&size);
    let local = large.windows(4).rposition(|b| b == b"PK\x03\x04").unwrap();
    large[local + 22..local + 26].copy_from_slice(&size);
    fs::write(&path, large).unwrap();
    let rows = package::import(&data, &studio, &[path]);
    assert!(rows[0].error.as_deref().unwrap().contains("200 MiB"));
    assert!(!dir(&studio).join("包 2").exists());
}

#[test]
fn audit_xmind8_image_names_and_namespaces() {
    let (_tmp, data, studio) = setup("maps-audit-old-pictures");
    let xml = XMIND8
        .replace("<sheet id=\"s8\">", "<sheet id=\"s8\" xmlns:ext=\"urn:example\"><ext:topic id=\"wrong\"/>")
        .replace("attachments/pic.png", "attachments/a/pic.png")
        .replace("<title>乙</title>", "<title>乙</title><xhtml:img xhtml:src=\"xap:attachments/b/pic.png\"/>")
        .replace("<title>游离</title>", "<title>游离</title><xhtml:img xhtml:src=\"xap:attachments/missing.png\"/>");
    let src = data.join("旧图.xmind");
    fs::write(&src, zip_of(&[
        ("content.xml", xml.as_bytes()),
        ("attachments/a/pic.png", b"first"),
        ("attachments/b/pic.png", b"second"),
    ])).unwrap();
    let result = package::import(&data, &studio, &[src]);
    assert_eq!(result[0].error, None);
    assert!(result[0].missing.contains(&"图片 1 张".to_string()));
    let doc = read(&studio, "旧图").unwrap();
    assert!(!doc.content.contains("wrong"));
    assert!(doc.content.contains("xap:resources/pic.png"));
    assert!(doc.content.contains("xap:resources/pic 2.png"));
    let res = dir(&studio).join("旧图/resources");
    assert_eq!(fs::read(res.join("pic.png")).unwrap(), b"first");
    assert_eq!(fs::read(res.join("pic 2.png")).unwrap(), b"second");
}

#[test]
fn audit_preserves_unprojected_records_and_converts_positions() {
    let all = rich();
    let mut sheet = all.as_arr().unwrap()[0].clone();
    let root = sheet.get_mut("rootTopic").unwrap();
    let detached = tree::find_mut(root, "d7777777").unwrap();
    detached.set("boundaries", ojson::Json::parse(r#"[{"id":"hidden","range":"other","title":"保留"}]"#).unwrap());
    let mut rels = tree::entries(&sheet, "relationships").to_vec();
    rels.push(ojson::Json::parse(r#"{"id":"hidden-link","vendor":true}"#).unwrap());
    sheet.set("relationships", ojson::Json::Arr(rels));
    let md = markdown::render(&sheet);
    assert_eq!(markdown::merge(&sheet, &md).unwrap().0, sheet);
    let md = md.replace("## 游离\n- 札记 ^d77777\n", "").replace("- 市场 ^a66666\n", "- 市场 ^a66666\n  - 札记 ^d77777\n");
    let (mut result, _) = markdown::merge(&sheet, &md).unwrap();
    let topic = tree::find_mut(result.get_mut("rootTopic").unwrap(), "d7777777").unwrap();
    assert!(topic.get("position").is_none());
    assert_eq!(topic.get("pith").unwrap().get("position").unwrap().dump(), r#"{"x":-300,"y":40}"#);
    assert_eq!(tree::entries(topic, "boundaries").len(), 1);
}

#[test]
fn audit_patch_moves_ranges_and_releases_failed_add_ids() {
    let all = rich();
    let mut sheet = all.as_arr().unwrap()[0].clone();
    let mut relations = tree::entries(&sheet, "relationships").to_vec();
    relations.push(ojson::Json::parse(r#"{"id":"sum-link","end1Id":"c4444444","end2Id":"a6666666"}"#).unwrap());
    sheet.set("relationships", ojson::Json::Arr(relations));
    let reversed = patch::apply(&sheet, &[serde_json::json!({"op":"move","topic":"b22222","to":"a11111","index":1})]).unwrap();
    assert!(reversed.dump().contains(r#""range":"(0,1)""#));
    assert!(reversed.dump().contains("sum-link"));
    // 挪走一头：范围缩到剩下的，概要和连着它的联系线都留着
    let shrunk = patch::apply(&sheet, &[serde_json::json!({"op":"move","topic":"b22222","to":"a66666"})]).unwrap();
    assert!(shrunk.dump().contains(r#""range":"(0,0)""#) && shrunk.dump().contains("sum-link") && shrunk.dump().contains("c4444444"));
    // 中间加一个再删掉：范围先撑开、再缩回去
    let wide = patch::apply(&sheet, &[serde_json::json!({"op":"add","topic":"a11111","id":"mid-topic","index":1,"value":{"title":"中间"}})]).unwrap();
    assert!(wide.dump().contains(r#""range":"(0,2)""#));
    let back = patch::apply(&wide, &[serde_json::json!({"op":"remove","topic":"mid-topic"})]).unwrap();
    assert!(back.dump().contains(r#""range":"(0,1)""#));
    // 范围里一个都不剩了才拿掉，指着这个概要的联系线一起清
    let removed = patch::apply(&sheet, &[
        serde_json::json!({"op":"move","topic":"b22222","to":"a66666"}),
        serde_json::json!({"op":"remove","topic":"b33333"}),
    ]).unwrap();
    assert!(!removed.dump().contains("sum-link"));
    assert!(!removed.dump().contains("c4444444"));
    let errors = patch::apply(&sheet, &[
        serde_json::json!({"op":"add","topic":"a11111","id":"new-id","value":{"title":"字","note":false}}),
        serde_json::json!({"op":"add","topic":"a11111","id":"new-id","value":{"title":"字"}}),
    ]).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].index, 0);
}

#[test]
fn audit_rename_and_delete_wait_for_the_log_and_export_checks_sheet() {
    let (_tmp, data, studio) = setup("maps-audit-log");
    create(&data, &studio, "甲", SHEET).unwrap();
    assert!(package::export(&studio, "甲", "md", &data.join("不存在.md"), 1).is_err());
    assert!(!data.join("不存在.md").exists());
    let log = studio.root.join(".pith/log.jsonl");
    fs::rename(&log, studio.root.join(".pith/log-backup")).unwrap();
    fs::create_dir(&log).unwrap();
    assert!(rename(&data, &studio, "甲", "乙").is_err());
    assert!(remove(&data, &studio, "甲").is_err());
    assert!(read(&studio, "甲").is_ok());
}
