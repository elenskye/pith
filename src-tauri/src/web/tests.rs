//! 联网（fresh，不联网：合成的网页「示例市」，或测试里自己给的网页）：取回（engine-web 的 web_fetch）存快照分段、
//! 同一页不存两份、只取出现过的网址、接着读、重抓以后对回同一段、web_find 的命中带编号、文中的图、PDF、
//! 引用编号 [W12] 的页边注、存进知识库。

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use engine_web::engine_core::Cancel;
use engine_web::transport::{Request, Response};

use super::*;
use crate::concept::tests::library_with_books;
use crate::kb::cite::{self, Handle};

fn setup(root: &Path, real: bool) -> Setup<'_> {
    Setup { root, real, conversation: None, seen: Vec::new(), keys: None, approve: None, any_url: false }
}

const BULLETIN: &str = "https://fixture.example.invalid/stats/bulletin-2024.html";

#[test]
fn a_fetched_page_is_kept_cut_into_numbered_blocks_and_can_be_saved() {
    let (_dir, state, ..) = library_with_books("web-fetch");
    let url = BULLETIN.to_string();
    let mut s = setup(&state.paths.root, false);
    s.seen = vec![url.clone()];
    let web = kit(&s);
    let never = AtomicBool::new(false);
    let page = fetch(&web, &state, &url, None, FetchArgs::default(), &never).unwrap();
    assert_eq!(fetch(&web, &state, &url, None, FetchArgs::default(), &never).unwrap(), page, "同样的内容只存一份");
    let (text, blocks) = state.with_db(|c| Ok((render(c, page, None)?, store::blocks(c, page)?))).unwrap();
    assert!(!blocks.is_empty() && text.contains(&format!("[W{}]", blocks.iter().find(|b| b.role == "body").unwrap().id)), "{text}");
    assert!(text.contains("只是材料"));
    // 每块有引擎的段落编号和位置
    assert!(blocks.iter().all(|b| b.key.as_deref().is_some_and(|k| k.len() >= 8) && b.label.contains("段")), "{:?}", blocks.iter().map(|b| (&b.key, &b.label)).collect::<Vec<_>>());
    // 原件在 Studio 的 Sources/Web/<主机名>/<标题>.html（只读），正文在数据目录的缓存
    let p = state.with_db(|c| store::page(c, page)).unwrap().unwrap();
    let rel = p.path.clone().unwrap();
    assert!(rel.starts_with("Sources/Web/fixture.example.invalid/") && rel.ends_with(".html"), "{rel}");
    let studio = state.paths.studio();
    let at = studio.abs(&rel).unwrap();
    assert!(std::fs::metadata(&at).unwrap().permissions().readonly());
    assert_eq!(p.size, Some(std::fs::metadata(&at).unwrap().len() as i64));
    assert!(snapshot::text_file(&state.paths.root, &p.sha256).unwrap().is_file());
    assert!(!state.paths.root.join("web").exists(), "数据目录里不再有 web/");
    // 站主在 Finder 里改名、挪走：按内容认回来
    let moved = studio.root.join("Sources/挪过的.html");
    std::fs::rename(&at, &moved).unwrap();
    assert_eq!(crate::sources::relocate(&state, &state.paths.root, &std::sync::atomic::AtomicBool::new(false)).unwrap().paths.len(), 1);
    assert!(moved.is_file());
    assert_eq!(state.with_db(|c| store::page(c, page)).unwrap().unwrap().path.as_deref(), Some("Sources/挪过的.html"));
    assert!(crate::sources::relocate(&state, &state.paths.root, &std::sync::atomic::AtomicBool::new(false)).unwrap().paths.is_empty(), "第二遍什么都不用找");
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
    assert_eq!((cites[0].url.as_deref(), cites[0].web_page, cites[0].material.as_ref()), (Some(p.final_url.as_str()), Some(page), cites[0].material.as_ref()));
    let m = state.with_db(|c| crate::kb::store::plant_web(c, page, "2026-11-26T10:00:00.000Z")).unwrap();
    assert_eq!((m.kind.as_str(), m.source_kind.as_deref()), ("web", Some("web_page")));
    assert_eq!(m.passages as usize, blocks.len(), "知识库里的块就是那一页的块");
    assert_eq!(state.with_db(|c| crate::kb::store::plant_web(c, page, "2026-11-26T11:00:00.000Z")).unwrap().uid, m.uid, "再存只是照料");
    let cites = state.with_db(|c| cite::cites(c, &[w])).unwrap();
    assert_eq!(cites[0].material.as_deref(), Some(m.uid.as_str()));
    // 存进去以后按词找得到，知识库的页边注带着网址
    let f = crate::kb::retrieve::search(&state, &crate::local::LocalModels::new(crate::local::Mode::Off, "/nonexistent".into()), "失业率", 3).unwrap();
    assert!(!f.hits.is_empty() && f.hits[0].source.url.as_deref() == Some(p.final_url.as_str()), "{:?}", f.hits.iter().map(|h| h.source.title.clone()).collect::<Vec<_>>());
}

#[test]
fn only_urls_that_came_up_in_the_conversation_are_fetched() {
    let (_dir, state, ..) = library_with_books("web-seen");
    let never = AtomicBool::new(false);
    let web = kit(&setup(&state.paths.root, false));
    // 模型自己拼的网址：不取
    let e = fetch(&web, &state, BULLETIN, None, FetchArgs::default(), &never).unwrap_err();
    assert!(e.contains("出现过"), "{e}");
    // 站主在对话里说过的：取
    let mut s = setup(&state.paths.root, false);
    s.seen = vec![format!("看看这一页 {BULLETIN} 里说的失业率")];
    let web = kit(&s);
    assert!(fetch(&web, &state, BULLETIN, None, FetchArgs::default(), &never).is_ok());
    // 同一段对话：下一回造的工具也记得（站主的话、取回过的网页从库里重新记）
    let conv = state.with_db(|c| crate::chat::store::create(c, "问失业率", "2026-11-30T10:00:00.000Z")).unwrap();
    state.with_db(|c| crate::chat::store::add_message(c, &conv, "you", &json!({ "text": format!("{BULLETIN} 这里的数对吗") }), "2026-11-30T10:00:00.000Z")).unwrap();
    let texts = state.with_db(|c| seen_texts(c, &conv)).unwrap();
    assert!(texts.iter().any(|t| t.contains(BULLETIN)));
    let mut s = setup(&state.paths.root, false);
    s.conversation = Some(&conv);
    s.seen = texts;
    let web = kit(&s);
    assert!(fetch(&web, &state, BULLETIN, Some(&conv), FetchArgs::default(), &never).is_ok());
    assert!(seen_for(Some(&conv)).contains(BULLETIN), "一段对话一份，进程里记着");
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
    let (text, site) = find(&web, &state, BULLETIN, "调查失业率", None, 5, None, &never).unwrap();
    assert_eq!(site, "fixture.example.invalid");
    let page = state.with_db(|c| store::latest(c, BULLETIN)).unwrap().unwrap();
    let blocks = state.with_db(|c| store::blocks(c, page.id)).unwrap();
    let hit = blocks.iter().find(|b| b.text.contains("调查失业率")).unwrap();
    assert!(text.contains("找到") && text.contains(&format!("[W{}]", hit.id)) && text.contains("**调查失业率**"), "{text}");
    // 简繁、全角也认
    let (text, _) = find(&web, &state, BULLETIN, "調查失業率", None, 5, None, &never).unwrap();
    assert!(text.contains(&format!("[W{}]", hit.id)), "{text}");
    let (text, _) = find(&web, &state, BULLETIN, "这一句网页里没有啊", None, 5, None, &never).unwrap();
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
            "https://news.example.invalid/report.pdf" | "https://news.example.invalid/report.pdf?utm_source=test" => Response::with(200, "application/pdf", crate::fixtures::survey_pdf()),
            "https://news.example.invalid/report.docx" => Response::with(200, "application/vnd.openxmlformats-officedocument.wordprocessingml.document", engine_word::samples::build().write().unwrap()),
            _ => Response::with(404, "text/html", "<html><body>404</body></html>"),
        })
    }

    fn simulated(&self) -> bool {
        true
    }
}

#[test]
fn pdf_find_requires_this_conversations_permission_and_uses_the_fetched_page() {
    let (_dir, state, ..) = library_with_books("web-find-pdf");
    let url = "https://news.example.invalid/report.pdf";
    let tagged = format!("{url}?utm_source=test");
    let seen = Arc::new(engine_web::SeenUrls::new());
    seen.add_text(&format!("{url} {tagged}"));
    let web = mock(&state.paths.root, seen, Arc::new(Site));
    let never = AtomicBool::new(false);
    let page = fetch(&web, &state, url, None, FetchArgs::default(), &never).unwrap();
    let other = mock(&state.paths.root, Arc::new(engine_web::SeenUrls::new()), Arc::new(Site));
    assert!(find(&other, &state, url, "15", None, 5, None, &never).is_err());
    assert!(find(&web, &state, url, " ", None, 5, None, &never).is_err());
    assert!(find(&web, &state, url, "15", None, 5, None, &AtomicBool::new(true)).is_err());
    let found = find_out(&web, &state, &tagged, "15", None, 5, None, None, &never).unwrap();
    let blocks = state.with_db(|c| store::blocks(c, page)).unwrap();
    assert!(blocks.iter().any(|b| found.hits[0]["id"] == format!("W{}", b.id)));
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
    // 图放在网页原件旁边的 <标题>.assets/ 里
    let main = state.with_db(|c| store::page(c, page)).unwrap().unwrap().path.unwrap();
    let rel = saved.path.clone().unwrap();
    assert_eq!(rel, format!("{}/ridership.png", crate::sources::assets_dir(&main)));
    assert_eq!(std::fs::read(state.paths.studio().abs(&rel).unwrap()).unwrap(), PNG.to_vec());
    // 能看图的模型拿得到；页边注里有，界面按编号取得到文件
    let pic = for_model(&web, &got[0], "news.example.invalid 的图").unwrap();
    assert_eq!(pic.media_type, "image/png");
    let cites = state.with_db(|c| cite::cites(c, &[Handle::W(before.id)])).unwrap();
    assert_eq!(cites[0].images.iter().map(|i| (i.id, i.caption.as_str())).collect::<Vec<_>>(), [(im.id, "图 1 示例市地铁日均客流（万人次）")]);
    let found = state.with_db(|c| Ok(crate::protocol::locate_web_image(c, &state.paths.studio(), &format!("/web-image/{}", im.id)))).unwrap().unwrap().unwrap();
    assert_eq!((std::fs::read(&found.path).unwrap(), found.mime), (PNG.to_vec(), "image/png"));
    assert!(state.with_db(|c| Ok(crate::protocol::locate(c, &state.paths.studio(), "/1").is_ok() || crate::protocol::locate_web_image(c, &state.paths.studio(), "/1").is_none())).unwrap());
    // PDF：引擎交回原件，按页分块
    let pdf = fetch(&web, &state, "https://news.example.invalid/report.pdf", None, FetchArgs::default(), &never).unwrap();
    let (p, blocks) = state.with_db(|c| Ok((store::page(c, pdf)?.unwrap(), store::blocks(c, pdf)?))).unwrap();
    assert_eq!(p.kind, "pdf");
    // 一页的 PDF 不写页码（几页的才按页分块，`pdf/tests.rs`）
    assert!(blocks.iter().any(|b| b.text.split_whitespace().collect::<String>().contains("15.8%")), "{:?}", blocks.iter().map(|b| &b.text).collect::<Vec<_>>());
}

/// 真的联网（不花钱：只本机抓、渲染）：`cargo test -p pith --lib real_pages -- --ignored --nocapture`
#[test]
#[ignore]
fn real_pages_fetch_render_and_find() {
    let (_dir, state, ..) = library_with_books("web-real");
    let never = AtomicBool::new(false);
    let mut s = setup(&state.paths.root, true);
    s.seen = vec!["https://en.wikipedia.org/wiki/World_Bank https://crates.io/crates/serde".into()];
    let web = kit(&s);
    let page = fetch(&web, &state, "https://en.wikipedia.org/wiki/World_Bank", None, FetchArgs::default(), &never).unwrap();
    let (p, blocks, images, shown) = state.with_db(|c| Ok((store::page(c, page)?.unwrap(), store::blocks(c, page)?, store::images(c, page)?, shown(c, page, None)?))).unwrap();
    println!("维基百科：「{}」{} 块、{} 张图，前几块：{:?}", p.title, blocks.len(), images.len(), blocks.iter().take(4).map(|b| (&b.label, b.text.chars().take(30).collect::<String>())).collect::<Vec<_>>());
    assert!(blocks.len() > 50 && blocks.iter().all(|b| b.key.is_some()));
    let got = fetch_images(&web, &state, &shown.blocks, &never).unwrap();
    println!("读到的这一段旁边下了 {} 张图：{:?}", got.len(), got.iter().map(|i| (&i.ext, i.words())).collect::<Vec<_>>());
    let (found, _) = find(&web, &state, "https://en.wikipedia.org/wiki/World_Bank", "Bretton Woods", None, 3, None, &never).unwrap();
    println!("{found}");
    assert!(found.contains("[W"));
    // 只有脚本外壳的页：渲染后有正文
    let page = fetch(&web, &state, "https://crates.io/crates/serde", None, FetchArgs::default(), &never).unwrap();
    let (p, blocks) = state.with_db(|c| Ok((store::page(c, page)?.unwrap(), store::blocks(c, page)?))).unwrap();
    println!("crates.io：渲染过 {}，{} 块：{:?}", p.rendered, blocks.len(), blocks.iter().take(3).map(|b| b.text.chars().take(40).collect::<String>()).collect::<Vec<_>>());
    assert!(p.rendered && blocks.iter().any(|b| b.text.to_lowercase().contains("serializ")));
    // 读过的网页里的链接算出现过（维基百科这一页链到 IMF）；哪里都没出现过的不取
    assert!(fetch(&web, &state, "https://en.wikipedia.org/wiki/International_Monetary_Fund", None, FetchArgs::default(), &never).is_ok());
    let e = fetch(&web, &state, "https://en.wikipedia.org/wiki/Pith_made_up_page", None, FetchArgs::default(), &never).unwrap_err();
    println!("没出现过的网址：{e}");
}

#[test]
fn each_fetched_snapshot_keeps_its_own_material_and_passage_ids() {
    let (_dir, state, ..) = library_with_books("web-plant");
    let never = AtomicBool::new(false);
    let seen = || {
        let s = Arc::new(engine_web::SeenUrls::new());
        s.add(BULLETIN);
        s
    };
    let first = mock(&state.paths.root, seen(), Arc::new(net::Fixtures { round: 1 }));
    let a = fetch(&first, &state, BULLETIN, None, FetchArgs { fresh: true, ..Default::default() }, &never).unwrap();
    let m = state.with_db(|c| crate::kb::store::plant_web(c, a, "2026-11-30T10:00:00Z")).unwrap();
    assert_eq!((m.kind.as_str(), m.url.as_deref()), ("web", Some(BULLETIN)));
    let before = state.with_db(|c| crate::kb::passages::all(c, m.id)).unwrap();
    assert!(before.iter().all(|p| p.anchor.is_some()) && before.iter().any(|p| !p.loc.is_empty()));
    // 网页改了一个数、再种一次：新快照有自己的材料，旧段落仍能引用
    let second = mock(&state.paths.root, seen(), Arc::new(net::Fixtures { round: 2 }));
    let b = fetch(&second, &state, BULLETIN, None, FetchArgs { fresh: true, ..Default::default() }, &never).unwrap();
    assert_ne!(a, b);
    let again = state.with_db(|c| crate::kb::store::plant_web(c, b, "2026-11-30T11:00:00Z")).unwrap();
    assert_ne!(again.uid, m.uid);
    assert_eq!(again.source_ref, Some(b.to_string()));
    assert_eq!(state.with_db(|c| crate::kb::passages::all(c, m.id)).unwrap(), before);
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

#[test]
fn snapshots_compare_blocks_before_writing_files() {
    let (_dir, state, ..) = library_with_books("web-body-dedup");
    let web = kit(&setup(&state.paths.root, false));
    let first = "a".repeat(64);
    let second = "b".repeat(64);
    let mut p = store::NewPage {
        url: BULLETIN, final_url: BULLETIN, title: "抽样", kind: "html", ext: "html", sha256: &first,
        blocks: vec![store::NewBlock { role: "body".into(), text: "一段正文".into(), ..Default::default() }],
        ..Default::default()
    };
    let id = save_page(&web, &state, store::NewPage { blocks: p.blocks.clone(), paper: None, images: vec![], ..p }, b"random1", "一段正文", None).unwrap();
    p.final_url = "http://www.fixture.example.invalid/stats/bulletin-2024.html/?utm_id=abc";
    p.sha256 = &second;
    let duplicate = save_page(&web, &state, store::NewPage { blocks: p.blocks.clone(), paper: None, images: vec![], ..p }, b"random2", "一段正文", None).unwrap();
    assert_eq!(id, duplicate);
    assert!(!snapshot::text_file(&web.data, &second).unwrap().exists());
    let dir = state.paths.studio().root.join(crate::sources::web_dir(BULLETIN));
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
    state.with_db(|c| {
        assert_eq!(store::save(c, &p, None)?, id);
        p.blocks[0].page = Some(2);
        let moved = store::save(c, &p, None)?;
        assert_ne!(moved, id);
        p.blocks[0].text.push('。');
        let changed = store::save(c, &p, None)?;
        assert_ne!(changed, moved);
        for kind in ["pdf", "docx", "xlsx", "csv", "text"] {
            p.kind = kind;
            p.ext = kind;
            p.sha256 = &first;
            let old = store::save(c, &p, None)?;
            assert_ne!(old, changed);
            p.sha256 = &second;
            let new = store::save(c, &p, None)?;
            assert_ne!(new, old);
            assert_eq!(store::save(c, &p, None)?, new);
        }
        p.kind = "search";
        let search = store::save(c, &p, None)?;
        p.sha256 = &first;
        assert_ne!(store::save(c, &p, None)?, search);
        Ok(())
    }).unwrap();
}

/// 回 401、403、验证页的网站
struct Blocked;

impl engine_web::Transport for Blocked {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<std::net::IpAddr>, engine_web::Error> {
        Site.resolve(host, port)
    }

    fn send(&self, req: &Request, _: &Cancel) -> Result<Response, engine_web::Error> {
        let status = match req.url.as_str() {
            "https://news.example.invalid/member" => 401,
            "https://news.example.invalid/blocked" => 403,
            _ => 404,
        };
        Ok(Response::with(status, "text/html", "<html><body>no</body></html>"))
    }

    fn simulated(&self) -> bool {
        true
    }
}

#[test]
fn blocked_pages_tell_the_model_how_to_add_them_by_hand() {
    let (_dir, state, ..) = library_with_books("web-blocked");
    let never = AtomicBool::new(false);
    let seen = Arc::new(engine_web::SeenUrls::new());
    seen.add_text("https://news.example.invalid/member https://news.example.invalid/blocked https://news.example.invalid/gone");
    for any_url in [false, true] {
        let web = mock_with(&state.paths.root, seen.clone(), Arc::new(Blocked), any_url);
        for (path, why, by_hand) in [("member", "要登录才能读", true), ("blocked", "不让程序读", true), ("gone", "页面已删", false)] {
            let url = format!("https://news.example.invalid/{path}");
            let fetched = fetch(&web, &state, &url, None, FetchArgs::default(), &never).unwrap_err();
            let found = find(&web, &state, &url, "潮位", None, 5, None, &never).unwrap_err();
            for e in [fetched, found] {
                assert!(e.contains(why) && e.contains("Sources/<主题>/") == by_hand, "{path}：{e}");
                assert!(!e.contains("via") && !e.contains("用 web_"), "{path}：{e}");
            }
        }
    }
    assert_eq!(state.with_db(|c| c.query_row("SELECT count(*) FROM web_pages", [], |r| r.get::<_, i64>(0)).map_err(crate::common::err)).unwrap(), 0);
}

/// 和 App 里一样：Pith 的对话调 `pith_*`，联网的用这段对话的那份
struct Chat {
    web: Web,
    cancel: AtomicBool,
}

impl crate::pith_tools::Host for Chat {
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

impl Chat {
    fn new(web: Web) -> Self {
        Self { web, cancel: AtomicBool::new(false) }
    }

    fn call(&self, state: &crate::AppState, name: &str, args: serde_json::Value) -> Result<crate::pith_tools::Out, crate::pith_tools::ToolError> {
        let ctx = crate::pith_tools::Ctx { state, client: crate::pith_tools::Client::pith(), origin: crate::pith_tools::Origin::Local, conversation: None, host: Some(self), map: None, reader: false, stop: None };
        crate::pith_tools::call(name, &args, &ctx)
    }
}

const METRO: &str = "https://news.example.invalid/metro";

/// 别的对话搜到、存着的一条
fn saved_search(state: &crate::AppState) -> i64 {
    state.with_db(|c| {
        let block = store::NewBlock { role: "body".into(), text: "示例市地铁的一句摘要".into(), heading: METRO.into(), label: "第 1 条".into(), ..Default::default() };
        let page = store::save(c, &store::NewPage {
            url: "search://parallel/web?q=x", final_url: "search://parallel/web?q=x", title: "联网搜索：地铁", sha256: "b", ext: "md", kind: "search", fetched_at: "2026-12-20T08:00:00.000Z",
            blocks: vec![block], ..Default::default()
        }, None)?;
        Ok(store::blocks(c, page)?[0].id)
    }).unwrap()
}

#[test]
fn an_address_given_by_reading_a_w_number_can_be_fetched_in_the_same_and_the_reopened_chat() {
    use crate::chat::{run, store as chat_store};
    use crate::gateway::{Message, Part, Role};

    let (_dir, state, ..) = library_with_books("web-read-then-fetch");
    let fresh = || mock(&state.paths.root, Arc::new(SeenUrls::new()), Arc::new(Site));
    let chat = Chat::new(fresh());
    let w = format!("W{}", saved_search(&state));
    let fetch = |chat: &Chat| chat.call(&state, "pith_web_fetch", json!({ "url": METRO }));
    // 没读到的不登记
    assert!(chat.call(&state, "pith_read_source", json!({ "passage": "W999999" })).is_err());
    assert_eq!(fetch(&chat).unwrap_err().kind, "rejected");
    let read = chat.call(&state, "pith_read_source", json!({ "passage": format!("[{w}]") })).unwrap();
    assert!(read.text.contains("要引先用 pith_web_fetch"), "{}", read.text);
    assert!(fetch(&chat).unwrap().text.contains("12 条线"));

    // 摘要没有章：退回时给真网址，不让填 from，照着做也取得到
    let other = Chat::new(fresh());
    let chapter = other.call(&state, "pith_read_source", json!({ "passage": w, "scope": "chapter" })).unwrap_err();
    assert!(chapter.kind == "invalid_args" && chapter.hint.contains("搜索摘要") && chapter.hint.contains(METRO) && chapter.hint.contains("不填 from"), "{}", chapter.hint);
    assert!(fetch(&other).is_ok());

    // App 重开：从存下的工具结果里认，退回时给了网址的也算。读 P 编号的不算
    let now = crate::text::now_iso();
    let reopened = |passage: &str, output: &str, is_error: bool| {
        let conv = state.with_db(|c| chat_store::create(c, "地铁", &now)).unwrap();
        let turns = vec![
            Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: "read".into(), name: "pith_read_source".into(), input: json!({ "passage": passage }), signature: None }] },
            Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "read".into(), output: output.into(), is_error, loaded: Vec::new(), images: vec![] }] },
        ];
        state.with_db(|c| run::save_reply(c, &conv, chat_store::ASSISTANT, None, &json!({ "paragraphs": [], "transcript": turns }), &now)).unwrap();
        let chat = Chat::new(fresh());
        for text in state.with_db(|c| seen_texts(c, &conv)).unwrap() {
            chat.web.saw(&text);
        }
        chat
    };
    assert!(fetch(&reopened(&w, &read.text, false)).is_ok());
    assert!(fetch(&reopened(&w, &crate::pith_tools::error_text(&chapter), true)).is_ok());
    assert!(fetch(&reopened(&w, "找不到指定内容。", true)).is_err());
    assert!(fetch(&reopened("P12", &read.text, false)).is_err());
}

#[test]
fn reading_on_needs_only_the_number_and_refetching_needs_the_address() {
    let (_dir, state, ..) = library_with_books("web-from-only");
    let chat = Chat::new(mock(&state.paths.root, Arc::new(SeenUrls::new()), Arc::new(Site)));
    chat.web.saw(METRO);
    let page = chat.call(&state, "pith_web_fetch", json!({ "url": METRO })).unwrap();
    let last = page.data["blocks"].as_array().unwrap().last().unwrap().as_str().unwrap().to_string();
    for from in [last.clone(), format!("[{last}]"), last[1..].to_string()] {
        let on = chat.call(&state, "pith_web_fetch", json!({ "from": from })).unwrap();
        assert_eq!(on.data["blocks"], json!([last]), "{from}");
    }
    for (args, why) in [
        (json!({}), "要给 url"),
        (json!({ "from": last, "fresh": true }), "fresh 是重抓"),
        (json!({ "from": format!("W0{}", &last[1..]) }), "W 编号"),
        (json!({ "from": "W-1" }), "W 编号"),
        (json!({ "from": "P12" }), "W 编号"),
    ] {
        let e = chat.call(&state, "pith_web_fetch", args.clone()).unwrap_err();
        assert!(e.kind == "invalid_args" && e.hint.contains(why), "{args}：{} {}", e.kind, e.hint);
    }
}

#[test]
fn finding_in_a_file_that_is_neither_page_nor_pdf_says_how_to_read_it() {
    let (_dir, state, ..) = library_with_books("web-find-docx");
    let url = "https://news.example.invalid/report.docx";
    let never = AtomicBool::new(false);
    let seen = Arc::new(SeenUrls::new());
    seen.add(url);
    let web = mock(&state.paths.root, seen.clone(), Arc::new(Site));
    let e = find(&web, &state, url, "分工", None, 5, None, &never).unwrap_err();
    assert!(e.contains("只在网页和带文字的 PDF 里找") && e.contains("from") && e.contains("pith_search") && !e.contains("回来找"), "{e}");
    // 照着做读得到
    assert!(Chat::new(web).call(&state, "pith_web_fetch", json!({ "url": url })).unwrap().text.contains("[W"));
    // 小窗不存快照，也取不了文件
    let small = mock(&state.paths.root, seen, Arc::new(Site)).search_in_memory(Default::default());
    small.saw("https://news.example.invalid/report.pdf");
    for url in [url, "https://news.example.invalid/report.pdf"] {
        let e = find(&small, &state, url, "分工", None, 5, None, &never).unwrap_err();
        assert!(e.contains("首页对话") && !e.contains("pith_web_fetch"), "{url}：{e}");
    }
}
