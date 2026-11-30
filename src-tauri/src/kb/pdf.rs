//! 文献库的 PDF 种进知识库（1.2.0 第 3 期，`decisions/0042`）。
//!
//! - **一份材料**：`source_kind = attachment`、`source_ref` = 附件 id。种类是「全文」，一大半页是本机识别出来的算「扫描件」。
//!   同一个附件全库一份（和别的来源一样，`store::material_add` 去重）。
//! - **块**：从 `pdf-text.db` 每页的字切（后台读出来的，扫描页是本机识别的）。PDF 的字一行一行、没有空行，
//!   先按行认出段（短行收尾），一段里的行接起来（西文行尾的连字符去掉），再照别的材料的规则并短拆长；**块不跨页**。
//!   每块记附件、物理页码（`pdf_page`）、页标签（`page`，显示用）。
//! - **后台还没读完**的 PDF 先种着（0 块），读完了再切（`on_pdf_ready`）；种进来的 PDF 后台先读（`pdf::store::next`）。
//! - **章**：PDF 目录（书签）的第一层，只有一项时用它下面那层；`unit_key` 是第几章（1、2……），`unit_label` 是标题，
//!   第一章前面的页算「开头」。没有目录：40 页以内是一整份，再长每 20 页一章（「第 21–40 页」）。

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::passages::{Block, chunk};
use super::store::{self, Material};
use crate::common::err;
use crate::pdf::{PageText, Source};

pub const SOURCE: &str = "attachment";

/// 没有目录时：这么多页以内是一整份，再长每 `CHAPTER_PAGES` 页一章
const WHOLE_PAGES: u32 = 40;
const CHAPTER_PAGES: u32 = 20;

/// 文献库里一份能种的 PDF
#[derive(Clone, Debug, PartialEq)]
pub struct LibPdf {
    pub attachment: i64,
    pub sha256: String,
    pub item: Option<i64>,
    pub title: String,
    pub sub: String,
}

/// 文献库里这个附件能不能种：不在回收站、是 PDF、文件在
pub fn lib_pdf(c: &Connection, attachment: i64) -> Result<LibPdf, String> {
    let sql = format!(
        "SELECT x.attachment_id, x.sha256, x.item_id, x.name, x.item_title,
                (SELECT {} FROM creators cr WHERE cr.item_id = x.item_id ORDER BY cr.position LIMIT 1),
                (SELECT COUNT(*) FROM creators cr WHERE cr.item_id = x.item_id),
                (SELECT year FROM items i WHERE i.id = x.item_id)
           FROM ({}) x WHERE x.attachment_id = ?1",
        crate::library::CREATOR_NAME,
        crate::pdf::store::LIBRARY_PDFS
    );
    let row = c
        .query_row(&sql, [attachment], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, Option<String>>(5)?, r.get::<_, i64>(6)?, r.get::<_, Option<i64>>(7)?))
        })
        .optional()
        .map_err(err)?;
    let Some((attachment, sha256, item, name, item_title, creator, creators, year)) = row else {
        return Err("文献库里没有这份 PDF（不是 PDF、在回收站里，或者文件丢了）。".into());
    };
    let title = if item_title.trim().is_empty() {
        name.trim_end_matches(".pdf").to_string()
    } else {
        // 同一条文献另存出来的几份（整理过、签好的……）：标题后面带上，知识库里分得开
        match crate::reader::copy::made_suffix(&name) {
            Some(s) if !item_title.ends_with(&format!("（{s}）")) => format!("{item_title}（{s}）"),
            _ => item_title,
        }
    };
    let by = creator.filter(|s| !s.trim().is_empty()).map(|c| if creators > 1 { format!("{c} 等") } else { c });
    let sub = [by, year.map(|y| y.to_string())].into_iter().flatten().collect::<Vec<_>>().join(" ");
    Ok(LibPdf { attachment, sha256, item, title: if title.trim().is_empty() { "（没有标题的 PDF）".into() } else { title }, sub })
}

/// 种进去的样子（种类先按「全文」，切好以后按识别的页数改成「扫描件」）
pub fn material(p: &LibPdf, kb: &str) -> Material {
    Material { kb: kb.into(), kind: "full".into(), title: p.title.clone(), sub: p.sub.clone(), stage: 0, source_kind: Some(SOURCE.into()), source_ref: Some(p.attachment.to_string()), ..Default::default() }
}

/// 种的结果（给界面一句话）
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Planted {
    /// 新种进来的
    pub added: usize,
    /// 已经在知识库里的（放进了这个库）
    pub joined: usize,
    /// 后台还没读完、读完了才切块的
    pub waiting: usize,
    /// 种不了的（不是 PDF、文件丢了……）
    pub skipped: usize,
    /// 只种了一份时：那一份
    pub material: Option<Material>,
}

/// 种进一个库（几份）。一份种不了只算 skipped，别的照种
pub fn plant(c: &Connection, attachments: &[i64], kb: &str, now: &str) -> Result<Planted, String> {
    let mut out = Planted::default();
    let mut seen = std::collections::HashSet::new();
    for &a in attachments {
        if !seen.insert(a) {
            continue;
        }
        let Ok(p) = lib_pdf(c, a) else {
            out.skipped += 1;
            continue;
        };
        let existed = store::by_source(c, SOURCE, &a.to_string())?.is_some();
        let m = store::material_add(c, &material(&p, kb), now)?;
        // 后台已经读完的（文献库的 PDF 多半是这样）：现在就认出扫描件（第 7 期修：以前只在读完那一刻认，先读后种的一直是「全文」）
        if m.passages > 0 {
            settle_kind(c, m.id, &p.sha256)?;
        }
        let m = if m.passages > 0 { store::material_get(c, &m.uid)? } else { m };
        if existed {
            out.joined += 1;
        } else {
            out.added += 1;
        }
        if m.passages == 0 {
            out.waiting += 1;
        }
        out.material = Some(m);
    }
    if out.added + out.joined != 1 {
        out.material = None;
    }
    Ok(out)
}

/// 一个集合里的 PDF（集合里的文献的 PDF、集合里的独立 PDF），按附件号
pub fn collection_pdfs(c: &Connection, collection: i64, include_children: bool) -> Result<Vec<i64>, String> {
    let ids = crate::library::collection_ids(c, collection, include_children)?;
    let list = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    let sql = format!(
        "SELECT DISTINCT x.attachment_id FROM ({}) x
          WHERE x.item_id IN (SELECT item_id FROM collection_items WHERE collection_id IN ({list}))
             OR x.attachment_id IN (SELECT attachment_id FROM collection_attachments WHERE collection_id IN ({list}))
          ORDER BY x.attachment_id",
        crate::pdf::store::LIBRARY_PDFS
    );
    let mut st = c.prepare(&sql).map_err(err)?;
    st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 一条文献的 PDF（按附件号）
pub fn item_pdfs(c: &Connection, item: i64) -> Result<Vec<i64>, String> {
    let mut st = c.prepare(&format!("SELECT x.attachment_id FROM ({}) x WHERE x.item_id = ?1 ORDER BY x.attachment_id", crate::pdf::store::LIBRARY_PDFS)).map_err(err)?;
    st.query_map([item], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

// ---------- 切 ----------

/// 一份 PDF 种进来的材料的块；后台还没读完：None（先 0 块）
pub fn blocks(c: &Connection, attachment: i64) -> Result<Option<Vec<Block>>, String> {
    let sha: Option<String> = c.query_row("SELECT sha256 FROM attachments WHERE id = ?1", [attachment], |r| r.get(0)).optional().map_err(err)?.flatten();
    let Some(sha) = sha else { return Ok(None) };
    let Some(pages) = crate::pdf::store::pages(c, &sha, true)? else { return Ok(None) };
    let total = pages.iter().map(|p| p.index).max().unwrap_or(0);
    let chapters = crate::pdf::store::outline(c, &sha)?.unwrap_or_default();
    let units = Units::new(&chapters, total);
    let mut out = Vec::new();
    for p in &pages {
        if !matches!(p.source, Source::Text | Source::Ocr) || p.text.trim().is_empty() {
            continue;
        }
        let (key, label) = units.of(p.index);
        let page = Some(page_label(p));
        for b in page_blocks(&p.text) {
            out.push(Block { role: b.role, unit_key: key.clone(), unit_label: label.clone(), page: page.clone(), text: b.text, attachment: Some(attachment), pdf_page: Some(p.index as i64), ..Block::default() });
        }
    }
    Ok(Some(out))
}

/// 显示的页码：有页标签用页标签（印刷的页码），没有用物理页码
pub fn page_label(p: &PageText) -> String {
    p.label.clone().filter(|l| !l.trim().is_empty()).unwrap_or_else(|| p.index.to_string())
}

/// 一页的字切成块：认段、接行、并短拆长（不跨页）
pub fn page_blocks(text: &str) -> Vec<Block> {
    let paras = paragraphs(text);
    // 「#」开头的一段在 chunk 里会被当成小标题：去掉
    chunk(&paras.iter().map(|p| p.trim_start_matches('#').trim().to_string()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n"))
}

/// 按行认段：短行（比这一页常见的行短四分之一以上）收尾一段；一段里的行接起来
pub fn paragraphs(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        return Vec::new();
    }
    let mut lens: Vec<usize> = lines.iter().map(|l| width(l)).filter(|&n| n >= 15).collect();
    lens.sort_unstable();
    // 常见的行长：长行里的中位数（只有几行短的就不按长短分）
    let typical = if lens.len() >= 3 { lens[lens.len() / 2] } else { 0 };
    let mut out = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    for l in lines {
        let short = typical > 0 && width(l) * 4 < typical * 3;
        // 短行前面一行已经是句末：短行是小标题（或一行的段），自己一段
        if short && cur.last().is_some_and(|p| ends_sentence(p)) {
            out.push(join_lines(&cur));
            cur.clear();
        }
        cur.push(l);
        if short {
            out.push(join_lines(&cur));
            cur.clear();
        }
    }
    if !cur.is_empty() {
        out.push(join_lines(&cur));
    }
    out.retain(|p| !p.trim().is_empty());
    out
}

fn ends_sentence(line: &str) -> bool {
    line.trim_end().ends_with(['.', '。', '!', '！', '?', '？', ':', '：', '”', '"', '」', '』'])
}

/// 一行有多宽：中日韩一个字算两个
fn width(s: &str) -> usize {
    s.chars().map(|c| if wide(c) { 2 } else { 1 }).sum()
}

fn wide(c: char) -> bool {
    (c as u32) >= 0x2E80
}

/// 一段里的行接起来：西文行尾的连字符接着小写字母就去掉；中文和中文之间不加空格；别的加一个空格
pub fn join_lines(lines: &[&str]) -> String {
    let mut out = String::new();
    for l in lines {
        let l = l.trim();
        if l.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(l);
            continue;
        }
        let mut tail = out.chars().rev();
        let (last, before) = (tail.next().unwrap_or(' '), tail.next().unwrap_or(' '));
        let first = l.chars().next().unwrap_or(' ');
        if last == '-' && before.is_alphabetic() && first.is_lowercase() {
            out.pop();
        } else if !(wide(last) && wide(first)) {
            out.push(' ');
        }
        out.push_str(l);
    }
    out
}

/// 每一页在哪一章
struct Units {
    /// （从哪一页起, 章号, 章名），按页排
    starts: Vec<(u32, String, String)>,
}

impl Units {
    fn new(chapters: &[(u32, String)], total: u32) -> Units {
        let mut starts: Vec<(u32, String, String)> = Vec::new();
        if !chapters.is_empty() {
            if chapters[0].0 > 1 {
                starts.push((1, "0".into(), "开头".into()));
            }
            for (i, (page, title)) in chapters.iter().enumerate() {
                starts.push((*page, (i + 1).to_string(), title.clone()));
            }
        } else if total > WHOLE_PAGES {
            let mut from = 1;
            let mut n = 1;
            while from <= total {
                let to = (from + CHAPTER_PAGES - 1).min(total);
                starts.push((from, n.to_string(), format!("第 {from}–{to} 页")));
                from = to + 1;
                n += 1;
            }
        }
        Units { starts }
    }

    fn of(&self, page: u32) -> (String, String) {
        self.starts.iter().rev().find(|(from, ..)| *from <= page).map(|(_, k, l)| (k.clone(), l.clone())).unwrap_or_default()
    }
}

/// PDF 的目录取哪一层当章：第一层；第一层只有一项（书名）时用它下面那层。只要指向本文件某一页的，按页排、同一页留第一个
pub fn chapters(outline: &[engine_pdf::edit::OutlineItem]) -> Vec<(u32, String)> {
    let level: &[engine_pdf::edit::OutlineItem] = if outline.len() == 1 && outline[0].children.len() > 1 { &outline[0].children } else { outline };
    let mut out: Vec<(u32, String)> = level
        .iter()
        .filter_map(|o| match &o.target {
            engine_pdf::edit::Target::Page { page, .. } if !o.title.trim().is_empty() => Some((*page, o.title.trim().to_string())),
            _ => None,
        })
        .collect();
    out.sort_by_key(|(p, _)| *p);
    out.dedup_by_key(|(p, _)| *p);
    if out.len() < 2 { Vec::new() } else { out }
}

/// 后台读完一份 PDF：种进来的那几份材料切块，种类按识别的页数定。返回切了几份（有的话后台补向量）
/// 这份文件有没有种进哪个知识库（后台读完它时，种过的才要补向量）
pub fn planted(c: &Connection, sha256: &str) -> Result<bool, String> {
    c.query_row(
        "SELECT EXISTS (SELECT 1 FROM kb_materials m JOIN attachments a ON CAST(a.id AS TEXT) = m.source_ref WHERE m.source_kind = ?1 AND a.sha256 = ?2)",
        params![SOURCE, sha256],
        |r| r.get(0),
    )
    .map_err(err)
}

pub fn on_pdf_ready(c: &Connection, sha256: &str) -> Result<usize, String> {
    let ids: Vec<i64> = {
        let mut st = c
            .prepare("SELECT m.id FROM kb_materials m JOIN attachments a ON CAST(a.id AS TEXT) = m.source_ref WHERE m.source_kind = ?1 AND a.sha256 = ?2")
            .map_err(err)?;
        st.query_map(params![SOURCE, sha256], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    for &id in &ids {
        super::passages::sync(c, id)?;
        settle_kind(c, id, sha256)?;
    }
    Ok(ids.len())
}

/// 一大半有字的页是本机识别的：扫描件
pub fn settle_kind(c: &Connection, material: i64, sha256: &str) -> Result<(), String> {
    let (ocr, text): (i64, i64) = c
        .query_row("SELECT COALESCE(SUM(source = 'ocr'), 0), COALESCE(SUM(source IN ('text', 'ocr')), 0) FROM pdftext.pages WHERE sha256 = ?1", [sha256], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?;
    let kind = if text > 0 && ocr * 2 > text { "scan" } else { "full" };
    c.execute("UPDATE kb_materials SET kind = ?2 WHERE id = ?1 AND kind IN ('full', 'scan')", params![material, kind]).map_err(err)?;
    Ok(())
}

/// 文献库的 PDF 里还没种进知识库的（「种进来」的候选）：文献的标题、作者，几页
pub fn candidates(c: &Connection) -> Result<Vec<Material>, String> {
    let ready = crate::pdf::store::ready(c);
    let pages = if ready { "(SELECT t.pages FROM pdftext.files t WHERE t.sha256 = x.sha256 AND t.status = 'done')" } else { "NULL" };
    let sql = format!(
        "SELECT x.attachment_id, {pages} FROM ({}) x
          WHERE NOT EXISTS (SELECT 1 FROM kb_materials m WHERE m.source_kind = ?1 AND m.source_ref = CAST(x.attachment_id AS TEXT))
          ORDER BY x.attachment_id DESC",
        crate::pdf::store::LIBRARY_PDFS
    );
    let rows: Vec<(i64, Option<i64>)> = {
        let mut st = c.prepare(&sql).map_err(err)?;
        st.query_map([SOURCE], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    let mut out = Vec::new();
    for (a, pages) in rows {
        let Ok(p) = lib_pdf(c, a) else { continue };
        let mut m = material(&p, "");
        let what = match pages {
            Some(n) => format!("PDF · {n} 页"),
            None => "PDF · 后台还没读完".into(),
        };
        m.sub = [p.sub.as_str(), what.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
        m.stage = 0;
        out.push(m);
    }
    Ok(out)
}

/// 1.2.0 第 3 期以前后台读完的 PDF 没存目录：种进来之前补上（要读文件，命令层调，拿着锁也只是几毫秒）
pub fn fill_outlines(c: &Connection, attachments_dir: &std::path::Path, ids: &[i64]) -> Result<(), String> {
    for &a in ids {
        let Some(sha): Option<String> = c.query_row("SELECT sha256 FROM attachments WHERE id = ?1", [a], |r| r.get(0)).optional().map_err(err)?.flatten() else { continue };
        if crate::pdf::store::outline(c, &sha)?.is_some() || crate::pdf::store::status(c, &sha)?.map(|s| s.0) != Some("done".into()) {
            continue;
        }
        let Ok(crate::library::Openable::File(path)) = crate::library::attachment_target(c, attachments_dir, a) else { continue };
        if let Ok(doc) = engine_pdf::Document::open(&path) {
            crate::pdf::store::put_outline(c, &sha, &chapters(&doc.outline()))?;
        }
    }
    Ok(())
}

/// 阅读器里亮出一块：在它那一页上找这一段的字，交回原 PDF 坐标的框（pt、左下原点）。
/// 整段找不到（识别的字和这一次不一样）就找开头、结尾各一句；都找不到交回空的（只跳到那一页）
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Marks {
    pub attachment: i64,
    pub page: i64,
    pub rects: Vec<engine_pdf::edit::Rect>,
}

pub fn passage_marks(doc: &engine_pdf::Document, attachment: i64, page: i64, text: &str) -> Marks {
    use engine_pdf::find::{Match, Options, Query, find};
    let mut out = Marks { attachment, page, rects: Vec::new() };
    if page < 1 || page as u32 > doc.page_count() {
        return out;
    }
    let cancel = engine_pdf::Cancel::new();
    let look = |q: &str| -> Vec<engine_pdf::edit::Rect> {
        let query = Query { text: q.to_string(), max_hits: 2, context: 0 };
        match find(doc, &[page as u32], &query, &Options::default(), &cancel, &|_, _| {}) {
            Ok(f) => f.hits.into_iter().filter(|h| h.how == Match::Phrase).take(1).flat_map(|h| h.location.rects).collect(),
            Err(_) => Vec::new(),
        }
    };
    let whole = look(text);
    if !whole.is_empty() {
        out.rects = whole;
        return out;
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() > 120 {
        let head: String = chars[..60].iter().collect();
        let tail: String = chars[chars.len() - 60..].iter().collect();
        out.rects = [look(head.trim()), look(tail.trim())].concat();
    }
    out
}
