//! 后台补全的任务计划、队列、进度与工作线程。

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::Connection;
use serde::Serialize;

use super::{Identifier, Found, Fetched, ItemResult, identifiers_of, prepare, settings_get, fetch, record_with_openalex, record_openalex_only, openalex};
use super::net::{Http, NetError, Pacer};
use crate::text;

/// 一条文献本次要查什么：doi.org / Open Library 的标识，以及 OpenAlex 的 DOI
#[derive(Debug, Clone, PartialEq, Eq)]
struct JobPlan {
    ids: Vec<Identifier>,
    openalex_doi: Option<String>,
}

fn prepare_job(c: &Connection, item_id: i64, trigger: &str, openalex_ready: bool) -> Result<Option<JobPlan>, String> {
    let all_ids = identifiers_of(c, item_id)?;
    if all_ids.is_empty() {
        return Ok(None);
    }
    let ids = if trigger == "openalex" { Vec::new() } else { prepare(c, item_id, trigger)?.unwrap_or_default() };
    let doi = all_ids.iter().find_map(|id| match id {
        Identifier::Doi(d) => Some(d.clone()),
        Identifier::Isbn(_) => None,
    });
    let openalex_doi = match doi {
        Some(d) if openalex_ready && (trigger == "manual" || openalex::needs_fetch(c, item_id, &d)?) => Some(d),
        _ => None,
    };
    if ids.is_empty() && openalex_doi.is_none() {
        Ok(None)
    } else {
        Ok(Some(JobPlan { ids, openalex_doi }))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub running: bool,
    /// 第几轮（界面靠它判断「这一轮结束了」）
    pub run: u64,
    pub total: usize,
    pub done: usize,
    /// 补上了字段的文献 / 补上的字段数
    pub filled_items: usize,
    pub filled_fields: usize,
    /// 有待确认改动的文献
    pub conflict_items: usize,
    pub not_found: usize,
    pub failed: usize,
    /// 没有 DOI / ISBN、已经查过而跳过的
    pub skipped: usize,
    /// 停下来的原因（用户停止、连不上网络）
    pub stopped: Option<String>,
    pub finished_at: Option<String>,
}

/// 待查的队列与进度。`push` 返回 true 时调用方要起一个线程跑 `work`。
#[derive(Default)]
pub struct Queue {
    jobs: Mutex<VecDeque<(i64, String)>>,
    progress: Mutex<Progress>,
    cancel: AtomicBool,
    /// 有线程在跑（在 jobs 锁里读写，避免漏掉刚放进来的）
    running: AtomicBool,
}

impl Queue {
    pub fn push(&self, items: &[i64], trigger: &str) -> bool {
        if items.is_empty() {
            return false;
        }
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let mut new: Vec<(i64, String)> = Vec::new();
        for &i in items {
            if let Some((_, existing)) = jobs.iter_mut().find(|(j, _)| *j == i) {
                if trigger == "manual" || (existing == "openalex" && trigger != "openalex") {
                    *existing = trigger.to_string();
                }
            } else if !new.iter().any(|(j, _)| *j == i) {
                new.push((i, trigger.to_string()));
            }
        }
        jobs.extend(new);
        let start = !self.running.load(Ordering::SeqCst);
        let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        if start {
            self.running.store(true, Ordering::SeqCst);
            self.cancel.store(false, Ordering::SeqCst);
            *p = Progress { running: true, run: p.run + 1, total: jobs.len(), ..Default::default() };
        } else {
            p.total = p.done + jobs.len();
        }
        start
    }

    /// 取下一条；没有了就在同一把锁里标记结束（不会和刚放进来的新一轮打架）
    fn pop(&self) -> Option<(i64, String)> {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let job = jobs.pop_front();
        if job.is_none() {
            self.running.store(false, Ordering::SeqCst);
            self.update(finish);
        }
        job
    }

    fn update(&self, f: impl FnOnce(&mut Progress)) {
        f(&mut self.progress.lock().unwrap_or_else(|e| e.into_inner()));
    }

    /// 停下：清空队列，正在查的这一条查完就停
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn status(&self) -> Progress {
        self.progress.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// 队列里剩下的任务是不是全是纯 OpenAlex 补旧
    fn all_openalex(&self) -> bool {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        !jobs.is_empty() && jobs.iter().all(|(_, trigger)| trigger == "openalex")
    }

    fn stop(&self, reason: &str) {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let dropped = jobs.len();
        jobs.clear();
        self.running.store(false, Ordering::SeqCst);
        self.update(|p| {
            p.stopped = Some(reason.to_string());
            p.total -= dropped.min(p.total);
            p.total = p.total.max(p.done);
            finish(p);
        });
    }
}

/// 后台线程借用数据库的方式（App 里是 AppState，测试里是一个连接）
pub trait Db {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String>;
    /// 补全改了这几份文档以后（在同一把锁里）：App 里照新题名给原件改名（`originals::sync`）
    fn changed(&self, _c: &Connection, _refs: &[crate::search::DocRef]) {}
    /// 写库提交、放开锁之后：通知界面刷新文献库与脉
    fn notify(&self) {}
}

/// 跑完队列。开始前做一份 `before-metadata` 备份（`backups` 为 None 时不做）；连续 3 次连不上网络就停。
#[cfg(test)]
pub fn work<D: Db>(db: &D, http: &dyn Http, pacer: &mut Pacer, queue: &Queue, backups: Option<&std::path::Path>) {
    work_with(db, http, None, pacer, queue, backups);
}

/// 同 [`work`]，同时支持 OpenAlex 单篇补全（`oa` 为 None 或无密钥时一次都不调 OpenAlex）。
pub fn work_with<D: Db>(
    db: &D,
    http: &dyn Http,
    oa: Option<&dyn openalex::OpenAlexEnv>,
    pacer: &mut Pacer,
    queue: &Queue,
    backups: Option<&std::path::Path>,
) {
    // 先看这轮有没有 OpenAlex 密钥：拿不到（没填、钥匙串没读过或被拒）就这一轮不再逐条重试；
    // 队列里全是纯 OpenAlex 补旧时直接停下，不拍无意义的 before-metadata 备份
    let mut oa_stopped = oa.and_then(|e| e.key()).is_none();
    if oa_stopped && queue.all_openalex() {
        queue.stop("没有可用的 OpenAlex 密钥，补旧已停止");
        return;
    }
    if let Some(dir) = backups {
        let made = db.with(|c| {
            crate::backup::snapshot(c, dir, "before-metadata")?;
            crate::backup::prune_safety(dir, crate::backup::KEEP_SAFETY)
        });
        if let Err(e) = made {
            queue.stop(&format!("补全前备份失败，没有联网：{e}"));
            return;
        }
    }
    let mut offline = 0;
    loop {
        if queue.cancel.load(Ordering::SeqCst) {
            queue.stop("已停止");
            break;
        }
        // 用户中途关掉了联网补全：剩下的不查
        let settings = match db.with(settings_get) {
            Ok(s) if s.enabled == Some(true) => s,
            _ => {
                queue.stop("联网补全已关闭，剩下的没有查");
                break;
            }
        };
        let Some((item, trigger)) = queue.pop() else { break };
        let oa_key = if oa_stopped {
            None
        } else {
            match oa.and_then(|e| e.key()) {
                Some(k) => Some(k),
                None => {
                    oa_stopped = true;
                    None
                }
            }
        };
        if oa_key.is_none() && trigger == "openalex" {
            if queue.all_openalex() {
                queue.stop("没有可用的 OpenAlex 密钥，补旧已停止");
                break;
            }
            queue.update(|p| {
                p.done += 1;
                p.skipped += 1;
            });
            continue;
        }
        let plan_job = match db.with(|c| prepare_job(c, item, &trigger, oa_key.is_some())) {
            Ok(Some(plan)) => plan,
            Ok(None) => {
                queue.update(|p| {
                    p.done += 1;
                    p.skipped += 1;
                });
                continue;
            }
            Err(_) => {
                queue.update(|p| {
                    p.done += 1;
                    p.failed += 1;
                });
                continue;
            }
        };
        // 1. 常规 doi.org / Open Library 查询（锁外）
        let primary = if plan_job.ids.is_empty() {
            None
        } else {
            match fetch(http, pacer, &plan_job.ids) {
                Err(NetError::Offline(m)) => {
                    offline += 1;
                    queue.update(|p| {
                        p.done += 1;
                        p.failed += 1;
                    });
                    if offline >= 3 {
                        queue.stop(&format!("连不上网络，已停止（{m}）"));
                        break;
                    }
                    continue;
                }
                Err(e) => {
                    offline = 0;
                    Some(Err(e.message()))
                }
                Ok(f) => {
                    offline = 0;
                    Some(Ok(f))
                }
            }
        };
        // 2. OpenAlex 按 DOI 单篇查询（免费，锁外）
        let mut oa_record: Option<openalex::OpenAlexRecord> = None;
        let mut oa_found: Option<Found> = None;
        let mut oa_failed = false;
        let mut oa_not_found = false;
        if let (Some(doi), Some(key), Some(env)) = (&plan_job.openalex_doi, &oa_key, oa)
            && !queue.cancel.load(Ordering::SeqCst)
        {
            let fetched = crate::net::linked(&queue.cancel, |cancel| {
                openalex::fetch_work(key, settings.email.as_deref(), env.transport(), &env.ledger(), pacer, doi, cancel)
            });
            match fetched {
                Ok(openalex::OpenAlexOutcome::Found { record, found }) => {
                    offline = 0;
                    oa_record = Some(record);
                    oa_found = Some(found);
                }
                Ok(openalex::OpenAlexOutcome::NotFound { doi }) => {
                    offline = 0;
                    oa_record = Some(openalex::OpenAlexRecord::not_found(&doi));
                    oa_not_found = true;
                }
                Err(openalex::OpenAlexError::Offline(m)) => {
                    if primary.is_none() {
                        offline += 1;
                        queue.update(|p| {
                            p.done += 1;
                            p.failed += 1;
                        });
                        if offline >= 3 {
                            queue.stop(&format!("连不上网络，已停止（{m}）"));
                            break;
                        }
                        continue;
                    }
                }
                Err(openalex::OpenAlexError::StopAll(m)) => {
                    oa_stopped = true;
                    if primary.is_none() {
                        queue.stop(&m);
                        break;
                    }
                }
                Err(openalex::OpenAlexError::Other(_)) => {
                    if primary.is_none() {
                        oa_failed = true;
                    }
                }
            }
        }
        // 3. 写库（单独拿锁）
        let (not_found, failed, res, touched) = match primary {
            Some(mut fetched) => {
                if let Some(extra) = oa_found {
                    fetched = match fetched {
                        Ok(Fetched::Found { id, mut found }) => {
                            openalex::merge_found(&mut found, &extra);
                            Ok(Fetched::Found { id, found })
                        }
                        Ok(Fetched::NotFound { id, .. }) => Ok(Fetched::Found { id, found: extra }),
                        Err(_) => {
                            let id = plan_job
                                .openalex_doi
                                .as_deref()
                                .map(|d| Identifier::Doi(d.to_string()))
                                .unwrap_or_else(|| plan_job.ids[0].clone());
                            Ok(Fetched::Found { id, found: extra })
                        }
                    };
                }
                let not_found = matches!(fetched, Ok(Fetched::NotFound { .. }));
                let failed = fetched.is_err();
                let saved_oa = oa_record.is_some();
                let mut wrote = false;
                let res = db.with(|c| {
                    let (res, refs) = record_with_openalex(c, item, &trigger, fetched, oa_record.as_ref(), plan_job.openalex_doi.as_deref())?;
                    wrote = !refs.is_empty() || saved_oa;
                    if let Err(e) = crate::search::update(c, &refs) {
                        eprintln!("更新搜索索引失败：{e}");
                    }
                    db.changed(c, &refs);
                    Ok(res)
                });
                (not_found, failed, res, wrote)
            }
            None => {
                if oa_failed {
                    (false, true, Ok(ItemResult::default()), false)
                } else {
                    let saved_oa = oa_record.is_some();
                    let mut wrote = false;
                    let res = db.with(|c| {
                        let (res, refs) = record_openalex_only(c, item, &trigger, oa_record.as_ref(), oa_found.as_ref(), plan_job.openalex_doi.as_deref())?;
                        wrote = !refs.is_empty() || saved_oa;
                        if let Err(e) = crate::search::update(c, &refs) {
                            eprintln!("更新搜索索引失败：{e}");
                        }
                        db.changed(c, &refs);
                        Ok(res)
                    });
                    (oa_not_found, false, res, wrote)
                }
            }
        };
        if touched {
            db.notify();
        }
        queue.update(|p| {
            p.done += 1;
            match res {
                Ok(r) => {
                    p.filled_items += usize::from(r.filled > 0);
                    p.filled_fields += r.filled;
                    p.conflict_items += usize::from(r.conflicts > 0);
                    p.not_found += usize::from(not_found);
                    p.failed += usize::from(failed);
                }
                Err(_) => p.failed += 1,
            }
        });
    }
}

fn finish(p: &mut Progress) {
    p.running = false;
    p.finished_at = Some(text::now_iso());
}
