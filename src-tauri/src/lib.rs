//! Pith 后端：唯一读写 SQLite 的地方；v0.2 起还有 Word 集成（`word`：本机服务、引文排版桥、模板安装）
//! 和 `agent`（密钥、用量账本、月上限）。
//! Tauri 命令是界面（以及以后的 Agent 工具）共用的应用服务层，命名「模块_动作」；
//! 返回 `Result<T, String>`，错误信息是给用户看的中文。

mod activate;
mod agent;
mod aside;
mod autostart;
mod backup;
mod chat;
mod cli_tools;
mod common;
mod concept;
mod db;
mod dedup;
mod edit;
mod engine_tools;
mod engines;
mod fields;
mod fixtures;
mod format;
mod gateway;
mod graph;
mod harness;
mod import;
mod kb;
mod library;
mod local;
mod maps;
mod metadata;
mod net;
pub mod notes;
mod pith_tools;
mod reports;
mod decks;
mod originals;
mod paths;
mod pdf;
mod skills;
mod project;
mod prompts;
mod protocol;
mod reader;
mod search;
mod snapshot;
mod sources;
mod store;
mod studio;
mod studio_index;
mod studio_watch;
mod text;
mod transfer;
mod web;
mod window;
mod word;

use paths::DataPaths;
use rusqlite::Connection;
use serde::Serialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

pub use pith_tools::mcp::mcp_main;
pub use pith_tools::remote::mcp_http_main;
pub use studio::Studio;
pub(crate) use edit::commands::{mutate, revert_step, undoable, undoable_kept};

/// 后端用的运行时：App 里是 Wry；测试里是 Tauri 的模拟运行时（真实验收的驱动经它走真的命令函数，`chat::acceptance_app`）
#[cfg(not(test))]
pub(crate) type Rt = tauri::Wry;
#[cfg(test)]
pub(crate) type Rt = tauri::test::MockRuntime;
pub(crate) type App = tauri::App<Rt>;
pub(crate) type AppHandle = tauri::AppHandle<Rt>;
pub(crate) type Webview = tauri::Webview<Rt>;
pub(crate) type WebviewWindow = tauri::WebviewWindow<Rt>;

pub struct AppState {
    paths: DataPaths,
    /// 主库；打不开 / 升级失败时是原因（界面显示它，而不是崩溃；这时仍可从备份恢复）
    db: Mutex<Result<Connection, String>>,
    /// 库被整个换掉（恢复）一次加一：换之前开始的后台补全不再往新库里写
    epoch: AtomicU64,
    /// 联网补全的后台队列
    lookups: metadata::Queue,
    /// 本机的向量和重排模型（语义检索；测试里是模拟的）
    local: Mutex<std::sync::Arc<local::LocalModels>>,
    studio_switch: Mutex<()>,
    /// 文献库的撤销（这次打开期间，`edit::undo`）
    history: Mutex<edit::undo::History>,
    /// 另一个进程（本机 MCP、`--mcp-http`，`open_for_tools`）：改库的撤销步记进 `library_steps`，App 下次撤销前收进去
    apart: bool,
    /// 文献入库的后台（2.0.0 第 17 期，`import::intake`）
    intake: import::intake::Runtime,
    studio_watch: studio_watch::Runtime,
}

/// 搜索索引是派生数据：挂不上或重建失败都不挡启动，搜索时再报错
fn attach_search(conn: &Connection, paths: &DataPaths) -> bool {
    match search::attach(conn, &paths.search_db) {
        Ok(rebuilt) => {
            match search::ensure_fresh(conn) {
                Ok(true) => eprintln!("搜索索引已重建"),
                Ok(false) => {}
                Err(e) => eprintln!("搜索索引不可用：{e}"),
            }
            rebuilt
        }
        Err(e) => { eprintln!("搜索索引不可用：{e}"); false }
    }
}

impl AppState {
    /// 打开（必要时新建）library.db，执行升级；已有数据库时做当天的自动备份。
    pub fn init(paths: DataPaths) -> Self {
        let existed = paths.library_db.exists();
        let opened = paths::check_root(&project::home(), &paths.root).and_then(|_| paths.ensure()).and_then(|_| {
            let mut conn = db::open(&paths.library_db)?;
            db::migrate(&mut conn, db::MIGRATIONS, &paths.backups)?;
            attach_search(&conn, &paths);
            // 1.2.0：每份 PDF 每页的字（pdf-text.db）和它的搜索索引
            pdf::attach(&conn, &paths);
            // 原文层：段落块的检索索引对上主库
            kb::on_startup(&conn);
            gateway::presets::on_startup(&conn);
            // 3.0.0：Studio 的骨架（站主的文件都在那里）
            studio::on_startup(&conn, &paths.root);
            studio::seed_resources(&conn, &paths.root);
            let studio = studio::resolve(&conn, &paths.root);
            format::on_startup(&paths.root, &studio);
            if let Err(e) = edit::undo::prune_stash(&conn) {
                eprintln!("清理本机 MCP 的撤销步失败：{e}");
            }
            if existed {
                // 尽力而为：自动备份失败不挡启动，设置页能看到备份列表。
                // 3.0.0 起备份之后不再清附件文件：清库以后数据目录里的旧文件原地不动（附件的规矩重想之前）
                if let Err(e) = backup::daily(&conn, &paths.backups) {
                    eprintln!("自动备份失败：{e}");
                }
            }
            Ok(conn)
        });
        Self::with_connection(paths, opened)
    }

    pub(crate) fn open_for_tools(paths: DataPaths) -> Result<Self, String> {
        use rusqlite::OpenFlags;

        paths::check_root(&project::home(), &paths.root)?;
        let conn = Connection::open_with_flags(&paths.library_db, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|e| match e.sqlite_error_code() {
                Some(rusqlite::ErrorCode::CannotOpen) if !paths.library_db.exists() => "先打开一次 Pith。".into(),
                _ => format!("无法打开数据库：{e}"),
            })?;
        let version = db::user_version(&conn)?;
        let latest = db::latest();
        if version < latest {
            return Err("先打开一次 Pith。".into());
        }
        if version > latest {
            return Err(db::newer_version(version, latest));
        }
        db::configure(&conn)?;
        if attach_search(&conn, &paths) || studio_index::content_outdated(&conn).unwrap_or(false) {
            // 本机 MCP 没有盯盘线程，升级重建索引时自己扫一遍。
            let studio = studio::resolve(&conn, &paths.root);
            decks::recover(&studio, "Decks");
            let result = notes::WriteGuard::take(&studio).and_then(|_guard| {
                studio_index::sync(&conn, &studio, &studio_index::TREES.map(str::to_string), false, true)
            });
            if let Err(e) = result { eprintln!("Studio 索引没写完：{e}"); }
        }
        pdf::attach(&conn, &paths);
        Ok(Self { apart: true, ..Self::with_connection(paths, Ok(conn)) })
    }

    fn with_connection(paths: DataPaths, opened: Result<Connection, String>) -> Self {
        // 本机模型在 Studio 的 LLM/（开发版的 Studio 在数据目录里，那里的 LLM/ 是空的：除非 PITH_LLM_DIR 另指，就是 Off）
        let llm = opened.as_ref().map(|c| studio::resolve(c, &paths.root)).unwrap_or_else(|_| studio::Studio::new(studio::default_root(&paths.root))).llm();
        Self { paths, db: Mutex::new(opened), epoch: AtomicU64::new(0), lookups: metadata::Queue::default(), local: Mutex::new(std::sync::Arc::new(local::LocalModels::detect(llm))), studio_switch: Mutex::new(()), history: Mutex::default(), apart: false, intake: import::intake::Runtime::default(), studio_watch: studio_watch::Runtime::default() }
    }

    fn with_db<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T, String>) -> Result<T, String> {
        // 拿着这把锁时 panic 过一次（中毒）照样用：没提交的事务在栈展开时已经撤回（`common::Tx` 的 Drop），连接是好的；
        // 不然一次 panic 以后每条命令都报错，只能重启
        // 别的进程（本机 MCP）：App 正在整库恢复就不碰库（拿着共享锁直到这一笔做完）
        let _restore = if self.apart { Some(backup::restore_lock::shared(&self.paths.root)?) } else { None };
        let mut guard = self.db.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_mut() {
            Ok(conn) => f(conn),
            Err(e) => Err(format!("数据库没有打开：{e}")),
        }
    }

    /// 现在的 Studio（照库里的设置；库没打开时用默认的位置）
    fn studio(&self) -> studio::Studio {
        self.with_db(|c| Ok(studio::resolve(c, &self.paths.root))).unwrap_or_else(|_| studio::Studio::new(studio::default_root(&self.paths.root)))
    }

    fn local(&self) -> std::sync::Arc<local::LocalModels> {
        self.local.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn startup_error(&self) -> Option<String> {
        self.db.lock().unwrap_or_else(|e| e.into_inner()).as_ref().err().cloned()
    }

    /// 用准备好的来源替换整个库：停下联网补全 →「恢复前」备份 → 整库复制 → 重建搜索索引。
    /// 主库打不开时，把原文件挪进备份目录（记为「恢复前」），在新建的库上恢复；失败就放回去。
    /// 退出前：停下后台补全，把 WAL 日志并回 library.db / search.db。
    /// 否则退出后的内容可能还在 -wal 文件里，只拷走 library.db 会丢数据（正式版实测发现）。
    fn close(&self) {
        self.lookups.cancel();
        self.studio_watch.stop();
        self.intake.stop();
        if let Ok(c) = self.db.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            let _ = c.execute_batch("PRAGMA search.wal_checkpoint(TRUNCATE);");
        }
    }

    fn replace_library(&self, prepared: transfer::Prepared) -> Result<transfer::RestoreReport, String> {
        self.lookups.cancel();
        // 从「恢复前」备份到整库替换、重建索引：别的进程（本机 MCP）不能提交，不然改动被盖掉、也不在备份里
        let _restore = backup::restore_lock::exclusive(&self.paths.root)?;
        let mut guard = self.db.lock().unwrap_or_else(|e| e.into_inner());
        self.epoch.fetch_add(1, Ordering::SeqCst);
        // 整库换掉：记下的改动对不上新库了
        if let Ok(mut h) = self.history.lock() {
            h.clear();
        }
        let p = &self.paths;
        let report = match guard.as_mut() {
            Ok(live) => {
                let safety = backup::snapshot(live, &p.backups, backup::BEFORE_RESTORE)?;
                let studio = studio::resolve(live, &p.root);
                transfer::apply(live, &studio, prepared, safety.file_name().map(|f| f.to_string_lossy().into_owned()))?
            }
            Err(_) => {
                p.ensure()?;
                let aside = backup::set_aside(&p.library_db, &p.backups)?;
                let restored = db::open(&p.library_db).and_then(|mut live| {
                    let name = aside.as_ref().and_then(|a| a.file_name()).map(|f| f.to_string_lossy().into_owned());
                    let studio = studio::resolve(&live, &p.root);
                    let r = transfer::apply(&mut live, &studio, prepared, name)?;
                    Ok((live, r))
                });
                match restored {
                    Ok((live, r)) => {
                        if let Err(e) = search::attach(&live, &p.search_db) {
                            eprintln!("搜索索引不可用：{e}");
                        }
                        pdf::attach(&live, p);
                        *guard = Ok(live);
                        r
                    }
                    Err(e) => {
                        if let Some(a) = &aside {
                            backup::put_back(a, &p.library_db)?;
                        }
                        return Err(e);
                    }
                }
            }
        };
        let live = guard.as_ref().map_err(|e| e.clone())?;
        // 文献入库：下一次写库前再备一份；盯着的文件夹从现在起算（队列不导出，不然恢复前就在的全收一遍）
        self.intake.reset();
        if let Err(e) = import::watch::on_restore(live, &text::now_iso()) {
            eprintln!("盯着的文件夹没改成：{e}");
        }
        if let Err(e) = backup::prune_safety(&p.backups, backup::KEEP_SAFETY) {
            eprintln!("清理旧备份失败：{e}");
        }
        // 内容整个换了：搜索索引重建
        if let Err(e) = search::rebuild(live) {
            eprintln!("重建搜索索引失败：{e}");
        }
        kb::on_startup(live);
        gateway::presets::on_startup(live);
        studio::on_startup(live, &p.root);
        // 1.3.5 审查：知识库的按词索引只比 id 对不对得上；恢复以后 id 一样、字可能不一样（重种过、重新解析过），整个重建
        if let Err(e) = kb::index::rebuild(live) {
            eprintln!("重建原文的搜索索引失败：{e}");
        }
        if let Err(e) = pdf::index::ensure(live) {
            eprintln!("重建 PDF 的搜索索引失败：{e}");
        }
        self.studio_watch.refresh();
        Ok(report)
    }
}

/// 后台补全线程看到的库：开始之后库被恢复（换掉）了，就不再读写
struct WorkerDb<'a> {
    app: Option<&'a AppHandle>,
    state: &'a AppState,
    epoch: u64,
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

/// App 运行时的 OpenAlex 环境：走 `gateway::keys::load_cached` 只读内存缓存（绝不弹钥匙串框；文件模式实查文件）、共用账本；
/// 真接口模式走引擎 `Ureq`，模拟模式（开发版）不联网（`MockOpenAlex`）
pub(crate) struct AppOpenAlex {
    app: AppHandle,
    transport: Box<dyn engine_web::Transport + Send + Sync>,
}

impl AppOpenAlex {
    pub(crate) fn new(app: AppHandle) -> Self {
        let transport: Box<dyn engine_web::Transport + Send + Sync> = if agent::use_real_model() { Box::new(engine_web::Ureq) } else { Box::new(MockOpenAlex(net::Fixtures { round: 1 })) };
        Self { app, transport }
    }
}

impl metadata::openalex::OpenAlexEnv for AppOpenAlex {
    fn key(&self) -> Option<String> {
        gateway::keys::load_cached(&self.app, agent::secret::ApiKey::Openalex)
    }
    fn transport(&self) -> &dyn engine_web::Transport {
        self.transport.as_ref()
    }
    fn ledger(&self) -> engine_web::engine_core::spend::Ledger {
        let state = self.app.state::<AppState>();
        net::ledger(&state.paths.root)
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
            let oa = AppOpenAlex::new(app.clone());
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    app_version: String,
    is_dev: bool,
    data_dir: String,
    /// Studio（站主的文件都在这里，设置里能换）
    studio_dir: String,
    schema_version: Option<i64>,
    latest_schema: i64,
    startup_error: Option<String>,
}

// 数据库命令一律 `async`（在线程池里跑）：导入要几秒，期间界面的其他请求排队等锁，不卡主线程。

#[tauri::command(async)]
fn app_info(app: AppHandle, state: State<AppState>) -> AppInfo {
    AppInfo {
        app_version: app.package_info().version.to_string(),
        is_dev: paths::is_dev(),
        data_dir: state.paths.root.display().to_string(),
        studio_dir: state.with_db(|c| Ok(studio::resolve(c, &state.paths.root))).map(|s| s.root).unwrap_or_else(|_| studio::default_root(&state.paths.root)).display().to_string(),
        schema_version: state.with_db(|c| db::user_version(c)).ok(),
        latest_schema: db::latest(),
        startup_error: state.startup_error(),
    }
}

#[tauri::command]
fn app_reveal_data_dir(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    app.opener().open_path(state.paths.root.display().to_string(), None::<&str>).map_err(|e| format!("无法打开数据目录：{e}"))
}

#[tauri::command(async)]
fn library_overview(state: State<AppState>) -> Result<library::Overview, String> {
    state.with_db(|c| library::overview(c))
}

#[tauri::command(async)]
fn items_list(state: State<AppState>, query: library::ListQuery) -> Result<Vec<library::ListRow>, String> {
    state.with_db(|c| library::items_list(c, &query))
}

#[tauri::command(async)]
fn tags_list(state: State<AppState>) -> Result<Vec<library::TagCount>, String> {
    state.with_db(|c| library::tags_list(c))
}

#[tauri::command(async)]
fn duplicates_dismiss(state: State<AppState>, ids: Vec<i64>) -> Result<(), String> {
    state.with_db(|c| dedup::dismiss(c, &ids))
}

#[tauri::command(async)]
fn attachments_add(state: State<AppState>, item_id: Option<i64>, path: String) -> Result<i64, String> {
    mutate(&state, |c| edit::attachment_add(c, &studio::resolve(c, &state.paths.root), item_id, std::path::Path::new(&path)))
}

#[tauri::command(async)]
fn attachments_rename(state: State<AppState>, id: i64, title: String) -> Result<(), String> {
    undoable(&state, "改附件名", |c| Ok(((), edit::attachment_rename(c, id, &title)?)))
}

#[tauri::command(async)]
fn search_rebuild(state: State<AppState>) -> Result<usize, String> {
    state.with_db(|c| search::rebuild(c))
}

#[tauri::command(async)]
fn items_get(state: State<AppState>, id: i64) -> Result<library::ItemDetail, String> {
    state.with_db(|c| library::item_get(c, id))
}

#[tauri::command(async)]
fn attachments_get(state: State<AppState>, id: i64) -> Result<library::AttachmentDetail, String> {
    state.with_db(|c| library::attachment_get(c, id))
}

/// 用系统默认程序打开附件（文件库里的文件只读）；网址链接在浏览器里打开。
#[tauri::command(async)]
fn attachments_open(app: AppHandle, state: State<AppState>, id: i64) -> Result<(), String> {
    match state.with_db(|c| library::attachment_target(c, &studio::resolve(c, &state.paths.root), id))? {
        library::Openable::File(p) => app.opener().open_path(p.display().to_string(), None::<&str>),
        library::Openable::Url(u) => app.opener().open_url(u, None::<&str>),
    }
    .map_err(|e| format!("打不开：{e}"))
}

/// 文件里的网址链接（PDF 里的超链接等）交给系统浏览器 / 邮件程序；只认 http(s) 与 mailto。
#[tauri::command(async)]
fn app_open_url(app: AppHandle, url: String) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")) {
        return Err("只能打开网址或邮件地址".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| format!("打不开：{e}"))
}

/// `rl-file://localhost/<附件 id>`：查库时拿锁，读文件时不拿。
fn serve_file(app: &AppHandle, req: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::Method;
    let state = app.state::<AppState>();
    let header = |k: &str| req.headers().get(k).and_then(|v| v.to_str().ok());
    let reply = match *req.method() {
        Method::OPTIONS => protocol::Reply {
            status: 204,
            headers: vec![("Access-Control-Allow-Methods", "GET, HEAD".into()), ("Access-Control-Allow-Headers", "Range".into())],
            body: Vec::new(),
        },
        Method::GET | Method::HEAD => match state.with_db(|c| Ok(protocol::locate_any(c, &studio::resolve(c, &state.paths.root), req.uri().path()))) {
            Err(e) => protocol::Reply::error(503, &e),
            Ok(Err(r)) => r,
            Ok(Ok(found)) => protocol::read(&found, header("Range"), req.method() == Method::HEAD),
        },
        _ => protocol::Reply::error(405, "只支持 GET / HEAD"),
    };
    let mut b = tauri::http::Response::builder().status(reply.status);
    for (k, v) in reply.headers {
        b = b.header(k, v);
    }
    if let Some(o) = header("Origin").filter(|o| protocol::allowed_origin(o, paths::is_dev())) {
        b = b.header("Access-Control-Allow-Origin", o).header("Vary", "Origin");
    }
    b.body(reply.body).unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

#[tauri::command(async)]
fn notes_get(state: State<AppState>, id: i64) -> Result<library::NoteDetail, String> {
    state.with_db(|c| library::note_get(c, id))
}

#[tauri::command(async)]
fn collections_list(state: State<AppState>) -> Result<Vec<library::CollectionNode>, String> {
    state.with_db(|c| library::collections_list(c))
}

#[tauri::command(async)]
fn collections_get(state: State<AppState>, id: i64) -> Result<library::CollectionDetail, String> {
    state.with_db(|c| library::collection_get(c, id))
}

/// 后端的状态和后台线程（`run()` 的 setup 和测试里的验收驱动共用）：库、技能、密钥、对话、知识库、
/// PDF 的字、文献入库
pub(crate) fn manage_backend(app: &App, root: &std::path::Path) {
    app.manage(AppState::init(DataPaths::new(root.to_path_buf())));
    // Word 集成：本机服务（Word 宏经它调用 Pith）
    app.manage(word::WordState::default());
    // 密钥、用量账本、月上限
    agent::manage(app);
    // DeepSeek 的密钥
    gateway::keys::manage(app);
    // 文本层：待确认的解析
    concept::commands::manage(app);
    // 本机的向量和重排模型（语义检索）：后台起好，已经在跑的直接用；退出不停
    local::manage(app);
    // 对话：后台正在回答的几回（1.1.0 的 Agent 循环）
    chat::run::manage(app);
    // 3.4.0 第 6、8 期：导图小窗、阅读器侧栏的对话（只在内存里，两处合起来同时只开一间）
    app.manage(aside::Rooms::default());
    kb::index::manage(app);
    // 1.2.0：后台把文献库里的 PDF 一页页读出字（扫描页本机识别）
    pdf::manage(app);
    // 2.0.0 第 17 期：文献入库的后台（队列、盯着的文件夹）
    import::intake::start(app.handle());
    // 3.0.0：命令行工具的安装、更新（站主点了才做）
    cli_tools::manage(app);
    studio_watch::start(app.handle());
}

pub fn run() {
    tauri::Builder::<Rt>::new()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .register_asynchronous_uri_scheme_protocol(protocol::SCHEME, |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || responder.respond(serve_file(&app, &request)));
        })
        .setup(|app| {
            let home = app.path().home_dir()?;
            let root = paths::resolve_root(&home, std::env::var_os(paths::DATA_DIR_ENV).map(Into::into));
            manage_backend(app, &root);
            if let Ok(studio) = app.state::<AppState>().with_db(|c| Ok(studio::resolve(c, &root))) {
                pith_tools::mcp::install_wrapper(&studio);
            }
            // 正式版：钥匙串里放密钥的那一个条目现在读一次（装了新版，系统的授权框在打开时弹一次，不在回答到一半时）；
            // 读完（被拒就不排）再按需排 OpenAlex 补旧，避免与 warm 竞态或反复弹钥匙串框
            if agent::official() {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    agent::secret::warm();
                    enqueue_openalex_backfill(&handle);
                });
                let updated = std::env::current_exe()
                    .and_then(|exe| autostart::refresh(&home.join("Library"), &app.config().identifier, &exe));
                if let Err(e) = updated {
                    eprintln!("无法更新开机自启：{e}");
                }
            } else {
                // 开着联网补全、有 OpenAlex 密钥时，后台慢慢给已有 DOI 缺 OpenAlex 记录的条目补齐（不挡启动）
                enqueue_openalex_backfill(app.handle());
            }
            // 快照、撤销挪走的：超过 30 天的在后台清，开着的话每天一次（项目列表在库锁里取完就放开）
            let handle = app.handle().clone();
            project::sweep::start(root.clone(), move || {
                handle.state::<AppState>().with_db(|c| project::store::list(c)).map(|v| v.into_iter().map(|p| p.uid).collect())
            });
            word::start_service(app.handle());
            // 关窗口不退出：「退出」换成自己的，有回答在跑先问（2.0.0 第 7 期）
            app.set_menu(window::menu(app.handle())?)?;
            let has_tray = window::create_tray(app.handle()).unwrap_or_else(|e| {
                eprintln!("无法创建菜单栏图标：{e}");
                false
            });
            let hidden_requested = std::env::args_os().any(|arg| arg == "--hidden");
            if window::starts_hidden(hidden_requested, has_tray) {
                #[cfg(target_os = "macos")]
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            } else {
                window::show(app.handle());
            }
            pith_tools::remote::start_if_on(app.handle(), root);
            Ok(())
        })
        .on_menu_event(|app, e| window::handle_menu(app, e.id().as_ref()))
        .on_window_event(window::handle_window)
        .on_page_load(window::page_load)
        .invoke_handler(tauri::generate_handler![
            app_info,
            window::app_flushed,
            import::commands::intake_add,
            import::commands::intake_upload,
            import::commands::intake_list,
            import::commands::intake_retry,
            import::commands::intake_dismiss,
            import::commands::intake_card,
            import::commands::intake_answer,
            import::commands::watch_list,
            import::commands::watch_add,
            import::commands::watch_remove,
            import::commands::watch_set,
            pdf::pdf_index_status,
            pdf::pdf_index_pause,
            snapshot::app_snapshot,
            app_reveal_data_dir,
            studio::studio_home_set,
            studio::studio_reveal,
            engine_tools::engine_tools_matrix,
            engine_tools::engine_tools_set,
            engine_tools::engine_tools_reset,
            pith_tools::access::pith_tools_matrix,
            pith_tools::access::pith_tools_set,
            pith_tools::remote::mcp_remote_view,
            pith_tools::remote::mcp_remote_set,
            pith_tools::remote::mcp_remote_host,
            pith_tools::remote::mcp_remote_pair,
            pith_tools::remote::mcp_remote_asks,
            pith_tools::remote::mcp_remote_answer,
            pith_tools::remote::mcp_remote_revoke,
            notes::notes_log,
            notes::notes_log_undo,
            studio_index::studio_search,
            graph::graph_get,
            graph::graph_local,
            maps::maps_list,
            maps::maps_order_set,
            maps::map_read,
            maps::map_create,
            maps::map_duplicate,
            maps::map_save,
            maps::map_rename,
            maps::map_delete,
            maps::map_image_put,
            maps::map_import,
            maps::map_export,
            maps::sources::map_source_candidates,
            maps::sources::map_source_where,
            maps::sources::map_source_search,
            maps::sources::map_refs,
            maps::ai::map_ai_open,
            maps::ai::map_ai_send,
            maps::ai::map_ai_live,
            maps::ai::map_ai_stop,
            maps::ai::map_ai_clear,
            reader::ai::reader_ai_open,
            reader::ai::reader_ai_send,
            reader::ai::reader_ai_live,
            reader::ai::reader_ai_stop,
            reader::ai::reader_ai_clear,
            studio_index::studio_open_file,
            reports::reports_open_latest,
            decks::decks_open_latest,
            cli_tools::cli_status,
            cli_tools::cli_install,
            cli_tools::cli_path_set,
            cli_tools::cli_reveal,
            autostart::autostart_status,
            autostart::autostart_set,
            library_overview,
            items_list,
            tags_list,
            items_get,
            edit::commands::items_create,
            edit::commands::items_update,
            edit::commands::items_set_field,
            edit::commands::items_merge,
            duplicates_dismiss,
            attachments_add,
            attachments_rename,
            edit::commands::tags_add,
            edit::commands::tags_remove,
            edit::commands::tags_rename,
            edit::commands::tags_delete,
            edit::commands::collections_create,
            edit::commands::collections_rename,
            edit::commands::collections_move,
            edit::commands::collections_add,
            edit::commands::collections_remove,
            edit::commands::library_undo,
            edit::commands::library_redo,
            edit::commands::trash_move,
            edit::commands::trash_restore,
            edit::commands::trash_delete,
            edit::commands::trash_empty,
            search_rebuild,
            metadata::commands::metadata_settings_get,
            metadata::commands::metadata_settings_set,
            metadata::commands::metadata_status,
            metadata::commands::metadata_cancel,
            metadata::commands::metadata_lookup,
            metadata::commands::metadata_lookup_run,
            metadata::commands::metadata_lookup_all,
            metadata::commands::metadata_latest,
            metadata::commands::metadata_resolve,
            metadata::commands::metadata_undo,
            metadata::commands::metadata_add,
            attachments_get,
            attachments_open,
            app_open_url,
            reader::commands::reader_get,
            reader::commands::reader_save_state,
            reader::commands::annotations_list,
            reader::commands::annotations_create,
            reader::commands::annotations_update,
            reader::commands::annotations_delete,
            reader::commands::annotations_restore,
            reader::commands::reader_find,
            reader::commands::reader_pdf_info,
            reader::commands::reader_pdf_annotations,
            reader::commands::reader_save_copy,
            reader::commands::reader_lock_export,
            reader::commands::reader_source_read,
            reader::commands::signatures_list,
            reader::commands::signatures_add,
            reader::commands::signatures_used,
            reader::commands::signatures_delete,
            reader::commands::annotations_export,
            notes_get,
            collections_list,
            collections_get,
            transfer::commands::backups_list,
            transfer::commands::backups_create,
            transfer::commands::backups_restore,
            transfer::commands::export_create,
            transfer::commands::export_reveal,
            transfer::commands::export_inspect,
            transfer::commands::export_restore,
            import::commands::import_zotero_preview,
            import::commands::import_zotero_run,
            import::commands::import_file_preview,
            import::commands::import_file_run,
            import::commands::import_runs_list,
            import::commands::import_runs_get,
            word::word_status,
            word::word_install,
            word::word_install_into,
            word::word_uninstall,
            word::word_reveal,
            word::cite_renderer_ready,
            word::cite_render_done,
            word::picker_session,
            word::picker_search,
            word::picker_done,
            word::cite_styles_list,
            word::cite_style_import,
            word::cite_style_remove,
            word::cite_style_source,
            word::word_zotero_inspect,
            word::word_zotero_convert,
            word::word_reveal_file,
            agent::agent_budget_set,
            agent::agent_confront_set,
            gateway::commands::model_status,
            gateway::commands::model_def_save,
            gateway::commands::model_def_delete,
            gateway::commands::model_preset_save,
            gateway::commands::model_preset_delete,
            gateway::commands::model_slot_set,
            gateway::commands::model_rate_set,
            gateway::commands::model_rounds_set,
            gateway::commands::model_key_set,
            gateway::commands::model_key_clear,
            gateway::commands::usage_summary,
            chat::commands::chat_list,
            chat::commands::chat_get,
            chat::commands::chat_retry,
            chat::commands::chat_variant,
            chat::commands::chat_context,
            chat::commands::chat_compact,
            chat::commands::chat_start,
            chat::attach::chat_attach_drop,
            chat::attach::chat_attach_exists,
            chat::attach::chat_attach_open,
            chat::commands::chat_running,
            chat::commands::chat_send,
            chat::commands::chat_live,
            chat::commands::chat_answer,
            chat::commands::chat_set_preset,
            chat::handbook::agent_handbook,
            chat::handbook::skill_save,
            chat::handbook::skill_auto,
            chat::handbook::skill_delete,
            chat::handbook::skill_icon,
            chat::perms::chat_change_undo,
            chat::commands::chat_skills,
            chat::commands::chat_stop,
            chat::commands::chat_sources,
            chat::commands::chat_rename,
            chat::commands::chat_delete,
            chat::commands::chat_prompt_get,
            chat::commands::chat_prompt_set,
            project::commands::project_list,
            project::commands::project_setup,
            project::commands::project_update,
            project::commands::project_remove,
            project::commands::project_folder_add,
            project::commands::project_folder_remove,
            project::commands::project_folder_set,
            project::commands::project_undo,
            prompts::prompt_list,
            prompts::prompt_save,
            prompts::prompt_update,
            prompts::prompt_delete,
            kb::commands::kb_passage_marks,
            kb::commands::kb_file_reader,
            kb::commands::kb_file_save_state,
            kb::commands::kb_file_find,
            kb::commands::kb_file_pdf_annotations,
            kb::commands::kb_file_open,
            kb::commands::kb_file_info,
            kb::commands::kb_open_file,
            kb::commands::kb_material,
            kb::commands::kb_read,
            kb::commands::kb_passage_where,
            kb::commands::kb_index_status,
            kb::commands::kb_index_start,
            concept::commands::concept_text_settings,
            concept::commands::concept_text_settings_set,
            concept::commands::concept_text_prepare,
            concept::commands::concept_pdf_convert,
            concept::commands::concept_text_renumber,
            concept::commands::concept_text_save,
            concept::commands::concept_text_reparse,
            concept::commands::concept_text_link,
            concept::commands::concept_text_delete,
            concept::commands::concept_texts_list,
            concept::commands::concept_attachment_text,
            concept::commands::concept_text_get,
            concept::commands::concept_unit_get,
            local::local_status
        ])
        .build(tauri::generate_context!())
        .expect("Pith 启动失败")
        .run(|app, event| {
            match &event {
                // 主窗口藏着、别的窗口都关了：不退出
                tauri::RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen { .. } => window::show(app),
                _ => {}
            }
            if let tauri::RunEvent::Exit = event {
                window::drain(app);
                word::stop_service(app);
                pith_tools::remote::stop(app);
                if let Some(state) = app.try_state::<AppState>() {
                    state.close();
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use db::tests::temp_dir;

    #[test]
    fn first_start_creates_library_without_backup() {
        let dir = temp_dir("init-fresh");
        let state = AppState::init(DataPaths::new(dir.join("data")));
        assert!(state.startup_error().is_none(), "{:?}", state.startup_error());
        assert!(dir.join("data/library.db").exists() && !dir.join("data/attachments").exists());
        assert!(dir.join("data/Studio/Library").is_dir() && dir.join("data/Studio/Chats/Pith").is_dir(), "开发版的 Studio 在数据目录里，骨架建好");
        assert_eq!(state.with_db(|c| db::user_version(c)).unwrap(), db::latest());
        assert!(backup::list(&dir.join("data/backups")).unwrap().is_empty(), "新库不用备份");
    }

    /// 拿着库的锁时 panic 过一次：没提交的撤回了，后面的命令照样能用
    #[test]
    fn a_panic_inside_a_command_does_not_lock_the_library_for_good() {
        let dir = temp_dir("init-poison");
        let state = AppState::init(DataPaths::new(dir.join("data")));
        let before = state.with_db(|c| library::overview(c)).unwrap();
        let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = state.with_db(|c| -> Result<(), String> {
                let _tx = common::Tx::begin(c)?;
                c.execute("DELETE FROM items", []).map_err(|e| e.to_string())?;
                c.execute("CREATE TABLE half_done (x)", []).map_err(|e| e.to_string())?;
                panic!("故意的");
            });
        }));
        assert!(crashed.is_err());
        assert!(state.startup_error().is_none());
        assert_eq!(state.with_db(|c| library::overview(c)).unwrap(), before, "照样能用");
        let left: i64 = state.with_db(|c| c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = 'half_done'", [], |r| r.get(0)).map_err(|e| e.to_string())).unwrap();
        assert_eq!(left, 0, "没提交的撤回了");
    }

    #[test]
    fn later_start_takes_daily_backup_once() {
        let dir = temp_dir("init-daily");
        drop(AppState::init(DataPaths::new(dir.join("data"))));
        drop(AppState::init(DataPaths::new(dir.join("data"))));
        let state = AppState::init(DataPaths::new(dir.join("data")));
        let list = backup::list(&dir.join("data/backups")).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].label, backup::DAILY);
        assert!(state.with_db(|c| library::overview(c)).is_ok());
    }

    fn count(state: &AppState, sql: &str) -> i64 {
        state.with_db(|c| c.query_row(sql, [], |r| r.get(0)).map_err(|e| e.to_string())).unwrap()
    }

    fn restore(state: &AppState, file_name: &str) -> Result<transfer::RestoreReport, String> {
        state.replace_library(transfer::prepare_backup(&state.paths.backups, file_name)?)
    }

    /// 合成库 → 手动备份 → 改动（新建、永久删除带 PDF 的文献）→ 恢复备份：数据回到备份时，PDF 在废纸篓里（显示缺失，拿回来就认），搜索跟着变；
    /// 「恢复前」备份能把改动找回来。
    #[test]
    fn close_leaves_a_self_contained_library_db() {
        let lib = transfer::tests::rich_library("lib-close");
        let paths = lib.paths.clone();
        drop(lib.c);
        let state = AppState::init(paths.clone());
        let items = count(&state, "SELECT COUNT(*) FROM items");
        state.with_db(|c| edit::item_create(c, "book", None)).unwrap();
        let wal = |db: &std::path::Path| std::fs::metadata(db.with_extension("db-wal")).map_or(0, |m| m.len());
        assert!(wal(&paths.library_db) > 0, "改动先写进 WAL");
        state.close();
        assert_eq!(wal(&paths.library_db), 0);
        assert_eq!(wal(&paths.search_db), 0);
        // 只拿 library.db 本身（不带 -wal）也是完整的
        let copy = paths.root.join("copy.db");
        std::fs::copy(&paths.library_db, &copy).unwrap();
        let c = Connection::open(&copy).unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0)).unwrap();
        assert_eq!(n, items + 1);
    }

    #[test]
    fn restore_backup_round_trip() {
        let lib = transfer::tests::rich_library("lib-restore");
        let paths = lib.paths.clone();
        drop(lib.c);
        let state = AppState::init(paths.clone());
        let manual = state.with_db(|c| backup::snapshot(c, &paths.backups, backup::MANUAL)).unwrap();
        let manual = manual.file_name().unwrap().to_string_lossy().into_owned();
        let items = count(&state, "SELECT COUNT(*) FROM items");

        // 改动：新建一条；永久删除 JRNL0001（带 PDF）
        let new_id = state.with_db(|c| edit::item_create(c, "book", None)).unwrap();
        let (j1, sha): (i64, String) = state
            .with_db(|c| {
                c.query_row(
                    "SELECT i.id, a.sha256 FROM items i JOIN attachments a ON a.item_id = i.id WHERE i.source_key = 'JRNL0001' AND a.sha256 IS NOT NULL",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        state.with_db(|c| edit::trash(c, &[edit::Target::item(j1)])).unwrap();
        let rel: String = state.with_db(|c| c.query_row("SELECT path FROM attachments WHERE sha256 = ?1", [&sha], |r| r.get(0)).map_err(|e| e.to_string())).unwrap();
        state.with_db(|c| edit::delete_forever(c, &paths.backups, &paths.studio(), &paths.trash(), &[edit::Target::item(j1)])).unwrap();
        assert_eq!(count(&state, "SELECT COUNT(*) FROM items"), items);
        let hits = |q: &str| state.with_db(|c| search::query(c, q)).unwrap().map_or(0, |m| m.len());
        let title: String = state.with_db(|c| c.query_row("SELECT title FROM items WHERE id = 1", [], |r| r.get(0)).map_err(|e| e.to_string())).unwrap();

        let r = restore(&state, &manual).unwrap();
        assert_eq!((r.from_schema, r.to_schema), (db::latest(), db::latest()));
        assert!(r.missing_files >= 1, "删掉的 PDF 在废纸篓里");
        assert_eq!(count(&state, "SELECT COUNT(*) FROM items"), items);
        assert_eq!(count(&state, &format!("SELECT COUNT(*) FROM items WHERE id = {new_id}")), 0, "备份之后新建的没了");
        assert_eq!(count(&state, &format!("SELECT COUNT(*) FROM items WHERE id = {j1} AND deleted_at IS NULL")), 1, "永久删除的回来了");
        let att = count(&state, &format!("SELECT id FROM attachments WHERE sha256 = '{sha}'"));
        let studio = paths.studio();
        assert!(state.with_db(|c| Ok(protocol::locate(c, &studio, &format!("/{att}")))).unwrap().is_err());
        // 站主从废纸篓里拿回来，放回原处：阅读器又能打开
        let back = studio.abs(&rel).unwrap();
        std::fs::create_dir_all(back.parent().unwrap()).unwrap();
        std::fs::rename(paths.root.join("Trash").join(back.file_name().unwrap()), &back).unwrap();
        assert!(state.with_db(|c| Ok(protocol::locate(c, &studio, &format!("/{att}")))).unwrap().is_ok(), "阅读器能打开它的 PDF");
        assert!(hits(&title) >= 1, "搜索索引重建了");
        let safety = r.safety_backup.clone().unwrap();
        assert!(safety.ends_with("-before-restore.db"));
        assert!(state.startup_error().is_none());

        // 再恢复「恢复前」那份：改动回来
        restore(&state, &safety).unwrap();
        assert_eq!(count(&state, &format!("SELECT COUNT(*) FROM items WHERE id = {new_id}")), 1);
        assert_eq!(count(&state, &format!("SELECT COUNT(*) FROM items WHERE id = {j1}")), 0);

        // 坏的备份：主库不变
        std::fs::write(paths.backups.join("library-20260101-080000-manual.db"), b"broken").unwrap();
        assert!(restore(&state, "library-20260101-080000-manual.db").is_err());
        assert_eq!(count(&state, &format!("SELECT COUNT(*) FROM items WHERE id = {new_id}")), 1);
    }

    /// 主库打不开（损坏）时：界面报错，但可以从备份恢复；坏掉的库挪进备份目录记为「恢复前」，不删。
    #[test]
    fn restore_when_library_cannot_open() {
        let dir = temp_dir("lib-restore-broken");
        let paths = DataPaths::new(dir.join("data"));
        let state = AppState::init(paths.clone());
        let id = state.with_db(|c| edit::item_create(c, "book", None)).unwrap();
        let manual = state.with_db(|c| backup::snapshot(c, &paths.backups, backup::MANUAL)).unwrap().file_name().unwrap().to_string_lossy().into_owned();
        drop(state);
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", paths.library_db.display()));
        }
        std::fs::write(&paths.library_db, b"this is not a database").unwrap();

        let state = AppState::init(paths.clone());
        assert!(state.startup_error().is_some());
        // 恢复一份坏备份失败：原样放回，仍是打不开的状态
        std::fs::write(paths.backups.join("library-20260101-080000-manual.db"), b"broken").unwrap();
        assert!(restore(&state, "library-20260101-080000-manual.db").is_err());
        assert!(state.startup_error().is_some());
        assert_eq!(std::fs::read(&paths.library_db).unwrap(), b"this is not a database");

        let r = restore(&state, &manual).unwrap();
        assert!(state.startup_error().is_none());
        assert_eq!(count(&state, &format!("SELECT COUNT(*) FROM items WHERE id = {id}")), 1);
        let aside = paths.backups.join(r.safety_backup.unwrap());
        assert_eq!(std::fs::read(aside).unwrap(), b"this is not a database", "坏掉的库留着");
        assert!(state.with_db(|c| library::items_list(c, &library::ListQuery { q: "x".into(), ..library::ListQuery::of(library::Scope::All) })).is_ok(), "搜索能用");
    }

    /// 整库恢复和本机 MCP（另一个进程，这里是另开的句柄）：恢复拿着独占锁时 MCP 不碰库、马上报错；
    /// MCP 手上那一笔没做完，恢复等它；放了以后两边照常
    #[test]
    fn restore_and_local_mcp_exclude_each_other() {
        use std::time::Duration;
        let lib = transfer::tests::rich_library("lib-restore-lock");
        let paths = lib.paths.clone();
        drop(lib.c);
        let state = AppState::init(paths.clone());
        let manual = state.with_db(|c| backup::snapshot(c, &paths.backups, backup::MANUAL)).unwrap();
        let manual = manual.file_name().unwrap().to_string_lossy().into_owned();
        let mcp = AppState::open_for_tools(paths.clone()).unwrap();
        let items = count(&mcp, "SELECT COUNT(*) FROM items");

        // 正在恢复（另一个句柄拿着独占锁）：MCP 读写都不做，不等
        let restoring = backup::restore_lock::exclusive(&paths.root).unwrap();
        let started = std::time::Instant::now();
        let e = mcp.with_db(|c| edit::item_create(c, "book", None)).unwrap_err();
        assert_eq!(e, backup::restore_lock::RESTORING);
        assert!(started.elapsed() < Duration::from_secs(1), "不阻塞");
        // App 自己进程里的读写不受这把锁管（靠主库的 Mutex）
        assert_eq!(count(&state, "SELECT COUNT(*) FROM items"), items);
        drop(restoring);
        // 并行的测试起子进程时，fork 到 exec 之间子进程短暂带着这把锁的句柄：放了以后稍等一下再试
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let id = loop {
            match mcp.with_db(|c| edit::item_create(c, "book", None)) {
                Err(e) if e == backup::restore_lock::RESTORING && std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
                other => break other.unwrap(),
            }
        };

        // MCP 正拿着共享锁写：恢复等不到就报错，不往下走
        let writing = backup::restore_lock::shared(&paths.root).unwrap();
        let e = backup::restore_lock::exclusive_within(&paths.root, Duration::from_millis(100)).unwrap_err();
        assert!(e.contains("本机 MCP"), "{e}");
        // 写完放了：恢复接着做，MCP 那一笔在「恢复前」备份里
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(writing);
        });
        let r = restore(&state, &manual).unwrap();
        release.join().unwrap();
        let safety = paths.backups.join(r.safety_backup.unwrap());
        let n: i64 = Connection::open(&safety).unwrap().query_row("SELECT COUNT(*) FROM items WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "MCP 提交的那一笔在恢复前备份里");
        assert_eq!(count(&mcp, &format!("SELECT COUNT(*) FROM items WHERE id = {id}")), 0, "恢复之后 MCP 看到的是新库");
    }

    /// 恢复之前开始的后台补全：恢复之后不再读写（不会把旧库的结果写进新库）
    #[test]
    fn lookup_worker_stops_touching_a_replaced_library() {
        use metadata::Db;
        let dir = temp_dir("lib-epoch");
        let state = AppState::init(DataPaths::new(dir.join("data")));
        let worker = WorkerDb { app: None, state: &state, epoch: state.epoch.load(Ordering::SeqCst) };
        assert!(worker.with(db::user_version).is_ok());
        let name = state.with_db(|c| backup::snapshot(c, &state.paths.backups, backup::MANUAL)).unwrap().file_name().unwrap().to_string_lossy().into_owned();
        restore(&state, &name).unwrap();
        assert!(worker.with(db::user_version).unwrap_err().contains("已恢复"));
        let fresh = WorkerDb { app: None, state: &state, epoch: state.epoch.load(Ordering::SeqCst) };
        assert!(fresh.with(db::user_version).is_ok());
    }

    /// 导出 → 在另一个数据目录（正式版）里从导出恢复
    #[test]
    fn export_restores_into_another_data_dir() {
        let lib = transfer::tests::rich_library("lib-export");
        let paths = lib.paths.clone();
        drop(lib.c);
        let state = AppState::init(paths.clone());
        let snap = state.with_db(|c| transfer::snapshot(c)).unwrap();
        let out = dir_of(&paths).join("exports-test");
        std::fs::create_dir_all(&out).unwrap();
        let skills = paths.studio().skills();
        std::fs::create_dir_all(skills.join("mine")).unwrap();
        std::fs::write(skills.join("mine/SKILL.md"), "---\nname: mine\ndescription: 我的\n---\n正文").unwrap();
        let r = transfer::export(&snap, &paths.studio(), &out, "0.1.0").unwrap();
        assert!(std::path::Path::new(&r.path).join("skills/mine/SKILL.md").is_file(), "站主的技能跟着导出");
        // Sources/ 里的本机文件，跟着 files/ 导出
        let kept: String = state.with_db(|c| c.query_row("SELECT copy_path FROM kb_files WHERE copy_path IS NOT NULL LIMIT 1", [], |r| r.get(0)).map_err(|e| e.to_string())).unwrap();
        assert!(kept.starts_with("Sources/Files/") && std::path::Path::new(&r.path).join("files").join(&kept).is_file(), "{kept}");
        assert!(!std::path::Path::new(&r.path).join("data").exists());

        let target = temp_dir("lib-export-target");
        let other = AppState::init(DataPaths::new(target.join("data")));
        let p = transfer::prepare_export(std::path::Path::new(&r.path), Some(&other.paths.studio()), false).unwrap();
        let report = other.replace_library(p).unwrap();
        assert!(report.checks.iter().all(|c| c.ok));
        assert_eq!(report.counts, r.counts);
        assert!(report.files_copied > 0 && report.missing_files == 0, "{report:?}");
        // 原件放回另一个 Studio 的同一个相对位置
        let rels: Vec<String> = other.with_db(|c| c.prepare("SELECT path FROM attachments WHERE path IS NOT NULL").and_then(|mut st| st.query_map([], |r| r.get(0))?.collect()).map_err(|e| e.to_string())).unwrap();
        assert!(!rels.is_empty() && rels.iter().all(|p| other.paths.studio().abs(p).unwrap().is_file()));
        assert_eq!(count(&other, "SELECT COUNT(*) FROM items"), count(&state, "SELECT COUNT(*) FROM items"));
        assert!(report.safety_backup.is_some_and(|b| b.ends_with("-before-restore.db")));
        assert!(other.paths.studio().abs(&kept).unwrap().is_file(), "本机文件放回另一个 Studio 的 Sources/Files/");
        let other_skills = other.paths.studio().skills();
        assert_eq!(skills::restore_user_skills(std::path::Path::new(&r.path), &other_skills).unwrap(), 1);
        assert_eq!(skills::user_skills(&other_skills)[0].name, "mine");
        assert_eq!(skills::restore_user_skills(std::path::Path::new(&r.path), &other_skills).unwrap(), 0, "同名的已经有了不换");
    }

    fn dir_of(p: &DataPaths) -> std::path::PathBuf {
        p.root.parent().unwrap().to_path_buf()
    }

    #[test]
    fn broken_database_reports_instead_of_crashing() {
        let dir = temp_dir("init-broken");
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join("data/library.db"), b"this is not a database").unwrap();
        let state = AppState::init(DataPaths::new(dir.join("data")));
        assert!(state.startup_error().is_some());
        let e = state.with_db(|c| library::overview(c)).unwrap_err();
        assert!(e.starts_with("数据库没有打开"), "{e}");
    }
}
