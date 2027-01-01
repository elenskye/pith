//! 补全、加文献（工具 `pith_library_complete`、`pith_library_add`）：走第 14 期的权限和改库卡；站主改过的字段不提；
//! 做了以后 `field_sources` 照来源记；模拟模型听到「补全」就调它。不联网（录好的合成响应）。

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use serde_json::json;

use super::tests_perms::{calls, check, go, nobody, results, scripted, toolbox};
use crate::AppState;
use crate::db::tests::{TempDir, temp_dir};
use crate::edit::{self, By, CreatorInput, ItemPatch};
use crate::harness::perms::Level;
use crate::metadata::net::{self, Http, NetError, Response};
use crate::paths::DataPaths;

const DOI: &str = "10.5555/rl.test.1";
const NOW: &str = "2026-12-06T10:00:00.000Z";

struct Fake(HashMap<String, String>);

impl Http for Fake {
    fn get(&self, url: &str, _accept: &str, _contact: bool) -> Result<Response, NetError> {
        let body = self.0.get(url).unwrap_or_else(|| panic!("没有录这个地址：{url}"));
        Ok(Response { status: 200, body: body.clone(), url: "https://api.crossref.org/v1/works/10.5555%2Frl.test.1/transform".into(), retry_after: None })
    }
}

fn csl() -> String {
    json!({
        "type": "journal-article",
        "title": "Political efficacy revisited",
        "container-title": "Journal of Synthetic Studies",
        "author": [{"given": "Jane", "family": "Doe"}],
        "issued": {"date-parts": [[2020]]},
        "volume": "36",
        "issue": "2",
        "page": "45–70",
        "DOI": DOI
    })
    .to_string()
}

struct Fx {
    _dir: TempDir,
    state: AppState,
    conv: String,
    item: i64,
}

/// 一条缺卷期页、刊名是缩写、作者名全大写、日期站主改过的
fn fixture(name: &str) -> Fx {
    let dir = temp_dir(name);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    *state.intake.net.lock().unwrap() = Some(Arc::new(Fake(HashMap::from([(net::doi_url(DOI), csl())]))) as Arc<dyn Http>);
    let (conv, item) = state
        .with_db(|c| {
            crate::metadata::put_setting(c, "metadata.enabled", Some("1"))?;
            let i = edit::item_create(c, "journalArticle", None)?;
            let fields = BTreeMap::from([
                ("title".to_string(), "Political efficacy revisited".to_string()),
                ("container".to_string(), "J. Synth. Stud.".to_string()),
                ("DOI".to_string(), DOI.to_string()),
            ]);
            let creators = vec![CreatorInput { role: "author".into(), family: Some("DOE".into()), given: Some("JANE".into()), literal: None }];
            edit::item_update_by(c, i, &ItemPatch { fields, creators: Some(creators), ..Default::default() }, &By::of(By::IMPORT, None))?;
            edit::items_set_field_by(c, &[i], "date", "2021", &By::user())?;
            crate::search::rebuild(c).ok();
            let conv = super::store::create(c, "补全", NOW)?;
            Ok((conv, i))
        })
        .unwrap();
    Fx { _dir: dir, state, conv, item }
}

fn value(fx: &Fx, f: &str) -> Option<String> {
    fx.state.with_db(|c| crate::fields::load(c, fx.item)).unwrap().get(f).cloned()
}

fn source(fx: &Fx, f: &str) -> Option<(String, Option<String>)> {
    fx.state.with_db(|c| edit::sources(c, fx.item)).unwrap().get(f).cloned()
}

#[test]
fn completion_proposes_on_a_card_skips_the_owner_s_fields_and_records_sources() {
    let fx = fixture("complete-card");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let (o, _) = go(&env, &toolbox(&[("pith_library_complete", Level::Ask)]), calls(vec![("pith_library_complete", json!({ "items": [fx.item] }))]), "补全这一条");
    let cards = env.cards.lock().unwrap().clone();
    assert_eq!(cards.len(), 1, "{:?}", results(&o));
    let fields: Vec<&str> = cards[0].changes.iter().map(|i| i.field.as_str()).collect();
    assert!(fields.contains(&"卷") && fields.contains(&"期") && fields.contains(&"页码") && fields.contains(&"期刊 / 书名") && fields.contains(&"作者"), "{fields:?}");
    assert!(!fields.contains(&"日期"), "站主改过的日期不提：{fields:?}");
    assert!(!fields.contains(&"标题"), "一样的不提");
    // 勾了全做：刊名换全称、卷期页补上、作者名改写法；来源照提议记
    assert_eq!(value(&fx, "volume").as_deref(), Some("36"));
    assert_eq!(value(&fx, "publicationTitle").as_deref(), Some("Journal of Synthetic Studies"));
    assert_eq!(value(&fx, "date").as_deref().map(|d| crate::text::split_multipart(d).1), Some("2021".into()), "日期没动");
    assert_eq!(source(&fx, "volume").map(|s| s.0).as_deref(), Some("lookup"));
    assert_eq!(source(&fx, "date").map(|s| s.0).as_deref(), Some("user"));
    let creators = fx.state.with_db(|c| crate::library::item_get(c, fx.item)).unwrap().creators;
    assert_eq!((creators[0].family.as_deref(), creators[0].given.as_deref()), (Some("Doe"), Some("Jane")));
    assert_eq!(source(&fx, edit::CREATORS).and_then(|s| s.1).as_deref(), Some("rule"));
}

#[test]
fn nothing_to_complete_is_said_and_nothing_changes() {
    let fx = fixture("complete-none");
    // 站主把缺的都填了、刊名作者也改过
    fx.state
        .with_db(|c| {
            for (f, v) in [("volume", "36"), ("issue", "2"), ("pages", "45–70"), ("container", "J. Synth. Stud."), ("title", "Political efficacy revisited")] {
                edit::items_set_field_by(c, &[fx.item], f, v, &By::user())?;
            }
            let creators = vec![CreatorInput { role: "author".into(), family: Some("DOE".into()), given: Some("JANE".into()), literal: None }];
            edit::item_update_by(c, fx.item, &ItemPatch { creators: Some(creators), ..Default::default() }, &By::user()).map(|_| ())
        })
        .unwrap();
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("pith_library_complete", json!({ "items": [fx.item] }))]), "补全");
    // 说清查了哪几条（2.0.3）：条目号、题名、联网查了没有
    let want = format!("条目 {}《Political efficacy revisited》", fx.item);
    assert!(results(&o).iter().any(|r| r.contains("查了 1 条，没有能补的") && r.contains(&want)), "{:?}", results(&o));
    assert!(env.applied.lock().unwrap().is_empty());
}

#[test]
fn the_mock_model_completes_the_last_batch_when_asked() {
    let fx = fixture("complete-brain");
    // 最近入库的一批：就这一条
    fx.state
        .with_db(|c| {
            let uid = crate::import::intake::enqueue(c, crate::import::intake::NewJob { kind: "doi".into(), source: DOI.into(), label: DOI.into(), ..Default::default() }, NOW)?;
            c.execute("UPDATE import_queue SET item_id = ?1, status = 'done', step = 'done' WHERE uid = ?2", rusqlite::params![fx.item, uid]).map(|_| ()).map_err(crate::common::err)
        })
        .unwrap();
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, rows) = go(&env, &toolbox(&[]), crate::harness::brain::brain(), "把刚入库的这批补全");
    assert_eq!(rows.len(), 1, "默认能撤的直接做：{:?}", results(&o));
    assert!(o.text.contains("补全"), "{}", o.text);
    assert_eq!(value(&fx, "volume").as_deref(), Some("36"));
    // 没有一批、也没给编号：叫它给编号
    let empty = fixture("complete-empty");
    let env = scripted(&empty.state, &empty.conv, &cancel, nobody());
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("pith_library_complete", json!({}))]), "补全");
    assert!(results(&o).iter().any(|r| r.contains("items 写条目号")), "{:?}", results(&o));
}

/// 模拟模型换作者：先看条目拿 rev，再带着它改
#[test]
fn the_mock_model_reads_the_rev_before_replacing_authors() {
    let fx = fixture("authors-brain");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, rows) = go(&env, &toolbox(&[]), crate::harness::brain::brain(), "把这几篇的作者改成「示例编写组」");
    assert_eq!(rows.len(), 1, "{:?}", results(&o));
    let d = fx.state.with_db(|c| crate::library::item_get(c, fx.item)).unwrap();
    assert_eq!(d.creators.iter().map(|c| c.literal.as_deref()).collect::<Vec<_>>(), [Some("示例编写组")]);
}

#[test]
fn nothing_to_add_says_when_it_stopped_and_when_there_was_no_pdf() {
    use crate::import::complete::{Checked, Looked, nothing_to_add};
    let one = |pdf| Checked { item: 7, title: "Trust".into(), looked: Looked::Off, proposed: 0, pdf, crowd: None };
    assert!(one(true).line().ends_with("没联网，只对了 PDF 第一页"));
    assert!(one(false).line().ends_with("没联网，也没有 PDF 可对"));
    assert!(nothing_to_add(&[one(false)], false).starts_with("查了 1 条，没有能补的"));
    assert!(nothing_to_add(&[one(false), one(true)], true).starts_with("停了，查了前 2 条，没有能补的"));
}

/// 加文献：默认「直接」，回答里一行、撤得掉；改成「先问」出卡，看得见是哪一篇，勾了才加
#[test]
fn adding_a_paper_follows_the_permission_and_can_be_undone() {
    const NEW: &str = "10.5555/rl.test.9";
    let fx = fixture("add-perms");
    let csl = csl().replace(DOI, NEW).replace("Political efficacy revisited", "Synthetic turnout");
    *fx.state.intake.net.lock().unwrap() = Some(Arc::new(Fake(HashMap::from([(net::doi_url(NEW), csl)]))) as Arc<dyn Http>);
    let cancel = AtomicBool::new(false);
    let count = || fx.state.with_db(|c| c.query_row("SELECT COUNT(*) FROM items", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap();
    let add = || calls(vec![("pith_library_add", json!({ "ids": [DOI, NEW] }))]);

    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, rows) = go(&env, &toolbox(&[]), add(), "加进文献库");
    assert!(env.cards.lock().unwrap().is_empty(), "默认直接做");
    assert_eq!((rows.len(), rows[0].summary.as_str(), rows[0].undoable), (1, "加文献 · 加了 1 条", true));
    assert!(results(&o).iter().any(|r| r.contains("Synthetic turnout（条目") && r.contains(&format!("- {DOI}：已经在库里"))), "{:?}", results(&o));
    assert_eq!(count(), 2);
    edit::commands::step_back(&fx.state, false).unwrap();
    assert_eq!(count(), 1);

    // 先问：没勾就不加
    let ask = toolbox(&[("pith_library_add", Level::Ask)]);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(Some(0)));
    let (o, _) = go(&env, &ask, add(), "加进文献库");
    let cards = env.cards.lock().unwrap().clone();
    let i = &cards[0].changes[0];
    assert_eq!((cards[0].changes.len(), i.target.as_str(), i.after.as_deref()), (1, "Synthetic turnout", Some("Doe · 2020")));
    assert!(results(&o).iter().any(|r| r.contains("没要这张卡上的改动") && r.contains("已经在库里")), "{:?}", results(&o));
    assert_eq!(count(), 1);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    go(&env, &ask, add(), "加进文献库");
    assert_eq!(count(), 2);
    // 都在库里了：不出卡，逐条说
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let (o, rows) = go(&env, &ask, add(), "加进文献库");
    assert!(rows.is_empty() && env.cards.lock().unwrap().is_empty());
    assert!(results(&o).iter().any(|r| r.contains("一条都没加") && r.contains(NEW)), "{:?}", results(&o));
}

/// 只勾一部分：没勾的说清楚，和没勾的那条是同一篇的也不说成「已在库里」
#[test]
fn a_partly_checked_card_names_what_was_left_out() {
    const NEW: &str = "10.5555/rl.test.9";
    const OTHER: &str = "10.5555/rl.test.10";
    let fx = fixture("add-part-checked");
    let of = |doi: &str, title: &str| (net::doi_url(doi), csl().replace(DOI, doi).replace("Political efficacy revisited", title));
    *fx.state.intake.net.lock().unwrap() = Some(Arc::new(Fake(HashMap::from([of(NEW, "Synthetic turnout"), of(OTHER, "Synthetic trust")]))) as Arc<dyn Http>);
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(Some(1)));
    let twin = format!("https://doi.org/{OTHER}");
    let (o, rows) = go(&env, &toolbox(&[("pith_library_add", Level::Ask)]), calls(vec![("pith_library_add", json!({ "ids": [NEW, OTHER, twin] }))]), "加进文献库");
    assert_eq!(rows.len(), 1);
    let r = results(&o);
    let r = r.iter().find(|r| r.contains("只勾了 1 项")).unwrap_or_else(|| panic!("{r:?}"));
    assert!(r.contains(&format!("- {OTHER}：站主没勾")) && r.contains(&format!("- {twin}：和这一批里的「{OTHER}」是同一篇，那条没有加")), "{r}");
}

/// 对话里只取对话中出现过的网址：模型自己编的不去取、不建
#[test]
fn a_page_the_conversation_never_mentioned_is_not_fetched() {
    let fx = fixture("add-unseen");
    let cancel = AtomicBool::new(false);
    struct Closed;
    impl engine_web::Transport for Closed {
        fn resolve(&self, _: &str, _: u16) -> Result<Vec<std::net::IpAddr>, engine_web::Error> {
            panic!("不该联网")
        }
        fn send(&self, _: &engine_web::transport::Request, _: &engine_web::engine_core::Cancel) -> Result<engine_web::transport::Response, engine_web::Error> {
            panic!("不该联网")
        }
    }
    let mut env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let root = fx.state.paths.root.clone();
    env.inner.make_web = Box::new(move |_| crate::web::mock(&root, Arc::new(engine_web::SeenUrls::new()), Arc::new(Closed)));
    let (o, rows) = go(&env, &toolbox(&[]), calls(vec![("pith_library_add", json!({ "ids": ["https://made-up.example.invalid/report"] }))]), "加进文献库");
    assert!(rows.is_empty());
    assert!(results(&o).iter().any(|r| r.contains("一条都没加") && r.contains("made-up.example.invalid") && r.contains("出现过")), "{:?}", results(&o));
}

#[test]
fn verified_preview_skips_ask_and_only_checked_records_and_creators_are_written() {
    let fx = fixture("verified-ask");
    let cancel = AtomicBool::new(false);
    let ask = toolbox(&[("pith_library_add", Level::Ask), ("pith_library_update", Level::Ask)]);
    let records = json!([{"title":"甲书","type":"book","creators":[{"name":"甲社"}],"source":"书名页"},
        {"title":"乙书","type":"book","creators":[],"source":"馆藏"}]);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, rows) = go(&env, &ask, calls(vec![("pith_library_add", json!({"records":records,"dry_run":true}))]), "预览");
    assert!(rows.is_empty() && env.cards.lock().unwrap().is_empty());
    assert!(results(&o).iter().any(|s| s.contains("甲社") && s.contains("乙书")));
    let env = scripted(&fx.state, &fx.conv, &cancel, check(Some(1)));
    let (_, rows) = go(&env, &ask, calls(vec![("pith_library_add", json!({"records":records}))]), "加文献");
    assert_eq!(env.cards.lock().unwrap()[0].changes.len(), 2);
    assert_eq!(rows.len(), 1);
    assert_eq!(fx.state.with_db(|c| c.query_row("SELECT count(*) FROM items", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap(), 2);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(Some(1)));
    // 没带 rev 不出卡，原因和现在的 rev 交回模型；照它说的带上再来
    let group = json!([{"family":"Kirby","given":"E. D."}]);
    let (o, rows) = go(&env, &ask, calls(vec![("pith_library_update", json!({"changes":[{"id":fx.item,"field":"creators","creators":group}]}))]), "改作者");
    let rev = fx.state.with_db(|c| crate::library::item_rev(c, fx.item)).unwrap();
    assert!(rows.is_empty() && env.cards.lock().unwrap().is_empty());
    assert!(results(&o).iter().any(|r| r.contains("要带 rev") && r.contains(&rev) && r.contains("pith_library_item")), "{:?}", results(&o));
    let args = json!({"changes":[{"id":fx.item,"field":"creators","creators":group,"rev":rev},
        {"id":fx.item,"field":"title","value":"不要改"}]});
    let (_, rows) = go(&env, &ask, calls(vec![("pith_library_update", args)]), "改作者");
    let cards = env.cards.lock().unwrap();
    assert_eq!(cards[0].changes[0].after.as_deref(), Some("Kirby, E. D."));
    assert_eq!(rows.len(), 1);
    assert_eq!(value(&fx, "title").as_deref(), Some("Political efficacy revisited"));
    assert_eq!(source(&fx, "creators").unwrap().0, By::MODEL);
}
