//! 读原文（`pith_read_source` 工具、原文面板）。
//!
//! - 一段的上下文：同一章里前后各几段；
//! - 整章：太长的只给前一部分（按「大约多少 token」算，中文一个字算一个），说还剩多少、怎么接着读；
//! - 一份材料：目录（每章第一段的编号）；短的直接给全文；
//! - 对照译文：书有对齐的译本（或原著）时每段带上对面的那几段。

use std::collections::{HashMap, VecDeque};

use rusqlite::Connection;
use serde::Serialize;

use super::passages::{self, Passage, UnitInfo};
use super::retrieve::{self, Partner, Source};

/// 给对话的整章最多这么多（约 token）
pub const CHAPTER_BUDGET: usize = 9_000;
/// 短的材料不给目录，直接给全文
const WHOLE_BUDGET: usize = 3_000;

/// 大约多少 token：中日韩一个字算一个，别的四个字符算一个
pub fn weight(text: &str) -> usize {
    let (mut cjk, mut other) = (0usize, 0usize);
    for ch in text.chars() {
        if concept_engine::text::is_cjk(ch) {
            cjk += 1;
        } else {
            other += 1;
        }
    }
    cjk + other.div_ceil(4)
}

/// 参数里写的原文层编号：「P123」「[p123]」「123」
#[cfg(test)]
pub fn handle(s: &str) -> Option<i64> {
    match super::cite::Handle::given(s, super::cite::Handle::P) {
        Some(super::cite::Handle::P(n)) => Some(n),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Req {
    pub passage: Option<i64>,
    pub material: Option<i64>,
    pub chapter: Option<String>,
    /// context / chapter
    pub scope: String,
    pub around: i64,
    pub translation: bool,
}

fn line(p: &Passage, pairs: &[Passage], source: &Source, focus: bool) -> String {
    let head = match p.role.as_str() {
        "heading" if focus => return format!("## [P{}] {}", p.id, p.text),
        "heading" => return format!("## {}", p.text),
        "matter" if !focus => return String::new(),
        _ => retrieve::locator(p),
    };
    let pdf = retrieve::physical_page(p, Some(source));
    let mut s = format!("[P{}] {head}{pdf}\n{}", p.id, super::cite::defang(&p.text));
    if !pairs.is_empty() {
        let handles = pairs.iter().map(|q| format!("P{}{}", q.id, retrieve::physical_page(q, None))).collect::<Vec<_>>().join(", ");
        s.push_str(&format!("\n  对照 [{handles}]：{}", super::cite::defang(&pairs.iter().map(|q| q.text.as_str()).collect::<Vec<_>>().join("\n"))));
    }
    s
}

/// 一串段落写成文字，到 `budget` 为止。返回（文字, 没写进去的段数, 没写进去的大约 token, 下一段）
fn render(c: &Connection, ps: &[Passage], translation: bool, budget: usize, source: &Source, focus: Option<i64>, materials: Option<&[i64]>) -> Result<(String, usize, usize, Option<i64>), String> {
    let mut partners: HashMap<i64, Option<Partner>> = HashMap::new();
    let mut out: VecDeque<(String, usize)> = VecDeque::new();
    let mut used = 0;
    let mut left = 0;
    let mut tokens = 0;
    let mut next = None;
    for (i, p) in ps.iter().enumerate() {
        let mut pairs = if translation && passages::searchable(&p.role) { retrieve::pair_of(c, p, &mut partners)? } else { Vec::new() };
        if let Some(materials) = materials {
            pairs.retain(|q| materials.contains(&q.material_id));
        }
        let l = line(p, &pairs, source, focus == Some(p.seq));
        if l.is_empty() {
            continue;
        }
        let w = weight(&l);
        if focus.is_some_and(|seq| p.seq <= seq) {
            // 目标前的段落超限时，从最早的上下文开始省略。
            while used + w > budget && let Some((_, removed)) = out.pop_front() {
                used -= removed;
            }
        } else if used + w > budget && !out.is_empty() {
            let rest = &ps[i..];
            left = rest.iter().filter(|p| passages::searchable(&p.role)).count();
            tokens = rest.iter().map(|p| weight(&p.text)).sum();
            next = Some(p.id);
            break;
        }
        used += w;
        out.push_back((l, w));
    }
    let text = out.into_iter().map(|(line, _)| line).collect::<Vec<_>>().join("\n\n");
    Ok((text, left, tokens, next))
}

fn outline_text(units: &[UnitInfo]) -> String {
    units
        .iter()
        .map(|u| {
            let name = match (u.key.is_empty(), u.label.is_empty()) {
                (false, false) if u.key != u.label => format!("{} {}", u.key, u.label),
                (false, _) => u.key.clone(),
                (true, false) => u.label.clone(),
                _ => "（正文）".into(),
            };
            format!("- {name}：{} 段，约 {} 字，从 [P{}] 起", u.count, u.chars, u.first)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn whole_unit(c: &Connection, p: &Passage) -> Result<Vec<Passage>, String> {
    passages::unit(c, p.material_id, &p.unit_key, &p.unit_label)
}

/// 整份给全文的短材料（见 `read_with_pages` 末尾）：`p` 所在这一章后面那一章的第一段
fn whole_next(c: &Connection, p: &Passage) -> Result<Option<i64>, String> {
    let units = passages::outline(c, p.material_id)?;
    if units.len() <= 1 {
        return Ok(None);
    }
    let total: usize = passages::all(c, p.material_id)?.iter().map(|q| weight(&q.text)).sum();
    if total > WHOLE_BUDGET {
        return Ok(None);
    }
    let at = units.iter().position(|u| u.key == p.unit_key && u.label == p.unit_label);
    Ok(at.and_then(|i| units.get(i + 1)).map(|u| u.first))
}

pub(crate) const NOT_ATTACHED: &str = "这本没挂在这张画布上。";

/// 写成给模型看的文字（`pith_read_source`），带物理页码；接着读的段号另交回
pub(crate) fn read_with_pages(c: &Connection, r: &Req, materials: Option<&[i64]>) -> Result<(String, Option<i64>), String> {
    let tool = "pith_read_source";
    let continuation = |n| format!("从 `next_passage` 接着读：把它填进 `passage`，`scope` 用 `chapter`。本次 `next_passage` 是 P{n}。");
    if let Some(id) = r.passage {
        let p = passages::get(c, id)?.ok_or_else(|| format!("没有编号 P{id} 的段落。编号是 pith_search、pith_read_source 给的。"))?;
        if materials.is_some_and(|ids| !ids.contains(&p.material_id)) {
            return Err(NOT_ATTACHED.into());
        }
        let src = retrieve::source(c, p.material_id)?;
        let head = format!("{} [材料 {}]", retrieve::title_line(&src), src.id);
        if r.scope == "chapter" {
            let all = whole_unit(c, &p)?;
            // MCP 用 passage 指定续读起点。
            let start = all.partition_point(|q| q.seq < p.seq);
            let (text, left, tokens, next) = render(c, &all[start..], r.translation, CHAPTER_BUDGET, &src, Some(p.seq), materials)?;
            let name = if p.unit_label.is_empty() { "这一份".to_string() } else { format!("「{}」", p.unit_label) };
            let mut out = format!("{head} 的{name}（{} 段）：\n\n{text}", all[start..].iter().filter(|p| passages::searchable(&p.role)).count());
            if let Some(n) = next {
                out.push_str(&format!("\n\n（这一章还有 {left} 段、约 {tokens} token 没给出。{}）", continuation(n)));
            } else if let Some(n) = whole_next(c, &p)? {
                // 短材料是整份给的（带译文时一次给不完），这一章读完了接着给下一章
                out.push_str(&format!("\n\n（这一章读完了，全文还有后面几章。{}）", continuation(n)));
                return Ok((out, Some(n)));
            }
            return Ok((out, next));
        }
        let n = r.around.clamp(1, 8);
        let ps = passages::around(c, &p, n)?;
        let (text, ..) = render(c, &ps, r.translation, CHAPTER_BUDGET, &src, Some(p.seq), materials)?;
        return Ok((format!("{head} {} 的上下文（前后各 {n} 段）：\n\n{text}", retrieve::locator(&p)), None));
    }
    let Some(m) = r.material else {
        return Err("要给 passage（段落编号，如 P123）或者 material（材料号）。".into());
    };
    if materials.is_some_and(|ids| !ids.contains(&m)) {
        return Err(NOT_ATTACHED.into());
    }
    if !retrieve::material_exists(c, m)? {
        return Err(format!("没有材料 {m}。材料号是 pith_search 给的（[材料 12] 里的数）。"));
    }
    let src = retrieve::source(c, m)?;
    let head = format!("{} [材料 {}]", retrieve::title_line(&src), src.id);
    let units = passages::outline(c, m)?;
    if let Some(ch) = r.chapter.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let Some(u) = units.iter().find(|u| u.key == ch || u.label == ch).or_else(|| units.iter().find(|u| u.label.contains(ch))) else {
            return Ok((format!("{head} 里没有「{ch}」这一章。目录：\n{}", outline_text(&units)), None));
        };
        let first = passages::get(c, u.first)?.ok_or("段落不在了。")?;
        return read_with_pages(c, &Req { passage: Some(first.id), material: None, chapter: None, scope: "chapter".into(), around: r.around, translation: r.translation }, materials);
    }
    let all = passages::all(c, m)?;
    let total: usize = all.iter().map(|p| weight(&p.text)).sum();
    if total <= WHOLE_BUDGET || units.len() <= 1 {
        let (text, left, tokens, next) = render(c, &all, r.translation, CHAPTER_BUDGET, &src, None, materials)?;
        let mut out = format!("{head} 全文：\n\n{text}");
        if let Some(n) = next {
            out.push_str(&format!("\n\n（后面还有 {left} 段、约 {tokens} token 没给出。{}）", continuation(n)));
        }
        return Ok((out, next));
    }
    Ok((format!("{head} 的目录（{} 章；读一章用 {tool} 加 material 和 chapter，或者 passage 加 scope=chapter）：\n{}", units.len(), outline_text(&units)), None))
}

// ---------- 打开原文或文献库 ----------

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub units: Vec<UnitInfo>,
    /// 现在这一章（目录里的下标）
    pub unit: usize,
    pub passages: Vec<Passage>,
    /// 要看的那一段
    pub focus: Option<i64>,
    /// 对照：这一章每段对面的文字（块 id → 对面的几段连起来）
    pub pairs: HashMap<i64, String>,
    pub pair_title: Option<String>,
    /// 这一章每段后面的图（块 id → 图，1.3.0 第 4 期）；`picture` 是图片材料自己那张
    pub images: HashMap<i64, Vec<super::images::Picture>>,
    pub picture: Option<super::images::Picture>,
}

/// 面板里读一份材料：给了段落就读它那一章，给了章（目录下标）就读那一章，都没给读第一章
pub fn view(c: &Connection, material: i64, unit: Option<usize>, focus: Option<i64>) -> Result<View, String> {
    let units = passages::outline(c, material)?;
    let focus_p = match focus {
        Some(id) => passages::get(c, id)?.filter(|p| p.material_id == material),
        None => None,
    };
    let at = match (&focus_p, unit) {
        (Some(p), _) => units.iter().position(|u| u.key == p.unit_key && u.label == p.unit_label).unwrap_or(0),
        (None, Some(u)) => u.min(units.len().saturating_sub(1)),
        _ => 0,
    };
    let ps = match units.get(at) {
        Some(u) => passages::get(c, u.first)?.map(|p| whole_unit(c, &p)).transpose()?.unwrap_or_default(),
        None => passages::all(c, material)?,
    };
    let mut partners: HashMap<i64, Option<Partner>> = HashMap::new();
    let mut pairs = HashMap::new();
    let mut pair_title = None;
    for p in ps.iter().filter(|p| passages::searchable(&p.role)) {
        let other = retrieve::pair_of(c, p, &mut partners)?;
        if let Some(first) = other.first() {
            if pair_title.is_none() {
                pair_title = Some(retrieve::source(c, first.material_id)?.title);
            }
            pairs.insert(p.id, other.iter().map(|q| q.text.as_str()).collect::<Vec<_>>().join("\n"));
        }
    }
    let mut images: HashMap<i64, Vec<super::images::Picture>> = HashMap::new();
    let mut picture = None;
    for (at, pic) in super::images::of_material(c, material)? {
        match at {
            Some(p) if ps.iter().any(|x| x.id == p) => images.entry(p).or_default().push(pic),
            Some(_) => {}
            None => picture = picture.or(Some(pic)),
        }
    }
    Ok(View { units, unit: at, passages: ps, focus: focus_p.map(|p| p.id), pairs, pair_title, images, picture })
}
