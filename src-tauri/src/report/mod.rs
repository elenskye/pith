//! 深度调研的报告（2.0.0 第 16 期，`decisions/0069`「报告的数据」「工具」）。
//!
//! - 一段对话最多一份报告；`report_write` 的 `new` 写第 1 版（已经有了：整份换掉出下一版，重试、重新生成时用），
//!   `edit` 照 `ops` 改出下一版，旧版本留着（`store`）。删了对话，报告留着、不再连着对话。
//! - 存的是原编号：`[P12]`、`[W3]`（账里的段）和 `[C1]`（这段对话 `calculate` 的结果，按出现先后编号，结果开头写「C1 = …」）。
//!   看的时候换成 `[n]` 和旁注（`render`）。
//! - 写之前程序核（`check`）：每个编号都在这段对话的账里（库里的证据账 + 这一回到现在的工具结果，模型自己的字带回来的不算）、
//!   库里真有那一段、不是这份报告自己种进去的；图上的数在它标的那段原文里找得到，或等于那次计算的结果；来源的生产者认得，
//!   等级和理由照站主的名单填。`edit` 只核新的和改了的。核不过整个调用不写。
//! - 写好自动种进知识库（材料 `kind = report`，`source_kind = report`，`source_ref = uid`），每出一版换掉正文，
//!   块照块的 id 对回（`kb::passages` 的规矩，段落编号不变）。种进去的 `[Cn]` 写成式子（`render::for_kb`）。
//!
//! 流程（问、拆、找、读、审、写、留）不在这里，在插件 `research` 的技能里。

pub mod check;
pub mod commands;
pub mod legacy;
pub mod refs;
pub mod render;
pub mod schema;
pub mod store;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};

use research_engine::trust::{ProducerKind, Tier, TrustTable};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::common::Tx;
use crate::gateway::{Message, Part};
use crate::kb::cite::{self, Handle};
use refs::Ref;

/// 报告的材料来源（`kb_materials.source_kind`）
pub const SOURCE: &str = "report";
/// 插件名（「先问」的关、系统提示里的那一句）
pub const PLUGIN: &str = "research";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    #[serde(default)]
    pub title: String,
    /// 短答：三到五句，带编号
    #[serde(default)]
    pub short: String,
    #[serde(default)]
    pub blocks: Vec<Block>,
    #[serde(default)]
    pub sources: Vec<Source>,
    /// 没查到的（可空）
    #[serde(default)]
    pub gaps: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Block {
    Heading {
        #[serde(default)]
        id: String,
        text: String,
    },
    Para {
        #[serde(default)]
        id: String,
        text: String,
    },
    Quote {
        #[serde(default)]
        id: String,
        text: String,
        #[serde(rename = "ref", default)]
        cite: String,
    },
    List {
        #[serde(default)]
        id: String,
        items: Vec<String>,
    },
    Table {
        #[serde(default)]
        id: String,
        #[serde(default)]
        head: Vec<String>,
        #[serde(default)]
        rows: Vec<Vec<String>>,
    },
    Figure {
        #[serde(default)]
        id: String,
        kind: FigureKind,
        #[serde(default)]
        title: String,
        #[serde(default)]
        unit: String,
        #[serde(default)]
        series: Vec<Series>,
        #[serde(default)]
        note: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FigureKind {
    Line,
    Bar,
    Dot,
    /// 对照表：`series` 的 `name` 是列，`x` 是行，`y` 可以是字
    Compare,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Series {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub points: Vec<Point>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// 写进去时是数的换成字
    #[serde(default)]
    pub x: Value,
    /// 数（对照表里可以是字）
    #[serde(default)]
    pub y: Value,
    #[serde(rename = "ref", default)]
    pub cite: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Source {
    #[serde(rename = "ref", default)]
    pub cite: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    /// `research_engine::trust::ProducerKind` 的键
    #[serde(default)]
    pub producer: String,
    /// 程序照名单填（不收模型写的）
    #[serde(default)]
    pub tier: Option<Tier>,
    #[serde(default)]
    pub reason: String,
}

impl Block {
    pub fn id(&self) -> &str {
        match self {
            Block::Heading { id, .. } | Block::Para { id, .. } | Block::Quote { id, .. } | Block::List { id, .. } | Block::Table { id, .. } | Block::Figure { id, .. } => id,
        }
    }

    fn set_id(&mut self, new: String) {
        match self {
            Block::Heading { id, .. } | Block::Para { id, .. } | Block::Quote { id, .. } | Block::List { id, .. } | Block::Table { id, .. } | Block::Figure { id, .. } => *id = new,
        }
    }

    /// 块里写字的地方（编号可能在里面）
    pub fn texts(&self) -> Vec<&str> {
        match self {
            Block::Heading { text, .. } | Block::Para { text, .. } | Block::Quote { text, .. } => vec![text],
            Block::List { items, .. } => items.iter().map(String::as_str).collect(),
            Block::Table { head, rows, .. } => head.iter().chain(rows.iter().flatten()).map(String::as_str).collect(),
            Block::Figure { title, note, .. } => vec![title, note],
        }
    }
}

/// 回答下面的报告卡（body 的 `report`）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub uid: String,
    pub version: i64,
    pub title: String,
    pub short: String,
}

/// 一次计算：式子和结果
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Calc {
    pub expr: String,
    pub value: String,
}

/// 这段对话算过的：编号 → 那一次
pub type Calcs = BTreeMap<u32, Calc>;

/// 这一回到现在（还没存进库）读过的编号、算过的
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub handles: HashSet<Handle>,
    pub calcs: Calcs,
}

/// `calculate` 的结果「C3 = 1+2 = 3」→ (3, 那一次)
pub fn parse_calc(output: &str) -> Option<(u32, Calc)> {
    let (n, rest) = output.trim().strip_prefix('C')?.split_once(" = ")?;
    let n: u32 = n.trim().parse().ok()?;
    let (expr, value) = rest.rsplit_once(" = ")?;
    Some((n, Calc { expr: expr.trim().into(), value: value.trim().into() }))
}

/// 一段对话（或这一回）的工具结果里：读到的编号、算过的。只认工具真交回了原文的（`chat::evidence::delivered`）：
/// 模型自己写的字带回来的、材料和网页正文里本来就有的编号写法都不算
pub fn seen_in(msgs: &[Message]) -> Seen {
    let mut names: HashMap<&str, (&str, &Value)> = HashMap::new();
    let mut out = Seen::default();
    for m in msgs {
        for p in &m.parts {
            match p {
                Part::ToolCall { call_id, name, input, .. } => {
                    names.insert(call_id, (name, input));
                }
                Part::ToolResult { call_id, output, is_error: false, .. } => match names.get(call_id.as_str()).copied() {
                    Some((name, input)) if crate::chat::evidence::echoes(name, input) => {}
                    Some(("calculate", _)) => {
                        if let Some((n, c)) = parse_calc(output) {
                            out.calcs.insert(n, c);
                        }
                    }
                    Some((name, input)) => out.handles.extend(crate::chat::evidence::delivered(name, input, output)),
                    None => {}
                },
                _ => {}
            }
        }
    }
    out
}

/// 库里存下的这段对话看着的这一支的回答里算过的（压缩掉的早先几回也在；重答丢掉的那一支算的不算）
pub fn saved_calcs(c: &Connection, conv: &str) -> Result<Calcs, String> {
    let mut out = Calcs::new();
    for m in crate::chat::store::get(c, conv)?.messages.iter().filter(|m| m.author != "you") {
        out.extend(seen_in(&crate::chat::evidence::turns_of(&m.body)).calcs);
    }
    Ok(out)
}

/// 这一版引到的一条证据（报告离开对话也能核）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub handle: String,
    pub kind: String,
    pub source: String,
    pub loc: String,
    pub quote: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// 原话最多留几个字
const LEDGER_QUOTE: usize = 600;

/// 报告里用到的编号，照出现的先后：短答、块（字、引文、图的点）、来源、没查到的
pub fn refs_of(doc: &Doc) -> Vec<Ref> {
    let mut out: Vec<Ref> = Vec::new();
    let mut add = |rs: Vec<Ref>| {
        for r in rs {
            if !out.contains(&r) {
                out.push(r);
            }
        }
    };
    add(refs::refs_in(&doc.short));
    for b in &doc.blocks {
        for t in b.texts() {
            add(refs::refs_in(t));
        }
        match b {
            Block::Quote { cite, .. } => add(Ref::parse(cite).into_iter().collect()),
            Block::Figure { series, .. } => {
                for s in series {
                    for p in &s.points {
                        add(Ref::parse(&p.cite).into_iter().collect());
                    }
                }
            }
            _ => {}
        }
    }
    for s in &doc.sources {
        add(Ref::parse(&s.cite).into_iter().collect());
    }
    add(refs::refs_in(&doc.gaps));
    out
}

/// 一段（P、W）的原文：知识库的块、网页的块
fn text_of(c: &Connection, h: Handle) -> Option<String> {
    match h {
        Handle::P(id) => crate::kb::passages::get(c, id).ok().flatten().map(|p| p.text),
        Handle::W(id) => crate::web::store::block(c, id).ok().flatten().map(|(b, _)| b.text),
    }
}

/// 这一版的证据：段从库里查（查不到用上一版记的），计算写式子和结果
fn ledger_of(c: &Connection, doc: &Doc, calcs: &Calcs, before: &[Entry]) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    for r in refs_of(doc) {
        let key = r.to_string();
        match r {
            Ref::C(n) => {
                let calc = calcs.get(&n).cloned().unwrap_or_default();
                out.push(Entry { handle: key.clone(), kind: "calc".into(), source: "计算".into(), loc: key, quote: format!("{} = {}", calc.expr, calc.value), url: None });
            }
            _ => {
                let h = r.handle().expect("段");
                match cite::cites(c, &[h])?.into_iter().next() {
                    Some(x) => out.push(Entry { handle: key, kind: x.kind, source: x.src, loc: x.loc, quote: crate::chat::evidence::quote_of(&x.text, LEDGER_QUOTE), url: x.url }),
                    None => out.push(before.iter().find(|e| e.handle == key).cloned().unwrap_or(Entry { handle: key, ..Entry::default() })),
                }
            }
        }
    }
    Ok(out)
}

/// 等级和理由（照站主的名单）
pub fn rank(trust: &TrustTable, producer: &str) -> (Tier, String) {
    let k = ProducerKind::from_key(producer);
    let tier = trust.tier(k);
    let changed = trust.tier(k) != TrustTable::default().tier(k);
    (tier, format!("{}（{}）：按站主的名单{}是「{}」", k.label(), k.hint(), if changed { "（站主改过）" } else { "" }, tier.label()))
}

/// 只留 http、https 的网址（别的写法页上、导出里都不出链接）
pub fn web_url(url: &str) -> String {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    if (lower.starts_with("http://") || lower.starts_with("https://")) && !u.chars().any(char::is_whitespace) { u.to_string() } else { String::new() }
}

/// 模型写来的整理一下：来源只留网页的网址；图的 x 写成字、line/bar/dot 的 y 是写成字的数就换成数；来源的等级、理由照名单填
fn tidy(doc: &mut Doc, trust: &TrustTable) {
    doc.title = doc.title.trim().to_string();
    doc.short = doc.short.trim().to_string();
    doc.gaps = doc.gaps.trim().to_string();
    for b in &mut doc.blocks {
        if let Block::Figure { kind, series, .. } = b {
            for p in series.iter_mut().flat_map(|s| s.points.iter_mut()) {
                if let Value::Number(n) = &p.x {
                    p.x = Value::String(n.to_string());
                }
                if *kind != FigureKind::Compare
                    && let Value::String(s) = &p.y
                    && let Ok(f) = s.trim().parse::<f64>()
                    && let Some(n) = serde_json::Number::from_f64(f)
                {
                    p.y = Value::Number(n);
                }
                p.cite = p.cite.trim().trim_start_matches('[').trim_end_matches(']').to_string();
            }
        }
        if let Block::Quote { cite, .. } = b {
            *cite = cite.trim().trim_start_matches('[').trim_end_matches(']').to_string();
        }
    }
    for s in &mut doc.sources {
        s.cite = s.cite.trim().trim_start_matches('[').trim_end_matches(']').to_string();
        s.url = web_url(&s.url);
        s.producer = s.producer.trim().to_string();
        if s.producer.is_empty() {
            s.producer = ProducerKind::Unknown.key().into();
        }
        let (tier, reason) = rank(trust, &s.producer);
        s.tier = Some(tier);
        s.reason = reason;
    }
}

fn parse_blocks(v: &Value, what: &str) -> Result<Vec<Block>, String> {
    let arr: Vec<Value> = match v {
        Value::Array(a) => a.clone(),
        Value::Object(_) => vec![v.clone()],
        _ => return Err(format!("{what}要是一组块（heading、para、quote、list、table、figure）。")),
    };
    arr.into_iter()
        .enumerate()
        .map(|(i, b)| serde_json::from_value::<Block>(b).map_err(|e| format!("{what}的第 {} 块格式不对：{e}。type 写 heading、para、quote、list、table、figure 之一，figure 的 kind 写 line、bar、dot、compare 之一。", i + 1)))
        .collect()
}

fn parse_sources(v: &Value) -> Result<Vec<Source>, String> {
    serde_json::from_value(v.clone()).map_err(|e| format!("sources 的格式不对：{e}。每条写 ref、title、url、producer。"))
}

fn s(input: &Value, k: &str) -> Option<String> {
    input.get(k).and_then(Value::as_str).map(str::to_string)
}

/// 给新块编号：b<next>、b<next+1>……
fn number_new(blocks: &mut [Block], next: &mut u32) {
    for b in blocks {
        b.set_id(format!("b{next}"));
        *next += 1;
    }
}

/// `edit`：照 `ops` 改上一版（加、换、删），再换 short、title、sources、gaps（给了的才换）
fn edit(mut doc: Doc, input: &Value, mut next: u32) -> Result<Doc, String> {
    let ops = input.get("ops").and_then(Value::as_array).cloned().unwrap_or_default();
    let touched = ["short", "title", "sources", "gaps"].iter().any(|k| input.get(*k).is_some_and(|v| !v.is_null()));
    if ops.is_empty() && !touched {
        return Err("edit 什么都没改：ops 写要加、换、删的块，或者给新的 short、title、sources、gaps。".into());
    }
    let find = |doc: &Doc, id: &str| doc.blocks.iter().position(|b| b.id() == id.trim());
    for (k, op) in ops.iter().enumerate() {
        let what = format!("ops 的第 {} 项", k + 1);
        let id = op.get("id").and_then(Value::as_str).unwrap_or("").trim().to_string();
        match op.get("op").and_then(Value::as_str).map(str::trim) {
            Some("add") => {
                let mut blocks = parse_blocks(op.get("blocks").or_else(|| op.get("block")).unwrap_or(&Value::Null), &what)?;
                if blocks.is_empty() {
                    return Err(format!("{what}（add）没有块。"));
                }
                number_new(&mut blocks, &mut next);
                let at = match op.get("after").and_then(Value::as_str).map(str::trim).filter(|a| !a.is_empty()) {
                    Some(after) => find(&doc, after).map(|i| i + 1).ok_or_else(|| format!("{what}：没有 {after} 这一块（report_read 看现在的块）。"))?,
                    None => doc.blocks.len(),
                };
                doc.blocks.splice(at..at, blocks);
            }
            Some("replace") => {
                let i = find(&doc, &id).ok_or_else(|| format!("{what}：没有「{id}」这一块（report_read 看现在的块）。"))?;
                let mut b = parse_blocks(op.get("block").or_else(|| op.get("blocks")).unwrap_or(&Value::Null), &what)?;
                if b.len() != 1 {
                    return Err(format!("{what}（replace）只换成一块：block 写一块。"));
                }
                let mut b = b.remove(0);
                b.set_id(id);
                doc.blocks[i] = b;
            }
            Some("remove") => {
                let i = find(&doc, &id).ok_or_else(|| format!("{what}：没有「{id}」这一块（report_read 看现在的块）。"))?;
                doc.blocks.remove(i);
            }
            other => return Err(format!("{what}：op 只有 add、replace、remove，没有 {}。", other.unwrap_or("（空）"))),
        }
    }
    if let Some(v) = s(input, "short") {
        doc.short = v;
    }
    if let Some(v) = s(input, "title").filter(|t| !t.trim().is_empty()) {
        doc.title = v;
    }
    if let Some(v) = s(input, "gaps") {
        doc.gaps = v;
    }
    if let Some(v) = input.get("sources").filter(|v| !v.is_null()) {
        doc.sources = parse_sources(v)?;
    }
    Ok(doc)
}

/// 写好了的：卡、交回模型的一句
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub card: Card,
    pub said: String,
}

/// `report_write` 写好、种进知识库（测试里一步做完；App 里种进去那一步照权限走，`harness::perms::plant_report`）
#[cfg(test)]
pub fn write(c: &Connection, conv: &str, input: &Value, seen: &Seen, trust: &TrustTable, now: &str) -> Result<Saved, String> {
    let saved = save(c, conv, input, seen, trust, now)?;
    plant(c, &saved.card.uid, now)?;
    Ok(saved)
}

/// `report_write`：核过了才写（新报告或下一版）。`seen`：这一回到现在读过的、算过的（库里的账另查）。种不种进知识库不在这里
pub fn save(c: &Connection, conv: &str, input: &Value, seen: &Seen, trust: &TrustTable, now: &str) -> Result<Saved, String> {
    let existing = store::of_conversation(c, conv)?;
    let action = s(input, "action").map(|a| a.trim().to_string()).unwrap_or_else(|| if input.get("ops").is_some() { "edit".into() } else { "new".into() });
    // prev：上一版（只核改了的部分）；整份重写的（new）没有
    let (uid, before, prev, mut doc) = match action.as_str() {
        "new" => {
            let mut doc = Doc { title: s(input, "title").unwrap_or_default(), short: s(input, "short").unwrap_or_default(), gaps: s(input, "gaps").unwrap_or_default(), ..Doc::default() };
            doc.blocks = parse_blocks(input.get("blocks").unwrap_or(&Value::Null), "blocks ")?;
            if doc.blocks.is_empty() {
                return Err("报告要有正文：blocks 至少一块。".into());
            }
            if let Some(v) = input.get("sources").filter(|v| !v.is_null()) {
                doc.sources = parse_sources(v)?;
            }
            // 这段对话已经有报告（重试、站主重新生成了回答）：整份换掉，出下一版；块接着编号
            match existing {
                Some(u) => {
                    let last = store::version(c, &u, None)?;
                    number_new(&mut doc.blocks, &mut store::next_block(c, &u)?);
                    (Some(u), last.ledger, None, doc)
                }
                None => {
                    number_new(&mut doc.blocks, &mut 1);
                    (None, Vec::new(), None, doc)
                }
            }
        }
        "edit" => {
            let uid = s(input, "report").map(|u| u.trim().to_string()).filter(|u| !u.is_empty()).or_else(|| existing.clone()).ok_or("这段对话还没有报告：先用 action=new 写一份。")?;
            if existing.as_deref() != Some(uid.as_str()) {
                return Err(match &existing {
                    Some(mine) => format!("报告 {uid} 不是这段对话的：只能改这段对话自己的那一份（{mine}）。"),
                    None => format!("报告 {uid} 不是这段对话的：这段对话还没有报告，先用 action=new 写一份。"),
                });
            }
            let last = store::version(c, &uid, None)?;
            let next = store::next_block(c, &uid)?;
            let doc = edit(last.doc.clone(), input, next)?;
            (Some(uid), last.ledger, Some(last.doc), doc)
        }
        other => return Err(format!("action 只有 new 和 edit，没有 {other}。")),
    };
    tidy(&mut doc, trust);
    let calcs = calcs_with(&seen.calcs, &before);
    let known = Known::new(c, conv, uid.as_deref(), seen, &before)?;
    check::check(&doc, prev.as_ref(), &|h| known.miss(c, h), &calcs, &|h| text_of(c, h).or_else(|| before.iter().find(|e| e.handle == Ref::of(h).to_string()).map(|e| e.quote.clone()).filter(|q| !q.is_empty())))?;
    let ledger = ledger_of(c, &doc, &calcs, &before)?;
    let tx = Tx::begin(c)?;
    let (uid, version) = match uid {
        None => (store::create(&tx, Some(conv), &doc, &ledger, now)?, 1),
        Some(u) => {
            let v = store::add_version(&tx, &u, &doc, &ledger, now)?;
            (u, v)
        }
    };
    tx.commit()?;
    let figures = doc.blocks.iter().filter(|b| matches!(b, Block::Figure { .. })).count();
    let said = format!(
        "报告 {uid} 第 {version} 版：{} 块，{} 个编号，{} 张图。回答下面有报告卡，站主点开是报告页。回答里用一两句说要点和最拿不准的地方，不用再抄一遍。",
        doc.blocks.len(),
        ledger.len(),
        figures
    );
    Ok(Saved { card: Card { uid, version, title: doc.title.clone(), short: doc.short.clone() }, said })
}

/// 算过的：这一回的、库里存下的，加上上一版记的（式子和结果）
fn calcs_with(seen: &Calcs, before: &[Entry]) -> Calcs {
    let mut calcs = seen.clone();
    for e in before {
        if let Some(Ref::C(n)) = Ref::parse(&e.handle)
            && let Some((expr, value)) = e.quote.rsplit_once(" = ")
        {
            calcs.entry(n).or_insert(Calc { expr: expr.into(), value: value.into() });
        }
    }
    calcs
}

/// 引得了哪些段：这段对话看着的这一支读过的（证据账，去掉模型自己的字带回来的；这一回到现在的）、上一版记过的；
/// 库里还在（或上一版记下了原话）；不是这份报告自己种进知识库的那一段
struct Known {
    read: HashSet<Handle>,
    kept: HashSet<Handle>,
    own: Option<i64>,
}

impl Known {
    fn new(c: &Connection, conv: &str, uid: Option<&str>, seen: &Seen, before: &[Entry]) -> Result<Known, String> {
        let mut read: HashSet<Handle> = crate::chat::evidence::on_branch(c, conv, &|_| false)?.iter().filter(|e| !crate::chat::evidence::echo_tool(&e.tool)).filter_map(|e| e.handle.as_deref()).filter_map(|h| Ref::parse(h)?.handle()).collect();
        read.extend(seen.handles.iter().copied());
        let kept = before.iter().filter(|e| !e.quote.is_empty()).filter_map(|e| Ref::parse(&e.handle)?.handle()).collect();
        let own = match uid {
            Some(u) => match crate::kb::store::by_source(c, SOURCE, u)? {
                Some(m) => Some(crate::kb::store::material_id(c, &m)?),
                None => None,
            },
            None => None,
        };
        Ok(Known { read, kept, own })
    }

    fn miss(&self, c: &Connection, h: Handle) -> Option<check::Miss> {
        if let (Handle::P(id), Some(own)) = (h, self.own)
            && crate::kb::passages::get(c, id).ok().flatten().is_some_and(|p| p.material_id == own)
        {
            return Some(check::Miss::Own);
        }
        if self.kept.contains(&h) {
            return None;
        }
        if !self.read.contains(&h) {
            return Some(check::Miss::NotRead);
        }
        if text_of(c, h).is_none() {
            return Some(check::Miss::Gone);
        }
        None
    }
}

/// 报告种进知识库的家：这段对话勾的第一个库，没勾（或对话删了）是暂存箱。（库的 uid，空的是还没建的暂存箱；库名）
pub fn home(c: &Connection, uid: &str) -> Result<(String, String), String> {
    use crate::kb::store as kbs;
    let all = kbs::kbs_list(c)?;
    let mine = match store::head(c, uid)?.conversation {
        Some(conv) => crate::chat::store::get(c, &conv).map(|v| v.kbs).unwrap_or_default(),
        None => Vec::new(),
    };
    Ok(match mine.iter().find_map(|u| all.iter().find(|k| &k.uid == u)) {
        Some(k) => (k.uid.clone(), k.name.clone()),
        None => (all.iter().find(|k| k.name == kbs::INBOX).map(|k| k.uid.clone()).unwrap_or_default(), kbs::INBOX.into()),
    })
}

/// 种进知识库的结果
#[derive(Clone, Debug, PartialEq)]
pub struct Planted {
    /// 材料的 uid
    pub material: String,
    /// 第一次种（不是换正文）
    pub fresh: bool,
    /// 知识库里那份站主手改过正文：这一版没换进去，什么都没动
    pub kept: bool,
    /// 交回模型的一句
    pub said: String,
}

/// 一版种进知识库的正文（计算的编号写成式子）
fn kb_body(v: &store::Version) -> String {
    render::markdown_raw(&render::for_kb(&v.doc, &v.ledger), false)
}

/// 种进知识库（第一次）或换掉正文（之后每一版）。站主在知识库里手改过正文的（和哪一版种进去的样子都对不上）不盖掉；
/// 迁过来的旧调查（正文是旧调查种的那一份）照旧换
pub fn plant(c: &Connection, uid: &str, now: &str) -> Result<Planted, String> {
    use crate::kb::store as kbs;
    let last = store::version(c, uid, None)?;
    let body = kb_body(&last);
    let head = store::head(c, uid)?;
    match kbs::by_source(c, SOURCE, uid)? {
        Some(m) => {
            let now_body = kbs::material_get(c, &m)?.body;
            let legacy: Option<String> = c.query_row("SELECT legacy_run FROM reports WHERE uid = ?1", [uid], |r| r.get(0)).map_err(crate::common::err)?;
            let ours = legacy.is_some()
                || store::versions(c, uid)?.into_iter().any(|(v, _)| store::version(c, uid, Some(v)).is_ok_and(|x| kb_body(&x) == now_body || render::markdown_raw(&x.doc, false) == now_body));
            if !ours {
                return Ok(Planted { material: m, fresh: false, kept: true, said: format!("知识库里那份报告站主改过，第 {} 版没换进去。", last.version) });
            }
            let stage = kbs::material_get(c, &m)?.stage;
            kbs::material_update(c, &m, &last.doc.title, &body, stage, now)?;
            Ok(Planted { material: m, fresh: false, kept: false, said: format!("知识库里的报告换成了第 {} 版。", last.version) })
        }
        None => {
            let (kb, name) = home(c, uid)?;
            let kb = if kb.is_empty() { kbs::inbox_ensure(c, now)? } else { kb };
            let m = kbs::material_add(c, &kbs::Material { kb, kind: "report".into(), title: last.doc.title.clone(), body, source_kind: Some(SOURCE.into()), source_ref: Some(uid.into()), conversation: head.conversation, ..Default::default() }, now)?;
            Ok(Planted { material: m.uid, fresh: true, kept: false, said: format!("报告种进了知识库「{name}」。") })
        }
    }
}

/// 知识库里这份报告的块（`kb::passages`）：最新一版（计算的编号写成式子，`render::for_kb`），每块用块的 id 当编号（短答 `short`、来源 `sources`、没查到的 `gaps`），
/// 再出一版时对回同一块，段落编号不变。报告不在了：None（留着原来的块）
pub fn kb_blocks(c: &Connection, uid: &str) -> Result<Option<Vec<crate::kb::passages::Block>>, String> {
    let Ok(last) = store::version(c, uid, None) else { return Ok(None) };
    Ok(Some(render::passages(&render::for_kb(&last.doc, &last.ledger))))
}

/// 这段对话的报告卡（系统提示里那一句、「先问」的关）
pub fn card_of(c: &Connection, conv: &str) -> Result<Option<Card>, String> {
    let Some(uid) = store::of_conversation(c, conv)? else { return Ok(None) };
    let v = store::version(c, &uid, None)?;
    Ok(Some(Card { uid, version: v.version, title: v.doc.title, short: v.doc.short }))
}

/// `report_read`：这段对话的那份报告最新一版的 doc（带块的 id），给模型改。别的对话的报告读不了（站主 `@` 点名的走 `conversation_read`）
pub fn read(c: &Connection, conv: &str, uid: Option<&str>) -> Result<String, String> {
    let mine = store::of_conversation(c, conv)?;
    let uid = match (uid.map(str::trim).filter(|u| !u.is_empty()), mine) {
        (Some(u), Some(m)) if u == m => m,
        (None, Some(m)) => m,
        (Some(u), _) => return Err(format!("报告 {u} 不是这段对话的：只能读这段对话自己的那一份；站主 @ 点名的报告用 conversation_read 读。")),
        (None, None) => return Err("这段对话还没有报告。".into()),
    };
    let v = store::version(c, &uid, None)?;
    let json = serde_json::to_string_pretty(&v.doc).map_err(|e| e.to_string())?;
    Ok(format!("报告 {uid} 第 {} 版（改用 report_write action=edit，ops 里写块的 id）：\n\n{json}", v.version))
}

/// 「审」看报告：最新一版写成带原编号、带块 id 的 Markdown，后面附这一版引到的原文
pub fn draft(c: &Connection, conv: &str, uid: &str) -> Result<String, String> {
    let uid = uid.trim();
    if store::of_conversation(c, conv)?.as_deref() != Some(uid) {
        return Err(format!("报告 {uid} 不是这段对话的。"));
    }
    let v = store::version(c, uid, None)?;
    let mut out = format!("（报告 {uid} 第 {} 版：每块前面是块的 id，意见里写 id）\n\n{}", v.version, render::markdown_raw(&v.doc, true));
    if !v.ledger.is_empty() {
        out.push_str("\n\n这一版引到的原文：\n");
        for e in &v.ledger {
            out.push_str(&format!("- [{}] {} {}：「{}」\n", e.handle, e.source, e.loc, e.quote));
        }
    }
    Ok(out)
}

/// `source_rank`：每个来源的等级和理由
pub fn rank_sources(input: &Value, trust: &TrustTable) -> Result<String, String> {
    let list = input.get("sources").and_then(Value::as_array).filter(|a| !a.is_empty()).ok_or("sources 写要排的来源：每条 ref 和 producer。")?;
    let mut rows: Vec<(Tier, String)> = Vec::new();
    for (i, x) in list.iter().enumerate() {
        let r = x.get("ref").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let p = x.get("producer").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let p = if p.is_empty() { ProducerKind::Unknown.key().to_string() } else { p };
        if !ProducerKind::ALL.iter().any(|k| k.key() == p) {
            return Err(format!("第 {} 条的 producer「{p}」不认得：写 {} 之一。", i + 1, producer_keys()));
        }
        let (tier, reason) = rank(trust, &p);
        let label = if r.is_empty() { format!("第 {} 条", i + 1) } else { format!("[{r}]") };
        rows.push((tier, format!("- {label} {}：{reason}", tier.label())));
    }
    rows.sort_by_key(|a| std::cmp::Reverse(a.0));
    let changed = !trust.is_default();
    Ok(format!(
        "等级按站主的名单（{}）。高的排前面；等级低的照样能用，用的时候在正文里说清是谁统计的。\n{}",
        if changed { "站主改过默认的等级" } else { "默认：中国政府官方统计、简体中文媒体是低" },
        rows.into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n")
    ))
}

/// 认得的生产者的键（给模型看的一串）
pub fn producer_keys() -> String {
    ProducerKind::ALL.iter().map(|k| k.key()).collect::<Vec<_>>().join("、")
}
