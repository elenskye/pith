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

/// 测试里的截止时间：够用
fn later() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(60)
}

fn run(e: &Env, local: &LocalModels) -> Activation {
    activate(&e.db, &e.studio, local, Q, LIMIT, TODAY, later()).unwrap()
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
        ("Notes/新.md", &note("n-20261214-0022", "名单不全才是主因", "主因在哪", "supersedes: [n-20261214-0021]\n", "新的数据。")),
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
    // 该修 7：按日比；写坏的月、日不算过期；闰年
    assert!(stale("2025-12-01", TODAY) && !stale("2025-12-14", TODAY) && !stale("2025-12-31", TODAY));
    assert!(!stale("2024-13", TODAY) && !stale("2024-02-30", TODAY) && !stale("2023-02-29", TODAY) && stale("2024-02-29", TODAY));
    assert!(stale("2023-02-27", "2024-02-29") && !stale("2023-02-28", "2024-02-29"));
    assert!(!stale("2025", "坏的日期") && !stale("25-01", TODAY));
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
    // 该修 12：四格缩进的围栏是代码，不开围栏；后面正常的小标题照认
    assert_eq!(crate::studio_index::section("## 结论\n甲\n    ```\n## Evidence\n乙", "conclusion"), "甲\n    ```");
    // 合法围栏里的 # 不是小标题；结尾的 # 照 ATX 的规矩去掉
    assert_eq!(crate::studio_index::section("## 结论 ##\n甲\n~~~\n## Evidence\n~~~\n## 依据\n乙", "conclusion"), "甲\n~~~\n## Evidence\n~~~");
}

#[test]
fn nothing_found_puts_nothing_in_front() {
    let e = env("act-empty", &[]);
    let a = run(&e, &mock());
    assert!(a.hits.is_empty() && render(&a, Reader::Chat).is_none());
    assert!(activate(&e.db, &e.studio, &mock(), "  ", LIMIT, TODAY, later()).unwrap().hits.is_empty());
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
            crate::studio_index::fill(c, &studio, &state.local(), None, true)?;
            let uid = store::create(c, "抽样", "t")?;
            let conv = store::get(c, &uid)?;
            let you = chat_run::you_body_with(c, &state.paths.root, &conv, Q, TODAY, None, None, &[])?;
            store::add_message(c, &uid, "you", &you, "t")?;
            Ok(uid)
        })
        .unwrap();
    crate::chat::run::activate_last(&state, &uid, &std::sync::atomic::AtomicBool::new(false));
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
    crate::chat::run::activate_last(&state, &uid, &std::sync::atomic::AtomicBool::new(false));
    assert_eq!(body(), first);
    // 开发版的模拟回答认得出站主问的是哪句
    let req = crate::gateway::Request { messages: history, ..Default::default() };
    assert_eq!(crate::harness::brain::question_of(&req), Q);

    // 重答：笔记改了以后，没改字的重答照原来那句发（不重新激活），改了字的重新组装、重新激活
    std::fs::write(studio.notes().join("试访.md"), note("n-20261214-0061", "试访只能找到一部分漏掉的人", Q, "", "改过的记录。")).unwrap();
    state.with_db(|c| crate::studio_index::sync(c, &studio, &crate::studio_index::TREES.map(str::to_string), false, false).map(|_| ())).unwrap();
    let retry = |text: &str| {
        let position = state.with_db(|c| Ok(store::get(c, &uid)?.messages.last().unwrap().position)).unwrap();
        let r = chat_run::Retry { position, text: text.into(), command: None, env: None, refs: Vec::new() };
        chat_run::retry_in(&state, &state.paths.root, &uid, &r, TODAY, "t2", || {}).unwrap();
        crate::chat::run::activate_last(&state, &uid, &std::sync::atomic::AtomicBool::new(false));
        body()
    };
    assert_eq!(retry(Q), first, "没改字：原来那句的 body 原样（连 sent、activated）");
    let changed = retry("抽样为什么会有偏差？");
    let sent = changed["sent"].as_str().unwrap();
    assert!(sent.starts_with("<脉>") && sent.contains("试访只能找到一部分"), "改了字重新激活：{sent}");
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
        let a = activate(&db, &studio, &local, Q, LIMIT, TODAY, std::time::Instant::now() + BUDGET).unwrap();
        println!("{:?} {} {} top={}", t.elapsed(), a.mode, a.reranked, a.hits[0].target);
    }
}

/// 要修 5：三段取代链（C 推翻 B，B 推翻 A）、正好截到 8 条：留 A 之前先给 B 留位，留不下就不要 A；邻居不把截掉的 A 加回来
#[test]
fn a_superseded_note_is_kept_only_with_room_for_its_replacement() {
    let mut files: Vec<(String, String)> = (1..=6)
        .map(|i| (format!("Notes/n{i}.md"), note(&format!("n-20261214-01{i:02}"), &format!("第 {i} 条看法"), Q, "", "见 [[n-20261214-0201]]。")))
        .collect();
    files.push(("Notes/a.md".into(), note("n-20261214-0201", "抽样为什么会有偏差：最早的判断", Q, "", &format!("{Q}。{Q}。{Q}。"))));
    files.push(("Notes/b.md".into(), note("n-20261214-0202", "后来的判断", Q, "supersedes: n-20261214-0201\n", "后来。")));
    files.push(("Notes/c.md".into(), note("n-20261214-0203", "最新的结论", "名单", "supersedes: n-20261214-0202\n", "最新。")));
    let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let e = env("act-chain", &refs);
    let a = run(&e, &LocalModels::new(Mode::Off, PathBuf::from("/nonexistent")));
    let t = targets(&a);
    assert_eq!(t.len(), LIMIT, "{t:?}");
    assert!(t.contains(&"n-20261214-0203"), "最新的一定在：{t:?}");
    assert!(t.contains(&"n-20261214-0202"), "B 推翻了 A、自己又被 C 推翻：C 在就留 B：{t:?}");
    assert!(!t.contains(&"n-20261214-0201"), "没位置给 A 了：{t:?}");
    assert!(a.hits.iter().all(|h| h.target != "n-20261214-0201"), "邻居也不把截掉的 A 加回来：{:?}", a.hits);
}

/// 要修 7：截止时间到了：不等本机服务，照词索引找、照 RRF 排
#[test]
fn an_expired_deadline_falls_back_to_words() {
    let e = env("act-deadline", &[("Notes/试访.md", &note("n-20261214-0301", "试访能发现抽样框漏掉的人", Q, "", "试访记录。"))]);
    let a = activate(&e.db, &e.studio, &mock(), Q, LIMIT, TODAY, std::time::Instant::now()).unwrap();
    assert_eq!((a.mode, a.reranked), ("keyword", false));
    assert_eq!(targets(&a), ["n-20261214-0301"]);
}

/// 要修 7：站主点了停止：这次激活的结果不要，什么都不写
#[test]
fn a_stopped_reply_drops_the_activation() {
    use crate::chat::store;
    let dir = temp_dir("act-stop");
    let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
    let uid = state
        .with_db(|c| {
            let uid = store::create(c, "抽样", "t")?;
            store::add_message(c, &uid, "you", &serde_json::json!({ "text": Q, "sent": Q }), "t")?;
            Ok(uid)
        })
        .unwrap();
    crate::chat::run::activate_last(&state, &uid, &std::sync::atomic::AtomicBool::new(true));
    let body = state.with_db(|c| Ok(store::get(c, &uid)?.messages.last().unwrap().body.clone())).unwrap();
    assert!(body.get("activated").is_none(), "{body}");
}

/// 该修 6：`<脉>` 整块有上限，按完整条目取舍
#[test]
fn the_block_stays_within_its_budget() {
    let long = "很长的摘要".repeat(48);
    let hits: Vec<Hit> = (0..20)
        .map(|i| Hit {
            key: format!("Notes/{i}.md"),
            kind: "note",
            tool: "pith_read",
            path: None,
            title: format!("第 {i} 条"),
            target: format!("n-20261214-{i:04}"),
            snippet: long.clone(),
            locator: None,
            stale: None,
            superseded_by: Vec::new(),
            via: None,
            of: None,
        })
        .collect();
    let a = Activation { hits, mode: "keyword", reranked: false };
    let text = render(&a, Reader::Mcp).unwrap();
    assert!(crate::agent::usage::estimate_tokens(&text) <= 1500, "{}", crate::agent::usage::estimate_tokens(&text));
    let shown = (0..20).filter(|i| text.contains(&format!("n-20261214-{i:04}"))).count();
    assert!(shown > 0 && shown < 20, "{shown}");
    assert_eq!(text.matches(long.as_str()).count(), shown, "放进去的条目都是完整的");
    assert!(text.ends_with("</脉>"));
}

/// 该修 6：长标题、推翻名单有上限
#[test]
fn long_titles_and_supersede_lists_are_capped() {
    let long = "很长的结论".repeat(60);
    let mut files = vec![("Notes/旧.md".to_string(), note("n-20261214-0400", &long, Q, "", "旧。"))];
    for i in 1..=5 {
        files.push((format!("Notes/新{i}.md"), note(&format!("n-20261214-040{i}"), &format!("新的第 {i} 条"), "别的问题", "supersedes: n-20261214-0400\n", "新。")));
    }
    let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let e = env("act-caps", &refs);
    let a = run(&e, &LocalModels::new(Mode::Off, PathBuf::from("/nonexistent")));
    let old = a.hits.iter().find(|h| h.target == "n-20261214-0400").expect("旧的在");
    assert!(old.title.chars().count() <= 81, "{}", old.title);
    assert_eq!(old.superseded_by.len(), 3);
}

/// 该修 8：向量和重排都不在：整句找不到的按词补上
#[test]
fn without_models_words_fill_in_when_the_whole_sentence_misses() {
    let e = env("act-loose", &[
        ("Notes/分层.md", &note("n-20261214-0501", "Stratified sampling lowers variance", "when does stratified sampling help", "", "Strata that differ reduce the variance of the estimate.")),
        ("Notes/天气.md", &note("n-20261214-0502", "周末适合散步", "周末做什么", "", "天气好。")),
    ]);
    let a = activate(&e.db, &e.studio, &LocalModels::new(Mode::Off, PathBuf::from("/nonexistent")), "why does stratified sampling reduce variance", LIMIT, TODAY, later()).unwrap();
    assert_eq!(targets(&a).first().copied(), Some("n-20261214-0501"), "{:?}", a.hits);
}

/// 该修 9：报告给命中的那一章，导图给导图名、用 pith_map_read 读
#[test]
fn reports_and_maps_come_back_readable() {
    let map = r#"[{"id":"s1","title":"画布","rootTopic":{"id":"r","title":"抽样偏差的来源","children":{"attached":[{"id":"a","title":"拒访"}]}}}]"#;
    let e = env("act-targets", &[
        ("Reports/调查/01.md", "# 抽样为什么会有偏差\n\n第一章。\n"),
        ("Reports/调查/02.md", "# 第二章\n\n别的。\n"),
        ("Maps/偏差/content.json", map),
        ("Maps/偏差/说明.md", "# 抽样为什么会有偏差\n"),
    ]);
    let a = run(&e, &LocalModels::new(Mode::Off, PathBuf::from("/nonexistent")));
    let report = a.hits.iter().find(|h| h.kind == "report").expect("报告");
    assert_eq!(report.target, "Reports/调查/01.md");
    let maps: Vec<&Hit> = a.hits.iter().filter(|h| h.kind == "map").collect();
    assert_eq!(maps.len(), 1, "{maps:?}");
    assert_eq!((maps[0].title.as_str(), maps[0].target.as_str()), ("偏差", "偏差"));
    let text = render(&a, Reader::Mcp).unwrap();
    assert!(text.contains("pith_map_read"), "{text}");
}

#[test]
fn flat_maps_come_back_readable() {
    let map = r#"[{"id":"s1","title":"画布","rootTopic":{"id":"r","title":"抽样为什么会有偏差","children":{"attached":[{"id":"a","title":"拒访"}]}}}]"#;
    let e = env("act-flat-maps", &[
        ("Maps/偏差.json", map),
        ("Maps/调查.json/content.json", map),
        ("Maps/样本.JSON", map),
    ]);
    let a = run(&e, &LocalModels::new(Mode::Off, PathBuf::from("/nonexistent")));
    let c = e.db.lock().unwrap();
    let g = graph::build(&c, &e.studio).unwrap();
    let search = crate::studio_index::query_kinds(&c, &e.studio, Q, LIMIT, &["map"]).unwrap();
    for (name, key) in [("偏差", "Maps/偏差.json"), ("调查.json", "Maps/调查.json"), ("样本", "Maps/样本.JSON")] {
        let hit = a.hits.iter().find(|h| h.key == key).unwrap();
        assert_eq!((hit.title.as_str(), hit.target.as_str(), hit.tool), (name, name, "pith_map_read"));
        let read = crate::maps::agent::read(&e.studio, &hit.target, None).unwrap();
        assert_eq!(read.map, name);
        assert!(read.markdown.contains("拒访"));
        assert_eq!(g.node(key).unwrap().title, name);
        assert_eq!(search.iter().find(|h| h.key == key).unwrap().title, name);
    }
    assert!(crate::studio_index::query(&c, &e.studio, Q, LIMIT).unwrap().is_empty());
}

#[test]
fn flat_map_neighbors_come_back_readable() {
    let e = env("act-flat-map-neighbor", &[
        ("Notes/试访.md", &note("n-20261214-0601", "试访能发现抽样框漏掉的人", Q, "", "见 [[Maps/邻图.json]]。")),
        ("Maps/邻图.json", r#"[{"id":"s","title":"画布","rootTopic":{"id":"r","title":"访问计划"}}]"#),
    ]);
    let a = run(&e, &LocalModels::new(Mode::Off, PathBuf::from("/nonexistent")));
    let hit = a.hits.iter().find(|h| h.key == "Maps/邻图.json").unwrap();
    assert_eq!(hit.via, Some("neighbor"));
    assert_eq!((hit.title.as_str(), hit.target.as_str()), ("邻图", "邻图"));
    let read = crate::maps::agent::read(&e.studio, &hit.target, None).unwrap();
    assert!(read.markdown.contains("访问计划"));
}

/// 冲突稿（带 Pith 标记的）不进激活结果，按词、按邻居都不给；原图照给
#[test]
fn conflict_drafts_stay_out_of_activation() {
    let map = r#"[{"id":"s1","title":"画布","rootTopic":{"id":"r","title":"抽样偏差的来源","children":{"attached":[{"id":"a","title":"拒访"}]}}}]"#;
    let e = env("act-conflict", &[
        ("Maps/偏差/content.json", map),
        ("Maps/偏差 冲突稿/content.json", map),
        ("Maps/偏差 冲突稿/.pith-conflict.json", r#"{"from":"偏差"}"#),
        ("Notes/试访.md", &note("n-20261214-0401", "试访能发现抽样框漏掉的人", Q, "", "见 [[偏差 冲突稿]]、[[偏差]]。")),
    ]);
    for local in [mock(), LocalModels::new(Mode::Off, PathBuf::from("/nonexistent"))] {
        let a = run(&e, &local);
        let maps: Vec<&str> = a.hits.iter().filter(|h| h.kind == "map").map(|h| h.target.as_str()).collect();
        assert!(!maps.contains(&"偏差 冲突稿"), "{:?}", a.hits);
        assert!(maps.contains(&"偏差"), "{:?}", a.hits);
    }
}

#[test]
fn report_neighbors_follow_links_in_both_directions_and_direct_hits_keep_their_chapter() {
    let e = env("act-chapters", &[
        ("Notes/seed.md", "# seedword\n[[Reports/甲/05]]"),
        ("Reports/甲/01.md", "导言"),
        ("Reports/甲/05.md", "第五章"),
        ("Notes/other.md", "# otherword\n[[Reports/乙]]"),
        ("Reports/乙/01.md", "导言"),
        ("Reports/乙/04.md", "directword"),
        ("Reports/丙/01.md", "导言"),
        ("Reports/丙/03.md", "[[Notes/seed]]"),
    ]);
    let local = LocalModels::new(Mode::Off, PathBuf::new());
    let hits = activate(&e.db, &e.studio, &local, "seedword", 8, TODAY, later()).unwrap().hits;
    for path in ["Reports/甲/05.md", "Reports/丙/03.md"] {
        assert!(hits.iter().any(|h| h.via == Some("neighbor") && h.target == path), "{hits:?}");
    }
    let other = activate(&e.db, &e.studio, &local, "otherword", 8, TODAY, later()).unwrap();
    assert!(other.hits.iter().any(|h| h.target == "Reports/乙/01.md"));
    let direct = activate(&e.db, &e.studio, &local, "directword", 8, TODAY, later()).unwrap();
    assert_eq!(direct.hits[0].target, "Reports/乙/04.md");
    assert_eq!(direct.hits[0].via, None);
}

#[test]
fn neighbor_ranking_is_scoped_to_linked_chapters_then_the_folder() {
    let e = env("act-chapter-rank", &[
        ("Notes/00.md", "---\nclaim: quartz quartz quartz quartz quartz\n---\n[[Reports/甲/02]] [[Reports/甲/04]] [[Reports/乙]]"),
        ("Reports/甲/01.md", "# quartz quartz quartz"),
        ("Reports/甲/02.md", "无关"),
        ("Reports/甲/04.md", "quartz"),
        ("Reports/乙/01.md", "无关"),
        ("Reports/乙/03.md", "quartz"),
        ("Reports/乙/05.md", "quartz"),
    ]);
    // 让直接命中名额全给标题里的笔记，报告只能从邻居进来。
    for i in 1..PER_LIST {
        std::fs::write(e.studio.notes().join(format!("{i:02}.md")), "---\nclaim: quartz\n---\n背景资料。调查方法。问卷设计。正文内容。引言。").unwrap();
    }
    index(&e.db.lock().unwrap(), &e.studio);
    let local = LocalModels::new(Mode::Off, PathBuf::new());
    let a = activate(&e.db, &e.studio, &local, "quartz", 8, TODAY, later()).unwrap();
    for path in ["Reports/甲/04.md", "Reports/乙/03.md"] {
        assert!(a.hits.iter().any(|h| h.via == Some("neighbor") && h.target == path), "{:?}", a.hits);
    }
}

#[test]
fn a_passage_in_a_later_snapshot_finds_the_chapter_citing_the_doi() {
    use crate::web::store::{NewBlock, NewPage, save};
    let e = env("act-web-chapter", &[
        ("Reports/调查/01.md", "第一章"),
        ("Reports/调查/06.md", "10.1234/paper"),
    ]);
    let url = "https://publisher.org/10.1234/paper/full";
    let mut keys = Vec::new();
    for text in ["earlyversion", "laterversion"] {
        let c = e.db.lock().unwrap();
        let page = save(&c, &NewPage { url, final_url: url, kind: "html", title: "文献",
            blocks: vec![NewBlock { role: "body".into(), text: text.into(), ..Default::default() }],
            ..Default::default()
        }, None).unwrap();
        let m = crate::kb::store::plant_web(&c, page, TODAY).unwrap();
        keys.push(format!("source:{}", m.uid));
    }
    let local = LocalModels::new(Mode::Off, PathBuf::new());
    let a = activate(&e.db, &e.studio, &local, "laterversion", 8, TODAY, later()).unwrap();
    assert_eq!(a.hits[0].key, keys[0]);
    assert!(a.hits.iter().any(|h| h.target == "Reports/调查/06.md" && h.via == Some("neighbor")));
}
