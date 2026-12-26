//! 文献入库：落库（建条目、补字段、挂附件）和写库前的准备。

use std::path::Path;
use std::sync::atomic::Ordering;

use rusqlite::{Connection, OptionalExtension, params};

use crate::common::{Tx, err};
use crate::edit;
use crate::metadata::Db as _;
use crate::search::DocRef;
use crate::text;

use super::merge::merge_into;
use super::super::attachments::{Attach, Ready};
use super::{COMPLETING, DONE, Found, Job, Guard, Next, save, iso, best_title, year_of, attach_to, join, known};

/// 这一步要挂的附件：PDF 在锁外复制，题录附件在写库时准备；放好的文件留到事务成功
pub struct WriteFiles<'a> {
    attach: Attach<'a>,
    pdf: Option<crate::originals::Staged>,
    ready: Vec<Ready>,
}

/// 写库前、库锁外面做的：备份（一次打开一次），PDF 先复制进 `Library/`（最大 200 MB，不占着库锁复制）。
/// 回头补的（已经入了库）只并字段、不再挂附件
pub fn before_write<'a>(g: &Guard<'a>, j: &Job, home: &'a Path) -> Result<WriteFiles<'a>, String> {
    ensure_backup(g)?;
    let data = &g.state.paths.root;
    let studio = g.with(|c| Ok(crate::studio::resolve(c, data)))?;
    let pdf = match (j.kind.as_str(), &j.sha256, j.item_id) {
        ("pdf", Some(sha), None) => Some(crate::originals::stage(&studio, &j.path(), sha)?),
        _ => None,
    };
    let base = j.found.record_path.as_deref().and_then(|p| Path::new(p).parent()).map(Path::to_path_buf);
    Ok(WriteFiles { attach: Attach { home, data, base, studio, placed: Vec::new() }, pdf, ready: Vec::new() })
}

pub fn pdf_ext(j: &Job) -> String {
    crate::store::ext_for(Some(&j.label), Some("application/pdf"))
}

/// 写库的一步（一个事务）。没成：条目号、`wrote`、题录字段退回原样，这一步放进 `Library/` 的文件撤掉
pub fn write_tx<T>(g: &Guard, j: &mut Job, put: &mut WriteFiles, f: impl FnOnce(&Connection, &mut Job, &mut WriteFiles) -> Result<T, String>) -> Result<T, String> {
    let before = (j.item_id, j.found.wrote, j.found.record.clone());
    let r = g.with(|c| {
        let r = (|| {
            let tx = Tx::begin(c)?;
            if !j.found.wrote && let Some(record) = &mut j.found.record {
                put.ready = put.attach.stage(&tx, &mut record.fields).0;
            }
            let out = f(&tx, j, put)?;
            tx.commit()?;
            Ok(out)
        })();
        if r.is_err() {
            put.attach.undo();
        }
        r
    });
    if r.is_err() {
        (j.item_id, j.found.wrote, j.found.record) = before;
    }
    r
}

pub fn drop_staged(j: &Job) {
    if let Some(s) = &j.staged {
        let _ = std::fs::remove_file(s);
    }
}

pub fn after_write(g: &Guard, j: &Job, refs: &[DocRef]) {
    let _ = g.with(|c| {
        if let Err(e) = crate::search::update(c, refs) {
            eprintln!("更新搜索索引失败：{e}");
        }
        // 并进已有条目时题名、作者可能补上了：原件跟着改名
        crate::originals::sync(c, &crate::studio::resolve(c, &g.state.paths.root), &crate::originals::items_of(c, refs));
        Ok(())
    });
    drop_staged(j);
}

/// 一次打开只在第一次写库前备一份（`before-intake`，自己留几份，不挤掉「导入前」的）。另开一个连接 `VACUUM INTO`，不拿库锁；
/// 备成了才记下（没备成的下次再备）
pub fn ensure_backup(g: &Guard) -> Result<(), String> {
    let rt = &g.state.intake;
    if rt.backed.load(Ordering::SeqCst) {
        return Ok(());
    }
    let p = &g.state.paths;
    crate::backup::snapshot_file(&p.library_db, &p.backups, crate::backup::BEFORE_INTAKE)?;
    crate::backup::prune_safety(&p.backups, crate::backup::KEEP_SAFETY)?;
    rt.backed.store(true, Ordering::SeqCst);
    Ok(())
}


/// 题名（归一）+ 年份撞上的已有条目
pub fn title_dups(c: &Connection, title: &str, year: Option<i64>) -> Result<Vec<i64>, String> {
    let Some(y) = year else { return Ok(Vec::new()) };
    let norm = text::title_norm(title);
    if norm.is_empty() {
        return Ok(Vec::new());
    }
    let mut st = c.prepare("SELECT id FROM items WHERE deleted_at IS NULL AND title_norm = ?1 AND year = ?2 ORDER BY id LIMIT 5").map_err(err)?;
    st.query_map(params![norm, y], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 题名年份能拿来比的（站主写的、查到的、记录、模型、PDF 属性；不拿文件名）
pub fn dup_key(f: &Found) -> Option<(String, Option<i64>)> {
    best_title(f).map(|t| (t, year_of(f)))
}

/// write：建条目或补已有的、挂附件；断网时先入库、回头补
pub fn write(g: &Guard, j: &mut Job, now: i64, home: &Path) -> Result<bool, String> {
    let stamp = iso(now);
    let merge_to = j.found.answer.as_deref().and_then(|a| a.strip_prefix("merge:")).and_then(|x| x.parse::<i64>().ok());
    if j.item_id.is_none() && merge_to.is_none() {
        // 查到 DOI 以后：同一个标识（或网址）的已在
        if let Some(item) = g.with(|c| known(c, j, &j.found.declined))? {
            return attach_to(g, j, item, &stamp, home);
        }
        // 题名年份的重复：站主在重复的卡上答过（另起一条）才不比；答的是花钱的卡（读 / 不读）照样比
        if j.found.answer.as_deref() != Some("new")
            && let Some((t, y)) = dup_key(&j.found)
        {
            let dups = g.with(|c| title_dups(c, &t, y))?;
            if !dups.is_empty() {
                j.found.dup = dups;
                g.with(|c| save(c, j, &Next::ask("duplicate", "write"), &stamp))?;
                return Ok(false);
            }
        }
    }
    if let Some(item) = merge_to {
        if g.with(|c| alive(c, item))? {
            return attach_to(g, j, item, &stamp, home);
        }
        // 要并进的那条在站主答之前进了回收站、删了：重比一遍，还有撞上的再问，没有就另起一条（先入了库的写自己那条）
        j.found.answer = None;
        if j.item_id.is_none()
            && let Some((t, y)) = dup_key(&j.found)
        {
            let dups = g.with(|c| title_dups(c, &t, y))?;
            if !dups.is_empty() {
                j.found.dup = dups;
                g.with(|c| save(c, j, &Next::ask("duplicate", "write"), &stamp))?;
                return Ok(false);
            }
        }
    }
    // 一个题名都没有：用文件名（或标识）。只写进条目（来源 `file`，查到的、模型读的换得掉），不记进 `found`：
    // 回头补时不拿文件名当题名去 Crossref 搜，也还算缺题名（还能读第一页）
    let fallback = best_title(&j.found).is_none().then(|| j.stem());
    let mut put = before_write(g, j, home)?;
    let offline = j.found.offline;
    let refs = write_tx(g, j, &mut put, |c, j, put| {
        // 联网、复制文件的时候别处可能加了同一篇：还没入库的并进去，先入了库的问站主（有几条一次问完）
        let mut skip: Vec<i64> = j.item_id.iter().chain(&j.found.declined).copied().collect();
        let mut same = Vec::new();
        while let Some(other) = known(c, j, &skip)? {
            if j.item_id.is_none() {
                return join(c, j, put, other, &stamp);
            }
            skip.push(other);
            same.push(other);
        }
        for ids in &j.found.unverified {
            let candidate = Found { doi: ids.doi.clone(), arxiv: ids.arxiv.clone(), isbn: ids.isbn.clone(), ..Default::default() };
            if let Some(other) = super::by_ids(c, &candidate, &skip)? {
                skip.push(other);
                same.push(other);
            }
        }
        if !same.is_empty() {
            j.found.dup = same;
            save(c, j, &Next::ask("duplicate", "write"), &stamp)?;
            return Ok(Vec::new());
        }
        let (item, fresh) = match j.item_id {
            Some(i) if c.query_row("SELECT 1 FROM items WHERE id = ?1", [i], |_| Ok(())).optional().map_err(err)?.is_some() => (i, false),
            _ => {
                let meta = serde_json::json!({ "queue": j.uid, "via": j.kind, "raw": (j.kind == "record").then_some(&j.source) });
                (create(c, &j.kind, &j.found, &meta, &stamp)?, true)
            }
        };
        let mut refs = merge_into(c, item, &j.found, false, fallback.as_deref())?;
        refs.extend(attach_files(c, j, item, put)?);
        if fresh {
            add_tags(c, item, &j.found.tags)?;
        }
        if let Some(oa) = &j.found.openalex {
            crate::metadata::openalex::save(c, item, oa, &stamp)?;
        }
        refs.push(DocRef::item(item));
        // 事务里先记上（`save` 写的就是它）；没成 `write_tx` 退回原样
        j.item_id = Some(item);
        j.found.wrote = true;
        let next = if offline { Next { next_try: next_try_of(c, j.id)?, ..Next::go(COMPLETING, "lookup") } } else { Next::go(DONE, "done") };
        save(c, j, &next, &stamp)?;
        Ok(refs)
    })?;
    after_write(g, j, &refs);
    Ok(true)
}

pub fn next_try_of(c: &Connection, id: i64) -> Result<Option<String>, String> {
    c.query_row("SELECT next_try FROM import_queue WHERE id = ?1", [id], |r| r.get(0)).map_err(err)
}

/// 建一条空的（类型照最可信的来源），来源记「入库」；`meta` 记怎么进来的（队列的哪一行，或哪件工具、谁加的）
pub fn create(c: &Connection, kind: &str, f: &Found, meta: &serde_json::Value, stamp: &str) -> Result<i64, String> {
    let ty = [f.record.as_ref(), f.lookup.as_ref(), f.model.as_ref(), f.file.as_ref()]
        .into_iter()
        .flatten()
        .map(|g| g.item_type.as_str())
        .find(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or(match kind {
            "isbn" => "book",
            "arxiv" => "preprint",
            "url" => "webpage",
            _ => "journalArticle",
        })
        .to_string();
    let id = edit::item_create(c, &ty, None)?;
    c.execute("UPDATE items SET source = 'intake', source_meta = ?2, updated_at = ?3 WHERE id = ?1", params![id, meta.to_string(), stamp]).map_err(err)?;
    Ok(id)
}

pub fn add_tags(c: &Connection, item: i64, tags: &[String]) -> Result<(), String> {
    for t in tags.iter().filter(|t| !t.trim().is_empty()) {
        edit::tags_add(c, &[edit::Target::item(item)], t)?;
    }
    Ok(())
}

/// 条目在、不在回收站
pub fn alive(c: &Connection, item: i64) -> Result<bool, String> {
    Ok(c.query_row("SELECT 1 FROM items WHERE id = ?1 AND deleted_at IS NULL", [item], |_| Ok(())).optional().map_err(err)?.is_some())
}

/// 准备好的附件挂在条目下、起名字放好（这条已经有同一份的不挂）
pub fn attach_files(c: &Connection, j: &Job, item: i64, put: &mut WriteFiles) -> Result<Vec<DocRef>, String> {
    if let Some(staged) = put.pdf.take() {
        let ext: Option<String> = c.query_row("SELECT ext FROM files WHERE sha256 = ?1", [&staged.sha256], |r| r.get(0)).optional().map_err(err)?;
        put.ready.push((staged, ext.unwrap_or_else(|| pdf_ext(j)), j.label.clone()));
    }
    let mut refs = Vec::new();
    for (staged, ext, name) in put.ready.drain(..) {
        let has: bool = c.query_row("SELECT EXISTS (SELECT 1 FROM attachments WHERE item_id = ?1 AND sha256 = ?2 AND deleted_at IS NULL)", params![item, staged.sha256], |r| r.get(0)).map_err(err)?;
        if has {
            continue;
        }
        let title = if j.kind == "pdf" { j.stem() } else { name.clone() };
        let (_, added, placed) = edit::attachment_add_stored(c, &put.attach.studio, Some(item), staged, &ext, &name, &title)?;
        put.attach.placed.push(placed);
        refs.extend(added);
    }
    Ok(refs)
}
