//! 激活（3.2.0 第 2 期）：给一句话，本机按意思 + 按词从脉里找最相关的点，再带上邻居。不调语言模型、不花钱。
//!
//! - **四路候选**：笔记的 `claim`、`answers` 向量（`studio_vecs`，问题对问题）；Studio 的词索引（笔记、对话、报告、导图；
//!   笔记的「结论 / Conclusion」一栏权重高）；原文块的向量和词索引（`kb::index`）。块换成它所在的点（`graph::source_nodes`）。
//! - **合并**：四路各自的名次按 RRF 加起来（`1 / (60 + 名次)`），取前 `POOL` 个点；本机重排能用就用重排的分重排一次、
//!   低于 `rerank::FLOOR` 的不要，不能用就照 RRF。`POOL` 是实测定的：激活每句都跑，短文字 16 条一批约 0.6 秒（`docs/decisions/kb-chat.md`）。
//! - **往后排**：笔记 `as_of` 早于一年前的排在没过期的后面，并提示可能要重查；被别的笔记 `supersedes` 的排到最后，
//!   推翻它的新笔记一定带上（不在结果里就补进来）。
//! - **邻居**：前 `SEEDS` 个点在脉上连着的点，每个最多 `PER_SEED` 个，一共最多 `MAX_NEIGHBORS` 个，排在后面、标明连着谁。
//! - 用在两处：Pith 对话每句自动做（`chat::run`，放在站主那句前面，存进 `sent`，不改系统提示）；两个 MCP 口的 `pith_activate`。
//! - **不挡发送**：整次一个截止时间（`BUDGET`）；只用已经就绪的本机服务，不为激活去启动；向量来不及走词索引，重排来不及照 RRF。
//! - **`<脉>` 有上限**：整块约 `BLOCK_TOKENS` 个 token（和对话同一个估法），按完整条目取舍；题名、位置、推翻名单各有上限。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::Studio;
use crate::common::err;
use crate::graph;
use crate::kb::Db;
use crate::local::{LocalModels, Svc, embed, rerank};

/// 合并后送重排的点数
pub const POOL: usize = 16;
/// 每一路取几条
const PER_LIST: usize = 12;
/// 默认交回几个点（不算邻居）
pub const LIMIT: usize = 8;
const SEEDS: usize = 3;
const PER_SEED: usize = 2;
const MAX_NEIGHBORS: usize = 5;
/// RRF 的常数
const K: f64 = 60.0;
/// 送重排、交回时每个点的文字最多几个字
const SNIPPET: usize = 240;
/// 笔记的问题向量（和原文层同一句指示：问题对「能回答这个问题」）
const QUERY_TASK: &str = "Given a question, retrieve notes and passages that answer it";
/// 整次激活最多用多久（本机服务卡住时不挡发送和停止）
pub const BUDGET: Duration = Duration::from_secs(4);
/// `<脉>` 整块最多约多少 token
const BLOCK_TOKENS: u64 = 1500;
/// 题名、原文位置最多几个字；推翻名单最多列几篇
const TITLE_CHARS: usize = 80;
const LOCATOR_CHARS: usize = 60;
const SUPERSEDED_SHOWN: usize = 3;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub key: String,
    pub kind: &'static str,
    pub title: String,
    /// 怎么读它：笔记是编号（没有编号是路径），对话、报告是文件的路径（报告是命中的那一章），导图是导图名，原文是块的编号 `P123`
    pub target: String,
    pub snippet: String,
    /// 原文：块在哪（段落号、页码）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locator: Option<String>,
    /// 笔记的 `as_of` 过期了（写的就是那个值）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<String>,
    /// 推翻了这篇的新笔记（编号）
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub superseded_by: Vec<String>,
    /// 为什么在这里：`neighbor`（连着 `of`）、`supersedes`（推翻了 `of`）；直接找到的没有
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
}

#[derive(Serialize, Default, Debug)]
pub struct Activation {
    pub hits: Vec<Hit>,
    /// 这次怎么找的：semantic（用上了向量）/ keyword
    pub mode: &'static str,
    pub reranked: bool,
}

/// 一个点在合并时攒的东西
struct Cand {
    kind: &'static str,
    title: String,
    target: String,
    snippet: String,
    locator: Option<String>,
    rrf: f64,
}

struct NoteInfo {
    path: String,
    id: Option<String>,
    claim: String,
    answers: String,
    as_of: Option<String>,
    /// 推翻了哪几篇（编号）
    supersedes: Vec<String>,
}

fn clip(s: &str, n: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = flat.chars().take(n).collect();
    if out.len() < flat.len() {
        out.push('…');
    }
    out
}

/// `as_of` 早于一年前算过期（`today` 是 `YYYY-MM-DD`）。认 `YYYY`、`YYYY-MM`、`YYYY-MM-DD`：只写到年的算到那年年底，
/// 只写到月的算到那个月最后一天，再和「今天往前 12 个月」比；写坏的（没有的月、日）不算过期
pub fn stale(as_of: &str, today: &str) -> bool {
    let (Some(last), Some((y, m, d))) = (last_day(as_of.trim()), date(today.trim())) else { return false };
    last < (y - 1, m, d.min(days_in(y - 1, m)))
}

fn days_in(y: i32, m: u32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// 写的那个时间最晚到哪一天：（年, 月, 日）
fn last_day(s: &str) -> Option<(i32, u32, u32)> {
    let parts: Vec<&str> = s.split(['-', '/', '.']).collect();
    if parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) || parts[0].len() != 4 || parts[1..].iter().any(|p| p.len() > 2) {
        return None;
    }
    let y: i32 = parts[0].parse().ok()?;
    let m = |s: &str| s.parse::<u32>().ok().filter(|m| (1..=12).contains(m));
    match parts.len() {
        1 => Some((y, 12, 31)),
        2 => m(parts[1]).map(|m| (y, m, days_in(y, m))),
        3 => {
            let m = m(parts[1])?;
            let d = parts[2].parse::<u32>().ok().filter(|d| (1..=days_in(y, m)).contains(d))?;
            Some((y, m, d))
        }
        _ => None,
    }
}

/// 完整的日期（`YYYY-MM-DD`）
fn date(s: &str) -> Option<(i32, u32, u32)> {
    (s.split(['-', '/', '.']).count() == 3).then(|| last_day(s)).flatten()
}

fn notes(c: &Connection, studio: &Studio) -> Result<HashMap<String, NoteInfo>, String> {
    let mut st = c
        .prepare("SELECT path, note, claim, answers, as_of, supersedes FROM search.studio_files WHERE root = ?1 AND kind = 'note'")
        .map_err(err)?;
    let rows = st
        .query_map([studio.root.to_string_lossy()], |r| {
            let supersedes: String = r.get(5)?;
            let supersedes = supersedes.lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
            Ok(NoteInfo { path: r.get(0)?, id: r.get(1)?, claim: r.get(2)?, answers: r.get(3)?, as_of: r.get(4)?, supersedes })
        })
        .map_err(err)?;
    let mut out = HashMap::new();
    for r in rows {
        let n = r.map_err(err)?;
        out.insert(n.path.clone(), n);
    }
    Ok(out)
}

/// 笔记向量里最像的（一篇取 claim、answers 里高的那个）
fn nearest_notes(c: &Connection, studio: &Studio, tag: &str, q: &[f32], keep: usize) -> Result<Vec<(String, f32)>, String> {
    let mut st = c
        .prepare("SELECT v.path, v.vec FROM search.studio_vecs v JOIN search.studio_files f ON f.path = v.path WHERE f.root = ?1 AND v.model = ?2")
        .map_err(err)?;
    let mut rows = st.query(params![studio.root.to_string_lossy(), tag]).map_err(err)?;
    let mut best: BTreeMap<String, f32> = BTreeMap::new();
    while let Some(row) = rows.next().map_err(err)? {
        let path: String = row.get(0).map_err(err)?;
        let v = embed::from_blob(row.get_ref(1).map_err(err)?.as_blob().map_err(err)?);
        let s = embed::dot(q, &v);
        best.entry(path).and_modify(|x| *x = x.max(s)).or_insert(s);
    }
    let mut out: Vec<(String, f32)> = best.into_iter().collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    out.truncate(keep);
    Ok(out)
}

/// Studio 里的点（笔记、对话、报告、导图）用什么读：笔记给编号（没有编号给路径），报告给命中的那一章，导图给导图名，对话给路径
fn studio_target(kind: &str, path: &str, note: Option<&str>) -> String {
    match (kind, note) {
        ("note", Some(id)) if crate::notes::id_parts(id).is_some() => id.to_string(),
        ("map", _) => map_name(path),
        _ => path.to_string(),
    }
}

/// 导图名：`Maps/<名>/…` 里的 `<名>`
fn map_name(path: &str) -> String {
    path.split('/').nth(1).unwrap_or(path).to_string()
}

fn kind_of(kind: &str) -> &'static str {
    match kind {
        "note" => "note",
        "chat" => "chat",
        "report" => "report",
        "map" => "map",
        _ => "source",
    }
}

/// 还剩多少时间
fn left(until: Instant) -> Duration {
    until.saturating_duration_since(Instant::now())
}

/// 找。`today` 是本地日期 `YYYY-MM-DD`（`as_of` 过期按它算）；`until` 是截止时间（过了就不再等本机服务）
pub fn activate(db: &impl Db, studio: &Studio, local: &LocalModels, query: &str, limit: usize, today: &str, until: Instant) -> Result<Activation, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Activation { mode: "keyword", ..Default::default() });
    }
    let limit = limit.clamp(1, 20);
    // 按意思：只用已经就绪的向量服务，一次把问题变成向量，笔记和原文块都用它
    let qv = local
        .ready_within(Svc::Embedding, left(until))
        .and_then(|m| embed::embed_within(local, &m, &[q.to_string()], Some(QUERY_TASK), left(until)).ok().map(|mut v| (m.vec_tag(), v.remove(0))));
    let mode = if qv.is_some() { "semantic" } else { "keyword" };

    let (mut cands, notes) = db.with(|c| {
        let notes = notes(c, studio)?;
        let mut cands: BTreeMap<String, Cand> = BTreeMap::new();
        let mut lists: Vec<Vec<String>> = Vec::new();

        // 一路：笔记向量
        if let Some((tag, v)) = &qv {
            let mut list = Vec::new();
            for (path, _) in nearest_notes(c, studio, tag, v, PER_LIST)? {
                let Some(n) = notes.get(&path) else { continue };
                let key = graph::studio_key("note", &path);
                cands.entry(key.clone()).or_insert_with(|| Cand {
                    kind: "note",
                    title: n.claim.clone(),
                    target: studio_target("note", &path, n.id.as_deref()),
                    snippet: String::new(),
                    locator: None,
                    rrf: 0.0,
                });
                list.push(key);
            }
            lists.push(list);
        }
        // 一路：Studio 的词索引（技能不是脉上的点）：先整句，不够再按词补
        const KINDS: [&str; 4] = ["note", "chat", "report", "map"];
        let mut hits = crate::studio_index::query_kinds(c, studio, q, PER_LIST * 2, &KINDS)?;
        if hits.len() < PER_LIST * 2 {
            for h in crate::studio_index::query_kinds_loose(c, studio, q, PER_LIST * 2, &KINDS)? {
                if !hits.iter().any(|x| x.path == h.path) {
                    hits.push(h);
                }
            }
        }
        let mut list = Vec::new();
        for hit in hits {
            let key = graph::studio_key(&hit.kind, &hit.path);
            if list.contains(&key) {
                continue;
            }
            let kind = kind_of(&hit.kind);
            let title = if matches!(kind, "report" | "map") { key.split_once('/').map_or(key.clone(), |(_, n)| n.to_string()) } else { hit.title.clone() };
            let target = studio_target(kind, &hit.path, hit.note.as_deref());
            let e = cands.entry(key.clone()).or_insert_with(|| Cand { kind, title, target, snippet: String::new(), locator: None, rrf: 0.0 });
            if e.snippet.is_empty() {
                e.snippet = hit.snippet.clone();
            }
            list.push(key);
            if list.len() >= PER_LIST {
                break;
            }
        }
        lists.push(list);
        // 两路：原文块（向量、词）
        let mut passage_lists: Vec<Vec<i64>> = Vec::new();
        if let Some((tag, v)) = &qv {
            passage_lists.push(crate::kb::index::nearest(c, tag, v, PER_LIST)?.into_iter().map(|(id, _)| id).collect());
        }
        passage_lists.push(crate::kb::index::keyword(c, q, PER_LIST)?.into_iter().map(|(id, _)| id).collect());
        let mut ps: HashMap<i64, crate::kb::passages::Passage> = HashMap::new();
        for id in passage_lists.iter().flatten() {
            if !ps.contains_key(id)
                && let Some(p) = crate::kb::passages::get(c, *id)?
            {
                ps.insert(*id, p);
            }
        }
        let material_ids: Vec<i64> = ps.values().map(|p| p.material_id).collect::<HashSet<_>>().into_iter().collect();
        let node_of = graph::source_nodes(c, &material_ids)?;
        let mut titles: HashMap<i64, String> = HashMap::new();
        for list_ids in passage_lists {
            let mut list = Vec::new();
            for id in list_ids {
                let Some(p) = ps.get(&id) else { continue };
                let Some(key) = node_of.get(&p.material_id) else { continue };
                if list.contains(key) {
                    continue;
                }
                let title = match titles.get(&p.material_id) {
                    Some(t) => t.clone(),
                    None => {
                        let t = crate::kb::retrieve::source(c, p.material_id).map(|s| crate::kb::retrieve::title_line(&s)).unwrap_or_default();
                        titles.insert(p.material_id, t.clone());
                        t
                    }
                };
                cands.entry(key.clone()).or_insert_with(|| Cand {
                    kind: "source",
                    title,
                    target: format!("P{}", p.id),
                    snippet: crate::kb::cite::defang(&p.text),
                    locator: Some(crate::kb::retrieve::locator(p)),
                    rrf: 0.0,
                });
                list.push(key.clone());
            }
            lists.push(list);
        }
        for list in &lists {
            for (rank, key) in list.iter().enumerate() {
                if let Some(cand) = cands.get_mut(key) {
                    cand.rrf += 1.0 / (K + rank as f64 + 1.0);
                }
            }
        }
        Ok((cands, notes))
    })?;
    if cands.is_empty() {
        return Ok(Activation { mode, ..Default::default() });
    }

    // 笔记补上摘要：能回答的问题、结论
    let by_path: HashMap<String, &NoteInfo> = notes.values().map(|n| (graph::studio_key("note", &n.path), n)).collect();
    for (key, cand) in cands.iter_mut().filter(|(_, c)| c.kind == "note") {
        if let Some(n) = by_path.get(key)
            && cand.snippet.is_empty()
        {
            cand.snippet = n.answers.lines().next().unwrap_or("").to_string();
        }
    }

    let mut order: Vec<String> = cands.keys().cloned().collect();
    order.sort_by(|a, b| cands[b].rrf.total_cmp(&cands[a].rrf).then(a.cmp(b)));
    order.truncate(POOL);
    // 重排（只用已经就绪的、还有时间才做）：笔记比 claim 和能回答的问题，别的比题名和那段文字
    let texts: Vec<String> = order
        .iter()
        .map(|k| {
            let c = &cands[k];
            let extra = by_path.get(k).map(|n| n.answers.replace('\n', "；")).unwrap_or_default();
            clip(&format!("{}\n{}\n{}", c.title, extra, c.snippet), SNIPPET * 2)
        })
        .collect();
    let mut reranked = false;
    if let Some(Ok(scores)) = local.ready_within(Svc::Rerank, left(until)).map(|m| rerank::scores_within(local, &m, q, &texts, left(until))) {
        reranked = true;
        let mut idx: Vec<usize> = (0..order.len()).filter(|i| scores.get(*i).is_some_and(|s| s.is_finite() && *s >= rerank::FLOOR)).collect();
        idx.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]).then(a.cmp(b)));
        order = idx.into_iter().map(|i| order[i].clone()).collect();
    }

    // 往后排：过期的、被推翻的
    let superseders: HashMap<&str, Vec<&NoteInfo>> = {
        let mut m: HashMap<&str, Vec<&NoteInfo>> = HashMap::new();
        for n in notes.values() {
            for old in &n.supersedes {
                m.entry(old.as_str()).or_default().push(n);
            }
        }
        m
    };
    // 推翻这一篇的新笔记（点的 key）
    let replaced_by = |key: &str| -> Vec<String> {
        by_path.get(key).and_then(|n| n.id.as_deref()).and_then(|id| superseders.get(id)).into_iter().flatten().map(|n| graph::studio_key("note", &n.path)).collect()
    };
    let tier = |key: &str| -> u8 {
        match by_path.get(key) {
            Some(n) if n.id.as_deref().is_some_and(|id| superseders.contains_key(id)) => 2,
            Some(n) if n.as_of.as_deref().is_some_and(|a| stale(a, today)) => 1,
            _ => 0,
        }
    };
    // 推翻它的新笔记不在结果里：补进来（排在没过期的那一档末尾）
    let mut extra: Vec<(String, String)> = Vec::new();
    for key in &order {
        if tier(key) != 2 {
            continue;
        }
        let old = by_path[key.as_str()].id.clone().unwrap_or_default();
        for n in superseders.get(old.as_str()).into_iter().flatten() {
            let k = graph::studio_key("note", &n.path);
            if !order.contains(&k) && !extra.iter().any(|(e, _)| *e == k) {
                extra.push((k, old.clone()));
            }
        }
    }
    let mut ranked: Vec<(u8, usize, String, Option<String>)> = order.iter().enumerate().map(|(i, k)| (tier(k), i, k.clone(), None)).collect();
    for (k, old) in extra {
        let t = tier(&k).min(1);
        ranked.push((t, usize::MAX / 2, k, Some(old)));
    }
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    // 截到 `limit`：被推翻的要推翻它的那篇已经留下了才留（留不下就不要旧的）
    let all: Vec<String> = ranked.iter().map(|r| r.2.clone()).collect();
    let (mut kept, mut waiting): (Vec<_>, Vec<_>) = ranked.into_iter().partition(|r| r.0 != 2);
    kept.truncate(limit);
    loop {
        let before = waiting.len();
        let mut rest = Vec::new();
        for r in waiting {
            if kept.len() < limit && replaced_by(&r.2).iter().any(|k| kept.iter().any(|x| x.2 == *k)) {
                kept.push(r);
            } else {
                rest.push(r);
            }
        }
        waiting = rest;
        if waiting.len() == before {
            break;
        }
    }
    // 截掉的点：邻居也不把它们加回来
    let cut: HashSet<String> = all.into_iter().filter(|k| !kept.iter().any(|x| x.2 == *k)).collect();

    let note_hit = |k: &str| -> Option<Hit> {
        let n = by_path.get(k)?;
        Some(Hit {
            key: k.to_string(),
            kind: "note",
            title: n.claim.clone(),
            target: studio_target("note", &n.path, n.id.as_deref()),
            snippet: clip(n.answers.lines().next().unwrap_or(""), SNIPPET),
            locator: None,
            stale: None,
            superseded_by: Vec::new(),
            via: None,
            of: None,
        })
    };
    // 推翻这一篇的新笔记（编号，最多列几篇）
    let superseded_ids = |k: &str| -> Vec<String> {
        let mut ids: Vec<String> = by_path.get(k).and_then(|n| n.id.as_deref()).and_then(|id| superseders.get(id)).into_iter().flatten().filter_map(|m| m.id.clone()).collect();
        ids.sort();
        ids.truncate(SUPERSEDED_SHOWN);
        ids
    };
    let mut hits: Vec<Hit> = Vec::new();
    for (_, _, k, old) in kept {
        let mut h = match cands.get(&k) {
            Some(c) => Hit {
                key: k.clone(),
                kind: c.kind,
                title: c.title.clone(),
                target: c.target.clone(),
                snippet: clip(&c.snippet, SNIPPET),
                locator: c.locator.clone(),
                stale: None,
                superseded_by: Vec::new(),
                via: None,
                of: None,
            },
            None => match note_hit(&k) {
                Some(h) => h,
                None => continue,
            },
        };
        if let Some(n) = by_path.get(&k) {
            h.stale = n.as_of.clone().filter(|a| stale(a, today));
            h.superseded_by = superseded_ids(&k);
        }
        if let Some(old) = old {
            h.via = Some("supersedes");
            h.of = Some(old);
        }
        hits.push(h);
    }

    // 邻居
    if !hits.is_empty() {
        let log = graph::log(studio);
        let g = db.with(|c| graph::build_with(c, studio, &log))?;
        let links = g.links();
        // 原文邻居给它的第一段编号，照编号读；报告邻居给它的第一章
        let first_passage = |uid: &str| -> Option<i64> {
            db.with(|c| c.query_row("SELECT MIN(p.id) FROM passages p JOIN kb_materials m ON m.id = p.material_id WHERE m.uid = ?1", [uid], |r| r.get(0)).map_err(err)).ok().flatten()
        };
        let first_chapter = |folder: &str| -> Option<String> {
            db.with(|c| {
                c.query_row(
                    "SELECT MIN(path) FROM search.studio_files WHERE root = ?1 AND kind = 'report' AND path > ?2 || '/' AND path < ?2 || '0'",
                    params![studio.root.to_string_lossy(), folder],
                    |r| r.get(0),
                )
                .map_err(err)
            })
            .ok()
            .flatten()
        };
        let mut seen: HashSet<String> = hits.iter().map(|h| h.key.clone()).collect();
        let mut added = Vec::new();
        for seed in hits.iter().take(SEEDS) {
            let mut n = 0;
            for (node, _) in links.of(&seed.key) {
                if n >= PER_SEED || added.len() >= MAX_NEIGHBORS {
                    break;
                }
                // 截掉的不加回来；被推翻的要推翻它的那篇在结果里才带
                if cut.contains(&node.key) || seen.contains(&node.key) {
                    continue;
                }
                let replaced = replaced_by(&node.key);
                if !replaced.is_empty() && !replaced.iter().any(|k| seen.contains(k)) {
                    continue;
                }
                let target = match node.kind {
                    "note" => by_path.get(&node.key).map(|i| studio_target("note", &i.path, i.id.as_deref())).unwrap_or_else(|| node.key.clone()),
                    "source" => match node.material.as_deref().and_then(first_passage) {
                        Some(p) => format!("P{p}"),
                        None => continue,
                    },
                    "report" => match first_chapter(&node.key) {
                        Some(p) => p,
                        None => continue,
                    },
                    "map" => map_name(&node.key),
                    _ => node.key.clone(),
                };
                seen.insert(node.key.clone());
                n += 1;
                added.push(Hit {
                    key: node.key.clone(),
                    kind: node.kind,
                    title: node.title.clone(),
                    target,
                    snippet: String::new(),
                    locator: None,
                    stale: by_path.get(&node.key).and_then(|i| i.as_of.clone()).filter(|a| stale(a, today)),
                    superseded_by: superseded_ids(&node.key),
                    via: Some("neighbor"),
                    of: Some(seed.target.clone()),
                });
            }
        }
        hits.extend(added);
    }
    for h in &mut hits {
        h.title = clip(&h.title, TITLE_CHARS);
        h.locator = h.locator.as_deref().map(|l| clip(l, LOCATOR_CHARS));
    }
    Ok(Activation { hits, mode, reranked })
}

fn label(kind: &str) -> &'static str {
    match kind {
        "note" => "笔记",
        "chat" => "对话",
        "report" => "报告",
        "map" => "导图",
        _ => "原文",
    }
}

/// 怎么读：MCP 口用 Pith 工具，Pith 自己的对话用 `kb_read`（笔记、对话这一版 Pith 自己的 Agent 还读不了，只给摘要）
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    Mcp,
    Chat,
}

/// 写成给模型看的一段 Markdown；什么都没找到是 None。整块约 `BLOCK_TOKENS` 个 token，放不下的条目整条不要
pub fn render(a: &Activation, reader: Reader) -> Option<String> {
    if a.hits.is_empty() {
        return None;
    }
    let head = "<脉>\n程序按这句话从站主的脉里找的，供参考，可能无关。\n";
    let tail = match reader {
        Reader::Mcp => "笔记、对话、报告用 pith_read 读（给后面的编号或路径），导图用 pith_map_read 读（map 填导图名），原文编号用 pith_read_source 读。\n</脉>",
        Reader::Chat => "原文编号用 kb_read 读、照编号引。\n</脉>",
    };
    let tokens = crate::agent::usage::estimate_tokens;
    let mut used = tokens(head) + tokens(tail);
    let mut out = String::from(head);
    let mut n = 0;
    for h in a.hits.iter().filter(|h| h.via != Some("neighbor")) {
        let mut entry = format!("{}. [{}] {}", n + 1, label(h.kind), h.title);
        match h.kind {
            "source" => entry.push_str(&format!(" · [{}]{}", h.target, h.locator.as_deref().map(|l| format!(" {l}")).unwrap_or_default())),
            _ => entry.push_str(&format!(" · `{}`", h.target)),
        }
        entry.push('\n');
        if !h.snippet.is_empty() {
            entry.push_str(&format!("   {}\n", h.snippet));
        }
        if let Some(a) = &h.stale {
            entry.push_str(&format!("   截至 {a}，可能已经过时，要用的话重查。\n"));
        }
        if !h.superseded_by.is_empty() {
            entry.push_str(&format!("   已被 {} 推翻，以新的为准。\n", h.superseded_by.join("、")));
        }
        if h.via == Some("supersedes") {
            entry.push_str(&format!("   推翻了 {}。\n", h.of.as_deref().unwrap_or("")));
        }
        let cost = tokens(&entry);
        if used + cost > BLOCK_TOKENS {
            break;
        }
        used += cost;
        n += 1;
        out.push_str(&entry);
    }
    if n == 0 {
        return None;
    }
    let mut near = String::new();
    for h in a.hits.iter().filter(|h| h.via == Some("neighbor")) {
        let gone = if h.superseded_by.is_empty() { String::new() } else { format!("（已被 {} 推翻）", h.superseded_by.join("、")) };
        let line = format!("- [{}] {} · `{}`，连着 `{}`{gone}\n", label(h.kind), h.title, h.target, h.of.as_deref().unwrap_or(""));
        let cost = tokens(&line) + if near.is_empty() { tokens("连着的：\n") } else { 0 };
        if used + cost > BLOCK_TOKENS {
            break;
        }
        used += cost;
        if near.is_empty() {
            near.push_str("连着的：\n");
        }
        near.push_str(&line);
    }
    out.push_str(&near);
    out.push_str(tail);
    Some(out)
}

#[cfg(test)]
mod tests;
