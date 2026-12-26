//! 阅读器里的查找（1.2.0 第 4 期）：走 engine-pdf 的 `find`（简繁、全角半角、连字、换行断词都能找，扫描页用识别的字和框），
//! 交回的样子就是 Web 套件 `ViewerOptions.search` 要的（`Found<Location>`）。
//!
//! - 扫描页每次查都要现做识别（每页约半秒）：后台已经读完的 PDF，只查文字页，加上识别出的字里（宽松地）对得上的扫描页；
//!   还没读完的整份查。
//! - 新的一次查找把上一次停掉（阅读器里一边打字一边查）。

use std::sync::Mutex;

use engine_pdf::find::{Found, Location, Options, Query};
use engine_pdf::{Cancel, Document};

/// 上一次还在查的：新的一次来了就停掉它
static RUNNING: Mutex<Option<Cancel>> = Mutex::new(None);

/// 宽松地折一下：小写、去掉空白和常见标点（挑扫描页、筛标注用；PDF 里的查找，真正的比较在引擎里）
pub(crate) fn fold(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// 要查哪几页：`pages` 是后台存下的每页（物理页码、字从哪来、字），没读完是 None（整份查）
pub fn candidates(total: u32, pages: Option<&[crate::pdf::PageText]>, query: &str) -> Vec<u32> {
    let Some(pages) = pages.filter(|p| !p.is_empty()) else { return (1..=total).collect() };
    let q = fold(query);
    let words: Vec<String> = query.split_whitespace().map(fold).filter(|w| !w.is_empty()).collect();
    let mut out: Vec<u32> = pages
        .iter()
        .filter(|p| match p.source {
            crate::pdf::Source::Text => true,
            crate::pdf::Source::Ocr => {
                let t = fold(&p.text);
                t.contains(&q) || (!words.is_empty() && words.iter().all(|w| t.contains(w.as_str())))
            }
            _ => false,
        })
        .map(|p| p.index)
        .filter(|&i| i <= total)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// 查一次。查到一半被新的一次停掉：交回 Err("已停止")
pub fn find(doc: &Document, pages: &[u32], query: &str, max_hits: usize) -> Result<Found<Location>, String> {
    let cancel = Cancel::new();
    if let Ok(mut r) = RUNNING.lock()
        && let Some(old) = r.replace(cancel.clone())
    {
        old.cancel();
    }
    let q = Query { text: query.trim().to_string(), max_hits: max_hits.clamp(1, 500), context: 40, regex: false };
    let out = if pages.is_empty() {
        Ok(Found { hits: Vec::new(), total: 0, truncated: false })
    } else {
        engine_pdf::find::find(doc, pages, &q, &Options::default(), &cancel, &|_, _| {}).map_err(|e| if cancel.is_cancelled() { "已停止".to_string() } else { e.to_string() })
    };
    // 查完了留在 RUNNING 里也无妨：下一次停掉它什么也不发生
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::{PageText, Source};

    fn page(index: u32, source: Source, text: &str) -> PageText {
        PageText { index, label: None, source, text: text.into() }
    }

    #[test]
    fn scanned_pages_are_searched_only_when_their_words_are_there() {
        let pages = [page(1, Source::Text, "anything"), page(2, Source::Ocr, "Political\nEfficacy matters"), page(3, Source::Ocr, "other words"), page(4, Source::Blank, "")];
        assert_eq!(candidates(4, Some(&pages), "political efficacy"), [1, 2]);
        assert_eq!(candidates(4, Some(&pages), "政治"), [1], "扫描页里没有这句不现做识别");
        assert_eq!(candidates(4, None, "x"), [1, 2, 3, 4], "没读完：整份查");
    }

    /// 交回的 JSON 就是 Web 套件 `FindResult` 的样子
    #[test]
    fn found_serializes_like_the_web_kit_wants() {
        use engine_pdf::samples::Sample;
        let doc = Document::from_bytes(&Sample::TextEn.generate().unwrap()).unwrap();
        let words: String = Sample::TextEn.source_text(2).unwrap().split_whitespace().take(3).collect::<Vec<_>>().join(" ");
        let f = find(&doc, &candidates(doc.page_count(), None, &words), &words, 10).unwrap();
        let v = serde_json::to_value(&f).unwrap();
        let hit = &v["hits"][0];
        assert_eq!(hit["location"]["page"], 2);
        assert!(hit["location"]["rects"][0]["width"].as_f64().unwrap() > 0.0);
        assert_eq!(hit["how"], "phrase");
        assert_eq!(hit["source"], "text");
        assert!(v["total"].as_u64().unwrap() >= 1 && v["truncated"].is_boolean());
    }
}
