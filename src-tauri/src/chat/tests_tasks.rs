//! 2.0.0 第 13 期：子代理五种、后台的活（`decisions/0061` 第 13 期的测试清单）。
//!
//! App 里一件后台的活是 `tasks::spawn` 起的线程：造它自己的 `ChatEnv`（没有闸门、不能再派、不碰项目）→ `tasks::execute` →
//! `land` → `deliver`（`post_ready` 存卡、照 `decide` 接一回）。这里用一个连着库的测试环境走同样的几步（不起 Tauri）。

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::tasks::{self, Next, Tasks};
use super::tests::DbEnv;
use super::{evidence, run, store};
use crate::db::tests::memory_db;
use crate::gateway::mock::{MockModel, Turn};
use crate::gateway::{Delta, GateError, Message, Model, Part, Reply, Request, catalog, meter::Meter};
use crate::harness::crew::{Crew, Crewed, DRAFT_MARK, OVER_THRESHOLD, Scoped, TaskAsk};
use crate::harness::tools::{Env, FIND_TOOLS, SEARCH_TOOLS, Toolbox};
use crate::harness::{self, Ctx, Ending, Event, Limits, prompt};
use crate::kb::store::{self as kbs, Material};

const NOW: &str = "2026-12-05T10:00:00.000Z";
/// 后台的活做完的时候
const DONE_AT: &str = "2026-12-05T10:05:00.000Z";
/// 站主之后又说了一句
const LATER: &str = "2026-12-05T10:06:00.000Z";

fn spec() -> &'static catalog::ModelSpec {
    catalog::model("anthropic/claude-haiku-5-5").unwrap()
}

/// 当真模型用（`is_mock` 是 false）：记账、占月上限照真的来
struct Billed(MockModel);

impl Model for Billed {
    fn spec(&self) -> &'static catalog::ModelSpec {
        self.0.spec()
    }
    fn is_mock(&self) -> bool {
        false
    }
    fn send(&self, req: &Request, on: &mut dyn FnMut(Delta), cancel: &AtomicBool) -> Result<Reply, GateError> {
        self.0.send(req, on, cancel)
    }
}

/// 主对话的环境：连着库；派到后台的照 `tasks::spawn` 占位置、登记，先不跑（测试自己跑）；「审」用 `crew` 那个模型
struct TaskEnv {
    db: DbEnv,
    me: String,
    tasks: Tasks,
    sent: Mutex<Vec<(String, TaskAsk)>>,
    /// 联网搜要先问站主（超门槛、算不出价）
    over: bool,
    crew: MockModel,
}

impl Env for TaskEnv {
    fn library_search(&self, query: &str, limit: usize) -> Result<Vec<crate::harness::tools::LibHit>, String> {
        self.db.library_search(query, limit)
    }
    fn library_item(&self, id: i64) -> Result<String, String> {
        self.db.library_item(id)
    }
    fn kb_search(&self, query: &str, limit: usize, vision: bool) -> Result<crate::harness::tools::KbFound, String> {
        self.db.kb_search(query, limit, vision)
    }
    fn kb_read(&self, req: &crate::harness::tools::KbRead) -> Result<String, String> {
        self.db.kb_read(req)
    }
    fn kb_chapter(&self, passage: i64) -> Result<(String, String), String> {
        self.db.kb_chapter(passage)
    }
    fn web_search(&self, query: &str, _limit: usize) -> Result<(String, usize), String> {
        if self.over {
            return Err(format!("Tavily 这一次约 $0.80，{}：一次超过 $0.5。现在没有搜。", crate::research::tavily::ASK_FIRST));
        }
        Ok((format!("搜「{query}」：\n1. 示例 https://example.org/a"), 1))
    }
    fn web_fetch(&self, _ask: &crate::harness::tools::WebAsk) -> Result<crate::harness::tools::WebRead, String> {
        Err("测试里不联网".into())
    }
    fn evidence(&self) -> Result<String, String> {
        evidence::quotes(&self.db.0.lock().unwrap(), &self.me, evidence::QUOTES_CHARS)
    }
    fn crew(&self) -> Option<Crew<'_>> {
        Some(Crew { worker: (&self.crew, None), review: (&self.crew, None), find: (&self.crew, None) })
    }
    fn background(&self, ask: &TaskAsk) -> Result<String, String> {
        let uid = crate::common::new_uid()?;
        self.tasks.claim(&self.me, &uid)?;
        tasks::insert(&self.db.0.lock().unwrap(), &self.me, &uid, ask, NOW)?;
        self.sent.lock().unwrap().push((uid, ask.clone()));
        Ok(format!("已派到后台{}：「{}」。做完会回到这段对话。", ask.kind.verb(), ask.title))
    }
}

/// 一个知识库（一条笔记、一条摘抄）、文献库一本书、一段对话
fn env_with(over: bool) -> TaskEnv {
    let c = memory_db();
    let item = crate::edit::item_create(&c, "book", None).unwrap();
    crate::edit::items_set_field(&c, &[item], "title", "An Inquiry into the Nature and Causes of the Wealth of Nations").unwrap();
    crate::search::rebuild(&c).ok();
    let kb = kbs::kb_create(&c, "读书", "", NOW).unwrap();
    kbs::material_add(&c, &Material { kb: kb.clone(), kind: "note".into(), title: "读书笔记".into(), body: "斯密说分工受市场范围的限制：市场小，分工就细不下去。".into(), ..Default::default() }, NOW).unwrap();
    kbs::material_add(&c, &Material { kb, kind: "excerpt".into(), title: "Stigler 1951 的摘抄".into(), body: "斯密的分工定理：行业年轻时，企业什么都自己做。".into(), ..Default::default() }, NOW).unwrap();
    let me = store::create(&c, "分工", "pith", &[], None, None, NOW).unwrap();
    TaskEnv { db: DbEnv(Mutex::new(c)), me, tasks: Tasks::default(), sent: Mutex::new(Vec::new()), over, crew: MockModel::with_brain(spec(), harness::brain::brain()) }
}

fn meter(name: &str, budget: f64) -> Meter {
    let mut m = Meter::new(&crate::db::tests::temp_dir(name), budget, Default::default());
    m.now = || NOW.into();
    m
}

fn pith(env: &TaskEnv) -> Vec<crate::gateway::SystemBlock> {
    prompt::system(&store::role_get(&env.db.0.lock().unwrap(), "pith").unwrap())
}

/// 主对话一回（模型、问的话是给的）
fn main_round(env: &TaskEnv, model: &dyn Model, meter: &Meter, history: Vec<Message>) -> harness::Outcome {
    let cancel = AtomicBool::new(false);
    let sink = |_e: Event| {};
    let ctx = Ctx { model, effort: None, strong: None, meter, conversation: Some(&env.me), env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    harness::run(&ctx, &pith(env), &Toolbox::main(), history, "chat")
}

/// 站主说一句（没给：主角色自己接一回）、开发版的脑子答，存下回答。交回这一回
fn say(env: &TaskEnv, q: Option<&str>, meter: &Meter) -> harness::Outcome {
    let uid = env.me.clone();
    if let Some(q) = q {
        let c = env.db.0.lock().unwrap();
        let conv = store::get(&c, &uid).unwrap();
        let you = run::you_body(&c, &std::env::temp_dir(), &conv, q, "pith", "2026-12-05", None).unwrap();
        store::add_message(&c, &uid, "you", &you, NOW).unwrap();
    }
    let conv = store::get(&env.db.0.lock().unwrap(), &uid).unwrap();
    let model = MockModel::with_brain(catalog::model("anthropic/claude-sonnet-5-5").unwrap(), harness::brain::brain());
    let o = main_round(env, &model, meter, run::history(&conv));
    let c = env.db.0.lock().unwrap();
    let cites = crate::kb::cite::cites(&c, &crate::kb::cite::handles(&o.text)).unwrap();
    let body = run::reply_body(&o, "模拟", None, &cites);
    run::save_reply(&c, &uid, "pith", None, &body, NOW).unwrap();
    o
}

/// 照 `tasks::spawn` 的线程跑一件：它自己的模型和账本，跑完落库、让出位置
fn run_task(env: &TaskEnv, model: &dyn Model, meter: &Meter, uid: &str, ask: &TaskAsk) -> tasks::Done {
    let cancel = AtomicBool::new(false);
    let quitting = AtomicBool::new(false);
    let sink = |_e: Event| {};
    let ctx = Ctx { model, effort: None, strong: None, meter, conversation: Some(&env.me), env, cancel: &cancel, sink: &sink, limits: Limits { sub_rounds: tasks::ROUNDS, ..Limits::default() } };
    let d = tasks::execute(&ctx, ask, &quitting);
    tasks::land(&env.db.0.lock().unwrap(), uid, &d, DONE_AT).unwrap();
    env.tasks.leave(uid);
    d
}

fn ask_of(kind: Crewed, task: &str) -> TaskAsk {
    TaskAsk { kind, title: task.chars().take(12).collect(), task: task.into(), ask: format!("任务：{task}"), given: Vec::new() }
}

/// 一回里的工具结果（结果, 是不是出错）
fn results(o: &harness::Outcome) -> Vec<(String, bool)> {
    o.turns
        .iter()
        .flat_map(|t| t.parts.iter())
        .filter_map(|p| match p {
            Part::ToolResult { output, is_error, .. } => Some((output.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_five_kinds_get_the_tools_in_the_table() {
    let names = |t: Toolbox| {
        let mut v: Vec<String> = t.specs().into_iter().map(|s| s.name).collect();
        v.sort();
        v
    };
    let sorted = |xs: &[&str]| {
        let mut v: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
        v.sort();
        v
    };
    assert_eq!(names(Crewed::Find.toolbox(false)), sorted(&FIND_TOOLS), "「查」：知识库、文献库，没有引擎、不联网");
    assert_eq!(names(Crewed::Search.toolbox(false)), sorted(&SEARCH_TOOLS), "「搜」：联网的几样");
    let read = names(Crewed::Read.toolbox(false));
    let engine = crate::engines::catalog();
    assert!(read.iter().any(|n| n == "kb_read") && read.iter().any(|n| engine.tools.iter().any(|t| t.name() == n)), "「读」：知识库、文献库、引擎的读工具：{read:?}");
    assert!(!read.iter().any(|n| n == "web_search"), "「读」不上网搜");
    let review = names(Crewed::Review.toolbox(false));
    assert!(review.iter().any(|n| n == "read_file") && !review.iter().any(|n| n == "write_file" || n == "bash_run"), "「审」只读：{review:?}");
    let work = names(Crewed::Work(Vec::new()).toolbox(false));
    assert!(work.iter().any(|n| n == "write_file") && work.iter().any(|n| n == "bash_run"), "「工」能改：{work:?}");
    // 能放到后台的三种：没有改文件、跑命令、问站主、再派、交付的，引擎工具都是只读的
    for kind in [Crewed::Find, Crewed::Search, Crewed::Read] {
        let tools = names(kind.toolbox(false));
        for no in ["write_file", "write_patch", "apply_patch", "bash_run", "bash_background", "ask_user", "delegate", "deliver", "ask_role", "update_plan", "project_init"] {
            assert!(!tools.iter().any(|n| n == no), "{} 不该有 {no}：{tools:?}", kind.key());
        }
        assert!(tools.iter().filter_map(|n| engine.tools.iter().find(|t| t.name() == n)).all(|t| t.read_only && !t.writes), "{} 不该有改文件、花钱的引擎工具", kind.key());
    }
    assert_eq!(Crewed::of_background("review"), None);
    assert_eq!(Crewed::of_background("work"), None);
    // 系统提示各有各的
    let head = |k: &str, draft: bool| prompt::crew_system(k, &Crewed::Find.toolbox(false), None, draft)[0].text.clone();
    assert!(head("find", false).starts_with("你是 Pith 派出去的「查」"));
    assert!(head("search", false).starts_with("你是 Pith 派出去的「搜」"));
    assert!(head("read", false).starts_with("你是 Pith 派出去的子代理"));
    assert!(head("review", true).contains("证据账"));
    // 工具箱之外的一道关：「查」「搜」碰不到引擎和项目；只有「搜」上网搜
    let env = env_with(false);
    for kind in [Crewed::Find, Crewed::Search, Crewed::Read] {
        let s = Scoped { inner: &env, kind: kind.clone() };
        assert!(s.project("write_file", &json!({}), false).is_err());
        if kind != Crewed::Read {
            assert!(s.engine("pdf_read", &json!({}), false).is_err());
        }
        assert_eq!(s.web_search("斯密", 3).is_ok(), kind == Crewed::Search, "{}", kind.key());
        assert!(s.background(&ask_of(Crewed::Read, "再派")).is_err(), "子代理不能再派");
    }
}

/// App 里后台的活的环境：没有闸门（不能问站主）、不能再派、不碰项目
#[test]
fn the_background_env_has_no_gate_cannot_spawn_and_cannot_write() {
    use crate::harness::ask::{Gate, Reply as AskReply};
    use crate::harness::{AskCard, Outcome};
    let (_dir, state, ..) = crate::concept::tests::library_with_books("chat-task-env");
    let cancel = AtomicBool::new(false);
    let env = super::env::ChatEnv {
        state: &state,
        kbs: Vec::new(),
        conversation: None,
        cancel: &cancel,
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
    };
    let card = AskCard::parse(&json!({ "question": "先看哪一个？", "options": ["斯密"] })).unwrap();
    assert!(matches!(env.ask(&Gate { card: &card, call_id: "a1", out: &Outcome::default(), results: &[] }), AskReply::Unavailable(_)));
    assert!(env.background(&ask_of(Crewed::Read, "再派一件")).is_err(), "后台的活不能再派");
    assert!(env.project("write_file", &json!({ "path": "a.txt", "content": "x" }), false).is_err(), "不碰项目");
    assert!(env.crew().is_none());
}

#[test]
fn background_returns_at_once_then_the_card_lands_and_the_next_round_reads_it() {
    let env = env_with(false);
    let m = meter("chat-task-flow", 30.0);
    // 主对话：派到后台，这一回照常结束
    let o = say(&env, Some("后台读一下斯密的分工"), &m);
    assert_eq!(o.ending, Ending::Done);
    assert!(o.steps.iter().any(|s| s.agent == "bg" && s.text.contains("派到后台读")), "{:?}", o.steps);
    assert!(o.text.contains("已派到后台读"), "{}", o.text);
    let (uid, ask) = env.sent.lock().unwrap()[0].clone();
    assert_eq!(ask.kind, Crewed::Read);
    {
        let c = env.db.0.lock().unwrap();
        let rows = tasks::list(&c, &env.me).unwrap();
        assert_eq!((rows.len(), rows[0].status.as_str()), (1, "running"), "主对话答完了，后台的还在跑");
        assert_eq!(tasks::decide(&c, &env.me).unwrap(), Next::Nothing, "还没做完：没有卡");
    }
    // 站主能接着说
    assert_eq!(say(&env, Some("Wealth of Nations 讲什么？"), &m).ending, Ending::Done);
    // 后台的做完
    let model = MockModel::with_brain(spec(), harness::brain::brain());
    let d = run_task(&env, &model, &m, &uid, &ask);
    assert_eq!(d.status, "done", "{d:?}");
    assert!(d.report.contains("[P"), "{}", d.report);
    let seen = model.requests();
    assert!(seen[0].system[0].text.starts_with("你是 Pith 派出去的子代理"));
    let tools: Vec<&str> = seen[0].tools.iter().map(|t| t.name.as_str()).collect();
    assert!(!tools.contains(&"delegate") && !tools.contains(&"ask_user") && !tools.contains(&"write_file"), "{tools:?}");
    // 存卡：空着、站主之后没说话 → 存、自己接一回
    let c = env.db.0.lock().unwrap();
    assert_eq!(tasks::post_ready(&c, &env.me, DONE_AT).unwrap(), Next::Post { start: true });
    let conv = store::get(&c, &env.me).unwrap();
    let card = conv.messages.last().unwrap();
    assert_eq!(card.author, tasks::AUTHOR);
    let report = card.body["task"]["report"].as_str().unwrap();
    assert!(report.contains("[1]") && !report.contains("[P"), "报告里的编号换成 [n]：{report}");
    let summary = card.body["task"]["summary"].as_str().unwrap();
    assert!(!summary.is_empty() && !summary.contains('['), "卡上那几句点不开，不带编号：{summary}");
    assert_eq!((card.body["task"]["status"].as_str(), card.body["task"]["kind"].as_str()), (Some("done"), Some("read")));
    assert!(!card.body["cites"].as_array().unwrap().is_empty());
    assert!(tasks::unposted(&c, &env.me).unwrap().is_empty(), "存过一次就不再存");
    // 界面上：卡里没有给模型的原文、对话那两份
    let ui = run::for_ui(conv.clone(), false);
    assert!(ui.messages.last().unwrap().body.get("said").is_none() && ui.messages.last().unwrap().body.get("transcript").is_none());
    let view = tasks::view(&tasks::list(&c, &env.me).unwrap()[0], None);
    assert_eq!(view.status, "done", "{view:?}");
    // 给模型的历史：算站主那一侧，编号是原样的
    let h = run::history(&conv);
    let last = h.last().unwrap();
    assert_eq!(last.role, crate::gateway::Role::User);
    assert!(last.text().contains("后台的「") && last.text().contains("（读）交回的报告") && last.text().contains("[P"), "{}", last.text());
    // 证据账里记上了报告里的编号，标成引过（站主在卡里看得见、点得开，资料栏列它）
    let ledger = evidence::list(&c, &env.me).unwrap();
    assert!(crate::kb::cite::handles(&d.report).iter().all(|h| ledger.iter().any(|e| e.handle.as_deref() == Some(h.to_string().as_str()) && e.cited)), "{ledger:?}");
    let listed: Vec<String> = evidence::sources(&c, &env.me).unwrap().iter().flat_map(|g| g.cites.iter().filter_map(|x| x.key.map(|k| k.to_string()))).collect();
    assert!(crate::kb::cite::handles(&d.report).iter().all(|h| listed.contains(&h.to_string())), "自己接那一回之前资料栏就列了：{listed:?}");
    drop(c);
    // 自己接的一回：只看历史，不加站主的话；引了卡里的编号
    let o3 = say(&env, None, &m);
    assert!(o3.text.contains("交回来了") && o3.text.contains("[P"), "{}", o3.text);
    let c = env.db.0.lock().unwrap();
    let authors: Vec<String> = store::get(&c, &env.me).unwrap().messages.iter().map(|m| m.author.clone()).collect();
    assert_eq!(authors, ["you", "pith", "you", "pith", "task", "pith"]);
    // chat_sources：就是账里引过的（库里还在的），按资料分组
    let cited: Vec<String> = evidence::list(&c, &env.me).unwrap().into_iter().filter(|e| e.cited).filter_map(|e| e.handle).collect();
    let mut cited: Vec<String> = crate::kb::cite::cites(&c, &crate::kb::cite::handles(&cited.iter().map(|h| format!("[{h}]")).collect::<String>())).unwrap().into_iter().filter_map(|x| x.key.map(|k| k.to_string())).collect();
    let sources = evidence::sources(&c, &env.me).unwrap();
    let mut listed: Vec<String> = sources.iter().flat_map(|g| g.cites.iter().filter_map(|x| x.key.map(|k| k.to_string()))).collect();
    assert!(!cited.is_empty());
    cited.sort();
    listed.sort();
    assert_eq!(cited, listed, "资料栏列的就是账里引过的");
    assert!(sources.iter().all(|g| !g.source.is_empty() && g.cites.iter().all(|x| x.src == g.source)));
}

#[test]
fn whether_to_continue_depends_on_who_spoke_and_whether_a_card_is_waiting() {
    let env = env_with(false);
    let c = env.db.0.lock().unwrap();
    store::add_message(&c, &env.me, "you", &json!({ "text": "读一下" }), NOW).unwrap();
    store::add_message(&c, &env.me, "pith", &json!({ "paragraphs": ["派出去了"] }), NOW).unwrap();
    let done = |uid: &str, status: &'static str, at: &str| {
        tasks::insert(&c, &env.me, uid, &ask_of(Crewed::Read, "读"), NOW).unwrap();
        tasks::land(&c, uid, &tasks::Done { status, report: "读完了。".into(), note: String::new(), cost_usd: 0.0, steps: Vec::new() }, at).unwrap();
    };
    done("T1", "done", DONE_AT);
    // 停在 ASK 卡上等站主：也等（卡不能插在工具调用和它的结果中间）
    store::pending_put(&c, &env.me, &store::Pending { message: 1, call_id: "a1".into(), card: json!({}), results: json!([]) }, NOW).unwrap();
    assert_eq!(tasks::decide(&c, &env.me).unwrap(), Next::Wait);
    store::pending_drop(&c, &env.me).unwrap();
    // 空着：存、接
    assert_eq!(tasks::decide(&c, &env.me).unwrap(), Next::Post { start: true });
    // 站主在做完以后说了一句（那一回答完了）：只存卡，不另接
    store::add_message(&c, &env.me, "you", &json!({ "text": "再看看别的" }), LATER).unwrap();
    store::add_message(&c, &env.me, "pith", &json!({ "paragraphs": ["好"] }), LATER).unwrap();
    assert_eq!(tasks::decide(&c, &env.me).unwrap(), Next::Post { start: false });
    assert_eq!(tasks::post_ready(&c, &env.me, LATER).unwrap(), Next::Post { start: false });
    assert_eq!(store::get(&c, &env.me).unwrap().messages.last().unwrap().author, tasks::AUTHOR);
    // 只有没做成的：存卡，不接；给模型的历史写一句没做成
    done("T2", "failed", "2026-12-05T10:07:00.000Z");
    assert_eq!(tasks::decide(&c, &env.me).unwrap(), Next::Post { start: false });
    tasks::post_ready(&c, &env.me, LATER).unwrap();
    let h = run::history(&store::get(&c, &env.me).unwrap());
    assert!(h.last().unwrap().text().contains("没做成"), "{}", h.last().unwrap().text());
    // 最后一条是站主的（他刚说、那一回还没开始）：不另接，他那一回会看到卡
    done("T3", "done", "2026-12-05T10:08:00.000Z");
    store::add_message(&c, &env.me, "you", &json!({ "text": "还有呢" }), "2026-12-05T10:07:30.000Z").unwrap();
    assert_eq!(tasks::decide(&c, &env.me).unwrap(), Next::Post { start: false });
}

#[test]
fn quitting_marks_running_tasks_unfinished_and_they_never_rerun() {
    let env = env_with(false);
    let c = env.db.0.lock().unwrap();
    tasks::insert(&c, &env.me, "T1", &ask_of(Crewed::Search, "搜一下"), NOW).unwrap();
    tasks::insert(&c, &env.me, "T2", &ask_of(Crewed::Find, "查一下"), NOW).unwrap();
    tasks::land(&c, "T2", &tasks::Done { status: "done", report: "查到了。".into(), note: String::new(), cost_usd: 0.0, steps: Vec::new() }, DONE_AT).unwrap();
    // 下次打开：还标着在跑的改成没做完，做完的不动
    assert_eq!(tasks::on_startup(&c), 1);
    let rows = tasks::list(&c, &env.me).unwrap();
    assert_eq!(rows.iter().map(|r| r.status.as_str()).collect::<Vec<_>>(), ["unfinished", "done"]);
    assert!(rows[0].finished_at.is_some() && !rows[0].note.is_empty());
    // 没做完的也出一张卡（「没做完」），模型下一回看得到；不接、不重跑
    let conv = store::get(&c, &env.me).unwrap();
    let cards: Vec<&serde_json::Value> = conv.messages.iter().filter(|m| m.author == tasks::AUTHOR).map(|m| &m.body).collect();
    assert_eq!(cards.iter().filter_map(|b| b["task"]["status"].as_str()).collect::<Vec<_>>(), ["unfinished", "done"]);
    let h = run::history(&conv);
    assert!(h.iter().any(|m| m.text().contains("没做成：关 Pith 时还没做完")), "{h:?}");
    assert!(tasks::unposted(&c, &env.me).unwrap().is_empty());
    assert_eq!(tasks::list(&c, &env.me).unwrap()[0].status, "unfinished", "不重跑");
    assert_eq!(tasks::on_startup(&c), 0, "再开一次没有要标的");
    assert_eq!(store::get(&c, &env.me).unwrap().messages.len(), conv.messages.len(), "卡不重存");
    drop(c);
    // 退出那一刻正在跑的：落成「没做完」
    let model = MockModel::with_brain(spec(), harness::brain::brain());
    let m = meter("chat-task-quit", 30.0);
    let (cancel, quitting) = (AtomicBool::new(true), AtomicBool::new(true));
    let sink = |_e: Event| {};
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &m, conversation: Some(&env.me), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    assert_eq!(tasks::execute(&ctx, &ask_of(Crewed::Read, "读"), &quitting).status, "unfinished");
    // 停这一件（`chat_task_stop`）：停了
    let quitting = AtomicBool::new(false);
    assert_eq!(tasks::execute(&ctx, &ask_of(Crewed::Read, "读"), &quitting).status, "stopped");
    // 停一件、删对话只停该停的；退出时全停、不再收新的
    let t = Tasks::default();
    let a = t.claim("C1", "A").unwrap();
    let b = t.claim("C2", "B").unwrap();
    let on = |x: &Arc<AtomicBool>| x.load(std::sync::atomic::Ordering::SeqCst);
    assert!(t.stop("A") && !t.stop("没有这件"));
    assert!(on(&a.cancel) && !on(&b.cancel) && !on(&a.dropped), "停一件不算删对话");
    // 删对话：停下、标上（不发通知、不出事件）
    t.stop_conv("C2");
    assert!(on(&b.cancel) && on(&b.dropped));
    t.quit_all();
    assert!(t.quitting() && t.claim("C3", "C").is_err());
}

#[test]
fn search_over_the_threshold_does_not_search_and_says_so() {
    let env = env_with(true);
    let e = Scoped { inner: &env, kind: Crewed::Search }.web_search("斯密 分工 最新研究", 3).unwrap_err();
    assert!(e.starts_with(OVER_THRESHOLD) && e.contains("斯密 分工 最新研究"), "{e}");
    // 跑一件「搜」：报告里原样带着这一句，主对话拿到它去问站主；不换着法子再搜
    let model = MockModel::with_brain(spec(), harness::brain::brain());
    let m = meter("chat-task-over", 30.0);
    env.db.0.lock().unwrap().execute("INSERT INTO chat_tasks (uid, conversation_id, kind, title, task, started_at) SELECT 'T0', id, 'search', '搜', '搜', ?1 FROM conversations", [NOW]).unwrap();
    let d = run_task(&env, &model, &m, "T0", &ask_of(Crewed::Search, "斯密 分工 最新研究"));
    assert_eq!(d.status, "done");
    assert!(d.report.contains(OVER_THRESHOLD), "{}", d.report);
    let searched = model.requests().last().unwrap().messages.iter().flat_map(|m| m.parts.iter()).filter(|p| matches!(p, Part::ToolCall { name, .. } if name == "web_search")).count();
    assert_eq!(searched, 1);
    // 门槛以下的照搜
    let env = env_with(false);
    assert!(Scoped { inner: &env, kind: Crewed::Search }.web_search("斯密", 3).unwrap().0.contains("example.org"));
}

#[test]
fn background_cost_lands_on_the_conversation_and_the_month_cap_stops_it() {
    let env = env_with(false);
    let model = Billed(MockModel::with_brain(spec(), harness::brain::brain()));
    let m = meter("chat-task-cost", 30.0);
    let d = run_task(&env, &model, &m, "T1", &ask_of(Crewed::Find, "斯密的分工"));
    assert_eq!(d.status, "done", "{d:?}");
    assert!(d.cost_usd > 0.0);
    let calls = m.ledger.all().unwrap();
    assert!(!calls.is_empty());
    assert!(calls.iter().all(|c| c.purpose == "chat_task" && c.conversation.as_deref() == Some(env.me.as_str())), "{calls:?}");
    let sum: f64 = calls.iter().map(|c| c.cost_usd).sum();
    assert!((sum - d.cost_usd).abs() < 1e-9, "{sum} {}", d.cost_usd);
    // 月上限：一步都发不出去，停下、记「没做成」，说清为什么
    let capped = meter("chat-task-cap", 0.0);
    let d = run_task(&env, &model, &capped, "T2", &ask_of(Crewed::Find, "斯密的分工"));
    assert_eq!(d.status, "failed", "{d:?}");
    assert!(d.note.contains("月上限"), "{}", d.note);
    assert!(capped.ledger.all().unwrap().is_empty());
}

#[test]
fn two_background_tasks_write_the_ledger_at_the_same_time_without_losing_any() {
    let env = Arc::new(env_with(false));
    let m = Arc::new(meter("chat-task-two", 30.0));
    let asks = [ask_of(Crewed::Find, "斯密 分工"), ask_of(Crewed::Read, "Stigler 分工定理")];
    {
        let c = env.db.0.lock().unwrap();
        for (i, a) in asks.iter().enumerate() {
            tasks::insert(&c, &env.me, &format!("T{i}"), a, NOW).unwrap();
        }
    }
    let go = Arc::new(std::sync::Barrier::new(2));
    let threads: Vec<_> = asks
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, ask)| {
            let (env, m, go) = (env.clone(), m.clone(), go.clone());
            std::thread::spawn(move || {
                let model = MockModel::with_brain(spec(), harness::brain::brain());
                go.wait();
                let uid = format!("T{i}");
                let d = run_task(&env, &model, &m, &uid, &ask);
                // 各自做完就存卡（App 里是各自的线程各自 `deliver`）
                tasks::post_ready(&env.db.0.lock().unwrap(), &env.me, DONE_AT).unwrap();
                d
            })
        })
        .collect();
    let reports: Vec<String> = threads.into_iter().map(|t| t.join().unwrap().report).collect();
    let c = env.db.0.lock().unwrap();
    let ledger: Vec<String> = evidence::list(&c, &env.me).unwrap().into_iter().filter_map(|e| e.handle).collect();
    let want: Vec<String> = reports.iter().flat_map(|r| crate::kb::cite::handles(r)).map(|h| h.to_string()).collect();
    assert!(!want.is_empty());
    for h in &want {
        assert!(ledger.contains(h), "{h} 丢了：{ledger:?}");
    }
    assert_eq!(store::get(&c, &env.me).unwrap().messages.iter().filter(|m| m.author == tasks::AUTHOR).count(), 2, "两张卡都在");
    assert!(tasks::list(&c, &env.me).unwrap().iter().all(|r| r.posted_at.is_some()));
}

#[test]
fn a_fifth_background_task_in_one_conversation_is_refused() {
    let env = env_with(false);
    let m = meter("chat-task-five", 30.0);
    // 主对话一回派五件：前四件马上交回，第五件回错误
    let calls: Vec<(&str, serde_json::Value)> = (0..5).map(|i| ("delegate", json!({ "kind": "read", "title": format!("第 {i} 件"), "task": "读", "background": true }))).collect();
    let model = MockModel::scripted(spec(), vec![Turn::calls(calls), Turn::text("派出去了。")]);
    let o = main_round(&env, &model, &m, vec![Message::user("读五篇")]);
    assert_eq!(o.ending, Ending::Done);
    let got = results(&o);
    assert_eq!(got.iter().filter(|(_, e)| !e).count(), 4, "{got:?}");
    assert!(got.iter().any(|(r, e)| *e && r.contains("到上限")), "{got:?}");
    assert_eq!(tasks::list(&env.db.0.lock().unwrap(), &env.me).unwrap().len(), 4);
    // 别的对话不占这一段的位置；做完一件让出一个
    assert!(env.tasks.claim("另一段", "X1").is_ok());
    let first = env.sent.lock().unwrap()[0].0.clone();
    env.tasks.leave(&first);
    assert!(env.tasks.claim(&env.me, "X2").is_ok());
    assert_eq!(env.tasks.count(), 5);
    // 「审」「工」放不到后台；draft 只给「审」
    let model = MockModel::scripted(spec(), vec![Turn::calls(vec![("delegate", json!({ "kind": "review", "title": "审", "task": "审", "background": true })), ("delegate", json!({ "kind": "read", "title": "读", "task": "读", "draft": "一句" }))]), Turn::text("好")]);
    let errors: Vec<String> = results(&main_round(&env, &model, &m, vec![Message::user("审")])).into_iter().filter(|(_, e)| *e).map(|(r, _)| r).collect();
    assert!(errors.iter().any(|e| e.contains("只有 find、search、read 能放到后台")), "{errors:?}");
    assert!(errors.iter().any(|e| e.contains("draft 只给 kind=review")), "{errors:?}");
}

#[test]
fn review_with_a_draft_checks_it_against_the_evidence_ledger() {
    let env = env_with(false);
    let m = meter("chat-task-draft", 30.0);
    // 先读过原文：账上有
    say(&env, Some("斯密说分工受什么限制？"), &m);
    let handles: Vec<String> = evidence::list(&env.db.0.lock().unwrap(), &env.me).unwrap().into_iter().filter_map(|e| e.handle).collect();
    assert!(!handles.is_empty());
    let draft = format!("斯密说分工受市场范围的限制 [{}]。", handles[0]);
    let model = MockModel::scripted(spec(), vec![Turn::call("delegate", json!({ "kind": "review", "title": "核草稿", "task": "核这份草稿", "draft": draft })), Turn::text("核过了。")]);
    let o = main_round(&env, &model, &m, vec![Message::user("核一下")]);
    assert_eq!(o.ending, Ending::Done);
    // 「审」拿到的：草稿 + 账上的原文（原文本身，不只是编号），只读
    let seen = env.crew.requests();
    let first = seen.iter().find(|r| r.system.iter().any(|b| b.text.contains("逐句核一份要给站主的草稿"))).expect("派了核草稿的「审」");
    let asked = first.messages[0].text();
    assert!(asked.contains(DRAFT_MARK) && asked.contains(&draft), "{asked}");
    assert!(asked.contains("市场小，分工就细不下去"), "账上的原文：{asked}");
    let tools: Vec<&str> = first.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(!tools.contains(&"write_file") && !tools.contains(&"bash_run"), "{tools:?}");
    let (report, failed) = results(&o).remove(0);
    assert!(!failed && report.contains("结论：通过"), "{report}");
    // 不在项目里、没给 draft 的「审」：没有改动可看，回错误
    let model = MockModel::scripted(spec(), vec![Turn::call("delegate", json!({ "kind": "review", "title": "审", "task": "审" })), Turn::text("好")]);
    assert!(results(&main_round(&env, &model, &m, vec![Message::user("审")]))[0].1);
}

/// 审核第 9 条：卡上、任务列表的几句不带编号
#[test]
fn summaries_drop_citation_marks() {
    assert_eq!(tasks::summary_of("斯密说分工受市场限制 [1]，Stigler 接着说 [2, 3]。后面 [P12] 还有 [W3, P4]。"), "斯密说分工受市场限制 ，Stigler 接着说 。后面 还有 。");
    assert_eq!(tasks::summary_of("数组 a[i] 和 [注] 留着"), "数组 a[i] 和 [注] 留着");
    // 卡上不排 Markdown：记号去掉（真窗口验收里卡上露出了 `**结论**`）
    assert_eq!(tasks::summary_of("## 结论\n\n- **结论：知识库里有这份说明**，即材料 `27`。"), "结论 结论：知识库里有这份说明，即材料 27。");
}

fn done_with(report: &str) -> tasks::Done {
    tasks::Done { status: "done", report: report.into(), note: String::new(), cost_usd: 0.0, steps: Vec::new() }
}

/// 一段对话：站主问、主角色答了（派出去了），登记几件在跑的
fn sent(env: &TaskEnv, uids: &[&str]) {
    let c = env.db.0.lock().unwrap();
    store::add_message(&c, &env.me, "you", &json!({ "text": "读一下" }), NOW).unwrap();
    store::add_message(&c, &env.me, "pith", &json!({ "paragraphs": ["派出去了"] }), NOW).unwrap();
    for uid in uids {
        tasks::insert(&c, &env.me, uid, &ask_of(Crewed::Read, "读"), NOW).unwrap();
    }
}

fn authors(env: &TaskEnv) -> Vec<String> {
    store::get(&env.db.0.lock().unwrap(), &env.me).unwrap().messages.iter().map(|m| m.author.clone()).collect()
}

/// 审核第 2、10 条、第 12/13 期中 1：落库以后先占位再存卡，占到了、要接就交回这个位置；对话删了停下的只落库，不存卡
#[test]
fn finishing_lands_then_claims_the_slot_before_posting() {
    let env = env_with(false);
    let runs = run::Runs::default();
    sent(&env, &["T1", "T2", "T3"]);
    let claim = tasks::finish(&env.db.0, &runs, "T1", &env.me, &done_with("读完了。"), false, DONE_AT).unwrap().expect("空着：占到、要接");
    assert!(runs.running(&env.me), "位置交给自己接的那一回");
    assert_eq!(authors(&env).last().unwrap(), tasks::AUTHOR, "界面收到事件之前卡已经在了");
    // 那一回占着：再做完的只落库，不插进它中间
    assert!(tasks::finish(&env.db.0, &runs, "T2", &env.me, &done_with("又读完一篇。"), false, DONE_AT).unwrap().is_none());
    let rows = tasks::list(&env.db.0.lock().unwrap(), &env.me).unwrap();
    assert!(rows[1].status == "done" && rows[1].posted_at.is_none());
    runs.release(&env.me, &claim);
    // 删对话停下的、退出时停下的：只落库
    let stopped = tasks::Done { status: "stopped", ..done_with("读完了。") };
    assert!(tasks::finish(&env.db.0, &runs, "T3", &env.me, &stopped, true, DONE_AT).unwrap().is_none());
    let rows = tasks::list(&env.db.0.lock().unwrap(), &env.me).unwrap();
    assert!(rows[2].status == "stopped" && rows[2].posted_at.is_none());
    assert!(!runs.running(&env.me), "只落库的不占位");
}

/// 审核第 6 条：上一回是站主点停的，只存卡、不接（占的位置让出来）
#[test]
fn a_round_the_user_stopped_is_not_continued() {
    let env = env_with(false);
    let runs = run::Runs::default();
    {
        let c = env.db.0.lock().unwrap();
        store::add_message(&c, &env.me, "you", &json!({ "text": "读一下" }), NOW).unwrap();
        store::add_message(&c, &env.me, "pith", &json!({ "paragraphs": ["写到一半"], "ending": "stopped" }), NOW).unwrap();
        tasks::insert(&c, &env.me, "T1", &ask_of(Crewed::Read, "读"), NOW).unwrap();
    }
    assert!(tasks::finish(&env.db.0, &runs, "T1", &env.me, &done_with("读完了。"), false, DONE_AT).unwrap().is_none());
    assert_eq!(authors(&env).last().unwrap(), tasks::AUTHOR);
    assert!(!runs.running(&env.me));
}

/// 第 12/13 期中 1：两件几乎同时做完，只有一件占得到位置、只接一回；接的那一回开始以前存了的卡都在它前面，
/// 没赶上的等它答完（收尾时存）。重复多次跑
#[test]
fn two_tasks_finishing_together_start_one_round_and_never_post_into_it() {
    for _ in 0..20 {
        let env = Arc::new(env_with(false));
        let runs = Arc::new(run::Runs::default());
        sent(&env, &["T1", "T2"]);
        let go = Arc::new(std::sync::Barrier::new(2));
        let claims: Vec<Option<run::Claim>> = ["T1", "T2"]
            .into_iter()
            .map(|uid| {
                let (env, runs, go) = (env.clone(), runs.clone(), go.clone());
                std::thread::spawn(move || {
                    go.wait();
                    tasks::finish(&env.db.0, &runs, uid, &env.me, &done_with(&format!("{uid} 读完了。")), false, DONE_AT).unwrap()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect();
        assert_eq!(claims.iter().filter(|c| c.is_some()).count(), 1, "只接一回");
        let claim = claims.into_iter().flatten().next().unwrap();
        // 自己接的那一回：读历史、答完存下；收尾时（`Leave`）没赶上的卡存在它后面
        let before = authors(&env);
        let posted = before.iter().filter(|a| *a == tasks::AUTHOR).count();
        assert!(posted >= 1);
        run::save_reply(&env.db.0.lock().unwrap(), &env.me, "pith", None, &json!({ "paragraphs": ["接着说"] }), DONE_AT).unwrap();
        let after = authors(&env);
        assert_eq!(after[..before.len()], before[..], "那一回答的时候没有卡插进来");
        let next = tasks::post_ready(&env.db.0.lock().unwrap(), &env.me, LATER).unwrap();
        let all = authors(&env);
        assert_eq!(all.iter().filter(|a| *a == tasks::AUTHOR).count(), 2, "两张卡都在：{all:?}");
        if posted == 2 {
            assert_eq!(next, Next::Nothing, "两张都在那一回之前：不再接");
            assert_eq!(all.last().unwrap(), "pith");
        } else {
            assert_eq!(all.last().unwrap(), tasks::AUTHOR, "没赶上的接在那一回的回答后面");
        }
        runs.release(&env.me, &claim);
    }
}

/// 第 12/13 期中 1：做完时站主那一回正在答：卡不插进它中间，它答完收尾时存、接上
#[test]
fn a_task_finishing_while_the_user_is_answered_waits_for_that_round() {
    let env = env_with(false);
    let runs = run::Runs::default();
    sent(&env, &["T1"]);
    // 站主说了一句：先占位、再存这一句（`chat_send`）
    let mine = runs.claim(&env.me, "pith").unwrap();
    store::add_message(&env.db.0.lock().unwrap(), &env.me, "you", &json!({ "text": "先看别的" }), NOW).unwrap();
    assert!(tasks::finish(&env.db.0, &runs, "T1", &env.me, &done_with("读完了。"), false, DONE_AT).unwrap().is_none());
    assert_eq!(authors(&env).last().unwrap(), "you", "卡没插在站主这句和回答中间");
    run::save_reply(&env.db.0.lock().unwrap(), &env.me, "pith", None, &json!({ "paragraphs": ["好"] }), DONE_AT).unwrap();
    // 收尾（`Leave`）：存卡、要接就原地交给下一回
    assert_eq!(tasks::post_ready(&env.db.0.lock().unwrap(), &env.me, LATER).unwrap(), Next::Post { start: true });
    assert!(runs.hand_over(&env.me, &mine.view, "pith").is_some());
    assert_eq!(authors(&env), ["you", "pith", "you", "pith", "task"]);
}

/// 第 12/13 期低 3：存卡出错不连带丢掉落库（不会一直「在跑」），占的位置让出来；收尾时崩了也让出后台的位置
#[test]
fn a_failed_post_still_lands_and_a_panic_still_frees_the_seat() {
    let env = env_with(false);
    let runs = run::Runs::default();
    sent(&env, &["T1"]);
    env.db.0.lock().unwrap().execute_batch("CREATE TEMP TRIGGER no_cards BEFORE INSERT ON messages BEGIN SELECT RAISE(FAIL, '写不进'); END;").unwrap();
    assert!(tasks::finish(&env.db.0, &runs, "T1", &env.me, &done_with("读完了。"), false, DONE_AT).is_err());
    let row = tasks::list(&env.db.0.lock().unwrap(), &env.me).unwrap().remove(0);
    assert!(row.status == "done" && row.posted_at.is_none(), "{row:?}");
    assert!(!runs.running(&env.me));
    // 下一回收尾时照样存得上
    env.db.0.lock().unwrap().execute_batch("DROP TRIGGER no_cards;").unwrap();
    assert!(tasks::deliver_in(&env.db.0, &runs, &env.me, LATER).unwrap().is_some());
    // 后台的位置：线程收尾时崩了也让出来
    let t = Tasks::default();
    t.claim("C1", "A").unwrap();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _seat = tasks::Seat { tasks: &t, uid: "A".into() };
        panic!("收尾时崩了");
    }));
    assert_eq!(t.count(), 0);
}

/// 审核第 5 条：退出那一刻刚做完、卡还没存的，下次启动补存卡（不接一回）；停在 ASK 卡上的照旧等
#[test]
fn cards_left_unposted_at_quit_are_posted_on_startup() {
    let env = env_with(false);
    let other = store::create(&env.db.0.lock().unwrap(), "另一段", "pith", &[], None, None, NOW).unwrap();
    let c = env.db.0.lock().unwrap();
    let d = tasks::Done { status: "done", report: "读完了。".into(), note: String::new(), cost_usd: 0.0, steps: Vec::new() };
    for (conv, uid) in [(&env.me, "T1"), (&other, "T2")] {
        store::add_message(&c, conv, "you", &json!({ "text": "读一下" }), NOW).unwrap();
        store::add_message(&c, conv, "pith", &json!({ "paragraphs": ["派出去了"] }), NOW).unwrap();
        tasks::insert(&c, conv, uid, &ask_of(Crewed::Read, "读"), NOW).unwrap();
        tasks::land(&c, uid, &d, DONE_AT).unwrap();
    }
    store::pending_put(&c, &other, &store::Pending { message: 1, call_id: "a1".into(), card: json!({}), results: json!([]) }, NOW).unwrap();
    tasks::on_startup(&c);
    assert_eq!(store::get(&c, &env.me).unwrap().messages.last().unwrap().author, tasks::AUTHOR);
    assert_eq!(store::get(&c, &other).unwrap().messages.last().unwrap().author, "pith", "停在 ASK 卡上的不插卡");
    assert!(tasks::unposted(&c, &other).unwrap().len() == 1);
}

/// 审核第 4 条：任务卡存着对话（delegate 和它的结果）：压缩以后编号照样认得、列在读过的原文里；账空了补得回来（引过）
#[test]
fn compaction_and_backfill_keep_the_task_reports_handles() {
    let env = env_with(false);
    let m = meter("chat-task-compact", 30.0);
    say(&env, Some("后台读一下斯密的分工"), &m);
    let (uid, ask) = env.sent.lock().unwrap()[0].clone();
    let model = MockModel::with_brain(spec(), harness::brain::brain());
    let d = run_task(&env, &model, &m, &uid, &ask);
    let c = env.db.0.lock().unwrap();
    tasks::post_ready(&c, &env.me, DONE_AT).unwrap();
    let handles: Vec<String> = crate::kb::cite::handles(&d.report).iter().map(|h| h.to_string()).collect();
    assert!(!handles.is_empty());
    // 压缩：盖到任务卡的那一段
    let ms = store::get(&c, &env.me).unwrap().messages;
    let summary = format!("后台读到的是 [{}]。", handles[0]);
    let (block, text) = super::compact::block(&c, &summary, &ms, &evidence::app_reads).unwrap();
    assert!(text.contains(&format!("[{}]", handles[0])), "编号认得，摘要里留着：{text}");
    let read = block.split("## 读过的原文").nth(1).unwrap_or("");
    assert!(handles.iter().all(|h| read.contains(h.as_str())), "{block}");
    // 账空了（老对话第一次打开）：从存下的对话补，任务卡的编号算引过
    c.execute("DELETE FROM chat_evidence", []).unwrap();
    assert!(evidence::backfill(&c, &env.me, &evidence::app_reads, LATER).unwrap() > 0);
    let ledger = evidence::list(&c, &env.me).unwrap();
    assert!(handles.iter().all(|h| ledger.iter().any(|e| e.handle.as_deref() == Some(h.as_str()) && e.cited)), "{ledger:?}");
    // 按这一支现扫的（右栏、「审」、报告用）：一样认得、算引过
    let branch = evidence::on_branch(&c, &env.me, &evidence::app_reads).unwrap();
    assert!(handles.iter().all(|h| branch.iter().any(|e| e.handle.as_deref() == Some(h.as_str()) && e.cited)), "{branch:?}");
}

/// 审核第 2、3 条：「在回答」的位置先占后用：同时只有一处占得到；占了没用上让出来；收尾时原地交给下一回，中间不空
#[test]
fn the_answering_slot_is_claimed_atomically_and_handed_over_without_a_gap() {
    let runs = run::Runs::default();
    let first = runs.claim("c1", "pith").unwrap();
    assert_eq!(runs.claim("c1", "pith").err().as_deref(), Some(run::BUSY), "后台接的一回占着：站主这一句不存、照旧说还在回答");
    assert!(runs.claim("c2", "pith").is_ok(), "别的对话不受影响");
    // 收尾、要接：原地换成下一回的
    let next = runs.hand_over("c1", &first.view, "pith").expect("交出去");
    assert!(runs.running("c1"));
    // 旧的那一回再拿掉自己：不动已经交出去的
    runs.leave("c1", &first.view);
    assert!(runs.running("c1"), "交出去的不被旧的拿掉");
    assert!(runs.hand_over("c1", &first.view, "pith").is_none(), "不是自己的不能再交");
    runs.release("c1", &next);
    assert!(!runs.running("c1"));
    // 两处同时抢：只有一处占到
    let runs = Arc::new(run::Runs::default());
    let got: Vec<bool> = (0..8)
        .map(|_| {
            let runs = runs.clone();
            std::thread::spawn(move || runs.claim("c3", "pith").is_ok())
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|t| t.join().unwrap())
        .collect();
    assert_eq!(got.iter().filter(|x| **x).count(), 1);
}

/// 审核第 7 条：放行只给那一次调用（现造一个放行的 Tavily），没有共用的开关；没有 Tavily 的密钥就没得放行
#[test]
fn approving_a_search_is_per_call() {
    let dir = crate::db::tests::temp_dir("chat-task-approve");
    let web = crate::web::mock(&dir, Arc::default(), Arc::new(crate::net::Fixtures { round: 1 }));
    let cancel = AtomicBool::new(false);
    assert!(crate::web::search_approved(&web, "斯密", 3, &cancel).unwrap_err().contains("Tavily"));
    // 不放行的入口照常搜（子代理「搜」只走这一个）
    assert!(crate::web::search(&web, "斯密", 3, &cancel).is_ok());
}

/// 第 13 期（压缩研究）：主对话的规矩说清楚大批阅读交给子代理、长的放到后台
#[test]
fn the_main_rules_hand_big_reading_to_subagents() {
    let rules = pith(&env_with(false)).iter().map(|b| b.text.clone()).collect::<Vec<_>>().join("\n");
    assert!(rules.contains("别在这里一篇篇读") && rules.contains("background"), "{rules}");
}

/// 第 13 期（压缩研究）：压过以后仍在门槛上的，连着几回不再压；对话再长一截才压
#[test]
fn compaction_does_not_repeat_every_round() {
    use super::compact::{REGROW, due};
    let window = 100_000u64;
    let fixed = 5_000u64;
    // 没压过：到门槛就压
    let mut chat = 80_000u64;
    let mut last_after: Option<u64> = None;
    let mut compacted = 0;
    for _ in 0..6 {
        if due(chat + fixed, chat, window, last_after) {
            compacted += 1;
            // 压完：最近几回本身就大，还在门槛上
            chat = 78_000;
            last_after = Some(chat);
        }
        // 每一回涨一点
        chat += 2_000;
    }
    assert_eq!(compacted, 1, "连着几回都在门槛上，只压一次");
    // 再涨够窗口的一成半：再压
    let grown = last_after.unwrap() + (window as f64 * REGROW) as u64;
    assert!(due(grown + fixed, grown, window, last_after));
    assert!(!due(grown + fixed - 2_000, grown - 2_000, window, last_after));
    // 没到门槛的不压
    assert!(!due(50_000, 45_000, window, None));
}

/// 第 13 期（压缩研究）：后台的长活有 update_plan，每一轮发出去的最后附着它的清单；存下的对话不带，前台的子代理不这样
#[test]
fn background_work_recites_its_plan_at_the_end_of_each_request() {
    let env = env_with(false);
    let m = meter("chat-task-recite", 30.0);
    let script = || {
        vec![
            Turn::call("update_plan", json!({ "items": [{ "content": "找三篇综述", "status": "in_progress" }, { "content": "写报告", "status": "pending" }] })),
            Turn::call("kb_search", json!({ "query": "分工", "limit": 2 })),
            Turn::text("报告：读完了。"),
        ]
    };
    let cancel = AtomicBool::new(false);
    let sink = |_e: Event| {};
    let model = MockModel::scripted(spec(), script());
    let ctx = Ctx { model: &model, effort: None, strong: None, meter: &m, conversation: Some(&env.me), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let o = crate::harness::crew::run_crew_with(&ctx, Crewed::Read, "任务：读五篇".into(), None, "chat_task", true);
    assert_eq!(o.ending, Ending::Done);
    let seen = model.requests();
    assert!(seen[0].tools.iter().any(|t| t.name == "update_plan") && seen[0].system.iter().any(|b| b.text == prompt::LONG_RULES));
    let tail = |r: &Request| match r.messages.last().and_then(|m| m.parts.last()) {
        Some(Part::Text { text }) => text.clone(),
        _ => String::new(),
    };
    assert!(!tail(&seen[0]).contains("你的清单"), "还没列清单");
    for r in &seen[1..] {
        let t = tail(r);
        assert!(t.starts_with("（你的清单") && t.contains("[>] 找三篇综述") && t.contains("[ ] 写报告"), "{t}");
    }
    // 发出去的前文只往后长：上一次附的复述下一次还在原处（思考块绑着前文，`harness::bind`）
    for w in seen.windows(2) {
        assert_eq!(w[0].messages[..], w[1].messages[..w[0].messages.len()]);
    }
    assert!(o.turns.iter().flat_map(|t| t.parts.iter()).all(|p| !matches!(p, Part::Text { text } if text.contains("你的清单"))), "存下的对话不带复述");
    // 前台的子代理：没有 update_plan，不复述
    let model = MockModel::scripted(spec(), script());
    let ctx = Ctx { model: &model, ..ctx };
    crate::harness::crew::run_crew(&ctx, Crewed::Read, "任务：读五篇".into(), None, "chat_subagent");
    let seen = model.requests();
    assert!(!seen[0].tools.iter().any(|t| t.name == "update_plan"));
    assert!(seen.iter().all(|r| !tail(r).contains("你的清单")));
    // 后台的活走的就是这一条（`tasks::execute`）
    let model = MockModel::scripted(spec(), script());
    let ctx = Ctx { model: &model, ..ctx };
    assert_eq!(tasks::execute(&ctx, &ask_of(Crewed::Find, "查五篇"), &AtomicBool::new(false)).status, "done");
    assert!(tail(&model.requests()[1]).starts_with("（你的清单"));
}

/// 审核 M1：A 支上派的活，站主重答成 B 支以后才做完：卡接回 A 支（不换看着的、不另接一回），B 支给模型的历史里没有它；
/// 换回 A 支看得到。旧数据（不知道在哪一支派的）照旧接在看着的这一支
#[test]
fn a_card_goes_back_to_the_branch_that_sent_it() {
    let env = env_with(false);
    let data = crate::db::tests::temp_dir("task-branch");
    let done = |c: &rusqlite::Connection, uid: &str, report: &str| {
        tasks::land(c, uid, &tasks::Done { status: "done", report: report.into(), note: String::new(), cost_usd: 0.0, steps: Vec::new() }, DONE_AT).unwrap();
    };
    let reports = |c: &rusqlite::Connection| -> String { run::history(&store::get(c, &env.me).unwrap()).iter().map(|m| m.text()).collect::<Vec<_>>().join("\n") };
    let a = {
        let c = env.db.0.lock().unwrap();
        store::add_message(&c, &env.me, "you", &json!({ "text": "读一下", "role": "pith", "sent": "读一下" }), NOW).unwrap();
        tasks::insert(&c, &env.me, "T1", &ask_of(Crewed::Read, "读"), NOW).unwrap();
        store::add_message(&c, &env.me, "pith", &json!({ "paragraphs": ["派出去了"] }), NOW).unwrap();
        // 做完了、卡还没存（主角色在答、停在 ASK 卡上的时候做完的）
        done(&c, "T1", "A 支要的报告：甲乙丙。");
        store::get(&c, &env.me).unwrap().messages[0].position
    };
    // 重答成 B 支（`chat_retry` 的那一段）：做完了的卡不接到新的这一句后面
    let ask = run::Retry { position: a, text: "读一下（改）".into(), role: "pith".into(), command: None, env: None, refs: Vec::new() };
    run::retry_in(&env.db.0, &data, &env.me, &ask, "2026-12-05", LATER, || {}).unwrap();
    let c = env.db.0.lock().unwrap();
    let conv = store::get(&c, &env.me).unwrap();
    assert_eq!(conv.messages.len(), 1, "B 支只有新的这一句");
    assert!(!reports(&c).contains("甲乙丙"));
    assert!(tasks::list(&c, &env.me).unwrap()[0].posted_at.is_some(), "卡存了，接在 A 支上");
    // B 支答完以后又一件在 A 支上派的做完：不另接一回
    store::add_message(&c, &env.me, "pith", &json!({ "paragraphs": ["B 支的回答"] }), LATER).unwrap();
    let b_leaf = store::get(&c, &env.me).unwrap().messages.last().unwrap().id;
    tasks::insert(&c, &env.me, "T2", &ask_of(Crewed::Read, "读"), NOW).unwrap();
    let (a_leaf,): (i64,) = c.query_row("SELECT id FROM messages WHERE body LIKE '%派出去了%'", [], |r| Ok((r.get(0)?,))).unwrap();
    c.execute("UPDATE chat_tasks SET origin_id = ?1 WHERE uid = 'T2'", [a_leaf]).unwrap();
    done(&c, "T2", "A 支的第二份：丁戊。");
    assert_eq!(tasks::decide(&c, &env.me).unwrap(), Next::Post { start: false });
    tasks::post_ready(&c, &env.me, LATER).unwrap();
    let conv = store::get(&c, &env.me).unwrap();
    assert_eq!(conv.messages.last().unwrap().id, b_leaf, "看着的还是 B 支");
    assert!(!reports(&c).contains("丁戊"));
    // 换回 A 支：两张卡都在，给模型的历史里有
    store::show_variant(&c, &env.me, a).unwrap();
    let conv = store::get(&c, &env.me).unwrap();
    assert_eq!(conv.messages.iter().filter(|m| m.author == tasks::AUTHOR).count(), 2);
    let h = reports(&c);
    assert!(h.contains("甲乙丙") && h.contains("丁戊"), "{h}");
    // 旧数据：不知道在哪一支派的，接在看着的这一支后面
    let b = conv.messages[0].variants.as_ref().unwrap().positions[1];
    store::show_variant(&c, &env.me, b).unwrap();
    tasks::insert(&c, &env.me, "T3", &ask_of(Crewed::Read, "读"), NOW).unwrap();
    c.execute("UPDATE chat_tasks SET origin_id = NULL WHERE uid = 'T3'", []).unwrap();
    done(&c, "T3", "旧的：己庚。");
    tasks::post_ready(&c, &env.me, LATER).unwrap();
    assert_eq!(store::get(&c, &env.me).unwrap().messages.last().unwrap().author, tasks::AUTHOR);
    assert!(reports(&c).contains("己庚"));
}

/// migration 0031：升级前存下的后台的活没有 `origin_id`（NULL），读得出来，卡照旧接在看着的这一支后面
#[test]
fn tasks_saved_before_0031_upgrade_without_an_origin() {
    use crate::db;
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    db::configure(&c).unwrap();
    db::upgrade(&mut c, &db::MIGRATIONS[..30], None).unwrap();
    let uid = store::create(&c, "老的", "pith", &[], None, None, NOW).unwrap();
    store::add_message(&c, &uid, "you", &json!({ "text": "读一下", "sent": "读一下" }), NOW).unwrap();
    store::add_message(&c, &uid, "pith", &json!({ "paragraphs": ["派出去了"] }), NOW).unwrap();
    let conv = store::conv_id(&c, &uid).unwrap();
    c.execute(
        "INSERT INTO chat_tasks (uid, conversation_id, kind, title, task, status, report, started_at, finished_at) VALUES ('T0', ?1, 'read', '读', '读', 'done', '旧的报告。', ?2, ?3)",
        rusqlite::params![conv, NOW, DONE_AT],
    )
    .unwrap();
    db::upgrade(&mut c, db::MIGRATIONS, None).unwrap();
    crate::search::attach_memory(&c).unwrap();
    assert_eq!(tasks::list(&c, &uid).unwrap()[0].origin, None);
    tasks::post_ready(&c, &uid, LATER).unwrap();
    let conv = store::get(&c, &uid).unwrap();
    assert_eq!(conv.messages.last().unwrap().author, tasks::AUTHOR);
    assert!(run::history(&conv).last().unwrap().text().contains("旧的报告"));
    // 新登记的记下派的那一刻看着的最后一条
    tasks::insert(&c, &uid, "T1", &ask_of(Crewed::Read, "读"), NOW).unwrap();
    assert_eq!(tasks::list(&c, &uid).unwrap()[1].origin, Some(conv.messages.last().unwrap().id));
}
