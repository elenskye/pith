//! App 里的后台线程：做队列里的每一步，收到文件事件就看盯着的文件夹。

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rusqlite::Connection;

use super::{Deps, Guard, WATCH_FALLBACK, WATCH_SETTLE, next_wake, now_secs, step};
use crate::AppState;
use crate::metadata::net::{self, Http, Pacer};

/// 启动时：暂存文件夹里没有行认领的文件删掉（上次退出时丢下的）
fn sweep_staged(c: &Connection, intake_dir: &Path) {
    let Ok(rd) = std::fs::read_dir(intake_dir) else { return };
    let mut st = match c.prepare("SELECT staged FROM import_queue WHERE staged IS NOT NULL AND status NOT IN ('done', 'skipped') AND COALESCE(json_extract(found, '$.dismissed'), 0) = 0") {
        Ok(s) => s,
        Err(_) => return,
    };
    let keep: HashSet<String> = st.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_file() && !keep.contains(&p.display().to_string()) {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// 后台入库交给引擎的搜索密钥（Parallel、DeepSeek、百度千帆、OpenAlex）：只读内存里已有的（钥匙串预热过的、`PITH_API_KEY_FILE` 的文件），
/// 绝不弹钥匙串框（和 `AppOpenAlex` 一样）；没有的当没交（钥匙串还没读完时 search 先不搜，见 `Deps::keys_ready`）
struct CachedKeys(crate::AppHandle);

impl crate::web::KeyStore for CachedKeys {
    fn has(&self, name: &str) -> bool {
        self.load(name).ok().flatten().is_some()
    }

    fn load(&self, name: &str) -> Result<Option<engine_web::engine_core::call::Zeroizing<String>>, String> {
        use crate::agent::secret::ApiKey;
        let Some(which) = ApiKey::WEB.into_iter().chain([ApiKey::Deepseek]).find(|k| k.service() == name) else { return Ok(None) };
        Ok(crate::gateway::keys::load_cached(&self.0, which).map(engine_web::engine_core::call::Zeroizing::new))
    }
}

/// 上次照联系邮箱造的联网（邮箱没变就接着用）
pub type HttpCache = Option<(Option<String>, Arc<dyn Http>)>;

/// 联网用哪个：测试换上的，或照联系邮箱造一个（邮箱变了再造）
pub fn http_for(state: &AppState, cache: &mut HttpCache) -> Arc<dyn Http> {
    if let Some(h) = state.intake.net.lock().ok().and_then(|n| n.clone()) {
        return h;
    }
    let email = state.with_db(|c| crate::metadata::settings_get(c)).ok().and_then(|s| s.email);
    match cache {
        Some((e, h)) if *e == email => h.clone(),
        _ => {
            let h: Arc<dyn Http> = Arc::new(net::Ureq::new(email.as_deref()));
            *cache = Some((email, h.clone()));
            h
        }
    }
}

/// 起后台线程（App 启动时一次）：做队列里的每一步、按文件事件扫描；每改一行发 `intake-changed`，
/// 库里的条目变了再发 `library-changed`
pub fn start(app: &crate::AppHandle) {
    use tauri::{Emitter, Manager};
    let state = app.state::<AppState>();
    if state.intake.started.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = state.with_db(|c| {
        sweep_staged(c, &state.paths.root.join("intake"));
        Ok(())
    });
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("pith-intake".into()).spawn(move || {
        let state = app.state::<AppState>();
        let rt = &state.intake;
        let home = crate::project::home();
        let mut pacer = Pacer::default();
        let mut http: HttpCache = None;
        let mut next_scan = Instant::now();
        let make_model = || crate::gateway::commands::default_model(&app);
        // 付费联网搜索：真接口模式交内存里已有的密钥（不弹钥匙串框），模拟模式是模拟服务；花费记「导入文献库」
        let web = crate::web::kit(&crate::web::Setup {
            root: &state.paths.root,
            real: crate::agent::use_real_model(),
            conversation: None,
            seen: Vec::new(),
            keys: Some(Arc::new(CachedKeys(app.clone()))),
            approve: None,
            any_url: true,
        })
        .billed_as(crate::import::intake::identify::PURPOSE);
        let read_pages = |p: &Path| crate::import::intake::identify::read_first_pages(p);
        let now = now_secs;
        loop {
            if rt.cancel.load(Ordering::SeqCst) {
                break;
            }
            if rt.scan_requested.swap(false, Ordering::SeqCst) || Instant::now() >= next_scan {
                let mut seen = rt.seen.lock().unwrap_or_else(|e| e.into_inner());
                let mut delay = WATCH_FALLBACK;
                match crate::import::watch::scan(&Guard::new(&state), &home, &state.paths.root, &mut seen, now_secs()) {
                    Ok((n, unsettled)) => {
                        if unsettled {
                            delay = WATCH_SETTLE;
                        }
                        if n > 0 {
                            let _ = app.emit("intake-changed", ());
                        }
                    }
                    Err(e) => eprintln!("看盯着的文件夹出错：{e}"),
                }
                next_scan = Instant::now() + delay;
            }
            let net = http_for(&state, &mut http);
            let oa = crate::AppOpenAlex::of(&state);
            let deps = Deps {
                home: &home,
                http: net.as_ref(),
                openalex: Some(&oa),
                web: Some(&web),
                make_model: &make_model,
                read_pages: &read_pages,
                read_embedded: &super::embedded::read,
                now: &now,
                cancel: &rt.cancel,
                keys_ready: &crate::agent::secret::cache_ready,
            };
            match step(&state, &deps, &mut pacer) {
                Ok(Some((_, changed))) => {
                    let _ = app.emit("intake-changed", ());
                    if changed {
                        let _ = app.emit("library-changed", ());
                        if let Some(ix) = app.try_state::<Arc<crate::pdf::index::Indexer>>() {
                            ix.nudge();
                        }
                    }
                    continue;
                }
                Ok(None) => {}
                Err(e) => eprintln!("入库出错：{e}"),
            }
            // 睡到下一次看文件夹、或下一行该再试的时候
            let until_scan = next_scan.saturating_duration_since(Instant::now());
            let until_retry = state.with_db(|c| next_wake(c)).ok().flatten().map(|t| Duration::from_secs((t - now_secs()).max(1) as u64));
            rt.sleep(until_retry.map_or(until_scan, |r| r.min(until_scan)).max(Duration::from_millis(200)));
        }
    });
    if let Err(e) = spawned {
        eprintln!("起不了入库的后台线程：{e}");
    }
}
