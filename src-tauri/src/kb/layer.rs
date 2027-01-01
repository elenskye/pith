//! 文献库 PDF、解析好的书、Studio 原件自动进入同一层。

use std::collections::BTreeSet;
use std::fs::{self, Metadata};
use std::io::{ErrorKind, Read};
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::{Connection, OptionalExtension, params};

use super::{Db, files, pdf, store::{self, Material}};
use crate::common::{Tx, err, new_uid};
use crate::studio::Studio;

pub fn home(c: &Connection) -> Result<i64, String> {
    if let Some(id) = c.query_row("SELECT id FROM knowledge_bases ORDER BY id LIMIT 1", [], |r| r.get(0)).optional().map_err(err)? {
        return Ok(id);
    }
    c.query_row(
        "INSERT INTO knowledge_bases (uid, name, created_at, updated_at) VALUES (?1, '原文', ?2, ?2) RETURNING id",
        params![new_uid()?, crate::text::now_iso()], |r| r.get(0),
    ).map_err(err)
}

pub fn book(c: &Connection, uid: &str, now: &str) -> Result<(), String> {
    if store::by_source(c, "concept_text", uid)?.is_some() {
        return Ok(());
    }
    let info = c.query_row("SELECT title, language, meta FROM concept_texts WHERE uid = ?1", [uid], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
    }).optional().map_err(err)?;
    let Some((title, language, meta)) = info else { return Ok(()) };
    let meta: serde_json::Value = serde_json::from_str(&meta).unwrap_or_default();
    let creator = meta.get("creators").or_else(|| meta.get("authors")).and_then(|v| v.get(0)).and_then(|v| v.as_str()).unwrap_or("");
    let language = match language.as_str() { "zh" => "中文", "en" => "英文", other => other };
    let sub = [creator, language, "带段落号"].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    store::material_add(c, &Material {
        kind: "full".into(), title: if title.trim().is_empty() { "（没有书名）".into() } else { title },
        sub, source_kind: Some("concept_text".into()), source_ref: Some(uid.into()), ..Default::default()
    }, now)?;
    Ok(())
}

/// 只接收 Sources 内的普通路径。监听器和初次扫描都跳过隐藏文件、资源目录和符号链接。
pub fn source_metadata(studio: &Studio, rel: &str) -> Option<Metadata> {
    if rel != "Sources" && !rel.starts_with("Sources/") {
        return None;
    }
    studio.abs(rel)?;
    let mut path = studio.root.clone();
    let mut meta = None;
    for part in rel.split('/') {
        if part.starts_with('.') {
            return None;
        }
        path.push(part);
        let m = fs::symlink_metadata(&path).ok()?;
        if m.is_symlink() || (m.is_dir() && part.ends_with(".assets")) {
            return None;
        }
        meta = Some(m);
    }
    meta
}

/// 启动或换库时全量同步。每份材料单独加锁、提交，文件读取和解析交给锁外的 Sources 扫描。
pub fn sync(db: &impl Db, studio: &Studio, cancel: &AtomicBool) -> Result<Vec<String>, String> {
    let (pdfs, books) = db.with(|c| {
        let mut st = c.prepare(&format!("SELECT attachment_id FROM ({}) x
            WHERE NOT EXISTS (SELECT 1 FROM kb_materials m WHERE m.source_kind = 'attachment'
              AND m.source_ref = CAST(x.attachment_id AS TEXT) AND EXISTS (SELECT 1 FROM passages WHERE material_id = m.id))", pdf::SOURCES)).map_err(err)?;
        let pdfs = st.query_map([], |r| r.get::<_, i64>(0)).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
        let mut st = c.prepare("SELECT uid FROM concept_texts t WHERE NOT EXISTS
            (SELECT 1 FROM kb_materials m WHERE m.source_kind = 'concept_text' AND m.source_ref = t.uid)").map_err(err)?;
        let books = st.query_map([], |r| r.get::<_, String>(0)).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
        Ok((pdfs, books))
    })?;
    // 每份写的时候才取，同 `sync_paths`
    let now = crate::text::now_iso;
    for id in pdfs {
        if cancel.load(Ordering::Relaxed) { return Ok(Vec::new()) }
        db.with(|c| {
            let tx = Tx::begin(c)?;
            if let Some(m) = pdf::ensure(&tx, id, &now())? && m.passages == 0 {
                super::passages::sync(&tx, m.id)?;
            }
            tx.commit()
        })?;
    }
    for uid in books {
        if cancel.load(Ordering::Relaxed) { return Ok(Vec::new()) }
        db.with(|c| {
            let tx = Tx::begin(c)?;
            book(&tx, &uid, &now())?;
            tx.commit()
        })?;
    }
    // Sources 里的本机 PDF：页文读完了、段落还不是从这份内容切的（切段失败过）：补切
    let cuts = db.with(|c| {
        if !crate::pdf::store::ready(c) {
            return Ok(Vec::new());
        }
        let mut st = c.prepare("SELECT m.id, k.sha256 FROM kb_files k
            JOIN kb_materials m ON m.source_kind = 'file' AND m.source_ref = CAST(k.id AS TEXT)
            JOIN pdftext.files t ON t.sha256 = k.sha256 AND t.status = 'done'
            WHERE k.format = 'pdf' AND (json_extract(k.meta, '$.cut') <> k.sha256
              OR (json_extract(k.meta, '$.cut') IS NULL AND NOT EXISTS (SELECT 1 FROM passages p WHERE p.material_id = m.id)))").map_err(err)?;
        st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)
    })?;
    for (id, sha) in cuts {
        if cancel.load(Ordering::Relaxed) { return Ok(Vec::new()) }
        db.with(|c| {
            let tx = Tx::begin(c)?;
            let current = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM kb_materials m JOIN kb_files k ON CAST(k.id AS TEXT) = m.source_ref
                 WHERE m.id = ?1 AND m.source_kind = 'file' AND k.format = 'pdf' AND k.sha256 = ?2)",
                params![id, sha], |r| r.get::<_, bool>(0),
            ).map_err(err)?;
            if !current {
                return Ok(());
            }
            files::pdf_blocks_now(&tx, id, &sha)?;
            tx.commit()
        })?;
    }
    db.with(|c| {
        let tx = Tx::begin(c)?;
        store::retire_blocked(&tx)?;
        tx.commit()
    })?;
    sync_paths(db, studio, &["Sources"], cancel)
}

/// 搜索快照放在这里（`web::search`）
const SEARCH_SNAPSHOTS: &str = "Sources/Web/search/";

/// 普通事件只遍历受影响的路径。目录事件也处理该目录下已消失的文件。
/// 交回没存进、一时读不了的路径，调用方过一会儿再来；文件本身坏的（格式读不出）只打印，等它再变
pub fn sync_paths(db: &impl Db, studio: &Studio, paths: &[&str], cancel: &AtomicBool) -> Result<Vec<String>, String> {
    let mut failed = Vec::new();
    let mut files = BTreeSet::new();
    // 名字要和磁盘上的一字不差（只改了大小写的旧名字不算在）
    let mut seen = std::collections::HashMap::new();
    for &rel in paths {
        let mut stack = if crate::sources::real_case(studio, rel, &mut seen) { vec![rel.to_string()] } else { Vec::new() };
        while let Some(rel) = stack.pop() {
            if cancel.load(Ordering::Relaxed) { return Ok(failed) }
            if let Some(m) = source_metadata(studio, &rel) {
                if m.is_dir() {
                    let path = studio.root.join(&rel);
                    let entries = match fs::read_dir(&path) {
                        Ok(entries) => entries,
                        Err(e) => {
                            eprintln!("读不了 {}：{e}", path.display());
                            if e.kind() != ErrorKind::NotFound { failed.push(rel); }
                            continue;
                        }
                    };
                    stack.extend(entries.filter_map(Result::ok).filter_map(|e| studio.rel(&e.path())));
                } else if m.is_file() {
                    files.insert(rel);
                }
            }
        }
        let known = db.with(|c| {
            let mut st = c.prepare("SELECT DISTINCT copy_path FROM kb_files WHERE copy_path = ?1 OR copy_path LIKE ?1 || '/%'").map_err(err)?;
            st.query_map([rel], |r| r.get::<_, String>(0)).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)
        })?;
        files.extend(known);
    }

    for rel in files {
        if cancel.load(Ordering::Relaxed) { break }
        // 每份写的时候才取：扫一遍要好一阵，用开头那一刻的，中途列过清单的（`pith_library_list`）增量里就漏了它
        let now = crate::text::now_iso;
        let Some(path) = studio.abs(&rel) else { continue };
        let meta = source_metadata(studio, &rel).filter(|m| m.is_file() && crate::sources::real_case(studio, &rel, &mut seen));
        let web = db.with(|c| c.query_row("SELECT id FROM web_pages WHERE path = ?1 ORDER BY id LIMIT 1", [&rel], |r| r.get::<_, i64>(0)).optional().map_err(err))?;
        if let Some(page) = web {
            if meta.is_some() {
                db.with(|c| {
                    let tx = Tx::begin(c)?;
                    store::plant_web(&tx, page, &now())?;
                    tx.commit()
                })?;
            }
            continue;
        }
        // 搜索快照只跟着网页记录进原文层：恢复了更早的库、记录没了的，文件留在磁盘上，不当本机文件收
        if rel.starts_with(SEARCH_SNAPSHOTS) {
            continue;
        }
        let old = db.with(|c| files::at_path(c, &path.to_string_lossy(), &rel))?;
        let Some(meta) = meta else {
            if let Some(old) = old {
                db.with(|c| {
                    c.execute("UPDATE kb_files SET updated_at = CASE WHEN missing_at IS NULL THEN ?2 ELSE updated_at END, missing_at = COALESCE(missing_at, ?2) WHERE id = ?1", params![old.id, now()]).map_err(err)?;
                    Ok(())
                })?;
            }
            continue;
        };
        if files::Format::of(&rel).is_none() {
            continue;
        }
        let modified = meta.modified().ok().map(files::iso);
        let owned = old.as_ref().filter(|f| f.path == path.to_string_lossy() && f.copy_path.as_deref() == Some(&rel));
        if paths == ["Sources"] && let Some(f) = owned.filter(|f| f.missing_at.is_none() && f.bytes == meta.len() as i64 && f.modified == modified) {
            if f.format == "pdf" {
                db.with(|c| crate::pdf::store::missing_back(c, &f.sha256))?;
            }
            continue;
        }
        match files::read(&path, owned.map(|f| f.sha256.as_str())) {
            Ok(parsed) => {
                if cancel.load(Ordering::Relaxed) { break }
                let saved = db.with(|c| {
                    if let Some(r) = parsed {
                        if let Err(e) = save(c, studio, &r, &rel, old.as_ref(), &now()) {
                            eprintln!("原文「{rel}」存不进：{e}");
                            return Ok(false);
                        }
                    } else if let Some(f) = owned {
                        c.execute("UPDATE kb_files SET updated_at = CASE WHEN missing_at IS NULL THEN updated_at ELSE ?3 END, missing_at = NULL, modified = ?2 WHERE id = ?1", params![f.id, modified, now()]).map_err(err)?;
                        if f.format == "pdf" {
                            crate::pdf::store::missing_back(c, &f.sha256)?;
                        }
                    }
                    Ok(true)
                })?;
                if !saved { failed.push(rel); }
            }
            Err(e) => {
                eprintln!("原文「{rel}」读取失败：{e}");
                // 字节都读不出的才值得再来
                if fs::File::open(&path).and_then(|mut file| file.read(&mut [0])).is_err_and(|e| e.kind() != ErrorKind::NotFound) {
                    failed.push(rel);
                }
            }
        }
    }
    Ok(failed)
}

/// 存一份读好的文件：一个事务；提交了才删换下来的旧图，没提交删这一轮新写的
fn save(c: &Connection, studio: &Studio, r: &files::Read, rel: &str, old: Option<&files::FileRow>, now: &str) -> Result<(), String> {
    let tx = Tx::begin(c)?;
    let (_, swap) = files::plant(&tx, studio, r, rel, old, now)?;
    match tx.commit() {
        Ok(()) => {
            swap.done(studio);
            Ok(())
        }
        Err(e) => {
            // commit 出错时，事务先撤回，再清这一轮新写的图。
            swap.undo(studio);
            Err(e)
        }
    }
}
