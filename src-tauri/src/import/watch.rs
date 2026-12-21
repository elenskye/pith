//! 盯着的文件夹：默认不盯，站主在设置里加。
//!
//! Studio 的监听叫醒入库线程，只看第一层。启动时先看一遍，文件事件漏掉时有十分钟兜底。
//! - 只收 `.pdf`、`.bib`、`.ris`；跳过隐藏文件、下到一半的（`.crdownload` `.part` `.download` `.tmp`）、建立时间（取不到用修改时间）早于加进来那一刻的；
//! - **稳定**才进队列：连着两次看到的大小和修改时间都一样、且修改时间离现在超过 5 秒；
//! - 「同一个文件」认路径 + 建立时间：进过、没失败（或收起了）的，改过（存了标注）也不再进；同名的新文件（浏览器常存成 `fulltext.pdf`）
//!   建立时间是新的，照收。取不到建立时间的认路径 + 大小 + 修改时间；
//! - 文件夹不在了标 `missing`（界面上一个圆点），不报错；回来了自动清掉；
//! - 只读：不改名、不挪、不删原文件；`~/Zotero` 和它里面的、Pith 自己的数据目录不让加。

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::intake;
use crate::common::err;
use crate::metadata::Db;

/// 修改时间离现在至少多久才算下完
const SETTLE_SECS: i64 = 5;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    pub id: i64,
    pub path: String,
    pub enabled: bool,
    pub missing: bool,
    pub since: String,
}

fn watch_of(r: &rusqlite::Row) -> rusqlite::Result<Watch> {
    Ok(Watch { id: r.get(0)?, path: r.get(1)?, enabled: r.get::<_, i64>(2)? != 0, missing: r.get::<_, i64>(3)? != 0, since: r.get(4)? })
}

pub fn list(c: &Connection) -> Result<Vec<Watch>, String> {
    let mut st = c.prepare("SELECT id, path, enabled, missing, since FROM library_watch ORDER BY id").map_err(err)?;
    st.query_map([], watch_of).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

fn get(c: &Connection, id: i64) -> Result<Watch, String> {
    c.query_row("SELECT id, path, enabled, missing, since FROM library_watch WHERE id = ?1", [id], watch_of).optional().map_err(err)?.ok_or_else(|| "这个文件夹已经不盯了。".to_string())
}

/// 加一个（文件夹对话框选的）。`since` 是现在：这以前就在里面的不收
pub fn add(c: &Connection, path: &str, home: &Path, data: &Path, now: &str) -> Result<Watch, String> {
    let p = Path::new(path.trim());
    if !p.is_dir() {
        return Err("这不是一个文件夹。".into());
    }
    if let Some(why) = intake::forbidden(p, home, data, &crate::studio::resolve(c, data)) {
        return Err(why);
    }
    let real = p.canonicalize().map_err(|e| format!("读不了这个文件夹：{e}"))?.display().to_string();
    if c.query_row("SELECT 1 FROM library_watch WHERE path = ?1", [&real], |_| Ok(())).optional().map_err(err)?.is_some() {
        return Err("已经在盯这个文件夹了。".into());
    }
    c.execute("INSERT INTO library_watch (path, enabled, missing, since) VALUES (?1, 1, 0, ?2)", params![real, now]).map_err(err)?;
    get(c, c.last_insert_rowid())
}

pub fn remove(c: &Connection, id: i64) -> Result<(), String> {
    c.execute("DELETE FROM library_watch WHERE id = ?1", [id]).map_err(err)?;
    Ok(())
}

pub fn set(c: &Connection, id: i64, enabled: bool) -> Result<(), String> {
    if c.execute("UPDATE library_watch SET enabled = ?2 WHERE id = ?1", params![id, i64::from(enabled)]).map_err(err)? == 0 {
        return Err("这个文件夹已经不盯了。".into());
    }
    Ok(())
}

/// 这个文件名收不收（只看名字）
fn wanted(name: &str) -> bool {
    !name.starts_with('.') && intake::EXTENSIONS.contains(&crate::paths::extension_lowercase(Path::new(name)).as_str())
}

/// 恢复了一份整库导出：`since` 改成现在（恢复前就在文件夹里的不再收一遍；队列不导出，不然收过的、删过的全回来）
pub fn on_restore(c: &Connection, now: &str) -> Result<(), String> {
    c.execute("UPDATE library_watch SET since = ?1", [now]).map_err(err)?;
    Ok(())
}

/// 看一遍开着的文件夹。`seen` 是上次的大小、修改时间；交回进了几个、还有没有没放稳的。
pub fn scan<D: Db>(db: &D, home: &Path, data: &Path, seen: &mut HashMap<String, (u64, String)>, now: i64) -> Result<(usize, bool), String> {
    let watches: Vec<Watch> = db.with(list)?.into_iter().filter(|w| w.enabled).collect();
    let studio = db.with(|c| Ok(crate::studio::resolve(c, data)))?;
    let stamp = crate::text::iso_from_unix(now, 0);
    let settled = crate::text::iso_from_unix(now - SETTLE_SECS, 0);
    let mut added = 0;
    let mut unsettled = false;
    let mut still = HashMap::new();
    for w in watches {
        let dir = Path::new(&w.path);
        if intake::forbidden(dir, home, data, &studio).is_some() {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            if !w.missing {
                db.with(|c| c.execute("UPDATE library_watch SET missing = 1, last_scan = ?2 WHERE id = ?1", params![w.id, stamp]).map(|_| ()).map_err(err))?;
            }
            continue;
        };
        // 第一层的文件：现在的大小、修改时间
        let mut files = Vec::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !wanted(&name) || intake::forbidden(&e.path(), home, data, &studio).is_some() {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let Ok(modified) = meta.modified() else { continue };
            let mtime = crate::text::iso_of(modified);
            let born = meta.created().ok().map(crate::text::iso_of);
            if born.as_deref().unwrap_or(&mtime) < w.since.as_str() {
                continue;
            }
            files.push((e.path(), meta.len(), mtime, born));
        }
        files.sort();
        let mut jobs = Vec::new();
        for (path, size, mtime, born) in files {
            let key = path.display().to_string();
            let stable = seen.get(&key).is_some_and(|(s, m)| *s == size && *m == mtime) && mtime <= settled;
            still.insert(key.clone(), (size, mtime.clone()));
            if stable {
                jobs.push((key, size, mtime, born));
            } else {
                unsettled = true;
            }
        }
        added += db.with(|c| {
            let tx = crate::common::Tx::begin(c)?;
            let mut n = 0;
            for (key, size, mtime, born) in &jobs {
                // 进过的不再进：同样大小、修改时间的；同一个路径、同一个建立时间进过、没失败（或收起了）的，改过也不再进（PDF 里存了个标注）
                let known: bool = tx
                    .query_row(
                        "SELECT EXISTS (SELECT 1 FROM import_queue WHERE (source = ?1 OR json_extract(found, '$.recordPath') = ?1) AND ((file_size = ?2 AND file_mtime = ?3)
                           OR (?4 IS NOT NULL AND json_extract(found, '$.born') = ?4 AND (status <> 'failed' OR COALESCE(json_extract(found, '$.dismissed'), 0) = 1))))",
                        params![key, *size as i64, mtime, born],
                        |r| r.get(0),
                    )
                    .map_err(err)?;
                if known {
                    continue;
                }
                for mut job in intake::file_jobs(Path::new(key)) {
                    job.watch_id = Some(w.id);
                    job.file_size = Some(*size as i64);
                    job.file_mtime = Some(mtime.clone());
                    job.found.born = born.clone();
                    intake::enqueue(&tx, job, &stamp)?;
                    n += 1;
                }
            }
            tx.execute("UPDATE library_watch SET missing = 0, last_scan = ?2 WHERE id = ?1", params![w.id, stamp]).map_err(err)?;
            tx.commit()?;
            Ok(n)
        })?;
    }
    *seen = still;
    Ok((added, unsettled))
}
