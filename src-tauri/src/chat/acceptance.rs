//! 1.1.0 第 5 期的真实验收（默认忽略；联网、花钱，上限 $20）。
//!
//! 和 App 走同一条路：真模型（网关）、真的本机检索（两本真《国富论》在原文层里），
//! 工具环境是 App 用的 `ChatEnv`，回答照 App 的样子存进对话。数据目录用 `PITH_ACCEPT_DIR`（一个测试目录，不是正式的），
//! 打包版设 `PITH_DATA_DIR` 指过去就能在 App 里看这些对话。
//!
//! ```bash
//! PITH_LOCAL_MODELS=real PITH_LLM_DIR=<LLM 文件夹> PITH_API_KEY_FILE=<名字=密钥 的文件> PITH_ACCEPT_DIR=local/runs/1.1.0/data \
//! PITH_BOOK_EN=local/samples/books/en-penguin-skinner.epub PITH_BOOK_ZH=local/samples/books/zh-yang-jingnian-2011.epub \
//! PITH_ROUNDS=anthropic,openai,deepseek,google,chapter,followup [PITH_VERTEX_PROJECT=<项目 ID>] cargo test -p pith real_chat_acceptance -- --ignored --nocapture
//! ```
//! 每一轮打印：模型、怎么结束的、状态行、花了多少（含缓存命中）、引用编号对上了几个、回答。整个目录的账本超过 $20 就不发（网关的月上限）。

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use super::env::ChatEnv;
use super::run;
use super::store;
use crate::AppState;
use crate::agent::secret::ApiKey;
use crate::gateway::catalog;
use crate::gateway::http::{Credential, HttpModel};
use crate::gateway::meter::Meter;
use crate::harness::{self, Ctx, Event, Limits, prompt, tools::Toolbox};
use crate::kb::cite;

/// 验收的上限（这个目录的账本按月算）
const BUDGET: f64 = 20.0;

pub(super) fn path_of(var: &str) -> PathBuf {
    let p = PathBuf::from(std::env::var(var).unwrap_or_else(|_| panic!("要设 {var}")));
    if p.is_absolute() { p } else { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(p) }
}

/// 两本书在不在；不在就解析并补向量
pub(super) fn shelve(state: &AppState) {
    let have = state.with_db(|c| crate::concept::store::texts_list(c)).unwrap();
    if have.is_empty() {
        state
            .with_db(|c| {
                let (et, em) = crate::concept::commands::parse_epub(&std::fs::read(path_of("PITH_BOOK_EN")).unwrap())?;
                let en = crate::concept::commands::save_text(c, &state.paths.backups, &et, &em, None, None, "accept-en", None)?;
                let (zt, zm) = crate::concept::commands::parse_epub(&std::fs::read(path_of("PITH_BOOK_ZH")).unwrap())?;
                crate::concept::commands::save_text(c, &state.paths.backups, &zt, &zm, None, None, "accept-zh", Some(&en))?;
                Ok(())
            })
            .unwrap();
    }
    // 解析器换过版本的（第 5 期修了页码不能一直往下带）：从书重新解析，知识库里的那份跟着重抄
    for t in state.with_db(|c| crate::concept::store::texts_list(c)).unwrap() {
        if t.parser == concept_engine::text::PARSER_VERSION {
            continue;
        }
        let file = if t.language == "en" { "PITH_BOOK_EN" } else { "PITH_BOOK_ZH" };
        let (text, meta) = crate::concept::commands::parse_epub(&std::fs::read(path_of(file)).unwrap()).unwrap();
        let r = state.with_db(|c| crate::concept::reparse::apply(c, &state.paths.backups, &t.uid, &text, &meta, &t.source_sha256)).unwrap();
        println!("重新解析 {}（{} → {}）：{} 段", t.language, t.parser, concept_engine::text::PARSER_VERSION, r.paragraphs);
    }
    let started = std::time::Instant::now();
    let made = crate::kb::index::index_all(state, &state.local, &AtomicBool::new(false), &|_, _| {}).unwrap();
    if made > 0 {
        println!("补向量 {made} 块，{:.0} 秒", started.elapsed().as_secs_f32());
    }
    let m = state.local.model(crate::local::Svc::Embedding).unwrap().vec_tag();
    let n = state.with_db(|c| crate::kb::align::refine_all(c, &m, &crate::text::now_iso())).unwrap();
    if n > 0 {
        println!("用向量重新对齐：{n} 对");
    }
}

struct Round {
    name: &'static str,
    /// 对话用的模型（清单 id，思考照清单的默认）
    model: &'static str,
    question: &'static str,
    /// 接着哪一轮的对话问
    after: Option<&'static str>,
}

const ROUNDS: &[Round] = &[
    Round { name: "anthropic", model: "anthropic/claude-sonnet-5-5", question: "斯密为什么说分工受市场范围的限制？请用书里的原话说明，每个说法标出处。", after: None },
    Round { name: "followup", model: "anthropic/claude-sonnet-5-5", question: "那他为什么特别强调水运？", after: Some("anthropic") },
    Round { name: "openai", model: "openai/gpt-6.2-sol", question: "斯密的别针工厂例子是怎么讲的？他说分工提高效率有哪三个原因？引原文。", after: None },
    Round { name: "deepseek", model: "deepseek/deepseek-flash", question: "「看不见的手」在《国富论》里出现在哪里？原话怎么说，上下文在讲什么？", after: None },
    Round { name: "google", model: "google/gemini-3.8-flash", question: "斯密怎么区分生产性劳动和非生产性劳动？举书里的例子，标出处。", after: None },
    Round { name: "chapter", model: "anthropic/claude-sonnet-5-5", question: "把第一篇第三章整章读一遍，告诉我这一章的论证是怎么一步步展开的，每一步标出处。", after: None },
    Round { name: "longchapter", model: "anthropic/claude-sonnet-5-5", question: "把第四篇第二章整章读一遍，概括斯密反对限制进口的论证是怎么展开的，每一步标出处。", after: None },
    Round { name: "google_lite", model: "google/gemini-3.5-flash-lite", question: "斯密怎么区分生产性劳动和非生产性劳动？举书里的例子，标出处。", after: None },
    Round { name: "vertex", model: "vertex/gemini-3.8-flash", question: "斯密怎么区分生产性劳动和非生产性劳动？举书里的例子，标出处。", after: None },
    Round { name: "vertex_lite", model: "vertex/gemini-3.5-flash-lite", question: "斯密怎么区分生产性劳动和非生产性劳动？举书里的例子，标出处。", after: None },
];

/// 一回的结果
struct Asked {
    uid: String,
    cites: Vec<cite::Cite>,
    cost: f64,
}

/// 跑一回：和 App 一样（真模型、`ChatEnv`、页图读回来），回答照 App 的样子存进对话；打印状态行、花费、引用、回答
#[allow(clippy::too_many_arguments)]
fn ask(state: &AppState, root: &std::path::Path, keys: &str, model_id: &str, name: &str, question: &str, earlier: Option<String>) -> Asked {
    let key = |k: ApiKey| k.find_in(keys);
    // Vertex 的几轮：PITH_VERTEX_PROJECT（区域 PITH_VERTEX_LOCATION，空着是 global），认证用 gcloud 的 ADC
    let vertex = std::env::var("PITH_VERTEX_PROJECT").ok().filter(|p| !p.is_empty()).map(|project| crate::gateway::vertex::VertexConfig { project, location: std::env::var("PITH_VERTEX_LOCATION").unwrap_or_default() });
    let main = catalog::default_pick(model_id);
    let provider = main.model.provider;
    let credential = || match crate::gateway::keys::key_of(provider) {
        Some(which) => Credential::Key(key(which).unwrap_or_else(|| panic!("密钥文件里没有 {} 的", provider.label()))),
        None => Credential::Adc,
    };
    let model = HttpModel::new(main.model, credential(), vertex.as_ref()).unwrap();
    let uid = match earlier {
        Some(u) => u,
        None => state.with_db(|c| store::create(c, question, None, None, &crate::text::now_iso())).unwrap(),
    };
    let (conv, instructions) = state
        .with_db(|c| {
            let conv = store::get(c, &uid)?;
            let body = run::you_body(c, &state.paths.root, &conv, question, &crate::text::now_iso()[..10], None)?;
            store::add_message(c, &uid, "you", &body, &crate::text::now_iso())?;
            Ok((store::get(c, &uid)?, store::chat_prompt(c)?))
        })
        .unwrap();
    let meter = Meter::new(root, BUDGET);
    let cancel = AtomicBool::new(false);
    let env = ChatEnv {
        state,
        app: None,
        conversation: Some(uid.clone()),
        cancel: &cancel,
        backfill: Box::new(|| {}),
        make_web: Box::new(|_| {
            struct AccKeys(String);
            impl engine_web::engine_core::call::Keys for AccKeys {
                fn get(&self, name: &str) -> Option<engine_web::engine_core::call::Zeroizing<String>> {
                    let k = ApiKey::WEB.into_iter().chain([ApiKey::Deepseek]).find(|k| k.service() == name)?;
                    k.find_in(&self.0).map(engine_web::engine_core::call::Zeroizing::new)
                }
                fn contains(&self, name: &str) -> bool {
                    self.get(name).is_some()
                }
            }
            crate::web::kit(&crate::web::Setup {
                root,
                real: true,
                conversation: Some(&uid),
                seen: state.with_db(|c| crate::web::seen_texts(c, &uid)).unwrap_or_default(),
                keys: Some(std::sync::Arc::new(AccKeys(keys.to_string()))),
                approve: None,
                any_url: false,
            })
        }),
        web: std::sync::OnceLock::new(),
        silent_web: std::sync::OnceLock::new(),
        make_engine: Box::new(|| {
            let att = state.paths.clone();
            crate::engines::Caller {
                catalog: crate::engines::catalog(),
                resolve: Box::new(move |id: &str| state.with_db(|c| crate::engines::resolve(c, &att, &crate::engines::Scope::default(), id))),
                mathpix: Box::new(|| key(crate::agent::secret::ApiKey::Mathpix)),
                meter: Some(crate::gateway::port_meter::Meter::new(root, BUDGET)),
                images: state.paths.chat_images.clone(),
                ledger: crate::engines::ledger_of(root, true),
            }
        }),
        engine: std::sync::OnceLock::new(),
        project: None,
        files: None,
        gate: None,
        undo: None,
        pen: std::sync::Mutex::new(None),
        file_write: Default::default(),
        title: String::new(),
    };
    let sink = |e: Event| {
        if let Event::Step(s) = e {
            println!("    {} {}", s.agent, s.text);
        }
    };
    println!("\n== {name}（{}）：{question}", main.model.label);
    let started = std::time::Instant::now();
    let ctx = Ctx { model: &model, effort: main.effort, meter: &meter, conversation: Some(&uid), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let mut past = run::history(&conv);
    crate::gateway::images::hydrate(&mut past, &state.paths.chat_images);
    let o = harness::run(&ctx, &prompt::system(&instructions), &Toolbox::main(), past, "chat");
    let cites = state.with_db(|c| cite::cites(c, &cite::handles(&o.text))).unwrap();
    let unresolved = cite::handles(&o.text).len() - cites.len();
    let body = run::reply_body(&o, main.model.label, &cites);
    state.with_db(|c| store::add_message(c, &uid, "pith", &body, &crate::text::now_iso())).unwrap();
    println!(
        "  结束：{:?}{}；{:.0} 秒；${:.4}（输入 {}，输出 {}，缓存读 {}，缓存写 {}）；实际模型 {}",
        o.ending,
        o.note.as_ref().map(|n| format!("（{n}）")).unwrap_or_default(),
        started.elapsed().as_secs_f32(),
        o.cost_usd,
        o.tokens.input,
        o.tokens.output,
        o.tokens.cache_read,
        o.tokens.cache_write,
        o.model
    );
    println!("  引用：{} 个编号对上 {} 个，没对上 {unresolved} 个", cites.len() + unresolved, cites.len());
    for x in &cites {
        println!("    [{}] {} {} · {}", x.n, x.kind, x.src.chars().take(40).collect::<String>(), x.loc);
    }
    println!("  回答：\n{}\n", body["paragraphs"].as_array().unwrap().iter().filter_map(|p| p.as_str()).collect::<Vec<_>>().join("\n\n"));
    drop(env);
    Asked { uid, cites, cost: o.cost_usd }
}

#[test]
#[ignore]
fn real_chat_acceptance() {
    let root = path_of("PITH_ACCEPT_DIR");
    std::fs::create_dir_all(&root).unwrap();
    let state = AppState::init(crate::paths::DataPaths::new(root.clone()));
    assert!(state.startup_error().is_none(), "{:?}", state.startup_error());
    assert_eq!(state.local.mode(), crate::local::Mode::Real, "先设 PITH_LOCAL_MODELS=real");
    let keys = std::fs::read_to_string(path_of("PITH_API_KEY_FILE")).expect("要设 PITH_API_KEY_FILE");
    shelve(&state);
    let wanted: Vec<String> = std::env::var("PITH_ROUNDS").unwrap_or_else(|_| "anthropic".into()).split(',').map(|s| s.trim().to_string()).collect();
    let mut convs: Vec<(&str, String)> = Vec::new();
    let mut total = 0.0;
    for r in ROUNDS.iter().filter(|r| wanted.iter().any(|w| w == r.name)) {
        // 接着问：这一次跑过的那一轮，或者以前跑过、标题是那一轮问题的最近一段对话
        let earlier = r.after.and_then(|a| {
            convs.iter().find(|(n, _)| *n == a).map(|(_, u)| u.clone()).or_else(|| {
                let q = ROUNDS.iter().find(|x| x.name == a)?.question;
                state.with_db(|c| store::list(c)).ok()?.into_iter().find(|s| s.title == store::title_of(q)).map(|s| s.uid)
            })
        });
        let a = ask(&state, &root, &keys, r.model, r.name, r.question, earlier);
        total += a.cost;
        convs.push((r.name, a.uid));
    }
    let ledger = crate::agent::usage::Ledger::new(&root).all().unwrap();
    let month: f64 = ledger.iter().filter(|c| !c.mock).map(|c| c.cost_usd).sum();
    println!("这一次 ${total:.4}；这个目录的账本一共 ${month:.4}（{} 行）", ledger.len());
    for (n, u) in &convs {
        println!("对话 {n}：{u}");
    }
}

// ---------- 1.2.0 第 7 期：文献库的 PDF ----------

/// 1.2.0 的真实验收上限：这个目录的账本按月算
const PDF_BUDGET: f64 = 5.0;

/// 1.2.0 的几轮：问知识库里的 PDF（中英文、知网两栏、扫描件）、文献库里找、看页图、Mathpix
const PDF_ROUNDS: &[Round] = &[
    Round { name: "zh_trust", model: "anthropic/claude-sonnet-5-5", question: "原文里胡荣那篇讲社会信任和政治效能感的论文，社会信任是怎么影响政治效能感的？用论文里的原话说明，每个说法标出处。", after: None },
    Round { name: "zh_follow", model: "anthropic/claude-sonnet-5-5", question: "这篇用的是什么数据、什么方法？在第几页？", after: Some("zh_trust") },
    Round { name: "en_unemployed", model: "openai/gpt-6.2-sol", question: "In my knowledge base, the paper on whether the unemployed are less politically involved: what does it find about internal political efficacy? Quote the paper and cite pages.", after: None },
    Round { name: "zh_review", model: "deepseek/deepseek-flash", question: "李蓉蓉的《海外政治效能感研究述评》把政治效能感分成哪几种？各自怎么定义？引原文、标页码。", after: None },
    Round { name: "en_measure", model: "google/gemini-3.8-flash", question: "What survey items were originally used to measure the sense of political efficacy (Balch's paper on multiple indicators)? Quote and cite pages.", after: None },
    Round { name: "en_measure_lite", model: "google/gemini-3.5-flash-lite", question: "What survey items were originally used to measure the sense of political efficacy (Balch's paper on multiple indicators)? Quote and cite pages.", after: None },
    Round { name: "library_find", model: "deepseek/deepseek-flash", question: "我文献库里哪几篇 PDF 讲到了随机森林（random forests）？分别在第几页？", after: None },
    Round { name: "scan", model: "anthropic/claude-sonnet-5-5", question: "原文里那几份扫描版的 PDF（标题带「扫描」的）讲了什么？各挑一句原话、标页码。", after: None },
    Round { name: "page_image", model: "anthropic/claude-sonnet-5-5", question: "XGBoost 那篇论文里画树提升（tree ensemble）示意的那张图在第几页？看一下那一页的页图，说说图里画了什么。", after: None },
    Round { name: "page_image_gpt", model: "openai/gpt-6.2-sol", question: "Best Practices in Supervised Machine Learning 那篇里有一张讲交叉验证（cross-validation）的图，在第几页？看那一页的页图，说说图里画了什么。", after: None },
    Round { name: "mathpix", model: "anthropic/claude-sonnet-5-5", question: "文献库里「扫描：海外政治效能感研究述评（扫描一页）」那份扫描件，用 Mathpix 识别它那一页，把识别出来的前两段原样给我，和本机识别的比一比有什么不同。", after: None },
];

fn list_env(var: &str) -> Vec<PathBuf> {
    std::env::var(var).unwrap_or_default().split(',').map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from).collect()
}

/// 文献库：Zotero 副本导进来、另加几份扫描件（标题前面加「扫描：」）、后台读完并同步原文、补向量。做过的跳过
fn library(state: &AppState) {
    use crate::pdf::{index, store as pdfstore};
    let now = crate::text::now_iso;
    let empty = state.with_db(|c| c.query_row("SELECT COUNT(*) FROM items", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap() == 0;
    if empty {
        let src = path_of("ZOTERO_COPY_DIR");
        let home = std::env::var("HOME").unwrap_or_default();
        assert!(!src.starts_with(std::path::Path::new(&home).join("Zotero")), "不能直接读 ~/Zotero，请用副本");
        let t = std::time::Instant::now();
        state.with_db(|c| crate::import::zotero::run(c, &state.paths, &src, &crate::import::zotero::Options::default()).map(|_| ())).unwrap();
        println!("导入 Zotero 副本：{:.0} 秒", t.elapsed().as_secs_f32());
    }
    // 另加的 PDF（扫描件、副本里在回收站的知网论文）：一份一条文献，标题是文件名（扫描件前面加「扫描：」）；加过的跳过
    for path in list_env("PITH_EXTRA_PDFS") {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("PDF").to_string();
        let title = if stem.contains("扫描") { format!("扫描：{stem}") } else { stem };
        let have = state.with_db(|c| c.query_row("SELECT COUNT(*) FROM items WHERE title = ?1 AND deleted_at IS NULL", [&title], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap() > 0;
        if !have {
            state
                .with_db(|c| {
                    let item = crate::edit::item_create(c, "document", None)?;
                    let mut fields = std::collections::BTreeMap::new();
                    fields.insert("title".to_string(), title.clone());
                    crate::edit::item_update(c, item, &crate::edit::ItemPatch { fields, ..Default::default() })?;
                    crate::edit::attachment_add(c, &crate::studio::resolve(c, &state.paths.root), Some(item), &path).map(|_| ())
                })
                .unwrap();
            println!("加了 {title}");
        }
    }
    // 后台读字（和 App 的后台线程同一个 read_one），一份一份读完
    let ix = index::Indexer::default();
    let t = std::time::Instant::now();
    while let Some(todo) = state.with_db(|c| pdfstore::next(c)).unwrap() {
        match index::read_one(state, &state.paths, &ix, &todo) {
            Ok(_) => {}
            Err(e) => {
                println!("  读不了 {}：{e}", todo.title);
                state.with_db(|c| pdfstore::finish(c, &todo.sha256, "failed", Some(&e), &now())).unwrap();
            }
        }
    }
    let n = state.with_db(|c| pdfstore::counts(c)).unwrap();
    println!("PDF：{} 份（{} 读完、{} 要密码、{} 打不开），{} 页，本机识别 {} 页；这一次读了 {:.0} 秒", n.files, n.done, n.locked, n.failed, n.pages, n.ocr_pages, t.elapsed().as_secs_f32());
    for q in ["political efficacy", "政治效能感", "random forests", "社会信任", "交叉验证"] {
        let mut lq = crate::library::ListQuery::of(crate::library::Scope::All);
        lq.q = q.into();
        let rows = state.with_db(|c| crate::library::items_list(c, &lq)).unwrap();
        println!("文献库搜「{q}」：{} 条，{} 条带 PDF 的页", rows.len(), rows.iter().filter(|r| r.pdf_hit.is_some()).count());
    }
    crate::kb::layer::sync(state, &state.studio(), &AtomicBool::new(false)).unwrap();
    let started = std::time::Instant::now();
    let made = crate::kb::index::index_all(state, &state.local, &AtomicBool::new(false), &|_, _| {}).unwrap();
    if made > 0 {
        println!("补向量 {made} 块，{:.0} 秒", started.elapsed().as_secs_f32());
    }
    let ms = state.with_db(|c| crate::kb::store::materials(c)).unwrap();
    println!("原文：{} 份材料，{} 块", ms.len(), ms.iter().map(|m| m.passages).sum::<i64>());
}

/// 引用点开：PDF 的那一段在那一页上找得到框（和 App 的「在阅读器里打开」同一个函数）
fn check_marks(state: &AppState, cites: &[cite::Cite]) -> (usize, usize) {
    let mut lit = 0;
    let mut pdf = 0;
    for x in cites {
        let (Some(passage), Some(a), Some(page)) = (x.passage, x.attachment, x.pdf_page) else { continue };
        pdf += 1;
        let path = state.with_db(|c| crate::library::attachment_target(c, &crate::studio::resolve(c, &state.paths.root), a)).unwrap();
        let crate::library::Openable::File(path) = path else { continue };
        let text = state.with_db(|c| crate::kb::passages::get(c, passage)).unwrap().map(|p| p.text).unwrap_or_default();
        let doc = engine_pdf::Document::open(&path).unwrap();
        let m = crate::kb::pdf::passage_marks(&doc, a, page, &text);
        println!("    [{}] 附件 {a} 第 {page} 页：亮 {} 个框", x.n, m.rects.len());
        if !m.rects.is_empty() {
            lit += 1;
        }
    }
    (pdf, lit)
}

/// ```bash
/// PITH_LOCAL_MODELS=real PITH_LLM_DIR=<LLM 文件夹> PITH_API_KEY_FILE=<名字=密钥 的文件> PITH_ACCEPT_DIR=local/runs/1.2.0/data \
/// ZOTERO_COPY_DIR=~/ResearchLab-test/zotero-copy PITH_EXTRA_PDFS=<扫描件,扫描件> \
/// PITH_ROUNDS=zh_trust,zh_follow,… cargo test -p pith real_pdf_acceptance -- --ignored --nocapture
/// ```
/// `PITH_ROUNDS` 空着只建库（导入、读字、同步原文、补向量），不花钱
#[test]
#[ignore]
fn real_pdf_acceptance() {
    let root = path_of("PITH_ACCEPT_DIR");
    std::fs::create_dir_all(&root).unwrap();
    let state = AppState::init(crate::paths::DataPaths::new(root.clone()));
    assert!(state.startup_error().is_none(), "{:?}", state.startup_error());
    assert_eq!(state.local.mode(), crate::local::Mode::Real, "先设 PITH_LOCAL_MODELS=real");
    library(&state);
    let wanted: Vec<String> = std::env::var("PITH_ROUNDS").unwrap_or_default().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let keys = if wanted.is_empty() { String::new() } else { std::fs::read_to_string(path_of("PITH_API_KEY_FILE")).expect("要设 PITH_API_KEY_FILE") };
    let spent = || crate::agent::usage::Ledger::new(&root).all().unwrap().iter().filter(|c| !c.mock).map(|c| c.cost_usd).sum::<f64>();
    let mut convs: Vec<(&str, String)> = Vec::new();
    let mut total = 0.0;
    for r in PDF_ROUNDS.iter().filter(|r| wanted.iter().any(|w| w == r.name)) {
        assert!(spent() < PDF_BUDGET, "这个目录已经花了 ${:.2}，到 1.2.0 的上限了", spent());
        let earlier = r.after.and_then(|a| {
            convs.iter().find(|(n, _)| *n == a).map(|(_, u)| u.clone()).or_else(|| {
                let q = PDF_ROUNDS.iter().find(|x| x.name == a)?.question;
                state.with_db(|c| store::list(c)).ok()?.into_iter().find(|s| s.title == store::title_of(q)).map(|s| s.uid)
            })
        });
        let a = ask(&state, &root, &keys, r.model, r.name, r.question, earlier);
        let (pdf, lit) = check_marks(&state, &a.cites);
        println!("  PDF 的引用 {pdf} 个，点开亮得出那一段的 {lit} 个");
        total += a.cost;
        convs.push((r.name, a.uid));
    }
    println!("这一次 ${total:.4}；这个目录的账本一共 ${:.4}", spent());
    for (n, u) in &convs {
        println!("对话 {n}：{u}");
    }
}
