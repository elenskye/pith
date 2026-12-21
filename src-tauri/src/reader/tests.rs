use super::*;
use crate::db::tests::memory_db;
use crate::search;

/// 文献 1（PDF 子附件 10、HTML 子附件 11、缺失的 PDF 12），独立 PDF 13；文献 2 在回收站，PDF 子附件 20
fn setup() -> Connection {
    let c = memory_db();
    let pdf = "aa".repeat(32);
    let html = "bb".repeat(32);
    c.execute_batch(&format!(
        "INSERT INTO items (id, uid, item_type, title, source, created_at, updated_at, deleted_at) VALUES
           (1, 'I1', 'journalArticle', 'Voting and Efficacy', 'manual', 't', 't', NULL),
           (2, 'I2', 'book', '回收站里的书', 'manual', 't', 't', 't');
         INSERT INTO files (sha256, size, ext, created_at) VALUES ('{pdf}', 1000, 'pdf', 't'), ('{html}', 10, 'html', 't');
         INSERT INTO attachments (id, uid, item_id, kind, sha256, status, title, content_type, created_at, updated_at) VALUES
           (10, 'A10', 1, 'stored', '{pdf}', 'ok', 'Full Text PDF', 'application/pdf', 't', 't'),
           (11, 'A11', 1, 'stored', '{html}', 'ok', 'Snapshot', 'text/html', 't', 't'),
           (12, 'A12', 1, 'stored', NULL, 'missing', 'Gone', 'application/pdf', 't', 't'),
           (13, 'A13', NULL, 'stored', '{pdf}', 'ok', NULL, NULL, 't', 't'),
           (20, 'A20', 2, 'stored', '{pdf}', 'ok', '书', 'application/pdf', 't', 't');"
    ))
    .unwrap();
    search::rebuild(&c).unwrap();
    c
}

const LETTER: [f64; 4] = [0.0, 0.0, 612.0, 792.0];

fn hl(att: i64, rects: Vec<[f64; 4]>, text: &str) -> NewAnnotation {
    NewAnnotation {
        attachment_id: att,
        kind: "highlight".into(),
        page_index: 2,
        page_label: Some("47".into()),
        page_box: LETTER,
        rects,
        text: Some(text.into()),
        comment: None,
        color: None,
        char_offset: Some(123),
        ..NewAnnotation::blank()
    }
}

/// 不是文字标注的一条（第 1 页）
fn other(att: i64, kind: &str, rects: Vec<[f64; 4]>) -> NewAnnotation {
    NewAnnotation { attachment_id: att, kind: kind.into(), page_index: 0, page_box: LETTER, rects, ..NewAnnotation::blank() }
}

fn hits(c: &Connection, q: &str) -> Vec<search::DocRef> {
    let mut v: Vec<_> = search::query(c, q).unwrap().unwrap_or_default().into_keys().collect();
    v.sort();
    v
}

#[test]
fn reader_get_checks_the_file() {
    let c = setup();
    let d = reader_get(&c, 10).unwrap();
    assert_eq!((d.title.as_str(), d.size, d.readonly.as_deref(), d.state.as_ref()), ("Full Text PDF", Some(1000), None, None));
    assert_eq!(d.parent.as_ref().map(|p| (p.kind.as_str(), p.id)), Some(("item", 1)));
    // 没有标题、没有 MIME 类型：按扩展名认出 PDF
    let d = reader_get(&c, 13).unwrap();
    assert_eq!((d.title.as_str(), d.parent.is_none()), ("PDF", true));
    assert!(reader_get(&c, 11).unwrap_err().contains("不是 PDF"));
    assert!(reader_get(&c, 12).unwrap_err().contains("缺失"));
    assert!(reader_get(&c, 99).unwrap_err().contains("找不到"));
    assert!(reader_get(&c, 20).unwrap().readonly.unwrap().contains("所属文献在回收站"));
    c.execute("UPDATE attachments SET deleted_at = 't' WHERE id = 13", []).unwrap();
    assert!(reader_get(&c, 13).unwrap().readonly.unwrap().contains("附件在回收站"));
}

#[test]
fn reading_position_is_kept_in_zotero_shape() {
    let c = setup();
    let raw = json!({"pageIndex": 3, "scale": "page-width", "top": 612.456, "left": -8, "rotation": 0, "sidebarOpen": true, "junk": "x"});
    reader_save_state(&c, 10, &raw).unwrap();
    let s = reader_get(&c, 10).unwrap().state.unwrap();
    assert_eq!(s, json!({"pageIndex": 3, "scale": "page-width", "top": 612.46, "left": -8.0, "rotation": 0}));
    // 再存覆盖；数字缩放；不合理的值丢掉
    reader_save_state(&c, 10, &json!({"pageIndex": 0, "scale": 1.5, "top": "x", "rotation": 45})).unwrap();
    assert_eq!(reader_get(&c, 10).unwrap().state.unwrap(), json!({"pageIndex": 0, "scale": 1.5}));
    let n: i64 = c.query_row("SELECT COUNT(*) FROM reader_states", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    assert!(clean_state(&json!({"scale": 1})).is_err(), "必须有页码");
    assert!(clean_state(&json!({"pageIndex": -1})).is_err());
    assert!(clean_state(&json!([1])).is_err());
    assert_eq!(clean_state(&json!({"pageIndex": 1, "scale": 99})).unwrap(), json!({"pageIndex": 1}));
    assert!(reader_save_state(&c, 99, &json!({"pageIndex": 0})).is_err());
    // 回收站里的也能记；附件删掉，阅读位置随之删除
    reader_save_state(&c, 20, &json!({"pageIndex": 5})).unwrap();
    c.execute("DELETE FROM attachments WHERE id = 20", []).unwrap();
    let n: i64 = c.query_row("SELECT COUNT(*) FROM reader_states WHERE attachment_id = 20", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
}

#[test]
fn local_reader_states_keep_only_recent_files_across_reopen() {
    let dir = crate::db::tests::temp_dir("local-reader-states");
    let path = dir.join("library.db");
    let mut c = crate::db::open(&path).unwrap();
    crate::db::migrate(&mut c, crate::db::MIGRATIONS, &dir.join("backups")).unwrap();
    c.execute(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i < ?1)
         INSERT INTO local_reader_states (sha256, state, updated_at)
         SELECT printf('%064x', i), '{\"pageIndex\":0}', '2000-01-01T00:00:00.000Z' FROM n",
        [LOCAL_STATE_LIMIT],
    ).unwrap();
    let first = format!("{:064x}", 1);
    let second = format!("{:064x}", 2);
    let newest = format!("{:064x}", LOCAL_STATE_LIMIT + 1);
    let reading = json!({"pageIndex": 4, "scale": "page-width"});
    local_save_state(&c, &first, &reading).unwrap();
    local_save_state(&c, &newest, &json!({"pageIndex": 1, "scale": 2})).unwrap();
    assert!(local_save_state(&c, &first, &json!({"scale": 1})).is_err());
    drop(c);
    let c = crate::db::open(&path).unwrap();
    assert_eq!(local_state(&c, &first).unwrap(), Some(reading));
    assert!(local_state(&c, &second).unwrap().is_none());
    assert_eq!(local_state(&c, &newest).unwrap(), Some(json!({"pageIndex": 1, "scale": 2.0})));
    assert_eq!(c.query_row("SELECT COUNT(*) FROM local_reader_states", [], |r| r.get::<_, i64>(0)).unwrap(), LOCAL_STATE_LIMIT);
}

#[test]
fn rects_merge_into_lines() {
    // 第一行三段（span 之间有小空隙，有一段重复）、第二行两段、上下颠倒的矩形、太小的、超出页面的
    let raw = [
        [72.0, 700.0, 150.2, 712.0],
        [150.5, 700.4, 300.0, 711.6],
        [150.5, 700.4, 300.0, 711.6],
        [300.0, 712.0, 350.0, 700.0],
        [72.0, 686.0, 200.0, 698.0],
        [201.0, 686.0, 260.0, 698.0],
        [10.0, 10.0, 10.2, 20.0],
        [600.0, 500.0, 700.0, 512.0],
    ];
    assert_eq!(
        merge_rects(&raw, LETTER),
        vec![[72.0, 700.0, 350.0, 712.0], [72.0, 686.0, 260.0, 698.0], [600.0, 500.0, 612.0, 512.0]],
        "从上到下；同一行并成一个；裁到页面里"
    );
    // 两栏：同一高度、隔着栏间距的不并
    let cols = [[72.0, 700.0, 290.0, 712.0], [322.0, 700.0, 540.0, 712.0]];
    assert_eq!(merge_rects(&cols, LETTER), cols.to_vec());
    // 取 3 位小数
    assert_eq!(merge_rects(&[[1.23456, 2.0, 50.98765, 14.0]], LETTER), vec![[1.235, 2.0, 50.988, 14.0]]);
    assert!(merge_rects(&[[f64::NAN, 0.0, 1.0, 1.0], [5.0, 5.0, 5.0, 9.0]], LETTER).is_empty());
}

#[test]
fn sort_keys_match_zotero() {
    assert_eq!(sort_key(0, 123, 79.9), "00000|000123|00079");
    assert_eq!(sort_key(12, 0, -3.0), "00012|000000|00000");
    assert_eq!(sort_key(1, 5_000_000, f64::NAN), "00001|999999|00000");
}

#[test]
fn highlight_is_stored_like_zotero() {
    let c = setup();
    let n = hl(10, vec![[72.0, 700.0, 300.0, 712.0], [72.0, 686.0, 200.0, 698.0]], "The effi-\ncacy  of\nvoting");
    let (a, refs) = annotation_create(&c, &n).unwrap();
    assert_eq!(refs, vec![search::DocRef::attachment(10)]);
    assert_eq!((a.kind.as_str(), a.page_index, a.page_label.as_deref()), ("highlight", 2, Some("47")));
    assert_eq!(a.text.as_deref(), Some("The efficacy of voting"));
    assert_eq!((a.color.as_deref(), a.comment.as_deref(), a.editable, a.is_external), (Some("#ffd400"), None, true, false));
    assert_eq!(a.sort_key, "00002|000123|00080", "距页顶 = 792 - 712");
    assert_eq!(a.uid.len(), 26);
    let stored: String = c.query_row("SELECT position FROM annotations WHERE id = ?1", [a.id], |r| r.get(0)).unwrap();
    assert_eq!(stored, r#"{"pageIndex":2,"rects":[[72.0,700.0,300.0,712.0],[72.0,686.0,200.0,698.0]]}"#);
    assert_eq!(a.position, json!({"pageIndex": 2, "rects": [[72.0, 700.0, 300.0, 712.0], [72.0, 686.0, 200.0, 698.0]]}));

    // 下划线、便签；列表按页内顺序
    let mut u = hl(10, vec![[72.0, 300.0, 100.0, 312.0]], "later");
    u.kind = "underline".into();
    u.color = Some("#2EA8E5".into());
    u.comment = Some("  看这里  ".into());
    let (u, _) = annotation_create(&c, &u).unwrap();
    assert_eq!((u.color.as_deref(), u.comment.as_deref()), (Some("#2ea8e5"), Some("看这里")));
    let mut note = hl(10, vec![[500.0, 750.0, 522.0, 772.0]], "");
    note.kind = "note".into();
    note.text = None;
    note.page_index = 0;
    note.char_offset = None;
    let (note, _) = annotation_create(&c, &note).unwrap();
    assert_eq!((note.text, note.sort_key.as_str()), (None, "00000|000000|00020"));
    let ids: Vec<i64> = annotations_list(&c, 10).unwrap().iter().map(|a| a.id).collect();
    assert_eq!(ids, vec![note.id, a.id, u.id]);
}

#[test]
fn bad_annotations_are_refused() {
    let c = setup();
    let ok = || hl(10, vec![[72.0, 700.0, 300.0, 712.0]], "text");
    let e = |n: NewAnnotation| annotation_create(&c, &n).unwrap_err();
    assert!(e(hl(11, vec![[72.0, 700.0, 300.0, 712.0]], "x")).contains("只能给 PDF"));
    assert!(e(hl(20, vec![[72.0, 700.0, 300.0, 712.0]], "x")).contains("回收站"));
    assert!(e(hl(99, vec![[72.0, 700.0, 300.0, 712.0]], "x")).contains("找不到"));
    assert!(e(hl(10, vec![[72.0, 700.0, 300.0, 712.0]], " \n ")).contains("没有选中文字"));
    assert!(e(hl(10, vec![], "x")).contains("没有选中内容"));
    assert!(e(hl(10, vec![[900.0, 900.0, 950.0, 950.0]], "x")).contains("不在页面上"));
    assert!(e(NewAnnotation { color: Some("yellow".into()), ..ok() }).contains("颜色"));
    assert!(e(NewAnnotation { kind: "image".into(), ..ok() }).contains("不支持"));
    assert!(e(NewAnnotation { page_index: -1, ..ok() }).contains("页码"));
    assert!(e(NewAnnotation { page_box: [0.0, 0.0, 0.0, 0.0], ..ok() }).contains("页面大小"));
    assert!(e(NewAnnotation { text: Some("字".repeat(20_001)), ..ok() }).contains("太长"));
    let n: i64 = c.query_row("SELECT COUNT(*) FROM annotations", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
}

#[test]
fn edit_delete_restore_and_search() {
    let c = setup();
    let (a, refs) = annotation_create(&c, &hl(10, vec![[72.0, 700.0, 300.0, 712.0]], "deliberative democracy")).unwrap();
    search::update(&c, &refs).unwrap();
    assert_eq!(hits(&c, "deliberative"), vec![search::DocRef::item(1)], "标注原文并进所属文献");

    let (b, refs) = annotation_update(&c, a.id, &AnnotationPatch { color: Some("#ff6666".into()), comment: Some("核心概念".into()), text: None, ..Default::default() }).unwrap();
    search::update(&c, &refs).unwrap();
    assert_eq!((b.color.as_deref(), b.comment.as_deref(), b.text.as_deref()), (Some("#ff6666"), Some("核心概念"), Some("deliberative democracy")));
    assert!(b.updated_at >= a.updated_at);
    assert_eq!(hits(&c, "核心概念"), vec![search::DocRef::item(1)]);
    let (b, _) = annotation_update(&c, a.id, &AnnotationPatch { comment: Some("  ".into()), text: Some("deliberative democracy (Habermas)".into()), ..Default::default() }).unwrap();
    assert_eq!((b.comment, b.text.as_deref(), b.color.as_deref()), (None, Some("deliberative democracy (Habermas)"), Some("#ff6666")));

    let refs = annotations_delete(&c, &[a.id]).unwrap();
    search::update(&c, &refs).unwrap();
    assert!(annotations_list(&c, 10).unwrap().is_empty());
    assert!(hits(&c, "deliberative").is_empty());
    assert!(annotations_delete(&c, &[a.id]).unwrap_err().contains("已经删除"));
    assert!(annotation_update(&c, a.id, &AnnotationPatch::default()).unwrap_err().contains("已经删除"));
    let refs = annotations_restore(&c, &[a.id]).unwrap();
    search::update(&c, &refs).unwrap();
    assert_eq!(annotations_list(&c, 10).unwrap().len(), 1);
    assert_eq!(hits(&c, "deliberative"), vec![search::DocRef::item(1)]);
    assert!(annotations_restore(&c, &[a.id]).unwrap_err().contains("没有被删除"));
    assert!(annotations_delete(&c, &[]).is_err());

    // 独立 PDF 的标注进它自己的文档
    let (_, refs) = annotation_create(&c, &hl(13, vec![[72.0, 700.0, 300.0, 712.0]], "standalone excerpt")).unwrap();
    search::update(&c, &refs).unwrap();
    assert_eq!(hits(&c, "standalone"), vec![search::DocRef::attachment(13)]);
}

#[test]
fn imported_and_trashed_annotations_are_read_only() {
    let c = setup();
    // 模仿 Zotero 导入：来自 PDF 文件本身（external）、带标签、带作者；另一条在回收站附件上
    c.execute_batch(
        r#"INSERT INTO annotations (id, uid, attachment_id, kind, page_index, page_label, position, sort_key, text, comment, color, author_name, is_external, created_at, updated_at)
           VALUES (1, 'Z1', 10, 'highlight', 0, '1', '{"pageIndex":0,"rects":[[10.5,20,30,40]]}', '00000|000010|00700', 'zotero text', NULL, '#5fb236', 'Someone', 1, 't', 't'),
                  (2, 'Z2', 10, 'ink', 1, '2', '{"pageIndex":1,"width":2,"paths":[[1,2,3,4]]}', '00001|000000|00010', NULL, 'ink note', '#aaaaaa', NULL, 0, 't', 't'),
                  (3, 'Z3', 10, 'image', 1, '2', 'not json', '00001|000000|00500', NULL, NULL, NULL, NULL, 0, 't', 't'),
                  (4, 'Z4', 20, 'highlight', 0, '1', '{"pageIndex":0,"rects":[[1,1,9,9]]}', '00000|000000|00000', 'in trash', NULL, NULL, NULL, 0, 't', 't');
           INSERT INTO tags (id, name) VALUES (1, '重点');
           INSERT INTO annotation_tags (annotation_id, tag_id) VALUES (1, 1);"#,
    )
    .unwrap();
    let list = annotations_list(&c, 10).unwrap();
    assert_eq!(list.iter().map(|a| a.id).collect::<Vec<_>>(), vec![1, 2, 3]);
    assert_eq!((list[0].tags.clone(), list[0].author_name.as_deref(), list[0].is_external, list[0].editable), (vec!["重点".to_string()], Some("Someone"), true, false));
    assert_eq!(list[0].position["rects"][0][0], json!(10.5));
    assert!(list[1].editable && list[1].position["paths"].is_array());
    assert_eq!(list[2].position, Value::Null, "坏的位置不挡列表");
    assert!(annotation_update(&c, 1, &AnnotationPatch::default()).unwrap_err().contains("PDF 文件本身"));
    assert!(annotations_delete(&c, &[2, 1]).is_err());
    assert_eq!(annotations_list(&c, 10).unwrap().len(), 3, "一条不能删就整批不删");
    let trashed = annotations_list(&c, 20).unwrap();
    assert!(!trashed[0].editable);
    assert!(annotations_delete(&c, &[4]).unwrap_err().contains("回收站"));
}

#[test]
fn seven_kinds_are_stored_and_moved() {
    let c = setup();
    // 删除线：和高亮一样要选中的字
    let mut st = hl(10, vec![[72.0, 600.0, 200.0, 612.0]], "struck words");
    st.kind = "strikeout".into();
    let (a, _) = annotation_create(&c, &st).unwrap();
    assert_eq!((a.kind.as_str(), a.text.as_deref()), ("strikeout", Some("struck words")));
    // 文本框：一个框、字、字号
    let mut tb = other(10, "text", vec![[100.0, 500.0, 280.0, 540.0]]);
    tb.text = Some("写在页上的字".into());
    tb.font_size = Some(14.0);
    let (t, _) = annotation_create(&c, &tb).unwrap();
    assert_eq!((t.text.as_deref(), t.position["fontSize"].as_f64()), (Some("写在页上的字"), Some(14.0)));
    // 手绘：几笔（Zotero 的 paths），外框只用来排序
    let mut ink = other(10, "ink", vec![]);
    ink.paths = Some(vec![vec![10.0, 10.0, 20.0, 30.0, 40.0, 35.0]]);
    ink.width = Some(3.0);
    let (i, _) = annotation_create(&c, &ink).unwrap();
    assert_eq!(i.position["paths"][0].as_array().unwrap().len(), 6);
    assert_eq!(i.position["width"], 3.0);
    assert!(i.position.get("rects").is_none(), "手绘照 Zotero 只存 paths");
    // 形状：矩形一个框；箭头另记起点终点
    let mut arrow = other(10, "shape", vec![[50.0, 50.0, 150.0, 90.0]]);
    arrow.shape = Some("arrow".into());
    arrow.points = Some([50.0, 50.0, 150.0, 90.0]);
    let (s, _) = annotation_create(&c, &arrow).unwrap();
    assert_eq!((s.position["shape"].as_str(), s.position["points"][2].as_f64()), (Some("arrow"), Some(150.0)));
    let mut bad = other(10, "shape", vec![[1.0, 1.0, 9.0, 9.0]]);
    bad.shape = Some("star".into());
    assert!(annotation_create(&c, &bad).is_err());
    bad.shape = Some("line".into());
    assert!(annotation_create(&c, &bad).unwrap_err().contains("起点"));
    // 挪：框、笔画、起点终点一起挪；文字标注不能挪
    let moved = annotation_update(&c, s.id, &AnnotationPatch { moved: Some([10.0, -5.0]), ..Default::default() }).unwrap().0;
    assert_eq!(moved.position["rects"][0][0].as_f64(), Some(60.0));
    assert_eq!(moved.position["points"][1].as_f64(), Some(45.0));
    let moved = annotation_update(&c, i.id, &AnnotationPatch { moved: Some([1.0, 1.0]), ..Default::default() }).unwrap().0;
    assert_eq!(moved.position["paths"][0][1].as_f64(), Some(11.0));
    assert!(annotation_update(&c, a.id, &AnnotationPatch { moved: Some([1.0, 1.0]), ..Default::default() }).unwrap_err().contains("不能挪"));
    // 文本框改字
    let changed = annotation_update(&c, t.id, &AnnotationPatch { text: Some("改过的字".into()), ..Default::default() }).unwrap().0;
    assert_eq!(changed.text.as_deref(), Some("改过的字"));
}

#[test]
fn annotations_export_into_a_copy() {
    use engine_pdf::samples::Sample;
    let c = setup();
    let mut list = Vec::new();
    list.push(annotation_create(&c, &hl(10, vec![[72.0, 700.0, 300.0, 712.0], [72.0, 686.0, 250.0, 698.0]], "two lines")).unwrap().0);
    let mut note = other(10, "note", vec![[500.0, 700.0, 522.0, 722.0]]);
    note.comment = Some("看这里".into());
    list.push(annotation_create(&c, &note).unwrap().0);
    let mut ink = other(10, "ink", vec![]);
    ink.paths = Some(vec![vec![100.0, 100.0, 120.0, 140.0, 160.0, 150.0]]);
    list.push(annotation_create(&c, &ink).unwrap().0);
    let mut sh = other(10, "shape", vec![[200.0, 200.0, 300.0, 260.0]]);
    sh.shape = Some("ellipse".into());
    list.push(annotation_create(&c, &sh).unwrap().0);
    let mut tb = other(10, "text", vec![[100.0, 400.0, 300.0, 440.0]]);
    tb.text = Some("文本框".into());
    list.push(annotation_create(&c, &tb).unwrap().0);
    for a in &mut list {
        a.page_index = a.page_index.min(2);
    }
    let src = Sample::TextEn.generate().unwrap();
    let (out, n) = export::annotated(&src, &list, None).unwrap();
    assert_eq!(n, 5);
    assert_ne!(out, src);
    let doc = engine_pdf::Document::from_bytes(&out).unwrap();
    let on1 = doc.annotations(1).unwrap();
    let on3 = doc.annotations(3).unwrap();
    assert_eq!(on3.len(), 1, "高亮在第 3 页（page_index 2）");
    assert_eq!(on1.len(), 4, "便签、手绘、椭圆、文本框在第 1 页");
    assert!(on1.iter().any(|a| a.contents.as_deref() == Some("看这里")));
    // 颜色
    let c0 = export::color(Some("#ff8000"));
    assert!((c0.red - 1.0).abs() < 1e-9 && (c0.green - 128.0 / 255.0).abs() < 1e-9 && c0.blue == 0.0);
}

// ---------------- 1.2.0 第 5 期：整理页面、填表、签名、密码 ----------------

fn temp_store(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("pith-reader-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn req(made: copy::Made, plan: serde_json::Value) -> copy::CopyRequest {
    serde_json::from_value(json!({ "made": made, "plan": plan })).unwrap()
}

#[test]
fn copy_titles_and_page_maps() {
    use copy::{Made, copy_title, page_map};
    assert_eq!(copy_title("Full Text PDF", Made::Organized), "Full Text PDF（整理过）");
    assert_eq!(copy_title("Zhang - 2021 - 示例.pdf", Made::Signed), "Zhang - 2021 - 示例（签好的）");
    assert_eq!(copy_title("论文（整理过）（填好的）.PDF", Made::Signed), "论文（签好的）", "以前加的去掉");
    assert_eq!(copy_title("  ", Made::Unlocked), "PDF（去掉密码）");
    assert_eq!(page_map(None, 3), vec![(1, 1), (2, 2), (3, 3)]);
    let picks: Vec<engine_pdf::edit::Pick> = serde_json::from_value(json!([
        { "source": 0, "page": 3, "rotate": 90 }, { "source": 1, "page": 1 }, { "source": 0, "page": 1 }, { "source": 0, "page": 3 }
    ]))
    .unwrap();
    assert_eq!(page_map(Some(&picks), 3), vec![(3, 1), (1, 3), (3, 4)], "第 2 页删了；第 3 页复制了两份；插进来的页没有");
}

#[test]
fn organized_copy_is_a_new_attachment_with_marks_following_pages() {
    use engine_pdf::samples::Sample;
    let c = setup();
    let dir = temp_store("organize");
    let studio = crate::studio::Studio::new(dir.clone());
    // 第 1 页一张便签（带标签），第 3 页一条高亮，第 2 页一条手绘
    let mut note = other(10, "note", vec![[500.0, 700.0, 522.0, 722.0]]);
    note.comment = Some("看这里".into());
    let note = annotation_create(&c, &note).unwrap().0;
    c.execute("INSERT INTO tags (id, name) VALUES (77, '要紧')", []).unwrap();
    c.execute("INSERT INTO annotation_tags (annotation_id, tag_id, kind) VALUES (?1, 77, 'manual')", [note.id]).unwrap();
    annotation_create(&c, &hl(10, vec![[72.0, 700.0, 300.0, 712.0]], "third page")).unwrap();
    let mut ink = other(10, "ink", vec![]);
    ink.page_index = 1;
    ink.paths = Some(vec![vec![100.0, 100.0, 120.0, 140.0]]);
    annotation_create(&c, &ink).unwrap();
    let src = Sample::TextEn.generate().unwrap();
    // 第 3 页转 90° 放最前，删掉第 2 页，第 1 页放后面
    let r = req(copy::Made::Organized, json!({ "pages": [{ "source": 0, "page": 3, "rotate": 90 }, { "source": 0, "page": 1, "rotate": 0 }] }));
    let (out, flattened, total) = copy::make(&src, None, &r).unwrap();
    assert!(!flattened);
    let doc = engine_pdf::Document::from_bytes(&out).unwrap();
    assert_eq!(doc.page_count(), 2);
    let map = copy::page_map(r.plan.pages.as_deref(), total);
    let (made, refs) = copy::save_as_attachment(&c, &studio, 10, &out, r.made, &map, flattened).unwrap();
    assert_eq!((made.title.as_str(), made.annotations), ("Full Text PDF（整理过）", 2), "手绘在删掉的第 2 页上，不带");
    assert!(refs.contains(&DocRef::attachment(made.id)) && refs.contains(&DocRef::item(1)));
    let parent: Option<i64> = c.query_row("SELECT item_id FROM attachments WHERE id = ?1", [made.id], |r| r.get(0)).unwrap();
    assert_eq!(parent, Some(1), "挂在同一条文献下");
    let copied = annotations_list(&c, made.id).unwrap();
    let hl3 = copied.iter().find(|a| a.kind == "highlight").unwrap();
    assert_eq!((hl3.page_index, hl3.position["pageIndex"].as_i64(), &hl3.sort_key[..6]), (0, Some(0), "00000|"), "第 3 页挪成第 1 页");
    let n1 = copied.iter().find(|a| a.kind == "note").unwrap();
    assert_eq!((n1.page_index, n1.comment.as_deref(), n1.tags.clone()), (1, Some("看这里"), vec!["要紧".to_string()]));
    assert_eq!(annotations_list(&c, 10).unwrap().len(), 3, "原附件的标注不动");
    // 这份是真的 PDF，能读回
    // 放在同一条文献的文件夹里，从 Studio 能读回
    let rel: String = c.query_row("SELECT path FROM attachments WHERE id = ?1", [made.id], |r| r.get(0)).unwrap();
    assert!(rel.starts_with("Library/1/") && rel.ends_with(".pdf"), "{rel}");
    assert_eq!(std::fs::read(studio.abs(&rel).unwrap()).unwrap(), out);
    // 回收站里的不能另存；没有改动的不存
    assert!(copy::save_as_attachment(&c, &studio, 20, &out, r.made, &map, false).unwrap_err().contains("回收站"));
    assert!(copy::make(&src, None, &req(copy::Made::Organized, json!({}))).unwrap_err().contains("没有改动"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 另存到一半没成（复制标注时出错）：库里没有新附件，Library 里也不留新放的文件
#[test]
fn failed_copy_leaves_no_file_in_the_library() {
    use engine_pdf::samples::Sample;
    let c = setup();
    let dir = temp_store("copy-rollback");
    let studio = crate::studio::Studio::new(dir.clone());
    annotation_create(&c, &hl(10, vec![[72.0, 700.0, 300.0, 712.0]], "third page")).unwrap();
    c.execute_batch("CREATE TEMP TRIGGER no_copies BEFORE INSERT ON annotations WHEN NEW.attachment_id <> 10 BEGIN SELECT RAISE(ABORT, '不让复制'); END;").unwrap();
    let src = Sample::TextEn.generate().unwrap();
    let r = req(copy::Made::Organized, json!({ "pages": [{ "source": 0, "page": 3, "rotate": 90 }] }));
    let (out, flattened, total) = copy::make(&src, None, &r).unwrap();
    let map = copy::page_map(r.plan.pages.as_deref(), total);
    let before: i64 = c.query_row("SELECT COUNT(*) FROM attachments", [], |r| r.get(0)).unwrap();
    assert!(copy::save_as_attachment(&c, &studio, 10, &out, r.made, &map, flattened).is_err());
    assert_eq!(c.query_row("SELECT COUNT(*) FROM attachments", [], |r| r.get::<_, i64>(0)).unwrap(), before);
    let files: Vec<_> = walkdir(&studio.library());
    assert!(files.is_empty(), "{files:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

fn walkdir(d: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        if e.file_type().unwrap().is_dir() {
            out.extend(walkdir(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

#[test]
fn filled_and_signed_copies() {
    use engine_pdf::samples::Sample;
    let form = Sample::Form.generate().unwrap();
    let info = copy::info(&form, None).unwrap();
    assert!(info.fields.iter().any(|f| f.name == "name"), "表单的字段交给套件");
    let (out, flattened, _) = copy::make(&form, None, &req(copy::Made::Filled, json!({ "fill": [{ "name": "name", "value": "张三" }, { "name": "agree", "value": true }] }))).unwrap();
    assert!(!flattened);
    let doc = engine_pdf::Document::from_bytes(&out).unwrap();
    let fields = doc.fields(&engine_pdf::Cancel::new()).unwrap();
    let name = fields.iter().find(|f| f.name == "name").unwrap();
    assert_eq!(name.value, Some(engine_pdf::edit::FieldValue::Text("张三".into())));
    // 有表单的调了页序：自动烧平
    let (_, flattened, _) = copy::make(&form, None, &req(copy::Made::Organized, json!({ "pages": [{ "source": 0, "page": 1, "rotate": 90 }] }))).unwrap();
    assert!(flattened, "转了页的表单烧平");
    // 签名：一张图放在第 1 页
    const PNG: [u8; 67] = [
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
        0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
        0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let src = Sample::TextEn.generate().unwrap();
    let sign = json!({ "add": [{ "source": 0, "page": 1, "rect": { "x": 300, "y": 100, "width": 120, "height": 40 }, "kind": "image", "format": "png", "bytes": PNG.to_vec() }] });
    let (out, _, _) = copy::make(&src, None, &req(copy::Made::Signed, sign)).unwrap();
    let doc = engine_pdf::Document::from_bytes(&out).unwrap();
    assert!(doc.annotations(1).unwrap().iter().any(|a| matches!(a.kind, engine_pdf::edit::AnnotationKind::Image)), "签名是第 1 页上的一张图");
}

#[test]
fn passwords_lock_a_copy_and_unlock_into_the_library() {
    use engine_pdf::samples::{LOCKED_PASSWORD, Sample};
    use zeroize::Zeroizing;
    let locked = Sample::Locked.generate().unwrap();
    assert!(copy::info(&locked, None).unwrap_err().contains("有密码"));
    assert!(copy::info(&locked, Some(&Zeroizing::new("wrong".into()))).unwrap_err().contains("密码不对"));
    let user = Zeroizing::new(LOCKED_PASSWORD.to_string());
    assert!(copy::info(&locked, Some(&user)).unwrap().encrypted);
    // 有密码的只能去掉密码；只有打开密码不够，要权限密码
    assert!(copy::make(&locked, Some(&user), &req(copy::Made::Organized, json!({ "pages": [{ "source": 0, "page": 1 }] }))).unwrap_err().contains("去掉密码"));
    assert!(copy::make(&locked, Some(&user), &req(copy::Made::Unlocked, json!({}))).unwrap_err().contains("权限密码"));
    let owner = Zeroizing::new("engine-pdf-fixture-owner".to_string());
    let (open, _, _) = copy::make(&locked, Some(&owner), &req(copy::Made::Unlocked, json!({}))).unwrap();
    assert!(!engine_pdf::Document::from_bytes(&open).unwrap().info().encrypted, "去掉了密码");
    assert!(copy::make(&open, None, &req(copy::Made::Unlocked, json!({}))).unwrap_err().contains("没有密码"));
    // 设密码：打开要密码
    let plain = Sample::TextEn.generate().unwrap();
    let lr = |restrict: bool| copy::LockRequest { path: String::new(), password: " 1234 ".into(), restrict, with_marks: false };
    let out = copy::locked(&plain, None, &lr(false), &[]).unwrap();
    assert!(matches!(engine_pdf::Document::from_bytes(&out), Err(engine_pdf::Error::Locked)));
    let d = engine_pdf::Document::from_bytes_with_password(&out, &Zeroizing::new("1234".into())).unwrap();
    assert_eq!(d.page_count(), engine_pdf::Document::from_bytes(&plain).unwrap().page_count());
    // 能打开，打印、复制、改要密码
    let out = copy::locked(&plain, None, &lr(true), &[]).unwrap();
    let d = engine_pdf::Document::from_bytes(&out).unwrap();
    let info = d.info();
    assert!(info.encrypted && !info.permissions.print && !info.permissions.copy);
    assert!(copy::locked(&plain, None, &copy::LockRequest { password: "  ".into(), ..lr(false) }, &[]).unwrap_err().contains("空"));
    // 带上库里的标注
    let c = setup();
    let a = annotation_create(&c, &hl(10, vec![[72.0, 700.0, 300.0, 712.0]], "third page")).unwrap().0;
    let out = copy::locked(&plain, None, &copy::LockRequest { with_marks: true, ..lr(false) }, &[a]).unwrap();
    let d = engine_pdf::Document::from_bytes_with_password(&out, &Zeroizing::new("1234".into())).unwrap();
    assert_eq!(d.annotations(3).unwrap().len(), 1);
}

#[test]
fn signatures_are_kept_for_next_time() {
    let c = setup();
    let t = signatures::add(&c, "text", &json!({ "text": "  张三 ", "fontFamily": "Newsreader", "junk": 1 })).unwrap();
    assert_eq!(t.data, json!({ "text": "张三", "fontFamily": "Newsreader" }));
    let d = signatures::add(&c, "draw", &json!({ "strokes": [[{ "x": 1.234, "y": 2 }, { "x": 3, "y": 4 }], []], "width": 300, "height": 120, "thickness": 2 })).unwrap();
    assert_eq!(d.data["strokes"].as_array().unwrap().len(), 1, "空的一笔丢掉");
    assert_eq!(signatures::add(&c, "text", &json!({ "text": "张三", "fontFamily": "Newsreader" })).unwrap().id, t.id, "一样的不重复存");
    assert!(signatures::add(&c, "image", &json!({ "dataUrl": "data:text/html;base64,AAAA" })).unwrap_err().contains("PNG"));
    assert!(signatures::add(&c, "text", &json!({ "text": " " })).unwrap_err().contains("空"));
    assert!(signatures::add(&c, "draw", &json!({ "strokes": [], "width": 1, "height": 1 })).is_err());
    assert!(signatures::add(&c, "seal", &json!({})).is_err());
    let img = signatures::add(&c, "image", &json!({ "dataUrl": "data:image/png;base64,iVBORw0KGgo=" })).unwrap();
    assert_eq!(signatures::list(&c).unwrap().len(), 3);
    signatures::used(&c, d.id).unwrap();
    assert!(signatures::used(&c, 999).is_err());
    signatures::delete(&c, img.id).unwrap();
    let ids: Vec<i64> = signatures::list(&c).unwrap().iter().map(|s| s.id).collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&d.id) && ids.contains(&t.id));
}

#[test]
fn highlight_across_pages_is_one_annotation() {
    let c = setup();
    // 第 3 页最后一行接到第 4 页第一行（Zotero 的 nextPageRects），下一页小一点
    let mut a = hl(10, vec![[72.0, 60.0, 540.0, 72.0]], "ends here and goes on");
    a.next_page_rects = Some(vec![[72.0, 700.0, 300.0, 712.0], [301.0, 700.0, 380.0, 712.0], [9.0, 9.0, 9.2, 9.2]]);
    a.next_page_box = Some([0.0, 0.0, 595.0, 720.0]);
    let (h, _) = annotation_create(&c, &a).unwrap();
    assert_eq!(h.position["nextPageRects"], json!([[72.0, 700.0, 380.0, 712.0]]), "下一页的也合并、丢掉太小的");
    // 导出：两页各一项
    let marks = export::marks(&h);
    assert_eq!(marks.iter().map(|m| m.page).collect::<Vec<_>>(), vec![3, 4]);
    // 不是文字标注的不认 nextPageRects
    let mut note = other(10, "note", vec![[500.0, 700.0, 522.0, 722.0]]);
    note.next_page_rects = Some(vec![[1.0, 1.0, 50.0, 50.0]]);
    assert!(annotation_create(&c, &note).unwrap().0.position.get("nextPageRects").is_none());
}

#[test]
fn highlight_across_pages_follows_organized_pages() {
    let c = setup();
    let mut a = hl(10, vec![[72.0, 60.0, 540.0, 72.0]], "across");
    a.page_index = 0;
    a.next_page_rects = Some(vec![[72.0, 700.0, 300.0, 712.0]]);
    annotation_create(&c, &a).unwrap();
    let copy_with = |map: &[(u32, u32)], to: i64| {
        c.execute(&format!("INSERT INTO attachments (id, uid, item_id, kind, sha256, status, title, content_type, created_at, updated_at) VALUES ({to}, 'A{to}', 1, 'stored', '{}', 'ok', 'x', 'application/pdf', 't', 't')", "aa".repeat(32)), []).unwrap();
        copy::copy_annotations(&c, 10, to, map, &[]).unwrap();
        let mut list: Vec<(i64, bool, f64)> = annotations_list(&c, to).unwrap().iter().map(|a| (a.page_index, a.position.get("nextPageRects").is_some(), a.position["rects"][0][1].as_f64().unwrap())).collect();
        list.sort_by_key(|x| x.0);
        list
    };
    // 两页照旧挨着（前面插了一页）：整条跟过去
    assert_eq!(copy_with(&[(1, 2), (2, 3)], 30), vec![(1, true, 60.0)]);
    // 下一页删了：只剩这一页的
    assert_eq!(copy_with(&[(1, 1)], 31), vec![(0, false, 60.0)]);
    // 这一页删了：下一页那一截自己成一条
    assert_eq!(copy_with(&[(2, 1)], 32), vec![(0, false, 700.0)]);
    // 两页换了位置：拆成两条
    assert_eq!(copy_with(&[(2, 1), (1, 2)], 33), vec![(0, false, 700.0), (1, false, 60.0)]);
}

#[test]
fn marks_are_reshaped() {
    let c = setup();
    let reshape = |id: i64, r: Reshaped| annotation_update(&c, id, &AnnotationPatch { reshaped: Some(r), ..Default::default() });
    // 文本框：新框（规整、取三位）
    let mut tb = other(10, "text", vec![[100.0, 500.0, 280.0, 540.0]]);
    tb.text = Some("字".into());
    let t = annotation_create(&c, &tb).unwrap().0;
    let out = reshape(t.id, Reshaped { rects: vec![[300.0, 560.123_456, 100.0, 500.0]], ..Default::default() }).unwrap().0;
    assert_eq!(out.position["rects"], json!([[100.0, 500.0, 300.0, 560.123]]));
    assert_eq!(out.position["fontSize"], 12.0, "别的键不动");
    assert!(reshape(t.id, Reshaped { rects: vec![[1.0, 1.0, 1.5, 9.0]], ..Default::default() }).unwrap_err().contains("太小"));
    // 箭头：框和起点终点
    let mut arrow = other(10, "shape", vec![[50.0, 50.0, 150.0, 90.0]]);
    arrow.shape = Some("arrow".into());
    arrow.points = Some([50.0, 50.0, 150.0, 90.0]);
    let s = annotation_create(&c, &arrow).unwrap().0;
    assert!(reshape(s.id, Reshaped { rects: vec![[40.0, 40.0, 210.0, 100.0]], ..Default::default() }).unwrap_err().contains("起点"));
    let out = reshape(s.id, Reshaped { rects: vec![[40.0, 40.0, 210.0, 100.0]], points: Some([50.0, 50.0, 200.0, 95.0]), ..Default::default() }).unwrap().0;
    assert_eq!(out.position["points"], json!([50.0, 50.0, 200.0, 95.0]));
    // 手绘：笔数、点数对上才收
    let mut ink = other(10, "ink", vec![]);
    ink.paths = Some(vec![vec![10.0, 10.0, 20.0, 30.0]]);
    let i = annotation_create(&c, &ink).unwrap().0;
    let out = reshape(i.id, Reshaped { paths: Some(vec![vec![10.0, 10.0, 30.0, 50.0]]), ..Default::default() }).unwrap().0;
    assert_eq!(out.position["paths"], json!([[10.0, 10.0, 30.0, 50.0]]));
    assert!(reshape(i.id, Reshaped { paths: Some(vec![vec![10.0, 10.0]]), ..Default::default() }).unwrap_err().contains("对不上"));
    // 文字标注、便签不能拉
    let h = annotation_create(&c, &hl(10, vec![[72.0, 700.0, 300.0, 712.0]], "words")).unwrap().0;
    assert!(reshape(h.id, Reshaped { rects: vec![[1.0, 1.0, 50.0, 50.0]], ..Default::default() }).unwrap_err().contains("跟着字"));
    let n = annotation_create(&c, &other(10, "note", vec![[500.0, 700.0, 522.0, 722.0]])).unwrap().0;
    assert!(reshape(n.id, Reshaped { rects: vec![[1.0, 1.0, 50.0, 50.0]], ..Default::default() }).is_err());
}

#[test]
fn made_suffixes_are_recognized() {
    assert_eq!(copy::made_suffix("Full Text PDF（整理过）"), Some("整理过"));
    assert_eq!(copy::made_suffix("申请表（签好的）.pdf"), Some("签好的"));
    assert_eq!(copy::made_suffix("Full Text PDF"), None);
}
