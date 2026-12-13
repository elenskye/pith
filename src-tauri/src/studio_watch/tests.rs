use super::*;
use crate::db::tests::temp_dir;
use crate::local::{LocalModels, Mode};
use crate::paths::DataPaths;
use std::fs;
use std::sync::{Arc, atomic::Ordering};

fn wait_for(mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < until, "十秒内没等到文件事件的结果");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn real_notify_indexes_and_journals_studio_and_wakes_intake() {
    let dir = temp_dir("studio-watch-notify");
    let state = Arc::new(AppState::init(DataPaths::new(dir.join("data"))));
    let studio = state.studio();
    let data = &state.paths.root;
    let inbox = dir.join("Inbox");
    fs::create_dir(&inbox).unwrap();
    state.with_db(|c| {
        crate::import::watch::add(c, inbox.to_str().unwrap(), &dir, data, "2000-01-01T00:00:00").map(|_| ())
    }).unwrap();
    let (send, recv) = mpsc::channel();
    let (ready, started) = mpsc::channel();
    let worker = thread::spawn({
        let state = state.clone();
        let send = send.clone();
        move || {
            let changed = |event: &str| {
                if event == "studio-changed" {
                    let _ = ready.send(());
                }
            };
            let mut native = notify::recommended_watcher(|_| {}).unwrap();
            match native.watch(&state.studio().root, RecursiveMode::Recursive) {
                Ok(()) => {
                    drop(native);
                    let config = notify::Config::default().with_follow_symlinks(false);
                    run::<notify::RecommendedWatcher>(&state, send, recv, config, changed);
                }
                Err(e) if matches!(e.kind, notify::ErrorKind::WatchStartFailed) => {
                    eprintln!("原生监听没启动，用 notify 的轮询后端验证文件事件：{e}");
                    let config = notify::Config::default().with_follow_symlinks(false).with_poll_interval(Duration::from_millis(150)).with_compare_contents(true);
                    run::<notify::PollWatcher>(&state, send, recv, config, changed);
                }
                Err(e) => panic!("起不了监听：{e}"),
            }
        }
    });
    *state.studio_watch.worker.lock().unwrap() = Some((send, worker));
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    wait_for(|| state.intake.scan_requested.swap(false, Ordering::SeqCst));

    let first = notes::save(data, &studio, "---\nclaim: 青年失业率统计口径变更\nconfidence: 高\n---\n## 结论\n## 依据\n抽样调查", "pith", "").unwrap();
    let another = "---\nid: n-20000101-0009\nclaim: 青年失业率统计口径变更。\n---\n唯一检索词";
    let second = "Notes/Finder.md";
    fs::write(studio.root.join(second), another).unwrap();
    fs::write(studio.projects().join("别收.md"), another).unwrap();
    fs::create_dir_all(studio.notes().join(".藏")).unwrap();
    fs::write(studio.notes().join(".藏/别收.md"), another).unwrap();
    fs::write(studio.root.join(".pith/别收.md"), another).unwrap();
    fs::write(studio.chats("Pith").join("对话.md"), "---\ntitle: Pith 对话\n---\n估计方法").unwrap();
    crate::chat::handbook::create_user(data, &studio, "own-skill", "检查抽样分布").unwrap();
    fs::write(inbox.join("article.pdf"), b"%PDF-1.4").unwrap();

    let query = |q: &str| state.with_db(|c| studio_index::query(c, &studio, q, 18)).unwrap();
    let tagged = || state.with_db(|c| {
        c.query_row("SELECT count(*) FROM search.studio_vecs WHERE path = ?1", [second], |r| r.get::<_, i64>(0)).map_err(crate::common::err)
    }).unwrap() == 1;
    wait_for(|| query("唯一检索词").iter().any(|h| h.path == second) && tagged());
    assert_eq!(notes::similar(data, &studio, second).unwrap(), [first.id.as_str()]);
    assert_eq!(notes::similar(data, &studio, &first.path).unwrap(), ["n-20000101-0009"]);
    let found = query("唯一检索词");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].snippet, "唯一检索词");
    wait_for(|| !query("估计方法").is_empty() && !query("检查抽样分布").is_empty()
        && state.intake.scan_requested.load(Ordering::SeqCst));

    fs::write(studio.root.join(second), format!("{another}\n前一稿")).unwrap();
    fs::write(studio.root.join(second), format!("{another}\n后一稿")).unwrap();
    wait_for(|| query("后一稿").len() == 1);
    fs::remove_file(studio.root.join(second)).unwrap();
    wait_for(|| query("唯一检索词").is_empty());

    let moved = state.with_db(|c| crate::studio::set_home(c, data, dir.join("New Studio").to_str())).unwrap();
    state.studio_watch.refresh();
    wait_for(|| query("统计口径").is_empty());
    fs::write(moved.notes().join("新.md"), "新位置的检索词").unwrap();
    wait_for(|| state.with_db(|c| studio_index::query(c, &moved, "新位置", 10)).unwrap().len() == 1);

    state.studio_watch.stop();
    let log = notes::log_list(&studio, 30).unwrap();
    assert_eq!(log.len(), 4, "{log:?}");
    assert_eq!(log.iter().map(|row| row.entry.action.as_str()).collect::<Vec<_>>(), ["external", "external", "external", "save"]);
    assert!(log[0].entry.deleted);
    for row in &log[..3] {
        assert_eq!(row.entry.path, second);
        assert_eq!(row.entry.kind, "note");
        assert!(row.entry.round.is_none() && !row.can_undo);
    }
}

#[test]
fn search_titles_and_note_vectors() {
    let dir = temp_dir("studio-watch-vectors");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let c = studio_index::open(&dir).unwrap();
    let same = "人口普查的抽样误差估计";
    for (path, text) in [
        ("Notes/A.md", format!("---\nid: a\nclaim: {same}\nanswers:\n  - 怎样比较测量偏差\n---\n## 结论\n按地区分层")),
        ("Notes/B.md", format!("---\nid: b\nclaim: {same}。\n---\n按地区分层")),
        ("Notes/C.md", "---\nid: c\nclaim: 深海章鱼靠腕足探索\n---\n抽样误差".into()),
        ("Notes/D.md", "---\nid: d\nclaim: 怎样比较测量偏差\n---\n对照实验".into()),
        ("Chats/Claude/聊天.md", "---\nclient: 隐藏字段\n---\n## 讨论抽样误差\n一段对话".into()),
        ("Skills/s/SKILL.md", "---\nname: 分层抽样误差分析\n---\n先读样本。".into()),
        ("Skills/s/别收.md", "唯一词组".into()),
    ] {
        let path = studio.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let scopes = studio_index::TREES.map(str::to_string);
    studio_index::sync(&c, &studio, &scopes, false, true).unwrap();
    let hits = studio_index::query(&c, &studio, "抽样误差", 10).unwrap();
    assert_eq!(hits.iter().take(2).map(|h| h.kind.as_str()).collect::<Vec<_>>(), ["note", "note"]);
    assert!(hits.iter().any(|h| h.title == "讨论抽样误差"));
    assert!(hits.iter().any(|h| h.title == "分层抽样误差分析"));
    for q in ["隐藏字段", "唯一词组"] {
        assert!(studio_index::query(&c, &studio, q, 10).unwrap().is_empty());
    }

    let off = LocalModels::new(Mode::Off, studio.llm());
    assert!(!studio_index::fill(&c, &studio, &off, None, false).unwrap());
    assert_eq!(studio_index::similar(&c, &studio, "Notes/A.md", false).unwrap(), ["b", "c"]);
    let mock = LocalModels::new(Mode::Mock, studio.llm());
    assert!(studio_index::fill(&c, &studio, &mock, None, true).unwrap());
    let semantic = |path: &str| {
        let mut ids = studio_index::similar(&c, &studio, path, true).unwrap();
        ids.sort_unstable();
        ids
    };
    assert_eq!(semantic("Notes/A.md"), ["b", "d"]);
    assert_eq!(semantic("Notes/B.md"), ["a"]);
    assert!(semantic("Notes/C.md").is_empty());
    assert_eq!(semantic("Notes/D.md"), ["a"]);

    let saved = notes::save(&dir, &studio, &format!("---\nclaim: {same}\nconfidence: 高\n---\n## 结论\n## 依据"), "pith", "").unwrap();
    assert_eq!(saved.similar, ["a", "b"]);
    let updated = notes::update(&dir, &studio, &saved.id, "---\nclaim: 怎样比较测量偏差\nconfidence: 高\n---\n## 结论\n## 依据", "pith", "").unwrap();
    assert_eq!(updated.similar, ["a", "d"]);
    assert!(studio_index::query(&c, &studio, same, 10).unwrap().iter().all(|h| h.path != saved.path));
}

#[test]
fn indexing_only_uses_local_embeddings() {
    for forbidden in ["gateway::", "make_model", "default_model"] {
        assert!(!include_str!("../studio_index.rs").contains(forbidden), "{forbidden}");
        assert!(!include_str!("../studio_watch.rs").contains(forbidden), "{forbidden}");
    }
}
