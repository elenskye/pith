//! 文献入库：查重（同一份文件、同一个标识）。

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::common::err;
use crate::metadata::{Db as _, net};
use crate::search::DocRef;

use super::merge::merge_into;
use super::{arxiv_versioned, id_of, Found, Job, Guard, Next, save, SKIPPED, COMPLETING, DONE, before_write, write_tx, after_write, attach_files, drop_staged, WriteFiles};

/// ISBN-13（978 开头的）的 10 位写法
pub fn isbn10_of(isbn13: &str) -> Option<String> {
    let core = isbn13.strip_prefix("978").filter(|_| isbn13.len() == 13)?.get(..9)?;
    let sum: u32 = core.bytes().enumerate().map(|(i, b)| (b - b'0') as u32 * (10 - i as u32)).sum();
    let check = (11 - sum % 11) % 11;
    Some(format!("{core}{}", if check == 10 { "X".to_string() } else { check.to_string() }))
}

/// 这个字段写明的本条自己的 arXiv 号：提到别的论文的（「Related work: arXiv:…」）、别的网站的网址不算
pub fn arxiv_of(field: &str, value: &str) -> Option<String> {
    let line = match field {
        "archiveID" if !value.contains("://") => value.trim(),
        "extra" => value.lines().map(str::trim).find(|l| l.get(..6).is_some_and(|p| p.eq_ignore_ascii_case("arxiv:")))?,
        _ => return id_of(value.trim()).filter(|(k, _)| *k == "arxiv").map(|(_, a)| a),
    };
    arxiv_head(line).map(net::arxiv_base)
}

/// 一行开头的 arXiv 号，留着版本号。「arXiv: 2101.00001v3 [cs.CL]」：号后面隔开写的不看
pub fn arxiv_head(line: &str) -> Option<&str> {
    let line = line.trim();
    let id = line.get(..5).filter(|p| p.eq_ignore_ascii_case("arxiv")).map_or(line, |_| line[5..].trim_start_matches([':', ' ']));
    arxiv_versioned(id.split(|c: char| c.is_whitespace() || ",;([".contains(c)).next()?)
}

/// 同一个标识的条目已在库里（不在回收站）。只比信得过的标识（前两页里认到、没核过的不比）；`skip` 里的不算
pub fn by_ids(c: &Connection, f: &Found, skip: &[i64]) -> Result<Option<i64>, String> {
    if let Some(d) = &f.doi
        && let Some(i) = crate::import::intake::identify::item_by_doi(c, d, skip)?
    {
        return Ok(Some(i));
    }
    if let Some(a) = &f.arxiv {
        if let Some(i) = crate::import::intake::identify::item_by_doi(c, &format!("10.48550/arXiv.{a}"), skip)? {
            return Ok(Some(i));
        }
        let mut st = c
            .prepare_cached(
                "SELECT f.item_id, f.field, f.value FROM item_fields f JOIN items i ON i.id = f.item_id
                 WHERE i.deleted_at IS NULL AND f.field IN ('archiveID', 'extra', 'url') AND lower(f.value) LIKE '%' || lower(?1) || '%' ORDER BY f.item_id",
            )
            .map_err(err)?;
        let rows = st.query_map([a], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).map_err(err)?;
        for row in rows {
            let (id, field, value) = row.map_err(err)?;
            if !skip.contains(&id) && arxiv_of(&field, &value).is_some_and(|x| x.eq_ignore_ascii_case(a)) {
                return Ok(Some(id));
            }
        }
    }
    if let Some(i) = &f.isbn {
        // 库里的 ISBN 照原样存（Zotero 导入的旧书常是 10 位），入库这边是 13 位：两种写法都比
        let ten = isbn10_of(i).unwrap_or_else(|| i.clone());
        let mut st = c.prepare_cached("SELECT id FROM items WHERE deleted_at IS NULL AND isbn IN (?1, ?2)
            AND item_type NOT IN ('bookSection','conferencePaper','dictionaryEntry','encyclopediaArticle') ORDER BY id").map_err(err)?;
        let ids: Vec<i64> = st.query_map(params![i, ten], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
        return Ok(ids.into_iter().find(|i| !skip.contains(i)));
    }
    Ok(None)
}

/// 比网址用的写法：不分 http 和 https，去掉 `#…`、默认端口和路径末尾的 `/`（查询参数照原样）
pub fn url_key(u: &str) -> Option<String> {
    let u = engine_web::check_url(u).ok()?;
    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!("{}{port}{}?{}", u.host_str()?, u.path().trim_end_matches('/'), u.query().unwrap_or_default()))
}

/// 同网址的条目已在库里（不在回收站）；`skip` 里的不算
pub fn by_url(c: &Connection, keys: &[String], skip: &[i64]) -> Result<Option<i64>, String> {
    if keys.is_empty() {
        return Ok(None);
    }
    let mut st = c.prepare_cached("SELECT f.item_id, f.value FROM item_fields f JOIN items i ON i.id = f.item_id WHERE i.deleted_at IS NULL AND f.field = 'url' ORDER BY f.item_id").map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
    for row in rows {
        let (id, url) = row.map_err(err)?;
        if !skip.contains(&id) && url_key(&url).is_some_and(|k| keys.contains(&k)) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// 这一行要入的那一篇库里已有的条目：标识一样，或贴的网址一样
pub fn known(c: &Connection, j: &Job, skip: &[i64]) -> Result<Option<i64>, String> {
    if let Some(i) = by_ids(c, &j.found, skip)? {
        return Ok(Some(i));
    }
    let url = (j.kind == "url").then(|| url_key(&j.source)).flatten();
    by_url(c, url.as_slice(), skip)
}

/// dedup：同一份文件 → 跳过；同一个标识、同一个网址 → 附件挂上那条
pub fn dedup(g: &Guard, j: &mut Job, stamp: &str, home: &Path) -> Result<bool, String> {
    if let Some(sha) = j.sha256.clone() {
        let hit: Option<Option<i64>> = g.with(|c| {
            if let Some(att) = crate::kb::pdf::library_by_sha(c, &sha)? {
                return c.query_row("SELECT item_id FROM attachments WHERE id = ?1", [att], |r| r.get(0)).map(Some).map_err(err);
            }
            // 队列里前面同一份还在做、还没入库（入了库的看上面的附件；做完的、要你看的不算：条目可能删了，要你看的可能被收起）
            c.query_row(
                "SELECT item_id FROM import_queue WHERE sha256 = ?1 AND id < ?2 AND status IN ('queued', 'reading', 'completing') AND item_id IS NULL ORDER BY id LIMIT 1",
                params![sha, j.id],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()
            .map_err(err)
        })?;
        if let Some(item) = hit {
            j.item_id = item;
            g.with(|c| save(c, j, &Next { status: SKIPPED, step: "done", reason: Some("same_file"), error: None, next_try: None }, stamp))?;
            drop_staged(j);
            return Ok(false);
        }
    }
    if let Some(item) = g.with(|c| known(c, j, &[]))? {
        let changed = attach_to(g, j, item, stamp, home)?;
        return Ok(changed);
    }
    g.with(|c| save(c, j, &Next::go(COMPLETING, "lookup"), stamp))?;
    Ok(false)
}

/// 同一篇的条目已在：并进去，这一行做完
pub fn attach_to(g: &Guard, j: &mut Job, item: i64, stamp: &str, home: &Path) -> Result<bool, String> {
    let mut put = before_write(g, j, home)?;
    let refs = write_tx(g, j, &mut put, |c, j, put| join(c, j, put, item, stamp))?;
    after_write(g, j, &refs);
    Ok(true)
}

/// 并进 `item`（在写库的事务里）：附件挂上（已有同一份的不挂）、空的字段补上。断网时先入库的那一条也并过去（站主加的标签、笔记、字段跟着走）
pub fn join(c: &Connection, j: &mut Job, put: &mut WriteFiles, item: i64, stamp: &str) -> Result<Vec<DocRef>, String> {
    let mut refs = merge_into(c, item, &j.found, true, None)?;
    refs.extend(attach_files(c, j, item, put)?);
    if let Some(oa) = &j.found.openalex {
        crate::metadata::openalex::save(c, item, oa, stamp)?;
    }
    if let Some(own) = j.item_id.filter(|own| *own != item) {
        refs.extend(crate::edit::items_merge(c, item, &[own])?);
    }
    j.item_id = Some(item);
    j.found.wrote = true;
    save(c, j, &Next::go(DONE, "done"), stamp)?;
    Ok(refs)
}
