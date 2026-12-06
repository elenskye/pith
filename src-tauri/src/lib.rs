//! Pith 后端：唯一读写 SQLite 的地方；v0.2 起还有 Word 集成（`word`：本机服务、引文排版桥、模板安装）
//! 和排版 Agent（`agent`：调用 Claude 提炼要求、出文档计划，其余交给文档引擎）；v0.3 起有事实调查（`research`）。
//! Tauri 命令是界面（以及以后的 Agent 工具）共用的应用服务层，命名「模块_动作」；
//! 返回 `Result<T, String>`，错误信息是给用户看的中文。

mod agent;
mod backup;
mod chat;
pub mod cli;
mod common;
mod concept;
mod db;
mod dedup;
mod edit;
mod engines;
mod fields;
mod gateway;
mod harness;
mod import;
mod kb;
mod library;
mod local;
mod metadata;
mod net;
mod paths;
mod pdf;
mod plugins;
mod preview;
mod project;
mod prompts;
mod protocol;
mod reader;
mod report;
mod research;
mod search;
mod snapshot;
mod store;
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
use tauri::{Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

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
    local: std::sync::Arc<local::LocalModels>,
    /// 文献库的撤销（这次打开期间，`edit::undo`）
    history: Mutex<edit::undo::History>,
    /// 文献入库的后台（2.0.0 第 17 期，`import::intake`）
    intake: import::intake::Runtime,
}

/// 搜索索引是派生数据：挂不上或重建失败都不挡启动，搜索时再报错
fn attach_search(conn: &Connection, paths: &DataPaths) {
    match search::attach(conn, &paths.search_db).and_then(|_| search::ensure_fresh(conn)) {
        Ok(true) => eprintln!("搜索索引已重建"),
        Ok(false) => {}
        Err(e) => eprintln!("搜索索引不可用：{e}"),
    }
}

impl AppState {
    /// 打开（必要时新建）library.db，执行升级；已有数据库时做当天的自动备份，并清理谁都不用的附件文件。
    pub fn init(paths: DataPaths) -> Self {
        let existed = paths.library_db.exists();
        let opened = paths.ensure().and_then(|_| {
            let mut conn = db::open(&paths.library_db)?;
            db::migrate(&mut conn, db::MIGRATIONS, &paths.backups)?;
            attach_search(&conn, &paths);
            // 1.2.0：每份 PDF 每页的字（pdf-text.db）和它的搜索索引
            pdf::attach(&conn, &paths);
            // v0.4 概念研究：进行中的标成已停止；段落检索对上主库（要在搜索索引挂上之后）
            concept::commands::on_startup(&conn);
            // 1.1.0 知识库：家进 kb_members、解析好的书迁成全文材料、段落块和检索索引对上主库
            kb::on_startup(&conn);
            // 2.0.0 第 16 期：旧调查迁成报告（一次，先做「导入前」备份）
            report::legacy::on_startup(&conn, &paths.backups);
            gateway::presets::on_startup(&conn);
            // 上次关 App 时还在跑的后台的活：标「没做完」，不重跑（2.0.0 第 13 期）
            chat::tasks::on_startup(&conn);
            if existed {
                // 尽力而为：自动备份失败不挡启动，设置页能看到备份列表
                match backup::daily(&conn, &paths.backups) {
                    // 每天一次：旧备份清理之后，只有它们用到的附件文件才删
                    Ok(Some(_)) => {
                        if let Err(e) = backup::sweep_files(&conn, &paths.backups, &paths.attachments) {
                            eprintln!("清理附件文件失败：{e}");
                        }
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("自动备份失败：{e}"),
                }
            }
            Ok(conn)
        });
        Self { paths, db: Mutex::new(opened), epoch: AtomicU64::new(0), lookups: metadata::Queue::default(), local: std::sync::Arc::new(local::LocalModels::detect()), history: Mutex::default(), intake: import::intake::Runtime::default() }
    }

    fn with_db<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T, String>) -> Result<T, String> {
        // 拿着这把锁时 panic 过一次（中毒）照样用：没提交的事务在栈展开时已经撤回（`common::Tx` 的 Drop），连接是好的；
        // 不然一次 panic 以后每条命令都报错，只能重启
        let mut guard = self.db.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_mut() {
            Ok(conn) => f(conn),
            Err(e) => Err(format!("数据库没有打开：{e}")),
        }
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
        self.intake.stop();
        if let Ok(c) = self.db.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            let _ = c.execute_batch("PRAGMA search.wal_checkpoint(TRUNCATE);");
        }
    }

    fn replace_library(&self, prepared: transfer::Prepared) -> Result<transfer::RestoreReport, String> {
        self.lookups.cancel();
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
                transfer::apply(live, &p.attachments, prepared, safety.file_name().map(|f| f.to_string_lossy().into_owned()))?
            }
            Err(_) => {
                p.ensure()?;
                let aside = backup::set_aside(&p.library_db, &p.backups)?;
                let restored = db::open(&p.library_db).and_then(|mut live| {
                    let name = aside.as_ref().and_then(|a| a.file_name()).map(|f| f.to_string_lossy().into_owned());
                    let r = transfer::apply(&mut live, &p.attachments, prepared, name)?;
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
        report::legacy::on_startup(live, &p.backups);
        gateway::presets::on_startup(live);
        chat::tasks::on_startup(live);
        // 1.3.5 审查：知识库、概念研究的按词索引只比 id 对不对得上；恢复以后 id 一样、字可能不一样（重种过、重新解析过），整个重建
        if let Err(e) = kb::index::rebuild(live) {
            eprintln!("重建知识库的搜索索引失败：{e}");
        }
        if let Err(e) = concept::search::rebuild(live) {
            eprintln!("重建概念研究的搜索索引失败：{e}");
        }
        if let Err(e) = pdf::index::ensure(live) {
            eprintln!("重建 PDF 的搜索索引失败：{e}");
        }
        Ok(report)
    }
}

/// 后台补全线程看到的库：开始之后库被恢复（换掉）了，就不再读写
struct WorkerDb<'a> {
    state: &'a AppState,
    epoch: u64,
}

impl metadata::Db for WorkerDb<'_> {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        self.state.with_db(|c| if self.state.epoch.load(Ordering::SeqCst) == self.epoch { f(c) } else { Err("文献库已恢复成别的版本，补全停止".into()) })
    }
}

/// 放进联网补全队列；队列空闲时起一个后台线程查（一次一条，查的时候不占数据库锁）。
pub(crate) fn enqueue_lookups(app: &AppHandle, items: &[i64], trigger: &str) {
    let state = app.state::<AppState>();
    if state.lookups.push(items, trigger) {
        let app = app.clone();
        std::thread::spawn(move || {
            let state = app.state::<AppState>();
            let db = WorkerDb { state: &state, epoch: state.epoch.load(Ordering::SeqCst) };
            let email = state.with_db(|c| metadata::settings_get(c)).ok().and_then(|s| s.email);
            let http = metadata::net::Ureq::new(email.as_deref());
            metadata::work(&db, &http, &mut metadata::net::Pacer::default(), &state.lookups, Some(&state.paths.backups));
        });
    }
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
    mutate(&state, |c| edit::attachment_add(c, &state.paths.attachments, item_id, std::path::Path::new(&path)))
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
    match state.with_db(|c| library::attachment_target(c, &state.paths.attachments, id))? {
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
        Method::GET | Method::HEAD => match state.with_db(|c| Ok(protocol::locate_any(c, &state.paths.root, &state.paths.attachments, req.uri().path()))) {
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

/// 后端的状态和后台线程（`run()` 的 setup 和测试里的验收驱动共用）：库、技能、密钥、对话、后台的活、知识库、
/// PDF 的字、文献入库
pub(crate) fn manage_backend(app: &App, root: &std::path::Path) {
    app.manage(AppState::init(DataPaths::new(root.to_path_buf())));
    // 站主的技能：以前平铺在 skills/<名字>/ 的分进类别（skills/chat、skills/concept），读技能之前做一次
    plugins::sort_skills(root);
    // Word 集成：本机服务（Word 宏经它调用 Pith）
    app.manage(word::WordState::default());
    // 排版 Agent：密钥、进行中的调用
    agent::manage(app);
    // 旧事实调查留下的：DeepSeek、Tavily 的密钥
    research::keys::manage(app);
    // 概念研究：后台进行中的研究、待确认的解析
    concept::commands::manage(app);
    // 本机的向量和重排模型（语义检索）
    concept::semantic::manage(app);
    // 对话：后台正在回答的几回（1.1.0 的 Agent 循环）
    chat::run::manage(app);
    chat::tasks::manage(app);
    kb::index::manage(app);
    // 1.2.0：后台把文献库里的 PDF 一页页读出字（扫描页本机识别）
    pdf::manage(app);
    // 2.0.0 第 17 期：文献入库的后台（队列、盯着的文件夹）
    import::intake::start(app.handle());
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
            // 正式版：钥匙串里放密钥的那一个条目现在读一次（装了新版，系统的授权框在打开时弹一次，不在回答到一半时）
            if agent::official() {
                std::thread::spawn(agent::secret::warm);
            }
            // 项目里的命令用站主登录 shell 的环境：先在后台读一次（2.0.0 第 6 期）
            project::sandbox::warm();
            // 快照、撤销挪走的、落盘的输出：超过 30 天的在后台清，开着的话每天一次（项目列表在库锁里取完就放开）
            let handle = app.handle().clone();
            project::sweep::start(root.clone(), move || {
                handle.state::<AppState>().with_db(|c| project::store::list(c)).map(|v| v.into_iter().map(|p| p.uid).collect())
            });
            // 后台命令起了、停了、出了地址：告诉界面（项目对话顶上的小标记，2.0.0 第 8 期）
            let handle = app.handle().clone();
            project::background::on_change(move |project| {
                let _ = handle.emit("pith:background", project);
            });
            word::start_service(app.handle());
            // 关窗口不退出：「退出」换成自己的，有回答在跑先问（2.0.0 第 7 期）
            app.set_menu(window::menu(app.handle())?)?;
            Ok(())
        })
        .on_menu_event(|app, e| window::handle_menu(app, e.id().as_ref()))
        .on_window_event(window::handle_window)
        .invoke_handler(tauri::generate_handler![
            app_info,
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
            agent::agent_status,
            agent::agent_budget_set,
            gateway::commands::model_status,
            gateway::commands::model_def_save,
            gateway::commands::model_def_delete,
            gateway::commands::model_preset_save,
            gateway::commands::model_preset_delete,
            gateway::commands::model_slot_set,
            gateway::commands::model_rate_set,
            gateway::commands::model_rounds_set,
            gateway::commands::model_free_set,
            gateway::commands::model_key_set,
            gateway::commands::model_key_clear,
            gateway::commands::model_vertex_set,
            gateway::commands::usage_summary,
            agent::agent_send_mode_set,
            agent::format_rulesets_list,
            agent::format_ruleset_get,
            agent::format_ruleset_delete,
            agent::format_ruleset_rename,
            agent::format_extract_prepare,
            agent::format_extract_run,
            agent::format_requirement_set,
            agent::format_plan_prepare,
            agent::format_plan_run,
            agent::format_run_get,
            agent::format_run_delete,
            agent::format_plan_update,
            agent::format_apply,
            agent::format_cancel,
            chat::commands::chat_list,
            chat::commands::chat_get,
            chat::commands::chat_retry,
            chat::commands::chat_variant,
            chat::commands::chat_context,
            chat::commands::chat_compact,
            chat::commands::chat_start,
            chat::commands::chat_running,
            chat::commands::chat_send,
            chat::commands::chat_live,
            chat::commands::chat_answer,
            chat::commands::chat_set_preset,
            chat::handbook::agent_handbook,
            chat::handbook::skill_copy,
            chat::handbook::skill_save,
            chat::handbook::plugin_set,
            chat::perms::agent_permissions,
            chat::perms::agent_permission_set,
            chat::perms::chat_change_undo,
            chat::commands::chat_skill_save,
            chat::commands::chat_skills,
            chat::commands::chat_stop,
            chat::commands::chat_tasks,
            chat::commands::chat_task_stop,
            chat::commands::chat_sources,
            chat::commands::chat_open_ref,
            chat::commands::chat_link,
            chat::commands::chat_rename,
            chat::commands::chat_delete,
            chat::commands::role_list,
            chat::commands::role_save,
            chat::commands::role_delete,
            project::commands::project_list,
            project::commands::project_setup,
            project::commands::project_home_set,
            project::commands::project_create,
            project::commands::project_update,
            project::commands::project_remove,
            project::commands::project_folder_add,
            project::commands::project_folder_remove,
            project::commands::project_folder_set,
            project::commands::project_reveal,
            project::commands::project_inbox,
            project::commands::project_undo,
            project::commands::project_background,
            project::commands::project_background_stop,
            preview::preview_open,
            preview::preview_browser,
            preview::preview_guard,
            prompts::prompt_list,
            prompts::prompt_save,
            prompts::prompt_update,
            prompts::prompt_delete,
            kb::commands::kb_list,
            kb::commands::kb_create,
            kb::commands::kb_update,
            kb::commands::kb_delete,
            kb::commands::kb_materials,
            kb::commands::kb_material_add,
            kb::commands::kb_material_update,
            kb::commands::kb_material_delete,
            kb::commands::kb_material_link,
            kb::commands::kb_candidates,
            kb::commands::kb_plant_pdfs,
            kb::commands::kb_passage_marks,
            kb::commands::kb_save_web,
            kb::commands::kb_plant_files,
            kb::commands::kb_folder_scan,
            kb::commands::kb_folder_plant,
            kb::commands::kb_folder_stop,
            kb::commands::kb_folders,
            kb::commands::kb_to_library,
            kb::commands::kb_file_reader,
            kb::commands::kb_file_find,
            kb::commands::kb_file_pdf_annotations,
            kb::commands::kb_file_open,
            kb::commands::kb_plant_url,
            kb::commands::kb_file_info,
            kb::commands::kb_open_file,
            kb::commands::kb_read,
            kb::commands::kb_passage_where,
            kb::commands::kb_index_status,
            kb::commands::kb_index_start,
            report::commands::report_get,
            report::commands::report_list,
            report::commands::report_export,
            report::commands::report_save_html,
            report::commands::report_reveal,
            report::commands::research_trust,
            report::commands::research_trust_set,
            concept::commands::concept_status,
            concept::commands::concept_settings_set,
            concept::commands::concept_skills_reveal,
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
            concept::commands::concept_search,
            concept::semantic::concept_ask_search,
            concept::semantic::concept_index_start,
            concept::semantic::local_status,
            concept::commands::concept_run_prepare,
            concept::commands::concept_rerun_prepare,
            concept::commands::concept_run_execute,
            concept::commands::concept_cancel,
            concept::commands::concept_runs_list,
            concept::commands::concept_run_get,
            concept::commands::concept_run_delete,
            concept::commands::concept_export,
            concept::commands::concept_add_to_library,
            concept::commands::concept_quotes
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
                if let Some(state) = app.try_state::<AppState>() {
                    state.local.stop_ours_on_exit();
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
        assert!(dir.join("data/library.db").exists() && dir.join("data/attachments").is_dir());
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

    /// 合成库 → 手动备份 → 改动（新建、永久删除带 PDF 的文献）→ 恢复备份：数据回到备份时，附件文件还在，搜索跟着变；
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
        state.with_db(|c| edit::delete_forever(c, &paths.backups, &paths.attachments, &[edit::Target::item(j1)])).unwrap();
        assert_eq!(count(&state, "SELECT COUNT(*) FROM items"), items);
        let hits = |q: &str| state.with_db(|c| search::query(c, q)).unwrap().map_or(0, |m| m.len());
        let title: String = state.with_db(|c| c.query_row("SELECT title FROM items WHERE id = 1", [], |r| r.get(0)).map_err(|e| e.to_string())).unwrap();

        let r = restore(&state, &manual).unwrap();
        assert_eq!((r.from_schema, r.to_schema, r.missing_files), (db::latest(), db::latest(), 0), "删掉的 PDF 还在文件库里");
        assert_eq!(count(&state, "SELECT COUNT(*) FROM items"), items);
        assert_eq!(count(&state, &format!("SELECT COUNT(*) FROM items WHERE id = {new_id}")), 0, "备份之后新建的没了");
        assert_eq!(count(&state, &format!("SELECT COUNT(*) FROM items WHERE id = {j1} AND deleted_at IS NULL")), 1, "永久删除的回来了");
        let att = count(&state, &format!("SELECT id FROM attachments WHERE sha256 = '{sha}'"));
        assert!(state.with_db(|c| Ok(protocol::locate(c, &paths.attachments, &format!("/{att}")))).unwrap().is_ok(), "阅读器能打开它的 PDF");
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

    /// 恢复之前开始的后台补全：恢复之后不再读写（不会把旧库的结果写进新库）
    #[test]
    fn lookup_worker_stops_touching_a_replaced_library() {
        use metadata::Db;
        let dir = temp_dir("lib-epoch");
        let state = AppState::init(DataPaths::new(dir.join("data")));
        let worker = WorkerDb { state: &state, epoch: state.epoch.load(Ordering::SeqCst) };
        assert!(worker.with(db::user_version).is_ok());
        let name = state.with_db(|c| backup::snapshot(c, &state.paths.backups, backup::MANUAL)).unwrap().file_name().unwrap().to_string_lossy().into_owned();
        restore(&state, &name).unwrap();
        assert!(worker.with(db::user_version).unwrap_err().contains("已恢复"));
        let fresh = WorkerDb { state: &state, epoch: state.epoch.load(Ordering::SeqCst) };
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
        std::fs::create_dir_all(paths.root.join("skills/chat/mine")).unwrap();
        std::fs::write(paths.root.join("skills/chat/mine/SKILL.md"), "---\nname: mine\ndescription: 我的\n---\n正文").unwrap();
        std::fs::create_dir_all(paths.root.join("kb/files/ab")).unwrap();
        std::fs::write(paths.root.join("kb/files/ab/abcd.pdf"), "知识库里的本机文件").unwrap();
        let r = transfer::export(&snap, &paths.attachments, &out, "0.1.0").unwrap();
        assert!(std::path::Path::new(&r.path).join("skills/chat/mine/SKILL.md").is_file(), "站主的技能跟着导出");
        assert_eq!(r.data_files, 1, "知识库的本机文件跟着导出");

        let target = temp_dir("lib-export-target");
        let other = AppState::init(DataPaths::new(target.join("data")));
        let p = transfer::prepare_export(std::path::Path::new(&r.path), Some(&other.paths.attachments), false).unwrap();
        let report = other.replace_library(p).unwrap();
        assert!(report.checks.iter().all(|c| c.ok));
        assert_eq!(report.counts, r.counts);
        assert_eq!(count(&other, "SELECT COUNT(*) FROM items"), count(&state, "SELECT COUNT(*) FROM items"));
        assert!(report.safety_backup.is_some_and(|b| b.ends_with("-before-restore.db")));
        assert_eq!(plugins::restore_user_skills(std::path::Path::new(&r.path), &other.paths.root).unwrap(), 1);
        assert_eq!(plugins::user_skills(&other.paths.root)[0].name, "mine");
        assert_eq!(plugins::restore_user_skills(std::path::Path::new(&r.path), &other.paths.root).unwrap(), 0, "同名的已经有了不换");
        assert_eq!(transfer::stores::restore(std::path::Path::new(&r.path), &other.paths.root).unwrap().copied, 1);
        assert!(other.paths.root.join("kb/files/ab/abcd.pdf").is_file());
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
