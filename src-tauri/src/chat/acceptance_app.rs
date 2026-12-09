//! 2.0.0 第 18 期的真实验收驱动（默认忽略）：经真的 `AppHandle`（Tauri 的模拟运行时，`crate::Rt`）和真的命令函数
//! （`chat_start`、`chat_send`、`chat_answer`、`chat_retry`、`chat_variant`、`chat_compact`、`chat_change_undo`、项目、入库……）
//! 把 App 的对话那条路走一遍：占位、组工具箱和权限、插件开关、压缩、收起旧结果、证据账、ASK 卡停住再接着跑、改库卡、
//! 后台的活做完自己接一回、存回答。站主由这里代答（每张卡打印一行）。
//!
//! 模型走 App 自己的预设和格子：主角色 `PITH_MAIN`（默认「验收 · Sonnet High」），别的格子、别的角色都指「验收 · Haiku Extra」，
//! 只用 Anthropic 一家；跑之前打印每一格落到哪个模型，有一格不是 Anthropic 的直接失败。
//! 不设 `PITH_REAL_MODEL` 时全用模拟模型（`harness::brain`）：不联网、不花钱。
//!
//! ```bash
//! # 模拟模型，全部场景
//! PITH_ACCEPT_DIR=<系统临时目录下新建的>/data cargo test -p pith --lib real_app_acceptance -- --ignored --nocapture
//! # 真跑，一次一个场景（密钥文件只放 anthropic= 一行）
//! PITH_REAL_MODEL=1 PITH_API_KEY_FILE=<KEYS> PITH_ACCEPT_DIR=local/acceptance-2.0.0-18/data PITH_SCENES=intake \
//! PITH_INTAKE_FILES=local/import-1.3.0/资料 cargo test -p pith --lib real_app_acceptance -- --ignored --nocapture
//! ```
//!
//! 其他环境变量：`PITH_ACCEPT_BUDGET`（这个数据目录的月上限，默认 18 美元）、`PITH_TURN_SECS`（一回最多等几秒，
//! 模拟默认 180、真跑默认 2400）。导出的对话在 `<PITH_ACCEPT_DIR 的上一级>/out/<场景>.md`，项目建在 `…/projects/`。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::Value;
use tauri::Manager;

use super::run::Runs;
use super::store;
use super::tasks::Tasks;
use crate::AppState;
use crate::gateway::presets::{self, Preset, Slot};
use crate::gateway::{Part, Provider};
use crate::harness::ask::{Answer, AskCard, Picked};
use crate::harness::perms::Level;

const SCENES: [&str; 14] = ["intake", "tools", "long", "compact", "cite", "background", "library", "complete", "roles", "survey", "code", "work", "research", "takeover"];
const SONNET: &str = "accept-sonnet-high";
const HAIKU: &str = "accept-haiku-xhigh";
/// 收文献、种进去的知识库
const KB_NAME: &str = "验收文献";
/// 这几个工具在 `tools` 场景里不点名：开概念研究是长活、花钱多
const NOT_PROMPTED: [&str; 1] = ["concept_start"];

fn ok<T>(what: &str, r: Result<T, String>) -> T {
    r.unwrap_or_else(|e| panic!("{what}：{e}"))
}

fn path_of(var: &str) -> PathBuf {
    let p = PathBuf::from(std::env::var(var).unwrap_or_else(|_| panic!("要设 {var}")));
    if p.is_absolute() { p } else { Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(p) }
}

/// 数据目录只能在仓库的 `local/` 或系统临时目录下面，不碰站主的几处
fn fenced(root: &Path) -> PathBuf {
    std::fs::create_dir_all(root).unwrap();
    let real = root.canonicalize().unwrap();
    let home = std::env::var("HOME").map(PathBuf::from).unwrap();
    for no in ["Zotero", "Pith", "Pith Dev", "Documents/Studio"] {
        let p = home.join(no);
        let p = p.canonicalize().unwrap_or(p);
        assert!(!real.starts_with(&p), "PITH_ACCEPT_DIR 不能在 {} 里", p.display());
    }
    let local = Path::new(env!("CARGO_MANIFEST_DIR")).join("../local");
    let allowed: Vec<PathBuf> = [local, std::env::temp_dir(), PathBuf::from("/private/tmp"), PathBuf::from("/tmp")].into_iter().filter_map(|p| p.canonicalize().ok()).collect();
    assert!(allowed.iter().any(|a| real.starts_with(a) && real != *a), "PITH_ACCEPT_DIR 要在仓库的 local/ 或系统临时目录下面：{}", real.display());
    real
}

/// ASK 卡怎么代答：每题挑带「推荐」的，没有就第一个；问用途的写一句（照 `acceptance_survey::answer_for`）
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

/// 一张卡按种类代答：花钱的放行；改库的全勾、点「做」；Pith 自己的确认（挂文件夹、出沙箱、撤销）挑第一个「做」的，
/// 删东西的挑「不跑」
fn reply_for(card: &AskCard) -> (Answer, String) {
    let one = |label: &str| Answer { items: vec![Picked { picked: vec![label.to_string()], ..Default::default() }], ..Default::default() };
    match card.kind.as_str() {
        "spend" => (one("允许"), format!("花钱卡「{}」→ 允许", card.questions.first().map(|q| q.question.as_str()).unwrap_or(""))),
        crate::harness::perms::CHANGE => {
            let ids: Vec<String> = card.changes.iter().map(|c| c.id.clone()).collect();
            (Answer { kind: crate::harness::perms::CHANGE.into(), checked: ids.clone(), ..Default::default() }, format!("改库卡「{}」{} 项 → 做（{}）", card.title, ids.len(), card.tool))
        }
        "confirm" => {
            let q = card.questions.first().cloned().unwrap_or_default();
            let wipe = q.header.contains("删除");
            let pick = q.options.iter().find(|o| o.label.starts_with('不') == wipe).or(q.options.first()).map(|o| o.label.clone()).unwrap_or_default();
            (one(&pick), format!("确认卡「{}」{} → {pick}", q.header, q.question.chars().take(60).collect::<String>()))
        }
        _ => {
            let a = answer_for(card);
            let said = card.questions.iter().zip(&a.items).map(|(q, p)| format!("{} → {}{}", q.header, p.picked.join("、"), if p.other.is_empty() { String::new() } else { format!("（{}）", p.other) })).collect::<Vec<_>>().join("；");
            (a, format!("ASK 卡：{said}"))
        }
    }
}

/// 一个场景的小结
#[derive(Default)]
struct Scene {
    name: String,
    convs: Vec<String>,
    cards: Vec<String>,
    notes: Vec<String>,
    started: Option<Instant>,
    ledger_at: usize,
}

struct Driver {
    app: crate::App,
    root: PathBuf,
    base: PathBuf,
    out: PathBuf,
    real: bool,
    main: String,
    timeout: Duration,
    scene: std::cell::RefCell<Scene>,
}

impl Driver {
    fn h(&self) -> crate::AppHandle {
        self.app.handle().clone()
    }

    fn state(&self) -> tauri::State<'_, AppState> {
        self.app.state::<AppState>()
    }

    fn db<T>(&self, what: &str, f: impl FnOnce(&mut rusqlite::Connection) -> Result<T, String>) -> T {
        ok(what, self.state().with_db(f))
    }

    fn note(&self, s: impl Into<String>) {
        let s = s.into();
        println!("    · {s}");
        self.scene.borrow_mut().notes.push(s);
    }

    /// 只在真模型时算失败的（模拟模型走不到的行为）：模拟时只打印
    fn expect(&self, cond: bool, what: &str) {
        if cond {
            return;
        }
        if self.real {
            panic!("没做到：{what}");
        }
        self.note(format!("（模拟模型走不到）{what}"));
    }

    fn ledger_len(&self) -> usize {
        crate::agent::usage::Ledger::new(&self.root).all().map(|v| v.len()).unwrap_or(0)
    }

    // ---------- 设置 ----------

    /// 预设、格子、角色、月上限、项目的默认位置：都经真的命令写进这个数据目录的设置
    fn configure(&self) {
        // Sonnet 不在推荐的清单里：照站主在「模型预设」里手填的那样加上（上限、价照 16 期真跑用的那一份）
        let defs = presets::load(&self.state()).defs;
        if !defs.iter().any(|d| d.id() == "anthropic/claude-sonnet-5-5") {
            use crate::gateway::catalog::{Currency, ModelDef, Thinking};
            let def = ModelDef {
                provider: Provider::Anthropic,
                api_model: "claude-sonnet-5-5".into(),
                label: "Claude Sonnet 5.5".into(),
                context: 1_000_000,
                max_output: 128_000,
                thinking: Thinking::Switch,
                efforts: ["low", "medium", "high", "xhigh", "max"].iter().map(|e| e.to_string()).collect(),
                default_effort: Some("medium".into()),
                vision: true,
                currency: Currency::Usd,
                input: 2.0,
                output: 10.0,
                cache_read: 0.10,
                above: None,
                off: Some("between_tools".into()),
            };
            ok("加模型", crate::gateway::commands::model_def_save(self.h(), self.state(), def, None));
        }
        let save = |id: &str, name: &str, model: &str, effort: &str| {
            let p = Preset { id: id.into(), name: name.into(), model: model.into(), think: true, effort: Some(effort.into()), note: "真实验收".into() };
            ok("存预设", crate::gateway::commands::model_preset_save(self.h(), self.state(), p));
        };
        save(SONNET, "验收 · Sonnet High", "anthropic/claude-sonnet-5-5", "high");
        save(HAIKU, "验收 · Haiku Extra", "anthropic/claude-haiku-5-5", "xhigh");
        for s in Slot::ALL {
            ok("换格子", crate::gateway::commands::model_slot_set(self.h(), self.state(), s, HAIKU.into()));
        }
        for mut r in ok("角色", super::commands::role_list(self.state())) {
            r.model = if r.uid == "pith" { self.main.clone() } else { HAIKU.into() };
            ok("存角色", super::commands::role_save(self.state(), r));
        }
        let budget: f64 = std::env::var("PITH_ACCEPT_BUDGET").ok().and_then(|v| v.parse().ok()).unwrap_or(18.0);
        ok("月上限", crate::agent::agent_budget_set(self.state(), self.app.state(), budget));
        let projects = self.base.join("projects");
        std::fs::create_dir_all(&projects).unwrap();
        ok("项目的默认位置", crate::project::commands::project_home_set(self.state(), Some(projects.display().to_string())));
        self.check_models(budget);
    }

    /// 每一格、每个角色、联网搜索实际落到哪个模型；有一处不是 Anthropic 的就失败
    fn check_models(&self, budget: f64) {
        let s = presets::load(&self.state());
        let mut bad = Vec::new();
        let mut line = |what: String, p: crate::gateway::catalog::Pick| {
            println!("  {what:<12} → {} {}", p.model.label, p.effort.unwrap_or("-"));
            if p.model.provider != Provider::Anthropic {
                bad.push(what);
            }
        };
        for slot in Slot::ALL {
            line(format!("格子「{}」", slot.label()), s.pick(slot));
        }
        for r in ok("角色", super::commands::role_list(self.state())) {
            line(format!("角色「{}」", r.name), s.pick_of(&r.model));
        }
        let w = crate::gateway::commands::searchers(&self.h(), &self.state(), Provider::Anthropic);
        if let Some(p) = w.own {
            line("联网搜索".into(), p);
        }
        // 密钥文件里有别家的：借别家的搜索、退回别家的格子都有可能（只看载不载得到，不打印）
        if self.real {
            use crate::agent::secret::ApiKey;
            assert!(crate::gateway::keys::load(&self.h(), ApiKey::Anthropic).is_ok(), "PITH_API_KEY_FILE 里没有 Anthropic 的密钥");
            for k in [ApiKey::Openai, ApiKey::Deepseek, ApiKey::Google, ApiKey::Meta, ApiKey::Aliyun, ApiKey::Stepfun, ApiKey::Kimi, ApiKey::Openrouter, ApiKey::Tavily, ApiKey::Mathpix] {
                if crate::gateway::keys::load(&self.h(), k).is_ok() {
                    bad.push(format!("密钥文件里有 {} 的", k.label()));
                }
            }
        }
        println!("  月上限 ${budget}；{}", if self.real { "真模型" } else { "模拟模型（不联网、不花钱）" });
        assert!(bad.is_empty(), "这次只用 Anthropic：{} 不是", bad.join("、"));
    }

    // ---------- 对话 ----------

    fn start(&self, text: &str, kbs: &[String], project: Option<&str>, command: Option<&str>) -> String {
        println!("\n  > {}{text}", command.map(|c| format!("/{c} ")).unwrap_or_default());
        let conv = ok("开对话", super::commands::chat_start(self.h(), self.state(), self.app.state(), text.into(), "pith".into(), kbs.to_vec(), None, project.map(str::to_string), command.map(str::to_string), None, None));
        self.scene.borrow_mut().convs.push(conv.uid.clone());
        self.settle(&conv.uid, false);
        conv.uid
    }

    fn say(&self, conv: &str, text: &str, command: Option<&str>) {
        self.say_with(conv, text, command, false);
    }

    /// 发一句、等这一回结束（`tasks`：连后台的活和主角色自己接的那一回一起等）
    fn say_with(&self, conv: &str, text: &str, command: Option<&str>, tasks: bool) {
        self.settle(conv, false);
        println!("\n  > {}{text}", command.map(|c| format!("/{c} ")).unwrap_or_default());
        // 后台的活刚做完、主角色自己接的那一回可能正好占了位置：等它答完再发
        let mut tries = 0;
        loop {
            match super::commands::chat_send(self.h(), self.state(), self.app.state(), conv.into(), text.into(), None, None, command.map(str::to_string), None) {
                Ok(_) => break,
                Err(e) if e == super::run::BUSY && tries < 20 => {
                    tries += 1;
                    self.settle(conv, false);
                }
                Err(e) => panic!("发一句：{e}"),
            }
        }
        self.settle(conv, tasks);
    }

    fn running_tasks(&self, conv: &str) -> usize {
        self.db("任务表", |c| Ok(super::tasks::list(c, conv)?.iter().filter(|r| r.status == "running").count() + super::tasks::unposted(c, conv)?.len()))
    }

    fn answer(&self, conv: &str, card: &AskCard) {
        let (a, said) = reply_for(card);
        println!("    {said}");
        self.scene.borrow_mut().cards.push(said);
        let r = super::commands::chat_answer(self.h(), self.state(), self.app.state(), conv.into(), a, Some(card.id.clone()).filter(|i| !i.is_empty()));
        if let Err(e) = r {
            // 卡刚收起（同一张卡答了两次）：不算错，接着等
            assert_eq!(e, super::run::CARD_GONE, "答卡：{e}");
        }
    }

    /// 等到这一回真的结束：停在卡上的照种类代答；超时打印现场后失败
    fn settle(&self, conv: &str, tasks: bool) {
        let runs = self.app.state::<Runs>();
        let start = Instant::now();
        let mut quiet = 0;
        loop {
            if let Some(card) = runs.view(conv).and_then(|v| v.ask) {
                self.answer(conv, &card);
                quiet = 0;
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            let busy = runs.running(conv) || (tasks && self.running_tasks(conv) > 0);
            if !busy {
                // 停在存着的卡上（这一回已经停了）：答了接着开一回
                let pending = self.db("对话", |c| store::get(c, conv)).pending;
                if let Some(p) = pending {
                    let card: AskCard = serde_json::from_value(p).unwrap_or_default();
                    self.answer(conv, &card);
                    quiet = 0;
                    continue;
                }
                quiet += 1;
                // 后台的活落库到占位之间有一点空档：连着几次都不忙才算完
                if quiet >= if tasks { 10 } else { 2 } {
                    return;
                }
            } else {
                quiet = 0;
            }
            if start.elapsed() > self.timeout {
                let v = runs.view(conv);
                println!("  超时：在回答 {}；后台的活 {}；状态行：", runs.running(conv), self.running_tasks(conv));
                for s in v.map(|v| v.steps).unwrap_or_default() {
                    println!("    {} {}", s.agent, s.text);
                }
                panic!("这一回 {} 秒没结束", self.timeout.as_secs());
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    fn conv(&self, uid: &str) -> store::Conversation {
        self.db("读对话", |c| store::get(c, uid))
    }

    /// 最后一条回答（不是站主、不是任务卡的）
    fn last_reply(&self, uid: &str) -> Value {
        self.conv(uid).messages.iter().rev().find(|m| m.author != "you" && m.author != super::tasks::AUTHOR).map(|m| m.body.clone()).unwrap_or(Value::Null)
    }

    /// 硬事：最后一回没以出错结束
    fn not_error(&self, uid: &str) {
        let b = self.last_reply(uid);
        let ending = b["ending"].as_str().unwrap_or("");
        assert_ne!(ending, "error", "这一回出错了：{}", b["note"]);
        println!("    结束：{ending}{}", b["note"].as_str().map(|n| format!("（{n}）")).unwrap_or_default());
    }

    // ---------- 场景的开头、结尾 ----------

    fn begin(&self, name: &str) {
        println!("\n==== {name}");
        *self.scene.borrow_mut() = Scene { name: name.into(), started: Some(Instant::now()), ledger_at: self.ledger_len(), ..Default::default() };
    }

    /// 导出这一场的对话、打印一行小结
    fn end(&self) {
        let sc = std::mem::take(&mut *self.scene.borrow_mut());
        let calls = crate::agent::usage::Ledger::new(&self.root).all().unwrap_or_default();
        let spent: f64 = calls.iter().skip(sc.ledger_at).filter(|c| !c.mock).map(|c| c.cost_usd).sum::<f64>().max(0.0);
        let mut md = format!("# {}\n\n", sc.name);
        let mut tools = BTreeSet::new();
        let mut endings = Vec::new();
        for uid in &sc.convs {
            let conv = self.conv(uid);
            md.push_str(&export(&conv, &mut tools));
            if let Some(e) = conv.messages.iter().rev().find(|m| m.author != "you" && m.author != super::tasks::AUTHOR).and_then(|m| m.body["ending"].as_str()) {
                endings.push(e.to_string());
            }
        }
        if !sc.cards.is_empty() {
            md.push_str(&format!("\n## 代答的卡\n\n{}\n", sc.cards.iter().map(|c| format!("- {c}")).collect::<Vec<_>>().join("\n")));
        }
        if !sc.notes.is_empty() {
            md.push_str(&format!("\n## 驱动记下的\n\n{}\n", sc.notes.iter().map(|c| format!("- {c}")).collect::<Vec<_>>().join("\n")));
        }
        std::fs::create_dir_all(&self.out).unwrap();
        let file = self.out.join(format!("{}.md", sc.name));
        std::fs::write(&file, md).unwrap();
        let secs = sc.started.map(|s| s.elapsed().as_secs()).unwrap_or(0);
        println!(
            "  小结 {}：结束 {}；{secs} 秒；${spent:.4}；工具 {}；→ {}",
            sc.name,
            if endings.is_empty() { "-".into() } else { endings.join("、") },
            if tools.is_empty() { "-".into() } else { tools.iter().cloned().collect::<Vec<_>>().join(" ") },
            file.display()
        );
    }

    // ---------- 库 ----------

    fn kb_uid(&self) -> Option<String> {
        self.db("知识库", |c| crate::kb::store::kbs_list(c)).into_iter().find(|k| k.name == KB_NAME).map(|k| k.uid)
    }

    fn items(&self) -> Vec<i64> {
        self.db("文献库", |c| {
            let mut st = c.prepare("SELECT id FROM items WHERE deleted_at IS NULL ORDER BY id").map_err(crate::common::err)?;
            st.query_map([], |r| r.get(0)).map_err(crate::common::err)?.collect::<Result<Vec<i64>, _>>().map_err(crate::common::err)
        })
    }

    fn count(&self, sql: &str) -> i64 {
        self.db("数行", |c| c.query_row(sql, [], |r| r.get(0)).map_err(crate::common::err))
    }

    fn project(&self, kind: &str, name: &str) -> crate::project::store::Project {
        let stamp = crate::text::now_iso().replace([':', '-', 'T'], "");
        let dir = self.base.join("projects").join(format!("{kind}-{}", &stamp[..stamp.len().min(14)]));
        let made = ok("建项目", crate::project::commands::project_create(self.state(), Some(dir.display().to_string()), format!("{name} {}", &stamp[..stamp.len().min(14)]), None, Some(kind.into())));
        println!("  项目 {}：{}（{}）", made.project.name, made.project.root, made.describe());
        made.project
    }
}

/// 一段对话导成 Markdown：每条消息谁、模型、怎么结束、状态、调了哪些工具、花了多少、正文；卡片和报告也列出来
fn export(conv: &store::Conversation, tools: &mut BTreeSet<String>) -> String {
    let mut md = format!("## {}（{}）\n\n", conv.title, conv.uid);
    for m in &conv.messages {
        let b = &m.body;
        if m.author == "you" {
            let cmd = b["command"].as_str().map(|c| format!("/{c} ")).unwrap_or_default();
            md.push_str(&format!("### {} · 站主\n\n{cmd}{}\n\n", m.position, b["text"].as_str().unwrap_or("")));
            continue;
        }
        let called: Vec<String> = serde_json::from_value::<Vec<crate::gateway::Message>>(b["transcript"].clone())
            .unwrap_or_default()
            .iter()
            .flat_map(|x| x.parts.iter().filter_map(|p| if let Part::ToolCall { name, .. } = p { Some(name.clone()) } else { None }))
            .collect();
        tools.extend(called.iter().cloned());
        md.push_str(&format!(
            "### {} · {} · {} · {}{} · ${:.4}\n\n",
            m.position,
            m.author,
            b["model"].as_str().unwrap_or("-"),
            b["ending"].as_str().unwrap_or("-"),
            b["note"].as_str().map(|n| format!("（{n}）")).unwrap_or_default(),
            b["costUsd"].as_f64().unwrap_or(0.0)
        ));
        if !called.is_empty() {
            md.push_str(&format!("- 工具：{}\n", called.join("、")));
        }
        let steps: Vec<String> = b["steps"].as_array().into_iter().flatten().filter_map(|s| s["text"].as_str()).map(str::to_string).collect();
        if !steps.is_empty() {
            md.push_str(&format!("- 状态行：{}\n", steps.join(" · ")));
        }
        for a in b["asks"].as_array().into_iter().flatten() {
            let qs: Vec<String> = a["card"]["questions"].as_array().into_iter().flatten().filter_map(|q| q["question"].as_str()).map(str::to_string).collect();
            md.push_str(&format!("- 卡：{} → {}\n", qs.join("；"), a["answer"]));
        }
        for c in b["changes"].as_array().into_iter().flatten() {
            md.push_str(&format!("- 改库：{}{}\n", c["summary"].as_str().unwrap_or(""), if c["undone"].as_bool() == Some(true) { "（撤了）" } else { "" }));
        }
        for k in ["delivery", "report", "task", "skill"] {
            if !b[k].is_null() {
                md.push_str(&format!("- {k}：{}\n", b[k]["title"].as_str().unwrap_or(&b[k].to_string().chars().take(200).collect::<String>())));
            }
        }
        if let Some(plan) = b["plan"].as_array().filter(|p| !p.is_empty()) {
            md.push_str(&format!("- 清单：{}\n", plan.iter().map(|i| format!("[{}] {}", i["status"].as_str().unwrap_or(""), i["content"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(" · ")));
        }
        let text: Vec<String> = b["paragraphs"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(str::to_string).collect();
        md.push_str(&format!("\n{}\n\n", text.join("\n\n")));
    }
    for s in &conv.summaries {
        md.push_str(&format!("> 压缩：盖到第 {} 条\n>\n> {}\n\n", s.upto, s.text.replace('\n', "\n> ")));
    }
    md
}

/// 最小的 .docx（`word_*` 引擎读的样本）
fn tiny_docx(path: &Path, paragraphs: &[&str]) {
    use std::io::Write;
    let f = std::fs::File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let o = zip::write::SimpleFileOptions::default();
    let body: String = paragraphs.iter().map(|p| format!("<w:p><w:r><w:t>{p}</w:t></w:r></w:p>")).collect();
    for (name, text) in [
        ("[Content_Types].xml", r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_string()),
        ("_rels/.rels", r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_string()),
        ("word/document.xml", format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#)),
    ] {
        z.start_file(name, o).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap();
}

const CSV: &str = "year,country,youth_unemployment_pct,adult_unemployment_pct\n2019,A,12.1,4.2\n2020,A,15.8,5.6\n2021,A,14.3,5.1\n2022,A,13.0,4.6\n2019,B,8.4,3.1\n2020,B,10.2,3.9\n2021,B,9.6,3.5\n2022,B,8.9,3.2\n";

// ---------- 场景 ----------

impl Driver {
    /// 十篇 PDF 进文献库（App 的入库后台线程，`intake_add`），再种进「验收文献」知识库
    fn intake(&self) {
        let have = self.items().len();
        if have > 0 && self.kb_uid().is_some() {
            self.note(format!("文献库里已经有 {have} 条、知识库在：不再收（要重收换一个数据目录）"));
            return;
        }
        let files: Vec<PathBuf> = if self.real {
            let mut v = Vec::new();
            fn walk(d: &Path, out: &mut Vec<PathBuf>) {
                let mut es: Vec<PathBuf> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()).collect();
                es.sort();
                for p in es {
                    if p.is_dir() {
                        walk(&p, out);
                    } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
                        out.push(p);
                    }
                }
            }
            walk(&path_of("PITH_INTAKE_FILES"), &mut v);
            v
        } else {
            // 模拟：代码生成的 PDF，不联网补全
            let dir = self.base.join("samples");
            std::fs::create_dir_all(&dir).unwrap();
            ["青年失业率的口径", "日本的青年就业", "劳动力调查的抽样"]
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let p = dir.join(format!("paper-{i}.pdf"));
                    let body = format!("{t}：这一篇讨论 16 到 24 岁人口的失业率怎么算，分母是劳动力而不是全部人口。");
                    std::fs::write(&p, crate::fixtures::text_pdf(&[t, &body, "第二节 数据来源与抽样", "调查每月一次，样本约四万户。"])).unwrap();
                    p
                })
                .collect()
        };
        self.db("补全开关", |c| crate::metadata::put_setting(c, "metadata.enabled", Some(if self.real { "1" } else { "0" })));
        if !self.real {
            *self.state().intake.net.lock().unwrap() = Some(Arc::new(Offline));
        }
        let paths: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
        let rows = ok("入库", crate::import::commands::intake_add(self.h(), self.state(), Some(paths), None));
        println!("  进队列 {} 行（PDF {} 份）", rows.len(), files.len());
        let start = Instant::now();
        loop {
            let left = self.db("队列", |c| {
                let mut st = c.prepare("SELECT uid, status FROM import_queue").map_err(crate::common::err)?;
                st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(crate::common::err)?.collect::<Result<Vec<_>, _>>().map_err(crate::common::err)
            });
            let mut busy = 0;
            for (uid, status) in &left {
                match status.as_str() {
                    crate::import::intake::NEEDS_YOU => {
                        let card = ok("入库的卡", crate::import::commands::intake_card(self.state(), uid.clone()));
                        let (a, said) = reply_for(&card);
                        println!("    入库 {said}");
                        self.scene.borrow_mut().cards.push(format!("入库 {said}"));
                        ok("答入库的卡", crate::import::commands::intake_answer(self.h(), self.state(), uid.clone(), a));
                        busy += 1;
                    }
                    crate::import::intake::DONE | crate::import::intake::FAILED | crate::import::intake::SKIPPED => {}
                    _ => busy += 1,
                }
            }
            if busy == 0 {
                break;
            }
            assert!(start.elapsed() < self.timeout, "入库 {} 秒没做完", self.timeout.as_secs());
            std::thread::sleep(Duration::from_millis(300));
        }
        for uid in self.db("队列", |c| {
            let mut st = c.prepare("SELECT uid FROM import_queue ORDER BY id").map_err(crate::common::err)?;
            st.query_map([], |r| r.get::<_, String>(0)).map_err(crate::common::err)?.collect::<Result<Vec<_>, _>>().map_err(crate::common::err)
        }) {
            let r = self.db("一行", |c| crate::import::intake::row(c, &uid));
            self.note(format!("{}：{} {}{}", r.label, r.status, r.title.unwrap_or_default(), r.error.map(|e| format!("（{e}）")).unwrap_or_default()));
        }
        assert!(self.items().len() >= files.len().min(1), "一条都没进文献库");
        // 种进知识库（文献库里全部的 PDF）
        let kb = match self.kb_uid() {
            Some(k) => k,
            None => ok("建知识库", super::super::kb::commands::kb_create(self.state(), KB_NAME.into(), "真实验收".into())),
        };
        let pdfs: Vec<i64> = self.db("PDF", |c| {
            let mut st = c.prepare(&format!("SELECT attachment_id FROM ({})", crate::pdf::store::LIBRARY_PDFS)).map_err(crate::common::err)?;
            st.query_map([], |r| r.get(0)).map_err(crate::common::err)?.collect::<Result<Vec<i64>, _>>().map_err(crate::common::err)
        });
        let planted = ok("种进知识库", crate::kb::commands::kb_plant_pdfs(self.h(), self.state(), self.app.state(), Some(kb.clone()), Some(pdfs.clone()), None, None, None));
        self.note(format!("种进「{KB_NAME}」：PDF {} 份（{planted:?}）", pdfs.len()).chars().take(300).collect::<String>());
        // 等后台把 PDF 的字读完（文献库工具、引擎工具要用）
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(if self.real { 600 } else { 60 }) {
            let st = ok("PDF 读到哪", crate::pdf::pdf_index_status(self.state(), self.app.state()));
            let s = serde_json::to_value(&st).unwrap_or_default();
            if s["pending"].as_i64().unwrap_or(0) == 0 && s["reading"].is_null() {
                self.note(format!("PDF 的字：{s}"));
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// 单独跑要用文献库的场景：库是空的先收一遍
    fn need_library(&self) {
        if self.items().is_empty() || self.kb_uid().is_none() {
            self.note("文献库或「验收文献」是空的：先收一遍（intake）");
            self.intake();
        }
    }

    /// 每段对话点名让模型把一组工具各用一次；最后列出工具箱里没调到的
    fn tools(&self) {
        self.need_library();
        let kb = self.kb_uid();
        let kbs: Vec<String> = kb.iter().cloned().collect();
        // 文字文件、Word、表格的样本种进知识库，引擎工具用 FILE-n 读
        let dir = self.base.join("samples");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("口径说明.md"), "# 青年失业率的口径\n\n## 分母\n\n青年失业率 = 16–24 岁失业人数 ÷ 16–24 岁劳动力。\n\n## 在校生\n\n在校生不算劳动力，除非在找工作。\n").unwrap();
        std::fs::write(dir.join("数据.csv"), CSV).unwrap();
        tiny_docx(&dir.join("访谈记录.docx"), &["访谈一：毕业半年还在找工作。", "访谈二：读研是为了推迟就业。"]);
        let files: Vec<String> = ["口径说明.md", "数据.csv", "访谈记录.docx"].iter().map(|f| dir.join(f).display().to_string()).collect();
        if let Some(k) = &kb {
            let planted = ok("种文件", crate::kb::commands::kb_plant_files(self.h(), self.state(), self.app.state(), Some(k.clone()), files));
            self.note(format!("种了 {} 份文件进知识库", planted.len()));
        }
        let off = crate::plugins::off(&self.state());
        let toolbox = crate::harness::tools::Toolbox::for_chat(false).with_perms(&super::perms::load(&self.state())).without_plugins(&off);
        let listed = toolbox.tools();
        println!("  工具箱（不在项目里）一共 {} 个", listed.len());
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for t in &listed {
            if NOT_PROMPTED.contains(&t.name.as_str()) {
                continue;
            }
            match groups.iter_mut().find(|(p, _)| *p == t.plugin) {
                Some((_, v)) => v.push(t.name.clone()),
                None => groups.push((t.plugin.clone(), vec![t.name.clone()])),
            }
        }
        // 太大的组拆开：一段对话点名最多 8 个
        let mut asks: Vec<(String, Vec<String>)> = Vec::new();
        for (p, names) in groups {
            for (i, chunk) in names.chunks(8).enumerate() {
                asks.push((if i == 0 { p.clone() } else { format!("{p}-{}", i + 1) }, chunk.to_vec()));
            }
        }
        for (plugin, names) in &asks {
            println!("\n  -- {plugin}：{}", names.join(" "));
            let text = format!(
                "这是一次功能验收。请把下面这些工具每个都真的调用一次（各挑一个合理的小用法，围绕「青年失业率怎么算」；要文件的用文献库里的 PDF-n 或知识库里的 FILE-n；要改库的就改一处、事后能撤的那种），每调一个用一句话说结果，最后列出哪个没调成、为什么：{}",
                names.join("、")
            );
            let uid = self.start(&text, &kbs, None, None);
            // 主角色这一次换成 Haiku Extra（输入框下面换预设）
            if self.main != HAIKU {
                ok("换预设", super::commands::chat_set_preset(self.state(), self.app.state(), uid.clone(), Some(HAIKU.into())));
                self.say(&uid, "接着把上面没调成的再试一次；都调过了就说一句「都调过了」。", None);
            }
            self.not_error(&uid);
        }
        let mut called = BTreeSet::new();
        for uid in self.scene.borrow().convs.clone() {
            export(&self.conv(&uid), &mut called);
        }
        let missing: Vec<&str> = listed.iter().map(|t| t.name.as_str()).filter(|n| !called.contains(*n) && !NOT_PROMPTED.contains(n)).collect();
        self.note(format!(
            "工具箱一共 {} 个，调过 {} 个；没点名的：{}；没调到的：{}",
            listed.len(),
            listed.iter().filter(|t| called.contains(&t.name)).count(),
            NOT_PROMPTED.join("、"),
            if missing.is_empty() { "无".into() } else { missing.join("、") }
        ));
    }

    /// 长对话：收起旧结果（一回之内）、跨回压缩（手动一次、自动一次）、压完再问、重答一句
    fn long(&self) {
        self.need_library();
        let kbs: Vec<String> = self.kb_uid().into_iter().collect();
        // 门槛压低（只在测试里能设）：真模型 6 万 token 收起、12 万窗口自动压；模拟的对话短，压得更低
        let (step, window) = if self.real { (60_000, 120_000) } else { (1_500, 6_000) };
        crate::harness::clear::TEST_STEP.store(step, Ordering::SeqCst);
        crate::harness::clear::TEST_WINDOW.store(window, Ordering::SeqCst);
        self.note(format!("门槛：一回之内过 {step} token 收起旧结果；跨回按 {window} token 的窗口算自动压"));
        // `PITH_LONG_RESUME=<对话 uid>`：前两句已经真跑过的那段接着跑（省掉重读一遍的钱）
        let uid = match std::env::var("PITH_LONG_RESUME").ok().filter(|v| !v.is_empty()) {
            Some(u) => {
                self.note(format!("接着跑 {u}"));
                self.scene.borrow_mut().convs.push(u.clone());
                u
            }
            None => {
                let uid = self.start("把文献库里每一篇 PDF 都用 pdf_read 读开头三页、kb_read 读知识库里相关的整节，再联网读两页统计局讲青年失业率口径的网页；读完列一张表：每篇的口径、分母、数据来源，每格带引用编号。", &kbs, None, None);
                self.cleared(&uid);
                self.say(&uid, "再把每一篇的方法部分读全（pdf_read 读到方法那一节为止），补进上一张表，标出哪几篇的分母不一样。", None);
                self.cleared(&uid);
                uid
            }
        };
        let auto = self.conv(&uid).summaries.len();
        self.note(format!("到这里自动压过 {auto} 次"));
        self.say(&uid, "日本的青年失业率口径和这几篇有什么不同？联网查一下日本总务省的说明，读原文。", None);
        // 手动压一次：留着的最近几回之前没有新的可压（自动的刚压过）时照实记，不算失败
        match super::commands::chat_compact(self.h(), uid.clone()) {
            Ok(c) => self.note(format!("手动压缩：摘要 {} 份", c.summaries.len())),
            Err(e) if e.contains("没有可以压的回合") => self.note(format!("手动压缩：{e}（自动的已经压到最近几回之前）")),
            Err(e) => self.expect(false, &format!("手动压缩没成：{e}")),
        }
        self.say(&uid, "把前面每一篇的分母原话再引一遍（带编号），和日本的放在一起比。", None);
        let conv = self.conv(&uid);
        self.note(format!("压缩摘要 {} 份", conv.summaries.len()));
        self.expect(!conv.summaries.is_empty(), "压缩真的发生过（chat_summaries 至少一份）");
        let reply = self.last_reply(&uid);
        let cites = reply["cites"].as_array().map(|a| a.len()).unwrap_or(0);
        let paragraphs = reply["paragraphs"].to_string();
        // 整段对话连着编（2.0.3）：页边注上的号都在正文里
        let numbered = reply["cites"].as_array().is_some_and(|a| a.iter().all(|x| paragraphs.contains(&format!("[{}]", x["n"]))));
        self.note(format!("压完再问：引用 {cites} 处，编号{}对得上", if numbered { "" } else { "不全" }));
        self.expect(cites > 0 && numbered, "压完以后回答的引用编号还对得上");
        if let Some(ctx) = ok("小环", super::commands::chat_context(self.h(), self.state(), Some(uid.clone()), None, None)) {
            self.note(format!("小环：用了 {} / {}，摘要 {}，对话 {}", ctx.used, ctx.window, ctx.summary, ctx.chat));
        }
        // 重答第二句，再换回第一版：两版都在
        let pos = conv.messages.iter().filter(|m| m.author == "you").nth(1).map(|m| m.position).unwrap_or(1);
        let before = self.db("证据账", |c| super::evidence::sources(c, &uid)).len();
        ok("重答", super::commands::chat_retry(self.h(), self.state(), self.app.state(), uid.clone(), pos, None));
        self.settle(&uid, false);
        let after = self.db("证据账", |c| super::evidence::sources(c, &uid)).len();
        let conv = ok("换版", super::commands::chat_variant(self.h(), self.state(), self.app.state(), uid.clone(), pos));
        let versions = conv.messages.iter().find(|m| m.position == pos).and_then(|m| m.variants.as_ref()).map(|v| serde_json::to_value(v).unwrap_or_default());
        self.note(format!("重答第 {pos} 句：两版 {versions:?}；证据账的资料（看着的那一支）重答前 {before}、重答后 {after}"));
        assert!(versions.is_some(), "重答以后这一句没有两版");
        crate::harness::clear::TEST_STEP.store(0, Ordering::SeqCst);
        crate::harness::clear::TEST_WINDOW.store(0, Ordering::SeqCst);
    }

    /// 手动压缩（长对话那个场景里总被自动的抢先）：几句短的，`chat_compact`，压完再问第一句里说过的
    fn compact(&self) {
        let uid = self.start("记住三件事：我的课程论文题目是「青年失业率的口径」，交稿是 12 月 20 日，导师姓周。回一句「记下了」。", &[], None, None);
        if self.main != HAIKU {
            ok("换预设", super::commands::chat_set_preset(self.state(), self.app.state(), uid.clone(), Some(HAIKU.into())));
        }
        for q in ["用两句话说说失业率的分母是什么。", "再用两句话说说劳动参与率。", "这两个指标一起看有什么好处？两句话。", "列三个容易混的近义指标，各一句。"] {
            self.say(&uid, q, None);
        }
        match super::commands::chat_compact(self.h(), uid.clone()) {
            Ok(c) => {
                self.note(format!("手动压缩：摘要 {} 份", c.summaries.len()));
                self.expect(!c.summaries.is_empty(), "手动压缩存下了摘要");
            }
            Err(e) => self.expect(false, &format!("手动压缩没成：{e}")),
        }
        self.say(&uid, "我的论文题目、交稿日和导师各是什么？", None);
        let text = self.last_reply(&uid)["paragraphs"].to_string();
        self.note(format!("压完再问：{}", text.chars().take(160).collect::<String>()));
        self.expect(text.contains("12") && text.contains('周'), "压完以后还记得第一句里说的");
        self.not_error(&uid);
    }

    /// 整段对话连着编（2.0.3）：三句都引知识库，同一段原文同一个号、新的接着编；站主写 [1] 追问
    fn cite(&self) {
        self.need_library();
        let kbs: Vec<String> = self.kb_uid().into_iter().collect();
        let uid = self.start("用知识库里的原文回答：这几篇里青年失业率的分母是怎么定的？三四句，每句带引用编号。", &kbs, None, None);
        self.say(&uid, "再说一遍分母：上一回引过的原文再引一次，另外补两处没引过的原文讲数据来源。每句带引用编号。", None);
        self.say(&uid, "[1] 那一段的原话是什么？照抄里面最要紧的一句。", None);
        let conv = self.conv(&uid);
        // 每条回答的页边注：原文编号 → 号，整段对话里一对一
        let mut by_handle: std::collections::BTreeMap<String, i64> = Default::default();
        let mut by_n: std::collections::BTreeMap<i64, String> = Default::default();
        let (mut clash, mut reused, mut per_reply) = (Vec::new(), 0, Vec::new());
        for m in conv.messages.iter().filter(|m| m.author != "you" && m.author != super::tasks::AUTHOR) {
            let cites = m.body["cites"].as_array().cloned().unwrap_or_default();
            let mut seen = Vec::new();
            for c in &cites {
                let (Some(h), Some(n)) = (c["handle"].as_str(), c["n"].as_i64()) else { continue };
                seen.push(format!("[{n}]={h}"));
                match by_handle.get(h) {
                    Some(old) if *old != n => clash.push(format!("{h} 先是 [{old}] 后是 [{n}]")),
                    Some(_) => reused += 1,
                    None => {
                        by_handle.insert(h.to_string(), n);
                    }
                }
                match by_n.get(&n) {
                    Some(old) if old != h => clash.push(format!("[{n}] 先是 {old} 后是 {h}")),
                    _ => {
                        by_n.insert(n, h.to_string());
                    }
                }
            }
            per_reply.push(seen.join(" "));
        }
        for (i, r) in per_reply.iter().enumerate() {
            self.note(format!("第 {} 回的页边注：{}", i + 1, if r.is_empty() { "（没有）" } else { r }));
        }
        self.note(format!("一共 {} 段原文、{} 个号；同一段再引 {reused} 次", by_handle.len(), by_n.len()));
        self.expect(clash.is_empty(), &format!("同一段原文同一个号、一个号只指一段（撞了的：{}）", clash.join("；")));
        self.expect(reused > 0, "第二回把第一回引过的原文再引了一次，号没变");
        let last = self.last_reply(&uid);
        let first = by_n.get(&1).cloned().unwrap_or_default();
        let back = last["cites"].as_array().is_some_and(|a| a.iter().any(|c| c["n"].as_i64() == Some(1) && c["handle"].as_str() == Some(first.as_str())));
        self.note(format!("追问 [1]（{first}）：{}", last["paragraphs"].to_string().chars().take(200).collect::<String>()));
        self.expect(back, "站主写 [1] 追问，回答引的还是那一段、还是 [1]");
        self.not_error(&uid);
    }

    /// 补全真的补上：一条只有 DOI 的条目（库里没有的一篇），让模型补全，看题名、作者、年份填上了没有
    fn complete(&self) {
        const DOI: &str = "10.1038/nature14539";
        let id = ok("新建条目", crate::edit::commands::items_create(self.state(), "journalArticle".into(), None));
        ok("填 DOI", crate::edit::commands::items_set_field(self.state(), vec![id], "DOI".into(), DOI.into()));
        self.note(format!("造了一条只有 DOI 的 [{id}]：{DOI}"));
        let uid = self.start(&format!("文献库里条目 {id} 只有一个 DOI，把它缺的字段补全（library_complete），补完说补了哪几项。"), &[], None, None);
        let item = self.db("条目", |c| crate::library::item_get(c, id));
        let title = item.title.clone().unwrap_or_default();
        let rows: Vec<Value> = self.conv(&uid).messages.iter().flat_map(|m| m.body["changes"].as_array().cloned().unwrap_or_default()).collect();
        self.note(format!("补完：题名「{title}」；改库的行 {}：{}", rows.len(), rows.iter().filter_map(|r| r["summary"].as_str()).collect::<Vec<_>>().join(" | ")));
        self.expect(title.to_lowercase().contains("deep learning"), "补全把题名填上了（联网查 DOI）");
        self.not_error(&uid);
    }

    /// 这一回收起过旧结果没有、收起以后的那一次请求成没成（开着思考的 Claude 5 系可能回 400，原样打印）
    fn cleared(&self, uid: &str) {
        let b = self.last_reply(uid);
        let steps: Vec<String> = b["steps"].as_array().into_iter().flatten().filter_map(|s| s["text"].as_str()).map(str::to_string).collect();
        let at = steps.iter().position(|s| s.starts_with("腾了地方"));
        match at {
            Some(i) => {
                let after = steps.len() - i - 1;
                self.note(format!("一回之内收起了旧结果（{}），之后又走了 {after} 步；这一回结束 {}{}", steps[i], b["ending"], b["note"].as_str().map(|n| format!("：{n}")).unwrap_or_default()));
                if b["ending"].as_str() == Some("error") {
                    // 开着思考的 Claude 5 系：收起以后最后那条的思考块被拿掉，可能回 400（`harness::bind`）。原样记下，接着跑
                    self.note(format!("！收起旧结果以后的请求失败了：{}", b["note"]));
                }
            }
            None => self.expect(false, "这一回没收起旧结果（读的不够多）"),
        }
    }

    /// 派一件要读几篇的活到后台，马上再问一句别的；等它做完、卡回来、主角色自己接一回
    fn background(&self) {
        self.need_library();
        let kbs: Vec<String> = self.kb_uid().into_iter().collect();
        let uid = self.start("放到后台读一下：把知识库里讲青年失业率口径的几篇都读一遍，各写三句要点（用 delegate，background=true，后台读）。", &kbs, None, None);
        self.say(&uid, "趁它在读，先简单说说：青年失业率为什么常比整体失业率高一倍以上？", None);
        self.settle(&uid, true);
        let tasks = ok("任务表", super::commands::chat_tasks(self.state(), self.app.state(), uid.clone()));
        let rows = self.db("任务表", |c| super::tasks::list(c, &uid));
        for (t, r) in tasks.iter().zip(&rows) {
            self.note(format!("后台 {} {}：{}；接回 {:?}；${:.4}", t.kind, t.title, t.status, r.origin, r.cost_usd));
        }
        self.expect(!rows.is_empty(), "派出了后台的活");
        let conv = self.conv(&uid);
        let cards = conv.messages.iter().filter(|m| m.author == super::tasks::AUTHOR).count();
        let last = conv.messages.last().map(|m| m.author.clone()).unwrap_or_default();
        self.note(format!("任务卡 {cards} 张；最后一条是 {last}"));
        self.expect(cards > 0 && last != super::tasks::AUTHOR && last != "you", "卡回来以后主角色自己接了一回");
        self.not_error(&uid);
    }

    /// 整理库：补全、打标签、分集合、合并重复的；直接做的撤一条；一个工具调成「先问」再做一次
    fn library(&self) {
        self.need_library();
        let items = self.items();
        // 造一条重复的：照第一条的题名新建
        let first = items[0];
        let title = self.db("题名", |c| crate::library::item_get(c, first)).title.unwrap_or_default();
        let dup = ok("新建条目", crate::edit::commands::items_create(self.state(), "journalArticle".into(), None));
        ok("改题名", crate::edit::commands::items_set_field(self.state(), vec![dup], "title".into(), title.clone()));
        self.note(format!("造了一条重复的 [{dup}]「{title}」"));
        let uid = self.start("把最近入库的这一批补全缺的字段（library_complete）。", &[], None, None);
        self.say(&uid, "把这几篇打上『青年就业』的标签，放进新集合「青年就业」。", None);
        self.say(&uid, format!("库里「{title}」有两条重复的，合并成一条（library_merge）。").as_str(), None);
        let rows: Vec<Value> = self.conv(&uid).messages.iter().flat_map(|m| m.body["changes"].as_array().cloned().unwrap_or_default()).collect();
        self.note(format!("改库的行 {}：{}", rows.len(), rows.iter().filter_map(|r| r["summary"].as_str()).collect::<Vec<_>>().join(" | ")));
        self.expect(!rows.is_empty(), "能撤的默认直接做、回答里留了改动行");
        if let Some(id) = rows.iter().rev().find(|r| r["undoable"].as_bool() != Some(false)).and_then(|r| r["id"].as_str()) {
            ok("撤一行", super::perms::chat_change_undo(self.state(), self.app.state(), uid.clone(), id.into()));
            self.note(format!("撤了 {id}"));
        }
        // 标签调成「先问」，再做一次：出改库卡、代答「做」
        ok("改权限", super::perms::agent_permission_set(self.state(), "library_tag".into(), Level::Ask));
        let cards = self.scene.borrow().cards.len();
        self.say(&uid, "再给这几篇打上『口径』的标签。", None);
        let asked = self.scene.borrow().cards[cards..].iter().any(|c| c.starts_with("改库卡"));
        self.expect(asked, "设成「先问」以后出了改库卡");
        ok("改回权限", super::perms::agent_permission_set(self.state(), "library_tag".into(), Level::Auto));
        self.note(format!("集合 {} 个，标签 {} 个，回收站 {} 条", self.count("SELECT COUNT(*) FROM collections"), self.count("SELECT COUNT(DISTINCT tag_id) FROM item_tags"), self.count("SELECT COUNT(*) FROM items WHERE deleted_at IS NOT NULL")));
        self.not_error(&uid);
    }

    /// 清单、请角色、派「读」「找」
    fn roles(&self) {
        self.need_library();
        let kbs: Vec<String> = self.kb_uid().into_iter().collect();
        let uid = self.start("分几步做：先列清单（update_plan，三项），一项项做完再勾：1）在知识库里找青年失业率的定义；2）在文献库里找讲口径的条目；3）写成一段两百字的说明。", &kbs, None, None);
        let plan = self.last_reply(&uid)["plan"].clone();
        self.note(format!("清单：{plan}"));
        self.expect(plan.as_array().is_some_and(|p| p.len() >= 3), "列了三项的清单");
        self.say(&uid, "请审稿人看看上面那段说明，挑最要紧的一处毛病。", None);
        let guests = self.conv(&uid).messages.iter().filter(|m| m.author != "you" && m.author != "pith" && m.author != super::tasks::AUTHOR).count();
        self.note(format!("请来的角色答了 {guests} 条"));
        self.expect(guests > 0, "请来了一个角色");
        self.say(&uid, "用 delegate 派两件：一件 kind=read，读知识库里讲口径的那一节写摘要；一件 kind=find，在文献库里找讲抽样的条目。都在这一回里做，不放后台。", None);
        let subs = self.last_reply(&uid)["transcript"].to_string().matches("\"delegate\"").count();
        self.note(format!("这一回调了 delegate {subs} 次"));
        self.expect(subs >= 2, "派了「读」「找」各一件");
        self.not_error(&uid);
    }

    /// 深度调研两问：先问三题的卡、报告两版、报告进知识库（照权限）、导出 Markdown
    fn survey(&self) {
        let uid = self.start("这几年青年失业率到底怎么算的", &[], None, Some("research:survey"));
        self.say(&uid, "和日本比呢", None);
        let card = self.db("报告", |c| crate::report::card_of(c, &uid));
        let Some(card) = card else {
            self.expect(false, "写出了报告");
            return;
        };
        self.note(format!("报告 {} 到第 {} 版：{}", card.uid, card.version, card.title));
        let out = self.out.join(format!("survey-{}", card.uid));
        std::fs::create_dir_all(&out).unwrap();
        for v in 1..=card.version {
            match crate::report::commands::report_export(self.state(), card.uid.clone(), Some(v), "markdown".into(), out.display().to_string(), None) {
                Ok(p) => self.note(format!("第 {v} 版 → {p}")),
                Err(e) => self.note(format!("第 {v} 版没导出：{e}")),
            }
        }
        self.expect(card.version >= 2, "追问以后报告有第 2 版");
        // 短答的长度（2.0.3：最多三句、两百字以内）；报告写好以后只说一次要点，不说「报告写好了」
        for v in 1..=card.version {
            let ver = self.db("报告的一版", |c| crate::report::store::version(c, &card.uid, Some(v)));
            self.note(format!("第 {v} 版短答 {} 字", ver.doc.short.chars().count()));
        }
        let said = self.conv(&uid).messages.iter().filter(|m| m.author != "you" && m.author != super::tasks::AUTHOR).map(|m| m.body["paragraphs"].to_string().matches("报告写好了").count()).sum::<usize>();
        self.note(format!("回答里「报告写好了」出现 {said} 次"));
        let perm = ok("权限表", super::perms::agent_permissions(self.state())).into_iter().filter(|r| r.tool.contains("report") || r.label.contains("报告")).map(|r| format!("{} {:?}", r.label, r.level)).collect::<Vec<_>>();
        let planted = self.count(&format!("SELECT COUNT(*) FROM kb_materials WHERE source_kind = 'report' AND source_ref = '{}'", card.uid.replace('\'', "")));
        self.note(format!("报告进知识库：权限 {perm:?}；种了 {planted} 份"));
        self.not_error(&uid);
    }

    /// Code 项目：一句话的需求做到测试通过、提交；驱动在沙箱外再跑一遍它的测试
    fn code(&self) {
        let p = self.project("code", "验收 Code");
        std::fs::create_dir_all(Path::new(&p.root).join("data")).unwrap();
        std::fs::write(Path::new(&p.root).join("data/sample.csv"), CSV).unwrap();
        let uid = self.start(
            "写一个命令行小工具：读一份 CSV（项目里的 data/sample.csv，公开的样例数据，我已经放好了），按列统计（数值列给个数、均值、最小、最大；文字列给不同值的个数），带单元测试和 README（README 里写清怎么跑测试）。语言你挑这台机器上有的。可以分头写：一个写统计，一个写测试。做完跑测试，测试过了用 git 提交。",
            &[],
            Some(&p.uid),
            None,
        );
        self.not_error(&uid);
        self.say(&uid, "测试都过了吗？没提交的话现在提交。", None);
        let root = Path::new(&p.root);
        let files: Vec<String> = walk_files(root).into_iter().filter(|f| !f.starts_with(".git/")).collect();
        self.note(format!("文件：{}", files.join(" ")));
        let tests = files.iter().any(|f| f.contains("test"));
        self.expect(tests, "有测试文件");
        let log = std::process::Command::new("git").args(["log", "--oneline", "-5"]).current_dir(root).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        self.note(format!("git log：{}", if log.is_empty() { "（没有提交）".into() } else { log.replace('\n', " | ") }));
        self.expect(!log.is_empty(), "git log 有提交");
        let undo = self.conv(&uid).messages.iter().filter(|m| !m.body["undo"].is_null()).count();
        self.note(format!("撤销点 {undo} 个"));
        self.expect(undo > 0, "项目的撤销点在");
        match test_command(root, &self.last_reply(&uid)) {
            Some(cmd) => {
                let o = std::process::Command::new("sh").args(["-c", &cmd]).current_dir(root).output();
                match o {
                    Ok(o) => {
                        let tail: String = String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ");
                        self.note(format!("沙箱外跑 `{cmd}`：{}；{tail}", if o.status.success() { "过了" } else { "没过" }));
                        self.expect(o.status.success(), "沙箱外再跑一遍测试也过");
                    }
                    Err(e) => self.note(format!("沙箱外跑 `{cmd}` 起不来：{e}")),
                }
            }
            None => self.note("README 和最后的话里没认出测试命令：人看".to_string()),
        }
    }

    /// Work 项目：暂存箱里一份 CSV 和一段说明，出一份 .docx 和 .xlsx 的简报，再 /organize
    fn work(&self) {
        let p = self.project("work", "验收 Work");
        let inbox = Path::new(&p.root).join("inbox");
        std::fs::create_dir_all(&inbox).unwrap();
        std::fs::write(inbox.join("youth-unemployment.csv"), CSV).unwrap();
        std::fs::write(inbox.join("说明.md"), "两个虚构国家 A、B 在 2019–2022 年的青年（16–24 岁）和成人失业率，单位是百分比。用来做一页简报：趋势、两国差距、青年是成人的几倍。\n").unwrap();
        let uid = self.start("用暂存箱 inbox/ 里的数据和说明做一份简报：一个 Word（.docx，用 word_* 工具写，带一张表）、一个 Excel（.xlsx，用 excel_* 工具写，带算好的倍数一列）。写完说一下各放在哪。", &[], Some(&p.uid), None);
        self.not_error(&uid);
        self.say(&uid, "整理一下暂存箱。", Some("organize"));
        let files = walk_files(Path::new(&p.root));
        self.note(format!("文件：{}", files.join(" ")));
        self.expect(files.iter().any(|f| f.ends_with(".docx")), "出了一份 .docx");
        self.expect(files.iter().any(|f| f.ends_with(".xlsx")), "出了一份 .xlsx");
        // 表格种进知识库（2.0.3）：/organize 把暂存箱里的 CSV 种成表格
        let tables = self.count("SELECT COUNT(*) FROM kb_files WHERE format = 'table'");
        self.note(format!("种进知识库的表格 {tables} 份"));
        self.expect(tables > 0, "暂存箱里的 CSV 种进了知识库");
        self.not_error(&uid);
    }

    /// Research 项目：挂上文献库那几篇和知识库，写一页带编号的文献笔记存进项目，再 /handoff
    fn research(&self) {
        self.need_library();
        let p = self.project("research", "验收 Research");
        let kbs: Vec<String> = self.kb_uid().into_iter().collect();
        let patch = crate::project::store::Patch { name: None, slug: None, kind: None, kbs: Some(kbs.clone()), suggest_handoff: None };
        ok("挂知识库", crate::project::commands::project_update(self.state(), p.uid.clone(), patch, None));
        let uid = self.start("对着知识库里这几篇（都是文献库里收的 PDF），写一页文献笔记：每篇两三句讲它怎么定义、怎么算青年失业率，带引用编号；存进项目的 notes/文献笔记.md。", &kbs, Some(&p.uid), None);
        self.not_error(&uid);
        self.say(&uid, "把接下来要做的交出去：让外面的 Agent 补一节「各国口径对照」，写进 notes/，做完写 REPORT.md。", Some("handoff"));
        let root = Path::new(&p.root);
        let files = walk_files(root);
        self.note(format!("项目 {}：{}", p.root, files.join(" ")));
        // 知识库里没有讲这个题目的文献时，真模型可能先出 ASK 卡问（代答挑了「你补文献」就不写）：照实记，不算失败
        if !files.iter().any(|f| f.starts_with("notes/")) {
            self.note("笔记没存进项目（看导出的对话：是不是先问了、没有可写的）");
        }
        self.expect(files.iter().any(|f| f.ends_with("TASK.md")), "交接出了 TASK.md");
        self.expect(files.iter().any(|f| f.starts_with("skills/pith") || f.contains("/skills/pith")), "交接带了 skills/pith");
        println!("\n  Research 项目在：{}（外面的 Agent 照 TASK.md 做完、写 REPORT.md 以后跑 takeover）", p.root);
        self.not_error(&uid);
    }

    /// 接着 research：外面的 Agent 写了 REPORT.md、往暂存箱放了资料以后，/takeover、/organize
    fn takeover(&self) {
        let projects = ok("项目", crate::project::commands::project_list(self.state()));
        let Some(p) = projects.into_iter().filter(|p| p.name.starts_with("验收 Research")).max_by(|a, b| a.created_at.cmp(&b.created_at)) else {
            self.expect(false, "先跑 research");
            return;
        };
        let conv = self.db("对话", |c| store::list(c)).into_iter().filter(|s| s.project.as_deref() == Some(p.uid.as_str())).filter_map(|s| s.uid).next();
        let Some(uid) = conv else {
            self.expect(false, "Research 项目里有对话");
            return;
        };
        self.scene.borrow_mut().convs.push(uid.clone());
        // 交接单的报告在 `tasks/<编号>-<短名>/REPORT.md`
        let report = std::fs::read_dir(Path::new(&p.root).join("tasks")).map(|d| d.flatten().any(|e| e.path().join("REPORT.md").is_file())).unwrap_or(false);
        self.note(format!("项目 {}：REPORT.md {}；暂存箱 {} 份", p.root, if report { "在" } else { "不在" }, crate::project::inbox::names(Path::new(&p.root)).len()));
        self.say(&uid, "交出去的做完了，接回来。", Some("takeover"));
        self.say(&uid, "整理一下暂存箱。", Some("organize"));
        self.not_error(&uid);
    }
}

/// 项目里的文件（相对主文件夹），不进 `.git`
fn walk_files(root: &Path) -> Vec<String> {
    fn go(root: &Path, d: &Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        let mut es: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        es.sort();
        for p in es {
            let rel = p.strip_prefix(root).unwrap_or(&p).display().to_string();
            if rel == ".git" || rel.contains("node_modules") || rel.contains("__pycache__") || rel.starts_with("target") {
                continue;
            }
            if p.is_dir() {
                go(root, &p, out);
            } else {
                out.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    go(root, root, &mut out);
    out
}

/// 测试命令：README 的代码块、模型最后的话里认得出的几种
fn test_command(root: &Path, last: &Value) -> Option<String> {
    let readme = ["README.md", "readme.md", "README"].iter().find_map(|f| std::fs::read_to_string(root.join(f)).ok()).unwrap_or_default();
    let said = last["paragraphs"].to_string();
    let known = ["python3 -m pytest", "python -m pytest", "pytest", "python3 -m unittest", "python -m unittest", "cargo test", "npm test", "node --test", "go test", "swift test"];
    for text in [readme.as_str(), said.as_str()] {
        for line in text.lines().map(|l| l.trim().trim_start_matches("$ ").trim_matches('`')) {
            if known.iter().any(|k| line.starts_with(k)) {
                return Some(line.to_string());
            }
        }
        if let Some(k) = known.iter().find(|k| text.contains(*k)) {
            return Some(k.to_string());
        }
    }
    None
}

/// 模拟时入库的联网：一律连不上（不联网）
struct Offline;

impl crate::metadata::net::Http for Offline {
    fn get(&self, _url: &str, _accept: &str, _contact: bool) -> Result<crate::metadata::net::Response, crate::metadata::net::NetError> {
        Err(crate::metadata::net::NetError::Offline("验收的模拟不联网".into()))
    }
}

#[test]
#[ignore = "真实验收的驱动：设 PITH_ACCEPT_DIR；PITH_REAL_MODEL=1 才花钱"]
fn real_app_acceptance() {
    let root = fenced(&path_of("PITH_ACCEPT_DIR"));
    let base = root.parent().unwrap().to_path_buf();
    let real = std::env::var(crate::agent::REAL_MODEL_ENV).is_ok_and(|v| v == "1");
    let wanted: Vec<String> = std::env::var("PITH_SCENES").map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()).unwrap_or_else(|_| SCENES.iter().map(|s| s.to_string()).collect());
    for w in &wanted {
        assert!(SCENES.contains(&w.as_str()), "不认识的场景 {w}（有：{}）", SCENES.join(","));
    }
    let secs: u64 = std::env::var("PITH_TURN_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(if real { 2400 } else { 180 });
    // 引擎工具和 App 一样读装好的 `engine` 的清单、真的调
    crate::engines::use_installed();
    let app = tauri::test::mock_builder().build(tauri::test::mock_context(tauri::test::noop_assets())).expect("建不了模拟的 App");
    crate::manage_backend(&app, &root);
    let d = Driver { app, root: root.clone(), base: base.clone(), out: base.join("out"), real, main: std::env::var("PITH_MAIN").unwrap_or_else(|_| SONNET.into()), timeout: Duration::from_secs(secs), scene: Default::default() };
    assert!(d.state().startup_error().is_none(), "{:?}", d.state().startup_error());
    println!("数据目录 {}；场景 {}", root.display(), wanted.join(","));
    d.configure();
    for name in SCENES.iter().filter(|s| wanted.iter().any(|w| w == *s)) {
        d.begin(name);
        match *name {
            "intake" => d.intake(),
            "tools" => d.tools(),
            "long" => d.long(),
            "background" => d.background(),
            "library" => d.library(),
            "complete" => d.complete(),
            "compact" => d.compact(),
            "cite" => d.cite(),
            "roles" => d.roles(),
            "survey" => d.survey(),
            "code" => d.code(),
            "work" => d.work(),
            "research" => d.research(),
            "takeover" => d.takeover(),
            _ => unreachable!(),
        }
        d.end();
    }
    // 收尾：停后台的线程、并回 WAL
    d.app.state::<Tasks>().quit_all();
    let state = d.state();
    state.local.stop_ours_on_exit();
    state.close();
    let spent: f64 = crate::agent::usage::Ledger::new(&root).all().unwrap_or_default().iter().filter(|c| !c.mock).map(|c| c.cost_usd).sum::<f64>().max(0.0);
    println!("\n这个数据目录的账本一共 ${spent:.4}；导出在 {}", base.join("out").display());
}
