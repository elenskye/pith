use super::*;
use crate::db::tests::{TempDir, memory_db, temp_dir};
use serde_json::json;

const A: &str = "n-20261223-0001";
const B: &str = "n-20261223-0002";

fn put(studio: &Studio, rel: &str, text: &str) {
    let p = studio.root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn open(c: &Connection, studio: &Studio, target: &str) -> Result<NoteDoc, String> {
    read(&index(c, studio)?, studio, target)
}

fn sync(c: &Connection, studio: &Studio) {
    crate::studio_index::sync(c, studio, &crate::studio_index::TREES.map(str::to_string), false, false).unwrap();
}

fn setup(name: &str) -> (TempDir, Studio, Connection) {
    let dir = temp_dir(name);
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    put(&studio, "Notes/分工.md", &format!(
        "---\nid: \"{A}\"\nclaim: \"分工受市场范围限制\"\nas_of: 2026\nconfidence: \"高\"\nsupersedes: \"{B}\"\nclient: \"codex-mcp-client\"\nmodel: \"gpt-6.2-sol\"\ncreated: \"2026-12-23T10:00+08:00\"\nupdated: \"2026-12-23T11:00+08:00\"\nlab: {{ name: 市场, params: {{ n: 3, on: true, r: 0.5 }} }}\n---\n\n# 分工\n\n见 [[{B}|旧的]]、[[水运#结论]]、[[Reports/分工报告]]、[[Maps/分工图]]、[[讲分工]]、[[没有这篇]]、[P12]。\n\n| 甲 |\n| - |\n| [[水运\\|船]] |\n"
    ));
    put(&studio, "Notes/水运.md", &format!("---\nid: {B}\nclaim: 水运扩大市场\n---\n## 结论\n便宜。\n"));
    put(&studio, "Chats/ChatGPT/2026-12-23 聊分工.md", "---\nid: c-20261223-0001\ntitle: 聊分工\nclient: codex-mcp-client\nstarted: 2026-12-20\nsaved: 2026-12-23T12:00+08:00\n---\n\n问了 [[分工]]。\n");
    put(&studio, "Chats/Pith/2026-12-23 讲分工 abc123.md", "---\nid: xabc123\nclient: pith\ntitle: 讲分工\n---\n## 你\n什么是分工？\n");
    put(&studio, "Skills/reading/SKILL.md", "---\nname: reading\ndescription: 读书\n---\n# 读书\n照 [步骤](references/steps.md)。\n");
    put(&studio, "Skills/reading/references/steps.md", "# 三步\n\n先看目录。\n");
    put(&studio, "Reports/分工报告/引言.md", "# 引言\n");
    put(&studio, "Maps/分工图/content.json", "[{\"title\":\"画布\"}]");
    sync(&c, &studio);
    (dir, studio, c)
}

fn link(kind: &str, key: &str, title: &str) -> Option<Link> {
    Some(Link { kind: kind.into(), key: key.into(), title: title.into() })
}

#[test]
fn reads_a_note_with_fields_links_and_lab() {
    let (_dir, studio, c) = setup("note-read-note");
    let d = open(&c, &studio, "Notes/分工.md").unwrap();
    assert_eq!((d.path.as_str(), d.kind, d.title.as_str()), ("Notes/分工.md", "note", "分工受市场范围限制"));
    assert_eq!((d.id.as_deref(), d.claim.as_deref(), d.confidence.as_deref(), d.as_of.as_deref()), (Some(A), Some("分工受市场范围限制"), Some("高"), Some("2026")));
    assert_eq!((d.client.as_deref(), d.model.as_deref()), (Some("ChatGPT"), Some("gpt-6.2-sol")));
    assert_eq!((d.created.as_deref(), d.updated.as_deref()), (Some("2026-12-23T10:00+08:00"), Some("2026-12-23T11:00+08:00")));
    assert_eq!(d.lab, Some(json!({ "name": "市场", "params": { "n": 3, "on": true, "r": 0.5 } })));
    assert!(d.body.trim_start().starts_with("# 分工\n"), "头部不在正文里");

    let water = link("note", "Notes/水运.md", "水运扩大市场");
    assert_eq!(d.links[B], water);
    assert_eq!(d.links["水运#结论"], water);
    assert_eq!(d.links["水运"], water, "表格里转义过的竖线：键上不留反斜杠");
    assert_eq!(d.links["Reports/分工报告"], link("report", "Reports/分工报告", "分工报告"));
    assert_eq!(d.links["Maps/分工图"], link("map", "Maps/分工图", "分工图"));
    assert_eq!(d.links["讲分工"], None, "对话的文件名带日期和编号，题名不算名字，和脉的线一样");
    assert_eq!(d.links["没有这篇"], None);

    // 取代：两头都有编号，links 里查得到是哪一篇
    assert_eq!((d.supersedes, d.superseded_by), (Some(vec![B.to_string()]), None));
    let old = open(&c, &studio, B).unwrap();
    assert_eq!((old.supersedes.as_deref(), old.superseded_by), (None, Some(vec![A.to_string()])));
    assert_eq!(old.links[A], link("note", "Notes/分工.md", "分工受市场范围限制"));
    assert_eq!((old.lab, old.confidence, old.client), (None, None, None));
}

#[test]
fn links_follow_the_graph() {
    let (_dir, studio, c) = setup("note-read-graph");
    let g = graph::build(&c, &studio).unwrap();
    let d = open(&c, &studio, A).unwrap();
    let mut keys: Vec<&str> = d.links.values().flatten().map(|l| l.key.as_str()).collect();
    keys.sort_unstable();
    keys.dedup();
    let mut edges: Vec<&str> = g.edges.iter().filter(|e| e.from == d.path && e.kind == "link").map(|e| e.to.as_str()).collect();
    edges.sort_unstable();
    assert_eq!(keys, edges);
    for l in d.links.values().flatten() {
        let node = g.node(&l.key).unwrap();
        assert_eq!((node.kind, node.title.as_str()), (l.kind.as_str(), l.title.as_str()));
    }
}

#[test]
fn escaped_pipes_in_tables_keep_a_clean_key() {
    let (_dir, studio, c) = setup("note-read-table");
    put(&studio, "Notes/表.md", "| 甲 | 乙 |\n| --- | --- |\n| [[分工\\|看这篇]] | [[没有的\\|断的]] |\n");
    let d = open(&c, &studio, "Notes/表.md").unwrap();
    assert_eq!(d.links.keys().collect::<Vec<_>>(), ["分工", "没有的"]);
    assert_eq!(d.links["分工"].as_ref().unwrap().key, "Notes/分工.md");
    assert_eq!(d.links["没有的"], None);
}

#[test]
fn reads_chats_skills_and_files_beside_them() {
    let (_dir, studio, c) = setup("note-read-kinds");
    let chat = open(&c, &studio, "Chats/ChatGPT/2026-12-23 聊分工").unwrap();
    assert_eq!((chat.kind, chat.title.as_str(), chat.client.as_deref(), chat.created.as_deref()), ("chat", "聊分工", Some("ChatGPT"), Some("2026-12-20")));
    assert_eq!(chat.links["分工"].as_ref().unwrap().key, "Notes/分工.md");
    assert_eq!(chat.claim, None);
    assert_eq!(open(&c, &studio, "2026-12-23 讲分工 abc123").unwrap().client.as_deref(), Some("Pith"));
    let skill = open(&c, &studio, "Skills/reading/SKILL.md").unwrap();
    assert_eq!((skill.kind, skill.title.as_str()), ("skill", "reading"));
    let extra = open(&c, &studio, "Skills/reading/references/steps.md").unwrap();
    assert_eq!((extra.kind, extra.title.as_str(), extra.id), ("file", "三步", None));
}

#[test]
fn finds_by_id_and_name_even_after_a_rename() {
    let (_dir, studio, c) = setup("note-read-find");
    for target in [A, "分工", "分工.md", "Notes/分工", "Notes/分工.md", "分工#依据", " 分工 "] {
        assert_eq!(open(&c, &studio, target).unwrap().path, "Notes/分工.md", "{target}");
    }
    // 文件名里有 #
    put(&studio, "Notes/C# 入门.md", "写给初学的人。");
    assert_eq!(open(&c, &studio, "Notes/C# 入门").unwrap().title, "C# 入门");

    // 改了名、索引还没跟上：编号照样找得到，旧名字找不到
    std::fs::rename(studio.root.join("Notes/分工.md"), studio.root.join("Notes/分工与市场.md")).unwrap();
    assert_eq!(open(&c, &studio, A).unwrap().path, "Notes/分工与市场.md");
    assert_eq!(open(&c, &studio, "Notes/分工.md").unwrap_err(), "找不到文件。");
    sync(&c, &studio);
    assert!(open(&c, &studio, "分工").is_err());
    assert_eq!(open(&c, &studio, "分工与市场").unwrap().id.as_deref(), Some(A));
    // 报告、导图不归阅读器
    assert!(open(&c, &studio, "Reports/分工报告").is_err());
    assert!(open(&c, &studio, "Maps/分工图").is_err());
}

#[test]
fn tolerates_missing_or_broken_heads() {
    let (_dir, studio, c) = setup("note-read-heads");
    put(&studio, "Notes/没头部.md", "就一句话。\n");
    let d = open(&c, &studio, "Notes/没头部.md").unwrap();
    assert_eq!((d.title.as_str(), d.body.as_str(), d.claim), ("没头部", "就一句话。\n", None));
    put(&studio, "Notes/没收尾.md", "---\nclaim: 甲\n正文\n");
    assert_eq!(open(&c, &studio, "Notes/没收尾.md").unwrap().body, "---\nclaim: 甲\n正文\n");
    put(&studio, "Notes/坏缩进.md", "---\na: [1\n---\n正文\n");
    assert_eq!(open(&c, &studio, "Notes/坏缩进.md").unwrap().body, "正文\n");
}

#[test]
fn stays_inside_the_studio() {
    let (dir, studio, c) = setup("note-read-inside");
    std::fs::write(dir.join("外面.md"), "外面").unwrap();
    for bad in ["", "../外面.md", "Notes/../../外面.md", "Notes/..", "/etc/hosts", "Notes\\分工.md"] {
        assert_eq!(open(&c, &studio, bad).unwrap_err(), "文件位置不对。", "{bad}");
    }
    let outside = dir.join("外面.md");
    std::os::unix::fs::symlink(&outside, studio.root.join("Notes/链接.md")).unwrap();
    std::fs::create_dir_all(dir.join("别处")).unwrap();
    std::fs::write(dir.join("别处/甲.md"), "甲").unwrap();
    std::os::unix::fs::symlink(dir.join("别处"), studio.root.join("Notes/夹")).unwrap();
    put(&studio, ".pith/藏.md", "藏");
    put(&studio, "Notes/表.txt", "不是 Markdown");
    std::fs::create_dir_all(studio.root.join("Notes/目录.md")).unwrap();
    for bad in ["Notes/链接.md", "Notes/夹/甲.md", ".pith/藏.md", "Notes/表.txt", "Notes/目录.md", outside.to_str().unwrap().trim_start_matches('/')] {
        assert_eq!(open(&c, &studio, bad).unwrap_err(), "找不到文件。", "{bad}");
    }
}

#[test]
fn refuses_oversized_files() {
    let (_dir, studio, c) = setup("note-read-size");
    put(&studio, "Notes/大.md", &"a".repeat(MAX_BYTES as usize));
    assert_eq!(open(&c, &studio, "Notes/大.md").unwrap().body.len() as u64, MAX_BYTES);
    put(&studio, "Notes/大.md", &"a".repeat(MAX_BYTES as usize + 1));
    assert_eq!(open(&c, &studio, "Notes/大.md").unwrap_err(), "文件太大。");
}

#[test]
fn forms_are_found_and_linked_but_stay_off_the_graph() {
    let (_dir, studio, c) = setup("note-read-form");
    put(&studio, "Notes/搬家.md", "---\nid: n-20261223-0009\nform: todo\ntitle: 搬家清单\n---\n## 证件\n- [ ] 问[[分工]] @2027-01-05\n");
    put(&studio, "Notes/去处.md", "见 [[搬家]]，也见[[n-20261223-0009|清单]]。\n");
    put(&studio, "Notes/写坏.md", "---\nform: 别的\nclaim: 照样是笔记\n---\n正文\n");
    sync(&c, &studio);
    let d = open(&c, &studio, "搬家").unwrap();
    assert_eq!((d.kind, d.title.as_str(), d.form.unwrap().total), ("form", "搬家清单", 1));
    assert_eq!(d.links["分工"], link("note", "Notes/分工.md", "分工受市场范围限制"));
    let from = open(&c, &studio, "去处").unwrap();
    assert_eq!(from.links["搬家"], link("form", "Notes/搬家.md", "搬家清单"));
    assert_eq!(from.links["n-20261223-0009"], from.links["搬家"]);
    assert_eq!(open(&c, &studio, "写坏").unwrap().kind, "note");

    let g = graph::build(&c, &studio).unwrap();
    assert!(g.node("Notes/去处.md").is_some() && g.node("Notes/搬家.md").is_none());
    assert!(!g.edges.iter().any(|e| e.from == "Notes/搬家.md" || e.to == "Notes/搬家.md"));
    let hits = crate::studio_index::query(&c, &studio, "证件", 5).unwrap();
    assert_eq!(hits.iter().map(|h| (h.kind.as_str(), h.title.as_str())).collect::<Vec<_>>(), [("form", "搬家清单")]);
    assert!(crate::studio_index::query_kinds(&c, &studio, "证件", 5, &["note"]).unwrap().is_empty());

    // 去掉 `form`：变回笔记，上图
    put(&studio, "Notes/搬家.md", "---\nid: n-20261223-0009\nclaim: 搬家要趁早\n---\n证件\n");
    sync(&c, &studio);
    assert!(graph::build(&c, &studio).unwrap().node("Notes/搬家.md").is_some());
}

#[test]
fn a_link_to_a_renamed_lab_still_lands() {
    let (_dir, studio, c) = setup("note-read-lab");
    let id = crate::common::new_uid().unwrap();
    put(&studio, "WonderLab/New Name/spec.json", &format!("{{\"id\":\"{id}\",\"title\":\"抽样\"}}"));
    put(&studio, ".pith/log.jsonl", &format!("{}\n", json!({ "id": "x", "at": "2026-12-23T10:00:00+08:00", "action": "rename", "kind": "lab", "path": "WonderLab/Old Name/spec.json", "note": id, "title": "抽样", "client": "Pith", "model": "" })));
    put(&studio, "Notes/引实验.md", &format!("[[WonderLab/New Name]]、[[WonderLab/Old Name|以前的]]、[[{id}|照编号]]\n"));
    put(&studio, "Notes/只写旧名.md", "[[Old Name]]\n");
    sync(&c, &studio);
    let d = open(&c, &studio, "引实验").unwrap();
    assert_eq!(d.links["WonderLab/New Name"], link("lab", "WonderLab/New Name", "抽样"));
    assert_eq!(d.links["WonderLab/Old Name"], d.links["WonderLab/New Name"]);
    assert_eq!(d.links[&id], d.links["WonderLab/New Name"]);
    assert_eq!(open(&c, &studio, "只写旧名").unwrap().links["Old Name"], d.links["WonderLab/New Name"]);
}

/// 编号只有一份才算 `sole`；写完重读，读到的不是写成的那份就不交回
#[test]
fn a_form_knows_its_copies_and_a_swapped_file_is_not_handed_back() {
    if !crate::project::undo::git_for_tests() { return; }
    let (dir, studio, c) = setup("note-read-sole");
    let form = |id: &str, q: &str| format!("---\n{id}form: survey\ntitle: 问\n---\n### {q}（文字）\n");
    put(&studio, "Notes/问.md", &form("id: n-20261223-0009\n", "备注"));
    put(&studio, "Notes/手写.md", &form("", "备注"));
    assert!(open(&c, &studio, "Notes/问.md").unwrap().sole);
    assert!(!open(&c, &studio, "Notes/手写.md").unwrap().sole);
    let fill = crate::notes::form::Fill::Answer { q: 0, label: "备注".into(), text: "话".into() };
    let seen = open(&c, &studio, "Notes/问.md").unwrap().rev;
    let rev = crate::notes::form::fill(&dir, &studio, "Notes/问.md", &seen, &fill).unwrap();
    assert_ne!(rev, seen);
    assert!(filled(open(&c, &studio, "Notes/问.md").unwrap(), &rev).is_ok());
    // 放开锁以后，原处换成了另一份
    std::fs::rename(studio.root.join("Notes/问.md"), studio.root.join("Notes/挪走.md")).unwrap();
    put(&studio, "Notes/问.md", &form("id: n-20261223-0010\n", "备注"));
    assert_eq!(filled(open(&c, &studio, "Notes/问.md").unwrap(), &rev).unwrap_err(), crate::notes::form::MOVED);
    // 访达里复制了一份：索引还没跟上也认得出
    std::fs::copy(studio.root.join("Notes/挪走.md"), studio.root.join("Notes/挪走 2.md")).unwrap();
    assert!(!open(&c, &studio, "Notes/挪走.md").unwrap().sole);
}
