//! 2.0.0 第 18 期的真实验收驱动（默认忽略）：经真的 `AppHandle`（Tauri 的模拟运行时，`crate::Rt`）和真的命令函数
//! （`chat_start`、`chat_send`、`chat_answer`、`chat_retry`、`chat_variant`、`chat_compact`、`chat_change_undo`、项目、入库……）
//! 把 App 的对话那条路走一遍：占位、组工具箱和权限、工具开关、压缩、收起旧结果、证据账、ASK 卡停住再接着跑、改库卡、
//! 存回答。站主由这里代答（每张卡打印一行）。
//!
//! 模型走 App 自己的预设和格子：对话格用 `PITH_MAIN`（默认「验收 · Sonnet High」），其他格子指「验收 · Haiku Extra」，
//! 只用 Anthropic 一家；`PITH_ACCEPT_PROVIDER=deepseek|openai` 换成那一家（两个预设的编号不变）。
//! 跑之前打印每一格落到哪个模型，有一格不是这一家的直接失败。
//! 不设 `PITH_REAL_MODEL` 时全用模拟模型（`harness::brain`）：不联网、不花钱。
//!
//! ```bash
//! # 模拟模型，全部场景
//! PITH_ACCEPT_DIR=<系统临时目录下新建的>/data cargo test -p pith --lib real_app_acceptance -- --ignored --nocapture
//! # 真跑，一次一个场景（密钥文件只放 anthropic= 一行）
//! PITH_REAL_MODEL=1 PITH_API_KEY_FILE=<KEYS> PITH_ACCEPT_DIR=local/runs/2.0.0-18/data PITH_SCENES=intake \
//! PITH_INTAKE_FILES=local/samples/intake/资料 cargo test -p pith --lib real_app_acceptance -- --ignored --nocapture
//! ```
//!
//! 其他环境变量：`PITH_ACCEPT_BUDGET`（这个数据目录的月上限，默认 5 美元）、`PITH_TURN_SECS`（一回最多等几秒，
//! 模拟默认 180、真跑默认 2400）、`PITH_ATTACH_PDF`（`attach` 场景附的 PDF，默认 `local/samples/pdf/outline.pdf`，
//! 至少 2 页；复制一份再附，原件不动）、`PITH_ATTACH_PNG`（`attach` 场景附的图，默认用 `qlmanage` 现画一张带大字的）。导出的对话在 `<PITH_ACCEPT_DIR 的上一级>/out/<场景>.md`，项目建在 `…/projects/`。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::Value;
use tauri::Manager;

use super::refs::Ref;
use super::run::Runs;
use super::store;
use crate::AppState;
use crate::gateway::presets::{self, Preset, Slot};
use crate::gateway::{Part, Provider};
use crate::harness::ask::{Answer, AskCard, Picked};
use crate::harness::perms::Level;

const SCENES: [&str; 16] = ["intake", "tools", "long", "compact", "cite", "library", "complete", "work", "research", "attach", "decks", "labs", "forms", "media", "cloud", "paper"];
const SONNET: &str = "accept-sonnet-high";
const HAIKU: &str = "accept-haiku-xhigh";

/// 这次用哪一家
fn provider() -> Provider {
    match std::env::var("PITH_ACCEPT_PROVIDER").as_deref() {
        Ok("deepseek") => Provider::Deepseek,
        Ok("openai") => Provider::Openai,
        Ok(other) => panic!("PITH_ACCEPT_PROVIDER 只认 deepseek、openai：{other}"),
        Err(_) => Provider::Anthropic,
    }
}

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
    for p in [home.join("Zotero"), home.join("Pith"), crate::paths::dev_data_dir(&home), home.join("Documents/Studio")] {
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

/// 一张卡按种类代答：花钱的放行；改库的全勾、点「做」；Pith 自己的确认（挂文件夹、撤销）挑第一个「做」的，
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

/// 附件（拖进输入框的文件）：只带路径，编号、图由发送的命令填
fn file_ref(path: &Path) -> Ref {
    Ref { kind: "file".into(), uid: String::new(), title: path.file_name().unwrap_or_default().to_string_lossy().into_owned(), path: Some(path.display().to_string()), image: None }
}

/// 打印用：这一句带了哪些附件
fn attached(refs: &Option<Vec<Ref>>) -> String {
    match refs.as_deref() {
        Some(r) if !r.is_empty() => format!("  [附：{}]", r.iter().map(|r| r.title.as_str()).collect::<Vec<_>>().join("、")),
        _ => String::new(),
    }
}

/// 一回里调过的一次工具
struct Call {
    id: String,
    name: String,
    input: Value,
    output: String,
    error: bool,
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

    /// 预设、格子、月上限、项目的默认位置：都经真的命令写进这个数据目录的设置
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
        let (main, small) = match provider() {
            Provider::Deepseek => (("验收 · DeepSeek", "deepseek/deepseek-flash", "high"), ("验收 · DeepSeek 简单", "deepseek/deepseek-flash", "low")),
            Provider::Openai => (("验收 · Terra High", "openai/gpt-6.1-terra", "high"), ("验收 · Terra Low", "openai/gpt-6.1-terra", "low")),
            _ => (("验收 · Sonnet High", "anthropic/claude-sonnet-5-5", "high"), ("验收 · Haiku Extra", "anthropic/claude-haiku-5-5", "xhigh")),
        };
        save(SONNET, main.0, main.1, main.2);
        save(HAIKU, small.0, small.1, small.2);
        for s in Slot::ALL {
            ok("换格子", crate::gateway::commands::model_slot_set(self.h(), self.state(), s, if s == Slot::Chat { self.main.clone() } else { HAIKU.into() }));
        }
        let budget: f64 = std::env::var("PITH_ACCEPT_BUDGET").ok().and_then(|v| v.parse().ok()).unwrap_or(5.0);
        ok("月上限", crate::agent::agent_budget_set(self.state(), budget));
        let studio = self.base.join("studio");
        std::fs::create_dir_all(&studio).unwrap();
        ok("Studio", crate::studio::studio_home_set(self.state(), Some(studio.display().to_string())));
        assert!(studio.join("Skills/pith-ppt/SKILL.md").is_file(), "内置技能没种进验收用的 Studio");
        self.check_models(budget);
    }

    /// 每一格实际落到哪个模型；有一处不是这次用的那一家就失败
    fn check_models(&self, budget: f64) {
        let s = presets::load(&self.state());
        let mut bad = Vec::new();
        let mut line = |what: String, p: crate::gateway::catalog::Pick| {
            println!("  {what:<12} → {} {}", p.model.label, p.effort.unwrap_or("-"));
            if p.model.provider != provider() {
                bad.push(what);
            }
        };
        for slot in Slot::ALL {
            line(format!("格子「{}」", slot.label()), s.pick(slot));
        }
        // 密钥文件里有别家的：退回别家的格子有可能（只看载不载得到，不打印）
        if self.real {
            use crate::agent::secret::ApiKey;
            let own = crate::gateway::keys::key_of(provider());
            assert!(crate::gateway::keys::load(&self.h(), own).is_ok(), "PITH_API_KEY_FILE 里没有 {} 的密钥", own.label());
            // 云端转写要这两把；格子上面已经核过
            let audio = |k: &ApiKey| std::env::var("PITH_SCENES").is_ok_and(|s| s == "cloud") && matches!(k, ApiKey::Openai | ApiKey::Aliyun);
            for k in [ApiKey::Anthropic, ApiKey::Openai, ApiKey::Deepseek, ApiKey::Google, ApiKey::Meta, ApiKey::Aliyun, ApiKey::Stepfun, ApiKey::Kimi, ApiKey::Openrouter, ApiKey::Mathpix].into_iter().filter(|k| *k != own && !audio(k)) {
                if crate::gateway::keys::load(&self.h(), k).is_ok() {
                    bad.push(format!("密钥文件里有 {} 的", k.label()));
                }
            }
        }
        println!("  月上限 ${budget}；{}", if self.real { "真模型" } else { "模拟模型（不联网、不花钱）" });
        assert!(bad.is_empty(), "这次只用 {}：{} 不是", provider().label(), bad.join("、"));
    }

    // ---------- 对话 ----------

    fn start(&self, text: &str, project: Option<&str>, command: Option<&str>) -> String {
        self.start_with(text, project, command, None)
    }

    /// 开对话，这一句带着附件（`refs`，和界面拖入以后点发送走同一个命令）
    fn start_with(&self, text: &str, project: Option<&str>, command: Option<&str>, refs: Option<Vec<Ref>>) -> String {
        println!("\n  > {}{text}{}", command.map(|c| format!("/{c} ")).unwrap_or_default(), attached(&refs));
        let conv = ok("开对话", tauri::async_runtime::block_on(super::commands::chat_start(self.h(), self.state(), self.app.state(), text.into(), project.map(str::to_string), command.map(str::to_string), refs, None)));
        self.scene.borrow_mut().convs.push(conv.uid.clone());
        self.settle(&conv.uid);
        conv.uid
    }

    /// 发一句、等这一回结束
    fn say(&self, conv: &str, text: &str, command: Option<&str>) {
        if let Err(e) = self.try_say(conv, text, command, None) {
            panic!("发一句：{e}");
        }
    }

    /// 发一句（可带附件）：发不出去的（附件被拦下）交回错误，这一句不存
    fn try_say(&self, conv: &str, text: &str, command: Option<&str>, refs: Option<Vec<Ref>>) -> Result<(), String> {
        self.settle(conv);
        println!("\n  > {}{text}{}", command.map(|c| format!("/{c} ")).unwrap_or_default(), attached(&refs));
        // 上一回刚收尾、位置还没放开：等一下再发
        let mut tries = 0;
        loop {
            match tauri::async_runtime::block_on(super::commands::chat_send(self.h(), self.state(), self.app.state(), conv.into(), text.into(), command.map(str::to_string), refs.clone())) {
                Ok(_) => break,
                Err(e) if e == super::run::BUSY && tries < 20 => {
                    tries += 1;
                    self.settle(conv);
                }
                Err(e) => return Err(e),
            }
        }
        self.settle(conv);
        Ok(())
    }

    /// 最后一条回答里调过的工具，照先后：名字、参数、结果、出没出错
    fn calls(&self, uid: &str) -> Vec<Call> {
        let turns: Vec<crate::gateway::Message> = serde_json::from_value(self.last_reply(uid)["transcript"].clone()).unwrap_or_default();
        let mut out: Vec<Call> = Vec::new();
        for p in turns.iter().flat_map(|m| m.parts.iter()) {
            match p {
                Part::ToolCall { call_id, name, input, .. } => out.push(Call { id: call_id.clone(), name: name.clone(), input: input.clone(), output: String::new(), error: false }),
                Part::ToolResult { call_id, output, is_error, .. } => {
                    if let Some(c) = out.iter_mut().find(|c| c.id == *call_id) {
                        c.output = output.clone();
                        c.error = *is_error;
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// 打印、记下这一回的工具调用序列和花费
    fn round_log(&self, uid: &str) {
        let calls = self.calls(uid);
        let seq: Vec<String> = calls.iter().map(|c| format!("{}{}", c.name, if c.error { "（退回）" } else { "" })).collect();
        let cost = self.last_reply(uid)["costUsd"].as_f64().unwrap_or(0.0);
        self.note(format!("这一回 {} 次工具：{}；${cost:.4}", calls.len(), if seq.is_empty() { "-".into() } else { seq.join(" → ") }));
        for c in calls.iter().filter(|c| c.error) {
            self.note(format!("{} 退回：{}", c.name, c.output.chars().take(200).collect::<String>().replace('\n', " ")));
        }
    }

    /// 最后一条回答的正文
    fn reply_text(&self, uid: &str) -> String {
        self.last_reply(uid)["paragraphs"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")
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
    fn settle(&self, conv: &str) {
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
            if !runs.running(conv) {
                // 停在存着的卡上（这一回已经停了）：答了接着开一回
                let pending = self.db("对话", |c| store::get(c, conv)).pending;
                if let Some(p) = pending {
                    let card: AskCard = serde_json::from_value(p).unwrap_or_default();
                    self.answer(conv, &card);
                    quiet = 0;
                    continue;
                }
                quiet += 1;
                // 连着两次都不忙才算完
                if quiet >= 2 {
                    return;
                }
            } else {
                quiet = 0;
            }
            if start.elapsed() > self.timeout {
                let v = runs.view(conv);
                println!("  超时：在回答 {}；状态行：", runs.running(conv));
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

    /// 最后一条回答（不是站主的）
    fn last_reply(&self, uid: &str) -> Value {
        self.conv(uid).messages.iter().rev().find(|m| m.author != "you").map(|m| m.body.clone()).unwrap_or(Value::Null)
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
            if let Some(e) = conv.messages.iter().rev().find(|m| m.author != "you").and_then(|m| m.body["ending"].as_str()) {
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
        let state = self.state();
        let req = crate::project::init::Request { path: Some(dir.display().to_string()), name: format!("{name} {}", &stamp[..stamp.len().min(14)]), slug: String::new(), kind: Some(kind.into()), answers: Default::default() };
        let made = ok("建项目", state.with_db(|c| {
            let home_default = crate::project::default_home(c, &state.paths.root);
            crate::project::init::create(c, &crate::project::fence(c, &state.paths.root), &home_default, &crate::project::init::Templates::builtin(), &req, &crate::text::now_iso())
        }));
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
        for k in ["delivery", "task", "skill"] {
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
pub(super) fn tiny_docx(path: &Path, paragraphs: &[&str]) {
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
    /// 十篇 PDF 进文献库（App 的入库后台线程，`intake_add`）
    fn intake(&self) {
        let have = self.items().len();
        if have > 0 {
            self.note(format!("文献库里已经有 {have} 条：不再收（要重收换一个数据目录）"));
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
        if self.items().is_empty() {
            self.note("文献库是空的：先收一遍（intake）");
            self.intake();
        }
    }

    /// 每段对话点名让模型把一组工具各用一次；最后列出工具箱里没调到的
    fn tools(&self) {
        self.need_library();
        // 文字文件、Word、表格的样本放进 Sources，引擎工具用 FILE-n 读
        let dir = self.state().studio().sources().join("Files");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("口径说明.md"), "# 青年失业率的口径\n\n## 分母\n\n青年失业率 = 16–24 岁失业人数 ÷ 16–24 岁劳动力。\n\n## 在校生\n\n在校生不算劳动力，除非在找工作。\n").unwrap();
        std::fs::write(dir.join("数据.csv"), CSV).unwrap();
        tiny_docx(&dir.join("访谈记录.docx"), &["访谈一：毕业半年还在找工作。", "访谈二：读研是为了推迟就业。"]);
        let state = self.state();
        ok("同步原文", crate::kb::layer::sync(state.inner(), &state.studio(), &std::sync::atomic::AtomicBool::new(false)));
        let toolbox = crate::harness::tools::Toolbox::for_chat(false).with_pith(super::run::pith_on(&state)).with_perms(&super::perms::load(&state));
        let listed = toolbox.tools();
        println!("  工具箱（不在项目里）一共 {} 个", listed.len());
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for t in &listed {
            match groups.iter_mut().find(|(p, _)| *p == t.group) {
                Some((_, v)) => v.push(t.name.clone()),
                None => groups.push((t.group.clone(), vec![t.name.clone()])),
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
                "这是一次功能验收。请把下面这些工具每个都真的调用一次（各挑一个合理的小用法，围绕「青年失业率怎么算」；要文件的用文献库里的 PDF-n 或原文层里的 FILE-n；要改库的就改一处、事后能撤的那种），每调一个用一句话说结果，最后列出哪个没调成、为什么：{}",
                names.join("、")
            );
            let uid = self.start(&text, None, None);
            // 这一次换成 Haiku Extra（输入框下面换预设）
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
        let missing: Vec<&str> = listed.iter().map(|t| t.name.as_str()).filter(|n| !called.contains(*n)).collect();
        self.note(format!(
            "工具箱一共 {} 个，调过 {} 个；没调到的：{}",
            listed.len(),
            listed.iter().filter(|t| called.contains(&t.name)).count(),
            if missing.is_empty() { "无".into() } else { missing.join("、") }
        ));
    }

    /// 长对话：收起旧结果（一回之内）、跨回压缩（手动一次、自动一次）、压完再问、重答一句
    fn long(&self) {
        self.need_library();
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
                let uid = self.start("把文献库里每一篇 PDF 都用 pdf_read 读开头三页、pith_read_source 读原文里相关的整节；读完列一张表：每篇的口径、分母、数据来源，每格带引用编号。", None, None);
                self.cleared(&uid);
                self.say(&uid, "再把每一篇的方法部分读全（pdf_read 读到方法那一节为止），补进上一张表，标出哪几篇的分母不一样。", None);
                self.cleared(&uid);
                uid
            }
        };
        let auto = self.conv(&uid).summaries.len();
        self.note(format!("到这里自动压过 {auto} 次"));
        self.say(&uid, "日本的青年失业率口径和这几篇有什么不同？读一下日本总务省统计局劳动力调查的说明 https://www.stat.go.jp/english/data/roudou/index.html ，引原文。", None);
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
        if let Some(ctx) = ok("小环", super::commands::chat_context(self.state(), Some(uid.clone()), None)) {
            self.note(format!("小环：用了 {} / {}，摘要 {}，对话 {}", ctx.used, ctx.window, ctx.summary, ctx.chat));
        }
        // 重答第二句，再换回第一版：两版都在
        let pos = conv.messages.iter().filter(|m| m.author == "you").nth(1).map(|m| m.position).unwrap_or(1);
        let before = self.db("证据账", |c| super::evidence::sources(c, &uid)).len();
        ok("重答", super::commands::chat_retry(self.h(), self.state(), self.app.state(), uid.clone(), pos, None));
        self.settle(&uid);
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
        let uid = self.start("记住三件事：我的课程论文题目是「青年失业率的口径」，交稿是 12 月 20 日，导师姓周。回一句「记下了」。", None, None);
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
        let uid = self.start("用原文层里的原文回答：这几篇里青年失业率的分母是怎么定的？三四句，每句带引用编号。", None, None);
        self.say(&uid, "再说一遍分母：上一回引过的原文再引一次，另外补两处没引过的原文讲数据来源。每句带引用编号。", None);
        self.say(&uid, "[1] 那一段的原话是什么？照抄里面最要紧的一句。", None);
        let conv = self.conv(&uid);
        // 每条回答的页边注：原文编号 → 号，整段对话里一对一
        let mut by_handle: std::collections::BTreeMap<String, i64> = Default::default();
        let mut by_n: std::collections::BTreeMap<i64, String> = Default::default();
        let (mut clash, mut reused, mut per_reply) = (Vec::new(), 0, Vec::new());
        for m in conv.messages.iter().filter(|m| m.author != "you") {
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
        let uid = self.start(&format!("文献库里条目 {id} 只有一个 DOI，把它缺的字段补全（pith_library_complete），补完说补了哪几项。"), None, None);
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
        let uid = self.start("把最近入库的这一批补全缺的字段（pith_library_complete）。", None, None);
        self.say(&uid, "把这几篇打上『青年就业』的标签，放进新集合「青年就业」。", None);
        self.say(&uid, format!("库里「{title}」有两条重复的，合并成一条（pith_library_merge）。").as_str(), None);
        let rows: Vec<Value> = self.conv(&uid).messages.iter().flat_map(|m| m.body["changes"].as_array().cloned().unwrap_or_default()).collect();
        self.note(format!("改库的行 {}：{}", rows.len(), rows.iter().filter_map(|r| r["summary"].as_str()).collect::<Vec<_>>().join(" | ")));
        self.expect(!rows.is_empty(), "能撤的默认直接做、回答里留了改动行");
        if let Some(id) = rows.iter().rev().find(|r| r["undoable"].as_bool() != Some(false)).and_then(|r| r["id"].as_str()) {
            ok("撤一行", super::perms::chat_change_undo(self.app.handle().clone(), self.state(), self.app.state(), uid.clone(), id.into()));
            self.note(format!("撤了 {id}"));
        }
        // 标签调成「先问」，再做一次：出改库卡、代答「做」
        ok("改权限", self.state().with_db(|c| super::perms::set_in(c, "pith_library_tag", Level::Ask)));
        let cards = self.scene.borrow().cards.len();
        self.say(&uid, "再给这几篇打上『口径』的标签。", None);
        let asked = self.scene.borrow().cards[cards..].iter().any(|c| c.starts_with("改库卡"));
        self.expect(asked, "设成「先问」以后出了改库卡");
        ok("改回权限", self.state().with_db(|c| super::perms::set_in(c, "pith_library_tag", Level::Auto)));
        self.note(format!("集合 {} 个，标签 {} 个，回收站 {} 条", self.count("SELECT COUNT(*) FROM collections"), self.count("SELECT COUNT(DISTINCT tag_id) FROM item_tags"), self.count("SELECT COUNT(*) FROM items WHERE deleted_at IS NOT NULL")));
        self.not_error(&uid);
    }

    /// Work 项目：data/ 里一份 CSV 和一段说明，出一份 .docx 和 .xlsx 的简报
    fn work(&self) {
        let p = self.project("work", "验收 Work");
        let data = Path::new(&p.root).join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("youth-unemployment.csv"), CSV).unwrap();
        std::fs::write(data.join("说明.md"), "两个虚构国家 A、B 在 2019–2022 年的青年（16–24 岁）和成人失业率，单位是百分比。用来做一页简报：趋势、两国差距、青年是成人的几倍。\n").unwrap();
        let uid = self.start("用 data/ 里的数据和说明做一份简报：一个 Word（.docx，用 word_* 工具写，带一张表）、一个 Excel（.xlsx，用 excel_* 工具写，带算好的倍数一列）。写完说一下各放在哪。", Some(&p.uid), None);
        self.not_error(&uid);
        let files = walk_files(Path::new(&p.root));
        self.note(format!("文件：{}", files.join(" ")));
        self.expect(files.iter().any(|f| f.ends_with(".docx")), "出了一份 .docx");
        self.expect(files.iter().any(|f| f.ends_with(".xlsx")), "出了一份 .xlsx");
        let undo = self.conv(&uid).messages.iter().filter(|m| !m.body["undo"].is_null()).count();
        self.note(format!("撤销点 {undo} 个"));
        self.expect(undo > 0, "项目的撤销点在");
        self.not_error(&uid);
    }

    /// Research 项目：对着原文层里文献库那几篇，写一页带编号的文献笔记存进项目
    fn research(&self) {
        self.need_library();
        let p = self.project("research", "验收 Research");
        let uid = self.start("对着原文层里这几篇（都是文献库里收的 PDF），写一页文献笔记：每篇两三句讲它怎么定义、怎么算青年失业率，带引用编号；用 word_* 工具存成项目里的 notes/文献笔记.docx。", Some(&p.uid), None);
        self.not_error(&uid);
        let root = Path::new(&p.root);
        let files = walk_files(root);
        self.note(format!("项目 {}：{}", p.root, files.join(" ")));
        // 知识库里没有讲这个题目的文献时，真模型可能先出 ASK 卡问（代答挑了「你补文献」就不写）：照实记，不算失败
        if !files.iter().any(|f| f.starts_with("notes/")) {
            self.note("笔记没存进项目（看导出的对话：是不是先问了、没有可写的）");
        }
        self.not_error(&uid);
    }

    /// 对话附件（3.5.0，普通对话）：PDF 问一页、Word 改了再问读的是现在的、图片进了请求、原件挪走发不出去。
    /// 禁区（`~/Zotero`、`~/Pith`）由 `chat::attach` 的单元测试用临时家目录守，这里不碰真的那两处
    fn attach(&self) {
        let dir = self.base.join("attach");
        std::fs::create_dir_all(&dir).unwrap();
        // 1. PDF：复制一份再附（第 4 步要把它挪走，原件不动）
        let source = std::env::var("PITH_ATTACH_PDF").ok().filter(|v| !v.is_empty()).map(|_| path_of("PITH_ATTACH_PDF"))
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../local/samples/pdf/outline.pdf"));
        assert!(source.is_file(), "附件 PDF 不在：{}（用 PITH_ATTACH_PDF 指一份至少 2 页的）", source.display());
        let pdf = dir.join(source.file_name().unwrap());
        std::fs::copy(&source, &pdf).unwrap();
        let pdf = pdf.canonicalize().unwrap();
        let uid = self.start_with("第 2 页讲了什么？", None, None, Some(vec![file_ref(&pdf)]));
        self.round_log(&uid);
        self.not_error(&uid);
        let read = self.calls(&uid).iter().any(|c| c.name.starts_with("pdf_") && !c.error && c.input["file"].as_str().is_some_and(|f| f.eq_ignore_ascii_case("ATT-1")));
        assert!(read, "模型没用引擎的 pdf_* 读 ATT-1");
        assert!(!self.reply_text(&uid).trim().is_empty(), "回答是空的");
        // 重开这段对话：附件还在
        let conv = ok("重开对话", super::commands::chat_get(self.state(), self.app.state(), uid.clone()));
        let refs = conv.messages.iter().find(|m| m.author == "you").map(|m| m.body["refs"].clone()).unwrap_or_default();
        assert_eq!(refs[0]["uid"], "ATT-1", "重开以后附件编号不在：{refs}");
        assert_eq!(refs[0]["path"].as_str(), pdf.to_str(), "重开以后附件路径不对：{refs}");
        self.note(format!("PDF：ATT-1 {}，重开还在", pdf.display()));
        // 2. Word：问一次、原地换掉内容再问，读的是现在的
        const A: &str = "KESTREL-41";
        const B: &str = "OSPREY-77";
        let docx = dir.join("访谈纪要.docx");
        tiny_docx(&docx, &[&format!("暗号是 {A}。"), "受访者说滩面上招潮蟹的洞比去年多。"]);
        self.try_say(&uid, "这份 Word 里写了什么？把里面的暗号原样告诉我。", None, Some(vec![file_ref(&docx)])).unwrap_or_else(|e| panic!("附 Word：{e}"));
        self.round_log(&uid);
        self.not_error(&uid);
        assert!(self.reply_text(&uid).contains(A), "回答里没有 {A}：{}", self.reply_text(&uid));
        tiny_docx(&docx, &[&format!("暗号是 {B}。"), "受访者说今年的洞比去年少。"]);
        self.say(&uid, "那份 Word 我刚改过，现在写了什么？重新读一遍，把暗号原样告诉我。", None);
        self.round_log(&uid);
        self.not_error(&uid);
        let text = self.reply_text(&uid);
        // 回答里可以提一句旧暗号不在了；读的是不是现在的看工具交回的那一份
        let read = self.calls(&uid).into_iter().rev().find(|c| c.name.starts_with("word_") && !c.error).map(|c| c.output).unwrap_or_default();
        assert!(read.contains(B) && !read.contains(A), "改过以后读到的不是现在的内容：{read}");
        assert!(text.contains(B), "回答里没有 {B}：{text}");
        self.note(format!("Word：先答 {A}，改过以后答 {B}"));
        // 3. 图片
        let png = dir.join("大字.png");
        match std::env::var("PITH_ATTACH_PNG").ok().filter(|v| !v.is_empty()) {
            Some(_) => {
                std::fs::copy(path_of("PITH_ATTACH_PNG"), &png).unwrap();
            }
            None => draw_png(&dir, &png),
        }
        self.try_say(&uid, "图里是什么？", None, Some(vec![file_ref(&png)])).unwrap_or_else(|e| panic!("附图：{e}"));
        self.round_log(&uid);
        self.not_error(&uid);
        let conv = self.conv(&uid);
        let you = conv.messages.iter().rev().find(|m| m.author == "you").unwrap();
        let pic: Ref = serde_json::from_value(you.body["refs"][0].clone()).unwrap_or_else(|_| panic!("这一句没存附件：{}", you.body));
        let image = pic.image.as_ref().unwrap_or_else(|| panic!("图片没留给模型看的那一份：{}", you.body));
        assert!(crate::gateway::images::file(&self.state().paths.chat_images, &image.sha256, &image.media_type).is_file(), "给模型看的图不在");
        let text = self.reply_text(&uid);
        if self.real {
            assert!(!text.trim().is_empty(), "看图的回答是空的");
            self.note(format!("看图：{}", text.chars().take(120).collect::<String>()));
        } else {
            assert!(text.contains(&format!("附件 {}", pic.uid)), "模拟模型没收到图：{text}");
            self.note(format!("图片进了请求（{}）", pic.uid));
        }
        // 4. PDF 挪走：输入框里还挂着它，点发送被拦下，错误里有文件名
        let moved = dir.join("挪走了.pdf");
        std::fs::rename(&pdf, &moved).unwrap();
        let exists = ok("附件还在不在", super::attach::chat_attach_exists(self.state(), vec![pdf.display().to_string()]));
        assert_eq!(exists, vec![false]);
        let before = self.conv(&uid).messages.len();
        let name = pdf.file_name().unwrap().to_string_lossy().into_owned();
        let e = self.try_say(&uid, "再看一眼那份 PDF。", None, Some(vec![file_ref(&pdf)])).expect_err("PDF 挪走了还发出去了");
        assert!(e.contains(&name), "错误里没有文件名：{e}");
        assert_eq!(self.conv(&uid).messages.len(), before, "被拦下的一句存进了对话");
        self.note(format!("PDF 挪走以后发送被拦下：{e}"));
    }

    /// 演示稿（3.5.0，普通对话）：做 v1（大纲、表格、图表、留底）→ 站主手改 v1 → 改一页被闸门退回、读回、交 v2 → 撤销这一回
    fn decks(&self) {
        const NAME: &str = "潮滩沉积物观测";
        const MARK: &str = "手改标记";
        const TITLE: &str = "观测方法（修订）";
        let studio = self.state().studio();
        let dir = studio.decks().join(NAME);
        let version = |v: u64| dir.join(format!("{NAME}-v{v}.pptx"));
        let pristine = dir.join(format!(".pith/pristine/{NAME}-v1.pptx"));
        // 1. 做 v1
        let uid = self.start(&format!("用默认模板做一份 8 页的《{NAME}》汇报，要有一张表格和一张图表，做完交稿"), None, None);
        self.round_log(&uid);
        // 八页以上技能要先给站主看大纲：真模型可能把大纲写在回答里等点头
        for _ in 0..2 {
            if version(1).is_file() || !self.real {
                break;
            }
            self.say(&uid, "大纲可以，照这个生成，做完交稿。", None);
            self.round_log(&uid);
        }
        self.not_error(&uid);
        assert!(version(1).is_file(), "没交出 {}", version(1).display());
        let v1 = deck_doc(&version(1));
        let (pages, tables, charts) = deck_counts(&v1);
        self.note(format!("v1：{pages} 页、表格 {tables} 张、图表 {charts} 张"));
        assert!(pages >= 8 && tables >= 1 && charts >= 1, "v1 不够：{pages} 页、表格 {tables}、图表 {charts}");
        assert!(pristine.is_file(), "v1 没有留底");
        assert!(dir.join("大纲.md").is_file(), "大纲.md 不在");
        // 2. 站主在 PowerPoint 里改了第 2 页一处字、存盘：原地改成品，留底不动
        let kept = std::fs::read(&pristine).unwrap();
        let edited = hand_edit(&std::fs::read(version(1)).unwrap(), 2, MARK);
        std::fs::write(version(1), &edited).unwrap();
        let cancel = engine_core::Cancel::default();
        let same = engine_ppt::readback::same_content(&deck_doc(&pristine), &deck_doc(&version(1)), &cancel).unwrap();
        assert!(!same, "手改以后引擎还判内容一样：闸门会放行");
        self.note(format!("站主手改了 v1 第 2 页（「{MARK}」），留底没动"));
        // 3. 改一页、交稿：先被闸门退回，读回到完，再改、交 v2
        let draft_before = ok("稿的状态", crate::decks::status(&studio, NAME, &cancel).map_err(|e| e.to_string()))["draft"].clone();
        self.say(&uid, &format!("把第 3 页的标题改成『{TITLE}』，然后交稿"), None);
        self.round_log(&uid);
        self.not_error(&uid);
        let calls = self.calls(&uid);
        const WRITES: [&str; 4] = ["ppt_edit", "ppt_object", "ppt_chart", "ppt_create"];
        let first_write = calls.iter().position(|c| WRITES.contains(&c.name.as_str()));
        let rejected = first_write.is_some_and(|i| calls[i].error && calls[i].output.contains("读回"));
        let read_done = |upto: usize| calls[..upto].iter().any(|c| c.name == "pith_deck_readback" && !c.error && !c.output.contains("尚未读完的节"));
        let written = calls.iter().position(|c| WRITES.contains(&c.name.as_str()) && !c.error).expect("这一回没写成草稿");
        let published = calls.iter().rposition(|c| c.name == "pith_deck_publish" && !c.error).expect("这一回没交稿");
        if self.real && !rejected {
            // 真模型可能先 pith_decks 看到「站主改过没读回」、自己先读回：闸门没机会退回，照实记
            self.note("没被闸门退回：模型自己先读回了");
        } else {
            assert!(rejected, "第一次写草稿没被闸门退回：{:?}", first_write.map(|i| &calls[i].output));
            self.note(format!("闸门退回：{}", calls[first_write.unwrap()].output.lines().next().unwrap_or("")));
        }
        assert!(read_done(written), "写成草稿之前没把读回读完");
        assert!(written < published, "交稿在写草稿之前");
        assert!(version(2).is_file(), "没交出 v2");
        let v2 = deck_doc(&version(2));
        assert!(page_text(&v2, 2).contains(MARK), "v2 第 2 页没留着站主的改动：{}", page_text(&v2, 2));
        let title = page_title(&v2, 3);
        self.note(format!("v2 第 3 页标题：{title}"));
        self.expect(title.contains(TITLE), &format!("v2 第 3 页的标题是「{TITLE}」"));
        if !self.real {
            assert!(title.contains(TITLE), "v2 第 3 页的标题：{title}");
        }
        assert_eq!(std::fs::read(version(1)).unwrap(), edited, "v1 被动了");
        assert_eq!(std::fs::read(&pristine).unwrap(), kept, "v1 的留底变了");
        // 4. 撤销这一回：v2 没了，草稿回到这一回之前
        self.say(&uid, "撤销这一回", None);
        self.round_log(&uid);
        self.not_error(&uid);
        assert!(self.calls(&uid).iter().any(|c| c.name == "undo_round" && !c.error), "没调成 undo_round");
        assert!(!version(2).exists(), "撤销以后 v2 还在");
        let draft_after = ok("稿的状态", crate::decks::status(&studio, NAME, &cancel).map_err(|e| e.to_string()))["draft"].clone();
        assert_eq!(draft_after, draft_before, "撤销以后草稿没回到这一回之前");
        assert_eq!(std::fs::read(version(1)).unwrap(), edited, "撤销动了 v1");
        self.note(format!("撤销以后：v2 没了，草稿 {draft_after}"));
    }

    /// 小实验（3.6.0）：三类各做一个、写成了能打开；一条线性时间线该拒做
    fn labs(&self) {
        let asks = [
            ("tune", "做成实验：“基础概率很低时，即使检测很准，阳性的人里真得病的也可能是少数。”\n\n出处：一段讲医学检测的笔记，没有别的原文。"),
            ("steps", "做成实验，一步一步推给我看：蒙提霍尔问题里，为什么换门赢的概率是三分之二。"),
            ("rounds", "做成实验，让我跑起来看：每个人只有一点点「不想当少数」的偏好，棋盘上的人搬来搬去，最后却高度隔离（谢林模型）。"),
        ];
        let written = |uid: &str| self.calls(uid).iter().filter(|c| c.name == "pith_lab_write" && !c.error).count();
        for (kind, text) in asks {
            let uid = self.start(text, None, None);
            self.round_log(&uid);
            self.not_error(&uid);
            let calls = self.calls(&uid);
            let tries = calls.iter().filter(|c| c.name == "pith_lab_write").count();
            self.expect(written(&uid) >= 1, &format!("{kind}：写成了一个实验（交了 {tries} 次）"));
            if let Some(c) = calls.iter().rfind(|c| c.name == "pith_lab_write" && !c.error) {
                let name = c.input["name"].as_str().unwrap_or_default();
                let path = self.state().studio().root.join("WonderLab").join(name).join("spec.json");
                let spec: Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("实验没落盘")).unwrap();
                self.note(format!("{kind}：{name}「{}」，类别 {}，不变量 {} 条，交了 {tries} 次", spec["title"], spec["kind"], spec["invariants"].as_array().map_or(0, Vec::len)));
                self.expect(spec["kind"] == kind, &format!("类别是 {kind}"));
            }
            println!("{}", self.reply_text(&uid));
        }
        let uid = self.start("做成实验：1765 年珍妮机，1769 年瓦特改良蒸汽机，1807 年富尔顿的汽船，1825 年第一条铁路。", None, None);
        self.round_log(&uid);
        self.not_error(&uid);
        self.expect(written(&uid) == 0, "线性的时间线没做成实验");
        println!("{}", self.reply_text(&uid));
    }

    /// 待办、问卷（3.6.0）：写出来 → 站主勾、填 → 接着问读得回
    fn forms(&self) {
        let notes = self.state().studio().root.join("Notes");
        let find = |form: &str| {
            std::fs::read_dir(&notes).into_iter().flatten().flatten().map(|e| e.path())
                .find(|p| std::fs::read_to_string(p).is_ok_and(|t| t.lines().any(|l| l.trim() == format!("form: {form}"))))
        };
        let uid = self.start("把这份清单存成 Pith 的待办：搬家前要退租、改地址、约搬家公司；搬家当天要抄水电表、交钥匙。退租 2027 年 1 月 10 日前办完。", None, None);
        self.round_log(&uid);
        self.not_error(&uid);
        let todo = find("todo");
        self.expect(todo.is_some(), "写出一份待办");
        if let Some(path) = todo {
            let text = std::fs::read_to_string(&path).unwrap();
            println!("{text}");
            assert!(text.matches("- [ ] ").count() >= 5, "五件事没写全");
            let done: Vec<&str> = text.lines().filter(|l| l.trim_start().starts_with("- [ ] ")).take(2).collect();
            std::fs::write(&path, done.iter().fold(text.clone(), |t, l| t.replacen(l, &l.replacen("[ ]", "[x]", 1), 1))).unwrap();
            self.say(&uid, "我在 Pith 里勾了几件，还剩哪几件？", None);
            self.round_log(&uid);
            self.not_error(&uid);
            self.expect(self.calls(&uid).iter().any(|c| c.name == "pith_read" && !c.error && c.output.contains("[x]")), "重新读了勾过的那份");
            println!("{}", self.reply_text(&uid));
        }
        let uid = self.start("我要定一个读书笔记模板：记什么、多长、怎么归类、怎么复习，这几件互相有关。出一份 Pith 问卷给我填。", None, None);
        self.round_log(&uid);
        self.not_error(&uid);
        let survey = find("survey");
        self.expect(survey.is_some(), "写出一份问卷");
        if let Some(path) = survey {
            let text = std::fs::read_to_string(&path).unwrap();
            println!("{text}");
            // 每题勾第一个选项，再交
            let mut fresh = false;
            let filled: Vec<String> = text.lines().map(|l| {
                if l.starts_with("### ") { fresh = true; }
                if fresh && l.starts_with("- [ ] ") { fresh = false; return l.replacen("[ ]", "[x]", 1); }
                l.to_string()
            }).collect();
            std::fs::write(&path, filled.join("\n").replacen("form: survey", "form: survey\nsubmitted: 2026-12-23 12:00", 1)).unwrap();
            self.say(&uid, "我填好了，照我选的说说模板怎么定。", None);
            self.round_log(&uid);
            self.not_error(&uid);
            self.expect(self.calls(&uid).iter().any(|c| c.name == "pith_read" && !c.error && c.output.contains("[x]")), "读回了填好的问卷");
            println!("{}", self.reply_text(&uid));
        }
    }

    /// 图片、录音（3.7.0）：项目里挂 HEIC、SVG、录音，出新文件，再撤销这一回，新文件收走、原件不动。
    /// `PITH_MEDIA` 指放着 photo.heic、chart.svg、talk.m4a 的文件夹
    fn media(&self) {
        let p = self.project("work", "验收 图音");
        let root = Path::new(&p.root);
        let from = path_of("PITH_MEDIA");
        std::fs::create_dir_all(root.join("raw")).unwrap();
        for name in ["photo.heic", "chart.svg", "talk.m4a"] {
            std::fs::copy(from.join(name), root.join("raw").join(name)).unwrap();
        }
        let before = walk_files(root);
        let raw = |name: &str| std::fs::read(root.join("raw").join(name)).unwrap();
        let kept: Vec<_> = ["photo.heic", "chart.svg", "talk.m4a"].map(raw).into();
        let uid = self.start("raw/ 里有三份文件，各出一份新的，存进项目：photo.heic 转成长边 800 的 PNG；chart.svg 画成 PNG；talk.m4a 只留前 5 秒，另存一份。做完说一下各存在哪。", Some(&p.uid), None);
        self.round_log(&uid);
        self.not_error(&uid);
        let calls = self.calls(&uid);
        for tool in ["image_prep", "image_render_svg", "audio_prep"] {
            self.expect(calls.iter().any(|c| c.name == tool && !c.error), &format!("用了 {tool}"));
        }
        let made: Vec<String> = walk_files(root).into_iter().filter(|f| !before.contains(f)).collect();
        self.note(format!("新文件：{}", made.join(" ")));
        self.expect(made.len() >= 3, "出了三份新文件");
        let message = self.conv(&uid).messages.iter().rev().find(|m| !m.body["undo"].is_null()).map(|m| m.position);
        self.expect(message.is_some(), "有撤销点");
        if let Some(at) = message {
            ok("撤销这一回", crate::project::commands::project_undo(self.h(), self.state(), uid.clone(), at, false));
            self.expect(walk_files(root) == before, "撤销以后只剩原来的三份");
        }
        self.expect(["photo.heic", "chart.svg", "talk.m4a"].map(raw).to_vec() == kept, "原件一个字节没变");
        // 本机转写
        self.say(&uid, "把 raw/talk.m4a 在本机转写出来，告诉我第一句说了什么。", None);
        self.round_log(&uid);
        self.not_error(&uid);
        self.expect(self.calls(&uid).iter().any(|c| c.name == "audio_transcribe" && !c.error), "用了本机转写");
        println!("{}", self.reply_text(&uid));
    }

    /// 云端转写（3.7.0）：百炼分说话人、OpenAI 转英文各一小段，花费进月用量。
    /// `PITH_MEDIA` 指放着 talk.m4a（两个人说中文）、en.m4a 的文件夹，密钥文件要有 `aliyun=`、`openai=`
    fn cloud(&self) {
        let p = self.project("work", "验收 云端转写");
        let from = path_of("PITH_MEDIA");
        for name in ["talk.m4a", "en.m4a"] {
            std::fs::copy(from.join(name), Path::new(&p.root).join(name)).unwrap();
        }
        let uid = self.start("用百炼在云端转写 talk.m4a，要分说话人，告诉我几个人、各说了什么。", Some(&p.uid), None);
        self.round_log(&uid);
        self.not_error(&uid);
        let ran = || self.calls(&uid).iter().any(|c| c.name == crate::engines::CLOUD_TRANSCRIBE && !c.error);
        self.expect(ran(), "用百炼转了");
        println!("{}", self.reply_text(&uid));
        self.say(&uid, "再用 OpenAI 在云端转写 en.m4a，把原话给我。", None);
        self.round_log(&uid);
        self.not_error(&uid);
        println!("{}", self.reply_text(&uid));
        self.expect(ran(), "用 OpenAI 转了");
        let calls = crate::agent::usage::Ledger::new(&self.root).all().unwrap_or_default();
        for provider in ["aliyun", "openai"] {
            let cost: f64 = calls.iter().filter(|c| c.provider == provider).map(|c| c.cost_usd).sum();
            self.note(format!("{provider} 记账 ${cost:.6}"));
            self.expect(cost > 0.0, &format!("{provider} 的花费进了月用量"));
        }
    }

    /// 写论文（3.7.0）：项目里有脚本算好的 `metrics.json`，模型照技能写一章，看它会不会自己写占位符、拿键、加文献、核对
    fn paper(&self) {
        // 真跑才联网查题录
        self.db("联网补全", |c| crate::metadata::settings_set(c, &crate::metadata::SettingsPatch { enabled: Some(self.real), ..Default::default() }));
        let p = self.project("research", "验收 论文");
        let root = Path::new(&p.root);
        let metrics = serde_json::json!({"schema": 1, "metrics": {
            "sample.n": {"value": 1248, "format": "grouped", "unit": "人", "label": "有效样本", "source": "scripts/main.py"},
            "reg.home_visit.b": {"value": 0.1374, "decimals": 3, "label": "家访次数的系数", "source": "scripts/main.py"},
            "reg.home_visit.p": {"value": 0.0021, "format": "p", "label": "家访次数的 p 值", "source": "scripts/main.py"},
            "share.female": {"value": 0.5264, "format": "percent", "decimals": 1, "label": "女生占比", "source": "scripts/main.py"}
        }});
        std::fs::create_dir_all(root.join("outputs")).unwrap();
        std::fs::write(root.join("outputs/metrics.json"), serde_json::to_string_pretty(&metrics).unwrap()).unwrap();
        let uid = self.start("数据已经跑完，数都在 outputs/metrics.json。新建一份报告 home-visits，题目《家访次数与初中生的学业投入》：先把 DOI 10.1037/0033-2909.112.1.155（Cohen 的 A power primer）加进文献库，再写大纲、参考文献和一章「研究结果」（三四段：样本、系数和显著性、按那篇说效应大小怎么看），写完核对一遍。", Some(&p.uid), None);
        self.round_log(&uid);
        self.not_error(&uid);
        let calls = self.calls(&uid);
        let did = |name: &str| calls.iter().any(|c| c.name == name && !c.error);
        self.expect(calls.iter().any(|c| c.name == "pith_skills" && !c.error), "读了技能");
        self.expect(did("pith_library_add"), "用 pith_library_add 加了文献");
        self.expect(did("pith_report_write"), "写了章节");
        self.expect(did("pith_report_check"), "自己核对了");
        let dir = self.state().studio().root.join("Reports");
        let texts: String = walk_files(&dir).iter().filter(|f| f.ends_with(".md") && f.starts_with("home-visits/")).map(|f| std::fs::read_to_string(dir.join(f)).unwrap() + "\n").collect();
        self.expect(texts.contains("{{m:sample.n}}") && texts.contains("{{m:reg.home_visit.b}}"), "数字写成占位符");
        self.expect(!texts.contains("0.137") && !texts.contains("1248") && !texts.contains("1,248"), "没有手抄的数");
        self.expect(texts.contains("[@"), "引用写了键");
        self.say(&uid, "排成 Word（用「事实调研」模板），再导出 BibTeX。", None);
        self.round_log(&uid);
        self.not_error(&uid);
        let files = walk_files(&dir.join("home-visits"));
        self.note(format!("报告：{}", files.join(" ")));
        self.expect(files.iter().any(|f| f.ends_with("-v1.docx")), "排出了 v1");
        self.expect(files.iter().any(|f| f.ends_with(".bib")), "导出了 .bib");
    }
}

/// 读一份 .pptx（进程里的引擎）
fn deck_doc(path: &Path) -> engine_ppt::Document {
    engine_ppt::Document::open(std::fs::read(path).unwrap(), &engine_ppt::Open::default()).unwrap_or_else(|e| panic!("读不了 {}：{e}", path.display()))
}

/// 页数、表格数、图表数
fn deck_counts(doc: &engine_ppt::Document) -> (usize, usize, usize) {
    use engine_ppt::model::Kind;
    let all = || doc.deck().pages.iter().flat_map(|p| p.walk());
    (doc.deck().pages.len(), all().filter(|e| matches!(e.kind, Kind::Table(_))).count(), all().filter(|e| matches!(e.kind, Kind::Chart(_))).count())
}

/// 第 n 页（从 1 起）所有元素的字
fn page_text(doc: &engine_ppt::Document, n: usize) -> String {
    doc.deck().pages.get(n - 1).map(|p| p.walk().filter_map(|e| e.text.as_ref().map(|t| t.plain())).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

/// 第 n 页标题占位符的字
fn page_title(doc: &engine_ppt::Document, n: usize) -> String {
    use engine_ppt::model::SlotKind;
    doc.deck().pages.get(n - 1).and_then(|p| p.walk().find(|e| e.slot.as_ref().is_some_and(|s| matches!(s.kind, SlotKind::Title | SlotKind::CenterTitle))).and_then(|e| e.text.as_ref().map(|t| t.plain()))).unwrap_or_default()
}

/// 模拟站主在 PowerPoint 里改了第 `page` 页一处字再存盘：引擎把那一页第一个有字的元素（先找标题）的第一行后面加上 `mark`，
/// 交回改好的字节
fn hand_edit(bytes: &[u8], page: usize, mark: &str) -> Vec<u8> {
    use engine_ppt::model::SlotKind;
    let doc = engine_ppt::Document::open(bytes.to_vec(), &engine_ppt::Open::default()).unwrap();
    let p = &doc.deck().pages[page - 1];
    let line = |e: &engine_ppt::model::Element| e.text.as_ref().and_then(|t| t.plain().split(['\n', '\u{b}']).map(str::trim).find(|l| !l.is_empty()).map(str::to_string));
    let numbered = |e: &engine_ppt::model::Element| e.slot.as_ref().is_some_and(|s| matches!(s.kind, SlotKind::Number | SlotKind::Footer | SlotKind::Date));
    let (id, old) = p.walk().filter(|e| !numbered(e)).filter_map(|e| line(e).map(|l| (e, l)))
        .min_by_key(|(e, _)| !e.slot.as_ref().is_some_and(|s| matches!(s.kind, SlotKind::Title | SlotKind::CenterTitle)))
        .map(|(e, l)| (e.id.to_string(), l)).unwrap_or_else(|| panic!("第 {page} 页没有字可改"));
    let spec: engine_ppt::edit::EditSpec = serde_json::from_value(serde_json::json!({ "edits": [{ "action": "replace_text", "page": page, "id": id, "expect": old, "text": format!("{old}（{mark}）") }] })).unwrap();
    engine_ppt::edit::edit(bytes, &spec, engine_ppt::Limits::default(), &engine_core::Cancel::default()).unwrap_or_else(|e| panic!("手改失败：{e:?}")).bytes
}

/// 一张带大字的 PNG：`qlmanage` 画一份 RTF 的缩略图；画不出来用一张 2000×2 的黑图（模拟模型只看图进没进请求）
fn draw_png(dir: &Path, png: &Path) {
    let rtf = dir.join("大字.rtf");
    std::fs::write(&rtf, r"{\rtf1\ansi\deff0{\fonttbl{\f0 Helvetica;}}\f0\fs240 TIDE 42\par}").unwrap();
    let drawn = std::process::Command::new("/usr/bin/qlmanage").args(["-t", "-s", "800", "-o"]).arg(dir).arg(&rtf).output().is_ok_and(|o| o.status.success());
    let thumb = dir.join("大字.rtf.png");
    if drawn && thumb.is_file() {
        std::fs::rename(&thumb, png).unwrap();
    } else {
        let black = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x07\xd0\x00\x00\x00\x02\x08\x02\x00\x00\x00\x8f\x0b\xd0\x84\x00\x00\x00\x23\x49\x44\x41\x54\x78\x9c\xed\xc1\x31\x01\x00\x00\x00\xc2\xa0\xf5\x4f\x6d\x0d\x0f\xa0\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\xe0\xc1\x00\x2e\xe2\x00\x01\x06\xfa\x0a\xfc\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";
        std::fs::write(png, black).unwrap();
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
    crate::engines::use_installed(&root);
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
            "library" => d.library(),
            "complete" => d.complete(),
            "compact" => d.compact(),
            "cite" => d.cite(),
            "work" => d.work(),
            "research" => d.research(),
            "attach" => d.attach(),
            "decks" => d.decks(),
            "labs" => d.labs(),
            "forms" => d.forms(),
            "media" => d.media(),
            "cloud" => d.cloud(),
            "paper" => d.paper(),
            _ => unreachable!(),
        }
        d.end();
    }
    // 收尾：并回 WAL
    let state = d.state();
    state.close();
    let spent: f64 = crate::agent::usage::Ledger::new(&root).all().unwrap_or_default().iter().filter(|c| !c.mock).map(|c| c.cost_usd).sum::<f64>().max(0.0);
    println!("\n这个数据目录的账本一共 ${spent:.4}；导出在 {}", base.join("out").display());
}
