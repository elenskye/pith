//! 文本层 App 一侧的测试：存取（新库 / 从 v7 升级）、译本连上原著并对齐、旧算法的对齐读到时重算。

use concept_engine::align;
use concept_engine::fixture::{self, Flavor};
use rusqlite::Connection;
use serde_json::{Value, json};

use super::{commands, store};
use crate::db::tests::temp_dir;
use crate::edit::{self, ItemPatch};
use crate::paths::DataPaths;
use crate::{AppState, db};

fn item_with_file(c: &Connection, attachments: &std::path::Path, dir: &std::path::Path, title: &str, name: &str, bytes: &[u8]) -> (i64, i64) {
    let id = edit::item_create(c, "book", None).unwrap();
    let mut fields = std::collections::BTreeMap::new();
    fields.insert("title".to_string(), title.to_string());
    edit::item_update(c, id, &ItemPatch { fields, ..Default::default() }).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    let (aid, _) = edit::attachment_add(c, attachments, Some(id), &path).unwrap();
    (id, aid)
}

/// 新库里两本书（英文夹具、合成中文），解析、存好、对齐
pub(crate) fn library_with_books(name: &str) -> (crate::db::tests::TempDir, AppState, String, String, i64) {
    let dir = temp_dir(name);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    let (en, zh, en_item) = state
        .with_db(|c| {
            let attachments = state.paths.attachments.clone();
            let (en_item, en_att) = item_with_file(c, &attachments, &dir, "The Wealth of Nations (fixture)", "wealth.epub", &fixture::english_epub(Flavor::Epub3));
            let (zh_item, zh_att) = item_with_file(c, &attachments, &dir, "国富论（合成）", "guofu.epub", &fixture::chinese_epub());
            let f = commands::attachment_file(c, &attachments, en_att)?;
            assert_eq!(f.ext, "epub");
            let (t, meta) = commands::parse_epub(&std::fs::read(&f.path).unwrap())?;
            let en = commands::save_text(c, &state.paths.backups, &t, &meta, Some(en_att), Some(en_item), &f.sha256, None)?;
            let f = commands::attachment_file(c, &attachments, zh_att)?;
            let (t, meta) = commands::parse_epub(&std::fs::read(&f.path).unwrap())?;
            let zh = commands::save_text(c, &state.paths.backups, &t, &meta, Some(zh_att), Some(zh_item), &f.sha256, Some(&en))?;
            Ok((en, zh, en_item))
        })
        .unwrap();
    (dir, state, en, zh, en_item)
}

/// 把存下的对齐改回 v0.4 的样子：算法版本 1，段落在旧表 `concept_aligned` 里，段数不同的章没对
pub(crate) fn downgrade_alignment(c: &Connection, original: &str, translation: &str) {
    let al = store::alignment_load(c, original, translation).unwrap().unwrap();
    let (o, t) = (store::text_id(c, original).unwrap(), store::text_id(c, translation).unwrap());
    let id: i64 = c.query_row("SELECT id FROM concept_alignments WHERE original_id = ?1 AND translation_id = ?2", [o, t], |r| r.get(0)).unwrap();
    let old_units: Vec<Value> = al
        .units
        .iter()
        .map(|u| json!({ "key": u.key, "label": u.label, "otherLabel": u.other_label, "unit": u.unit, "otherUnit": u.other_unit, "count": u.count, "otherCount": u.other_count, "aligned": u.method == align::Method::Exact }))
        .collect();
    c.execute("UPDATE concept_alignments SET algorithm = 1, units = ?2 WHERE id = ?1", rusqlite::params![id, Value::Array(old_units).to_string()]).unwrap();
    c.execute("DELETE FROM concept_aligned_pairs WHERE alignment_id = ?1", [id]).unwrap();
    c.execute("DELETE FROM concept_aligned WHERE alignment_id = ?1", [id]).unwrap();
    let text = store::text_load(c, original).unwrap();
    let exact: Vec<usize> = al.units.iter().filter(|u| u.method == align::Method::Exact).map(|u| u.unit).collect();
    for (a, b) in al.pairs.iter().filter(|(a, _)| exact.contains(&text.paragraphs[*a].unit)) {
        c.execute("INSERT INTO concept_aligned (alignment_id, original_seq, translation_seq) VALUES (?1, ?2, ?3)", rusqlite::params![id, *a as i64, *b as i64]).unwrap();
    }
}

/// 升级：v0.4 存的对齐（旧算法）读到时按新算法重算、存回去
#[test]
fn old_alignments_are_recomputed_on_load() {
    let (_dir, state, en, zh, _) = library_with_books("concept-realign");
    state
        .with_db(|c| {
            let fresh = store::alignment_load(c, &en, &zh)?.unwrap();
            downgrade_alignment(c, &en, &zh);
            let rows = |table: &str| -> i64 { c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap() };
            assert_eq!((rows("concept_aligned_pairs"), rows("concept_aligned")), (0, 16));
            assert_eq!(store::alignment_meta(c, &en, &zh)?, Some((1, None)));
            // 旧算法算的当作没有
            assert_eq!(store::alignment_load(c, &en, &zh)?, None);
            // App 里任何一次读书都会把它重算、存回去
            let (et, zt) = (store::text_load(c, &en)?, store::text_load(c, &zh)?);
            store::alignment_ensure(c, &en, &et, &zh, &zt, "2026-11-15T10:00:00.000Z")?;
            assert_eq!(store::alignment_meta(c, &en, &zh)?, Some((align::VERSION, None)));
            assert_eq!(store::alignment_load(c, &en, &zh)?, Some(fresh.clone()));
            // 旧表里那份对齐的行跟着旧的那一行一起删掉了（级联）；表留着，不再写
            assert_eq!((rows("concept_aligned_pairs"), rows("concept_aligned")), (fresh.pairs.len() as i64, 0));
            // 从译本那一边读也一样
            downgrade_alignment(c, &en, &zh);
            assert_eq!(store::alignment_ensure(c, &en, &et, &zh, &zt, "2026-11-15T10:00:00.000Z")?, fresh);
            Ok(())
        })
        .unwrap();
}

#[test]
fn texts_are_saved_linked_and_aligned() {
    let (dir, state, en, zh, _) = library_with_books("concept-texts");
    // 存之前做了「导入前」备份
    let backups: Vec<String> = std::fs::read_dir(dir.join("data/backups")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(backups.iter().any(|b| b.contains("before-import")), "{backups:?}");
    state
        .with_db(|c| {
            // 读回来和解析出来的一样
            let loaded = store::text_load(c, &en)?;
            let parsed = fixture::english();
            assert_eq!(loaded.paragraphs, parsed.paragraphs);
            assert_eq!(loaded.units, parsed.units);
            assert_eq!((loaded.numbering, loaded.page_source.as_str()), (parsed.numbering, "page-list"));
            // 互相关联，对齐存好了
            assert_eq!(store::partner(c, &en)?, Some((zh.clone(), true)));
            assert_eq!(store::partner(c, &zh)?, Some((en.clone(), false)));
            let al = store::alignment_load(c, &en, &zh)?.unwrap();
            assert_eq!(al, align::align(&parsed, &fixture::chinese()));
            // 第三章中英段数不同，是算法对的：一段对几段、几段对一段都原样存取（0009 的新表；v0.4 的旧表不再写）
            let third = al.units.iter().find(|u| u.key == "I.iii").unwrap();
            assert_eq!((third.method, third.count, third.other_count), (align::Method::Fitted, 8, 7));
            assert!(al.pairs.iter().any(|(a, _)| al.other_of(*a).len() > 1) && al.pairs.iter().any(|(_, b)| al.original_of(*b).len() > 1));
            let rows = |table: &str| -> i64 { c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap() };
            assert_eq!((rows("concept_aligned_pairs"), rows("concept_aligned")), (al.pairs.len() as i64, 0));
            assert_eq!(store::alignment_meta(c, &en, &zh)?, Some((align::VERSION, None)));
            // 删掉译本：不再关联
            store::text_delete(c, &zh)?;
            assert_eq!(store::partner(c, &en)?, None);
            Ok(())
        })
        .unwrap();
}

#[test]
fn concept_tables_upgrade_from_v7() {
    // v7 的库（有文献）升到最新，文本的表能用，外键连得上原来的文献
    let mut c = Connection::open_in_memory().unwrap();
    db::configure(&c).unwrap();
    db::upgrade(&mut c, &db::MIGRATIONS[..7], None).unwrap();
    assert_eq!(db::user_version(&c).unwrap(), 7);
    let item = edit::item_create(&c, "book", None).unwrap();
    assert_eq!(db::upgrade(&mut c, db::MIGRATIONS, None).unwrap(), db::latest());
    crate::search::attach_memory(&c).unwrap();
    let t = fixture::chinese();
    let uid = "TEXT-V7";
    store::text_save(&c, &store::NewText { uid, item_id: Some(item), attachment_id: None, source_sha256: "x", text: &t, meta: Default::default(), original_uid: None, now: "2026-11-13T10:00:00" }).unwrap();
    assert_eq!(store::text_load(&c, uid).unwrap().paragraphs, t.paragraphs);
    assert_eq!(store::text_row_get(&c, uid).unwrap().item_id, Some(item));
    // 文献删了：文本留着，只是不再连着
    c.execute("DELETE FROM items WHERE id = ?1", [item]).unwrap();
    assert_eq!(store::text_row_get(&c, uid).unwrap().item_id, None);
}

/// 给「什么都有」的测试库（`transfer::tests::rich_library`，也是冻结样本库的来源）加上文本层的数据：
/// 两份夹具文本（英文连到 `item`、中文连上原著并对齐）。
pub(crate) fn sample(c: &Connection, backups: &std::path::Path, item: i64) {
    let (et, em) = commands::parse_epub(&fixture::english_epub(Flavor::Epub3)).unwrap();
    let en = commands::save_text(c, backups, &et, &em, None, Some(item), "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f9", None).unwrap();
    let (zt, zm) = commands::parse_epub(&fixture::chinese_epub()).unwrap();
    let zh = commands::save_text(c, backups, &zt, &zm, None, None, "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0", Some(&en)).unwrap();
    assert!(store::alignment_load(c, &en, &zh).unwrap().is_some());
}
