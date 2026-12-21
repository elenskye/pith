//! 导入后的逐类核对，以及未迁移的数据。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use rusqlite::Connection;
use serde_json::{Map, Value as J};
use zotero_import::{audit, util};
use zotero_import::model::ZoteroLibrary;

use super::{Copied, Key, key_of, rewrite_keys};
use crate::common::err;
use crate::import::Count;
use crate::studio::Studio;
use crate::text::iso_to_zotero_time as back;

/// 核对时有意排除的（报告里单独列出）
#[derive(Default)]
pub(super) struct Skip {
    pub(super) annotations: HashSet<String>,
    /// (记录 key, 集合 key)
    pub(super) memberships: HashSet<(String, String)>,
}

pub(super) const CATEGORIES: &[(&str, &str)] = &[
    ("records", "条目（全部类型）"),
    ("fields", "字段值"),
    ("creators", "作者 / 编者"),
    ("tags", "标签关联"),
    ("collections", "集合"),
    ("collection_members", "集合成员"),
    ("item_relations", "条目关联"),
    ("collection_relations", "集合关联"),
    ("attachments", "附件记录"),
    ("files", "附件文件"),
    ("notes", "笔记"),
    ("annotations", "PDF 标注"),
    ("deleted_items", "回收站条目"),
    ("deleted_collections", "回收站集合"),
];

fn s(v: impl ToString) -> J {
    J::String(v.to_string())
}

fn os(v: Option<&str>) -> J {
    v.map(s).unwrap_or(J::Null)
}

fn oi(v: Option<i64>) -> J {
    v.map(s).unwrap_or(J::Null)
}

fn b01(v: bool) -> J {
    s(if v { 1 } else { 0 })
}

/// meta 里的值 → 与模型侧同样的写法（字符串原样、数字转字符串、布尔转 0 / 1）
fn mv(v: Option<&J>) -> J {
    match v {
        None | Some(J::Null) => J::Null,
        Some(J::String(x)) => J::String(x.clone()),
        Some(J::Bool(x)) => b01(*x),
        Some(other) => s(other),
    }
}

fn line(v: Vec<J>) -> String {
    J::Array(v).to_string()
}

pub(super) type Lines = HashMap<&'static str, Vec<String>>;

/// 读出的 Zotero 数据 → 规范化记录行
pub(super) fn model_lines(lib: &ZoteroLibrary, files: &HashMap<Key, Copied>, extras: &HashMap<Key, Vec<(String, Copied)>>, skip: &Skip) -> Lines {
    let mut m: Lines = HashMap::new();
    let mut push = |cat: &'static str, v: Vec<J>| m.entry(cat).or_default().push(line(v));
    for b in lib.all_bases().filter(|b| !(b.item_type == "annotation" && skip.annotations.contains(&b.key))) {
        let k = s(&b.key);
        push(
            "records",
            vec![
                k.clone(),
                s(&b.item_type),
                s(b.library_id),
                s(&b.date_added),
                s(&b.date_modified),
                s(&b.client_date_modified),
                s(b.version),
                b01(b.synced),
            ],
        );
        for (f, v) in &b.fields {
            push("fields", vec![k.clone(), s(f), s(v)]);
        }
        for c in &b.creators {
            let mode = if c.field_mode == 1 { 1 } else { 0 };
            push(
                "creators",
                vec![
                    k.clone(),
                    s(&c.creator_type),
                    s(c.first_name.as_deref().unwrap_or("")),
                    s(c.last_name.as_deref().unwrap_or("")),
                    s(mode),
                    s(c.order_index),
                ],
            );
        }
        for t in &b.tags {
            push("tags", vec![k.clone(), s(&t.name), s(if t.tag_type == 1 { 1 } else { 0 })]);
        }
        for c in b.collection_keys.iter().filter(|c| !skip.memberships.contains(&(b.key.clone(), (*c).clone()))) {
            push("collection_members", vec![k.clone(), s(c)]);
        }
        for r in &b.relations {
            push("item_relations", vec![k.clone(), s(&r.predicate), s(&r.object)]);
        }
        if let Some(d) = &b.deleted_at {
            push("deleted_items", vec![k.clone(), s(d)]);
        }
    }
    for c in &lib.collections {
        push(
            "collections",
            vec![
                s(&c.key),
                s(c.library_id),
                s(&c.name),
                os(c.parent_key.as_deref()),
                s(&c.client_date_modified),
                s(c.version),
                b01(c.synced),
            ],
        );
        for r in &c.relations {
            push("collection_relations", vec![s(&c.key), s(&r.predicate), s(&r.object)]);
        }
        if let Some(d) = &c.deleted_at {
            push("deleted_collections", vec![s(&c.key), s(d)]);
        }
    }
    for a in &lib.attachments {
        let k = key_of(&a.base);
        let sha = a.file.as_ref().filter(|f| f.exists).and_then(|f| f.sha256.as_deref());
        push(
            "attachments",
            vec![
                s(&a.base.key),
                os(a.parent_key.as_deref()),
                oi(a.link_mode_raw),
                os(a.content_type.as_deref()),
                os(a.charset.as_deref()),
                os(a.path.as_deref()),
                oi(a.sync_state),
                oi(a.storage_mod_time),
                os(a.storage_hash.as_deref()),
                oi(a.last_processed_modification_time),
                oi(a.last_read),
                os(a.note.as_deref()),
                os(sha),
            ],
        );
        if let Some(f) = files.get(&k) {
            push("files", vec![s(&a.base.key), s(""), s(&f.sha256), s(f.size)]);
        }
        for (rel, f) in extras.get(&k).into_iter().flatten() {
            push("files", vec![s(&a.base.key), s(rel), s(&f.sha256), s(f.size)]);
        }
    }
    for n in &lib.notes {
        push(
            "notes",
            vec![s(&n.base.key), os(n.parent_key.as_deref()), os(n.title.as_deref()), os(n.html.as_deref())],
        );
    }
    for a in lib.annotations.iter().filter(|a| !skip.annotations.contains(&a.base.key)) {
        push(
            "annotations",
            vec![
                s(&a.base.key),
                os(a.parent_key.as_deref()),
                s(a.annotation_type_raw),
                os(a.author_name.as_deref()),
                os(a.text.as_deref()),
                os(a.comment.as_deref()),
                os(a.color.as_deref()),
                os(a.page_label.as_deref()),
                os(a.sort_index.as_deref()),
                os(a.position.as_deref()),
                b01(a.is_external),
            ],
        );
    }
    m
}

fn meta_of(raw: Option<String>) -> Map<String, J> {
    raw.and_then(|r| serde_json::from_str::<J>(&r).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// 库里这次导入的记录 → 与 `model_lines` 同样格式的记录行（只读列与 source_meta，不看导入时的中间变量）
pub(super) fn stored_lines(c: &Connection, studio: &Studio, run: i64) -> Result<Lines, String> {
    let mut m: Lines = HashMap::new();
    let push = |m: &mut Lines, cat: &'static str, v: Vec<J>| m.entry(cat).or_default().push(line(v));
    let rows = |sql: &str, n: usize| -> Result<Vec<Vec<Option<String>>>, String> {
        let mut st = c.prepare(sql).map_err(err)?;
        st.query_map([run], |r| {
            (0..n)
                .map(|i| Ok(util::value_to_string(r.get::<_, rusqlite::types::Value>(i)?)))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)
    };
    let txt = |v: &Option<String>| os(v.as_deref());

    // id → key（父子关系换回 Zotero key）
    let mut item_key: HashMap<String, String> = HashMap::new();
    let mut note_key: HashMap<String, String> = HashMap::new();
    let mut att_key: HashMap<String, String> = HashMap::new();
    let mut coll_key: HashMap<String, String> = HashMap::new();

    let items = rows(
        "SELECT id, source_key, item_type, source_library, created_at, updated_at, deleted_at, source_meta FROM items WHERE import_run_id = ?1",
        8,
    )?;
    for r in &items {
        item_key.insert(r[0].clone().unwrap_or_default(), r[1].clone().unwrap_or_default());
    }
    let collections = rows(
        "SELECT id, source_key, name, parent_id, created_at, deleted_at, source_meta FROM collections WHERE import_run_id = ?1",
        7,
    )?;
    for r in &collections {
        coll_key.insert(r[0].clone().unwrap_or_default(), r[1].clone().unwrap_or_default());
    }
    let notes = rows(
        "SELECT id, source_key, item_id, title, html, created_at, updated_at, deleted_at, source_meta FROM notes WHERE import_run_id = ?1",
        9,
    )?;
    for r in &notes {
        note_key.insert(r[0].clone().unwrap_or_default(), r[1].clone().unwrap_or_default());
    }
    let atts = rows(
        "SELECT a.id, a.source_key, a.item_id, a.note_id, a.content_type, a.note, a.sha256, a.created_at, a.updated_at, a.deleted_at, a.source_meta, a.uid,
                f.size, f.ext, a.path
           FROM attachments a LEFT JOIN files f ON f.sha256 = a.sha256 WHERE a.import_run_id = ?1",
        15,
    )?;
    let mut uid_key: HashMap<String, String> = HashMap::new();
    for r in &atts {
        att_key.insert(r[0].clone().unwrap_or_default(), r[1].clone().unwrap_or_default());
        uid_key.insert(r[11].clone().unwrap_or_default(), r[1].clone().unwrap_or_default());
    }
    let anns = rows(
        "SELECT id, source_key, attachment_id, page_label, position, sort_key, text, comment, color, author_name, is_external, created_at, updated_at, deleted_at, source_meta
           FROM annotations WHERE import_run_id = ?1",
        15,
    )?;
    let lookup = |map: &HashMap<String, String>, id: &Option<String>| id.as_ref().and_then(|i| map.get(i)).cloned();

    // 所有类型共有的部分
    #[allow(clippy::too_many_arguments)]
    let common = |m: &mut Lines,
                  key: &Option<String>,
                  ty: &str,
                  lib: J,
                  created: &Option<String>,
                  updated: &Option<String>,
                  deleted: &Option<String>,
                  meta: &Map<String, J>,
                  regular: bool| {
        let k = txt(key);
        push(
            m,
            "records",
            vec![
                k.clone(),
                s(ty),
                lib,
                s(back(created.as_deref().unwrap_or(""))),
                s(back(updated.as_deref().unwrap_or(""))),
                mv(meta.get("clientDateModified")),
                mv(meta.get("version")),
                mv(meta.get("synced")),
            ],
        );
        if let Some(d) = deleted {
            push(m, "deleted_items", vec![k.clone(), s(back(d))]);
        }
        if !regular {
            for (f, v) in meta.get("fields").and_then(J::as_object).into_iter().flatten() {
                push(m, "fields", vec![k.clone(), s(f), mv(Some(v))]);
            }
            for r in meta.get("relations").and_then(J::as_array).into_iter().flatten() {
                push(m, "item_relations", vec![k.clone(), mv(r.get(0)), mv(r.get(1))]);
            }
            for cr in meta.get("creators").and_then(J::as_array).into_iter().flatten() {
                let name = |i: usize| s(cr.get(i).and_then(J::as_str).unwrap_or(""));
                let mode = if cr.get(3).and_then(J::as_i64) == Some(1) { 1 } else { 0 };
                push(m, "creators", vec![k.clone(), mv(cr.get(0)), name(1), name(2), s(mode), mv(cr.get(4))]);
            }
        }
    };

    for r in &items {
        let meta = meta_of(r[7].clone());
        common(&mut m, &r[1], r[2].as_deref().unwrap_or(""), txt(&r[3]), &r[4], &r[5], &r[6], &meta, true);
    }
    for r in &notes {
        let meta = meta_of(r[8].clone());
        common(&mut m, &r[1], "note", mv(meta.get("libraryID")), &r[5], &r[6], &r[7], &meta, false);
        let parent = lookup(&item_key, &r[2]).or_else(|| meta.get("orphanParentKey").and_then(J::as_str).map(String::from));
        let html = if meta.get("htmlMissing") == Some(&J::Bool(true)) {
            J::Null
        } else {
            s(rewrite_keys(r[4].as_deref().unwrap_or(""), |u| uid_key.get(u).cloned()))
        };
        push(&mut m, "notes", vec![txt(&r[1]), os(parent.as_deref()), txt(&r[3]), html]);
    }
    for r in &atts {
        let meta = meta_of(r[10].clone());
        common(&mut m, &r[1], "attachment", mv(meta.get("libraryID")), &r[7], &r[8], &r[9], &meta, false);
        let parent = lookup(&item_key, &r[2])
            .or_else(|| lookup(&note_key, &r[3]))
            .or_else(|| meta.get("orphanParentKey").and_then(J::as_str).map(String::from));
        push(
            &mut m,
            "attachments",
            vec![
                txt(&r[1]),
                os(parent.as_deref()),
                mv(meta.get("linkMode")),
                txt(&r[4]),
                mv(meta.get("charset")),
                mv(meta.get("path")),
                mv(meta.get("syncState")),
                mv(meta.get("storageModTime")),
                mv(meta.get("storageHash")),
                mv(meta.get("lastProcessedModificationTime")),
                mv(meta.get("lastRead")),
                txt(&r[5]),
                txt(&r[6]),
            ],
        );
        // 文件：看 Studio 里实际放好的文件大小（资源文件在主文件旁边）
        let on_disk = |p: Option<PathBuf>| -> J {
            match p.map(std::fs::metadata) {
                Some(Ok(md)) => s(md.len()),
                _ => s("Studio 里没有"),
            }
        };
        let main = r[14].as_deref().and_then(|p| studio.abs(p));
        if let (Some(sha), Some(_)) = (&r[6], &r[13]) {
            push(&mut m, "files", vec![txt(&r[1]), s(""), s(sha), on_disk(main.clone())]);
        }
        for ex in meta.get("extraFiles").and_then(J::as_array).into_iter().flatten() {
            let sha = ex.get(1).and_then(J::as_str).unwrap_or("");
            let rel = ex.get(0).and_then(J::as_str).unwrap_or("");
            let known: bool = c.query_row("SELECT EXISTS (SELECT 1 FROM files WHERE sha256 = ?1)", [sha], |x| x.get(0)).unwrap_or(false);
            let size = if known { on_disk(main.as_ref().and_then(|m| m.parent()).map(|d| d.join(rel))) } else { s("没有文件记录") };
            push(&mut m, "files", vec![txt(&r[1]), mv(ex.get(0)), s(sha), size]);
        }
    }
    for r in &anns {
        let meta = meta_of(r[14].clone());
        common(&mut m, &r[1], "annotation", mv(meta.get("libraryID")), &r[11], &r[12], &r[13], &meta, false);
        let flag = |k: &str| meta.get(k) == Some(&J::Bool(true));
        push(
            &mut m,
            "annotations",
            vec![
                txt(&r[1]),
                os(lookup(&att_key, &r[2]).as_deref()),
                mv(meta.get("annotationType")),
                txt(&r[9]),
                txt(&r[6]),
                txt(&r[7]),
                txt(&r[8]),
                txt(&r[3]),
                if flag("sortIndexMissing") { J::Null } else { txt(&r[5]) },
                if flag("positionMissing") { J::Null } else { txt(&r[4]) },
                s(r[10].as_deref().unwrap_or("0")),
            ],
        );
    }
    for r in &collections {
        let meta = meta_of(r[6].clone());
        let parent = lookup(&coll_key, &r[3]).or_else(|| meta.get("orphanParentKey").and_then(J::as_str).map(String::from));
        push(
            &mut m,
            "collections",
            vec![
                txt(&r[1]),
                mv(meta.get("libraryID")),
                txt(&r[2]),
                os(parent.as_deref()),
                s(back(r[4].as_deref().unwrap_or(""))),
                mv(meta.get("version")),
                mv(meta.get("synced")),
            ],
        );
        for rel in meta.get("relations").and_then(J::as_array).into_iter().flatten() {
            push(&mut m, "collection_relations", vec![txt(&r[1]), mv(rel.get(0)), mv(rel.get(1))]);
        }
        if let Some(d) = &r[5] {
            push(&mut m, "deleted_collections", vec![txt(&r[1]), s(back(d))]);
        }
    }

    // 关联表：字段、作者、标签、集合成员、条目关联
    for r in rows(
        "SELECT i.source_key, f.field, f.value FROM item_fields f JOIN items i ON i.id = f.item_id WHERE i.import_run_id = ?1",
        3,
    )? {
        push(&mut m, "fields", vec![txt(&r[0]), txt(&r[1]), txt(&r[2])]);
    }
    for r in rows(
        "SELECT i.source_key, c.role, c.given, c.family, c.literal, c.position FROM creators c JOIN items i ON i.id = c.item_id WHERE i.import_run_id = ?1",
        6,
    )? {
        let (mode, last) = match &r[4] {
            Some(lit) => (1, lit.clone()),
            None => (0, r[3].clone().unwrap_or_default()),
        };
        push(
            &mut m,
            "creators",
            vec![txt(&r[0]), txt(&r[1]), s(r[2].as_deref().unwrap_or("")), s(last), s(mode), txt(&r[5])],
        );
    }
    for r in rows(
        "SELECT i.source_key, i.predicate, i.object FROM (SELECT x.source_key, r.predicate, r.object, x.import_run_id FROM item_relations r JOIN items x ON x.id = r.item_id) i WHERE i.import_run_id = ?1",
        3,
    )? {
        push(&mut m, "item_relations", vec![txt(&r[0]), txt(&r[1]), txt(&r[2])]);
    }
    for (table, col, owner) in [
        ("item_tags", "item_id", "items"),
        ("note_tags", "note_id", "notes"),
        ("attachment_tags", "attachment_id", "attachments"),
        ("annotation_tags", "annotation_id", "annotations"),
    ] {
        let sql = format!(
            "SELECT o.source_key, t.name, x.kind FROM {table} x JOIN tags t ON t.id = x.tag_id JOIN {owner} o ON o.id = x.{col} WHERE o.import_run_id = ?1"
        );
        for r in rows(&sql, 3)? {
            push(
                &mut m,
                "tags",
                vec![txt(&r[0]), txt(&r[1]), s(if r[2].as_deref() == Some("automatic") { 1 } else { 0 })],
            );
        }
    }
    for (table, col, owner) in [
        ("collection_items", "item_id", "items"),
        ("collection_notes", "note_id", "notes"),
        ("collection_attachments", "attachment_id", "attachments"),
    ] {
        let sql = format!(
            "SELECT o.source_key, c.source_key FROM {table} x JOIN collections c ON c.id = x.collection_id JOIN {owner} o ON o.id = x.{col} WHERE o.import_run_id = ?1"
        );
        for r in rows(&sql, 2)? {
            push(&mut m, "collection_members", vec![txt(&r[0]), txt(&r[1])]);
        }
    }
    Ok(m)
}

/// 来源里有、按设计不迁移的数据（只列非零的）。
pub(super) fn not_migrated(a: &audit::Report) -> Vec<Count> {
    let label = |t: &str| match t {
        "fulltextItems" => Some("Zotero 全文索引（可从 PDF 重建）"),
        "savedSearches" => Some("保存的搜索"),
        "feeds" => Some("RSS 订阅源"),
        "items(feed 库)" => Some("RSS 订阅里的条目"),
        "syncedSettings" => Some("同步设置（含阅读位置）"),
        "publicationsItems" => Some("「我的出版物」标记"),
        "retractedItems" => Some("撤稿提示"),
        "customItemTypes" => Some("自定义条目类型"),
        "customFields" => Some("自定义字段"),
        _ => None,
    };
    let mut out: Vec<Count> = a
        .not_migrated
        .iter()
        .filter_map(|(t, n)| {
            Some(Count {
                label: label(t)?.into(),
                count: (*n)?,
            })
        })
        .filter(|c| c.count > 0)
        .collect();
    let cache: usize = a.files.cache_files.values().sum();
    if cache > 0 {
        out.push(Count {
            label: "附件目录里的 Zotero 缓存文件（全文缓存、阅读状态）".into(),
            count: cache as i64,
        });
    }
    if !a.storage_orphan_dirs.is_empty() {
        out.push(Count {
            label: "storage 里没有对应附件记录的目录".into(),
            count: a.storage_orphan_dirs.len() as i64,
        });
    }
    out
}
