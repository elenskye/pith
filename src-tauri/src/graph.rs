//! 脉（3.2.0）：全局一张网，所有客户端共用的长期记忆。派生的，每次现算，不存。
//!
//! - **五种点**：笔记（`Notes/` 的一篇）、原文（原文层的材料：文献库条目一个点，`Sources/` 的网页、文件各一个点）、
//!   报告（`Reports/<名>/` 一个文件夹一个点）、对话（`Chats/` 的一份）、思维导图（`Maps/<名>/` 一个文件夹一个点）。
//! - **线由程序算**（`studio_index` 存在 `search.studio_links` 里的原始写法，这里解析成点）：
//!   `link` 双链 `[[…]]`（编号、文件名、带路径的写法）；`cite` 原文编号（正文里的 `[P123]`、`[W12]`，笔记、对话头部的 `sources`）；
//!   `wrote` 对话写出的笔记（对话头部的 `notes`）。导图主题里的原文编号 3.2.0 第 8 期接，论文间引用等 3.4.0。
//! - **大小** = 编辑次数 + 被引用次数（别的点连过来的条数，同一个点只算一次）；对话不变大小（固定 1）。
//!   编辑次数：笔记取头部 `edits`；报告、导图数 Studio 日志里碰过那个文件夹的记录；原文算 1。

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::Connection;
use serde::Serialize;

use crate::Studio;
use crate::common::err;

/// 点的种类
#[allow(dead_code)] // 测试和第 2 期的激活用
pub const KINDS: [&str; 5] = ["note", "source", "report", "chat", "map"];

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    /// 笔记、对话是相对 Studio 的路径；报告、导图是文件夹（`Reports/<名>`）；原文是 `item:<条目 uid>` 或 `source:<材料 uid>`
    pub key: String,
    pub kind: &'static str,
    pub title: String,
    /// 原文的材料（点开读原文用）；文献库条目取它的第一份
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// 文献库条目
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<i64>,
    pub edits: i64,
    pub cited: i64,
    /// 大小
    pub weight: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub kind: &'static str,
}

#[derive(Serialize, Default, Debug)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

#[allow(dead_code)] // 第 2 期的激活用
impl Graph {
    pub fn node(&self, key: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.key == key)
    }

    /// 一个点连着的点（不分方向），按线的种类、点的大小排
    pub fn neighbors(&self, key: &str) -> Vec<(&Node, &'static str)> {
        let index: HashMap<&str, &Node> = self.nodes.iter().map(|n| (n.key.as_str(), n)).collect();
        let mut out: Vec<(&Node, &'static str)> = Vec::new();
        for e in &self.edges {
            let other = if e.from == key { &e.to } else if e.to == key { &e.from } else { continue };
            if let Some(n) = index.get(other.as_str())
                && !out.iter().any(|(m, _)| m.key == n.key)
            {
                out.push((n, e.kind));
            }
        }
        out.sort_by(|a, b| b.0.weight.cmp(&a.0.weight).then(a.0.key.cmp(&b.0.key)));
        out
    }
}

/// Studio 里的一份文件是哪个点：报告、导图按顶层文件夹并成一个点
pub fn studio_key(kind: &str, path: &str) -> String {
    match kind {
        "report" | "map" => {
            let mut parts = path.splitn(3, '/');
            match (parts.next(), parts.next()) {
                (Some(tree), Some(name)) => format!("{tree}/{name}"),
                _ => path.to_string(),
            }
        }
        _ => path.to_string(),
    }
}

/// 原文层里一份材料是哪个点（`item:<uid>` 或 `source:<uid>`）
pub fn source_key(item_uid: Option<&str>, material_uid: &str) -> String {
    match item_uid {
        Some(uid) => format!("item:{uid}"),
        None => format!("source:{material_uid}"),
    }
}

struct StudioRow {
    kind: String,
    title: String,
    note: Option<String>,
    edits: i64,
}

struct Material {
    uid: String,
    title: String,
    item: Option<(i64, String, String)>,
}

/// 原文层的材料（id → 材料），带它属于的文献库条目（id、uid、题名）
fn materials(c: &Connection) -> Result<BTreeMap<i64, Material>, String> {
    let mut st = c
        .prepare(
            "SELECT m.id, m.uid, m.title, i.id, i.uid, COALESCE(NULLIF(i.title, ''), m.title)
               FROM kb_materials m
               LEFT JOIN concept_texts t ON m.source_kind = 'concept_text' AND t.uid = m.source_ref
               LEFT JOIN attachments a ON m.source_kind = 'attachment' AND a.id = CAST(m.source_ref AS INTEGER)
               LEFT JOIN items i ON i.id = COALESCE(m.item_id, a.item_id, t.item_id) AND i.deleted_at IS NULL
              ORDER BY m.id",
        )
        .map_err(err)?;
    let rows = st
        .query_map([], |r| {
            let item = match (r.get::<_, Option<i64>>(3)?, r.get::<_, Option<String>>(4)?) {
                (Some(id), Some(uid)) => Some((id, uid, r.get::<_, String>(5)?)),
                _ => None,
            };
            Ok((r.get::<_, i64>(0)?, Material { uid: r.get(1)?, title: r.get(2)?, item }))
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// 原文编号 → 材料 id：`P123` 是块，`W12` 是网页的一段（那一页种进原文层的那份材料）
fn cited_materials(c: &Connection, handles: &BTreeSet<String>) -> Result<HashMap<String, i64>, String> {
    let mut out = HashMap::new();
    let mut by_passage = c.prepare("SELECT material_id FROM passages WHERE id = ?1").map_err(err)?;
    let mut by_block = c
        .prepare(
            "SELECT m.id FROM web_blocks b JOIN kb_materials m ON m.source_kind = 'web_page' AND m.source_ref = CAST(b.page_id AS TEXT)
              WHERE b.id = ?1 ORDER BY m.id LIMIT 1",
        )
        .map_err(err)?;
    for h in handles {
        let (letter, number) = h.split_at(1);
        let Ok(n) = number.parse::<i64>() else { continue };
        let found: Option<i64> = match letter {
            "P" => by_passage.query_row([n], |r| r.get(0)).ok(),
            "W" => by_block.query_row([n], |r| r.get(0)).ok(),
            _ => None,
        };
        if let Some(m) = found {
            out.insert(h.clone(), m);
        }
    }
    Ok(out)
}

/// 报告、导图文件夹在 Studio 日志里被改过几次（一条记录碰到文件夹里任何一份就算一次）
fn folder_edits(studio: &Studio, folders: &BTreeSet<String>) -> HashMap<String, i64> {
    let mut out = HashMap::new();
    if folders.is_empty() {
        return out;
    }
    let entries = crate::notes::log::entries(studio).unwrap_or_default();
    for e in entries.iter().filter(|e| e.action != "undo") {
        let touched: BTreeSet<&str> = std::iter::once(e.path.as_str()).chain(e.hashes.keys().map(String::as_str)).collect();
        for f in folders {
            let prefix = format!("{f}/");
            if touched.iter().any(|p| p.starts_with(&prefix)) {
                *out.entry(f.clone()).or_insert(0) += 1;
            }
        }
    }
    out
}

/// 现算整张网
pub fn build(c: &Connection, studio: &Studio) -> Result<Graph, String> {
    let root = studio.root.to_string_lossy().into_owned();
    let mut files: BTreeMap<String, StudioRow> = BTreeMap::new();
    {
        let mut st = c
            .prepare("SELECT path, kind, title, note, edits FROM search.studio_files WHERE root = ?1 AND kind IN ('note', 'chat', 'report', 'map') ORDER BY path")
            .map_err(err)?;
        let rows = st
            .query_map([&root], |r| Ok((r.get::<_, String>(0)?, StudioRow { kind: r.get(1)?, title: r.get(2)?, note: r.get(3)?, edits: r.get(4)? })))
            .map_err(err)?;
        for row in rows {
            let (path, row) = row.map_err(err)?;
            files.insert(path, row);
        }
    }

    // 点：Studio 的四种
    let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
    let mut folders = BTreeSet::new();
    for (path, f) in &files {
        let key = studio_key(&f.kind, path);
        let kind = match f.kind.as_str() {
            "note" => "note",
            "chat" => "chat",
            "report" => "report",
            _ => "map",
        };
        if matches!(kind, "report" | "map") {
            folders.insert(key.clone());
            let title = key.split_once('/').map_or(key.as_str(), |(_, name)| name).to_string();
            nodes.entry(key.clone()).or_insert(Node { key, kind, title, material: None, item: None, edits: 0, cited: 0, weight: 0 });
        } else {
            let edits = if kind == "note" { f.edits.max(1) } else { 1 };
            nodes.insert(key.clone(), Node { key, kind, title: f.title.clone(), material: None, item: None, edits, cited: 0, weight: 0 });
        }
    }
    for (folder, n) in folder_edits(studio, &folders) {
        if let Some(node) = nodes.get_mut(&folder) {
            node.edits = n;
        }
    }
    for node in nodes.values_mut().filter(|n| n.edits == 0) {
        node.edits = 1;
    }

    // 点：原文
    let mats = materials(c)?;
    let mut material_node: HashMap<i64, String> = HashMap::new();
    for (id, m) in &mats {
        let key = source_key(m.item.as_ref().map(|(_, uid, _)| uid.as_str()), &m.uid);
        let title = m.item.as_ref().map_or(m.title.clone(), |(_, _, t)| t.clone());
        nodes.entry(key.clone()).or_insert(Node {
            key: key.clone(),
            kind: "source",
            title,
            material: Some(m.uid.clone()),
            item: m.item.as_ref().map(|(id, _, _)| *id),
            edits: 1,
            cited: 0,
            weight: 0,
        });
        material_node.insert(*id, key);
    }

    // 双链的目标：编号、文件名（不带 .md）、带路径的写法
    let mut by_id: HashMap<&str, &str> = HashMap::new();
    let mut by_name: HashMap<String, Vec<&str>> = HashMap::new();
    for (path, f) in &files {
        if let Some(id) = f.note.as_deref() {
            by_id.insert(id, path);
        }
        let bare = path.strip_suffix(".md").unwrap_or(path);
        by_name.entry(bare.to_string()).or_default().push(path);
        if let Some(stem) = bare.rsplit('/').next() {
            by_name.entry(stem.to_string()).or_default().push(path);
        }
    }
    let wiki = |target: &str| -> Option<&str> {
        let target = target.split('#').next().unwrap_or(target).trim();
        let target = target.strip_suffix(".md").unwrap_or(target);
        if let Some(p) = by_id.get(target) {
            return Some(p);
        }
        // 文件名重了：笔记优先，再照路径排第一个
        let hits = by_name.get(target)?;
        hits.iter().find(|p| p.starts_with("Notes/")).or(hits.first()).copied()
    };

    // 线
    let mut raw: Vec<(String, String, String)> = Vec::new();
    {
        let mut st = c
            .prepare("SELECT l.path, l.kind, l.target FROM search.studio_links l JOIN search.studio_files f ON f.path = l.path WHERE f.root = ?1 ORDER BY l.rowid")
            .map_err(err)?;
        let rows = st.query_map([&root], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
        for row in rows {
            raw.push(row.map_err(err)?);
        }
    }
    let handles: BTreeSet<String> = raw.iter().filter(|(_, k, _)| k == "cite").map(|(_, _, t)| t.clone()).collect();
    let cited = cited_materials(c, &handles)?;
    let mut edges: BTreeSet<Edge> = BTreeSet::new();
    for (path, kind, target) in &raw {
        let Some(f) = files.get(path) else { continue };
        let from = studio_key(&f.kind, path);
        let (to, kind) = match kind.as_str() {
            "wiki" => match wiki(target) {
                Some(p) => (studio_key(&files[p].kind, p), "link"),
                None => continue,
            },
            "cite" => match cited.get(target).and_then(|m| material_node.get(m)) {
                Some(k) => (k.clone(), "cite"),
                None => continue,
            },
            "note" => match by_id.get(target.as_str()) {
                Some(p) => (studio_key(&files[*p].kind, p), "wrote"),
                None => continue,
            },
            _ => continue,
        };
        if from != to {
            edges.insert(Edge { from, to, kind });
        }
    }

    // 大小：被别的点连过来几次（同一个点只算一次）
    let mut incoming: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    for e in &edges {
        incoming.entry(e.to.as_str()).or_default().insert(e.from.as_str());
    }
    let counts: HashMap<String, i64> = incoming.into_iter().map(|(k, v)| (k.to_string(), v.len() as i64)).collect();
    for node in nodes.values_mut() {
        node.cited = counts.get(&node.key).copied().unwrap_or(0);
        node.weight = if node.kind == "chat" { 1 } else { node.edits + node.cited };
    }

    Ok(Graph { nodes: nodes.into_values().collect(), edges: edges.into_iter().collect() })
}

/// 一组原文编号各是哪个点（激活里把命中的块换成点）
#[allow(dead_code)] // 第 2 期的激活用
pub fn source_nodes(c: &Connection, materials_ids: &[i64]) -> Result<HashMap<i64, String>, String> {
    let mats = materials(c)?;
    Ok(materials_ids
        .iter()
        .filter_map(|id| mats.get(id).map(|m| (*id, source_key(m.item.as_ref().map(|(_, uid, _)| uid.as_str()), &m.uid))))
        .collect())
}

#[tauri::command(async)]
pub fn graph_get(state: tauri::State<crate::AppState>) -> Result<Graph, String> {
    let studio = state.studio();
    state.with_db(|c| build(c, &studio))
}

#[cfg(test)]
mod tests;
