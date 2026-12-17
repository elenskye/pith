//! 文献入库：花钱的读题录（model）。

use crate::text;
use crate::gateway::meter::Meter;
use crate::metadata::Db as _;
use super::identify;
use super::{COMPLETING, Deps, Found, Got, Guard, Job, Next, iso, save, best_title, core_missing, retry_later, offline_step};

/// 这个 purpose 最近 24 小时花了多少
pub fn spent_today(meter: &Meter, now: i64) -> f64 {
    let since = iso(now - 86400);
    meter.ledger.all().unwrap_or_default().iter().filter(|c| c.purpose == crate::import::intake::identify::PURPOSE && c.at.as_str() >= since.as_str()).map(|c| c.cost_usd).sum()
}

/// 一个来源的字段写给模型看（长字段截短）
pub fn got_json(g: &Got) -> serde_json::Value {
    let fields: serde_json::Map<String, serde_json::Value> = g.fields.iter().filter(|(_, v)| !v.trim().is_empty()).map(|(k, v)| (k.clone(), crate::text::short(v, 600).into())).collect();
    let creators: Vec<serde_json::Value> = g
        .creators
        .iter()
        .map(|c| match (&c.family, &c.given, &c.literal) {
            (Some(f), given, _) => serde_json::json!({ "lastName": f, "firstName": given.clone().unwrap_or_default() }),
            (None, _, l) => serde_json::json!({ "lastName": l.clone().unwrap_or_default() }),
        })
        .collect();
    let mut v = serde_json::json!({ "fields": fields });
    if !g.item_type.is_empty() {
        v["itemType"] = g.item_type.clone().into();
    }
    if !creators.is_empty() {
        v["creators"] = creators.into();
    }
    v
}

/// `<known>` 里候选那一层的名字（提示里照这个说）
pub const GUESS_LAYER: &str = "候选（OpenAlex 按题名搜到，可能不是这一篇）";

/// 给模型的「已经有的」：核过的编号、查到的（doi.org、Crossref、arXiv、Open Library、OpenAlex）、导入的记录、PDF 属性各一层，
/// OpenAlex 第二档认上的候选，和付费联网搜到的结果
pub fn known_of(f: &Found) -> identify::Known {
    let mut layers = Vec::new();
    let ids: serde_json::Map<String, serde_json::Value> =
        [("DOI", &f.doi), ("ISBN", &f.isbn), ("arXiv", &f.arxiv)].into_iter().filter_map(|(k, v)| v.as_ref().map(|v| (k.to_string(), v.clone().into()))).collect();
    if !ids.is_empty() {
        layers.push(("ids".to_string(), serde_json::Value::Object(ids)));
    }
    for (name, g) in [("lookup", &f.lookup), ("record", &f.record), ("file", &f.file)] {
        if let Some(g) = g.as_ref().filter(|g| !g.fields.is_empty() || !g.creators.is_empty()) {
            let name = match &g.detail {
                Some(d) => format!("{name}（{d}）"),
                None => name.to_string(),
            };
            layers.push((name, got_json(g)));
        }
    }
    if let Some(t) = &f.user_title {
        layers.push(("user".into(), serde_json::json!({ "fields": { "title": t } })));
    }
    if let Some(g) = &f.oa_guess {
        layers.push((GUESS_LAYER.into(), got_json(g)));
    }
    identify::Known { layers, hits: f.web.clone() }
}

/// 模型给的 DOI 在前两页上印着（摘录、候选里抄来的可能是别的文章的）
pub fn doi_on_page(page: &str, doi: &str) -> bool {
    text::normalize_doi(doi).is_some_and(|d| page.to_lowercase().contains(&d.to_lowercase()))
}

/// model：还缺题名、作者、年份的，照查到的、搜到的、第一页补齐、规范（花钱的过门槛先问）。断网、限流：先入库、回头补时再读
pub fn model(g: &Guard, deps: &Deps, j: &mut Job, now: i64) -> Result<bool, String> {
    use crate::gateway::ErrorKind;
    let stamp = iso(now);
    let to_write = |g: &Guard, j: &mut Job| g.with(|c| save(c, j, &Next::go(COMPLETING, "write"), &stamp));
    let unrecognized = |g: &Guard, j: &mut Job| g.with(|c| save(c, j, &Next::ask("unrecognized", "write"), &stamp));
    if j.found.answer.as_deref() == Some("noread") || j.found.model_tried || !core_missing(&j.found) {
        to_write(g, j)?;
        return Ok(false);
    }
    let mut known = known_of(&j.found);
    // 「只凭搜到的结果读」只给 PDF（记录、贴的标识不付费搜，这里也不该有）
    if j.kind != "pdf" {
        known.hits.clear();
    }
    let Some(req) = identify::ask_request(&j.label, &j.found.page, &known) else {
        // 没有字可读（不是 PDF、扫描页也没认出字，也没搜到什么）
        if best_title(&j.found).is_none() { unrecognized(g, j)? } else { to_write(g, j)? }
        return Ok(false);
    };
    let (m, meter) = match (deps.make_model)() {
        Ok(x) => x,
        Err(e) => {
            j.found.note = Some(e);
            j.found.model_tried = true;
            if best_title(&j.found).is_none() { unrecognized(g, j)? } else { to_write(g, j)? }
            return Ok(false);
        }
    };
    let worst = crate::import::intake::identify::ask_worst_usd(m.as_ref(), &meter, &req);
    // 价目里没有这个模型的价（算出来是 0）：算不出要花多少，照规矩先问（模拟模型用的也是清单里的价）
    let quote = (worst > 0.0).then_some(worst);
    let today = spent_today(&meter, (deps.now)());
    let spend = crate::harness::perms::Spend { usd: quote, day_usd: today, ..Default::default() };
    // 在付费搜的卡上同意过（`search`）就连读第一页一起同意了
    let approved = matches!(j.found.answer.as_deref(), Some("read" | "search"));
    if !approved && spend.asks() {
        j.found.spend_usd = quote;
        g.with(|c| save(c, j, &Next::ask("spend", "model"), &stamp))?;
        return Ok(false);
    }
    match identify::ask_model(m.as_ref(), &meter, &req, deps.cancel) {
        Ok((Some(meta), _)) => {
            j.found.model_tried = true;
            let mut fields = meta.fields;
            // 核过的编号不让模型改（写入时查到的、记录给的值本来就比模型的高）；没核过的 DOI 只收前两页上印着的
            if j.found.doi.is_some() || fields.get("DOI").is_some_and(|d| !doi_on_page(&j.found.page, d)) {
                fields.remove("DOI");
            }
            if j.found.isbn.is_some() {
                fields.remove("ISBN");
            }
            j.found.model = Some(Got { item_type: meta.item_type, fields, creators: meta.creators, detail: Some(m.spec().label.to_string()) });
            // 读成了：前面没搜成、没读成的那句不留
            j.found.note = None;
        }
        Ok((None, _)) => {
            j.found.model_tried = true;
            j.found.note = Some("模型没认出题名。".into());
        }
        // 退出：停在这一步，下次接着读
        Err(e) if e.kind == ErrorKind::Cancelled => return Ok(false),
        Err(e) if matches!(e.kind, ErrorKind::Network | ErrorKind::Busy) => {
            j.found.note = Some(format!("模型没读成：{}", e.message));
            match retry_later(j, now) {
                // 先用手里有的入库（已经入库的等着），回头补时再读
                Some(t) => {
                    g.with(|c| save(c, j, &Next { next_try: Some(t), ..Next::go(COMPLETING, offline_step(j)) }, &stamp))?;
                    return Ok(false);
                }
                None => j.found.model_tried = true,
            }
        }
        Err(e) => {
            j.found.model_tried = true;
            j.found.note = Some(format!("模型没读成：{}", e.message));
        }
    }
    if best_title(&j.found).is_none() { unrecognized(g, j)? } else { to_write(g, j)? }
    Ok(false)
}
