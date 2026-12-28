//! 激活（3.2.0 第 2 期）：给一句话，本机按意思 + 按词从脉里找最相关的点，再带上邻居。不调语言模型、不花钱。
//!
//! - **四路候选**：笔记的 `claim`、`answers` 向量（`studio_vecs`，问题对问题）；Studio 的词索引（笔记、对话、报告、导图、演示、实验；
//!   笔记的「结论 / Conclusion」一栏权重高）；原文块的向量和词索引（`kb::index`）。块换成它所在的点（`graph::source_nodes`）。
//! - **合并**：四路各自的名次按 RRF 加起来（`1 / (60 + 名次)`），取前 `POOL` 个点；本机重排能用就用重排的分重排一次、
//!   低于 `rerank::FLOOR` 的不要，不能用就照 RRF。`POOL` 是实测定的：激活每句都跑，短文字 16 条一批约 0.6 秒（`docs/decisions/kb-chat.md`）。
//! - **往后排**：笔记 `as_of` 早于一年前的排在没过期的后面，并提示可能要重查；被别的笔记 `supersedes` 的排到最后，
//!   推翻它的新笔记一定带上（不在结果里就补进来）。
//! - **邻居**：前 `SEEDS` 个点在脉上连着的点，每个最多 `PER_SEED` 个，一共最多 `MAX_NEIGHBORS` 个，排在后面、标明连着谁。
//! - 用在两处：Pith 对话每句自动做（`chat::run`，放在站主那句前面，存进 `sent`，不改系统提示）；两个 MCP 口的 `pith_activate`。
//! - **不挡发送**：整次一个截止时间（`BUDGET`）；只用已经就绪的本机服务，不为激活去启动；向量来不及走词索引，重排来不及照 RRF；
//!   到点还在跑的 SQLite 查询打断（`bounded`）。
//! - **`<脉>` 有上限**：整块约 `BLOCK_TOKENS` 个 token（和对话同一个估法），按完整条目取舍；题名、位置、推翻名单各有上限。

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};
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
    pub tool: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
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
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() > 3 || parts[0].len() != 4 || parts[1..].iter().any(|p| p.len() != 2)
        || parts.iter().any(|p| !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let y: i32 = parts[0].parse().ok().filter(|y| (1000..=9999).contains(y))?;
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
    (s.len() == 10).then(|| last_day(s)).flatten()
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
        .prepare("SELECT v.path, v.vec FROM search.studio_vecs v JOIN search.studio_files f ON f.path = v.path WHERE f.root = ?1 AND f.kind = 'note' AND v.model = ?2")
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

/// Studio 里的笔记给编号（没有编号给路径），报告给命中的那一章，对话给路径，实验给文件夹
fn studio_target(kind: &str, path: &str, note: Option<&str>) -> String {
    match (kind, note) {
        ("note", Some(id)) if crate::notes::id_parts(id).is_some() => id.to_string(),
        ("lab", _) => graph::studio_key(kind, path),
        _ => path.to_string(),
    }
}

fn kind_of(kind: &str) -> &'static str {
    match kind {
        "note" => "note",
        "chat" => "chat",
        "report" => "report",
        "deck" => "deck",
        "map" => "map",
        "lab" => "lab",
        _ => "source",
    }
}

/// 原文块合到各自的点。同一个点只用一路里排最前的块。
fn source_candidates(c: &Connection, node_of: &HashMap<i64, String>, ids: impl IntoIterator<Item = i64>) -> Result<Vec<(String, Cand)>, String> {
    let mut passages = Vec::new();
    for id in ids {
        if let Some(p) = crate::kb::passages::get(c, id)? {
            passages.push(p);
        }
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in passages {
        let Some(key) = node_of.get(&p.material_id) else { continue };
        if !seen.insert(key) {
            continue;
        }
        let title = crate::kb::retrieve::source(c, p.material_id).map(|s| crate::kb::retrieve::title_line(&s)).unwrap_or_default();
        let rrf = 1.0 / (K + out.len() as f64 + 1.0);
        out.push((key.clone(), Cand {
            kind: "source",
            title,
            target: format!("P{}", p.id),
            snippet: crate::kb::cite::defang(&p.text),
            locator: Some(crate::kb::retrieve::locator(&p)),
            rrf,
        }));
    }
    Ok(out)
}

/// 调用方取 Studio 的位置也只等库锁到 `until`：等不到交回 None，这次不激活；库没打开时和 `AppState::studio` 一样用默认的位置
pub fn studio_until(state: &crate::AppState, until: Instant) -> Option<Studio> {
    match state.with_until(until, |c| Ok(crate::studio::resolve(c, &state.paths.root))) {
        Ok(found) => found,
        Err(_) => Some(Studio::new(crate::studio::default_root(&state.paths.root))),
    }
}

/// 按词那一步晚了也给这么久（空闲的库锁到点仍可立即拿，查询本身也要有个头）
const KEYWORD_GRACE: Duration = Duration::from_secs(1);

/// 手里有库锁时跑 `f`，到 `until` 还没跑完就打断这条连接上正在跑的 SQLite 查询，当来不及（None）。
/// 只在 `f` 还没结束时打断：结束先记下，打断的那边同一把锁里看过才动手，不会打断后来拿锁的别人
fn bounded<T>(c: &Connection, until: Instant, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<Option<T>, String> {
    let handle = c.get_interrupt_handle();
    let done = &std::sync::Mutex::new(false);
    let (wake, wait) = std::sync::mpsc::channel::<()>();
    let out = std::thread::scope(|s| {
        s.spawn(move || {
            if wait.recv_timeout(until.saturating_duration_since(Instant::now())).is_err() {
                let done = done.lock().unwrap_or_else(|e| e.into_inner());
                if !*done {
                    handle.interrupt();
                }
            }
        });
        let out = f(c);
        *done.lock().unwrap_or_else(|e| e.into_inner()) = true;
        let _ = wake.send(());
        out
    });
    match out {
        Err(_) if Instant::now() >= until => Ok(None),
        out => out.map(Some),
    }
}

/// 找。`today` 是本地日期 `YYYY-MM-DD`（`as_of` 过期按它算）；`until` 是各可选阶段共用的截止时间。
pub fn activate(db: &impl Db, studio: &Studio, local: &LocalModels, query: &str, limit: usize, today: &str, until: Instant) -> Result<Activation, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Activation { mode: "keyword", ..Default::default() });
    }
    let limit = limit.clamp(1, 20);
    // 先拿按词结果。本机服务或后续库锁来不及，手上已有结果可用。
    let keyword_until = until.max(Instant::now() + KEYWORD_GRACE);
    let Some((mut cands, notes, node_of)) = db.with_until(until, |c| bounded(c, keyword_until, |c| {
        let notes = notes(c, studio)?;
        let mut cands: BTreeMap<String, Cand> = BTreeMap::new();

        // 一路：Studio 的词索引（技能不是脉上的点）：先整句，不够再按词补
        const KINDS: [&str; 6] = ["note", "chat", "report", "map", "deck", "lab"];
        let mut hits = crate::studio_index::query_kinds(c, studio, q, PER_LIST * 2, &KINDS)?;
        if hits.len() < PER_LIST * 2 {
            for h in crate::studio_index::query_kinds_loose(c, studio, q, PER_LIST * 2, &KINDS)? {
                if !hits.iter().any(|x| x.key == h.key) {
                    hits.push(h);
                }
            }
        }
        for hit in hits {
            let key = hit.key;
            let kind = kind_of(&hit.kind);
            // 冲突稿和原图差不多，不给（脉页上照旧）
            if kind == "map" && crate::maps::conflict_of(studio, &hit.title).is_some() {
                continue;
            }
            let title = hit.title;
            let target = if kind == "map" { title.clone() } else { studio_target(kind, &hit.path, hit.note.as_deref()) };
            let rrf = 1.0 / (K + cands.len() as f64 + 1.0);
            cands.insert(key, Cand { kind, title, target, snippet: hit.snippet, locator: None, rrf });
            if cands.len() >= PER_LIST {
                break;
            }
        }
        let ids = crate::kb::index::keyword(c, q, PER_LIST)?.into_iter().map(|(id, _)| id);
        let node_of = graph::source_nodes(c)?;
        cands.extend(source_candidates(c, &node_of, ids)?);
        Ok((cands, notes, node_of))
    }))?.flatten() else {
        return Ok(Activation { mode: "keyword", ..Default::default() });
    };

    // 一次把问题变成向量，笔记和原文块都用它。
    let mut mode = "keyword";
    if let Some(m) = local.ready_until(Svc::Embedding, until)
        && let Ok(v) = embed::embed_within(local, &m, &[q.to_string()], Some(QUERY_TASK), Some(until))
        && Instant::now() < until
        && let Some((note_hits, sources)) = db.with_until(until, |c| bounded(c, until, |c| {
            if Instant::now() >= until {
                return Ok(None);
            }
            let tag = m.vec_tag();
            let notes = nearest_notes(c, studio, &tag, &v[0], PER_LIST)?;
            if Instant::now() >= until {
                return Ok(None);
            }
            let ids = crate::kb::index::nearest(c, &tag, &v[0], PER_LIST)?.into_iter().map(|(id, _)| id);
            let sources = source_candidates(c, &node_of, ids)?;
            Ok((Instant::now() < until).then_some((notes, sources)))
        }))?.flatten().flatten()
    {
        mode = "semantic";
        for (rank, (path, _)) in note_hits.into_iter().filter(|(path, _)| notes.contains_key(path)).enumerate() {
            let n = &notes[&path];
            let key = graph::studio_key("note", &path);
            let e = cands.entry(key).or_insert_with(|| Cand {
                kind: "note",
                title: n.claim.clone(),
                target: studio_target("note", &path, n.id.as_deref()),
                snippet: String::new(),
                locator: None,
                rrf: 0.0,
            });
            e.rrf += 1.0 / (K + rank as f64 + 1.0);
        }
        for (key, mut source) in sources {
            source.rrf += cands.get(&key).map_or(0.0, |c| c.rrf);
            cands.insert(key, source);
        }
    }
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
    let mut reranked = false;
    if let Some(m) = local.ready_until(Svc::Rerank, until) && Instant::now() < until
        && let Ok(scores) = {
            let texts: Vec<String> = order.iter().map(|k| {
                let c = &cands[k];
                let extra = by_path.get(k).map(|n| n.answers.replace('\n', "；")).unwrap_or_default();
                crate::text::short(&format!("{}\n{}\n{}", c.title, extra, c.snippet), SNIPPET * 2)
            }).collect();
            rerank::scores_within(local, &m, q, &texts, Some(until))
        }
        && Instant::now() < until
    {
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
        for replacements in m.values_mut() {
            replacements.sort_by(|a, b| a.path.cmp(&b.path));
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
    // 先沿取代关系补全，补进来的笔记照自己的档位排。
    let mut seen: HashSet<String> = order.iter().cloned().collect();
    let mut ranked: Vec<_> = order.into_iter().map(|k| (tier(&k), k, None)).collect();
    let mut i = 0;
    while i < ranked.len() {
        let key = &ranked[i].1;
        if let Some(old) = by_path.get(key).and_then(|n| n.id.as_ref()) {
            for k in replaced_by(key) {
                if seen.insert(k.clone()) {
                    ranked.push((tier(&k), k, Some(old.clone())));
                }
            }
        }
        i += 1;
    }
    ranked.sort_by_key(|r| r.0);
    let (mut kept, mut waiting): (Vec<_>, Vec<_>) = ranked.into_iter().partition(|r| r.0 != 2);
    kept.truncate(limit);
    let mut kept_keys: HashSet<String> = kept.iter().map(|r| r.1.clone()).collect();
    while kept.len() < limit && !waiting.is_empty() {
        let before = waiting.len();
        let mut rest = Vec::new();
        for r in waiting {
            if kept.len() < limit && replaced_by(&r.1).iter().any(|k| kept_keys.contains(k)) {
                kept_keys.insert(r.1.clone());
                kept.push(r);
            } else {
                rest.push(r);
            }
        }
        waiting = rest;
        if waiting.len() != before {
            continue;
        }
        // 等不到先留下的取代者时，找一个放得下的环，整圈留下。
        let waiting_keys: HashSet<&str> = waiting.iter().map(|r| r.1.as_str()).collect();
        let mut cycle = HashSet::new();
        'find: for (_, start, _) in &waiting {
            let mut queue = VecDeque::from([start.clone()]);
            let mut parent = HashMap::new();
            while let Some(k) = queue.pop_front() {
                let next = replaced_by(&k);
                if next.contains(start) {
                    cycle.insert(start.clone());
                    let mut at = &k;
                    while at != start {
                        cycle.insert(at.clone());
                        at = &parent[at];
                    }
                    if cycle.len() <= limit - kept.len() {
                        break 'find;
                    }
                    cycle.clear();
                    break;
                }
                for n in next {
                    if waiting_keys.contains(n.as_str()) && !parent.contains_key(&n) {
                        parent.insert(n.clone(), k.clone());
                        queue.push_back(n);
                    }
                }
            }
        }
        if cycle.is_empty() {
            break;
        }
        for r in waiting.extract_if(.., |r| cycle.contains(&r.1)) {
            kept_keys.insert(r.1.clone());
            kept.push(r);
        }
    }
    // 截掉的点：邻居也不把它们加回来
    seen.retain(|k| !kept_keys.contains(k));
    let cut = seen;

    let note_hit = |k: &str| -> Option<Hit> {
        let n = by_path.get(k)?;
        Some(Hit {
            key: k.to_string(),
            kind: "note",
            title: n.claim.clone(),
            target: studio_target("note", &n.path, n.id.as_deref()),
            tool: "pith_read",
            path: Some(n.path.clone()),
            snippet: crate::text::short(n.answers.lines().next().unwrap_or(""), SNIPPET),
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
    for (_, k, old) in kept {
        let mut h = match cands.get(&k) {
            Some(c) => Hit {
                key: k.clone(),
                kind: c.kind,
                title: c.title.clone(),
                target: c.target.clone(),
                tool: read_tool(c.kind, &c.target),
                path: matches!(c.kind, "report" | "deck" | "chat").then(|| c.target.clone()),
                snippet: crate::text::short(&c.snippet, SNIPPET),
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
    if !hits.is_empty() && Instant::now() < until
        && let Some(g) = {
            let log = graph::log(studio);
            db.with_until(until, |c| bounded(c, until, |c| {
                if Instant::now() < until { graph::build_with(c, studio, &log).map(Some) } else { Ok(None) }
            }))?.flatten().flatten()
        }
        && Instant::now() < until
    {
        let links = g.links();
        // 原文邻居给它的第一段编号，照编号读；报告邻居优先给连线所在章
        let first_passage = |uid: &str| -> Option<i64> {
            db.with_until(until, |c| bounded(c, until, |c| {
                if Instant::now() >= until { return Ok(None); }
                c.query_row("SELECT MIN(p.id) FROM passages p JOIN kb_materials m ON m.id = p.material_id WHERE m.uid = ?1", [uid], |r| r.get(0)).map_err(err)
            })).ok().flatten().flatten().flatten()
        };
        let chapter = |folder: &str, seed: &str| -> Option<String> {
            let linked = g.chapters.get(&(seed.to_string(), folder.to_string()));
            if let Some(paths) = linked && paths.len() == 1 { return paths.first().cloned(); }
            db.with_until(until, |c| bounded(c, until, |c| {
                if Instant::now() >= until { return Ok(None); }
                let root = studio.root.to_string_lossy();
                if folder.starts_with("Reports/") {
                    let paths = linked.map(serde_json::to_string).transpose().map_err(err)?;
                    let parsed = crate::search::parse_query(q);
                    let exact = (!parsed.fts.is_empty()).then(|| parsed.expr());
                    for query in [exact, crate::search::loose_query(q)].into_iter().flatten() {
                        if Instant::now() >= until { return Ok(None); }
                        let hit = c.query_row(
                            "SELECT f.path FROM search.studio_fts s JOIN search.studio_files f ON f.rowid=s.rowid
                             WHERE f.root=?1 AND f.kind='report' AND f.path > ?2 || '/' AND f.path < ?2 || '0'
                               AND (?3 IS NULL OR f.path IN (SELECT value FROM json_each(?3))) AND studio_fts MATCH ?4
                             ORDER BY bm25(studio_fts, 8, 4, 1), f.path LIMIT 1",
                            params![root, folder, paths, query], |r| r.get(0),
                        ).optional().map_err(err)?;
                        if hit.is_some() { return Ok(hit); }
                    }
                    if let Some(paths) = linked { return Ok(paths.first().cloned()); }
                }
                c.query_row(
                    "SELECT MIN(path) FROM search.studio_files WHERE root=?1 AND kind IN ('report','deck') AND (path=?2 OR (path > ?2 || '/' AND path < ?2 || '0'))",
                    params![root, folder], |r| r.get(0),
                ).map_err(err)
            })).ok().flatten().flatten().flatten()
        };
        let mut seen: HashSet<String> = hits.iter().map(|h| h.key.clone()).collect();
        let mut added = Vec::new();
        for seed in hits.iter().take(SEEDS) {
            let mut n = 0;
            for (node, _) in links.of(&seed.key) {
                if n >= PER_SEED || added.len() >= MAX_NEIGHBORS || Instant::now() >= until {
                    break;
                }
                // 截掉的不加回来；被推翻的要推翻它的那篇在结果里才带
                if cut.contains(&node.key) || seen.contains(&node.key)
                    || (node.kind == "map" && crate::maps::conflict_of(studio, &node.title).is_some())
                {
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
                    "report" | "deck" => match chapter(&node.key, &seed.key) {
                        Some(p) => p,
                        None => continue,
                    },
                    "map" => node.title.clone(),
                    _ => node.key.clone(),
                };
                if Instant::now() >= until {
                    break;
                }
                seen.insert(node.key.clone());
                n += 1;
                added.push(Hit {
                    key: node.key.clone(),
                    kind: node.kind,
                    title: node.title.clone(),
                    tool: read_tool(node.kind, &target),
                    path: matches!(node.kind, "report" | "deck" | "chat").then(|| target.clone()),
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
        h.title = crate::text::short(&h.title, TITLE_CHARS);
        h.locator = h.locator.as_deref().map(|l| crate::text::short(l, LOCATOR_CHARS));
    }
    Ok(Activation { hits, mode, reranked })
}

fn read_tool(kind: &str, target: &str) -> &'static str {
    match kind {
        "source" => "pith_read_source",
        "map" => "pith_map_read",
        "deck" if crate::studio_index::is_ppt(target) => "ppt_read",
        _ => "pith_read",
    }
}

fn label(kind: &str) -> &'static str {
    match kind {
        "note" => "笔记",
        "chat" => "对话",
        "report" => "报告",
        "deck" => "演示",
        "map" => "导图",
        "lab" => "实验",
        _ => "原文",
    }
}

/// 怎么读：MCP 口和 Pith 自己的对话用的是同一套 Pith 工具（3.4.0 起）；对话里另要照编号引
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
        Reader::Mcp => "Markdown、实验用 pith_read 读，PPT 用 ppt_read，导图用 pith_map_read（map 填导图名），原文编号用 pith_read_source。\n</脉>",
        Reader::Chat => "Markdown、实验用 pith_read 读，PPT 用 ppt_read，原文编号用 pith_read_source 读、照编号引。\n</脉>",
    };
    let tokens = crate::agent::usage::estimate_tokens;
    let mut used = tokens(head) + tokens(tail);
    let mut out = String::from(head);
    let mut n = 0;
    for h in a.hits.iter().filter(|h| h.via != Some("neighbor")) {
        let mut entry = format!("{}. [{}] {}", n + 1, label(h.kind), h.title);
        match h.kind {
            "source" => entry.push_str(&format!(" · [{}]{}", h.target, h.locator.as_deref().map(|l| format!(" {l}")).unwrap_or_default())),
            "deck" => entry.push_str(&format!(" · `{}`（{}）", h.target, h.tool)),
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
            entry.push_str(&format!("   已被 {} 推翻。\n", h.superseded_by.join("、")));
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
        let line = format!("- [{}] {} · `{}`（{}），连着 `{}`{gone}\n", label(h.kind), h.title, h.target, h.tool, h.of.as_deref().unwrap_or(""));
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

#[cfg(test)]
mod regression {
    use super::*;
    use crate::db::tests::{memory_db, temp_dir};
    use crate::local::Mode;
    use std::sync::Mutex;

    fn activate_notes(files: &[(&str, &str, &str)], limit: usize) -> Activation {
        let dir = temp_dir(&format!("act-replacements-{}", files.len()));
        let studio = Studio::new(dir.join("Studio"));
        std::fs::create_dir_all(studio.notes()).unwrap();
        for (id, claim, old) in files {
            std::fs::write(studio.notes().join(format!("{id}.md")), format!(
                "---\nid: n-20261214-{id}\nclaim: {claim}\nsupersedes: {old}\n---\n## 结论\n{claim}\n"
            )).unwrap();
        }
        let c = memory_db();
        crate::studio_index::sync(&c, &studio, &["Notes".into()], false, false).unwrap();
        let local = LocalModels::new(Mode::Off, dir.join("LLM"));
        activate(&Mutex::new(c), &studio, &local, "分层抽样", limit, "2026-12-15", Instant::now()).unwrap()
    }

    #[test]
    fn 只命中旧笔记也展开整条取代链() {
        let a = activate_notes(&[
            ("0001", "分层抽样", ""),
            ("0002", "乙", "n-20261214-0001"),
            ("0003", "丙", "n-20261214-0002"),
        ], LIMIT);
        assert_eq!(a.hits.iter().map(|h| h.target.as_str()).collect::<Vec<_>>(), [
            "n-20261214-0003", "n-20261214-0002", "n-20261214-0001",
        ]);
        assert_eq!(a.hits[0].of.as_deref(), Some("n-20261214-0002"));
        assert_eq!(a.hits[1].superseded_by, ["n-20261214-0003"]);
        assert_eq!(a.hits[2].superseded_by, ["n-20261214-0002"]);
    }

    #[test]
    fn 两篇笔记互相取代时都保留推翻提示() {
        let a = activate_notes(&[
            ("0001", "分层抽样 甲", "n-20261214-0002"),
            ("0002", "分层抽样 乙", "n-20261214-0001"),
        ], LIMIT);
        assert_eq!(a.hits.len(), 2);
        let text = render(&a, Reader::Mcp).unwrap();
        assert!(text.contains("已被 n-20261214-0002 推翻"));
        assert!(text.contains("已被 n-20261214-0001 推翻"));
    }

    #[test]
    fn 过期日期只认完整字段和旧年份下限() {
        let today = "2026-12-15";
        for invalid in ["0000", "0000-01-01", "0999", "2024-01/02", "2024/01.02", "2024/01/02", "2024-1", "2024-01-2"] {
            assert!(!stale(invalid, today), "{invalid}");
        }
        for valid in ["1000", "2024", "2024-02", "2024-02-29"] {
            assert!(stale(valid, today), "{valid}");
        }
    }

    #[test]
    fn 激活到点结束等待被占用的库锁() {
        let dir = temp_dir("act-lock-deadline");
        let state = crate::AppState::init(crate::paths::DataPaths::new(dir.to_path_buf()));
        let studio = state.studio();
        let guard = state.db.lock().unwrap();
        let local = LocalModels::new(Mode::Off, dir.join("LLM"));
        std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            let state = &state;
            scope.spawn(move || {
                let until = Instant::now() + Duration::from_millis(30);
                tx.send(activate(state, &studio, &local, "分层抽样", LIMIT, "2026-12-15", until)).unwrap();
            });
            let result = rx.recv_timeout(Duration::from_secs(1));
            drop(guard);
            assert!(result.unwrap().unwrap().hits.is_empty());
        });
    }

    /// 调用方取 Studio 位置也到点就不等了；锁空着照常取到
    #[test]
    fn 取_studio_位置到点不再等库锁() {
        let dir = temp_dir("act-studio-deadline");
        let state = crate::AppState::init(crate::paths::DataPaths::new(dir.to_path_buf()));
        let studio = state.studio();
        let guard = state.db.lock().unwrap();
        std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            let state = &state;
            scope.spawn(move || tx.send(studio_until(state, Instant::now() + Duration::from_millis(30)).is_none()).unwrap());
            let result = rx.recv_timeout(Duration::from_secs(1));
            drop(guard);
            assert_eq!(result, Ok(true));
        });
        assert_eq!(studio_until(&state, Instant::now() + Duration::from_millis(30)).map(|s| s.root), Some(studio.root));
    }

    /// 拿到库锁以后的 SQLite 查询也到点打断，当来不及；没到点的照常交回，打断不留到下一条查询
    #[test]
    fn 到点打断已经开始的查询() {
        let c = crate::db::tests::memory_db();
        let endless = "WITH RECURSIVE r(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM r) SELECT count(*) FROM r";
        let started = Instant::now();
        let got = bounded(&c, started + Duration::from_millis(50), |c| {
            c.query_row(endless, [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())
        });
        assert_eq!(got, Ok(None));
        assert!(started.elapsed() < Duration::from_secs(5));
        let quick = bounded(&c, Instant::now() + Duration::from_millis(50), |c| {
            c.query_row("SELECT 7", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())
        });
        assert_eq!(quick, Ok(Some(7)));
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(c.query_row("SELECT 8", [], |r| r.get::<_, i64>(0)).unwrap(), 8);
        // 没到点出的错照实交回
        let failed = bounded(&c, Instant::now() + Duration::from_secs(5), |c| {
            c.query_row("SELECT * FROM 没有这张表", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())
        });
        assert!(failed.is_err());
    }
}
