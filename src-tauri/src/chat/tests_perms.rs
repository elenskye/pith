//! 写的工具和权限：Never 看不到、Ask 不点头库不变、勾一半做一半、Auto 能撤（⌘Z、
//! 回答里那一行）、试不过不出卡、回收站能撤、确认的卡是一步、不能撤的设不成 Auto、Auto 也过花钱的门槛、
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
use crate::harness::perms::{Applied, Level, Plan, Saved, Spend, Undo};
use crate::harness::tools::{Env, Toolbox};
use crate::harness::{self, AskCard, Ctx, Event, Limits, Outcome};
use crate::paths::DataPaths;

const NOW: &str = "2026-12-05T10:00:00.000Z";

struct Fx {
    _dir: TempDir,
    state: AppState,
    conv: String,
    items: Vec<i64>,
}

fn fixture(name: &str) -> Fx {
    let dir = temp_dir(name);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    let (conv, items) = state
        .with_db(|c| {
            let mut items = Vec::new();
            for t in ["Wealth of Nations", "Theory of Moral Sentiments", "Lectures on Jurisprudence"] {
                let i = crate::edit::item_create(c, "book", None)?;
                crate::edit::items_set_field(c, &[i], "title", t)?;
                items.push(i);
            }
            crate::search::rebuild(c).ok();
            let conv = store::create(c, "整理", NOW)?;
            Ok((conv, items))
        })
        .unwrap();
    Fx { _dir: dir, state, conv, items }
}

pub(super) fn chat_env<'a>(state: &'a AppState, conv: &str, cancel: &'a AtomicBool) -> env::ChatEnv<'a> {
    env::ChatEnv {
        state,
        app: None,
        conversation: Some(conv.into()),
        cancel,
        backfill: Box::new(|| {}),
        make_web: Box::new(|_| unreachable!()),
        web: std::sync::OnceLock::new(),
        silent_web: std::sync::OnceLock::new(),
        make_engine: Box::new(|| unreachable!()),
        engine: std::sync::OnceLock::new(),
        project: None,
        files: None,
        gate: None,
        undo: None,
        pen: Mutex::new(None),
        file_write: Default::default(),
        deck_entries: Default::default(),
        title: String::new(),
    }
}

pub(super) type Answering = Box<dyn Fn(&AskCard) -> Reply + Send + Sync>;

/// App 里的环境，站主怎么答卡由测试定；记下出过的卡、真做的计划、花钱的卡
pub(super) struct Scripted<'a> {
    pub(super) inner: env::ChatEnv<'a>,
    answer: Answering,
    pub(super) cards: Mutex<Vec<AskCard>>,
    pub(super) applied: Mutex<Vec<(Plan, Vec<String>)>>,
}

impl Env for Scripted<'_> {
    fn pith(&self, name: &str, input: &Value, interactive: bool, api_model: &str) -> Result<crate::pith_tools::Out, crate::pith_tools::ToolError> {
        self.inner.pith(name, input, interactive, api_model)
    }
    fn change_plan(&self, tool: &str, input: &Value) -> Result<Plan, String> {
        self.inner.change_plan(tool, input)
    }
    fn change_enabled(&self, tool: &str) -> Result<bool, String> {
        self.inner.change_enabled(tool)
    }
    fn change_apply(&self, plan: &Plan, checked: &[String]) -> Result<Applied, String> {
        self.applied.lock().unwrap().push((plan.clone(), checked.to_vec()));
        self.inner.change_apply(plan, checked)
    }
    fn ask(&self, gate: &Gate) -> Reply {
        self.cards.lock().unwrap().push(gate.card.clone());
        (self.answer)(gate.card)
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
    let mut meter = Meter::new(&temp_dir(&format!("perms-meter-{}", N.fetch_add(1, Ordering::Relaxed))), 30.0);
    meter.now = || NOW.into();
    let cancel = AtomicBool::new(false);
    let seen = Mutex::new(Vec::new());
    let sink = |e: Event| {
        if let Event::Change(r) = e {
            seen.lock().unwrap().push(r);
        }
    };
    let ctx = Ctx { model: &model, effort: None, meter: &meter, conversation: None, env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let o = harness::run(&ctx, &[SystemBlock { text: "测试".into(), cache: false }], toolbox, vec![Message::user(q)], "chat");
    (o, seen.into_inner().unwrap())
}

pub(super) fn toolbox(saved: &[(&str, Level)]) -> Toolbox {
    let saved: Saved = saved.iter().map(|(n, l)| (n.to_string(), *l)).collect();
    Toolbox::for_chat(false).with_perms(&saved).with_all_loaded()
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
    fx.state.with_db(|c| store::add_message(c, &fx.conv, "pith", &run::reply_body(o, "模拟", &[], &[]), NOW).map(|_| ())).unwrap();
}

#[test]
fn never_tools_are_not_shown_to_the_model() {
    let tb = toolbox(&[("pith_library_tag", Level::Never)]);
    assert!(!tb.specs_for(true).iter().any(|s| s.name == "pith_library_tag"));
    assert_eq!(tb.level("pith_library_tag"), None);
    // 默认：能撤的 Auto、不能撤的 Ask
    assert_eq!(tb.level("pith_library_collect"), Some(Level::Auto));
    assert_eq!(tb.level("chat_preset"), Some(Level::Auto));
    // 模型硬调也调不到
    let fx = fixture("perms-never");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let (o, rows) = go(&env, &tb, calls(vec![("pith_library_tag", json!({ "items": [fx.items[0]], "add": ["就业"] }))]), "打标签");
    assert!(results(&o).iter().any(|r| r.contains("没有叫 pith_library_tag 的工具")), "{:?}", results(&o));
    assert!(rows.is_empty() && env.applied.lock().unwrap().is_empty());
    assert!(tags(&fx.state, fx.items[0]).is_empty());
}

#[test]
fn ask_without_consent_changes_nothing_and_half_checked_does_half() {
    let fx = fixture("perms-ask");
    let tb = toolbox(&[("pith_library_tag", Level::Ask), ("pith_library_collect", Level::Ask)]);
    let cancel = AtomicBool::new(false);
    // 不要（全不勾）
    let env = scripted(&fx.state, &fx.conv, &cancel, check(Some(0)));
    let (o, rows) = go(&env, &tb, harness::brain::brain(), TIDY);
    let cards = env.cards.lock().unwrap().clone();
    assert_eq!(cards.len(), 2, "加标签、放进集合各一张改库卡");
    assert!(cards.iter().all(|c| c.kind == "change"));
    assert_eq!(cards[0].tool, "pith_library_tag");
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
    assert_eq!(o.changes[0].tool, "pith_library_tag");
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
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("pith_library_update", json!({ "changes": [{ "id": item, "field": "title", "value": "国富论" }] }))]), "改标题");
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
    let tb = toolbox(&[("pith_library_update", Level::Ask), ("pith_library_merge", Level::Ask)]);
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let seq = vec![
        ("pith_library_update", json!({ "changes": [{ "id": fx.items[0], "field": "itemType", "value": "not-a-type" }] })),
        ("pith_library_update", json!({ "changes": [{ "id": 999_999, "field": "title", "value": "x" }] })),
        ("pith_library_merge", json!({ "master": fx.items[0], "others": [fx.items[0]] })),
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
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("pith_library_trash", json!({ "items": [fx.items[1]] }))]), "删掉第二条");
    let deleted = |s: &AppState| s.with_db(|c| crate::library::item_get(c, fx.items[1])).unwrap().deleted_at.is_some();
    assert!(deleted(&fx.state));
    save(&fx, &o);
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    assert!(!deleted(&fx.state));
    let toolbox = Toolbox::for_chat(true);
    for bad in ["empty", "purge", "backup", "import", "export", "key", "secret"] {
        assert!(!toolbox.tools().iter().any(|t| t.name.contains(bad) && harness::perms::managed(&t.name).is_some()), "{bad}");
    }

}

#[test]
fn a_confirmed_card_is_one_undo_step() {
    let fx = fixture("perms-one-step");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let (o, _) = go(&env, &toolbox(&[("pith_library_tag", Level::Ask)]), calls(vec![("pith_library_tag", json!({ "items": fx.items, "add": ["就业", "待读"] }))]), "打标签");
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
    let (_o, _) = go(&env, &toolbox(&[("pith_library_tag", Level::Ask)]), calls(vec![("pith_library_tag", json!({ "items": fx.items, "add": ["就业"] }))]), "打标签");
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
            assert!(perms::set_in(c, "undo_round", Level::Ask).is_err());
            assert!(perms::set_in(c, "project_init", Level::Auto).is_err());
            assert!(perms::set_in(c, "pith_format_apply", Level::Auto).is_err());
            assert!(perms::set_in(c, "nope", Level::Ask).is_err());
            crate::metadata::put_setting(c, perms::KEY, Some(r#"{"retired_tool":"never","kb_place":"ask","kb_add":"auto","kb_stage":"never","deliver":"ask"}"#))?;
            perms::set_in(c, "pith_library_tag", Level::Never)?;
            let saved = perms::load_in(c);
            assert_eq!(saved.get("pith_library_tag"), Some(&Level::Never));
            for retired in ["retired_tool", "kb_place", "kb_add", "kb_stage", "deliver"] {
                assert!(!saved.contains_key(retired));
            }
            let tb = Toolbox::for_chat(false).with_perms(&saved).with_all_loaded();
            assert!(!tb.has("pith_library_tag"));
            assert_eq!(tb.level("pith_library_collect"), Some(Level::Auto));
            assert_eq!(tb.level("project_init"), Some(Level::Ask));
            Ok(())
        })
        .unwrap();
    // 设置被改坏了（不能撤的写成 auto）：不认，照默认问
    let saved: Saved = [("x".to_string(), Level::Auto)].into_iter().collect();
    assert!(!harness::perms::allowed(Undo::None, Level::Auto));
    assert_eq!(harness::perms::level_of(&saved, "x", Undo::None), Level::Ask);
}

#[test]
fn a_studio_write_obeys_ask_and_can_be_undone_from_the_reply() {
    let fx = fixture("perms-studio-write");
    let cancel = AtomicBool::new(false);
    let write = || calls(vec![("pith_save_note", json!({
        "markdown": "---\nclaim: 分层抽样\nconfidence: 高\n---\n## 结论\n各组都需要覆盖。\n## 依据\n试访记录。",
        "model": "deepseek-flash"
    }))]);
    let tb = toolbox(&[("pith_save_note", Level::Ask)]);
    let deny = scripted(&fx.state, &fx.conv, &cancel, check(Some(0)));
    let (rejected, _) = go(&deny, &tb, write(), "保存笔记");
    assert_eq!(deny.cards.lock().unwrap()[0].tool, "pith_save_note");
    assert_eq!(deny.cards.lock().unwrap()[0].changes[0].target, "分层抽样");
    assert!(rejected.changes.is_empty());
    assert!(crate::notes::scan(&fx.state.studio()).unwrap().is_empty());

    let allow = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let (turned, _) = go(&allow, &tb, write(), "保存笔记");
    assert_eq!(turned.changes.len(), 1, "{:?}", results(&turned));
    assert!(turned.changes[0].undoable);
    let studio = fx.state.studio();
    let notes = crate::notes::scan(&studio).unwrap();
    assert_eq!(notes.len(), 1);
    assert!(std::fs::read_to_string(&notes[0].path).unwrap().contains("model: \"claude-sonnet-5-5\""));
    save(&fx, &turned);
    perms::undo_change(&fx.state, &fx.conv, &turned.changes[0].id).unwrap();
    assert!(crate::notes::scan(&fx.state.studio()).unwrap().is_empty());

    let auto = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (turned, _) = go(&auto, &toolbox(&[]), write(), "保存笔记");
    assert!(auto.cards.lock().unwrap().is_empty());
    assert_eq!(turned.changes.len(), 1);
    assert!(turned.changes[0].undoable);
    save(&fx, &turned);
    let entry = turned.changes[0].undo["entry"].as_str().unwrap();
    assert!(crate::notes::log_undo(&fx.state.paths.root, &studio, entry).unwrap());
    perms::undo_change(&fx.state, &fx.conv, &turned.changes[0].id).unwrap();
    let conv = fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
    assert_eq!(conv.messages.last().unwrap().body["changes"][0]["undone"], true);
}

#[test]
fn change_cards_show_the_target_and_chinese_action() {
    let fx = fixture("perms-card-target");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(Some(0)));
    let tb = toolbox(&[("pith_report_write", Level::Ask)]);
    let cases = [
        ("pith_report_write", json!({"folder": "Reports/抽样", "file": "01-方法.md", "markdown": "方法"}), "Reports/抽样/01-方法.md", "写报告稿件"),
        ("pith_format_spec", json!({"action": "set", "name": "规范"}), "规范", "修改"),
        ("pith_format_spec", json!({"action": "delete", "name": "规范"}), "规范", "删除"),
        ("pith_format_plan", json!({"action": "save", "thesis": "Projects/论文.docx", "spec": "规范"}), "Projects/论文.docx", "保存"),
        ("pith_report_templates", json!({"action": "derive", "name": "新模板"}), "新模板", "派生模板"),
    ];
    for (name, input, target, field) in cases {
        let (out, _) = go(&env, &tb, calls(vec![(name, input)]), "核对改动卡");
        let item = &out.asks.first().unwrap_or_else(|| panic!("{name}: {:?}", results(&out))).card.changes[0];
        assert_eq!((item.target.as_str(), item.field.as_str()), (target, field), "{name}");
    }
}

#[test]
fn unchanged_studio_writes_have_no_change_row_even_after_asking() {
    let fx = fixture("perms-studio-noop");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let write = || calls(vec![("pith_report_write", json!({"folder": "Reports/抽样", "file": "01.md", "markdown": "# 方法"}))]);
    let (made, events) = go(&env, &toolbox(&[]), write(), "存稿件");
    assert_eq!(made.changes.len(), 1);
    assert_eq!(events.len(), 1);
    for level in [Level::Auto, Level::Ask] {
        let (same, events) = go(&env, &toolbox(&[("pith_report_write", level)]), write(), "再存一次");
        assert!(results(&same)[0].contains("已存"));
        assert_eq!(same.asks.len(), usize::from(level == Level::Ask));
        assert!(same.changes.is_empty() && events.is_empty() && same.artifacts.is_empty());
    }
}

#[test]
fn a_written_lab_can_be_opened_and_undone_from_its_row() {
    let fx = fixture("perms-lab");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let (name, spec, canvas) = crate::lab::tests::SAMPLES[0];
    let spec: Value = serde_json::from_str(spec).unwrap();
    let write = |spec: &Value, canvas: &str| calls(vec![("pith_lab_write", json!({"name": name, "spec": spec, "canvas": canvas}))]);
    // 没过检查的没有这一行
    let (o, rows) = go(&env, &toolbox(&[]), write(&spec, "function draw() {}"), "写坏的");
    assert!(o.changes.is_empty() && rows.is_empty(), "{:?}", results(&o));
    let (o, rows) = go(&env, &toolbox(&[]), write(&spec, canvas), "做实验");
    let row = &o.changes[0];
    let lab = row.lab.as_ref().unwrap_or_else(|| panic!("{:?}", results(&o)));
    assert_eq!((lab.name.as_str(), json!(lab.title)), (name, spec["title"].clone()));
    assert_eq!(crate::lab::list(&fx.state.studio()).unwrap()[0].id, lab.id);
    assert_eq!(rows[0].lab, row.lab, "正在答的时候就点得开");
    assert_eq!(serde_json::to_value(row.shown()).unwrap()["lab"]["name"], name);
    let id = row.id.clone();
    save(&fx, &o);
    let folder = fx.state.studio().lab().join(name);
    assert!(folder.join("spec.json").is_file());
    perms::undo_change(&fx.state, &fx.conv, &id).unwrap();
    assert!(!folder.join("spec.json").exists());
}

#[test]
fn reading_back_a_report_and_its_next_page_needs_no_confirmation() {
    let fx = fixture("perms-report-readback");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let args = json!({"folder": "不存在"});
    let next = json!({"folder": "不存在", "after": {"section": "text", "offset": 1}});
    let tb = toolbox(&[("pith_report_readback", Level::Ask)]);
    assert_eq!(tb.level("pith_report_readback"), None);
    let (o, _) = go(&env, &tb, calls(vec![("pith_report_readback", args), ("pith_report_readback", next)]), "读回报告");
    assert!(env.cards.lock().unwrap().is_empty());
    assert!(o.changes.is_empty());
    let results = results(&o);
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|text| text.contains("找不到报告文件夹")));
}

#[test]
fn reading_format_specs_needs_no_confirmation() {
    let fx = fixture("perms-format-list");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("pith_format_spec", json!({"action": "list"}))]), "列规范");
    assert!(env.cards.lock().unwrap().is_empty());
    assert!(o.changes.is_empty() && results(&o)[0].contains("规范"));
}

/// 花钱的门槛：假的环境，计划里带一笔钱
struct Costly {
    usd: Option<f64>,
    ok: bool,
    spend_cards: Mutex<Vec<AskCard>>,
    applied: AtomicUsize,
}

impl Env for Costly {
    fn change_plan(&self, tool: &str, _input: &Value) -> Result<Plan, String> {
        let item = harness::perms::ChangeItem { id: "1".into(), target: "一篇".into(), field: "标签".into(), before: None, after: Some("就业".into()), op: json!({}) };
        Ok(Plan { tool: tool.into(), title: "加减标签 · 1 项".into(), items: vec![item], spend: Some(Spend { usd: self.usd, what: "加减标签".into(), ..Default::default() }), ..Default::default() })
    }
    fn change_apply(&self, plan: &Plan, _checked: &[String]) -> Result<Applied, String> {
        self.applied.fetch_add(1, Ordering::SeqCst);
        Ok(Applied { row: harness::perms::Row { id: "r".into(), tool: plan.tool.clone(), summary: "开了".into(), undoable: false, ..Default::default() }, said: "开了".into(), artifacts: Vec::new(), items: plan.items.clone(), results: Vec::new() })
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
    let env = costly(Some(4.0), false);
    let (o, _) = go(&env, &tb, calls(vec![("pith_library_tag", json!({ "items": [1], "add": ["就业"] }))]), "开");
    assert_eq!(env.spend_cards.lock().unwrap().len(), 1);
    assert_eq!(env.applied.load(Ordering::SeqCst), 0);
    assert!(results(&o)[0].contains("没答应花这笔钱"), "{:?}", results(&o));
    let env = costly(Some(4.0), true);
    go(&env, &tb, calls(vec![("pith_library_tag", json!({ "items": [1], "add": ["就业"] }))]), "开");
    assert_eq!(env.applied.load(Ordering::SeqCst), 1);
    // 算不出要花多少也问；门槛以下不问
    let env = costly(None, false);
    go(&env, &tb, calls(vec![("pith_library_tag", json!({ "items": [1], "add": ["就业"] }))]), "开");
    assert_eq!((env.spend_cards.lock().unwrap().len(), env.applied.load(Ordering::SeqCst)), (1, 0));
    let env = costly(Some(0.1), false);
    go(&env, &tb, calls(vec![("pith_library_tag", json!({ "items": [1], "add": ["就业"] }))]), "开");
    assert_eq!((env.spend_cards.lock().unwrap().len(), env.applied.load(Ordering::SeqCst)), (0, 1));
}

/// 换预设（第 15 期）：换的是这段对话的（`conversations.preset`），撤销换回原来的——没换过就回到 NULL（跟着默认预设）
#[test]
fn switching_the_preset_can_be_switched_back() {
    let fx = fixture("perms-preset");
    let setup = fx.state.with_db(|c| crate::gateway::presets::load_in(c)).unwrap();
    let conv = || fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
    let now = conv().preset_effective;
    assert_eq!((conv().preset, now.as_str()), (None, crate::gateway::presets::DAILY), "新对话跟着默认预设");
    let other = setup.presets.iter().find(|p| p.id != now).unwrap().clone();
    let other_conv = fx.state.with_db(|c| store::create(c, "别的", NOW)).unwrap();
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("chat_preset", json!({ "preset": other.name }))]), "换便宜点的");
    assert_eq!(o.changes.len(), 1, "{:?}", results(&o));
    assert_eq!((conv().preset.as_deref(), conv().preset_effective.as_str()), (Some(other.id.as_str()), other.id.as_str()));
    let untouched = fx.state.with_db(|c| store::get(c, &other_conv)).unwrap();
    assert_eq!((untouched.preset, untouched.preset_effective.as_str()), (None, now.as_str()), "别的对话不跟着换");
    assert_eq!(fx.state.with_db(|c| store::effective_preset(c, None)).unwrap(), now, "对话默认预设保持原值");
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
    assert_eq!(users("perms::offered("), ["src/harness/tools/mod.rs"]);
    // 对话里经 `perms::call` 到 `Env::change_apply`；MCP 外部直接做（撤销照 ⌘Z），两处都只调 `changes::apply`
    assert_eq!(users("changes::apply("), ["src/chat/env/mod.rs", "src/pith_tools/library_write.rs"]);
    // 每个由权限管的工具在 `run_one` 里都没有自己的分支（只能走 `perms::call`）
    let tools = &files.iter().find(|(n, _)| n == "src/harness/tools/run.rs").unwrap().1;
    assert!(tools.contains("fn run_one("), "run_one 不在 harness/tools/run.rs 里了");
    for t in Toolbox::for_chat(true).with_all_loaded().tools().into_iter().filter(|t| harness::perms::managed(&t.name).is_some()) {
        assert!(!tools[..tools.find("fn pith_step(").unwrap()].contains(&format!("\"{}\" =>", t.name)), "{}", t.name);
        assert!(!harness::perms::label(&t.name).is_empty(), "{}", t.name);
    }

}

/// 停在改库卡上（点了停、App 退了）：卡和这一批结果存下，库没改；以后答了，照存下的那张卡做，结果换掉占位的那一句，那一行并进回答
#[test]
fn a_change_card_answered_after_a_restart_is_done_from_the_saved_card() {
    use crate::gateway::Part;
    let fx = fixture("perms-resume");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, Box::new(|_| Reply::Interrupted));
    let tb = toolbox(&[("pith_library_tag", Level::Ask)]);
    let (o, _) = go(&env, &tb, calls(vec![("pith_library_tag", json!({ "items": fx.items, "add": ["就业"] }))]), "打标签");
    assert!(o.waiting);
    let mut asked = o.asks[0].clone();
    asked.card.tool = "library_tag".into(); // 升级前存的卡。
    assert_eq!(asked.card.kind, "change");
    assert!(fx.items.iter().all(|i| tags(&fx.state, *i).is_empty()), "停在卡上：库没改");
    let body = run::reply_body(&o, "模拟", &[], &[]);
    let message = fx.state.with_db(|c| store::add_message_id(c, &fx.conv, "pith", &body, NOW)).unwrap();
    let results = vec![Part::ToolResult { call_id: asked.call_id.clone(), output: harness::ask::PLACEHOLDER.into(), is_error: false, loaded: Vec::new(), images: Vec::new() }];
    let pending = store::Pending { message, call_id: asked.call_id.clone(), card: serde_json::to_value(&asked.card).unwrap(), results: serde_json::to_value(&results).unwrap() };
    let a = Answer { kind: "change".into(), checked: vec!["1".into(), "3".into()], ..Default::default() };
    let r = run::resume_of(&pending, Some(a.clone())).unwrap();
    assert!(matches!(&r.results.parts[0], Part::ToolResult { output, .. } if output == "站主勾了 2 项。"));
    // 接着开的一回（`run::answer`）：照卡上存的那一份做
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(spec, calls(Vec::new()));
    let mut meter = Meter::new(&temp_dir("perms-resume-meter"), 30.0);
    meter.now = || NOW.into();
    let sink = |_e: Event| {};
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let ctx = Ctx { model: &model, effort: None, meter: &meter, conversation: None, env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    // 卡出来以后站主把它改成了 Never：卡作废，库不改
    let never = toolbox(&[("pith_library_tag", Level::Never)]);
    let (text, error, row) = harness::perms::settle(&ctx, &never, &r.asked.card, &a);
    assert!(error && text.contains("作废") && row.is_none(), "{text}");
    assert!(fx.items.iter().all(|i| tags(&fx.state, *i).is_empty()));
    let (text, error, row) = harness::perms::settle(&ctx, &tb, &r.asked.card, &a);
    assert!(!error && text.starts_with("站主只勾了 2 项（共 3 项）"), "{text}");
    assert_eq!(env.applied.lock().unwrap()[0].0, Plan::of_card(&asked.card));
    let tagged: Vec<bool> = fx.items.iter().map(|i| !tags(&fx.state, *i).is_empty()).collect();
    assert_eq!(tagged, [true, false, true]);
    let row = row.unwrap();
    assert_eq!(row.tool, "pith_library_tag");
    let merged = run::resumed(&body, &r, Outcome { changes: vec![row], ..Default::default() }, &tb);
    assert_eq!(merged.changes.len(), 1);
    assert_eq!(merged.asks[0].answer.as_ref().unwrap().checked, a.checked);
}

#[test]
fn a_live_change_card_cannot_run_a_tool_switched_to_never() {
    let fx = fixture("perms-live-never");
    let cancel = AtomicBool::new(false);
    let tb = toolbox(&[("pith_library_tag", Level::Ask)]);
    let state = &fx.state;
    let settings = AppState::open_for_tools(state.paths.clone()).unwrap();
    let env = scripted(state, &fx.conv, &cancel, Box::new(move |card| {
        assert_eq!(card.tool, "pith_library_tag");
        settings.with_db(|c| perms::set_in(c, "pith_library_tag", Level::Never)).unwrap();
        Reply::Answered(Answer { kind: "change".into(), checked: vec!["1".into()], ..Default::default() })
    }));
    let (out, _) = go(&env, &tb, calls(vec![("pith_library_tag", json!({"items": [fx.items[0]], "add": ["就业"]}))]), "打标签");
    assert!(out.turns.iter().flat_map(|m| &m.parts).any(|p| matches!(p,
        crate::gateway::Part::ToolResult { is_error: true, output, .. } if output.contains("作废"))));
    assert!(env.applied.lock().unwrap().is_empty());
    assert!(tags(state, fx.items[0]).is_empty());
    assert!(out.changes.is_empty());
}

#[test]
fn a_row_undone_by_command_z_is_not_redone_by_shift_command_z() {
    let fx = fixture("perms-redo");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("pith_library_tag", json!({ "items": [fx.items[0]], "add": ["就业"] }))]), "打标签");
    save(&fx, &o);
    crate::edit::commands::step_back(&fx.state, false).unwrap();
    assert!(tags(&fx.state, fx.items[0]).is_empty());
    perms::undo_change(&fx.state, &fx.conv, &o.changes[0].id).unwrap();
    // ⌘⇧Z：那一步已经从重做那一摞拿掉了
    assert!(crate::edit::commands::step_back(&fx.state, true).is_err() || tags(&fx.state, fx.items[0]).is_empty());
    assert!(tags(&fx.state, fx.items[0]).is_empty());
}

/// 在文献库 ⌘Z 撤了的那一行：交给界面时自己画成撤过的，⌘⇧Z 重做了又回来；库里存的不动
#[test]
fn a_row_undone_by_command_z_shows_as_undone_without_a_click() {
    let fx = fixture("perms-z-shows");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("pith_library_tag", json!({ "items": [fx.items[0]], "add": ["就业"] }))]), "打标签");
    save(&fx, &o);
    let shown = || {
        let mut conv = fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
        perms::show_undone_steps(&fx.state, &mut conv);
        run::for_ui(conv, false).messages.last().unwrap().body["changes"][0]["undone"].clone()
    };
    assert_eq!(shown(), json!(false));
    crate::edit::commands::step_back(&fx.state, false).unwrap();
    assert_eq!(shown(), json!(true));
    let stored = fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
    assert_eq!(stored.messages.last().unwrap().body["changes"][0]["undone"], json!(false), "库里存的不动");
    crate::edit::commands::step_back(&fx.state, true).unwrap();
    assert_eq!(shown(), json!(false), "重做了又回来");
}

/// 在设置的日志里撤了的 Studio 改动：对话里那一行也画成撤过的，库里存的不动
#[test]
fn a_studio_row_undone_in_settings_shows_as_undone() {
    if !crate::project::undo::git_for_tests() { return; }
    let fx = fixture("perms-studio-shows");
    let (data, studio) = (&fx.state.paths.root, fx.state.studio());
    let saved = crate::notes::store(data, &studio, crate::notes::Edit::Save(None),
        "---\nclaim: 分层抽样\nconfidence: 高\n---\n## 结论\n初稿\n## 依据\n试访记录。", "Pith", "test", &fx.state.local()).unwrap();
    let entry = saved.log_id.unwrap();
    fx.state.with_db(|c| store::add_message(c, &fx.conv, "pith", &json!({"changes": [
        {"id": "note", "tool": "pith_save_note", "summary": "存笔记", "undoable": true, "undone": false, "undo": {"kind": "studio", "entry": entry}}
    ]}), NOW)).unwrap();
    let stored = || fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
    let shown = || perms::shown(&fx.state, stored(), false).messages.last().unwrap().body["changes"][0]["undone"].clone();
    assert_eq!(shown(), json!(false));
    assert!(crate::notes::log_undo(data, &studio, &entry).unwrap());
    assert_eq!(shown(), json!(true));
    assert_eq!(stored().messages.last().unwrap().body["changes"][0]["undone"], json!(false));
}

#[test]
fn a_merge_undone_after_a_restart_reindexes_both() {
    let fx = fixture("perms-merge");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let (master, other) = (fx.items[0], fx.items[1]);
    let (o, _) = go(&env, &toolbox(&[]), calls(vec![("pith_library_merge", json!({ "master": master, "others": [other] }))]), "合并");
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
    let (o, _) = go(&env, &toolbox(&[("pith_library_collect", Level::Ask)]), calls(vec![("pith_library_collect", json!({ "collection": "就业", "add": fx.items }))]), "放进");
    assert_eq!(in_collection(&fx.state, "就业"), Some(3));
    assert!(results(&o)[0].contains("一起建了"), "{:?}", results(&o));
}

#[test]
fn an_item_changed_after_the_card_is_not_done() {
    let fx = fixture("perms-stale");
    let cancel = AtomicBool::new(false);
    let item = fx.items[0];
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let plan = env.change_plan("pith_library_update", &json!({ "changes": [{ "id": item, "field": "title", "value": "  国富论  " }, { "id": fx.items[1], "field": "title", "value": "道德情操论" }] })).unwrap();
    assert_eq!(plan.items[0].after.as_deref(), Some("国富论"));
    // 卡出来以后站主改了第一条
    fx.state.with_db(|c| crate::edit::items_set_field(c, &[item], "title", "原富").map(|_| ())).unwrap();
    let applied = env.change_apply(&plan, &[]).unwrap();
    assert!(applied.said.contains("又改过，没做"), "{}", applied.said);
    assert_eq!(applied.items.len(), 1, "交回的只有真做了的那一项（MCP 的 changed、items 照它）");
    assert_eq!(applied.items[0].after.as_deref(), Some("道德情操论"));
    let title = |i: i64| fx.state.with_db(|c| crate::library::item_get(c, i)).unwrap().title;
    assert_eq!(title(item).as_deref(), Some("原富"));
    assert_eq!(title(fx.items[1]).as_deref(), Some("道德情操论"), "照卡写进去的值是去了空白的");
    // 都改过了：整步不做
    let plan = env.change_plan("pith_library_update", &json!({ "changes": [{ "id": item, "field": "title", "value": "国富论" }] })).unwrap();
    fx.state.with_db(|c| crate::edit::items_set_field(c, &[item], "title", "原富（严复译）").map(|_| ())).unwrap();
    assert!(env.change_apply(&plan, &[]).unwrap_err().contains("都没做"));
}

/// 设了对话默认预设也能单独换（第 14 期的「拒绝」去掉了）：卡上写「这段对话」，原来的是这段对话真在用的
#[test]
fn the_chat_slot_does_not_prevent_switching_this_conversation() {
    let fx = fixture("perms-role-preset");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, nobody());
    fx.state.with_db(|c| crate::gateway::presets::set_slot(c, crate::gateway::presets::Slot::Chat, "neon").map(|_| ())).unwrap();
    let plan = env.change_plan("chat_preset", &json!({ "preset": "英文 · Terra" })).unwrap();
    assert_eq!(plan.items[0].target, "这段对话");
    assert_eq!(plan.items[0].before.as_deref(), Some("英文研究 · Neon"), "原来的是这段对话真在用的（对话默认预设）");
    assert_eq!(plan.items[0].after.as_deref(), Some("英文 · Terra"));
    env.change_apply(&plan, &[]).unwrap();
    let conv = fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
    assert_eq!((conv.preset.as_deref(), conv.preset_effective.as_str()), (Some("terra"), "terra"));
    // 卡出来以后站主自己在输入框下面换过：照卡上「原来的」比，对不上不做
    let plan = env.change_plan("chat_preset", &json!({ "preset": "研究主力 · Qwen4-Max" })).unwrap();
    fx.state.with_db(|c| store::set_preset(c, &fx.conv, Some("ember"))).unwrap();
    assert!(env.change_apply(&plan, &[]).is_err());
    assert_eq!(fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap().preset.as_deref(), Some("ember"));
}

#[test]
fn a_run_cut_off_by_quitting_keeps_its_change_rows() {
    use std::sync::Arc;
    let fx = fixture("perms-half");
    fx.state.with_db(|c| store::add_message(c, &fx.conv, "you", &json!({ "text": "打标签" }), NOW).map(|_| ())).unwrap();
    let row = harness::perms::Row { id: "r1".into(), tool: "pith_library_tag".into(), summary: "加减标签 · 改了 1 条".into(), undoable: true, undo: json!({ "kind": "library", "step": "s" }), ..Default::default() };
    let view = run::LiveView { text: "打了一半".into(), changes: vec![row.shown()], kept: vec![row.clone()], ..Default::default() };
    assert!(serde_json::to_value(&view).unwrap().get("kept").is_none(), "带怎么撤的不给界面");
    let runs = run::Runs::default();
    runs.watch(&fx.conv, Arc::new(Mutex::new(view)), Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
    let left = runs.abandon();
    assert_eq!(fx.state.with_db(|c| run::save_half(c, &left[0], NOW)), Ok(true));
    let conv = fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
    assert_eq!(conv.messages.last().unwrap().body["changes"][0]["undo"]["step"], json!("s"));
}

/// 重开以后接着答、又停在第二张卡上时退出：存下的那条要有停下以前写的字和这中间做的改动
#[test]
fn a_second_card_after_a_restart_keeps_the_first_half() {
    use crate::gateway::Part;
    let fx = fixture("perms-second-card");
    let said = |t: &str| Message { role: Role::Assistant, parts: vec![Part::Text { text: t.into() }] };
    let row = |id: &str| harness::perms::Row { id: id.into(), tool: "pith_lab_write".into(), summary: "写实验".into(), ..Default::default() };
    let old = json!({ "transcript": [said("前半段。")], "changes": [row("r1")], "costUsd": 0.5, "waiting": true });
    let message = fx.state.with_db(|c| store::add_message_id(c, &fx.conv, store::ASSISTANT, &old, NOW)).unwrap();
    let r = run::Resume {
        message,
        results: Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "c1".into(), output: "写好了".into(), is_error: false, loaded: Vec::new(), images: Vec::new() }] },
        asked: harness::Asked { card: AskCard::default(), call_id: "c1".into(), answer: Some(Answer::default()), retired: false },
    };
    let tb = Toolbox::for_chat(false);
    // 点了停：卡存下就不等了
    let cancel = AtomicBool::new(true);
    let mut env = chat_env(&fx.state, &fx.conv, &cancel);
    env.gate = Some(env::ChatGate {
        conv: fx.conv.clone(), view: Default::default(), signal: Default::default(), message: Mutex::new(Some(message)), label: "测试".into(), toolbox: &tb,
        earlier: Mutex::new(Some((old, r, Some(row("r2"))))),
    });
    let out = Outcome { turns: vec![said("后半段。")], changes: vec![row("r3")], ..Default::default() };
    let card = AskCard { id: "K2".into(), ..Default::default() };
    assert_eq!(env.ask(&Gate { card: &card, call_id: "c2", out: &out, results: &[] }), Reply::Interrupted);
    let conv = fx.state.with_db(|c| store::get(c, &fx.conv)).unwrap();
    let body = &conv.messages.last().unwrap().body;
    let ids: Vec<_> = body["changes"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["r1", "r2", "r3"]);
    assert_eq!(body["transcript"].as_array().unwrap().len(), 3);
    assert_eq!(body["asks"].as_array().unwrap().len(), 2);
    assert_eq!(body["costUsd"], json!(0.5));
}

#[test]
fn a_resumed_run_that_fails_before_the_card_says_nothing_was_done() {
    use crate::gateway::Part;
    let card = AskCard { kind: "change".into(), tool: "library_tag".into(), ..Default::default() };
    let a = Answer { kind: "change".into(), checked: vec!["1".into()], ..Default::default() };
    let r = run::Resume {
        message: 1,
        results: Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "c1".into(), output: "站主勾了 1 项。".into(), is_error: false, loaded: Vec::new(), images: Vec::new() }] },
        asked: harness::Asked { card, call_id: "c1".into(), answer: Some(a), retired: false },
    };
    let out = |r: &run::Resume| match &r.results.parts[0] {
        Part::ToolResult { output, .. } => output.clone(),
        _ => String::new(),
    };
    assert!(out(&run::changed_or_not(&r, &[], "接口没填密钥")).starts_with("没做：这一回没起来（接口没填密钥）"));
    let row = harness::perms::Row { tool: "pith_library_tag".into(), summary: "加减标签 · 改了 1 条".into(), ..Default::default() };
    assert!(out(&run::changed_or_not(&r, &[row], "存不进")).contains("做了（加减标签 · 改了 1 条）"));
}

/// 花钱的门槛和 agent-engine 一样：一次超过 $3、算不出，或这一类活 24 小时已花的加这一次超过 $20；会超月上限也问
#[test]
fn spend_threshold_counts_the_last_day() {
    let s = |usd: Option<f64>, day: f64, over: bool| Spend { usd, over_budget: over, day_usd: day, ..Default::default() };
    assert!(!s(Some(2.5), 0.0, false).asks());
    assert!(s(Some(2.5), 18.0, false).asks(), "24 小时里已花 $18，再来 $2.5");
    assert!(!s(Some(2.5), 17.0, false).asks());
    assert!(s(Some(3.5), 0.0, false).asks() && s(None, 0.0, false).asks() && s(Some(0.1), 0.0, true).asks());
}

/// 卡出来以后条目进了回收站、集合删了：那几项不做（不在回收站里的条目上加标签、不放进删了的集合）
#[test]
fn items_trashed_or_collections_removed_after_the_card_are_skipped() {
    let fx = fixture("perms-stale-trash");
    let cancel = AtomicBool::new(false);
    let env = scripted(&fx.state, &fx.conv, &cancel, check(None));
    let plan = env.change_plan("pith_library_tag", &json!({ "items": [fx.items[0], fx.items[1]], "add": ["就业"] })).unwrap();
    fx.state.with_db(|c| crate::edit::trash(c, &[crate::edit::Target::item(fx.items[1])]).map(|_| ())).unwrap();
    let applied = env.change_apply(&plan, &[]).unwrap();
    assert!(applied.said.contains("又改过，没做"), "{}", applied.said);
    assert_eq!(tags(&fx.state, fx.items[0]), ["就业"]);
    assert!(tags(&fx.state, fx.items[1]).is_empty(), "回收站里的不加");
    // 放进一个卡出来以后删掉的集合：整步不做
    let coll = fx.state.with_db(|c| crate::edit::collection_create(c, "就业", None)).unwrap();
    let plan = env.change_plan("pith_library_collect", &json!({ "collection": "就业", "add": [fx.items[2]] })).unwrap();
    fx.state.with_db(|c| c.execute("UPDATE collections SET deleted_at = ?2 WHERE id = ?1", rusqlite::params![coll, NOW]).map(|_| ()).map_err(crate::common::err)).unwrap();
    assert!(env.change_apply(&plan, &[]).unwrap_err().contains("都没做"));
    assert_eq!(fx.state.with_db(|c| c.query_row("SELECT COUNT(*) FROM collection_items", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap(), 0);
}


/// 排版能撤：默认 Auto、不出卡；「撤销这一回」按消息先后取最近一回，撤的是排版，不碰更早那一回改的项目文件
#[test]
fn typesetting_a_report_is_an_undoable_studio_write_and_undo_round_takes_it_first() {
    let fx = fixture("perms-typeset");
    let cancel = AtomicBool::new(false);
    let studio = fx.state.studio();
    let dir = crate::reports::tests::example_report(&studio);
    // 更早一回改过项目文件（没撤过）
    let earlier = crate::project::undo::Round { project: "p".into(), ..Default::default() };
    fx.state.with_db(|c| store::add_message(c, &fx.conv, "pith", &json!({"text": "改了文件", "undo": earlier}), NOW)).unwrap();
    let auto = scripted(&fx.state, &fx.conv, &cancel, nobody());
    let typeset = || calls(vec![("pith_report_typeset", json!({"folder": "Reports/抽样报告", "template": "测试模板"}))]);
    let (turned, _) = go(&auto, &toolbox(&[]), typeset(), "排版");
    assert!(auto.cards.lock().unwrap().is_empty());
    assert_eq!(turned.changes.len(), 1, "{:?}", results(&turned));
    assert!(turned.changes[0].undoable);
    assert!(dir.join("抽样报告-v1.docx").is_file());
    save(&fx, &turned);

    let step = fx.state.with_db(|c| store::last_step(c, &fx.conv)).unwrap().unwrap();
    assert!(step.round.is_none());
    assert_eq!(step.studio, [turned.changes[0].id.clone()]);
    let files = crate::project::read::Files::new(Vec::new());
    let data = fx.state.paths.root.clone();
    let recorder = crate::project::undo::Recorder::new(&data, "p", Vec::new());
    let images = data.join("chat-images");
    let last = || fx.state.with_db(|c| store::last_step(c, &fx.conv));
    let mark = |_: i64| -> Result<(), String> { panic!("项目那一回不该撤") };
    let undo_change = |change: &str| perms::undo_change(&fx.state, &fx.conv, change);
    let act = crate::project::act::Act {
        files: &files, data: &data, recorder: &recorder, choose: None, images: &images,
        last_step: &last, mark_undone: &mark, undo_change: &undo_change,
    };
    let said = crate::project::act::call(&act, "undo_round", &json!({}), false).unwrap();
    assert!(said.text.contains("Studio 的 1 步"), "{}", said.text);
    assert!(!dir.join("抽样报告-v1.docx").exists());
    // 这一行撤过了，再撤就轮到更早那一回的项目文件
    let step = fx.state.with_db(|c| store::last_step(c, &fx.conv)).unwrap().unwrap();
    assert!(step.round.is_some() && step.studio.is_empty());
}

#[test]
fn undo_round_reverses_repeated_studio_edits_and_skips_rotated_logs() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let fx = fixture("perms-undo-ordered");
    let state = &fx.state;
    let studio = state.studio();
    let data = &state.paths.root;
    let root = fx._dir.canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    let file = root.join("a.txt");
    std::fs::write(&file, "项目原件").unwrap();
    let recorder = crate::project::undo::Recorder::new(data, "p-older", vec![root.clone()]);
    recorder.ensure();
    std::fs::write(&file, "改稿").unwrap();
    let round = recorder.finish().unwrap();
    let earlier = state.with_db(|c| store::add_message_id(c, &fx.conv, "pith", &json!({"undo": round}), NOW)).unwrap();
    let note = |id, text| crate::notes::store(data, &studio, crate::notes::Edit::Save(id),
        &format!("---\nclaim: 分层抽样\nconfidence: 高\n---\n## 结论\n{text}\n## 依据\n试访记录。"),
        "Pith", "test", &state.local()).unwrap();
    let first = note(None, "初稿");
    let path = studio.abs(&first.path).unwrap();
    let initial = std::fs::read(&path).unwrap();
    let second = note(Some(&first.id), "第二稿");
    let third = note(Some(&first.id), "第三稿");
    let row = |id: &str, entry: &str| json!({"id":id,"tool":"pith_save_note","summary":"存笔记","undoable":true,"undo":{"kind":"studio","entry":entry}});
    let newest = state.with_db(|c| store::add_message_id(c, &fx.conv, "pith",
        &json!({"changes": [row("second", second.log_id.as_deref().unwrap()), row("third", third.log_id.as_deref().unwrap())]}), NOW)).unwrap();
    let files = crate::project::read::Files::new(vec![(root.clone(), true)]);
    let current = crate::project::undo::Recorder::new(data, "p-older", vec![root]);
    let last_step = || state.with_db(|c| store::last_step(c, &fx.conv));
    let mark = |id| state.with_db(|c| store::mark_undone(c, id, NOW));
    let undo_change = |change: &str| perms::undo_change(state, &fx.conv, change);
    let act = crate::project::act::Act { data, files: &files, recorder: &current, choose: None, images: &state.paths.chat_images,
        last_step: &last_step, mark_undone: &mark, undo_change: &undo_change };
    let said = crate::project::act::call(&act, "undo_round", &json!({}), false).unwrap();
    assert!(said.text.contains("Studio 的 2 步"), "{}", said.text);
    assert_eq!(std::fs::read(&path).unwrap(), initial);
    let (_, body) = state.with_db(|c| store::message_body(c, newest)).unwrap();
    assert!(body["changes"].as_array().unwrap().iter().all(|r| r["undone"] == true));

    // 模拟轮转后回答还在，原日志已不在两份文件中。
    let expired = state.with_db(|c| store::add_message_id(c, &fx.conv, "pith",
        &json!({"changes": [row("expired", "lost-entry")]}), NOW)).unwrap();
    let said = crate::project::act::call(&act, "undo_round", &json!({}), false).unwrap();
    assert!(said.text.contains("已过期") && said.text.contains("改的 1 个文件"), "{}", said.text);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "项目原件");
    let (_, body) = state.with_db(|c| store::message_body(c, expired)).unwrap();
    assert_eq!(body["changes"][0]["undoable"], false);
    let (_, body) = state.with_db(|c| store::message_body(c, earlier)).unwrap();
    assert_eq!(body["undo"]["undone"], true);
}

/// 普通对话（没有项目）说「撤销这一回」：开发版的模拟模型先加载 `undo_round` 再调，撤的是上一回写进 Studio 的那几行；
/// 项目文件那一回在普通对话里不认，没有能撤的说清楚
#[test]
fn plain_chat_mock_loads_undo_round_and_reverts_studio_rows() {
    let fx = fixture("perms-plain-undo");
    let state = &fx.state;
    let studio = state.studio();
    let data = &state.paths.root;
    let earlier = crate::project::undo::Round { project: "p".into(), ..Default::default() };
    state.with_db(|c| store::add_message(c, &fx.conv, "pith", &json!({"text": "改了文件", "undo": earlier}), NOW)).unwrap();
    let saved = crate::notes::store(data, &studio, crate::notes::Edit::Save(None),
        "---\nclaim: 分层抽样\nconfidence: 高\n---\n## 结论\n初稿\n## 依据\n试访记录。", "Pith", "test", &state.local()).unwrap();
    let path = studio.abs(&saved.path).unwrap();
    state.with_db(|c| store::add_message(c, &fx.conv, "pith", &json!({"changes": [
        {"id": "note", "tool": "pith_save_note", "summary": "存笔记", "undoable": true, "undo": {"kind": "studio", "entry": saved.log_id}}
    ]}), NOW)).unwrap();
    let cancel = AtomicBool::new(false);
    let env = chat_env(state, &fx.conv, &cancel);
    let tb = Toolbox::for_chat(false);
    assert!(!tb.has("undo_round"));
    let (o, _) = go(&env, &tb, crate::harness::brain::brain(), "撤销这一回");
    assert!(o.steps.iter().any(|s| s.text == "取工具 undo_round"), "{:?}", o.steps);
    assert!(o.text.contains("Studio 的 1 步"), "{}", o.text);
    assert!(!path.exists());
    let (o, _) = go(&env, &tb, crate::harness::brain::brain(), "撤销这一回");
    assert!(o.text.contains("没有能撤销的改动"), "{}", o.text);
}
