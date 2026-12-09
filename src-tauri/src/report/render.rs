//! 报告的几种样子：
//! - 带原编号的 Markdown（种进知识库、给「审」核；`markdown_raw`），知识库的块（`passages`）；
//! - 报告页（`view`）：编号换成 `[n]`，旁注同回答的 `Cite`，计算是 `kind = calc` 的一条；来源按等级排；
//! - 导出：Markdown（图写成图题加数据表）、Word（`document` 排好交 `word`：图是前端画好的图片加图题，下面跟着数据表），后面附来源、没查到的、出处。HTML 由前端拼（图和报告页同一个函数）。

use research_engine::render as rr;
use research_engine::trust::{ProducerKind, Tier};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use super::refs::{self, Ref};
use super::{Block, Doc, Entry, refs_of, store};
use crate::kb::cite::{self, Cite};
use crate::kb::passages;

/// 图里一格的字：字符串原样，空是空，数照写
pub(super) fn cell(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

/// 图 → 数据表：行是 x（照第一次出现的先后），列是各条 series；格子里是 y（`cite` 把 ref 写成什么样）
fn figure_table(series: &[super::Series], cite: &dyn Fn(&str) -> String) -> (Vec<String>, Vec<Vec<String>>) {
    let mut xs: Vec<String> = Vec::new();
    for p in series.iter().flat_map(|s| &s.points) {
        let x = cell(&p.x);
        if !xs.contains(&x) {
            xs.push(x);
        }
    }
    let head: Vec<String> = std::iter::once(String::new()).chain(series.iter().map(|s| s.name.clone())).collect();
    let rows = xs
        .iter()
        .map(|x| {
            std::iter::once(x.clone())
                .chain(series.iter().map(|s| match s.points.iter().find(|p| &cell(&p.x) == x) {
                    Some(p) => {
                        let r = p.cite.trim();
                        if r.is_empty() { cell(&p.y) } else { format!("{} {}", cell(&p.y), cite(r)) }
                    }
                    None => String::new(),
                }))
                .collect()
        })
        .collect();
    (head, rows)
}

fn md_table(head: &[String], rows: &[Vec<String>]) -> String {
    let esc = |s: &str| s.replace('|', "\\|").replace('\n', " ");
    let mut out = format!("| {} |\n|{}|\n", head.iter().map(|h| esc(h)).collect::<Vec<_>>().join(" | "), head.iter().map(|_| " --- ").collect::<Vec<_>>().join("|"));
    for r in rows {
        out.push_str(&format!("| {} |\n", r.iter().map(|c| esc(c)).collect::<Vec<_>>().join(" | ")));
    }
    out
}

fn caption(k: usize, title: &str, unit: &str) -> String {
    let unit = if unit.trim().is_empty() { String::new() } else { format!("（单位：{}）", unit.trim()) };
    format!("图 {k}：{}{unit}", title.trim())
}

/// 一块写成 Markdown（`cite` 把字段里的 ref 写成什么样；第几张图）
fn block_md(b: &Block, figure_no: usize, cite: &dyn Fn(&str) -> String) -> String {
    match b {
        Block::Heading { text, .. } => format!("## {text}"),
        Block::Para { text, .. } => text.clone(),
        Block::Quote { text, cite: r, .. } => format!("> {text} {}", cite(r)),
        Block::List { items, .. } => items.iter().map(|i| format!("- {i}")).collect::<Vec<_>>().join("\n"),
        Block::Table { head, rows, .. } => md_table(head, rows).trim_end().to_string(),
        Block::Figure { title, unit, series, note, .. } => {
            let (head, rows) = figure_table(series, cite);
            let mut out = format!("**{}**\n\n{}", caption(figure_no, title, unit), md_table(&head, &rows).trim_end());
            if !note.trim().is_empty() {
                out.push_str(&format!("\n\n注：{}", note.trim()));
            }
            out
        }
    }
}

fn source_line(s: &super::Source, cite: &dyn Fn(&str) -> String) -> String {
    let k = ProducerKind::from_key(&s.producer);
    let url = if s.url.trim().is_empty() { String::new() } else { format!(" {}", s.url.trim()) };
    let tier = s.tier.map(|t| format!("，可信度{}", t.label())).unwrap_or_default();
    format!("- {} {}{url} — {}{tier}", cite(&s.cite), s.title.trim(), k.label())
}

/// 种进知识库的那份：计算的编号换成式子「（计算：21.3 − 13.2 = 8.1）」（`[C1]` 只在这段对话里有意义，别的对话读到会当成它自己算的那次）；
/// 图上标计算的点，格子里写数和式子，不再写编号
pub fn for_kb(doc: &Doc, ledger: &[Entry]) -> Doc {
    let calc = |n: u32| ledger.iter().find(|e| e.handle == Ref::C(n).to_string()).filter(|e| !e.quote.is_empty()).map(|e| format!("（计算：{}）", e.quote));
    let t = |s: &mut String| *s = refs::replace_calcs(s, &calc);
    let mut d = doc.clone();
    t(&mut d.short);
    t(&mut d.gaps);
    for b in &mut d.blocks {
        match b {
            Block::Heading { text, .. } | Block::Para { text, .. } | Block::Quote { text, .. } => t(text),
            Block::List { items, .. } => items.iter_mut().for_each(t),
            Block::Table { head, rows, .. } => head.iter_mut().chain(rows.iter_mut().flatten()).for_each(t),
            Block::Figure { title, note, series, .. } => {
                t(title);
                t(note);
                for p in series.iter_mut().flat_map(|s| s.points.iter_mut()) {
                    if let Some(Ref::C(n)) = Ref::parse(&p.cite)
                        && let Some(x) = calc(n)
                    {
                        p.y = Value::String(format!("{}{x}", cell(&p.y)));
                        p.cite = String::new();
                    }
                }
            }
        }
    }
    d
}

/// 带原编号的 Markdown：种进知识库的正文（先过 `for_kb`）、给「审」核的草稿（`ids`：每块前面写块的 id）
pub fn markdown_raw(doc: &Doc, ids: bool) -> String {
    let raw = |r: &str| if r.trim().is_empty() { String::new() } else { format!("[{}]", r.trim()) };
    let mut out = vec![format!("# {}", doc.title), if ids { format!("〔short〕 {}", doc.short) } else { doc.short.clone() }];
    let mut fig = 0;
    for b in &doc.blocks {
        if matches!(b, Block::Figure { .. }) {
            fig += 1;
        }
        let md = block_md(b, fig, &raw);
        out.push(if ids { format!("〔{}〕 {md}", b.id()) } else { md });
    }
    if !doc.sources.is_empty() {
        out.push(format!("## 来源\n\n{}", doc.sources.iter().map(|s| source_line(s, &raw)).collect::<Vec<_>>().join("\n")));
    }
    if !doc.gaps.trim().is_empty() {
        out.push(format!("## 没查到的\n\n{}", doc.gaps.trim()));
    }
    out.join("\n\n")
}

/// 知识库里的块：短答、每一块、来源、没查到的各一块，编号（anchor）是块的 id，下一版对回同一块
pub fn passages(doc: &Doc) -> Vec<passages::Block> {
    let raw = |r: &str| if r.trim().is_empty() { String::new() } else { format!("[{}]", r.trim()) };
    let one = |role: &str, anchor: &str, unit: &str, loc: String, text: String| passages::Block { role: role.into(), key: anchor.into(), unit_label: unit.into(), text, anchor: Some(anchor.into()), loc, ..passages::Block::default() };
    let mut out = vec![one("body", "short", "短答", "短答".into(), doc.short.clone())];
    let (mut heading, mut fig) = (String::new(), 0);
    for b in &doc.blocks {
        if let Block::Heading { text, .. } = b {
            heading = text.clone();
            out.push(one("heading", b.id(), text, format!("〈{text}〉"), text.clone()));
            continue;
        }
        if matches!(b, Block::Figure { .. }) {
            fig += 1;
        }
        let loc = if heading.is_empty() { b.id().to_string() } else { format!("〈{heading}〉{}", b.id()) };
        out.push(one("body", b.id(), &heading, loc, block_md(b, fig, &raw)));
    }
    if !doc.sources.is_empty() {
        out.push(one("body", "sources", "来源", "来源".into(), doc.sources.iter().map(|s| source_line(s, &raw)).collect::<Vec<_>>().join("\n")));
    }
    if !doc.gaps.trim().is_empty() {
        out.push(one("body", "gaps", "没查到的", "没查到的".into(), doc.gaps.trim().to_string()));
    }
    out
}

// ---------- 报告页 ----------

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionRow {
    pub version: i64,
    pub created_at: String,
}

/// 「来源」一节的一条（按等级排）
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRow {
    /// 旁注的号
    pub n: Option<usize>,
    pub title: String,
    pub url: String,
    pub producer: String,
    /// 生产者的中文名
    pub label: String,
    pub tier: Tier,
    pub tier_label: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub uid: String,
    pub title: String,
    pub conversation: Option<String>,
    pub versions: Vec<VersionRow>,
    pub version: i64,
    pub created_at: String,
    /// 编号已经换成 `[n]`（字段里的 ref 也是 `[n]`）
    pub doc: Doc,
    pub cites: Vec<Cite>,
    pub sources: Vec<SourceRow>,
}

fn plain(n: usize, kind: &str, src: &str, loc: &str, text: &str, url: Option<String>) -> Cite {
    Cite {
        n,
        kind: kind.into(),
        src: src.into(),
        loc: loc.into(),
        text: text.into(),
        translation: None,
        translation_loc: None,
        material: None,
        kb: None,
        passage: None,
        item: None,
        url,
        web_page: None,
        attachment: None,
        pdf_page: None,
        file: None,
        images: Vec::new(),
        open_file: false,
        key: None,
    }
}

/// 一条旁注：段从库里查（查不到用这一版记的原话），计算写式子和结果
fn cite_of(c: &Connection, n: usize, r: Ref, ledger: &[Entry]) -> Result<Cite, String> {
    let key = r.to_string();
    let kept = ledger.iter().find(|e| e.handle == key);
    if let Ref::C(_) = r {
        let quote = kept.map(|e| e.quote.as_str()).unwrap_or("");
        return Ok(plain(n, "calc", "计算", &key, quote, None));
    }
    if let Some(mut x) = cite::cites(c, &[r.handle().expect("段")])?.into_iter().next() {
        x.n = n;
        return Ok(x);
    }
    Ok(match kept {
        Some(e) => plain(n, if e.kind.is_empty() { "原文" } else { &e.kind }, &e.source, &e.loc, &e.quote, e.url.clone()),
        None => plain(n, "原文", "", &key, "（原文已经不在了）", None),
    })
}

/// 编号换成 [n]：字里的照 `refs::number`，字段里的 ref 写成 `[n]`
fn numbered(doc: &Doc, order: &[Ref]) -> Doc {
    let n = |t: &str| refs::number(t, order);
    let one = |r: &str| match Ref::parse(r).and_then(|r| order.iter().position(|x| *x == r)) {
        Some(i) => format!("[{}]", i + 1),
        None => r.to_string(),
    };
    let mut d = doc.clone();
    d.short = n(&d.short);
    d.gaps = n(&d.gaps);
    for b in &mut d.blocks {
        match b {
            Block::Heading { text, .. } | Block::Para { text, .. } => *text = n(text),
            Block::Quote { text, cite, .. } => {
                *text = n(text);
                *cite = one(cite);
            }
            Block::List { items, .. } => items.iter_mut().for_each(|i| *i = n(i)),
            Block::Table { head, rows, .. } => head.iter_mut().chain(rows.iter_mut().flatten()).for_each(|t| *t = n(t)),
            Block::Figure { title, note, series, .. } => {
                *title = n(title);
                *note = n(note);
                for p in series.iter_mut().flat_map(|s| s.points.iter_mut()) {
                    p.cite = one(&p.cite);
                }
            }
        }
    }
    for s in &mut d.sources {
        s.cite = one(&s.cite);
    }
    d
}

/// 正文里只写了 [C7] 没写数的，补上算出的数（读的人不用点开旁注才知道差多少）
fn with_values(doc: &Doc, ledger: &[Entry]) -> Doc {
    let value = |n: u32| ledger.iter().find(|e| e.handle == Ref::C(n).to_string()).and_then(|e| refs::calc_value(&e.quote));
    let t = |s: &mut String| *s = refs::inline_calcs(s, &value);
    let mut d = doc.clone();
    t(&mut d.short);
    t(&mut d.gaps);
    for b in &mut d.blocks {
        match b {
            Block::Heading { text, .. } | Block::Para { text, .. } | Block::Quote { text, .. } => t(text),
            Block::List { items, .. } => items.iter_mut().for_each(t),
            Block::Table { rows, .. } => rows.iter_mut().flatten().for_each(t),
            Block::Figure { note, .. } => t(note),
        }
    }
    d
}

pub fn view(c: &Connection, uid: &str, version: Option<i64>) -> Result<View, String> {
    let head = store::head(c, uid)?;
    let v = store::version(c, uid, version)?;
    let order = refs_of(&v.doc);
    let cites = order.iter().enumerate().map(|(i, r)| cite_of(c, i + 1, *r, &v.ledger)).collect::<Result<Vec<_>, _>>()?;
    // 来源只写了编号的：题目、网址取那段原文的
    let of = |s: &super::Source| Ref::parse(&s.cite).and_then(|r| order.iter().position(|x| *x == r)).and_then(|i| cites.get(i));
    let mut sources: Vec<SourceRow> = v
        .doc
        .sources
        .iter()
        .map(|s| {
            let k = ProducerKind::from_key(&s.producer);
            let tier = s.tier.unwrap_or(Tier::Low);
            let x = of(s);
            SourceRow {
                n: x.map(|x| x.n),
                title: if s.title.trim().is_empty() { x.map(|x| x.src.clone()).unwrap_or_default() } else { s.title.clone() },
                url: if s.url.trim().is_empty() { x.and_then(|x| x.url.clone()).map(|u| super::web_url(&u)).unwrap_or_default() } else { s.url.clone() },
                producer: s.producer.clone(),
                label: k.label().into(),
                tier,
                tier_label: tier.label().into(),
                reason: s.reason.clone(),
            }
        })
        .collect();
    sources.sort_by_key(|a| std::cmp::Reverse(a.tier));
    Ok(View {
        uid: head.uid,
        title: v.doc.title.clone(),
        conversation: head.conversation,
        versions: store::versions(c, uid)?.into_iter().map(|(version, created_at)| VersionRow { version, created_at }).collect(),
        version: v.version,
        created_at: v.created_at,
        doc: numbered(&with_values(&v.doc, &v.ledger), &order),
        cites,
        sources,
    })
}

// ---------- 导出 ----------

fn cite_line(x: &Cite) -> String {
    let src = if x.kind == "calc" { "计算".to_string() } else if x.kind == "网页" { format!("「{}」", x.src) } else { x.src.clone() };
    let url = x.url.as_ref().map(|u| format!(" {u}")).unwrap_or_default();
    format!("[{}] {src} {}{url}：「{}」", x.n, x.loc, evidence_quote(&x.text))
}

fn evidence_quote(t: &str) -> String {
    crate::chat::evidence::quote_of(t, 200)
}

fn as_is(r: &str) -> String {
    r.trim().to_string()
}

/// 导出的 Markdown（编号已经是 [n]）
pub fn markdown(v: &View) -> String {
    let d = &v.doc;
    let mut out = vec![format!("# {}", d.title), format!("第 {} 版 · {}", v.version, v.created_at.get(..10).unwrap_or("")), d.short.clone()];
    let mut fig = 0;
    for b in &d.blocks {
        if matches!(b, Block::Figure { .. }) {
            fig += 1;
        }
        out.push(block_md(b, fig, &as_is));
    }
    if !v.sources.is_empty() {
        let lines: Vec<String> = v
            .sources
            .iter()
            .map(|s| {
                let n = s.n.map(|n| format!("[{n}] ")).unwrap_or_default();
                let url = if s.url.trim().is_empty() { String::new() } else { format!(" {}", s.url.trim()) };
                format!("- {n}{}{url} — 可信度{}。{}", s.title.trim(), s.tier_label, s.reason)
            })
            .collect();
        out.push(format!("## 来源\n\n{}", lines.join("\n")));
    }
    if !d.gaps.trim().is_empty() {
        out.push(format!("## 没查到的\n\n{}", d.gaps.trim()));
    }
    if !v.cites.is_empty() {
        out.push(format!("## 出处\n\n{}", v.cites.iter().map(cite_line).collect::<Vec<_>>().join("\n\n")));
    }
    out.join("\n\n") + "\n"
}

fn para(t: &str) -> rr::Block {
    rr::Block::Para(vec![rr::text(t)])
}

/// Word：短答一节，正文按标题分节，图是一块 `Figure`（`report::word` 换成图片和图题）跟着它的数据表，最后来源、没查到的、出处
pub fn document(v: &View) -> rr::Doc {
    let d = &v.doc;
    let mut lead = vec![para(&d.short)];
    let mut sections: Vec<rr::Section> = Vec::new();
    let mut fig = 0;
    for b in &d.blocks {
        let blocks: Vec<rr::Block> = match b {
            Block::Heading { text, .. } => {
                sections.push(rr::Section { title: text.clone(), blocks: Vec::new() });
                continue;
            }
            Block::Para { text, .. } => vec![para(text)],
            Block::Quote { text, cite, .. } => vec![rr::Block::Quote(format!("{text} {cite}"))],
            Block::List { items, .. } => vec![rr::Block::Bullets(items.iter().map(|i| vec![rr::text(i)]).collect())],
            Block::Table { head, rows, .. } => vec![rr::Block::Table { head: head.clone(), rows: rows.iter().map(|r| rr::Row { anchor: None, cells: r.iter().map(|c| vec![rr::text(c)]).collect() }).collect() }],
            Block::Figure { title, unit, series, note, .. } => {
                fig += 1;
                let (head, rows) = figure_table(series, &as_is);
                let mut bs = vec![rr::Block::Figure { id: b.id().to_string(), caption: caption(fig, title, unit) }, rr::Block::Table { head, rows: rows.into_iter().map(|r| rr::Row { anchor: None, cells: r.into_iter().map(|c| vec![rr::text(c)]).collect() }).collect() }];
                if !note.trim().is_empty() {
                    bs.push(para(&format!("注：{}", note.trim())));
                }
                bs
            }
        };
        match sections.last_mut() {
            Some(s) => s.blocks.extend(blocks),
            None => lead.extend(blocks),
        }
    }
    if !v.sources.is_empty() {
        let items = v
            .sources
            .iter()
            .map(|s| {
                let n = s.n.map(|n| format!("[{n}] ")).unwrap_or_default();
                let mut line = vec![rr::text(n)];
                line.push(if s.url.starts_with("http") { rr::Inline::Link { text: if s.title.trim().is_empty() { s.url.clone() } else { s.title.clone() }, url: s.url.clone() } } else { rr::text(s.title.clone()) });
                line.push(rr::text(format!(" — 可信度{}。{}", s.tier_label, s.reason)));
                line
            })
            .collect();
        sections.push(rr::Section { title: "来源".into(), blocks: vec![rr::Block::Bullets(items)] });
    }
    if !d.gaps.trim().is_empty() {
        sections.push(rr::Section { title: "没查到的".into(), blocks: vec![para(d.gaps.trim())] });
    }
    if !v.cites.is_empty() {
        sections.push(rr::Section { title: "出处".into(), blocks: v.cites.iter().map(|x| para(&cite_line(x))).collect() });
    }
    rr::Doc { title: d.title.clone(), byline: format!("第 {} 版 · {}", v.version, v.created_at.get(..10).unwrap_or("")), lead, sections }
}
