//! 文献入库：后台一步的调度和识别文件。

use rusqlite::{Connection, OptionalExtension};

use crate::AppState;
use crate::common::err;
use crate::edit::CreatorInput;
use crate::metadata::Db as _;
use crate::metadata::net::{self, Pacer};

use super::{arxiv_id, ids_in, ids_of_url, iso, job_of, save, text_secs, Ids, Got, Job, Next, Guard, Deps, JOB_COLUMNS, PAGE_CHARS, MAX_BYTES, QUEUED, READING, DONE, FAILED, alive, dedup, embedded, lookup, search, model, write};

// ---------------- 后台的一步 ----------------

/// 下一行能做的：在认、在补，`next_try` 到了的；在等再试的跳过，但「写」不等（断网时先入库，入了库再等）
pub fn next_job(c: &Connection, now: &str) -> Result<Option<Job>, String> {
    c.query_row(
        &format!("SELECT {JOB_COLUMNS} FROM import_queue WHERE status IN ('queued', 'reading', 'completing') AND (next_try IS NULL OR next_try <= ?1 OR step = 'write') ORDER BY id LIMIT 1"),
        [now],
        job_of,
    )
    .optional()
    .map_err(err)
}

/// 下一次 `next_try`（没有在等的是 None）：线程睡到那时
pub fn next_wake(c: &Connection) -> Result<Option<i64>, String> {
    let t: Option<String> = c.query_row("SELECT MIN(next_try) FROM import_queue WHERE status = 'completing' AND next_try IS NOT NULL", [], |r| r.get(0)).map_err(err)?;
    Ok(t.map(|t| text_secs(&t)))
}

/// 做一步：取下一行能做的，做它的这一步。没有能做的交回 Ok(None)；做了交回（那一行的 uid, 库里的条目变了没有）。
/// 这一步 panic 了（畸形的 PDF 让读 PDF 的库崩了）：这一行记失败，队列接着走
pub fn step(state: &AppState, deps: &Deps, pacer: &mut Pacer) -> Result<Option<(String, bool)>, String> {
    let g = Guard::new(state);
    let now = (deps.now)();
    let Some(mut j) = g.with(|c| next_job(c, &iso(now)))? else { return Ok(None) };
    let uid = j.uid.clone();
    let at = step_name(&j.step);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_step(&g, deps, pacer, &mut j, now)))
        .unwrap_or_else(|_| Err(if at == "recognize" { UNREADABLE.to_string() } else { "这一步没做成。".to_string() }));
    match r {
        Ok(changed) => Ok(Some((uid, changed))),
        Err(e) => {
            g.with(|c| save(c, &j, &Next { status: FAILED, step: step_name(&j.step), reason: None, error: Some(e.clone()), next_try: None }, &iso(now)))?;
            Ok(Some((uid, false)))
        }
    }
}

pub const UNREADABLE: &str = "读不了这个文件。";
/// 认一个文件最多开始几次（崩了、卡死了重开 App 又从这一步来）
pub const MAX_RECOGNIZE: i64 = 3;

/// 存着的步名 → 'static（认不得的从头来）
pub fn step_name(s: &str) -> &'static str {
    match s {
        "dedup" => "dedup",
        "lookup" => "lookup",
        "search" => "search",
        "model" => "model",
        "write" => "write",
        "done" => "done",
        _ => "recognize",
    }
}

/// 这一步：交回库里的条目变了没有
pub fn run_step(g: &Guard, deps: &Deps, pacer: &mut Pacer, j: &mut Job, now: i64) -> Result<bool, String> {
    let stamp = iso(now);
    if j.status == QUEUED {
        j.status = READING.into();
        g.with(|c| save(c, j, &Next::go(READING, step_name(&j.step)), &stamp))?;
    }
    // 入过库、回头补的：条目已经被删了（清空回收站时 item_id 变空）或进了回收站，就到这里，不再补、更不再建一条
    if j.found.wrote && ["lookup", "search", "model", "write"].contains(&step_name(&j.step)) {
        let live = match j.item_id {
            Some(i) => g.with(|c| alive(c, i))?,
            None => false,
        };
        if !live {
            j.found.offline = false;
            g.with(|c| save(c, j, &Next::go(DONE, "done"), &stamp))?;
            return Ok(false);
        }
    }
    match step_name(&j.step) {
        "recognize" => {
            // 开始前先记一次：读这个文件让 App 崩了、卡死了，重开以后不会一直在这一行上转
            if j.attempts >= MAX_RECOGNIZE {
                return Err(UNREADABLE.into());
            }
            j.attempts += 1;
            g.with(|c| save(c, j, &Next::go(READING, "recognize"), &stamp))?;
            recognize(deps, j)?;
            j.attempts = 0;
            g.with(|c| save(c, j, &Next::go(READING, "dedup"), &stamp))?;
            Ok(false)
        }
        "dedup" => dedup(g, j, &stamp, deps.home),
        "lookup" => lookup(g, deps, pacer, j, now),
        "search" => search(g, deps, pacer, j, now),
        "model" => model(g, deps, j, now),
        "write" => write(g, j, now, deps.home),
        _ => {
            g.with(|c| save(c, j, &Next::go(DONE, "done"), &stamp))?;
            Ok(false)
        }
    }
}

/// recognize：PDF 算 sha256、读属性和前两页、认标识；记录、标识的行这一步没什么要做
pub fn recognize(deps: &Deps, j: &mut Job) -> Result<(), String> {
    match j.kind.as_str() {
        "pdf" => {
            let path = j.path();
            let meta = std::fs::metadata(&path).map_err(|_| "找不到这个文件了。".to_string())?;
            if meta.len() > MAX_BYTES {
                return Err("文件超过 200 MB，没收。".into());
            }
            let (sha, _) = zotero_import::util::hash_file(&path).map_err(|e| format!("读不了这个文件：{e}"))?;
            j.sha256 = Some(sha);
            let doc = engine_pdf::Document::open(&path).map_err(|e| match e {
                engine_pdf::Error::Locked | engine_pdf::Error::WrongPassword => "PDF 加了打开密码，读不了。".to_string(),
                e => format!("打不开这个 PDF：{e}"),
            })?;
            let info = doc.info();
            drop(doc);
            let page = (deps.read_pages)(&path);
            // 文件名、PDF 属性里的信得过；前两页的字里的只当候选（脚注、参考文献里引的别人的也长这样）
            let mut hay = vec![j.label.clone()];
            hay.extend(info.title.clone());
            hay.extend(info.subject.clone());
            hay.extend(info.keywords.clone());
            let (doi, arxiv, isbn) = ids_in(&hay.join("\n"));
            j.found.doi = j.found.doi.take().or(doi);
            j.found.arxiv = j.found.arxiv.take().or(arxiv).or_else(|| arxiv_id(&j.stem()));
            j.found.isbn = j.found.isbn.take().or(isbn);
            let (doi, arxiv, isbn) = ids_in(&page);
            j.found.page_ids = Ids { doi, arxiv, isbn };
            // PDF 自带的题录：XMP 里没有的看文档信息
            let mut raw = (deps.read_embedded)(&path);
            if raw.title.is_none() {
                raw.title = info.title.clone().map(|t| (t, embedded::From::Info));
            }
            if raw.creators.is_empty() {
                raw.creators = info.author.iter().flat_map(|a| a.split([';', '；', '、'])).map(|a| (a.to_string(), embedded::From::Info)).collect();
            }
            let (file, hint) = embedded::clean(raw, &j.stem());
            j.found.file = Some(file);
            j.found.embedded = hint;
            j.found.page = page.chars().take(PAGE_CHARS).collect();
        }
        "url" => {
            let (doi, arxiv) = ids_of_url(&j.source);
            j.found.doi = j.found.doi.take().or(doi);
            j.found.arxiv = j.found.arxiv.take().or(arxiv);
            let mut file = Got { item_type: "webpage".into(), ..Default::default() };
            file.fields.insert("url".into(), j.source.clone());
            j.found.file = Some(file);
        }
        _ => {}
    }
    Ok(())
}

pub fn creator_of(name: &str) -> CreatorInput {
    let f = net::split_name(name);
    CreatorInput { role: "author".into(), family: f.family, given: f.given, literal: f.literal }
}

