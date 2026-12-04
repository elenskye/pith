//! 联网（fresh，不联网：模拟的搜索和合成的网页「示例市」，或测试里自己给的网页）：搜、取回（engine-web 的 web_fetch）存快照分段、
//! 同一页不存两份、只取出现过的网址、接着读、重抓以后对回同一段、web_find 的命中带编号、文中的图、PDF、
//! 引用编号 [W12] 的页边注、存进知识库、选哪家的搜索、账本记成「联网」。

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use engine_web::engine_core::Cancel;
use engine_web::transport::{Request, Response};

use super::*;
use crate::agent::secret::ApiKey;
use crate::agent::usage::Prices;
use crate::concept::tests::library_with_books;
use crate::gateway::Provider;
use crate::gateway::catalog;
use crate::kb::cite::{self, Handle};

/// 测试里各接口上「最便宜的预设」（旧的几家用以前的小模型）
fn cheap(p: Provider) -> Option<catalog::Pick> {
    let id = match p {
        Provider::Anthropic => "anthropic/claude-haiku-5-5",
        Provider::Openai => "openai/gpt-6-luna",
        Provider::Google => "google/gemini-3.5-flash-lite",
        Provider::Vertex => "vertex/gemini-3.8-flash",
        Provider::Meta => "meta/muse-ember-1.0",
        _ => return None,
    };
    catalog::model(id).map(|m| m.settle(true, None))
}

fn searchers(p: Provider) -> Searchers {
    Searchers { chat: Some(p), own: cheap(p), slot: None, others: [Provider::Anthropic, Provider::Openai, Provider::Google, Provider::Vertex].into_iter().filter(|x| *x != p).filter_map(cheap).collect() }
}

fn setup<'a>(root: &'a Path, real: bool, provider: Provider, key: &'a dyn Fn(ApiKey) -> Option<String>) -> Setup<'a> {
    Setup { root, real, searchers: searchers(provider), key, vertex: None, budget_usd: 30.0, prices: Prices::default(), conversation: None, seen: Vec::new() }
}

const BULLETIN: &str = "https://fixture.example.invalid/stats/bulletin-2024.html";

#[test]
fn a_fetched_page_is_kept_cut_into_numbered_blocks_and_can_be_saved() {
    let (_dir, state, ..) = library_with_books("web-fetch");
    let none = |_: ApiKey| None;
    let web = kit(&setup(&state.paths.root, false, Provider::Anthropic, &none));
    let never = AtomicBool::new(false);
    let found = search(&web, "示例市 2024 年 失业率", 3, &never).unwrap();
    assert!(found.hits > 0 && found.text.contains("（模拟搜索）") && found.text.contains("web_fetch"), "{}", found.text);
    let url = found.text.split_whitespace().find(|w| w.starts_with("https://")).unwrap().to_string();
    // 搜到的网址算出现过
    assert!(web.seen.contains(&url));
    let page = fetch(&web, &state, &url, None, FetchArgs::default(), &never).unwrap();
    assert_eq!(fetch(&web, &state, &url, None, FetchArgs::default(), &never).unwrap(), page, "同样的内容只存一份");
    let (text, blocks) = state.with_db(|c| Ok((render(c, page, None)?, store::blocks(c, page)?))).unwrap();
    assert!(!blocks.is_empty() && text.contains(&format!("[W{}]", blocks.iter().find(|b| b.role == "body").unwrap().id)), "{text}");
    assert!(text.contains("只是材料"));
    // 每块有引擎的段落编号和位置
    assert!(blocks.iter().all(|b| b.key.as_deref().is_some_and(|k| k.len() >= 8) && b.label.contains("段")), "{:?}", blocks.iter().map(|b| (&b.key, &b.label)).collect::<Vec<_>>());
    // 快照在 数据目录/web/，不和事实调查的混在一起
    let p = state.with_db(|c| store::page(c, page)).unwrap().unwrap();
    assert!(snapshots(&state.paths.root).original(&p.sha256, &p.ext).unwrap().exists());
    assert!(!state.paths.root.join("research").join("sources").join(&p.sha256[..2]).exists());
    // 接着读：从某一块起
    let last = blocks.last().unwrap();
    let rest = state.with_db(|c| render(c, page, Some(last.id))).unwrap();
    assert!(rest.contains(&format!("[W{}]", last.id)) && !rest.contains(&format!("[W{}]", blocks[0].id)) || blocks.len() == 1);
    // 不是网址
    assert!(fetch(&web, &state, "file:///etc/hosts", None, FetchArgs::default(), &never).is_err());

    // 引用：页边注是那一块、网站、位置、取回的日子、网址；存进知识库以后知道存在哪
    let b = blocks.iter().find(|b| b.role == "body").unwrap();
    let w = Handle::W(b.id);
    let cites = state.with_db(|c| cite::cites(c, &[w])).unwrap();
    assert_eq!((cites[0].kind.as_str(), cites[0].text.as_str()), ("网页", b.text.as_str()));
    assert!(cites[0].loc.starts_with("fixture.example.invalid") && cites[0].loc.contains(&b.label) && cites[0].loc.contains("取于"), "{}", cites[0].loc);
    assert_eq!((cites[0].url.as_deref(), cites[0].web_page, cites[0].material.as_ref()), (Some(p.final_url.as_str()), Some(page), None));
    assert!(cite::with_sources(&format!("说法 [W{}]。", b.id), &cites).contains(&p.final_url));
    let kb = state.with_db(|c| crate::kb::store::kb_create(c, "随手存", "", "2026-11-26T10:00:00.000Z")).unwrap();
    let m = state.with_db(|c| crate::kb::store::save_web(c, page, &kb, None, "2026-11-26T10:00:00.000Z")).unwrap();
    assert_eq!((m.kind.as_str(), m.source_kind.as_deref()), ("web", Some("web_page")));
    assert_eq!(m.passages as usize, blocks.len(), "知识库里的块就是那一页的块");
    assert_eq!(state.with_db(|c| crate::kb::store::save_web(c, page, &kb, None, "2026-11-26T11:00:00.000Z")).unwrap().uid, m.uid, "再存只是照料");
    let cites = state.with_db(|c| cite::cites(c, &[w])).unwrap();
    assert_eq!(cites[0].material.as_deref(), Some(m.uid.as_str()));
    // 存进去以后按词找得到，知识库的页边注带着网址
    let f = crate::kb::retrieve::search(&state, &crate::local::LocalModels::new(crate::local::Mode::Off, "/nonexistent".into()), "失业率", &[kb], 3).unwrap();
    assert!(!f.hits.is_empty() && f.hits[0].source.url.as_deref() == Some(p.final_url.as_str()), "{:?}", f.hits.iter().map(|h| h.source.title.clone()).collect::<Vec<_>>());
}

#[test]
fn only_urls_that_came_up_in_the_conversation_are_fetched() {
    let (_dir, state, ..) = library_with_books("web-seen");
    let none = |_: ApiKey| None;
    let never = AtomicBool::new(false);
    let web = kit(&setup(&state.paths.root, false, Provider::Anthropic, &none));
    // 模型自己拼的网址：不取，说先搜或请站主贴
    let e = fetch(&web, &state, BULLETIN, None, FetchArgs::default(), &never).unwrap_err();
    assert!(e.contains("出现过") || e.contains("web_search"), "{e}");
    // 站主在对话里说过的：取
    let mut s = setup(&state.paths.root, false, Provider::Anthropic, &none);
    s.seen = vec![format!("看看这一页 {BULLETIN} 里说的失业率")];
    let web = kit(&s);
    assert!(fetch(&web, &state, BULLETIN, None, FetchArgs::default(), &never).is_ok());
    // 同一段对话：下一回造的工具也记得（站主的话、取回过的网页从库里重新记）
    let conv = state.with_db(|c| crate::chat::store::create(c, "问失业率", "pith", &[], None, None, "2026-11-30T10:00:00.000Z")).unwrap();
    state.with_db(|c| crate::chat::store::add_message(c, &conv, "you", &json!({ "text": format!("{BULLETIN} 这里的数对吗") }), "2026-11-30T10:00:00.000Z")).unwrap();
    let texts = state.with_db(|c| seen_texts(c, &conv)).unwrap();
    assert!(texts.iter().any(|t| t.contains(BULLETIN)));
    let mut s = setup(&state.paths.root, false, Provider::Anthropic, &none);
    s.conversation = Some(&conv);
    s.seen = texts;
    let web = kit(&s);
    assert!(fetch(&web, &state, BULLETIN, Some(&conv), FetchArgs::default(), &never).is_ok());
    let again = kit(&Setup { seen: Vec::new(), ..s });
    assert!(again.seen.contains(BULLETIN), "一段对话一份，进程里记着");
}

#[test]
fn a_refetched_page_keeps_the_numbers_of_unchanged_paragraphs() {
    let (_dir, state, ..) = library_with_books("web-refetch");
    let never = AtomicBool::new(false);
    let seen = || {
        let s = Arc::new(engine_web::SeenUrls::new());
        s.add(BULLETIN);
        s
    };
    let first = mock(&state.paths.root, seen(), Arc::new(net::Fixtures { round: 1 }));
    let a = fetch(&first, &state, BULLETIN, None, FetchArgs::default(), &never).unwrap();
    // 第二次调查时网页改了一个数：新的一页
    let second = mock(&state.paths.root, seen(), Arc::new(net::Fixtures { round: 2 }));
    let b = fetch(&second, &state, BULLETIN, None, FetchArgs { fresh: true, ..Default::default() }, &never).unwrap();
    assert_ne!(a, b);
    let (old, new) = state.with_db(|c| Ok((store::blocks(c, a)?, store::blocks(c, b)?))).unwrap();
    let same: Vec<&store::Block> = old.iter().filter(|o| new.iter().any(|n| n.key == o.key && n.text == o.text)).collect();
    let changed: Vec<&store::Block> = old.iter().filter(|o| !new.iter().any(|n| n.key == o.key)).collect();
    assert!(!same.is_empty() && !changed.is_empty(), "大部分段没变，改了数的那段编号变了");
    // 接着读：上一版的编号在新的一版里对回同一段；改了的那段对不上
    let to = state.with_db(|c| resume(c, b, Some(same[0].id))).unwrap().unwrap();
    let hit = new.iter().find(|n| n.id == to).unwrap();
    assert_eq!((hit.key.as_ref(), hit.text.as_str()), (same[0].key.as_ref(), same[0].text.as_str()));
    assert_eq!(state.with_db(|c| resume(c, b, Some(changed[0].id))).unwrap(), None);
    assert_eq!(state.with_db(|c| resume(c, b, None)).unwrap(), None);
}

#[test]
fn finding_in_a_page_gives_numbered_hits() {
    let (_dir, state, ..) = library_with_books("web-find");
    let never = AtomicBool::new(false);
    let s = Arc::new(engine_web::SeenUrls::new());
    s.add(BULLETIN);
    let web = mock(&state.paths.root, s, Arc::new(net::Fixtures { round: 1 }));
    // 没取回过：先取回、存起来，再找
    let (text, site) = find(&web, &state, BULLETIN, "调查失业率", None, 5, None, false, &never).unwrap();
    assert_eq!(site, "fixture.example.invalid");
    let page = state.with_db(|c| store::latest(c, BULLETIN)).unwrap().unwrap();
    let blocks = state.with_db(|c| store::blocks(c, page.id)).unwrap();
    let hit = blocks.iter().find(|b| b.text.contains("调查失业率")).unwrap();
    assert!(text.contains("找到") && text.contains(&format!("[W{}]", hit.id)) && text.contains("**调查失业率**"), "{text}");
    // 简繁、全角也认
    let (text, _) = find(&web, &state, BULLETIN, "調查失業率", None, 5, None, false, &never).unwrap();
    assert!(text.contains(&format!("[W{}]", hit.id)), "{text}");
    let (text, _) = find(&web, &state, BULLETIN, "这一句网页里没有啊", None, 5, None, false, &never).unwrap();
    assert!(text.contains("没找到"), "{text}");
}

/// 测试里自己给的网站：一篇带图的文章、图、一份 PDF
struct Site;

const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0,
    0, 0, 0, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn article() -> String {
    // 每段的结尾不一样：引擎按图前面的二十几个字找它在哪一段后面
    let para = |s: &str| format!("<p>这一段多写一些字，让正文够长，读正文的时候不会被当成导航或者页脚去掉：{s}</p>");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>示例市地铁四十年</title></head><body><article><h1>示例市地铁四十年</h1>{}{}<figure><img src=\"/fig/ridership.png\" alt=\"客流图\"><figcaption>图 1 示例市地铁日均客流（万人次）</figcaption></figure>{}<h2>客流</h2>{}{}</article></body></html>",
        para("示例市第一条地铁 1986 年开通。"),
        para("到 2024 年，全市一共 12 条线。"),
        para("日均客流在 2019 年最高，是 520 万人次。"),
        para("2024 年日均客流 498 万人次。"),
        para("票价从 2 元起。")
    )
}

impl engine_web::Transport for Site {
    fn resolve(&self, _: &str, _: u16) -> Result<Vec<std::net::IpAddr>, engine_web::Error> {
        Ok(vec![std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)])
    }

    fn send(&self, req: &Request, _: &Cancel) -> Result<Response, engine_web::Error> {
        Ok(match req.url.as_str() {
            "https://news.example.invalid/metro" => Response::with(200, "text/html; charset=utf-8", article()),
            "https://news.example.invalid/fig/ridership.png" => Response::with(200, "image/png", PNG.to_vec()),
            "https://news.example.invalid/report.pdf" => Response::with(200, "application/pdf", crate::research::fixtures::survey_pdf()),
            _ => Response::with(404, "text/html", "<html><body>404</body></html>"),
        })
    }

    fn simulated(&self) -> bool {
        true
    }
}

#[test]
fn pictures_in_an_article_are_kept_downloaded_when_read_and_shown_beside_the_citation() {
    let (_dir, state, ..) = library_with_books("web-images");
    let never = AtomicBool::new(false);
    let seen = Arc::new(engine_web::SeenUrls::new());
    seen.add_text("https://news.example.invalid/metro https://news.example.invalid/report.pdf");
    let web = mock(&state.paths.root, seen, Arc::new(Site));
    let page = fetch(&web, &state, "https://news.example.invalid/metro", None, FetchArgs::default(), &never).unwrap();
    let (blocks, images) = state.with_db(|c| Ok((store::blocks(c, page)?, store::images(c, page)?))).unwrap();
    assert_eq!(images.len(), 1);
    let im = &images[0];
    assert_eq!((im.url.as_str(), im.words().as_str(), im.sha256.as_ref()), ("https://news.example.invalid/fig/ridership.png", "图 1 示例市地铁日均客流（万人次）", None));
    let before = blocks.iter().find(|b| Some(b.id) == im.block_id).unwrap();
    assert!(before.text.contains("12 条线"), "图跟在它前面那一段后面：{}", before.text);
    assert!(blocks.iter().any(|b| b.label.contains("〈客流〉")), "{:?}", blocks.iter().map(|b| &b.label).collect::<Vec<_>>());
    // 给模型看：图的说明写在那一段后面；读到这几段才下载
    let shown = state.with_db(|c| shown(c, page, None)).unwrap();
    assert!(shown.text.contains("〔图：图 1 示例市地铁日均客流（万人次）〕"), "{}", shown.text);
    let got = fetch_images(&web, &state, &shown.blocks, &never).unwrap();
    assert_eq!(got.len(), 1);
    let saved = state.with_db(|c| store::image(c, im.id)).unwrap().unwrap();
    assert_eq!(saved.ext.as_deref(), Some("png"));
    // 能看图的模型拿得到；页边注里有，界面按编号取得到文件
    let pic = for_model(&web, &got[0], "news.example.invalid 的图").unwrap();
    assert_eq!(pic.media_type, "image/png");
    let cites = state.with_db(|c| cite::cites(c, &[Handle::W(before.id)])).unwrap();
    assert_eq!(cites[0].images.iter().map(|i| (i.id, i.caption.as_str())).collect::<Vec<_>>(), [(im.id, "图 1 示例市地铁日均客流（万人次）")]);
    let found = state.with_db(|c| Ok(crate::protocol::locate_web_image(c, &state.paths.root, &format!("/web-image/{}", im.id)))).unwrap().unwrap().unwrap();
    assert_eq!((std::fs::read(&found.path).unwrap(), found.mime), (PNG.to_vec(), "image/png"));
    assert!(state.with_db(|c| Ok(crate::protocol::locate(c, &state.paths.attachments, "/1").is_ok() || crate::protocol::locate_web_image(c, &state.paths.root, "/1").is_none())).unwrap());
    // PDF：引擎交回原件，按页分块
    let pdf = fetch(&web, &state, "https://news.example.invalid/report.pdf", None, FetchArgs::default(), &never).unwrap();
    let (p, blocks) = state.with_db(|c| Ok((store::page(c, pdf)?.unwrap(), store::blocks(c, pdf)?))).unwrap();
    assert_eq!(p.kind, "pdf");
    // 一页的 PDF 不写页码（几页的才按页分块，`pdf/tests.rs`）
    assert!(blocks.iter().any(|b| b.text.split_whitespace().collect::<String>().contains("15.8%")), "{:?}", blocks.iter().map(|b| &b.text).collect::<Vec<_>>());
}

#[test]
fn each_provider_uses_its_own_search_then_tavily_then_borrows_one() {
    let dir = crate::db::tests::temp_dir("web-kit");
    let all = |k: ApiKey| Some(format!("test-{}", k.label()));
    for (p, engine) in [(Provider::Anthropic, "Claude 网页搜索"), (Provider::Openai, "OpenAI 网页搜索"), (Provider::Google, "Google 搜索")] {
        let w = kit(&setup(&dir, true, p, &all));
        assert_eq!((w.engine.as_str(), w.note.is_none()), (engine, true), "{p:?}");
        assert!(w.claude, "有 Anthropic 的密钥：本机、Tavily 都没取到可以改用 Claude 网页抓取");
    }
    // DeepSeek 没有自带的：用 Tavily，不用说
    let w = kit(&setup(&dir, true, Provider::Deepseek, &all));
    assert_eq!((w.engine.as_str(), w.note.is_none()), ("Tavily", true));
    // 也没有 Tavily：借别家的，说一声
    let no_tavily = |k: ApiKey| (k == ApiKey::Openai).then(|| "test".to_string());
    let w = kit(&setup(&dir, true, Provider::Deepseek, &no_tavily));
    assert_eq!(w.engine, "OpenAI 网页搜索");
    assert!(w.note.as_deref().unwrap().contains("借用") && !w.claude);
    // Vertex 没登录：没有自带的；什么密钥都没有：搜不了，说去哪填
    let none = |_: ApiKey| None;
    let w = kit(&setup(&dir, true, Provider::Vertex, &none));
    assert!(w.search.is_none());
    let e = search(&w, "x", 3, &AtomicBool::new(false)).unwrap_err();
    assert!(e.contains("设置 › API 接口"), "{e}");
    // 1.3.4：新接口用自己的；DeepSeek 先用「联网搜索」预设的（Ember → Meta），说不用说
    let w = kit(&setup(&dir, true, Provider::Meta, &all));
    assert_eq!((w.engine.as_str(), w.note.is_none()), ("Meta 网页搜索", true));
    let mut s = setup(&dir, true, Provider::Deepseek, &all);
    s.searchers.slot = cheap(Provider::Meta);
    let w = kit(&s);
    assert_eq!((w.engine.as_str(), w.note.is_none()), ("Meta 网页搜索", true));
    assert_eq!(w.backup.as_ref().map(|b| b.1.as_str()), Some("Tavily"));
    // 阿里云、阶跃
    for (id, engine) in [("aliyun/qwen4-max", "阿里云联网搜索"), ("stepfun/step-5", "阶跃搜索")] {
        let m = catalog::model(id).unwrap();
        let mut s = setup(&dir, true, m.provider, &all);
        s.searchers.own = Some(m.settle(true, None));
        assert_eq!(kit(&s).engine, engine, "{id}");
    }
    // 种网址：不搜
    let mut s = setup(&dir, true, Provider::Anthropic, &all);
    s.searchers = Searchers::default();
    assert!(kit(&s).search.is_none());
}

#[test]
fn web_calls_are_booked_as_chat_web_on_the_conversation() {
    let dir = crate::db::tests::temp_dir("web-meter");
    let m = crate::research::meter::Meter::new(&dir, 30.0, Prices::default()).for_chat(Some("conv-1"));
    m.record(m.call("research_search", "anthropic", crate::agent::usage::KIND_SEARCH, "claude-haiku-5-5", Default::default(), 1, 0.01, false, None, None)).unwrap();
    let rows = m.ledger.all().unwrap();
    assert_eq!((rows[0].purpose.as_str(), rows[0].conversation.as_deref()), ("chat_web", Some("conv-1")));
    assert_eq!(crate::gateway::commands::purpose_label("chat_web"), "联网");
}

/// 自带的搜索这次搜不了（Google 免费层不给 Google 搜索）：借别家的再搜，说一声
#[test]
fn a_refused_native_search_falls_back_and_says_so() {
    struct Refused;
    impl research_engine::ports::Search for Refused {
        fn engine(&self) -> String {
            "google_search".into()
        }
        fn search(&self, _: &str, _: usize, _: &AtomicBool) -> Result<research_engine::ports::SearchReply, research_engine::ports::PortError> {
            Err(research_engine::ports::PortError::new(research_engine::ports::ErrorKind::Failed, "Gemini 调用太频繁或额度用完了"))
        }
    }
    let (_dir, state, ..) = library_with_books("web-backup");
    let none = |_: ApiKey| None;
    let mut web = kit(&setup(&state.paths.root, false, Provider::Google, &none));
    let mock = web.search.take().unwrap();
    web.search = Some(Box::new(Refused));
    web.engine = "Google 搜索".into();
    let never = AtomicBool::new(false);
    assert!(search(&web, "示例市", 3, &never).unwrap_err().contains("额度"), "没有可借的就照实报错");
    web.backup = Some((mock, "Claude 网页搜索".into()));
    let found = search(&web, "示例市", 3, &never).unwrap();
    assert!(found.hits > 0 && found.text.contains("（Claude 网页搜索）") && found.text.contains("Google 搜索 这次搜不了"), "{}", found.text);
}

/// 真的联网（不花钱：只本机抓、渲染，不用 Tavily、Claude）：`cargo test -p pith --lib real_pages -- --ignored --nocapture`
#[test]
#[ignore]
fn real_pages_fetch_render_and_find() {
    let (_dir, state, ..) = library_with_books("web-real");
    let none = |_: ApiKey| None;
    let never = AtomicBool::new(false);
    let mut s = setup(&state.paths.root, true, Provider::Deepseek, &none);
    s.seen = vec!["https://en.wikipedia.org/wiki/World_Bank https://crates.io/crates/serde".into()];
    let web = kit(&s);
    let page = fetch(&web, &state, "https://en.wikipedia.org/wiki/World_Bank", None, FetchArgs::default(), &never).unwrap();
    let (p, blocks, images, shown) = state.with_db(|c| Ok((store::page(c, page)?.unwrap(), store::blocks(c, page)?, store::images(c, page)?, shown(c, page, None)?))).unwrap();
    println!("维基百科：「{}」{} 块、{} 张图，前几块：{:?}", p.title, blocks.len(), images.len(), blocks.iter().take(4).map(|b| (&b.label, b.text.chars().take(30).collect::<String>())).collect::<Vec<_>>());
    assert!(blocks.len() > 50 && blocks.iter().all(|b| b.key.is_some()));
    let got = fetch_images(&web, &state, &shown.blocks, &never).unwrap();
    println!("读到的这一段旁边下了 {} 张图：{:?}", got.len(), got.iter().map(|i| (&i.ext, i.words())).collect::<Vec<_>>());
    let (found, _) = find(&web, &state, "https://en.wikipedia.org/wiki/World_Bank", "Bretton Woods", None, 3, None, false, &never).unwrap();
    println!("{found}");
    assert!(found.contains("[W"));
    // 只有脚本外壳的页：渲染后有正文
    let page = fetch(&web, &state, "https://crates.io/crates/serde", None, FetchArgs::default(), &never).unwrap();
    let (p, blocks) = state.with_db(|c| Ok((store::page(c, page)?.unwrap(), store::blocks(c, page)?))).unwrap();
    println!("crates.io：渲染过 {}，{} 块：{:?}", p.rendered, blocks.len(), blocks.iter().take(3).map(|b| b.text.chars().take(40).collect::<String>()).collect::<Vec<_>>());
    assert!(p.rendered && blocks.iter().any(|b| b.text.to_lowercase().contains("serializ")));
    // 读过的网页里的链接算出现过（维基百科这一页链到 IMF）；哪里都没出现过的不取
    assert!(web.seen.contains("https://en.wikipedia.org/wiki/International_Monetary_Fund"));
    let e = fetch(&web, &state, "https://en.wikipedia.org/wiki/Pith_made_up_page", None, FetchArgs::default(), &never).unwrap_err();
    println!("没出现过的网址：{e}");
}

#[test]
fn a_planted_url_is_refetched_into_the_same_material_and_keeps_unchanged_passages() {
    let (_dir, state, ..) = library_with_books("web-plant");
    let never = AtomicBool::new(false);
    let seen = || {
        let s = Arc::new(engine_web::SeenUrls::new());
        s.add(BULLETIN);
        s
    };
    let kb = state.with_db(|c| crate::kb::store::kb_create(c, "收网页", "", "2026-11-30T10:00:00Z")).unwrap();
    let first = mock(&state.paths.root, seen(), Arc::new(net::Fixtures { round: 1 }));
    let a = fetch(&first, &state, BULLETIN, None, FetchArgs { fresh: true, ..Default::default() }, &never).unwrap();
    let (m, updated) = state.with_db(|c| crate::kb::store::plant_web(c, a, &kb, "2026-11-30T10:00:00Z")).unwrap();
    assert!(!updated);
    assert_eq!((m.kind.as_str(), m.url.as_deref()), ("web", Some(BULLETIN)));
    let before = state.with_db(|c| crate::kb::passages::all(c, m.id)).unwrap();
    assert!(before.iter().all(|p| p.anchor.is_some()) && before.iter().any(|p| !p.loc.is_empty()));
    // 网页改了一个数、再种一次：同一份材料指向新的一版，没改的段 id 不变
    let second = mock(&state.paths.root, seen(), Arc::new(net::Fixtures { round: 2 }));
    let b = fetch(&second, &state, BULLETIN, None, FetchArgs { fresh: true, ..Default::default() }, &never).unwrap();
    assert_ne!(a, b);
    let (again, updated) = state.with_db(|c| crate::kb::store::plant_web(c, b, &kb, "2026-11-30T11:00:00Z")).unwrap();
    assert!(updated);
    assert_eq!((again.uid.as_str(), again.source_ref.as_deref()), (m.uid.as_str(), Some(b.to_string().as_str())));
    let after = state.with_db(|c| crate::kb::passages::all(c, m.id)).unwrap();
    let kept = before.iter().filter(|p| after.iter().any(|q| q.id == p.id && q.text == p.text)).count();
    assert!(kept > 0 && kept < before.len(), "没改的段留着 id，改了数的那段换了：{kept}/{}", before.len());
}

#[test]
fn listing_pages_are_told_to_the_model() {
    let (_dir, state, ..) = library_with_books("web-listing");
    let page = state
        .with_db(|c| {
            store::save(c, &store::NewPage { url: "https://news.example.invalid/list", final_url: "https://news.example.invalid/list", title: "新闻", sha256: "ab", ext: "html", kind: "html", fetched_at: "2026-11-30T10:00:00Z", listing: true, blocks: vec![store::NewBlock { role: "body".into(), text: "一条".into(), ..Default::default() }], ..Default::default() }, None)
        })
        .unwrap();
    let text = state.with_db(|c| render(c, page, None)).unwrap();
    assert!(text.contains("看着是列表页"), "{text}");
}

/// 子代理取网页只走本机：有付费的代取可用也不让引擎换它
#[test]
fn a_local_only_fetch_never_asks_a_paid_service() {
    let (_dir, state, ..) = library_with_books("web-local-only");
    let none = |_: ApiKey| None;
    let mut web = kit(&setup(&state.paths.root, false, Provider::Anthropic, &none));
    assert_eq!(via_of(&web, FetchArgs::default()), "local", "没有付费的服务：本来就只走本机");
    web.claude = true;
    assert_eq!(via_of(&web, FetchArgs::default()), "auto");
    assert_eq!(via_of(&web, FetchArgs { local: true, ..Default::default() }), "local");
    assert_eq!(via_of(&web, FetchArgs { local: true, fresh: true, render: true }), "local");
}
