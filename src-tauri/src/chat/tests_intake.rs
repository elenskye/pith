//! 补全（工具 `library_complete`，2.0.0 第 17 期，`decisions/0070` §4）：走第 14 期的权限和改库卡；站主改过的字段不提；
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
            let conv = super::store::create(c, "补全", "pith", &[], None, None, NOW)?;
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
    let (o, _) = go(&env, &toolbox(&[("library_complete", Level::Ask)]), calls(vec![("library_complete", json!({ "items": [fx.item] }))]), "补全这一条");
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
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("library_complete", json!({ "items": [fx.item] }))]), "补全");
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
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("library_complete", json!({}))]), "补全");
    assert!(results(&o).iter().any(|r| r.contains("items 写条目号")), "{:?}", results(&o));
}

#[test]
fn nothing_to_add_says_when_it_stopped_and_when_there_was_no_pdf() {
    use crate::import::complete::{Checked, Looked, nothing_to_add};
    let one = |pdf| Checked { item: 7, title: "Trust".into(), looked: Looked::Off, proposed: 0, pdf };
    assert!(one(true).line().ends_with("没联网，只对了 PDF 第一页"));
    assert!(one(false).line().ends_with("没联网，也没有 PDF 可对"));
    assert!(nothing_to_add(&[one(false)], false).starts_with("查了 1 条，没有能补的"));
    assert!(nothing_to_add(&[one(false), one(true)], true).starts_with("停了，查了前 2 条，没有能补的"));
}
