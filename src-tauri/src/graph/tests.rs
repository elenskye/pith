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
    put(&studio, "Notes/claude/水运.md", &format!("---\nid: {B}\nclaim: 水运扩大市场\n---\n## 结论\n水运比陆运便宜 [W{w}]。\n"));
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
            title: String::new(), client: "外部".into(), model: String::new(), deleted: false, round: None, undoes: None, hashes: BTreeMap::new(),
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
    assert_eq!(g.node(&item_key).unwrap().title, "国富论", "文献库的条目用条目的题名");
    assert_eq!(g.node(&item_key).unwrap().material.as_deref(), Some(book.uid.as_str()));

    // 双链：编号、文件名、带路径（同一对点只一条）
    assert!(edge(&g, a, b, "link"));
    assert_eq!(g.edges.iter().filter(|e| e.from == a && e.to == b).count(), 1);
    assert!(edge(&g, report, a, "link"), "报告里带路径的双链");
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
    assert_eq!(weight(report), (2, 0, 2), "日志里改过两回");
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
fn reports_and_maps_feed_the_graph_but_not_word_search() {
    let dir = temp_dir("graph-search");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    put(&studio, "Reports/r/01.md", "# 引言\n\n搬运工只在大城市有活干。\n");
    put(&studio, "Notes/x.md", "---\nid: n-20261214-0009\nclaim: 搬运工\n---\n搬运工。\n");
    crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false).unwrap();
    let hits = crate::studio_index::query(&c, &studio, "搬运工", 10).unwrap();
    assert_eq!(hits.iter().map(|h| h.kind.as_str()).collect::<Vec<_>>(), ["note"]);
    assert_eq!(crate::studio_index::query_kind(&c, &studio, "搬运工", 10, Some("report")).unwrap().len(), 1);
}
