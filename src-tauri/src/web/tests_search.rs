//! 联网搜索与付费后备测试（不真联网、不花钱，全走模拟 `Transport`）：
//! 1. 选路：中文走 DeepSeek、英文走 Parallel、`academic` 走 OpenAlex；
//! 2. 快照进 `Sources/Web/search/` 与原文层，每条有 `[W..]` 编号，结果网址之后 `pith_web_fetch` 能取、重开也能从库里恢复；
//! 3. 真接口模式下无密钥照实报错、月上限不够不调、调用完记进 Pith 用量账（`chat_web`）；
//! 4. 真接口模式下 `pith_web_fetch` 走 `via: "auto"`，本机取不到时自动换 Parallel Extract 并记账；
//! 5. 对话层面：模拟模型调 `pith_web_search`，回答里的 `[W..]` 换成 `[n]`、证据账认得。

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use engine_web::engine_core::Cancel;
use engine_web::transport::{Request, Response};
use serde_json::json;

use super::search::{Kind, SearchArgs, search};
use super::*;
use crate::concept::tests::library_with_books;
use crate::kb::cite::{self, Handle};

fn mk_setup<'a>(root: &'a Path, real: bool, conversation: Option<&'a str>) -> Setup<'a> {
    Setup { root, real, conversation, seen: Vec::new(), keys: None, approve: None, any_url: false }
}

#[test]
fn routes_chinese_to_deepseek_english_to_parallel_and_academic_to_openalex() {
    let (_dir, state, ..) = library_with_books("web-search-route");
    let never = AtomicBool::new(false);
    let web = kit(&mk_setup(&state.paths.root, false, None));

    // 中文问题 → DeepSeek
    let zh = search(
        &web,
        &state,
        &SearchArgs { query: "2024年示例市国民经济统计公报".into(), kind: Kind::Web, ..Default::default() },
        None,
        &never,
    )
    .unwrap();
    assert_eq!(zh.source, "deepseek", "中文应走 DeepSeek: {}", zh.text);
    assert_eq!(zh.count, 3);
    assert_eq!(zh.blocks.len(), 3);
    assert!(zh.text.contains("DeepSeek") && zh.text.contains(&format!("[W{}]", zh.blocks[0])), "{}", zh.text);

    // 英文问题 → Parallel
    let en = search(
        &web,
        &state,
        &SearchArgs { query: "division of labor market extent empirical evidence".into(), kind: Kind::Web, ..Default::default() },
        None,
        &never,
    )
    .unwrap();
    assert_eq!(en.source, "parallel", "英文应走 Parallel: {}", en.text);
    assert_eq!(en.count, 3);
    assert!(en.text.contains("Parallel") && en.text.contains(&format!("[W{}]", en.blocks[0])), "{}", en.text);

    // 学术问题 → OpenAlex
    let ac = search(
        &web,
        &state,
        &SearchArgs { query: "division of labor firm boundaries".into(), kind: Kind::Academic, max_results: 2, ..Default::default() },
        None,
        &never,
    )
    .unwrap();
    assert_eq!(ac.source, "openalex", "academic 应走 OpenAlex: {}", ac.text);
    assert_eq!(ac.count, 2);
    assert!(ac.text.contains("OpenAlex") && ac.text.contains("DOI 10.1234/example.2024.001") && ac.text.contains("2024"), "{}", ac.text);
    assert!(ac.text.contains(&format!("[W{}]", ac.blocks[0])), "{}", ac.text);
}

#[test]
fn search_saves_snapshot_plants_into_kb_and_unlocks_web_fetch() {
    let (_dir, state, ..) = library_with_books("web-search-snap");
    let never = AtomicBool::new(false);
    let conv = state.with_db(|c| crate::chat::store::create(c, "搜公报", "2026-12-15T10:00:00.000Z")).unwrap();
    let web = kit(&mk_setup(&state.paths.root, false, Some(&conv)));

    let res = search(
        &web,
        &state,
        &SearchArgs { query: "示例市 2024 年 城镇调查失业率".into(), kind: Kind::Web, ..Default::default() },
        Some(&conv),
        &never,
    )
    .unwrap();
    let page_id = res.page.expect("有结果时存快照");
    let page = state.with_db(|c| store::page(c, page_id)).unwrap().unwrap();
    assert_eq!(page.kind, "search");
    assert_eq!(page.site, "deepseek");
    let rel = page.path.as_deref().expect("快照落在 Studio");
    assert!(rel.starts_with("Sources/Web/search/") && rel.ends_with(".md"), "{rel}");
    let abs = state.paths.studio().abs(rel).unwrap();
    assert!(std::fs::metadata(&abs).unwrap().permissions().readonly());

    // 原文层里查得到
    let local = crate::local::LocalModels::new(crate::local::Mode::Off, "/nonexistent".into());
    let found = crate::kb::retrieve::search(&state, &local, "城镇调查失业率", 5).unwrap();
    assert!(found.hits.iter().any(|h| h.source.title.contains("搜索")), "{:?}", found.hits.iter().map(|h| &h.source.title).collect::<Vec<_>>());
    assert!(found.hits.iter().all(|h| !h.source.url.as_deref().is_some_and(|u| u.starts_with("search://"))));

    // 页边注识别为「搜索结果」，链接指向那条结果的真实网址
    let first_w = Handle::W(res.blocks[0]);
    let cites = state.with_db(|c| cite::cites(c, &[first_w])).unwrap();
    assert_eq!(cites.len(), 1);
    assert_eq!(cites[0].kind, "搜索结果");
    assert!(cites[0].loc.contains("DeepSeek") && cites[0].loc.contains("第 1 条") && cites[0].loc.contains("搜于"), "{}", cites[0].loc);
    assert_eq!(cites[0].url.as_deref(), Some(res.urls[0].as_str()));

    // 结果里的网址已进 SeenUrls，web_fetch 可以直接取全文
    let fetched = fetch(&web, &state, &res.urls[0], Some(&conv), FetchArgs::default(), &never).unwrap();
    let fpage = state.with_db(|c| store::page(c, fetched)).unwrap().unwrap();
    assert_eq!(fpage.final_url, res.urls[0]);

    // 模拟重开 App：新对话工具通过 seen_texts 从搜索快照里恢复结果网址，仍能 web_fetch
    let restored = state.with_db(|c| seen_texts(c, &conv)).unwrap();
    assert!(restored.iter().any(|t| t.contains(&res.urls[1])), "重开后应记住搜索结果里的网址");
    let mut s = mk_setup(&state.paths.root, false, None);
    s.seen = restored;
    let fresh_web = kit(&s);
    assert!(fetch(&fresh_web, &state, &res.urls[1], Some(&conv), FetchArgs::default(), &never).is_ok());
}

#[test]
fn real_mode_missing_keys_reports_auth_error_without_panicking() {
    let (_dir, state, ..) = library_with_books("web-search-nokey");
    let never = AtomicBool::new(false);
    let web = mock_real(
        &state.paths.root,
        Arc::new(SeenUrls::new()),
        Arc::new(net::Fixtures { round: 1 }),
        Arc::new(NoKeys),
        None,
    );

    let err_en = search(&web, &state, &SearchArgs { query: "division of labor".into(), kind: Kind::Web, ..Default::default() }, None, &never).unwrap_err();
    assert!(err_en.contains("设置 › API 接口"), "缺密钥应指引去设置填: {err_en}");

    let err_ac = search(&web, &state, &SearchArgs { query: "division of labor".into(), kind: Kind::Academic, ..Default::default() }, None, &never).unwrap_err();
    assert!(err_ac.contains("设置 › API 接口"), "缺 OpenAlex 密钥应指引去设置填: {err_ac}");

    let calls = crate::agent::usage::Ledger::new(&state.paths.root).all().unwrap();
    assert!(calls.is_empty(), "没调成不应记账: {calls:?}");
}

#[test]
fn real_mode_respects_monthly_budget_and_records_usage() {
    struct CountingTransport {
        hits: Arc<AtomicUsize>,
        inner: net::Fixtures,
    }
    impl Transport for CountingTransport {
        fn send(&self, req: &Request, cancel: &Cancel) -> Result<Response, engine_web::Error> {
            self.hits.fetch_add(1, Ordering::SeqCst);
            self.inner.send(req, cancel)
        }
        fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, engine_web::Error> {
            self.inner.resolve(host, port)
        }
    }

    let (_dir, state, ..) = library_with_books("web-search-budget");
    let never = AtomicBool::new(false);
    let conv = state.with_db(|c| crate::chat::store::create(c, "计费测试", "2026-12-15T10:00:00.000Z")).unwrap();

    // 月上限设成最低档 $1.00，并先记一笔本月已花 $1.00：报价过不了月上限，不发请求、照实报错
    state.with_db(|c| crate::metadata::put_setting(c, crate::agent::BUDGET_KEY, Some("1"))).unwrap();
    crate::agent::usage::Ledger::new(&state.paths.root)
        .append(&crate::agent::usage::Call {
            at: crate::text::now_iso(),
            purpose: "chat".into(),
            provider: "anthropic".into(),
            kind: "model".into(),
            searches: 0,
            model: "claude-sonnet-5-5".into(),
            tokens: crate::agent::usage::Tokens::default(),
            cost_usd: 1.0,
            estimated: false,
            mock: false,
            note: None,
            request_id: None,
            conversation: None,
        })
        .unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let web = mock_real(
        &state.paths.root,
        Arc::new(SeenUrls::new()),
        Arc::new(CountingTransport { hits: hits.clone(), inner: net::Fixtures { round: 1 } }),
        Arc::new(MockKeys),
        None,
    );
    let err = search(&web, &state, &SearchArgs { query: "english economic policy".into(), kind: Kind::Web, ..Default::default() }, Some(&conv), &never).unwrap_err();
    assert!(err.contains("月度上限"), "应报月度上限: {err}");
    assert_eq!(hits.load(Ordering::SeqCst), 0, "超上限不能发请求");

    // 放开月上限到 $30：中文（DeepSeek）、英文（Parallel）、学术（OpenAlex）各搜一次，全记进用量账
    state.with_db(|c| crate::metadata::put_setting(c, crate::agent::BUDGET_KEY, Some("30"))).unwrap();
    // 工具这一次联网记了多少账：交回给回答和 delegate 的用量（`harness` 的 run_one 照这个数）
    let tally = crate::web::Tally::start();
    let zh = search(&web, &state, &SearchArgs { query: "示例市国民经济公报".into(), kind: Kind::Web, ..Default::default() }, Some(&conv), &never).unwrap();
    let inner = crate::web::Tally::start();
    let en = search(&web, &state, &SearchArgs { query: "english economic policy".into(), kind: Kind::Web, ..Default::default() }, Some(&conv), &never).unwrap();
    let en_usd = inner.finish();
    let ac = search(&web, &state, &SearchArgs { query: "division of labor".into(), kind: Kind::Academic, ..Default::default() }, Some(&conv), &never).unwrap();
    let billed = tally.finish();
    assert_eq!((zh.source.as_str(), en.source.as_str(), ac.source.as_str()), ("deepseek", "parallel", "openalex"));

    let calls = crate::agent::usage::Ledger::new(&state.paths.root).all().unwrap();
    let web_calls: Vec<_> = calls.iter().filter(|c| c.purpose == crate::agent::usage::PURPOSE_CHAT_WEB && !c.mock).collect();
    assert_eq!(web_calls.len(), 3, "三次搜索都应记进 usage.jsonl: {web_calls:?}");
    let sum: f64 = web_calls.iter().map(|c| c.cost_usd).sum();
    assert!(billed > 0.0 && (billed - sum).abs() < 1e-9, "{billed} vs {sum}");
    let parallel: f64 = web_calls.iter().filter(|c| c.provider == "parallel").map(|c| c.cost_usd).sum();
    assert!((en_usd - parallel).abs() < 1e-9, "套着数的里层只数自己那一段，外层照样算到");
    assert!(web_calls.iter().any(|c| c.provider == "deepseek" && c.cost_usd > 0.0 && c.conversation.as_deref() == Some(conv.as_str())));
    assert!(web_calls.iter().any(|c| c.provider == "parallel" && c.cost_usd > 0.0));
    assert!(web_calls.iter().any(|c| c.provider == "openalex" && c.cost_usd > 0.0));
}

#[test]
fn real_mode_web_fetch_falls_back_to_paid_extract_and_records_usage() {
    struct FallbackTransport;
    impl Transport for FallbackTransport {
        fn send(&self, req: &Request, cancel: &Cancel) -> Result<Response, engine_web::Error> {
            // 模拟站点对本机抓包返 403 挡住，让 engine-web 的 via=auto 自动换 Parallel Extract
            if req.url == "https://blocked.example.invalid/report" {
                return Ok(Response {
                    status: 403,
                    headers: vec![("content-type".into(), "text/html".into())],
                    body: b"<html><body>Access Denied</body></html>".to_vec(),
                    truncated: false,
                });
            }
            if req.url.ends_with("/robots.txt") {
                return Ok(Response {
                    status: 404,
                    headers: Vec::new(),
                    body: Vec::new(),
                    truncated: false,
                });
            }
            net::Fixtures { round: 1 }.send(req, cancel)
        }
        fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, engine_web::Error> {
            net::Fixtures { round: 1 }.resolve(host, port)
        }
    }

    let (_dir, state, ..) = library_with_books("web-fetch-fallback");
    let never = AtomicBool::new(false);
    let seen = Arc::new(SeenUrls::new());
    let target = "https://blocked.example.invalid/report";
    seen.add(target);
    let web = mock_real(&state.paths.root, seen, Arc::new(FallbackTransport), Arc::new(MockKeys), None);

    let page_id = fetch(&web, &state, target, None, FetchArgs::default(), &never).unwrap();
    let blocks = state.with_db(|c| store::blocks(c, page_id)).unwrap();
    assert!(blocks.iter().any(|b| b.text.contains("Extracted via Parallel")), "{blocks:?}");

    let calls = crate::agent::usage::Ledger::new(&state.paths.root).all().unwrap();
    assert!(
        calls.iter().any(|c| c.purpose == crate::agent::usage::PURPOSE_CHAT_WEB && c.provider == "parallel" && c.cost_usd > 0.0 && c.note.as_deref() == Some("web_fetch")),
        "付费后备应记进 Pith 用量账: {calls:?}"
    );
}

#[test]
fn chat_round_with_web_search_replaces_w_handles_and_records_evidence() {
    use crate::chat::{evidence, numbers::Turn, run, store as chat_store};
    use crate::gateway::{Message, Part, Role, catalog, meter::Meter, mock::{MockModel, Turn as MockTurn}};
    use crate::harness::{self, Ctx, Ending, Limits, prompt, tools::{Env, Toolbox}};

    struct SearchEnv {
        state: crate::AppState,
        web: Web,
        conv: String,
        cancel: AtomicBool,
    }
    // 和 App 里一样：Pith 自有工具经 `pith_tools::call`，联网的用这段对话的 kit
    impl Env for SearchEnv {
        fn pith(&self, name: &str, input: &serde_json::Value, _interactive: bool, _api_model: &str) -> Result<crate::pith_tools::Out, crate::pith_tools::ToolError> {
            let ctx = crate::pith_tools::Ctx { state: &self.state, client: crate::pith_tools::Client::pith(), origin: crate::pith_tools::Origin::Local, conversation: Some(&self.conv), host: Some(self), map: None, reader: false, stop: None };
            crate::pith_tools::call(name, input, &ctx)
        }
    }
    impl crate::pith_tools::Host for SearchEnv {
        fn web(&self) -> &Web {
            &self.web
        }
        fn cancel(&self) -> &AtomicBool {
            &self.cancel
        }
        fn resolve(&self, _raw: &str) -> Result<(std::path::PathBuf, Option<String>), crate::format::tools::ToolErr> {
            unreachable!()
        }
    }

    let (_dir, state, ..) = library_with_books("chat-web-search");
    let now = "2026-12-15T10:00:00.000Z";
    let conv = state.with_db(|c| chat_store::create(c, "联网搜失业率", now)).unwrap();
    state
        .with_db(|c| chat_store::add_message(c, &conv, "you", &json!({ "text": "查一下 2024 年示例市失业率", "sent": "查一下 2024 年示例市失业率" }), now))
        .unwrap();
    let web = kit(&mk_setup(&state.paths.root, false, Some(&conv)));
    let env = SearchEnv { state, web, conv: conv.clone(), cancel: AtomicBool::new(false) };

    // 模拟模型：第 1 轮调 pith_web_search，第 2 轮从工具结果里读出第一个 [W..] 编号并在回答里引用
    let spec = catalog::model("anthropic/claude-sonnet-5-5").unwrap();
    let model = MockModel::with_brain(
        spec,
        Box::new(|req| {
            let searched = req.messages.iter().rev().find_map(|m| {
                m.parts.iter().find_map(|p| match p {
                    Part::ToolResult { output, is_error: false, .. } if output.contains("[W") => Some(output.clone()),
                    _ => None,
                })
            });
            if let Some(out) = searched {
                let first = cite::leading(&out).into_iter().next().expect("搜索结果应带 [W..] 编号");
                MockTurn::text(format!("据 2024 年示例市公报，全年城镇调查失业率均值 4.6% [{first}]。"))
            } else {
                MockTurn::calls(vec![("pith_web_search", json!({ "query": "2024年示例市国民经济公报 失业率" }))])
            }
        }),
    );

    let meter = Meter::new(&env.state.paths.root, 30.0);
    let cancel = AtomicBool::new(false);
    let sink = |_: harness::Event| {};
    let history = vec![Message { role: Role::User, parts: vec![Part::Text { text: "查一下 2024 年示例市失业率".into() }] }];
    let ctx = Ctx { model: &model, effort: Some("medium"), meter: &meter, conversation: Some(&conv), env: &env, cancel: &cancel, sink: &sink, limits: Limits::default() };
    let o = harness::run(&ctx, &prompt::system(""), &Toolbox::main(), history, "chat");
    assert_eq!(o.ending, Ending::Done);
    assert!(o.steps.iter().any(|s| s.agent == "web" && s.text.contains("在网上搜") && s.text.contains("DeepSeek")), "{:?}", o.steps);

    let handles = cite::handles(&o.text);
    assert_eq!(handles.len(), 1, "回答里应引了一条 [W..]: {}", o.text);
    let Handle::W(block_id) = handles[0] else { panic!("应是 W 编号: {handles:?}") };

    // 照对话存回答的流程：[W..] 换成 [1]、页边注是「搜索结果」、证据账认得
    let (body, ev) = env
        .state
        .with_db(|c| {
            let mut turn = Turn::load(c, &conv, None)?;
            let cites = turn.cites(c, &o.text)?;
            let body = run::reply_body(&o, spec.label, &cites, &[]);
            let msg_id = run::save_reply(c, &conv, chat_store::ASSISTANT, None, &body, now)?;
            evidence::record_message(c, &conv, msg_id, &|_| false, now)?;
            Ok((body, evidence::list(c, &conv)?))
        })
        .unwrap();

    let para = body["paragraphs"][0].as_str().unwrap();
    assert!(para.contains("[1]") && !para.contains(&format!("[W{block_id}]")), "编号应换成 [1]: {para}");
    assert_eq!(body["cites"][0]["kind"], "搜索结果");
    assert_eq!(body["cites"][0]["n"], 1);
    assert!(body["cites"][0]["url"].as_str().is_some_and(|u| u.starts_with("https://")));
    let hit = ev.iter().find(|e| e.key == format!("W{block_id}")).expect("证据账应记下被引用的搜索结果");
    assert_eq!(hit.tool, "pith_web_search");
    assert!(hit.cited);
}

#[test]
fn chinese_search_falls_back_to_qianfan_and_records_usage() {
    struct DeepseekEmptyTransport;
    impl Transport for DeepseekEmptyTransport {
        fn send(&self, req: &Request, cancel: &Cancel) -> Result<Response, engine_web::Error> {
            if req.url == "https://api.deepseek.com/v1/tools/search" {
                return Ok(Response {
                    status: 200,
                    headers: vec![("content-type".into(), "application/json".into())],
                    body: br#"{"results":[]}"#.to_vec(),
                    truncated: false,
                });
            }
            net::Fixtures { round: 1 }.send(req, cancel)
        }
        fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, engine_web::Error> {
            net::Fixtures { round: 1 }.resolve(host, port)
        }
    }

    let (_dir, state, ..) = library_with_books("web-search-qianfan");
    let never = AtomicBool::new(false);
    let web = mock_real(&state.paths.root, Arc::new(SeenUrls::new()), Arc::new(DeepseekEmptyTransport), Arc::new(MockKeys), None);
    let res = search(&web, &state, &SearchArgs { query: "示例市最新统计数据".into(), kind: Kind::Web, ..Default::default() }, None, &never).unwrap();
    assert_eq!(res.source, "qianfan", "DeepSeek 空结果时应后备到千帆: {}", res.text);
    assert!(res.count > 0 && res.text.contains("百度千帆"), "{}", res.text);
    let calls = crate::agent::usage::Ledger::new(&state.paths.root).all().unwrap();
    assert!(calls.iter().any(|c| c.purpose == crate::agent::usage::PURPOSE_CHAT_WEB && c.provider == "qianfan" && c.cost_usd > 0.0), "{calls:?}");
}

#[test]
fn parallel_searches_reserve_budget_so_only_one_passes_when_remaining_covers_one() {
    use std::sync::Barrier;

    struct SlowTransport {
        entered: Arc<AtomicUsize>,
        inner: net::Fixtures,
    }
    impl Transport for SlowTransport {
        fn send(&self, req: &Request, cancel: &Cancel) -> Result<Response, engine_web::Error> {
            self.entered.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(80));
            self.inner.send(req, cancel)
        }
        fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, engine_web::Error> {
            self.inner.resolve(host, port)
        }
    }

    let (_dir, state, ..) = library_with_books("web-search-parallel-reserve");
    let never = AtomicBool::new(false);
    // 月上限 $1.00，已花 $0.9985 → 余量 $0.0015，只够 1 次 Parallel fast 搜索（$0.001），不够 2 次（$0.002）
    state.with_db(|c| crate::metadata::put_setting(c, crate::agent::BUDGET_KEY, Some("1"))).unwrap();
    crate::agent::usage::Ledger::new(&state.paths.root)
        .append(&crate::agent::usage::Call {
            at: crate::text::now_iso(),
            purpose: "chat".into(),
            provider: "anthropic".into(),
            kind: "model".into(),
            searches: 0,
            model: "claude-sonnet-5-5".into(),
            tokens: crate::agent::usage::Tokens::default(),
            cost_usd: 0.9985,
            estimated: false,
            mock: false,
            note: None,
            request_id: None,
            conversation: None,
        })
        .unwrap();

    let entered = Arc::new(AtomicUsize::new(0));
    let web = mock_real(
        &state.paths.root,
        Arc::new(SeenUrls::new()),
        Arc::new(SlowTransport { entered: entered.clone(), inner: net::Fixtures { round: 1 } }),
        Arc::new(MockKeys),
        None,
    );
    let barrier = Barrier::new(2);

    let (r1, r2) = std::thread::scope(|s| {
        let h1 = s.spawn(|| {
            barrier.wait();
            search(&web, &state, &SearchArgs { query: "division of labor query one".into(), kind: Kind::Web, ..Default::default() }, None, &never)
        });
        let h2 = s.spawn(|| {
            barrier.wait();
            search(&web, &state, &SearchArgs { query: "division of labor query two".into(), kind: Kind::Web, ..Default::default() }, None, &never)
        });
        (h1.join().unwrap(), h2.join().unwrap())
    });

    let ok_count = usize::from(r1.is_ok()) + usize::from(r2.is_ok());
    let err_msg = r1.err().or_else(|| r2.err()).expect("另一路应被月度上限拦住");
    assert_eq!(ok_count, 1, "余量只够 1 次时并行 2 次只能放行 1 次");
    assert!(err_msg.contains("月度上限"), "被挡一路应报月度上限: {err_msg}");
    assert_eq!(entered.load(Ordering::SeqCst), 1, "只能发出 1 次网络请求");
}

#[test]
fn worst_case_budget_counts_pricier_fallback_services() {
    struct OnlyKeys(&'static [&'static str]);
    impl Keys for OnlyKeys {
        fn get(&self, name: &str) -> Option<Zeroizing<String>> {
            self.contains(name).then(|| Zeroizing::new(format!("mock-{name}-key")))
        }
        fn contains(&self, name: &str) -> bool {
            self.0.contains(&name)
        }
    }

    let (_dir, state, ..) = library_with_books("web-search-worst-fallback");
    let never = AtomicBool::new(false);
    // 月上限 $1.00，已花 $0.998 → 余量 $0.002：够 DeepSeek ($0.00075)，不够千帆 ($0.005)
    state.with_db(|c| crate::metadata::put_setting(c, crate::agent::BUDGET_KEY, Some("1"))).unwrap();
    crate::agent::usage::Ledger::new(&state.paths.root)
        .append(&crate::agent::usage::Call {
            at: crate::text::now_iso(),
            purpose: "chat".into(),
            provider: "anthropic".into(),
            kind: "model".into(),
            searches: 0,
            model: "claude-sonnet-5-5".into(),
            tokens: crate::agent::usage::Tokens::default(),
            cost_usd: 0.998,
            estimated: false,
            mock: false,
            note: None,
            request_id: None,
            conversation: None,
        })
        .unwrap();

    // 交了 DeepSeek + 千帆密钥：中文 auto 搜索按最坏情况（千帆 $0.005）占额，余量 $0.002 放不过
    let web_both = mock_real(
        &state.paths.root,
        Arc::new(SeenUrls::new()),
        Arc::new(net::Fixtures { round: 1 }),
        Arc::new(OnlyKeys(&["deepseek", "qianfan"])),
        None,
    );
    let err = search(&web_both, &state, &SearchArgs { query: "示例市国民经济公报".into(), kind: Kind::Web, ..Default::default() }, None, &never).unwrap_err();
    assert!(err.contains("月度上限"), "有千帆后备时应按更贵的千帆占额被拦: {err}");

    // 只交 DeepSeek 密钥（无千帆后备）：按 $0.00075 占额，余量 $0.002 放行
    let web_ds_only = mock_real(
        &state.paths.root,
        Arc::new(SeenUrls::new()),
        Arc::new(net::Fixtures { round: 1 }),
        Arc::new(OnlyKeys(&["deepseek"])),
        None,
    );
    let ok = search(&web_ds_only, &state, &SearchArgs { query: "示例市国民经济公报".into(), kind: Kind::Web, ..Default::default() }, None, &never).unwrap();
    assert_eq!(ok.source, "deepseek");

    // web_fetch via=auto 同时交了 Parallel ($0.001) + DeepSeek ($0.00075)：最坏合计 $0.00175
    // 把余量压到 $0.0012（够 Parallel 单家，不够两家之和），call_metered 应报月度上限而不是放行付费后备
    let (_dir2, state2, ..) = library_with_books("web-fetch-worst-fallback");
    state2.with_db(|c| crate::metadata::put_setting(c, crate::agent::BUDGET_KEY, Some("1"))).unwrap();
    crate::agent::usage::Ledger::new(&state2.paths.root)
        .append(&crate::agent::usage::Call {
            at: crate::text::now_iso(),
            purpose: "chat".into(),
            provider: "anthropic".into(),
            kind: "model".into(),
            searches: 0,
            model: "claude-sonnet-5-5".into(),
            tokens: crate::agent::usage::Tokens::default(),
            cost_usd: 0.9988,
            estimated: false,
            mock: false,
            note: None,
            request_id: None,
            conversation: None,
        })
        .unwrap();
    let seen2 = Arc::new(SeenUrls::new());
    let target = "https://fixture.example.invalid/stats/bulletin-2024.html";
    seen2.add(target);
    let web_fetch_both = mock_real(
        &state2.paths.root,
        seen2.clone(),
        Arc::new(net::Fixtures { round: 1 }),
        Arc::new(OnlyKeys(&["parallel", "deepseek"])),
        None,
    );
    let args = json!({ "url": target, "max_chars": 500, "via": "auto" });
    // 直接给工具包传密钥，覆盖引擎的两条自动提取路线。App 只在爬站时交 Tavily。
    use engine_web::engine_core::call::{Ctx, Prices};
    use std::sync::Mutex;
    let prices = Prices::new();
    let host = Host { web: &web_fetch_both, key_error: Mutex::new(None), what: "联网取页", tool: "web_fetch", cancel: &never };
    let batch = json!({ "urls": [target, target], "via": "auto" });
    net::linked(&never, |c| {
        for (keys, expected) in [
            (OnlyKeys(&["parallel", "deepseek"]), 0.00175),
            (OnlyKeys(&["tavily", "parallel", "deepseek"]), 0.008),
        ] {
            let progress = |_| {};
            let ctx = Ctx { cancel: c, keys: &keys, files: &host, approve: &host, prices: &prices, progress: &progress };
            let prepared = web_fetch_both.kit.prepare("web_fetch", &batch, &ctx).unwrap_or_else(|e| panic!("{}", e.message));
            let worst = super::metering::worst_usd(&web_fetch_both.kit, &prepared, &keys, &prices);
            assert!((worst - expected).abs() < 1e-9, "{worst}");
        }
    });
    let err = call_metered(&web_fetch_both, &state2, "web_fetch", &args, "联网取页", None, &never).unwrap_err();
    assert!(matches!(err, CallError::Budget(_)), "同时有 Parallel 与 DeepSeek 后备时应按两家之和 $0.00175 占额被挡: {err:?}");
    // 而外层 fetch() 被月上限挡住后会自动退回免费本机抓取并成功
    assert!(fetch(&web_fetch_both, &state2, target, None, FetchArgs::default(), &never).is_ok());

}

#[test]
fn a_web_approval_rechecks_an_expired_hold_before_sending() {
    for full in [true, false] {
        let (_dir, state, ..) = library_with_books("web-expired-card");
        let never = AtomicBool::new(false);
        let root = state.paths.root.clone();
        let ledger = crate::agent::usage::Ledger::new(&root);
        ledger.append(&crate::agent::usage::Call {
            at: crate::text::now_iso(), purpose: crate::agent::usage::PURPOSE_CHAT_WEB.into(),
            provider: "parallel".into(), kind: crate::agent::usage::KIND_SEARCH.into(), searches: 20,
            model: "parallel/search".into(), tokens: Default::default(), cost_usd: 20.0,
            estimated: false, mock: false, note: None, request_id: None, conversation: None,
        }).unwrap();
        let paths = state.paths.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let approvals = calls.clone();
        let approve: ApproveFn = Arc::new(move |_, _, _, _| {
            approvals.fetch_add(1, Ordering::SeqCst);
            let file = root.join("agent/usage-held.jsonl");
            let mut held: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
            held["at"] = json!(0);
            std::fs::write(&file, format!("{held}\n")).unwrap();
            let settings = crate::AppState::open_for_tools(paths.clone()).unwrap();
            settings.with_db(|c| crate::metadata::put_setting(c, crate::agent::BUDGET_KEY, Some(if full { "20" } else { "30" }))).unwrap();
            true
        });
        let web = mock_real(&state.paths.root, Arc::new(SeenUrls::new()), Arc::new(net::Fixtures { round: 1 }), Arc::new(MockKeys), Some(approve));
        let result = search(&web, &state, &SearchArgs { query: "english economic policy".into(), kind: Kind::Web, ..Default::default() }, None, &never);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        if full {
            assert!(result.unwrap_err().contains("月度上限"));
            assert_eq!(ledger.all().unwrap().len(), 1, "未发送、未记新账");
        } else {
            assert!(result.is_ok(), "{result:?}");
            assert_eq!(ledger.all().unwrap().len(), 2);
        }
    }
}

#[test]
fn parallel_confirmation_cards_are_serialized_without_overlapping() {
    use std::sync::Barrier;

    let (_dir, state, ..) = library_with_books("web-search-confirm-serial");
    let never = AtomicBool::new(false);
    state.with_db(|c| crate::metadata::put_setting(c, crate::agent::BUDGET_KEY, Some("30"))).unwrap();
    // 24 小时内联网已花 $20.0，命中花钱确认门槛
    crate::agent::usage::Ledger::new(&state.paths.root)
        .append(&crate::agent::usage::Call {
            at: crate::text::now_iso(),
            purpose: crate::agent::usage::PURPOSE_CHAT_WEB.into(),
            provider: "parallel".into(),
            kind: crate::agent::usage::KIND_SEARCH.into(),
            searches: 20,
            model: "parallel/search".into(),
            tokens: crate::agent::usage::Tokens::default(),
            cost_usd: 20.0,
            estimated: false,
            mock: false,
            note: None,
            request_id: None,
            conversation: None,
        })
        .unwrap();

    let active = Arc::new(AtomicUsize::new(0));
    let max_active = Arc::new(AtomicUsize::new(0));
    let calls = Arc::new(AtomicUsize::new(0));
    let a = active.clone();
    let m = max_active.clone();
    let c = calls.clone();
    let approve: ApproveFn = Arc::new(move |_, _, _, _| {
        c.fetch_add(1, Ordering::SeqCst);
        let cur = a.fetch_add(1, Ordering::SeqCst) + 1;
        m.fetch_max(cur, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(50));
        a.fetch_sub(1, Ordering::SeqCst);
        true
    });

    let web = mock_real(
        &state.paths.root,
        Arc::new(SeenUrls::new()),
        Arc::new(net::Fixtures { round: 1 }),
        Arc::new(MockKeys),
        Some(approve),
    );
    let barrier = Barrier::new(2);
    let (r1, r2) = std::thread::scope(|s| {
        let h1 = s.spawn(|| {
            barrier.wait();
            search(&web, &state, &SearchArgs { query: "parallel confirm one".into(), kind: Kind::Web, ..Default::default() }, None, &never)
        });
        let h2 = s.spawn(|| {
            barrier.wait();
            search(&web, &state, &SearchArgs { query: "parallel confirm two".into(), kind: Kind::Web, ..Default::default() }, None, &never)
        });
        (h1.join().unwrap(), h2.join().unwrap())
    });
    assert!(r1.is_ok() && r2.is_ok(), "{r1:?} {r2:?}");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(max_active.load(Ordering::SeqCst), 1, "并行弹花钱确认卡必须串行，不能重叠");
}

#[test]
fn web_fetch_falls_back_to_free_local_when_spend_confirmation_is_denied() {
    let (_dir, state, ..) = library_with_books("web-fetch-confirm-local");
    let never = AtomicBool::new(false);
    // 24 小时内联网已花 $20.0 → via: "auto" 命中确认门槛；无确认回调（等同拒绝）时应退回免费本机抓取
    crate::agent::usage::Ledger::new(&state.paths.root)
        .append(&crate::agent::usage::Call {
            at: crate::text::now_iso(),
            purpose: crate::agent::usage::PURPOSE_CHAT_WEB.into(),
            provider: "parallel".into(),
            kind: crate::agent::usage::KIND_SEARCH.into(),
            searches: 20,
            model: "parallel/search".into(),
            tokens: crate::agent::usage::Tokens::default(),
            cost_usd: 20.0,
            estimated: false,
            mock: false,
            note: None,
            request_id: None,
            conversation: None,
        })
        .unwrap();

    let seen = Arc::new(SeenUrls::new());
    let target = "https://fixture.example.invalid/stats/bulletin-2024.html";
    seen.add(target);
    let web = mock_real(&state.paths.root, seen, Arc::new(net::Fixtures { round: 1 }), Arc::new(MockKeys), None);
    let page_id = fetch(&web, &state, target, None, FetchArgs::default(), &never).unwrap();
    let page = state.with_db(|c| store::page(c, page_id)).unwrap().unwrap();
    assert_eq!(page.final_url, target);
}

#[test]
fn search_pseudo_url_never_leaks_through_from_shown_latest_or_find() {
    let (_dir, state, ..) = library_with_books("web-search-no-leak");
    let never = AtomicBool::new(false);
    let web = kit(&mk_setup(&state.paths.root, false, None));
    let res = search(&web, &state, &SearchArgs { query: "示例市国民经济公报".into(), kind: Kind::Web, ..Default::default() }, None, &never).unwrap();
    let page_id = res.page.unwrap();
    let page = state.with_db(|c| store::page(c, page_id)).unwrap().unwrap();
    assert!(page.final_url.starts_with("search://"));

    // 1. web_fetch(from = "W<搜索块>") 直接报错并指明传结果里的 http(s) 网址、不填 from
    let err = state.with_db(|c| block_page_for_fetch(c, res.blocks[0])).unwrap_err();
    assert!(err.contains("搜索结果") && err.contains("web_fetch") && err.contains("from"), "{err}");
    assert!(!err.contains("search://"), "{err}");

    // 2. web::shown 对搜索快照不输出 search:// 伪网址
    let rendered = state.with_db(|c| shown(c, page_id, None)).unwrap();
    assert!(!rendered.text.contains("search://"), "shown 不应露出 search://: {}", rendered.text);

    // 3. store::latest 排除 kind = 'search'
    assert_eq!(state.with_db(|c| store::latest(c, &page.final_url)).unwrap(), None);

    // 4. web::find 开头只认 http(s)
    let find_err = find(&web, &state, &page.final_url, "失业率", None, 5, None, &never).unwrap_err();
    assert!(find_err.contains("http(s)"), "{find_err}");
}

#[test]
fn search_snapshot_in_kb_is_one_chapter_and_context_reads_neighboring_results() {
    let (_dir, state, ..) = library_with_books("web-search-kb-chapter");
    let never = AtomicBool::new(false);
    let web = kit(&mk_setup(&state.paths.root, false, None));
    let res = search(&web, &state, &SearchArgs { query: "示例市国民经济公报".into(), kind: Kind::Web, ..Default::default() }, None, &never).unwrap();
    assert_eq!(res.count, 3, "应有 3 条结果");
    let page_id = res.page.unwrap();

    state
        .with_db(|c| {
            let uid = crate::kb::store::by_source(c, "web_page", &page_id.to_string())?.expect("搜索快照应已进原文层");
            let mat_id = crate::kb::store::material_id(c, &uid)?;
            let outline = crate::kb::passages::outline(c, mat_id)?;
            assert_eq!(outline.len(), 1, "3 条搜索结果在原文层应归入同一章，而不是按 URL 拆成 3 章: {outline:?}");
            assert_eq!(outline[0].label, "");
            assert_eq!(outline[0].count, 3);

            // pith_read_source(scope = "context") 读第 2 条结果时，能连同相邻的第 1 条和第 3 条一起读到
            let ps = crate::kb::passages::all(c, mat_id)?;
            assert_eq!(ps.len(), 3);
            let ctx = crate::kb::read::read_with_pages(
                c,
                &crate::kb::read::Req { passage: Some(ps[1].id), scope: "context".into(), around: 1, ..Default::default() },
                None,
            )?
            .0;
            assert!(ctx.contains(&format!("[P{}]", ps[0].id)) && ctx.contains(&format!("[P{}]", ps[1].id)) && ctx.contains(&format!("[P{}]", ps[2].id)), "{ctx}");

            // 页边注的真实结果网址照旧从 web_blocks.heading 取
            let cites = cite::cites(c, &[Handle::W(res.blocks[1])])?;
            assert_eq!(cites[0].url.as_deref(), Some(res.urls[1].as_str()));
            // 用原文层的 [P..] 引同一条：一样是「搜索结果」、带那一条的网址
            let by_p = cite::cites(c, &[Handle::P(ps[1].id)])?;
            assert_eq!((by_p[0].kind.as_str(), by_p[0].url.as_deref()), ("搜索结果", Some(res.urls[1].as_str())), "{by_p:?}");
            Ok(())
        })
        .unwrap();
}

#[test]
fn academic_doi_url_and_cross_conversation_reuse_survive_restart() {
    use crate::chat::{run, store as chat_store};
    use crate::gateway::{Message, Part, Role};

    let (_dir, state, ..) = library_with_books("web-search-restart-reuse");
    let never = AtomicBool::new(false);
    let now = "2026-12-15T10:00:00.000Z";
    let conv_a = state.with_db(|c| chat_store::create(c, "对话 A", now)).unwrap();
    let conv_b = state.with_db(|c| chat_store::create(c, "对话 B", now)).unwrap();

    // 1. 学术搜索：论文同时有 oa_url 和 doi_url 时，块文字里写上 doi_url，重开后两者都能恢复
    let web_a = kit(&mk_setup(&state.paths.root, false, Some(&conv_a)));
    let ac = search(&web_a, &state, &SearchArgs { query: "youth unemployment measurement".into(), kind: Kind::Academic, max_results: 2, ..Default::default() }, Some(&conv_a), &never).unwrap();
    let doi_url = "https://doi.org/10.1234/example.2024.001";
    let oa_url = "https://fixture.example.invalid/survey/youth-survey-2024.pdf";
    assert!(ac.text.contains(oa_url) && ac.text.contains(doi_url), "学术结果块文字应同时带 oa_url 与 doi_url: {}", ac.text);
    let seen_a = state.with_db(|c| seen_texts(c, &conv_a)).unwrap();
    assert!(seen_a.iter().any(|t| t.contains(oa_url)), "重开后应恢复 oa_url");
    assert!(seen_a.iter().any(|t| t.contains(doi_url)), "重开后应恢复 doi_url");

    // 2. 跨对话复用同一份搜索快照：对话 A 先搜，对话 B 同日同查询复用同一行 web_pages，
    //    对话 B 存下 transcript 后重开，照样认得结果网址、能直接 web_fetch
    let zh_a = search(&web_a, &state, &SearchArgs { query: "示例市国民经济公报".into(), kind: Kind::Web, ..Default::default() }, Some(&conv_a), &never).unwrap();
    let web_b = kit(&mk_setup(&state.paths.root, false, Some(&conv_b)));
    let zh_b = search(&web_b, &state, &SearchArgs { query: "示例市国民经济公报".into(), kind: Kind::Web, ..Default::default() }, Some(&conv_b), &never).unwrap();
    assert_eq!(zh_a.page, zh_b.page, "同日同结果应复用同一份搜索快照");

    let turns = vec![
        Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: "c1".into(), name: "web_search".into(), input: json!({ "query": "示例市国民经济公报" }), signature: None }] },
        Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "c1".into(), output: zh_b.text.clone(), is_error: false, loaded: Vec::new(), images: vec![] }] },
        Message { role: Role::Assistant, parts: vec![Part::Text { text: "已查到公报。".into() }] },
    ];
    let body = json!({ "paragraphs": ["已查到公报。"], "transcript": turns });
    state.with_db(|c| run::save_reply(c, &conv_b, chat_store::ASSISTANT, None, &body, now)).unwrap();

    // 模拟重启 App：用全新的 SeenUrls + seen_texts(conv_b)
    let restored_b = state.with_db(|c| seen_texts(c, &conv_b)).unwrap();
    assert!(restored_b.iter().any(|t| t.contains(&zh_b.urls[0])), "对话 B 重开后应恢复复用快照里的网址");
    let mut setup_b = mk_setup(&state.paths.root, false, None);
    setup_b.seen = restored_b;
    let fresh_b = kit(&setup_b);
    assert!(fetch(&fresh_b, &state, &zh_b.urls[0], Some(&conv_b), FetchArgs::default(), &never).is_ok());
}

#[test]
fn record_usage_skips_non_finite_or_negative_usd_and_keychain_denial_is_not_masked() {
    let (_dir, state, ..) = library_with_books("web-usage-and-key-err");
    let bad = [
        Usage { service: "parallel".into(), unit: "search_fast".into(), units: 1.0, usd: f64::NAN, estimated: false },
        Usage { service: "parallel".into(), unit: "search_fast".into(), units: 1.0, usd: f64::INFINITY, estimated: false },
        Usage { service: "parallel".into(), unit: "search_fast".into(), units: 1.0, usd: -0.5, estimated: false },
    ];
    record_usage(&state.paths.root, crate::agent::usage::PURPOSE_CHAT_WEB, "web_search", None, None, &bad);
    assert!(crate::agent::usage::Ledger::new(&state.paths.root).all().unwrap().is_empty(), "非有限或负数的 usd 不应写入账本");

    struct DeniedKeys;
    impl KeyStore for DeniedKeys {
        fn has(&self, name: &str) -> bool {
            matches!(name, "parallel" | "deepseek" | "qianfan" | "openalex")
        }
        fn load(&self, _: &str) -> Result<Option<Zeroizing<String>>, String> {
            Err("钥匙串没让读密钥：系统询问时输入登录密码、点「始终允许」".into())
        }
    }
    let never = AtomicBool::new(false);
    let web = mock_real(&state.paths.root, Arc::new(SeenUrls::new()), Arc::new(net::Fixtures { round: 1 }), Arc::new(DeniedKeys), None);
    let err = search(&web, &state, &SearchArgs { query: "division of labor".into(), kind: Kind::Web, ..Default::default() }, None, &never).unwrap_err();
    assert!(err.contains("钥匙串没让读密钥"), "钥匙串被拒应报钥匙串错误而不是没填: {err}");
    assert!(!err.contains("缺少"), "{err}");
}

/// 恢复了更早的库：搜索快照的文件还在、网页记录没了。扫原文时不当本机文件收，文件留在磁盘上
#[test]
fn an_orphan_search_snapshot_is_not_taken_as_a_local_file() {
    let (_dir, state, ..) = library_with_books("web-search-orphan");
    let never = AtomicBool::new(false);
    let web = kit(&mk_setup(&state.paths.root, false, None));
    let res = search(&web, &state, &SearchArgs { query: "示例市国民经济公报".into(), kind: Kind::Web, ..Default::default() }, None, &never).unwrap();
    let page_id = res.page.unwrap();
    let rel = state.with_db(|c| store::page(c, page_id)).unwrap().unwrap().path.unwrap();
    state
        .with_db(|c| {
            c.execute("DELETE FROM kb_materials WHERE source_kind = 'web_page' AND source_ref = ?1", [page_id.to_string()]).map_err(crate::common::err)?;
            c.execute("DELETE FROM web_pages WHERE id = ?1", [page_id]).map_err(crate::common::err)?;
            Ok(())
        })
        .unwrap();
    let studio = state.studio();
    crate::kb::layer::sync(&state, &studio, &never).unwrap();
    let taken: i64 = state.with_db(|c| c.query_row("SELECT COUNT(*) FROM kb_files WHERE copy_path = ?1", [&rel], |r| r.get(0)).map_err(crate::common::err)).unwrap();
    assert_eq!(taken, 0);
    assert!(studio.abs(&rel).unwrap().exists(), "文件留着");
}

#[test]
fn tavily_key_is_scoped_to_crawl_and_map_even_with_real_keys() {
    struct OnlyTavily;
    impl Keys for OnlyTavily {
        fn contains(&self, name: &str) -> bool { name == "tavily" }
        fn get(&self, name: &str) -> Option<Zeroizing<String>> {
            self.contains(name).then(|| Zeroizing::new("mock-tavily".into()))
        }
    }
    let (_dir, state, ..) = library_with_books("web-tavily-scope");
    let cancel = AtomicBool::new(false);
    let seen = Arc::new(SeenUrls::new());
    let url = "https://fixture.example.invalid/";
    seen.add(url);
    let web = mock_real(&state.paths.root, seen, Arc::new(net::Fixtures { round: 1 }), Arc::new(OnlyTavily), None);
    for tool in ["web_search", "web_fetch", "web_tavily", "web_paper", "web_crawl", "web_map"] {
        let host = Host { web: &web, key_error: Mutex::new(None), tool, what: tool, cancel: &cancel };
        let allowed = matches!(tool, "web_crawl" | "web_map");
        assert_eq!(host.contains("tavily"), allowed);
        assert_eq!(host.get("tavily").is_some(), allowed);
    }
    let error = search(&web, &state, &SearchArgs { query: "english economic policy".into(), ..Default::default() }, None, &cancel).unwrap_err();
    assert!(error.contains("密钥"), "{error}");
    let (mapped, _) = site::map(&web, &state, &json!({"url": url}), None, &cancel).unwrap();
    let target = mapped["urls"][0].as_str().unwrap();
    assert!(web.seen.contains(target));
    assert!(fetch(&web, &state, target, None, FetchArgs::default(), &cancel).is_ok());
    let (crawled, text) = site::crawl(&web, &state, &json!({"url": url}), None, &cancel).unwrap();
    assert_eq!(crawled["count"], 2);
    assert!(text.contains("[W"));
    let entries = crate::agent::usage::Ledger::new(&state.paths.root).all().unwrap();
    assert_eq!(entries.iter().filter(|c| c.provider == "tavily" && c.purpose == crate::agent::usage::PURPOSE_CHAT_WEB).count(), 2);
    assert!(entries.iter().any(|c| c.provider == "tavily" && (c.cost_usd - 0.016).abs() < 1e-9));
}

#[test]
fn new_web_tools_obey_budget_and_confirm_gate() {
    let (_dir, state, ..) = library_with_books("web-new-budget");
    let cancel = AtomicBool::new(false);
    let seen = Arc::new(SeenUrls::new());
    let url = "https://fixture.example.invalid/";
    seen.add(url);
    let web = mock_real(&state.paths.root, seen, Arc::new(net::Fixtures { round: 1 }), Arc::new(MockKeys), None);
    state.with_db(|c| crate::metadata::put_setting(c, crate::agent::BUDGET_KEY, Some("20"))).unwrap();
    let ledger = crate::agent::usage::Ledger::new(&state.paths.root);
    ledger.append(&crate::agent::usage::Call {
        at: crate::text::now_iso(), purpose: crate::agent::usage::PURPOSE_CHAT_WEB.into(), provider: "parallel".into(),
        kind: crate::agent::usage::KIND_SEARCH.into(), searches: 1, model: "parallel/search".into(),
        tokens: Default::default(), cost_usd: 20.0, estimated: false, mock: false, note: None, request_id: None, conversation: None,
    }).unwrap();
    let error = papers::pdf(&web, &state, &json!({"id": "W4390000001"}), None, &cancel).unwrap_err();
    assert!(error.contains("月度上限"), "{error}");
    state.with_db(|c| crate::metadata::put_setting(c, crate::agent::BUDGET_KEY, Some("30"))).unwrap();
    let error = site::crawl(&web, &state, &json!({"url": url}), None, &cancel).unwrap_err();
    assert!(error.contains("要站主确认"), "{error}");
    assert_eq!(ledger.all().unwrap().len(), 1);
}

#[test]
fn mapped_urls_are_restored_from_the_saved_tool_result() {
    use crate::chat::{run, store as chat_store};
    use crate::gateway::{Message, Part, Role};

    let (_dir, state, ..) = library_with_books("web-map-restart");
    let now = crate::text::now_iso();
    let conv = state.with_db(|c| chat_store::create(c, "列网址", &now)).unwrap();
    let mut setup = mk_setup(&state.paths.root, false, Some(&conv));
    let url = "https://fixture.example.invalid/";
    setup.seen.push(url.into());
    let web = kit(&setup);
    let (data, output) = site::map(&web, &state, &json!({"url": url}), Some(&conv), &AtomicBool::new(false)).unwrap();
    let target = data["urls"][0].as_str().unwrap();
    let turns = vec![
        Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: "map".into(), name: "pith_web_map".into(), input: json!({"url": url}), signature: None }] },
        Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "map".into(), output, is_error: false, loaded: Vec::new(), images: vec![] }] },
    ];
    let body = json!({"paragraphs": [], "transcript": turns});
    state.with_db(|c| run::save_reply(c, &conv, chat_store::ASSISTANT, None, &body, &now)).unwrap();

    let mut restored = mk_setup(&state.paths.root, false, None);
    restored.seen = state.with_db(|c| seen_texts(c, &conv)).unwrap();
    let reopened = kit(&restored);
    assert!(reopened.seen.contains(target));
    assert!(fetch(&reopened, &state, target, Some(&conv), FetchArgs::default(), &AtomicBool::new(false)).is_ok());
}
