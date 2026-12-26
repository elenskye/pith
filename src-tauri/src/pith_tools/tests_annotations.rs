//! 看标注：按文献、按页排，筛，分段，条目笔记，回收站。
use rusqlite::Connection;
use serde_json::{Value, json};

use super::tests::{context, fixture};
use super::{Ctx, call};
use crate::common::err;
use crate::local::Mode;

const NOW: &str = "2026-12-26T00:00:00Z";

fn item(c: &Connection, title: &str) -> Result<i64, String> {
    let id = crate::edit::item_create(c, "book", None)?;
    crate::edit::item_update(c, id, &serde_json::from_value(json!({ "fields": { "title": title, "date": "2020" }, "creators": [{ "role": "author", "literal": "林青" }] })).unwrap())?;
    Ok(id)
}

fn pdf(c: &Connection, id: i64, item: Option<i64>, name: &str) -> Result<(), String> {
    let sha = format!("sha-{id}");
    c.execute("INSERT INTO files (sha256, size, ext, created_at) VALUES (?1, 1, 'pdf', ?2)", [&sha, NOW]).map_err(err)?;
    c.execute(
        "INSERT INTO attachments (id, uid, item_id, kind, sha256, status, title, content_type, created_at, updated_at) VALUES (?1, ?2, ?3, 'stored', ?4, 'ok', ?5, 'application/pdf', ?6, ?6)",
        rusqlite::params![id, format!("att-{id}"), item, sha, name, NOW],
    ).map_err(err)?;
    Ok(())
}

/// 一条标注：附件、种类、第几页（物理）、页标签、原话、评论、颜色
#[allow(clippy::too_many_arguments)]
fn mark(c: &Connection, att: i64, kind: &str, page: i64, label: &str, text: Option<&str>, comment: Option<&str>, color: &str, position: Value) -> Result<i64, String> {
    c.execute(
        "INSERT INTO annotations (uid, attachment_id, kind, page_index, page_label, position, sort_key, text, comment, color, created_at, updated_at) VALUES (lower(hex(randomblob(8))), ?1, ?2, ?3, ?4, ?5, printf('%05d|000000|00000', ?3), ?6, ?7, ?8, ?9, ?9)",
        rusqlite::params![att, kind, page - 1, label, position.to_string(), text, comment, color, NOW],
    ).map_err(err)?;
    Ok(c.last_insert_rowid())
}

fn tag(c: &Connection, annotation: i64, name: &str) -> Result<(), String> {
    c.execute("INSERT OR IGNORE INTO tags (name) VALUES (?1)", [name]).map_err(err)?;
    c.execute("INSERT INTO annotation_tags (annotation_id, tag_id) SELECT ?1, id FROM tags WHERE name = ?2", rusqlite::params![annotation, name]).map_err(err)?;
    Ok(())
}

fn read(ctx: &Ctx<'_>, args: Value) -> super::Out {
    call("pith_annotations", &args, ctx).unwrap_or_else(|e| panic!("{args}：{e:?}"))
}

#[test]
fn marks_come_by_document_and_page_with_their_own_words() {
    let (_dir, state) = fixture("pith-annotations", Mode::Off);
    let id = state.with_db(|c| {
        let id = item(c, "抽样手册")?;
        pdf(c, 11, Some(id), "手册.pdf")?;
        mark(c, 11, "underline", 9, "iii", Some("第二句，见 [P12]。"), None, "#5fb236", json!({}))?;
        let first = mark(c, 11, "highlight", 2, "2", Some("第一句\n换了行"), Some("这里有疑问"), "#FFD400", json!({ "nextPageRects": [[1, 1, 2, 2]] }))?;
        tag(c, first, "方法")?;
        mark(c, 11, "note", 12, "12", None, Some("回头再看"), "#2ea8e5", json!({}))?;
        mark(c, 11, "image", 13, "13", None, Some("这张图"), "#123456", json!({}))?;
        let gone = mark(c, 11, "highlight", 1, "1", Some("删掉的"), None, "#ffd400", json!({}))?;
        c.execute("UPDATE annotations SET deleted_at = ?1 WHERE id = ?2", rusqlite::params![NOW, gone]).map_err(err)?;
        Ok(id)
    }).unwrap();
    let ctx = context(&state);
    let out = read(&ctx, json!({ "ids": [id] }));
    assert_eq!(out.data, json!({ "total": 4, "missing": [] }));
    let t = &out.text;
    assert!(t.contains(&format!("# [条目 {id}] 抽样手册 · 林青 · 2020")), "{t}");
    assert!(t.contains("## PDF-11 手册.pdf") && t.contains("pith_citation"), "{t}");
    assert!(t.contains("### 第 2–3 页\n- 高亮（黄） #方法：第一句\n  换了行\n  评论：这里有疑问"), "{t}");
    assert!(t.contains("### 第 9 页（页标签 iii）\n- 下划线（绿）：第二句，见 ［P12］。"), "原文里像编号的换成全角：{t}");
    assert!(t.contains("- 便签（蓝）：回头再看"), "{t}");
    assert!(t.contains("- 区域（#123456）：没有文字") && t.contains("评论：这张图"), "{t}");
    if crate::engines::has("pdf_render") {
        assert!(t.contains("用 pdf_render 看 PDF-11 第 13 页"), "{t}");
    }
    assert!(!t.contains("删掉的"));
    assert!(t.find("第一句").unwrap() < t.find("第二句").unwrap(), "按页排");
    // 筛
    for (args, total, has) in [
        (json!({ "colors": ["黄", "绿"] }), 2, "第二句"),
        (json!({ "tags": ["方法", "没有的"] }), 1, "第一句"),
        (json!({ "kinds": ["image"] }), 1, "区域"),
        (json!({ "q": "句换了" }), 1, "第一句"),
        (json!({ "q": "疑问" }), 1, "第一句"),
        (json!({ "colors": ["绿"], "tags": ["方法"] }), 0, "没有合条件的标注"),
    ] {
        for scope in [json!({ "ids": [id] }), json!({ "pdfs": ["PDF-11"] })] {
            let mut args = args.clone();
            args.as_object_mut().unwrap().extend(scope.as_object().unwrap().clone());
            let out = read(&ctx, args.clone());
            assert_eq!(out.data["total"], total, "{args}");
            assert!(out.text.contains(has), "{args}：{}", out.text);
        }
    }
}

#[test]
fn trash_and_wrong_numbers_are_reported_not_guessed() {
    let (_dir, state) = fixture("pith-annotations-trash", Mode::Off);
    let (kept, trashed) = state.with_db(|c| {
        let (kept, trashed) = (item(c, "留着的")?, item(c, "扔了的")?);
        pdf(c, 21, Some(kept), "甲.pdf")?;
        pdf(c, 22, Some(trashed), "乙.pdf")?;
        pdf(c, 23, Some(kept), "丙.pdf")?;
        pdf(c, 24, None, "散的.pdf")?;
        for att in [21, 22, 23, 24] {
            mark(c, att, "highlight", 1, "1", Some(&format!("第 {att} 份里的话")), None, "#ffd400", json!({}))?;
        }
        c.execute("UPDATE items SET deleted_at = ?1 WHERE id = ?2", rusqlite::params![NOW, trashed]).map_err(err)?;
        c.execute("UPDATE attachments SET deleted_at = ?1 WHERE id = 23", [NOW]).map_err(err)?;
        Ok((kept, trashed))
    }).unwrap();
    let ctx = context(&state);
    let out = read(&ctx, json!({ "ids": [kept, trashed, kept], "pdfs": ["PDF-21", "PDF-22", "PDF-23", "PDF-24", "PDF-24", "PDF-99"] }));
    assert_eq!(out.data, json!({ "total": 2, "missing": [format!("条目 {trashed}"), "PDF-22", "PDF-23", "PDF-99"] }), "{}", out.text);
    assert_eq!(out.text.matches("份里的话").count(), 2, "同一份不给两遍：{}", out.text);
    assert!(out.text.contains("第 24 份里的话"));
    for args in [json!({ "ids": [trashed] }), json!({ "pdfs": ["PDF-23"] })] {
        assert_eq!(call("pith_annotations", &args, &ctx).unwrap_err().kind, "not_found", "{args}");
    }
    for args in [json!({}), json!({ "ids": [] }), json!({ "pdfs": ["21"] }), json!({ "ids": [kept], "colors": ["金"] }), json!({ "ids": [kept], "offset": "99" }), json!({ "ids": vec![kept; 21] })] {
        assert_eq!(call("pith_annotations", &args, &ctx).unwrap_err().kind, "invalid_args", "{args}");
    }
}

#[test]
fn notes_are_counted_until_asked_and_come_as_plain_text() {
    let (_dir, state) = fixture("pith-annotations-notes", Mode::Off);
    let id = state.with_db(|c| {
        let id = item(c, "有笔记的")?;
        for (title, html, deleted) in [("读后", "<h1>读后</h1><p>一 &amp; 二</p><script>alert(1)</script>", None), ("", "<p>第二条</p>", None), ("旧的", "<p>扔了</p>", Some(NOW))] {
            c.execute(
                "INSERT INTO notes (uid, item_id, title, html, created_at, updated_at, deleted_at) VALUES (lower(hex(randomblob(8))), ?1, ?2, ?3, ?4, ?4, ?5)",
                rusqlite::params![id, title, html, NOW, deleted],
            ).map_err(err)?;
        }
        Ok(id)
    }).unwrap();
    let ctx = context(&state);
    let out = read(&ctx, json!({ "ids": [id] }));
    assert_eq!(out.data["total"], 0);
    assert!(out.text.contains("没有标注。") && out.text.contains("有 2 条，加 notes=true"), "{}", out.text);
    let out = read(&ctx, json!({ "ids": [id], "notes": true }));
    assert_eq!(out.data["total"], 2);
    assert!(out.text.contains("## 条目笔记：读后\n读后\n一 & 二") && out.text.contains("第二条"), "{}", out.text);
    assert!(!out.text.contains('<') && !out.text.contains("alert") && !out.text.contains("扔了"), "{}", out.text);
}

#[test]
fn long_results_come_in_parts_that_add_up() {
    let (_dir, state) = fixture("pith-annotations-long", Mode::Off);
    let id = state.with_db(|c| {
        let id = item(c, "很长的")?;
        pdf(c, 31, Some(id), "长.pdf")?;
        for page in 1..=60 {
            mark(c, 31, "highlight", page, &page.to_string(), Some(&format!("〔{page}〕{}", "字".repeat(500))), None, "#ffd400", json!({}))?;
        }
        // 一条就比一次的量还长
        mark(c, 31, "highlight", 61, "61", Some(&format!("〔61〕{}〔尾〕", "长".repeat(19_000))), None, "#ffd400", json!({}))?;
        Ok(id)
    }).unwrap();
    let ctx = context(&state);
    super::annotations::FORMATTED.set(0);
    let (mut offset, mut all, mut parts) = (String::new(), String::new(), 0);
    loop {
        let out = read(&ctx, json!({ "ids": [id], "offset": offset }));
        assert_eq!(out.data["total"], 61);
        assert!(out.text.chars().count() < 12_200, "{}", out.text.chars().count());
        assert!(out.text.contains("# [条目 ") && out.text.contains("## PDF-31"), "每一段都看得出是哪份");
        all.push_str(&out.text);
        parts += 1;
        assert!(out.data["restarted"].is_null() && !out.text.contains("从头给"), "没改过就不提");
        let Some(next) = out.data["next_offset"].as_str() else { break };
        assert!(out.text.contains(&format!("offset={next}")) && next != offset);
        offset = next.into();
    }
    let formatted = super::annotations::FORMATTED.get();
    assert!(formatted <= 61 + 2 * parts, "整条读完就不再排：{formatted}");
    assert!(parts >= 4, "{parts}");
    for page in 1..=61 {
        assert_eq!(all.matches(&format!("〔{page}〕")).count(), 1, "第 {page} 条不多不少");
    }
    assert_eq!((all.matches('长').count() - parts * 2, all.matches("〔尾〕").count()), (19_000, 1), "切开的拼得回去");
}

/// 两次读之间站主改了标注：前面读过的动了就从头给、说一声，后面的动了照旧接着读
#[test]
fn a_change_between_two_parts_is_noticed() {
    let (_dir, state) = fixture("pith-annotations-changed", Mode::Off);
    let id = state.with_db(|c| {
        let id = item(c, "边读边改")?;
        pdf(c, 41, Some(id), "长.pdf")?;
        for page in 1..=40 {
            mark(c, 41, "highlight", page, &page.to_string(), Some(&format!("〔{page}〕{}", "字".repeat(500))), None, "#ffd400", json!({}))?;
        }
        Ok(id)
    }).unwrap();
    let ctx = context(&state);
    let run = |sql: &str| state.with_db(|c| c.execute_batch(sql).map_err(err)).unwrap();
    let first = read(&ctx, json!({ "ids": [id] }));
    let next = first.data["next_offset"].clone();
    assert!(first.text.contains("〔5〕") && !first.text.contains("〔39〕"));

    run("UPDATE annotations SET comment = '后来写的' WHERE text LIKE '〔40〕%'");
    let second = read(&ctx, json!({ "ids": [id], "offset": next }));
    assert!(second.data["restarted"].is_null() && !second.text.contains("〔1〕"), "后面的动了不影响接着读");

    for change in ["DELETE FROM annotations WHERE text LIKE '〔2〕%'", "UPDATE annotations SET comment = '改了' WHERE text LIKE '〔3〕%'"] {
        let next = read(&ctx, json!({ "ids": [id] })).data["next_offset"].clone();
        run(change);
        let again = read(&ctx, json!({ "ids": [id], "offset": next }));
        assert_eq!(again.data["restarted"], true, "{change}");
        assert!(again.text.contains("从头给") && again.text.contains("〔1〕") && !again.text.contains("〔2〕"), "{change}");
    }
    run("UPDATE items SET deleted_at = '2026-12-01'");
    let empty = read(&ctx, json!({ "ids": [id], "offset": next }));
    assert_eq!(empty.data["restarted"], true);
    assert_eq!(empty.data["total"], 0);
    assert!(empty.text.contains("找不到") && empty.text.contains("从头给"));
}

/// 颜色、种类的名字和阅读器是同一套
#[test]
fn names_match_the_reader() {
    let ts = include_str!("../../../src/reader/colors.ts");
    for (hex, name) in super::annotations::COLORS {
        assert!(ts.contains(&format!("{{ value: \"{hex}\", label: \"{name}\" }}")), "{hex} {name}");
    }
    assert_eq!(ts.matches("value: \"#").count(), super::annotations::COLORS.len());
    let kinds = super::annotations::KINDS.map(|(kind, name)| format!("{kind}: \"{name}\"")).join(", ");
    assert!(ts.contains(&format!("{{ {kinds} }}")), "{kinds}");
    let spec = &super::spec("pith_annotations").unwrap().params["properties"];
    let listed = |key: &str| super::annotations::strings(&spec[key]["items"]["enum"]).join(" ");
    assert_eq!(listed("colors"), super::annotations::COLORS.map(|(_, n)| n).join(" "));
    assert_eq!(listed("kinds"), super::annotations::KINDS.map(|(k, _)| k).join(" "));
}

#[test]
fn annotations_skip_note_bodies_and_stop() {
    let (_dir, state) = fixture("annotations-count", Mode::Off);
    let id = state.with_db(|c| {
        let id = item(c, "题名")?;
        c.execute("INSERT INTO notes(uid,item_id,html,created_at,updated_at) VALUES ('n',?1,CAST(x'ff' AS TEXT),?2,?2)", rusqlite::params![id,NOW]).map_err(err)?;
        Ok(id)
    }).unwrap();
    let mut ctx = context(&state);
    let args = json!({"ids":[id]});
    assert!(read(&ctx, args.clone()).text.contains("有 1 条"));
    let call = super::inflight::Inflight::default().enter("", None, &json!(1));
    call.stop().store(true, std::sync::atomic::Ordering::Relaxed);
    ctx.stop = Some(&call);
    assert!(matches!(super::annotations::list(&args, &ctx), Err(super::Failure::Cancelled)));
}
