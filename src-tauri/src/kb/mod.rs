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
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

/// 拿一下数据库连接（App 里是 `AppState` 的锁；测试里是一个连接）。检索、补向量时联本机模型不拿锁
pub trait Db {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String>;

    fn with_until<T>(&self, until: Instant, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<Option<T>, String> {
        if Instant::now() >= until {
            return Ok(None);
        }
        self.with(|c| if Instant::now() < until { f(c).map(Some) } else { Ok(None) })
    }
}

/// 到点仍可立即拿空闲的锁，按词检索用；锁被占着就停止等。
fn lock_until<T>(lock: &Mutex<T>, until: Instant) -> Result<MutexGuard<'_, T>, TryLockError<MutexGuard<'_, T>>> {
    loop {
        match lock.try_lock() {
            Err(TryLockError::WouldBlock) => {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(TryLockError::WouldBlock);
                }
                std::thread::sleep(left.min(Duration::from_millis(5)));
                if Instant::now() >= until {
                    return Err(TryLockError::WouldBlock);
                }
            }
            result => return result,
        }
    }
}

impl Db for crate::AppState {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        self.with_db(|c| f(c))
    }

    fn with_until<T>(&self, until: Instant, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<Option<T>, String> {
        let guard = match lock_until(&self.db, until) {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return Ok(None),
        };
        let conn = guard.as_ref().map_err(|e| format!("数据库没有打开：{e}"))?;
        f(conn).map(Some)
    }
}

impl Db for Mutex<Connection> {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        let guard = self.lock().map_err(|_| "数据库连接异常".to_string())?;
        f(&guard)
    }

    fn with_until<T>(&self, until: Instant, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<Option<T>, String> {
        match lock_until(self, until) {
            Ok(guard) => f(&guard).map(Some),
            Err(TryLockError::Poisoned(_)) => Err("数据库连接异常".into()),
            Err(TryLockError::WouldBlock) => Ok(None),
        }
    }
}

/// 启动时让按词的索引对上主库。来源由后台 Studio 监听线程同步。
pub fn on_startup(c: &Connection) {
    if let Err(e) = index::ensure(c) {
        eprintln!("原文的检索索引不可用：{e}");
    }
}
