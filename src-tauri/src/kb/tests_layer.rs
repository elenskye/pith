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
    let text = state.with_db(|c| read::read_with_pages(c, &read::Req { passage: Some(before[0]), scope: "context".into(), around: 2, ..Default::default() }, None).map(|r| r.0)).unwrap();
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

/// 一张能认出格式的小图（只看开头的字节）
fn png(tag: &str) -> Vec<u8> {
    [b"\x89PNG\r\n\x1a\n".as_slice(), tag.as_bytes()].concat()
}

/// 「资料.md」那份材料的图：（路径, 出错）
fn image_rows(state: &AppState) -> Vec<(Option<String>, Option<String>)> {
    state
        .with_db(|c| {
            let mut st = c.prepare("SELECT i.path, i.error FROM kb_images i JOIN kb_materials m ON m.id = i.material_id WHERE m.sub LIKE '%资料.md' ORDER BY i.id").unwrap();
            Ok(st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect())
        })
        .unwrap()
}

#[test]
fn 换图提交保留原位复用和仍被引用的图() {
    let (_d, state, _, _) = crate::pdf::tests::library_with("layer-reuse-image", "Reuse", Sample::TextEn);
    let studio = state.studio();
    let dir = studio.root.join("Sources/Files");
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["a", "b", "c"] {
        std::fs::write(dir.join(format!("{name}.png")), png(name)).unwrap();
    }
    let rel = "Sources/Files/资料.md";
    std::fs::write(studio.root.join(rel), "# 资料\n\n![甲](a.png) ![乙](b.png) ![丙](c.png)\n").unwrap();
    layer::sync_paths(&state, &studio, &[rel], &AtomicBool::new(false)).unwrap();
    let assets = dir.join("资料.assets");
    crate::sources::remove_asset(&studio, "Sources/Files/资料.assets/a.png");
    state.with_db(|c| {
        let m = store::material_add(c, &store::Material { title: "也引用乙图".into(), kind: "file".into(), ..Default::default() }, NOW)?;
        c.execute("INSERT INTO kb_images (material_id, seq, src, path) VALUES (?1, 0, 'b.png', 'Sources/Files/资料.assets/b.png')", [m.id]).map_err(crate::common::err)?;
        Ok(())
    }).unwrap();

    let bytes = png("new a");
    std::fs::write(dir.join("a.png"), &bytes).unwrap();
    std::fs::write(studio.root.join(rel), "# 新资料\n\n![新甲](a.png)\n").unwrap();
    layer::sync_paths(&state, &studio, &[rel], &AtomicBool::new(false)).unwrap();
    assert_eq!(image_rows(&state), [(Some("Sources/Files/资料.assets/a.png".into()), None)]);
    assert_eq!(std::fs::read(assets.join("a.png")).unwrap(), bytes);
    assert!(assets.join("b.png").is_file(), "另一份材料仍引用");
    assert!(!assets.join("c.png").exists(), "没有引用的旧图清掉了");
}

#[test]
fn 换图提交失败先回滚再清新图() {
    let (_d, state, _, _) = crate::pdf::tests::library_with("layer-image-commit", "Commit", Sample::TextEn);
    let studio = state.studio();
    let dir = studio.root.join("Sources/Files");
    std::fs::create_dir_all(&dir).unwrap();
    let rel = "Sources/Files/资料.md";
    std::fs::write(dir.join("a.png"), png("old")).unwrap();
    std::fs::write(dir.join("b.png"), png("new")).unwrap();
    std::fs::write(studio.root.join(rel), "# 资料\n\n旧段落。\n\n![旧图](a.png)\n").unwrap();
    layer::sync_paths(&state, &studio, &[rel], &AtomicBool::new(false)).unwrap();
    let old_images = image_rows(&state);
    let old_file = file_material(&state, None, Some(rel)).unwrap();
    state.with_db(|c| {
        c.execute_batch("CREATE TEMP TABLE parent(id INTEGER PRIMARY KEY);
            CREATE TEMP TABLE child(id REFERENCES parent(id) DEFERRABLE INITIALLY DEFERRED);
            CREATE TEMP TRIGGER fail_commit AFTER INSERT ON main.kb_images
            WHEN NEW.src = 'b.png' BEGIN INSERT INTO child VALUES (1); END;").map_err(crate::common::err)
    }).unwrap();
    std::fs::write(studio.root.join(rel), "# 资料\n\n新段落。\n\n![新图](b.png)\n").unwrap();
    layer::sync_paths(&state, &studio, &[rel], &AtomicBool::new(false)).unwrap();
    assert!(state.with_db(|c| Ok(c.is_autocommit())).unwrap(), "提交失败后连接已经退出事务");
    assert_eq!(file_material(&state, None, Some(rel)).unwrap(), old_file);
    assert_eq!(image_rows(&state), old_images);
    assert_eq!(std::fs::read(dir.join("资料.assets/a.png")).unwrap(), png("old"));
    assert!(!dir.join("资料.assets/b.png").exists());
}

/// 要修 1：`<主干>.assets` 是指向外面的符号链接时，图不写过去，旧记录指着的外面的文件也不删
#[cfg(unix)]
#[test]
fn pictures_never_go_through_a_linked_assets_folder() {
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-link", "Link", Sample::Mixed);
    let studio = state.studio();
    let files = studio.root.join("Sources/Files");
    let outside = _d.join("外面");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("留着.png"), png("victim")).unwrap();
    std::os::unix::fs::symlink(&outside, files.join("资料.assets")).unwrap();
    std::fs::write(files.join("p.png"), png("one")).unwrap();
    std::fs::write(files.join("资料.md"), "# 资料\n\n一段话。\n\n![图](p.png)\n").unwrap();
    sync(&state);
    let names = |d: &std::path::Path| std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
    assert_eq!(names(&outside), ["留着.png"], "没沿符号链接写图");
    let rows = image_rows(&state);
    assert!(rows.len() == 1 && rows[0].0.is_none() && rows[0].1.as_deref().is_some_and(|e| e.contains("符号链接")), "{rows:?}");
    // 旧记录指着链接里的文件：换图时不删它
    state.with_db(|c| c.execute("UPDATE kb_images SET path = 'Sources/Files/资料.assets/留着.png', sha256 = 'x' WHERE error IS NOT NULL AND src = 'p.png'", []).map_err(|e| e.to_string())).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(files.join("资料.md"), "# 资料\n\n改过的一段话。\n\n![图](p.png)\n").unwrap();
    sync(&state);
    assert!(outside.join("留着.png").exists(), "外面的文件还在");
}

/// 要修 2：换图没提交（后面的写库出错回滚）时旧图还在、新写的清掉；写图出错时整份不换
#[cfg(unix)]
#[test]
fn replacing_pictures_keeps_the_old_ones_until_commit() {
    use std::os::unix::fs::PermissionsExt;
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-swap", "Swap", Sample::Mixed);
    let studio = state.studio();
    let files = studio.root.join("Sources/Files");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("a.png"), png("old")).unwrap();
    std::fs::write(files.join("b.png"), png("new")).unwrap();
    std::fs::write(files.join("资料.md"), "# 资料\n\n一段话。\n\n![图](a.png)\n").unwrap();
    sync(&state);
    let old = image_rows(&state);
    let old_rel = old[0].0.clone().expect("图存了一份");
    assert!(studio.root.join(&old_rel).exists());

    // 换成 b，写库到一半回滚
    std::fs::write(files.join("资料.md"), "# 资料\n\n一段话。\n\n![图](b.png)\n").unwrap();
    let rel = "Sources/Files/资料.md";
    let path = studio.abs(rel).unwrap();
    let r = super::files::read(&path, None).unwrap().unwrap();
    state
        .with_db(|c| {
            let tx = crate::common::Tx::begin(c)?;
            let prev = super::files::at_path(&tx, &path.to_string_lossy(), rel)?;
            let (_, swap) = super::files::plant(&tx, &studio, &r, rel, prev.as_ref(), NOW)?;
            drop(tx);
            swap.undo(&studio);
            Ok(())
        })
        .unwrap();
    assert_eq!(image_rows(&state), old, "库里还是旧图");
    assert!(studio.root.join(&old_rel).exists(), "旧图还在");
    let assets = studio.root.join("Sources/Files/资料.assets");
    assert_eq!(std::fs::read_dir(&assets).unwrap().flatten().count(), 1, "新写的清掉了");

    // 写不进去（放图的文件夹只读）：这一份不换，旧图和旧记录都在
    std::fs::set_permissions(&assets, std::fs::Permissions::from_mode(0o555)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(files.join("资料.md"), "# 资料\n\n又改了。\n\n![图](b.png)\n").unwrap();
    sync(&state);
    std::fs::set_permissions(&assets, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(image_rows(&state), old, "写图失败不换");
    assert!(studio.root.join(&old_rel).exists());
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

// ---------- Sources 里的本机 PDF：换内容、挪走、切段失败 ----------

fn local_pdf(state: &AppState, sample: Sample) -> String {
    let rel = "Sources/Files/a.pdf";
    let path = state.studio().root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, sample.generate().unwrap()).unwrap();
    rel.to_string()
}

fn pdf_status(state: &AppState, sha: &str) -> Option<String> {
    state.with_db(|c| crate::pdf::store::status(c, sha)).unwrap().map(|s| s.0)
}

fn local_file(state: &AppState) -> super::files::FileRow {
    state
        .with_db(|c| c.query_row("SELECT id FROM kb_files WHERE format = 'pdf'", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string()).and_then(|id| super::files::file(c, id)))
        .unwrap()
        .unwrap()
}

#[test]
fn local_pdf_reading_position_survives_move_and_content_identity() {
    use serde_json::json;
    use tauri::Manager;

    let (_dir, state, _, attachment) = crate::pdf::tests::library_with("layer-reader-position", "Reader", Sample::TextEn);
    let app = tauri::test::mock_builder().build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
    app.manage(state);
    let state = app.state::<AppState>();
    let rel = local_pdf(&state, Sample::TextZh);
    sync(&state);
    let f = local_file(&state);
    let studio = state.studio();
    let open = |file| {
        let found = state.with_db(|c| Ok(crate::protocol::locate_any(c, &studio, &format!("/kb-file/{file}")))).unwrap().unwrap();
        let reply = crate::protocol::read(&found, None, false);
        assert_eq!(reply.status, 200);
        let sha = reply.headers.iter().find(|(k, _)| *k == "X-Pith-Pdf-Sha256").unwrap().1.clone();
        assert_eq!(sha, zotero_import::util::sha256_hex(&reply.body));
        super::commands::kb_file_reader(app.state(), file, sha).unwrap()
    };
    let doc = open(f.id);
    assert!(doc.state.is_none() && doc.readonly.is_some());
    assert_eq!(doc.file_sha256.as_deref(), Some(f.sha256.as_str()));
    let raw = json!({"pageIndex": 2, "scale": 1.5, "top": 612.456, "left": -8, "rotation": 0, "junk": true});
    let saved = json!({"pageIndex": 2, "scale": 1.5, "top": 612.46, "left": -8.0, "rotation": 0});
    super::commands::kb_file_save_state(app.state(), doc.file_sha256.unwrap(), raw).unwrap();
    assert_eq!(open(f.id).state, Some(saved.clone()));
    assert!(state.with_db(|c| crate::reader::reader_get(c, attachment)).unwrap().state.is_none());

    let moved = "Sources/Files/项目/改名.pdf";
    let path = studio.root.join(moved);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::rename(studio.root.join(&rel), &path).unwrap();
    watch_batch(&state, &[&rel, moved]);
    assert_eq!(local_file(&state).copy_path.as_deref(), Some(moved));
    assert_eq!(open(f.id).state, Some(saved.clone()));

    // 同样的内容另有文件编号时仍认得；原位换内容则另起位置。
    std::fs::copy(&path, studio.root.join(&rel)).unwrap();
    watch_batch(&state, &[&rel]);
    let copy = state.with_db(|c| super::files::at_path(c, &studio.root.join(&rel).to_string_lossy(), &rel)).unwrap().unwrap();
    assert_ne!(copy.id, f.id);
    assert_eq!(open(copy.id).state, Some(saved.clone()));
    let old = open(f.id);
    std::fs::write(&path, Sample::TwoColumnEn.generate().unwrap()).unwrap();
    assert_eq!(state.with_db(|c| super::files::file(c, f.id)).unwrap().unwrap().sha256, f.sha256);
    // 索引还没刷新，打开新内容已用它自己的位置。
    let changed = open(f.id);
    assert_ne!(changed.file_sha256.as_deref(), Some(f.sha256.as_str()));
    assert!(changed.state.is_none());
    let new_position = json!({"pageIndex": 0});
    super::commands::kb_file_save_state(app.state(), changed.file_sha256.unwrap(), new_position.clone()).unwrap();
    assert_eq!(open(copy.id).state, Some(saved));
    assert_eq!(open(f.id).state, Some(new_position.clone()));
    watch_batch(&state, &[moved]);
    // 旧阅读器拿过信息后文件被替换，关上时仍按已经打开的字节存。
    let later = json!({"pageIndex": 1, "scale": "page-fit"});
    super::commands::kb_file_save_state(app.state(), old.file_sha256.unwrap(), later.clone()).unwrap();
    assert_eq!(open(f.id).state, Some(new_position));
    assert_eq!(open(copy.id).state, Some(later));
}

fn local_todo(state: &AppState) -> crate::pdf::store::Todo {
    loop {
        let t = state.with_db(|c| crate::pdf::store::next(c)).unwrap().expect("还有要读的");
        if t.file.is_some() {
            return t;
        }
        assert!(crate::pdf::index::read_one(state, &state.paths, &crate::pdf::index::Indexer::default(), &t).unwrap());
    }
}

/// 要修 3：同一路径换了 PDF：读字时文件已经不是记着的那份内容，不把新文件的字记到旧的 SHA 下
#[test]
fn a_pdf_replaced_before_reading_is_not_read_under_the_old_sha() {
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-pdf-swap", "Swap", Sample::TextEn);
    let rel = local_pdf(&state, Sample::TextZh);
    sync(&state);
    let todo = local_todo(&state);
    std::fs::write(state.studio().root.join(&rel), Sample::TwoColumnEn.generate().unwrap()).unwrap();
    crate::pdf::index::read_one(&state, &state.paths, &crate::pdf::index::Indexer::default(), &todo).unwrap();
    let pages = state.with_db(|c| crate::pdf::store::pages(c, &todo.sha256, false)).unwrap().unwrap_or_default();
    assert!(pages.iter().all(|p| p.text.is_empty()), "没把新文件的字写到旧的 SHA 下：{pages:?}");
    assert_ne!(pdf_status(&state, &todo.sha256).as_deref(), Some("done"));
}

/// 要修 3：换了内容、新的还没读完：旧段落不指向新文件；读完了新段落和文件一起换上
#[test]
fn old_passages_do_not_open_a_replaced_pdf_until_the_new_one_is_cut() {
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-pdf-publish", "Publish", Sample::TextEn);
    let ix = crate::pdf::index::Indexer::default();
    let rel = local_pdf(&state, Sample::TextZh);
    sync(&state);
    crate::pdf::tests::read_all(&state, &ix);
    let f = local_file(&state);
    let material = state.with_db(|c| super::files::material_of(c, &f)).unwrap().unwrap();
    let id = state.with_db(|c| store::material_id(c, &material)).unwrap();
    let first = state.with_db(|c| super::passages::all(c, id)).unwrap();
    assert!(!first.is_empty());
    assert_eq!(state.with_db(|c| super::retrieve::source(c, id)).unwrap().pdf_file, Some(f.id));

    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(state.studio().root.join(&rel), Sample::TwoColumnEn.generate().unwrap()).unwrap();
    sync(&state);
    let g = local_file(&state);
    assert_ne!(g.sha256, f.sha256);
    assert_eq!(state.with_db(|c| super::retrieve::source(c, id)).unwrap().pdf_file, None, "旧段落不指向新文件");
    let old = state.with_db(|c| super::passages::get(c, first[0].id)).unwrap().unwrap();
    assert!(state.with_db(|c| super::pdf::passage_pdf(c, &state.paths, &old)).is_err(), "旧段落打不开新文件");

    crate::pdf::tests::read_all(&state, &ix);
    assert_eq!(state.with_db(|c| super::retrieve::source(c, id)).unwrap().pdf_file, Some(g.id), "新段落和文件一起换上");
    let now = state.with_db(|c| super::passages::all(c, id)).unwrap();
    assert!(now.iter().any(|p| !first.iter().any(|q| q.text == p.text)), "段落换成新的了");
    assert!(state.with_db(|c| super::pdf::passage_pdf(c, &state.paths, &now[0])).is_ok());
}

/// 要修 4：读之前被挪走记「暂缺」不记失败；原样放回来再排队
#[test]
fn a_pdf_moved_away_before_reading_is_queued_again_when_it_comes_back() {
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-pdf-back", "Back", Sample::TextEn);
    let rel = local_pdf(&state, Sample::TextZh);
    sync(&state);
    let todo = local_todo(&state);
    let path = state.studio().root.join(&rel);
    let away = _d.join("away.pdf");
    std::fs::rename(&path, &away).unwrap();
    assert!(crate::pdf::index::read_one(&state, &state.paths, &crate::pdf::index::Indexer::default(), &todo).unwrap());
    assert_eq!(pdf_status(&state, &todo.sha256).as_deref(), Some("missing"));
    assert!(state.with_db(|c| crate::pdf::store::next(c)).unwrap().is_none_or(|t| t.sha256 != todo.sha256), "暂缺的不马上再领");
    std::fs::rename(&away, &path).unwrap();
    layer::sync_paths(&state, &state.studio(), &[rel.as_str()], &AtomicBool::new(false)).unwrap();
    assert_eq!(state.with_db(|c| crate::pdf::store::next(c)).unwrap().map(|t| t.sha256), Some(todo.sha256), "放回来再排队");
}

/// 要修 4：页文读完了、切段没成：全量同步补切
#[test]
fn a_local_pdf_read_but_not_cut_is_cut_on_sync() {
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-pdf-cut", "Cut", Sample::TextEn);
    local_pdf(&state, Sample::TextZh);
    sync(&state);
    crate::pdf::tests::read_all(&state, &crate::pdf::index::Indexer::default());
    let f = local_file(&state);
    let material = state.with_db(|c| super::files::material_of(c, &f)).unwrap().unwrap();
    let id = state.with_db(|c| store::material_id(c, &material)).unwrap();
    // 切段失败时的样子：页文读完了，材料没有新段落
    state
        .with_db(|c| {
            c.execute("DELETE FROM passages WHERE material_id = ?1", [id]).map_err(|e| e.to_string())?;
            c.execute("UPDATE kb_files SET meta = json_set(meta, '$.cut', '') WHERE id = ?1", [f.id]).map_err(|e| e.to_string())
        })
        .unwrap();
    sync(&state);
    assert!(!state.with_db(|c| super::passages::all(c, id)).unwrap().is_empty(), "补切了");
}

#[test]
fn 待补切的旧版_pdf_不会覆盖新版段落和类型() {
    use std::cell::Cell;
    struct ReplaceAfterRead<'a> {
        state: &'a AppState,
        calls: Cell<usize>,
        current: &'a super::files::FileRow,
    }
    impl super::Db for ReplaceAfterRead<'_> {
        fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
            self.state.with_db(|c| {
                let out = f(c)?;
                let n = self.calls.get() + 1;
                self.calls.set(n);
                if n == 2 {
                    // 待补切清单刚读完，另一轮已把文件换回新版。
                    c.execute("UPDATE kb_files SET sha256 = ?2, meta = ?3 WHERE id = ?1",
                        rusqlite::params![self.current.id, self.current.sha256, self.current.meta.to_string()]).map_err(crate::common::err)?;
                }
                Ok(out)
            })
        }
    }
    let (_d, state, _, _) = crate::pdf::tests::library_with("layer-stale-cut", "Cut", Sample::TextEn);
    let ix = crate::pdf::index::Indexer::default();
    let rel = local_pdf(&state, Sample::TextZh);
    sync(&state);
    crate::pdf::tests::read_all(&state, &ix);
    let old = local_file(&state);
    local_pdf(&state, Sample::TwoColumnEn);
    let studio = state.studio();
    let cancel = AtomicBool::new(false);
    layer::sync_paths(&state, &studio, &[&rel], &cancel).unwrap();
    crate::pdf::tests::read_all(&state, &ix);
    let current = local_file(&state);
    assert_ne!(current.sha256, old.sha256);
    assert_eq!(current.meta["cut"].as_str(), Some(current.sha256.as_str()));
    let before = file_material(&state, None, Some(&rel)).unwrap();
    assert!(!before.2.is_empty());
    let material = state.with_db(|c| store::material_get(c, &before.0)).unwrap();
    state.with_db(|c| {
        c.execute("UPDATE kb_files SET sha256 = ?2 WHERE id = ?1", rusqlite::params![old.id, old.sha256]).map_err(crate::common::err)?;
        Ok(())
    }).unwrap();

    layer::sync(&ReplaceAfterRead { state: &state, calls: Cell::new(0), current: &current }, &studio, &cancel).unwrap();
    assert_eq!(file_material(&state, None, Some(&rel)).unwrap(), before);
    assert_eq!(state.with_db(|c| store::material_get(c, &before.0)).unwrap().kind, material.kind);
    assert_eq!(local_file(&state).meta["cut"], current.meta["cut"]);
}

// ---------- Sources 里的原件：改名、挪走、整批认回 ----------

/// 一份本机文件的（材料 uid, copy_path, 段落编号, 正文）
fn file_material(state: &AppState, uid: Option<&str>, rel: Option<&str>) -> Option<(String, String, Vec<i64>, String)> {
    state
        .with_db(|c| {
            let got = c
                .query_row(
                    "SELECT m.uid, k.copy_path FROM kb_files k JOIN kb_materials m ON m.source_kind = 'file' AND m.source_ref = CAST(k.id AS TEXT)
                     WHERE (?1 IS NULL OR m.uid = ?1) AND (?2 IS NULL OR k.copy_path = ?2)",
                    rusqlite::params![uid, rel],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .ok();
            let Some((uid, rel)) = got else { return Ok(None) };
            let mut st = c.prepare("SELECT p.id, p.text FROM passages p JOIN kb_materials m ON m.id = p.material_id WHERE m.uid = ?1 ORDER BY p.id").unwrap();
            let rows: Vec<(i64, String)> = st.query_map([&uid], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
            Ok(Some((uid, rel, rows.iter().map(|r| r.0).collect(), rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>().join("\n"))))
        })
        .unwrap()
}

/// 监听器处理一批 Sources 事件的做法：先认回挪过的，再把认回的新位置和事件里的路径一起对上原文层
fn watch_batch(state: &AppState, events: &[&str]) {
    let moved = crate::sources::relocate(state, &state.paths.root, &AtomicBool::new(false)).unwrap();
    let mut paths: Vec<&str> = events.to_vec();
    paths.extend(moved.paths.iter().map(String::as_str));
    layer::sync_paths(state, &state.studio(), &paths, &AtomicBool::new(false)).unwrap();
}

#[test]
fn a_case_only_rename_keeps_the_material_and_its_numbers() {
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-case", "Case", Sample::Mixed);
    let dir = state.studio().root.join("Sources/Files");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.md"), "# 甲\n\n分工受市场范围的限制。\n").unwrap();
    sync(&state);
    let (uid, _, ids, _) = file_material(&state, None, Some("Sources/Files/a.md")).expect("进来了");
    std::fs::rename(dir.join("a.md"), dir.join("A.md")).unwrap();
    watch_batch(&state, &["Sources/Files/a.md", "Sources/Files/A.md"]);
    let files = state.with_db(|c| Ok(ids_of(c, "SELECT COUNT(*) FROM kb_files"))).unwrap();
    assert_eq!(files, [1], "没有多出一份");
    let (uid2, rel, ids2, _) = file_material(&state, Some(&uid), None).unwrap();
    assert_eq!((uid2, rel.as_str(), ids2), (uid.clone(), "Sources/Files/A.md", ids.clone()));
    sync(&state);
    let (_, rel, ids3, _) = file_material(&state, Some(&uid), None).unwrap();
    assert_eq!((rel.as_str(), ids3), ("Sources/Files/A.md", ids));
    assert_eq!(state.with_db(|c| Ok(ids_of(c, "SELECT COUNT(*) FROM kb_files WHERE missing_at IS NOT NULL"))).unwrap(), [0]);
}

fn ids_of(c: &Connection, sql: &str) -> Vec<i64> {
    ids(c, sql)
}

#[test]
fn a_file_moved_away_while_a_same_size_file_takes_its_place_keeps_its_identity() {
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-moved-same-size", "Swap", Sample::Mixed);
    let dir = state.studio().root.join("Sources/Files");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.md"), "# 甲\n\n分工受市场范围的限制。\n").unwrap();
    sync(&state);
    let (uid, _, ids, _) = file_material(&state, None, Some("Sources/Files/a.md")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::rename(dir.join("a.md"), dir.join("b.md")).unwrap();
    std::fs::write(dir.join("a.md"), "# 乙\n\n水运打开的市场大多了。\n").unwrap();
    assert_eq!(std::fs::metadata(dir.join("a.md")).unwrap().len(), std::fs::metadata(dir.join("b.md")).unwrap().len());
    watch_batch(&state, &["Sources/Files/a.md", "Sources/Files/b.md"]);
    let (_, rel, ids2, text) = file_material(&state, Some(&uid), None).unwrap();
    assert_eq!((rel.as_str(), ids2), ("Sources/Files/b.md", ids), "原来那份跟着挪到 b.md，编号不变");
    assert!(text.contains("市场范围"), "{text}");
    let (new_uid, _, _, new_text) = file_material(&state, None, Some("Sources/Files/a.md")).expect("新放的另起一份");
    assert_ne!(new_uid, uid);
    assert!(new_text.contains("水运"), "{new_text}");
}

#[test]
fn a_batch_of_relocations_is_all_or_nothing() {
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-batch", "Batch", Sample::Mixed);
    let dir = state.studio().root.join("Sources/Files");
    std::fs::create_dir_all(dir.join("新")).unwrap();
    std::fs::write(dir.join("a.md"), "# 甲\n\n一。\n").unwrap();
    std::fs::write(dir.join("b.md"), "# 乙\n\n二二。\n").unwrap();
    sync(&state);
    std::fs::rename(dir.join("a.md"), dir.join("新/a.md")).unwrap();
    std::fs::rename(dir.join("b.md"), dir.join("新/b.md")).unwrap();
    let paths = |state: &AppState| -> Vec<String> {
        state
            .with_db(|c| {
                let mut st = c.prepare("SELECT copy_path FROM kb_files ORDER BY copy_path").unwrap();
                Ok(st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect())
            })
            .unwrap()
    };
    let before = paths(&state);
    state
        .with_db(|c| {
            c.execute_batch("CREATE TEMP TRIGGER stop_b BEFORE UPDATE OF copy_path ON kb_files WHEN NEW.copy_path LIKE '%/b.md' BEGIN SELECT RAISE(ABORT, 'x'); END;")
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert!(crate::sources::relocate(&state, &state.paths.root, &AtomicBool::new(false)).is_err());
    assert_eq!(paths(&state), before, "一份写不进，整批都不改");
    state.with_db(|c| c.execute_batch("DROP TRIGGER stop_b;").map_err(|e| e.to_string())).unwrap();
    let moved = crate::sources::relocate(&state, &state.paths.root, &AtomicBool::new(false)).unwrap();
    assert_eq!(moved.paths.len(), 2);
    assert_eq!(paths(&state), ["Sources/Files/新/a.md", "Sources/Files/新/b.md"]);
}

/// 同步中途点了停止：不再领下一份
#[test]
fn a_sync_stopped_halfway_takes_no_more_files() {
    struct StopAfterFirst<'a> {
        state: &'a AppState,
        cancel: &'a AtomicBool,
    }
    impl super::Db for StopAfterFirst<'_> {
        fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
            self.state.with_db(|c| {
                let out = f(c)?;
                let n: i64 = c.query_row("SELECT COUNT(*) FROM kb_materials WHERE kind = 'file'", [], |r| r.get(0)).map_err(|e| e.to_string())?;
                if n > 0 {
                    self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                Ok(out)
            })
        }
    }
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-halfway", "Halfway", Sample::Mixed);
    let dir = state.studio().root.join("Sources/Files");
    std::fs::create_dir_all(&dir).unwrap();
    for n in ["a", "b", "c"] {
        std::fs::write(dir.join(format!("{n}.md")), format!("# {n}\n\n一段话。\n")).unwrap();
    }
    let cancel = AtomicBool::new(false);
    layer::sync(&StopAfterFirst { state: &state, cancel: &cancel }, &state.studio(), &cancel).unwrap();
    assert_eq!(kinds(&state).iter().filter(|(k, _)| k == "file").count(), 1);
}

/// 可修：附件永久删掉以后，块和附件摘开，物理页码留着作出处
#[test]
fn a_detached_pdf_keeps_its_physical_pages() {
    let (_d, state, _item, att) = crate::pdf::tests::library_with("layer-detach", "Detach", Sample::Mixed);
    sync(&state);
    state
        .with_db(|c| {
            c.execute(&format!("INSERT INTO passages (material_id, seq, text, page, attachment_id, pdf_page) SELECT id, 900, '第六页', 'iv', {att}, 6 FROM kb_materials WHERE source_ref = '{att}'"), [])
                .map_err(|e| e.to_string())
        })
        .unwrap();
    let before = state.with_db(|c| Ok(ids(c, &format!("SELECT pdf_page FROM passages WHERE attachment_id = {att} ORDER BY id")))).unwrap();
    assert!(!before.is_empty());
    state.with_db(|c| super::pdf::detach_attachment(c, att)).unwrap();
    let after = state.with_db(|c| Ok(ids(c, &format!("SELECT pdf_page FROM passages p JOIN kb_materials m ON m.id = p.material_id WHERE m.source_ref = '{att}' ORDER BY p.id")))).unwrap();
    assert_eq!(after, before);
    let p = state.with_db(|c| Ok(ids(c, &format!("SELECT p.id FROM passages p JOIN kb_materials m ON m.id = p.material_id WHERE m.source_ref = '{att}' ORDER BY p.id LIMIT 1")))).unwrap()[0];
    let passage = state.with_db(|c| super::passages::get(c, p)).unwrap().unwrap();
    assert_eq!(passage.attachment, None);
    assert!(super::retrieve::physical_page(&passage, None).contains("物理第"));
}

/// 没存进的、一时读不了的路径交回去好重试；文件本身坏的不交
#[test]
fn paths_worth_another_try_are_handed_back() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = crate::db::tests::temp_dir("layer-failed-paths");
    let state = AppState::init(crate::DataPaths::new(dir.join("data")));
    let studio = state.studio();
    fs::create_dir_all(studio.sources()).unwrap();
    for (name, bytes) in [("好的.md", "# 原文\n\n一段话。"), ("锁着.md", "# 锁着\n\n一段话。"), ("坏的.docx", "不是 Word")] {
        fs::write(studio.sources().join(name), bytes).unwrap();
    }
    let mode = |mode| fs::set_permissions(studio.sources().join("锁着.md"), fs::Permissions::from_mode(mode)).unwrap();
    let sql = |sql: &str| state.with_db(|c| c.execute_batch(sql).map_err(|e| e.to_string())).unwrap();
    let sync = || layer::sync_paths(&state, &studio, &["Sources"], &AtomicBool::new(false)).unwrap();
    mode(0o000);
    sql("CREATE TRIGGER stuck BEFORE INSERT ON kb_files BEGIN SELECT RAISE(FAIL, '写不进'); END");
    assert_eq!(sync(), ["Sources/好的.md", "Sources/锁着.md"]);
    sql("DROP TRIGGER stuck");
    assert_eq!(sync(), ["Sources/锁着.md"]);
    mode(0o644);
    assert!(sync().is_empty());
}

/// 网站不让程序读时的补录：站主存下的 HTML、PDF 放进 `Sources/<主题>/`，自己读成 P 段，`pith_search` 只找原文也找得到
#[test]
fn pages_saved_by_hand_into_a_topic_folder_become_searchable_passages() {
    use serde_json::json;
    let (_d, state, _item, _att) = crate::pdf::tests::library_with("layer-by-hand", "ByHand", Sample::TextEn);
    let dir = state.studio().root.join("Sources/示例主题");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("存下的网页.html"), "<!DOCTYPE html>\n<!-- saved from url=(0029)https://example.org/blocked/1 -->\n<html><head><meta charset=\"utf-8\"><title>潮位公报</title></head><body><article><h1>潮位公报</h1><p>这一年的最高潮位出现在九月，超过了警戒线，公报在十月发布。</p><p>观测站一共十二个，分布在三段海岸上，每小时记一次。</p></article></body></html>").unwrap();
    std::fs::write(dir.join("存下的文件.pdf"), Sample::TextZh.generate().unwrap()).unwrap();
    sync(&state);
    crate::pdf::tests::read_all(&state, &crate::pdf::index::Indexer::default());
    let ctx = crate::pith_tools::Ctx::outside(&state, crate::pith_tools::Client::new("Claude"), crate::pith_tools::Origin::Local);
    let text = crate::pith_tools::call("pith_search", &json!({"q": "最高潮位", "kinds": ["source"]}), &ctx).unwrap().text;
    assert!(text.contains("最高潮位出现在九月") && !super::cite::leading(&text).is_empty(), "{text}");
    // PDF 读完也切成了段
    let file = local_file(&state);
    let pdf = state.with_db(|c| {
        let uid = super::files::material_of(c, &file)?.unwrap();
        super::passages::all(c, store::material_id(c, &uid)?)
    }).unwrap();
    assert!(!pdf.is_empty());
}

/// 盘点清单：本机文件、EPUB（解析成的书）、文献库 PDF 的原件丢了标出来；丢了、回来了按更新时间都查得到
#[test]
fn originals_lost_and_found_show_up_in_the_list() {
    use crate::pith_tools::{Client, Ctx, Origin, call};
    use serde_json::{Value, json};
    let (_d, state, _item, att) = crate::pdf::tests::library_with("layer-list", "A Paper", Sample::Mixed);
    let studio = state.studio();
    let files = studio.root.join("Sources/Files");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("分工.md"), "# 分工\n\n分工受市场范围的限制。\n").unwrap();
    std::fs::write(files.join("书.epub"), super::tests::pictured_epub(&png("a"))).unwrap();
    sync(&state);
    let paper = state.with_db(|c| crate::originals::file(c, &studio, att)).unwrap().unwrap();
    let paths = [files.join("分工.md"), files.join("书.epub"), paper];
    let ctx = Ctx::outside(&state, Client::new("Claude"), Origin::Local);
    let list = |since: Option<&Value>| {
        let mut args = json!({ "kind": "source" });
        if let Some(s) = since { args["updated_since"] = s.clone(); }
        let out = call("pith_library_list", &args, &ctx).unwrap();
        let mut rows: Vec<(String, bool)> = out.data["rows"].as_array().unwrap().iter().map(|r| (r["type"].as_str().unwrap().into(), r["missing"] == true)).collect();
        rows.sort();
        std::thread::sleep(std::time::Duration::from_millis(5));
        // 交回的 as_of 往前留了一截，这里要刚好那一刻的
        (out, rows, json!(crate::text::now_iso()))
    };
    let seen = || {
        layer::sync_paths(&state, &studio, &["Sources/Files/分工.md", "Sources/Files/书.epub"], &AtomicBool::new(false)).unwrap();
        state.with_db(|c| crate::originals::file(c, &studio, att)).unwrap();
        // 和下一次列出来的时刻错开
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let all = |missing: bool| ["book", "file", "pdf"].map(|t| (t.to_string(), missing)).to_vec();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let (start, rows, at) = list(None);
    assert_eq!(rows, all(false));
    assert!(start.data["rows"].as_array().unwrap().iter().all(|r| r["file"].is_string()), "{}", start.data);

    let away = state.paths.root.join("away");
    std::fs::create_dir_all(&away).unwrap();
    for (n, p) in paths.iter().enumerate() { std::fs::rename(p, away.join(n.to_string())).unwrap(); }
    seen();
    let (gone, rows, at) = list(Some(&at));
    assert_eq!(rows, all(true), "{}", gone.text);
    assert!(gone.text.contains("原件不在了"));
    // 一直没回来的不反复算更新
    seen();
    assert!(list(Some(&at)).1.is_empty());

    for (n, p) in paths.iter().enumerate() { std::fs::rename(away.join(n.to_string()), p).unwrap(); }
    seen();
    assert_eq!(list(Some(&at)).1, all(false));
}
