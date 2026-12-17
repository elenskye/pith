//! 文献入库：进度和状态（列表、重试、收起、要你看）。

use rusqlite::{Connection, OptionalExtension, params};

use crate::common::err;

use super::{FAILED, QUEUED, COMPLETING, SKIPPED, NEEDS_YOU, IntakeRow, best_title, drop_staged, iso, job, job_of, step_name, JOB_COLUMNS};

// ---------------- 界面：列表、重试、收起、要你看 ----------------

/// 一行的样子（`item_title`：入了库的条目现在的题名，一起查出来）
pub fn row_of(r: &rusqlite::Row) -> rusqlite::Result<IntakeRow> {
    let j = job_of(r)?;
    let item_title: Option<String> = r.get(16)?;
    let title = if j.item_id.is_some() { item_title } else { best_title(&j.found) };
    Ok(IntakeRow { uid: j.uid, label: j.label, kind: j.kind, status: j.status, step: step_name(&j.step).into(), reason: j.reason, error: r.get(13)?, note: j.found.note, item_id: j.item_id, title, updated_at: r.get(14)?, next_try: r.get(15)? })
}

/// 列一行要的：队列的列、错、时间、条目的题名（一条 JOIN，不一行行再查）
pub fn row_select(filter: &str) -> String {
    let cols = JOB_COLUMNS.split(", ").map(|c| format!("q.{c}")).collect::<Vec<_>>().join(", ");
    format!("SELECT {cols}, q.error, q.updated_at, q.next_try, i.title FROM import_queue q LEFT JOIN items i ON i.id = q.item_id WHERE {filter} ORDER BY q.id")
}

pub fn row(c: &Connection, uid: &str) -> Result<IntakeRow, String> {
    c.query_row(&row_select("q.uid = ?1"), [uid], row_of).optional().map_err(err)?.ok_or_else(|| "找不到这一行，可能已经收起了。".to_string())
}

/// 没做完的、要你看的、失败的、带错跳过的（认不出的 .bib 之类），加最近 10 秒内做完的（收起了的不列）
pub fn list(c: &Connection, now: i64) -> Result<Vec<IntakeRow>, String> {
    let recent = iso(now - 10);
    let mut st = c
        .prepare(&row_select(
            "COALESCE(json_extract(q.found, '$.dismissed'), 0) = 0
               AND (q.status IN ('queued', 'reading', 'completing', 'needs_you', 'failed') OR (q.status = 'skipped' AND q.error IS NOT NULL) OR q.updated_at >= ?1)",
        ))
        .map_err(err)?;
    st.query_map([recent], row_of).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 再试一次：失败的从卡住的那一步接着来；在等联网的马上再试
pub fn retry(c: &Connection, uid: &str, now: &str) -> Result<IntakeRow, String> {
    let j = job(c, uid)?;
    if ![FAILED, COMPLETING].contains(&j.status.as_str()) {
        return Err("这一行不用重试。".into());
    }
    let status = if j.status == FAILED { QUEUED } else { COMPLETING };
    c.execute("UPDATE import_queue SET status = ?2, error = NULL, next_try = NULL, attempts = 0, updated_at = ?3 WHERE id = ?1", params![j.id, status, now]).map_err(err)?;
    row(c, uid)
}

/// 收起：只收失败的、跳过的、要你看的；拖进来暂存的那份删掉
pub fn dismiss(c: &Connection, uid: &str, now: &str) -> Result<(), String> {
    let mut j = job(c, uid)?;
    if ![FAILED, SKIPPED, NEEDS_YOU].contains(&j.status.as_str()) {
        return Err("还在做的收不起来。".into());
    }
    j.found.dismissed = true;
    c.execute("UPDATE import_queue SET found = ?2, updated_at = ?3 WHERE id = ?1", params![j.id, serde_json::to_string(&j.found).map_err(err)?, now]).map_err(err)?;
    drop_staged(&j);
    Ok(())
}

/// 最近一批入库的条目（Agent 的「补全这批」）：没有是空的
pub fn last_batch_items(c: &Connection) -> Result<Vec<i64>, String> {
    let batch: Option<i64> = c.query_row("SELECT MAX(json_extract(found, '$.batch')) FROM import_queue WHERE item_id IS NOT NULL", [], |r| r.get(0)).map_err(err)?;
    let Some(b) = batch else { return Ok(Vec::new()) };
    let mut st = c
        .prepare("SELECT DISTINCT q.item_id FROM import_queue q JOIN items i ON i.id = q.item_id WHERE json_extract(q.found, '$.batch') = ?1 AND i.deleted_at IS NULL ORDER BY q.item_id")
        .map_err(err)?;
    st.query_map([b], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}
