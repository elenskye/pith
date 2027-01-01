//! 文献库的条目工具：长作者名单、换作者的版本核对、盘点清单。名单都是合成的。
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::tests::{context, fixture, online};
use super::{Client, Ctx, Family, access, call, error_text, spec};
use crate::AppState;
use crate::common::err;
use crate::edit::{self, CreatorInput, Target};
use crate::kb::store;
use crate::local::Mode;

const UPDATE: &str = "pith_library_update";
const LIST: &str = "pith_library_list";

/// 第 `i` 位：分栏的、整名的混着，隔几位一个编者
fn person(i: usize) -> Value {
    let role = if i % 50 == 49 { "editor" } else { "author" };
    if i % 37 == 36 { json!({ "role": role, "name": format!("示例合作组 {i}") }) } else { json!({ "role": role, "family": format!("Family{i}"), "given": format!("G{i}. H.") }) }
}

fn group(n: usize) -> Vec<Value> {
    (0..n).map(person).collect()
}

/// 库里的全部作者，写成工具的样子
fn stored(state: &AppState, id: i64) -> Vec<Value> {
    state.with_db(|c| {
        let mut st = c.prepare("SELECT role, family, given, literal FROM creators WHERE item_id = ?1 ORDER BY position").map_err(err)?;
        let all: Vec<CreatorInput> = st.query_map([id], |r| Ok(CreatorInput { role: r.get(0)?, family: r.get(1)?, given: r.get(2)?, literal: r.get(3)? })).map_err(err)?
            .collect::<Result<_, _>>().map_err(err)?;
        Ok(crate::chat::changes::library::creators_json(&all))
    }).unwrap()
}

fn rev(ctx: &Ctx<'_>, id: i64) -> String {
    call("pith_library_item", &json!({ "id": id }), ctx).unwrap().data["rev"].as_str().unwrap().into()
}

fn item(state: &AppState, ty: &str, fields: Value, creators: Value) -> i64 {
    state.with_db(|c| {
        let id = edit::item_create(c, ty, None)?;
        edit::item_update(c, id, &serde_json::from_value(json!({ "fields": fields, "creators": creators })).unwrap())?;
        Ok(id)
    }).unwrap()
}

fn added(ctx: &Ctx<'_>, record: Value) -> i64 {
    let out = call("pith_library_add", &json!({ "records": [record] }), ctx).unwrap();
    assert!(out.text.chars().count() < 2_000, "回话里没有整份名单：{}", out.text.chars().count());
    assert!(out.data.to_string().len() < 6_000, "{}", out.data.to_string().len());
    out.data["results"][0]["item"].as_i64().unwrap_or_else(|| panic!("{}", out.text))
}

#[test]
fn long_author_lists_survive_every_way_in_and_out() {
    for n in [190, 3000] {
        let begin = Instant::now();
        let (_dir, state) = fixture(&format!("library-authors-{n}"), Mode::Off);
        let ctx = context(&state);
        let all = group(n);
        let id = added(&ctx, json!({ "type": "journalArticle", "title": "大型合作组的论文", "date": "2024", "source": "首页", "creators": all }));
        assert_eq!(stored(&state, id), all, "手写题录 {n}");

        // 分页取，拼回完整有序的名单；每页同一个 rev
        let (mut got, mut from, mut pages, version) = (Vec::new(), 1, 0, rev(&ctx, id));
        loop {
            let out = call("pith_library_item", &json!({ "id": id, "creators_from": from }), &ctx).unwrap();
            assert_eq!((&out.data["rev"], &out.data["creators_total"]), (&json!(version), &json!(n)));
            let page = out.data["creators"].as_array().unwrap();
            assert!(page.len() <= 300);
            got.extend(page.iter().map(|p| {
                let mut p = p.clone();
                p.as_object_mut().unwrap().retain(|_, v| !v.is_null());
                p
            }));
            pages += 1;
            let Some(next) = out.data["creators_next"].as_i64() else { break };
            assert!(out.text.contains(&format!("creators_from={next}")), "只看文字的也接得上");
            from = next;
        }
        assert_eq!((got, pages), (all.clone(), n.div_ceil(300)));

        // 换一处再撤销
        let mut next = all.clone();
        next.swap(0, n - 1);
        next[n / 2] = json!({ "role": "author", "family": "Roe", "given": "Jane" });
        let out = call(UPDATE, &json!({ "changes": [{ "id": id, "field": "creators", "creators": next, "rev": version }] }), &ctx).unwrap();
        assert!(out.text.contains(&format!("等 {n} 人")) && out.text.chars().count() < 1_000, "{}", out.text);
        assert!(out.data.to_string().len() < 3_000);
        assert_eq!(stored(&state, id), next);
        edit::commands::step_back(&state, false).unwrap();
        assert_eq!(stored(&state, id), all, "撤销 {n}");
        assert_eq!(rev(&ctx, id), version, "撤销以后回到那一版");
        edit::commands::step_back(&state, true).unwrap();
        assert_eq!(stored(&state, id), next);
        edit::commands::step_back(&state, false).unwrap();

        // CSL：各角色里的先后不变
        let csl = state.with_db(|c| {
            let uid: String = c.query_row("SELECT uid FROM items WHERE id = ?1", [id], |r| r.get(0)).map_err(err)?;
            crate::word::csl::items_csl(c, &BTreeSet::from([uid.clone()])).map(|mut m| m.remove(&uid).unwrap())
        }).unwrap();
        for role in ["author", "editor"] {
            let want: Vec<Value> = all.iter().filter(|p| p["role"] == role).map(|p| match p.get("name") {
                Some(name) => json!({ "literal": name }),
                None => json!({ "family": p["family"], "given": p["given"] }),
            }).collect();
            assert_eq!(csl[role], json!(want), "{role}");
        }

        // BibTeX 导出再加回来；RIS 也收得下。两种格式把作者、编者分开写
        let apart: Vec<Value> = ["author", "editor"].iter().flat_map(|r| all.iter().filter(move |p| p["role"] == *r)).cloned().collect();
        let bib = state.with_db(|c| crate::bibtex::export(c, &[id])).unwrap();
        let back = added(&ctx, json!({ "bibtex": bib, "title": "BibTeX 来的", "source": "导出" }));
        assert_eq!(stored(&state, back), apart, "BibTeX {n}");
        let lines: String = all.iter().map(|p| {
            let tag = if p["role"] == "editor" { "ED" } else { "AU" };
            let name = p.get("name").map_or_else(|| format!("{}, {}", p["family"].as_str().unwrap(), p["given"].as_str().unwrap()), |n| n.as_str().unwrap().into());
            format!("{tag}  - {name}\n")
        }).collect();
        let ris = added(&ctx, json!({ "ris": format!("TY  - JOUR\nTI  - RIS 来的\nPY  - 2023\n{lines}ER  - \n"), "source": "导出" }));
        let got = stored(&state, ris);
        assert_eq!(got.len(), n, "RIS {n}");
        assert_eq!(got.iter().filter(|p| p["role"] == "author").map(|p| p.get("family").or(p.get("name")).unwrap().clone()).collect::<Vec<_>>(),
            all.iter().filter(|p| p["role"] == "author").map(|p| p.get("family").or(p.get("name")).unwrap().clone()).collect::<Vec<_>>());
        assert!(begin.elapsed() < Duration::from_secs(60), "{n} 位用了 {:?}", begin.elapsed());
    }
}

#[test]
fn the_author_limit_is_told_before_anything_is_written() {
    let (_dir, state) = fixture("library-authors-limit", Mode::Off);
    let ctx = context(&state);
    let id = item(&state, "book", json!({ "title": "书" }), json!([]));
    let many = vec![json!({ "name": "示例" }); 20_001];
    let refused = call(UPDATE, &json!({ "changes": [{ "id": id, "field": "creators", "creators": many, "rev": rev(&ctx, id) }] }), &ctx).unwrap_err();
    assert!(["invalid_args", "rejected"].contains(&refused.kind.as_str()), "{refused:?}");
    assert!(stored(&state, id).is_empty());
    for (tool, list) in [("pith_library_add", "records"), (UPDATE, "changes")] {
        assert_eq!(spec(tool).unwrap().params["properties"][list]["items"]["properties"]["creators"]["maxItems"], 20_000, "{tool}");
    }
}

#[test]
fn replacing_authors_needs_the_rev_that_was_read() {
    let (_dir, state) = fixture("library-rev", Mode::Off);
    let ctx = context(&state);
    let id = item(&state, "book", json!({ "title": "书" }), json!([{ "role": "author", "family": "Doe", "given": "Jane" }, { "role": "author", "literal": "甲" }]));
    let other = item(&state, "book", json!({ "title": "另一本" }), json!([]));
    let want = json!([{ "family": "Doe", "given": "Jane" }, { "name": "乙" }]);
    let change = |rev: Option<&str>| {
        let mut ch = json!({ "id": id, "field": "creators", "creators": want });
        if let Some(r) = rev { ch["rev"] = r.into(); }
        json!({ "changes": [{ "id": other, "field": "title", "value": "顺手改的" }, ch] })
    };
    let seen = rev(&ctx, id);

    // 没带：不写，整批都不写，交回现在的样子
    let e = call(UPDATE, &change(None), &ctx).unwrap_err();
    assert_eq!(e.kind, "conflict");
    let d = e.details.clone().unwrap();
    assert_eq!((&d["kind"], &d["target"], &d["rev"], &d["now"]["creators_total"]), (&json!("conflict"), &json!(format!("条目 {id}")), &json!(seen), &json!(2)));
    assert_eq!(d["now"]["creators"][1]["name"], "甲");
    assert_eq!((&d["now"]["differs"], &d["changes"]), (&json!("第 2 位：甲 → 乙"), &Value::Null));
    assert!(d["at"].is_string() && d["by"].is_string());
    assert!(e.message.contains("要带 rev") && e.message.contains(&seen) && !e.message.contains("甲"), "调用日志记这一段，不带内容：{}", e.message);
    assert!(error_text(&e).contains("现在是：Doe, Jane; 甲\n和要写的差在：第 2 位：甲 → 乙"), "{}", error_text(&e));
    assert!(e.hint.contains("pith_library_item"));
    assert_eq!(state.with_db(|c| crate::library::item_get(c, other)).unwrap().title.as_deref(), Some("另一本"));

    // 读过以后别处改了字段、标签：字段算，标签不算
    state.with_db(|c| edit::tags_add(c, &[Target::item(id)], "待读")).unwrap();
    assert_eq!(rev(&ctx, id), seen);
    call(UPDATE, &json!({ "changes": [{ "id": id, "field": "publisher", "value": "示例出版社" }] }), &ctx).unwrap();
    let e = call(UPDATE, &change(Some(&seen)), &ctx).unwrap_err();
    assert_eq!((e.kind.as_str(), &e.details.as_ref().unwrap()["by"]), ("conflict", &json!("模型")));
    assert!(e.message.contains("后来又改过"), "{}", e.message);
    assert_eq!(stored(&state, id).len(), 2);

    // 照它给的重交就写进去；再交一次已经是这样，不带 rev 也只是「不用改」
    let now = e.details.unwrap()["rev"].as_str().unwrap().to_string();
    assert_eq!(call(UPDATE, &change(Some(&now)), &ctx).unwrap().data["changed"], 2);
    assert_eq!(stored(&state, id)[1]["name"], "乙");
    assert_ne!(rev(&ctx, id), now);
    assert_eq!(call(UPDATE, &change(None), &ctx).unwrap().data["changed"], 0);

    // 普通字段：没带照旧写，带了就核
    let title = |rev: &str| json!({ "changes": [{ "id": id, "field": "title", "value": "新题名", "rev": rev }] });
    let e = call(UPDATE, &title(&now), &ctx).unwrap_err();
    assert_eq!((e.kind.as_str(), &e.details.unwrap()["now"]["value"]), ("conflict", &json!("书")));
    assert_eq!(call(UPDATE, &title(&rev(&ctx, id)), &ctx).unwrap().data["changed"], 1);
}

#[test]
fn several_conflicts_come_back_together_and_long_lists_stay_short() {
    let (_dir, state) = fixture("library-rev-many", Mode::Off);
    let ctx = context(&state);
    let a = item(&state, "journalArticle", json!({ "title": "甲" }), json!(group(190).into_iter().map(|mut p| {
        if let Some(name) = p.as_object_mut().unwrap().remove("name") { p["literal"] = name; }
        p
    }).collect::<Vec<_>>()));
    let b = item(&state, "book", json!({ "title": "乙" }), json!([]));
    let mut want = group(190);
    want.remove(100);
    let e = call(UPDATE, &json!({ "changes": [{ "id": a, "field": "creators", "creators": want }, { "id": b, "field": "creators", "creators": [{ "name": "丙" }], "rev": "旧" }] }), &ctx).unwrap_err();
    let text = error_text(&e);
    let d = e.details.unwrap();
    assert_eq!((&d["target"], &d["now"]["creators_total"], d["now"]["creators"].as_array().unwrap().len()), (&json!(format!("条目 {a}")), &json!(190), 3));
    assert_eq!(d["now"]["differs"], "第 101 位去掉：Family100, G100. H.");
    assert_eq!((&d["also"][0]["target"], &d["also"][0]["now"]["differs"]), (&json!(format!("条目 {b}")), &json!("最前面加 1 人：丙")));
    assert!(text.contains("等 190 人") && text.contains(&format!("条目 {b} 的 creators 现在是：没有作者")) && text.chars().count() < 800, "{text}");
}

/// 翻完一种，交回编号和每页的 total
fn walk(ctx: &Ctx<'_>, mut args: Value) -> Vec<i64> {
    let mut ids = Vec::new();
    loop {
        let out = call(LIST, &args, ctx).unwrap();
        ids.extend(out.data["rows"].as_array().unwrap().iter().map(|r| r["id"].as_i64().unwrap()));
        match out.data["next"].as_i64() {
            Some(n) => {
                assert!(out.text.contains(&format!("after={n}")));
                args["after"] = n.into();
            }
            None => return ids,
        }
    }
}

#[test]
fn listing_items_pages_through_everything_once() {
    let (_dir, state) = fixture("library-list", Mode::Off);
    let ctx = context(&state);
    let empty = call(LIST, &json!({}), &ctx).unwrap();
    assert_eq!((&empty.data["total"], &empty.data["rows"], empty.data.get("next")), (&json!(0), &json!([]), None));
    let ids: Vec<i64> = (0..7).map(|i| item(&state, "journalArticle", json!({ "title": format!("第 {i} 篇"), "date": "2024", "DOI": format!("10.5555/list.{i}") }),
        json!([{ "role": "editor", "literal": "编者" }, { "role": "author", "family": "Doe", "given": "Jane" }]))).collect();
    let data = item(&state, "dataset", json!({ "title": "示例面板数据" }), json!([]));
    state.with_db(|c| edit::trash(c, &[Target::item(ids[2])])).unwrap();

    let all = call(LIST, &json!({}), &ctx).unwrap();
    assert_eq!((&all.data["total"], &all.data["trashed"], &all.data["datasets"], &all.data["by_type"]), (&json!(7), &json!(1), &json!(1), &json!({ "journalArticle": 6 })));
    let row = &all.data["rows"][0];
    assert_eq!((&row["creator"], &row["creators"], &row["year"], &row["doi"], &row["type"]), (&json!("Doe Jane"), &json!(2), &json!(2024), &json!("10.5555/list.0"), &json!("journalArticle")));
    assert!(row["updated_at"].is_string());
    for said in ["共 7 条", "数据集 dataset 1，另计，不算论文", "1 条在回收站", "[条目 1] 《第 0 篇》 Doe Jane 等 2 人 · 2024", "到底了"] {
        assert!(all.text.contains(said), "{said}：{}", all.text);
    }
    assert_eq!(call(LIST, &json!({ "type": "dataset" }), &ctx).unwrap().data["rows"][0]["id"], data);

    // 翻到一半：删掉翻过的、新加一条，不重不漏
    let first = call(LIST, &json!({ "limit": 3 }), &ctx).unwrap();
    let next = first.data["next"].as_i64().unwrap();
    assert_eq!(next, ids[3]);
    state.with_db(|c| edit::trash(c, &[Target::item(ids[0])])).unwrap();
    let late = item(&state, "book", json!({ "title": "新来的" }), json!([]));
    // 各类型的条数只在第一页
    let second = call(LIST, &json!({ "limit": 3, "after": next }), &ctx).unwrap();
    assert!(first.data["by_type"].is_object() && second.data.get("by_type").is_none() && second.data.get("datasets").is_none() && !second.text.contains("按类型"));
    assert_eq!(second.data["total"], 7);
    assert_eq!(walk(&ctx, json!({ "limit": 3, "after": next })), [ids[4], ids[5], ids[6], data, late]);

    // 只看新改的
    state.with_db(|c| {
        c.execute("UPDATE items SET updated_at = '2026-01-01T00:00:00.000Z'", []).map_err(err)?;
        c.execute("UPDATE items SET updated_at = '2026-06-01T00:00:00.000Z' WHERE id = ?1", [ids[5]]).map_err(err)
    }).unwrap();
    for since in ["2026-06-01", "2026-06-01T08:00:00+08:00", "2026-05-31T23:59:59Z"] {
        let out = call(LIST, &json!({ "updated_since": since }), &ctx).unwrap();
        assert_eq!((&out.data["total"], &out.data["rows"][0]["id"]), (&json!(1), &json!(ids[5])), "{since}");
    }
    for bad in ["昨天", "2026", "2026-13-40"] {
        assert_eq!(call(LIST, &json!({ "updated_since": bad }), &ctx).unwrap_err().kind, "invalid_args", "{bad}");
    }
}

#[test]
fn listing_sources_tells_pages_from_search_snapshots() {
    use crate::web::store::{NewBlock, NewPage};
    let (_dir, state) = fixture("library-list-sources", Mode::Off);
    let ctx = context(&state);
    let at = "2026-12-01T00:00:00.000Z";
    let paper = item(&state, "journalArticle", json!({ "title": "论文" }), json!([]));
    let (page, search, pdf) = state.with_db(|c| {
        let block = |t: &str| NewBlock { role: "body".into(), text: t.into(), ..Default::default() };
        let save = |kind: &str, url: &str, blocks| {
            let id = crate::web::store::save(c, &NewPage { url, final_url: url, title: kind, sha256: kind, ext: "html", kind, fetched_at: at, blocks, ..Default::default() }, None)?;
            store::plant_web(c, id, at).map(|m| m.id)
        };
        let page = save("page", "https://news.example.com/a", vec![block("第一段"), block("第二段")])?;
        let search = save("search", "search:tavily:抽样", vec![block("摘要")])?;
        c.execute("INSERT INTO attachments (uid, item_id, kind, status, title, content_type, created_at, updated_at) VALUES ('a1', ?1, 'stored', 'ok', '全文', 'application/pdf', ?2, ?2)", rusqlite::params![paper, at]).map_err(err)?;
        let att = c.last_insert_rowid();
        let pdf = store::material_add(c, &store::Material { kind: "full".into(), title: "论文全文".into(), source_kind: Some("attachment".into()), source_ref: Some(att.to_string()), ..Default::default() }, at)?.id;
        Ok((page, search, (pdf, att)))
    }).unwrap();

    let out = call(LIST, &json!({ "kind": "source" }), &ctx).unwrap();
    assert_eq!((&out.data["total"], &out.data["by_type"]), (&json!(3), &json!({ "pdf": 1, "search": 1, "web": 1 })));
    assert!(out.data.get("datasets").is_none());
    let row = |id: i64| out.data["rows"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap().clone();
    let web = row(page);
    assert_eq!((&web["type"], &web["web"], &web["url"]), (&json!("web"), &json!("W1–W2"), &json!("https://news.example.com/a")));
    assert_eq!(web["fetched_at"], "2026-12-01T00:00:00Z");
    assert_eq!((&row(search)["type"], &row(search)["web"], row(search).get("url")), (&json!("search"), &json!("W3"), None));
    assert_eq!((&row(pdf.0)["file"], &row(pdf.0)["item"]), (&json!(format!("PDF-{}", pdf.1)), &json!(paper)));
    assert!(out.text.contains("搜索摘要") && out.text.contains("网页正文"), "{}", out.text);
    // 材料号能直接读
    assert!(call("pith_read_source", &json!({ "material": page }), &ctx).unwrap().text.contains("第一段"));

    assert_eq!(walk(&ctx, json!({ "kind": "source", "limit": 1 })).len(), 3);
    assert_eq!(walk(&ctx, json!({ "kind": "source", "type": "web" })), [page]);
    // 文献进了回收站，它的 PDF 也不列
    state.with_db(|c| edit::trash(c, &[Target::item(paper)])).unwrap();
    let out = call(LIST, &json!({ "kind": "source" }), &ctx).unwrap();
    assert_eq!((&out.data["total"], &out.data["trashed"]), (&json!(2), &json!(1)));
    assert_eq!(call(LIST, &json!({ "kind": "source", "type": "article" }), &ctx).unwrap_err().kind, "invalid_args");
}

#[test]
fn the_list_is_for_outside_agents_until_switched_on() {
    let (_dir, state) = fixture("library-list-access", Mode::Off);
    let has = |family| state.with_db(|c| Ok(access::enabled_tools(c, family)?.iter().any(|s| s.name == LIST))).unwrap();
    assert!(!has(Family::Pith) && has(Family::Claude) && has(Family::ChatGpt) && has(Family::Other));
    // 没给这件的不往它上面指
    let missing = json!({ "id": 999 });
    let outside = context(&state);
    assert!(call("pith_library_item", &missing, &outside).unwrap_err().hint.contains(LIST));
    assert!(call("pith_library_search", &json!({ "q": "没有的" }), &outside).unwrap().text.contains(LIST));
    let inside = Ctx { client: Client::pith(), ..context(&state) };
    assert!(!call("pith_library_item", &missing, &inside).unwrap_err().hint.contains(LIST));
    assert!(!call("pith_library_search", &json!({ "q": "没有的" }), &inside).unwrap().text.contains(LIST));
    access::set(&state, "pith", LIST, serde_json::from_value(json!(true)).unwrap()).unwrap();
    assert!(has(Family::Pith));
    assert!(call("pith_library_item", &missing, &inside).unwrap_err().hint.contains(LIST));
}

#[test]
fn a_dataset_missing_parts_is_added_with_a_reminder() {
    let (_dir, state) = fixture("library-dataset", Mode::Off);
    online(&state);
    let ctx = context(&state);
    let whole = json!({ "type": "dataset", "title": "示例面板数据", "source": "数据页", "creators": [{ "name": "示例数据中心" }], "fields": { "DOI": "10.5555/data.1", "versionNumber": "2.0" } });
    let out = call("pith_library_add", &json!({ "records": [whole] }), &ctx).unwrap();
    assert_eq!(out.data["results"][0]["status"], "added");
    assert!(!out.text.contains("数据集缺"), "{}", out.text);
    let bare = json!({ "type": "dataset", "title": "随手下的表", "source": "网页", "creators": [] });
    let out = call("pith_library_add", &json!({ "records": [bare] }), &ctx).unwrap();
    assert_eq!(out.data["results"][0]["status"], "added", "只提醒，不拦");
    assert!(out.text.contains("数据集缺DOI 这类持久编号、版本或日期、作者或机构"), "{}", out.text);
    // 别的类型不提醒
    let book = json!({ "type": "book", "title": "书", "source": "封面", "creators": [] });
    assert!(!call("pith_library_add", &json!({ "records": [book] }), &ctx).unwrap().text.contains("数据集缺"));
}

/// 照第一页的 `as_of` 增量：从回收站拿回来的、翻页中途换了类型的都在里面
#[test]
fn the_first_pages_time_catches_what_came_back_and_what_moved() {
    let (_dir, state) = fixture("library-list-since", Mode::Off);
    let ctx = context(&state);
    let ids: Vec<i64> = (0..4).map(|i| item(&state, "book", json!({ "title": format!("第 {i} 本") }), json!([]))).collect();
    let pdf = state.with_db(|c| {
        edit::trash(c, &[Target::item(ids[3])])?;
        c.execute("INSERT INTO attachments (uid, item_id, kind, status, title, content_type, created_at, updated_at) VALUES ('a1', ?1, 'stored', 'ok', '全文', 'application/pdf', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')", [ids[3]]).map_err(err)?;
        let att = c.last_insert_rowid().to_string();
        store::material_add(c, &store::Material { kind: "full".into(), title: "全文".into(), source_kind: Some("attachment".into()), source_ref: Some(att), ..Default::default() }, "2026-01-01T00:00:00Z").map(|m| m.id)
    }).unwrap();
    state.with_db(|c| c.execute("UPDATE items SET updated_at = '2026-01-01T00:00:00Z'", []).map(|_| ()).map_err(err)).unwrap();
    let first = call(LIST, &json!({ "type": "book", "limit": 2 }), &ctx).unwrap();
    assert_eq!((&first.data["total"], &first.data["trashed"]), (&json!(3), &json!(1)));
    std::thread::sleep(Duration::from_millis(5));
    state.with_db(|c| {
        edit::items_set_field(c, &[ids[2]], "itemType", "report")?;
        edit::restore(c, &[Target::item(ids[3])])?;
        // 本来就在外面的再「恢复」一次不算
        edit::restore(c, &[Target::item(ids[0])])
    }).unwrap();
    assert_eq!(walk(&ctx, json!({ "type": "book", "limit": 2, "after": first.data["next"] })), [ids[3]], "换了类型的这一轮翻不到");
    let since = &first.data["as_of"];
    assert_eq!(walk(&ctx, json!({ "updated_since": since })), [ids[2], ids[3]]);
    assert_eq!(walk(&ctx, json!({ "kind": "source", "updated_since": since })), [pdf], "它的 PDF 也跟着回来");
    // 附件永久删掉，留下的原文也算变了（没有附件、条目的更新时间可看）
    state.with_db(|c| {
        c.execute("UPDATE items SET updated_at = '2026-01-01T00:00:00Z'", []).map_err(err)?;
        let att: i64 = c.query_row("SELECT id FROM attachments", [], |r| r.get(0)).map_err(err)?;
        crate::kb::pdf::detach_attachment(c, att)
    }).unwrap();
    assert_eq!(walk(&ctx, json!({ "kind": "source", "updated_since": since })), [pdf]);
}
