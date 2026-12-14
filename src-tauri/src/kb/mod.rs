//! 原文材料、固定编号的段落块、检索和引用。

pub mod align;
pub mod cite;
pub mod commands;
pub mod files;
pub mod images;
pub mod index;
pub mod layer;
pub mod passages;
pub mod pdf;
pub mod read;
pub mod retrieve;
pub mod store;
pub mod tables;

#[cfg(test)]
mod tests_table;
#[cfg(test)]
mod tests_layer;
#[cfg(test)]
mod tests;

use rusqlite::Connection;

/// 拿一下数据库连接（App 里是 `AppState` 的锁；测试里是一个连接）。检索、补向量时联本机模型不拿锁
pub trait Db {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String>;
}

impl Db for crate::AppState {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        self.with_db(|c| f(c))
    }
}

impl Db for std::sync::Mutex<Connection> {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        let guard = self.lock().map_err(|_| "数据库连接异常".to_string())?;
        f(&guard)
    }
}

/// 启动时让按词的索引对上主库。来源由后台 Studio 监听线程同步。
pub fn on_startup(c: &Connection) {
    if let Err(e) = index::ensure(c) {
        eprintln!("原文的检索索引不可用：{e}");
    }
}
