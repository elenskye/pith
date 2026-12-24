//! App 的联网补全线程与 OpenAlex 环境。

use rusqlite::Connection;
use std::sync::atomic::Ordering;
use tauri::Manager;

use crate::{AppHandle, AppState, metadata, search, originals, studio, net, agent, gateway};

/// 后台补全线程看到的库：开始之后库被恢复（换掉）了，就不再读写
pub(super) struct WorkerDb<'a> {
    pub(super) app: Option<&'a AppHandle>,
    pub(super) state: &'a AppState,
    pub(super) epoch: u64,
}

impl metadata::Db for WorkerDb<'_> {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        self.state.with_db(|c| if self.state.epoch.load(Ordering::SeqCst) == self.epoch { f(c) } else { Err("文献库已恢复成别的版本，补全停止".into()) })
    }
    fn changed(&self, c: &Connection, refs: &[search::DocRef]) {
        originals::sync(c, &studio::resolve(c, &self.state.paths.root), &originals::items_of(c, refs));
    }
    fn notify(&self) {
        use tauri::Emitter;
        if let Some(app) = self.app {
            let _ = app.emit("library-changed", ());
        }
    }
}

/// 模拟模式（开发版）的 OpenAlex：按题名搜给合成的几篇（`net::Fixtures`，不联网、不记账）；按 DOI 取单篇当连不上
/// （合成的里没有，交 404 会在开发库里记一堆「OpenAlex 没收录」，换真接口以后补旧也不再查）
struct MockOpenAlex(net::Fixtures);

impl engine_web::Transport for MockOpenAlex {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<std::net::IpAddr>, engine_web::Error> {
        self.0.resolve(host, port)
    }
    fn send(&self, req: &engine_web::transport::Request, cancel: &engine_web::engine_core::Cancel) -> Result<engine_web::transport::Response, engine_web::Error> {
        if req.url.contains("/works/") {
            return Err(engine_web::Error::Network);
        }
        self.0.send(req, cancel)
    }
    fn simulated(&self) -> bool {
        true
    }
}

/// OpenAlex 环境：App 里只读内存缓存的密钥（绝不弹钥匙串框；文件模式实查文件）、共用账本；
/// 真接口模式走引擎 `Ureq`，模拟模式（开发版）不联网（`MockOpenAlex`）
pub(crate) struct AppOpenAlex {
    root: std::path::PathBuf,
    /// 本机 MCP 是另一个进程，没有预热好的缓存：和它的联网工具一样照设置取（没填过的不碰钥匙串）
    stored: Option<crate::web::StoredKeys>,
    transport: Box<dyn engine_web::Transport + Send + Sync>,
}

impl AppOpenAlex {
    pub(crate) fn of(state: &AppState) -> Self {
        let transport: Box<dyn engine_web::Transport + Send + Sync> = if agent::use_real_model() { Box::new(engine_web::Ureq) } else { Box::new(MockOpenAlex(net::Fixtures { round: 1 })) };
        Self { root: state.paths.root.clone(), stored: state.apart.then(|| crate::web::StoredKeys::of(state)), transport }
    }
}

impl metadata::openalex::OpenAlexEnv for AppOpenAlex {
    fn key(&self) -> Option<String> {
        match &self.stored {
            Some(keys) => crate::web::KeyStore::load(keys, "openalex").ok().flatten().map(|k| k.to_string()),
            None => gateway::keys::gateway_secret(agent::secret::ApiKey::Openalex).load_cached().filter(|k| !k.trim().is_empty()),
        }
    }
    fn transport(&self) -> &dyn engine_web::Transport {
        self.transport.as_ref()
    }
    fn ledger(&self) -> engine_web::engine_core::spend::Ledger {
        net::ledger(&self.root)
    }
}

/// 放进联网补全队列；队列空闲时起一个后台线程查（一次一条，查的时候不占数据库锁）。
pub(crate) fn enqueue_lookups(app: &AppHandle, items: &[i64], trigger: &str) {
    let state = app.state::<AppState>();
    if state.lookups.push(items, trigger) {
        let app = app.clone();
        std::thread::spawn(move || {
            let state = app.state::<AppState>();
            let db = WorkerDb { app: Some(&app), state: &state, epoch: state.epoch.load(Ordering::SeqCst) };
            let email = state.with_db(|c| metadata::settings_get(c)).ok().and_then(|s| s.email);
            let http = metadata::net::Ureq::new(email.as_deref());
            let oa = AppOpenAlex::of(&state);
            metadata::work_with(&db, &http, Some(&oa), &mut metadata::net::Pacer::default(), &state.lookups, Some(&state.paths.backups));
        });
    }
}

/// 补旧的 OpenAlex 记录（App 启动预热完钥匙串后、填了密钥后、打开联网补全开关后调用，不挡启动）：
/// 只在打开了联网补全且缓存/文件里真有 OpenAlex 密钥时排队，绝不弹钥匙串框、绝不在缺密钥时触发无意义的补全备份。
pub(crate) fn enqueue_openalex_backfill(app: &AppHandle) {
    if gateway::keys::load_cached(app, agent::secret::ApiKey::Openalex).is_none() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let items = state.with_db(|c| {
            if metadata::settings_get(c)?.enabled != Some(true) {
                return Ok(Vec::new());
            }
            metadata::openalex::pending_items(c)
        });
        if let Ok(items) = items
            && !items.is_empty()
        {
            enqueue_lookups(&app, &items, "openalex");
        }
    });
}

/// 导入完成后：打开了自动补全就把这次导入的文献排进队列
pub(crate) fn lookups_after_import(app: &AppHandle, state: &AppState, run_id: i64) {
    let items = state.with_db(|c| if metadata::auto_allowed(c) { metadata::run_items(c, run_id) } else { Ok(Vec::new()) });
    match items {
        Ok(items) => enqueue_lookups(app, &items, "import"),
        Err(e) => eprintln!("排队联网补全失败：{e}"),
    }
}
