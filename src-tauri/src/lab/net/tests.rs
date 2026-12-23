//! 沉淀和进脉：快照存得进、撤得掉、外面改过还在；改了名旧链接、搜索、激活、读回都对；删了点就没；坏的不拖垮索引；出处开得到。

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use serde_json::json;

use super::super::tests::SAMPLES;
use super::super::{CANVAS, Draft, Written, anchor, commands, read, write};
use super::*;
use crate::db::tests::{TempDir, temp_dir};
use crate::graph::{self, Graph};
use crate::local::Mode;
use crate::notes::{Edit, Saved};
use crate::paths::DataPaths;
use crate::pith_tools::{Client, Ctx, Origin, call};
use crate::{AppState, studio_index};

const TUNE: &str = "simpson-paradox";
const STEPS: &str = "bayes-update";
const ROUNDS: &str = "repeated-prisoner";

struct Desk {
    _dir: TempDir,
    state: AppState,
    data: PathBuf,
    studio: Studio,
}

fn desk(name: &str) -> Desk {
    let dir = temp_dir(name);
    let mut state = AppState::init(DataPaths::new(dir.join("data")));
    let studio = state.studio();
    *state.local.get_mut().unwrap() = std::sync::Arc::new(crate::local::LocalModels::new(Mode::Off, studio.llm()));
    Desk { data: state.paths.root.clone(), studio, state, _dir: dir }
}

impl Desk {
    fn lab(&self, name: &str, edit: impl FnOnce(&mut Value)) -> Written {
        let (_, spec, canvas) = SAMPLES.into_iter().find(|s| s.0 == name).unwrap();
        let mut spec: Value = serde_json::from_str(spec).unwrap();
        edit(&mut spec);
        write(&self.data, || self.studio.clone(), &Draft { name, spec: Some(&spec), canvas: Some(canvas), rev: None }, ("claude", ""), &AtomicBool::new(false))
            .unwrap_or_else(|e| panic!("{name}：{e:#?}"))
    }

    fn snap(&self, name: &str, insight: &str, values: Value, step: Option<u64>, round: Option<u64>) -> Result<Saved, LabError> {
        self.snap_at(&self.rev(name), name, insight, values, step, round)
    }

    /// 界面上开着的是 `rev` 那一份
    fn snap_at(&self, rev: &str, name: &str, insight: &str, values: Value, step: Option<u64>, round: Option<u64>) -> Result<Saved, LabError> {
        snap::save(&self.data, &self.studio, (name, rev), insight, &values, (step, round), &self.state.local())
    }

    fn rev(&self, name: &str) -> String {
        super::super::Pair::load(&self.studio, name).unwrap().rev(&self.studio, name)
    }

    fn snaps(&self, name: &str) -> Vec<snap::Snapshot> {
        let text = self.text(&format!("WonderLab/{name}/spec.json"));
        snap::of(&self.studio, name).unwrap_or_else(|e| panic!("{e:?}：{:?}", spec::parse(&text).err()))
    }

    fn put(&self, rel: &str, text: &str) {
        let path = self.studio.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn text(&self, rel: &str) -> String {
        fs::read_to_string(self.studio.root.join(rel)).unwrap()
    }

    /// 盯盘做的那一步
    fn sync(&self, scopes: &[&str], reset: bool) {
        let scopes: Vec<_> = scopes.iter().map(|s| s.to_string()).collect();
        self.state.with_db(|c| studio_index::sync(c, &self.studio, &scopes, true, reset)).unwrap();
    }

    fn graph(&self) -> Graph {
        self.state.with_db(|c| graph::build(c, &self.studio)).unwrap()
    }

    fn found(&self, q: &str) -> Vec<String> {
        self.state.with_db(|c| studio_index::query(c, &self.studio, q, 10)).unwrap().into_iter().filter(|h| h.kind == "lab").map(|h| h.key).collect()
    }

    fn tool(&self, name: &str, args: Value) -> Result<crate::pith_tools::Out, crate::pith_tools::ToolError> {
        call(name, &args, &Ctx::outside(&self.state, Client::new("claude-ai"), Origin::Local))
    }
}

fn edge(g: &Graph, from: &str, to: &str, kind: &str) -> bool {
    g.edges.iter().any(|e| e.from == from && e.to == to && e.kind == kind)
}

fn git() -> bool {
    crate::project::undo::git_for_tests()
}

#[test]
fn a_snapshot_is_a_note_and_leaves_with_it() {
    if !git() { return; }
    let desk = desk("lab-snap");
    let lab = desk.lab(TUNE, |_| {});
    let saved = desk.snap(TUNE, "占比一样\n就不反", json!({ "aEasy": 0.5, "bEasy": 0.5 }), Some(0), Some(0)).unwrap();
    let text = desk.text(&saved.path);
    let head = notes::markdown::yaml(notes::markdown::split_head(&text).unwrap().0).unwrap();
    assert_eq!((head["claim"].as_str(), head["confidence"].as_str(), head["client"].as_str(), head["model"].as_str()), (Some("占比一样 就不反"), Some("中"), Some("pith"), Some("")));
    assert_eq!(notes::markdown::mapping(&head["lab"]).unwrap(), json!({ "id": lab.id, "values": { "aEasy": 0.5, "bEasy": 0.5, "edge": 0.1 } }));
    assert!(text.contains(&format!("## 结论\n\n占比一样 就不反\n\n## 依据\n\n实验 [[{}|辛普森悖论]]：甲报容易系的占比 0.5，乙报容易系的占比 0.5，甲在每个系的优势 0.1。", lab.id)), "{text}");
    let rows = desk.snaps(TUNE);
    assert_eq!((rows.len(), rows[0].note.as_str(), rows[0].path.as_str(), rows[0].claim.as_str(), rows[0].step, rows[0].round), (1, saved.id.as_str(), saved.path.as_str(), "占比一样 就不反", None, None));
    assert_eq!(json!(rows[0])["values"], json!({ "aEasy": 0.5, "bEasy": 0.5, "edge": 0.1 }));

    // 撤掉笔记，快照跟着没
    let row = notes::log_list(&desk.studio, 1).unwrap().remove(0);
    assert!(notes::log_undo(&desk.data, &desk.studio, &row.entry.id).unwrap());
    assert!(desk.snaps(TUNE).is_empty());
    assert!(!desk.graph().edges.iter().any(|e| e.to == "WonderLab/simpson-paradox"));
}

#[test]
fn steps_and_rounds_are_kept_and_bad_ones_refused() {
    let desk = desk("lab-snap-kinds");
    desk.lab(STEPS, |_| {});
    desk.lab(ROUNDS, |_| {});
    let step = desk.snap(STEPS, "先看先验", json!({}), Some(3), Some(7)).unwrap();
    assert!(desk.text(&step.path).contains("，第 4 步。"));
    let round = desk.snap(ROUNDS, "报复要快", json!({ "me": "tft" }), Some(1), Some(12)).unwrap();
    assert!(desk.text(&round.path).contains("，第 12 轮。") && !desk.text(&round.path).contains("tft，"), "选项写给人看的名字");
    assert_eq!((desk.snaps(STEPS)[0].step, desk.snaps(STEPS)[0].round), (Some(3), None));
    assert_eq!((desk.snaps(ROUNDS)[0].step, desk.snaps(ROUNDS)[0].round), (None, Some(12)));

    let refused = |name: &str, insight: &str, values: Value, step, round| match desk.snap(name, insight, values, step, round) {
        Err(LabError::Invalid(e)) => e,
        other => panic!("{other:?}"),
    };
    assert!(!refused(STEPS, "  ", json!({}), None, None).is_empty());
    assert!(!refused(STEPS, &"长".repeat(2000), json!({}), None, None).is_empty());
    for (name, values, step, round) in [(STEPS, json!({ "nobody": 1 }), None, None), (STEPS, json!({ "prior": "x" }), None, None), (STEPS, json!({}), Some(99), None), (ROUNDS, json!({}), None, Some(9999)), (STEPS, json!([]), None, None)] {
        assert!(matches!(desk.snap(name, "心得", values, step, round), Err(LabError::Stale)));
    }
    assert_eq!((desk.snaps(STEPS).len(), desk.snaps(ROUNDS).len()), (1, 1));

    // 声明改了：没了的参数不带，步夹进范围
    let path = desk.studio.lab().join(STEPS).join("spec.json");
    let mut spec: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    spec["steps"].as_array_mut().unwrap().truncate(3);
    spec["params"][0]["max"] = json!(0.15);
    spec["params"][0]["min"] = json!(0.05);
    spec["params"][0]["default"] = json!(0.1);
    spec["invariants"] = (0..3).map(|step| json!({ "rule": format!("第 {step} 步算得出"), "cases": [{ "step": step, "path": "possible", "op": "eq", "value": true }] })).collect();
    for step in spec["steps"].as_array_mut().unwrap() { step.as_object_mut().unwrap().remove("values"); }
    fs::write(&path, spec.to_string()).unwrap();
    let rows = desk.snaps(STEPS);
    assert_eq!((rows[0].step, json!(rows[0])["values"]["prior"].clone()), (Some(2), json!(0.1)));
    fs::write(&path, "{").unwrap();
    assert!(matches!(snap::of(&desk.studio, STEPS), Err(LabError::Invalid(_))));
}

/// 外面用 `pith_save_note` 改、合并、改名、被取代都带着 `lab`；自己写的不认
#[test]
fn the_lab_field_survives_outside_edits_and_cannot_be_forged() {
    let desk = desk("lab-snap-edits");
    let lab = desk.lab(TUNE, |_| {});
    let first = desk.snap(TUNE, "占比一样就不反", json!({ "aEasy": 0.5, "bEasy": 0.5 }), None, None).unwrap();
    let local = desk.state.local();
    let note = |claim: &str, more: &str| format!("---\nclaim: {claim}\nconfidence: 高\n{more}---\n## 结论\n{claim}\n## 依据\n试过。");
    let forged = "lab: {\"id\": \"0123456789abcdef0123456789abcdef\", \"values\": {}}\n";
    let edited = notes::store(&desk.data, &desk.studio, Edit::Save(Some(&first.id)), &note("占比一样，合计就不反过来", forged), "claude", "", &local).unwrap();
    assert_ne!(edited.path, first.path);
    let rows = desk.snaps(TUNE);
    assert_eq!((rows.len(), rows[0].claim.as_str(), rows[0].path.as_str()), (1, "占比一样，合计就不反过来", edited.path.as_str()));
    assert_eq!(json!(rows[0])["values"]["aEasy"], 0.5);

    // 伪造的不认；和它合并，留下的那篇有就有、没有就没有
    let own = format!("lab: {}\n", json!({ "id": lab.id, "values": {} }));
    let fake = notes::store(&desk.data, &desk.studio, Edit::Save(None), &note("另一件事", &own), "claude", "", &local).unwrap();
    assert!(!desk.text(&fake.path).contains("lab:"));
    assert_eq!(desk.snaps(TUNE).len(), 1);
    notes::store(&desk.data, &desk.studio, Edit::Merge { keep: &first.id, drop: &fake.id }, &note("合成一篇", ""), "claude", "", &local).unwrap();
    assert_eq!(desk.snaps(TUNE)[0].claim, "合成一篇");

    // 被新的一篇取代：旧的那篇头部重写过，这一段还读得出
    let newer = note("换个说法", &format!("supersedes: {}\n", first.id));
    notes::store(&desk.data, &desk.studio, Edit::Save(None), &newer, "claude", "", &local).unwrap();
    assert_eq!(json!(desk.snaps(TUNE)[0])["values"], json!({ "aEasy": 0.5, "bEasy": 0.5, "edge": 0.1 }));
}

#[test]
fn a_renamed_lab_keeps_its_links_and_is_found_and_read() {
    let desk = desk("lab-net-rename");
    desk.lab(TUNE, |_| {});
    let saved = desk.snap(TUNE, "占比一样就不反", json!({}), None, None).unwrap();
    desk.put("Notes/a.md", "---\nid: n-20261201-0001\nclaim: 看过这个实验\n---\n见 [[WonderLab/simpson-paradox]]。");
    desk.put("Notes/b.md", "---\nid: n-20261201-0002\nclaim: 只写名字\n---\n见 [[simpson-paradox]]。");
    desk.sync(&["Notes"], false);
    let linked = |to: &str| {
        let g = desk.graph();
        assert_eq!(g.nodes.iter().filter(|n| n.kind == "lab").map(|n| (n.key.as_str(), n.title.as_str())).collect::<Vec<_>>(), [(to, "辛普森悖论")]);
        for from in [saved.path.as_str(), "Notes/a.md", "Notes/b.md"] {
            assert!(edge(&g, from, to, "link"), "{from} → {to}：{:?}", g.edges);
        }
        assert_eq!(g.edges.iter().filter(|e| e.from == saved.path && e.to == to).count(), 1);
        assert_eq!(desk.found("每个分组里都占优"), [to]);
    };
    linked("WonderLab/simpson-paradox");

    // App 里改名当场就对；只差大小写也只剩一个
    commands::rename(&desk.data, &desk.studio, TUNE, "Second Name").unwrap();
    linked("WonderLab/Second Name");
    commands::rename(&desk.data, &desk.studio, "Second Name", "second name").unwrap();
    linked("WonderLab/second name");
    // 访达里改名，盯盘看见
    fs::rename(desk.studio.lab().join("second name"), desk.studio.lab().join("Third")).unwrap();
    desk.sync(&["WonderLab/second name", "WonderLab/Third"], false);
    linked("WonderLab/Third");
    // Pith 没开着时改的，开起来整个对一遍
    fs::rename(desk.studio.lab().join("Third"), desk.studio.lab().join("Fourth")).unwrap();
    desk.sync(&studio_index::TREES, true);
    linked("WonderLab/Fourth");
    assert_eq!(desk.snaps("Fourth").len(), 1);

    // 搜索、激活给的读取目标，旧名、现名都读得回
    let search = desk.tool("pith_search", json!({ "q": "辛普森悖论", "kinds": ["lab"] })).unwrap();
    assert_eq!((search.data["hits"][0]["kind"].as_str(), search.data["hits"][0]["target"].as_str(), search.data["hits"][0]["tool"].as_str()), (Some("lab"), Some("WonderLab/Fourth"), Some("pith_read")));
    let active = desk.tool("pith_activate", json!({ "q": "辛普森悖论" })).unwrap();
    assert!(active.data["hits"].as_array().unwrap().iter().any(|h| h["kind"] == "lab" && h["target"] == "WonderLab/Fourth"), "{}", active.data);
    for target in ["WonderLab/Fourth", "WonderLab/Fourth/spec.json", "WonderLab/Third", "WonderLab/simpson-paradox", "WonderLab/Second Name/"] {
        let read = desk.tool("pith_read", json!({ "target": target })).unwrap();
        let text = read.data["content"].as_str().unwrap();
        assert_eq!(read.data["path"], "WonderLab/Fourth/spec.json");
        for part in ["# 辛普森悖论", "目标：", "## 参数", "- 甲报容易系的占比：0 到 1", "## 预设", "全反过来", "## 假设", "## 快照", &saved.id, "pith_lab_read"] {
            assert!(text.contains(part), "没有「{part}」：\n{text}");
        }
        assert!(!text.contains("\"params\""));
    }
    for (target, kind) in [("WonderLab/nobody", "not_found"), ("WonderLab/Fourth/canvas.js", "invalid_args")] {
        assert_eq!(desk.tool("pith_read", json!({ "target": target })).err().unwrap().kind, kind);
    }

    let id = desk.lab_id("Fourth");
    assert_eq!(desk.tool("pith_read", json!({ "target": id })).unwrap().data["path"], "WonderLab/Fourth/spec.json");

    // 旧名字下有了新的：旧双链归新的，快照仍按编号认，只连原来那个
    let other = desk.lab(TUNE, |s| s["title"] = json!("另一个"));
    assert_ne!(other.id, desk.lab_id("Fourth"));
    let g = desk.graph();
    assert!(edge(&g, "Notes/a.md", "WonderLab/simpson-paradox", "link") && edge(&g, &saved.path, "WonderLab/Fourth", "link"));
    assert_eq!(g.edges.iter().filter(|e| e.from == saved.path).count(), 1, "{:?}", g.edges);
    let index = desk.state.with_db(|c| crate::note_read::index(c, &desk.studio)).unwrap();
    let doc = crate::note_read::read(&index, &desk.studio, &saved.path).unwrap();
    assert_eq!(doc.links.values().flatten().map(|l| l.key.as_str()).collect::<Vec<_>>(), ["WonderLab/Fourth"]);
}

impl Desk {
    fn lab_id(&self, name: &str) -> String {
        super::super::list(&self.studio).unwrap().into_iter().find(|l| l.name == name).unwrap().id
    }
}

#[test]
fn a_deleted_or_undone_lab_leaves_the_net_but_not_its_notes() {
    if !git() { return; }
    let desk = desk("lab-net-gone");
    let done = desk.lab(TUNE, |_| {});
    let saved = desk.snap(TUNE, "占比一样就不反", json!({}), None, None).unwrap();
    let gone = || {
        let g = desk.graph();
        assert!(!g.nodes.iter().any(|n| n.kind == "lab") && desk.found("辛普森悖论").is_empty());
        assert!(g.node(&saved.path).is_some() && !g.edges.iter().any(|e| e.from == saved.path));
    };
    assert!(edge(&desk.graph(), &saved.path, "WonderLab/simpson-paradox", "link"));
    assert!(notes::log_undo(&desk.data, &desk.studio, done.log_id.as_deref().unwrap()).unwrap());
    gone();
    desk.lab(TUNE, |_| {});
    assert_eq!(desk.found("辛普森悖论").len(), 1);
    commands::remove(&desk.data, &desk.studio, TUNE).unwrap();
    gone();
    // 访达里删的
    desk.lab(TUNE, |_| {});
    fs::remove_dir_all(desk.studio.lab().join(TUNE)).unwrap();
    desk.sync(&["WonderLab/simpson-paradox"], false);
    gone();
}

#[test]
fn only_the_words_of_a_spec_are_indexed_and_broken_ones_do_no_harm() {
    let desk = desk("lab-net-words");
    let lab = desk.lab(TUNE, |s| s["presets"][0]["label"] = json!("独一份的预设名"));
    desk.put("WonderLab/broken/spec.json", "{");
    desk.put("WonderLab/list/spec.json", "[]");
    desk.put("WonderLab/huge/spec.json", &format!("{{\"title\":\"{}\"}}", "大".repeat(spec::SPEC_BYTES)));
    desk.put("WonderLab/odd/spec.json", r#"{"title":"没过检查的","goal":7,"params":"x","anchor":[{"page":1},3]}"#);
    desk.put("WonderLab/odd/deep/spec.json", r#"{"title":"藏在里面的"}"#);
    desk.put("WonderLab/中文/spec.json", r#"{"title":"名字不合规"}"#);
    desk.put("Notes/a.md", "---\nid: n-20261201-0001\nclaim: 照常进索引\n---\n正文");
    desk.sync(&studio_index::TREES, true);
    let rows: Vec<(String, String, Option<String>)> = desk.state.with_db(|c| {
        let mut st = c.prepare("SELECT path, title, note FROM search.studio_files WHERE kind = 'lab' ORDER BY path").map_err(crate::common::err)?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(crate::common::err)?.collect::<Result<_, _>>().map_err(crate::common::err)
    }).unwrap();
    assert_eq!(rows, [("WonderLab/odd/spec.json".into(), "没过检查的".into(), None), ("WonderLab/simpson-paradox/spec.json".into(), "辛普森悖论".into(), Some(lab.id.clone()))]);
    assert_eq!(desk.found("独一份的预设名"), ["WonderLab/simpson-paradox"]);
    assert_eq!(desk.found("simpson"), ["WonderLab/simpson-paradox"], "文件夹名也找得到");
    // 代码、参数编号、编号不在里面
    let canvas = desk.text(&format!("WonderLab/{TUNE}/{CANVAS}"));
    assert!(canvas.contains("compute"));
    for q in ["compute", "aEasy", "invariants", &lab.id] {
        assert!(desk.found(q).is_empty(), "{q}");
    }
    assert!(desk.state.with_db(|c| studio_index::query(c, &desk.studio, "照常进索引", 10)).unwrap().len() == 1);
    // 改坏了：留着上一次好的，不当成删掉
    fs::write(desk.studio.lab().join(TUNE).join("spec.json"), "{\"title\":").unwrap();
    desk.sync(&["WonderLab/simpson-paradox"], false);
    assert_eq!(desk.found("独一份的预设名"), ["WonderLab/simpson-paradox"]);
}

#[test]
fn anchors_reach_the_source_on_the_net_and_in_the_reader() {
    use crate::kb::store::{self, Material};
    const NOW: &str = "2026-12-14T00:00:00Z";
    let desk = desk("lab-net-anchor");
    let pdf = desk.studio.library().join("a1/文.pdf");
    desk.put("Library/a1/文.pdf", "%PDF-1.4");
    let (book, scan) = desk.state.with_db(|c| {
        let sha = "aa".repeat(32);
        c.execute_batch(&format!(
            "INSERT INTO items (id, uid, item_type, title, source, created_at, updated_at) VALUES (1, 'I1', 'journalArticle', '论文', 'manual', 't', 't');
             INSERT INTO files (sha256, size, ext, created_at) VALUES ('{sha}', 8, 'pdf', 't');
             INSERT INTO attachments (id, uid, item_id, kind, sha256, status, path, content_type, created_at, updated_at) VALUES
               (10, 'A10', 1, 'stored', '{sha}', 'ok', 'Library/a1/文.pdf', 'application/pdf', 't', 't'),
               (12, 'A12', 1, 'stored', NULL, 'missing', NULL, 'application/pdf', 't', 't');"
        )).unwrap();
        let book = store::material_add(c, &Material { kind: "full".into(), title: "国富论".into(), body: "分工受市场范围的限制。".into(), ..Default::default() }, NOW)?;
        let scan = store::material_add(c, &Material { kind: "full".into(), title: "论文".into(), body: "第一段的原话。".into(), source_kind: Some("attachment".into()), source_ref: Some("10".into()), ..Default::default() }, NOW)?;
        c.execute("INSERT INTO passages (material_id, seq, text, attachment_id, pdf_page) VALUES (?1, 0, '第一段的原话。', 10, 3)", [scan.id]).unwrap();
        Ok((book, scan))
    }).unwrap();
    let first = |id: i64| desk.state.with_db(|c| c.query_row("SELECT MIN(id) FROM passages WHERE material_id = ?1", [id], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap();
    let (p, q) = (first(book.id), first(scan.id));
    desk.put("Notes/x.md", "---\nid: n-20261201-0001\nclaim: 一篇笔记\n---\n正文");
    desk.lab(TUNE, |s| s["anchor"] = json!([
        { "ref": format!("P{p}"), "quote": "分工受市场范围的限制" },
        { "ref": format!("P{q}") },
        { "attachment": 10, "page": 3, "quote": "第一段 的原话" },
        { "attachment": 10, "page": 9 },
        { "ref": "[[n-20261201-0001#依据]]" },
        { "attachment": 12, "page": 1 },
        { "file": 99, "page": 1 },
        { "ref": "P999999" },
        { "ref": "[[没有这篇]]" },
    ]));
    desk.sync(&["Notes"], false);
    let g = desk.graph();
    let lab = "WonderLab/simpson-paradox";
    assert!(edge(&g, lab, &format!("source:{}", book.uid), "cite"), "{:?}", g.edges);
    let paper = g.nodes.iter().find(|n| n.kind == "source" && n.title == "论文").unwrap();
    assert!(edge(&g, lab, &paper.key, "cite"));
    assert!(edge(&g, lab, "Notes/x.md", "link"));
    assert_eq!(g.edges.iter().filter(|e| e.from == lab).count(), 3, "同一对只一条，不在的不画");
    assert_eq!(desk.found("分工受市场范围"), [lab], "引的原话搜得到");

    let spec = snap::opened(&desk.studio, TUNE, &desk.rev(TUNE)).unwrap();
    let spot = |i: usize| anchor::find(&desk.state, &desk.studio, &spec.anchor[i]).map(|s| json!(s));
    assert_eq!(spot(0).unwrap(), json!({ "kind": "material", "material": book.uid, "passage": p, "book": null }));
    assert_eq!(spot(1).unwrap(), json!({ "kind": "attachment", "attachment": 10, "page": 3, "passage": q }));
    assert_eq!(spot(2).unwrap(), json!({ "kind": "attachment", "attachment": 10, "page": 3, "passage": q }));
    assert_eq!(spot(3).unwrap(), json!({ "kind": "attachment", "attachment": 10, "page": 9, "passage": null }));
    assert_eq!(spot(4).unwrap(), json!({ "kind": "note", "note": "n-20261201-0001", "path": "Notes/x.md", "heading": "依据" }));
    assert_eq!([5, 6, 7, 8].map(|i| spot(i).unwrap_err()), ["这份 PDF 不在了。", "这份 PDF 不在了。", "这一段原文不在了。", "这篇笔记不在了。"]);
    // 主库正忙着，笔记照样开得到
    desk.state.with_db(|_| spot(4)).unwrap();
    // PDF 没了、切好的字还在：落到原文面板
    fs::remove_file(pdf).unwrap();
    assert_eq!(spot(1).unwrap()["kind"], "material");
    assert!(spot(2).is_err());
}

/// 手写的没有编号：第一次存快照时补上
#[test]
fn a_hand_written_lab_gets_an_id_with_its_first_snapshot() {
    let desk = desk("lab-snap-hand");
    let (_, spec, canvas) = SAMPLES[0];
    desk.put("WonderLab/hand/spec.json", spec);
    desk.put("WonderLab/hand/canvas.js", canvas);
    assert!(desk.snaps("hand").is_empty());
    let saved = desk.snap("hand", "占比一样就不反", json!({}), None, None).unwrap();
    assert_eq!(desk.snaps("hand").len(), 1);
    assert!(!desk.lab_id("hand").is_empty());
    assert!(edge(&desk.graph(), &saved.path, "WonderLab/hand", "link"));
    assert!(read(&desk.data, &desk.studio, "hand", &AtomicBool::new(false)).unwrap().report.unwrap().problems.is_empty());
}

/// 开着的时候外面换了算法、调了出处：参数一样也不存、不跳，换成新的一份再来
#[test]
fn a_lab_changed_under_the_page_takes_no_snapshot_and_no_jump() {
    let desk = desk("lab-snap-stale");
    desk.lab(TUNE, |_| {});
    let seen = desk.rev(TUNE);
    let path = desk.studio.lab().join(TUNE).join(CANVAS);
    fs::write(&path, format!("{}\n// 换了算法", fs::read_to_string(&path).unwrap())).unwrap();
    assert!(matches!(desk.snap_at(&seen, TUNE, "旧的心得", json!({}), None, None), Err(LabError::Stale)));
    assert!(matches!(snap::opened(&desk.studio, TUNE, &seen), Err(LabError::Stale)));
    assert!(desk.snaps(TUNE).is_empty());
    desk.snap(TUNE, "新的心得", json!({}), None, None).unwrap();
    assert_eq!(desk.snaps(TUNE).len(), 1);
}

/// 停在盖住参数的那一步：读回的和笔记正文一样，写真正生效的
#[test]
fn a_snapshot_reads_back_with_the_values_that_ran() {
    let desk = desk("lab-snap-shown");
    desk.lab(STEPS, |_| {});
    let saved = desk.snap(STEPS, "先验很小", json!({}), Some(3), None).unwrap();
    let text = desk.text(&saved.path);
    let shown = text.split_once("]]：").unwrap().1.split_once('。').unwrap().0;
    let spec = snap::opened(&desk.studio, STEPS, &desk.rev(STEPS)).unwrap();
    assert_ne!(shown, spec.say(&spec.defaults(), Some(3), None), "这一步盖住了参数");
    let page = page(&desk.studio, STEPS).unwrap();
    assert!(page.contains(&format!("先验很小（{shown}）")), "{page}");
}
