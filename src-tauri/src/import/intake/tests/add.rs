//! 工具 `pith_library_add`：和队列同一份假回应、同样的结果；查到才建、不重复建；网页只认 `<meta>` 里的编号；能撤。

use engine_web::engine_core::Cancel;
use engine_web::transport::{Request as WebReq, Response as WebResp};
use serde_json::Value;

use super::super::add::{self, Line, New};
use super::*;
use crate::chat::changes::{self, Doer, library::Refused};
use crate::harness::perms::{Applied, Plan};
use crate::metadata::openalex::OpenAlexEnv;
use crate::web::Web;

const ARXIV_API: &str = "https://export.arxiv.org/api/query?id_list=2101.00001";
const BOOK_API: &str = "https://openlibrary.org/api/books?bibkeys=ISBN:9780262035613&format=json&jscmd=data";
const REPORT: &str = "https://stats.example.invalid/reports/2024.html";

/// 假的网站：网址 → 整页 HTML；没录的 404，`down` 时连不上。记下取过哪些
#[derive(Default)]
struct Site {
    pages: Mutex<HashMap<String, String>>,
    fetched: Mutex<Vec<String>>,
    down: AtomicBool,
    /// 取哪一页的时候站主点了停
    stop_at: Mutex<Option<String>>,
    stop: AtomicBool,
}

impl engine_web::Transport for Site {
    fn resolve(&self, _: &str, _: u16) -> Result<Vec<std::net::IpAddr>, engine_web::Error> {
        if self.down.load(Ordering::SeqCst) { Err(engine_web::Error::UnknownHost) } else { Ok(vec![std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)]) }
    }
    fn send(&self, req: &WebReq, _: &Cancel) -> Result<WebResp, engine_web::Error> {
        if self.down.load(Ordering::SeqCst) {
            return Err(engine_web::Error::UnknownHost);
        }
        if self.stop_at.lock().unwrap().as_ref() == Some(&req.url) {
            self.stop.store(true, Ordering::SeqCst);
        }
        if !req.url.ends_with("/robots.txt") {
            self.fetched.lock().unwrap().push(req.url.clone());
        }
        if req.url.ends_with(".pdf") {
            return Ok(WebResp::with(200, "application/pdf", crate::fixtures::survey_pdf()));
        }
        Ok(match self.pages.lock().unwrap().get(&req.url) {
            Some(html) => WebResp::with(200, "text/html; charset=utf-8", html.clone()),
            None => WebResp::with(404, "text/html", "<html><body>404</body></html>"),
        })
    }
    fn simulated(&self) -> bool {
        true
    }
}

struct Tool {
    e: Env,
    site: Arc<Site>,
    web: Web,
}

fn tool(name: &str) -> Tool {
    let e = env(name);
    e.lookups(true);
    let site = Arc::new(Site::default());
    let web = crate::web::mock_with(&e.state.paths.root, Arc::new(engine_web::SeenUrls::new()), site.clone(), true);
    Tool { e, site, web }
}

impl Tool {
    fn doing<T>(&self, f: impl FnOnce(&Doer) -> T) -> T {
        let web = || &self.web;
        f(&Doer { state: &self.e.state, conversation: None, caller: Some("Claude"), cancel: &self.site.stop, web: Some(&web) })
    }

    fn plan(&self, args: Value) -> Plan {
        self.doing(|d| changes::plan(d, "pith_library_add", &args)).unwrap()
    }

    fn apply(&self, p: &Plan) -> Result<Applied, String> {
        self.doing(|d| changes::apply(d, p, &[])).map_err(String::from)
    }

    /// 查好、都建：交回（新条目, 没建的那几条）
    fn add(&self, ids: &[&str]) -> (Vec<i64>, Vec<Line>) {
        let p = self.plan(json!({ "ids": ids }));
        let rest = lines(&p);
        (if p.items.is_empty() { Vec::new() } else { built(&self.apply(&p).unwrap()) }, rest)
    }

    fn page(&self, url: &str, head: &str, body: &str) {
        let p = "<p>这一段多写一些字，让正文够长，读正文的时候不会被当成导航或者页脚去掉：全市就业形势总体稳定，技能人才的需求继续增加。</p>";
        self.site.pages.lock().unwrap().insert(url.into(), format!("<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\">{head}</head><body><article>{body}{p}{p}{p}</article></body></html>"));
    }

    fn miss(&self, url: &str) {
        self.e.fake.routes.lock().unwrap().insert(url.into(), Response { status: 404, body: String::new(), url: url.into(), retry_after: None });
    }

    fn count(&self, sql: &str) -> i64 {
        self.e.state.with_db(|c| c.query_row(sql, [], |r| r.get(0)).map_err(err)).unwrap()
    }

    /// 什么都没留下：条目、字段、来源、队列
    fn untouched(&self) {
        for t in ["items", "item_fields", "creators", "field_sources", "item_openalex", "import_queue", "library_steps", "web_pages"] {
            assert_eq!(self.count(&format!("SELECT COUNT(*) FROM {t}")), 0, "{t}");
        }
    }

    /// 换作者要带的版本
    fn rev(&self, id: i64) -> String {
        self.e.state.with_db(|c| crate::library::item_rev(c, id)).unwrap()
    }

    fn ty(&self, id: i64) -> String {
        self.e.item(id).item_type
    }
}

/// 真建了的那几条
fn built(a: &Applied) -> Vec<i64> {
    a.results.iter().filter(|l| l.status == add::ADDED).filter_map(|l| l.item).collect()
}

fn lines(p: &Plan) -> Vec<Line> {
    p.rest.iter().map(|l| serde_json::from_value(l.clone()).unwrap()).collect()
}

fn status(l: &[Line]) -> Vec<&str> {
    l.iter().map(|l| l.status.as_str()).collect()
}

fn book() -> String {
    json!({ "ISBN:9780262035613": { "title": "Deep Learning", "authors": [{ "name": "Ian Goodfellow" }], "publishers": [{ "name": "MIT Press" }], "publish_date": "2016" } }).to_string()
}

/// 一条的全部：类型、字段、作者、字段来源、OpenAlex 记录
fn whole(e: &Env, id: i64) -> Value {
    let d = e.item(id);
    let fields = e.state.with_db(|c| crate::fields::load(c, id)).unwrap();
    let creators: Vec<_> = d.creators.iter().map(|c| json!([c.role, c.family, c.given, c.literal])).collect();
    let oa = e.state.with_db(|c| crate::metadata::openalex::get(c, id)).unwrap().map(|r| json!([r.doi, r.openalex_id, r.refs]));
    json!({ "type": d.item_type, "source": d.source, "fields": fields, "creators": creators, "by": e.sources(id), "openalex": oa })
}

/// 按 DOI 取单篇交回一篇的 OpenAlex
struct OaOne;
impl engine_web::Transport for OaOne {
    fn resolve(&self, _: &str, _: u16) -> Result<Vec<std::net::IpAddr>, engine_web::Error> {
        Ok(vec![std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)])
    }
    fn send(&self, req: &WebReq, _: &Cancel) -> Result<WebResp, engine_web::Error> {
        assert!(req.url.contains("/works/doi:10.5555/rl.test.1"), "{}", req.url);
        let mut w = oa_work("W777", TITLE, "Jane Doe", 2021, Some(DOI));
        w["abstract_inverted_index"] = json!({ "Synthetic": [0], "abstract": [1] });
        Ok(WebResp::with(200, "application/json", w.to_string().into_bytes()).header("x-ratelimit-cost-usd", "0"))
    }
}
impl OpenAlexEnv for OaOne {
    fn key(&self) -> Option<String> {
        Some("oa-add-key-123456".into())
    }
    fn transport(&self) -> &dyn engine_web::Transport {
        self
    }
    fn ledger(&self) -> engine_web::engine_core::spend::Ledger {
        engine_web::engine_core::spend::Ledger::Off
    }
}

/// 标志 1：同一份假回应，工具加的和队列加的一样（带 OpenAlex 补的字段和参考文献）
#[test]
fn the_tool_and_the_queue_make_the_same_item() {
    for (name, input, urls) in [
        ("doi", DOI.to_string(), vec![(net::doi_url(DOI), csl(), CROSSREF_FINAL)]),
        ("arxiv", "arXiv:2101.00001v2".to_string(), vec![(ARXIV_API.to_string(), arxiv_atom(), ARXIV_API), (net::doi_url(DOI), csl(), CROSSREF_FINAL)]),
        ("isbn", "978-0-262-03561-3".to_string(), vec![(BOOK_API.to_string(), book(), BOOK_API)]),
        ("url", format!("https://journal.example.invalid/article/{DOI}"), vec![(net::doi_url(DOI), csl(), CROSSREF_FINAL)]),
    ] {
        let (queue, tool) = (env(&format!("add-same-queue-{name}")), tool(&format!("add-same-tool-{name}")));
        queue.lookups(true);
        for (url, body, end) in &urls {
            queue.fake.on(url, body, end);
            tool.e.fake.on(url, body, end);
        }
        let uid = queue.text(&input);
        let (http, cancel) = (queue.fake.clone(), AtomicBool::new(false));
        let ready = || true;
        let (make, read, now) = (|| -> Result<(Box<dyn Model>, Meter), String> { Err("没设模型".into()) }, |_: &Path| String::new(), now_secs);
        let deps = Deps { home: &queue.home, http: http.as_ref(), openalex: Some(&OaOne), web: None, make_model: &make, read_pages: &read, read_embedded: &embedded::read, now: &now, cancel: &cancel, keys_ready: &ready };
        while step(&queue.state, &deps, &mut Pacer::immediate()).unwrap().is_some() {}
        let want = whole(&queue, queue.row(&uid[0]).item_id.unwrap());

        let page = |_: &str| unreachable!();
        let net = add::Net { http: tool.e.fake.as_ref(), openalex: Some(&OaOne), email: None, page: &page, cancel: &cancel };
        let (news, rest) = add::find(&tool.e.state, &[input], false, "Claude", &net, &mut Pacer::immediate()).unwrap();
        assert!(rest.is_empty(), "{rest:?}");
        // 卡上存的是 JSON：转一圈再建
        let new: New = serde_json::from_value(serde_json::to_value(&news[0]).unwrap()).unwrap();
        let (id, _) = tool.e.state.with_db(|c| add::put(c, &new)).unwrap();
        let got = whole(&tool.e, id);
        assert_eq!(got, want, "{name}");
        assert_eq!(got["openalex"].is_null(), name == "isbn", "{name}：有 DOI 的才有");
        let meta: String = tool.e.state.with_db(|c| c.query_row("SELECT source_meta FROM items WHERE id = ?1", [id], |r| r.get(0)).map_err(err)).unwrap();
        let meta: Value = serde_json::from_str(&meta).unwrap();
        assert_eq!((&meta["tool"], &meta["by"], &meta["via"]), (&json!("pith_library_add"), &json!("Claude"), &json!(name)));
        assert_eq!(tool.count("SELECT COUNT(*) FROM import_queue"), 0);
    }
}

/// 标志 2：各种写法各一条
#[test]
fn every_way_of_writing_a_number_is_taken() {
    for (name, input, ty, doi) in [
        ("prefix", format!("https://doi.org/{}", DOI.to_uppercase()), "journalArticle", Some(DOI)),
        ("label", format!("DOI: {DOI}"), "journalArticle", Some(DOI)),
        ("arxiv", "https://arxiv.org/abs/2101.00001v2".into(), "journalArticle", Some(DOI)),
        ("isbn10", "0-262-03561-8".into(), "book", None),
        ("isbn13", "ISBN 978 0 262 03561 3".into(), "book", None),
    ] {
        let t = tool(&format!("add-write-{name}"));
        t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
        t.e.fake.on(&net::doi_url(&DOI.to_uppercase()), &csl(), CROSSREF_FINAL);
        t.e.fake.on(ARXIV_API, &arxiv_atom(), ARXIV_API);
        t.e.fake.on(BOOK_API, &book(), BOOK_API);
        let (ids, rest) = t.add(&[&input]);
        assert!(rest.is_empty() && ids.len() == 1, "{name} {rest:?}");
        assert_eq!(t.ty(ids[0]), ty, "{name}");
        assert_eq!(t.e.field(ids[0], "DOI").map(|d| d.to_lowercase()).as_deref(), doi, "{name}");
        // 换一种写法再加一次：认出是同一篇
        let again = if ty == "book" { "9780262035613" } else { DOI };
        let (more, rest) = t.add(&[again, &input]);
        assert!(more.is_empty(), "{name}");
        assert_eq!(status(&rest), ["exists", "exists"], "{name}");
        assert!(rest.iter().all(|l| l.item == Some(ids[0]) && l.title.is_some()), "{rest:?}");
    }
}

/// DOI 里的分号、尖括号不切断；doi.org 链接里转义过的还原
#[test]
fn an_old_doi_with_odd_signs_is_kept_whole() {
    const OLD: &str = "10.1002/(SICI)1097-0258(19980815)17:15<1661::AID-SIM968>3.0.CO;2-2";
    for (name, input) in [("bare", OLD.to_string()), ("link", net::doi_url(OLD))] {
        let t = tool(&format!("add-old-doi-{name}"));
        t.e.fake.on(&net::doi_url(OLD), &csl().replace(DOI, OLD), CROSSREF_FINAL);
        let (ids, rest) = t.add(&[&input]);
        assert_eq!(ids.len(), 1, "{rest:?}");
        assert_eq!(t.e.field(ids[0], "DOI").as_deref(), Some(OLD));
    }
}

/// 标志 3：题名年份撞上退回，`allow_duplicate` 才建；同批重复只建一次；回收站里的不算已在
#[test]
fn duplicates_are_returned_and_only_built_when_allowed() {
    let t = tool("add-dup");
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    let other = "10.5555/rl.test.2";
    t.e.fake.on(&net::doi_url(other), &csl().replace(DOI, other), CROSSREF_FINAL);
    let upper = DOI.to_uppercase();
    // 同批：同一个 DOI 两种写法、同题名年份的另一个 DOI
    let p = t.plan(json!({ "ids": [DOI, upper, other] }));
    assert_eq!(p.items.len(), 1);
    assert_eq!(status(&lines(&p)), ["exists", "duplicate"]);
    assert_eq!(lines(&p)[0].same_as, Some(0));
    let id = built(&t.apply(&p).unwrap())[0];
    assert_eq!(all_items(&t.e), 1);
    // 库里已有：列出编号、不建
    let (ids, rest) = t.add(&[other]);
    assert!(ids.is_empty());
    assert_eq!((rest[0].status.as_str(), &rest[0].candidates), ("duplicate", &vec![id]));
    assert!(rest[0].note.contains(&format!("条目 {id}")) && rest[0].note.contains("allow_duplicate"), "{}", rest[0].note);
    assert_eq!(all_items(&t.e), 1);
    let p = t.plan(json!({ "ids": [other], "allow_duplicate": true }));
    assert_eq!(built(&t.apply(&p).unwrap()).len(), 1);
    // 点了头也不重复建同一个编号的
    assert_eq!(status(&lines(&t.plan(json!({ "ids": [other], "allow_duplicate": true })))), ["exists"]);
    // 都进了回收站：能再加
    t.e.state.with_db(|c| c.execute("UPDATE items SET deleted_at = '2026-12-01T00:00:00.000Z'", []).map_err(err)).unwrap();
    assert_eq!(t.add(&[DOI]).0.len(), 1);
}

/// arXiv 自己发的 DOI 和 arXiv 号是同一篇
#[test]
fn an_arxiv_doi_and_its_number_are_the_same_paper() {
    let t = tool("add-arxiv-doi");
    t.e.fake.on(ARXIV_API, &arxiv_atom().replace("<arxiv:doi>10.5555/rl.test.1</arxiv:doi>", ""), ARXIV_API);
    let (ids, _) = t.add(&["2101.00001"]);
    assert_eq!(t.ty(ids[0]), "preprint");
    let (more, rest) = t.add(&["10.48550/arXiv.2101.00001"]);
    assert!(more.is_empty());
    assert_eq!((rest[0].status.as_str(), rest[0].item), ("exists", Some(ids[0])));
}

/// 标志 4：查不到、断网、写错的什么都不留
#[test]
fn nothing_is_left_behind_when_it_cannot_be_found() {
    let t = tool("add-nothing");
    t.miss(&net::doi_url("10.5555/nope"));
    let (ids, rest) = t.add(&["10.5555/nope", "国富论", "9780262035614", "@article{a, title={T}}", "10.5555/a 10.5555/b", "见 https://a.example.invalid/x 这一页", " "]);
    assert!(ids.is_empty());
    assert_eq!(status(&rest), ["not_found", "invalid", "invalid", "invalid", "invalid", "invalid", "invalid"], "{rest:?}");
    assert!(rest[0].note.contains("请核对") && rest[3].note.contains("BibTeX") && rest[4].note.contains("不止一个"), "{rest:?}");
    t.untouched();
    // 断网：照实说能再试；同一家的不再一个个等
    t.e.fake.offline.store(true, Ordering::SeqCst);
    let before = t.e.fake.calls().len();
    let (ids, rest) = t.add(&["10.5555/one", "10.5555/two", "10.5555/three"]);
    assert!(ids.is_empty());
    assert_eq!(status(&rest), ["offline"; 3]);
    assert!(rest.iter().all(|l| l.note.contains("再试")), "{rest:?}");
    assert_eq!(t.e.fake.calls().len() - before, 1);
    t.untouched();
    // 联网补全没打开：退回，说在哪打开
    t.e.lookups(false);
    let e = t.doing(|d| changes::plan(d, "pith_library_add", &json!({ "ids": [DOI] }))).unwrap_err();
    assert!(e.contains("设置") && e.contains("联网补全"), "{e}");
    assert_eq!(t.e.fake.calls().len() - before, 1, "没去查");
}

/// 部分成功照样做成；做成的话里逐条说没加的
#[test]
fn part_of_a_batch_still_goes_in() {
    let t = tool("add-part");
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    t.miss(&net::doi_url("10.5555/nope"));
    let p = t.plan(json!({ "ids": ["10.5555/nope", DOI] }));
    // 卡上看得见加的是哪一篇
    let i = &p.items[0];
    assert_eq!((i.target.as_str(), i.field.as_str(), i.after.as_deref()), (TITLE, "新条目", Some("Doe、Roe · 2021")));
    // 卡转一圈还是那一份
    let card: crate::harness::AskCard = serde_json::from_value(serde_json::to_value(p.card()).unwrap()).unwrap();
    let p = Plan::of_card(&card);
    let calls = t.e.fake.calls().len();
    let done = t.apply(&p).unwrap();
    assert_eq!(t.e.fake.calls().len(), calls, "真做的时候不再联网");
    assert_eq!(done.row.summary, "加文献 · 加了 1 条");
    assert!(done.said.contains(&format!("{TITLE}（条目 {}）", built(&done)[0])) && done.said.contains("- 10.5555/nope：没查到"), "{}", done.said);
    // 同一张卡再做一次（别处已经加了同一篇）：跳过，不重复建
    let id = built(&done)[0];
    let again = t.apply(&p).unwrap();
    assert!(built(&again).is_empty() && again.items.is_empty() && !again.row.undoable);
    assert_eq!((status(&again.results), again.results[1].item), (vec!["not_found", "exists"], Some(id)));
    assert!(again.said.contains("加了 0 条") && again.said.contains(&format!("已经在库里：《{TITLE}》（条目 {id}）")), "{}", again.said);
    assert_eq!(all_items(&t.e), 1);
}

/// 标志 5：撤得干净，重做也回得来
#[test]
fn undo_takes_the_whole_item_away() {
    let t = tool("add-undo");
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    let found = || t.e.state.with_db(|c| crate::search::query(c, "efficacy")).unwrap().map_or(0, |m| m.len());
    let id = t.add(&[DOI]).0[0];
    assert_eq!(found(), 1);
    // 模拟服务没接 OpenAlex：补一行，和字段来源一起看重做回不回得来
    t.e.state.with_db(|c| c.execute("INSERT INTO item_openalex (item_id, doi, openalex_id, refs, fetched_at) VALUES (?1, ?2, 'W777', '[\"W1\"]', '2026-12-24T00:00:00.000Z')", params![id, DOI]).map_err(err)).unwrap();
    let before = whole(&t.e, id);
    assert!(!t.e.sources(id).is_empty() && !before["openalex"].is_null());
    let done = crate::edit::commands::step_back(&t.e.state, false).unwrap();
    assert_eq!(done.label.as_deref(), Some("Claude · 加文献"));
    assert_eq!(found(), 0);
    t.untouched();
    for _ in 0..2 {
        crate::edit::commands::step_back(&t.e.state, true).unwrap();
        assert_eq!((all_items(&t.e), found()), (1, 1));
        assert_eq!(whole(&t.e, id), before, "字段来源、OpenAlex 记录也回来");
        crate::edit::commands::step_back(&t.e.state, false).unwrap();
        t.untouched();
    }
}

/// 标志 7：普通网页取题名、作者、日期、网站名；正文里的 DOI 不认；不存快照
#[test]
fn a_plain_page_becomes_a_webpage_item() {
    let t = tool("add-page");
    t.page(
        REPORT,
        "<title>2024 年就业形势报告</title><meta property=\"og:site_name\" content=\"示例市统计局\"><meta name=\"author\" content=\"示例市统计研究院\"><meta property=\"article:published_time\" content=\"2024-12-01T08:00:00+08:00\">",
        &format!("<h1>2024 年就业形势报告</h1><p>参考 https://doi.org/{DOI} 的做法。</p>"),
    );
    let (ids, rest) = t.add(&[REPORT]);
    assert!(rest.is_empty(), "{rest:?}");
    let id = ids[0];
    assert_eq!(t.ty(id), "webpage");
    let f = |k: &str| t.e.field(id, k);
    assert_eq!((f("title").as_deref(), f("url").as_deref(), f("websiteTitle").as_deref()), (Some("2024 年就业形势报告"), Some(REPORT), Some("示例市统计局")));
    assert_eq!(f("date").map(|d| text::split_multipart(&d).1).as_deref(), Some("2024-12-01"));
    assert_eq!(f("accessDate"), Some(text::local_day(&text::now_iso())));
    assert_eq!(f("DOI"), None);
    assert_eq!(t.e.item(id).creators.iter().map(|c| c.literal.clone().unwrap_or_default()).collect::<Vec<_>>(), ["示例市统计研究院"]);
    assert_eq!(t.e.sources(id)["title"], ("lookup".into(), Some("web".into())));
    assert!(t.e.fake.calls().is_empty(), "正文里的 DOI 没拿去查");
    assert_eq!((t.count("SELECT COUNT(*) FROM web_pages"), t.count("SELECT COUNT(*) FROM import_queue")), (0, 0));
    // 同网址（换了 http、末尾的斜杠、锚点）：已在，不再取
    let fetched = t.site.fetched.lock().unwrap().len();
    let again = format!("{}#part-2", REPORT.replace("https", "http"));
    assert_eq!(status(&t.add(&[&again, REPORT]).1), ["exists", "exists"]);
    assert_eq!(t.site.fetched.lock().unwrap().len(), fetched);
}

/// 标志 7：`<meta>` 里标了编号的照编号入库；网址里多出一截的 DOI 查不到就看页面
#[test]
fn a_page_that_marks_its_doi_goes_in_by_the_doi() {
    let t = tool("add-page-doi");
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    t.miss(&net::doi_url(&format!("{DOI}/full")));
    let url = format!("https://journal.example.invalid/doi/{DOI}/full");
    t.page(&url, &format!("<title>页面自己的题名</title><meta name=\"dc.identifier\" content=\"doi:{DOI}\">"), "");
    let (ids, rest) = t.add(&[&url]);
    assert!(rest.is_empty(), "{rest:?}");
    assert_eq!(t.ty(ids[0]), "journalArticle");
    assert_eq!((t.e.field(ids[0], "title").as_deref(), t.e.field(ids[0], "DOI").as_deref()), (Some(TITLE), Some(DOI)));
    // 标的编号查不到：照网页建，那个编号不写进去
    t.miss(&net::doi_url("10.5555/gone"));
    t.page(REPORT, "<title>一份报告</title><meta name=\"citation_doi\" content=\"10.5555/gone\">", "");
    let (ids, rest) = t.add(&[REPORT]);
    assert!(rest.is_empty(), "{rest:?}");
    assert_eq!((t.ty(ids[0]).as_str(), t.e.field(ids[0], "DOI")), ("webpage", None));
}

/// 标志 7：没题名的、取不到的、是文件的都不建
#[test]
fn pages_without_a_title_or_out_of_reach_are_not_added() {
    let t = tool("add-page-none");
    t.page(REPORT, "", "");
    let (ids, rest) = t.add(&[REPORT, "https://stats.example.invalid/missing", "https://stats.example.invalid/report.pdf"]);
    assert!(ids.is_empty());
    assert_eq!(status(&rest), ["not_found"; 3], "{rest:?}");
    assert!(rest[0].note.contains("没有题名") && rest[1].note.contains("404") && rest[2].note.contains("不收文件"), "{rest:?}");
    assert!(rest.iter().all(|l| !l.note.contains("via")), "不带给别的工具的建议：{rest:?}");
    t.site.down.store(true, Ordering::SeqCst);
    let (_, rest) = t.add(&["https://other.example.invalid/x"]);
    assert_eq!(status(&rest), ["offline"], "{rest:?}");
    t.untouched();
}

/// 网站把 lang 写成 en 的中文网页：语言以题名为准
#[test]
fn a_wrong_page_language_gives_way_to_the_title() {
    let t = tool("add-lang");
    let url = "https://stats.example/gb";
    t.site.pages.lock().unwrap().insert(url.into(), format!("<!doctype html><html lang=\"en\"><head><title>年度统计公报</title></head><body><article>{}</article></body></html>", "<p>这一段多写一些字，让正文够长，全年就业形势总体稳定，技能人才的需求继续增加。</p>".repeat(4)));
    let (ids, _) = t.add(&[url]);
    assert_eq!(t.e.state.with_db(|c| crate::fields::load(c, ids[0])).unwrap().get("language").map(String::as_str), Some("zh"));
}

/// 站主点了停：查好的也一条不加；点头以后、写之前停的也一样
#[test]
fn stopping_leaves_the_whole_batch_out() {
    let t = tool("add-stop");
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    t.page(REPORT, "<title>一份报告</title>", "");
    let ready = t.plan(json!({ "ids": [DOI] }));
    *t.site.stop_at.lock().unwrap() = Some(REPORT.into());
    let e = t.doing(|d| changes::plan(d, "pith_library_add", &json!({ "ids": [DOI, REPORT] }))).unwrap_err();
    assert_eq!(e, add::STOPPED);
    assert_eq!(t.apply(&ready).unwrap_err(), add::STOPPED);
    t.untouched();
    // 没停：照样能加
    t.site.stop.store(false, Ordering::SeqCst);
    assert_eq!(built(&t.apply(&ready).unwrap()).len(), 1);
}

/// 一批里有一条写不进去：整批退回，什么都不留
#[test]
fn one_failure_rolls_the_whole_batch_back() {
    let t = tool("add-rollback");
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    t.page(REPORT, "<title>写不进去的一份</title>", "");
    let p = t.plan(json!({ "ids": [DOI, REPORT] }));
    assert_eq!(p.items.len(), 2);
    t.e.state.with_db(|c| c.execute_batch("CREATE TRIGGER no_second BEFORE INSERT ON item_fields WHEN NEW.value = '写不进去的一份' BEGIN SELECT RAISE(ABORT, 'no'); END;").map_err(err)).unwrap();
    assert!(t.apply(&p).is_err());
    t.untouched();
    assert_eq!(t.e.state.with_db(|c| crate::search::query(c, "efficacy")).unwrap().map_or(0, |m| m.len()), 0);
}

/// 给的 DOI、题录里的 DOI、arXiv 号都拿来比：预印本和正式版两个先后、同批和分批
#[test]
fn a_preprint_and_its_published_version_are_one_paper() {
    const AS_DOI: &str = "https://doi.org/10.48550/arXiv.2101.00001";
    for (name, first, second) in [("pre", "2101.00001", DOI), ("pub", DOI, "2101.00001"), ("doi", AS_DOI, DOI), ("doi-last", DOI, AS_DOI)] {
        for batch in [true, false] {
            let t = tool(&format!("add-versions-{name}-{batch}"));
            t.e.fake.on(ARXIV_API, &arxiv_atom(), ARXIV_API);
            t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
            // 带着 allow_duplicate：靠的是编号，不是题名年份
            let calls: Vec<Value> = if batch { vec![json!([first, second])] } else { vec![json!([first]), json!([second])] };
            let mut last = Vec::new();
            for ids in calls {
                let p = t.plan(json!({ "ids": ids, "allow_duplicate": true }));
                last = if p.items.is_empty() { lines(&p) } else { t.apply(&p).unwrap().results };
            }
            let l = last.last().unwrap();
            assert_eq!((l.status.as_str(), l.item.is_some(), all_items(&t.e)), ("exists", true, 1), "{name} {batch} {last:?}");
        }
    }
    // 旧 DOI 查到的题录写着现在的 DOI
    const ALIAS: &str = "10.5555/old.alias";
    let t = tool("add-alias");
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    t.e.fake.on(&net::doi_url(ALIAS), &csl(), CROSSREF_FINAL);
    // 两份计划先后做：第二份提交前认出来，带上条目号
    let (a, b) = (t.plan(json!({ "ids": [DOI], "allow_duplicate": true })), t.plan(json!({ "ids": [ALIAS], "allow_duplicate": true })));
    let id = built(&t.apply(&a).unwrap())[0];
    let r = t.apply(&b).unwrap().results;
    assert_eq!((status(&r), r[0].item, all_items(&t.e)), (vec!["exists"], Some(id), 1));
}

/// 库里那条只是提到这个 arXiv 号的不算同一篇；自己写明的算
#[test]
fn only_an_items_own_arxiv_number_counts() {
    let t = tool("add-arxiv-own");
    let id = t.e.state.with_db(|c| crate::edit::item_create(c, "report", None)).unwrap();
    let hit = |field: &str, value: &str| {
        t.e.state.with_db(|c| {
            c.execute("DELETE FROM item_fields WHERE item_id = ?1", [id]).map_err(err)?;
            c.execute("INSERT INTO item_fields (item_id, field, value) VALUES (?1, ?2, ?3)", params![id, field, value]).map_err(err)?;
            by_ids(c, &Found { arxiv: Some("2101.00001".into()), ..Default::default() }, &[])
        }).unwrap().is_some()
    };
    for (field, value, same) in [
        ("extra", "Related work: arXiv:2101.00001", false),
        ("extra", "arXiv:2101.000019", false),
        ("extra", "tex.x: 1\narXiv: 2101.00001v3 [cs.CL]", true),
        ("extra", "arXiv:2101.00001XYZ", false),
        ("archiveID", "arXiv:2101.00001", true),
        ("archiveID", "2101.00001v2", true),
        ("archiveID", "arXiv:2101.00001abc", false),
        ("url", "https://arxiv.org/html/2101.00001v3", true),
        ("url", "https://arxiv.org/abs/2101.00001not-it", false),
        ("url", "https://blog.example.invalid/notes-on-2101.00001", false),
        ("url", "https://blog.example.invalid/?ref=https://arxiv.org/abs/2101.00001", false),
        ("url", "http://www.arxiv.org/pdf/2101.00001v2.pdf", true),
    ] {
        assert_eq!(hit(field, value), same, "{field} {value}");
    }
    // 旧式的号，不带「arXiv:」
    for value in ["hep-th/9901001", "hep-th/9901001v2", "arXiv:hep-th/9901001"] {
        let got = t.e.state.with_db(|c| {
            c.execute("UPDATE item_fields SET field = 'archiveID', value = ?2 WHERE item_id = ?1", params![id, value]).map_err(err)?;
            by_ids(c, &Found { arxiv: Some("hep-th/9901001".into()), ..Default::default() }, &[])
        });
        assert_eq!(got.unwrap(), Some(id), "{value}");
    }
}

/// 出卡以后库变了：没上卡的那几行（已在、重名、同批重复）也照写的那一刻说
#[test]
fn lines_left_off_the_card_are_checked_again() {
    let (second, third) = ("10.5555/rl.test.2", "10.5555/rl.test.3");
    let t = tool("add-recheck");
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    t.e.fake.on(&net::doi_url(second), &csl().replace(DOI, second), CROSSREF_FINAL);
    t.e.fake.on(&net::doi_url(third), &csl().replace(DOI, third).replace(TITLE, "New paper"), CROSSREF_FINAL);
    let p = t.plan(json!({ "ids": [DOI, DOI, second, third] }));
    let id = t.add(&[second]).0[0];
    for last in ["added", "exists"] {
        let r = t.apply(&p).unwrap().results;
        assert_eq!(status(&r), ["duplicate", "duplicate", "exists", last]);
        assert_eq!((r[2].item, &r[0].candidates, &r[1].candidates), (Some(id), &vec![id], &vec![id]), "{r:?}");
    }
    // 计划时还在、写之前进了回收站的：不说「已在」，也不自己补建
    t.page(REPORT, "<title>一份报告</title>", "");
    let p = t.plan(json!({ "ids": [second, DOI, REPORT] }));
    assert_eq!(status(&lines(&p)), ["exists", "duplicate"]);
    t.e.state.with_db(|c| crate::edit::trash(c, &[crate::edit::Target::item(id)])).unwrap();
    let r = t.apply(&p).unwrap().results;
    assert_eq!(status(&r), ["removed", "removed", "added"]);
    assert!(r[0].item.is_none() && r[1].candidates.is_empty() && r[0].note.contains("移走") && r[0].note.contains("再加一次"), "{r:?}");
}

/// 同一个编号的几行：题名、作者、年份是同一份最新的
#[test]
fn lines_of_one_number_show_the_same_record() {
    let t = tool("add-one-record");
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    let p = t.plan(json!({ "ids": [DOI, DOI] }));
    let same = |r: &[Line]| assert_eq!((r[0].item, &r[0].title, &r[0].authors, r[0].year), (r[1].item, &r[1].title, &r[1].authors, r[1].year));
    let id = t.add(&[DOI]).0[0];
    t.e.state.with_db(|c| crate::edit::item_update(c, id, &serde_json::from_value(json!({ "fields": { "title": "Updated" } })).unwrap())).unwrap();
    let r = t.apply(&p).unwrap().results;
    assert_eq!((status(&r), r[1].title.as_deref()), (vec!["exists", "exists"], Some("Updated")));
    same(&r);
    // 正常加的也一样
    t.e.state.with_db(|c| crate::edit::trash(c, &[crate::edit::Target::item(id)])).unwrap();
    let r = t.apply(&p).unwrap().results;
    assert_eq!(status(&r), ["added", "exists"]);
    same(&r);
}

/// 编号认得准：写法不同的认，两个编号、写错的不认
#[test]
fn numbers_are_read_exactly() {
    let one = |s: &str| add::identify(s).map(|(k, f, _)| (k, f.doi.or(f.arxiv).or(f.isbn)));
    for (input, kind, id) in [
        ("https://DOI.ORG/10.5555/rl.test.1?utm_source=x#top", "doi", Some(DOI)),
        ("ＤＯＩ：１０．５５５５／ｒｌ．ｔｅｓｔ．１", "doi", Some(DOI)),
        ("DOI: https://doi.org/10.5555/rl.test.1", "doi", Some(DOI)),
        ("https://doi.org/10.5555/sample(2024)", "doi", Some("10.5555/sample(2024)")),
        ("10.5555/rl.test.1。", "doi", Some(DOI)),
        ("10.5555/rl.test.1.", "doi", Some(DOI)),
        ("arXiv:2101.00001V2", "arxiv", Some("2101.00001")),
        ("2101.00001V2", "arxiv", Some("2101.00001")),
        ("10.48550/ARXIV.2101.00001", "arxiv", Some("2101.00001")),
        ("arXiv:hep-th/9901001", "arxiv", Some("hep-th/9901001")),
        ("https://proxy.example.invalid/login?next=https%3A%2F%2Fdoi.org%2F10.5555%2Frl.test.1", "url", None),
        ("https://proxy.example.invalid/login?u=https://doi.org/10.5555/rl.test.1", "url", None),
        ("https://journal.example.invalid/article?id=10.5555/rl.test.1&x=1", "url", Some(DOI)),
        ("https://journal.example.invalid/article?DOI=10.5555%2Frl.test.1#top", "url", Some(DOI)),
        ("https://journal.example.invalid/doi/10.5555/rl.test.1?q=arXiv:2101.00001", "url", Some(DOI)),
        ("https://blog.example.invalid/?q=arXiv:2101.00001", "url", None),
        ("https://blog.example.invalid/?q=10.5555/rl.test.1", "url", None),
        ("https://blog.example.invalid/x#10.5555/rl.test.1", "url", None),
        ("https://arxiv.org/html/2101.00001v3", "arxiv", Some("2101.00001")),
        ("https://arxiv.org/pdf/2101.00001v3.pdf", "arxiv", Some("2101.00001")),
        ("https://arxiv.org/abs/hep-th/9901001v2/", "arxiv", Some("hep-th/9901001")),
        ("https://arxiv.org/abs/2101.00001not-it", "url", None),
        ("arXiv:2101.00001v2 [cs.CL]", "arxiv", Some("2101.00001")),
        ("https://shop.example.invalid/ISBN9780262035613", "url", None),
        ("978 0 262 03561 3", "isbn", Some("9780262035613")),
        ("https://proxy.example.invalid/q?ids=10.5555/a,10.5555/b", "url", None),
    ] {
        assert_eq!(one(input), Ok((kind.to_string(), id.map(String::from))), "{input}");
    }
    for input in ["10.5555/a;10.5555/b", "10.5555/a；arXiv:2101.00001", "10.5555/a 10.5555/a", "arXiv:2101.000019", "2101.000019", "arXiv:2101.00001abc", "2101.00001v2x", "arXiv:hep-th/9901001x", "10.5555/a ISBN 978 0 262 03561 3", "https://doi.org/10.5555/a,10.5555/b", "https://arxiv.org/abs/2101.00001,2101.00002", "ISBN 978 0 262 03561 3 / ISBN 0 306 40615 2"] {
        assert!(one(input).is_err(), "{input} {:?}", one(input));
    }
}

/// 比网址：查询参数末尾的斜杠是参数的一部分，默认端口不算
#[test]
fn urls_are_compared_without_losing_the_query() {
    let key = |u: &str| url_key(u).unwrap();
    assert_eq!(key("http://a.example.invalid:80/x/#p"), key("https://a.example.invalid:443/x"));
    assert_ne!(key("https://a.example.invalid/x?u=/a/"), key("https://a.example.invalid/x?u=/a"));
    assert_ne!(key("https://a.example.invalid:8443/x"), key("https://a.example.invalid/x"));
}

/// 只有 `<head>` 写了题录、正文是空的页：照样取得到题名和编号
#[test]
fn a_page_with_only_a_head_still_gives_its_title() {
    let t = tool("add-head-only");
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    let shell = |head: &str| format!("<!doctype html><html><head><meta charset=\"utf-8\">{head}</head><body></body></html>");
    let other = "https://stats.example.invalid/app";
    t.site.pages.lock().unwrap().insert(REPORT.into(), shell("<title>只有头部的报告</title>"));
    t.site.pages.lock().unwrap().insert(other.into(), shell(&format!("<title>页面</title><meta name=\"citation_doi\" content=\"{DOI}\">")));
    let (ids, rest) = t.add(&[REPORT, other]);
    assert!(rest.is_empty(), "{rest:?}");
    assert_eq!((t.ty(ids[0]).as_str(), t.e.field(ids[0], "title").as_deref()), ("webpage", Some("只有头部的报告")));
    assert_eq!(t.ty(ids[1]), "journalArticle");
}

/// 署名里的后缀留给前一个人
#[test]
fn a_suffix_in_a_byline_stays_with_its_name() {
    let t = tool("add-suffix");
    t.page(REPORT, "<title>一份报告</title><meta name=\"author\" content=\"Martin King, Jr., Jane Doe, John Smith III\">", "");
    let (ids, _) = t.add(&[REPORT]);
    let got: Vec<_> = t.e.item(ids[0]).creators.into_iter().map(|c| (c.family.unwrap_or_default(), c.given.unwrap_or_default())).collect();
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(got[0].0.contains("King") && format!("{:?}", got[0]).contains("Jr") && got[1] == ("Doe".into(), "Jane".into()) && got[2].0.contains("Smith"), "{got:?}");
}

/// 文献库「按编号添加」：和工具同一套切、查、建；没成的不留空条目；放进当前集合；一次撤回
#[test]
fn adding_by_hand_goes_the_same_way() {
    let t = tool("add-by-hand");
    const BAD: &str = "10.5555/rl.missing";
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    t.e.fake.on(BOOK_API, &book(), BOOK_API);
    t.miss(&net::doi_url(BAD));
    t.page(REPORT, "<title>一份报告</title>", "");
    let coll = t.e.state.with_db(|c| crate::edit::collection_create(c, "新书", None)).unwrap();
    let cancel = AtomicBool::new(false);
    let page = |u: &str| crate::web::page_meta(&t.web, &t.e.state, u, None, &cancel);
    let net = add::Net { http: t.e.fake.as_ref(), openalex: None, email: None, page: &page, cancel: &cancel };
    let add = |s: &str| add::by_hand(&t.e.state, s, Some(coll), &net, &mut Pacer::immediate());
    // 查到了写不进去（集合没了）：一条都不留
    assert!(add::by_hand(&t.e.state, DOI, Some(coll + 9), &net, &mut Pacer::immediate()).is_err());
    assert_eq!(t.e.items(), Vec::<i64>::new());

    let r = add(&format!("DOI\n{DOI}，https://doi.org/{}, ISBN 978 0 262 03561 3 {REPORT} {BAD},{BAD} arXiv:2101.000019 随手写的", DOI.to_uppercase())).unwrap();
    assert_eq!((r.created.len(), r.existing.len()), (3, 0), "{r:?}");
    assert_eq!((r.not_found, r.offline, r.invalid), (vec![BAD.to_string()], vec![], vec!["arXiv:2101.000019".to_string(), "随手写的".into()]));
    assert_eq!(r.created.iter().map(|i| t.ty(*i)).collect::<Vec<_>>(), ["journalArticle", "book", "webpage"]);
    let filed = || t.count(&format!("SELECT COUNT(*) FROM collection_items WHERE collection_id = {coll}"));
    assert_eq!((t.e.items().len(), filed()), (3, 3));

    // 已有的认出来，断网的不建
    t.e.fake.offline.store(true, Ordering::SeqCst);
    let again = add(&format!("{DOI} 9780262035613 978-0-262-03561-3 10.5555/other arXiv:2101.00001v2")).unwrap();
    assert_eq!(again.existing.iter().map(|e| e.item_id).collect::<Vec<_>>(), r.created[..2]);
    assert_eq!((again.created.len(), again.offline), (0, vec!["10.5555/other".to_string(), "arXiv:2101.00001v2".into()]));
    assert_eq!(t.e.items().len(), 3);

    // 跟着写的中文说明不算编号里的，也不发出去查
    for (text, rest) in [(format!("{DOI}，页码：16-32"), "页码：16-32"), (format!("DOI：{DOI}。另见附录"), "另见附录"), (format!("https://doi.org/{DOI}；第三章"), "第三章"), (format!("{DOI}（见附录）"), "见附录")] {
        let r = add(&text).unwrap();
        assert_eq!((r.existing.len(), r.offline.len(), r.invalid), (1, 0, vec![rest.to_string()]), "{text}");
    }

    assert_eq!(crate::edit::commands::step_back(&t.e.state, false).unwrap().label.as_deref(), Some("按编号添加"));
    assert_eq!((t.e.items().len(), filed()), (0, 0));
    assert!(add("随手写的").is_err() && add("@article{a, title={T}, doi={10.5555/x}}").is_err() && add(&(0..51).map(|i| format!("10.5555/{i}00 ")).collect::<String>()).is_err());
}

/// 编号后面跟着中文说明的只查编号；写成全角的 DOI、网址里的查询串不切断
#[test]
fn a_remark_after_an_id_is_cut_and_the_id_stays_whole() {
    const SICI: &str = "10.1002/(SICI)1097-0258(19980815)17:15<1661::AID-SIM968>3.0.CO;2-2";
    let doi = |s: &str| add::identify(s).map(|(_, f, _)| f.doi.unwrap_or_default());
    for tail in ["，见附录", "；第三章", "（见附录）", "（2024年修订）", "。", "、第 3 页"] {
        assert_eq!(doi(&format!("10.5555/rl.x{tail}")).as_deref(), Ok("10.5555/rl.x"), "{tail}");
        assert_eq!(pieces(&format!("10.5555/rl.x{tail}"))[0].1, Some(("doi", "10.5555/rl.x".into())), "{tail}");
    }
    for (written, id) in [(SICI.replace(';', "；"), SICI), ("10.1016/S0140-6736（05）66978-5".into(), "10.1016/S0140-6736(05)66978-5")] {
        assert_eq!(doi(&written).as_deref(), Ok(id));
        assert_eq!(pieces(&written), [(written.clone(), Some(("doi", id.to_string())))]);
    }
    assert_eq!(doi("DOI: https://doi.org/10.1016/S0140-6736（05）66978-5").as_deref(), Ok("10.1016/S0140-6736(05)66978-5"));
    let link = "https://example.org/?q=论文（10.5555/abc）";
    assert_eq!(pieces(link), [(link.to_string(), Some(("url", link.to_string())))]);
    let link = "https://doi.org/10.5555/a?title=甲，乙";
    assert_eq!(pieces(link), [(link.to_string(), Some(("doi", "10.5555/a".into())))]);
}

#[test]
fn verified_record_preview_permissions_duplicates_and_undo() {
    use crate::pith_tools::{Client, Ctx, Origin, call};
    let t = tool("verified-original");
    t.e.lookups(false);
    let local = Ctx::outside(&t.e.state, Client::new("Claude"), Origin::Local);
    let cloud = Ctx::outside(&t.e.state, Client::new("Claude-AI"), Origin::Cloud);
    let file = t.e.pdf("scan.pdf", &["Old Title"]);
    let mut args = json!({"dry_run":true, "records":[{"type":"book","title":"原典","date":"1837","file":file,
        "source":"扫描件书名页","fields":{"DOI":"10.5555/old","extra":"初版","ISBN":"9780262035613"},
        "creators":[{"family":"Kirby","given":"E. D."},{"name":"WHO","role":"editor"}]}]});
    let run = |v: &Value, ctx: &Ctx| call("pith_library_add", v, ctx).unwrap().data;
    assert_eq!(run(&args, &cloud)["results"][0]["status"], "invalid");
    let dry = run(&args, &local);
    assert_eq!(dry["results"][0]["status"], "preview", "{dry}");
    assert_eq!(dry["results"][0]["preview"]["date"], "1837");
    assert_eq!(dry["results"][0]["preview"]["file"], json!(file));
    assert_eq!(all_items(&t.e), 0);
    assert_eq!(t.count("SELECT COUNT(*) FROM files"), 0);
    let studio = t.e.state.studio();
    std::fs::create_dir_all(studio.root.join("Sources")).unwrap();
    std::fs::copy(&file, studio.root.join("Sources/copy.pdf")).unwrap();
    args["records"][0]["file"] = json!("Sources/copy.pdf");
    args["dry_run"] = json!(false);
    let done = run(&args, &cloud);
    let id = done["results"][0]["item"].as_i64().unwrap_or_else(|| panic!("{done}"));
    assert_eq!(t.e.field(id, "extra").unwrap(), "初版\n核实：扫描件书名页");
    assert_eq!(t.e.field(id, "DOI").unwrap(), "10.5555/old");
    assert_eq!(t.e.item(id).attachments.len(), 1);
    assert_eq!(t.e.item(id).date.as_deref(), Some("1837"));
    assert!(t.e.fake.calls().is_empty());
    let copy = json!({"type":"book","title":"另一题名","file":file,"source":"封面","creators":[]});
    let dup = run(&json!({"records":[copy]}), &local);
    assert_eq!(dup["results"][0]["item"], id);
    assert_eq!(dup["results"][0]["status"], "exists");
    assert_eq!(run(&json!({"records":[copy],"allow_duplicate":true}), &local)["changed"], 1);
    for _ in 0..2 { crate::edit::commands::step_back(&t.e.state, false).unwrap(); }
    assert_eq!(all_items(&t.e), 0);
    assert_eq!(t.count("SELECT COUNT(*) FROM attachments"), 0);
    assert_eq!(std::fs::read(file).unwrap(), std::fs::read(studio.root.join("Sources/copy.pdf")).unwrap());
}

#[test]
fn records_expand_override_and_fail_individually() {
    let t = tool("verified-mixed");
    let bib = "@book{a,title={One},author={Doe, Jane},year={1837}}\n@book{b,title={Two},year={1850}}";
    let ris = "TY  - BOOK\nTI  - Three\nAU  - Smith, Ann\nPY  - 1837\nER  - \n";
    let args = json!({"ids":["bad"], "records":[{"bibtex":bib,"source":"馆藏目录","fields":{"publisher":"手写"}},
        {"ris":ris,"title":"新题","date":"1841","creators":[{"name":"学会"}],"source":"目录"},
        {"title":"缺依据","type":"book","creators":[]},{"type":"book","title":"One","date":"1837","creators":[],"source":"目录"},
        {"type":"book","title":"错作者","creators":[{}],"source":"封面"},{"type":"book","title":"附件","creators":[],"source":"目录","file":"bad.exe"}]});
    let p = t.plan(args);
    assert_eq!(p.items.len(), 3, "{:?}", p.rest);
    let a = t.apply(&p).unwrap();
    assert_eq!(status(&a.results), ["invalid","added","added","added","invalid","duplicate","invalid","invalid"]);
    let first = a.results[1].item.unwrap();
    assert_eq!(t.e.field(first, "publisher").as_deref(), Some("手写"));
    assert_eq!(t.e.item(first).creators[0].family.as_deref(), Some("Doe"));
    let last = t.e.item(a.results[3].item.unwrap());
    assert_eq!(last.title.as_deref(), Some("新题"));
    assert_eq!(last.date.as_deref(), Some("1841"));
    assert_eq!(last.creators[0].literal.as_deref(), Some("学会"));
    assert!(t.doing(|d| changes::plan(d, "pith_library_add", &json!({"ids":vec!["bad";9],"records":[{"bibtex":bib,"source":"目录"}]}))).is_err());
}

#[test]
fn creator_group_checks_final_type_and_is_undoable() {
    use crate::pith_tools::{Client, Ctx, Origin, call};
    let t = tool("creator-group");
    let ctx = Ctx::outside(&t.e.state, Client::new("Claude"), Origin::Local);
    let id = built(&t.apply(&t.plan(json!({"records":[{"type":"book","title":"Test","creators":[{"name":"WHO"}],"source":"封面"}]}))).unwrap())[0];
    let update = "pith_library_update";
    let group = json!([{"family":"Kirby","given":"E. D."},{"family":"Glenn","given":"M. J."},{"role":"bookAuthor","name":"WHO"}]);
    let args = json!({"changes":[{"id":id,"field":"creators","creators":group,"rev":t.rev(id)},{"id":id,"field":"itemType","value":"bookSection"}]});
    let plan = t.doing(|d| changes::plan(d, update, &args)).unwrap();
    assert_eq!(plan.items[0].before.as_deref(), Some("WHO"));
    assert_eq!(plan.items[0].after.as_deref(), Some("Kirby, E. D.; Glenn, M. J.; WHO（bookAuthor）"));
    assert!(t.doing(|d| changes::apply(d, &plan, &["1".into()])).is_err());
    for bad in [json!([{}]), json!([{"name":"a","family":"b"}]), json!([{"role":"wrong","name":"a"}]), group, json!(vec![json!({"name":"a"});add::MAX_CREATORS + 1])] {
        let err = t.doing(|d| changes::plan(d, update, &json!({"changes":[{"id":id,"field":"title","value":"changed"},{"id":id,"field":"creators","creators":bad,"rev":t.rev(id)}]}))).unwrap_err();
        assert!(err.contains("第 2 项") && err.contains("creators"), "{err}");
    }
    assert_eq!(t.e.item(id).title.as_deref(), Some("Test"));
    assert_eq!(call(update, &args, &ctx).unwrap().data["changed"], 2);
    let detail = call("pith_library_item", &json!({"id":id}), &ctx).unwrap();
    assert_eq!(detail.data["creators"][2]["role"], "bookAuthor");
    assert_eq!(detail.data["creators"][0]["role"], "author");
    assert!(detail.text.contains("bookAuthor"));
    let clear = json!({"changes":[{"id":id,"field":"creators","creators":[],"rev":t.rev(id)}]});
    assert_eq!(call(update, &clear, &ctx).unwrap().data["changed"], 1);
    assert!(t.e.item(id).creators.is_empty());
    crate::edit::commands::step_back(&t.e.state, false).unwrap();
    assert_eq!(t.e.item(id).creators.len(), 3);
    crate::edit::commands::step_back(&t.e.state, false).unwrap();
    assert_eq!(t.e.item(id).creators[0].literal.as_deref(), Some("WHO"));
}

#[test]
fn attachment_changes_after_ask_skip_only_the_affected_item() {
    let t = tool("verified-recheck");
    let file = t.e.pdf("old.pdf", &["v1"]);
    let invalid = t.e.pdf("bad.exe", &["unsupported"]);
    let p = t.plan(json!({"records":[
        {"type":"book","title":"旧稿","source":"首页","creators":[],"file":file},
        {"type":"book","title":"另一篇","source":"首页","creators":[]},
        {"type":"book","title":"不支持","source":"首页","creators":[],"file":invalid}]}));
    assert_eq!(p.items.len(), 2);
    assert!(lines(&p)[0].note.contains("支持"));
    t.e.pdf("old.pdf", &["v2"]);
    let applied = t.apply(&p).unwrap();
    assert_eq!(status(&applied.results), ["invalid","added","invalid"]);
    assert_eq!(all_items(&t.e), 1);
    assert_eq!(t.count("SELECT COUNT(*) FROM files"), 0);
    assert_eq!(t.count("SELECT COUNT(*) FROM attachments"), 0);
}

#[test]
fn verified_original_moves_with_history() {
    let t = tool("record-history");
    let file = t.e.pdf("book.pdf", &["Book"]);
    let mcp = AppState::open_for_tools(t.e.state.paths.clone()).unwrap();
    let ctx = crate::pith_tools::Ctx::outside(&mcp, crate::pith_tools::Client::new("Claude"), crate::pith_tools::Origin::Local);
    let args = json!({"records":[{"type":"book","title":"Book","creators":[],"source":"扫描","file":file}]});
    let out = crate::pith_tools::call("pith_library_add", &args, &ctx).unwrap();
    let id = out.data["results"][0]["item"].as_i64().unwrap();
    assert_eq!(t.count("SELECT count(*) FROM library_steps"), 1);
    let dir = t.e.state.studio().library().join(id.to_string());
    let stored = dir.read_dir().unwrap().next().unwrap().unwrap().path();
    let original = std::fs::read(&stored).unwrap();
    let mut changed = original.clone();
    changed[0] ^= 1;
    crate::originals::remove_read_only(&stored);
    std::fs::write(&stored, &changed).unwrap();
    let error = crate::edit::commands::step_back(&t.e.state, false).unwrap_err();
    assert!(error.contains("替换") && error.contains(stored.file_name().unwrap().to_str().unwrap()), "{error}");
    assert_eq!(std::fs::read(&stored).unwrap(), changed);
    assert_eq!(t.count("SELECT count(*) FROM library_steps"), 1);
    assert_eq!(all_items(&t.e), 1);
    std::fs::write(&stored, &original).unwrap();
    crate::edit::commands::step_back(&t.e.state, false).unwrap();
    assert!(!dir.exists());
    let trash = t.e.state.paths.root.join("Trash/Library").read_dir().unwrap().next().unwrap().unwrap().path().join(stored.file_name().unwrap());
    for replacement in [&changed[..], b"short"] {
        std::fs::write(&trash, replacement).unwrap();
        assert!(crate::edit::commands::step_back(&t.e.state, true).unwrap_err().contains("替换"));
        assert_eq!(all_items(&t.e), 0);
        assert!(!stored.exists());
        assert_eq!(std::fs::read(&trash).unwrap(), replacement);
    }
    std::fs::write(&trash, original).unwrap();
    assert!(file.exists());
    // 重做时原位置被占用：不能覆盖，也不能只恢复数据库。
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(&stored, "other").unwrap();
    assert!(crate::edit::commands::step_back(&t.e.state, true).is_err());
    assert_eq!(all_items(&t.e), 0);
    assert_eq!(std::fs::read(&stored).unwrap(), b"other");
    std::fs::remove_file(&stored).unwrap();
    crate::edit::commands::step_back(&t.e.state, true).unwrap();
    assert_eq!(std::fs::read(&stored).unwrap(), std::fs::read(file).unwrap());
    // 站主在 Finder 里拿走了原件：照样撤得回
    crate::originals::remove_read_only(&stored);
    crate::edit::commands::step_back(&t.e.state, false).unwrap();
    assert_eq!(all_items(&t.e), 0);
}

#[test]
fn verified_pdf_after_indexing() {
    let t = tool("record-index");
    let file = t.e.pdf("scan.pdf", &["Scan"]);
    t.apply(&t.plan(json!({"records":[{"type":"book","title":"Scan","creators":[],"source":"扫描","file":file}]}))).unwrap();
    let sha = zotero_import::util::hash_file(&file).unwrap().0;
    t.e.state.with_db(|c| {
        use crate::pdf::{store, PageText, Source};
        store::begin(c, &sha, 1, "now")?;
        store::put_page(c, &sha, &PageText { index: 1, label: None, source: Source::Ocr, text: "Scanned page text.".into() }, "now")?;
        store::finish(c, &sha, "done", None, "now")
    }).unwrap();
    crate::kb::pdf::on_pdf_ready(&t.e.state, &sha).unwrap();
    assert_eq!(t.count("SELECT count(*) FROM passages"), 1);
    t.e.state.with_db(|c| c.execute("INSERT INTO search.kb_vecs SELECT id,'test',1,x'00' FROM passages", []).map_err(err)).unwrap();
    crate::edit::commands::step_back(&t.e.state, false).unwrap();
    assert_eq!(t.count("SELECT count(*) FROM passages"), 0);
    assert_eq!(t.count("SELECT count(*) FROM search.kb_fts"), 0);
    assert_eq!(t.count("SELECT count(*) FROM search.kb_vecs"), 0);
    crate::edit::commands::step_back(&t.e.state, true).unwrap();
    assert_eq!(t.count("SELECT count(*) FROM kb_materials WHERE kind='scan'"), 1);
    assert_eq!(t.count("SELECT count(*) FROM search.kb_fts"), 1);
    // 界面再挂同一个 PDF：已有读字缓存，撤销只清第二份材料。
    let studio = t.e.state.studio();
    let item = t.e.items()[0];
    crate::edit::commands::undoable(&t.e.state, "加附件", |c| crate::edit::attachment_add(c, &studio, Some(item), &file)).unwrap();
    // 后台补表：原行换位置、退为版面文字，新增表格段落。
    t.e.state.with_db(|c| c.execute_batch(
        "UPDATE passages SET seq=9, role='matter' WHERE material_id=(SELECT max(id) FROM kb_materials);
         INSERT INTO passages(material_id,seq,role,text) SELECT max(id),1,'body','新表格' FROM kb_materials;"
    ).map_err(err)).unwrap();
    let table = t.count("SELECT id FROM passages WHERE text='新表格'");
    for (redo, count) in [(false, 1), (true, 3)] {
        crate::edit::commands::step_back(&t.e.state, redo).unwrap();
        assert_eq!(t.count("SELECT count(*) FROM passages"), count);
        assert_eq!(t.count("SELECT count(*) FROM search.kb_fts"), if redo { 2 } else { 1 });
    }
    assert_eq!(t.count("SELECT id FROM passages WHERE text='新表格'"), table);
    assert_eq!(t.count("SELECT count(*) FROM passages WHERE seq=9 AND role='matter'"), 1);
    t.e.state.with_db(|c| c.execute("UPDATE attachments SET title='手改' WHERE id=(SELECT max(id) FROM attachments)", []).map_err(err)).unwrap();
    assert!(crate::edit::commands::step_back(&t.e.state, false).is_err());
    assert_eq!(t.count("SELECT count(*) FROM passages"), 3);
}

#[test]
fn verified_offline_cancel() {
    let t = tool("record-stop");
    t.e.lookups(false);
    t.site.stop.store(true, Ordering::SeqCst);
    assert_eq!(t.doing(|d| changes::plan(d,"pith_library_add",&json!({"records":[{}]}))).err().as_deref(), Some(add::STOPPED));
}

#[test]
fn verified_duplicate_keys() {
    let t = tool("record-keys");
    t.e.fake.on(&net::doi_url(DOI), &csl(), CROSSREF_FINAL);
    let mixed = t.plan(json!({"ids":[DOI],"allow_duplicate":true,"records":[{"type":"book","title":"Other","creators":[],"source":"书","fields":{"DOI":DOI}}]}));
    assert_eq!(status(&add::preview(&mixed).1), ["preview","exists"]);
    let row = json!({"type":"book","title":"Book","creators":[],"source":"书","date":"1837","fields":{"DOI":"10.5555/book","url":REPORT}});
    let p = t.plan(json!({"allow_duplicate":true,"records":[row,row]}));
    assert_eq!(p.items.len(), 1);
    t.apply(&p).unwrap();
    let mut other = row.clone();
    other["fields"] = json!({});
    assert_eq!(t.plan(json!({"allow_duplicate":true,"records":[other,other]})).items.len(), 1);
    for fields in [json!({"url":REPORT}), json!({"DOI":"10.5555/book"}), json!({"extra":"DOI: 10.5555/book"}), json!({"url":"https://doi.org/10.5555/book"})] {
        other["fields"] = fields;
        assert_eq!(status(&lines(&t.plan(json!({"allow_duplicate":true,"records":[other]})))), ["exists"]);
    }
}

#[test]
fn verified_dates_and_extra() {
    let t = tool("record-dates");
    for (ty,key) in [("case","dateDecided"),("statute","dateEnacted"),("patent","issueDate")] {
        let row = json!({"type":ty,"title":ty,"creators":[],"source":"目录","fields":{(key):"1901"}});
        assert_eq!(t.plan(json!({"records":[row,row]})).items.len(), 1);
    }
    let p = t.plan(json!({"records":[{"type":"book","title":"A","creators":[],"source":"目录","fields":{"extra":"DOI: 10.5555/book"}},
        {"type":"book","title":"B","creators":[],"source":"目录","fields":{"url":"https://doi.org/10.5555/book"}}]}));
    assert_eq!(p.items.len(), 1);
}

#[test]
fn verified_note_in_trash() {
    let t = tool("record-note");
    let file = t.e.pdf("book.pdf", &["Book"]);
    let args = json!({"records":[{"type":"book","title":"Book","creators":[],"source":"扫描","file":file}]});
    let studio = t.e.state.studio();
    t.e.state.with_db(|c| {
        crate::edit::attachment_add(c, &studio, None, &file)?;
        c.execute_batch("INSERT INTO notes(id,uid,html,created_at,updated_at) VALUES(1,'note','正文','','');
            UPDATE attachments SET note_id=1").unwrap();
        Ok(())
    }).unwrap();
    assert!(t.plan(args.clone()).items.is_empty());
    t.e.state.with_db(|c| { c.execute_batch("UPDATE notes SET deleted_at='today'").unwrap(); Ok(()) }).unwrap();
    assert_eq!(t.plan(args).items.len(), 1);
}

#[test]
fn verified_paths() {
    use crate::pith_tools::library::original;
    let t = tool("record-paths");
    let s = t.e.state.studio();
    std::fs::create_dir_all(s.sources()).unwrap();
    let path = s.sources().join("x.pdf");
    std::fs::write(&path, "data").unwrap();
    let link = s.sources().join("link.pdf");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(original(&s, path.to_str().unwrap(), true).is_ok());
    assert!(original(&s, "Sources/link.pdf", true).is_err());
    assert!(original(&s, link.to_str().unwrap(), true).is_err());
    let alias = t.e.home.join("alias");
    std::os::unix::fs::symlink(&s.root, &alias).unwrap();
    assert!(original(&crate::Studio::new(alias), "Sources/x.pdf", true).is_ok());
}

#[test]
fn verified_protected_files() {
    let t = tool("record-sealed");
    let s = t.e.state.studio();
    std::fs::create_dir_all(s.library()).unwrap();
    std::fs::write(t.e.home.join("zotero.sqlite"), "").unwrap();
    for dir in [s.library(), t.e.home.clone(), t.e.state.paths.root.clone()] {
        let file = dir.join("x.pdf");
        std::fs::write(&file, "data").unwrap();
        assert!(crate::pith_tools::library::original(&s, file.to_str().unwrap(), false).is_err());
    }
}

#[test]
fn verified_old_creator_card_skips_gone_items() {
    let t = tool("record-stale");
    let ids = built(&t.apply(&t.plan(json!({"records":[{"type":"book","title":"Book","creators":[],"source":"目录"},
        {"type":"book","title":"Live","creators":[],"source":"目录"}]}))).unwrap());
    let id = ids[0];
    for (sql,title) in [("UPDATE items SET deleted_at='now' WHERE id=?1","A"), ("DELETE FROM items WHERE id=?1","B")] {
        t.e.state.with_db(|c| c.execute("UPDATE items SET deleted_at=NULL WHERE id=?1",[id]).map_err(err)).unwrap();
        let mut p = t.doing(|d| changes::plan(d, "pith_library_update", &json!({"changes":[{"id":id,"field":"creators","creators":[{"name":"WHO"}],"rev":t.rev(id)},
            {"id":id,"field":"title","value":"new"},{"id":ids[1],"field":"title","value":title}]}))).unwrap();
        for k in ["previous", "rev"] { p.items[0].op.as_object_mut().unwrap().remove(k); }
        t.e.state.with_db(|c| c.execute(sql,[id]).map_err(err)).unwrap();
        assert_eq!(t.apply(&p).unwrap().items.len(), 1);
        assert_eq!(t.e.item(ids[1]).title.as_deref(), Some(title));
    }
}

#[test]
fn verified_record_fields_and_tags() {
    let t = tool("record-fields");
    let p = t.plan(json!({"records":[{"type":"journalArticle","title":"Paper","source":"目录","creators":[],"fields":{"container":"Nature"}},
        {"type":"case","title":"Case","source":"目录","creators":[],"fields":{"court":"Court","docketNumber":"123"}},
        {"bibtex":"@phdthesis{t,title={Thesis},editor={Doe, Jane},keywords={Alpha}}","source":"目录"},
        {"ris":"TY  - BOOK\nTI  - Book\nKW  - Beta\nER  - \n","source":"目录"},
        {"type":"thesis","title":"Bad","source":"目录","creators":[{"role":"editor","name":"A"}]}]}));
    assert_eq!(p.items.len(), 4, "{:?}", p.rest);
    let a = t.apply(&p).unwrap();
    assert_eq!(t.e.field(a.results[0].item.unwrap(),"publicationTitle").as_deref(), Some("Nature"));
    assert!(a.results[2].note.contains("contributor"));
    assert_eq!(t.e.item(a.results[2].item.unwrap()).creators[0].role, "contributor");
    assert_eq!(t.count("SELECT COUNT(*) FROM tags WHERE name IN ('Alpha','Beta')"), 2);
}

#[test]
fn verified_parser_warning() {
    let t = tool("record-warning");
    let p = t.plan(json!({"records":[{"bibtex":"@book{a,title={Good}}\n@book{bad,title={Oops","source":"目录"}]}));
    assert_eq!(p.items.len(), 1);
    assert!(t.apply(&p).unwrap().results[0].note.contains("跳过"));
    let p = t.plan(json!({"records":[{"ris":"TY  - THES\nTI  - Research\nED  - Doe, Jane\n","source":"目录"}]}));
    let line = &add::preview(&p).1[0];
    assert!(line.note.contains("ER") && line.note.contains("contributor"), "{}", line.note);
}

#[test]
fn verified_card_display() {
    let t = tool("record-display");
    let file = t.e.pdf("book.pdf", &["Book"]);
    let p = t.plan(json!({"records":[{"type":"book","title":"Book","source":"目录","creators":[],"file":file},
        {"bibtex":"@book{a,title={Bad}}","source":"目录","fields":{"bad":1}}]}));
    assert_eq!(p.items[0].after.as_deref(), file.to_str());
    assert_eq!(lines(&p)[0].input, "Bad");
}

#[test]
fn verified_creator_columns() {
    let t = tool("record-columns");
    let id = built(&t.apply(&t.plan(json!({"records":[{"type":"book","title":"Book","creators":[{"name":"Doe, Jane"}],"source":"目录"}]}))).unwrap())[0];
    let p = t.doing(|d| changes::plan(d,"pith_library_update",&json!({"changes":[{"id":id,"field":"creators","creators":[{"family":"Doe","given":"Jane"}],"rev":t.rev(id)}]}))).unwrap();
    assert_ne!(p.items[0].before, p.items[0].after);
}

#[test]
fn verified_schema() {
    let add: Value = serde_json::from_str(include_str!("../../../pith_tools/specs/pith_library_add.json")).unwrap();
    let update: Value = serde_json::from_str(include_str!("../../../pith_tools/specs/pith_library_update.json")).unwrap();
    let props = &add["params"]["properties"];
    assert_eq!(props["dry_run"]["default"], false);
    assert_eq!(props["records"]["items"]["required"], json!(["source"]));
    for arr in [&props["records"], &update["params"]["properties"]["changes"]] {
        assert_eq!(arr["items"]["properties"]["creators"]["maxItems"], add::MAX_CREATORS);
    }
}

#[test]
fn verified_changed_before_staging() {
    let t = tool("record-stage");
    let file = t.e.pdf("book.pdf", &["Book"]);
    let p = t.plan(json!({"records":[{"type":"book","title":"Book","creators":[],"source":"扫描","file":file}]}));
    t.e.pdf("book.pdf", &["Changed"]);
    let lib = t.e.state.studio().library();
    if lib.exists() { std::fs::remove_dir(&lib).unwrap(); }
    std::fs::write(lib, "不可暂存").unwrap();
    assert!(t.apply(&p).unwrap().results[0].note.contains("原件已改变"));
}

#[test]
fn verified_chat_undo_stored_copy() {
    let t = tool("record-chat");
    let file = t.e.pdf("book.pdf", &["Book"]);
    let a = t.apply(&t.plan(json!({"records":[{"type":"book","title":"Book","creators":[],"source":"扫描","file":file}]}))).unwrap();
    t.e.state.history.lock().unwrap().clear();
    let dir = t.e.state.studio().library().join(built(&a)[0].to_string());
    let stored = dir.read_dir().unwrap().next().unwrap().unwrap().path();
    crate::originals::remove_read_only(&stored);
    std::fs::write(&stored, "换过").unwrap();
    assert!(changes::undo(&t.e.state, &a.row.undo).unwrap_err().contains("替换"));
    assert_eq!(all_items(&t.e), 1);
    std::fs::copy(&file, &stored).unwrap();
    changes::undo(&t.e.state, &a.row.undo).unwrap();
    assert!(!t.e.state.studio().library().join(built(&a)[0].to_string()).exists());
    assert!(file.exists());
}

#[test]
fn verified_sections_keep_the_book_isbn_without_matching_the_book() {
    let t = tool("record-sections");
    let mut a = json!({"type":"bookSection","title":"同题","date":"2000","source":"目录","creators":[{"name":"张"}],
        "fields":{"ISBN":"0306406152","DOI":"10.5555/a","url":REPORT}});
    let mut b = a.clone();
    b["fields"]["DOI"] = json!("10.5555/b");
    let mut c = a.clone();
    c["fields"] = json!({"ISBN":"0306406152"});
    c["title"] = json!("另一篇");
    let mut other = c.clone();
    other["creators"] = json!([{"name":"李"}]);
    let p = t.plan(json!({"records":[a,b,c,a,c,other]}));
    assert_eq!(status(&lines(&p)), ["exists","duplicate"]);
    let ids = built(&t.apply(&p).unwrap());
    assert_eq!(ids.len(), 4);
    assert_eq!(t.e.field(ids[0], "ISBN").as_deref(), Some("0306406152"));
    a["fields"]["DOI"] = json!("10.5555/d");
    assert_eq!(t.plan(json!({"records":[a]})).items.len(), 1);
    assert_eq!(status(&lines(&t.plan(json!({"records":[b,c]})))), ["exists","duplicate"]);
    other["creators"] = json!([{"name":"林"}]);
    assert_eq!(t.plan(json!({"records":[other]})).items.len(), 1);
    c["type"] = json!("book");
    c["title"] = json!("全书");
    t.apply(&t.plan(json!({"records":[c]}))).unwrap();
    c["type"] = json!("conferencePaper");
    c["title"] = json!("会议论文");
    assert_eq!(t.plan(json!({"records":[c]})).items.len(), 1);
}

#[test]
fn verified_isbn_checks_before_converting_to_thirteen_digits() {
    let t = tool("record-isbn");
    let mut row = json!({"type":"book","title":"原书","source":"封面","creators":[],"fields":{"ISBN":"9780306406157"}});
    t.apply(&t.plan(json!({"records":[row]}))).unwrap();
    let mut bad = row.clone();
    bad["fields"]["ISBN"] = json!("0306406159");
    let mut long = row.clone();
    long["fields"]["ISBN"] = json!("9780306406158");
    row["fields"]["ISBN"] = json!("0-306-40615-2");
    let p = t.plan(json!({"records":[bad,long,row,{"type":"book","title":"另一本","source":"封面","creators":[]}]}));
    let result = t.apply(&p).unwrap();
    assert_eq!(status(&result.results), ["invalid","invalid","exists","added"]);
    assert!(result.results[..2].iter().all(|l| l.note.contains("校验位")));
}

#[test]
fn creator_and_field_sources_follow_the_edit() {
    use crate::pith_tools::{Client, Ctx, Origin, call};
    let t = tool("creator-sources");
    let ctx = Ctx::outside(&t.e.state, Client::new("Claude"), Origin::Local);
    let id = built(&t.apply(&t.plan(json!({"records":[{"type":"book","title":"Test","creators":[],"source":"封面"}]}))).unwrap())[0];
    t.e.state.with_db(|c| edit::set_source(c, id, "creators", &edit::By::user(), true, "then")).unwrap();
    let before = t.e.sources(id);
    assert!(!before.contains_key("publisher"));
    let args = json!({"changes":[{"id":id,"field":"creators","creators":[{"name":"WHO"}],"rev":t.rev(id)},{"id":id,"field":"publisher","value":"Press"}]});
    assert_eq!(call("pith_library_update", &args, &ctx).unwrap().data["changed"], 2);
    let after = t.e.sources(id);
    assert_eq!(after["creators"].0, "model");
    crate::edit::commands::step_back(&t.e.state, false).unwrap();
    assert_eq!(t.e.sources(id), before);
    assert!(t.e.item(id).creators.is_empty());
    crate::edit::commands::step_back(&t.e.state, true).unwrap();
    assert_eq!(t.e.sources(id), after);
    crate::edit::commands::step_back(&t.e.state, false).unwrap();
    t.e.state.with_db(|c| edit::set_source(c, id, "creators", &edit::By::user(), false, "then")).unwrap();
    call("pith_library_update", &args, &ctx).unwrap();
    crate::edit::commands::step_back(&t.e.state, false).unwrap();
    assert!(!t.e.sources(id).contains_key("creators"));
    crate::edit::commands::step_back(&t.e.state, true).unwrap();
    assert_eq!(t.e.sources(id), after);
}

/// DataCite 登记的数据集：类型、版本号认对，两样都没有的提醒；改库卡上长名单照旧完整，给模型的只列前几位
#[test]
fn a_dataset_doi_keeps_its_type_and_version() {
    let t = tool("add-dataset");
    let data = |extra: Value| {
        let mut v = json!({"type":"dataset","title":TITLE,"publisher":"示例数据仓库","DOI":DOI,"author":[{"literal":"示例数据中心"}]});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v.to_string()
    };
    let end = "https://data.crosscite.org/application/vnd.citationstyles.csl+json/10.5555";
    t.e.fake.on(&net::doi_url(DOI), &data(json!({})), end);
    let p = t.plan(json!({ "ids": [DOI] }));
    assert!(add::preview(&p).1[0].note.contains("数据集缺版本或日期"), "{:?}", add::preview(&p).1);
    t.e.fake.on(&net::doi_url(DOI), &data(json!({"version":"3.1","issued":{"date-parts":[[2023]]}})), end);
    let p = t.plan(json!({ "ids": [DOI] }));
    assert!(!add::preview(&p).1[0].note.contains("数据集缺"));
    let id = built(&t.apply(&p).unwrap())[0];
    assert_eq!(t.ty(id), "dataset");
    assert_eq!(t.e.field(id, "versionNumber").as_deref(), Some("3.1"));
}

#[test]
fn the_card_keeps_the_whole_list_and_the_model_gets_the_first_few() {
    let t = tool("record-long");
    let many: Vec<Value> = (0..190).map(|i| json!({"family":format!("Family{i}"),"given":"G."})).collect();
    let p = t.plan(json!({"records":[{"type":"journalArticle","title":"Paper","source":"首页","creators":many}]}));
    assert!(p.items[0].target.contains("Family189") || p.items[0].after.as_deref().is_some_and(|a| a.contains("Family189")), "{:?}", p.items[0]);
    let line = &add::preview(&p).1[0];
    assert_eq!(line.authors.as_deref(), Some("Family0, G.; Family1, G.; Family2, G. 等 190 人"));
    let shown = line.preview.as_ref().unwrap();
    assert_eq!((shown["creators"].as_array().unwrap().len(), &shown["creators_total"]), (3, &json!(190)));
    let a = t.apply(&p).unwrap();
    assert!(!a.said.contains("Family189") && a.said.chars().count() < 600, "{}", a.said);
    let id = built(&a)[0];
    let p = t.doing(|d| changes::plan(d, "pith_library_update", &json!({"changes":[{"id":id,"field":"creators","creators":[{"name":"甲"}],"rev":t.rev(id)}]}))).unwrap();
    assert!(p.items[0].before.as_deref().unwrap().contains("Family189"));
    assert!(!t.apply(&p).unwrap().said.contains("Family189"));
}

/// 算完计划、写之前别处又改了：带了 rev 的有一项对不上就整批不写；只勾了几项时只核勾上的；已经是要的样子的认回
#[test]
fn a_change_between_planning_and_writing_stops_the_whole_batch() {
    use crate::pith_tools::conflict_text;
    let t = tool("rev-recheck");
    let record = |title: &str| json!({"type":"book","title":title,"creators":[{"family":"Doe","given":"Jane"}],"source":"封面"});
    let ids = built(&t.apply(&t.plan(json!({"records":[record("Book A"), record("Book B")]}))).unwrap());
    let (a, b) = (ids[0], ids[1]);
    let update = |changes: Value| t.doing(|d| changes::plan(d, "pith_library_update", &json!({ "changes": changes }))).unwrap();
    let elsewhere = |id: i64, field: &str, value: &str| t.e.state.with_db(|c| edit::items_set_field_by(c, &[id], field, value, &edit::By::user()).map(|_| ())).unwrap();
    let conflict = |r: Result<Applied, Refused>| match r {
        Err(Refused::Conflict(x)) => serde_json::to_value(*x).unwrap(),
        Err(Refused::Why(why)) => panic!("{why}"),
        Ok(a) => panic!("{}", a.said),
    };
    let steps = || t.count("SELECT COUNT(*) FROM library_steps");

    // 两条各一项：乙的作者没动，出版社被别处改了
    let p = update(json!([{"id":a,"field":"title","value":"Book A2","rev":t.rev(a)}, {"id":b,"field":"creators","creators":[{"name":"WHO"}],"rev":t.rev(b)}]));
    elsewhere(b, "publisher", "示例出版社");
    let before = steps();
    let x = conflict(t.doing(|d| changes::apply(d, &p, &[])));
    assert_eq!((&x["target"], &x["rev"], &x["by"]), (&json!(format!("条目 {b}")), &json!(t.rev(b)), &json!("站主")));
    assert_eq!(x["now"]["differs"], "第 1 位：Doe, Jane → WHO");
    assert!(conflict_text(&x).contains("Doe, Jane"));
    assert_eq!((t.e.item(a).title.as_deref(), steps()), (Some("Book A"), before), "整批不写，也不留撤销");
    // 对话里是一段话，同样说清
    assert!(t.apply(&p).unwrap_err().contains("这一批都没写"));

    // 站主只勾了甲：乙不核
    assert_eq!(t.doing(|d| changes::apply(d, &p, &["1".into()])).unwrap().items.len(), 1);
    assert_eq!(t.e.item(a).title.as_deref(), Some("Book A2"));
    assert_eq!(t.e.item(b).creators[0].family.as_deref(), Some("Doe"));

    // 别处已经改成要的样子：认回，不算冲突，另一项照写
    let p = update(json!([{"id":a,"field":"title","value":"Book A3","rev":t.rev(a)}, {"id":b,"field":"volume","value":"2","rev":t.rev(b)}]));
    elsewhere(a, "title", "Book A3");
    let done = t.apply(&p).unwrap();
    assert_eq!(done.items.len(), 1);
    assert!(done.said.contains("已经是要的样子"), "{}", done.said);
    assert_eq!(t.e.sources(a)["title"].0, "user", "认回的不再写一遍");
    // 全都已经是了：不报错，也没有可撤的
    let done = t.apply(&p).unwrap();
    assert!(done.items.is_empty() && !done.row.undoable, "{}", done.said);

    // 没带 rev 的普通字段照旧按原来的值核：别的栏变了照写，这一栏变了跳过
    let p = update(json!([{"id":a,"field":"place","value":"北京"}, {"id":b,"field":"place","value":"上海"}]));
    elsewhere(a, "edition", "3");
    elsewhere(b, "place", "广州");
    let done = t.apply(&p).unwrap();
    assert_eq!(done.items.len(), 1);
    assert!(done.said.contains("又改过，没做"), "{}", done.said);

    // 写之前进了回收站：带了 rev 的整批不写
    let p = update(json!([{"id":a,"field":"title","value":"Book A4","rev":t.rev(a)}, {"id":b,"field":"title","value":"Book B4","rev":t.rev(b)}]));
    t.e.state.with_db(|c| edit::trash(c, &[edit::Target::item(b)]).map(|_| ())).unwrap();
    assert!(t.apply(&p).unwrap_err().contains("回收站"));
    assert_eq!(t.e.item(a).title.as_deref(), Some("Book A3"));
}

/// 类型被别人改了，角色跟着不合：报版本冲突，不说成角色写错
#[test]
fn the_version_is_checked_before_the_roles() {
    let t = tool("rev-before-roles");
    let id = built(&t.apply(&t.plan(json!({"records":[{"type":"bookSection","title":"Chapter","creators":[{"name":"WHO"}],"source":"封面"}]}))).unwrap())[0];
    let seen = t.rev(id);
    let plan = |rev: &str| t.doing(|d| changes::library::plan(d, "pith_library_update", &json!({"changes":[{"id":id,"field":"creators","creators":[{"name":"WHO"},{"role":"bookAuthor","name":"甲"}],"rev":rev}]}), false));
    t.e.state.with_db(|c| edit::items_set_field(c, &[id], "itemType", "journalArticle").map(|_| ())).unwrap();
    assert!(matches!(plan(&seen), Err(Refused::Conflict(_))));
    // 读了现在的再交，才说角色不适用
    assert!(matches!(plan(&t.rev(id)), Err(Refused::Why(why)) if why.contains("bookAuthor") && why.contains("第 1 项")));
}

/// 谁、什么时候改的看字段和作者的记录：加标签不算，没有记录就说不知道
#[test]
fn the_last_edit_comes_from_field_records_not_from_tags() {
    let t = tool("rev-who");
    let id = built(&t.apply(&t.plan(json!({"records":[{"type":"book","title":"Book","creators":[],"source":"封面"}]}))).unwrap())[0];
    let told = || match t.doing(|d| changes::library::plan(d, "pith_library_update", &json!({"changes":[{"id":id,"field":"title","value":"新","rev":"旧"}]}), false)) {
        Err(Refused::Conflict(x)) => (x.by.clone(), x.at.clone()),
        _ => panic!("该报冲突"),
    };
    t.e.state.with_db(|c| {
        c.execute("DELETE FROM field_sources", []).map_err(err)?;
        edit::set_source(c, id, "title", &edit::By::user(), true, "2026-03-01T00:00:00.000Z")?;
        c.execute("UPDATE items SET updated_at = '2026-03-01T00:00:00.000Z'", []).map_err(err)
    }).unwrap();
    let (by, at) = told();
    assert_eq!(by, "站主");
    t.e.state.with_db(|c| edit::tags_add(c, &[edit::Target::item(id)], "待读").map(|_| ())).unwrap();
    assert_eq!(told(), ("站主（记着的最近一次）".into(), at), "加标签不改时间");
    t.e.state.with_db(|c| c.execute("DELETE FROM field_sources", []).map_err(err)).unwrap();
    assert_eq!(told(), ("不知道是谁".into(), "不知道什么时候".into()));
}

/// 补全的作者照当时的整组核：只改了角色，写成一行字看不出来，也不盖；旧卡没存那一组，比不出就不做
#[test]
fn completing_authors_compares_the_whole_group() {
    let t = tool("complete-creators");
    t.e.lookups(false);
    let id = built(&t.apply(&t.plan(json!({"records":[{"type":"book","title":"Book","creators":[{"family":"SMITH","given":"JOHN"}],"source":"封面"}]}))).unwrap())[0];
    let plan = || t.doing(|d| changes::plan(d, "pith_library_complete", &json!({ "items": [id] }))).unwrap();
    let p = plan();
    assert_eq!((p.items.len(), &p.items[0].op["previous"][0]["family"]), (1, &json!("SMITH")));
    t.e.state.with_db(|c| c.execute("UPDATE creators SET role = 'editor' WHERE item_id = ?1", [id]).map_err(err)).unwrap();
    assert!(t.apply(&p).unwrap_err().contains("又改过"));
    assert_eq!((t.e.item(id).creators[0].role.as_str(), t.e.item(id).creators[0].family.as_deref()), ("editor", Some("SMITH")));
    // 存着没点的旧卡
    let mut old = plan();
    old.items[0].op.as_object_mut().unwrap().remove("previous");
    assert!(t.apply(&old).is_err(), "比不出就不盖");
    assert_eq!(t.apply(&plan()).unwrap().items.len(), 1);
    assert_eq!(t.e.item(id).creators[0].family.as_deref(), Some("Smith"));
    // 当时没有作者、现在还没有：比得出，旧卡照做
    let mut old = plan_empty(&t, id);
    old.items[0].op.as_object_mut().unwrap().remove("previous");
    assert_eq!(t.apply(&old).unwrap().items.len(), 1);
    assert_eq!(t.e.item(id).creators[0].literal.as_deref(), Some("WHO"));
}

/// 清空作者，再拿一张「补上作者」的卡
fn plan_empty(t: &Tool, id: i64) -> Plan {
    t.e.state.with_db(|c| c.execute("DELETE FROM creators WHERE item_id = ?1", [id]).map_err(err)).unwrap();
    let args = json!({"changes":[{"id":id,"field":"creators","creators":[{"name":"WHO"}],"rev":t.rev(id)}]});
    let mut p = t.doing(|d| changes::plan(d, "pith_library_update", &args)).unwrap();
    p.tool = "pith_library_complete".into();
    let op = p.items[0].op.as_object_mut().unwrap();
    op.remove("rev");
    op.insert("by".into(), "lookup:crossref".into());
    p
}

/// 联网查到的作者多过上限：加文献、补全都不写、说明白，不截断
#[test]
fn a_looked_up_list_over_the_limit_is_refused_not_cut() {
    let t = tool("lookup-crowd");
    let people: Vec<Value> = (0..=add::MAX_CREATORS).map(|i| json!({ "family": format!("F{i}"), "given": "G." })).collect();
    let data = json!({"type":"dataset","title":TITLE,"publisher":"示例数据仓库","DOI":DOI,"version":"1","author":people}).to_string();
    t.e.fake.on(&net::doi_url(DOI), &data, "https://data.crosscite.org/application/vnd.citationstyles.csl+json/10.5555");
    let p = t.plan(json!({ "ids": [DOI] }));
    assert!(p.items.is_empty());
    let line = &lines(&p)[0];
    assert!(line.status == "invalid" && line.note.contains("20000") && line.note.contains("20001") && line.note.contains("没有加"), "{}", line.note);
    t.untouched();

    // 库里那条缺作者、缺出版年：作者不提，说明白；别的照补
    let id = built(&t.apply(&t.plan(json!({"records":[{"type":"dataset","title":TITLE,"creators":[],"fields":{"DOI":DOI},"source":"首页"}]}))).unwrap())[0];
    let complete = || t.doing(|d| changes::plan(d, "pith_library_complete", &json!({ "items": [id] })));
    let why = complete().unwrap_err();
    assert!(why.contains("作者没补") && why.contains("20001"), "{why}");
    let second = "10.5555/rl.other";
    t.e.fake.on(&net::doi_url(second), &json!({"type":"book","title":"Other","DOI":second,"author":[{"family":"Smith","given":"John"}]}).to_string(), "https://api.crossref.org/v1/works/10.5555");
    let other = built(&t.apply(&t.plan(json!({"records":[{"type":"book","title":"Other","fields":{"DOI":second},"creators":[{"family":"SMITH","given":"JOHN"}],"source":"封面"}]}))).unwrap())[0];
    let p = t.doing(|d| changes::plan(d, "pith_library_complete", &json!({ "items": [id, other] }))).unwrap();
    assert_eq!(p.items.len(), 1);
    assert!(t.apply(&p).unwrap().said.contains("作者没补"));
    assert!(t.e.item(id).creators.is_empty());

    // 写的那一处自己也核
    let found = Found { lookup: Some(Got { item_type: "dataset".into(), creators: (0..=add::MAX_CREATORS).map(|i| edit::CreatorInput { role: "author".into(), family: None, given: None, literal: Some(format!("F{i}")) }).collect(), ..Default::default() }), ..Default::default() };
    assert!(t.e.state.with_db(|c| super::super::merge::merge_into(c, id, &found, false, None).map(|_| ())).unwrap_err().contains("20001"));
}
