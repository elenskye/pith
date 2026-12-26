//! 盯 Studio 和入库文件夹。按类别攒一小会儿，处理保存、改名和整批移动。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notify::{Event, RecursiveMode, Watcher};
use tauri::{Emitter, Manager};

use crate::import::intake::WATCH_FALLBACK;
use crate::{AppState, Studio, notes, studio_index};

const DEBOUNCE: Duration = Duration::from_millis(1250);
const MAX_BATCH_DELAY: Duration = Duration::from_secs(5);
const SELF_WRITE_TTL: Duration = Duration::from_secs(30);
/// 报告的基线隔这么久重看一遍，跟着清一次旧快照：快照只留一个月，一直开着的也不能让基线过期
const BASELINE_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// 词索引先可用，向量服务恢复后再补。
const VECTOR_RETRY: Duration = Duration::from_secs(30);
/// 一直做不成时（`Sources/` 认不回来、索引写不进），重试的间隔从去抖的时长起每次翻倍，最长这么久
const RETRY_MAX: Duration = Duration::from_secs(300);

/// 连着第 `failures` 次没做成以后，隔多久再来
fn retry_after(failures: u32) -> Duration {
    DEBOUNCE.saturating_mul(1 << failures.saturating_sub(1).min(16)).min(RETRY_MAX)
}

type Writes = HashMap<PathBuf, (Option<i64>, Instant)>;
static WRITES: LazyLock<Mutex<Writes>> = LazyLock::new(Mutex::default);

/// 调用方持有笔记写锁。删掉的路径用 None。
pub(crate) fn wrote(studio: &Studio, path: &str, hash: Option<i64>) {
    let mut writes = WRITES.lock().unwrap_or_else(|e| e.into_inner());
    writes.retain(|_, (_, at)| at.elapsed() < SELF_WRITE_TTL);
    writes.insert(studio.root.join(path), (hash, Instant::now()));
}

pub(crate) fn self_write(studio: &Studio, path: &str, hash: Option<i64>) -> bool {
    let mut writes = WRITES.lock().unwrap_or_else(|e| e.into_inner());
    writes.retain(|_, (_, at)| at.elapsed() < SELF_WRITE_TTL);
    let path = studio.root.join(path);
    if writes.get(&path).is_some_and(|(ours, _)| *ours == hash) {
        return true;
    }
    writes.remove(&path);
    false
}

enum Message {
    Event(notify::Result<Event>),
    Refresh,
    VectorsDone { root: PathBuf, complete: bool },
    Stop,
}

#[derive(Default)]
pub(crate) struct Runtime {
    cancel: AtomicBool,
    worker: Mutex<Option<(mpsc::Sender<Message>, JoinHandle<()>)>>,
}

impl Runtime {
    pub(crate) fn refresh(&self) {
        if let Some((send, _)) = self.worker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = send.send(Message::Refresh);
        }
    }

    pub(crate) fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        let worker = self.worker.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((send, worker)) = worker {
            let _ = send.send(Message::Stop);
            let _ = worker.join();
        }
    }
}

struct Pending {
    at: Instant,
    deadline: Instant,
    /// 没扫完在退避：新事件不把时间提前
    hold: Option<Instant>,
    paths: HashSet<String>,
}

fn queue(pending: &mut BTreeMap<&'static str, Pending>, class: &'static str, path: &str, now: Instant) {
    let at = now + DEBOUNCE;
    let next = pending.entry(class).or_insert_with(|| Pending { at, deadline: now + MAX_BATCH_DELAY, hold: None, paths: HashSet::new() });
    next.at = at.min(next.deadline).max(next.hold.unwrap_or(now));
    next.paths.insert(path.into());
}

/// 没做成的一批放回去，越隔越久再来
fn retry(pending: &mut BTreeMap<&'static str, Pending>, failures: &mut HashMap<&'static str, u32>, class: &'static str, mut work: Pending) {
    let failed = failures.entry(class).or_default();
    *failed = failed.saturating_add(1);
    work.at = Instant::now() + retry_after(*failed);
    work.deadline = work.deadline.max(work.at);
    work.hold = Some(work.at);
    pending.insert(class, work);
}

/// `Sources` 里没存进的几份单独排队：退避着也不耽误新来的。连着这么多次还不成就算了，等文件再变或下次启动
const UNSAVED: &str = "Sources 没存进的";
const UNSAVED_TRIES: u32 = 10;

/// 不进索引、各有各的做法的几类
const OTHERS: [&str; 2] = ["Library", "Sources"];

fn dispatch(event: Event, root: &Path, intake: &HashSet<PathBuf>, pending: &mut BTreeMap<&'static str, Pending>) -> bool {
    let now = Instant::now();
    if event.need_rescan() {
        for tree in studio_index::TREES.into_iter().chain(OTHERS).chain(["intake"]) {
            queue(pending, tree, tree, now);
        }
        return true;
    }
    if event.kind.is_access() {
        return false;
    }
    for path in event.paths {
        if intake.contains(&path) || path.parent().is_some_and(|p| intake.contains(p)) {
            queue(pending, "intake", "", now);
        }
        if path == root {
            for tree in studio_index::TREES.into_iter().chain(OTHERS) {
                queue(pending, tree, tree, now);
            }
        }
        let Ok(rel) = path.strip_prefix(root) else { continue };
        let Some(rel) = rel.to_str() else { continue };
        // 提交稿的基准出现或没了：隐藏的不进索引，但那个文件夹收不收要重看
        let rel = rel.strip_suffix("/.pith/base.json").or_else(|| rel.strip_suffix("/.pith"))
            .filter(|folder| folder.starts_with("Reports/") && folder.matches('/').count() == 1).unwrap_or(rel);
        if !studio_index::visible(rel) { continue; }
        let head = rel.split('/').next().unwrap_or_default();
        if let Some(class) = studio_index::TREES.into_iter().chain(OTHERS).find(|p| *p == head) {
            if class == "Decks" {
                let scope = if rel.matches('/').count() <= 1 { "Decks".into() } else { crate::graph::studio_key("deck", rel) };
                queue(pending, class, &scope, now);
            } else {
                queue(pending, class, rel, now);
            }
        }
    }
    false
}

/// 原件扫描会放开库锁。中途换位置或恢复库，旧一遍的结果就不写了。
struct ScanDb<'a> {
    state: &'a AppState,
    studio: &'a Studio,
    epoch: u64,
}

impl crate::kb::Db for ScanDb<'_> {
    fn with<T>(&self, f: impl FnOnce(&rusqlite::Connection) -> Result<T, String>) -> Result<T, String> {
        use std::sync::atomic::Ordering;
        self.state.with_db(|c| {
            if self.state.epoch.load(Ordering::SeqCst) != self.epoch || crate::studio::resolve(c, &self.state.paths.root) != *self.studio {
                return Err("Studio 或文献库已换位置，这一遍停止。".into());
            }
            f(c)
        })
    }
}

fn run<W: Watcher>(state: &AppState, send: mpsc::Sender<Message>, recv: mpsc::Receiver<Message>, config: notify::Config, changed: impl Fn(&str)) {
    let data = &state.paths.root;
    let mut watcher = None;
    let mut studio = state.studio();
    let mut root = PathBuf::new();
    let mut root_watched = false;
    let mut intake = HashSet::new();
    let mut registered = HashSet::new();
    let mut pending = BTreeMap::new();
    let mut refresh = Instant::now();
    let mut vector_due = None;
    let mut vector_running = false;
    let mut baseline_due: Option<Instant> = None;
    // 每一类连着几次没做成
    let mut failures: HashMap<&'static str, u32> = HashMap::new();
    let mut epoch = state.epoch.load(Ordering::SeqCst);
    loop {
        let now = Instant::now();
        if refresh <= now {
            let next = state.studio();
            let real = crate::project::roots::real(&next.root);
            let watches: HashSet<PathBuf> = state.with_db(|c| crate::import::watch::list(c)).unwrap_or_default()
                .into_iter().filter(|w| w.enabled).map(|w| PathBuf::from(w.path)).collect();
            let dirs: HashSet<_> = watches.iter().filter(|p| !p.starts_with(&real) && p.is_dir()).cloned().collect();
            let new_root = studio != next || root != real;
            let intake_changed = intake != watches;
            let recovering = watcher.is_none() || !root_watched;
            if recovering || new_root || registered != dirs {
                watcher = W::new({
                    let send = send.clone();
                    move |event| { let _ = send.send(Message::Event(event)); }
                }, config.clone()).map_err(|e| eprintln!("起不了 Studio 监听：{e}")).ok();
                registered.clear();
                root_watched = false;
                if let Some(watcher) = &mut watcher {
                    match watcher.watch(&real, RecursiveMode::Recursive) {
                        Ok(()) => root_watched = true,
                        Err(e) => eprintln!("盯不了 Studio：{e}"),
                    }
                    for path in &dirs {
                        match watcher.watch(path, RecursiveMode::NonRecursive) {
                            Ok(()) => { registered.insert(path.clone()); }
                            Err(e) => eprintln!("盯不了入库文件夹 {}：{e}", path.display()),
                        }
                    }
                }
            }
            if intake_changed || new_root {
                state.intake.nudge_scan();
            }
            if new_root {
                studio = next;
                root = real;
                pending.clear();
                vector_due = None;
                failures.clear();
            }
            let current_epoch = state.epoch.load(Ordering::SeqCst);
            if new_root || current_epoch != epoch || (recovering && root_watched) {
                pending.insert("studio", Pending { at: now, deadline: now, hold: None, paths: studio_index::TREES.map(str::to_string).into() });
                queue(&mut pending, "Library", "", now);
                queue(&mut pending, "Sources", "", now);
            }
            epoch = current_epoch;
            intake = watches;
            refresh = now + WATCH_FALLBACK;
        }

        let due: Vec<_> = pending.iter().filter(|(_, work)| work.at <= now).map(|(class, _)| *class).collect();
        for class in due {
            // 停下了：不再领下一份
            if state.studio_watch.cancel.load(Ordering::Relaxed) {
                break;
            }
            let mut work = pending.remove(class).unwrap();
            let db = ScanDb { state, studio: &studio, epoch: state.epoch.load(std::sync::atomic::Ordering::SeqCst) };
            match class {
                "intake" => state.intake.nudge_scan(),
                "Library" => match crate::originals::scan(&db, data) {
                    Ok(r) if r != crate::originals::Scanned::default() => changed("library-changed"),
                    Ok(_) => {}
                    Err(e) => eprintln!("原件没扫完：{e}"),
                },
                "Sources" | UNSAVED => {
                    // 先认回挪过、改过名的原件（认回的新位置并进这一批），再对上原文层；没扫完这一批留着过一会儿再来
                    let cancel = &state.studio_watch.cancel;
                    let moved = match crate::sources::relocate(&db, data, cancel) {
                        Ok(moved) => moved,
                        Err(e) => {
                            // 一直扫不完（如 Sources 里文件太多）就越隔越久再来，不一直占着
                            eprintln!("Sources 里的原件没扫完：{e}");
                            retry(&mut pending, &mut failures, class, work);
                            continue;
                        }
                    };
                    work.paths.extend(moved.paths);
                    let result = if work.paths.contains("") || work.paths.contains("Sources") {
                        crate::kb::layer::sync(&db, &studio, cancel)
                    } else {
                        let paths: Vec<&str> = work.paths.iter().map(String::as_str).collect();
                        crate::kb::layer::sync_paths(&db, &studio, &paths, cancel)
                    };
                    match result {
                        Ok(failed) => {
                            // 新来的一批没存全：从头数
                            if class != UNSAVED || failed.is_empty() { failures.remove(UNSAVED); }
                            failures.remove(if failed.is_empty() { class } else { "Sources" });
                            if !failed.is_empty() {
                                let mut paths: HashSet<_> = failed.into_iter().collect();
                                paths.extend(pending.remove(UNSAVED).into_iter().flat_map(|p: Pending| p.paths));
                                if failures.get(UNSAVED).is_some_and(|n| *n >= UNSAVED_TRIES) {
                                    eprintln!("这几份原文试了 {UNSAVED_TRIES} 次没存进：{paths:?}");
                                    failures.remove(UNSAVED);
                                } else {
                                    retry(&mut pending, &mut failures, UNSAVED, Pending { at: now, deadline: now, hold: None, paths });
                                }
                            }
                            changed("source-layer-synced");
                        }
                        Err(e) => {
                            eprintln!("原文同步失败：{e}");
                            retry(&mut pending, &mut failures, class, work);
                        }
                    }
                }
                _ => {
                    if state.studio() != studio { continue; }
                    if work.paths.contains("Decks") {
                        crate::decks::recover(&studio, "Decks");
                    } else if class == "Decks" {
                        for scope in &work.paths { crate::decks::recover(&studio, scope); }
                    }
                    let _guard = match notes::WriteGuard::try_take(&studio) {
                        Ok(Some(guard)) => guard,
                        Ok(None) => {
                            work.at = Instant::now() + DEBOUNCE;
                            work.deadline = work.deadline.max(work.at);
                            pending.insert(class, work);
                            continue;
                        }
                        Err(e) => {
                            eprintln!("Studio 索引没写完：{e}");
                            retry(&mut pending, &mut failures, class, work);
                            continue;
                        }
                    };
                    if state.studio() != studio {
                        continue;
                    }
                    let reset = class == "studio";
                    let paths: Vec<_> = work.paths.iter().cloned().collect();
                    let result = studio_index::open(data).and_then(|c| {
                        if (reset || class == crate::lab::TREE) && let Err(e) = crate::lab::twins::part_ways(data, &c, &studio) {
                            eprintln!("复制的实验没换编号：{e}");
                        }
                        if reset { studio_index::sync(&c, &studio, &paths, false, true) } else { studio_index::sync_outside(&c, data, &studio, &paths) }
                    });
                    drop(_guard);
                    // 实验页读的是文件，索引没写成也叫它重读
                    if reset || class == crate::lab::TREE {
                        changed("labs-changed");
                    }
                    match result {
                        Ok(()) => {
                            failures.remove(class);
                            changed("studio-changed");
                            if reset {
                                baseline_due = Some(now);
                            }
                            if reset || class == "Notes" {
                                vector_due = Some(now);
                            }
                        }
                        Err(e) => {
                            eprintln!("Studio 索引没写完：{e}");
                            retry(&mut pending, &mut failures, class, work);
                        }
                    }
                }
            }
        }
        if baseline_due.is_some_and(|t| t <= now) {
            baseline_due = Some(now + BASELINE_EVERY);
            match studio_index::open(data).and_then(|c| studio_index::chapters(&c, &studio)) {
                Ok(chapters) => {
                    let stop = || state.studio_watch.cancel.load(Ordering::Relaxed);
                    let missed = crate::project::undo::baseline(data, &studio, &chapters, stop);
                    // 基线都拍好了才清旧的，不然会清掉一章最后的那份
                    if !stop() {
                        let r = crate::project::sweep::studio(data, &studio, &missed, std::time::SystemTime::now());
                        if !r.is_empty() || !r.skipped.is_empty() {
                            eprintln!("清理 Studio 的旧快照：{r:?}");
                        }
                    }
                }
                Err(e) => eprintln!("报告没拍成基线：{e}"),
            }
        }
        if !vector_running && vector_due.is_some_and(|t| t <= now) {
            vector_due = None;
            let (send, studio, data, local) = (send.clone(), studio.clone(), data.clone(), crate::local::for_vectors(state));
            vector_running = true;
            thread::spawn(move || {
                let complete = studio_index::open(&data).and_then(|c| studio_index::fill(&c, &studio, &local, None, true)).unwrap_or(false);
                let _ = send.send(Message::VectorsDone { root: studio.root, complete });
            });
        }
        let next = pending.values().map(|p| p.at).chain(vector_due.filter(|_| !vector_running)).chain([refresh]).min().unwrap_or(refresh);
        match recv.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Message::Event(Ok(event))) => {
                if dispatch(event, &root, &intake, &mut pending) {
                    watcher = None;
                    refresh = Instant::now();
                }
            }
            Ok(Message::Event(Err(e))) => eprintln!("Studio 监听出错：{e}"),
            Ok(Message::Refresh) => refresh = Instant::now(),
            Ok(Message::VectorsDone { root, complete }) => {
                vector_running = false;
                if root == studio.root && !complete {
                    vector_due.get_or_insert_with(|| Instant::now() + VECTOR_RETRY);
                }
            }
            Ok(Message::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

pub(crate) fn start(app: &crate::AppHandle) {
    let state = app.state::<AppState>();
    let mut worker = state.studio_watch.worker.lock().unwrap_or_else(|e| e.into_inner());
    if worker.is_some() {
        return;
    }
    state.studio_watch.cancel.store(false, Ordering::Relaxed);
    let (send, recv) = mpsc::channel();
    let (thread_send, app) = (send.clone(), app.clone());
    match thread::Builder::new().name("pith-studio".into()).spawn(move || {
        let state = app.state::<AppState>();
        let config = notify::Config::default().with_follow_symlinks(false);
        run::<notify::RecommendedWatcher>(&state, thread_send, recv, config, |event| {
            if event == "source-layer-synced" {
                if let Some(ix) = app.try_state::<std::sync::Arc<crate::pdf::index::Indexer>>() {
                    ix.nudge();
                }
                crate::kb::index::start(&app);
            }
            let _ = app.emit(event, ());
        });
    }) {
        Ok(handle) => *worker = Some((send, handle)),
        Err(e) => eprintln!("起不了 Studio 后台线程：{e}"),
    }
}

#[cfg(test)]
mod tests;
