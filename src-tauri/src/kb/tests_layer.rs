//! 原文层（3.2.0 第 1 期）：文献库 PDF、解析好的书、Studio `Sources/` 里能读的文件和网页自己进来；
//! 再同步一遍编号不变，改过的重读、材料不换，没了的标出来；对话照编号读原文。

use std::sync::atomic::AtomicBool;

use engine_pdf::samples::Sample;
use rusqlite::Connection;

use super::{layer, read, store};
use crate::AppState;

const NOW: &str = "2026-12-14T00:00:00Z";

fn ids(c: &Connection, sql: &str) -> Vec<i64> {
    c.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

fn kinds(state: &AppState) -> Vec<(String, Option<String>)> {
    state
        .with_db(|c| {
            let mut st = c.prepare("SELECT kind, source_kind FROM kb_materials ORDER BY id").unwrap();
            Ok(st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect())
        })
        .unwrap()
}

fn sync(state: &AppState) {
    layer::sync(state, &state.studio(), &AtomicBool::new(false)).unwrap();
}

#[test]
fn library_pdfs_books_and_sources_join_one_layer_and_keep_their_numbers() {
    let (_d, state, _item, att) = crate::pdf::tests::library_with("layer-all", "A Paper About Valleys", Sample::Mixed);
    let studio = state.studio();
    // 以前的库：PDF 还没进原文层（入库时会进，这里拿掉看同步补回来）
    state.with_db(|c| c.execute("DELETE FROM kb_materials", []).map_err(|e| e.to_string())).unwrap();
    // 解析好的书
    let book: String = state
        .with_db(|c| {
            c.execute(
                "INSERT INTO concept_texts (uid, source_sha256, format, parser, numbering, title, language, meta, created_at, updated_at) VALUES ('T1', 'x', 'epub', 'p', 'plain', '国富论', 'zh', '{\"creators\":[\"斯密\"]}', ?1, ?1)",
                [NOW],
            )
            .map_err(|e| e.to_string())?;
            Ok("T1".to_string())
        })
        .unwrap();
    // Sources 里的本机文件、隐藏文件、存下的网页（网页的资源文件夹不算原文）
    let files = studio.root.join("Sources/Files");
    std::fs::create_dir_all(files.join("读书")).unwrap();
    std::fs::write(files.join("读书/分工.md"), "# 分工\n\n分工受市场范围的限制。\n\n市场太小，就养不起专做一行的人。\n").unwrap();
    std::fs::write(files.join(".DS_Store"), "x").unwrap();
    let web_rel = "Sources/Web/x.org/页.html";
    std::fs::create_dir_all(studio.root.join("Sources/Web/x.org/页.assets")).unwrap();
    std::fs::write(studio.root.join(web_rel), "<html><body><p>水运打开的市场比陆运大。</p></body></html>").unwrap();
    std::fs::write(studio.root.join("Sources/Web/x.org/页.assets/a.md"), "资源").unwrap();
    state
        .with_db(|c| {
            crate::web::store::save(
                c,
                &crate::web::store::NewPage {
                    url: "https://x.org/a",
                    final_url: "https://x.org/a",
                    title: "水运",
                    sha256: "abc",
                    ext: "html",
                    kind: "html",
                    fetched_at: NOW,
                    path: Some(web_rel),
                    blocks: vec![crate::web::store::NewBlock { role: "body".into(), text: "水运打开的市场比陆运大。".into(), ..Default::default() }],
                    ..Default::default()
                },
                None,
            )
        })
        .unwrap();

    sync(&state);
    let got = kinds(&state);
    assert!(got.contains(&("full".into(), Some("attachment".into()))), "文献库的 PDF：{got:?}");
    assert!(got.contains(&("full".into(), Some("concept_text".into()))), "解析好的书：{got:?}");
    assert!(got.contains(&("web".into(), Some("web_page".into()))), "存下的网页：{got:?}");
    assert_eq!(got.iter().filter(|(k, _)| k == "file").count(), 1, "Sources/Files 里能读的一份，隐藏文件和网页的资源不算：{got:?}");
    let pdf = state.with_db(|c| store::by_source(c, "attachment", &att.to_string())).unwrap().expect("PDF 在原文层里");
    let book = state.with_db(|c| store::by_source(c, "concept_text", &book)).unwrap().expect("书在原文层里");
    assert_ne!(pdf, book);
    // 只有一层
    assert_eq!(state.with_db(|c| Ok(ids(c, "SELECT DISTINCT kb_id FROM kb_materials"))).unwrap().len(), 1);

    // 本机文件切好了段；对话照编号读得到
    let file_uid: String = state.with_db(|c| c.query_row("SELECT uid FROM kb_materials WHERE kind = 'file'", [], |r| r.get(0)).map_err(|e| e.to_string())).unwrap();
    let before = state.with_db(|c| Ok(ids(c, "SELECT p.id FROM passages p JOIN kb_materials m ON m.id = p.material_id WHERE m.kind = 'file' ORDER BY p.id"))).unwrap();
    assert!(!before.is_empty());
    let text = state.with_db(|c| read::read(c, &read::Req { passage: Some(before[0]), scope: "context".into(), around: 2, ..Default::default() })).unwrap();
    assert!(text.contains(&format!("[P{}]", before[0])) && text.contains("市场范围"), "{text}");

    // 再同步一遍：什么都不变，编号不变
    let all = state.with_db(|c| Ok(ids(c, "SELECT id FROM passages ORDER BY id"))).unwrap();
    sync(&state);
    assert_eq!(kinds(&state), got);
    assert_eq!(state.with_db(|c| Ok(ids(c, "SELECT id FROM passages ORDER BY id"))).unwrap(), all, "再同步不重切");

    // 改了文件：同一份材料重读
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(files.join("读书/分工.md"), "# 分工\n\n分工受市场范围的限制。\n\n水运让市场变大。\n").unwrap();
    sync(&state);
    let again: String = state.with_db(|c| c.query_row("SELECT uid FROM kb_materials WHERE kind = 'file'", [], |r| r.get(0)).map_err(|e| e.to_string())).unwrap();
    assert_eq!(again, file_uid, "改过的文件还是那份材料");
    let body: Vec<String> = state
        .with_db(|c| {
            let mut st = c.prepare("SELECT p.text FROM passages p JOIN kb_materials m ON m.id = p.material_id WHERE m.uid = ?1").unwrap();
            Ok(st.query_map([&file_uid], |r| r.get(0)).unwrap().map(Result::unwrap).collect())
        })
        .unwrap();
    assert!(body.iter().any(|t| t.contains("水运让市场变大")), "{body:?}");

    // 删了文件：标出来，不删材料（以前引过的编号还点得开）
    std::fs::remove_file(files.join("读书/分工.md")).unwrap();
    layer::sync_paths(&state, &studio, &["Sources/Files/读书/分工.md"], &AtomicBool::new(false)).unwrap();
    let missing: Option<String> = state.with_db(|c| c.query_row("SELECT missing_at FROM kb_files WHERE copy_path = 'Sources/Files/读书/分工.md'", [], |r| r.get(0)).map_err(|e| e.to_string())).unwrap();
    assert!(missing.is_some(), "没了的标出来");
    assert_eq!(state.with_db(|c| store::material_get(c, &file_uid)).unwrap().uid, file_uid);
}

#[test]
fn a_stopped_sync_writes_nothing() {
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-stop", "Stop", Sample::Mixed);
    state.with_db(|c| c.execute("DELETE FROM kb_materials", []).map_err(|e| e.to_string())).unwrap();
    std::fs::create_dir_all(state.studio().root.join("Sources/Files")).unwrap();
    std::fs::write(state.studio().root.join("Sources/Files/a.txt"), "一段话。").unwrap();
    layer::sync(&state, &state.studio(), &AtomicBool::new(true)).unwrap();
    assert!(kinds(&state).is_empty());
}
