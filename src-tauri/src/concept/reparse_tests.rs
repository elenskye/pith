//! 重新解析（`concept::reparse`）的测试：同样的内容重新解析什么都不变；段落号后移、译本重新解析时对齐跟着换；
//! 中途出错整个回滚。夹具的文字不进断言和输出。

use concept_engine::align::{self, Alignment};
use concept_engine::fixture;
use concept_engine::text::{Numbering, Paragraph, Text};

use super::commands;
use super::reparse::{self, Reparsed};
use super::store;
use super::tests::library_with_books;
use crate::AppState;
use crate::kb::{cite::Handle, commands::passage_where, passages, store as materials};

const INSERTED: &str = "A paragraph the new parser found in front of the chapter.";

fn reparse_with(state: &AppState, uid: &str, text: &Text) -> Result<Reparsed, String> {
    state.with_db(|c| {
        let row = store::text_row_get(c, uid)?;
        reparse::apply(c, &state.paths.backups, uid, text, &row.meta, &row.source_sha256)
    })
}

/// 库里和这两本书有关的一切（比「什么都没变」用）
#[derive(PartialEq)]
struct Everything {
    texts: Vec<store::TextRow>,
    bodies: Vec<Text>,
    alignment: Option<Alignment>,
}

fn everything(state: &AppState, en: &str, zh: &str) -> Everything {
    state
        .with_db(|c| Ok(Everything { texts: store::texts_list(c)?, bodies: vec![store::text_load(c, en)?, store::text_load(c, zh)?], alignment: store::alignment_load(c, en, zh)? }))
        .unwrap()
}

/// 英文夹具：第一章最前面多一段，页码整体往后一页
fn shifted(old: &Text) -> Text {
    let mut t = old.clone();
    fixture::insert_before(&mut t, "I.i.1", INSERTED);
    let next = |s: &str| (s.parse::<u32>().unwrap() + 1).to_string();
    for p in &mut t.paragraphs {
        p.page = p.page.as_deref().map(next);
        p.breaks.iter_mut().for_each(|b| b.page = next(&b.page));
    }
    t
}

#[test]
fn reparsing_the_same_content_changes_nothing() {
    let (dir, state, en, zh, _) = library_with_books("concept-reparse-same");
    let before = everything(&state, &en, &zh);
    let ids = state.with_db(|c| Ok((store::text_id(c, &en)?, store::text_id(c, &zh)?))).unwrap();
    let (en_att, zh_att) = (before.texts[0].attachment_id.unwrap(), before.texts[1].attachment_id.unwrap());
    state
        .with_db(|c| {
            assert_eq!(store::text_of_attachment(c, en_att)?, Some(en.clone()));
            assert_eq!((store::text_of_attachment(c, 999_999)?, reparse::numbering_of(c, en_att)?), (None, Some(Numbering::Glasgow)));
            // 同一个附件不再存第二份
            assert!(reparse::refuse_second(c, en_att).unwrap_err().contains("重新解析"));
            assert!(reparse::refuse_second(c, 999_999).is_ok());
            Ok(())
        })
        .unwrap();
    // 原著、译本：和对话框走同一条路，从附件文件重新解析
    for (uid, att) in [(&en, en_att), (&zh, zh_att)] {
        let (text, _) = state.with_db(|c| commands::parse_epub(&std::fs::read(commands::attachment_file(c, &state.paths.studio(), att)?.path).unwrap())).unwrap();
        let done = reparse_with(&state, uid, &text).unwrap();
        assert_eq!((done.uid.as_str(), done.paragraphs), (uid.as_str(), text.paragraphs.len()));
        assert!(dir.join("data/backups").join(&done.backup).is_file() && done.backup.contains("before-import"));
    }
    // uid、id、关联、文本、对齐都和原来一样；只有改的时间变了
    let after = everything(&state, &en, &zh);
    assert_eq!(state.with_db(|c| Ok((store::text_id(c, &en)?, store::text_id(c, &zh)?))).unwrap(), ids);
    assert_eq!(after.texts.len(), 2);
    for (a, b) in after.texts.iter().zip(&before.texts) {
        assert!(a.updated_at >= b.updated_at);
        assert!(store::TextRow { updated_at: b.updated_at.clone(), ..a.clone() } == *b);
    }
    assert!(after.bodies == before.bodies && after.alignment == before.alignment);
    let partners = state.with_db(|c| Ok((store::partner(c, &en)?, store::partner(c, &zh)?))).unwrap();
    assert_eq!(partners, (Some((zh.clone(), true)), Some((en.clone(), false))));
}

#[test]
fn shifted_paragraph_numbers_are_realigned() {
    let (_dir, state, en, zh, _) = library_with_books("concept-reparse-shift");
    let before = everything(&state, &en, &zh);
    let new = shifted(&before.bodies[0]);
    let old_unit = before.bodies[0].paragraph("I.iii.1").unwrap().unit;
    let seq = before.bodies[0].paragraphs.iter().find(|p| p.unit == old_unit).unwrap().seq as i64;
    let (material, reference) = state.with_db(|c| {
        let uid = materials::by_source(c, "concept_text", &en)?.unwrap();
        let material = materials::material_id(c, &uid)?;
        Ok((material, passages::at(c, material, seq)?.unwrap().id))
    }).unwrap();
    reparse_with(&state, &en, &new).unwrap();
    let after = everything(&state, &en, &zh);
    // 原著换成新的；译本没动；对齐按新的原著重算
    assert!(after.bodies[0] == new && after.bodies[1] == before.bodies[1]);
    assert!(after.alignment.as_ref() == Some(&align::align(&new, &before.bodies[1])) && after.alignment != before.alignment);
    assert!(after.bodies[0].paragraph("I.i.1").is_some_and(|p| p.text == INSERTED));
    state.with_db(|c| {
        // 原文块号码沿用 seq，重解析后查到该位置现在所在的章。
        let updated = passages::at(c, material, seq)?.unwrap();
        let at = passage_where(c, Handle::P(reference))?.unwrap().book.unwrap();
        let current = &new.paragraphs[seq as usize];
        assert_ne!(current.unit, old_unit);
        assert_eq!(updated.id, reference);
        assert_eq!(updated.key, current.key);
        assert_eq!((at.position.text, at.position.unit, at.position.seq), (en.clone(), current.unit, current.seq));
        let shifted = new.paragraph("I.iii.1").unwrap();
        let p = passages::at(c, material, shifted.seq as i64)?.unwrap();
        let at = passage_where(c, Handle::P(p.id))?.unwrap().book.unwrap();
        assert_eq!((at.position.unit, at.position.seq), (shifted.unit, shifted.seq));
        Ok(())
    }).unwrap();
}

#[test]
fn a_reparsed_translation_is_realigned() {
    let (_dir, state, en, zh, _) = library_with_books("concept-reparse-translation");
    let before = everything(&state, &en, &zh);
    // 译本的新解析：I.i.3 的旁注这次排在 I.i.4 后面
    let mut new = before.bodies[1].clone();
    let note = new.paragraphs.remove(new.paragraph("I.i.3 旁注").unwrap().seq);
    let after = new.paragraph("I.i.4").unwrap().seq;
    new.paragraphs.insert(after + 1, Paragraph { attached: Some(after), ..note });
    fixture::reflow(&mut new);
    assert!(new.paragraph("I.i.4 旁注").is_some() && new.paragraph("I.i.3 旁注").is_none());
    reparse_with(&state, &zh, &new).unwrap();
    let after = everything(&state, &en, &zh);
    // uid 和关联都在；原著没动；对齐按新的译本重算（段落的顺序号变了）
    assert!(after.texts.iter().map(|t| (&t.uid, &t.original_uid)).eq(before.texts.iter().map(|t| (&t.uid, &t.original_uid))));
    assert!(after.bodies[0] == before.bodies[0] && after.bodies[1] == new);
    assert!(after.alignment.as_ref() == Some(&align::align(&before.bodies[0], &new)) && after.alignment != before.alignment);
}

#[test]
fn a_failed_reparse_rolls_everything_back() {
    let (_dir, state, en, zh, _) = library_with_books("concept-reparse-rollback");
    let before = everything(&state, &en, &zh);
    // 新文本里两段的引用名重了：换段落换到一半出错
    let mut broken = shifted(&before.bodies[0]);
    broken.paragraphs[20].key = broken.paragraphs[19].key.clone();
    assert!(reparse_with(&state, &en, &broken).is_err());
    assert!(everything(&state, &en, &zh) == before);
    // 文本换完了，存对齐的时候出错
    state.with_db(|c| c.execute_batch("CREATE TEMP TRIGGER reparse_fails BEFORE INSERT ON main.concept_aligned_pairs BEGIN SELECT RAISE(ABORT, 'boom'); END;").map_err(|e| e.to_string())).unwrap();
    for (uid, text) in [(&en, shifted(&before.bodies[0])), (&zh, before.bodies[1].clone())] {
        let e = reparse_with(&state, uid, &text).unwrap_err();
        assert!(e.contains("boom"), "{e}");
        assert!(everything(&state, &en, &zh) == before);
    }
    // 没有这份文本：什么都不做
    assert!(state.with_db(|c| reparse::apply(c, &state.paths.backups, "NO-SUCH-TEXT", &before.bodies[0], &Default::default(), "x")).is_err());
    // 故障去掉以后照常能做
    state.with_db(|c| c.execute_batch("DROP TRIGGER reparse_fails").map_err(|e| e.to_string())).unwrap();
    reparse_with(&state, &en, &shifted(&before.bodies[0])).unwrap();
    assert!(everything(&state, &en, &zh) != before);
}
