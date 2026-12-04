//! 知识库（fresh）：一份材料进几个库、段落块、1.1.0 的升级（书迁进来、重复的并成一份）、检索、读原文、引用编号、用向量对齐。
//! 升级、导出恢复带上这几张表：`transfer/tests.rs` 的 rich_library（`chat::tests::sample`）和 `exercise`。

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use rusqlite::Connection;

use super::store::{self, Material};
use super::{align, cite, index, passages, read, retrieve};
use crate::common::err;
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

fn note(kb: &str, title: &str, body: &str) -> Material {
    Material { kb: kb.into(), kind: "note".into(), title: title.into(), body: body.into(), ..Default::default() }
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn a_material_lives_in_several_knowledge_bases() {
    let c = memory_db();
    assert!(store::kb_create(&c, " ", "", NOW).is_err());
    let a = store::kb_create(&c, "毕业论文", "政治效能感", NOW).unwrap();
    let b = store::kb_create(&c, "读《国富论》", "", NOW).unwrap();
    let m = Material { kb: a.clone(), kind: "report".into(), title: "斯密怎么评价东印度公司".into(), source_kind: Some("research_run".into()), source_ref: Some("RUN1".into()), ..Default::default() };
    let first = store::material_add(&c, &m, NOW).unwrap();
    assert_eq!((first.kb.as_str(), first.kbs.clone()), (a.as_str(), vec![a.clone()]));
    let again = store::material_add(&c, &m, "2026-11-26T11:00:00.000Z").unwrap();
    assert_eq!((again.uid.as_str(), again.tended_at.as_str()), (first.uid.as_str(), "2026-11-26T11:00:00.000Z"), "同一个库里再种：照料一下");
    // 种进另一个库：还是那一份，多了一个库
    let both = store::material_add(&c, &Material { kb: b.clone(), ..m.clone() }, NOW).unwrap();
    assert_eq!(both.uid, first.uid);
    assert_eq!(both.kbs, [a.clone(), b.clone()]);
    assert_eq!(store::kbs_list(&c).unwrap().iter().map(|k| k.count).collect::<Vec<_>>(), [1, 1]);
    assert_eq!(store::materials(&c, Some(&b)).unwrap()[0].kb, b, "在一个库里列的时候，kb 是那个库");
    assert!(store::material_add(&c, &Material { kind: "poem".into(), ..m.clone() }, NOW).is_err());
    assert!(store::material_add(&c, &Material { kb: "nope".into(), ..m.clone() }, NOW).is_err());

    let up = store::material_update(&c, &first.uid, "东印度公司", "垄断", 5, NOW).unwrap();
    assert_eq!((up.title.as_str(), up.stage), ("东印度公司", 2), "阶段夹在 0–2");

    // 从家里拿掉：别的库还有，家挪过去
    store::material_remove(&c, &first.uid, Some(&a)).unwrap();
    let moved = store::material_get(&c, &first.uid).unwrap();
    assert_eq!((moved.kb.as_str(), moved.kbs.clone()), (b.as_str(), vec![b.clone()]));
    // 再放回 a；删掉 b：家挪回 a，材料还在
    store::material_link(&c, &first.uid, &a, NOW).unwrap();
    store::kb_delete(&c, &b).unwrap();
    assert_eq!(store::material_get(&c, &first.uid).unwrap().kbs, std::slice::from_ref(&a));
    // 只在一个库里的：拿掉就没了，段落块一起
    let only = store::material_add(&c, &note(&a, "笔记", "一段。"), NOW).unwrap();
    assert_eq!(only.passages, 1);
    store::material_remove(&c, &only.uid, Some(&a)).unwrap();
    assert!(store::material_get(&c, &only.uid).is_err());
    assert_eq!(count(&c, "SELECT COUNT(*) FROM passages"), 1, "只剩那份报告的一块");

    // 对话删了，材料还在
    let conv = crate::chat::store::create(&c, "问", "pith", &[], None, None, NOW).unwrap();
    let saved = store::material_add(&c, &Material { kb: a.clone(), kind: "answer".into(), title: "回答".into(), conversation: Some(conv.clone()), ..Default::default() }, NOW).unwrap();
    crate::chat::store::delete(&c, &conv).unwrap();
    assert_eq!(store::material_get(&c, &saved.uid).unwrap().conversation, None);
    store::kb_delete(&c, &a).unwrap();
    assert!(store::materials(&c, None).unwrap().is_empty(), "只在这个库里的材料一起删");
    assert_eq!(count(&c, "SELECT COUNT(*) FROM passages"), 0);
}

#[test]
fn bodies_are_cut_into_passages_that_keep_their_ids() {
    let c = memory_db();
    let kb = store::kb_create(&c, "随手存", "", NOW).unwrap();
    let long = "分工受市场范围的限制。".repeat(200);
    let body = format!("# 斯密\n\n短的一句。\n\n又一句短的。\n\n{long}\n\n## 后来的人\n\nStigler 1951 说行业年轻时企业什么都自己做。");
    let m = store::material_add(&c, &note(&kb, "读书笔记", &body), NOW).unwrap();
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
    let hit = index::keyword(&c, "Stigler", &[], 5).unwrap();
    assert_eq!(hit.len(), 1);
    let stigler = hit[0].0;
    let changed = body.replace("又一句短的。", "又一句改过的。");
    store::material_update(&c, &m.uid, "读书笔记", &changed, 0, NOW).unwrap();
    let after = passages::all(&c, m.id).unwrap();
    assert_eq!(after.iter().map(|p| p.id).collect::<Vec<_>>(), ps.iter().map(|p| p.id).collect::<Vec<_>>(), "块的第一段没改，块的 id 都不变");
    assert!(index::keyword(&c, "改过", &[], 5).unwrap().iter().any(|(id, _)| *id == ps[1].id));
    assert!(index::keyword(&c, "句短", &[], 5).unwrap().is_empty(), "改掉的字不在索引里了");
    // 整句原文里没有：按词放宽（中文二元组、西文的词）还找得到
    assert!(index::keyword(&c, "市场的范围怎样限制分工", &[], 5).unwrap().iter().any(|(id, _)| ps.iter().any(|p| p.id == *id && p.text.starts_with("分工受市场"))));
    assert_eq!(index::keyword(&c, "what did Stigler say about young industries", &[], 5).unwrap()[0].0, stigler);
    assert!(index::keyword(&c, "完全无关的问句", &[], 5).unwrap().is_empty());
    assert_eq!(index::keyword(&c, "Stigler", &[], 5).unwrap()[0].0, stigler);
    // 在一块的开头插一段：那一块的第一段换了、编号跟着换，前面的块 id 照旧
    let inserted = changed.replace("## 后来的人\n\n", "## 后来的人\n\n新加在小标题下面的一段。\n\n");
    store::material_update(&c, &m.uid, "读书笔记", &inserted, 0, NOW).unwrap();
    let again = passages::all(&c, m.id).unwrap();
    assert!(ps[..ps.len() - 1].iter().all(|p| again.iter().any(|q| q.id == p.id)), "前面的块都还在");
    // 变短：多出来的块和索引一起拿掉
    store::material_update(&c, &m.uid, "读书笔记", "只剩一句。", 0, NOW).unwrap();
    assert_eq!(passages::all(&c, m.id).unwrap().len(), 1);
    assert!(index::keyword(&c, "Stigler", &[], 5).unwrap().is_empty());
    assert!(!index::ensure(&c).unwrap(), "索引和主库对得上");
    // 索引坏了（比如 search.db 被删）：对一遍就重建
    c.execute_batch("DELETE FROM search.kb_fts").unwrap();
    assert!(index::ensure(&c).unwrap());
    assert_eq!(index::keyword(&c, "只剩", &[], 5).unwrap().len(), 1);
}

/// 第一次打开 1.1.0：0011 之后的升级还没做过
fn reset_upgrade(c: &Connection) {
    c.execute("DELETE FROM settings WHERE key = 'kb.v11'", []).unwrap();
}

#[test]
fn upgrade_moves_parsed_books_in_and_merges_duplicates() {
    let (_dir, state, en, zh, _) = library_with_books("kb-upgrade");
    state
        .with_db(|c| {
            reset_upgrade(c);
            // 0011 以前：同一份调查在两个库里各一份（直接写，绕过现在的去重）；英文书已经种在「读《国富论》」里
            let a = store::kb_create(c, "读《国富论》", "", NOW)?;
            let b = store::kb_create(c, "论文", "", NOW)?;
            for (kb, stage) in [(&a, 0), (&b, 2)] {
                c.execute(
                    "INSERT INTO kb_materials (uid, kb_id, kind, title, stage, source_kind, source_ref, created_at, tended_at) VALUES (?1, (SELECT id FROM knowledge_bases WHERE uid = ?2), 'report', '调查', ?3, 'research_run', 'RUN1', ?4, ?4)",
                    rusqlite::params![crate::common::new_uid()?, kb, stage, NOW],
                )
                .map_err(err)?;
            }
            c.execute(
                "INSERT INTO kb_materials (uid, kb_id, kind, title, source_kind, source_ref, created_at, tended_at) VALUES ('BOOK', (SELECT id FROM knowledge_bases WHERE uid = ?1), 'full', 'Wealth', 'concept_text', ?2, ?3, ?3)",
                rusqlite::params![a, en, NOW],
            )
            .map_err(err)?;
            assert_eq!(store::upgrade(c, NOW)?, 1, "只有中文书要迁");
            let all = store::materials(c, None)?;
            let reports: Vec<&Material> = all.iter().filter(|m| m.kind == "report").collect();
            assert_eq!(reports.len(), 1, "并成一份");
            assert_eq!((reports[0].stage, reports[0].kbs.len()), (2, 2));
            let books: Vec<&Material> = all.iter().filter(|m| m.kind == "full").collect();
            assert_eq!(books.len(), 2);
            let shelf = store::kbs_list(c)?.into_iter().find(|k| k.name == store::INBOX).unwrap();
            assert_eq!(shelf.count, 1);
            // 书的段落块：一段一块，段落号、页码、章照文本
            let t = crate::concept::store::text_load(c, &en)?;
            let en_m = books.iter().find(|m| m.source_ref.as_deref() == Some(en.as_str())).unwrap();
            assert_eq!(en_m.uid, "BOOK", "已经种过的不再种");
            assert_eq!(en_m.passages as usize, t.paragraphs.len());
            let p = t.paragraph("I.i.3").unwrap();
            let got = passages::at(c, en_m.id, p.seq as i64)?.unwrap();
            assert_eq!((got.key.as_str(), got.role.as_str(), got.text.as_str()), ("I.i.3", "body", p.text.as_str()));
            assert_eq!(got.page, t.paragraph_pages(p.seq));
            assert_eq!(got.unit_key, "I.i");
            // 再启动一次：什么都不多
            assert_eq!(store::upgrade(c, NOW)?, 0);
            assert_eq!(store::materials(c, None)?.len(), 3);
            assert!(store::by_source(c, "concept_text", &zh)?.is_some());
            Ok(())
        })
        .unwrap();
}

#[test]
fn the_old_shelf_becomes_an_inbox_that_empties_as_books_get_filed() {
    let c = memory_db();
    // 1.1.0 第 3 期建的「书架」：改名暂存箱；站主自己建的同名库不动
    let mine = store::kb_create(&c, "书架", "我自己的", NOW).unwrap();
    let shelf = store::kb_create(&c, "书架", "解析好的书（1.1.0 从概念研究迁过来）", NOW).unwrap();
    let paper = store::kb_create(&c, "论文", "", NOW).unwrap();
    let book = store::material_add(&c, &Material { kb: shelf.clone(), kind: "full".into(), title: "国富论".into(), source_kind: Some("concept_text".into()), source_ref: Some("t1".into()), ..Default::default() }, NOW).unwrap();
    store::upgrade(&c, NOW).unwrap();
    let names: Vec<(String, String)> = store::kbs_list(&c).unwrap().into_iter().map(|k| (k.uid, k.name)).collect();
    assert!(names.contains(&(shelf.clone(), store::INBOX.to_string())) && names.contains(&(mine, "书架".to_string())), "{names:?}");
    // 放进「论文」：从暂存箱里拿出来，家挪过去
    let filed = store::material_link(&c, &book.uid, &paper, NOW).unwrap();
    assert_eq!(filed.kbs, vec![paper.clone()]);
    assert_eq!(store::materials(&c, Some(&shelf)).unwrap().len(), 0);
    // 同一来源再种一次进论文：也不回暂存箱
    store::material_add(&c, &Material { kb: paper.clone(), kind: "full".into(), title: "国富论".into(), source_kind: Some("concept_text".into()), source_ref: Some("t1".into()), ..Default::default() }, NOW).unwrap();
    assert_eq!(store::materials(&c, Some(&paper)).unwrap().len(), 1);
    // 再启动：不再改名
    store::upgrade(&c, NOW).unwrap();
    assert_eq!(store::kbs_list(&c).unwrap().iter().filter(|k| k.name == store::INBOX).count(), 1);
}

/// 两本书都迁进知识库（暂存箱），返回（原著的材料 id, 译本的材料 id）
fn shelve(state: &crate::AppState, en: &str, zh: &str) -> (i64, i64) {
    state
        .with_db(|c| {
            reset_upgrade(c);
            store::upgrade(c, NOW)?;
            let id = |u: &str| -> Result<i64, String> { store::material_id(c, &store::by_source(c, "concept_text", u)?.unwrap()) };
            Ok((id(en)?, id(zh)?))
        })
        .unwrap()
}

#[test]
fn search_finds_passages_by_meaning_and_words_with_the_translation() {
    let (_dir, state, en, zh, _) = library_with_books("kb-search");
    let (en_m, zh_m) = shelve(&state, &en, &zh);
    let local = mock();
    // 还没有向量：只按词，并说明
    let f = retrieve::search(&state, &local, "pin-maker", &[], 6).unwrap();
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
    let f = retrieve::search(&state, &local, "Why is the division of labour limited by the extent of the market?", &[], 6).unwrap();
    assert_eq!((f.mode, f.reranked, f.note.is_none()), ("semantic", true, true), "{:?}", f.note);
    assert!(f.hits.iter().take(3).any(|h| h.passage.key == "I.iii.1"), "{:?}", f.hits.iter().map(|h| h.passage.key.clone()).collect::<Vec<_>>());
    assert!(f.hits.windows(2).all(|w| w[0].score >= w[1].score));
    // 中文问题：译本里找到的映射回原著，原著在前、中译跟着；同一组不重复
    let f = retrieve::search(&state, &local, "分工为什么受市场范围的限制", &[], 6).unwrap();
    assert!(!f.hits.is_empty());
    assert!(f.hits.iter().all(|h| h.source.id == en_m || h.pair.is_empty()), "{:?}", f.hits.iter().map(|h| (h.source.id, h.passage.key.clone())).collect::<Vec<_>>());
    let keys: Vec<i64> = f.hits.iter().map(|h| h.passage.id).collect();
    assert_eq!(keys.len(), keys.iter().collect::<std::collections::HashSet<_>>().len());
    let text = retrieve::format("分工为什么受市场范围的限制", &f);
    assert!(text.contains(&format!("[P{}]", f.hits[0].passage.id)) && text.contains("对照 [P") && text.contains("[材料 "));
    // 范围：勾了一个没有这本书的库就找不到
    let other = state.with_db(|c| store::kb_create(c, "空的", "", NOW)).unwrap();
    let f = retrieve::search(&state, &local, "market", &[other], 6).unwrap();
    assert!(f.hits.is_empty() && f.note.as_deref().unwrap().contains("还没有材料"));
    // 本机模型用不了：只按词
    let f = retrieve::search(&state, &off(), "pin-maker", &[], 6).unwrap();
    assert_eq!(f.mode, "keyword");
    assert!(f.note.as_deref().unwrap().contains("只按词"));
    // 列出材料（搜索词空着）
    let list = state.with_db(|c| retrieve::list_materials(c, &[])).unwrap();
    assert!(list.contains(&format!("[材料 {en_m}] 书")));
}

#[test]
fn reading_context_chapters_outlines_and_translations() {
    let (_dir, state, en, zh, _) = library_with_books("kb-read");
    let (en_m, _) = shelve(&state, &en, &zh);
    state
        .with_db(|c| {
            let t = crate::concept::store::text_load(c, &en)?;
            let p = passages::at(c, en_m, t.paragraph("I.iii.1").unwrap().seq as i64)?.unwrap();
            let ctx = read::read(c, &read::Req { passage: Some(p.id), scope: "context".into(), around: 1, translation: true, ..Default::default() })?;
            assert!(ctx.contains(&format!("[P{}] I.iii.1", p.id)) && ctx.contains("对照 [P"), "{ctx}");
            assert!(!ctx.contains("I.ii."), "上下文不出这一章");
            let ch = read::read(c, &read::Req { passage: Some(p.id), scope: "chapter".into(), ..Default::default() })?;
            let in_unit = t.body_of(t.paragraph("I.iii.1").unwrap().unit).count();
            assert_eq!(ch.matches("[P").count(), in_unit, "{ch}");
            // 材料：目录；按章号读
            let outline = read::read(c, &read::Req { material: Some(en_m), ..Default::default() })?;
            assert!(outline.contains("I.iii") && outline.contains("从 [P"), "{outline}");
            let by_key = read::read(c, &read::Req { material: Some(en_m), chapter: Some("I.iii".into()), ..Default::default() })?;
            assert_eq!(by_key, ch);
            assert!(read::read(c, &read::Req { passage: Some(999_999), ..Default::default() }).is_err());
            assert!(read::read(c, &read::Req::default()).is_err());
            // 整章太长：只给前一部分，说怎么接着读
            let (name, sub) = read::chapter_for_subagent(c, p.id, false)?;
            assert!(!name.is_empty() && sub.contains(&format!("[P{}]", p.id)));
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
    let kb = store::kb_create(&c, "随手存", "", NOW).unwrap();
    let body = (0..80).map(|i| format!("第 {i} 段。{}", "很长的一段话，".repeat(30))).collect::<Vec<_>>().join("\n\n");
    let m = store::material_add(&c, &note(&kb, "长笔记", &body), NOW).unwrap();
    let first = passages::all(&c, m.id).unwrap()[0].id;
    let ch = read::read(&c, &read::Req { passage: Some(first), scope: "chapter".into(), ..Default::default() }).unwrap();
    assert!(ch.contains("没给出") && ch.contains("delegate") && read::weight(&ch) < read::CHAPTER_BUDGET + 400, "{}", read::weight(&ch));
}

#[test]
fn cites_turn_into_margin_notes_with_page_translation_and_item() {
    let (_dir, state, en, zh, en_item) = library_with_books("kb-cite");
    let (en_m, _) = shelve(&state, &en, &zh);
    state
        .with_db(|c| {
            let t = crate::concept::store::text_load(c, &en)?;
            let p = passages::at(c, en_m, t.paragraph("I.i.3").unwrap().seq as i64)?.unwrap();
            let kb = store::kbs_list(c)?[0].uid.clone();
            let n = store::material_add(c, &note(&kb, "我的笔记", "分工的三个好处。"), NOW)?;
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
            assert_eq!(cites[1].kind, "笔记");
            let saved = cite::with_sources(&text, &cites);
            assert!(saved.starts_with("别针厂的例子 [1]") && saved.contains("出处：\n[1] 《") && saved.contains("\n[2] 《我的笔记》"));
            Ok(())
        })
        .unwrap();
}

#[test]
fn alignment_uses_vectors_once_both_books_have_them() {
    let (_dir, state, en, zh, _) = library_with_books("kb-align");
    shelve(&state, &en, &zh);
    let local = mock();
    let model = local.model(crate::local::Svc::Embedding).unwrap().key;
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
    let kb = store::kb_create(&c, "随手存", "", NOW).unwrap();
    store::material_add(&c, &note(&kb, "笔记", "Stigler 说分工受市场范围限制。"), NOW).unwrap();
    let db = Mutex::new(c);
    let f = retrieve::search(&db, &off(), "Stigler", &[], 5).unwrap();
    assert_eq!(f.hits.len(), 1);
    assert_eq!(f.hits[0].source.kind, "note");
}

/// 真实的两本《国富论》、真实的本机向量模型，走 App 自己的路（默认忽略；不联网、不花钱，会经 llmctl.sh 启动向量服务，跑完停掉）：
/// 解析两本 EPUB → 迁进知识库成段落块 → 补向量 → 只用长度和锚点对齐 vs 加上语义相似度对齐，打印聚合数字（不打印书里的文字）。
/// `PITH_LOCAL_MODELS=real PITH_BOOK_EN=local/wealth-of-nations/en-penguin-skinner.epub PITH_BOOK_ZH=local/wealth-of-nations/zh-yang-jingnian-2011.epub cargo test -p pith real_alignment -- --ignored --nocapture`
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
    let local = LocalModels::detect();
    assert_eq!(local.mode(), Mode::Real, "先设 PITH_LOCAL_MODELS=real，并确认 ~/Documents/LLM 在");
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
    local.stop_ours_on_exit();
    let made = made.unwrap();
    println!("补向量：新算 {made} 块，用时 {:.0} 秒", started.elapsed().as_secs_f32());
    let model = local.model(crate::local::Svc::Embedding).unwrap().key;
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

fn plant(c: &Connection, root: &std::path::Path, path: &std::path::Path, kb: &str) -> super::files::Planted {
    let r = super::files::read(path).unwrap();
    super::files::store_at(root).put(&r.bytes, &r.ext).unwrap();
    super::files::plant(c, root, &r, kb, NOW).unwrap()
}

#[test]
fn local_files_are_planted_with_engine_chunks_and_replanting_updates_the_same_material() {
    let c = memory_db();
    let kb = store::kb_create(&c, "读《国富论》", "", NOW).unwrap();
    let other = store::kb_create(&c, "毕业论文", "", NOW).unwrap();
    let (dir, root) = (tmp("md"), tmp("root"));
    let md = dir.join("分工的三个原因.md");
    let text = "# 分工的三个原因\n\n第一是熟练。\n\n第二是省下换工的时间。\n\n## 机器\n\n第三是发明了机器，一个人能做许多人的活。\n";
    std::fs::write(&md, text).unwrap();
    let first = plant(&c, &root, &md, &kb);
    assert_eq!(first.status, "new");
    let m = first.material.unwrap();
    assert_eq!((m.kind.as_str(), m.title.as_str(), m.sub.as_str(), m.passages), ("file", "分工的三个原因", "Markdown · 分工的三个原因.md", 4));
    let ps = passages::all(&c, m.id).unwrap();
    let shown: Vec<(&str, &str, &str)> = ps.iter().map(|p| (p.role.as_str(), p.loc.as_str(), p.text.as_str())).collect();
    assert_eq!(
        shown,
        [
            ("heading", "〈分工的三个原因〉", "分工的三个原因"),
            ("body", "〈分工的三个原因〉第 1–2 段", "第一是熟练。\n\n第二是省下换工的时间。"),
            ("heading", "〈分工的三个原因 › 机器〉", "机器"),
            ("body", "〈分工的三个原因 › 机器〉第 1 段", "第三是发明了机器，一个人能做许多人的活。"),
        ]
    );
    // 存了一份进 Pith（只读）；给模型的编号、检索结果里的位置
    let f = super::files::of_material(&c, &m.uid).unwrap().unwrap();
    let kept = super::files::store_at(&root).original(&f.sha256, &f.ext).unwrap();
    assert!(std::fs::metadata(&kept).unwrap().permissions().readonly());
    assert_eq!(f.path, md.canonicalize().unwrap().to_string_lossy());
    let src = retrieve::source(&c, m.id).unwrap();
    assert_eq!((src.file.clone(), src.local_file), (Some(super::files::file_id(f.id)), true));
    assert_eq!(retrieve::locator(&ps[3]), "〈分工的三个原因 › 机器〉第 1 段");
    assert!(retrieve::list_materials(&c, &[]).unwrap().contains(&format!("[材料 {} · FILE-{}]", m.id, f.id)));
    let cites = cite::cites(&c, &[cite::Handle::P(ps[3].id)]).unwrap();
    assert_eq!((cites[0].loc.as_str(), cites[0].open_file), ("〈分工的三个原因 › 机器〉第 1 段", true));
    // 原文件改了一段、再种一次：同一份材料，没改的块 id 不变，改了的那块换了
    std::fs::write(&md, text.replace("第三是发明了机器", "第三是有了机器")).unwrap();
    let again = plant(&c, &root, &md, &kb);
    assert_eq!((again.status.as_str(), again.material.as_ref().unwrap().uid.as_str()), ("updated", m.uid.as_str()));
    let after = passages::all(&c, m.id).unwrap();
    assert_eq!(after[..3].iter().map(|p| p.id).collect::<Vec<_>>(), ps[..3].iter().map(|p| p.id).collect::<Vec<_>>());
    assert_ne!(after[3].id, ps[3].id);
    assert!(after[3].text.contains("有了机器"));
    assert_eq!(count(&c, "SELECT COUNT(*) FROM kb_files"), 1);
    // 同样的内容换个地方、种进别的库：就是那一份，多一个库
    let copy = dir.join("副本.md");
    std::fs::copy(&md, &copy).unwrap();
    let same = plant(&c, &root, &copy, &other);
    assert_eq!(same.status, "same");
    assert_eq!(same.material.unwrap().kbs, [kb.clone(), other.clone()]);
    assert_eq!(count(&c, "SELECT COUNT(*) FROM kb_materials"), 1);
    // 打开原文件：原来的在就开原来的，没了开存进来的那一份
    assert_eq!(super::files::open_target(&c, &root, &m.uid).unwrap(), md.canonicalize().unwrap());
    std::fs::remove_file(&md).unwrap();
    assert_eq!(super::files::open_target(&c, &root, &m.uid).unwrap(), super::files::store_at(&root).original(&super::files::of_material(&c, &m.uid).unwrap().unwrap().sha256, "md").unwrap());
    // 不认得的、空的
    std::fs::write(dir.join("a.xyz"), "x").unwrap();
    assert!(super::files::read(&dir.join("a.xyz")).unwrap_err().contains("不是认得的格式"));
    std::fs::write(dir.join("空.txt"), "  \n").unwrap();
    assert!(super::files::read(&dir.join("空.txt")).unwrap_err().contains("没有读出文字"));
}

#[test]
fn subtitles_lines_word_and_saved_pages_say_where_a_passage_is() {
    let dir = tmp("kinds");
    let read = |name: &str, bytes: &[u8]| {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        super::files::read(&p).unwrap()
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
    let docx = read("报告.docx", &docx_engine::fixture::build().write().unwrap());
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
    let kb = store::kb_create(&c, "k", "", NOW).unwrap();
    let m = super::files::plant(&c, &tmp("html-root"), &html, &kb, NOW).unwrap().material.unwrap();
    assert_eq!((m.kind.as_str(), m.url.as_deref()), ("web", Some("https://example.org/paper/42")));
    assert_eq!(retrieve::source(&c, m.id).unwrap().file, None, "存下的网页不给 txt_* 工具");
}

#[test]
fn the_model_reads_planted_text_files_through_txt_tools() {
    let c = memory_db();
    let kb = store::kb_create(&c, "k", "", NOW).unwrap();
    let (dir, root) = (tmp("tools"), tmp("tools-root"));
    let novel = dir.join("回目.txt");
    let body: String = (1..=4).map(|n| format!("第{n}回 第{n}回的题目\n\n　　这是第{n}回的正文，讲分工和市场。\n\n")).collect();
    std::fs::write(&novel, &body).unwrap();
    let m = plant(&c, &root, &novel, &kb).material.unwrap();
    let id = super::files::of_material(&c, &m.uid).unwrap().unwrap().id;
    // 2.0.0 起走装好的 engine（没装就跳过）
    let Some(catalog) = crate::engines::installed_for_tests(false) else { return };
    let db = Mutex::new(c);
    let kit = crate::engines::Caller {
        catalog: std::sync::Arc::new(catalog),
        resolve: Box::new(|id: &str| {
            let n: i64 = id.trim().strip_prefix("FILE-").and_then(|n| n.parse().ok()).ok_or("要写 FILE-3")?;
            super::Db::with(&db, |c| super::files::tool_file(c, &root, n, &[]))
        }),
        mathpix: Box::new(|| None),
        meter: None,
        images: root.join("chat-images"),
        ledger: Some("off".into()),
    };
    let go = || false;
    let call = |name: &str, input: serde_json::Value| kit.call(name, &input, false, &go, &|_| false).map(|s| s.text);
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
    // 说明里写着怎么写 file；工具在「文件」一组
    let toolbox = crate::harness::tools::Toolbox::main();
    assert!(toolbox.specs().iter().find(|t| t.name == "txt_read").unwrap().description.contains("FILE-3"));
    assert_eq!(toolbox.tools().iter().filter(|t| t.plugin == "files").count(), 4);
}

#[test]
fn old_materials_keep_their_blank_line_chunks_until_the_body_changes() {
    let c = memory_db();
    let kb = store::kb_create(&c, "k", "", NOW).unwrap();
    let body = "# 旧笔记\n\n一句。\n\n两句。";
    let m = store::material_add(&c, &note(&kb, "旧笔记", body), NOW).unwrap();
    // 当成 1.1.0 种的：按空行切过
    c.execute("UPDATE kb_materials SET chunking = 0 WHERE id = ?1", [m.id]).unwrap();
    passages::sync(&c, m.id).unwrap();
    let old = passages::all(&c, m.id).unwrap();
    assert!(old.iter().all(|p| p.anchor.is_none() && p.loc.is_empty()));
    // 启动时的升级（只切还没有块的）不碰它
    store::upgrade(&c, NOW).unwrap();
    assert_eq!(passages::all(&c, m.id).unwrap(), old);
    // 正文改了：换成引擎的切法
    store::material_update(&c, &m.uid, "旧笔记", "# 旧笔记\n\n一句。\n\n三句。", 0, NOW).unwrap();
    let new = passages::all(&c, m.id).unwrap();
    assert!(new.iter().all(|p| p.anchor.is_some()));
    assert_eq!(count(&c, &format!("SELECT chunking FROM kb_materials WHERE id = {}", m.id)), 1);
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
    let kb = store::kb_create(&c, "读书", "", NOW).unwrap();
    let (dir, root) = (tmp("epub"), tmp("epub-root"));
    let png = picture_with_words();
    let path = dir.join("别针工厂.epub");
    std::fs::write(&path, pictured_epub(&png)).unwrap();
    let got = plant(&c, &root, &path, &kb);
    assert_eq!(got.status, "new");
    let m = got.material.unwrap();
    // 先解析成书（概念研究也能打开），材料是全文，块从书来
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
    let (file, ext, _) = super::images::file(&c, &root, pic.id).unwrap().unwrap();
    assert_eq!((ext.as_str(), std::fs::read(&file).unwrap() == png), ("png", true));
    assert_eq!(super::images::for_passages(&c, &[caption.id]).unwrap(), vec![pic.clone()]);
    assert_eq!(cite::cites(&c, &[cite::Handle::P(caption.id)]).unwrap()[0].images.iter().map(|i| (i.kind, i.id)).collect::<Vec<_>>(), [("kb", pic.id)]);
    let view = read::view(&c, m.id, None, None).unwrap();
    assert_eq!(view.images.get(&caption.id).map(Vec::len), Some(1));
    // 同样的书再种一次：就是那一份；同一条路径换了内容：重新解析同一份书，材料还是那一份
    assert_eq!(plant(&c, &root, &path, &kb).status, "same");
    std::fs::write(&path, concept_engine::fixture::chinese_epub()).unwrap();
    let again = plant(&c, &root, &path, &kb);
    assert_eq!((again.status.as_str(), again.material.as_ref().unwrap().uid.as_str()), ("updated", m.uid.as_str()));
    assert_eq!(super::files::of_material(&c, &m.uid).unwrap().unwrap().meta["text"].as_str(), Some(text_uid.as_str()));
    assert!(super::images::of_material(&c, m.id).unwrap().is_empty(), "新的书里没有图");
    assert_eq!(count(&c, "SELECT COUNT(*) FROM concept_texts"), 1, "还是那一份书");
}

#[test]
fn a_picture_is_planted_with_the_words_recognized_in_it() {
    let c = memory_db();
    let kb = store::kb_create(&c, "截图", "", NOW).unwrap();
    let (dir, root) = (tmp("pic"), tmp("pic-root"));
    let path = dir.join("截图.png");
    std::fs::write(&path, picture_with_words()).unwrap();
    let m = plant(&c, &root, &path, &kb).material.unwrap();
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
    let n = plant(&c, &root, &md, &kb).material.unwrap();
    let pics = super::images::of_material(&c, n.id).unwrap();
    assert_eq!(pics.len(), 1);
    let at = pics[0].0.expect("跟在一块后面");
    assert!(passages::get(&c, at).unwrap().unwrap().text.contains("白板上的图") || passages::get(&c, at).unwrap().unwrap().text.contains("今天在白板上"));
    assert_eq!(pics[0].1.caption, "白板上的图");
}

#[test]
fn searching_hands_back_the_pictures_of_the_hits() {
    let c = memory_db();
    let kb = store::kb_create(&c, "截图", "", NOW).unwrap();
    let (dir, root) = (tmp("pic-hit"), tmp("pic-hit-root"));
    let md = dir.join("白板.md");
    std::fs::write(dir.join("a.png"), picture_with_words()).unwrap();
    std::fs::write(&md, "# 白板\n\n关于搬运工的一段话，搬运工只在大城市有活干。\n\n![搬运工](a.png)\n").unwrap();
    plant(&c, &root, &md, &kb);
    let db = Mutex::new(c);
    let f = crate::chat::run::kb_search_in(&db, &off(), &[], "搬运工", 5, || {}).unwrap();
    assert!(f.hits > 0);
    assert_eq!(f.pictures.len(), 1, "命中的那一块后面有一张图");
    assert_eq!(f.pictures[0].caption, "搬运工");
}

/// 没有目录的长 PDF 按 20 页分的「章」有页码时不进位置（1.3.0 第 7 期真验收里看到「第 1–20 页 · 第 1 页」）；真的章名照写
#[test]
fn page_range_units_are_not_repeated_in_locations() {
    let p = super::passages::Passage { unit_label: "第 1–20 页".into(), page: Some("1".into()), ..Default::default() };
    assert_eq!(retrieve::locator(&p), "第 1 页");
    let q = super::passages::Passage { unit_label: "Leaders".into(), page: Some("7".into()), ..Default::default() };
    assert_eq!(retrieve::locator(&q), "Leaders · 第 7 页");
}

/// 只读打开的库（命令行 `pith`）：只用存下的对齐，没有就不带对照；不算、不写，也不报错
#[test]
fn a_read_only_connection_never_writes_an_alignment() {
    let (_dir, state, en, zh, _) = library_with_books("kb-align-readonly");
    let (en_m, _) = shelve(&state, &en, &zh);
    let count = |c: &Connection| c.query_row("SELECT COUNT(*) FROM concept_alignments", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err);
    state.with_db(|c| c.execute("DELETE FROM concept_alignments", []).map(|_| ()).map_err(crate::common::err)).unwrap();
    let ro = crate::cli::open_readonly(&state.paths).unwrap();
    assert!(retrieve::partner(&ro, en_m).unwrap().is_none(), "没存过：不带对照");
    assert_eq!(count(&ro).unwrap(), 0);
    // App 里（能写的连接）：算一遍、存下；之后只读的也用得上
    assert!(state.with_db(|c| retrieve::partner(c, en_m)).unwrap().is_some());
    assert_eq!(state.with_db(|c| count(c)).unwrap(), 1);
    let ro = crate::cli::open_readonly(&state.paths).unwrap();
    assert!(retrieve::partner(&ro, en_m).unwrap().is_some());
}

/// 自动种的 Markdown（接回的报告、暂存箱里的）：它插的本机图真身要在项目里才带进来
#[test]
fn a_markdown_read_within_a_folder_leaves_outside_images_behind() {
    let dir = crate::db::tests::temp_dir("kb-read-within");
    let (inside, outside) = (dir.join("project"), dir.join("elsewhere"));
    std::fs::create_dir_all(inside.join("img")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    // 最小的 PNG 头就够认成图片
    let png: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0];
    std::fs::write(inside.join("img/ours.png"), png).unwrap();
    std::fs::write(outside.join("theirs.png"), png).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.join("theirs.png"), inside.join("img/link.png")).unwrap();
    let md = inside.join("REPORT.md");
    std::fs::write(&md, format!("# 报告\n\n![里面的](img/ours.png)\n\n![外面的](../elsewhere/theirs.png)\n\n![绝对路径]({})\n\n![软链接](img/link.png)\n", outside.join("theirs.png").display())).unwrap();
    let by_src = |r: &super::files::Read, src: &str| r.images.iter().find(|im| im.src.contains(src)).map(|im| (im.bytes.is_some(), im.error.clone()));
    // 站主自己选文件种的：照旧都带
    let free = super::files::read(&md).unwrap();
    assert_eq!(by_src(&free, "elsewhere/theirs.png").map(|x| x.0), Some(true));
    // 自动种的：只带项目里的
    let kept = super::files::read_within(&md, Some(&inside)).unwrap();
    assert_eq!(by_src(&kept, "img/ours.png"), Some((true, None)));
    for src in ["../elsewhere/theirs.png", &outside.join("theirs.png").to_string_lossy(), "img/link.png"] {
        if cfg!(not(unix)) && src == "img/link.png" {
            continue;
        }
        let got = by_src(&kept, src).unwrap_or_else(|| panic!("{src}"));
        assert!(!got.0 && got.1.as_deref().is_some_and(|e| e.contains("项目外面")), "{src}：{got:?}");
    }
}
