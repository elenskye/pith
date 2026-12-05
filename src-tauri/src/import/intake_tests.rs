//! 文献入库（2.0.0 第 17 期，`decisions/0070`「测试」）：不联网（按地址回放录好的合成响应），模型是模拟的，PDF 是代码生成的。
//! DOI 用 Crossref 的测试前缀 10.5555。

use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::AtomicUsize;

use serde_json::json;

use super::*;
use crate::db::tests::{TempDir, temp_dir};
use crate::gateway::mock::{MockModel, Turn};
use crate::metadata::net::Response;
use crate::paths::DataPaths;

const DOI: &str = "10.5555/rl.test.1";
const CROSSREF_FINAL: &str = "https://api.crossref.org/v1/works/10.5555%2Frl.test.1/transform";
const TITLE: &str = "Political efficacy revisited";

/// 假的 HTTP：按地址回放；`offline` 时一律连不上
#[derive(Default)]
struct Fake {
    routes: Mutex<HashMap<String, Response>>,
    calls: Mutex<Vec<String>>,
    offline: AtomicBool,
}

impl Fake {
    fn on(&self, url: &str, body: &str, final_url: &str) {
        self.routes.lock().unwrap().insert(url.into(), Response { status: 200, body: body.into(), url: final_url.into(), retry_after: None });
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl Http for Fake {
    fn get(&self, url: &str, _accept: &str, _contact: bool) -> Result<net::Response, NetError> {
        self.calls.lock().unwrap().push(url.into());
        if self.offline.load(Ordering::SeqCst) {
            return Err(NetError::Offline("测试里断网".into()));
        }
        self.routes.lock().unwrap().get(url).cloned().ok_or_else(|| panic!("没有录这个地址：{url}"))
    }
}

/// 合成的 Crossref CSL JSON
fn csl() -> String {
    json!({
        "type": "journal-article",
        "title": TITLE,
        "container-title": "Journal of Synthetic Studies",
        "author": [{"given": "Jane", "family": "Doe"}, {"given": "Richard", "family": "Roe"}],
        "issued": {"date-parts": [[2021, 3, 15]]},
        "volume": "36",
        "issue": "2",
        "page": "45–70",
        "DOI": DOI
    })
    .to_string()
}

fn arxiv_atom() -> String {
    r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:arxiv="http://arxiv.org/schemas/atom">
  <entry>
    <id>http://arxiv.org/abs/2101.00001v2</id>
    <published>2021-01-04T10:00:00Z</published>
    <title>Political efficacy
      revisited</title>
    <summary>A synthetic abstract.</summary>
    <author><name>Jane Doe</name></author>
    <arxiv:doi>10.5555/rl.test.1</arxiv:doi>
  </entry>
</feed>"#
        .into()
}

struct Env {
    dir: TempDir,
    state: AppState,
    fake: Arc<Fake>,
    /// 前两页的字（App 里是读文件、扫描页识别）
    page: Mutex<String>,
    /// 模拟模型回的 JSON；None = 没有能用的模型
    reply: Mutex<Option<String>>,
    /// 模型真被调了几次
    asked: Arc<AtomicUsize>,
    home: PathBuf,
    /// 价目里把模型的价改成 0（算不出要花多少）
    unpriced: AtomicBool,
}

fn env(name: &str) -> Env {
    let dir = temp_dir(name);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    let fake = Arc::new(Fake::default());
    *state.intake.net.lock().unwrap() = Some(fake.clone());
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    Env { dir, state, fake, page: Mutex::new(String::new()), reply: Mutex::new(None), asked: Arc::default(), home, unpriced: AtomicBool::new(false) }
}

impl Env {
    fn lookups(&self, on: bool) {
        self.state.with_db(|c| crate::metadata::put_setting(c, "metadata.enabled", Some(if on { "1" } else { "0" }))).unwrap();
    }

    fn pdf(&self, name: &str, lines: &[&str]) -> PathBuf {
        let p = self.home.join(name);
        std::fs::write(&p, crate::research::fixtures::text_pdf(lines)).unwrap();
        p
    }

    fn add(&self, paths: &[&Path]) -> Vec<String> {
        let paths: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        self.state.with_db(|c| add_paths(c, &paths, &self.home, &self.state.paths.root, &text::now_iso())).unwrap()
    }

    fn text(&self, s: &str) -> Vec<String> {
        self.state.with_db(|c| add_text(c, s, &text::now_iso())).unwrap()
    }

    /// 一步步做到没有能做的（`at`：现在是几秒）
    fn drain_at(&self, at: i64) {
        assert!(self.steps_at(at, 200) < 200, "队列停不下来");
    }

    /// 最多做 `max` 步，交回做了几步
    fn steps_at(&self, at: i64, max: usize) -> usize {
        let asked = self.asked.clone();
        let unpriced = self.unpriced.load(Ordering::SeqCst);
        let make = || -> Result<(Box<dyn Model>, Meter), String> {
            let reply = self.reply.lock().unwrap().clone().ok_or("没设模型")?;
            let asked = asked.clone();
            let spec = crate::gateway::catalog::model("anthropic/claude-haiku-5-5").unwrap();
            let m = MockModel::with_brain(
                spec,
                Box::new(move |_| {
                    asked.fetch_add(1, Ordering::SeqCst);
                    Turn::text(reply.clone())
                }),
            );
            let mut prices = crate::agent::usage::Prices::default();
            if unpriced {
                prices.models.insert(spec.api_model.to_string(), crate::agent::usage::Price { input: 0.0, output: 0.0 });
            }
            Ok((Box::new(m), Meter::new(&self.state.paths.root, 5.0, prices)))
        };
        let read = |_: &Path| self.page.lock().unwrap().clone();
        let now = move || at;
        let cancel = AtomicBool::new(false);
        let deps = Deps { http: self.fake.as_ref(), make_model: &make, read_pages: &read, now: &now, cancel: &cancel };
        let mut pacer = Pacer::immediate();
        for n in 0..max {
            if step(&self.state, &deps, &mut pacer).unwrap().is_none() {
                return n;
            }
        }
        max
    }

    fn drain(&self) {
        self.drain_at(now_secs());
    }

    fn row(&self, uid: &str) -> IntakeRow {
        self.state.with_db(|c| row(c, uid)).unwrap()
    }

    fn item(&self, id: i64) -> crate::library::ItemDetail {
        self.state.with_db(|c| crate::library::item_get(c, id)).unwrap()
    }

    fn items(&self) -> Vec<i64> {
        self.state.with_db(|c| c.prepare("SELECT id FROM items WHERE deleted_at IS NULL ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().map_err(err)).unwrap()
    }

    fn sources(&self, id: i64) -> BTreeMap<String, (String, Option<String>)> {
        self.state.with_db(|c| edit::sources(c, id)).unwrap()
    }

    fn field(&self, id: i64, f: &str) -> Option<String> {
        self.state.with_db(|c| crate::fields::load(c, id)).unwrap().get(f).cloned()
    }
}

fn model_json(title: &str) -> String {
    json!({ "itemType": "journalArticle", "title": title, "creators": [{ "lastName": "Doe", "firstName": "Jane" }], "date": "2021", "publicationTitle": "Journal of Valleys" }).to_string()
}

#[test]
fn the_same_pdf_twice_goes_in_once() {
    let e = env("intake-same");
    *e.page.lock().unwrap() = "A Quiet Valley\nJane Doe\n2021".into();
    *e.reply.lock().unwrap() = Some(model_json("A Quiet Valley"));
    let p = e.pdf("valley.pdf", &["A Quiet Valley", "Jane Doe"]);
    let first = e.add(&[&p]);
    e.drain();
    let second = e.add(&[&p]);
    e.drain();
    assert_eq!(e.row(&first[0]).status, DONE);
    let r = e.row(&second[0]);
    assert_eq!((r.status.as_str(), r.reason.as_deref()), (SKIPPED, Some("same_file")));
    assert_eq!(e.items().len(), 1);
    assert_eq!(e.item(e.items()[0]).attachments.len(), 1);
    // 原文件逐字节不变
    assert_eq!(std::fs::read(&p).unwrap(), crate::research::fixtures::text_pdf(&["A Quiet Valley", "Jane Doe"]));
}

#[test]
fn a_scan_without_doi_is_completed_from_the_first_page_and_marked_model() {
    let e = env("intake-model");
    // 扫描页识别出的字（没有 DOI）；联网补全关着
    *e.page.lock().unwrap() = "A Quiet Valley\nJane Doe\nJournal of Valleys 2021".into();
    *e.reply.lock().unwrap() = Some(model_json("A Quiet Valley"));
    let p = e.pdf("scan.pdf", &["x"]);
    let uid = e.add(&[&p]);
    e.drain();
    let r = e.row(&uid[0]);
    assert_eq!(r.status, DONE, "{r:?}");
    let id = r.item_id.unwrap();
    let d = e.item(id);
    assert_eq!(d.title.as_deref(), Some("A Quiet Valley"));
    assert_eq!(d.creators.len(), 1);
    let s = e.sources(id);
    assert_eq!(s["title"].0, "model");
    assert!(s["title"].1.as_deref().is_some_and(|m| m.contains("Haiku")), "{s:?}");
    assert_eq!(s[edit::CREATORS].0, "model");
    assert_eq!(e.asked.load(Ordering::SeqCst), 1);
}

#[test]
fn an_arxiv_id_finds_the_doi() {
    let e = env("intake-arxiv");
    e.lookups(true);
    e.fake.on("https://export.arxiv.org/api/query?id_list=2101.00001", &arxiv_atom(), "https://export.arxiv.org/api/query?id_list=2101.00001");
    e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    *e.page.lock().unwrap() = "Political efficacy revisited\narXiv:2101.00001v2 [cs.CY]".into();
    let p = e.pdf("2101.00001v2.pdf", &["Political efficacy revisited"]);
    let uid = e.add(&[&p]);
    e.drain();
    let r = e.row(&uid[0]);
    assert_eq!(r.status, DONE, "{r:?}");
    let id = r.item_id.unwrap();
    assert_eq!(e.item(id).doi.as_deref().map(str::to_lowercase).as_deref(), Some(DOI));
    assert_eq!(e.field(id, "volume").as_deref(), Some("36"));
    assert_eq!(e.sources(id)["volume"].0, "lookup");
    assert_eq!(e.asked.load(Ordering::SeqCst), 0, "查到了就不读第一页");
}

#[test]
fn a_title_only_record_gets_its_doi_from_crossref() {
    let e = env("intake-crossref");
    e.lookups(true);
    let search = format!("https://api.crossref.org/works?query.bibliographic={}&rows=3&select=DOI,title,author,issued", net::query_escape(TITLE));
    let found = json!({ "message": { "items": [
        { "DOI": "10.5555/other", "title": ["Something else"], "author": [{ "family": "Doe" }], "issued": { "date-parts": [[2021]] } },
        { "DOI": DOI, "title": [TITLE], "author": [{ "family": "Doe" }], "issued": { "date-parts": [[2021]] } }
    ] } });
    e.fake.on(&search, &found.to_string(), &search);
    e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    let uid = e.text("@article{doe2021, title={Political efficacy revisited}, author={Doe, Jane}, year={2021}}");
    e.drain();
    let r = e.row(&uid[0]);
    assert_eq!(r.status, DONE, "{r:?}");
    let id = r.item_id.unwrap();
    assert_eq!(e.item(id).doi.as_deref().map(str::to_lowercase).as_deref(), Some(DOI));
    assert!(e.fake.calls().contains(&search));
}

#[test]
fn the_owner_s_field_is_not_replaced_by_a_lookup() {
    let e = env("intake-user");
    let uid = e.text("@article{x, title={Old title}, author={Doe, Jane}, year={2021}, doi={10.5555/rl.test.1}}");
    e.drain();
    let id = e.row(&uid[0]).item_id.unwrap();
    // 站主改了题名
    e.state.with_db(|c| edit::item_update_by(c, id, &ItemPatch { fields: BTreeMap::from([("title".to_string(), "My own title".to_string())]), ..Default::default() }, &By::user())).unwrap();
    assert_eq!(e.sources(id)["title"].0, "user");
    // 同一个 DOI 再贴一次：并进那一条，联网查到的不换站主的题名
    e.lookups(true);
    e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    let again = e.text(DOI);
    e.drain();
    let r = e.row(&again[0]);
    assert_eq!((r.status.as_str(), r.item_id), (DONE, Some(id)), "{r:?}");
    assert_eq!(e.items().len(), 1);
    assert_eq!(e.item(id).title.as_deref(), Some("My own title"));
    // 补全的提议里也没有题名
    let props = super::super::complete::plan(&e.state, &[id]).unwrap();
    assert!(!props.iter().any(|p| p.field == "title"), "{props:?}");
}

#[test]
fn offline_intake_goes_in_first_and_completes_later() {
    let e = env("intake-offline");
    e.lookups(true);
    e.fake.offline.store(true, Ordering::SeqCst);
    let uid = e.text("@article{x, title={Political efficacy revisited}, author={Doe, Jane}, year={2021}, doi={10.5555/rl.test.1}}");
    let t0 = now_secs();
    e.drain_at(t0);
    let r = e.row(&uid[0]);
    assert_eq!(r.status, COMPLETING, "{r:?}");
    let id = r.item_id.expect("条目先进库");
    assert_eq!(e.field(id, "volume"), None);
    let next: Option<String> = e.state.with_db(|c| c.query_row("SELECT next_try FROM import_queue WHERE uid = ?1", [&uid[0]], |r| r.get(0)).map_err(err)).unwrap();
    assert!(next.is_some());
    // 网回来了、到了再试的时候：补上空的字段
    e.fake.offline.store(false, Ordering::SeqCst);
    e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    e.drain_at(t0 + 3600);
    assert_eq!(e.row(&uid[0]).status, DONE);
    assert_eq!(e.field(id, "volume").as_deref(), Some("36"));
    assert_eq!(e.items(), vec![id]);
}

#[test]
fn over_the_spend_threshold_asks_and_does_not_read() {
    let e = env("intake-spend");
    *e.page.lock().unwrap() = "A Quiet Valley\nJane Doe".into();
    *e.reply.lock().unwrap() = Some(model_json("A Quiet Valley"));
    // 最近 24 小时已经花了 $4.9999（读第一页的）
    let ledger = crate::agent::usage::Ledger::new(&e.state.paths.root);
    ledger
        .append(&crate::agent::usage::Call {
            at: text::now_iso(),
            purpose: crate::kb::to_library::PURPOSE.into(),
            provider: "anthropic".into(),
            kind: "model".into(),
            searches: 0,
            model: "claude-haiku-5-5".into(),
            tokens: Default::default(),
            cost_usd: 4.9999,
            estimated: false,
            mock: false,
            note: None,
            request_id: None,
            conversation: None,
        })
        .unwrap();
    let p = e.pdf("valley.pdf", &["A Quiet Valley"]);
    let uid = e.add(&[&p]);
    e.drain();
    let r = e.row(&uid[0]);
    assert_eq!((r.status.as_str(), r.reason.as_deref()), (NEEDS_YOU, Some("spend")));
    assert_eq!(e.asked.load(Ordering::SeqCst), 0, "过了门槛不读");
    let card = e.state.with_db(|c| card(c, &uid[0])).unwrap();
    assert_eq!(card.kind, crate::harness::perms::CHANGE);
    assert!(card.spend.is_some());
    // 勾了「读」：读一次、入库
    let a = Answer { kind: "change".into(), checked: vec!["read".into()], ..Default::default() };
    e.state.with_db(|c| answer(c, &uid[0], &a, &text::now_iso())).unwrap();
    e.drain();
    assert_eq!(e.row(&uid[0]).status, DONE);
    assert_eq!(e.asked.load(Ordering::SeqCst), 1);
}

#[test]
fn a_duplicate_waits_and_merge_keeps_one_item_with_the_pdf() {
    let e = env("intake-dup");
    let old = e.text("@article{x, title={A Quiet Valley}, author={Doe, Jane}, year={2021}}");
    e.drain();
    let existing = e.row(&old[0]).item_id.unwrap();
    *e.page.lock().unwrap() = "A Quiet Valley\nJane Doe 2021".into();
    *e.reply.lock().unwrap() = Some(model_json("A Quiet Valley"));
    let p = e.pdf("valley.pdf", &["A Quiet Valley"]);
    let uid = e.add(&[&p]);
    e.drain();
    let r = e.row(&uid[0]);
    assert_eq!((r.status.as_str(), r.reason.as_deref()), (NEEDS_YOU, Some("duplicate")), "{r:?}");
    let card = e.state.with_db(|c| card(c, &uid[0])).unwrap();
    let merge = format!("merge:{existing}");
    assert_eq!(card.changes.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), [merge.as_str()]);
    let a = Answer { kind: "change".into(), checked: vec![merge], ..Default::default() };
    e.state.with_db(|c| answer(c, &uid[0], &a, &text::now_iso())).unwrap();
    e.drain();
    assert_eq!(e.row(&uid[0]).status, DONE);
    assert_eq!(e.items(), vec![existing]);
    assert_eq!(e.item(existing).attachments.len(), 1);
}

#[test]
fn nothing_checked_on_a_duplicate_makes_a_new_item() {
    let e = env("intake-dup-new");
    e.text("@article{x, title={A Quiet Valley}, author={Doe, Jane}, year={2021}}");
    e.drain();
    *e.page.lock().unwrap() = "A Quiet Valley".into();
    *e.reply.lock().unwrap() = Some(model_json("A Quiet Valley"));
    let uid = e.add(&[&e.pdf("valley.pdf", &["A Quiet Valley"])]);
    e.drain();
    let a = Answer { kind: "change".into(), ..Default::default() };
    e.state.with_db(|c| answer(c, &uid[0], &a, &text::now_iso())).unwrap();
    e.drain();
    assert_eq!(e.row(&uid[0]).status, DONE);
    assert_eq!(e.items().len(), 2);
}

#[test]
fn a_failure_is_visible_and_can_be_retried() {
    let e = env("intake-fail");
    *e.page.lock().unwrap() = "A Quiet Valley".into();
    *e.reply.lock().unwrap() = Some(model_json("A Quiet Valley"));
    let p = e.home.join("broken.pdf");
    std::fs::write(&p, b"%PDF-1.4 not really").unwrap();
    let uid = e.add(&[&p]);
    e.drain();
    let r = e.row(&uid[0]);
    assert_eq!(r.status, FAILED);
    assert!(r.error.is_some());
    assert!(e.state.with_db(|c| list(c, now_secs())).unwrap().iter().any(|x| x.uid == uid[0]), "失败的列在表上");
    // 换成好的再试
    std::fs::write(&p, crate::research::fixtures::text_pdf(&["A Quiet Valley"])).unwrap();
    assert_eq!(e.state.with_db(|c| retry(c, &uid[0], &text::now_iso())).unwrap().status, QUEUED);
    e.drain();
    assert_eq!(e.row(&uid[0]).status, DONE);
}

#[test]
fn after_a_restart_the_queue_goes_on_from_its_step() {
    let e = env("intake-restart");
    *e.page.lock().unwrap() = "A Quiet Valley".into();
    *e.reply.lock().unwrap() = Some(model_json("A Quiet Valley"));
    let uid = e.add(&[&e.pdf("valley.pdf", &["A Quiet Valley"])]);
    // 只做一步（认）
    {
        let make = || -> Result<(Box<dyn Model>, Meter), String> { Err("不读".into()) };
        let read = |_: &Path| "A Quiet Valley".to_string();
        let now = now_secs;
        let cancel = AtomicBool::new(false);
        let deps = Deps { http: e.fake.as_ref(), make_model: &make, read_pages: &read, now: &now, cancel: &cancel };
        step(&e.state, &deps, &mut Pacer::immediate()).unwrap();
    }
    let stepped: String = e.state.with_db(|c| c.query_row("SELECT step FROM import_queue WHERE uid = ?1", [&uid[0]], |r| r.get(0)).map_err(err)).unwrap();
    assert_eq!(stepped, "dedup");
    // 关了再开
    let Env { dir, state, fake, page, reply, asked, home, unpriced } = e;
    state.close();
    drop(state);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    *state.intake.net.lock().unwrap() = Some(fake.clone());
    let e = Env { dir, state, fake, page, reply, asked, home, unpriced };
    e.drain();
    let r = e.row(&uid[0]);
    assert_eq!(r.status, DONE);
    assert_eq!(e.item(r.item_id.unwrap()).title.as_deref(), Some("A Quiet Valley"));
}

#[test]
fn a_bibtex_file_with_three_entries_makes_three_rows_and_items() {
    let e = env("intake-bib");
    let bib = "@article{a, title={First}, author={Doe, Jane}, year={2020}}\n@book{b, title={Second}, author={Roe, Richard}, year={2019}, publisher={P}}\n@article{c, title={Third}, author={Poe, Edgar}, year={2018}}\n";
    let p = e.home.join("three.bib");
    std::fs::write(&p, bib).unwrap();
    let uids = e.add(&[&p]);
    assert_eq!(uids.len(), 3);
    e.drain();
    assert!(uids.iter().all(|u| e.row(u).status == DONE));
    let mut titles: Vec<String> = e.items().into_iter().filter_map(|i| e.item(i).title).collect();
    titles.sort();
    assert_eq!(titles, ["First", "Second", "Third"]);
    assert_eq!(e.sources(e.items()[0])["title"].0, "import");
}

#[test]
fn unsupported_files_are_skipped_with_a_reason_and_zotero_is_refused() {
    let e = env("intake-skip");
    let p = e.home.join("notes.docx");
    std::fs::write(&p, b"x").unwrap();
    let uid = e.add(&[&p]);
    let r = e.row(&uid[0]);
    assert_eq!(r.status, SKIPPED);
    assert!(r.error.is_some());
    // ~/Zotero 和它里面的、Pith 的数据目录不收（只比路径，不读）
    let z = e.home.join("Zotero").join("storage").join("a.pdf");
    assert!(forbidden(&z, &e.home, &e.state.paths.root).is_some());
    assert!(forbidden(&e.state.paths.root.join("x.pdf"), &e.home, &e.state.paths.root).is_some());
    assert!(forbidden(&p, &e.home, &e.state.paths.root).is_none());
    // 盯 ~/Zotero 也不让
    let zdir = e.home.join("Zotero");
    std::fs::create_dir_all(&zdir).unwrap();
    let (home, data) = (e.home.clone(), e.state.paths.root.clone());
    assert!(e.state.with_db(|c| super::super::watch::add(c, &zdir.display().to_string(), &home, &data, &text::now_iso())).is_err());
}

// ---------------- 盯着的文件夹 ----------------

fn watched(e: &Env, name: &str) -> (PathBuf, super::super::watch::Watch) {
    let d = e.home.join(name);
    std::fs::create_dir_all(&d).unwrap();
    let w = e.state.with_db(|c| super::super::watch::add(c, &d.display().to_string(), &e.home, &e.state.paths.root, &text::now_iso())).unwrap();
    (PathBuf::from(&w.path), w)
}

fn scan(e: &Env, seen: &mut HashMap<String, (u64, String)>, at: i64) -> usize {
    super::super::watch::scan(&Guard::new(&e.state), seen, at).unwrap()
}

fn queued(e: &Env) -> Vec<String> {
    e.state.with_db(|c| c.prepare("SELECT label FROM import_queue ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().map_err(err)).unwrap()
}

#[test]
fn the_watched_folder_takes_stable_new_pdfs_once() {
    let e = env("intake-watch");
    // 加文件夹以前就有的不收
    let d0 = e.home.join("Downloads");
    std::fs::create_dir_all(&d0).unwrap();
    std::fs::write(d0.join("old.pdf"), crate::research::fixtures::text_pdf(&["old"])).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    let (dir, _) = watched(&e, "Downloads");
    std::thread::sleep(Duration::from_millis(20));
    let later = now_secs() + 60;
    let mut seen = HashMap::new();
    // 下到一半的、隐藏的、不是 PDF 的不收；正在长的等它停
    std::fs::write(dir.join("paper.pdf.crdownload"), b"%PDF partial").unwrap();
    std::fs::write(dir.join(".hidden.pdf"), b"%PDF").unwrap();
    std::fs::write(dir.join("notes.txt"), b"x").unwrap();
    std::fs::write(dir.join("growing.pdf"), b"%PDF-1.4 part one").unwrap();
    let new_pdf = crate::research::fixtures::text_pdf(&["new"]);
    std::fs::write(dir.join("new.pdf"), &new_pdf).unwrap();
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub").join("deep.pdf"), &new_pdf).unwrap();
    assert_eq!(scan(&e, &mut seen, later), 0, "第一次看到的都还不算稳");
    std::fs::OpenOptions::new().append(true).open(dir.join("growing.pdf")).unwrap().write_all(b" part two").unwrap();
    assert_eq!(scan(&e, &mut seen, later), 1);
    assert_eq!(queued(&e), ["new.pdf"]);
    assert_eq!(scan(&e, &mut seen, later), 1, "停了再收");
    assert_eq!(scan(&e, &mut seen, later), 0, "收过的不再收");
    assert_eq!(queued(&e), ["new.pdf", "growing.pdf"]);
    // 刚改过的（不到 5 秒）也等
    std::fs::write(dir.join("fresh.pdf"), &new_pdf).unwrap();
    let mut seen2 = HashMap::new();
    scan(&e, &mut seen2, now_secs());
    assert_eq!(scan(&e, &mut seen2, now_secs()), 0);
    // 原文件逐字节不变（处理完以后也是）
    *e.page.lock().unwrap() = "new".into();
    *e.reply.lock().unwrap() = Some(model_json("New"));
    e.drain();
    assert_eq!(std::fs::read(dir.join("new.pdf")).unwrap(), new_pdf);
    assert!(dir.join("paper.pdf.crdownload").exists() && d0.join("old.pdf").exists());
}

#[test]
fn a_missing_folder_is_flagged_not_an_error() {
    let e = env("intake-missing");
    let (dir, w) = watched(&e, "Gone");
    std::fs::remove_dir_all(&dir).unwrap();
    let mut seen = HashMap::new();
    assert_eq!(scan(&e, &mut seen, now_secs()), 0);
    let ws = e.state.with_db(|c| super::super::watch::list(c)).unwrap();
    assert!(ws.iter().find(|x| x.id == w.id).unwrap().missing);
    std::fs::create_dir_all(&dir).unwrap();
    scan(&e, &mut seen, now_secs());
    assert!(!e.state.with_db(|c| super::super::watch::list(c)).unwrap()[0].missing, "回来了清掉");
}

// ---------------- 导出、撤销 ----------------

#[test]
fn export_carries_field_sources_and_watches_but_not_the_queue() {
    let e = env("intake-export");
    watched(&e, "Papers");
    e.text("@article{a, title={First}, author={Doe, Jane}, year={2020}}");
    e.drain();
    let tables = e.state.with_db(|c| crate::transfer::table_names(c)).unwrap();
    assert!(tables.iter().any(|t| t == "field_sources") && tables.iter().any(|t| t == "library_watch"));
    assert!(!tables.iter().any(|t| t == "import_queue"));
}

#[test]
fn the_owner_s_edits_are_recorded_as_user() {
    let e = env("intake-prov");
    let uid = e.text("@article{a, title={First}, author={Doe, Jane}, year={2020}}");
    e.drain();
    let id = e.row(&uid[0]).item_id.unwrap();
    e.state.with_db(|c| edit::items_set_field_by(c, &[id], "volume", "3", &By::user()).map(|_| ())).unwrap();
    assert_eq!(e.sources(id)["volume"].0, "user");
    // 站主清空的也记着（入库、补全不再填回来）；别的来源清空的不再记
    e.state.with_db(|c| edit::items_set_field_by(c, &[id], "volume", "", &By::user()).map(|_| ())).unwrap();
    assert_eq!(e.sources(id)["volume"].0, "user");
    e.state.with_db(|c| edit::items_set_field_by(c, &[id], "issue", "2", &By::of(By::LOOKUP, None)).map(|_| ())).unwrap();
    e.state.with_db(|c| edit::items_set_field_by(c, &[id], "issue", "", &By::of(By::LOOKUP, None)).map(|_| ())).unwrap();
    assert!(!e.sources(id).contains_key("issue"));
}


// ---------------- 审核修的 ----------------

fn job_of_uid(e: &Env, uid: &str) -> Job {
    e.state.with_db(|c| job(c, uid)).unwrap()
}

fn all_items(e: &Env) -> i64 {
    e.state.with_db(|c| c.query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0)).map_err(err)).unwrap()
}

#[test]
fn a_failed_write_leaves_no_item_and_no_stored_file_behind() {
    let e = env("intake-write-fail");
    *e.page.lock().unwrap() = "A Quiet Valley".into();
    *e.reply.lock().unwrap() = Some(model_json("A Quiet Valley"));
    let p = e.pdf("valley.pdf", &["A Quiet Valley"]);
    let uid = e.add(&[&p]);
    e.steps_at(now_secs(), 1);
    // 认完以后原文件没了：写的时候挂不上 PDF，整步撤掉
    std::fs::remove_file(&p).unwrap();
    e.drain();
    let r = e.row(&uid[0]);
    assert_eq!((r.status.as_str(), r.item_id), (FAILED, None), "{r:?}");
    assert_eq!(all_items(&e), 0, "撤掉的条目不留");
    // 复制进文件库以后才没成：那份也删掉
    let p = e.pdf("hill.pdf", &["A Hill"]);
    let uid = e.add(&[&p]);
    e.steps_at(now_secs(), 1);
    let mut j = job_of_uid(&e, &uid[0]);
    let stored = e.state.paths.attachments.join(crate::store::rel_path(j.sha256.as_deref().unwrap(), "pdf"));
    let attachments = e.state.paths.attachments.clone();
    let r: Result<(), String> = write_tx(&Guard::new(&e.state), &mut j, |c, j| {
        let item = edit::item_create(c, "journalArticle", None)?;
        attach_pdf(c, &attachments, j, item)?;
        assert!(stored.exists());
        j.item_id = Some(item);
        j.found.wrote = true;
        Err("后面出错了".into())
    });
    assert!(r.is_err());
    assert_eq!((j.item_id, j.found.wrote), (None, false));
    assert!(!stored.exists());
    assert_eq!(all_items(&e), 0);
}

#[test]
fn the_catch_up_does_not_bring_back_a_deleted_item() {
    let e = env("intake-gone");
    e.lookups(true);
    e.fake.offline.store(true, Ordering::SeqCst);
    let uid = e.text("@article{a, title={First}, author={Doe, Jane}, year={2020}, doi={10.5555/rl.a}}\n@article{b, title={Second}, author={Roe, Richard}, year={2019}, doi={10.5555/rl.b}}");
    let t0 = now_secs();
    e.drain_at(t0);
    let (a, b) = (e.row(&uid[0]).item_id.unwrap(), e.row(&uid[1]).item_id.unwrap());
    assert_eq!(e.row(&uid[0]).status, COMPLETING);
    // 一条进了回收站，一条进回收站后清空
    e.state.with_db(|c| edit::trash(c, &[edit::Target::item(a)]).map(|_| ())).unwrap();
    e.state.with_db(|c| edit::trash(c, &[edit::Target::item(b)]).map(|_| ())).unwrap();
    let (backups, attachments) = (e.state.paths.backups.clone(), e.state.paths.attachments.clone());
    e.state.with_db(|c| edit::delete_forever(c, &backups, &attachments, &[edit::Target::item(b)]).map(|_| ())).unwrap();
    // 网回来了：不再查（假的网没录这两个地址，查了会报），也不再建
    e.fake.offline.store(false, Ordering::SeqCst);
    let calls = e.fake.calls().len();
    e.drain_at(t0 + 3600);
    assert!(uid.iter().all(|u| e.row(u).status == DONE));
    assert_eq!(e.fake.calls().len(), calls);
    assert_eq!(all_items(&e), 1, "只剩回收站里那条");
    assert!(e.items().is_empty());
}

#[test]
fn a_file_whose_item_was_deleted_can_come_in_again() {
    let e = env("intake-again");
    *e.page.lock().unwrap() = "A Quiet Valley".into();
    *e.reply.lock().unwrap() = Some(model_json("A Quiet Valley"));
    let p = e.pdf("valley.pdf", &["A Quiet Valley"]);
    let first = e.add(&[&p]);
    e.drain();
    let id = e.row(&first[0]).item_id.unwrap();
    e.state.with_db(|c| edit::trash(c, &[edit::Target::item(id)]).map(|_| ())).unwrap();
    // 队列里做完的那一行不算「同一份已经在」
    let again = e.add(&[&p]);
    e.drain();
    let r = e.row(&again[0]);
    assert_eq!(r.status, DONE, "{r:?}");
    assert_ne!(r.item_id, Some(id));
    assert_eq!(e.item(r.item_id.unwrap()).attachments.len(), 1);
}

#[test]
fn answering_the_spend_card_still_checks_for_duplicates() {
    let e = env("intake-spend-dup");
    e.text("@article{x, title={A Quiet Valley}, author={Doe, Jane}, year={2021}}");
    e.drain();
    *e.page.lock().unwrap() = "A Quiet Valley\nJane Doe 2021".into();
    *e.reply.lock().unwrap() = Some(model_json("A Quiet Valley"));
    e.unpriced.store(true, Ordering::SeqCst);
    let uid = e.add(&[&e.pdf("valley.pdf", &["A Quiet Valley"])]);
    e.drain();
    assert_eq!(e.row(&uid[0]).reason.as_deref(), Some("spend"));
    let a = Answer { kind: "change".into(), checked: vec!["read".into()], ..Default::default() };
    e.state.with_db(|c| answer(c, &uid[0], &a, &text::now_iso())).unwrap();
    e.drain();
    let r = e.row(&uid[0]);
    assert_eq!((r.status.as_str(), r.reason.as_deref()), (NEEDS_YOU, Some("duplicate")), "{r:?}");
    assert_eq!(e.items().len(), 1);
}

#[test]
fn an_unknown_price_asks_before_reading() {
    let e = env("intake-unpriced");
    *e.page.lock().unwrap() = "A Quiet Valley".into();
    *e.reply.lock().unwrap() = Some(model_json("A Quiet Valley"));
    e.unpriced.store(true, Ordering::SeqCst);
    let uid = e.add(&[&e.pdf("valley.pdf", &["A Quiet Valley"])]);
    e.drain();
    let r = e.row(&uid[0]);
    assert_eq!((r.status.as_str(), r.reason.as_deref()), (NEEDS_YOU, Some("spend")), "{r:?}");
    assert_eq!(e.asked.load(Ordering::SeqCst), 0);
    let card = e.state.with_db(|c| card(c, &uid[0])).unwrap();
    assert_eq!(card.spend.as_ref().map(|s| s.usd), Some(None));
    assert_eq!(card.changes[0].after.as_deref(), Some("算不出"));
}

#[cfg(unix)]
#[test]
fn links_inside_a_dropped_folder_are_not_followed() {
    let e = env("intake-links");
    let z = e.home.join("Zotero").join("storage");
    std::fs::create_dir_all(&z).unwrap();
    std::fs::write(z.join("z.pdf"), b"%PDF").unwrap();
    let drop = e.home.join("drop");
    std::fs::create_dir_all(&drop).unwrap();
    std::fs::write(drop.join("real.pdf"), b"%PDF").unwrap();
    std::os::unix::fs::symlink(z.join("z.pdf"), drop.join("link.pdf")).unwrap();
    std::os::unix::fs::symlink(e.home.join("Zotero"), drop.join("zotero")).unwrap();
    let data = e.state.paths.root.clone();
    let jobs = jobs_of_paths(&[drop.display().to_string()], &e.home, &data).unwrap();
    assert_eq!(jobs.iter().map(|j| j.label.as_str()).collect::<Vec<_>>(), ["real.pdf"]);
    // 选的本身是链到 ~/Zotero 的：照解开的路径拒
    std::os::unix::fs::symlink(e.home.join("Zotero"), e.home.join("zlink")).unwrap();
    assert!(jobs_of_paths(&[e.home.join("zlink").display().to_string()], &e.home, &data).is_err());
}

#[test]
fn a_dismissed_or_written_row_does_not_hold_the_batch_open() {
    let e = env("intake-batch");
    let t0 = now_secs();
    let at = |s: i64| iso(t0 + s);
    let b1 = e.state.with_db(|c| enqueue(c, NewJob { kind: "doi".into(), source: "x".into(), label: "x".into(), ..Default::default() }, &at(0))).unwrap();
    let batch = |uid: &str| job_of_uid(&e, uid).found.batch;
    // 要你看、站主收起了；另一行入了库、在等回头补
    e.state.with_db(|c| c.execute("UPDATE import_queue SET status = 'needs_you', found = json_set(found, '$.dismissed', json('true')) WHERE uid = ?1", [&b1]).map(|_| ()).map_err(err)).unwrap();
    let b2 = e.state.with_db(|c| enqueue(c, NewJob { kind: "doi".into(), source: "y".into(), label: "y".into(), ..Default::default() }, &at(120))).unwrap();
    assert_eq!(batch(&b2), batch(&b1) + 1);
    e.state.with_db(|c| c.execute("UPDATE import_queue SET status = 'completing', found = json_set(found, '$.wrote', json('true')) WHERE uid = ?1", [&b2]).map(|_| ()).map_err(err)).unwrap();
    let b3 = e.state.with_db(|c| enqueue(c, NewJob { kind: "doi".into(), source: "z".into(), label: "z".into(), ..Default::default() }, &at(240))).unwrap();
    assert_eq!(batch(&b3), batch(&b2) + 1);
    // 一分钟内进来的还是同一批
    let b4 = e.state.with_db(|c| enqueue(c, NewJob { kind: "doi".into(), source: "w".into(), label: "w".into(), ..Default::default() }, &at(250))).unwrap();
    assert_eq!(batch(&b4), batch(&b3));
}

#[test]
fn a_failed_backup_is_made_again_on_the_retry() {
    let e = env("intake-backup");
    let backups = e.state.paths.backups.clone();
    let _ = std::fs::remove_dir_all(&backups);
    std::fs::write(&backups, b"not a folder").unwrap();
    let uid = e.text("@article{a, title={First}, author={Doe, Jane}, year={2020}}");
    e.drain();
    assert_eq!(e.row(&uid[0]).status, FAILED);
    assert!(e.items().is_empty(), "没备份不写");
    std::fs::remove_file(&backups).unwrap();
    std::fs::create_dir_all(&backups).unwrap();
    e.state.with_db(|c| retry(c, &uid[0], &text::now_iso())).unwrap();
    e.drain();
    assert_eq!(e.row(&uid[0]).status, DONE);
    assert!(std::fs::read_dir(&backups).unwrap().count() > 0, "重试时备了");
}

#[test]
fn a_field_the_owner_cleared_is_not_filled_again() {
    let e = env("intake-cleared");
    e.lookups(true);
    e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    let uid = e.text(DOI);
    e.drain();
    let id = e.row(&uid[0]).item_id.unwrap();
    assert_eq!(e.field(id, "volume").as_deref(), Some("36"));
    e.state.with_db(|c| edit::items_set_field_by(c, &[id], "volume", "", &By::user()).map(|_| ())).unwrap();
    // 同一个 DOI 再贴一次：并进那一条，不把卷填回来
    let again = e.text(DOI);
    e.drain();
    assert_eq!(e.row(&again[0]).item_id, Some(id));
    assert_eq!(e.field(id, "volume"), None);
    // 补全也不提
    let props = super::super::complete::plan(&e.state, &[id]).unwrap();
    assert!(!props.iter().any(|p| p.field == "volume"), "{props:?}");
}

#[test]
fn an_annotated_pdf_in_the_watched_folder_is_not_taken_again() {
    let e = env("intake-watch-again");
    let (dir, _) = watched(&e, "Papers");
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(dir.join("paper.pdf"), crate::research::fixtures::text_pdf(&["Paper"])).unwrap();
    let later = now_secs() + 60;
    let mut seen = HashMap::new();
    scan(&e, &mut seen, later);
    assert_eq!(scan(&e, &mut seen, later), 1);
    *e.page.lock().unwrap() = "Paper".into();
    *e.reply.lock().unwrap() = Some(model_json("Paper"));
    e.drain();
    // 在别的软件里存了个标注：大小、修改时间都变了
    std::fs::OpenOptions::new().append(true).open(dir.join("paper.pdf")).unwrap().write_all(b"\n% annotated\n").unwrap();
    scan(&e, &mut seen, later + 60);
    assert_eq!(scan(&e, &mut seen, later + 60), 0);
    assert_eq!(queued(&e), ["paper.pdf"]);
}

#[test]
fn on_first_creation_the_record_wins_over_the_lookup() {
    let e = env("intake-record-first");
    e.lookups(true);
    e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    let uid = e.text("@article{x, title={Old title}, author={Roe, Richard}, year={2021}, doi={10.5555/rl.test.1}}");
    e.drain();
    let id = e.row(&uid[0]).item_id.unwrap();
    let d = e.item(id);
    assert_eq!(d.title.as_deref(), Some("Old title"));
    assert_eq!(d.creators.iter().map(|c| c.family.clone().unwrap_or_default()).collect::<Vec<_>>(), ["Roe"]);
    let s = e.sources(id);
    assert_eq!((s["title"].0.as_str(), s[edit::CREATORS].0.as_str()), ("import", "import"));
    // 记录没有的，查到的补上
    assert_eq!(e.field(id, "volume").as_deref(), Some("36"));
    assert_eq!(s["volume"].0, "lookup");
}
