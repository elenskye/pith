//! 激活：能回答这个问题的笔记排第一；被推翻的排在新笔记后面、新笔记一定在；过期的往后排、带提示；带上脉上连着的点；
//! 中英小标题当同一栏；Pith 对话里放在站主那句前面、只放一次；什么都没有时不放。

use std::path::PathBuf;
use std::sync::Mutex;

use rusqlite::Connection;

use super::*;
use crate::db::tests::{memory_db, temp_dir};
use crate::local::Mode;

const TODAY: &str = "2026-12-14";
const Q: &str = "抽样为什么会有偏差";

fn mock() -> LocalModels {
    LocalModels::new(Mode::Mock, PathBuf::from("/nonexistent"))
}

struct Env {
    _dir: crate::db::tests::TempDir,
    studio: Studio,
    db: Mutex<Connection>,
}

fn env(name: &str, notes: &[(&str, &str)]) -> Env {
    let dir = temp_dir(name);
    let studio = Studio::new(dir.join("Studio"));
    for (rel, text) in notes {
        let p = studio.root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let c = memory_db();
    index(&c, &studio);
    Env { _dir: dir, studio, db: Mutex::new(c) }
}

fn index(c: &Connection, studio: &Studio) {
    crate::studio_index::sync(c, studio, &crate::studio_index::TREES.map(str::to_string), false, false).unwrap();
    crate::studio_index::fill(c, studio, &mock(), None, true).unwrap();
}

fn note(id: &str, claim: &str, answers: &str, extra: &str, body: &str) -> String {
    format!("---\nid: {id}\nclaim: {claim}\nanswers: [\"{answers}\"]\nconfidence: 高\n{extra}---\n## 结论\n{claim}\n## 依据\n{body}\n")
}

fn run(e: &Env, local: &LocalModels) -> Activation {
    activate(&e.db, &e.studio, local, Q, LIMIT, TODAY).unwrap()
}

fn targets(a: &Activation) -> Vec<&str> {
    a.hits.iter().filter(|h| h.via != Some("neighbor")).map(|h| h.target.as_str()).collect()
}

#[test]
fn the_note_that_answers_the_question_comes_first() {
    let e = env("act-first", &[
        ("Notes/试访.md", &note("n-20261214-0001", "试访能发现抽样框漏掉的人", Q, "", "试访记录。")),
        // 正文里的词更多，但回答的不是这个问题
        ("Notes/分层.md", &note("n-20261214-0002", "分层让样本更像总体", "怎样让样本更像总体", "", "抽样 偏差 抽样 偏差 抽样的偏差。")),
        ("Notes/天气.md", &note("n-20261214-0003", "周末适合散步", "周末做什么", "", "天气好。")),
    ]);
    for local in [mock(), LocalModels::new(Mode::Off, PathBuf::from("/nonexistent"))] {
        let a = run(&e, &local);
        assert_eq!(targets(&a).first().copied(), Some("n-20261214-0001"), "{:?}", a.hits);
    }
    let a = run(&e, &mock());
    assert_eq!((a.mode, a.reranked), ("semantic", true));
    let off = run(&e, &LocalModels::new(Mode::Off, PathBuf::from("/nonexistent")));
    assert_eq!((off.mode, off.reranked), ("keyword", false), "本机模型用不了照样能按词找");
}

#[test]
fn superseded_notes_go_last_and_bring_the_new_one() {
    let e = env("act-supersede", &[
        // 旧的那篇正好回答这个问题，本来会排第一
        ("Notes/旧.md", &note("n-20261214-0011", "抽样偏差主要来自拒访", Q, "", "早期的判断。")),
        ("Notes/新.md", &note("n-20261214-0012", "偏差主要来自抽样框不全", "偏差从哪里来", "supersedes: n-20261214-0011\n", "新的数据。")),
        ("Notes/别的.md", &note("n-20261214-0013", "抽样要先定总体", "抽样先做什么", "", "抽样的偏差要先看总体。")),
    ]);
    let a = run(&e, &mock());
    let t = targets(&a);
    let old = t.iter().position(|x| *x == "n-20261214-0011").expect("旧的还在");
    let new = t.iter().position(|x| *x == "n-20261214-0012").expect("新的一定带上");
    assert!(new < old, "{t:?}");
    assert_eq!(old, t.len() - 1, "被推翻的排最后：{t:?}");
    let old_hit = a.hits.iter().find(|h| h.target == "n-20261214-0011").unwrap();
    assert_eq!(old_hit.superseded_by, ["n-20261214-0012"]);
    let text = render(&a, Reader::Mcp).unwrap();
    assert!(text.contains("已被 n-20261214-0012 推翻"), "{text}");

    // 新的那篇和问题没有一个字一样：照样被带出来，标明推翻了谁
    let e = env("act-supersede-far", &[
        ("Notes/旧.md", &note("n-20261214-0021", "抽样偏差主要来自拒访", Q, "", "早期的判断。")),
        ("Notes/新.md", &note("n-20261214-0022", "名单不全才是主因", "主因是什么", "supersedes: [n-20261214-0021]\n", "新的数据。")),
    ]);
    let a = run(&e, &LocalModels::new(Mode::Off, PathBuf::from("/nonexistent")));
    let t = targets(&a);
    assert_eq!(t, ["n-20261214-0022", "n-20261214-0021"]);
    assert_eq!((a.hits[0].via, a.hits[0].of.as_deref()), (Some("supersedes"), Some("n-20261214-0021")));
}

#[test]
fn stale_notes_go_after_fresh_ones_with_a_hint() {
    let e = env("act-stale", &[
        ("Notes/老数.md", &note("n-20261214-0031", "抽样偏差在三成以内", Q, "as_of: 2023-06\n", "老数据。")),
        ("Notes/新数.md", &note("n-20261214-0032", "抽样的偏差一成左右", "抽样偏差多大", "as_of: 2026\n", "新数据。")),
    ]);
    let a = run(&e, &mock());
    assert_eq!(targets(&a), ["n-20261214-0032", "n-20261214-0031"]);
    assert_eq!(a.hits[1].stale.as_deref(), Some("2023-06"));
    assert!(render(&a, Reader::Chat).unwrap().contains("截至 2023-06，可能已经过时"));
    assert!(stale("2025-11", TODAY) && !stale("2025-12", TODAY) && stale("2024", TODAY) && !stale("2025", TODAY) && !stale("最近", TODAY));
}

#[test]
fn neighbors_on_the_graph_come_along() {
    let dir = temp_dir("act-neighbors");
    let studio = Studio::new(dir.join("Studio"));
    let c = memory_db();
    let m = crate::kb::store::material_add(&c, &crate::kb::store::Material { kind: "full".into(), title: "调查手册".into(), body: "名单要覆盖总体。".into(), ..Default::default() }, "t").unwrap();
    let p: i64 = c.query_row("SELECT MIN(id) FROM passages WHERE material_id = ?1", [m.id], |r| r.get(0)).unwrap();
    for (rel, text) in [
        ("Notes/试访.md", note("n-20261214-0041", "试访能发现抽样框漏掉的人", Q, &format!("sources: [P{p}]\n"), "见 [[n-20261214-0042]]。")),
        ("Notes/无关.md", note("n-20261214-0042", "周末适合散步", "周末去哪", "", "天气好。")),
    ] {
        let path = studio.root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    index(&c, &studio);
    let e = Env { _dir: dir, studio, db: Mutex::new(c) };
    // 只按词找（模拟的向量会让没一个字一样的也沾上一点分）
    let a = run(&e, &LocalModels::new(Mode::Off, PathBuf::from("/nonexistent")));
    assert_eq!(targets(&a).first().copied(), Some("n-20261214-0041"));
    let near: Vec<(&str, &str, Option<&str>)> = a.hits.iter().filter(|h| h.via == Some("neighbor")).map(|h| (h.kind, h.target.as_str(), h.of.as_deref())).collect();
    assert!(near.contains(&("note", "n-20261214-0042", Some("n-20261214-0041"))), "{:?}", a.hits);
    assert!(near.iter().any(|(k, t, _)| *k == "source" && *t == format!("P{p}")), "原文邻居给段落编号：{near:?}");
    let text = render(&a, Reader::Chat).unwrap();
    assert!(text.starts_with("<脉>") && text.ends_with("</脉>") && text.contains("连着的："), "{text}");
}

#[test]
fn chinese_and_english_headings_are_one_column() {
    // 英文笔记的 Conclusion 和中文的「结论」同一栏：结论里有这个词的排在只在依据里有的前面
    let e = env("act-headings", &[
        ("Notes/a.md", "---\nid: n-20261214-0051\nclaim: Pilot\nconfidence: 高\n---\n## Evidence\nwarranty warranty\n## Conclusion\nnothing here\n"),
        ("Notes/b.md", "---\nid: n-20261214-0052\nclaim: Frame\nconfidence: 高\n---\n# Conclusion\nwarranty matters\n## Evidence\nnothing\n"),
    ]);
    let c = e.db.lock().unwrap();
    let hits = crate::studio_index::query_kind(&c, &e.studio, "warranty", 5, Some("note")).unwrap();
    assert_eq!(hits.iter().map(|h| h.note.as_deref().unwrap()).collect::<Vec<_>>(), ["n-20261214-0052", "n-20261214-0051"]);
    assert_eq!(crate::studio_index::section("## 结论\n甲\n```\n# 依据\n```\n## Evidence\n乙", "conclusion"), "甲\n```\n# 依据\n```");
}

#[test]
fn nothing_found_puts_nothing_in_front() {
    let e = env("act-empty", &[]);
    let a = run(&e, &mock());
    assert!(a.hits.is_empty() && render(&a, Reader::Chat).is_none());
    assert!(activate(&e.db, &e.studio, &mock(), "  ", LIMIT, TODAY).unwrap().hits.is_empty());
}

#[test]
fn pith_chat_puts_the_activation_before_your_sentence_once() {
    use crate::chat::{run as chat_run, store};
    let dir = temp_dir("act-chat");
    let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
    let studio = state.studio();
    std::fs::create_dir_all(studio.notes()).unwrap();
    std::fs::write(studio.notes().join("试访.md"), note("n-20261214-0061", "试访能发现抽样框漏掉的人", Q, "", "试访记录。")).unwrap();
    let uid = state
        .with_db(|c| {
            crate::studio_index::sync(c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false)?;
            crate::studio_index::fill(c, &studio, &state.local, None, true)?;
            let uid = store::create(c, "抽样", None, None, "t")?;
            let conv = store::get(c, &uid)?;
            let you = chat_run::you_body_with(c, &state.paths.root, &conv, Q, TODAY, None, None, &[])?;
            store::add_message(c, &uid, "you", &you, "t")?;
            Ok(uid)
        })
        .unwrap();
    crate::chat::run::activate_last(&state, &uid);
    let body = || state.with_db(|c| Ok(store::get(c, &uid)?.messages.last().unwrap().body.clone())).unwrap();
    let first = body();
    let sent = first["sent"].as_str().unwrap();
    assert!(sent.starts_with("<脉>") && sent.contains("n-20261214-0061"), "{sent}");
    assert!(sent.ends_with(Q), "站主那句在最后：{sent}");
    assert_eq!(first["text"], Q, "界面上看的那句不变");
    // 给模型的历史里有它，系统提示不动
    let history = chat_run::history(&state.with_db(|c| store::get(c, &uid)).unwrap());
    assert!(history[0].text().starts_with("<脉>"));
    // 再来一次（重答、接着写）：不重做
    crate::chat::run::activate_last(&state, &uid);
    assert_eq!(body(), first);
    // 开发版的模拟回答认得出站主问的是哪句
    let req = crate::gateway::Request { messages: history, ..Default::default() };
    assert_eq!(crate::harness::brain::question_of(&req), Q);
}

/// 真服务下的用时（每句话都跑，要快）：
/// `PITH_LOCAL_MODELS=real PITH_LLM_DIR=<LLM 文件夹> cargo test -p pith real_activation_time -- --ignored --nocapture`
#[test]
#[ignore]
fn real_activation_time() {
    let local = LocalModels::detect(PathBuf::new());
    assert_eq!(local.mode(), Mode::Real, "先设 PITH_LOCAL_MODELS=real 和 PITH_LLM_DIR");
    let mut files: Vec<(String, String)> = (0..60)
        .map(|i| (format!("Notes/n{i}.md"), note(&format!("n-20261214-{i:04}"), &format!("第 {i} 条：调查里样本和总体的关系"), &format!("问题 {i} 怎样看样本"), "", &"抽样框、拒访、加权都会影响样本能不能代表总体。".repeat(4))))
        .collect();
    files.push(("Notes/答.md".into(), note("n-20261214-9999", "试访能发现抽样框漏掉的人", Q, "", "试访记录。")));
    let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let dir = temp_dir("act-real");
    let studio = Studio::new(dir.join("Studio"));
    for (rel, text) in &refs {
        let p = studio.root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let c = memory_db();
    crate::studio_index::sync(&c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false).unwrap();
    crate::studio_index::fill(&c, &studio, &local, None, true).unwrap();
    let db = Mutex::new(c);
    for _ in 0..3 {
        let t = std::time::Instant::now();
        let a = activate(&db, &studio, &local, Q, LIMIT, TODAY).unwrap();
        println!("{:?} {} {} top={}", t.elapsed(), a.mode, a.reranked, a.hits[0].target);
    }
}
