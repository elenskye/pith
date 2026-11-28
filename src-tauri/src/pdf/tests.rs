//! PDF 交给 engine-pdf 以后 Pith 这边的接线：每页的字、页标签、扫描页识别的上限、换页符、错误、Mathpix（模拟）、
//! 月上限、共用账本读回来。样本用引擎生成的（`samples` feature：文字、扫描、空白混排的 `mixed` 等）。

use std::sync::atomic::AtomicBool;

use engine_pdf::mathpix::spend::{Entry, Ledger as EngineLedger};
use engine_pdf::mathpix::{FakeTransport, Keys};
use engine_pdf::samples::Sample;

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

