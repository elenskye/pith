//! 原文切块、检索、阅读、引用和向量对齐。
//! 升级、导出恢复带上这几张表：`transfer/tests.rs` 的 rich_library（`chat::tests::sample`）和 `exercise`。

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use rusqlite::Connection;

use super::cite::Handle;
use super::commands::{PassageAt, passage_where};
use super::store::{self, Material};
use super::{align, cite, index, passages, read, retrieve};
use crate::concept::tests::library_with_books;
use crate::db::tests::memory_db;
use crate::local::{LocalModels, Mode};

const NOW: &str = "2026-11-26T10:00:00.000Z";

fn mock() -> LocalModels {
    LocalModels::new(Mode::Mock, PathBuf::from("/nonexistent"))
}

fn off() -> LocalModels {
    LocalModels::new(Mode::Off, PathBuf::from("/nonexistent"))
}

fn note( title: &str, body: &str) -> Material {
    Material { kind: "full".into(), title: title.into(), body: body.into(), ..Default::default() }
}

#[test]
fn bodies_are_cut_into_passages_that_keep_their_ids() {
    let c = memory_db();
    let long = "分工受市场范围的限制。".repeat(200);
    let body = format!("# 斯密\n\n短的一句。\n\n又一句短的。\n\n{long}\n\n## 后来的人\n\nStigler 1951 说行业年轻时企业什么都自己做。");
    let m = store::material_add(&c, &note("读书笔记", &body), NOW).unwrap();
    let ps = passages::all(&c, m.id).unwrap();
    let roles: Vec<&str> = ps.iter().map(|p| p.role.as_str()).collect();
    assert_eq!(roles[0], "heading");
    assert_eq!(ps[1].text, "短的一句。\n\n又一句短的。", "太短的并在一起");
    assert!(ps.iter().filter(|p| p.text.starts_with("分工受市场")).count() >= 2, "太长的在句末拆开");
    assert!(ps.iter().all(|p| p.text.chars().count() <= 1600));
    // 1.3.0 起新种的材料用 engine-txt 切：小标题下面的块记在整条标题路径名下，块带编号和位置
    assert_eq!(ps.last().unwrap().unit_label, "斯密 › 后来的人", "小标题下面的块记在它名下");
    assert_eq!(ps.last().unwrap().loc, "〈斯密 › 后来的人〉第 1 段");
    assert!(ps.iter().all(|p| p.anchor.is_some()));
    assert!(ps.iter().filter(|p| p.role == "body").all(|p| p.text.chars().filter(|c| !c.is_whitespace()).count() <= super::files::CHUNK_CHARS));
    // 按词找得到；改了正文：没变的块 id 不变（按引擎的编号对回），变了的重新进索引
    let hit = index::keyword(&c, "Stigler", 5).unwrap();
    assert_eq!(hit.len(), 1);
    let stigler = hit[0].0;
    let changed = body.replace("又一句短的。", "又一句改过的。");
    c.execute("UPDATE kb_materials SET body = ?2 WHERE id = ?1", rusqlite::params![m.id, &changed]).unwrap();
    passages::sync(&c, m.id).unwrap();
    let after = passages::all(&c, m.id).unwrap();
    assert_eq!(after.iter().map(|p| p.id).collect::<Vec<_>>(), ps.iter().map(|p| p.id).collect::<Vec<_>>(), "块的第一段没改，块的 id 都不变");
    assert!(index::keyword(&c, "改过", 5).unwrap().iter().any(|(id, _)| *id == ps[1].id));
    assert!(index::keyword(&c, "句短", 5).unwrap().is_empty(), "改掉的字不在索引里了");
    // 整句原文里没有：按词放宽（中文二元组、西文的词）还找得到
    assert!(index::keyword(&c, "市场的范围怎样限制分工", 5).unwrap().iter().any(|(id, _)| ps.iter().any(|p| p.id == *id && p.text.starts_with("分工受市场"))));
    assert_eq!(index::keyword(&c, "what did Stigler say about young industries", 5).unwrap()[0].0, stigler);
    assert!(index::keyword(&c, "完全无关的问句", 5).unwrap().is_empty());
    assert_eq!(index::keyword(&c, "Stigler", 5).unwrap()[0].0, stigler);
    // 在一块的开头插一段：那一块的第一段换了、编号跟着换，前面的块 id 照旧
    let inserted = changed.replace("## 后来的人\n\n", "## 后来的人\n\n新加在小标题下面的一段。\n\n");
    c.execute("UPDATE kb_materials SET body = ?2 WHERE id = ?1", rusqlite::params![m.id, &inserted]).unwrap();
    passages::sync(&c, m.id).unwrap();
    let again = passages::all(&c, m.id).unwrap();
    assert!(ps[..ps.len() - 1].iter().all(|p| again.iter().any(|q| q.id == p.id)), "前面的块都还在");
    // 变短：多出来的块和索引一起拿掉
    c.execute("UPDATE kb_materials SET body = ?2 WHERE id = ?1", rusqlite::params![m.id, "只剩一句。"]).unwrap();
    passages::sync(&c, m.id).unwrap();
    assert_eq!(passages::all(&c, m.id).unwrap().len(), 1);
    assert!(index::keyword(&c, "Stigler", 5).unwrap().is_empty());
    assert!(!index::ensure(&c).unwrap(), "索引和主库对得上");
    // 索引坏了（比如 search.db 被删）：对一遍就重建
    c.execute_batch("DELETE FROM search.kb_fts").unwrap();
    assert!(index::ensure(&c).unwrap());
    assert_eq!(index::keyword(&c, "只剩", 5).unwrap().len(), 1);
}

/// 两本书都迁进知识库（暂存箱），返回（原著的材料 id, 译本的材料 id）
fn shelve(state: &crate::AppState, en: &str, zh: &str) -> (i64, i64) {
    state
        .with_db(|c| {
            let id = |u: &str| -> Result<i64, String> { store::material_id(c, &store::by_source(c, "concept_text", u)?.unwrap()) };
            Ok((id(en)?, id(zh)?))
        })
        .unwrap()
}

#[test]
fn passage_where_finds_the_books_chapter_and_paragraph() {
    let (_dir, state, en, zh, _) = library_with_books("passage-where-book");
    let (material, _) = shelve(&state, &en, &zh);
    state.with_db(|c| {
        let p = passages::all(c, material)?.into_iter().find(|p| p.key == "I.iii.1").unwrap();
        let at = passage_where(c, Handle::P(p.id))?.unwrap();
        assert_eq!(at.passage, p.id);
        assert_eq!(at.material, store::by_source(c, "concept_text", &en)?.unwrap());
        let book = at.book.unwrap();
        let text = crate::concept::store::text_load(c, &en)?;
        assert_eq!(book.position.text, en);
        assert_eq!(book.position.seq as i64, p.seq);
        assert_eq!(text.units[book.position.unit].key, "I.iii");
        assert_eq!(text.paragraphs[book.position.seq].key, p.key);
        assert_eq!(book.original, None);
        Ok(())
    }).unwrap();
}

#[test]
fn passage_where_keeps_the_translation_and_its_aligned_original() {
    let (_dir, state, en, zh, _) = library_with_books("passage-where-translation");
    let (_, material) = shelve(&state, &en, &zh);
    state.with_db(|c| {
        let p = passages::all(c, material)?.into_iter().find(|p| p.key == "I.i.3").unwrap();
        let at = passage_where(c, Handle::P(p.id))?.unwrap();
        assert_eq!(at.material, store::by_source(c, "concept_text", &zh)?.unwrap());
        let book = at.book.unwrap();
        let translation = crate::concept::store::text_load(c, &zh)?;
        let original = crate::concept::store::text_load(c, &en)?;
        assert_eq!(book.position.text, zh);
        assert_eq!(book.position.seq as i64, p.seq);
        assert_eq!(translation.units[book.position.unit].key, "I.i");
        let other = book.original.unwrap();
        assert_eq!(other.text, en);
        assert_eq!(original.units[other.unit].key, "I.i");
        assert_eq!(original.paragraphs[other.seq].key, "I.i.3");
        Ok(())
    }).unwrap();
}

#[test]
fn passage_where_aligns_attached_translation_notes_through_their_body() {
    use concept_engine::text::Role;
    let (_dir, state, en, zh, _) = library_with_books("passage-where-translation-notes");
    let (_, material) = shelve(&state, &en, &zh);
    state.with_db(|c| {
        let translation = crate::concept::store::text_load(c, &zh)?;
        let alignment = crate::concept::store::alignment_load(c, &en, &zh)?.unwrap();
        for role in [Role::Sidenote, Role::Note] {
            let note = translation.paragraphs.iter().find(|p| p.role == role && p.attached.is_some()).unwrap();
            assert!(alignment.original_of(note.seq).is_empty());
            let p = passages::at(c, material, note.seq as i64)?.unwrap();
            let body = passages::at(c, material, note.attached.unwrap() as i64)?.unwrap();
            let body_at = passage_where(c, Handle::P(body.id))?.unwrap().book.unwrap();
            let note_at = passage_where(c, Handle::P(p.id))?.unwrap().book.unwrap();
            assert_eq!((note_at.position.text.as_str(), note_at.position.unit, note_at.position.seq), (zh.as_str(), note.unit, note.seq));
            assert!(body_at.original.is_some());
            assert_eq!(note_at.original, body_at.original);
        }
        Ok(())
    }).unwrap();
}

#[test]
fn passage_where_keeps_readable_material_when_the_book_is_deleted() {
    let (_dir, state, en, zh, _) = library_with_books("passage-where-deleted-book");
    let (material, _) = shelve(&state, &en, &zh);
    state.with_db(|c| {
        let uid = store::by_source(c, "concept_text", &en)?.unwrap();
        let p = passages::all(c, material)?.into_iter().find(|p| p.role == "body").unwrap();
        assert!(store::material_get(c, &uid)?.book_exists);
        assert!(passage_where(c, Handle::P(p.id))?.unwrap().book.is_some());
        crate::concept::store::text_delete(c, &en)?;
        let after = store::material_get(c, &uid)?;
        assert!(!after.book_exists);
        assert_eq!(after.source_ref.as_deref(), Some(en.as_str()));
        assert_eq!(passage_where(c, Handle::P(p.id))?, Some(PassageAt { material: uid, passage: p.id, book: None }));
        assert_eq!(passages::at(c, material, p.seq)?.unwrap().text, p.text);
        Ok(())
    }).unwrap();
}

#[test]
fn passage_where_falls_back_to_material_and_library_titles() {
    let (_dir, state, en, zh, item) = library_with_books("passage-where-title");
    let (material, _) = shelve(&state, &en, &zh);
    state.with_db(|c| {
        let p = passages::all(c, material)?.into_iter().find(|p| p.role == "body").unwrap();
        c.execute("UPDATE concept_texts SET title = '' WHERE uid = ?1", [&en]).unwrap();
        c.execute("UPDATE kb_materials SET title = '材料题名' WHERE id = ?1", [material]).unwrap();
        assert_eq!(passage_where(c, Handle::P(p.id))?.unwrap().book.unwrap().title, "材料题名");
        c.execute("UPDATE kb_materials SET title = '' WHERE id = ?1", [material]).unwrap();
        let title: String = c.query_row("SELECT title FROM items WHERE id = ?1", [item], |r| r.get(0)).unwrap();
        assert_eq!(passage_where(c, Handle::P(p.id))?.unwrap().book.unwrap().title, title);
        Ok(())
    }).unwrap();
}

#[test]
fn passage_where_leaves_a_pdf_in_the_source_panel() {
    let (_dir, state, _, attachment) = crate::pdf::tests::library_with(
        "passage-where-pdf", "合成 PDF", engine_pdf::samples::Sample::Mixed,
    );
    state.with_db(|c| {
        let uid = store::by_source(c, super::pdf::SOURCE, &attachment.to_string())?.unwrap();
        let material = store::material_id(c, &uid)?;
        passages::write(c, material, &[passages::Block {
            role: "body".into(), text: "PDF 里的第一段。".into(), attachment: Some(attachment), pdf_page: Some(1), ..Default::default()
        }])?;
        let p = passages::at(c, material, 0)?.unwrap();
        let at = passage_where(c, Handle::P(p.id))?.unwrap();
        assert_eq!(at, PassageAt { material: uid, passage: p.id, book: None });
        Ok(())
    }).unwrap();
}

#[test]
fn passage_where_returns_none_for_a_missing_number() {
    assert_eq!(passage_where(&memory_db(), Handle::P(123)).unwrap(), None);
}

#[test]
fn passage_where_opens_the_saved_web_paragraph() {
    use crate::web::store::{self as web, NewBlock, NewPage};
    let c = memory_db();
    let page = web::save(&c, &NewPage {
        kind: "html", url: "https://example.org/page", final_url: "https://example.org/page", fetched_at: NOW,
        blocks: vec![
            NewBlock { role: "body".into(), text: "带锚点的第一段。".into(), key: Some("anchor".into()), ..Default::default() },
            NewBlock { role: "body".into(), text: "没有锚点的第二段。".into(), ..Default::default() },
        ],
        ..Default::default()
    }, None).unwrap();
    let material = store::material_add(&c, &Material {
        kind: "web".into(), title: "合成网页".into(),
        source_kind: Some("web_page".into()), source_ref: Some(page.to_string()), ..Default::default()
    }, NOW).unwrap();
    for block in web::blocks(&c, page).unwrap() {
        let p = passages::at(&c, material.id, block.seq).unwrap().unwrap();
        assert_eq!(
            passage_where(&c, Handle::W(block.id)).unwrap(),
            Some(PassageAt { material: material.uid.clone(), passage: p.id, book: None }),
        );
    }
}

#[test]
fn search_finds_passages_by_meaning_and_words_with_the_translation() {
    let (_dir, state, en, zh, _) = library_with_books("kb-search");
    let (en_m, zh_m) = shelve(&state, &en, &zh);
    let local = mock();
    // 还没有向量：只按词，并说明
    let f = retrieve::search(&state, &local, "pin-maker", 6).unwrap();
    assert_eq!(f.mode, "keyword");
    assert!(f.note.as_deref().unwrap().contains("还没建好"));
    assert_eq!(f.hits[0].passage.key, "I.i.3");
    assert_eq!(f.hits[0].source.id, en_m);
    assert!(!f.hits[0].pair.is_empty() && f.hits[0].pair[0].material_id == zh_m, "带着对齐的中译");
    // 补向量：书里「问这本书」算过的直接拿来
    let never = AtomicBool::new(false);
    let made = index::index_all(&state, &local, &never, &|_, _| {}).unwrap();
    assert!(made > 0);
    assert_eq!(index::index_all(&state, &local, &never, &|_, _| {}).unwrap(), 0, "建好的不重算");
    let f = retrieve::search(&state, &local, "Why is the division of labour limited by the extent of the market?", 6).unwrap();
    assert_eq!((f.mode, f.reranked, f.note.is_none()), ("semantic", true, true), "{:?}", f.note);
    assert!(f.hits.iter().take(3).any(|h| h.passage.key == "I.iii.1"), "{:?}", f.hits.iter().map(|h| h.passage.key.clone()).collect::<Vec<_>>());
    assert!(f.hits.windows(2).all(|w| w[0].score >= w[1].score));
    // 中文问题：译本里找到的映射回原著，原著在前、中译跟着；同一组不重复
    let f = retrieve::search(&state, &local, "分工为什么受市场范围的限制", 6).unwrap();
    assert!(!f.hits.is_empty());
    assert!(f.hits.iter().all(|h| h.source.id == en_m || h.pair.is_empty()), "{:?}", f.hits.iter().map(|h| (h.source.id, h.passage.key.clone())).collect::<Vec<_>>());
    let keys: Vec<i64> = f.hits.iter().map(|h| h.passage.id).collect();
    assert_eq!(keys.len(), keys.iter().collect::<std::collections::HashSet<_>>().len());
    let text: String = f.hits.iter().map(retrieve::hit_text).collect();
    assert!(text.contains(&format!("[P{}]", f.hits[0].passage.id)) && text.contains("对照 [P") && text.contains("[材料 "));
    // 本机模型用不了：只按词
    let f = retrieve::search(&state, &off(), "pin-maker", 6).unwrap();
    assert_eq!(f.mode, "keyword");
    assert!(f.note.as_deref().unwrap().contains("只按词"));
    // 列出材料（搜索词空着）
    let list = state.with_db(|c| retrieve::list_materials(c)).unwrap();
    assert!(list.contains(&format!("[材料 {en_m}] 书")));
}

/// 额外 1：导图只挂了译本：在挂的范围里找，主的还是译本那段（原著没挂，不换过去，也不带原著的对照）
#[test]
fn a_map_with_only_the_translation_keeps_the_translation() {
    let (_dir, state, en, zh, _) = library_with_books("kb-scope-translation");
    let (en_m, zh_m) = shelve(&state, &en, &zh);
    let local = mock();
    let q = "分工为什么受市场范围的限制";
    // 整个原文层：译本里找到的换成原著（照旧）
    let all = retrieve::search(&state, &local, q, 6).unwrap();
    assert!(all.hits.iter().any(|h| h.source.id == en_m));
    // 只在译本里
    let f = retrieve::search_in(&state, &local, q, 6, Some(&[zh_m])).unwrap();
    assert!(!f.hits.is_empty());
    assert!(f.hits.iter().all(|h| h.passage.material_id == zh_m && h.pair.iter().all(|p| p.material_id == zh_m)), "{:?}", f.hits.iter().map(|h| (h.passage.material_id, h.pair.len())).collect::<Vec<_>>());
    // 导图挂原文的找（界面拉进主题、MCP 的 pith_map_search 都走它）：编号是译本的
    let key = state
        .with_db(|c| Ok(crate::maps::sources::candidates(c)?.into_iter().find(|x| crate::graph::source_nodes(c).unwrap().get(&zh_m) == Some(&x.key)).unwrap().key))
        .unwrap();
    let found = crate::maps::sources::search(&state, &local, &[key], q, 6).unwrap();
    assert!(!found.hits.is_empty());
    let zh_passages: Vec<String> = state.with_db(|c| Ok(passages::all(c, zh_m)?.into_iter().map(|p| format!("P{}", p.id)).collect())).unwrap();
    assert!(found.hits.iter().all(|h| zh_passages.contains(&h.passage)), "{:?}", found.hits);
}

#[test]
fn reading_context_chapters_outlines_and_translations() {
    let (_dir, state, en, zh, _) = library_with_books("kb-read");
    let (en_m, zh_m) = shelve(&state, &en, &zh);
    state
        .with_db(|c| {
            let t = crate::concept::store::text_load(c, &en)?;
            let p = passages::at(c, en_m, t.paragraph("I.iii.1").unwrap().seq as i64)?.unwrap();
            let ctx = read::read_with_pages(c, &read::Req { passage: Some(p.id), scope: "context".into(), around: 1, translation: true, ..Default::default() }, None).map(|r| r.0)?;
            assert!(ctx.contains(&format!("[P{}] I.iii.1", p.id)) && ctx.contains("对照 [P"), "{ctx}");
            let req = read::Req { passage: Some(p.id), scope: "context".into(), around: 1, translation: true, ..Default::default() };
            let original_only = read::read_with_pages(c, &req, Some(&[en_m]))?.0;
            assert!(original_only.contains(&format!("[P{}]", p.id)) && !original_only.contains("对照 [P"), "{original_only}");
            let both = read::read_with_pages(c, &req, Some(&[en_m, zh_m]))?.0;
            assert!(both.contains("对照 [P"), "{both}");
            assert!(!ctx.contains("I.ii."), "上下文不出这一章");
            let ch = read::read_with_pages(c, &read::Req { passage: Some(p.id), scope: "chapter".into(), ..Default::default() }, None).map(|r| r.0)?;
            let in_unit = t.body_of(t.paragraph("I.iii.1").unwrap().unit).count();
            assert_eq!(ch.matches("[P").count(), in_unit, "{ch}");
            // 材料：目录；按章号读
            let outline = read::read_with_pages(c, &read::Req { material: Some(en_m), ..Default::default() }, None).map(|r| r.0)?;
            assert!(outline.contains("I.iii") && outline.contains("从 [P"), "{outline}");
            let by_key = read::read_with_pages(c, &read::Req { material: Some(en_m), chapter: Some("I.iii".into()), ..Default::default() }, None).map(|r| r.0)?;
            // 按章号从这一章的标题读起；从一段读起的从那一段开始，后面一样
            assert!(by_key.contains("## [P") && by_key.ends_with(ch.split_once("\n\n").unwrap().1), "{by_key}");
            assert!(read::read_with_pages(c, &read::Req { passage: Some(999_999), ..Default::default() }, None).is_err());
            assert!(read::read_with_pages(c, &read::Req::default(), None).is_err());
            // 面板：读到那一章，焦点在那一段，带对照
            let v = read::view(c, en_m, None, Some(p.id))?;
            assert_eq!(v.focus, Some(p.id));
            assert!(v.passages.iter().any(|x| x.id == p.id) && v.pairs.contains_key(&p.id));
            assert!(v.pair_title.is_some());
            let first = read::view(c, en_m, Some(0), None)?;
            assert_eq!(first.unit, 0);
            Ok(())
        })
        .unwrap();
    // 太长的一章：主对话只拿到前一部分
    let c = memory_db();
    let body = (0..80).map(|i| format!("第 {i} 段。{}", "很长的一段话，".repeat(30))).collect::<Vec<_>>().join("\n\n");
    let m = store::material_add(&c, &note("长笔记", &body), NOW).unwrap();
    let first = passages::all(&c, m.id).unwrap()[0].id;
    let ch = read::read_with_pages(&c, &read::Req { passage: Some(first), scope: "chapter".into(), ..Default::default() }, None).map(|r| r.0).unwrap();
    assert!(ch.contains("没给出") && ch.contains("接着读") && read::weight(&ch) < read::CHAPTER_BUDGET + 400, "{}", read::weight(&ch));
}

/// 整份给的短材料：一章读完了 `next_passage` 指到下一章，不停在单元末（带译文时全文一次给不完，接着读走的是按章）
#[test]
fn short_material_continues_into_the_next_unit() {
    let c = memory_db();
    let body = "# 第一章\n\n甲段。\n\n乙段。\n\n# 第二章\n\n丙段。\n\n# 第三章\n\n丁段。";
    let m = store::material_add(&c, &note("短笔记", body), NOW).unwrap();
    let units = passages::outline(&c, m.id).unwrap();
    assert_eq!(units.len(), 3, "{units:?}");
    let chapter = |id| read::Req { passage: Some(id), scope: "chapter".into(), ..Default::default() };
    let (text, next) = read::read_with_pages(&c, &chapter(units[0].first), None).unwrap();
    assert_eq!(next, Some(units[1].first), "{text}");
    assert!(text.contains("甲段") && !text.contains("丙段") && text.contains(&format!("P{}", units[1].first)), "{text}");
    assert_eq!(read::read_with_pages(&c, &chapter(units[1].first), None).unwrap().1, Some(units[2].first));
    assert_eq!(read::read_with_pages(&c, &chapter(units[2].first), None).unwrap().1, None);
    // 长材料不接：按目录读
    let long = (0..3).map(|i| format!("# 第{i}章\n\n{}", "很长的一段话，".repeat(400))).collect::<Vec<_>>().join("\n\n");
    let m = store::material_add(&c, &note("长笔记", &long), NOW).unwrap();
    let units = passages::outline(&c, m.id).unwrap();
    assert!(units.len() > 1);
    assert_eq!(read::read_with_pages(&c, &chapter(units[0].first), None).unwrap().1, None);
}

#[test]
fn cites_turn_into_margin_notes_with_page_translation_and_item() {
    let (_dir, state, en, zh, en_item) = library_with_books("kb-cite");
    let (en_m, _) = shelve(&state, &en, &zh);
    state
        .with_db(|c| {
            let t = crate::concept::store::text_load(c, &en)?;
            let p = passages::at(c, en_m, t.paragraph("I.i.3").unwrap().seq as i64)?.unwrap();
            let n = store::material_add(c, &note("我的笔记", "分工的三个好处。"), NOW)?;
            let np = passages::all(c, n.id)?[0].id;
            let text = format!("别针厂的例子 [P{}]。我记过 [P{np}]，又见 [P{}, P{np}]；[P999999] 不认识。", p.id, p.id);
            let (out, cites) = cite::resolve(c, &text)?;
            assert_eq!(out, "别针厂的例子 [1]。我记过 [2]，又见 [1][2]；[P999999] 不认识。");
            assert_eq!(cites.len(), 2);
            assert_eq!((cites[0].kind.as_str(), cites[0].text.as_str()), ("原文", p.text.as_str()));
            assert!(cites[0].loc.starts_with("I.i.3"));
            assert!(cites[0].src.contains("Wealth"));
            assert!(cites[0].translation.is_some() && cites[0].translation_loc.is_some(), "带着中译");
            assert_eq!(cites[0].item, Some(en_item), "一步到文献库");
            assert_eq!(cites[1].kind, "原文");
            Ok(())
        })
        .unwrap();
}

#[test]
fn alignment_uses_vectors_once_both_books_have_them() {
    let (_dir, state, en, zh, _) = library_with_books("kb-align");
    shelve(&state, &en, &zh);
    let local = mock();
    let model = local.model(crate::local::Svc::Embedding).unwrap().vec_tag();
    // 没有向量：不动
    assert_eq!(state.with_db(|c| align::refine_all(c, &model, NOW)).unwrap(), 0);
    let never = AtomicBool::new(false);
    index::index_all(&state, &local, &never, &|_, _| {}).unwrap();
    assert_eq!(state.with_db(|c| align::refine_all(c, &model, NOW)).unwrap(), 1);
    let meta = state.with_db(|c| crate::concept::store::alignment_meta(c, &en, &zh)).unwrap().unwrap();
    assert_eq!(meta, (concept_engine::align::VERSION, Some(model.clone())));
    let al = state.with_db(|c| crate::concept::store::alignment_load(c, &en, &zh)).unwrap().unwrap();
    // 模拟向量只看字面（中英之间没有意义），只看对齐照样算出来、每一章都有结果；真实的比较在 real_alignment
    let plain = state.with_db(|c| Ok(concept_engine::align::align(&crate::concept::store::text_load(c, &en)?, &crate::concept::store::text_load(c, &zh)?))).unwrap();
    assert!(!al.pairs.is_empty() && al.units.len() == plain.units.len());
    assert_eq!(state.with_db(|c| align::refine_all(c, &model, NOW)).unwrap(), 0, "同一个模型对过的不再算");
}

#[test]
fn a_mutex_connection_is_a_db_too() {
    let c = memory_db();
    store::material_add(&c, &note("笔记", "Stigler 说分工受市场范围限制。"), NOW).unwrap();
    let db = Mutex::new(c);
    let f = retrieve::search(&db, &off(), "Stigler", 5).unwrap();
    assert_eq!(f.hits.len(), 1);
    assert_eq!(f.hits[0].source.kind, "full");
}

/// 真实的两本《国富论》、真实的本机向量模型，走 App 自己的路（默认忽略；不联网、不花钱，没在跑会经 llmctl.sh 启动向量服务，跑完不停）：
/// 解析两本 EPUB → 迁进知识库成段落块 → 补向量 → 只用长度和锚点对齐 vs 加上语义相似度对齐，打印聚合数字（不打印书里的文字）。
/// `PITH_LOCAL_MODELS=real PITH_LLM_DIR=<LLM 文件夹> PITH_BOOK_EN=local/samples/books/en-penguin-skinner.epub PITH_BOOK_ZH=local/samples/books/zh-yang-jingnian-2011.epub cargo test -p pith real_alignment -- --ignored --nocapture`
#[test]
#[ignore]
fn real_alignment() {
    use concept_engine::align::{self as ca, Method};
    use concept_engine::text::Role;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let book = |var: &str| -> Vec<u8> {
        let p = PathBuf::from(std::env::var(var).unwrap_or_else(|_| panic!("要设 {var}")));
        std::fs::read(if p.is_absolute() { p } else { root.join(p) }).expect("读不了书")
    };
    let dir = crate::db::tests::temp_dir("kb-real-alignment");
    let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
    let local = LocalModels::detect(PathBuf::new());
    assert_eq!(local.mode(), Mode::Real, "先设 PITH_LOCAL_MODELS=real 和 PITH_LLM_DIR");
    let (en, zh) = state
        .with_db(|c| {
            let (et, em) = crate::concept::commands::parse_epub(&book("PITH_BOOK_EN"))?;
            let en = crate::concept::commands::save_text(c, &state.paths.backups, &et, &em, None, None, "real-en", None)?;
            let (zt, zm) = crate::concept::commands::parse_epub(&book("PITH_BOOK_ZH"))?;
            let zh = crate::concept::commands::save_text(c, &state.paths.backups, &zt, &zm, None, None, "real-zh", Some(&en))?;
            Ok((en, zh))
        })
        .unwrap();
    shelve(&state, &en, &zh);
    let started = std::time::Instant::now();
    let never = AtomicBool::new(false);
    let made = index::index_all(&state, &local, &never, &|done, total| {
        if done % 800 < 16 {
            println!("  向量 {done} / {total}");
        }
    });
    let made = made.unwrap();
    println!("补向量：新算 {made} 块，用时 {:.0} 秒", started.elapsed().as_secs_f32());
    let model = local.model(crate::local::Svc::Embedding).unwrap().vec_tag();
    let (et, zt, a, b) = state
        .with_db(|c| {
            let id = |u: &str| -> Result<i64, String> { store::material_id(c, &store::by_source(c, "concept_text", u)?.unwrap()) };
            let vecs = |m: i64| -> Result<std::collections::HashMap<usize, Vec<f32>>, String> { Ok(index::vectors(c, &model, m)?.into_iter().map(|(s, v)| (s as usize, v)).collect()) };
            Ok((crate::concept::store::text_load(c, &en)?, crate::concept::store::text_load(c, &zh)?, vecs(id(&en)?)?, vecs(id(&zh)?)?))
        })
        .unwrap();
    let plain = ca::align(&et, &zt);
    let started = std::time::Instant::now();
    let semantic = align::with_vectors(&et, &zt, &a, &b).expect("向量不全");
    println!("加相似度对齐用时 {:.1} 秒", started.elapsed().as_secs_f32());
    let bodies = et.paragraphs.iter().filter(|p| p.role == Role::Body).count();
    let summary = |name: &str, al: &ca::Alignment| {
        let with_body: Vec<_> = al.units.iter().filter(|u| u.count > 0).collect();
        let aligned = with_body.iter().filter(|u| u.method != Method::None).count();
        let exact = with_body.iter().filter(|u| u.method == Method::Exact).count();
        let low = with_body.iter().filter(|u| u.low).count();
        let covered = et.paragraphs.iter().filter(|p| p.role == Role::Body && !al.other_of(p.seq).is_empty()).count();
        println!("{name}：有正文的单元 {aligned} / {}（段数相同 {exact}，算法对的 {}，置信度低 {low}）；原著正文段有中译 {covered} / {bodies}；对法 {:?}", with_body.len(), aligned - exact, ca::shapes(al));
    };
    summary("只用长度和锚点", &plain);
    summary("加语义相似度", &semantic);
    // 算法对的章里，两种做法给同一段的对法一样的占多少
    let fitted: Vec<usize> = plain.units.iter().filter(|u| u.method == Method::Fitted).map(|u| u.unit).collect();
    let in_fitted: Vec<usize> = et.paragraphs.iter().filter(|p| p.role == Role::Body && fitted.contains(&p.unit)).map(|p| p.seq).collect();
    let same = in_fitted.iter().filter(|s| plain.other_of(**s) == semantic.other_of(**s)).count();
    println!("算法对的 {} 章、{} 段里，两种做法对法一样的 {same}（{:.1}%）", fitted.len(), in_fitted.len(), 100.0 * same as f32 / in_fitted.len().max(1) as f32);
    // 对着的两段的余弦（只看两边都是 1-1 的）
    let mut cos: Vec<f32> = semantic.pairs.iter().filter(|(x, y)| semantic.other_of(*x).len() == 1 && semantic.original_of(*y).len() == 1).filter_map(|(x, y)| Some(crate::local::embed::dot(a.get(x)?, b.get(y)?))).collect();
    cos.sort_by(f32::total_cmp);
    if !cos.is_empty() {
        println!("对着的 1-1 两段的余弦：p10 {:.2} / p50 {:.2}", cos[cos.len() / 10], cos[cos.len() / 2]);
    }
    // App 存下的就是加相似度的这一份
    assert_eq!(state.with_db(|c| align::refine_all(c, &model, NOW)).unwrap(), 1);
    assert_eq!(state.with_db(|c| crate::concept::store::alignment_load(c, &en, &zh)).unwrap().unwrap(), semantic);
}

// ---------- 1.3.0 第 3 期：本机文件、网址种进来 ----------

/// 测试里的一个文件夹（原文件放这里）
fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pith-kbfiles-{name}-{}", crate::common::new_uid().unwrap()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn plant(c: &Connection, root: &std::path::Path, path: &std::path::Path) -> Material {
    let studio = crate::studio::resolve(c, root);
    let rel = format!("Sources/Files/{}", path.file_name().unwrap().to_string_lossy());
    let dest = studio.abs(&rel).unwrap();
    // 和原文件同一个文件夹里的（Markdown 引的图）一起放进 Sources/Files/
    fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() { copy_dir(&p, &to.join(e.file_name())) } else { std::fs::copy(&p, to.join(e.file_name())).unwrap(); }
        }
    }
    copy_dir(path.parent().unwrap(), dest.parent().unwrap());
    let r = super::files::read(&dest, None).unwrap().unwrap();
    let old = super::files::at_path(c, &dest.to_string_lossy(), &rel).unwrap();
    super::files::plant(c, &studio, &r, &rel, old.as_ref(), NOW).map(|(m, swap)| { swap.done(&studio); m }).unwrap()
}

#[test]
fn subtitles_lines_word_and_saved_pages_say_where_a_passage_is() {
    let dir = tmp("kinds");
    let read = |name: &str, bytes: &[u8]| {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        super::files::read(&p, None).unwrap().unwrap()
    };
    let srt = read("课.srt", "1\n00:00:01,000 --> 00:00:04,000\n今天讲分工。\n\n2\n00:00:05,500 --> 00:00:09,000\n分工受市场范围限制。\n".as_bytes());
    assert_eq!(srt.blocks.iter().map(|b| b.loc.as_str()).collect::<Vec<_>>(), ["00:00:01–00:00:09"]);
    // GBK 的纯文本：编码认出来，位置是行号
    let (gbk, _, _) = encoding_rs::GBK.encode("市场小，\n就养不起只干一件事的人。\n");
    let txt = read("小说.txt", &gbk);
    assert_eq!(txt.blocks[0].text, "市场小，\n就养不起只干一件事的人。");
    assert_eq!(txt.blocks[0].loc, "第 1–2 行");
    assert_eq!(txt.meta["encoding"], "GBK（猜的）");
    // Word：大纲级别有的段落是小标题，位置是「〈小标题〉第几段」
    let docx = read("报告.docx", &engine_word::samples::build().write().unwrap());
    assert!(docx.blocks.iter().any(|b| b.role == "heading"));
    assert!(docx.blocks.iter().filter(|b| b.role == "body").all(|b| b.loc.contains("段")), "{:?}", docx.blocks.iter().map(|b| &b.loc).collect::<Vec<_>>());
    assert_eq!((docx.format.kind(), docx.format.txt()), ("file", false));
    // 存下的网页：网页里写着原来的网址，种进来是网页快照，一段一块
    let html = read(
        "知网 · 分工.html",
        "<!DOCTYPE html>\n<!-- saved from url=(0032)https://example.org/paper/42 -->\n<html><head><title>市场范围与分工</title></head><body><article><h1>市场范围与分工</h1><p>分工的程度受市场范围的限制，这是斯密的第三章。</p><h2>水运</h2><p>水运打开的市场比陆运大。</p></article></body></html>".as_bytes(),
    );
    assert_eq!(html.meta["pageUrl"], "https://example.org/paper/42");
    assert_eq!((html.format.kind(), html.title.as_str()), ("web", "市场范围与分工"));
    assert!(html.blocks.iter().any(|b| b.loc == "〈水运〉第 1 段" || b.loc.ends_with("〈水运〉第 4 段") || b.loc.contains("〈水运〉")), "{:?}", html.blocks.iter().map(|b| (&b.role, &b.loc)).collect::<Vec<_>>());
    let c = memory_db();
    let m = plant(&c, &tmp("html-root"), &dir.join("知网 · 分工.html"));
    assert_eq!((m.kind.as_str(), m.url.as_deref()), ("web", Some("https://example.org/paper/42")));
    assert_eq!(retrieve::source(&c, m.id).unwrap().file, None, "存下的网页不给 txt_* 工具");
}

#[test]
fn the_model_reads_planted_text_files_through_txt_tools() {
    let c = memory_db();
    let (dir, root) = (tmp("tools"), tmp("tools-root"));
    let novel = dir.join("回目.txt");
    let body: String = (1..=4).map(|n| format!("第{n}回 第{n}回的题目\n\n　　这是第{n}回的正文，讲分工和市场。\n\n")).collect();
    std::fs::write(&novel, &body).unwrap();
    let m = plant(&c, &root, &novel);
    let id = super::files::of_material(&c, &m.uid).unwrap().unwrap().id;
    // 2.0.0 起走装好的 engine（没装就跳过）
    let Some(catalog) = crate::engines::installed_for_tests(false, Some("off".into())) else { return };
    let db = Mutex::new(c);
    let kit = crate::engines::Caller {
        catalog: std::sync::Arc::new(catalog),
        resolve: Box::new(|id: &str| {
            let n: i64 = id.trim().strip_prefix("FILE-").and_then(|n| n.parse().ok()).ok_or("要写 FILE-3")?;
            super::Db::with(&db, |c| super::files::tool_file(c, &root, n))
        }),
        key: Box::new(|_| Ok(None)),
        meter: None,
        images: root.join("chat-images"),
        ledger: Some("off".into()),
    };
    let go = || false;
    let call = |name: &str, input: serde_json::Value| kit.call(name, &input, false, &go, Some(&|_| false)).map(|s| s.text);
    let file = super::files::file_id(id);
    let outline = call("txt_outline", serde_json::json!({ "file": file })).unwrap();
    assert!(outline.contains("第3回"), "{outline}");
    let read = call("txt_read", serde_json::json!({ "file": file, "section": "第2回" })).unwrap();
    assert!(read.contains("这是第2回的正文") && !read.contains("这是第3回的正文"), "{read}");
    let found = call("txt_find", serde_json::json!({ "file": file, "query": "第4回的正文" })).unwrap();
    assert!(found.contains("第4回"), "{found}");
    // 只放行知识库里引擎读得了的
    let err = call("txt_read", serde_json::json!({ "file": "FILE-999" })).unwrap_err();
    assert!(err.contains("没有 FILE-999"), "{err}");
    assert!(call("txt_read", serde_json::json!({ "file": "/etc/hosts" })).is_err());
    // 文件编号规矩已挪进系统提示词；工具在「文件」一组
    let toolbox = crate::harness::tools::Toolbox::main().with_all_loaded();
    assert!(crate::harness::prompt::FILE_RULE.contains("FILE-3"));
    assert!(toolbox.specs().iter().any(|t| t.name == "txt_read"));
    assert_eq!(toolbox.tools().iter().filter(|t| t.group == "txt").count(), 4);
}

// ---------- 1.3.0 第 4 期：书和图 ----------

/// 一张有字的图：engine-pdf 的英文样本第一页画成 PNG
pub(crate) fn picture_with_words() -> Vec<u8> {
    let pdf = engine_pdf::samples::Sample::TextEn.generate().unwrap();
    engine_pdf::Document::from_bytes(&pdf).unwrap().render(1, engine_pdf::ImageFormat::Png, 1600).unwrap().bytes
}

/// 一本小书：两段正文、一张只有图的块（图注在后面）
pub(crate) fn pictured_epub(png: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default();
    let mut file = |name: &str, body: &[u8]| {
        w.start_file(name, opt).unwrap();
        w.write_all(body).unwrap();
    };
    file("mimetype", b"application/epub+zip");
    file("META-INF/container.xml", br#"<container><rootfiles><rootfile full-path="OEBPS/c.opf"/></rootfiles></container>"#);
    file(
        "OEBPS/c.opf",
        r#"<package unique-identifier="uid"><metadata><dc:title>别针工厂</dc:title><dc:language>zh</dc:language><dc:creator>测试</dc:creator><dc:identifier id="uid">urn:uuid:42</dc:identifier></metadata>
           <manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="p" href="img/pin.png" media-type="image/png"/></manifest><spine><itemref idref="a"/></spine></package>"#
            .as_bytes(),
    );
    file(
        "OEBPS/a.xhtml",
        r#"<html><body><h1>第一章 分工</h1>
           <p>别针工厂分十八道工序，十个人一天能做四万八千枚针，一个人做不了二十枚。</p>
           <div><img src="img/pin.png" alt="别针工厂的示意图"/></div>
           <p>图 1 别针工厂里的十八道工序。</p>
           <p>分工的程度受市场范围的限制，这是第三章要讲的。</p></body></html>"#
            .as_bytes(),
    );
    file("OEBPS/img/pin.png", png);
    w.finish().unwrap().into_inner()
}

#[test]
fn an_epub_is_planted_as_a_parsed_book_with_its_pictures() {
    let c = memory_db();
    let (dir, root) = (tmp("epub"), tmp("epub-root"));
    let png = picture_with_words();
    let path = dir.join("别针工厂.epub");
    std::fs::write(&path, pictured_epub(&png)).unwrap();
    let m = plant(&c, &root, &path);
    // 先解析成书（读书的页也能打开），材料是全文，块从书来
    assert_eq!((m.kind.as_str(), m.source_kind.as_deref(), m.title.as_str()), ("full", Some("concept_text"), "别针工厂"));
    assert!(m.sub.contains("EPUB"));
    let text_uid = m.source_ref.clone().unwrap();
    assert!(crate::concept::store::text_id(&c, &text_uid).is_ok());
    let ps = passages::all(&c, m.id).unwrap();
    assert!(ps.iter().any(|p| p.text.contains("四万八千枚")));
    // 原文件、给模型的编号（EPUB 也能用 txt_*）、页边注的「打开原文件」
    let f = super::files::of_material(&c, &m.uid).unwrap().unwrap();
    assert_eq!((f.format.as_str(), f.meta["text"].as_str()), ("epub", Some(text_uid.as_str())));
    assert_eq!(retrieve::source(&c, m.id).unwrap().file, Some(super::files::file_id(f.id)));
    let body = ps.iter().find(|p| p.text.contains("四万八千枚")).unwrap();
    assert!(cite::cites(&c, &[cite::Handle::P(body.id)]).unwrap()[0].open_file);
    // 插图跟在图注那一段后面，存了一份，界面和模型拿得到
    let pics = super::images::of_material(&c, m.id).unwrap();
    assert_eq!(pics.len(), 1, "{pics:?}");
    let (at, pic) = &pics[0];
    let caption = ps.iter().find(|p| Some(p.id) == *at).expect("图跟在一段后面");
    assert!(caption.text.starts_with("图 1"), "{}", caption.text);
    assert_eq!(pic.caption, "别针工厂的示意图");
    let (file, ext, _) = super::images::file(&c, &crate::studio::Studio::new(root.join("Studio")), pic.id).unwrap().unwrap();
    assert_eq!((ext.as_str(), std::fs::read(&file).unwrap() == png), ("png", true));
    assert_eq!(super::images::for_passages(&c, &[caption.id]).unwrap(), vec![pic.clone()]);
    assert_eq!(cite::cites(&c, &[cite::Handle::P(caption.id)]).unwrap()[0].images.iter().map(|i| (i.kind, i.id)).collect::<Vec<_>>(), [("kb", pic.id)]);
    let view = read::view(&c, m.id, None, None).unwrap();
    assert_eq!(view.images.get(&caption.id).map(Vec::len), Some(1));
    // 同样的书再种一次：就是那一份；同一条路径换了内容：重新解析同一份书，材料还是那一份
    assert_eq!(plant(&c, &root, &path).uid, m.uid);
    std::fs::write(&path, concept_engine::fixture::chinese_epub()).unwrap();
    let again = plant(&c, &root, &path);
    assert_eq!(again.uid, m.uid);
    assert_eq!(super::files::of_material(&c, &m.uid).unwrap().unwrap().meta["text"].as_str(), Some(text_uid.as_str()));
    assert!(super::images::of_material(&c, m.id).unwrap().is_empty(), "新的书里没有图");
    assert_eq!(c.query_row("SELECT COUNT(*) FROM concept_texts", [], |r| r.get::<_, i64>(0)).unwrap(), 1, "还是那一份书");
}

#[test]
fn a_picture_is_planted_with_the_words_recognized_in_it() {
    let c = memory_db();
    let (dir, root) = (tmp("pic"), tmp("pic-root"));
    let path = dir.join("截图.png");
    std::fs::write(&path, picture_with_words()).unwrap();
    let m = plant(&c, &root, &path);
    assert_eq!((m.kind.as_str(), m.sub.as_str()), ("image", "图片 · 截图.png"));
    assert!(m.picture.is_some(), "卡片上是那张图");
    let ps = passages::all(&c, m.id).unwrap();
    assert!(!ps.is_empty(), "认出了字");
    assert!(ps.iter().all(|p| p.loc.contains('行')), "{:?}", ps.iter().map(|p| &p.loc).collect::<Vec<_>>());
    // 命中图片材料的哪一块，都给能看图的模型那张图；页边注里有它
    let pics = super::images::for_passages(&c, &[ps[0].id]).unwrap();
    assert_eq!(pics.iter().map(|p| (p.kind, Some(p.id))).collect::<Vec<_>>(), [("kb", m.picture)]);
    assert_eq!(cite::cites(&c, &[cite::Handle::P(ps[0].id)]).unwrap()[0].images.len(), 1);
    let view = read::view(&c, m.id, None, None).unwrap();
    assert_eq!(view.picture.map(|p| p.id), m.picture);
    // Markdown 里插的本机图：记在它所在的那一块后面
    let md = dir.join("笔记.md");
    std::fs::create_dir_all(dir.join("img")).unwrap();
    std::fs::copy(&path, dir.join("img").join("白板.png")).unwrap();
    std::fs::write(&md, "# 白板\n\n今天在白板上画了分工。\n\n![白板上的图](img/白板.png)\n\n后面还有一段。\n").unwrap();
    let n = plant(&c, &root, &md);
    let pics = super::images::of_material(&c, n.id).unwrap();
    assert_eq!(pics.len(), 1);
    let at = pics[0].0.expect("跟在一块后面");
    assert!(passages::get(&c, at).unwrap().unwrap().text.contains("白板上的图") || passages::get(&c, at).unwrap().unwrap().text.contains("今天在白板上"));
    assert_eq!(pics[0].1.caption, "白板上的图");
}

#[test]
fn searching_hands_back_the_pictures_of_the_hits() {
    let c = memory_db();
    let (dir, root) = (tmp("pic-hit"), tmp("pic-hit-root"));
    let md = dir.join("白板.md");
    std::fs::write(dir.join("a.png"), picture_with_words()).unwrap();
    std::fs::write(&md, "# 白板\n\n关于搬运工的一段话，搬运工只在大城市有活干。\n\n![搬运工](a.png)\n").unwrap();
    plant(&c, &root, &md);
    let db = Mutex::new(c);
    let f = retrieve::search(&db, &off(), "搬运工", 5).unwrap();
    assert!(!f.hits.is_empty());
    let ids: Vec<i64> = f.hits.iter().map(|h| h.passage.id).collect();
    let pictures = super::images::for_passages(&db.lock().unwrap(), &ids).unwrap();
    assert_eq!(pictures.len(), 1, "命中的那一块后面有一张图");
    assert_eq!(pictures[0].caption, "搬运工");
}

/// 没有目录的长 PDF 按 20 页分的「章」有页码时不进位置（1.3.0 第 7 期真验收里看到「第 1–20 页 · 第 1 页」）；真的章名照写
#[test]
fn page_range_units_are_not_repeated_in_locations() {
    let p = super::passages::Passage { unit_label: "第 1–20 页".into(), page: Some("1".into()), ..Default::default() };
    assert_eq!(retrieve::locator(&p), "第 1 页");
    let q = super::passages::Passage { unit_label: "Leaders".into(), page: Some("7".into()), ..Default::default() };
    assert_eq!(retrieve::locator(&q), "Leaders · 第 7 页");
}


#[test]
fn an_empty_section_never_borrows_the_next_body() {
    let c = memory_db();
    let m = store::material_add(&c, &note("章节", ""), NOW).unwrap();
    let block = |role: &str, unit: &str, text: &str| passages::Block { role: role.into(), unit_key: unit.into(), text: text.into(), ..Default::default() };
    passages::write(&c, m.id, &[
        block("heading", "3", "3.2 收入确认"),
        block("heading", "3", "3.3 成本计量"),
        block("body", "3", "设备折旧。"),
        block("heading", "3", "3.4 税率"),
        block("body", "4", "附录。"),
    ]).unwrap();
    let db = Mutex::new(c);
    let search = |q| retrieve::search(&db, &off(), q, 3).unwrap().hits;
    assert!(search("3.2 收入确认").is_empty());
    assert!(search("3.4 税率").is_empty());
    assert_eq!(search("3.3 成本计量")[0].passage.text, "设备折旧。");
}

#[test]
fn stale_and_matter_vectors_never_count_as_indexed() {
    let c = memory_db();
    let m = store::material_add(&c, &note("记录", "# 风速\n\n阵风。\n\n# 潮位\n\n涨潮。\n\n# 备注\n\n晴天。"), NOW).unwrap();
    let bodies: Vec<_> = passages::all(&c, m.id).unwrap().into_iter().filter(|p| p.role == "body").collect();
    let db = Mutex::new(c);
    let local = mock();
    let fill = || index::index_all(&db, &local, &AtomicBool::new(false), &|_,_| {}).unwrap();
    assert_eq!(fill(), 3);
    let search = || retrieve::search(&db, &local, "阵风", 3).unwrap();
    assert!(search().note.is_none());
    {
        let c = db.lock().unwrap();
        c.execute("UPDATE passages SET role='matter' WHERE id=?1", [bodies[1].id]).unwrap();
        c.execute("UPDATE passages SET text='多云。' WHERE id=?1", [bodies[2].id]).unwrap();
    }
    assert!(search().note.unwrap().contains("1 / 2"));
    {
        let c = db.lock().unwrap();
        let changed = passages::all(&c, m.id).unwrap().into_iter().map(|p| (p.id, p.role, p.text)).collect::<Vec<_>>();
        index::update(&c, &changed, &[]).unwrap();
        assert_eq!(c.query_row("SELECT passage_id FROM search.kb_vecs", [], |r| r.get::<_,i64>(0)).unwrap(), bodies[0].id);
        assert_eq!(c.query_row("SELECT count(*) FROM search.kb_vecs", [], |r| r.get::<_,i64>(0)).unwrap(), 1);
    }
    assert_eq!(fill(), 1);
    assert!(search().note.is_none());
}

#[test]
fn outside_search_shares_one_deadline_and_falls_back_to_words() {
    use std::time::{Duration, Instant};
    let c = memory_db();
    store::material_add(&c, &note("记录", "# 调试\n\n重排失败测试 潮汐记录。\n\n# 其他\n\n无关段落。"), NOW).unwrap();
    let db = Mutex::new(c);
    let local = mock();
    index::index_all(&db, &local, &AtomicBool::new(false), &|_,_| {}).unwrap();
    let find = |q, end| retrieve::search_until(&db, &local, q, 5, None, Some(end)).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    let good = find("潮汐记录", end);
    assert!(good.reranked && good.mode == "semantic" && good.note.is_none());
    let late = find("潮汐记录", Instant::now());
    assert!(late.mode == "keyword" && !late.reranked && late.note.unwrap().contains("只按词"));
    assert!(late.hits.len() == 1 && late.hits[0].via == "keyword");
    // 向量赶上了、重排没赶上：照向量排，不丢掉
    let half = find("重排失败测试", end);
    assert!(half.mode == "semantic" && !half.reranked && half.note.unwrap().contains("向量的相似度"));
    let inside = retrieve::search(&db, &local, "重排失败测试", 5).unwrap();
    assert_eq!(inside.mode, "semantic");
    assert!(inside.note.unwrap().contains("向量的相似度"));
}
