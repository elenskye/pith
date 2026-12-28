//! 导图挂原文（3.2.0 第 8 期，`docs/decisions/map.md`「挂原文按画布」）：每张画布挂几本（文献库条目、`Sources/` 的网页和文件），
//! 写在画布的 `pith.sources`（脉上原文点的 key：`item:<条目 uid>`、`source:<材料 uid>`），顺序就是编号 1、2、3。
//! 选中主题时只在挂上的几本里按意思 + 按词找（本机向量，不调模型），段落和编号拉进主题的 `pith.refs`。

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::Connection;
use serde::Serialize;

use super::ojson::Json;
use crate::graph;
use crate::kb::Db;
use crate::kb::retrieve;
use crate::local::LocalModels;

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct Candidate {
    pub key: String,
    pub title: String,
    /// library / sources
    pub group: &'static str,
}

/// 挂着的 key → 现在那个点的 key。以前挂的快照后来并进了别的点、或者进了文献库，照它自己的编号认回来
fn now_of(mats: &BTreeMap<i64, graph::Material>, keys: &[String]) -> HashMap<String, String> {
    let want: BTreeSet<&str> = keys.iter().map(String::as_str).collect();
    let mut out = HashMap::new();
    for m in mats.values() {
        let own = m.own_key();
        if want.contains(own.as_str()) { out.entry(own).or_insert_with(|| m.key()); }
    }
    for m in mats.values() {
        let key = m.key();
        if want.contains(key.as_str()) { out.insert(key.clone(), key); }
    }
    out
}

/// 现在那个点的 key → 导图上写的那个（先认写得一模一样的）
fn written_as(now: &HashMap<String, String>) -> HashMap<String, String> {
    let mut pairs: Vec<_> = now.iter().collect();
    pairs.sort_by_key(|(old, new)| (old != new, old.as_str()));
    let mut out = HashMap::new();
    for (old, new) in pairs { out.entry(new.clone()).or_insert_with(|| old.clone()); }
    out
}

/// 能挂的：原文层里每个点一项（文献库条目一项，不管它有几份材料）
pub fn candidates(c: &Connection) -> Result<Vec<Candidate>, String> {
    let err = crate::common::err;
    let mut st = c.prepare(
        "SELECT m.id FROM kb_materials m
         LEFT JOIN web_pages w ON m.source_kind = 'web_page' AND w.id = CAST(m.source_ref AS INTEGER)
         LEFT JOIN kb_files f ON (m.source_kind = 'file' AND f.id = CAST(m.source_ref AS INTEGER))
                              OR (m.source_kind = 'concept_text' AND f.format = 'epub' AND json_extract(f.meta, '$.text') = m.source_ref)
         WHERE w.path GLOB 'Sources/*' OR (f.copy_path GLOB 'Sources/*' AND f.missing_at IS NULL)"
    ).map_err(err)?;
    let files: BTreeSet<i64> = st.query_map([], |r| r.get(0)).map_err(err)?
        .collect::<Result<_, _>>().map_err(err)?;
    let mut seen: BTreeMap<String, Candidate> = BTreeMap::new();
    for (id, m) in graph::materials(c)? {
        if m.item.is_none() && !files.contains(&id) {
            continue;
        }
        let key = m.key();
        let (title, group) = match &m.item {
            Some((_, _, t)) => (t.clone(), "library"),
            None => (m.title.clone(), "sources"),
        };
        seen.entry(key.clone())
            .or_insert(Candidate { key, title, group });
    }
    let mut out: Vec<Candidate> = seen.into_values().collect();
    out.sort_by(|a, b| a.group.cmp(b.group).then_with(|| a.title.cmp(&b.title)));
    Ok(out)
}

/// 挂着的原文的书名（key → 书名；不在原文层的用 key）
pub fn titles(c: &Connection, keys: &[String]) -> Result<Vec<(String, String)>, String> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let all = candidates(c)?;
    let now = now_of(&graph::materials(c)?, keys);
    Ok(keys
        .iter()
        .map(|k| {
            let title = all.iter().find(|c| &c.key == now.get(k).unwrap_or(k)).map_or_else(|| k.clone(), |c| c.title.clone());
            (k.clone(), title)
        })
        .collect())
}

/// 挂的这几本 → 它们的材料 id
pub(crate) fn scope(c: &Connection, keys: &[String]) -> Result<Vec<i64>, String> {
    Ok(scope_in(&graph::materials(c)?, keys))
}

/// 点开读的那一份排第一
fn scope_in(mats: &BTreeMap<i64, graph::Material>, keys: &[String]) -> Vec<i64> {
    let now: BTreeSet<String> = now_of(mats, keys).into_values().collect();
    let mut ids: Vec<i64> = mats.iter().filter(|(_, m)| now.contains(&m.key())).map(|(id, _)| *id).collect();
    ids.sort_by_key(|id| (!mats[id].is_reader(*id), *id));
    ids
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct Hit {
    /// 原文编号 `P12`
    pub passage: String,
    /// 属于挂着的哪一本（key）
    pub source: String,
    /// 书名
    pub title: String,
    /// 出处（段落号、页码）
    pub at: String,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Found {
    pub hits: Vec<Hit>,
    pub note: Option<String>,
}

/// 在挂上的几本里找
pub fn search(
    db: &impl Db,
    local: &LocalModels,
    keys: &[String],
    query: &str,
    limit: usize,
) -> Result<Found, String> {
    if keys.is_empty() {
        return Ok(Found {
            note: Some("这张导图没挂原文。".into()),
            ..Default::default()
        });
    }
    let mats = db.with(graph::materials)?;
    let ids = scope_in(&mats, keys);
    if ids.is_empty() {
        return Ok(Found {
            note: Some("挂上的原文还没进原文层。".into()),
            ..Default::default()
        });
    }
    let found = retrieve::search_in(db, local, query, limit.clamp(1, 30), Some(&ids))?;
    let written = written_as(&now_of(&mats, keys));
    let key_of = |material: i64| {
        mats.get(&material).map(|m| m.key()).map(|k| written.get(&k).cloned().unwrap_or(k)).unwrap_or_default()
    };
    let hits = found
        .hits
        .iter()
        .map(|h| Hit {
            passage: format!("P{}", h.passage.id),
            source: key_of(h.passage.material_id),
            title: retrieve::title_line(&h.source),
            at: retrieve::locator(&h.passage),
            text: h.passage.text.clone(),
        })
        .collect();
    Ok(Found {
        hits,
        note: found.note,
    })
}

/// 一张导图（content.json 的字）里每张画布、每个主题挂的原文编号（`pith.refs`），先根后子、去重；读不了的是空
pub fn topic_refs(content: &str) -> Vec<String> {
    let Ok(v) = Json::parse(content) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for sheet in v.as_arr().into_iter().flatten() {
        let Some(root) = sheet.get("rootTopic") else { continue };
        let mut topics = Vec::new();
        super::tree::walk(root, &mut topics);
        for r in topics.into_iter().flat_map(super::tree::refs) {
            if super::is_ref(&r) && !out.contains(&r) {
                out.push(r);
            }
        }
    }
    out
}

/// 原文编号 → 它属于的原文点（key，画布上挂着的照画布上的写法）；找不到的不在里面
pub fn refs(c: &Connection, handles: &[String], attached: &[String]) -> Result<HashMap<String, String>, String> {
    let set: BTreeSet<String> = handles
        .iter()
        .filter(|h| super::tree::is_ref(h))
        .cloned()
        .collect();
    let mats = graph::materials(c)?;
    let written = written_as(&now_of(&mats, attached));
    Ok(graph::cited_materials(c, &set)?
        .into_iter()
        .filter_map(|(h, m)| mats.get(&m).map(|m| m.key()).map(|k| (h, written.get(&k).cloned().unwrap_or(k))))
        .collect())
}

/// 画布上挂的几本
pub fn attached(sheet: &Json) -> Vec<String> {
    sheet
        .get("pith")
        .and_then(|p| p.get("sources"))
        .and_then(Json::as_arr)
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .map(str::to_string)
        .collect()
}

#[tauri::command(async)]
pub fn map_source_candidates(
    state: tauri::State<crate::AppState>,
) -> Result<Vec<Candidate>, String> {
    state.with_db(|c| candidates(c))
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct SourceAt {
    pub material: String,
    pub text: Option<String>,
    pub title: String,
    pub unit: Option<i64>,
    pub translation: Option<String>,
}

/// 书签可能代表一条文献的多份材料：先开解析好的书，再选有原文的材料。
#[tauri::command(async)]
pub fn map_source_where(state: tauri::State<crate::AppState>, key: String) -> Result<Option<SourceAt>, String> {
    state.with_db(|c| source_where(c, &key))
}

pub(super) fn source_where(c: &Connection, key: &str) -> Result<Option<SourceAt>, String> {
    let err = crate::common::err;
    let mut query = c.prepare(
        "SELECT m.uid, COALESCE(o.uid, t.uid),
                COALESCE(NULLIF(COALESCE(o.title, t.title), ''), NULLIF(i.title, ''), m.title),
                (SELECT MIN(p.unit) FROM concept_paragraphs p WHERE p.text_id = COALESCE(o.id, t.id) AND p.role = 'body'),
                CASE WHEN o.id IS NOT NULL THEN t.uid END,
                CASE WHEN t.uid IS NOT NULL THEN 0
                     WHEN EXISTS (SELECT 1 FROM passages p WHERE p.material_id = m.id) THEN 1
                     ELSE 2 END
         FROM kb_materials m LEFT JOIN concept_texts t ON m.source_kind = 'concept_text' AND t.uid = m.source_ref
         LEFT JOIN concept_texts o ON o.id = t.original_id
         LEFT JOIN items i ON i.id = CASE WHEN o.id IS NOT NULL THEN o.item_id ELSE t.item_id END
         WHERE m.id = ?1",
    ).map_err(err)?;
    let mut best = None;
    for id in scope(c, &[key.to_string()])? {
        let (at, rank) = query.query_row([id], |r| {
            Ok((SourceAt { material: r.get(0)?, text: r.get(1)?, title: r.get(2)?, unit: r.get(3)?, translation: r.get(4)? }, r.get::<_, i64>(5)?))
        }).map_err(err)?;
        if best.as_ref().is_none_or(|(_, previous)| rank < *previous) {
            best = Some((at, rank));
            if rank == 0 { break; }
        }
    }
    Ok(best.map(|(at, _)| at))
}

#[tauri::command(async)]
pub fn map_source_search(
    state: tauri::State<crate::AppState>,
    sources: Vec<String>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<Hit>, String> {
    search(&*state, &state.local(), &sources, &query, limit.unwrap_or(8)).map(|f| f.hits)
}

#[tauri::command(async)]
pub fn map_refs(
    state: tauri::State<crate::AppState>,
    handles: Vec<String>,
    sources: Option<Vec<String>>,
) -> Result<HashMap<String, String>, String> {
    state.with_db(|c| refs(c, &handles, &sources.unwrap_or_default()))
}
