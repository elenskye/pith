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

/// 起盯盘的线程；`state.studio_watch.stop()` 收
fn watch(state: &Arc<AppState>, changed: impl Fn(&str) + Send + 'static) {
    let (send, recv) = mpsc::channel();
    let worker = thread::spawn({
        let state = state.clone();
        let send = send.clone();
        move || {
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
}

/// 开着的时候外面改了报告的章节：启动时拍的基线配得上，撤得回去
#[test]
fn a_chapter_saved_outside_while_running_can_be_undone() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("studio-watch-report");
    let state = Arc::new(AppState::init(DataPaths::new(dir.join("data"))));
    let (studio, data) = (state.studio(), &state.paths.root);
    let report = studio.root.join("Reports/demo");
    fs::create_dir_all(&report).unwrap();
    fs::write(report.join("01.md"), "原来的").unwrap();
    watch(&state, |_| {});
    let shadow = crate::project::undo::Shadow::dir_of(data, crate::project::undo::STUDIO, &report);
    wait_for(|| crate::project::undo::pinned(&shadow).is_ok_and(|p| !p.is_empty()));
    fs::write(report.join("01.md"), "外面改的").unwrap();
    let row = || notes::log_list(&studio, 5).unwrap().into_iter().find(|r| r.entry.path == "Reports/demo/01.md");
    wait_for(|| row().is_some());
    assert!(row().unwrap().can_undo);
    notes::log_undo(data, &studio, &row().unwrap().entry.id).unwrap();
    assert_eq!(fs::read_to_string(report.join("01.md")).unwrap(), "原来的");
    state.studio_watch.stop();
}

#[test]
fn real_notify_indexes_and_journals_studio_and_wakes_intake() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("studio-watch-notify");
    let state = Arc::new(AppState::init(DataPaths::new(dir.join("data"))));
    let studio = state.studio();
    let data = &state.paths.root;
    let inbox = dir.join("Inbox");
    fs::create_dir(&inbox).unwrap();
    state.with_db(|c| {
        crate::import::watch::add(c, inbox.to_str().unwrap(), &dir, data, "2000-01-01T00:00:00").map(|_| ())
    }).unwrap();
    let (ready, started) = mpsc::channel();
    let (lab, labs) = mpsc::channel();
    watch(&state, move |event| {
        if event == "studio-changed" {
            let _ = ready.send(());
        }
        if event == "labs-changed" {
            let _ = lab.send(());
        }
    });
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    wait_for(|| state.intake.scan_requested.swap(false, Ordering::SeqCst));
    // 实验页听的是另一个事件：开着就有一次，写了、删了各再来一次
    let lab_changed = || labs.recv_timeout(Duration::from_secs(10)).unwrap();
    lab_changed();
    fs::create_dir_all(studio.lab().join("one")).unwrap();
    fs::write(studio.lab().join("one/spec.json"), r#"{"title":"盯盘看见的实验"}"#).unwrap();
    lab_changed();
    let labs_found = || state.with_db(|c| studio_index::query(c, &studio, "盯盘看见的实验", 9)).unwrap().len();
    wait_for(|| labs_found() == 1);
    fs::remove_dir_all(studio.lab().join("one")).unwrap();
    lab_changed();
    wait_for(|| labs_found() == 0);

    let first = notes::store(data, &studio, notes::Edit::Save(None), "---\nclaim: 青年失业率统计口径变更\nconfidence: 高\n---\n## 结论\n## 依据\n抽样调查", "pith", "", &state.local()).unwrap();
    let another = "---\nid: n-20000101-0009\nclaim: 青年失业率统计口径变更。\n---\n唯一检索词";
    let second = "Notes/Finder.md";
    fs::write(studio.root.join(second), another).unwrap();
    fs::write(studio.projects().join("别收.md"), another).unwrap();
    fs::create_dir_all(studio.notes().join(".藏")).unwrap();
    fs::write(studio.notes().join(".藏/别收.md"), another).unwrap();
    fs::write(studio.root.join(".pith/别收.md"), another).unwrap();
    fs::write(studio.chats("Pith").join("对话.md"), "---\ntitle: Pith 对话\n---\n估计方法").unwrap();
    crate::chat::handbook::create_user(data, &studio, "own-skill", "检查抽样分布", None).unwrap();
    fs::write(inbox.join("article.pdf"), b"%PDF-1.4").unwrap();

    let query = |q: &str| state.with_db(|c| studio_index::query(c, &studio, q, 18)).unwrap();
    let tagged = || state.with_db(|c| {
        c.query_row("SELECT count(*) FROM search.studio_vecs WHERE path = ?1", [second], |r| r.get::<_, i64>(0)).map_err(crate::common::err)
    }).unwrap() == 1;
    wait_for(|| query("唯一检索词").iter().any(|h| h.path == second) && tagged());
    let c = studio_index::open(data).unwrap();
    assert_eq!(studio_index::similar(&c, &studio, second, true).unwrap(), [first.id.as_str()]);
    assert_eq!(studio_index::similar(&c, &studio, &first.path, true).unwrap(), ["n-20000101-0009"]);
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

    // 交稿后 Finder 只改文件夹名，盯盘自动改成品名并清旧点。
    let spec = serde_json::from_value(serde_json::json!({"name":"测试", "pages":[{"layout":"仅标题","fill":[{"slot":"标题","text":"演示"}]}]})).unwrap();
    let ppt = engine_ppt::edit::create(engine_ppt::template::builtin(), &spec, &|_| Err("无图片".into()),
        engine_ppt::Limits::default(), &engine_core::Cancel::default()).unwrap();
    crate::decks::publish::import(data, &studio, crate::decks::Who { client: "Pith", model: "", merge: &[] },
        "更名前的演示", &ppt.bytes, &engine_core::Cancel::default()).unwrap();
    wait_for(|| query("更名前的演示").len() == 1);
    fs::rename(studio.decks().join("更名前的演示"), studio.decks().join("改名后的演示")).unwrap();
    wait_for(|| query("更名前的演示").is_empty() && query("改名后的演示").len() == 1);
    assert!(studio.decks().join("改名后的演示/改名后的演示-v1.pptx").is_file());

    let moved = crate::studio::set_home(&state, dir.join("New Studio").to_str()).unwrap();
    wait_for(|| query("统计口径").is_empty());
    fs::write(moved.notes().join("新.md"), "新位置的检索词").unwrap();
    wait_for(|| state.with_db(|c| studio_index::query(c, &moved, "新位置", 10)).unwrap().len() == 1);

    state.studio_watch.stop();
    let log = notes::log_list(&studio, 30).unwrap();
    assert_eq!(log.iter().filter(|r| r.entry.kind == "deck").map(|r| r.entry.action.as_str()).collect::<Vec<_>>(), ["rename", "publish"]);
    let skill = log.iter().filter(|r| r.entry.kind == "skill").collect::<Vec<_>>();
    assert_eq!(skill.len(), 1);
    assert_eq!(skill[0].entry.action, "save");
    assert!(skill[0].can_undo);
    let log: Vec<_> = log.into_iter().filter(|r| !matches!(r.entry.kind.as_str(), "deck" | "skill" | "lab")).collect();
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
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let dir = temp_dir("studio-watch-vectors");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let c = studio_index::open(&dir).unwrap();
    let same = "人口普查的抽样误差估计";
    for (path, text) in [
        ("Notes/A.md", format!("---\nid: a\nclaim: {same}\nanswers:\n  - 怎样比较测量偏差\n---\n## 结论\n> 按地区分层\n- [[抽样计划]]\n* 执行")),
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
    let hits = studio_index::query(&c, &studio, "抽样计划", 10).unwrap();
    assert_eq!(hits[0].snippet, "结论 按地区分层 抽样计划 执行");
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

    let saved = notes::store(&dir, &studio, notes::Edit::Save(None), &format!("---\nclaim: {same}\nconfidence: 高\n---\n## 结论\n## 依据"), "pith", "", &mock).unwrap();
    assert_eq!(saved.similar, ["a", "b"]);
    let updated = notes::store(&dir, &studio, notes::Edit::Save(Some(&saved.id)), "---\nclaim: 怎样比较测量偏差\nconfidence: 高\n---\n## 结论\n## 依据", "pith", "", &mock).unwrap();
    assert_eq!(updated.similar, ["a", "d"]);
    assert!(studio_index::query(&c, &studio, same, 10).unwrap().iter().all(|h| h.path != saved.path));
}

#[test]
fn continuous_events_run_at_the_batch_deadline() {
    let first = Instant::now();
    let mut pending = BTreeMap::new();
    queue(&mut pending, "Notes", "Notes/刚放进来的笔记.md", first);
    assert_eq!(pending["Notes"].at, first + DEBOUNCE);
    for seconds in 1..=5 {
        queue(&mut pending, "Notes", "Notes/不断保存的笔记.md", first + Duration::from_secs(seconds));
    }
    assert_eq!(pending["Notes"].at, first + Duration::from_secs(5));
    assert_eq!(pending["Notes"].paths.len(), 2);
}

/// 外面只改了大小写：增量扫描不把旧拼法当成还在（大小写不敏感的卷上旧拼法也 stat 得到）
#[test]
fn case_only_renames_drop_the_old_spelling() {
    let dir = temp_dir("studio-index-case");
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let c = studio_index::open(&dir).unwrap();
    fs::write(studio.notes().join("abc.md"), "---\nid: a\nclaim: 甲\n---\n正文").unwrap();
    studio_index::sync(&c, &studio, &studio_index::TREES.map(str::to_string), false, true).unwrap();
    fs::rename(studio.notes().join("abc.md"), studio.notes().join("ABC.md")).unwrap();
    let paths = || -> Vec<String> {
        c.prepare("SELECT path FROM search.studio_files WHERE kind = 'note' ORDER BY path").unwrap()
            .query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    studio_index::sync(&c, &studio, &["Notes/abc.md".into(), "Notes/ABC.md".into()], false, false).unwrap();
    assert_eq!(paths(), ["Notes/ABC.md"]);
    // 只来了旧拼法的事件也一样
    fs::rename(studio.notes().join("ABC.md"), studio.notes().join("Abc.md")).unwrap();
    studio_index::sync(&c, &studio, &["Notes/ABC.md".into()], false, false).unwrap();
    studio_index::sync(&c, &studio, &["Notes/Abc.md".into()], false, false).unwrap();
    assert_eq!(paths(), ["Notes/Abc.md"]);
}

#[test]
fn sources_retry_backs_off_and_new_events_keep_the_wait() {
    assert_eq!(retry_after(1), DEBOUNCE);
    assert_eq!(retry_after(2), DEBOUNCE * 2);
    assert_eq!(retry_after(5), DEBOUNCE * 16);
    assert_eq!(retry_after(40), RETRY_MAX);
    assert!((1..60).all(|n| retry_after(n) <= retry_after(n + 1)));

    let now = Instant::now();
    let hold = now + retry_after(6);
    let mut pending = BTreeMap::new();
    pending.insert("Sources", Pending { at: hold, deadline: hold, hold: Some(hold), paths: HashSet::new() });
    queue(&mut pending, "Sources", "Sources/新放的.pdf", now);
    assert_eq!(pending["Sources"].at, hold);
    assert_eq!(pending["Sources"].paths.len(), 1);
}

#[test]
fn recovering_a_failed_watch_reconciles_unseen_files() {
    let dir = temp_dir("studio-watch-recovery");
    let state = Arc::new(AppState::init(DataPaths::new(dir.join("data"))));
    let studio = state.studio();
    fs::rename(&studio.root, dir.join("offline")).unwrap();
    let (send, recv) = mpsc::channel();
    let (changed, changes) = mpsc::channel();
    let worker = thread::spawn({
        let state = state.clone();
        let send = send.clone();
        move || {
            let config = notify::Config::default().with_manual_polling();
            run::<notify::PollWatcher>(&state, send, recv, config, |event| {
                if event == "studio-changed" {
                    let _ = changed.send(());
                }
            });
        }
    });
    changes.recv_timeout(Duration::from_secs(10)).unwrap();
    fs::create_dir_all(studio.notes()).unwrap();
    fs::write(studio.notes().join("漏扫.md"), "恢复监听前写进来的笔记").unwrap();
    let c = studio_index::open(&state.paths.root).unwrap();
    assert!(studio_index::query(&c, &studio, "写进来", 10).unwrap().is_empty());
    send.send(Message::Refresh).unwrap();
    changes.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(studio_index::query(&c, &studio, "写进来", 10).unwrap()[0].path, "Notes/漏扫.md");
    send.send(Message::Stop).unwrap();
    worker.join().unwrap();
}

/// 没开着的时候复制的实验，开起来就换成自己的编号
#[test]
fn a_copied_lab_is_told_apart_on_start() {
    let dir = temp_dir("studio-watch-twins");
    let state = Arc::new(AppState::init(DataPaths::new(dir.join("data"))));
    let studio = state.studio();
    let id = crate::common::new_uid().unwrap();
    let spec = format!("{{\"id\": \"{id}\", \"title\": \"抽样\"}}");
    let put = |name: &str| {
        fs::create_dir_all(studio.lab().join(name)).unwrap();
        fs::write(studio.lab().join(name).join("spec.json"), &spec).unwrap();
    };
    put("Z");
    state.with_db(|c| studio_index::sync(c, &studio, &studio_index::TREES.map(str::to_string), false, true)).unwrap();
    put("A");
    let (send, recv) = mpsc::channel();
    let (changed, changes) = mpsc::channel();
    let worker = thread::spawn({
        let (state, send) = (state.clone(), send.clone());
        move || run::<notify::PollWatcher>(&state, send, recv, notify::Config::default().with_manual_polling(), |event| {
            if event == "studio-changed" { let _ = changed.send(()); }
        })
    });
    changes.recv_timeout(Duration::from_secs(10)).unwrap();
    send.send(Message::Stop).unwrap();
    worker.join().unwrap();
    let read = |name: &str| fs::read_to_string(studio.lab().join(name).join("spec.json")).unwrap();
    assert_eq!(read("Z"), spec);
    assert!(read("A") != spec && read("A").ends_with("\"title\": \"抽样\"}"));
}

#[test]
fn watcher_stops_while_another_file_descriptor_holds_the_write_lock() {
    use std::os::fd::AsRawFd;

    let dir = temp_dir("studio-watch-stop");
    let state = AppState::init(DataPaths::new(dir.join("data")));
    let lock = fs::File::create(state.studio().root.join(".pith/write.lock")).unwrap();
    assert_eq!(unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) }, 0);
    let (send, recv) = mpsc::channel();
    let (done, stopped) = mpsc::channel();
    let worker = thread::spawn({
        let send = send.clone();
        move || {
            run::<notify::PollWatcher>(&state, send, recv, notify::Config::default().with_manual_polling(), |_| {});
            let _ = done.send(());
        }
    });
    send.send(Message::Stop).unwrap();
    let stopped_with_lock = stopped.recv_timeout(Duration::from_secs(3));
    drop(lock);
    worker.join().unwrap();
    stopped_with_lock.unwrap();
}

#[test]
fn indexing_only_uses_local_embeddings() {
    for forbidden in ["gateway::", "make_model", "default_model"] {
        assert!(!include_str!("../studio_index.rs").contains(forbidden), "{forbidden}");
        assert!(!include_str!("../studio_watch.rs").contains(forbidden), "{forbidden}");
    }
}

#[test]
fn studio_watcher_indexes_recent_logged_writes_from_another_process_without_duplicates() {
    use crate::kb::index::sig;
    use crate::notes::log;
    use std::time::SystemTime;

    let data = temp_dir("studio-watch-cross-process");
    let studio = Studio::new(data.join("Studio"));
    fs::create_dir_all(studio.notes()).unwrap();
    let c = studio_index::open(&data).unwrap();
    let scopes = ["Notes".into()];
    let kept = "Notes/kept.md";
    let renamed = "Notes/renamed.md";
    let dropped = "Notes/dropped.md";
    let changed = "Notes/externally-changed.md";
    let stale = "Notes/stale.md";
    for path in [kept, dropped, changed, stale] {
        fs::write(studio.root.join(path), "原来的词").unwrap();
    }
    studio_index::sync(&c, &studio, &scopes, false, false).unwrap();

    // 模拟另一个进程留下的文件和日志；GUI 的 wrote() 缓存与搜索索引还没更新。
    let entry = |path: &str, at, hashes| log::LogEntry {
        id: crate::common::new_uid().unwrap(), at, action: "merge".into(), kind: "note".into(), path: path.into(),
        note: None, title: String::new(), client: "claude".into(), model: String::new(), deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes,
    };
    {
        let _guard = notes::WriteGuard::take(&studio).unwrap();
        fs::remove_file(studio.root.join(kept)).unwrap();
        fs::remove_file(studio.root.join(dropped)).unwrap();
        fs::write(studio.root.join(renamed), "合并内容").unwrap();
        fs::write(studio.root.join(changed), "后来外部写入").unwrap();
        fs::write(studio.root.join(stale), "过期内容").unwrap();
        let mut journal = log::open(&studio).unwrap();
        let old = crate::text::iso_of(SystemTime::now() - Duration::from_secs(61));
        log::append(&mut journal, &entry(stale, old, BTreeMap::from([(stale.into(), Some(sig("过期内容")))]))).unwrap();
        log::append(&mut journal, &entry(renamed, crate::text::now_iso(), BTreeMap::from([
            (kept.into(), None),
            (dropped.into(), None),
            (renamed.into(), Some(sig("合并内容"))),
            (changed.into(), Some(sig("合并时的内容"))),
        ]))).unwrap();
    }
    assert!(!self_write(&studio, renamed, Some(sig("合并内容"))));
    {
        let _guard = notes::WriteGuard::take(&studio).unwrap();
        studio_index::sync(&c, &studio, &scopes, true, false).unwrap();
    }
    let rows = notes::log_list(&studio, 10).unwrap();
    let external: HashSet<_> = rows.iter().filter(|row| row.entry.action == "external").map(|row| row.entry.path.as_str()).collect();
    assert_eq!(external, HashSet::from([changed, stale]));
    assert_eq!(studio_index::query(&c, &studio, "合并内容", 10).unwrap()[0].path, renamed);
    assert!(studio_index::query(&c, &studio, "原来的词", 10).unwrap().is_empty());
}

/// 要修 8：报告、导图的普通文件事件也进索引的队列（每个 Studio 索引的文件夹，加 Library、Sources）
#[test]
fn report_and_map_events_are_queued() {
    let root = PathBuf::from("/studio");
    let mut pending = BTreeMap::new();
    let event = Event::new(notify::EventKind::Modify(notify::event::ModifyKind::Any))
        .add_path(root.join("Reports/调查/01.md"))
        .add_path(root.join("Maps/偏差/content.json"))
        .add_path(root.join("Decks/改名后的稿"))
        .add_path(root.join("Sources/Files/a.md"))
        .add_path(root.join("Projects/草稿.md"));
    assert!(!dispatch(event, &root, &HashSet::new(), &mut pending));
    assert_eq!(pending.keys().copied().collect::<Vec<_>>(), ["Decks", "Maps", "Reports", "Sources"]);
    assert!(pending["Maps"].paths.contains("Maps/偏差/content.json"));
    assert!(pending["Decks"].paths.contains("Decks"));
}

/// 提交稿的基准出现、没了：隐藏的路径照样换成重扫那个文件夹；别的隐藏路径照旧不管
#[test]
fn a_submission_base_requeues_its_folder() {
    let root = PathBuf::from("/studio");
    let queued = |path: &str| {
        let mut pending = BTreeMap::new();
        dispatch(Event::new(notify::EventKind::Any).add_path(root.join(path)), &root, &HashSet::new(), &mut pending);
        pending.into_values().flat_map(|p| p.paths).collect::<Vec<_>>()
    };
    for path in ["Reports/调查-submission/.pith/base.json", "Reports/调查-submission/.pith"] {
        assert_eq!(queued(path), ["Reports/调查-submission"], "{path}");
    }
    for path in ["Reports/调查/.pith/record.json", "Reports/.fork-x.pith-report.tmp/.pith/base.json", "Reports/a/b/.pith/base.json", "Notes/a/.pith/base.json", "Reports/.pith/base.json"] {
        assert!(queued(path).is_empty(), "{path}");
    }
}

type Worker = (crate::db::tests::TempDir, Arc<AppState>, Studio, mpsc::Sender<Message>, mpsc::Receiver<String>, JoinHandle<()>);

/// 手动喂事件的监听线程，头一遍已经同步完
fn worker(name: &str) -> Worker {
    let dir = temp_dir(name);
    let state = Arc::new(AppState::init(DataPaths::new(dir.join("data"))));
    let studio = state.studio();
    let (send, recv) = mpsc::channel();
    let (changed, changes) = mpsc::channel();
    let handle = thread::spawn({
        let (state, send) = (state.clone(), send.clone());
        move || run::<notify::PollWatcher>(&state, send, recv, notify::Config::default().with_manual_polling(), |event| { let _ = changed.send(event.to_string()); })
    });
    heard(&changes, "studio-changed", Duration::from_secs(10)).unwrap();
    (dir, state, studio, send, changes, handle)
}

fn heard(changes: &mpsc::Receiver<String>, event: &str, wait: Duration) -> Result<(), mpsc::RecvTimeoutError> {
    let until = Instant::now() + wait;
    while changes.recv_timeout(until.saturating_duration_since(Instant::now()))? != event {}
    Ok(())
}

fn touch(studio: &Studio, send: &mpsc::Sender<Message>, rel: &str) {
    send.send(Message::Event(Ok(Event::new(notify::EventKind::Any).add_path(crate::project::roots::real(&studio.root).join(rel))))).unwrap();
}

/// 日志记不上的那一批：索引也不算写成，好了一起补上
#[test]
fn a_batch_survives_a_failing_journal() {
    let (_dir, state, studio, send, changes, handle) = worker("studio-watch-log-error");
    let (log, aside) = (studio.root.join(".pith/log.jsonl"), studio.root.join(".pith/log-aside"));
    if log.exists() { fs::rename(&log, &aside).unwrap(); }
    fs::create_dir_all(&log).unwrap();
    fs::create_dir_all(studio.notes()).unwrap();
    fs::write(studio.notes().join("补记.md"), "日志坏着的时候写进来的笔记").unwrap();
    touch(&studio, &send, "Notes/补记.md");
    let early = heard(&changes, "studio-changed", DEBOUNCE * 2);
    fs::remove_dir(&log).unwrap();
    let again = heard(&changes, "studio-changed", Duration::from_secs(15));
    send.send(Message::Stop).unwrap();
    handle.join().unwrap();
    assert!(early.is_err());
    again.unwrap();
    let c = studio_index::open(&state.paths.root).unwrap();
    assert_eq!(studio_index::query(&c, &studio, "日志坏着", 10).unwrap()[0].path, "Notes/补记.md");
    let logged = notes::log_list(&studio, 100).unwrap();
    assert_eq!(logged.iter().filter(|row| row.entry.action == "external" && row.entry.path == "Notes/补记.md").count(), 1);
}

/// 原文层没写成的那一批留着，好了自己补上
#[test]
fn a_sources_batch_survives_a_failing_sync() {
    let (_dir, state, studio, send, changes, handle) = worker("studio-watch-sources-error");
    let file = studio.root.join("Sources/a.md");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "# 原文\n\n一段话。").unwrap();
    let missing = || state.with_db(|c| c.query_row("SELECT COUNT(*) FROM kb_files WHERE copy_path = 'Sources/a.md' AND missing_at IS NOT NULL", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())).unwrap();
    touch(&studio, &send, "Sources/a.md");
    wait_for(|| state.with_db(|c| c.query_row("SELECT COUNT(*) FROM kb_files WHERE copy_path = 'Sources/a.md'", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())).unwrap() == 1);
    heard(&changes, "source-layer-synced", Duration::from_secs(10)).unwrap();
    while changes.recv_timeout(DEBOUNCE).is_ok() {}
    let sql = |sql: &str| state.with_db(|c| c.execute_batch(sql).map_err(|e| e.to_string())).unwrap();
    sql("CREATE TRIGGER stuck BEFORE UPDATE OF missing_at ON kb_files BEGIN SELECT RAISE(FAIL, '写不进'); END");
    fs::remove_file(&file).unwrap();
    touch(&studio, &send, "Sources/a.md");
    let early = heard(&changes, "source-layer-synced", DEBOUNCE * 2);
    sql("DROP TRIGGER stuck");
    let again = heard(&changes, "source-layer-synced", Duration::from_secs(15));
    send.send(Message::Stop).unwrap();
    handle.join().unwrap();
    assert!(early.is_err());
    again.unwrap();
    assert_eq!(missing(), 1);
}

/// 只有几份没存进：那几份自己再来，不用等文件再变
#[test]
fn a_source_that_was_not_saved_is_tried_again() {
    let (_dir, state, studio, send, changes, handle) = worker("studio-watch-source-unsaved");
    while changes.recv_timeout(DEBOUNCE * 2).is_ok() {}
    let sql = |sql: &str| state.with_db(|c| c.execute_batch(sql).map_err(|e| e.to_string())).unwrap();
    let rows = || state.with_db(|c| c.query_row("SELECT COUNT(*) FROM kb_files", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())).unwrap();
    sql("CREATE TRIGGER stuck BEFORE INSERT ON kb_files BEGIN SELECT RAISE(FAIL, '写不进'); END");
    fs::create_dir_all(studio.sources()).unwrap();
    fs::write(studio.sources().join("a.md"), "# 原文\n\n一段话。").unwrap();
    touch(&studio, &send, "Sources/a.md");
    let first = heard(&changes, "source-layer-synced", Duration::from_secs(10));
    let before = rows();
    sql("DROP TRIGGER stuck");
    let again = heard(&changes, "source-layer-synced", Duration::from_secs(15));
    send.send(Message::Stop).unwrap();
    handle.join().unwrap();
    first.unwrap();
    again.unwrap();
    assert_eq!((before, rows()), (0, 1));
}

/// 写锁报错（不是有人占着）的那一批留着，好了自己补上，不用等文件再变
#[test]
fn a_batch_survives_a_failing_write_lock() {
    let (_dir, state, studio, send, changes, handle) = worker("studio-watch-lock-error");
    // `.pith` 换成文件：拿写锁报错
    let (pith, aside) = (studio.root.join(".pith"), studio.root.join(".pith-aside"));
    fs::rename(&pith, &aside).unwrap();
    fs::write(&pith, "").unwrap();
    fs::create_dir_all(studio.notes()).unwrap();
    fs::write(studio.notes().join("补上.md"), "写锁坏着的时候写进来的笔记").unwrap();
    touch(&studio, &send, "Notes/补上.md");
    assert!(heard(&changes, "studio-changed", DEBOUNCE * 2).is_err());
    // 不放回原来的：线程随时可能重试、自己建一个
    fs::remove_file(&pith).unwrap();
    let again = heard(&changes, "studio-changed", Duration::from_secs(15));
    send.send(Message::Stop).unwrap();
    handle.join().unwrap();
    again.unwrap();
    let c = studio_index::open(&state.paths.root).unwrap();
    assert_eq!(studio_index::query(&c, &studio, "写锁坏着", 10).unwrap()[0].path, "Notes/补上.md");
}
