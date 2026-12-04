//! 段落块（migration 0011）：检索、读原文、引用都对着它。
//!
//! - **书**（来源是解析好的文本）：一段一块，段落号、页码、所在的章照文本（`concept_paragraphs` 原样抄一份，seq 一样，对齐靠它）。
//!   书的文本删了，知识库里这份还在；重新解析了就重抄（`sync_source`）。
//! - **网页快照**（来源是对话里取回的一页）：块就是那一页的块。
//! - **文献库的 PDF**（1.2.0 第 3 期，`kb::pdf`）：每页的字切块，不跨页，块记附件、物理页码、页标签。
//! - **本机文件**（1.3.0 第 3 期，`kb::files`）：引擎的单元和切块，块记引擎的编号（`anchor`）和位置（`loc`）；块只由种进来写。
//! - **别的材料**：1.3.0 起种进来、改了正文的（`chunking = 1`）用 engine-txt 当 Markdown 切（标题单独一块，块记编号和位置）；
//!   以前种的照旧按空行切，太短的并在一起、太长的在句末拆开，单独一行的 `#` 小标题是标题块，后面的块记在它名下。
//!   调查报告、概念卡没有正文时用原来的东西（报告的 Markdown、卡片的句子）。
//! - 重切时对上的块留着原来的 id（编号 `[P123]` 不变），只改变了的字；多出来的删、少的补。块都有引擎的编号时按编号对，
//!   不然按位置（seq）对。

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::index;
use crate::common::err;

/// 一块（给界面、给工具）
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Passage {
    pub id: i64,
    #[serde(skip)]
    pub material_id: i64,
    pub seq: i64,
    pub role: String,
    pub key: String,
    pub unit_key: String,
    pub unit_label: String,
    pub page: Option<String>,
    pub text: String,
    /// 出自文献库的哪个 PDF 附件、第几页（物理页码）：引用点开时在阅读器里跳过去（1.2.0）
    pub attachment: Option<i64>,
    pub pdf_page: Option<i64>,
    /// 引擎给的稳定编号（1.3.0：本机文件、网页、引擎切的正文；再种、重抓、改了正文以后按它对回）
    pub anchor: Option<String>,
    /// 位置的写法（1.3.0：「〈小标题〉第 3 段」「第 120–135 行」「00:12:03–00:12:30」）；空的照段落号、页码写
    pub loc: String,
}

/// 要写进去的一块
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub role: String,
    pub key: String,
    pub unit_key: String,
    pub unit_label: String,
    pub page: Option<String>,
    pub text: String,
    pub attachment: Option<i64>,
    pub pdf_page: Option<i64>,
    pub anchor: Option<String>,
    pub loc: String,
}

impl Block {
    fn body(text: String, unit: &str) -> Block {
        Block { role: "body".into(), unit_label: unit.into(), text, ..Block::default() }
    }
}

/// 不进检索的：标题、前后附（目录、版权页……）
pub fn searchable(role: &str) -> bool {
    matches!(role, "body" | "sidenote" | "note" | "guide")
}

// ---------- 切 ----------

const SHORT: usize = 280;
const LONG: usize = 1600;
const CUT: usize = 900;

/// 正文切块：按空行；单独一行的 # 小标题是标题块；太短的并，太长的在句末拆
pub fn chunk(body: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut unit = String::new();
    let mut pending = String::new();
    let flush = |pending: &mut String, unit: &str, out: &mut Vec<Block>| {
        let t = pending.trim().to_string();
        pending.clear();
        if t.is_empty() {
            return;
        }
        for piece in split_long(&t) {
            out.push(Block::body(piece, unit));
        }
    };
    for para in body.replace("\r\n", "\n").split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        let one_line = !para.contains('\n');
        if one_line && para.starts_with('#') {
            flush(&mut pending, &unit, &mut out);
            let head = para.trim_start_matches('#').trim().to_string();
            if !head.is_empty() {
                unit = head.clone();
                out.push(Block { role: "heading".into(), unit_label: head.clone(), text: head, ..Block::default() });
            }
            continue;
        }
        if !pending.is_empty() && pending.chars().count() + para.chars().count() > SHORT * 2 {
            flush(&mut pending, &unit, &mut out);
        }
        if !pending.is_empty() {
            pending.push_str("\n\n");
        }
        pending.push_str(para);
        if pending.chars().count() >= SHORT {
            flush(&mut pending, &unit, &mut out);
        }
    }
    flush(&mut pending, &unit, &mut out);
    out
}

/// 太长的一段在句末拆成约 900 字一块
fn split_long(t: &str) -> Vec<String> {
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= LONG {
        return vec![t.to_string()];
    }
    let mut out = Vec::new();
    let mut start = 0;
    while chars.len() - start > LONG {
        let mut end = start + CUT;
        let limit = (start + LONG).min(chars.len());
        while end < limit && !matches!(chars[end - 1], '。' | '！' | '？' | '.' | '!' | '?' | '\n' | '；' | ';') {
            end += 1;
        }
        out.push(chars[start..end].iter().collect::<String>().trim().to_string());
        start = end;
    }
    out.push(chars[start..].iter().collect::<String>().trim().to_string());
    out.retain(|s| !s.is_empty());
    out
}

/// 一本解析好的书：一段一块。从 PDF 解析的书（页码是物理页码）：块记上附件和物理页码，页码显示成页标签（`0042`）
fn from_text(c: &Connection, text_uid: &str) -> Result<Option<Vec<Block>>, String> {
    if crate::concept::store::text_id(c, text_uid).is_err() {
        return Ok(None);
    }
    let t = crate::concept::store::text_load(c, text_uid)?;
    let (format, attachment, sha): (String, Option<i64>, String) =
        c.query_row("SELECT format, attachment_id, source_sha256 FROM concept_texts WHERE uid = ?1", [text_uid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
    let pdf = format == "pdf";
    let labels: std::collections::HashMap<i64, String> = if pdf && crate::pdf::store::ready(c) {
        crate::pdf::store::pages(c, &sha, false)?.unwrap_or_default().into_iter().filter_map(|p| p.label.filter(|l| !l.trim().is_empty()).map(|l| (p.index as i64, l))).collect()
    } else {
        Default::default()
    };
    Ok(Some(
        t.paragraphs
            .iter()
            .map(|p| {
                let u = &t.units[p.unit];
                let mut page = t.paragraph_pages(p.seq);
                let mut pdf_page = None;
                if pdf && let Some(pg) = &page {
                    let nums: Vec<i64> = pg.split(['–', '-']).filter_map(|s| s.trim().parse().ok()).collect();
                    pdf_page = nums.first().copied();
                    let shown: Vec<String> = nums.iter().map(|n| labels.get(n).cloned().unwrap_or_else(|| n.to_string())).collect();
                    if !shown.is_empty() {
                        page = Some(shown.join("–"));
                    }
                }
                Block { role: p.role.key().into(), key: p.key.clone(), unit_key: u.key.clone(), unit_label: u.label.clone(), page, text: p.text.clone(), attachment: if pdf { attachment } else { None }, pdf_page, ..Block::default() }
            })
            .collect(),
    ))
}

/// 做完的调查：报告的 Markdown
/// 一次调查的报告全文（Markdown）：`@` 引用一份没种进知识库的调查报告时读（2.0.0 第 11 期）
pub fn report_markdown(c: &Connection, run_uid: &str) -> Option<String> {
    from_report(c, run_uid)
}

fn from_report(c: &Connection, run_uid: &str) -> Option<String> {
    let run = crate::research::store::run_load(c, run_uid).ok()?;
    let doc = research_engine::render::document(&research_engine::report::build(&run, None));
    Some(research_engine::render::markdown(&doc))
}

/// 概念研究的一张卡：一句一行
fn from_card(c: &Connection, reference: &str) -> Option<String> {
    let (run, key) = reference.split_once('#')?;
    let mut st = c
        .prepare("SELECT s.body FROM concept_sentences s JOIN concept_cards k ON k.id = s.card_id JOIN concept_runs r ON r.id = k.run_id WHERE r.uid = ?1 AND k.key = ?2 ORDER BY s.position")
        .ok()?;
    let lines: Vec<String> = st.query_map(params![run, key], |r| r.get(0)).ok()?.filter_map(Result::ok).collect();
    (!lines.is_empty()).then(|| lines.join("\n\n"))
}

/// 正文用 engine-txt 切（1.3.0 起种进来、改了正文的材料，`kb_materials.chunking = 1`）：当 Markdown 读，标题单独一块；读不了照旧按空行切
pub fn chunk_markdown(body: &str) -> Vec<Block> {
    match engine_txt::from_bytes(body.as_bytes(), Some("材料.md"), &engine_txt::Options::default()) {
        Ok(doc) => super::files::doc_blocks(&doc),
        Err(_) => chunk(body),
    }
}

/// 一份材料该有的块。书的文本已经删了：None（留着原来抄下的）；本机文件：None（块只由种进来写，`kb::files`）
fn blocks_of(c: &Connection, id: i64) -> Result<Option<Vec<Block>>, String> {
    let (body, source_kind, source_ref, chunking): (String, Option<String>, Option<String>, i64) =
        c.query_row("SELECT body, source_kind, source_ref, chunking FROM kb_materials WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?;
    let chunk = |s: &str| if chunking == 1 { chunk_markdown(s) } else { chunk(s) };
    // 本机文件、附件已经永久删掉的 PDF：块只由别处写（或再也不写），这里留着原来的
    if source_kind.as_deref() == Some(super::files::SOURCE) || source_kind.as_deref() == Some(super::pdf::GONE) {
        return Ok(None);
    }
    let source = || -> Option<String> {
        match (source_kind.as_deref(), source_ref.as_deref()) {
            (Some("research_run"), Some(r)) => from_report(c, r),
            (Some("concept_card"), Some(r)) => from_card(c, r),
            _ => None,
        }
    };
    if let (Some("concept_text"), Some(r)) = (source_kind.as_deref(), source_ref.as_deref()) {
        return from_text(c, r);
    }
    // 对话里取回的网页：块就是那一页的块（小标题记在名下）
    if let (Some("web_page"), Some(r)) = (source_kind.as_deref(), source_ref.as_deref()) {
        let Ok(page) = r.parse::<i64>() else { return Ok(None) };
        let blocks = crate::web::store::blocks(c, page)?;
        if blocks.is_empty() {
            return Ok(None);
        }
        // 1.3.0 起取回的网页每段有引擎的编号：重抓、再种一次时按它对回
        return Ok(Some(blocks.into_iter().map(|b| Block { role: b.role, unit_label: b.heading, page: b.page.map(|p| p.to_string()), text: b.text, anchor: b.key, loc: b.label, ..Block::default() }).collect()));
    }
    // 文献库的 PDF（1.2.0 第 3 期）：每页的字切块；后台还没读完先不切
    if let (Some(super::pdf::SOURCE), Some(r)) = (source_kind.as_deref(), source_ref.as_deref()) {
        let Ok(a) = r.parse::<i64>() else { return Ok(None) };
        return super::pdf::blocks(c, a);
    }
    if !body.trim().is_empty() {
        return Ok(Some(chunk(&body)));
    }
    Ok(Some(source().map(|s| chunk(&s)).unwrap_or_default()))
}

/// 重切一份材料（块见 `write`）。来源没了（书的文本删了）、本机文件：留着原来的块。返回块数
pub fn sync(c: &Connection, material: i64) -> Result<usize, String> {
    let Some(blocks) = blocks_of(c, material)? else {
        return c.query_row("SELECT COUNT(*) FROM passages WHERE material_id = ?1", [material], |r| r.get::<_, i64>(0)).map(|n| n as usize).map_err(err);
    };
    write(c, material, &blocks)
}

/// 把一份材料的块换成 `blocks`：块都有引擎的编号（anchor）时按编号对回，没有时按位置（seq）对回；对上的块留着原来的 id
/// （编号 `[P123]` 不变），只改变了的字；多出来的删、少的补。检索的索引跟着改（向量按文字的散列，变了的下次重算）。返回块数
pub fn write(c: &Connection, material: i64, blocks: &[Block]) -> Result<usize, String> {
    // 旧的块：（id, seq, anchor, role, text）
    let old: Vec<(i64, i64, Option<String>, String, String)> = {
        let mut st = c.prepare("SELECT id, seq, anchor, role, text FROM passages WHERE material_id = ?1 ORDER BY seq").map_err(err)?;
        st.query_map([material], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    let by_anchor = !blocks.is_empty() && blocks.iter().all(|b| b.anchor.is_some());
    let mut pool: std::collections::HashMap<String, (i64, String, String)> = std::collections::HashMap::new();
    let mut by_seq: std::collections::HashMap<i64, (i64, String, String)> = std::collections::HashMap::new();
    for (id, seq, anchor, role, text) in &old {
        match anchor {
            Some(a) if by_anchor => {
                pool.entry(a.clone()).or_insert((*id, role.clone(), text.clone()));
            }
            _ if !by_anchor => {
                by_seq.insert(*seq, (*id, role.clone(), text.clone()));
            }
            _ => {}
        }
    }
    // 按编号对回时块的先后会变：先把旧的 seq 挪开（UNIQUE (material_id, seq)），最后删掉没对上的
    if by_anchor {
        c.execute("UPDATE passages SET seq = -1 - seq WHERE material_id = ?1", [material]).map_err(err)?;
    }
    let mut kept: std::collections::HashSet<i64> = std::collections::HashSet::new();
    let mut changed: Vec<(i64, String, String)> = Vec::new(); // (id, role, text)：索引要重写的
    {
        let mut upd = c
            .prepare("UPDATE passages SET seq = ?2, role = ?3, key = ?4, unit_key = ?5, unit_label = ?6, page = ?7, text = ?8, attachment_id = ?9, pdf_page = ?10, anchor = ?11, loc = ?12 WHERE id = ?1")
            .map_err(err)?;
        let mut ins = c
            .prepare("INSERT INTO passages (material_id, seq, role, key, unit_key, unit_label, page, text, attachment_id, pdf_page, anchor, loc) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)")
            .map_err(err)?;
        for (seq, b) in blocks.iter().enumerate() {
            let hit = if by_anchor { b.anchor.as_ref().and_then(|a| pool.remove(a)) } else { by_seq.remove(&(seq as i64)) };
            match hit {
                Some((id, role, text)) => {
                    upd.execute(params![id, seq as i64, b.role, b.key, b.unit_key, b.unit_label, b.page, b.text, b.attachment, b.pdf_page, b.anchor, b.loc]).map_err(err)?;
                    kept.insert(id);
                    if role != b.role || text != b.text {
                        changed.push((id, b.role.clone(), b.text.clone()));
                    }
                }
                None => {
                    ins.execute(params![material, seq as i64, b.role, b.key, b.unit_key, b.unit_label, b.page, b.text, b.attachment, b.pdf_page, b.anchor, b.loc]).map_err(err)?;
                    changed.push((c.last_insert_rowid(), b.role.clone(), b.text.clone()));
                }
            }
        }
    }
    let gone: Vec<i64> = old.iter().map(|o| o.0).filter(|id| !kept.contains(id)).collect();
    for id in &gone {
        c.execute("DELETE FROM passages WHERE id = ?1", [id]).map_err(err)?;
    }
    index::update(c, &changed, &gone)?;
    Ok(blocks.len())
}

/// 来源变了（书重新解析过）：那份材料重切
pub fn sync_source(c: &Connection, kind: &str, reference: &str) -> Result<(), String> {
    if let Some(uid) = super::store::by_source(c, kind, reference)? {
        sync(c, super::store::material_id(c, &uid)?)?;
    }
    Ok(())
}

// ---------- 读 ----------

const COLUMNS: &str = "id, material_id, seq, role, key, unit_key, unit_label, page, text, attachment_id, pdf_page, anchor, loc";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Passage> {
    Ok(Passage {
        id: r.get(0)?,
        material_id: r.get(1)?,
        seq: r.get(2)?,
        role: r.get(3)?,
        key: r.get(4)?,
        unit_key: r.get(5)?,
        unit_label: r.get(6)?,
        page: r.get(7)?,
        text: r.get(8)?,
        attachment: r.get(9)?,
        pdf_page: r.get(10)?,
        anchor: r.get(11)?,
        loc: r.get(12)?,
    })
}

pub fn get(c: &Connection, id: i64) -> Result<Option<Passage>, String> {
    c.query_row(&format!("SELECT {COLUMNS} FROM passages WHERE id = ?1"), [id], row).optional().map_err(err)
}

pub fn at(c: &Connection, material: i64, seq: i64) -> Result<Option<Passage>, String> {
    c.query_row(&format!("SELECT {COLUMNS} FROM passages WHERE material_id = ?1 AND seq = ?2"), params![material, seq], row).optional().map_err(err)
}

fn many(c: &Connection, sql: &str, args: impl rusqlite::Params) -> Result<Vec<Passage>, String> {
    let mut st = c.prepare(&format!("SELECT {COLUMNS} FROM passages WHERE {sql}")).map_err(err)?;
    st.query_map(args, row).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 一章的块。书按章（`unit_key`）；别的材料按小标题（`unit_label`），都没有就是整份
pub fn unit(c: &Connection, material: i64, unit_key: &str, unit_label: &str) -> Result<Vec<Passage>, String> {
    if !unit_key.is_empty() {
        many(c, "material_id = ?1 AND unit_key = ?2 ORDER BY seq", params![material, unit_key])
    } else {
        many(c, "material_id = ?1 AND unit_key = '' AND unit_label = ?2 ORDER BY seq", params![material, unit_label])
    }
}

/// 一块前后各 `around` 块（同一章里）
pub fn around(c: &Connection, p: &Passage, around: i64) -> Result<Vec<Passage>, String> {
    let all = many(c, "material_id = ?1 AND seq BETWEEN ?2 AND ?3 ORDER BY seq", params![p.material_id, p.seq - around, p.seq + around])?;
    Ok(all.into_iter().filter(|x| x.unit_key == p.unit_key && (!p.unit_key.is_empty() || x.unit_label == p.unit_label)).collect())
}

pub fn all(c: &Connection, material: i64) -> Result<Vec<Passage>, String> {
    many(c, "material_id = ?1 ORDER BY seq", [material])
}

/// 目录里的一章
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitInfo {
    pub key: String,
    pub label: String,
    /// 能读的块数（标题、前后附不算）
    pub count: usize,
    pub chars: usize,
    /// 第一块
    pub first: i64,
}

/// 一份材料的目录：按出现的顺序，一章一行（前后附、只有标题的不列）
pub fn outline(c: &Connection, material: i64) -> Result<Vec<UnitInfo>, String> {
    let mut out: Vec<UnitInfo> = Vec::new();
    for p in all(c, material)? {
        let (key, label) = (p.unit_key.clone(), p.unit_label.clone());
        let i = match out.iter().position(|u| u.key == key && u.label == label) {
            Some(i) => i,
            None => {
                out.push(UnitInfo { key, label, count: 0, chars: 0, first: p.id });
                out.len() - 1
            }
        };
        if searchable(&p.role) {
            out[i].count += 1;
            out[i].chars += p.text.chars().count();
        }
    }
    out.retain(|u| u.count > 0);
    Ok(out)
}
