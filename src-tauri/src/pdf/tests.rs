//! PDF 交给 engine-pdf 以后 Pith 这边的接线：每页的字、页标签、扫描页识别的上限、换页符、错误、Mathpix（模拟）、
//! 月上限、共用账本读回来。样本用引擎生成的（`samples` feature：文字、扫描、空白混排的 `mixed` 等）。

use std::sync::atomic::AtomicBool;

use engine_pdf::mathpix::spend::{Entry, Ledger as EngineLedger};
use engine_pdf::mathpix::{FakeTransport, Keys};
use engine_pdf::samples::Sample;
use serde_json::json;

use super::*;
use crate::agent::usage::{Ledger, Prices};
use crate::db::tests::temp_dir;
use crate::research::meter::Meter;

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

fn folded(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

#[test]
fn text_pages_keep_order_and_page_breaks() {
    let bytes = Sample::TextEn.generate().unwrap();
    let p = pages(&bytes, 0, &never()).unwrap();
    assert_eq!((p.total, p.pages.len()), (3, 3));
    assert!(p.pages.iter().all(|x| x.source == Source::Text));
    assert_eq!(p.pages.iter().map(|x| x.index).collect::<Vec<_>>(), [1, 2, 3]);
    for x in &p.pages {
        let want = folded(&Sample::TextEn.source_text(x.index).unwrap());
        assert_eq!(folded(&x.text), want, "第 {} 页缺字或乱序", x.index);
    }
    let text = fetched_text(&bytes).unwrap();
    assert_eq!(text.matches(PAGE_BREAK).count(), 2, "三页之间两个换页符");
    // 中文
    let zh = pages(&Sample::TextZh.generate().unwrap(), 0, &never()).unwrap();
    assert_eq!(folded(&zh.pages[0].text), folded(&Sample::TextZh.source_text(1).unwrap()));
}

#[test]
fn page_labels_come_from_the_engine() {
    let p = pages(&Sample::Labels.generate().unwrap(), 0, &never()).unwrap();
    let labels: Vec<_> = p.pages.iter().take(4).map(|x| x.label.clone().unwrap_or_default()).collect();
    assert_eq!(labels, ["i", "ii", "iii", "1"]);
    assert_eq!(p.pages[3].index, 4, "存的是物理页码");
}

#[test]
fn scanned_pages_are_recognized_up_to_the_limit() {
    let bytes = Sample::Mixed.generate().unwrap();
    // 不识别：扫描页是「没取到字」，空白页单独标出来
    let off = pages(&bytes, 0, &never()).unwrap();
    let src: Vec<_> = off.pages.iter().map(|x| x.source).collect();
    assert_eq!((src[0], src[1], src[2]), (Source::Text, Source::NoText, Source::Blank));
    assert!(off.not_recognized.contains(&2) && off.not_recognized.contains(&5));
    // 只识别一页：第 2 页（英文扫描）识别出字，别的扫描页记在 not_recognized
    let one = pages(&bytes, 1, &never()).unwrap();
    assert_eq!(one.pages[1].source, Source::Ocr);
    let want = Sample::Mixed.source_text(2).unwrap();
    let first_words: String = want.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
    assert!(one.pages[1].text.contains(&first_words), "识别的字：{}", one.pages[1].text);
    assert!(!one.not_recognized.contains(&2) && one.not_recognized.contains(&5));
    // 停：交回已经读到的
    let stop = AtomicBool::new(true);
    assert!(pages(&bytes, 10, &stop).unwrap().stopped);
}

#[test]
fn unreadable_pdfs_say_why() {
    assert!(fetched_text(&Sample::Locked.generate().unwrap()).unwrap_err().contains("密码"));
    assert!(fetched_text(b"%PDF-1.4\nthis is not really a pdf").is_err());
    // 只有一个灰方块的「扫描件」：本机也识别不出字
    assert!(fetched_text(&crate::research::fixtures::scanned_pdf()).unwrap_err().contains("扫描件"));
    assert_eq!(page_count(&Sample::Mixed.generate().unwrap()).unwrap(), 10);
}

#[test]
fn mathpix_mock_goes_through_the_engine_and_charges_nothing() {
    let dir = temp_dir("pdf-mathpix-mock");
    let bytes = Sample::TextEn.generate().unwrap();
    let opts = mathpix::options(&dir, None, true);
    let done = mathpix::convert(&bytes, &Keys::new("mock", "mock"), &opts, None, &never(), &|_| {}).unwrap();
    assert_eq!(done.usd, 0.0);
    let t = concept_engine::mathpix::from_lines(&done.lines, Some(&done.mmd), "x", Some("en")).unwrap();
    assert!(t.paragraphs.iter().any(|p| p.role == concept_engine::text::Role::Body));
    assert_eq!(Ledger::new(&dir).all().unwrap().len(), 0, "模拟的不记账");
}

#[test]
fn mathpix_over_the_monthly_cap_sends_nothing() {
    let dir = temp_dir("pdf-mathpix-cap");
    let bytes = Sample::TextEn.generate().unwrap();
    let fake = std::sync::Arc::new(FakeTransport::scripted([]));
    let mut opts = mathpix::options(&dir, None, false);
    opts.transport = fake.clone();
    let mut m = Meter::new(&dir, 0.001, Prices::default());
    m.now = || "2026-11-29T10:00:00.000Z".into();
    let e = mathpix::convert(&bytes, &Keys::new("id", "key"), &opts, Some(&m), &never(), &|_| {}).unwrap_err();
    assert!(e.contains("月度上限"), "{e}");
    assert!(fake.requests().is_empty(), "超了上限一个请求都不发");
    assert!(mathpix::keys("no-pair").is_err());
}

#[test]
fn engine_ledger_rows_count_in_pith_usage() {
    let dir = temp_dir("pdf-ledger");
    let opts = mathpix::options(&dir, None, false);
    // 引擎那边的账本路径和 Pith 读的是同一份
    let book = opts.book();
    assert_eq!(book.path(), ledger(&dir).book("pdf", "Mathpix").path());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let entry = |app: &str, usd: f64| Entry { at: now, app: app.into(), service: "Mathpix".into(), unit: "page".into(), units: 3.0, usd, estimated: false };
    book.record(&entry(app_name(), 0.015)).unwrap();
    book.record(&entry("Pomelo", 1.0)).unwrap();
    let calls = Ledger::new(&dir).all().unwrap();
    assert_eq!(calls.len(), 1, "只算 Pith 自己的");
    assert_eq!((calls[0].provider.as_str(), calls[0].purpose.as_str(), calls[0].searches), ("mathpix", "pdf_mathpix", 3));
    let month = crate::text::now_iso()[..7].to_string();
    assert!((Ledger::new(&dir).month_total(&month).unwrap() - 0.015).abs() < 1e-9);
    // 换成 Pith 自己的账本也一样记着
    assert!(EngineLedger::At(dir.join("engine-ledger")).book("pdf", "Mathpix").entries(std::time::UNIX_EPOCH).len() == 2);
}

#[test]
fn fetched_pdf_blocks_remember_their_page() {
    let text = format!("第一页第一段。\n\n第一页第二段。\n{PAGE_BREAK}\n第二页。");
    let blocks = crate::web::store::paged_chunks(&text);
    // 短段落在同一页里并成一块（切块的规矩），跨页不并
    assert_eq!(blocks.iter().map(|(p, b)| (*p, b.text.as_str())).collect::<Vec<_>>(), [(Some(1), "第一页第一段。\n\n第一页第二段。"), (Some(2), "第二页。")]);
    assert!(crate::web::store::paged_chunks("没有换页符").iter().all(|(p, _)| p.is_none()));
}

/// 真实副本里的 PDF 一份份读一遍（`~/ResearchLab-test`，只读）：每份几页、文字页 / 扫描页 / 空白页、耗时。手动跑：
/// `cargo test -p pith -- --ignored real_copy_pdfs --nocapture`
#[test]
#[ignore]
fn real_copy_pdfs() {
    let root = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("ResearchLab-test");
    let mut files = Vec::new();
    let mut stack = vec![root];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() { stack.push(p) } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")) { files.push(p) }
        }
    }
    files.sort();
    for f in files {
        let t = std::time::Instant::now();
        let bytes = std::fs::read(&f).unwrap();
        match pages(&bytes, 3, &never()) {
            Ok(p) => {
                let n = |s: Source| p.pages.iter().filter(|x| x.source == s).count();
                let chars: usize = p.pages.iter().map(|x| x.text.chars().count()).sum();
                let label = p.pages.first().and_then(|x| x.label.clone()).unwrap_or_default();
                println!("{:>4} 页 字 {:>4} 识 {:>2} 空 {:>2} 没字 {:>3} 败 {} 未识 {:>3} {:>8} 字 首页标签 {:<6} {:>6.1}s {}", p.total, n(Source::Text), n(Source::Ocr), n(Source::Blank), n(Source::NoText), n(Source::Failed), p.not_recognized.len(), chars, label, t.elapsed().as_secs_f32(), f.file_name().unwrap().to_string_lossy());
            }
            Err(e) => println!("读不了 {e} {}", f.file_name().unwrap().to_string_lossy()),
        }
    }
}


// ---------- 第 2 期：文献库的 PDF 都能搜、对话里能读 ----------

use crate::AppState;
use crate::edit::{self, ItemPatch};
use crate::paths::DataPaths;

/// 新库里一条文献、带一个 PDF 附件
fn library_with(name: &str, title: &str, sample: Sample) -> (crate::db::tests::TempDir, AppState, i64, i64) {
    let dir = temp_dir(name);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    let (item, att) = state
        .with_db(|c| {
            let id = edit::item_create(c, "journalArticle", None)?;
            let mut fields = std::collections::BTreeMap::new();
            fields.insert("title".to_string(), title.to_string());
            edit::item_update(c, id, &ItemPatch { fields, ..Default::default() })?;
            let path = dir.join(sample.filename());
            std::fs::write(&path, sample.generate().unwrap()).unwrap();
            let (aid, _) = edit::attachment_add(c, &state.paths.attachments, Some(id), &path)?;
            Ok((id, aid))
        })
        .unwrap();
    (dir, state, item, att)
}

fn read_all(state: &AppState, ix: &index::Indexer) {
    while let Some(todo) = state.with_db(|c| store::next(c)).unwrap() {
        assert!(index::read_one(state, &state.paths.attachments, ix, &todo).unwrap());
    }
}

#[test]
fn library_pdfs_are_read_page_by_page_and_searchable() {
    let (_d, state, item, att) = library_with("pdf-index-text", "A Paper About Valleys", Sample::TextEn);
    let ix = index::Indexer::default();
    assert_eq!(state.with_db(|c| store::counts(c)).unwrap().files, 1);
    read_all(&state, &ix);
    let n = state.with_db(|c| store::counts(c)).unwrap();
    assert_eq!((n.files, n.done, n.pages, n.ocr_pages), (1, 1, 3, 0));
    // 第 2 页里的一句：文献库搜得到，结果行带那一页
    let words: String = Sample::TextEn.source_text(2).unwrap().split_whitespace().skip(3).take(3).collect::<Vec<_>>().join(" ");
    let mut q = crate::library::ListQuery::of(crate::library::Scope::All);
    q.q = words.clone();
    let rows = state.with_db(|c| crate::library::items_list(c, &q)).unwrap();
    let row = rows.iter().find(|r| r.kind == "item" && r.id == item).expect("PDF 里的字搜得到这条文献");
    let hit = row.pdf_hit.as_ref().unwrap();
    assert_eq!((hit.attachment_id, hit.page), (att, 2));
    assert!(hit.snippet.to_lowercase().contains(&words.to_lowercase()), "{}", hit.snippet);
    // 标题命中的排在只在 PDF 里命中的前面；读完的不再排进队列
    assert!(state.with_db(|c| store::next(c)).unwrap().is_none());
    // 搜索索引删了重建，从 pdf-text.db 重建，不用重读
    state.with_db(|c| c.execute_batch("DROP TABLE search.pdf_fts").map_err(crate::common::err)).unwrap();
    assert!(state.with_db(|c| index::ensure(c)).unwrap());
    assert_eq!(state.with_db(|c| index::search(c, &words, 5)).unwrap()[0].page, 2);
    // 给模型的：条目带 PDF 编号和命中的页
    let hits = state.with_db(|c| crate::chat::run::with_pdfs(c, &words, crate::chat::run::search_library(c, &words, 5)?)).unwrap();
    assert_eq!(hits[0].pdfs, [format!("PDF-{att}（3 页）")]);
    assert!(hits[0].pages[0].starts_with(&format!("PDF-{att} 第 2 页")), "{:?}", hits[0].pages);
}

#[test]
fn reading_resumes_and_scans_are_recognized() {
    let (_d, state, _item, att) = library_with("pdf-index-mixed", "混排", Sample::Mixed);
    let ix = index::Indexer::default();
    // 上次读到第 1 页就关了：从第 2 页接着读
    let sha: String = state.with_db(|c| c.query_row("SELECT sha256 FROM attachments WHERE id = ?1", [att], |r| r.get(0)).map_err(crate::common::err)).unwrap();
    state
        .with_db(|c| {
            store::begin(c, &sha, 10, "t")?;
            index::put(c, &sha, &PageText { index: 1, label: None, source: Source::Text, text: "第一页".into() }, "t")
        })
        .unwrap();
    let todo = state.with_db(|c| store::next(c)).unwrap().unwrap();
    assert_eq!(todo.from, 2);
    // 暂停了：一页都不读
    ix.set_paused(true);
    assert!(!index::read_one(&state, &state.paths.attachments, &ix, &todo).unwrap());
    ix.set_paused(false);
    assert!(index::read_one(&state, &state.paths.attachments, &ix, &todo).unwrap());
    let pages = state.with_db(|c| store::pages(c, &sha, true)).unwrap().unwrap();
    assert_eq!(pages.len(), 10);
    assert_eq!(pages[0].text, "第一页", "读过的页不重读");
    assert_eq!((pages[1].source, pages[2].source), (Source::Ocr, Source::Blank));
    assert!(state.with_db(|c| store::counts(c)).unwrap().ocr_pages >= 2, "英文、中文扫描页都识别了");
    // 扫描页上的字也搜得到
    let scanned: String = Sample::Mixed.source_text(2).unwrap().split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    assert!(state.with_db(|c| index::search(c, &scanned, 5)).unwrap().iter().any(|h| h.page == 2), "搜「{scanned}」");
}

#[test]
fn locked_pdfs_are_skipped_and_counted() {
    let (_d, state, _item, _att) = library_with("pdf-index-locked", "加密的", Sample::Locked);
    read_all(&state, &index::Indexer::default());
    let n = state.with_db(|c| store::counts(c)).unwrap();
    assert_eq!((n.files, n.done, n.locked), (1, 0, 1));
}

#[test]
fn snippets_center_on_the_first_hit() {
    let text = format!("{}政治效\n能感是一个重要的变量。{}", "前".repeat(60), "后".repeat(60));
    let s = index::snippet(&text, "政治效能感");
    assert!(s.starts_with('…') && s.ends_with('…') && s.contains("政治效能感是一个重要的变量"), "{s}");
    assert!(index::snippet("Political efficacy matters.", "EFFICACY").contains("efficacy"));
}

fn kit_for(state: &AppState, mock: bool) -> tools::PdfTools<'_> {
    let att = state.paths.attachments.clone();
    tools::PdfTools::new(tools::options(&state.paths.root, mock), Box::new(move |id| state.with_db(|c| tools::library_pdf(c, &att, id))), Box::new(|| Some("mock:mock".into())), None)
}

#[test]
fn chat_tools_read_library_pdfs_as_text_only() {
    let (_d, state, _item, att) = library_with("pdf-tools", "工具", Sample::Mixed);
    let kit = kit_for(&state, true);
    let file = tools::file_id(att);
    let info = kit.call("pdf_info", &json!({ "file": file })).unwrap();
    assert!(info.contains("10"), "{info}");
    // 读：只给字，扫描页在本机识别
    let read = kit.call("pdf_read", &json!({ "file": file, "pages": [1, 2] })).unwrap();
    let want: String = Sample::Mixed.source_text(2).unwrap().split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    assert!(read.contains(&want), "{read}");
    assert!(kit.call("pdf_read", &json!({ "file": file, "pages": [1], "max_images": 3 })).is_err(), "页图这一版不给");
    // 找
    let words: String = Sample::Mixed.source_text(1).unwrap().split_whitespace().take(3).collect::<Vec<_>>().join(" ");
    assert!(kit.call("pdf_find", &json!({ "file": file, "query": words })).unwrap().contains('1'));
    // 文献库外的文件、不存在的编号都不给
    assert!(kit.call("pdf_read", &json!({ "file": "/etc/hosts" })).unwrap_err().contains("PDF-12"));
    assert!(kit.call("pdf_read", &json!({ "file": "PDF-999" })).is_err());
    // 改文件、画图的工具不给
    assert!(kit.call("pdf_render", &json!({ "file": file, "page": 1 })).is_err());
    // Mathpix（模拟）：识别第 8 页
    assert!(kit.call("pdf_mathpix", &json!({ "file": file, "pages": [8] })).is_ok());
}

#[test]
fn chat_tool_mathpix_checks_the_monthly_cap_first() {
    let (_d, state, _item, att) = library_with("pdf-tools-cap", "钱", Sample::Mixed);
    let fake = std::sync::Arc::new(FakeTransport::scripted([]));
    let mut opts = tools::options(&state.paths.root, false);
    opts.transport = fake.clone();
    let mut m = Meter::new(&state.paths.root, 0.001, Prices::default());
    m.now = || "2026-11-29T10:00:00.000Z".into();
    let a = state.paths.attachments.clone();
    let kit = tools::PdfTools::new(opts, Box::new(move |id| state.with_db(|c| tools::library_pdf(c, &a, id))), Box::new(|| Some("id:key".into())), Some(m));
    let e = kit.call("pdf_mathpix", &json!({ "file": tools::file_id(att), "pages": [8] })).unwrap_err();
    assert!(e.contains("月度上限"), "{e}");
    assert!(fake.requests().is_empty());
}

#[test]
fn pdf_tools_are_listed_with_the_engines_descriptions() {
    let main = crate::harness::tools::Toolbox::main().specs();
    for name in tools::NAMES {
        let t = main.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("缺 {name}"));
        assert!(!t.description.is_empty() && t.description.contains("PDF-12"), "{name}：{}", t.description);
        assert_eq!(t.input_schema["type"], "object");
    }
    let read = main.iter().find(|t| t.name == "pdf_read").unwrap();
    assert_eq!(read.input_schema["properties"]["max_images"]["maximum"], 0);
    let sub: Vec<String> = crate::harness::tools::Toolbox::subagent().specs().into_iter().map(|t| t.name).collect();
    assert!(sub.contains(&"pdf_read".to_string()) && !sub.contains(&"pdf_mathpix".to_string()), "子代理不花钱");
}

/// 真实 Zotero 副本导入临时库，后台读完全部 PDF，再搜几句（只打印数字和命中的页，不打印正文）。手动跑：
/// `ZOTERO_COPY_DIR=~/ResearchLab-test/zotero-copy cargo test -p pith -- --ignored real_copy_background_reading --nocapture`
#[test]
#[ignore]
fn real_copy_background_reading() {
    let src = std::path::PathBuf::from(std::env::var("ZOTERO_COPY_DIR").expect("请设置 ZOTERO_COPY_DIR"));
    let home = std::env::var("HOME").unwrap_or_default();
    assert!(!src.starts_with(std::path::Path::new(&home).join("Zotero")), "不能直接读 ~/Zotero，请用副本");
    let dir = temp_dir("pdf-real-copy");
    let state = AppState::init(DataPaths::new(dir.join("data")));
    state.with_db(|c| crate::import::zotero::run(c, &state.paths, &src, &crate::import::zotero::Options::default()).map(|_| ())).unwrap();
    let ix = index::Indexer::default();
    let t = std::time::Instant::now();
    read_all(&state, &ix);
    let n = state.with_db(|c| store::counts(c)).unwrap();
    println!("读完：{} 份（{} 份完成、{} 要密码、{} 打不开），{} 页，本机识别 {} 页，用了 {:.1} 秒", n.files, n.done, n.locked, n.failed, n.pages, n.ocr_pages, t.elapsed().as_secs_f32());
    for q in ["political efficacy", "政治效能感", "random forests", "社会信任"] {
        let t = std::time::Instant::now();
        let hits = state.with_db(|c| index::search(c, q, 50)).unwrap();
        let mut q2 = crate::library::ListQuery::of(crate::library::Scope::All);
        q2.q = q.into();
        let rows = state.with_db(|c| crate::library::items_list(c, &q2)).unwrap();
        let only_pdf = rows.iter().filter(|r| r.pdf_hit.is_some()).count();
        println!("「{q}」：{} 页命中，文献库列出 {} 条（{} 条带 PDF 命中），{:.0} 毫秒", hits.len(), rows.len(), only_pdf, t.elapsed().as_secs_f64() * 1000.0);
    }
}
