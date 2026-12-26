//! 工具 `pith_library_add`：和队列同一份假回应、同样的结果；查到才建、不重复建；网页只认 `<meta>` 里的编号；能撤。

use engine_web::engine_core::Cancel;
use engine_web::transport::{Request as WebReq, Response as WebResp};
use serde_json::Value;

use super::super::add::{self, Line, New};
use super::*;
use crate::chat::changes::{self, Doer};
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
        self.doing(|d| changes::apply(d, p, &[]))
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
