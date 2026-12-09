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
use crate::gateway::port_meter::Meter;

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

/// 一页里一两个字母、汉字成一行的占几成（Notion 导出的 PDF 在 PDFKit 里是 36%–44%）
fn piece_share(text: &str) -> f64 {
    let lines: Vec<String> = text.lines().map(folded).filter(|l| !l.is_empty()).collect();
    let pieces = lines.iter().filter(|l| l.chars().count() <= 2 && l.chars().all(char::is_alphabetic)).count();
    pieces as f64 / lines.len().max(1) as f64
}

#[test]
fn fragmented_text_layers_read_as_whole_lines() {
    // Notion 导出的那种：PDFKit 切成一两个字一行，engine-pdf v1.0.2 换成 PDFium 同一页的整行（1.3.1）
    let bytes = engine_pdf::samples::fragmented();
    let p = pages(&bytes, 0, &never()).unwrap();
    assert_eq!(p.pages[0].source, Source::Text);
    let lines: Vec<String> = p.pages[0].text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect();
    assert_eq!(lines, engine_pdf::samples::FRAGMENTED_TEXT);
    assert!(p.not_recognized.is_empty(), "不用识别");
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
    assert!(fetched_text(&crate::fixtures::scanned_pdf()).unwrap_err().contains("扫描件"));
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
    assert_eq!(book.path(), crate::net::ledger(&dir).book("pdf", "Mathpix").path());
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
    assert_eq!(blocks.iter().map(|b| (b.page, b.text.as_str())).collect::<Vec<_>>(), [(Some(1), "第一页第一段。\n\n第一页第二段。"), (Some(2), "第二页。")]);
    assert!(crate::web::store::paged_chunks("没有换页符").iter().all(|b| b.page.is_none()));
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


/// 1.3.0 验收里两份 Notion 导出的新闻（`local/import-1.3.0`，只读）：每页是整行的文字页、不用识别。手动跑：
/// `cargo test -p pith -- --ignored real_notion_pdfs --nocapture`
#[test]
#[ignore]
fn real_notion_pdfs() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../local/import-1.3.0/资料/新闻");
    let mut seen = 0;
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.contains("Trump") {
            continue;
        }
        let p = pages(&std::fs::read(e.path()).unwrap(), 0, &never()).unwrap();
        for x in &p.pages {
            let share = piece_share(&x.text);
            println!("第 {} 页 {:?} {} 行 碎片 {:.0}% {name}", x.index, x.source, x.text.lines().count(), share * 100.0);
            assert_eq!(x.source, Source::Text);
            assert!(share < 0.05, "第 {} 页还是碎的", x.index);
        }
        let blocks = crate::web::store::paged_chunks(&fetched_text(&std::fs::read(e.path()).unwrap()).unwrap());
        println!("  切成 {} 块，第一块：{}", blocks.len(), blocks[0].text.chars().take(120).collect::<String>());
        seen += 1;
    }
    assert_eq!(seen, 2);
}

// ---------- 第 2 期：文献库的 PDF 都能搜、对话里能读 ----------

use crate::AppState;
use crate::edit::{self, ItemPatch};
use crate::paths::DataPaths;

/// 新库里一条文献、带一个 PDF 附件
fn library_with(name: &str, title: &str, sample: Sample) -> (crate::db::tests::TempDir, AppState, i64, i64) {
    library_with_bytes(name, title, sample.filename(), &sample.generate().unwrap())
}

fn library_with_bytes(name: &str, title: &str, file: &str, bytes: &[u8]) -> (crate::db::tests::TempDir, AppState, i64, i64) {
    let dir = temp_dir(name);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    let (item, att) = state
        .with_db(|c| {
            let id = edit::item_create(c, "journalArticle", None)?;
            let mut fields = std::collections::BTreeMap::new();
            fields.insert("title".to_string(), title.to_string());
            edit::item_update(c, id, &ItemPatch { fields, ..Default::default() })?;
            let path = dir.join(file);
            std::fs::write(&path, bytes).unwrap();
            let (aid, _) = edit::attachment_add(c, &state.paths.attachments, Some(id), &path)?;
            Ok((id, aid))
        })
        .unwrap();
    (dir, state, item, att)
}

fn read_all(state: &AppState, ix: &index::Indexer) {
    while let Some(todo) = state.with_db(|c| store::next(c)).unwrap() {
        assert!(index::read_one(state, &state.paths, ix, &todo).unwrap());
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
    let hits = state.with_db(|c| crate::chat::env::with_pdfs(c, &words, crate::chat::env::search_library(c, &words, 5)?)).unwrap();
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
    assert!(!index::read_one(&state, &state.paths, &ix, &todo).unwrap());
    ix.set_paused(false);
    assert!(index::read_one(&state, &state.paths, &ix, &todo).unwrap());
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
fn pdfs_read_into_fragments_by_an_older_engine_are_read_again() {
    // 1.3.0（engine-pdf v1.0.1）把 Notion 导出的 PDF 存成了一两个字一行：1.3.1 启动时标回重读一次，换成整行
    let bytes = engine_pdf::samples::fragmented();
    let (_d, state, _item, att) = library_with_bytes("pdf-index-fragments", "Harbor", "notion.pdf", &bytes);
    let ix = index::Indexer::default();
    let sha: String = state.with_db(|c| c.query_row("SELECT sha256 FROM attachments WHERE id = ?1", [att], |r| r.get(0)).map_err(crate::common::err)).unwrap();
    let pieces = tidy(&Document::from_bytes(&bytes).unwrap().text(1).unwrap());
    assert!(engine_pdf::fragmented(&pieces));
    let whole = Sample::TextEn.source_text(1).unwrap().repeat(6);
    state
        .with_db(|c| {
            for (sha, text) in [(sha.as_str(), &pieces), ("whole", &whole)] {
                store::begin(c, sha, 1, "t")?;
                index::put(c, sha, &PageText { index: 1, label: None, source: Source::Text, text: text.clone() }, "t")?;
                store::finish(c, sha, "done", None, "t")?;
            }
            c.execute("UPDATE pdftext.files SET engine = '1.0.1'", []).map_err(crate::common::err)
        })
        .unwrap();
    assert!(state.with_db(|c| store::next(c)).unwrap().is_none());
    assert_eq!(state.with_db(|c| index::reread_once(c)).unwrap(), 1, "只标碎的那份");
    assert_eq!(state.with_db(|c| index::reread_once(c)).unwrap(), 0, "只做一次");
    read_all(&state, &ix);
    let pages = state.with_db(|c| store::pages(c, &sha, true)).unwrap().unwrap();
    let lines: Vec<String> = pages[0].text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect();
    assert_eq!(lines, engine_pdf::samples::FRAGMENTED_TEXT);
    assert_eq!(state.with_db(|c| store::status(c, "whole")).unwrap().unwrap().0, "done", "不碎的不重读");
    // 搜得到跨碎行的整句
    assert!(state.with_db(|c| index::search(c, "first lamps are lit along the quay", 5)).unwrap().iter().any(|h| h.page == 1));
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
    // 1.3.5 审查：「İ」整串转小写会变成两个字，位置对不上原文；以前切片越界 panic、把数据库锁弄坏
    let turkish = format!("{} political efficacy", "İ".repeat(60));
    assert!(index::snippet(&turkish, "efficacy").contains("efficacy"));
}

/// 对话里的引擎工具（2.0.0 起走装好的 `engine`；没装就跳过）。`meter`：月上限
fn kit_for(state: &AppState, real: bool, meter: Option<Meter>) -> Option<crate::engines::Caller<'_>> {
    let catalog = crate::engines::installed_for_tests(real)?;
    let paths = state.paths.clone();
    Some(crate::engines::Caller {
        catalog: std::sync::Arc::new(catalog),
        resolve: Box::new(move |id: &str| state.with_db(|c| crate::engines::resolve(c, &paths, &crate::engines::Scope::default(), id))),
        mathpix: Box::new(|| Some("id:key".into())),
        meter,
        images: state.paths.chat_images.clone(),
        ledger: crate::engines::ledger_of(&state.paths.root, real),
    })
}

fn go() -> bool {
    false
}

#[test]
fn chat_tools_read_library_pdfs() {
    let (_d, state, _item, att) = library_with("pdf-tools", "工具", Sample::Mixed);
    let Some(kit) = kit_for(&state, false, None) else { return };
    let call = |name: &str, input: serde_json::Value, vision: bool| kit.call(name, &input, vision, &go, &|_| false);
    let file = tools::file_id(att);
    let info = call("pdf_info", json!({ "file": file }), true).unwrap();
    assert!(info.text.contains("10"), "{}", info.text);
    assert!(!info.text.contains(&*state.paths.root.to_string_lossy()), "结果里不露真路径：{}", info.text);
    // 读：默认只给字，扫描页在本机识别
    let read = call("pdf_read", json!({ "file": file, "pages": [1, 2] }), true).unwrap();
    let want: String = Sample::Mixed.source_text(2).unwrap().split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    assert!(read.text.contains(&want) && read.images.is_empty(), "{}", read.text);
    // 页图：能看图的模型 images=true 附上（最多 `MAX_IMAGES` 张），存成文件、标上第几页
    let seen = call("pdf_read", json!({ "file": file, "pages": [1, 2, 3, 4, 5, 6], "images": true }), true).unwrap();
    // 第 1–6 页里有一页是空白页，引擎不附图
    assert_eq!(seen.images.len(), 5, "{}", seen.text);
    let all = call("pdf_read", json!({ "file": file, "pages": [1, 2, 3, 4, 5, 6, 7, 8, 9, 10], "images": true }), true).unwrap();
    assert!(all.images.len() > 5 && all.images.len() <= crate::engines::MAX_IMAGES as usize, "{}", all.images.len());
    let two = call("pdf_read", json!({ "file": file, "pages": [1, 2, 3, 4, 5, 6], "images": true, "max_images": 2 }), true).unwrap();
    assert_eq!(two.images.len(), 2, "要几张给几张");
    assert_eq!(seen.images[0].label, format!("{file} 第 1 页"));
    assert!(seen.images.iter().all(|i| i.media_type == "image/jpeg" && state.paths.chat_images.join(format!("{}.jpg", i.sha256)).exists()));
    assert!(call("pdf_read", json!({ "file": file, "pages": [1], "max_images": 9 }), true).is_err(), "超过上限");
    let page = call("pdf_render", json!({ "file": file, "page": 3 }), true).unwrap();
    assert_eq!(page.images.len(), 1);
    assert_eq!(page.images[0].label, format!("{file} 第 3 页"));
    // 看不了图的模型：pdf_render 没有，pdf_read 只给字
    assert!(call("pdf_render", json!({ "file": file, "page": 1 }), false).is_err());
    assert!(call("pdf_read", json!({ "file": file, "pages": [1], "images": true }), false).unwrap().images.is_empty());
    // 找
    let words: String = Sample::Mixed.source_text(1).unwrap().split_whitespace().take(3).collect::<Vec<_>>().join(" ");
    assert!(call("pdf_find", json!({ "file": file, "query": words }), true).unwrap().text.contains('1'));
    // 文献库外的文件、不存在的编号都不给
    assert!(call("pdf_read", json!({ "file": "/etc/hosts" }), true).unwrap_err().contains("PDF-12"));
    assert!(call("pdf_read", json!({ "file": "PDF-999" }), true).is_err());
    // 改文件的工具、开发版里花钱的都不给
    assert!(call("pdf_edit", json!({ "file": file }), true).is_err());
    assert!(call("pdf_mathpix", json!({ "file": file, "pages": [8] }), true).is_err());
}

#[test]
fn chat_tool_mathpix_checks_the_monthly_cap_first() {
    let (_d, state, _item, att) = library_with("pdf-tools-cap", "钱", Sample::Mixed);
    let mut m = Meter::new(&state.paths.root, 0.001, Prices::default());
    m.now = || "2026-11-29T10:00:00.000Z".into();
    let Some(kit) = kit_for(&state, true, Some(m)) else { return };
    // 先免费报价，超了月上限就不调（假的密钥，真调会报错而不是「月度上限」）
    let e = kit.call("pdf_mathpix", &json!({ "file": tools::file_id(att), "pages": [8] }), true, &go, &|_| false).unwrap_err();
    assert!(e.contains("月度上限"), "{e}");
}

#[test]
fn pdf_tools_are_listed_with_the_engines_descriptions() {
    let main = crate::harness::tools::Toolbox::main().specs();
    for name in ["pdf_info", "pdf_read", "pdf_render", "pdf_find", "pdf_ocr", "pdf_outline", "pdf_annotations", "pdf_mathpix_quote", "pdf_mathpix"] {
        let t = main.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("缺 {name}"));
        assert!(!t.description.is_empty() && t.description.contains("PDF-12"), "{name}：{}", t.description);
        assert_eq!(t.input_schema["type"], "object");
    }
    // 改文件、出新文件的不给
    for name in ["pdf_edit", "pdf_split", "pdf_redact", "pdf_searchable"] {
        assert!(!main.iter().any(|t| t.name == name), "{name}");
    }
    let read = main.iter().find(|t| t.name == "pdf_read").unwrap();
    assert_eq!(read.input_schema["properties"]["max_images"]["maximum"], crate::engines::MAX_IMAGES);
    assert_eq!(read.input_schema["properties"]["images"]["default"], false, "页图要时才给");
    // 看不了图的模型（DeepSeek）：没有 pdf_render，pdf_read 没有图的参数
    let text_only = crate::harness::tools::Toolbox::main().specs_for(false);
    assert!(!text_only.iter().any(|t| t.name == "pdf_render"));
    let read = text_only.iter().find(|t| t.name == "pdf_read").unwrap();
    assert!(read.input_schema["properties"].get("images").is_none() && read.description.contains("看不了图"));
    let sub: Vec<String> = crate::harness::tools::Toolbox::subagent().specs().into_iter().map(|t| t.name).collect();
    assert!(sub.contains(&"pdf_read".to_string()) && !sub.contains(&"pdf_mathpix".to_string()), "子代理不花钱");
    // txt_* 的说明写 FILE-3
    assert!(main.iter().find(|t| t.name == "txt_read").unwrap().description.contains("FILE-3"));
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

// ---------- 第 3 期：PDF 进知识库 ----------

use crate::kb::pdf as kbpdf;

#[test]
fn page_text_is_cut_into_paragraphs_by_short_lines() {
    let page = "The division of labour is limited by the extent of the market. When the market is very\nsmall, no person can have any encourage-\nment to dedicate himself entirely to one employment.\n2. Of the Origin of Money\nAs it is the power of exchanging that gives occasion to the division of labour, so the extent of\nthis division must always be limited.";
    let ps = kbpdf::paragraphs(page);
    assert_eq!(ps.len(), 3, "{ps:?}");
    assert!(ps[0].contains("encouragement to dedicate"), "行尾的连字符接着小写去掉：{}", ps[0]);
    assert_eq!(ps[1], "2. Of the Origin of Money");
    // 中文：行和行之间不加空格
    assert_eq!(kbpdf::join_lines(&["政治效能感是一个", "重要的变量。"]), "政治效能感是一个重要的变量。");
    assert_eq!(kbpdf::join_lines(&["well", "known"]), "well known");
    // 并短拆长：一页切成几块，每块不超过上限
    let long = (0..40).map(|i| format!("Sentence number {i} is long enough to fill a typical printed line here.")).collect::<Vec<_>>().join("\n");
    let blocks = kbpdf::page_blocks(&long);
    assert!(blocks.len() >= 2 && blocks.iter().all(|b| b.text.chars().count() <= 1600));
}

#[test]
fn library_pdfs_planted_into_a_kb_are_cut_by_page() {
    let (_d, state, item, att) = library_with("pdf-kb-plant", "A Paper About Valleys", Sample::Mixed);
    let ix = index::Indexer::default();
    let kb = state.with_db(|c| crate::kb::store::kb_create(c, "毕业论文", "", "2026-11-29T00:00:00Z")).unwrap();
    let sha: String = state.with_db(|c| c.query_row("SELECT sha256 FROM attachments WHERE id = ?1", [att], |r| r.get(0)).map_err(crate::common::err)).unwrap();
    assert!(!state.with_db(|c| kbpdf::planted(c, &sha)).unwrap(), "没种过：后台读完它不起向量模型");
    // 后台还没读：先种着，0 块；种进来的排在前面读
    let p = state.with_db(|c| kbpdf::plant(c, &[att, att, 99_999], &kb, "2026-11-29T00:00:01Z")).unwrap();
    assert!(state.with_db(|c| kbpdf::planted(c, &sha)).unwrap());
    assert_eq!((p.added, p.joined, p.waiting, p.skipped), (1, 0, 1, 1));
    let m = p.material.clone().unwrap();
    assert_eq!((m.source_kind.as_deref(), m.source_ref.as_deref(), m.passages), (Some("attachment"), Some(att.to_string().as_str()), 0));
    assert_eq!(state.with_db(|c| store::next(c)).unwrap().unwrap().attachment_id, Some(att));
    read_all(&state, &ix);
    let m = state.with_db(|c| crate::kb::store::material_get(c, &m.uid)).unwrap();
    assert!(m.passages > 0, "读完了切块");
    let ps = state.with_db(|c| crate::kb::passages::all(c, m.id)).unwrap();
    assert!(ps.iter().all(|x| x.attachment == Some(att) && x.pdf_page.is_some() && x.page.is_some()));
    // 扫描页（第 2 页）是本机识别出来的字，一样切了块
    let scan_words: String = Sample::Mixed.source_text(2).unwrap().split_whitespace().take(3).collect::<Vec<_>>().join(" ");
    let on2: Vec<_> = ps.iter().filter(|x| x.pdf_page == Some(2)).collect();
    assert!(!on2.is_empty() && on2.iter().any(|x| x.text.contains(&scan_words)), "{on2:?}");
    // 块不跨页、按页排
    let pages: Vec<i64> = ps.iter().filter_map(|x| x.pdf_page).collect();
    assert!(pages.windows(2).all(|w| w[0] <= w[1]));
    // 再种一次：同一份，放进另一个库
    let kb2 = state.with_db(|c| crate::kb::store::kb_create(c, "另一个", "", "2026-11-29T00:00:02Z")).unwrap();
    let again = state.with_db(|c| kbpdf::plant(c, &kbpdf::item_pdfs(c, item)?, &kb2, "2026-11-29T00:00:03Z")).unwrap();
    assert_eq!((again.added, again.joined, again.waiting), (0, 1, 0));
    assert_eq!(state.with_db(|c| crate::kb::store::material_get(c, &m.uid)).unwrap().kbs.len(), 2);
    // 引用：页边注带附件和物理页码；找得到这条文献
    let pid = on2[0].id;
    let cites = state.with_db(|c| crate::kb::cite::cites(c, &[crate::kb::cite::Handle::P(pid)])).unwrap();
    assert_eq!((cites[0].attachment, cites[0].pdf_page, cites[0].item), (Some(att), Some(2), Some(item)));
    assert!(cites[0].loc.contains("第 2 页"), "{}", cites[0].loc);
    // 给模型看的检索结果写着 PDF 编号和物理页码
    assert!(crate::kb::retrieve::pdf_at(on2[0]).contains(&format!("PDF-{att} 物理第 2 页")));
    // 候选里没有已经种过的
    assert!(!state.with_db(|c| kbpdf::candidates(c)).unwrap().iter().any(|x| x.source_ref.as_deref() == Some(att.to_string().as_str())));
}

#[test]
fn pdf_chapters_follow_the_outline_and_labels_show() {
    let (_d, state, _item, att) = library_with("pdf-kb-outline", "目录", Sample::Outline);
    let ix = index::Indexer::default();
    read_all(&state, &ix);
    let kb = state.with_db(|c| crate::kb::store::kb_create(c, "库", "", "2026-11-29T00:00:00Z")).unwrap();
    let m = state.with_db(|c| kbpdf::plant(c, &[att], &kb, "2026-11-29T00:00:01Z")).unwrap().material.unwrap();
    let units = state.with_db(|c| crate::kb::passages::outline(c, m.id)).unwrap();
    let outline = engine_pdf::Document::from_bytes(&Sample::Outline.generate().unwrap()).unwrap().outline();
    let want = kbpdf::chapters(&outline);
    if want.is_empty() {
        assert!(units.len() <= 1, "没有能用的目录：一整份");
    } else {
        let labels: Vec<&str> = units.iter().map(|u| u.label.as_str()).collect();
        for (_, title) in &want {
            assert!(labels.contains(&title.as_str()), "章照目录：{labels:?}");
        }
    }
    // 页标签：显示印刷的页码，存物理页码
    let (_d2, state2, _i2, att2) = library_with("pdf-kb-labels", "页标签", Sample::Labels);
    read_all(&state2, &ix);
    let kb = state2.with_db(|c| crate::kb::store::kb_create(c, "库", "", "2026-11-29T00:00:00Z")).unwrap();
    let m = state2.with_db(|c| kbpdf::plant(c, &[att2], &kb, "2026-11-29T00:00:01Z")).unwrap().material.unwrap();
    let ps = state2.with_db(|c| crate::kb::passages::all(c, m.id)).unwrap();
    let first = ps.iter().find(|x| x.pdf_page == Some(1)).expect("第 1 页有字");
    assert_eq!(first.page.as_deref(), Some("i"));
    let fourth = ps.iter().find(|x| x.pdf_page == Some(4)).expect("第 4 页有字");
    assert_eq!(fourth.page.as_deref(), Some("1"));
}

#[test]
fn a_collection_plants_its_pdfs_once() {
    let (_d, state, item, att) = library_with("pdf-kb-collection", "集合里的", Sample::TextEn);
    let col = state
        .with_db(|c| {
            let col = edit::collection_create(c, "政治效能感", None)?;
            edit::collection_add(c, col, &[edit::Target::item(item)])?;
            Ok(col)
        })
        .unwrap();
    assert_eq!(state.with_db(|c| kbpdf::collection_pdfs(c, col, true)).unwrap(), [att]);
}

#[test]
fn a_passage_lights_up_on_its_page() {
    let (_d, state, _item, att) = library_with("pdf-kb-marks", "框", Sample::TextEn);
    let ix = index::Indexer::default();
    read_all(&state, &ix);
    let kb = state.with_db(|c| crate::kb::store::kb_create(c, "库", "", "2026-11-29T00:00:00Z")).unwrap();
    let m = state.with_db(|c| kbpdf::plant(c, &[att], &kb, "2026-11-29T00:00:01Z")).unwrap().material.unwrap();
    let ps = state.with_db(|c| crate::kb::passages::all(c, m.id)).unwrap();
    let p = ps.iter().find(|x| x.pdf_page == Some(2)).unwrap();
    let doc = engine_pdf::Document::from_bytes(&Sample::TextEn.generate().unwrap()).unwrap();
    let marks = kbpdf::passage_marks(&doc, att, 2, &p.text);
    assert_eq!((marks.attachment, marks.page), (att, 2));
    assert!(!marks.rects.is_empty(), "这一段在第 2 页上有框");
    assert!(marks.rects.iter().all(|r| r.width > 0.0 && r.height > 0.0));
    // 别的页上没有这一段：不乱亮
    assert!(kbpdf::passage_marks(&doc, att, 1, &p.text).rects.is_empty());
}

#[test]
fn a_scan_read_before_planting_is_planted_as_a_scan() {
    // 文献库的 PDF 多半是后台先读完、站主后来才种：种的时候就认出扫描件
    let (_d, state, _item, att) = library_with("pdf-kb-scan-late", "A Scanned Two-Column Paper", Sample::ScannedTwoColumn);
    let ix = index::Indexer::default();
    read_all(&state, &ix);
    let kb = state.with_db(|c| crate::kb::store::kb_create(c, "扫描件", "", "2026-11-29T00:00:00Z")).unwrap();
    let p = state.with_db(|c| kbpdf::plant(c, &[att], &kb, "2026-11-29T00:00:01Z")).unwrap();
    let m = p.material.unwrap();
    assert!(m.passages > 0, "读完了的种进来就切块");
    assert_eq!(m.kind, "scan");
}

/// 真扫描件（1.2.1 验收那份，只读打开）：扫描页上每一块亮几个框
/// ```bash
/// PITH_SCAN_DIR=local/acceptance-1.2.1/data PITH_SCAN_ATTACHMENT=39 PITH_SCAN_PAGES=11,12 cargo test -p pith real_scan_marks -- --ignored --nocapture
/// ```
#[test]
#[ignore]
fn real_scan_marks() {
    let dir = std::path::PathBuf::from(std::env::var("PITH_SCAN_DIR").expect("要设 PITH_SCAN_DIR"));
    let att: i64 = std::env::var("PITH_SCAN_ATTACHMENT").ok().and_then(|s| s.parse().ok()).unwrap_or(39);
    let pages: Vec<i64> = std::env::var("PITH_SCAN_PAGES").unwrap_or_else(|_| "12".into()).split(',').filter_map(|s| s.trim().parse().ok()).collect();
    let c = rusqlite::Connection::open_with_flags(dir.join("library.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sha: String = c.query_row("SELECT sha256 FROM attachments WHERE id = ?1", [att], |r| r.get(0)).unwrap();
    let doc = engine_pdf::Document::open(dir.join("attachments").join(&sha[..2]).join(format!("{sha}.pdf"))).unwrap();
    let mut lit = 0;
    let mut all = 0;
    for page in pages {
        let mut st = c.prepare("SELECT id, text FROM passages WHERE attachment_id = ?1 AND pdf_page = ?2 ORDER BY seq").unwrap();
        let rows: Vec<(i64, String)> = st.query_map(rusqlite::params![att, page], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap();
        for (id, text) in rows {
            let t = std::time::Instant::now();
            let m = kbpdf::passage_marks(&doc, att, page, &text);
            all += 1;
            lit += usize::from(!m.rects.is_empty());
            let head: String = text.chars().filter(|c| !c.is_whitespace()).take(24).collect();
            println!("第 {page} 页 段 {id}（{} 字）：{} 个框，{:.1} 秒　{head}", text.chars().count(), m.rects.len(), t.elapsed().as_secs_f32());
        }
    }
    println!("亮了 {lit} / {all} 块");
    assert!(lit * 10 >= all * 8, "扫描页大多数块要亮得出来");
}

/// engine-pdf v1.0.1 的结果提示用 pdf_ocr：Pith 也给（本机识别，免费）
#[test]
fn chat_tools_include_local_ocr() {
    let (_d, state, _item, att) = library_with("pdf-tools-ocr", "扫描", Sample::ScannedTwoColumn);
    let Some(kit) = kit_for(&state, false, None) else { return };
    let said = kit.call("pdf_ocr", &json!({ "file": tools::file_id(att), "pages": [1] }), false, &go, &|_| false).unwrap();
    assert!(said.text.chars().filter(|c| !c.is_whitespace()).count() > 40, "{}", said.text);
    assert!(said.images.is_empty());
}
