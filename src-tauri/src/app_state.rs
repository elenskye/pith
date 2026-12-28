//! App 状态、数据库的打开、锁、恢复和退出。

use rusqlite::Connection;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::paths::DataPaths;
use crate::{paths, project, db, search, pdf, kb, gateway, studio, format, edit, backup, studio_index, decks, notes, metadata, local, import, studio_watch, text, transfer};

pub struct AppState {
    pub(super) paths: DataPaths,
    /// 主库；打不开 / 升级失败时是原因（界面显示它，而不是崩溃；这时仍可从备份恢复）
    pub(super) db: Mutex<Result<Connection, String>>,
    /// 库被整个换掉（恢复）一次加一：换之前开始的后台补全不再往新库里写
    pub(super) epoch: AtomicU64,
    /// 联网补全的后台队列
    pub(super) lookups: metadata::Queue,
    /// 本机的向量和重排模型（语义检索；测试里是模拟的）
    pub(super) local: Mutex<std::sync::Arc<local::LocalModels>>,
    pub(super) studio_switch: Mutex<()>,
    /// 文献库的撤销（这次打开期间，`edit::undo`）
    pub(super) history: Mutex<edit::undo::History>,
    /// 另一个进程（本机 MCP、`--mcp-http`，`open_for_tools`）：改库的撤销步记进 `library_steps`，App 下次撤销前收进去
    pub(super) apart: bool,
    /// 文献入库的后台（2.0.0 第 17 期，`import::intake`）
    pub(super) intake: import::intake::Runtime,
    pub(super) studio_watch: studio_watch::Runtime,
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
            edit::undo::sweep_originals(&paths.root, &crate::originals::Trash::for_data(&paths.root));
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

    pub(super) fn with_db<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T, String>) -> Result<T, String> {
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
    pub(super) fn studio(&self) -> studio::Studio {
        self.with_db(|c| Ok(studio::resolve(c, &self.paths.root))).unwrap_or_else(|_| studio::Studio::new(studio::default_root(&self.paths.root)))
    }

    pub(super) fn local(&self) -> std::sync::Arc<local::LocalModels> {
        self.local.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(super) fn startup_error(&self) -> Option<String> {
        self.db.lock().unwrap_or_else(|e| e.into_inner()).as_ref().err().cloned()
    }

    /// 用准备好的来源替换整个库：停下联网补全 →「恢复前」备份 → 整库复制 → 重建搜索索引。
    /// 主库打不开时，把原文件挪进备份目录（记为「恢复前」），在新建的库上恢复；失败就放回去。
    /// 退出前：停下后台补全，把 WAL 日志并回 library.db / search.db。
    /// 否则退出后的内容可能还在 -wal 文件里，只拷走 library.db 会丢数据（正式版实测发现）。
    pub(super) fn close(&self) {
        self.lookups.cancel();
        self.studio_watch.stop();
        self.intake.stop();
        if let Ok(c) = self.db.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            let _ = c.execute_batch("PRAGMA search.wal_checkpoint(TRUNCATE);");
        }
    }

    pub(super) fn replace_library(&self, prepared: transfer::Prepared) -> Result<transfer::RestoreReport, String> {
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
