//! 2.0.0 第 16 期的真跑（默认忽略；联网、花钱，算进 2.0.0 的上限，`decisions/0069`）。
//!
//! 和 App 走同一条路：真模型、`ChatEnv`（证据账、报告存库、种进知识库）、真的联网；站主答 ASK 卡由这里代答（每题挑「推荐」的，
//! 没有就挑第一个；问用途的写一句）。花钱卡一律放行（这次真跑站主同意了）。数据目录 `PITH_ACCEPT_DIR`（测试目录）。
//!
//! ```bash
//! PITH_LOCAL_MODELS=real PITH_API_KEY_FILE=<名字=密钥 的文件> PITH_ACCEPT_DIR=local/acceptance-2.0.0-16/data \
//! PITH_BOOK_EN=local/wealth-of-nations/en-penguin-skinner.epub PITH_BOOK_ZH=local/wealth-of-nations/zh-yang-jingnian-2011.epub \
//! PITH_SURVEYS=youth_sonnet,youth_japan cargo test -p pith real_survey_acceptance -- --ignored --nocapture
//! ```

use std::sync::atomic::AtomicBool;

use serde_json::Value;

use super::acceptance::{path_of, shelve};
use super::env::{ChatEnv, CrewModels};
use super::{run, store};
use crate::AppState;
use crate::agent::secret::ApiKey;
use crate::gateway::catalog::{self, Pick};
use crate::gateway::http::{Credential, HttpModel};
use crate::gateway::meter::Meter;
use crate::gateway::{Model, SystemBlock};
use crate::harness::ask::{AskCard, Answer, Gate, Picked, Reply};
use crate::harness::tools::{self, Env, Toolbox};
use crate::harness::{self, Ctx, Event, Limits, prompt};
use crate::report;

const BUDGET: f64 = 20.0;

struct Survey {
    name: &'static str,
    /// Picky 用的模型和想多深
    model: &'static str,
    effort: &'static str,
    question: &'static str,
    /// 斜杠命令（第一句用 /research）
    command: Option<&'static str>,
    after: Option<&'static str>,
    /// 勾哪些库（书那一题勾暂存箱，两本书在里面）
    books: bool,
}

const SURVEYS: &[Survey] = &[
    Survey { name: "youth_sonnet", model: "anthropic/claude-sonnet-5-5", effort: "high", question: "这几年青年失业率到底怎么算的", command: Some("/research"), after: None, books: false },
    Survey { name: "youth_japan", model: "anthropic/claude-sonnet-5-5", effort: "high", question: "和日本比呢", command: None, after: Some("youth_sonnet"), books: false },
    Survey { name: "youth_flash", model: "deepseek/deepseek-flash", effort: "max", question: "这几年青年失业率到底怎么算的", command: Some("/research"), after: None, books: false },
    Survey { name: "youth_opus", model: "anthropic/claude-opus-5-5", effort: "high", question: "这几年青年失业率到底怎么算的", command: Some("/research"), after: None, books: false },
    Survey { name: "wealth_sonnet", model: "anthropic/claude-sonnet-5-5", effort: "high", question: "《国富论》英文原著和杨敬年的中译本，在关键段落（分工、看不见的手、生产性劳动）上译得有什么差异？哪些差异会影响理解？", command: Some("/research"), after: None, books: true },
    Survey { name: "wealth_opus", model: "anthropic/claude-opus-5-5", effort: "high", question: "《国富论》英文原著和杨敬年的中译本，在关键段落（分工、看不见的手、生产性劳动）上译得有什么差异？哪些差异会影响理解？", command: Some("/research"), after: None, books: true },
];

/// App 的环境，站主由这里代答
struct Auto<'a> {
    inner: ChatEnv<'a>,
}

fn answer_for(card: &AskCard) -> Answer {
    let items = card
        .questions
        .iter()
        .map(|q| {
            let pick = q.options.iter().find(|o| o.label.contains("推荐")).or(q.options.first()).map(|o| o.label.clone());
            let purpose = q.header.contains('用') || q.question.contains("用来") || q.question.contains("做什么");
            Picked { picked: pick.into_iter().collect(), other: if purpose { "写一篇课程论文的背景部分，要说清口径和数据来源".into() } else { String::new() }, ..Default::default() }
        })
        .collect();
    Answer { items, ..Default::default() }
}

impl Env for Auto<'_> {
    fn library_search(&self, q: &str, limit: usize) -> Result<Vec<tools::LibHit>, String> {
        self.inner.library_search(q, limit)
    }
    fn library_item(&self, id: i64) -> Result<String, String> {
        self.inner.library_item(id)
    }
    fn kb_search(&self, q: &str, limit: usize, vision: bool) -> Result<tools::KbFound, String> {
        self.inner.kb_search(q, limit, vision)
    }
    fn kb_read(&self, req: &tools::KbRead) -> Result<String, String> {
        self.inner.kb_read(req)
    }
    fn kb_chapter(&self, p: i64) -> Result<(String, String), String> {
        self.inner.kb_chapter(p)
    }
    fn web_search(&self, q: &str, limit: usize) -> Result<(String, usize), String> {
        self.inner.web_search(q, limit)
    }
    fn web_fetch(&self, a: &tools::WebAsk) -> Result<tools::WebRead, String> {
        self.inner.web_fetch(a)
    }
    fn web_find(&self, url: &str, q: &str, under: Option<&str>, max: usize) -> Result<(String, String), String> {
        self.inner.web_find(url, q, under, max)
    }
    fn web_find_local(&self, url: &str, q: &str, under: Option<&str>, max: usize) -> Result<(String, String), String> {
        self.inner.web_find_local(url, q, under, max)
    }
    fn web_search_quiet(&self, q: &str, limit: usize) -> Result<(String, usize), String> {
        self.inner.web_search_quiet(q, limit)
    }
    fn engine(&self, name: &str, input: &Value, vision: bool) -> Result<tools::Said, String> {
        self.inner.engine(name, input, vision)
    }
    fn ask(&self, gate: &Gate) -> Reply {
        let a = answer_for(gate.card);
        println!("    ASK：{}", gate.card.questions.iter().zip(&a.items).map(|(q, p)| format!("{} → {}{}", q.header, p.picked.join("、"), if p.other.is_empty() { String::new() } else { format!("（{}）", p.other) })).collect::<Vec<_>>().join("；"));
        Reply::Answered(a)
    }
    fn spend_ok(&self, card: &AskCard) -> bool {
        println!("    花钱卡：{}（放行）", card.questions.first().map(|q| q.question.as_str()).unwrap_or(""));
        true
    }
    fn skill(&self, name: &str) -> Result<String, String> {
        self.inner.skill(name)
    }
    fn crew(&self) -> Option<tools::Crew<'_>> {
        self.inner.crew()
    }
    fn conversation_read(&self, uid: &str) -> Result<(String, String), String> {
        self.inner.conversation_read(uid)
    }
    fn evidence(&self) -> Result<String, String> {
        self.inner.evidence()
    }
    fn report_write(&self, input: &Value, seen: &report::Seen) -> Result<report::Saved, String> {
        self.inner.report_write(input, seen)
    }
    fn report_read(&self, uid: Option<&str>) -> Result<String, String> {
        self.inner.report_read(uid)
    }
    fn report_draft(&self, uid: &str) -> Result<String, String> {
        self.inner.report_draft(uid)
    }
    fn report(&self) -> Option<report::Card> {
        self.inner.report()
    }
    fn trust(&self) -> research_engine::trust::TrustTable {
        self.inner.trust()
    }
    fn saved_calcs(&self) -> report::Calcs {
        self.inner.saved_calcs()
    }
}

fn pick(id: &str, effort: &str) -> Pick {
    catalog::model(id).unwrap_or_else(|| panic!("清单里没有 {id}")).settle(true, Some(effort))
}

fn build(p: Pick, keys: &str) -> Box<dyn Model> {
    let which = crate::gateway::keys::key_of(p.model.provider).expect("这几家都用密钥");
    let key = which.find_in(keys).unwrap_or_else(|| panic!("密钥文件里没有 {} 的", p.model.provider.label()));
    Box::new(HttpModel::new(p.model, Credential::Key(key), None).unwrap())
}

#[allow(clippy::too_many_arguments)]
fn survey(state: &AppState, root: &std::path::Path, keys: &str, inbox: &str, s: &Survey, earlier: Option<String>) -> (String, f64) {
    let key = |k: ApiKey| k.find_in(keys);
    let prices = crate::research::keys::settings(state).prices;
    let main = pick(s.model, s.effort);
    // 站主定的：子代理 Haiku Extra，「审」另一家 Terra
    let haiku = pick("anthropic/claude-haiku-5-5", "xhigh");
    let terra = pick("openai/gpt-6.1-terra", "medium");
    let model = build(main, keys);
    let reader = build(haiku, keys);
    let kbs: Vec<String> = if s.books { vec![inbox.to_string()] } else { Vec::new() };
    let uid = match earlier {
        Some(u) => u,
        None => state.with_db(|c| store::create(c, s.question, "pith", &kbs, None, None, &crate::text::now_iso())).unwrap(),
    };
    let (conv, role) = state
        .with_db(|c| {
            let conv = store::get(c, &uid)?;
            let body = run::you_body_with(c, &state.paths.root, &conv, s.question, "pith", &crate::text::now_iso()[..10], s.command, None, &[])?;
            store::add_message(c, &uid, "you", &body, &crate::text::now_iso())?;
            Ok((store::get(c, &uid)?, store::role_get(c, "pith")?))
        })
        .unwrap();
    let meter = Meter::new(root, BUDGET, prices.clone());
    let cancel = AtomicBool::new(false);
    let provider = main.model.provider;
    let inner = ChatEnv {
        state,
        kbs: conv.kbs.clone(),
        conversation: Some(uid.clone()),
        cancel: &cancel,
        backfill: Box::new(|| {}),
        make_web: Box::new(|| {
            crate::web::kit(&crate::web::Setup { root, real: true, searchers: crate::web::Searchers { chat: Some(provider), own: Some(main), ..Default::default() }, key: &key, vertex: None, budget_usd: BUDGET, prices: prices.clone(), conversation: Some(&uid), seen: state.with_db(|c| crate::web::seen_texts(c, &uid)).unwrap_or_default() })
        }),
        web: std::sync::OnceLock::new(),
        make_engine: Box::new(|| {
            let att = state.paths.clone();
            crate::engines::Caller {
                catalog: crate::engines::catalog(),
                resolve: Box::new(move |id: &str| state.with_db(|c| crate::engines::resolve(c, &att, &crate::engines::Scope::default(), id))),
                mathpix: Box::new(|| None),
                meter: Some(crate::research::meter::Meter::new(root, BUDGET, prices.clone())),
                images: state.paths.chat_images.clone(),
                ledger: crate::engines::ledger_of(root, true),
            }
        }),
        engine: std::sync::OnceLock::new(),
        project: None,
        files: None,
        skills: run::skills_for(&state.paths.root, None),
        gate: None,
        make_guest: None,
        undo: None,
        pen: std::sync::Mutex::new(None),
        title: conv.title.clone(),
        crew: Some(CrewModels { worker: build(haiku, keys), worker_effort: haiku.effort, review: build(terra, keys), review_effort: terra.effort, find: build(haiku, keys), find_effort: haiku.effort }),
        layer: None,
        spawn: None,
        starter: None,
    };
    let env = Auto { inner };
    let sink = |e: Event| match e {
        Event::Step(st) => println!("    {}{} {}", if st.sub.is_some() { "  └ " } else { "" }, st.agent, st.text),
        Event::Plan(p) => println!("    清单：{}", p.iter().map(|i| format!("[{}] {}", i.status, i.content)).collect::<Vec<_>>().join(" · ")),
        _ => {}
    };
    println!("\n== {}（{} {}）：{}", s.name, main.model.label, main.effort.unwrap_or("-"), s.question);
    let started = std::time::Instant::now();
    let mut system = prompt::system(&role);
    if let Some(card) = state.with_db(|c| report::card_of(c, &uid)).unwrap() {
        system.push(SystemBlock { text: prompt::report_note(&card), cache: true });
    }
    let ctx = Ctx { model: model.as_ref(), effort: main.effort, strong: Some((reader.as_ref(), haiku.effort)), meter: &meter, conversation: Some(&uid), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let past = run::history(&conv);
    let o = harness::run(&ctx, &system, &Toolbox::main(), past, "chat");
    let cites = state.with_db(|c| crate::kb::cite::cites(c, &crate::kb::cite::handles(&o.text))).unwrap();
    let body = run::reply_body(&o, main.model.label, None, &cites);
    state.with_db(|c| run::save_reply(c, &uid, "pith", None, &body, &crate::text::now_iso())).unwrap();
    println!("  结束：{:?}{}；{:.0} 秒；${:.4}；子代理 {}", o.ending, o.note.as_ref().map(|n| format!("（{n}）")).unwrap_or_default(), started.elapsed().as_secs_f32(), o.cost_usd, o.subagents);
    println!("  回答：\n{}\n", o.text);
    if let Some(card) = &o.report {
        let md = state.with_db(|c| report::render::view(c, &card.uid, None).map(|v| report::render::markdown(&v))).unwrap();
        let out = root.join("reports").join(format!("{}-v{}.md", s.name, card.version));
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        std::fs::write(&out, md).unwrap();
        println!("  报告：{} 第 {} 版 → {}", card.uid, card.version, out.display());
    } else {
        println!("  这一回没写报告");
    }
    let cost = o.cost_usd;
    let _ = ctx;
    drop(env);
    (uid, cost)
}

#[test]
#[ignore]
fn real_survey_acceptance() {
    let root = path_of("PITH_ACCEPT_DIR");
    std::fs::create_dir_all(&root).unwrap();
    let state = AppState::init(crate::paths::DataPaths::new(root.clone()));
    assert!(state.startup_error().is_none(), "{:?}", state.startup_error());
    let keys = std::fs::read_to_string(path_of("PITH_API_KEY_FILE")).expect("要设 PITH_API_KEY_FILE");
    let inbox = shelve(&state);
    let wanted: Vec<String> = std::env::var("PITH_SURVEYS").unwrap_or_else(|_| "youth_sonnet,youth_japan".into()).split(',').map(|s| s.trim().to_string()).collect();
    let mut done: Vec<(&str, String)> = Vec::new();
    let mut total = 0.0;
    for s in SURVEYS.iter().filter(|s| wanted.iter().any(|w| w == s.name)) {
        let earlier = s.after.and_then(|a| {
            done.iter().find(|(n, _)| *n == a).map(|(_, u)| u.clone()).or_else(|| {
                let q = SURVEYS.iter().find(|x| x.name == a)?.question;
                state.with_db(|c| store::list(c)).ok()?.into_iter().find(|x| x.title == store::title_of(q)).and_then(|x| x.uid)
            })
        });
        let (uid, cost) = survey(&state, &root, &keys, &inbox, s, earlier);
        total += cost;
        done.push((s.name, uid));
    }
    // 库里每份报告的最新一版重新导出一遍（导出的样子改过时，旧的跑过的也照新的看）
    let uids: Vec<String> = state.with_db(|c| c.prepare("SELECT uid FROM reports").and_then(|mut st| st.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()).map_err(|e| e.to_string())).unwrap();
    for u in uids {
        let v = state.with_db(|c| report::render::view(c, &u, None)).unwrap();
        std::fs::write(root.join("reports").join(format!("latest-{u}-v{}.md", v.version)), report::render::markdown(&v)).unwrap();
    }
    state.local.stop_ours_on_exit();
    let ledger = crate::agent::usage::Ledger::new(&root).all().unwrap();
    let all: f64 = ledger.iter().filter(|c| !c.mock).map(|c| c.cost_usd).sum();
    println!("这一次 ${total:.4}；这个目录的账本一共 ${all:.4}");
    for (n, u) in &done {
        println!("对话 {n}：{u}");
    }
}
