//! 写的工具和权限：Never 看不到、Ask 不点头库不变、勾一半做一半、Auto 能撤（⌘Z、
//! 回答里那一行）、试不过不出卡、回收站能撤、子代理拿不到、确认的卡是一步、不能撤的设不成 Auto、Auto 也过花钱的门槛、
//! 卡上的就是做的、只有一处查权限。

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::{env, perms, run, store};
use crate::AppState;
use crate::db::tests::{TempDir, temp_dir};
use crate::gateway::mock::{Brain, MockModel, Turn};
use crate::gateway::{Message, Request, Role, SystemBlock, catalog, meter::Meter};
use crate::harness::ask::{Answer, Gate, Reply};
use crate::harness::perms::{Applied, Level, Plan, Saved, Spend};
use crate::harness::tools::{Env, Toolbox, TOOLS};
use crate::harness::{self, AskCard, Ctx, Event, Limits, Outcome};
use crate::kb::store::{self as kbs, Material};
use crate::paths::DataPaths;

const NOW: &str = "2026-12-05T10:00:00.000Z";

struct Fx {
    _dir: TempDir,
    state: AppState,
    conv: String,
    items: Vec<i64>,
    kb: String,
    other: String,
    material: i64,
}

fn fixture(name: &str) -> Fx {
    let dir = temp_dir(name);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    let (conv, items, kb, other, material) = state
        .with_db(|c| {
            let mut items = Vec::new();
            for t in ["Wealth of Nations", "Theory of Moral Sentiments", "Lectures on Jurisprudence"] {
                let i = crate::edit::item_create(c, "book", None)?;
                crate::edit::items_set_field(c, &[i], "title", t)?;
                items.push(i);
            }
            crate::search::rebuild(c).ok();
            let kb = kbs::kb_create(c, "读书", "", NOW)?;
            let other = kbs::kb_create(c, "就业", "", NOW)?;
            let m = kbs::material_add(c, &Material { kb: kb.clone(), kind: "note".into(), title: "读书笔记".into(), body: "分工受市场范围限制。".into(), ..Default::default() }, NOW)?;
            let id: i64 = c.query_row("SELECT id FROM kb_materials WHERE uid = ?1", [&m.uid], |r| r.get(0)).map_err(crate::common::err)?;
            let conv = store::create(c, "整理", "pith", &[], None, None, NOW)?;
            Ok((conv, items, kb, other, id))
        })
        .unwrap();
    Fx { _dir: dir, state, conv, items, kb, other, material }
}

pub(super) fn chat_env<'a>(state: &'a AppState, conv: &str, cancel: &'a AtomicBool) -> env::ChatEnv<'a> {
    env::ChatEnv {
        state,
        kbs: Vec::new(),
        conversation: Some(conv.into()),
        cancel,
        backfill: Box::new(|| {}),
        make_web: Box::new(|| unreachable!()),
        web: std::sync::OnceLock::new(),
        make_engine: Box::new(|| unreachable!()),
        engine: std::sync::OnceLock::new(),
        project: None,
        files: None,
        skills: Vec::new(),
        gate: None,
        make_guest: None,
        undo: None,
        pen: Mutex::new(None),
        title: String::new(),
        crew: None,
        layer: None,
        spawn: None,
        starter: None,
    }
}

pub(super) type Answering = Box<dyn Fn(&AskCard) -> Reply + Send + Sync>;

/// App 里的环境，站主怎么答卡由测试定；记下出过的卡、真做的计划、花钱的卡
pub(super) struct Scripted<'a> {
    inner: env::ChatEnv<'a>,
    answer: Answering,
    pub(super) cards: Mutex<Vec<AskCard>>,
    pub(super) applied: Mutex<Vec<(Plan, Vec<String>)>>,
}

impl Env for Scripted<'_> {
    fn library_search(&self, q: &str, limit: usize) -> Result<Vec<crate::harness::tools::LibHit>, String> {
        self.inner.library_search(q, limit)
    }
    fn library_item(&self, id: i64) -> Result<String, String> {
        self.inner.library_item(id)
    }
    fn kb_search(&self, _q: &str, _limit: usize, _vision: bool) -> Result<crate::harness::tools::KbFound, String> {
        Err("测试里不搜".into())
    }
    fn kb_read(&self, _req: &crate::harness::tools::KbRead) -> Result<String, String> {
        Err("测试里不读".into())
    }
    fn kb_chapter(&self, _p: i64) -> Result<(String, String), String> {
        Err("测试里不读".into())
    }
    fn web_search(&self, _q: &str, _limit: usize) -> Result<(String, usize), String> {
        Err("测试里不联网".into())
    }
    fn web_fetch(&self, _a: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        Err("测试里不联网".into())
    }
    fn change_plan(&self, tool: &str, input: &Value) -> Result<Plan, String> {
        self.inner.change_plan(tool, input)
    }
    fn change_apply(&self, plan: &Plan, checked: &[String]) -> Result<Applied, String> {
        self.applied.lock().unwrap().push((plan.clone(), checked.to_vec()));
        self.inner.change_apply(plan, checked)
    }
    fn ask(&self, gate: &Gate) -> Reply {
        self.cards.lock().unwrap().push(gate.card.clone());
        (self.answer)(gate.card)
    }
    fn report_write(&self, input: &Value, seen: &crate::report::Seen) -> Result<crate::report::Saved, String> {
        self.inner.report_write(input, seen)
    }
}

pub(super) fn scripted<'a>(state: &'a AppState, conv: &str, cancel: &'a AtomicBool, answer: Answering) -> Scripted<'a> {
    Scripted { inner: chat_env(state, conv, cancel), answer, cards: Mutex::default(), applied: Mutex::default() }
}

/// 勾卡上的前 `n` 项（None：全勾）
pub(super) fn check(n: Option<usize>) -> Answering {
    Box::new(move |card: &AskCard| Reply::Answered(Answer { kind: "change".into(), checked: card.changes.iter().take(n.unwrap_or(usize::MAX)).map(|i| i.id.clone()).collect(), ..Default::default() }))
}

/// 没人答（Auto 的用不到卡）
pub(super) fn nobody() -> Answering {
    Box::new(|_| Reply::Unavailable("测试里没人答".into()))
}

/// 照写好的几个调用一个一个调，调完说一句
pub(super) fn calls(seq: Vec<(&'static str, Value)>) -> Brain {
    Box::new(move |req: &Request| {
        let n = req.messages.iter().filter(|m| m.role == Role::Assistant).count();
        match seq.get(n) {
            Some((name, input)) => Turn::call(name, input.clone()),
            None => Turn::text("好了。"),
        }
    })
}

/// 跑一回：交回结果和这一回发出的改库行
pub(super) fn go(env: &dyn Env, toolbox: &Toolbox, brain: Brain, q: &str) -> (Outcome, Vec<harness::perms::Row>) {
    static N: AtomicUsize = AtomicUsize::new(0);
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, brain);
    let mut meter = Meter::new(&temp_dir(&format!("perms-meter-{}", N.fetch_add(1, Ordering::Relaxed))), 30.0, Default::default());
    meter.now = || NOW.into();
    let cancel = AtomicBool::new(false);
    let seen = Mutex::new(Vec::new());
    let sink = |e: Event| {
        if let Event::Change(r) = e {
            seen.lock().unwrap().push(r);
        }
    };
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &meter, conversation: None, env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let o = harness::run(&ctx, &[SystemBlock { text: "测试".into(), cache: false }], toolbox, vec![Message::user(q)], "chat");
    (o, seen.into_inner().unwrap())
}

pub(super) fn toolbox(saved: &[(&str, Level)]) -> Toolbox {
    let saved: Saved = saved.iter().map(|(n, l)| (n.to_string(), *l)).collect();
    Toolbox::for_chat(false).with_perms(&saved)
}

fn tags(state: &AppState, id: i64) -> Vec<String> {
    state.with_db(|c| crate::library::item_get(c, id)).unwrap().tags
}

fn in_collection(state: &AppState, name: &str) -> Option<usize> {
    state
        .with_db(|c| {
            let id: Option<i64> = c.query_row("SELECT id FROM collections WHERE name = ?1 AND deleted_at IS NULL", [name], |r| r.get(0)).ok();
            Ok(id.map(|id| c.query_row("SELECT COUNT(*) FROM collection_items WHERE collection_id = ?1", [id], |r| r.get::<_, i64>(0)).unwrap() as usize))
        })
        .unwrap()
}

pub(super) fn results(o: &Outcome) -> Vec<String> {
    o.turns.iter().flat_map(|m| m.parts.iter()).filter_map(|p| if let crate::gateway::Part::ToolResult { output, .. } = p { Some(output.clone()) } else { None }).collect()
}

const TIDY: &str = "把这几篇打上『就业』放进新集合";

/// 存成这段对话里的一条回答（`chat_change_undo` 从这里找那一行）
fn save(fx: &Fx, o: &Outcome) {
    fx.state.with_db(|c| store::add_message(c, &fx.conv, "pith", &run::reply_body(o, "模拟", None, &[]), NOW).map(|_| ())).unwrap();
}

#[test]
fn never_tools_are_not_shown_to_the_model() {
    let tb = toolbox(&[("library_tag", Level::Never)]);
    assert!(!tb.specs_for(true).iter().any(|s| s.name == "library_tag"));
    assert_eq!(tb.level("library_tag"), None);
    // 默认：能撤的 Auto、不能撤的 Ask
    assert_eq!(tb.level("library_collect"), Some(Level::Auto));
    assert_eq!(tb.level("kb_stage"), Some(Level::Auto));
    assert_eq!(tb.level("chat_preset"), Some(Level::Auto));
    assert_eq!(tb.level("concept_start"), Some(Level::Ask));
    // 模型硬调也调不到
    let fx = fixture("perms-never");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let (o, rows) = go(&env, &tb, calls(vec![("library_tag", json!({ "items": [fx.items[0]], "add": ["就业"] }))]), "打标签");
    assert!(results(&o).iter().any(|r| r.contains("没有叫 library_tag 的工具")), "{:?}", results(&o));
    assert!(rows.is_empty() && env.applied.lock().unwrap().is_empty());
    assert!(tags(&fx.state, fx.items[0]).is_empty());
}

#[test]
fn ask_without_consent_changes_nothing_and_half_checked_does_half() {
    let fx = fixture("perms-ask");
    let tb = toolbox(&[("library_tag", Level::Ask), ("library_collect", Level::Ask)]);
    let cancel = AtomicBool::new(false);
    // 不要（全不勾）
    let env = scripted(&fx.state, &fx.conv, &cancel, check(Some(0)));
    let (o, rows) = go(&env, &tb, harness::brain::brain(), TIDY);
    let cards = env.cards.lock().unwrap().clone();
    assert_eq!(cards.len(), 2, "加标签、放进集合各一张改库卡");
    assert!(cards.iter().all(|c| c.kind == "change"));
    assert_eq!(cards[0].tool, "library_tag");
    assert_eq!(cards[0].changes.len(), 3);
    assert_eq!(cards[0].changes[0].after.as_deref(), Some("就业"));
    assert!(cards[0].changes[0].target.contains("条目"));
    assert_eq!(cards[1].changes[0].field, "新集合");
    assert!(rows.is_empty() && o.changes.is_empty());
    assert!(env.applied.lock().unwrap().is_empty());
    assert!(results(&o).iter().filter(|r| r.contains("库没改")).count() == 2, "{:?}", results(&o));
    assert!(fx.items.iter().all(|i| tags(&fx.state, *i).is_empty()));
    assert_eq!(in_collection(&fx.state, "就业"), None);
    // 只勾一项：只做那一项
    let env = scripted(&fx.state, &fx.conv, &cancel, check(Some(1)));
    let (o, _) = go(&env, &tb, harness::brain::brain(), TIDY);
    let tagged = fx.items.iter().filter(|i| tags(&fx.state, **i).contains(&"就业".to_string())).count();
    assert_eq!(tagged, 1);
    // 放进集合那张只勾了「新集合」：建了、空的
    assert_eq!(in_collection(&fx.state, "就业"), Some(0));
    assert!(results(&o).iter().any(|r| r.contains("站主只勾了 1 项（共 3 项）")), "{:?}", results(&o));
    assert_eq!(o.changes.len(), 2);
}

#[test]
fn auto_changes_undo_by_the_row_and_by_command_z() {
    let fx = fixture("perms-auto");
    let tb = toolbox(&[]);
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, rows) = go(&env, &tb, harness::brain::brain(), TIDY);
    assert!(env.cards.lock().unwrap().is_empty(), "Auto 不出卡");
    assert_eq!(rows.len(), 2, "LiveView 那边也收到两行");
    assert_eq!(o.changes.len(), 2);
    assert_eq!(o.changes[0].tool, "library_tag");
    assert_eq!(o.changes[0].summary, "加减标签 · 改了 3 条");
    assert!(o.changes.iter().all(|r| r.undoable && !r.undone && r.undo["kind"] == "library"));
    assert!(fx.items.iter().all(|i| tags(&fx.state, *i) == vec!["就业".to_string()]));
    assert_eq!(in_collection(&fx.state, "就业"), Some(3));
    save(&fx, &o);
    // 给界面的：有那几行，不带怎么撤
    let conv = run::for_ui(fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap(), false);
    let shown = &conv.messages.last().unwrap().body["changes"];
    assert_eq!(shown.as_array().unwrap().len(), 2);
    assert!(shown[0].get("undo").is_none() && shown[0]["undoable"] == json!(true));
    // 撤加标签那一行：不是最上面那一步也撤得回，集合留着
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    assert!(fx.items.iter().all(|i| tags(&fx.state, *i).is_empty()));
    assert_eq!(in_collection(&fx.state, "就业"), Some(3));
    assert_eq!(perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id), Err("这一行已经撤过了。".into()));
    let conv = fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
    assert_eq!(conv.messages.last().unwrap().body["changes"][0]["undone"], json!(true));
    // ⌘Z：撤的是放进集合那一步（加标签那一步已经从这一摞里拿掉了）
    crate::edit::commands::step_back(&fx.state, false).unwrap();
    assert_eq!(in_collection(&fx.state, "就业"), None);
    // ⌘Z 撤过的那一行再点撤销：认作撤过了
    perms::undo_change(&fx.state, &fx.conv, &o.changes[1].id).unwrap();
    assert_eq!(in_collection(&fx.state, "就业"), None);
}

#[test]
fn undo_conflict_leaves_everything_and_says_so() {
    let fx = fixture("perms-conflict");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let item = fx.items[0];
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("library_update", json!({ "changes": [{ "id": item, "field": "title", "value": "国富论" }] }))]), "改标题");
    assert_eq!(o.changes.len(), 1);
    save(&fx, &o);
    // 之后站主自己又改了同一处
    fx.state.with_db(|c| crate::edit::items_set_field(c, &[item], "title", "国富论（新译）").map(|_| ())).unwrap();
    let e = perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap_err();
    assert!(e.contains("撤不回"), "{e}");
    let title = fx.state.with_db(|c| crate::library::item_get(c, item)).unwrap().title;
    assert_eq!(title.as_deref(), Some("国富论（新译）"));
}

#[test]
fn a_failed_dry_run_gives_no_card_and_the_reason_goes_back() {
    let fx = fixture("perms-dry");
    let tb = toolbox(&[("library_update", Level::Ask), ("library_merge", Level::Ask)]);
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let seq = vec![
        ("library_update", json!({ "changes": [{ "id": fx.items[0], "field": "itemType", "value": "not-a-type" }] })),
        ("library_update", json!({ "changes": [{ "id": 999_999, "field": "title", "value": "x" }] })),
        ("library_merge", json!({ "master": fx.items[0], "others": [fx.items[0]] })),
    ];
    let (o, _) = go(&env, &tb, calls(seq), "改一下");
    assert!(env.cards.lock().unwrap().is_empty(), "试不过不出卡：{:?} {:?}", env.cards.lock().unwrap(), results(&o));
    assert!(env.applied.lock().unwrap().is_empty());
    let r = results(&o);
    assert!(r.iter().all(|x| x.starts_with("没改：")), "{r:?}");
    assert!(r[1].contains("没有条目 999999"), "{r:?}");
    let title = fx.state.with_db(|c| crate::library::item_get(c, fx.items[0])).unwrap().title;
    assert_eq!(title.as_deref(), Some("Wealth of Nations"));
}

#[test]
fn trash_can_be_undone_and_there_is_no_tool_to_empty_it() {
    let fx = fixture("perms-trash");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("library_trash", json!({ "items": [fx.items[1]] }))]), "删掉第二条");
    let deleted = |s: &AppState| s.with_db(|c| crate::library::item_get(c, fx.items[1])).unwrap().deleted_at.is_some();
    assert!(deleted(&fx.state));
    save(&fx, &o);
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    assert!(!deleted(&fx.state));
    // 由权限管的就这 12 个（报告只有种进知识库那一步归它管）：没有永久删除、清空回收站、删知识库、密钥、导入导出、备份
    let mut managed: Vec<&str> = TOOLS.iter().filter(|t| harness::perms::managed(t)).map(|t| t.name).collect();
    managed.sort();
    assert_eq!(managed, ["chat_preset", "concept_start", "kb_add", "kb_place", "kb_stage", "library_collect", "library_complete", "library_merge", "library_tag", "library_trash", "library_update", "report_write"]);
    for bad in ["empty", "purge", "delete", "backup", "import", "export", "key", "secret"] {
        assert!(!TOOLS.iter().any(|t| t.writes.is_some() && t.name.contains(bad)), "{bad}");
    }
}

#[test]
fn subagents_get_no_write_tools() {
    let boxes = [("读", Toolbox::subagent()), ("查", Toolbox::finder()), ("搜", Toolbox::searcher()), ("审", Toolbox::reviewer()), ("工", Toolbox::worker(false)), ("工 V4A", Toolbox::worker(true))];
    for (who, tb) in boxes {
        for t in TOOLS.iter().filter(|t| harness::perms::managed(t)) {
            assert!(!tb.has(t.name), "{who} 拿到了 {}", t.name);
            assert_eq!(tb.level(t.name), None);
        }
    }
    // 子代理硬调：没有这个工具（不走到改库）
    let fx = fixture("perms-sub");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let (o, _) = go(&env, &Toolbox::subagent(), calls(vec![("library_tag", json!({ "items": [fx.items[0]], "add": ["x"] }))]), "打标签");
    assert!(results(&o)[0].contains("没有叫 library_tag"), "{:?}", results(&o));
    assert!(env.applied.lock().unwrap().is_empty());
}

#[test]
fn a_confirmed_card_is_one_undo_step() {
    let fx = fixture("perms-one-step");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let (o, _) = go(&env, &toolbox(&[("library_tag", Level::Ask)]), calls(vec![("library_tag", json!({ "items": fx.items, "add": ["就业", "待读"] }))]), "打标签");
    assert_eq!(o.changes.len(), 1);
    assert!(fx.items.iter().all(|i| tags(&fx.state, *i).len() == 2));
    let done = crate::edit::commands::step_back(&fx.state, false).unwrap();
    assert_eq!(done.label.as_deref(), Some("对话 · 加减标签"));
    assert!(fx.items.iter().all(|i| tags(&fx.state, *i).is_empty()), "一次 ⌘Z 撤掉整张卡");
}

#[test]
fn what_the_card_shows_is_what_gets_done() {
    let fx = fixture("perms-same");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(Some(2)));
    let (_o, _) = go(&env, &toolbox(&[("library_tag", Level::Ask)]), calls(vec![("library_tag", json!({ "items": fx.items, "add": ["就业"] }))]), "打标签");
    let card = env.cards.lock().unwrap()[0].clone();
    let (plan, checked) = env.applied.lock().unwrap()[0].clone();
    assert_eq!(plan, Plan::of_card(&card), "确认时用的就是卡上存的那一份");
    assert_eq!(checked, vec!["1".to_string(), "2".to_string()]);
    // 只做了勾的那两项：前两条有、第三条没有
    assert!(tags(&fx.state, fx.items[0]).contains(&"就业".into()) && tags(&fx.state, fx.items[1]).contains(&"就业".into()));
    assert!(tags(&fx.state, fx.items[2]).is_empty());
    // 卡在库里存一份（App 重开以后接着做）也是同一份：存下读回来不变
    let back: AskCard = serde_json::from_value(serde_json::to_value(&card).unwrap()).unwrap();
    assert_eq!(Plan::of_card(&back), plan);
    // 停在卡上、App 重开以后才答：先用一句占位，真做完换掉
    let a = Answer { kind: "change".into(), checked: vec!["1".into()], ..Default::default() };
    assert_eq!(card.result_text(&a), "站主勾了 1 项。");
}

#[test]
fn a_tool_that_cannot_be_undone_cannot_be_set_to_auto() {
    let fx = fixture("perms-set");
    fx.state
        .with_db(|c| {
            assert!(perms::set_in(c, "concept_start", Level::Auto).unwrap_err().contains("不能设成直接做"));
            assert!(perms::set_in(c, "write_file", Level::Ask).unwrap_err().contains("项目"), "项目里的规矩只看不改");
            assert!(perms::set_in(c, "nope", Level::Ask).is_err());
            let rows = perms::set_in(c, "library_tag", Level::Never)?;
            assert_eq!(rows.iter().find(|r| r.tool == "library_tag").unwrap().level, Level::Never);
            perms::set_in(c, "concept_start", Level::Never)?;
            let rows = perms::rows(&perms::load_in(c));
            let row = |n: &str| rows.iter().find(|r| r.tool == n).unwrap().clone();
            assert_eq!(row("concept_start").level, Level::Never);
            assert_eq!(row("library_collect").level, Level::Auto);
            assert!(row("write_file").fixed && row("write_file").level == Level::Auto);
            assert!(row("project_init").fixed && row("project_init").level == Level::Ask);
            assert!(!row("library_tag").fixed);
            assert_eq!(row("kb_place").plugin, "kb");
            assert_eq!(row("chat_preset").label, "换预设");
            Ok(())
        })
        .unwrap();
    // 设置被改坏了（不能撤的写成 auto）：不认，照默认问
    let saved: Saved = [("concept_start".to_string(), Level::Auto)].into_iter().collect();
    assert_eq!(Toolbox::for_chat(false).with_perms(&saved).level("concept_start"), Some(Level::Ask));
}

/// 花钱的门槛：假的环境，计划里带一笔钱
struct Costly {
    usd: Option<f64>,
    ok: bool,
    spend_cards: Mutex<Vec<AskCard>>,
    applied: AtomicUsize,
}

impl Env for Costly {
    fn library_search(&self, _q: &str, _l: usize) -> Result<Vec<crate::harness::tools::LibHit>, String> {
        Ok(Vec::new())
    }
    fn library_item(&self, _id: i64) -> Result<String, String> {
        Err("无".into())
    }
    fn kb_search(&self, _q: &str, _l: usize, _v: bool) -> Result<crate::harness::tools::KbFound, String> {
        Err("无".into())
    }
    fn kb_read(&self, _r: &crate::harness::tools::KbRead) -> Result<String, String> {
        Err("无".into())
    }
    fn kb_chapter(&self, _p: i64) -> Result<(String, String), String> {
        Err("无".into())
    }
    fn web_search(&self, _q: &str, _l: usize) -> Result<(String, usize), String> {
        Err("无".into())
    }
    fn web_fetch(&self, _a: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        Err("无".into())
    }
    fn change_plan(&self, tool: &str, _input: &Value) -> Result<Plan, String> {
        let item = harness::perms::ChangeItem { id: "1".into(), target: "一章".into(), field: "概念研究".into(), before: None, after: Some("开始".into()), op: json!({}) };
        Ok(Plan { tool: tool.into(), title: "开概念研究 · 1 项".into(), items: vec![item], spend: Some(Spend { usd: self.usd, what: "开概念研究".into(), ..Default::default() }) })
    }
    fn change_apply(&self, plan: &Plan, _checked: &[String]) -> Result<Applied, String> {
        self.applied.fetch_add(1, Ordering::SeqCst);
        Ok(Applied { row: harness::perms::Row { id: "r".into(), tool: plan.tool.clone(), summary: "开了".into(), undoable: false, ..Default::default() }, said: "开了".into() })
    }
    fn spend_ok(&self, card: &AskCard) -> bool {
        self.spend_cards.lock().unwrap().push(card.clone());
        self.ok
    }
    fn ask(&self, _gate: &Gate) -> Reply {
        Reply::Answered(Answer { kind: "change".into(), checked: vec!["1".into()], ..Default::default() })
    }
}

fn costly(usd: Option<f64>, ok: bool) -> Costly {
    Costly { usd, ok, spend_cards: Mutex::default(), applied: AtomicUsize::new(0) }
}

#[test]
fn auto_still_passes_the_spend_threshold() {
    // Auto（这里拿一个能 Auto 的工具带上一笔钱）：超过门槛照样问；不答应就不做
    let tb = toolbox(&[]);
    let env = costly(Some(2.0), false);
    let (o, _) = go(&env, &tb, calls(vec![("library_tag", json!({}))]), "开");
    assert_eq!(env.spend_cards.lock().unwrap().len(), 1);
    assert_eq!(env.applied.load(Ordering::SeqCst), 0);
    assert!(results(&o)[0].contains("没答应花这笔钱"), "{:?}", results(&o));
    let env = costly(Some(2.0), true);
    go(&env, &tb, calls(vec![("library_tag", json!({}))]), "开");
    assert_eq!(env.applied.load(Ordering::SeqCst), 1);
    // 算不出要花多少也问；门槛以下不问
    let env = costly(None, false);
    go(&env, &tb, calls(vec![("library_tag", json!({}))]), "开");
    assert_eq!((env.spend_cards.lock().unwrap().len(), env.applied.load(Ordering::SeqCst)), (1, 0));
    let env = costly(Some(0.1), false);
    go(&env, &tb, calls(vec![("library_tag", json!({}))]), "开");
    assert_eq!((env.spend_cards.lock().unwrap().len(), env.applied.load(Ordering::SeqCst)), (0, 1));
    // 开概念研究（不能撤，默认 Ask）：改库卡确认了，花钱的卡再问一次
    let env = costly(Some(2.0), false);
    let (o, _) = go(&env, &tb, calls(vec![("concept_start", json!({ "text": "t", "skill": "s", "chapter": "1" }))]), "开概念研究");
    assert_eq!(env.spend_cards.lock().unwrap().len(), 1);
    assert_eq!(env.applied.load(Ordering::SeqCst), 0);
    assert!(results(&o)[0].contains("没做成") || results(&o)[0].contains("没答应"), "{:?}", results(&o));
}

#[test]
fn knowledge_base_steps_undo_without_deleting_the_original() {
    let fx = fixture("perms-kb");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let seq = vec![("kb_place", json!({ "materials": [fx.material], "kb": "就业" })), ("kb_stage", json!({ "materials": [fx.material], "stage": 2 }))];
    let (o, _) = go(&env, &toolbox(&[]), calls(seq), "整理知识库");
    assert_eq!(o.changes.len(), 2, "{:?}", results(&o));
    let m = || fx.state.with_db(|c| Ok(kbs::materials(c, None)?.into_iter().next().unwrap())).unwrap();
    assert!(m().kbs.contains(&fx.other) && m().kbs.contains(&fx.kb));
    assert_eq!(m().stage, 2);
    save(&fx, &o);
    perms::undo_change(&fx.state, &fx.conv, &o.changes[1].id).unwrap();
    assert_eq!(m().stage, 0);
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    assert_eq!(m().kbs, vec![fx.kb.clone()], "从「就业」移出，原来的库里还在");
    // 没有这个库：试不过，原因交回
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("kb_place", json!({ "materials": [fx.material], "kb": "没有的库" }))]), "放");
    assert!(results(&o)[0].contains("没有叫「没有的库」的知识库"), "{:?}", results(&o));
    // 不在项目里：path 用不了
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("kb_add", json!({ "kb": "就业", "path": "a.md" }))]), "种");
    assert!(results(&o)[0].contains("只在项目里"), "{:?}", results(&o));
}

/// 换预设（第 15 期）：换的是这段对话的（`conversations.preset`），撤销换回原来的——没换过就回到 NULL（跟着角色）
#[test]
fn switching_the_preset_can_be_switched_back() {
    let fx = fixture("perms-preset");
    let setup = fx.state.with_db(|c| crate::gateway::presets::load_in(c)).unwrap();
    let conv = || fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
    let now = conv().preset_effective;
    assert_eq!((conv().preset, now.as_str()), (None, crate::gateway::presets::DAILY), "新对话跟着角色");
    let other = setup.presets.iter().find(|p| p.id != now).unwrap().clone();
    let other_conv = fx.state.with_db(|c| store::create(c, "别的", "pith", &[], None, None, NOW)).unwrap();
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("chat_preset", json!({ "preset": other.name }))]), "换便宜点的");
    assert_eq!(o.changes.len(), 1, "{:?}", results(&o));
    assert_eq!((conv().preset.as_deref(), conv().preset_effective.as_str()), (Some(other.id.as_str()), other.id.as_str()));
    let untouched = fx.state.with_db(|c| store::get(c, &other_conv)).unwrap();
    assert_eq!((untouched.preset, untouched.preset_effective.as_str()), (None, now.as_str()), "别的对话不跟着换");
    assert_eq!(fx.state.with_db(|c| store::role_get(c, "pith")).unwrap().model, now, "角色自己的不动");
    save(&fx, &o);
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    assert_eq!((conv().preset, conv().preset_effective), (None, now.clone()), "撤销回到 NULL");
    // 已经是这个了：不用改
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("chat_preset", json!({ "preset": now }))]), "换");
    assert!(results(&o)[0].starts_with("不用改"), "{:?}", results(&o));
    // 换过一次再换：撤销第二次回到第一次换的
    fx.state.with_db(|c| store::set_preset(c, &fx.conv, Some("qwen"))).unwrap();
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("chat_preset", json!({ "preset": "terra" }))]), "换");
    save(&fx, &o);
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    assert_eq!(conv().preset.as_deref(), Some("qwen"));
}

/// 写的工具只在一处查权限：`.change_apply(` 只有 `harness/perms.rs` 调，`perms::call` 只有 `run_one`（`harness/tools/run.rs`）调，
/// App 里真改库的 `changes::apply` 只有 `ChatEnv::change_apply` 调
#[test]
fn every_write_goes_through_the_one_permission_check() {
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let name = p.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().to_string_lossy().replace('\\', "/");
                if !name.contains("/tests") && !name.ends_with("acceptance.rs") {
                    out.push((name, std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
    }
    let mut files = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let users = |needle: &str| -> Vec<String> { files.iter().filter(|(_, s)| s.contains(needle)).map(|(n, _)| n.clone()).collect() };
    assert_eq!(users(".change_apply("), ["src/harness/perms.rs"]);
    assert_eq!(users("perms::call("), ["src/harness/tools/run.rs"]);
    assert_eq!(users("changes::apply("), ["src/chat/env.rs"]);
    // 报告种进知识库只在照计划做的那一处（`report_write` 写报告本身不种）
    assert_eq!(users("report::plant("), ["src/chat/changes/report.rs"]);
    // 每个由权限管的工具在 `run_one` 里都没有自己的分支（只能走 `perms::call`）
    let tools = &files.iter().find(|(n, _)| n == "src/harness/tools/run.rs").unwrap().1;
    assert!(tools.contains("fn run_one("), "run_one 不在 harness/tools/run.rs 里了");
    for t in TOOLS.iter().filter(|t| harness::perms::managed(t)) {
        assert!(!tools.contains(&format!("\"{}\" =>", t.name)), "{} 在 run_one 里有自己的分支", t.name);
    }
    // 权限表上的每一行（连项目里只看不改的那几个）都有名字
    for t in TOOLS.iter().filter(|t| t.writes.is_some()) {
        assert!(!harness::perms::label(t.name).is_empty(), "{} 在权限表上没有名字", t.name);
    }
}

/// 报告种进知识库照 `report_write` 的档：Never 报告照写、不进库；Ask 出改库卡，勾了才种；Auto（默认）直接种、回答里一行，
/// 撤销 = 移出知识库（报告留着）
#[test]
fn planting_a_report_follows_its_permission() {
    let report = json!({ "action": "new", "title": "分工", "short": "分工受市场限制。", "blocks": [{ "type": "para", "text": "一段。" }] });
    let planted = |fx: &Fx| {
        fx.state
            .with_db(|c| {
                let uid = crate::report::store::of_conversation(c, &fx.conv)?.ok_or("报告没写")?;
                kbs::by_source(c, crate::report::SOURCE, &uid)
            })
            .unwrap()
    };
    let cancel = AtomicBool::new(false);
    // Never：工具还在，报告照写，不进知识库
    let fx = fixture("perms-report-never");
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let tb = toolbox(&[("report_write", Level::Never)]);
    assert!(tb.specs_for(true).iter().any(|s| s.name == "report_write"));
    let (o, rows) = go(&env, &tb, calls(vec![("report_write", report.clone())]), "写报告");
    assert!(o.report.is_some() && rows.is_empty() && planted(&fx).is_none(), "{:?}", results(&o));
    assert!(results(&o)[0].contains("不进知识库"));
    // Ask：出改库卡，勾了才种
    let fx = fixture("perms-report-ask");
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let (o, rows) = go(&env, &toolbox(&[("report_write", Level::Ask)]), calls(vec![("report_write", report.clone())]), "写报告");
    assert_eq!(env.cards.lock().unwrap()[0].tool, "report_write");
    assert!(o.report.is_some() && rows.len() == 1 && planted(&fx).is_some());
    // Ask、一项都没勾：报告写了，没种
    let fx = fixture("perms-report-ask-no");
    let env = scripted(&fx.state, &fx.conv, &cancel, check(Some(0)));
    let (o, _) = go(&env, &toolbox(&[("report_write", Level::Ask)]), calls(vec![("report_write", report.clone())]), "写报告");
    assert!(o.report.is_some() && planted(&fx).is_none());
    assert!(results(&o)[0].contains("没让它进知识库"), "{:?}", results(&o));
    // Auto：直接种；撤销那一行 = 移出知识库，报告还在
    let fx = fixture("perms-report-auto");
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, rows) = go(&env, &toolbox(&[]), calls(vec![("report_write", report)]), "写报告");
    assert_eq!(rows.len(), 1);
    assert!(planted(&fx).is_some());
    save(&fx, &o);
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    assert!(planted(&fx).is_none());
    assert!(fx.state.with_db(|c| crate::report::store::of_conversation(c, &fx.conv)).unwrap().is_some(), "报告本身不删");
}

/// 停在改库卡上（点了停、App 退了）：卡和这一批结果存下，库没改；以后答了，照存下的那张卡做，结果换掉占位的那一句，那一行并进回答
#[test]
fn a_change_card_answered_after_a_restart_is_done_from_the_saved_card() {
    use crate::gateway::Part;
    let fx = fixture("perms-resume");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, Box::new(|_| Reply::Interrupted));
    let tb = toolbox(&[("library_tag", Level::Ask)]);
    let (o, _) = go(&env, &tb, calls(vec![("library_tag", json!({ "items": fx.items, "add": ["就业"] }))]), "打标签");
    assert!(o.waiting);
    let asked = o.asks[0].clone();
    assert_eq!(asked.card.kind, "change");
    assert!(fx.items.iter().all(|i| tags(&fx.state, *i).is_empty()), "停在卡上：库没改");
    let body = run::reply_body(&o, "模拟", None, &[]);
    let message = fx.state.with_db(|c| store::add_message_id(c, &fx.conv, "pith", &body, NOW)).unwrap();
    let results = vec![Part::ToolResult { call_id: asked.call_id.clone(), output: harness::ask::PLACEHOLDER.into(), is_error: false, images: Vec::new() }];
    let pending = store::Pending { message, call_id: asked.call_id.clone(), card: serde_json::to_value(&asked.card).unwrap(), results: serde_json::to_value(&results).unwrap() };
    let a = Answer { kind: "change".into(), checked: vec!["1".into(), "3".into()], ..Default::default() };
    let r = run::resume_of(&pending, Some(a.clone())).unwrap();
    assert!(matches!(&r.results.parts[0], Part::ToolResult { output, .. } if output == "站主勾了 2 项。"));
    // 接着开的一回（`run::answer`）：照卡上存的那一份做
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, calls(Vec::new()));
    let mut meter = Meter::new(&temp_dir("perms-resume-meter"), 30.0, Default::default());
    meter.now = || NOW.into();
    let sink = |_e: Event| {};
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &meter, conversation: None, env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let (text, error, row) = harness::perms::settle(&ctx, &r.asked.card, &a);
    assert!(!error && text.starts_with("站主只勾了 2 项（共 3 项）"), "{text}");
    assert_eq!(env.applied.lock().unwrap()[0].0, Plan::of_card(&asked.card));
    let tagged: Vec<bool> = fx.items.iter().map(|i| !tags(&fx.state, *i).is_empty()).collect();
    assert_eq!(tagged, [true, false, true]);
    let merged = run::resumed(&body, &r, Outcome { changes: vec![row.unwrap()], ..Default::default() }, &tb);
    assert_eq!(merged.changes.len(), 1);
    assert_eq!(merged.asks[0].answer.as_ref().unwrap().checked, a.checked);
}

/// 种进来的网页（这段对话取回过的那一页，不联网）
fn page(fx: &Fx, url: &str) -> i64 {
    fx.state
        .with_db(|c| {
            let p = crate::web::store::NewPage { url, final_url: url, title: "Trust and Turnout", sha256: "abc", ext: "html", kind: "html", fetched_at: NOW, blocks: vec![crate::web::store::NewBlock { role: "body".into(), text: "Trust matters.".into(), ..Default::default() }], ..Default::default() };
            crate::web::store::save(c, &p, Some(&fx.conv))
        })
        .unwrap()
}

fn kbs_of(fx: &Fx, uid: &str) -> Option<Vec<String>> {
    fx.state.with_db(|c| Ok(kbs::material_get(c, uid).ok().map(|m| m.kbs))).unwrap()
}

#[test]
fn undoing_a_fresh_plant_keeps_it_where_it_was_placed_later() {
    let fx = fixture("perms-fresh");
    let url = "https://example.org/trust";
    page(&fx, url);
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("kb_add", json!({ "kb": "读书", "url": url }))]), "种");
    assert_eq!(o.changes.len(), 1, "{:?}", results(&o));
    assert!(o.changes[0].undoable);
    save(&fx, &o);
    let uid = o.changes[0].undo["steps"][0]["material"].as_str().unwrap().to_string();
    assert_eq!(o.changes[0].undo["steps"][0]["fresh"], json!(true));
    // 后来站主自己把它放进了「就业」
    fx.state.with_db(|c| kbs::material_link(c, &uid, &fx.other, NOW).map(|_| ())).unwrap();
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    assert_eq!(kbs_of(&fx, &uid), Some(vec![fx.other.clone()]), "只从「读书」移出，「就业」里的留着");
    // 已经在「就业」里了：不出撤销，说已经在了
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("kb_add", json!({ "kb": "就业", "url": url }))]), "种");
    assert!(!o.changes[0].undoable && o.changes[0].undo.is_null());
    assert!(results(&o)[0].contains("已经在那个库里了"), "{:?}", results(&o));
}

#[test]
fn a_fresh_plant_alone_is_removed_on_undo() {
    let fx = fixture("perms-fresh-alone");
    let url = "https://example.org/alone";
    page(&fx, url);
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("kb_add", json!({ "kb": "读书", "url": url }))]), "种");
    save(&fx, &o);
    let uid = o.changes[0].undo["steps"][0]["material"].as_str().unwrap().to_string();
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    assert_eq!(kbs_of(&fx, &uid), None);
    // 原件（网页快照）还在
    let left: i64 = fx.state.with_db(|c| c.query_row("SELECT COUNT(*) FROM web_pages", [], |r| r.get(0)).map_err(crate::common::err)).unwrap();
    assert_eq!(left, 1);
}

#[test]
fn a_row_undone_by_command_z_is_not_redone_by_shift_command_z() {
    let fx = fixture("perms-redo");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("library_tag", json!({ "items": [fx.items[0]], "add": ["就业"] }))]), "打标签");
    save(&fx, &o);
    crate::edit::commands::step_back(&fx.state, false).unwrap();
    assert!(tags(&fx.state, fx.items[0]).is_empty());
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    // ⌘⇧Z：那一步已经从重做那一摞拿掉了
    assert!(crate::edit::commands::step_back(&fx.state, true).is_err() || tags(&fx.state, fx.items[0]).is_empty());
    assert!(tags(&fx.state, fx.items[0]).is_empty());
}

#[test]
fn a_merge_undone_after_a_restart_reindexes_both() {
    let fx = fixture("perms-merge");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (master, other) = (fx.items[0], fx.items[1]);
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("library_merge", json!({ "master": master, "others": [other] }))]), "合并");
    let refs = o.changes[0].undo["refs"].as_array().unwrap().clone();
    assert!(refs.contains(&json!(["item", master])) && refs.contains(&json!(["item", other])), "{refs:?}");
    save(&fx, &o);
    // App 重开过：这一摞空了，照存下的 changeset 撤
    fx.state.history.lock().unwrap().clear();
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    assert!(fx.state.with_db(|c| crate::library::item_get(c, other)).unwrap().deleted_at.is_none());
    let hits = fx.state.with_db(|c| super::env::search_library(c, "Moral Sentiments", 5)).unwrap();
    assert!(hits.iter().any(|h| h.id == other), "被并掉的那条又搜得到");
}

#[test]
fn checking_items_into_a_new_collection_brings_its_creation_along() {
    let fx = fixture("perms-dep");
    let cancel = AtomicBool::new(false);
    // 只勾「放进」，不勾「新集合」（第 1 项）
    let env = scripted(&fx.state, &fx.conv, &cancel, Box::new(|card: &AskCard| Reply::Answered(Answer { kind: "change".into(), checked: card.changes.iter().skip(1).map(|i| i.id.clone()).collect(), ..Default::default() })));
    let (o, _) = go(&env, &toolbox(&[("library_collect", Level::Ask)]), calls(vec![("library_collect", json!({ "collection": "就业", "add": fx.items }))]), "放进");
    assert_eq!(in_collection(&fx.state, "就业"), Some(3));
    assert!(results(&o)[0].contains("一起建了"), "{:?}", results(&o));
}

#[test]
fn a_kb_batch_is_all_or_nothing() {
    let fx = fixture("perms-kb-batch");
    let second = fx.state.with_db(|c| {
        let m = kbs::material_add(c, &Material { kb: fx.kb.clone(), kind: "note".into(), title: "第二份".into(), body: "x".into(), ..Default::default() }, NOW)?;
        c.query_row("SELECT id FROM kb_materials WHERE uid = ?1", [&m.uid], |r| r.get::<_, i64>(0)).map(|id| (id, m.uid)).map_err(crate::common::err)
    }).unwrap();
    let cancel = AtomicBool::new(false);
    // 卡出来以后，第二份被站主删了：真做时第二项失败，第一项也不留
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let first_uid = fx.state.with_db(|c| c.query_row("SELECT uid FROM kb_materials WHERE id = ?1", [fx.material], |r| r.get::<_, String>(0)).map_err(crate::common::err)).unwrap();
    // 计划先算好、再删第二份、再确认：用 harness 的 settle 走同一条路
    let plan = env.change_plan("kb_place", &json!({ "materials": [fx.material, second.0], "kb": "就业" })).unwrap();
    fx.state.with_db(|c| kbs::material_remove(c, &second.1, None)).unwrap();
    let model = MockModel::with_brain(catalog::model("anthropic/claude-sonnet-5-5").unwrap(), calls(Vec::new()));
    let mut meter = Meter::new(&temp_dir("perms-kb-batch-meter"), 30.0, Default::default());
    meter.now = || NOW.into();
    let sink = |_e: Event| {};
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &meter, conversation: None, env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let a = Answer { kind: "change".into(), checked: vec!["1".into(), "2".into()], ..Default::default() };
    let (text, error, row) = harness::perms::settle(&ctx, &plan.card(), &a);
    assert!(error && row.is_none(), "{text}");
    assert_eq!(kbs_of(&fx, &first_uid), Some(vec![fx.kb.clone()]), "第一份也没放进去");
}

#[test]
fn an_item_changed_after_the_card_is_not_done() {
    let fx = fixture("perms-stale");
    let cancel = AtomicBool::new(false);
    let item = fx.items[0];
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let plan = env.change_plan("library_update", &json!({ "changes": [{ "id": item, "field": "title", "value": "  国富论  " }, { "id": fx.items[1], "field": "title", "value": "道德情操论" }] })).unwrap();
    assert_eq!(plan.items[0].after.as_deref(), Some("国富论"));
    // 卡出来以后站主改了第一条
    fx.state.with_db(|c| crate::edit::items_set_field(c, &[item], "title", "原富").map(|_| ())).unwrap();
    let applied = env.change_apply(&plan, &[]).unwrap();
    assert!(applied.said.contains("又改过，没做"), "{}", applied.said);
    let title = |i: i64| fx.state.with_db(|c| crate::library::item_get(c, i)).unwrap().title;
    assert_eq!(title(item).as_deref(), Some("原富"));
    assert_eq!(title(fx.items[1]).as_deref(), Some("道德情操论"), "照卡写进去的值是去了空白的");
    // 都改过了：整步不做
    let plan = env.change_plan("library_update", &json!({ "changes": [{ "id": item, "field": "title", "value": "国富论" }] })).unwrap();
    fx.state.with_db(|c| crate::edit::items_set_field(c, &[item], "title", "原富（严复译）").map(|_| ())).unwrap();
    assert!(env.change_apply(&plan, &[]).unwrap_err().contains("都没做"));
}

/// 角色自带预设也能换（第 14 期的「拒绝」去掉了）：卡上写「这段对话」，原来的是这段对话真在用的
#[test]
fn a_role_with_its_own_preset_can_still_switch_this_conversation() {
    let fx = fixture("perms-role-preset");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    fx.state.with_db(|c| store::role_save(c, &crate::chat::store::Role { model: "neon".into(), ..store::role_get(c, "pith")? }, NOW).map(|_| ())).unwrap();
    let plan = env.change_plan("chat_preset", &json!({ "preset": "英文 · Terra" })).unwrap();
    assert_eq!(plan.items[0].target, "这段对话");
    assert_eq!(plan.items[0].before.as_deref(), Some("英文研究 · Neon"), "原来的是这段对话真在用的（角色的）");
    assert_eq!(plan.items[0].after.as_deref(), Some("英文 · Terra"));
    env.change_apply(&plan, &[]).unwrap();
    let conv = fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
    assert_eq!((conv.preset.as_deref(), conv.preset_effective.as_str()), (Some("terra"), "terra"));
    // 卡出来以后站主自己在输入框下面换过：照卡上「原来的」比，对不上不做
    let plan = env.change_plan("chat_preset", &json!({ "preset": "研究主力 · Qwen4-Max" })).unwrap();
    fx.state.with_db(|c| store::set_preset(c, &fx.conv, Some("step"))).unwrap();
    assert!(env.change_apply(&plan, &[]).is_err());
    assert_eq!(fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap().preset.as_deref(), Some("step"));
}

#[test]
fn a_run_cut_off_by_quitting_keeps_its_change_rows() {
    use std::sync::Arc;
    let fx = fixture("perms-half");
    fx.state.with_db(|c| store::add_message(c, &fx.conv, "you", &json!({ "text": "打标签" }), NOW).map(|_| ())).unwrap();
    let row = harness::perms::Row { id: "r1".into(), tool: "library_tag".into(), summary: "加减标签 · 改了 1 条".into(), undoable: true, undo: json!({ "kind": "library", "step": "s" }), ..Default::default() };
    let view = run::LiveView { text: "打了一半".into(), changes: vec![row.shown()], kept: vec![row.clone()], ..Default::default() };
    assert!(serde_json::to_value(&view).unwrap().get("kept").is_none(), "带怎么撤的不给界面");
    let runs = run::Runs::default();
    runs.watch(&fx.conv, Arc::new(Mutex::new(view)), Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
    let left = runs.abandon();
    assert_eq!(fx.state.with_db(|c| run::save_half(c, &left[0], NOW)), Ok(true));
    let conv = fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
    assert_eq!(conv.messages.last().unwrap().body["changes"][0]["undo"]["step"], json!("s"));
}

#[test]
fn a_resumed_run_that_fails_before_the_card_says_nothing_was_done() {
    use crate::gateway::Part;
    let card = AskCard { kind: "change".into(), tool: "library_tag".into(), ..Default::default() };
    let a = Answer { kind: "change".into(), checked: vec!["1".into()], ..Default::default() };
    let r = run::Resume {
        message: 1,
        results: Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "c1".into(), output: "站主勾了 1 项。".into(), is_error: false, images: Vec::new() }] },
        asked: harness::Asked { card, call_id: "c1".into(), answer: Some(a), retired: false },
    };
    let out = |r: &run::Resume| match &r.results.parts[0] {
        Part::ToolResult { output, .. } => output.clone(),
        _ => String::new(),
    };
    assert!(out(&run::changed_or_not(&r, &[], "接口没填密钥")).starts_with("没做：这一回没起来（接口没填密钥）"));
    let row = harness::perms::Row { tool: "library_tag".into(), summary: "加减标签 · 改了 1 条".into(), ..Default::default() };
    assert!(out(&run::changed_or_not(&r, &[row], "存不进")).contains("做了（加减标签 · 改了 1 条）"));
}

#[test]
fn project_rows_show_what_they_really_do() {
    let rows = perms::rows(&Saved::new());
    let row = |n: &str| rows.iter().find(|r| r.tool == n).unwrap().clone();
    assert_eq!(row("takeover_read").level, Level::Auto, "接回交接单不问站主");
    assert_eq!(row("takeover_read").undo, harness::perms::Undo::None, "种进知识库那部分撤销这一回撤不了");
    assert_eq!(row("inbox_plant").undo, harness::perms::Undo::None);
    assert_eq!(row("inbox_plant").level, Level::Auto);
    assert_eq!(row("undo_round").undo, harness::perms::Undo::Round);
    assert_eq!(row("propose_skill").level, Level::Ask);
}

/// 花钱的门槛和 agent-engine 一样：一次超过 $0.5、算不出，或这一类活 24 小时已花的加这一次超过 $5；会超月上限也问
#[test]
fn spend_threshold_counts_the_last_day() {
    let s = |usd: Option<f64>, day: f64, over: bool| Spend { usd, over_budget: over, day_usd: day, ..Default::default() };
    assert!(!s(Some(0.4), 0.0, false).asks());
    assert!(s(Some(0.4), 4.8, false).asks(), "24 小时里已花 $4.8，再来 $0.4");
    assert!(!s(Some(0.4), 4.5, false).asks());
    assert!(s(Some(0.6), 0.0, false).asks() && s(None, 0.0, false).asks() && s(Some(0.1), 0.0, true).asks());
    // 确认时的新报价：卡上不问、新的要问，或贵出 $0.5 才重新问；卡上问过、站主答应过的照旧
    assert!(s(Some(0.3), 0.0, true).changed_from(&s(Some(0.3), 0.0, false)));
    assert!(s(Some(1.4), 0.0, false).changed_from(&s(Some(0.8), 0.0, false)));
    assert!(!s(Some(0.8), 0.0, false).changed_from(&s(Some(0.8), 0.0, false)));
    assert!(s(None, 0.0, false).changed_from(&s(Some(0.3), 0.0, false)));
}

/// 开概念研究：24 小时合计从账本里按用途取；确认时拿新报价再过一次，要重新问的不开
#[test]
fn concept_start_requotes_when_confirmed() {
    use std::sync::atomic::AtomicBool as Flag;
    let fx = fixture("perms-concept-requote");
    // 账本：24 小时内概念研究花了 $4.8，别的活和两天前的不算
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let line = |at: i64, purpose: &str, usd: f64| format!("{{\"at\":\"{}\",\"purpose\":\"{purpose}\",\"model\":\"m\",\"tokens\":{{\"input\":1,\"output\":1}},\"costUsd\":{usd}}}\n", crate::text::iso_from_unix(at, 0));
    std::fs::create_dir_all(fx.state.paths.root.join("agent")).unwrap();
    std::fs::write(fx.state.paths.root.join("agent/usage.jsonl"), line(now - 3600, "concept", 4.0) + &line(now - 600, "concept_search", 0.8) + &line(now - 600, "chat_web", 9.0) + &line(now - 2 * 86_400, "concept", 9.0)).unwrap();
    let over = Flag::new(false);
    let went = AtomicUsize::new(0);
    let starter = |_s: &super::changes::Start, go: bool| {
        if go {
            went.fetch_add(1, Ordering::SeqCst);
        }
        Ok(super::changes::Started { usd: Some(0.4), over_budget: over.load(Ordering::SeqCst), said: "开了".into() })
    };
    let cancel = AtomicBool::new(false);
    let mut env = chat_env(&fx.state, &fx.conv, &cancel);
    env.starter = Some(Box::new(starter));
    let input = json!({ "text": "t", "skill": "s", "chapter": "1" });
    let plan = env.change_plan("concept_start", &input).unwrap();
    let spend = plan.spend.clone().unwrap();
    assert!((spend.day_usd - 4.8).abs() < 1e-9 && spend.asks(), "{spend:?}");
    // 卡出来时不用问，确认前这个月花到了上限：不开，让模型重新提
    std::fs::write(fx.state.paths.root.join("agent/usage.jsonl"), "").unwrap();
    let plan = env.change_plan("concept_start", &input).unwrap();
    assert!(!plan.spend.as_ref().unwrap().asks());
    over.store(true, Ordering::SeqCst);
    let e = env.change_apply(&plan, &[]).unwrap_err();
    assert!(e.contains("重新调一次 concept_start"), "{e}");
    assert_eq!(went.load(Ordering::SeqCst), 0);
    // 报价没变：开
    over.store(false, Ordering::SeqCst);
    env.change_apply(&plan, &[]).unwrap();
    assert_eq!(went.load(Ordering::SeqCst), 1);
}

/// 卡出来以后条目进了回收站、集合删了：那几项不做（不在回收站里的条目上加标签、不放进删了的集合）
#[test]
fn items_trashed_or_collections_removed_after_the_card_are_skipped() {
    let fx = fixture("perms-stale-trash");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let plan = env.change_plan("library_tag", &json!({ "items": [fx.items[0], fx.items[1]], "add": ["就业"] })).unwrap();
    fx.state.with_db(|c| crate::edit::trash(c, &[crate::edit::Target::item(fx.items[1])]).map(|_| ())).unwrap();
    let applied = env.change_apply(&plan, &[]).unwrap();
    assert!(applied.said.contains("又改过，没做"), "{}", applied.said);
    assert_eq!(tags(&fx.state, fx.items[0]), ["就业"]);
    assert!(tags(&fx.state, fx.items[1]).is_empty(), "回收站里的不加");
    // 放进一个卡出来以后删掉的集合：整步不做
    let coll = fx.state.with_db(|c| crate::edit::collection_create(c, "就业", None)).unwrap();
    let plan = env.change_plan("library_collect", &json!({ "collection": "就业", "add": [fx.items[2]] })).unwrap();
    fx.state.with_db(|c| c.execute("UPDATE collections SET deleted_at = ?2 WHERE id = ?1", rusqlite::params![coll, NOW]).map(|_| ()).map_err(crate::common::err)).unwrap();
    assert!(env.change_apply(&plan, &[]).unwrap_err().contains("都没做"));
    assert_eq!(fx.state.with_db(|c| c.query_row("SELECT COUNT(*) FROM collection_items", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap(), 0);
}

/// 项目里的文件种进知识库：确认时再认一遍，卡出来以后换成指向项目外面的软链接的不种
#[test]
fn a_project_file_swapped_for_an_outside_link_is_not_planted() {
    let fx = fixture("perms-kb-file-link");
    let root = fx._dir.join("proj");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    std::fs::write(root.join("a.md"), "# 笔记\n\n分工。\n").unwrap();
    let outside = fx._dir.join("secret.md");
    std::fs::write(&outside, "# 外面\n\n不该进来。\n").unwrap();
    let cancel = AtomicBool::new(false);
    let mut env = chat_env(&fx.state, &fx.conv, &cancel);
    env.files = Some(std::sync::Arc::new(crate::project::read::Files::new(vec![(root.clone(), true)])));
    // 没换过的照种
    let ok = env.change_plan("kb_add", &json!({ "kb": "读书", "path": "a.md" })).unwrap();
    env.change_apply(&ok, &[]).unwrap();
    let plan = env.change_plan("kb_add", &json!({ "kb": "就业", "path": "a.md" })).unwrap();
    std::fs::remove_file(root.join("a.md")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("a.md")).unwrap();
    assert!(env.change_apply(&plan, &[]).unwrap_err().contains("都没做"));
    let titles: Vec<String> = fx.state.with_db(|c| Ok(kbs::materials(c, None)?.into_iter().map(|m| m.title).collect())).unwrap();
    assert!(!titles.iter().any(|t| t.contains("外面")), "{titles:?}");
}
