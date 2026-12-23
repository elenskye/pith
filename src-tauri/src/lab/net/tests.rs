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

    /// 盯盘做的那一步；`reset`：刚打开，整个对一遍（参数照 `studio_watch`）
    fn sync(&self, scopes: &[&str], reset: bool) {
        let scopes: Vec<_> = scopes.iter().map(|s| s.to_string()).collect();
        self.state.with_db(|c| studio_index::sync(c, &self.studio, &scopes, !reset, reset)).unwrap();
    }

    fn rename(&self, name: &str, to: &str) {
        let mark = super::super::list(&self.studio).unwrap().into_iter().find(|l| l.name == name).unwrap().mark;
        commands::rename(&self.data, &self.studio, name, to, &mark).unwrap();
    }

    fn remove(&self, name: &str) {
        let mark = super::super::list(&self.studio).unwrap().into_iter().find(|l| l.name == name).unwrap().mark;
        commands::remove(&self.data, &self.studio, name, &mark).unwrap();
    }

    fn doc(&self, target: &str) -> crate::note_read::NoteDoc {
        let index = self.state.with_db(|c| crate::note_read::index(c, &self.studio)).unwrap();
        crate::note_read::read(&index, &self.studio, target).unwrap()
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
    desk.rename(TUNE, "Second Name");
    linked("WonderLab/Second Name");
    desk.rename("Second Name", "second name");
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
    desk.remove(TUNE);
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
    // 改坏了：点还在、编号照旧，旧的字搜不到；修好了又回来
    let good = desk.text("WonderLab/simpson-paradox/spec.json");
    let path = desk.studio.lab().join(TUNE).join("spec.json");
    let huge = format!("{{\"title\":\"{}\"}}", "大".repeat(spec::SPEC_BYTES));
    for bad in [b"{\"title\":".as_slice(), huge.as_bytes(), b"\xff\xfe{"] {
        fs::write(&path, bad).unwrap();
        desk.sync(&["WonderLab/simpson-paradox"], false);
        assert!(desk.found("独一份的预设名").is_empty() && desk.found("辛普森悖论").is_empty());
        assert_eq!(desk.found("simpson"), ["WonderLab/simpson-paradox"]);
        let row = desk.state.with_db(|c| c.query_row("SELECT title, note FROM search.studio_files WHERE path = 'WonderLab/simpson-paradox/spec.json'", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(crate::common::err)).unwrap();
        assert_eq!(row, (TUNE.to_string(), lab.id.clone()));
        assert!(desk.graph().node("WonderLab/simpson-paradox").is_some());
        fs::write(&path, &good).unwrap();
        desk.sync(&["WonderLab/simpson-paradox"], false);
        assert_eq!(desk.found("独一份的预设名"), ["WonderLab/simpson-paradox"]);
    }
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
    assert_eq!(spot(4).unwrap(), json!({ "kind": "note", "note": "n-20261201-0001", "path": "Notes/x.md", "heading": "依据", "quote": null }));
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

/// 设置里撤了改名、删除：脉、快照、旧双链都回到原来
#[test]
fn undoing_a_rename_or_a_delete_restores_the_net() {
    if !git() { return; }
    let desk = desk("lab-net-undo");
    desk.lab(TUNE, |_| {});
    let saved = desk.snap(TUNE, "占比一样就不反", json!({}), None, None).unwrap();
    let undo = || {
        let row = notes::log_list(&desk.studio, 1).unwrap().remove(0);
        assert!(row.can_undo, "{row:?}");
        assert!(notes::log_undo(&desk.data, &desk.studio, &row.entry.id).unwrap());
    };
    let here = || {
        assert!(edge(&desk.graph(), &saved.path, "WonderLab/simpson-paradox", "link"));
        assert_eq!(desk.found("辛普森悖论"), ["WonderLab/simpson-paradox"]);
        assert_eq!(desk.snaps(TUNE).len(), 1);
        // 盯盘再看一遍也不记成外部的改动
        let logged = notes::log_list(&desk.studio, 99).unwrap().len();
        desk.sync(&["WonderLab"], false);
        assert_eq!(notes::log_list(&desk.studio, 99).unwrap().len(), logged);
    };
    desk.rename(TUNE, "Other");
    undo();
    here();
    desk.remove(TUNE);
    assert!(desk.graph().nodes.iter().all(|n| n.kind != "lab"));
    undo();
    here();
}

/// 访达里复制的：先在的那份留着编号，新来的换一个，别的字节不动
#[test]
fn a_copied_lab_gets_its_own_id() {
    let desk = desk("lab-net-twins");
    let id = desk.lab(TUNE, |_| {}).id;
    let saved = desk.snap(TUNE, "占比一样就不反", json!({}), None, None).unwrap();
    let copy = |from: &str, to: &str| for file in [check::SPEC, CANVAS] {
        desk.put(&format!("WonderLab/{to}/{file}"), &desk.text(&format!("WonderLab/{from}/{file}")));
    };
    // 盯盘的那两步
    let watch = |reset: bool| {
        let _guard = notes::WriteGuard::take(&desk.studio).unwrap();
        desk.state.with_db(|c| super::super::twins::part_ways(&desk.data, c, &desk.studio)).unwrap();
        desk.sync(&["WonderLab"], reset);
    };
    let old = desk.text(&format!("WonderLab/{TUNE}/spec.json"));
    // 路径在前也抢不走编号
    copy(TUNE, "A Copy");
    watch(false);
    let new = desk.lab_id("A Copy");
    assert!(crate::common::is_uid(&new) && new != id);
    assert_eq!(desk.lab_id(TUNE), id);
    assert_eq!(desk.text("WonderLab/A Copy/spec.json"), old.replace(&id, &new));
    assert_eq!(desk.text(&format!("WonderLab/{TUNE}/spec.json")), old);
    assert_eq!((desk.snaps(TUNE).len(), desk.snaps("A Copy").len()), (1, 0));
    let g = desk.graph();
    assert_eq!(g.edges.iter().filter(|e| e.from == saved.path).map(|e| e.to.as_str()).collect::<Vec<_>>(), [format!("WonderLab/{TUNE}")]);
    assert_eq!(g.nodes.iter().filter(|n| n.kind == "lab").count(), 2);
    // 再来一遍不动
    let logged = notes::log_list(&desk.studio, 99).unwrap().len();
    watch(false);
    assert_eq!((desk.lab_id("A Copy"), notes::log_list(&desk.studio, 99).unwrap().len()), (new, logged));

    // 改名只剩一份，编号跟着走
    fs::rename(desk.studio.lab().join(TUNE), desk.studio.lab().join("Moved")).unwrap();
    watch(false);
    assert_eq!(desk.lab_id("Moved"), id);
    // 关着 App 改了名又复制，两份都没见过：先建的那个文件夹是原件，路径在前也抢不走
    fs::rename(desk.studio.lab().join("Moved"), desk.studio.lab().join("M2")).unwrap();
    copy("M2", "M1");
    watch(true);
    assert_eq!(desk.lab_id("M2"), id);
    assert_ne!(desk.lab_id("M1"), id);
    // 复制进比原件还早的空文件夹，也不算原件
    let old = desk.studio.lab().join("Early");
    fs::create_dir(&old).unwrap();
    fs::create_dir(desk.studio.lab().join("Late")).unwrap();
    for file in [check::SPEC, CANVAS] { fs::rename(desk.studio.lab().join("M2").join(file), desk.studio.lab().join("Late").join(file)).unwrap(); }
    fs::remove_dir(desk.studio.lab().join("M2")).unwrap();
    copy("Late", "Early");
    watch(true);
    assert_eq!(desk.lab_id("Late"), id);
    assert_ne!(desk.lab_id("Early"), id);
}

/// 换号没成：副本先不记编号，下回还是换它；换号那条撤不了；副本已经换成别的编号的不碰
#[test]
fn a_copy_that_was_not_renumbered_never_becomes_the_original() {
    if !git() { return; }
    let desk = desk("lab-net-twins-fail");
    let id = desk.lab(TUNE, |_| {}).id;
    let old = desk.text(&format!("WonderLab/{TUNE}/spec.json"));
    let canvas = desk.text(&format!("WonderLab/{TUNE}/{CANVAS}"));
    desk.put("WonderLab/A Copy/spec.json", &old);
    desk.put(&format!("WonderLab/A Copy/{CANVAS}"), &canvas);
    let watch = |scope: &str| {
        let _guard = notes::WriteGuard::take(&desk.studio).unwrap();
        desk.state.with_db(|c| super::super::twins::part_ways(&desk.data, c, &desk.studio)).unwrap();
        desk.sync(&[scope], false);
    };
    let indexed = |name: &str| desk.state.with_db(|c| Ok(c.query_row("SELECT note FROM search.studio_files WHERE path = ?1", [format!("WonderLab/{name}/spec.json")], |r| r.get::<_, Option<String>>(0)).unwrap())).unwrap();
    // 换到一半，外面存了一下
    let file = desk.studio.lab().join("A Copy/spec.json");
    notes::AFTER_SNAPSHOT.with(|hook| *hook.borrow_mut() = Some(Box::new({
        let (file, text) = (file.clone(), format!("{old}\n"));
        move || fs::write(file, text).unwrap()
    })));
    watch("WonderLab");
    assert_eq!((desk.lab_id("A Copy"), indexed("A Copy"), indexed(TUNE)), (id.clone(), None, Some(id.clone())));
    // 还没换成：打得开，存不了快照，按编号读到的是原来那份
    assert!(commands::open(&desk.data, &desk.studio, "A Copy", &AtomicBool::new(false)).unwrap().problems.is_empty());
    assert!(matches!(desk.snap("A Copy", "占比一样就不反", json!({}), None, None), Err(LabError::Invalid(e)) if e.contains("还没换好")));
    desk.snap(TUNE, "占比一样就不反", json!({}), None, None).unwrap();
    assert_eq!(desk.tool("pith_read", json!({ "target": id })).unwrap().data["path"], format!("WonderLab/{TUNE}/spec.json"));
    watch("WonderLab");
    assert_eq!((desk.lab_id(TUNE), indexed(TUNE)), (id.clone(), Some(id.clone())));
    let new = desk.lab_id("A Copy");
    assert!(new != id && indexed("A Copy") == Some(new.clone()));
    let row = notes::log_list(&desk.studio, 99).unwrap().into_iter().find(|r| r.entry.note.as_deref() == Some(&new)).unwrap();
    assert!(row.entry.round.is_none() && !row.can_undo);
    // 扫完以后副本换成了别的编号
    let copy = desk.text("WonderLab/A Copy/spec.json");
    super::super::twins::renumber(&desk.data, &desk.studio, &id, TUNE, "A Copy").unwrap_err();
    assert_eq!(desk.text("WonderLab/A Copy/spec.json"), copy);

    // 索引重建过：照日志认原来那份，改过名也跟得到
    desk.rename(TUNE, "Zed");
    desk.put("WonderLab/A Copy/spec.json", &old);
    desk.state.with_db(|c| Ok(c.execute("DELETE FROM search.studio_files", []).unwrap())).unwrap();
    watch("WonderLab");
    assert_eq!(desk.lab_id("Zed"), id);
    assert_ne!(desk.lab_id("A Copy"), id);
}

/// 复制以后索引重建，本机 MCP 先同步、App 后盯盘；或原来那份的声明这时读不出、后来修好：换号的总是副本
#[test]
fn the_original_keeps_its_id_whoever_syncs_first() {
    for damaged in [false, true] {
        let desk = desk("lab-net-twins-order");
        let id = desk.lab(TUNE, |_| {}).id;
        let old = desk.text(&format!("WonderLab/{TUNE}/spec.json"));
        desk.put("WonderLab/A Copy/spec.json", &old);
        desk.put(&format!("WonderLab/A Copy/{CANVAS}"), &desk.text(&format!("WonderLab/{TUNE}/{CANVAS}")));
        let watch = || {
            let _guard = notes::WriteGuard::take(&desk.studio).unwrap();
            desk.state.with_db(|c| super::super::twins::part_ways(&desk.data, c, &desk.studio)).unwrap();
            desk.sync(&studio_index::TREES, true);
        };
        if damaged {
            desk.put(&format!("WonderLab/{TUNE}/spec.json"), &" ".repeat(spec::SPEC_BYTES + 1));
        }
        desk.state.with_db(|c| Ok(c.execute("DELETE FROM search.studio_files", []).unwrap())).unwrap();
        desk.sync(&studio_index::TREES, true);
        if damaged {
            watch();
            assert_eq!(desk.lab_id("A Copy"), id, "原来那份读不出，谁也不换");
            desk.put(&format!("WonderLab/{TUNE}/spec.json"), &old);
        }
        watch();
        assert_eq!(desk.text(&format!("WonderLab/{TUNE}/spec.json")), old);
        assert_ne!(desk.lab_id("A Copy"), id);
        let by: String = desk.state.with_db(|c| Ok(c.query_row("SELECT group_concat(path) FROM search.studio_files WHERE note = ?1", [&id], |r| r.get(0)).unwrap())).unwrap();
        assert_eq!(by, format!("WonderLab/{TUNE}/spec.json"));
    }
}

/// 发号那条已经轮转掉、索引记着原来那份：副本改过也不算发号，换号的还是副本
#[test]
fn an_edited_copy_is_not_the_original() {
    let desk = desk("lab-net-twins-edited");
    let id = desk.lab(TUNE, |_| {}).id;
    desk.sync(&["WonderLab"], false);
    let old = desk.text(&format!("WonderLab/{TUNE}/spec.json"));
    let mut entry = notes::log::entries(&desk.studio).unwrap().remove(0);
    (entry.action, entry.path, entry.hashes) = ("update".into(), "WonderLab/A Copy/spec.json".into(), Default::default());
    desk.put(".pith/log.jsonl", &format!("{}\n", serde_json::to_string(&entry).unwrap()));
    desk.put("WonderLab/A Copy/spec.json", &old);
    desk.put(&format!("WonderLab/A Copy/{CANVAS}"), &desk.text(&format!("WonderLab/{TUNE}/{CANVAS}")));
    let _guard = notes::WriteGuard::take(&desk.studio).unwrap();
    desk.state.with_db(|c| super::super::twins::part_ways(&desk.data, c, &desk.studio)).unwrap();
    assert_eq!(desk.text(&format!("WonderLab/{TUNE}/spec.json")), old);
    assert_ne!(desk.lab_id("A Copy"), id);
}

/// 没开 App，只有 MCP：改副本当场换编号，快照留在原来那份；副本改名不带走编号
#[test]
fn a_copy_gets_its_own_id_when_it_is_written() {
    let desk = desk("lab-net-twins-write");
    let id = desk.lab(TUNE, |_| {}).id;
    desk.snap(TUNE, "占比一样就不反", json!({}), None, None).unwrap();
    desk.sync(&["WonderLab"], false);
    let (old, canvas) = (desk.text(&format!("WonderLab/{TUNE}/spec.json")), desk.text(&format!("WonderLab/{TUNE}/{CANVAS}")));
    let given: Value = serde_json::from_str(&old).unwrap();
    let changed = format!("{canvas}\n");
    for (name, spec, canvas_now) in [("A1", Some(&given), None), ("A2", None, Some(changed.as_str()))] {
        desk.put(&format!("WonderLab/{name}/spec.json"), &old);
        desk.put(&format!("WonderLab/{name}/{CANVAS}"), &canvas);
        // 还没换成：没有快照，读到的也没有
        assert_eq!((desk.snaps(TUNE).len(), desk.snaps(name).len()), (1, 0));
        assert!(!desk.tool("pith_read", json!({ "target": format!("WonderLab/{name}") })).unwrap().text.contains("## 快照"));
        let done = write(&desk.data, || desk.studio.clone(), &Draft { name, spec, canvas: canvas_now, rev: Some(&desk.rev(name)) }, ("claude", ""), &AtomicBool::new(false)).unwrap();
        assert!(done.id != id && desk.lab_id(name) == done.id && !done.created);
        assert_eq!(notes::log::entries(&desk.studio).unwrap().last().unwrap().action, "number");
    }
    assert_eq!((desk.text(&format!("WonderLab/{TUNE}/spec.json")), desk.snaps(TUNE).len()), (old.clone(), 1));
    desk.put("WonderLab/A3/spec.json", &old);
    desk.rename("A3", "A4");
    assert_eq!(notes::log::entries(&desk.studio).unwrap().last().unwrap().note, None);
    assert_eq!(find(&desk.studio, &id).unwrap().as_deref(), Some(TUNE));
}

/// 声明坏着改名：点还在，编号照旧，快照还连着
#[test]
fn a_broken_lab_stays_on_the_net_when_renamed() {
    let desk = desk("lab-net-broken-rename");
    let id = desk.lab(TUNE, |_| {}).id;
    let saved = desk.snap(TUNE, "占比一样就不反", json!({}), None, None).unwrap();
    desk.put(&format!("WonderLab/{TUNE}/spec.json"), "{");
    desk.sync(&["WonderLab"], false);
    desk.rename(TUNE, "Zed");
    let g = desk.graph();
    assert_eq!(g.nodes.iter().filter(|n| n.kind == "lab").count(), 1);
    assert!(g.edges.iter().any(|e| e.from == saved.path && e.to == "WonderLab/Zed"));
    assert_eq!(super::super::last_id(&desk.data, &desk.studio, "Zed"), Some(id));
}

/// 没换成号的副本留到最后、原来那份删了：编号这时归它
#[test]
fn the_last_copy_takes_over_the_id() {
    let desk = desk("lab-net-twins-last");
    let id = crate::common::new_uid().unwrap();
    let spec = |title: &str| json!({ "id": id, "title": title }).to_string();
    desk.put("WonderLab/Z/spec.json", &spec("一"));
    desk.sync(&["WonderLab"], false);
    desk.put("WonderLab/A/spec.json", &spec("二"));
    desk.sync(&["WonderLab"], false);
    let by = || desk.state.with_db(|c| Ok(c.prepare("SELECT path FROM search.studio_files WHERE note = ?1").unwrap().query_map([&id], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect::<Vec<_>>())).unwrap();
    assert_eq!(by(), ["WonderLab/Z/spec.json"]);
    // 只改大小写不算两份
    fs::rename(desk.studio.lab().join("Z"), desk.studio.lab().join("z")).unwrap();
    desk.sync(&["WonderLab/Z", "WonderLab/z"], false);
    assert_eq!(by(), ["WonderLab/z/spec.json"]);
    fs::remove_dir_all(desk.studio.lab().join("z")).unwrap();
    desk.sync(&["WonderLab"], false);
    assert_eq!(by(), ["WonderLab/A/spec.json"]);
}

/// 旧名归最后用它的那份；那份没了就谁也不归，不退回更早的
#[test]
fn a_reused_name_dies_with_its_last_owner() {
    let desk = desk("lab-net-names");
    let (a, b) = (desk.lab(TUNE, |_| {}).id, desk.lab(STEPS, |_| {}).id);
    desk.rename(TUNE, "Shared");
    desk.rename("Shared", "Alpha");
    assert_eq!(find(&desk.studio, "Shared").unwrap().as_deref(), Some("Alpha"));
    desk.rename(STEPS, "Shared");
    desk.rename("Shared", "Beta");
    assert_eq!(find(&desk.studio, "Shared").unwrap().as_deref(), Some("Beta"));
    desk.remove("Beta");
    assert_eq!(find(&desk.studio, "Shared").unwrap(), None);
    // 写明了实验的，不和同名的笔记抢
    desk.put(&format!("Notes/{TUNE}.md"), "---\nid: n-20261201-0001\nclaim: 一\n---\n");
    desk.sync(&["Notes"], false);
    assert_eq!((find(&desk.studio, TUNE).unwrap(), find(&desk.studio, &a).unwrap(), find(&desk.studio, &b).unwrap()), (Some("Alpha".into()), Some("Alpha".into()), None));
}

/// 快照笔记头部给的是它自己的那个实验，不是正文里先提到的；实验删了就没有
#[test]
fn a_snapshot_names_its_own_lab() {
    let desk = desk("lab-net-shot");
    desk.lab(STEPS, |_| {});
    desk.lab(TUNE, |_| {});
    let saved = desk.snap(TUNE, "占比一样就不反", json!({}), None, None).unwrap();
    let text = desk.text(&saved.path).replace("## 结论\n", &format!("## 结论\n\n先看 [[WonderLab/{STEPS}]]。\n"));
    desk.put(&saved.path, &text);
    desk.sync(&["Notes"], false);
    let shot = desk.doc(&saved.path).shot.unwrap();
    assert_eq!((shot.kind.as_str(), shot.key.as_str(), shot.title.as_str()), ("lab", "WonderLab/simpson-paradox", "辛普森悖论"));
    desk.remove(TUNE);
    let doc = desk.doc(&saved.path);
    assert!(doc.shot.is_none() && doc.lab.is_some());
}

/// 出处写的笔记名落盘时换成编号；改了名、并进别篇都跟得到，只有原话的把原话带给阅读器
#[test]
fn an_anchor_keeps_its_note() {
    if !git() { return; }
    let desk = desk("lab-net-note-anchor");
    let local = desk.state.local();
    let store = |edit: Edit<'_>, claim: &str| notes::store(&desk.data, &desk.studio, edit, &format!("---\nclaim: {claim}\nconfidence: 中\n---\n## 结论\n{claim}\n## 依据\n书。"), "pith", "", &local).unwrap();
    let (a, b) = (store(Edit::Save(None), "分工受市场限制"), store(Edit::Save(None), "水运便宜"));
    let stem = |s: &Saved| s.path.rsplit('/').next().unwrap().trim_end_matches(".md").to_string();
    desk.put("Notes/甲/同名.md", "---\nid: n-20261201-0001\nclaim: 一\n---\n");
    desk.put("Notes/乙/同名.md", "---\nid: n-20261201-0002\nclaim: 二\n---\n");
    desk.lab(TUNE, |s| s["anchor"] = json!([
        { "ref": format!("[[{}#依据]]", stem(&a)), "quote": "书。" },
        { "ref": format!("[[{}|水运]]", b.path.trim_end_matches(".md")), "quote": "水运便宜" },
        { "ref": "[[同名]]" },
        { "ref": format!("[[{}#结论]]", a.id) },
    ]));
    let spec: Value = serde_json::from_str(&desk.text(&format!("WonderLab/{TUNE}/spec.json"))).unwrap();
    let refs: Vec<&str> = spec["anchor"].as_array().unwrap().iter().map(|a| a["ref"].as_str().unwrap()).collect();
    assert_eq!(refs, [format!("[[{}#依据|{}#依据]]", a.id, stem(&a)), format!("[[{}|水运]]", b.id), "[[同名]]".into(), format!("[[{}#结论]]", a.id)]);
    assert_eq!(spec["anchor"][0]["quote"], "书。");

    let spot = |i: usize| {
        let spec = snap::opened(&desk.studio, TUNE, &desk.rev(TUNE)).unwrap();
        json!(anchor::find(&desk.state, &desk.studio, &spec.anchor[i]).unwrap())
    };
    assert_eq!(spot(1), json!({ "kind": "note", "note": b.id, "path": b.path, "heading": null, "quote": "水运便宜" }));
    // 改名换了文件名，再把它并进另一篇
    let renamed = store(Edit::Save(Some(&b.id)), "水运比陆运便宜");
    assert_ne!(renamed.path, b.path);
    assert_eq!(spot(1)["path"], renamed.path.as_str());
    let old = crate::lab::spec::Anchor { at: Some(format!("[[{}]]", stem(&b))), ..Default::default() };
    assert_eq!(json!(anchor::find(&desk.state, &desk.studio, &old).unwrap())["note"], b.id.as_str(), "早先存的写着旧文件名");
    let kept = store(Edit::Merge { keep: &a.id, drop: &b.id }, "分工受市场限制");
    assert_eq!((spot(1)["note"].as_str(), spot(1)["path"].as_str()), (Some(a.id.as_str()), Some(kept.path.as_str())));
}

/// 读回的结构化结果分得清过了、没过、没查成
#[test]
fn the_read_tool_reports_the_check() {
    let desk = desk("lab-net-check");
    desk.lab(TUNE, |_| {});
    let read = || desk.tool("pith_lab_read", json!({ "name": TUNE })).unwrap().data;
    let data = read();
    assert_eq!((&data["check"], &data["passed"], data["notices"].is_array()), (&json!("passed"), &json!(true), true));
    let canvas = desk.text(&format!("WonderLab/{TUNE}/{CANVAS}"));
    desk.put(&format!("WonderLab/{TUNE}/{CANVAS}"), &format!("{canvas}\n// 换了一份"));
    fs::create_dir_all(desk.data.join("lab")).unwrap();
    // 检查的位置建不出来：没查成，不当成没过
    for i in 0..8 {
        let slot = desk.data.join(format!("lab/slot-{i}.lock"));
        let _ = fs::remove_file(&slot);
        fs::create_dir_all(&slot).unwrap();
    }
    let data = read();
    assert_eq!(data["check"], "unchecked");
    assert!(data["reason"].as_str().is_some_and(|s| !s.is_empty()) && data.get("passed").is_none(), "{data}");
    desk.put(&format!("WonderLab/{TUNE}/spec.json"), "{}");
    let data = read();
    assert_eq!((&data["check"], &data["passed"]), (&json!("failed"), &json!(false)));
    assert!(!data["problems"].as_array().unwrap().is_empty());
}

/// 改了名、并进别篇的，`pith_read` 照旧路径、旧编号读得到；从没有过的照旧退回
#[test]
fn the_read_tool_follows_old_paths_and_merged_ids() {
    if !git() { return; }
    let desk = desk("lab-net-read-old");
    let local = desk.state.local();
    let store = |edit: Edit<'_>, claim: &str| notes::store(&desk.data, &desk.studio, edit, &format!("---\nclaim: {claim}\nconfidence: 中\n---\n## 结论\n{claim}\n## 依据\n书。"), "pith", "", &local).unwrap();
    let (a, b) = (store(Edit::Save(None), "分工受市场限制"), store(Edit::Save(None), "水运便宜"));
    let renamed = store(Edit::Save(Some(&a.id)), "分工受市场范围限制");
    desk.put("Reports/旧报告/01.md", "# 绪论");
    desk.sync(&["Reports"], false);
    fs::rename(desk.studio.root.join("Reports/旧报告"), desk.studio.root.join("Reports/新报告")).unwrap();
    desk.sync(&["Reports"], false);
    let path = |target: &str| desk.tool("pith_read", json!({ "target": target })).map(|o| o.data["path"].as_str().unwrap().to_string()).map_err(|e| e.kind);
    assert_ne!(a.path, renamed.path);
    assert_eq!(path(&a.path).unwrap(), renamed.path);
    assert_eq!(path("Reports/旧报告/01.md").unwrap(), "Reports/新报告/01.md");
    // 指明了哪一章的，没有就是没有，不拿别的章顶
    desk.put("Reports/新报告/02.md", "# 方法");
    desk.sync(&["Reports"], false);
    assert_eq!(path("Reports/旧报告/02.md").unwrap(), "Reports/新报告/02.md");
    fs::remove_file(desk.studio.root.join("Reports/新报告/02.md")).unwrap();
    desk.sync(&["Reports"], false);
    assert_eq!(path("Reports/旧报告/02.md").unwrap_err(), "not_found");
    let kept = store(Edit::Merge { keep: &a.id, drop: &b.id }, "分工受市场范围限制");
    assert_eq!((path(&b.id).unwrap(), path(&b.path).unwrap()), (kept.path.clone(), kept.path.clone()));
    // 合并撤了，被并的那篇后来单独删掉：不再指着留下的那篇
    let row = notes::log_list(&desk.studio, 1).unwrap().remove(0);
    assert_eq!((row.entry.action.as_str(), row.entry.merged.as_deref()), ("merge", Some(b.id.as_str())));
    assert!(notes::log_undo(&desk.data, &desk.studio, &row.entry.id).unwrap());
    assert_eq!(path(&b.id).unwrap(), b.path);
    fs::remove_file(desk.studio.root.join(&b.path)).unwrap();
    desk.sync(&["Notes"], true);
    assert_eq!((&*path(&b.id).unwrap_err(), &*path(&b.path).unwrap_err()), ("not_found", "not_found"));
    assert_eq!(path("n-20000101-0001").unwrap_err(), "not_found");
    assert_eq!(path("Notes/没有过.md").unwrap_err(), "not_found");
}
