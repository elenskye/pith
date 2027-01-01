//! `pith_citation`：原来的两种题录一个字不变（`fixtures/citation-*.txt` 是加引用键之前跑出来的），键另起一段、另一个字段。
use serde_json::json;

use super::tests::fixture;
use super::{Client, Ctx, Origin, call};
use crate::AppState;
use crate::local::Mode;

fn add(state: &AppState, uid: &str, item_type: &str, patch: serde_json::Value) -> i64 {
    state.with_db(|c| {
        let id = crate::edit::item_create(c, item_type, None)?;
        crate::edit::item_update(c, id, &serde_json::from_value(patch).unwrap())?;
        c.execute("UPDATE items SET uid = ?1 WHERE id = ?2", rusqlite::params![uid, id]).map_err(crate::common::err)?;
        Ok(id)
    }).unwrap()
}

fn library(state: &AppState) {
    add(state, "01ARZ3NDEKTSV4RRFFQ69G5FA1", "book", json!({
        "fields": {"title": "抽样手册", "date": "2024", "language": "zh-CN", "publisher": "示例出版社", "place": "北京"},
        "creators": [{"role": "author", "literal": "林青"}],
    }));
    add(state, "01ARZ3NDEKTSV4RRFFQ69G5FA2", "journalArticle", json!({
        "fields": {"title": "Civic attitudes in synthetic panels", "container": "Journal of Synthetic Social Science", "date": "2021-06",
            "volume": "12", "issue": "3", "pages": "45-67", "DOI": "10.5555/rl.0001", "extra": "PMID: 1\nCitation Key: civic_2021"},
        "creators": [{"role": "author", "family": "Lindqvist", "given": "Mara"}, {"role": "author", "family": "Okafor", "given": "Daniel"}],
    }));
}

#[test]
fn citations_stay_word_for_word() {
    let (_dir, state) = fixture("pith-citation-same", Mode::Off);
    library(&state);
    let ctx = Ctx::outside(&state, Client::new("claude-ai"), Origin::Local);
    for (format, expected) in [
        ("csl-json", include_str!("fixtures/citation-csl.txt")),
        ("brief", include_str!("fixtures/citation-brief.txt")),
    ] {
        let out = call("pith_citation", &json!({"ids": [2, 1, 99999], "format": format}), &ctx).unwrap();
        let (text, items) = expected.trim_end().split_once("\n===\n").unwrap();
        assert_eq!(out.text, format!("{text}\n\n引用键：2 → civic_2021；1 → lin2024"));
        assert_eq!(out.data["keys"], json!({"1": "lin2024", "2": "civic_2021"}));
        assert_eq!(serde_json::to_string(&out.data["items"]).unwrap(), items);
    }
}

/// 短题录里名单太长的列前三位和总数，十位以内全列；完整的 CSL 不变
#[test]
fn a_crowded_short_citation_lists_the_first_few_and_the_count() {
    let (_dir, state) = fixture("pith-citation-crowd", Mode::Off);
    let people = |n: usize| (0..n).map(|i| json!({"role": "author", "family": format!("F{i}"), "given": "G"})).collect::<Vec<_>>();
    let add = |uid: &str, title: &str, n: usize| add(&state, uid, "journalArticle", json!({"fields": {"title": title, "date": "2024"}, "creators": people(n)}));
    let (ten, many, zh) = (add("01ARZ3NDEKTSV4RRFFQ69G5FB1", "Ten", 10), add("01ARZ3NDEKTSV4RRFFQ69G5FB2", "Many", 3000), add("01ARZ3NDEKTSV4RRFFQ69G5FB3", "合作组论文", 11));
    let ctx = Ctx::outside(&state, Client::new("claude-ai"), Origin::Local);
    let out = call("pith_citation", &json!({"ids": [ten, many, zh], "format": "brief"}), &ctx).unwrap();
    assert!(out.data["items"][0].as_str().unwrap().contains("F9") && !out.data["items"][0].as_str().unwrap().contains("authors"));
    let (en, cn) = (out.data["items"][1].as_str().unwrap(), out.data["items"][2].as_str().unwrap());
    assert!(en.contains(", et al. [3000 authors] (2024) Many.") && en.contains("F2") && !en.contains("F3"), "{en}");
    assert!(cn.contains("等 11 人（2024）《合作组论文》") && !cn.contains("F3"), "{cn}");
    let full = call("pith_citation", &json!({"ids": [many], "format": "csl-json"}), &ctx).unwrap();
    assert_eq!(full.data["items"][0]["author"].as_array().unwrap().len(), 3000);
}
