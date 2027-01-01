//! 搜得到、读得回来：`pith_search`、`pith_read`、`pith_library_search`、`pith_read_source`、`pith_web_find`（合成样例）

use std::fs;

use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use super::tests::{context, fixture};
use super::*;
use crate::kb::{passages, store};
use crate::local::{Mode, Svc};
use crate::studio_index;

const NOW: &str = "2026-12-01T00:00:00.000Z";
const RAIN: &str = "n-20261201-0011";
const FERRY: &str = "n-20261201-0012";

/// 一座小岛的几篇笔记、一份两章的报告、一份演示说明、一个技能，和一本带目录的书
fn island(name: &str, mode: Mode) -> (crate::db::tests::TempDir, AppState) {
    let (dir, state) = fixture(name, mode);
    let studio = state.studio();
    let note = |id: &str, claim: &str, answers: &str, body: &str| format!("---\nid: {id}\nclaim: {claim}\nanswers:\n  - {answers}\nconfidence: 高\n---\n## 结论\n{body}\n");
    for (path, text) in [
        ("Notes/雨季水库蓄水.md", note(RAIN, "雨季前要把水库放到四成", "雨季之前水库该留多少水", "汛期来水快，留出库容。")),
        ("Notes/渡轮改点.md", note(FERRY, "渡轮冬天只开早晚两班", "渡轮冬天几点开", "风大的日子停航。")),
        ("Reports/Island Water/01 来水.md", "# 来水\n\n## 降雨记录\n\n全年雨量分布。\n\n## 收入的确认\n\n水费按季确认。\n".into()),
        ("Reports/Island Water/02 用水.md", "# 用水\n\n居民和农田各占一半。\n".into()),
        ("Decks/Island Talk/大纲.md", "# 小岛供水\n\n一页一件事。\n".into()),
        ("Skills/pith-island/SKILL.md", "---\nname: pith-island\ndescription: 小岛资料怎么整理\n---\n先看水文。\n".into()),
        ("Projects/island/log.txt", "过程记录".into()),
    ] {
        let file = studio.root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    state.with_db(|c| {
        studio_index::sync(c, &studio, &studio_index::TREES.map(str::to_string), false, true)?;
        studio_index::fill(c, &studio, &state.local(), None, false)?;
        let book = store::material_add(c, &store::Material { kind: "full".into(), title: "小岛会计手册".into(), ..Default::default() }, NOW)?.id;
        let block = |role: &str, unit: &str, text: &str| passages::Block { role: role.into(), unit_key: unit.into(), unit_label: format!("第 {unit} 章"), text: text.into(), ..Default::default() };
        passages::write(c, book, &[
            block("heading", "3", "3.1 总则"),
            block("body", "3", "本章讲记账的办法。"),
            block("heading", "3", "3.2　收入的确认"),
            block("body", "3", "水费在抄表那天入账。"),
            block("body", "3", "补缴的另记一笔。"),
        ])
    }).unwrap();
    (dir, state)
}

fn hits(ctx: &Ctx<'_>, args: Value) -> Vec<Value> {
    call("pith_search", &args, ctx).unwrap().data["hits"].as_array().unwrap().clone()
}

#[test]
fn a_question_in_other_words_still_finds_the_note() {
    let (_dir, state) = island("search-loose", Mode::Off);
    let ctx = context(&state);
    let notes = |q: &str| hits(&ctx, json!({ "q": q, "kinds": ["note"] }));
    // 原来的问法、换了说法的、只留几个词的
    for q in ["雨季之前水库该留多少水", "水库在雨季前应该留出多少库容", "雨季 水库 留多少", "雨季，水库？"] {
        let found = notes(q);
        assert_eq!(found.first().map(|h| h["target"].as_str().unwrap()), Some(RAIN), "{q}：{found:?}");
    }
    // 只撞上一个常见词的不算找到
    for q in ["冬天怎么腌萝卜和白菜才脆", "量子纠缠"] {
        assert!(notes(q).is_empty(), "{q}：{:?}", notes(q));
    }
    // ⌘K 照旧只按整句
    let studio = state.studio();
    let quick = |q: &str| state.with_db(|c| studio_index::query(c, &studio, q, 18)).unwrap().len();
    assert_eq!((quick("水库在雨季前应该留出多少库容"), quick("雨季前")), (0, 1));
}

#[test]
fn notes_are_also_found_by_meaning_when_the_service_runs() {
    let (_dir, state) = island("search-near", Mode::Mock);
    let ctx = context(&state);
    let studio = state.studio();
    let local = state.local();
    let model = local.running_model(Svc::Embedding).unwrap();
    let vector = |q: &str| crate::local::embed::embed(&local, &model, &[q.to_string()], None).unwrap().remove(0);
    let tag = model.vec_tag();
    // 词对不上，只有向量认得
    let near = |v: &[f32], kinds: &[&str]| state.with_db(|c| studio_index::query_ranked(c, &studio, "zzzz", 5, kinds, Some((&tag, v)))).unwrap();
    let v = vector("渡轮冬天几点开");
    let found = near(&v, &["note"]);
    assert_eq!(found[0].note.as_deref(), Some(FERRY));
    assert_eq!((found[0].title.as_str(), found[0].snippet.as_str()), ("渡轮冬天只开早晚两班", "渡轮冬天几点开"));
    // 没选笔记就不用；换了向量模型的不混着比；不相干的方向不给
    assert!(near(&v, &["report"]).is_empty());
    assert!(state.with_db(|c| studio_index::query_ranked(c, &studio, "zzzz", 5, &["note"], Some(("另一个模型", &v)))).unwrap().is_empty());
    assert!(near(&v.iter().map(|x| -x).collect::<Vec<_>>(), &["note"]).is_empty());
    let out = call("pith_search", &json!({ "q": "渡轮冬天几点开", "kinds": ["note"] }), &ctx).unwrap();
    assert_eq!((&out.data["mode"], &out.data["hits"][0]["target"]), (&json!("semantic"), &json!(FERRY)));
}

#[test]
fn numbered_headings_are_found_whole() {
    let (_dir, state) = island("search-heading", Mode::Off);
    let ctx = context(&state);
    for q in ["3.2 收入的确认", "3.2　收入的确认", "３.２ 收入的确认", "第二节 收入的确认"] {
        let source = hits(&ctx, json!({ "q": q, "kinds": ["source"] }));
        assert!(source[0]["snippet"].as_str().unwrap().contains("抄表那天入账"), "{q}：{source:?}");
        let report = hits(&ctx, json!({ "q": q, "kinds": ["report"] }));
        assert_eq!(report[0]["path"], "Reports/Island Water/01 来水.md", "{q}");
    }
    // 只是数字开头的问题不当标题认
    let source = hits(&ctx, json!({ "q": "2026 年收入的确认", "kinds": ["source"] }));
    assert!(source.iter().all(|h| !h["snippet"].as_str().unwrap().contains("抄表那天")), "{source:?}");
    for (q, rest) in [("3.2 收入的确认", Some("收入的确认")), ("第三章 记账", Some("记账")), ("1. Scope", Some("Scope")), ("Section 4.1: Data use", Some("Data use")), ("（二）用水", Some("用水"))] {
        assert_eq!(crate::search::without_number(q), rest, "{q}");
    }
    for q in ["2026 年预算", "收入的确认", "3.2", "996 公开抗议", "3D 打印", "一个问题"] {
        assert_eq!(crate::search::without_number(q), None, "{q}");
    }
}

#[test]
fn every_target_handed_out_reads_back() {
    let (_dir, state) = island("read-back", Mode::Off);
    let ctx = context(&state);
    let studio = state.studio();
    let root = studio.root.to_string_lossy().into_owned();
    let read = |target: &str| call("pith_read", &json!({ "target": target }), &ctx).unwrap_or_else(|e| panic!("{target}：{} {}", e.message, e.hint));
    let rain = "Notes/雨季水库蓄水.md";
    for target in [
        RAIN.into(), format!("[[{RAIN}]]"), format!("[[{RAIN}|雨季前要把水库放到四成]]"), format!("`{RAIN}`"), format!("{RAIN}#结论"),
        "Notes/雨季水库蓄水".into(), "雨季水库蓄水".into(), "[[雨季水库蓄水]]".into(), "雨季前要把水库放到四成".into(),
        rain.nfd().collect(), format!("Studio/{rain}"), format!("./{rain}"), format!("{root}/{rain}"),
    ] {
        assert_eq!(read(&target).data["path"].as_str().unwrap().nfc().collect::<String>(), rain, "{target}");
    }
    // 报告、演示的文件夹：给第一份，说还有哪些
    let report = read("Reports/Island Water");
    assert_eq!((&report.data["path"], &report.data["files"]), (&json!("Reports/Island Water/01 来水.md"), &json!(["Reports/Island Water/02 用水.md"])));
    assert!(report.text.contains("`Reports/Island Water/02 用水.md`"));
    assert_eq!(read("Reports/Island Water/02 用水").data["path"], "Reports/Island Water/02 用水.md");
    assert!(read("Reports/Island Water/02 用水.md").data.get("files").is_none());
    assert_eq!(read("Decks/Island Talk/").data["path"], "Decks/Island Talk/大纲.md");
    for skill in ["pith-island", "Skills/pith-island", "Skills/pith-island/SKILL.md"] {
        assert_eq!(read(skill).data["path"], "Skills/pith-island/SKILL.md");
    }
    // 带小标题：从那里读起；没有这个小标题从头读；给了 offset 照 offset
    let at = read("Reports/Island Water/01 来水.md#收入的确认");
    assert!(at.data["content"].as_str().unwrap().starts_with("## 收入的确认"));
    assert_eq!(read("Reports/Island Water/01 来水.md#没有的标题").data["offset"], 0);
    assert_eq!(call("pith_read", &json!({ "target": "Reports/Island Water/01 来水.md#收入的确认", "offset": 2 }), &ctx).unwrap().data["offset"], 2);
}

#[test]
fn passages_and_sources_read_back_through_pith_read() {
    let (_dir, state) = island("read-source", Mode::Off);
    let ctx = context(&state);
    let (first, uid): (i64, String) = state.with_db(|c| c.query_row("SELECT p.id, m.uid FROM passages p JOIN kb_materials m ON m.id = p.material_id WHERE p.role = 'body' AND m.title = '小岛会计手册' ORDER BY p.id LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(crate::common::err)).unwrap();
    for target in [format!("P{first}"), format!("[P{first}]"), format!("source:{uid}")] {
        let out = call("pith_read", &json!({ "target": target }), &ctx).unwrap();
        assert!(out.data["content"].as_str().unwrap().contains("本章讲记账的办法"), "{target}");
    }
    // 还没有原文的条目给题录；编号不在的照旧找不到
    let item: String = state.with_db(|c| {
        let id = crate::edit::item_create(c, "book", None)?;
        c.query_row("SELECT uid FROM items WHERE id = ?1", [id], |r| r.get(0)).map_err(crate::common::err)
    }).unwrap();
    assert!(call("pith_read", &json!({ "target": format!("item:{item}") }), &ctx).unwrap().text.contains("条目"));
    let w = state.with_db(|c| {
        let page = crate::web::store::save(c, &crate::web::store::NewPage {
            url: "https://example.org/", final_url: "https://example.org/", kind: "html", fetched_at: NOW,
            blocks: vec![crate::web::store::NewBlock { role: "body".into(), text: "潮汐记录".into(), ..Default::default() }], ..Default::default()
        }, None)?;
        Ok(crate::web::store::blocks(c, page)?[0].id)
    }).unwrap();
    for target in [format!("P{first}"), format!("W{w}"), format!("source:{uid}"), format!("item:{item}")] {
        let read = |offset, limit| call("pith_read", &json!({"target":target,"offset":offset,"limit":limit}), &ctx).unwrap().data;
        let full = read(0, 40000);
        let next = read(1, 1);
        assert_eq!(next["content"], full["content"].as_str().unwrap().chars().nth(1).unwrap().to_string());
        assert_eq!(next["next_offset"], 2);
        assert!(read(full["total"].as_u64().unwrap() - 1, 1).get("next_offset").is_none());
    }
    for target in ["P999999", "W999999", "source:nobody", "item:nobody"] {
        assert_eq!(call("pith_read", &json!({ "target": target }), &ctx).unwrap_err().kind, "not_found", "{target}");
    }
    // around 填 0：只这一段
    let alone = call("pith_read_source", &json!({ "passage": format!("P{first}"), "around": 0 }), &ctx).unwrap();
    assert!(alone.text.contains(&format!("[P{first}]")) && alone.text.contains("本章讲记账的办法") && !alone.text.contains("抄表"));
    assert!(call("pith_read_source", &json!({ "passage": format!("P{first}"), "around": 2 }), &ctx).unwrap().text.contains("抄表"));
    assert_eq!(call("pith_read_source", &json!({ "passage": format!("P{first}"), "around": -1 }), &ctx).unwrap_err().kind, "invalid_args");
}

#[test]
fn a_miss_names_the_closest_files() {
    let (_dir, state) = island("read-miss", Mode::Off);
    let ctx = context(&state);
    let miss = |target: &str| {
        let e = call("pith_read", &json!({ "target": target }), &ctx).unwrap_err();
        assert_eq!(e.kind, "not_found", "{target}");
        e.hint
    };
    let hint = miss("Notes/雨季水库要留多少.md");
    assert!(hint.contains(&format!("`{RAIN}` · 雨季前要把水库放到四成")) && hint.contains("请先搜索"), "{hint}");
    assert!(miss("Reports/Island Watr/来水记录.md").contains("`Reports/Island Water/01 来水.md`"));
    // 没有像的、编号写错的：只说找不到
    assert!(miss("雨季水库留水").contains(RAIN) && miss("Reports/Island Watre").contains("`Reports/Island Water`"));
    for target in ["Notes/完全无关.md", "n-20261201-9999", "Projects/zzqx"] {
        assert!(!miss(target).contains("最像的"), "{target}");
    }
}

#[test]
fn the_library_answers_to_any_spelling_of_an_identifier() {
    let (_dir, state) = fixture("library-ids", Mode::Off);
    let ctx = context(&state);
    let add = |kind: &str, fields: Value| crate::undoable(&state, "新建条目", |c| {
        let id = crate::edit::item_create(c, kind, None)?;
        Ok((id, crate::edit::item_update(c, id, &serde_json::from_value(json!({ "fields": fields })).unwrap())?))
    }).unwrap();
    let book = add("book", json!({ "title": "潮汐表", "ISBN": "978-0-306-40615-7" }));
    let old = add("book", json!({ "title": "旧潮汐表", "ISBN": "0-8044-2957-X" }));
    let paper = add("journalArticle", json!({ "title": "潮位模型", "DOI": "10.5555/Tide.42", "extra": "PMID: 12345678" }));
    let draft = add("preprint", json!({ "title": "潮位预印本", "archiveID": "arXiv:2101.00001" }));
    let find = |q: &str| call("pith_library_search", &json!({ "q": q }), &ctx).unwrap().data["items"].as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect::<Vec<_>>();
    for (q, id) in [
        ("9780306406157", book), ("0306406152", book), ("0-306-40615-2", book), ("978 0 306 40615 7", book), ("ISBN 0306406152", book),
        ("080442957X", old), ("9780804429573", old), ("978-0-8044-2957-3", old),
        ("10.5555/tide.42", paper), ("https://doi.org/10.5555/TIDE.42", paper), ("doi:10.5555/Tide.42", paper), ("PMID 12345678", paper), ("https://pubmed.ncbi.nlm.nih.gov/12345678/", paper),
        ("2101.00001", draft), ("arXiv:2101.00001v3", draft), ("https://arxiv.org/abs/2101.00001v2", draft),
        (&format!("item {paper}"), paper), (&format!("条目 {paper}"), paper), (&format!("[条目 {paper}]"), paper),
    ] {
        assert_eq!(find(q).first(), Some(&id), "{q}");
    }
    for q in ["0306406159", "ISBN 0-306-40615-9", "9780306406158", "10.5555/wave.42", "2101.00002", "PMID 7654321", "item 999"] {
        assert!(find(q).is_empty(), "{q}：{:?}", find(q));
    }
    // 平常的词照旧；回收站里的不给
    assert_eq!(find("潮位").len(), 2);
    let copy = add("journalArticle", json!({ "title": "副本", "DOI": "10.5555/tide.42" }));
    let pre = add("preprint", json!({ "title": "另一份", "extra": "arXiv:2101.00001v2", "url": "https://arxiv.org/abs/2101.00001" }));
    assert_eq!(find("https://doi.org/10.5555/TIDE.42"), [paper, copy]);
    assert_eq!(find("arXiv:2101.00001v3"), [draft, pre]);
    assert_eq!(call("pith_library_search", &json!({"q":"arXiv:2101.00001v3","limit":1}), &ctx).unwrap().data["items"].as_array().unwrap().len(), 1);
    state.with_db(|c| c.execute("UPDATE items SET deleted_at = ?1 WHERE id IN (?2,?3)", rusqlite::params![NOW, copy, pre]).map_err(crate::common::err)).unwrap();
    assert_eq!(find("https://doi.org/10.5555/TIDE.42"), [paper]);
    assert_eq!(find("arXiv:2101.00001v3"), [draft]);
    state.with_db(|c| c.execute("UPDATE items SET deleted_at = ?1 WHERE id = ?2", rusqlite::params![NOW, book]).map_err(crate::common::err)).unwrap();
    assert!(find("0306406152").is_empty());
}

#[test]
fn web_errors_outside_a_conversation_do_not_mention_one() {
    let (_dir, state) = fixture("web-hints", Mode::Off);
    let ctx = context(&state);
    for (tool, args) in [("pith_web_fetch", json!({ "url": "file:///etc/hosts" })), ("pith_web_find", json!({ "url": "file:///etc/hosts", "query": "x" }))] {
        let e = call(tool, &args, &ctx).unwrap_err();
        assert_eq!(e.kind, "rejected");
        assert!(!e.hint.contains("对话") && e.hint.starts_with("照上面写的原因"), "{tool}：{}", e.hint);
        // 对话里那句留着
        let inside = tool_error(spec(tool).unwrap(), Failure::Rejected("不行".into()), false);
        assert!(inside.hint.contains("这段对话里出现过的"), "{tool}");
    }
}

#[test]
fn words_are_found_inside_a_fetched_pdf() {
    let (_dir, state) = fixture("web-pdf-find", Mode::Off);
    let url = "https://fixture.example.invalid/tide.pdf";
    let save = |url: &str, kind: &str, texts: &[(i64, &str)]| state.with_db(|c| crate::web::store::save(c, &crate::web::store::NewPage {
        url, final_url: url, title: "潮汐年报", sha256: url, ext: kind, kind, fetched_at: NOW,
        blocks: texts.iter().map(|(page, text)| crate::web::store::NewBlock { role: "body".into(), text: (*text).into(), page: Some(*page), ..Default::default() }).collect(),
        ..Default::default()
    }, None)).unwrap();
    let pdf = save(url, "pdf", &[(1, "前言。"), (7, "本年最高潮位出现在九月，超过警戒线。")]);
    let find = |id, q: &str| state.with_db(|c| crate::web::find_in_pdf(c, id, q, 20, None)).unwrap();
    let out = find(pdf, "最高潮位").unwrap();
    assert_eq!((out.total, out.hits[0]["at"].as_str(), out.hits[0]["matched"].as_str()), (1, Some("第 7 页"), Some("最高潮位")));
    assert!(out.hits[0]["id"].as_str().unwrap().starts_with('W') && out.text.contains("**最高潮位**"));
    let none = find(pdf, "地震").unwrap();
    assert!(none.hits.is_empty() && none.text.contains("没找到"));
    // 网页、没取回过的不归这里
    let html = save("https://fixture.example.invalid/tide.html", "html", &[(1, "最高潮位")]);
    assert!(find(html, "最高潮位").is_none());
    assert!(find(-1, "最高潮位").is_none());
}

#[test]
fn chat_ids_and_duplicate_names_resolve_only_when_unique() {
    let (_dir, state) = island("read-unique", Mode::Off);
    let ctx = context(&state);
    let read = |target: &str| call("pith_read", &json!({"target":target}), &ctx);
    let saved = call("pith_save_chat", &json!({"title":"船班", "summary":"临时停航", "model":"test"}), &ctx).unwrap();
    let id = saved.data["id"].as_str().unwrap();
    assert_eq!(read(id).unwrap().data["path"], saved.data["path"]);
    assert!(!studio_index::chat_id("c-20261201-xx01"));
    let studio = state.studio();
    let first = "Notes/雨季水库蓄水.md";
    let second = "Notes/备份/雨季水库蓄水.md";
    fs::create_dir_all(studio.root.join("Notes/备份")).unwrap();
    fs::write(studio.root.join(second), format!("---\nid: {RAIN}\nclaim: 副本样例\n---\n第二份")).unwrap();
    fs::copy(studio.root.join(saved.data["path"].as_str().unwrap()), studio.root.join("Chats/副本.md")).unwrap();
    state.with_db(|c| studio_index::sync(c, &studio, &["Notes".into(),"Chats".into()], false, false)).unwrap();
    assert!(read(id).unwrap_err().message.contains("Chats/副本.md"));
    for t in [RAIN, "[[雨季水库蓄水]]", "雨季水库蓄水.md"] {
        let e = read(t).unwrap_err();
        assert!(e.message.contains(first) && e.message.contains(second), "{e:?}");
    }
    assert_eq!(read(second).unwrap().data["path"], second);
    assert_eq!(hits(&ctx, json!({"q":"副本样例","kinds":["note"]}))[0]["target"], second);
    assert_eq!(read(FERRY).unwrap().data["path"], "Notes/渡轮改点.md");
}

#[test]
fn reader_checks_the_resolved_path_and_suggestions() {
    let (_dir, state) = island("reader-scope", Mode::Off);
    let studio = state.studio();
    fs::write(studio.root.join("Reports/Island Water/Notes.md"), "# 隐藏报告内容").unwrap();
    state.with_db(|c| studio_index::sync(c, &studio, &["Reports".into()], false, false)).unwrap();
    let ctx = Ctx { reader: true, ..context(&state) };
    for target in ["Notes/#结论.md", "隐藏报告内容", "Reports/Island Water/Notes.md", "P1"] {
        let e = call("pith_read", &json!({"target":target}), &ctx).unwrap_err();
        assert!(!e.hint.contains("Reports/") && !e.hint.contains("隐藏报告内容"));
    }
    assert!(call("pith_read", &json!({"target":RAIN}), &ctx).unwrap().text.contains("库容"));
    assert!(call("pith_read", &json!({"target":"Notes/雨季水库要留多少.md"}), &ctx).unwrap_err().hint.contains(RAIN));
}

#[test]
fn stored_web_passages_are_read_by_w_number_without_the_network() {
    use crate::web::store::{self, NewBlock, NewPage};
    let (_dir, state) = fixture("read-source-web", Mode::Off);
    let ctx = context(&state);
    let (page, search) = state.with_db(|c| {
        let block = |text: &str, heading: &str, label: &str| NewBlock { role: "body".into(), text: text.into(), heading: heading.into(), label: label.into(), ..Default::default() };
        let page = store::save(c, &NewPage {
            url: "https://example.org/tide", final_url: "https://example.org/tide", title: "潮位公报", sha256: "a", ext: "html", kind: "html", fetched_at: NOW,
            blocks: (1..=5).map(|n| block(&format!("第{n}条记录 [P12]"), "", &format!("第 {n} 段"))).collect(), ..Default::default()
        }, None)?;
        let search = store::save(c, &NewPage {
            url: "search://parallel/web?q=x", final_url: "search://parallel/web?q=x", title: "联网搜索：潮位", sha256: "b", ext: "md", kind: "search", fetched_at: NOW,
            blocks: vec![block("潮位公报的一句摘要", "https://example.org/tide", "第 1 条")], ..Default::default()
        }, None)?;
        Ok((store::blocks(c, page)?.iter().map(|b| b.id).collect::<Vec<_>>(), store::blocks(c, search)?[0].id))
    }).unwrap();
    let read = |args: serde_json::Value| call("pith_read_source", &args, &ctx);

    let out = read(json!({"passage": format!("W{}", page[2]), "around": 1})).unwrap();
    assert_eq!(out.data["blocks"], json!([format!("W{}", page[1]), format!("W{}", page[2]), format!("W{}", page[3])]));
    assert_eq!((&out.data["kind"], &out.data["url"], &out.data["fetched_at"]), (&json!("网页正文"), &json!("https://example.org/tide"), &json!(NOW)));
    assert!(out.text.contains("【网页正文】") && out.text.contains("第 3 段") && out.text.contains("2026-12-01") && out.text.contains("https://example.org/tide"), "{}", out.text);
    assert_eq!(crate::kb::cite::leading(&out.text).len(), 3, "只有这几段的编号，正文里的写法不算：{}", out.text);
    let alone = read(json!({"passage": format!("[w{}]", page[0]), "around": 0})).unwrap();
    assert!(alone.text.contains("第1条") && !alone.text.contains("第2条"), "{}", alone.text);

    let found = read(json!({"passage": format!("W{search}")})).unwrap();
    assert_eq!((&found.data["kind"], &found.data["url"]), (&json!("搜索摘要"), &json!("https://example.org/tide")));
    assert!(found.text.contains("不能当原文引") && found.text.contains("pith_web_fetch") && !found.text.contains("search://"), "{}", found.text);

    let id = format!("W{}", page[0]);
    let chapter = read(json!({"passage": id, "scope": "chapter"})).unwrap_err();
    assert!(chapter.kind == "invalid_args" && chapter.hint.contains("pith_web_fetch") && chapter.hint.contains("from"), "{}", chapter.hint);
    let pair = read(json!({"passage": id, "translation": true})).unwrap_err();
    assert!(pair.kind == "invalid_args" && pair.hint.contains("translation"), "{}", pair.hint);
    assert_eq!(read(json!({"passage": id, "material": 1})).unwrap_err().kind, "invalid_args");
    assert_eq!(read(json!({"passage": "W999999"})).unwrap_err().kind, "not_found");
    assert_eq!(read(json!({"passage": "W012"})).unwrap_err().kind, "invalid_args");
}

#[test]
fn saved_notes_and_chats_keep_only_real_handles() {
    let (_dir, state) = fixture("saved-handles", Mode::Off);
    let ctx = context(&state);
    let body = "---\nclaim: 条件一更稳\nconfidence: 高\n---\n## 结论\n满足 [C1] 时更稳，见 [P12–13]。\n## 依据\n[P08](https://example.org/8)、`[P9]`、[W3]、[P08]。";
    let note = call("pith_save_note", &json!({"markdown": body, "model": "claude-opus-5-5"}), &ctx).unwrap();
    let text = std::fs::read_to_string(state.studio().abs(note.data["path"].as_str().unwrap()).unwrap()).unwrap();
    assert!(text.contains("sources: [\"P12\",\"P13\",\"W3\"]"), "{text}");
    let chat = call("pith_save_chat", &json!({"title": "条件", "summary": "条件 [C1] 见 [W3]，链接 [P08](https://example.org/8)。", "model": "claude-opus-5-5"}), &ctx).unwrap();
    let path = chat.data["path"].as_str().unwrap();
    assert!(std::fs::read_to_string(state.studio().abs(path).unwrap()).unwrap().contains("sources: [\"W3\"]"));
    // 索引和脉照同样的认法
    let cites = state.with_db(|c| {
        let mut st = c.prepare("SELECT target FROM search.studio_links WHERE path = ?1 AND kind = 'cite' ORDER BY target").map_err(crate::common::err)?;
        st.query_map([note.data["path"].as_str().unwrap()], |r| r.get::<_, String>(0)).map_err(crate::common::err)?.collect::<Result<Vec<_>, _>>().map_err(crate::common::err)
    }).unwrap();
    assert_eq!(cites, ["P12", "P13", "W3"]);
}
