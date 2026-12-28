//! 脉：五种点各一份、三种线各一条（双链认编号、文件名、带路径；原文编号认正文、头部 sources、导图里的；对话写出的笔记），
//! 大小 = 编辑次数 + 被几个点连过来；技能不是点。

use std::collections::BTreeMap;

use super::*;
use crate::db::tests::{memory_db, temp_dir};
use crate::kb::store::{self, Material};
use crate::notes::log;

const NOW: &str = "2026-12-14T00:00:00Z";
const A: &str = "n-20261214-0001";
const B: &str = "n-20261214-0002";

fn put(studio: &Studio, rel: &str, text: &str) {
    let p = studio.root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn edge(g: &Graph, from: &str, to: &str, kind: &str) -> bool {
    g.edges.iter().any(|e| e.from == from && e.to == to && e.kind == kind)
}

#[test]
fn report_folder_link_beats_same_name_markdown_path() {
    let dir = temp_dir("graph-report-folder-link");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    put(&studio, "Reports/抽样/01-绪论.md", "# 绪论");
    put(&studio, "Reports/抽样.md", "# 同名文件");
    put(&studio, "Notes/a.md", "# 甲\n[[Reports/抽样]]");
    put(&studio, "Notes/b.md", "# 乙\n[[Reports/抽样.md]]");
    crate::studio_index::sync(&c, &studio, &["Reports".into(), "Notes".into()], false, false).unwrap();
    let graph = build(&c, &studio).unwrap();
    assert!(edge(&graph, "Notes/a.md", "Reports/抽样", "link"));
    assert!(edge(&graph, "Notes/b.md", "Reports/抽样.md", "link"));
    assert!(!edge(&graph, "Notes/a.md", "Reports/抽样.md", "link"));
}

#[test]
fn five_kinds_of_nodes_three_kinds_of_lines_and_sizes() {
    let dir = temp_dir("graph");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    // 原文：文献库条目的一份、Sources 的一份文件、一页网页
    let item = crate::edit::item_create(&c, "book", None).unwrap();
    crate::edit::items_set_field(&c, &[item], "title", "国富论").unwrap();
    let item_uid: String = c.query_row("SELECT uid FROM items WHERE id = ?1", [item], |r| r.get(0)).unwrap();
    let book = store::material_add(&c, &Material { kind: "full".into(), title: "国富论 正文".into(), body: "分工受市场范围的限制。".into(), ..Default::default() }, NOW).unwrap();
    c.execute("UPDATE kb_materials SET item_id = ?1 WHERE id = ?2", [item, book.id]).unwrap();
    let file = store::material_add(&c, &Material { kind: "file".into(), title: "读书笔记.md".into(), body: "没人引的一份。".into(), ..Default::default() }, NOW).unwrap();
    let page = crate::web::store::save(
        &c,
        &crate::web::store::NewPage {
            url: "https://x.org/a",
            final_url: "https://x.org/a",
            title: "水运",
            sha256: "abc",
            ext: "html",
            kind: "html",
            fetched_at: NOW,
            blocks: vec![crate::web::store::NewBlock { role: "body".into(), text: "水运打开的市场比陆运大。".into(), ..Default::default() }],
            ..Default::default()
        },
        None,
    )
    .unwrap();
    let web = store::plant_web(&c, page, NOW).unwrap();
    let p: i64 = c.query_row("SELECT MIN(id) FROM passages WHERE material_id = ?1", [book.id], |r| r.get(0)).unwrap();
    let w: i64 = c.query_row("SELECT MIN(id) FROM web_blocks WHERE page_id = ?1", [page], |r| r.get(0)).unwrap();

    // Studio 里的四种，加一个技能
    put(&studio, "Notes/claude/分工.md", &format!("---\nid: {A}\nclaim: 分工受市场范围限制\nedits: 3\nsources: [P{p}]\n---\n## 结论\n见 [[{B}]]，也见 [[水运]]。\n"));
    put(&studio, "Notes/claude/水运.md", &format!("---\nid: {B}\nclaim: 水运扩大市场\n---\n## 结论\n水运比陆运便宜 [W{w}]，写进了 [[Reports/分工报告]]。\n"));
    put(&studio, "Chats/Claude/2026-12-14 分工.md", &format!("---\ntitle: 聊分工\nnotes: [{A}]\nsources: [\"P{p}\"]\n---\n问了分工。\n"));
    put(&studio, "Reports/分工报告/01 引言.md", "# 引言\n\n照 [[Notes/claude/分工]] 写。\n");
    put(&studio, "Reports/分工报告/02 结论.md", "# 结论\n\n还没写完。\n");
    put(&studio, "Maps/分工.json", &format!("{{\"title\":\"分工\",\"topics\":[{{\"text\":\"市场范围 [P{p}]\"}}]}}"));
    put(&studio, "Skills/读书/SKILL.md", "---\nname: 读书\n---\n参考 [[分工]]。\n");
    // 报告在日志里改过两回
    let mut journal = log::open(&studio).unwrap();
    for (i, path) in ["Reports/分工报告/01 引言.md", "Reports/分工报告/02 结论.md"].iter().enumerate() {
        log::append(&mut journal, &log::LogEntry {
            id: format!("L{i}"), at: NOW.into(), action: "external".into(), kind: "report".into(), path: path.to_string(), note: None,
            title: String::new(), client: "外部".into(), model: String::new(), deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes: BTreeMap::new(),
        })
        .unwrap();
    }
    crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false).unwrap();

    let g = build(&c, &studio).unwrap();
    let a = "Notes/claude/分工.md";
    let b = "Notes/claude/水运.md";
    let chat = "Chats/Claude/2026-12-14 分工.md";
    let report = "Reports/分工报告";
    let map = "Maps/分工.json";
    let item_key = format!("item:{item_uid}");
    let file_key = format!("source:{}", file.uid);
    let web_key = format!("source:{}", web.uid);

    // 五种点各在；技能不是点
    let kind_of = |k: &str| g.node(k).map(|n| n.kind);
    assert_eq!(
        [a, b, chat, report, map, &item_key, &file_key, &web_key].map(kind_of),
        [Some("note"), Some("note"), Some("chat"), Some("report"), Some("map"), Some("source"), Some("source"), Some("source")]
    );
    assert!(g.nodes.iter().all(|n| KINDS.contains(&n.kind)));
    assert!(g.node("Skills/读书/SKILL.md").is_none());
    assert_eq!(g.node(report).unwrap().title, "分工报告");
    assert_eq!(g.node(map).unwrap().title, "分工");
    assert_eq!(g.node(&item_key).unwrap().title, "国富论", "文献库的条目用条目的题名");
    assert_eq!(g.node(&item_key).unwrap().material.as_deref(), Some(book.uid.as_str()));

    // 双链：编号、文件名、带路径（同一对点只一条）
    assert!(edge(&g, a, b, "link"));
    assert_eq!(g.edges.iter().filter(|e| e.from == a && e.to == b).count(), 1);
    assert!(edge(&g, report, a, "link"), "报告里带路径的双链");
    assert!(edge(&g, b, report, "link"), "双链只写报告的文件夹");
    // 原文编号：头部 sources、正文的 [W]、对话头部、导图里的字
    assert!(edge(&g, a, &item_key, "cite"));
    assert!(edge(&g, b, &web_key, "cite"));
    assert!(edge(&g, chat, &item_key, "cite"));
    assert!(edge(&g, map, &item_key, "cite"));
    // 对话写出的笔记
    assert!(edge(&g, chat, a, "wrote"));
    // 技能里的双链不算
    assert!(!g.edges.iter().any(|e| e.from.starts_with("Skills/")));

    // 大小
    let weight = |k: &str| g.node(k).map(|n| (n.edits, n.cited, n.weight)).unwrap();
    assert_eq!(weight(a), (3, 2, 5), "头部 edits 3，报告和对话连过来");
    assert_eq!(weight(b), (1, 1, 2));
    assert_eq!(weight(&item_key), (1, 3, 4));
    assert_eq!(weight(report), (2, 1, 3), "日志里改过两回，一篇笔记连过来");
    assert_eq!(weight(map), (1, 0, 1));
    assert_eq!(weight(&file_key), (1, 0, 1));
    assert_eq!(weight(chat).2, 1, "对话不变大小");

    // 邻居：大的在前
    let near: Vec<&str> = g.neighbors(a).iter().map(|(n, _)| n.key.as_str()).collect();
    assert_eq!(near.first().copied(), Some(item_key.as_str()));
    assert!(near.contains(&b) && near.contains(&report) && near.contains(&chat));

    // 改了文件：线跟着变；删了文件：点和线都没了
    put(&studio, "Notes/claude/水运.md", &format!("---\nid: {B}\nclaim: 水运扩大市场\n---\n## 结论\n不再引网页。\n"));
    std::fs::remove_file(studio.root.join("Maps/分工.json")).unwrap();
    crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false).unwrap();
    let g = build(&c, &studio).unwrap();
    assert!(!edge(&g, b, &web_key, "cite"));
    assert!(g.node(map).is_none() && !g.edges.iter().any(|e| e.from == map));
}

#[test]
fn reports_feed_word_search_alongside_notes() {
    let dir = temp_dir("graph-search");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    put(&studio, "Reports/r/01.md", "# 引言\n\n搬运工只在大城市有活干。\n");
    put(&studio, "Notes/x.md", "---\nid: n-20261214-0009\nclaim: 搬运工\n---\n搬运工。\n");
    crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false).unwrap();
    let hits = crate::studio_index::query(&c, &studio, "搬运工", 10).unwrap();
    assert_eq!(hits.iter().map(|h| h.kind.as_str()).collect::<Vec<_>>(), ["note", "report"]);
    assert_eq!(crate::studio_index::query_kind(&c, &studio, "搬运工", 10, Some("report")).unwrap().len(), 1);
}

#[test]
fn nodes_carry_when_they_were_made() {
    let dir = temp_dir("graph-created");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    store::material_add(&c, &Material { kind: "file".into(), title: "资料.md".into(), body: "一段。".into(), ..Default::default() }, "2026-01-05T08:00:00Z").unwrap();
    put(&studio, "Notes/a.md", &format!("---\nid: {A}\nclaim: 甲\ncreated: \"2026-03-01T09:00:00+08:00\"\n---\n## 结论\n甲。\n"));
    put(&studio, "Chats/Claude/b.md", "---\ntitle: 乙\nstarted: \"2026-02-01T10:00:00Z\"\n---\n乙。\n");
    put(&studio, "Reports/丙/01.md", "# 一\n");
    crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false).unwrap();
    let g = build(&c, &studio).unwrap();
    let at = |kind: &str| g.nodes.iter().find(|n| n.kind == kind).unwrap().created.clone();
    assert_eq!(at("source"), "2026-01-05T08:00:00Z");
    assert_eq!(at("note"), "2026-03-01T09:00:00+08:00");
    assert_eq!(at("chat"), "2026-02-01T10:00:00Z");
    assert!(at("report").starts_with("20"), "没写的取修改时间");
}

#[test]
fn a_pith_chat_gets_its_own_small_graph() {
    let dir = temp_dir("graph-local");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    let book = store::material_add(&c, &Material { kind: "full".into(), title: "国富论".into(), body: "分工受市场范围的限制。".into(), ..Default::default() }, NOW).unwrap();
    let other = store::material_add(&c, &Material { kind: "full".into(), title: "没被引的书".into(), body: "别的。".into(), ..Default::default() }, NOW).unwrap();
    let p: i64 = c.query_row("SELECT MIN(id) FROM passages WHERE material_id = ?1", [book.id], |r| r.get(0)).unwrap();
    let q: i64 = c.query_row("SELECT MIN(id) FROM passages WHERE material_id = ?1", [other.id], |r| r.get(0)).unwrap();
    // 一篇笔记引了这本书：是书的灰邻居
    put(&studio, "Notes/分工.md", &format!("---\nid: {A}\nclaim: 分工受市场范围限制\nsources: [P{p}]\n---\n## 结论\n分工。\n"));
    crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false).unwrap();
    let uid = crate::chat::store::create(&c, "斯密为什么说分工受市场范围限制", NOW).unwrap();
    crate::chat::store::add_message(&c, &uid, "you", &serde_json::json!({"text": "为什么"}), NOW).unwrap();
    crate::chat::store::add_message(&c, &uid, "pith", &serde_json::json!({"paragraphs": ["因为能交换 [1]"], "cites": [{"n": 1, "handle": format!("P{p}")}]}), NOW).unwrap();

    // 还没写进 Chats/Pith：中间的点现拼，亮着的是引过的书，灰的是引同一本书的笔记
    let l = local(&c, &studio, &uid).unwrap();
    let book_key = l.lit[0].clone();
    assert_eq!(l.center, format!("chat:{uid}"));
    assert_eq!(l.lit.len(), 1);
    assert!(l.nodes.iter().any(|n| n.key == "Notes/分工.md"), "{:?}", l.nodes);
    assert!(l.edges.iter().any(|e| e.from == l.center && e.to == book_key && e.kind == "cite"));
    assert!(l.edges.iter().any(|e| e.from == "Notes/分工.md" && e.to == book_key));
    assert!(!l.nodes.iter().any(|n| n.title == "没被引的书"));
    let _ = q;

    // 写进 Chats/Pith 并进了索引以后：中间就是脉上那个点
    put(&studio, "Chats/Pith/2026-12-14 分工.md", &format!("---\nid: \"{uid}\"\ntitle: 分工\nsources: [\"P{p}\"]\n---\n问了。\n"));
    c.execute("UPDATE conversations SET path = 'Chats/Pith/2026-12-14 分工.md' WHERE uid = ?1", [&uid]).unwrap();
    crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false).unwrap();
    let l = local(&c, &studio, &uid).unwrap();
    assert_eq!(l.center, "Chats/Pith/2026-12-14 分工.md");
    assert_eq!(l.lit, [book_key]);
    assert_eq!(l.nodes[0].kind, "chat");
}

/// 该修 10：恢复的旧对话里有坏编号（空的、中文）：跳过，不崩
#[test]
fn bad_handles_in_an_old_chat_are_skipped() {
    let dir = temp_dir("graph-bad-handles");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    let book = store::material_add(&c, &Material { kind: "full".into(), title: "国富论".into(), body: "分工受市场范围的限制。".into(), ..Default::default() }, NOW).unwrap();
    let p: i64 = c.query_row("SELECT MIN(id) FROM passages WHERE material_id = ?1", [book.id], |r| r.get(0)).unwrap();
    let uid = crate::chat::store::create(&c, "旧对话", NOW).unwrap();
    let cites = serde_json::json!([{"n": 1, "handle": ""}, {"n": 2, "handle": "原文"}, {"n": 3, "handle": format!("P{p}")}]);
    crate::chat::store::add_message(&c, &uid, "pith", &serde_json::json!({"paragraphs": ["见 [1][2][3]"], "cites": cites}), NOW).unwrap();
    let l = local(&c, &studio, &uid).unwrap();
    assert_eq!(l.lit.len(), 1);
}

/// 该修 13：导图只认 `Maps/<名>/content.json`；编号只从真主题的 `pith.refs` 读；包里的说明不成导图点
#[test]
fn maps_only_count_their_content_and_real_topic_refs() {
    let dir = temp_dir("graph-map-refs");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    let book = store::material_add(&c, &Material { kind: "full".into(), title: "国富论".into(), body: "分工受市场范围的限制。".into(), ..Default::default() }, NOW).unwrap();
    let other = store::material_add(&c, &Material { kind: "full".into(), title: "别的书".into(), body: "别的。".into(), ..Default::default() }, NOW).unwrap();
    let p: i64 = c.query_row("SELECT MIN(id) FROM passages WHERE material_id = ?1", [book.id], |r| r.get(0)).unwrap();
    let q: i64 = c.query_row("SELECT MIN(id) FROM passages WHERE material_id = ?1", [other.id], |r| r.get(0)).unwrap();
    put(&studio, "Maps/旧图/说明.md", "# 旧图\n\n没有 content.json。\n");
    let content = format!(
        r#"[{{"id":"s","title":"画布","extensions":[{{"provider":"x","content":{{"refs":["P{q}"]}}}}],"rootTopic":{{"id":"r","title":"分工","pith":{{"refs":["P{p}"]}},"children":{{"attached":[{{"id":"a","title":"市场"}}]}}}}}}]"#
    );
    put(&studio, "Maps/图/content.json", &content);
    put(&studio, "Maps/图/说明.md", "# 说明\n");
    crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false).unwrap();
    let g = build(&c, &studio).unwrap();
    let maps: Vec<&str> = g.nodes.iter().filter(|n| n.kind == "map").map(|n| n.key.as_str()).collect();
    assert_eq!(maps, ["Maps/图"]);
    let cites: Vec<&str> = g.edges.iter().filter(|e| e.from == "Maps/图").map(|e| e.to.as_str()).collect();
    assert_eq!(cites.len(), 1, "{cites:?}");
    let book_title = g.nodes.iter().find(|n| n.key == cites[0]).unwrap().title.clone();
    assert_eq!(book_title, "国富论");
}

#[test]
fn paper_citation_edges_link_library_items_and_ignore_external_works() {
    let dir = temp_dir("graph-paper-edges");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();

    // 在库且在脉上的两篇论文 A、B，另有一篇只在文献库但不在脉上的条目 C，以及一篇回收站条目 D
    let make_item = |title: &str, doi: &str, in_graph: bool| -> (i64, String) {
        let id = crate::edit::item_create(&c, "journalArticle", None).unwrap();
        crate::edit::items_set_field(&c, &[id], "title", title).unwrap();
        crate::edit::items_set_field(&c, &[id], "DOI", doi).unwrap();
        let uid: String = c.query_row("SELECT uid FROM items WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        if in_graph {
            let mat = store::material_add(&c, &Material { kind: "full".into(), title: title.into(), body: "正文。".into(), ..Default::default() }, NOW).unwrap();
            c.execute("UPDATE kb_materials SET item_id = ?1 WHERE id = ?2", [id, mat.id]).unwrap();
        }
        (id, format!("item:{uid}"))
    };
    let (a, a_key) = make_item("论文甲", "10.5555/a", true);
    let (b, b_key) = make_item("论文乙", "10.5555/b", true);
    let (c_item, c_key) = make_item("没进原文层的论文丙", "10.5555/c", false);
    let (d, d_key) = make_item("回收站论文丁", "10.5555/d", true);
    c.execute("UPDATE items SET deleted_at = ?1 WHERE id = ?2", rusqlite::params![NOW, d]).unwrap();

    // A 引用了 B（W2）、库外论文（W999）、C（W3）、D（W4）和自己（W1）
    crate::metadata::openalex::save(
        &c,
        a,
        &crate::metadata::openalex::OpenAlexRecord {
            doi: "10.5555/a".into(),
            openalex_id: Some("W1".into()),
            refs: vec!["W2".into(), "W999".into(), "W3".into(), "W4".into(), "W1".into()],
        },
        NOW,
    )
    .unwrap();
    crate::metadata::openalex::save(
        &c,
        b,
        &crate::metadata::openalex::OpenAlexRecord { doi: "10.5555/b".into(), openalex_id: Some("W2".into()), refs: vec![] },
        NOW,
    )
    .unwrap();
    crate::metadata::openalex::save(
        &c,
        c_item,
        &crate::metadata::openalex::OpenAlexRecord { doi: "10.5555/c".into(), openalex_id: Some("W3".into()), refs: vec!["W2".into()] },
        NOW,
    )
    .unwrap();
    crate::metadata::openalex::save(
        &c,
        d,
        &crate::metadata::openalex::OpenAlexRecord { doi: "10.5555/d".into(), openalex_id: Some("W4".into()), refs: vec!["W2".into()] },
        NOW,
    )
    .unwrap();

    let g = build(&c, &studio).unwrap();
    // 只有 A → B 一条 paper 线；不给 W999、C、D 造点或画线
    let paper_edges: Vec<_> = g.edges.iter().filter(|e| e.kind == "paper").collect();
    assert_eq!(paper_edges.len(), 1, "{paper_edges:?}");
    assert!(edge(&g, &a_key, &b_key, "paper"));
    assert!(g.node(&c_key).is_none());
    assert!(g.node(&d_key).is_none());
    assert!(!g.nodes.iter().any(|n| n.key.contains("W999")));
    // B 的 cited 加一，weight = edits(1) + cited(1) = 2；A 未被引用，cited = 0
    assert_eq!((g.node(&b_key).unwrap().cited, g.node(&b_key).unwrap().weight), (1, 2));
    assert_eq!((g.node(&a_key).unwrap().cited, g.node(&a_key).unwrap().weight), (0, 1));

    // 站主把 A 的 DOI 改了、新的还没查到：旧 DOI 那篇的参考文献不画（记录留着）
    crate::edit::items_set_field(&c, &[a], "DOI", "10.5555/a-fixed").unwrap();
    let g = build(&c, &studio).unwrap();
    assert!(!g.edges.iter().any(|e| e.kind == "paper"), "{:?}", g.edges);
    assert!(crate::metadata::openalex::get(&c, a).unwrap().is_some());
}

/// 文献库删了的条目：进回收站时它的原文点藏起来、恢复后回来；永久删掉的附件留下的材料不当独立原文
#[test]
fn trashed_items_and_gone_attachments_leave_the_graph() {
    let dir = temp_dir("graph-trash");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    let item = crate::edit::item_create(&c, "book", None).unwrap();
    crate::edit::items_set_field(&c, &[item], "title", "国富论").unwrap();
    let key = format!("item:{}", c.query_row("SELECT uid FROM items WHERE id = ?1", [item], |r| r.get::<_, String>(0)).unwrap());
    let book = store::material_add(&c, &Material { kind: "full".into(), title: "国富论 正文".into(), body: "分工。".into(), ..Default::default() }, NOW).unwrap();
    c.execute("UPDATE kb_materials SET item_id = ?1 WHERE id = ?2", [item, book.id]).unwrap();
    let gone = store::material_add(&c, &Material { kind: "full".into(), title: "删掉的附件".into(), body: "还在的段落。".into(), ..Default::default() }, NOW).unwrap();
    let shows = |uid: &str| build(&c, &studio).unwrap().nodes.iter().any(|n| n.material.as_deref() == Some(uid));
    assert!(build(&c, &studio).unwrap().node(&key).is_some());
    assert!(shows(&gone.uid));

    c.execute("UPDATE items SET deleted_at = ?1 WHERE id = ?2", rusqlite::params![NOW, item]).unwrap();
    assert!(build(&c, &studio).unwrap().node(&key).is_none());
    assert!(!shows(&book.uid), "回收站里的不当独立原文");
    c.execute("UPDATE items SET deleted_at = NULL WHERE id = ?1", [item]).unwrap();
    assert!(build(&c, &studio).unwrap().node(&key).is_some(), "恢复后回来");

    c.execute("UPDATE kb_materials SET source_kind = 'attachment_gone' WHERE id = ?1", [gone.id]).unwrap();
    assert!(!shows(&gone.uid));
}

/// 在访达里挪、盯盘看见；`reset`：没开着的时候挪的
fn move_in_finder(c: &rusqlite::Connection, studio: &Studio, moves: &[(&str, &str)], reset: bool) {
    let mut scopes = Vec::new();
    for (from, to) in moves {
        std::fs::rename(studio.root.join(from), studio.root.join(to)).unwrap();
        scopes.extend([from.to_string(), to.to_string()]);
    }
    if reset { scopes = crate::studio_index::TREES.map(str::to_string).to_vec(); }
    crate::studio_index::sync(c, studio, &scopes, !reset, reset).unwrap();
}

/// 旧双链跟着走：导图、报告、演示稿、笔记、待办改了名，连着改几次，脉、阅读器都认到现在那份；名字给了别的归后来的
#[test]
fn old_names_lead_to_where_things_are_now() {
    let dir = temp_dir("graph-old-names");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    let sheet = |t: &str| format!(r#"[{{"id":"s","class":"sheet","title":"画布","rootTopic":{{"id":"r","class":"topic","title":"{t}"}}}}]"#);
    put(&studio, "Maps/旧图/content.json", &sheet("图"));
    put(&studio, "Reports/旧报告/01-绪论.md", "# 绪论\n一");
    put(&studio, "Reports/旧报告/02-方法.md", "# 方法\n二");
    put(&studio, "Notes/旧笔记.md", &format!("---\nid: {A}\nclaim: 一\n---\n"));
    put(&studio, "Notes/旧清单.md", &format!("---\nid: {B}\nform: todo\n---\n# 清单\n- [ ] 一\n"));
    put(&studio, "Decks/新稿/大纲.md", "# 新稿");
    let old = ["Maps/旧图", "Reports/旧报告", "Reports/旧报告/02-方法", "Decks/旧稿", "旧稿", "旧笔记", "Notes/旧笔记#结论"];
    put(&studio, "Notes/看.md", &format!("{}\n[[旧清单]]\n", old.map(|t| format!("[[{t}]]")).join("\n")));
    crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, true).unwrap();
    {
        let _guard = crate::notes::WriteGuard::take(&studio).unwrap();
        let mut journal = log::open(&studio).unwrap();
        log::append(&mut journal, &serde_json::from_value(serde_json::json!({ "id": "D", "at": NOW, "action": "rename", "kind": "deck", "path": "Decks/新稿", "note": "旧稿", "title": "新稿", "client": "Pith", "model": "" })).unwrap()).unwrap();
    }
    let check = |map: &str, report: &str, note: &str, form: &str| {
        let g = build(&c, &studio).unwrap();
        for to in [map, report, "Decks/新稿", note] {
            assert!(edge(&g, "Notes/看.md", to, "link"), "{to}：{:?}", g.edges);
        }
        let index = crate::note_read::index(&c, &studio).unwrap();
        let doc = crate::note_read::read(&index, &studio, "Notes/看.md").unwrap();
        let keys: Vec<_> = old.iter().map(|t| doc.links[*t].as_ref().map(|l| l.key.clone()).unwrap_or_default()).collect();
        assert_eq!(keys, [map, report, report, "Decks/新稿", "Decks/新稿", note, note]);
        assert_eq!(doc.links["旧清单"].as_ref().map(|l| l.key.as_str()), Some(form));
        assert_eq!(crate::note_read::read(&index, &studio, "Notes/旧笔记.md").unwrap().path, note, "照旧路径也打得开");
    };
    // 开着的时候改一次，没开着又改一次
    move_in_finder(&c, &studio, &[("Maps/旧图", "Maps/中图"), ("Reports/旧报告", "Reports/中报告"), ("Notes/旧笔记.md", "Notes/中笔记.md"), ("Notes/旧清单.md", "Notes/中清单.md")], false);
    check("Maps/中图", "Reports/中报告", "Notes/中笔记.md", "Notes/中清单.md");
    move_in_finder(&c, &studio, &[("Maps/中图", "Maps/新图"), ("Reports/中报告", "Reports/新报告"), ("Notes/中笔记.md", "Notes/新笔记.md"), ("Notes/中清单.md", "Notes/新清单.md")], true);
    check("Maps/新图", "Reports/新报告", "Notes/新笔记.md", "Notes/新清单.md");
    // 每次改名只记一条
    let entries = log::entries(&studio).unwrap();
    assert_eq!(entries.iter().filter(|e| e.action == "external").count(), 8, "{entries:#?}");
    assert!(entries.iter().filter(|e| e.action == "external").all(|e| !e.deleted && e.hashes.values().any(Option::is_none) && e.hashes[&e.path].is_some()));

    // 现在有这个名字的优先；它又改走了，旧名归后来的那份
    put(&studio, "Maps/旧图/content.json", &sheet("另一张"));
    crate::studio_index::sync(&c, &studio, &["Maps/旧图".into()], true, false).unwrap();
    check("Maps/旧图", "Reports/新报告", "Notes/新笔记.md", "Notes/新清单.md");
    move_in_finder(&c, &studio, &[("Maps/旧图", "Maps/又一张")], false);
    check("Maps/又一张", "Reports/新报告", "Notes/新笔记.md", "Notes/新清单.md");
    // 后来的那份没了，旧名不退回更早的
    std::fs::remove_dir_all(studio.root.join("Maps/又一张")).unwrap();
    crate::studio_index::sync(&c, &studio, &["Maps/又一张".into()], true, false).unwrap();
    let files = studio_files(&c, &studio).unwrap();
    let names = Names::new(&files).with_log(&log::entries(&studio).unwrap());
    assert_eq!((names.wiki("Maps/旧图"), names.wiki("Maps/中图")), (None, Some("Maps/新图/content.json")));
    // 报告的旧名给过一份新的，那份也没了
    put(&studio, "Reports/旧报告/01-绪论.md", "# 另一份");
    crate::studio_index::sync(&c, &studio, &["Reports".into()], true, false).unwrap();
    std::fs::remove_dir_all(studio.root.join("Reports/旧报告")).unwrap();
    crate::studio_index::sync(&c, &studio, &["Reports".into()], true, false).unwrap();
    let files = studio_files(&c, &studio).unwrap();
    let old = || Names::new(&files).with_log(&log::entries(&studio).unwrap()).wiki("Reports/旧报告");
    assert_eq!(old(), None);
    // 日志轮转掉以后也一样
    let _guard = crate::notes::WriteGuard::take(&studio).unwrap();
    for _ in 0..2 {
        let mut file = log::open(&studio).unwrap();
        std::io::Write::write_all(&mut file, format!("{}\n", serde_json::json!({ "pad": "x".repeat(5 * 1024 * 1024) })).as_bytes()).unwrap();
    }
    log::open(&studio).unwrap();
    assert!(!std::fs::read_to_string(studio.root.join(".pith/log.1.jsonl")).unwrap().contains("旧报告"), "轮转过了");
    assert_eq!(old(), None);
}

/// 没了的和新来的认不准是不是一份：不猜，照一删一建记
#[test]
fn moves_that_cannot_be_told_apart_are_not_guessed() {
    let dir = temp_dir("graph-no-guess");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    put(&studio, "Reports/甲/01.md", "# 一样的");
    put(&studio, "Reports/乙/01.md", "# 一样的");
    put(&studio, "Reports/空/01.md", "");
    put(&studio, "Reports/丙/01.md", "# 丙一");
    put(&studio, "Reports/丙/02.md", "# 丙二");
    crate::studio_index::sync(&c, &studio, &["Reports".into()], false, true).unwrap();
    move_in_finder(&c, &studio, &[("Reports/甲", "Reports/丁"), ("Reports/乙", "Reports/戊"), ("Reports/空", "Reports/己")], false);
    let entries = log::entries(&studio).unwrap();
    assert_eq!((entries.len(), entries.iter().filter(|e| e.deleted).count()), (6, 3), "{entries:#?}");
    assert!(entries.iter().all(|e| e.hashes.len() == 1));
    // 只挪走一章：旧文件夹还在，不是改名
    std::fs::create_dir_all(studio.root.join("Reports/庚")).unwrap();
    move_in_finder(&c, &studio, &[("Reports/丙/01.md", "Reports/庚/01.md")], false);
    assert_eq!(log::entries(&studio).unwrap().len(), 8);    // 仅有的一章并进早就有的报告，原来的文件夹删了：也不是改名，不管那份在不在这回要看的范围里
    for (n, scopes) in [("辛", vec!["Reports".to_string()]), ("壬", vec!["Reports/壬".into(), "Reports/庚/壬.md".into()])] {
        put(&studio, &format!("Reports/{n}/{n}.md"), &format!("# {n}"));
        crate::studio_index::sync(&c, &studio, &["Reports".into()], true, false).unwrap();
        std::fs::rename(studio.root.join(format!("Reports/{n}/{n}.md")), studio.root.join(format!("Reports/庚/{n}.md"))).unwrap();
        std::fs::remove_dir(studio.root.join(format!("Reports/{n}"))).unwrap();
        crate::studio_index::sync(&c, &studio, &scopes, true, false).unwrap();
        let files = studio_files(&c, &studio).unwrap();
        assert_eq!(Names::new(&files).with_log(&log::entries(&studio).unwrap()).wiki(&format!("Reports/{n}")), None);
    }
}

#[test]
fn address_edges_share_a_stable_node_and_read_the_latest_snapshot() {
    use crate::web::store::{NewBlock, NewPage, save};
    let dir = temp_dir("graph-address");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    let mut pages = Vec::new();
    for (url, final_url, kind) in [
        ("https://github.com/a/b", "https://x.org/a", "html"),
        ("https://x.org/b", "https://x.org/a?utm_source=home", "html"),
        ("https://x.org/b", "https://x.org/c", "html"),
        ("https://github.com/a/b/issues", "https://github.com/a/b/issues", "html"),
        ("https://x.org/a", "https://x.org/a", "search"),
        ("search://results", "https://x.org/a", "html"),
        ("https://doi.org/10.1234/book", "https://doi.org/10.1234/chapter", "html"),
    ] {
        let text = format!("材料第 {} 份", pages.len());
        let page = save(&c, &NewPage { url, final_url, kind, title: &text, sha256: &text, fetched_at: NOW,
            blocks: vec![NewBlock { role: "body".into(), text: text.clone(), ..Default::default() }], ..Default::default()
        }, None).unwrap();
        pages.push(store::plant_web(&c, page, NOW).unwrap());
    }
    put(&studio, "Notes/甲.md", "[正文](https://github.com/a/b) [W1]");
    put(&studio, "Chats/甲.md", "http://x.org/c/");
    put(&studio, "Reports/甲/02.md", "[@a]\n\nhttps://x.org/b");
    put(&studio, "Decks/甲/大纲.md", "https://x.org/a");
    put(&studio, "Notes/乙.md", "https://x.org/no\n```\nhttps://x.org/c\n```");
    crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, true).unwrap();
    let g = build(&c, &studio).unwrap();
    let key = format!("source:{}", pages[0].uid);
    let node = g.node(&key).unwrap();
    assert_eq!(node.material.as_deref(), Some(pages[2].uid.as_str()));
    assert_eq!(node.created, NOW);
    assert_eq!(node.cited, 4);
    for from in ["Notes/甲.md", "Chats/甲.md", "Reports/甲", "Decks/甲"] {
        assert!(edge(&g, from, &key, "cite"), "{from} {:?}", g.edges);
    }
    assert!(!edge(&g, "Notes/乙.md", &key, "cite"));
    let keys = source_nodes(&c).unwrap();
    for m in &pages[..3] { assert_eq!(keys[&m.id], key); }
    for m in &pages[3..] { assert_ne!(keys[&m.id], key); }
    assert_eq!(cited_materials(&c, &BTreeSet::from(["W1".into()])).unwrap()["W1"], pages[2].id);
    assert!(unlinked(&c, "https://x.org/c [W1]").unwrap().is_empty());
    let chat = crate::chat::store::create(&c, "抽样", NOW).unwrap();
    crate::chat::store::add_message(&c, &chat, "pith", &serde_json::json!({"text":"https://x.org/c"}), NOW).unwrap();
    assert_eq!(local(&c, &studio, &chat).unwrap().lit, std::slice::from_ref(&key));
    c.execute("DELETE FROM passages WHERE material_id=?1", [pages[2].id]).unwrap();
    assert_eq!(build(&c, &studio).unwrap().node(&key).unwrap().material.as_deref(), Some(pages[1].uid.as_str()));
}

#[test]
fn item_addresses_absorb_web_pages_without_bridging_book_and_chapter() {
    use crate::web::store::{NewBlock, NewPage, save};
    let dir = temp_dir("graph-item-address");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    let item = crate::edit::item_create(&c, "book", None).unwrap();
    c.execute("UPDATE items SET doi='10.1234/Book' WHERE id=?1", [item]).unwrap();
    c.execute("INSERT INTO item_fields VALUES (?1,'archiveID','2101.00001v2'),(?1,'url','https://x.org/book')", [item]).unwrap();
    let book = store::material_add(&c, &Material { kind: "full".into(), title: "书".into(), body: "一章。".into(), ..Default::default() }, NOW).unwrap();
    c.execute("UPDATE kb_materials SET item_id=?1 WHERE id=?2", [item, book.id]).unwrap();
    let mut ids = vec![book.id];
    for (url, final_url) in [
        ("https://doi.org/10.1234/book", "https://publisher.org/10.1234/book/full"),
        ("https://arxiv.org/pdf/2101.00001.pdf", "https://arxiv.org/pdf/2101.00001.pdf"),
        ("https://www.x.org/book/", "https://x.org/book"),
        ("https://doi.org/10.1234/book", "https://doi.org/10.1234/chapter"),
        ("https://doi.org/10.1234/chapter", "https://doi.org/10.1234/chapter"),
    ] {
        let page = save(&c, &NewPage { url, final_url, kind: "html", blocks: vec![NewBlock {
            text: url.into(), role: "body".into(), ..Default::default()
        }], ..Default::default() }, None).unwrap();
        ids.push(store::plant_web(&c, page, NOW).unwrap().id);
    }
    put(&studio, "Reports/书/03.md", "10.1234/BOOK");
    crate::studio_index::sync(&c, &studio, &["Reports".into()], false, false).unwrap();
    let keys = source_nodes(&c).unwrap();
    let key = &keys[&book.id];
    assert!(key.starts_with("item:"));
    for id in &ids[1..4] { assert_eq!(&keys[id], key); }
    for id in &ids[4..] { assert_ne!(&keys[id], key); }
    // 从书跳到了章：算章的
    assert_eq!(keys[&ids[4]], keys[&ids[5]]);
    assert!(edge(&build(&c, &studio).unwrap(), "Reports/书", key, "cite"));
    let missing = unlinked(&c, "arXiv:2101.00001 10.1234/book").unwrap();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0]["handle"], "P1");
    assert_eq!(missing[0]["url"], "https://x.org/book");
    assert!(unlinked(&c, "10.1234/book [P1]").unwrap().is_empty());
}

#[test]
fn shared_landing_pages_and_hubs_do_not_glue_different_sources_together() {
    use crate::web::store::{NewBlock, NewPage, save};
    let c = memory_db();
    let mut items = Vec::new();
    for url in ["https://a.org/1", "https://z.org/2"] {
        let item = crate::edit::item_create(&c, "webpage", None).unwrap();
        c.execute("INSERT INTO item_fields VALUES (?1,'url',?2),(?1,'extra','PMID: 1234' || ?1)", rusqlite::params![item, url]).unwrap();
        let m = store::material_add(&c, &Material { kind: "full".into(), title: url.into(), body: "一段。".into(), ..Default::default() }, NOW).unwrap();
        c.execute("UPDATE kb_materials SET item_id=?1 WHERE id=?2", [item, m.id]).unwrap();
        items.push((item, m.id));
    }
    let pubmed = format!("https://pubmed.ncbi.nlm.nih.gov/1234{}/", items[1].0);
    let mut ids = Vec::new();
    for (url, last) in [
        ("https://s.org/p1", "https://s.org/login"), ("https://s.org/p2", "https://s.org/login"),
        ("https://s.org/p3", "https://s.org/"), ("https://s.org/p4", "https://s.org/"),
        ("https://m.org/hub", "https://a.org/1"), ("https://m.org/hub", "https://z.org/2"),
        (&pubmed, &pubmed),
    ] {
        let page = save(&c, &NewPage { url, final_url: last, kind: "html", blocks: vec![NewBlock {
            text: format!("{url} {last} {}", ids.len()), role: "body".into(), ..Default::default()
        }], ..Default::default() }, None).unwrap();
        ids.push(store::plant_web(&c, page, NOW).unwrap().id);
    }
    let keys = source_nodes(&c).unwrap();
    let four: BTreeSet<_> = ids[..4].iter().map(|id| &keys[id]).collect();
    assert_eq!(four.len(), 4);
    assert_eq!(keys[&ids[4]], keys[&items[0].1]);
    assert_eq!(keys[&ids[5]], keys[&items[1].1]);
    assert_eq!(keys[&ids[6]], keys[&items[1].1]);
}

#[test]
fn a_map_that_hung_an_older_snapshot_still_finds_it_after_merging() {
    use crate::web::store::{NewBlock, NewPage, save};
    let c = memory_db();
    let mut mats = Vec::new();
    for text in ["旧的一段。", "新的一段。"] {
        let page = save(&c, &NewPage { url: "https://x.org/a", final_url: "https://x.org/a", title: "题", kind: "html", path: Some("Sources/Web/x.org/题.html"),
            blocks: vec![NewBlock { role: "body".into(), text: text.into(), ..Default::default() }], ..Default::default() }, None).unwrap();
        mats.push(store::plant_web(&c, page, NOW).unwrap());
    }
    // 挂的是后来那份：现在的点用最早那份的编号
    let old = format!("source:{}", mats[1].uid);
    let now = format!("source:{}", mats[0].uid);
    let hung = std::slice::from_ref(&old);
    use crate::maps::sources as maps;
    assert_eq!(maps::scope(&c, hung).unwrap(), [mats[1].id, mats[0].id]);
    assert_eq!(maps::titles(&c, hung).unwrap(), [(old.clone(), "题".to_string())]);
    let handles = ["W1".to_string(), "W2".to_string()];
    assert!(maps::refs(&c, &handles, hung).unwrap().values().all(|k| *k == old));
    assert!(maps::refs(&c, &handles, &[]).unwrap().values().all(|k| *k == now));
    // 后来进了文献库
    let item = crate::edit::item_create(&c, "webpage", None).unwrap();
    c.execute("UPDATE kb_materials SET item_id=?1 WHERE id=?2", [item, mats[0].id]).unwrap();
    c.execute("INSERT INTO item_fields VALUES (?1,'url','https://x.org/a')", [item]).unwrap();
    assert_eq!(maps::scope(&c, hung).unwrap().len(), 2);
}

#[test]
fn full_graph_at_library_scale() {
    let dir = temp_dir("graph-scale");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    let kb = crate::kb::layer::home(&c).unwrap();
    c.execute_batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<900)
        INSERT INTO web_pages(url, final_url, sha256, ext, kind, fetched_at)
        SELECT 'https://x.org/'||i, 'https://x.org/10.1234/paper'||i||'?utm_id=abc', '', 'html', 'html', '' FROM n;").unwrap();
    c.execute("INSERT INTO kb_materials(uid,kb_id,kind,title,source_kind,source_ref,created_at,tended_at)
        SELECT 'm'||id, ?1, 'web', '资料', 'web_page', id, '', '' FROM web_pages", [kb]).unwrap();
    c.execute("INSERT INTO search.studio_files(path,root,kind,title,size,mtime,hash,claim,answers)
        SELECT CASE WHEN id<=470 THEN 'Notes/' ELSE 'Reports/' END||id||'.md', ?1,
            CASE WHEN id<=470 THEN 'note' ELSE 'report' END, '',0,0,0,'','' FROM web_pages WHERE id<=510",
        [studio.root.to_string_lossy()]).unwrap();
    c.execute_batch("INSERT INTO search.studio_links SELECT path, 'url', 'doi:10.1234/paper'||rowid FROM search.studio_files").unwrap();
    let start = std::time::Instant::now();
    let sources = sources(&c).unwrap();
    let elapsed = start.elapsed();
    let g = build_sources(&c, &studio, &[], &sources).unwrap();
    eprintln!("900 份网页、470 篇笔记、40 份报告建图 {:?}，其中读取材料和归并 {elapsed:?}", start.elapsed());
    assert_eq!((g.nodes.len(), g.edges.len()), (1410, 510));
}

#[test]
fn pages_that_were_never_content_leave_the_graph_and_search_but_keep_their_numbers() {
    use crate::web::store::{NewBlock, NewPage, save};
    let dir = temp_dir("graph-blocked");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    for (n, title, text) in [(1, "正在检查您的浏览器 - reCAPTCHA", "正在检查浏览器以便让您访问 example.org"), (2, "抽样", "正在讨论浏览器怎么抽样")] {
        let url = format!("https://example.org/{n}");
        let page = save(&c, &NewPage { url: &url, final_url: &url, kind: "html", title, sha256: title,
            blocks: vec![NewBlock { role: "body".into(), text: text.into(), ..Default::default() }], ..Default::default()
        }, None).unwrap();
        store::plant_web(&c, page, NOW).unwrap();
    }
    // 正文里碰巧有那几句的正常网页、下载的 PDF 不动
    let long = format!("监测到环境异常时应立即停机。{}", "逐项检查管路和阀门。".repeat(40));
    for (n, kind, text) in [(3, "html", long.as_str()), (4, "pdf", "监测到环境异常时，应立即停机检查。")] {
        let url = format!("https://example.org/{n}");
        let page = save(&c, &NewPage { url: &url, final_url: &url, kind, title: "操作规程", sha256: text,
            blocks: vec![NewBlock { role: "body".into(), text: text.into(), ..Default::default() }], ..Default::default()
        }, None).unwrap();
        store::plant_web(&c, page, NOW).unwrap();
    }
    put(&studio, "Notes/甲.md", "[W1] [W2]");
    crate::studio_index::sync(&c, &studio, &["Notes".into()], false, false).unwrap();
    assert_eq!(build(&c, &studio).unwrap().nodes.iter().filter(|n| n.kind == "source").count(), 4);
    assert_eq!(store::retire_blocked(&c).unwrap(), 1);
    assert_eq!(store::retire_blocked(&c).unwrap(), 0);
    let g = build(&c, &studio).unwrap();
    let left: Vec<_> = g.nodes.iter().filter(|n| n.kind == "source").collect();
    assert_eq!(left.len(), 3);
    assert_eq!(left.iter().find(|n| n.title == "抽样").unwrap().cited, 1);
    assert!(left.iter().all(|n| !n.title.contains("reCAPTCHA")));
    let hits = crate::kb::index::keyword_in(&c, "浏览器", 9, None).unwrap();
    assert_eq!(hits.len(), 1);
    assert!(crate::kb::passages::get(&c, 1).unwrap().is_some());
}

#[test]
fn redirects_compare_paper_ids_by_kind_even_through_an_existing_group() {
    use crate::web::store::{NewBlock, NewPage, save};
    let c = memory_db();
    let mut n = 0;
    let mut page = |url: &str, final_url: &str| {
        n += 1;
        let text = format!("快照 {n}");
        let id = save(&c, &NewPage { url, final_url, kind: "html", sha256: &text, fetched_at: NOW,
            blocks: vec![NewBlock { text: text.clone(), role: "body".into(), ..Default::default() }], ..Default::default()
        }, None).unwrap();
        store::plant_web(&c, id, NOW).unwrap().id
    };
    let mut first = Vec::new();
    for (a, b) in [
        ("https://arxiv.org/abs/2101.00001", "https://arxiv.org/abs/2101.00002"),
        ("https://pubmed.ncbi.nlm.nih.gov/12345/", "https://pubmed.ncbi.nlm.nih.gov/12346/"),
        ("https://doi.org/10.1234/a", "https://doi.org/10.1234/b"),
        ("https://pmc.ncbi.nlm.nih.gov/articles/PMC12345/", "https://pmc.ncbi.nlm.nih.gov/articles/PMC12346/"),
    ] {
        let hub = format!("https://x.org/hub{}", first.len());
        let (one, two, redirect, via_a, via_b) = (page(a,a), page(b,b), page(a,b), page(&hub,a), page(&hub,b));
        let keys = source_nodes(&c).unwrap();
        assert_ne!(keys[&one], keys[&two], "{a}");
        assert_eq!(keys[&one], keys[&via_a]);
        assert_eq!(keys[&two], keys[&via_b]);
        assert_eq!(keys[&two], keys[&redirect]);
        first.push((a, one));
    }
    page(first[0].0, first[2].0);
    page(first[2].0, first[1].0);
    let keys = source_nodes(&c).unwrap();
    assert_eq!(keys[&first[0].1], keys[&first[2].1]);
    assert_eq!(keys[&first[1].1], keys[&first[2].1]);
}
