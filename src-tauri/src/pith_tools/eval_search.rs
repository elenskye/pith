//! 检索命中率评测（手动跑）。只读一份库和 Studio 的副本，终端只打印聚合数字：
//! `PITH_SEARCH_EVAL=<目录> PITH_LOCAL_MODELS=off|real PITH_LLM_DIR=<LLM 文件夹> cargo test -p pith --lib pith_tools::eval_search::real_copy_hit_rate -- --ignored --exact --nocapture`
//! 目录里要有 `data/`（library.db、search.db、Studio/；索引里的 root 改成这份 Studio）和两张题单：
//! `rewritten.tsv`、`source.tsv`，每行「类别、查询、目标」，制表符隔开，目标是笔记编号或 `M<材料号>`。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use super::*;
use crate::common::err;
use crate::local::LocalModels;
use crate::paths::DataPaths;

#[derive(Default)]
struct Score {
    ranks: Vec<Option<usize>>,
    empty: usize,
    ms: Vec<f64>,
}

impl Score {
    fn print(&mut self, name: &str) {
        let n = self.ranks.len().max(1) as f64;
        let top = |k: usize| self.ranks.iter().flatten().filter(|r| **r < k).count() as f64 / n * 100.0;
        self.ms.sort_by(f64::total_cmp);
        let at = |p: f64| self.ms.get(((self.ms.len() as f64 - 1.0) * p) as usize).copied().unwrap_or_default();
        println!("{name}\tn={}\t前1 {:.1}%\t前5 {:.1}%\t前10 {:.1}%\t空 {:.1}%\t{:.0} / {:.0} ms", self.ranks.len(), top(1), top(5), top(10), self.empty as f64 / n * 100.0, at(0.5), at(0.95));
    }
}

fn ask(ctx: &Ctx<'_>, q: &str, kinds: Option<&[&str]>, score: &mut Score, right: impl Fn(&Value) -> bool) -> bool {
    let mut args = json!({ "q": q, "limit": 10 });
    if let Some(kinds) = kinds { args["kinds"] = json!(kinds); }
    let at = Instant::now();
    let out = call("pith_search", &args, ctx).unwrap();
    score.ms.push(at.elapsed().as_secs_f64() * 1000.0);
    let hits = out.data["hits"].as_array().unwrap();
    score.empty += usize::from(hits.is_empty());
    let rank = hits.iter().position(right);
    score.ranks.push(rank);
    rank.is_some()
}

#[test]
#[ignore]
fn real_copy_hit_rate() {
    let dir = PathBuf::from(std::env::var("PITH_SEARCH_EVAL").expect("先设 PITH_SEARCH_EVAL"));
    let mut state = AppState::open_for_tools(DataPaths::new(dir.join("data"))).unwrap();
    *state.local.get_mut().unwrap() = Arc::new(LocalModels::detect(PathBuf::new()));
    println!("本机模型：{:?}", state.local().mode());
    let ctx = Ctx::outside(&state, Client::new("codex"), Origin::Local);
    let only = std::env::var("PITH_EVAL_ONLY").unwrap_or_default();
    let run = |part: &str| only.is_empty() || only.split(',').any(|x| x == part);
    let show = std::env::var_os("PITH_EVAL_SHOW").is_some();

    let notes: Vec<(String, String, String, String)> = state.with_db(|c| {
        let mut st = c.prepare("SELECT note, path, claim, answers FROM search.studio_files WHERE kind = 'note' AND note IS NOT NULL ORDER BY path").map_err(err)?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)
    }).unwrap();
    if run("notes") {
        for (label, kinds, step) in [("只找笔记", Some(&["note"][..]), 1), ("默认全选", None, 12)] {
            let mut scores = [Score::default(), Score::default(), Score::default()];
            for (_, path, claim, answers) in notes.iter().step_by(step) {
                let right = |h: &Value| h["path"] == path.as_str();
                for q in answers.lines() { ask(&ctx, q, kinds, &mut scores[0], right); }
                ask(&ctx, claim, kinds, &mut scores[1], right);
                ask(&ctx, path.rsplit('/').next().unwrap().trim_end_matches(".md"), kinds, &mut scores[2], right);
            }
            for (score, name) in scores.iter_mut().zip(["answers", "claim", "文件名"]) { score.print(&format!("{label} · {name}")); }
        }
    }
    for (file, part, sets) in [("rewritten.tsv", "rewritten", vec![("只找笔记", Some(&["note"][..])), ("默认全选", None)]), ("source.tsv", "source", vec![("只找原文", Some(&["source"][..])), ("默认全选", None)])] {
        if !run(part) { continue; }
        let list = std::fs::read_to_string(dir.join(file)).unwrap();
        for (label, kinds) in sets {
            let mut scores: BTreeMap<&str, Score> = BTreeMap::new();
            for line in list.lines().filter(|l| !l.trim().is_empty()) {
                let [class, q, target] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("题单写错了：{line}") };
                let right = |h: &Value| matches_target(h, target);
                let found = ask(&ctx, q, kinds, scores.entry(class).or_default(), right);
                if show && !found { println!("  没找到\t{label}\t{q}\t{target}"); }
            }
            let mut all = Score::default();
            for (class, score) in &mut scores {
                all.ranks.extend(score.ranks.iter().copied());
                all.empty += score.empty;
                all.ms.extend(score.ms.iter().copied());
                score.print(&format!("{part} · {label} · {class}"));
            }
            all.print(&format!("{part} · {label} · 合计"));
        }
    }
    if run("headings") {
        // 带章节号的整行标题：能不能找回写着这个标题的那份材料
        let headings: Vec<(i64, String)> = state.with_db(|c| {
            let mut st = c.prepare("SELECT material_id, text FROM passages WHERE role = 'heading' AND text GLOB '[0-9]*.[0-9]* *' AND length(text) BETWEEN 8 AND 60 ORDER BY id").map_err(err)?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)
        }).unwrap();
        let mut score = Score::default();
        for (m, q) in headings.iter().step_by((headings.len() / 100).max(1)) {
            ask(&ctx, q, Some(&["source"]), &mut score, |h| h["material"] == *m);
        }
        score.print("带章节号的标题 · 只找原文");
    }
    if run("read") { read_back(&state, &ctx, &notes); }
    if run("ids") { identifiers(&state, &ctx); }
}

/// 交出去的各种写法读不读得回来
fn read_back(state: &AppState, ctx: &Ctx<'_>, notes: &[(String, String, String, String)]) {
    let files: Vec<(String, String)> = state.with_db(|c| {
        let mut st = c.prepare("SELECT kind, path FROM search.studio_files WHERE kind NOT IN ('map') AND lower(path) NOT LIKE '%.pptx' ORDER BY path").map_err(err)?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)
    }).unwrap();
    let mut tally: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let mut try_one = |name: &'static str, target: &str, want: &str| {
        let ok = call("pith_read", &json!({ "target": target, "limit": 1 }), ctx).is_ok_and(|o| o.data["path"].as_str().is_some_and(|p| matches_path(p, want)));
        let t = tally.entry(name).or_default();
        t.0 += usize::from(ok);
        t.1 += 1;
    };
    for (id, path, claim, _) in notes.iter().step_by(6) {
        try_one("笔记 [[编号]]", &format!("[[{id}]]"), path);
        try_one("笔记 [[编号|题名]]", &format!("[[{id}|{claim}]]"), path);
        try_one("笔记 题名", claim, path);
        try_one("笔记 文件名", path.rsplit('/').next().unwrap().trim_end_matches(".md"), path);
    }
    for (kind, path) in files.iter().step_by(3) {
        let key = crate::graph::studio_key(kind, path);
        try_one("path 原样", path, path);
        try_one("key", &key, &if key == *path { key.clone() } else { format!("{key}/") });
        try_one("不带 .md", path.trim_end_matches(".md"), path);
        try_one("NFD", &path.nfd().collect::<String>(), path);
        try_one("带 #小标题", &format!("{path}#结论"), path);
        try_one("[[路径]]", &format!("[[{}]]", path.trim_end_matches(".md")), path);
        try_one("Studio/ 开头", &format!("Studio/{path}"), path);
        try_one("绝对路径", &state.studio().root.join(path).to_string_lossy(), path);
    }
    for (name, (ok, n)) in tally { println!("读回 · {name}\t{ok} / {n}"); }
}

/// 同一条文献换个写法找不找得到
fn identifiers(state: &AppState, ctx: &Ctx<'_>) {
    type Row = (i64, Option<String>, Option<String>, Option<String>);
    let rows: Vec<Row> = state.with_db(|c| {
        let mut st = c.prepare("SELECT i.id, i.doi, i.isbn, (SELECT value FROM item_fields f WHERE f.item_id = i.id AND f.field = 'archiveID') FROM items i WHERE i.deleted_at IS NULL").map_err(err)?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)
    }).unwrap();
    let mut tally: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let mut find = |name: &'static str, q: String, id: i64| {
        let out = call("pith_library_search", &json!({ "q": q }), ctx).unwrap();
        let t = tally.entry(name).or_default();
        t.0 += usize::from(out.data["items"].as_array().unwrap().iter().any(|x| x["id"] == id));
        t.1 += 1;
    };
    for (id, doi, isbn, arxiv) in rows {
        if id % 5 == 0 { find("item 761", format!("item {id}"), id); }
        if let Some(d) = doi {
            find("DOI 原样", d.clone(), id);
            find("DOI 网址、大写", format!("https://doi.org/{}", d.to_uppercase()), id);
        }
        if let Some(i) = isbn.as_deref().and_then(crate::text::normalize_isbn) {
            find("ISBN 原样", i.clone(), id);
            if let Some(ten) = crate::import::intake::isbn10_of(&i) {
                find("ISBN-10", ten.clone(), id);
                find("ISBN-10 带连字符", format!("{}-{}-{}-{}", &ten[..1], &ten[1..4], &ten[4..9], &ten[9..]), id);
            }
        }
        if let Some(a) = arxiv.filter(|a| a.starts_with("arXiv:")) {
            find("arXiv 带版本号", format!("{a}v2"), id);
            find("arXiv 网址", format!("https://arxiv.org/abs/{}", &a[6..]), id);
        }
    }
    for (name, (ok, n)) in tally { println!("编号 · {name}\t{ok} / {n}"); }
}


fn matches_target(hit: &Value, target: &str) -> bool {
    match target.strip_prefix('M').and_then(|m| m.parse::<i64>().ok()) {
        Some(m) => hit["material"] == m,
        None => hit["target"] == target,
    }
}

fn matches_path(path: &str, want: &str) -> bool {
    if want.ends_with('/') { path.starts_with(want) } else { path == want }
}

#[test]
fn same_title_and_path_prefix_are_not_matches() {
    for title in ["", "同名"] {
        let hit = json!({"title": title, "material": 1});
        assert!(matches_target(&hit, "M1"));
        assert!(!matches_target(&hit, "M2"));
    }
    assert!(matches_path("Reports/ABC/a.md", "Reports/ABC/"));
    assert!(!matches_path("Reports/ABCD/a.md", "Reports/ABC/"));
    assert!(matches_path("Notes/A.md", "Notes/A.md"));
    assert!(!matches_path("Notes/A.md.bak", "Notes/A.md"));
}
