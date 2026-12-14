//! 每份 PDF 每页的字：按文件的 SHA-256 存在数据目录的 `pdf-text.db`，
//! 以 `pdftext` 名 ATTACH 到主连接上（和 `search` 一样）。
//!
//! - 派生数据，但扫描页的识别很贵：不进备份（备份只写 main）、和 `search.db` 分开（重建搜索索引不删它），
//!   删了能从文件重做。不写 migration：表变了把 `VERSION` 加 1，打开时整个清空重读。
//! - 一页一行（物理页码、页标签、字从哪来、字），读一页存一页：关了 App 再开从下一页接着读。
//! - 同样内容的文件（同一个 SHA-256）只读一次，文献库里几个附件共用。

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::{PageText, Source};
use crate::common::err;

/// 表结构变了就加 1：打开时版本不对，清空重读。2：3.0.0 清库，旧文件的字整个不要
const VERSION: i64 = 2;

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS pdftext.files (
  sha256     TEXT PRIMARY KEY,
  pages      INTEGER NOT NULL,             -- 一共几页
  done       INTEGER NOT NULL DEFAULT 0,   -- 读到第几页（物理页码）
  status     TEXT NOT NULL,                -- reading / done / locked（要密码）/ failed（打不开）/ missing（文件暂缺）
  error      TEXT,
  ocr        INTEGER NOT NULL DEFAULT 0,   -- 本机识别了几页
  engine     TEXT NOT NULL,                -- engine-pdf 的版本
  updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS pdftext.pages (
  id      INTEGER PRIMARY KEY,
  sha256  TEXT NOT NULL,
  page    INTEGER NOT NULL,                -- 物理页码，从 1 起
  label   TEXT,                            -- 页标签（印刷的页码）
  source  TEXT NOT NULL,                   -- text / ocr / blank / no_text / failed
  text    TEXT NOT NULL,
  UNIQUE (sha256, page)
);
CREATE TABLE IF NOT EXISTS pdftext.outlines (
  sha256  TEXT PRIMARY KEY,
  items   TEXT NOT NULL                    -- JSON：[[物理页码, 标题], …] 目录里当章用的那一层（1.2.0 第 3 期加，只加表不改版本）
);
CREATE TABLE IF NOT EXISTS pdftext.ocr_lines (
  sha256  TEXT NOT NULL,
  page    INTEGER NOT NULL,
  lines   TEXT NOT NULL,                   -- JSON：[[字, x, y, 宽, 高], …] 本机识别出的行和框（PDF 坐标）；引用点开时亮扫描页上的段（1.3.0 第 5 期加，只加表不改版本）
  PRIMARY KEY (sha256, page)
);";

/// 文献库里能读的 PDF 附件（不在回收站、文件在）
pub const LIBRARY_PDFS: &str = "SELECT a.id AS attachment_id, a.sha256 AS sha256, a.item_id AS item_id, COALESCE(a.title, a.original_name, '') AS name, COALESCE(i.title, '') AS item_title
   FROM attachments a JOIN files f ON f.sha256 = a.sha256 LEFT JOIN items i ON i.id = a.item_id
  WHERE a.deleted_at IS NULL AND a.status = 'ok' AND (i.id IS NULL OR i.deleted_at IS NULL)
    AND (f.ext = 'pdf' OR IFNULL(a.content_type, '') = 'application/pdf')";

pub fn attach(c: &Connection, path: &std::path::Path) -> Result<(), String> {
    let p = path.to_str().ok_or("PDF 文字库的路径含有无法识别的字符")?;
    let attached = c.query_row("SELECT 1 FROM pragma_database_list WHERE name = 'pdftext'", [], |_| Ok(())).optional().map_err(err)?.is_some();
    if attached {
        c.execute_batch("DETACH DATABASE pdftext").map_err(err)?;
    }
    c.execute("ATTACH DATABASE ?1 AS pdftext", [p]).map_err(err)?;
    c.execute_batch("PRAGMA pdftext.journal_mode = WAL; PRAGMA pdftext.synchronous = NORMAL;").map_err(err)?;
    let version: i64 = c.query_row("PRAGMA pdftext.user_version", [], |r| r.get(0)).map_err(err)?;
    if version != VERSION {
        c.execute_batch(&format!("DROP TABLE IF EXISTS pdftext.pages; DROP TABLE IF EXISTS pdftext.files; DROP TABLE IF EXISTS pdftext.outlines; DROP TABLE IF EXISTS pdftext.ocr_lines; {TABLES} PRAGMA pdftext.user_version = {VERSION};")).map_err(err)?;
    }
    c.execute_batch(TABLES).map_err(err)
}

pub fn ready(c: &Connection) -> bool {
    c.query_row("SELECT 1 FROM pdftext.sqlite_master WHERE name = 'pages'", [], |_| Ok(())).optional().ok().flatten().is_some()
}

/// 要读的一份：文献库的附件，或者Sources 里的本机 PDF（1.3.0 第 5 期，`kb_files.id`）
#[derive(Clone, Debug, PartialEq)]
pub struct Todo {
    pub sha256: String,
    pub attachment_id: Option<i64>,
    pub file: Option<i64>,
    pub title: String,
    /// 读过一部分：从这一页接着读（物理页码）
    pub from: u32,
}

/// 暂缺的（读的时候文件不在、或者不是这份内容）隔多久再试一次；Sources 里的文件回来时马上再排（`missing_back`）
const MISSING_RETRY: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 hour')";

/// 下一份要读的：没读过的、读了一半的、暂缺了一小时以上的。Sources 里的本机 PDF 先读，
/// 再是种进了知识库的文献库 PDF（1.2.0 第 3 期），再是读了一半的、新加的
pub fn next(c: &Connection) -> Result<Option<Todo>, String> {
    let local = c
        .query_row(
            &format!("SELECT k.sha256, k.id, k.name, IFNULL(t.done, 0) + 1
               FROM kb_files k LEFT JOIN pdftext.files t ON t.sha256 = k.sha256
              WHERE k.format = 'pdf' AND k.attachment_id IS NULL AND k.missing_at IS NULL
                AND (t.sha256 IS NULL OR t.status = 'reading' OR (t.status = 'missing' AND t.updated_at < {MISSING_RETRY}))
                AND EXISTS (SELECT 1 FROM kb_materials m WHERE m.source_kind = 'file' AND m.source_ref = CAST(k.id AS TEXT))
              ORDER BY t.sha256 IS NULL, k.id DESC LIMIT 1"),
            [],
            |r| Ok(Todo { sha256: r.get(0)?, attachment_id: None, file: Some(r.get(1)?), title: r.get(2)?, from: r.get::<_, i64>(3)?.max(1) as u32 }),
        )
        .optional()
        .map_err(err)?;
    if local.is_some() {
        return Ok(local);
    }
    c.query_row(
        &format!(
            "SELECT x.sha256, x.attachment_id, CASE WHEN x.item_title = '' THEN x.name ELSE x.item_title END, IFNULL(t.done, 0) + 1
               FROM ({LIBRARY_PDFS}) x LEFT JOIN pdftext.files t ON t.sha256 = x.sha256
              WHERE t.sha256 IS NULL OR t.status = 'reading' OR (t.status = 'missing' AND t.updated_at < {MISSING_RETRY})
              ORDER BY EXISTS (SELECT 1 FROM kb_materials m WHERE m.source_kind = 'attachment' AND m.source_ref = CAST(x.attachment_id AS TEXT)) DESC,
                       t.sha256 IS NULL, x.attachment_id DESC LIMIT 1"
        ),
        [],
        |r| Ok(Todo { sha256: r.get(0)?, attachment_id: Some(r.get(1)?), file: None, title: r.get(2)?, from: r.get::<_, i64>(3)?.max(1) as u32 }),
    )
    .optional()
    .map_err(err)
}

/// 开始读一份（读过一部分的留着）
pub fn begin(c: &Connection, sha256: &str, pages: u32, now: &str) -> Result<(), String> {
    c.execute(
        "INSERT INTO pdftext.files (sha256, pages, done, status, engine, updated_at) VALUES (?1, ?2, 0, 'reading', ?3, ?4)
         ON CONFLICT (sha256) DO UPDATE SET pages = excluded.pages, status = 'reading', error = NULL, engine = excluded.engine, updated_at = excluded.updated_at",
        params![sha256, pages, engine_pdf::VERSION, now],
    )
    .map_err(err)?;
    Ok(())
}

/// 存一页（同一页再存就换掉），返回这一行的 id（搜索索引的 rowid）
pub fn put_page(c: &Connection, sha256: &str, p: &PageText, now: &str) -> Result<i64, String> {
    let id: i64 = c
        .query_row(
            "INSERT INTO pdftext.pages (sha256, page, label, source, text) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (sha256, page) DO UPDATE SET label = excluded.label, source = excluded.source, text = excluded.text
             RETURNING id",
            params![sha256, p.index, p.label, p.source.key(), p.text],
            |r| r.get(0),
        )
        .map_err(err)?;
    c.execute(
        "UPDATE pdftext.files SET done = MAX(done, ?2), ocr = ocr + ?3, updated_at = ?4 WHERE sha256 = ?1",
        params![sha256, p.index, (p.source == Source::Ocr) as i64, now],
    )
    .map_err(err)?;
    Ok(id)
}

/// engine-pdf v1.0.2 以前读完的、文字页碎成一两个字一行的（Notion 导出的 PDF）：标回「读了一半」、从第 1 页重读（1.3.1）。
/// 新的引擎开着 `pdfium` 会换成整行；别的文件不动。返回标了几份
pub fn reread_fragmented(c: &Connection) -> Result<usize, String> {
    if !ready(c) {
        return Ok(0);
    }
    let older = |v: &str| {
        let mut p = v.split('.').map(|x| x.parse::<u32>().unwrap_or(0));
        (p.next().unwrap_or(0), p.next().unwrap_or(0), p.next().unwrap_or(0)) < (1, 0, 2)
    };
    let files: Vec<String> = {
        let mut st = c.prepare("SELECT sha256, engine FROM pdftext.files WHERE status = 'done'").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
        rows.filter_map(Result::ok).filter(|(_, v)| older(v)).map(|(s, _)| s).collect()
    };
    let mut n = 0;
    for sha256 in files {
        let mut st = c.prepare_cached("SELECT text FROM pdftext.pages WHERE sha256 = ?1 AND source = 'text'").map_err(err)?;
        let broken = st.query_map([&sha256], |r| r.get::<_, String>(0)).map_err(err)?.filter_map(Result::ok).any(|t| engine_pdf::fragmented(&t));
        if broken {
            c.execute("UPDATE pdftext.files SET status = 'reading', done = 0, ocr = 0 WHERE sha256 = ?1", [&sha256]).map_err(err)?;
            n += 1;
        }
    }
    Ok(n)
}

/// 读完（或读不了：`locked` / `failed`）
pub fn finish(c: &Connection, sha256: &str, status: &str, error: Option<&str>, now: &str) -> Result<(), String> {
    c.execute(
        "INSERT INTO pdftext.files (sha256, pages, done, status, error, engine, updated_at) VALUES (?1, 0, 0, ?2, ?3, ?4, ?5)
         ON CONFLICT (sha256) DO UPDATE SET status = excluded.status, error = excluded.error, updated_at = excluded.updated_at",
        params![sha256, status, error, engine_pdf::VERSION, now],
    )
    .map_err(err)?;
    Ok(())
}

/// 暂缺的文件回来了：马上再排队
pub fn missing_back(c: &Connection, sha256: &str) -> Result<(), String> {
    if !ready(c) {
        return Ok(());
    }
    c.execute("UPDATE pdftext.files SET status = 'reading', error = NULL WHERE sha256 = ?1 AND status = 'missing'", [sha256]).map_err(err)?;
    Ok(())
}

/// 这一份读的字整个不要了（读完发现文件换了内容）：页、目录、识别的行、状态都删，下次从头读。交回删掉的页的 id（搜索索引的 rowid）
pub fn forget(c: &Connection, sha256: &str) -> Result<Vec<i64>, String> {
    let ids: Vec<i64> = {
        let mut st = c.prepare("SELECT id FROM pdftext.pages WHERE sha256 = ?1").map_err(err)?;
        st.query_map([sha256], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    for t in ["pages", "outlines", "ocr_lines", "files"] {
        c.execute(&format!("DELETE FROM pdftext.{t} WHERE sha256 = ?1"), [sha256]).map_err(err)?;
    }
    Ok(ids)
}

/// 一份 PDF 已经存下的页（按页码）。`only_done`：没读完的不给
pub fn pages(c: &Connection, sha256: &str, only_done: bool) -> Result<Option<Vec<PageText>>, String> {
    if !ready(c) {
        return Ok(None);
    }
    let status: Option<String> = c.query_row("SELECT status FROM pdftext.files WHERE sha256 = ?1", [sha256], |r| r.get(0)).optional().map_err(err)?;
    match status.as_deref() {
        None => return Ok(None),
        Some(s) if only_done && s != "done" => return Ok(None),
        _ => {}
    }
    let mut st = c.prepare("SELECT page, label, source, text FROM pdftext.pages WHERE sha256 = ?1 ORDER BY page").map_err(err)?;
    let rows = st
        .query_map([sha256], |r| Ok(PageText { index: r.get::<_, i64>(0)? as u32, label: r.get(1)?, source: Source::from_key(&r.get::<_, String>(2)?), text: r.get(3)? }))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(Some(rows))
}

/// 存下目录里当章用的那一层（`kb::pdf::chapters` 挑过的）
pub fn put_outline(c: &Connection, sha256: &str, chapters: &[(u32, String)]) -> Result<(), String> {
    let json = serde_json::to_string(chapters).map_err(|e| e.to_string())?;
    c.execute("INSERT OR REPLACE INTO pdftext.outlines (sha256, items) VALUES (?1, ?2)", params![sha256, json]).map_err(err)?;
    Ok(())
}

/// 存下的目录；还没存过是 None（1.2.0 第 3 期以前读完的，种进知识库时补）
pub fn outline(c: &Connection, sha256: &str) -> Result<Option<Vec<(u32, String)>>, String> {
    if !ready(c) {
        return Ok(None);
    }
    let json: Option<String> = c.query_row("SELECT items FROM pdftext.outlines WHERE sha256 = ?1", [sha256], |r| r.get(0)).optional().map_err(err)?;
    Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
}

/// 一份 PDF 的状态（reading / done / locked / failed），还没开始读是 None
pub fn status(c: &Connection, sha256: &str) -> Result<Option<(String, u32, u32)>, String> {
    if !ready(c) {
        return Ok(None);
    }
    c.query_row("SELECT status, done, pages FROM pdftext.files WHERE sha256 = ?1", [sha256], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u32, r.get::<_, i64>(2)? as u32))).optional().map_err(err)
}

/// 读到哪了（给设置页）
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    /// 文献库里的 PDF、Sources 里的本机 PDF（按内容算，同一个文件只算一次）
    pub files: i64,
    pub done: i64,
    pub locked: i64,
    pub failed: i64,
    /// 读完的里面一共几页、本机识别了几页
    pub pages: i64,
    pub ocr_pages: i64,
}

pub fn counts(c: &Connection) -> Result<Counts, String> {
    if !ready(c) {
        return Ok(Counts::default());
    }
    c.query_row(
        &format!(
            "SELECT COUNT(*),
                    SUM(t.status = 'done'), SUM(t.status = 'locked'), SUM(t.status = 'failed'),
                    SUM(CASE WHEN t.status = 'done' THEN t.pages ELSE 0 END), SUM(CASE WHEN t.status = 'done' THEN t.ocr ELSE 0 END)
               FROM (SELECT sha256 FROM ({LIBRARY_PDFS}) UNION SELECT sha256 FROM kb_files WHERE format = 'pdf') x LEFT JOIN pdftext.files t ON t.sha256 = x.sha256"
        ),
        [],
        |r| Ok(Counts { files: r.get(0)?, done: r.get::<_, Option<i64>>(1)?.unwrap_or(0), locked: r.get::<_, Option<i64>>(2)?.unwrap_or(0), failed: r.get::<_, Option<i64>>(3)?.unwrap_or(0), pages: r.get::<_, Option<i64>>(4)?.unwrap_or(0), ocr_pages: r.get::<_, Option<i64>>(5)?.unwrap_or(0) }),
    )
    .map_err(err)
}

/// 本机识别出的一行：字和框（原 PDF 坐标，pt、左下原点）
#[derive(Clone, Debug, PartialEq)]
pub struct LineBox {
    pub text: String,
    pub rect: engine_pdf::edit::Rect,
}

impl LineBox {
    pub fn of(l: &engine_pdf::OcrLine) -> LineBox {
        LineBox { text: l.text.clone(), rect: engine_pdf::edit::Rect { x: l.bounds.x, y: l.bounds.y, width: l.bounds.width, height: l.bounds.height } }
    }
}

/// 存下一页本机识别出的行（后台读字时、引用点开时现识别的）
pub fn put_lines(c: &Connection, sha256: &str, page: u32, lines: &[LineBox]) -> Result<(), String> {
    if !ready(c) {
        return Ok(());
    }
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let json = serde_json::Value::Array(lines.iter().map(|l| serde_json::json!([l.text, round(l.rect.x), round(l.rect.y), round(l.rect.width), round(l.rect.height)])).collect()).to_string();
    c.execute("INSERT OR REPLACE INTO pdftext.ocr_lines (sha256, page, lines) VALUES (?1, ?2, ?3)", params![sha256, page, json]).map_err(err)?;
    Ok(())
}

/// 存下的一页识别出的行；没存过是 None
pub fn lines(c: &Connection, sha256: &str, page: u32) -> Result<Option<Vec<LineBox>>, String> {
    if !ready(c) {
        return Ok(None);
    }
    let json: Option<String> = c.query_row("SELECT lines FROM pdftext.ocr_lines WHERE sha256 = ?1 AND page = ?2", params![sha256, page], |r| r.get(0)).optional().map_err(err)?;
    let Some(json) = json else { return Ok(None) };
    let rows: Vec<(String, f64, f64, f64, f64)> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    Ok(Some(rows.into_iter().map(|(text, x, y, width, height)| LineBox { text, rect: engine_pdf::edit::Rect { x, y, width, height } }).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3.0.0：旧版本（1）的 pdf-text.db 打开时四张表整个清掉，换成新版本
    #[test]
    fn an_older_store_is_emptied_on_attach() {
        let dir = crate::db::tests::temp_dir("pdftext-reset");
        let path = dir.join("pdf-text.db");
        let c = Connection::open_in_memory().unwrap();
        attach(&c, &path).unwrap();
        c.execute_batch(
            "INSERT INTO pdftext.files (sha256, pages, status, engine, updated_at) VALUES ('s', 1, 'done', '1', 't');
             INSERT INTO pdftext.pages (sha256, page, source, text) VALUES ('s', 1, 'text', '旧的字');
             INSERT INTO pdftext.outlines (sha256, items) VALUES ('s', '[]');
             INSERT INTO pdftext.ocr_lines (sha256, page, lines) VALUES ('s', 1, '[]');
             PRAGMA pdftext.user_version = 1;",
        )
        .unwrap();
        attach(&c, &path).unwrap();
        for t in ["files", "pages", "outlines", "ocr_lines"] {
            let n: i64 = c.query_row(&format!("SELECT COUNT(*) FROM pdftext.{t}"), [], |r| r.get(0)).unwrap();
            assert_eq!(n, 0, "{t}");
        }
        let v: i64 = c.query_row("PRAGMA pdftext.user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, VERSION);
    }
}
