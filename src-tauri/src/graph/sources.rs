//! 材料保留各自的段落编号。按地址归并只影响它在脉上的点和点开读哪份。
use super::*;
use crate::{address, import::intake};

pub(super) struct Sources {
    pub mats: BTreeMap<i64, Material>,
    pub addresses: HashMap<String, i64>,
}

impl Material {
    pub(crate) fn key(&self) -> String {
        source_key(self.item.as_ref().map(|(_, uid, _)| uid.as_str()), &self.uid)
    }

    /// 没归并时它自己那个点的 key：以前存下来的（导图挂的原文）照它认
    pub(crate) fn own_key(&self) -> String {
        source_key(None, &self.actual)
    }

    /// 点开时读的就是这一份
    pub(crate) fn is_reader(&self, id: i64) -> bool {
        self.reader == id
    }
}

/// 跳到了登录、验证、出错页或者首页：不同的网址都会落到这里，不能凭它说是同一篇
fn generic(original: &str, last: &str) -> bool {
    let (Ok(from), Ok(to)) = (tauri::Url::parse(original), tauri::Url::parse(last)) else { return false };
    let bare = |u: &tauri::Url| u.path().trim_matches('/').is_empty() && u.query().is_none();
    if bare(&to) { return !bare(&from); }
    to.path().to_ascii_lowercase().split(['/', '.', '-', '_']).any(|s| {
        matches!(s, "login" | "signin" | "sso" | "auth" | "authorize" | "consent" | "captcha" | "challenge" | "error" | "404" | "403" | "notfound" | "unavailable")
    })
}

fn root(parent: &mut HashMap<i64, i64>, mut id: i64) -> i64 {
    while parent[&id] != id {
        let next = parent[&parent[&id]];
        parent.insert(id, next);
        id = next;
    }
    id
}

fn conflict<'a>(mut ids: impl Iterator<Item = &'a String>) -> bool {
    let mut kinds = BTreeSet::new();
    ids.any(|id| !kinds.insert(id.split_once(':').unwrap().0))
}

pub(super) fn sources(c: &Connection) -> Result<Sources, String> {
    let mut mats = raw_materials(c)?;
    let mut parent = HashMap::new();
    let mut owners = HashMap::new();
    let mut addresses = HashMap::new();
    let mut papers: HashMap<i64, BTreeSet<String>> = HashMap::new();
    let mut ambiguous = BTreeSet::new();
    for (&id, m) in &mats {
        parent.insert(id, id);
        if let Some((item, _, _)) = &m.item {
            owners.entry(*item).or_insert(id);
        }
    }
    // 同一条目的题录只解析一次。几个条目共用的地址不猜归属。
    for &id in owners.values() {
        let m = &mats[&id];
        let mut keys = BTreeSet::new();
        address::url(&m.url, &mut keys);
        address::dois(&m.doi, &mut keys);
        for (field, value) in [("archiveID", &m.archive), ("extra", &m.extra)] {
            if let Some(a) = intake::arxiv_of(field, value) { keys.insert(format!("arxiv:{}", a.to_ascii_lowercase())); }
        }
        // 导入的题录把 PMID、PMCID 各写一行放在 extra 里
        for line in m.extra.lines().filter(|l| l.trim_start().get(..3).is_some_and(|h| h.eq_ignore_ascii_case("PMC") || h.eq_ignore_ascii_case("PMI"))) {
            address::ids(line, &mut keys);
        }
        let ids = papers.entry(id).or_default();
        ids.insert(format!("item:{id}"));
        ids.extend(keys.iter().filter(|k| !k.starts_with("url:")).cloned());
        for key in keys {
            if addresses.insert(key.clone(), id).is_some() {
                ambiguous.insert(key);
            }
        }
    }
    for key in &ambiguous { addresses.remove(key); }
    for (&id, m) in &mats {
        if m.page.is_none() || m.search { continue; }
        let (mut keys, mut last) = (BTreeSet::new(), BTreeSet::new());
        address::url(&m.original, &mut keys);
        if m.final_url != m.original && !generic(&m.original, &m.final_url) { address::url(&m.final_url, &mut last); }
        // 跳转前后是两篇（例如书和章节、两个条目），不能经由它把两边合起来：只认最后到的那一篇
        // 中转网址可能早已归到另一篇。把各组的编号一起比，同类才会冲突。
        let mut ids = BTreeSet::new();
        for key in keys.iter().chain(&last) {
            if !key.starts_with("url:") { ids.insert(key.clone()); }
            if let Some(&other) = addresses.get(key)
                && let Some(group) = papers.get(&root(&mut parent, other))
            {
                ids.extend(group.iter().cloned());
            }
        }
        if !last.is_empty() && conflict(ids.iter()) {
            keys = last;
        } else {
            keys.append(&mut last);
        }
        let group = root(&mut parent, id);
        let group_ids = papers.entry(group).or_default();
        if let Some((item, _, _)) = &m.item { group_ids.insert(format!("item:{}", owners[item])); }
        group_ids.extend(keys.iter().filter(|k| !k.starts_with("url:")).cloned());
        for key in keys {
            if ambiguous.contains(&key) { continue; }
            let other = *addresses.entry(key).or_insert(id);
            let a = root(&mut parent, id);
            let b = root(&mut parent, other);
            if a == b { continue; }
            let left = &mats[&a];
            let right = &mats[&b];
            if conflict(papers[&a].union(&papers[&b])) { continue; }
            let (keep, drop) = if left.item.is_some() || (right.item.is_none() && (&left.created, a) < (&right.created, b)) {
                (a, b)
            } else {
                (b, a)
            };
            parent.insert(drop, keep);
            let ids = papers.remove(&drop).unwrap();
            papers.get_mut(&keep).unwrap().extend(ids);
        }
    }
    // 点的身份取最早一份，阅读取最新有段落的一份。条目仍优先读自己的材料。
    let mut best = HashMap::new();
    let mut groups = Vec::new();
    for (&id, m) in &mats {
        let r = root(&mut parent, id);
        let group = mats[&r].item.as_ref().map_or(r, |(item, _, _)| owners[item]);
        groups.push((id, group));
        let chosen = best.entry(group).or_insert(id);
        let prev = &mats[chosen];
        if (m.readable, m.item.is_some()) > (prev.readable, prev.item.is_some())
            || (m.readable && prev.readable && m.item.is_none() && prev.item.is_none() && (&m.created, id) > (&prev.created, *chosen))
        {
            *chosen = id;
        }
    }
    for (id, group) in groups {
        let uid = mats[&group].actual.clone();
        let item = mats[&group].item.clone();
        let m = mats.get_mut(&id).unwrap();
        m.uid = uid;
        m.item = item;
        m.reader = best[&group];
    }
    for id in addresses.values_mut() { *id = mats[id].reader; }
    Ok(Sources { mats, addresses })
}

pub(crate) fn unlinked(c: &Connection, body: &str) -> Result<Vec<serde_json::Value>, String> {
    let keys = address::body(body);
    if keys.is_empty() { return Ok(Vec::new()); }
    let Sources { mats, addresses } = sources(c)?;
    let handles = crate::kb::cite::handles(body).into_iter().map(|h| h.to_string()).collect();
    let mut seen: BTreeSet<_> = resolve_handles(c, &handles, &mats)?.into_values().collect();
    let mut out = Vec::new();
    for key in keys {
        let Some(&id) = addresses.get(&key) else { continue };
        if !seen.insert(id) { continue; }
        let m = &mats[&id];
        let handle: Option<String> = if let Some(page) = m.page {
            c.query_row("SELECT 'W'||id FROM web_blocks WHERE page_id=?1 ORDER BY role='body' DESC, seq LIMIT 1", [page], |r| r.get(0))
        } else {
            c.query_row("SELECT 'P'||id FROM passages WHERE material_id=?1 ORDER BY role='body' DESC, seq LIMIT 1", [id], |r| r.get(0))
        }.optional().map_err(err)?;
        let Some(handle) = handle else { continue };
        let title = m.item.as_ref().map_or(&m.title, |(_, _, t)| t);
        let url = if m.page.is_some() { m.final_url.clone() } else if !m.url.is_empty() { m.url.clone() }
            else if let Some(d) = crate::text::normalize_doi(&m.doi) { format!("https://doi.org/{d}") }
            else if let Some(a) = intake::arxiv_of("archiveID", &m.archive).or_else(|| intake::arxiv_of("extra", &m.extra)) { format!("https://arxiv.org/abs/{a}") }
            else { mats.values().find(|v| v.reader == id && v.page.is_some()).map(|v| v.final_url.clone()).unwrap_or_default() };
        out.push(serde_json::json!({ "title": title, "handle": handle, "url": url }));
        if out.len() == 5 { break; }
    }
    Ok(out)
}
