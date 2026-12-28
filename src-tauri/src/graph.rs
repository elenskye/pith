//! 脉（3.2.0）：全局一张网，所有客户端共用的长期记忆。派生的，每次现算，不存。
//!
//! - **七种点**：笔记（`Notes/` 的一篇）、原文（原文层的材料：文献库条目一个点，`Sources/` 的网页按地址归并、文件各一个点）、
//!   报告（`Reports/<名>/` 一个文件夹一个点）、对话（`Chats/` 的一份）、思维导图（`Maps/` 顶层一项一个点，文件或文件夹）、演示（`Decks/<名>/` 一个文件夹一个点）、
//!   实验（`WonderLab/<名>/` 一个文件夹一个点）。
//! - **线由程序算**（`studio_index` 存在 `search.studio_links` 里的原始写法，加 `item_openalex` 记下的参考文献，这里解析成点）：
//!   `link` 双链 `[[…]]`（编号、文件名、带路径的写法）；`cite` 网址、论文标识和原文编号（正文里的 `[P123]`、`[W12]`，笔记、对话头部的 `sources`，导图主题的 `pith.refs`）；
//!   实验的出处照种类归进 `cite`、`link`；快照笔记到实验是 `link`，按头部的编号认，改了名不断；
//!   `wrote` 对话写出的笔记（对话头部的 `notes`）；`paper` 论文间引用（文献库条目经 OpenAlex 记下的 `referenced_works`，两头都在脉上时连 A → B，不为库外论文造点）。
//! - **大小** = 编辑次数 + 被引用次数（别的点连过来的条数，同一个点只算一次）；对话不变大小（固定 1）。
//!   编辑次数：笔记取头部 `edits`；报告、导图、演示数 Studio 日志里碰过那个文件夹的记录；实验照编号数，改名不清零；原文算 1。

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

mod sources;
use sources::{Sources, sources};
pub(crate) use sources::unlinked;

use crate::Studio;
use crate::common::err;
use crate::notes::LogEntry;
use crate::notes::log::{self, Now};

/// 点的种类
#[cfg(test)]
pub const KINDS: [&str; 7] = ["note", "source", "report", "chat", "map", "deck", "lab"];

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    /// 笔记、对话是相对 Studio 的路径；报告、导图、演示、实验是文件夹（`Reports/<名>`）；原文是 `item:<条目 uid>` 或 `source:<材料 uid>`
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
    /// 建立时间（ISO；脉按时间重放用）：笔记、对话取头部的，报告、导图取最早的一份，实验取日志里最早一回，原文取进原文层的时间
    pub created: String,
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
    #[serde(skip)]
    pub(crate) chapters: HashMap<(String, String), BTreeSet<String>>,
}

impl Graph {
    #[cfg(test)]
    pub fn node(&self, key: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.key == key)
    }

    /// 一个点连着的点（不分方向），按点的大小排
    #[cfg(test)]
    pub fn neighbors(&self, key: &str) -> Vec<(&Node, &'static str)> {
        self.links().of(key).to_vec()
    }

    /// 每个点连着谁，一次建好（要查很多个点时用）
    pub fn links(&self) -> Links<'_> {
        let index: HashMap<&str, &Node> = self.nodes.iter().map(|n| (n.key.as_str(), n)).collect();
        let mut by: HashMap<&str, Vec<(&Node, &'static str)>> = HashMap::new();
        for e in &self.edges {
            for (a, b) in [(&e.from, &e.to), (&e.to, &e.from)] {
                if let Some(n) = index.get(b.as_str()) {
                    let list = by.entry(a.as_str()).or_default();
                    if !list.iter().any(|(m, _)| m.key == n.key) {
                        list.push((n, e.kind));
                    }
                }
            }
        }
        for list in by.values_mut() {
            list.sort_by(|a, b| b.0.weight.cmp(&a.0.weight).then(a.0.key.cmp(&b.0.key)));
        }
        Links(by)
    }
}

/// 邻接表（`Graph::links`）
pub struct Links<'a>(HashMap<&'a str, Vec<(&'a Node, &'static str)>>);

impl<'a> Links<'a> {
    pub fn of(&self, key: &str) -> &[(&'a Node, &'static str)] {
        self.0.get(key).map_or(&[], Vec::as_slice)
    }
}

/// Studio 里的一份文件是哪个点：报告、导图、演示、实验按顶层文件夹并成一个点
pub fn studio_key(kind: &str, path: &str) -> String {
    match kind {
        "report" | "map" | "deck" | "lab" => {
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

/// 索引里会成点的一份文件
pub(crate) struct StudioRow {
    pub(crate) kind: String,
    title: String,
    pub(crate) note: Option<String>,
    edits: i64,
    created: String,
}

impl StudioRow {
    /// 点的名字：报告、演示是文件夹名，导图是导图名，别的是题名
    pub(crate) fn shown<'a>(&'a self, path: &'a str) -> &'a str {
        match self.kind.as_str() {
            "map" => crate::maps::name_from_path(path),
            "report" | "deck" => {
                let mut parts = path.splitn(3, '/');
                parts.nth(1).unwrap_or(path)
            }
            _ => &self.title,
        }
    }
}

/// 双链能指到的文件（相对 Studio 的路径 → 一行）：会成点的，加待办、问卷（`form`，不成点）
pub(crate) fn studio_files(c: &Connection, studio: &Studio) -> Result<BTreeMap<String, StudioRow>, String> {
    let mut st = c
        .prepare("SELECT path, kind, title, note, edits, created FROM search.studio_files WHERE root = ?1 AND kind IN ('note', 'chat', 'report', 'map', 'deck', 'lab', 'form') ORDER BY path")
        .map_err(err)?;
    let rows = st
        .query_map([studio.root.to_string_lossy()], |r| Ok((r.get::<_, String>(0)?, StudioRow { kind: r.get(1)?, title: r.get(2)?, note: r.get(3)?, edits: r.get(4)?, created: r.get(5)? })))
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// 双链的目标是哪份文件：编号、文件名（不带 .md）、带路径的写法。脉的连线和阅读器（`note_read`）共用
pub(crate) struct Names<'a> {
    by_id: HashMap<&'a str, &'a str>,
    by_name: HashMap<String, Vec<&'a str>>,
    /// 报告、导图、演示、实验的文件夹本身（`[[Reports/<名>]]`）指那个点
    by_folder: HashMap<String, &'a str>,
    /// 实验的编号；同一个编号有两份的（访达里复制的）取路径在前的
    pub(crate) by_lab: HashMap<&'a str, &'a str>,
    /// 各种文件用过的旧名（`with_log`）
    renamed: HashMap<String, &'a str>,
}

impl<'a> Names<'a> {
    pub(crate) fn new(files: &'a BTreeMap<String, StudioRow>) -> Self {
        let mut by_id: HashMap<&str, &str> = HashMap::new();
        let mut by_name: HashMap<String, Vec<&str>> = HashMap::new();
        let mut by_folder: HashMap<String, &str> = HashMap::new();
        let mut by_lab: HashMap<&str, &str> = HashMap::new();
        for (path, f) in files {
            if f.kind == "lab" {
                let key = studio_key(&f.kind, path);
                if let Some((_, name)) = key.split_once('/') {
                    by_name.entry(name.to_string()).or_default().push(path);
                }
                by_name.entry(path.clone()).or_default().push(path);
                by_folder.insert(key, path);
                if let Some(id) = f.note.as_deref() {
                    by_lab.entry(id).or_insert(path);
                }
                continue;
            }
            if matches!(f.kind.as_str(), "report" | "map" | "deck") {
                let key = studio_key(&f.kind, path);
                if key != *path {
                    if f.kind == "deck" && !by_folder.contains_key(&key)
                        && let Some((_, name)) = key.split_once('/')
                        && !matches!(name, "大纲" | "设计说明")
                    {
                        by_name.entry(name.to_string()).or_default().push(path);
                    }
                    by_folder.entry(key).or_insert(path);
                }
            }
            if let Some(id) = f.note.as_deref() {
                by_id.entry(id).or_insert(path);
            }
            let bare = path.strip_suffix(".md").unwrap_or(path);
            by_name.entry(bare.to_string()).or_default().push(path);
            if let Some(stem) = bare.rsplit('/').next()
                && (f.kind != "deck" || !matches!(stem, "大纲" | "设计说明"))
            {
                by_name.entry(stem.to_string()).or_default().push(path);
            }
        }
        Names { by_id, by_name, by_folder, by_lab, renamed: HashMap::new() }
    }

    /// 改过名、并进别篇的：旧名照日志认到现在的那份
    pub(crate) fn with_log(mut self, log: &[LogEntry]) -> Self {
        self.renamed = log::aliases(log, |now| match now {
            Now::Id(id) => self.by_id.get(id).or_else(|| self.by_lab.get(id)).copied(),
            Now::Folder(name) => self.by_folder.get(name).copied().or_else(|| self.by_name.get(name.strip_suffix(".md").unwrap_or(name))?.first().copied()),
        });
        self
    }

    /// 只认旧名。写的是文件夹里某一份的，要现在的文件夹里真有同名的；演示稿的成品名带稿名，算稿自己
    pub(crate) fn former(&self, target: &str) -> Option<&'a str> {
        let target = target.strip_suffix(".md").unwrap_or(target).trim_end_matches('/');
        if let Some(p) = self.renamed.get(target) {
            return Some(p);
        }
        let folder = log::folder_of(target);
        // `Notes/` 下的第二级是分类文件夹，不是一份东西
        let now = self.renamed.get(folder).filter(|_| folder.len() < target.len() && !folder.starts_with("Notes/"))?;
        let there = format!("{}{}", log::folder_of(now), &target[folder.len()..]);
        let version = crate::decks::split_ref(target).is_ok_and(|(name, file)| crate::decks::version_number(name, file).is_some());
        self.by_name.get(&there).and_then(|hits| hits.first()).or(version.then_some(now)).copied()
    }

    pub(crate) fn filenames(&self, target: &str) -> &[&'a str] {
        self.by_name.get(target.strip_suffix(".md").unwrap_or(target)).map(Vec::as_slice).unwrap_or_default()
    }

    pub(crate) fn wiki(&self, target: &str) -> Option<&'a str> {
        let target = target.split('#').next().unwrap_or(target).trim();
        if let Some(p) = self.by_folder.get(target.trim_end_matches('/')) {
            return Some(p);
        }
        if let Ok((name, file)) = crate::decks::split_ref(target)
            && crate::decks::version_number(name, file).is_some()
            && let Some(p) = self.by_folder.get(&format!("Decks/{name}"))
        {
            return Some(p);
        }
        let target = target.strip_suffix(".md").unwrap_or(target);
        if let Some(p) = self.by_id.get(target).or_else(|| self.by_lab.get(target)) {
            return Some(p);
        }
        // 文件名重了：笔记优先，再照路径排第一个
        let Some(hits) = self.by_name.get(target) else { return self.former(target) };
        hits.iter().find(|p| p.starts_with("Notes/")).or(hits.first()).copied()
    }
}

pub(crate) struct Material {
    actual: String,
    reader: i64,
    readable: bool,
    page: Option<i64>,
    search: bool,
    original: String,
    final_url: String,
    url: String,
    doi: String,
    archive: String,
    extra: String,
    // 归并后的材料编号，供导图等按 source_key 查点。
    pub(crate) uid: String,
    pub(crate) title: String,
    pub(crate) created: String,
    pub(crate) item: Option<(i64, String, String)>,
}

/// 原文层的材料（id → 材料），带它属于的文献库条目（id、uid、题名）。条目在回收站里的不给（恢复后回来）；
/// 永久删掉的附件留下的材料（`attachment_gone`，段落留着让旧编号还能点开）也不给
pub(crate) fn materials(c: &Connection) -> Result<BTreeMap<i64, Material>, String> {
    Ok(sources(c)?.mats)
}

fn raw_materials(c: &Connection) -> Result<BTreeMap<i64, Material>, String> {
    let mut st = c
        .prepare(
            "SELECT m.id, m.uid, m.title, i.id, i.uid, COALESCE(NULLIF(i.title, ''), m.title), m.created_at,
                    w.id, COALESCE(w.url,''), COALESCE(w.final_url,''), w.kind IS 'search',
                    COALESCE(i.doi,''), COALESCE(u.value,''), COALESCE(ar.value,''), COALESCE(ex.value,i.extra,''),
                    EXISTS(SELECT 1 FROM passages p WHERE p.material_id=m.id)
               FROM kb_materials m
               LEFT JOIN web_pages w ON m.source_kind='web_page' AND w.id=CAST(m.source_ref AS INTEGER)
               LEFT JOIN concept_texts t ON m.source_kind = 'concept_text' AND t.uid = m.source_ref
               LEFT JOIN attachments a ON m.source_kind = 'attachment' AND a.id = CAST(m.source_ref AS INTEGER)
               LEFT JOIN items i ON i.id = COALESCE(m.item_id, a.item_id, t.item_id)
               LEFT JOIN item_fields u ON u.item_id=i.id AND u.field='url'
               LEFT JOIN item_fields ar ON ar.item_id=i.id AND ar.field='archiveID'
               LEFT JOIN item_fields ex ON ex.item_id=i.id AND ex.field='extra'
              WHERE m.source_kind IS NOT 'attachment_gone' AND i.deleted_at IS NULL
                AND (w.id IS NULL OR NOT EXISTS(SELECT 1 FROM passages p WHERE p.material_id=m.id)
                     OR EXISTS(SELECT 1 FROM passages p WHERE p.material_id=m.id AND p.role<>'matter'))
              ORDER BY m.id",
        )
        .map_err(err)?;
    let rows = st
        .query_map([], |r| {
            let item = match (r.get::<_, Option<i64>>(3)?, r.get::<_, Option<String>>(4)?) {
                (Some(id), Some(uid)) => Some((id, uid, r.get::<_, String>(5)?)),
                _ => None,
            };
            let original: String = r.get(8)?;
            let final_url: String = r.get(9)?;
            let search = r.get::<_, bool>(10)? || original.starts_with("search://") || final_url.starts_with("search://");
            Ok((r.get::<_, i64>(0)?, Material {
                uid: r.get(1)?, actual: r.get(1)?, title: r.get(2)?, created: r.get(6)?, item,
                page: r.get(7)?, original, final_url, search, doi: r.get(11)?, url: r.get(12)?,
                archive: r.get(13)?, extra: r.get(14)?, readable: r.get(15)?, reader: r.get(0)?,
            }))
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// 原文编号 → 材料 id：`P123` 是块，`W12` 是网页的一段（那一页种进原文层的那份材料）
pub(crate) fn cited_materials(c: &Connection, handles: &BTreeSet<String>) -> Result<HashMap<String, i64>, String> {
    resolve_handles(c, handles, &materials(c)?)
}

fn resolve_handles(c: &Connection, handles: &BTreeSet<String>, mats: &BTreeMap<i64, Material>) -> Result<HashMap<String, i64>, String> {
    let mut out = HashMap::new();
    let mut by_passage = c.prepare("SELECT material_id FROM passages WHERE id = ?1").map_err(err)?;
    let mut by_block = c
        .prepare(
            "SELECT m.id FROM web_blocks b JOIN kb_materials m ON m.source_kind = 'web_page' AND m.source_ref = CAST(b.page_id AS TEXT)
              WHERE b.id = ?1 ORDER BY m.id LIMIT 1",
        )
        .map_err(err)?;
    for h in handles {
        // 坏编号（空的、不是 P/W 开头的）跳过
        let found: Option<i64> = match crate::kb::cite::Handle::parse(h) {
            Some(crate::kb::cite::Handle::P(n)) => by_passage.query_row([n], |r| r.get(0)).ok(),
            Some(crate::kb::cite::Handle::W(n)) => by_block.query_row([n], |r| r.get(0)).ok(),
            None => None,
        };
        if let Some(m) = found.and_then(|id| mats.get(&id)) {
            out.insert(h.clone(), m.reader);
        }
    }
    Ok(out)
}

/// 报告、导图文件夹在 Studio 日志里被改过几次（一条记录碰到文件夹里任何一份就算一次）
#[cfg(test)]
pub(crate) fn folder_edits(studio: &Studio, folders: &BTreeSet<String>) -> HashMap<String, i64> {
    if folders.is_empty() {
        return HashMap::new();
    }
    folder_edits_in(&crate::notes::log::entries(studio).unwrap_or_default(), folders)
}

/// 同上，日志已经读好（在库锁外面读）
fn folder_edits_in(entries: &[LogEntry], folders: &BTreeSet<String>) -> HashMap<String, i64> {
    let mut out = HashMap::new();
    if folders.is_empty() {
        return out;
    }
    // 导图编辑器停手几秒就存一次：同一张导图同一个小时里的几次存算一次编辑
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for e in entries.iter().filter(|e| e.action != "undo") {
        let touched: BTreeSet<&str> = std::iter::once(e.path.as_str()).chain(e.hashes.keys().map(String::as_str)).collect();
        for f in folders {
            let prefix = format!("{f}/");
            if touched.iter().any(|p| p.starts_with(&prefix)) {
                if ((e.kind == "map" && e.action == "edit") || (e.kind == "deck" && e.action == "draft")) && !seen.insert((f.clone(), e.at.chars().take(13).collect())) {
                    continue;
                }
                *out.entry(f.clone()).or_insert(0) += 1;
            }
        }
    }
    out
}

/// 日志里每个实验改过几次、最早是什么时候，按编号；没有编号的按文件夹
fn lab_edits(entries: &[LogEntry]) -> HashMap<&str, (i64, &str)> {
    let mut out: HashMap<&str, (i64, &str)> = HashMap::new();
    for e in entries.iter().filter(|e| e.kind == "lab") {
        let Some(who) = e.note.as_deref().or_else(|| e.path.rsplit_once('/').map(|(folder, _)| folder)) else { continue };
        let (edits, first) = out.entry(who).or_insert((0, &e.at));
        *edits += i64::from(e.action != "undo");
        *first = (*first).min(&e.at);
    }
    out
}

/// Studio 日志（报告、导图、实验的编辑次数和实验的旧名用）：在库锁外面读好再交给 `build_with`
pub fn log(studio: &Studio) -> Vec<LogEntry> {
    crate::notes::log::entries(studio).unwrap_or_default()
}

/// 现算整张网
#[cfg(test)]
pub fn build(c: &Connection, studio: &Studio) -> Result<Graph, String> {
    build_with(c, studio, &log(studio))
}

/// 同上，日志已经读好
pub fn build_with(c: &Connection, studio: &Studio, log: &[LogEntry]) -> Result<Graph, String> {
    build_sources(c, studio, log, &sources(c)?)
}

fn build_sources(c: &Connection, studio: &Studio, log: &[LogEntry], sources: &Sources) -> Result<Graph, String> {
    let root = studio.root.to_string_lossy().into_owned();
    let files = studio_files(c, studio)?;

    // 点：Studio 的六种
    let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
    let mut folders = BTreeSet::new();
    let lab_log = lab_edits(log);
    for (path, f) in files.iter().filter(|(_, f)| f.kind != "form") {
        let key = studio_key(&f.kind, path);
        let kind = match f.kind.as_str() {
            "note" => "note",
            "chat" => "chat",
            "report" => "report",
            "deck" => "deck",
            "lab" => "lab",
            _ => "map",
        };
        if matches!(kind, "report" | "map" | "deck") {
            folders.insert(key.clone());
            let title = f.shown(path).to_string();
            let node = nodes.entry(key.clone()).or_insert(Node { key, kind, title, material: None, item: None, edits: 0, cited: 0, weight: 0, created: f.created.clone() });
            if f.created < node.created {
                node.created = f.created.clone();
            }
        } else {
            let logged = if kind == "lab" { f.note.as_deref().and_then(|id| lab_log.get(id)).or_else(|| lab_log.get(key.as_str())) } else { None };
            let edits = if kind == "note" { f.edits.max(1) } else { logged.map_or(1, |(n, _)| (*n).max(1)) };
            let created = logged.map_or(f.created.as_str(), |(_, at)| f.created.as_str().min(at)).to_string();
            nodes.insert(key.clone(), Node { key, kind, title: f.title.clone(), material: None, item: None, edits, cited: 0, weight: 0, created });
        }
    }
    for (folder, n) in folder_edits_in(log, &folders) {
        if let Some(node) = nodes.get_mut(&folder) {
            node.edits = n;
        }
    }
    for node in nodes.values_mut().filter(|n| n.edits == 0) {
        node.edits = 1;
    }

    // 点：原文
    let Sources { mats, addresses } = sources;
    let mut material_node: HashMap<i64, String> = HashMap::new();
    let mut item_node: HashMap<i64, String> = HashMap::new();
    for (id, m) in mats {
        let key = m.key();
        let reader = &mats[&m.reader];
        let title = m.item.as_ref().map_or(reader.title.clone(), |(_, _, t)| t.clone());
        let node = nodes.entry(key.clone()).or_insert(Node {
            key: key.clone(),
            kind: "source",
            title,
            material: Some(reader.actual.clone()),
            item: m.item.as_ref().map(|(id, _, _)| *id),
            edits: 1,
            cited: 0,
            weight: 0,
            created: m.created.clone(),
        });
        if m.created < node.created {
            node.created = m.created.clone();
        }
        if let Some((item_id, _, _)) = &m.item {
            item_node.entry(*item_id).or_insert_with(|| key.clone());
        }
        material_node.insert(*id, key);
    }

    let names = Names::new(&files).with_log(log);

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
    let cited = resolve_handles(c, &handles, mats)?;
    // 实验写的附件、本机文件；没进原文层的附件看它的条目在不在脉上
    let uids: HashMap<&str, i64> = mats.iter().map(|(id, m)| (m.actual.as_str(), *id)).collect();
    let sourced = |kind: &str, target: &str| -> Result<Option<&String>, String> {
        let Ok(id) = target.parse::<i64>() else { return Ok(None) };
        let uid = if kind == "file" {
            crate::kb::files::file(c, id)?.map(|f| crate::kb::files::material_of(c, &f)).transpose()?.flatten()
        } else {
            crate::kb::store::by_source(c, crate::kb::pdf::SOURCE, target)?
        };
        if let Some(node) = uid.and_then(|uid| material_node.get(uids.get(uid.as_str())?)) {
            return Ok(Some(node));
        }
        if kind == "file" { return Ok(None); }
        let item: Option<Option<i64>> = c.query_row("SELECT item_id FROM attachments WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(err)?;
        Ok(item.flatten().and_then(|item| item_node.get(&item)))
    };
    let mut edges: BTreeSet<Edge> = BTreeSet::new();
    let mut chapters: HashMap<_, BTreeSet<String>> = HashMap::new();
    for (path, kind, target) in &raw {
        let Some(f) = files.get(path) else { continue };
        let from = studio_key(&f.kind, path);
        let (to, kind) = match kind.as_str() {
            "wiki" => match names.wiki(target) {
                Some(p) => {
                    let to = studio_key(&files[p].kind, p);
                    let written = target.split('#').next().unwrap_or_default().trim().trim_end_matches('/');
                    let stem = p.rsplit('/').next().and_then(|f| f.strip_suffix(".md"));
                    if files[p].kind == "report" && written != to && (written.matches('/').count() >= 2 || Some(written.trim_end_matches(".md")) == stem) {
                        chapters.entry((from.clone(), to.clone())).or_default().insert(p.into());
                    }
                    (to, "link")
                },
                None => continue,
            },
            "url" => match addresses.get(target).and_then(|m| material_node.get(m)) {
                Some(k) => (k.clone(), "cite"),
                None => continue,
            },
            "cite" => match cited.get(target).and_then(|m| material_node.get(m)) {
                Some(k) => (k.clone(), "cite"),
                None => continue,
            },
            "note" => match names.by_id.get(target.as_str()) {
                Some(p) => (studio_key(&files[*p].kind, p), "wrote"),
                None => continue,
            },
            "lab" => match names.by_lab.get(target.as_str()) {
                Some(p) => (studio_key("lab", p), "link"),
                None => continue,
            },
            "attachment" | "file" => match sourced(kind, target)? {
                Some(k) => (k.clone(), "cite"),
                None => continue,
            },
            _ => continue,
        };
        // 待办、问卷不在脉上
        if from != to && nodes.contains_key(&from) && nodes.contains_key(&to) {
            if f.kind == "report" {
                chapters.entry((to.clone(), from.clone())).or_default().insert(path.clone());
            }
            edges.insert(Edge { from, to, kind });
        }
    }

    // 线：论文间引用（OpenAlex）：A 的参考文献里有 B 的 OpenAlex 编号，两头都必须在脉上已有的文献库原文点（item:<uid>）。
    // 只用 DOI 还对得上的记录：改了 DOI、新的还没查到时不画旧 DOI 那篇的参考文献（记录留着）
    if !item_node.is_empty() {
        let mut st = c
            .prepare(
                "SELECT o.item_id, o.openalex_id, o.refs, o.doi, i.doi
                   FROM item_openalex o
                   JOIN items i ON i.id = o.item_id
                  WHERE i.deleted_at IS NULL",
            )
            .map_err(err)?;
        let oa_rows: Vec<(i64, Option<String>, String)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?)))
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?
            .into_iter()
            .filter(|(_, _, _, asked, now)| {
                now.as_deref().and_then(crate::text::normalize_doi).is_some_and(|d| d.eq_ignore_ascii_case(asked.trim()))
            })
            .map(|(item, wid, refs, _, _)| (item, wid, refs))
            .collect();
        let mut work_to_nodes: HashMap<String, Vec<String>> = HashMap::new();
        for (item_id, openalex_id, _) in &oa_rows {
            if let (Some(node_key), Some(wid)) = (
                item_node.get(item_id),
                openalex_id.as_deref().and_then(crate::metadata::openalex::normalize_work_id),
            ) {
                work_to_nodes.entry(wid).or_default().push(node_key.clone());
            }
        }
        for (item_id, _, refs_raw) in &oa_rows {
            let Some(from_key) = item_node.get(item_id) else { continue };
            let refs: Vec<String> = serde_json::from_str(refs_raw).unwrap_or_default();
            for raw_ref in refs {
                let Some(wid) = crate::metadata::openalex::normalize_work_id(&raw_ref) else { continue };
                let Some(targets) = work_to_nodes.get(&wid) else { continue };
                for to_key in targets {
                    if from_key != to_key {
                        edges.insert(Edge { from: from_key.clone(), to: to_key.clone(), kind: "paper" });
                    }
                }
            }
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

    Ok(Graph { nodes: nodes.into_values().collect(), edges: edges.into_iter().collect(), chapters })
}

/// 每份材料是哪个点（激活里把命中的块换成点）
pub fn source_nodes(c: &Connection) -> Result<HashMap<i64, String>, String> {
    Ok(materials(c)?.into_iter().map(|(id, m)| (id, m.key())).collect())
}

/// 对话页右栏的局部脉：这段对话（珊瑚色）、它引过的原文和写出的笔记（亮着的），再带几个它们连着的点（灰的）
#[derive(Serialize, Debug)]
pub struct Local {
    pub center: String,
    pub lit: Vec<String>,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

/// 灰点：每个亮点带几个、一共几个
const LOCAL_PER_LIT: usize = 2;
const LOCAL_GREY: usize = 10;

/// 一段 Pith 对话的局部脉。对话还没写进 `Chats/Pith/`（或还没进索引）时，中间那个点照对话现拼，线照回答里的编号连
#[cfg(test)]
pub fn local(c: &Connection, studio: &Studio, uid: &str) -> Result<Local, String> {
    local_with(c, studio, uid, &log(studio))
}

/// 同上，日志已经读好
pub fn local_with(c: &Connection, studio: &Studio, uid: &str, log: &[LogEntry]) -> Result<Local, String> {
    let conv = crate::chat::store::get(c, uid)?;
    let sources = sources(c)?;
    let g = build_sources(c, studio, log, &sources)?;
    let links = g.links();
    let index: HashMap<&str, &Node> = g.nodes.iter().map(|n| (n.key.as_str(), n)).collect();
    let path: Option<String> = c.query_row("SELECT path FROM conversations WHERE uid = ?1", [uid], |r| r.get(0)).map_err(err)?;
    let center = path.map(|p| studio_key("chat", &p)).filter(|k| index.contains_key(k.as_str()));
    let center_node = match &center {
        Some(k) => index[k.as_str()].clone(),
        None => Node {
            key: format!("chat:{uid}"),
            kind: "chat",
            title: conv.title.clone(),
            material: None,
            item: None,
            edits: 1,
            cited: 0,
            weight: 1,
            created: conv.created_at.clone(),
        },
    };
    let me = center_node.key.clone();

    // 亮的：回答里引过的原文（看着的这一支）＋ 脉上和这段对话直接连着的
    let handles: BTreeSet<String> = conv
        .messages
        .iter()
        .filter(|m| m.author != "you")
        .flat_map(|m| m.body["cites"].as_array().cloned().unwrap_or_default())
        .filter_map(|cite| cite["handle"].as_str().map(str::to_string))
        .collect();
    let Sources { mats, addresses } = sources;
    let cited = resolve_handles(c, &handles, &mats)?;
    let urls = conv.messages.iter().flat_map(|m| {
        m.body["text"].as_str().into_iter().chain(m.body["paragraphs"].as_array().into_iter().flatten().filter_map(|v| v.as_str()))
    }).flat_map(crate::address::body);
    let ids = cited.into_values().chain(urls.filter_map(|key| addresses.get(&key).copied()));
    let mut lit: Vec<String> = Vec::new();
    let mut edges: BTreeSet<Edge> = BTreeSet::new();
    for key in ids.map(|id| mats[&id].key()) {
        if index.contains_key(key.as_str()) && !lit.contains(&key) {
            edges.insert(Edge { from: me.clone(), to: key.clone(), kind: "cite" });
            lit.push(key);
        }
    }
    if center.is_some() {
        for (n, _) in links.of(&me) {
            if !lit.contains(&n.key) {
                lit.push(n.key.clone());
            }
        }
    }
    lit.sort_by(|a, b| index[b.as_str()].weight.cmp(&index[a.as_str()].weight).then(a.cmp(b)));

    // 灰的：每个亮点连着的、最大的几个
    let mut grey: Vec<String> = Vec::new();
    for key in &lit {
        if grey.len() >= LOCAL_GREY {
            break;
        }
        let mut took = 0;
        for (n, _) in links.of(key) {
            if grey.len() >= LOCAL_GREY || took >= LOCAL_PER_LIT {
                break;
            }
            if n.key != me && !lit.contains(&n.key) && !grey.contains(&n.key) {
                grey.push(n.key.clone());
                took += 1;
            }
        }
    }
    let keep: BTreeSet<&str> = std::iter::once(me.as_str()).chain(lit.iter().map(String::as_str)).chain(grey.iter().map(String::as_str)).collect();
    for e in &g.edges {
        if keep.contains(e.from.as_str()) && keep.contains(e.to.as_str()) {
            edges.insert(e.clone());
        }
    }
    let mut nodes = vec![center_node];
    nodes.extend(lit.iter().chain(grey.iter()).map(|k| index[k.as_str()].clone()));
    Ok(Local { center: me, lit, nodes, edges: edges.into_iter().collect() })
}

#[tauri::command(async)]
pub fn graph_local(state: tauri::State<crate::AppState>, uid: String) -> Result<Local, String> {
    let studio = state.studio();
    let log = log(&studio);
    state.with_db(|c| local_with(c, &studio, &uid, &log))
}

#[tauri::command(async)]
pub fn graph_get(state: tauri::State<crate::AppState>) -> Result<Graph, String> {
    let studio = state.studio();
    let log = log(&studio);
    state.with_db(|c| build_with(c, &studio, &log))
}

#[cfg(test)]
mod tests;
