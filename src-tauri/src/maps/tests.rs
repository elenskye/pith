//! 导图：新建撞名、存（键的先后原样、内容不对退回、别处改过退回）、日志能撤、改名删掉、图片、索引只认 content.json。

use super::*;
use crate::db::tests::temp_dir;
use crate::notes::{log_list, log_undo};
use crate::project::undo;

const SHEET: &str = r#"[{"id":"s1","class":"sheet","title":"画布 1","rootTopic":{"id":"r1","class":"topic","title":"分工","structureClass":"org.xmind.ui.logic.right","children":{"attached":[{"id":"t1","title":"市场范围 [P3]","zz":1}]}},"extra":{"b":1,"a":2}}]"#;

fn setup(name: &str) -> (PathBuf, Studio) {
    let dir = temp_dir(name);
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    (dir.join("data"), studio)
}

#[test]
fn create_save_keeps_text_and_rejects_bad_or_stale() {
    let (data, studio) = setup("maps-save");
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
    assert!(save(&data, &studio, "国富论", SHEET, &a.stamp).unwrap_err().contains("别处改过"));
    // 内容不变：不写、stamp 不变
    assert_eq!(save(&data, &studio, "国富论", &next, &stamp).unwrap(), stamp);

    let names: Vec<_> = list(&studio).unwrap().into_iter().map(|m| (m.name, m.title)).collect();
    assert!(names.contains(&("国富论".into(), "分工".into())));
    assert_eq!(names.len(), 2);
}

#[test]
fn saves_are_logged_and_undoable() {
    if !undo::git_for_tests() {
        return;
    }
    let (data, studio) = setup("maps-undo");
    let a = create(&data, &studio, "导图", SHEET).unwrap();
    let next = SHEET.replace("分工", "分工和市场");
    save(&data, &studio, "导图", &next, &a.stamp).unwrap();
    let rows = log_list(&studio, 10).unwrap();
    assert_eq!(rows.iter().map(|r| (r.entry.action.as_str(), r.entry.kind.as_str())).collect::<Vec<_>>(), [("edit", "map"), ("create", "map")]);
    assert_eq!(rows[0].entry.path, "Maps/导图/content.json");
    assert!(rows[0].can_undo);
    log_undo(&data, &studio, &rows[0].entry.id).unwrap();
    assert_eq!(read(&studio, "导图").unwrap().content, SHEET);
}

#[test]
fn rename_remove_and_images() {
    let (data, studio) = setup("maps-files");
    create(&data, &studio, "甲", SHEET).unwrap();
    create(&data, &studio, "乙", SHEET).unwrap();
    assert!(rename(&data, &studio, "甲", "乙").unwrap_err().contains("已经有"));
    assert_eq!(rename(&data, &studio, "甲", " 丙 ").unwrap(), "丙");
    assert!(read(&studio, "甲").is_err());
    assert_eq!(read(&studio, "丙").unwrap().content, SHEET);

    let png = b"\x89PNG\r\n\x1a\nfake";
    let src = put_image(&studio, "丙", png, "PNG").unwrap();
    assert!(src.starts_with("xap:resources/") && src.ends_with(".png"));
    assert_eq!(put_image(&studio, "丙", png, "png").unwrap(), src, "同一张只存一份");
    assert!(put_image(&studio, "丙", png, "svg").is_err());
    assert!(put_image(&studio, "没有", png, "png").is_err());
    let file = src.trim_start_matches("xap:resources/");
    let (path, ext) = image_path(&studio, "丙", file).unwrap();
    assert_eq!((fs::read(path).unwrap().as_slice(), ext.as_str()), (&png[..], "png"));
    assert!(image_path(&studio, "丙", "../content.json").is_none());
    assert!(image_path(&studio, "../x", file).is_none());

    remove(&data, &studio, "丙").unwrap();
    assert!(!studio.root.join("Maps/丙").exists());
    assert!(data.join("Trash").read_dir().unwrap().next().is_some(), "放进了（测试用的）废纸篓");
    let actions: Vec<_> = log_list(&studio, 10).unwrap().into_iter().map(|r| r.entry.action).collect();
    assert_eq!(actions[..2], ["delete".to_string(), "rename".to_string()]);
}

#[test]
fn index_reads_content_json_only() {
    let (data, studio) = setup("maps-index");
    create(&data, &studio, "分工", SHEET).unwrap();
    fs::write(studio.root.join("Maps/分工/metadata.json"), r#"{"creator":{"name":"XMind"}}"#).unwrap();
    assert_eq!(crate::studio_index::kind("Maps/分工/content.json"), Some("map"));
    assert_eq!(crate::studio_index::kind("Maps/分工/metadata.json"), None);
    assert_eq!(crate::studio_index::kind("Maps/单个.json"), Some("map"));
    let c = crate::studio_index::open(&data).unwrap();
    crate::studio_index::sync(&c, &studio, &["Maps".into()], false, false).unwrap();
    let (title, kind): (String, String) =
        c.query_row("SELECT title, kind FROM search.studio_files WHERE path = 'Maps/分工/content.json'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((title.as_str(), kind.as_str()), ("分工", "map"));
    let n: i64 = c.query_row("SELECT COUNT(*) FROM search.studio_files WHERE path LIKE 'Maps/%'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    let body: String = c.query_row("SELECT raw FROM search.studio_fts f JOIN search.studio_files s ON s.rowid = f.rowid WHERE s.path = 'Maps/分工/content.json'", [], |r| r.get(0)).unwrap();
    assert!(body.contains("市场范围 [P3]") && !body.contains("org.xmind") && !body.contains("r1"));
}

#[test]
fn saves_within_an_hour_count_as_one_edit() {
    let (data, studio) = setup("maps-edits");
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
