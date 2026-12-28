//! 段落块（migration 0011）：检索、读原文、引用都对着它。
//!
//! - **书**（来源是解析好的文本）：一段一块，段落号、页码、所在的章照文本（`concept_paragraphs` 原样抄一份，seq 一样，对齐靠它）。
//!   书的文本删了，知识库里这份还在；重新解析了就重抄（`sync_source`）。
//! - **网页快照**（来源是对话里取回的一页）：块就是那一页的块。
//! - **文献库的 PDF**（1.2.0 第 3 期，`kb::pdf`）：每页的字切块，不跨页，块记附件、物理页码、页标签。
//! - **本机文件**（1.3.0 第 3 期，`kb::files`）：引擎的单元和切块，块记引擎的编号（`anchor`）和位置（`loc`）；块只由种进来写。
//! - **别的材料**：1.3.0 起种进来、改了正文的（`chunking = 1`）用 engine-txt 当 Markdown 切（标题单独一块，块记编号和位置）；
//!   以前种的照旧按空行切，太短的并在一起、太长的在句末拆开，单独一行的 `#` 小标题是标题块，后面的块记在它名下。
//! - 重切时对上的块留着原来的 id（编号 `[P123]` 不变），只改变了的字；多出来的删、少的补。块都有引擎的编号时按编号对，
//!   不然按位置（seq）对。
//! - **同一份 PDF** 重切（重读、补认表格）一块都不删、一个字都不改（`keep_all`）：同一页上字一样的留着 id，对不上的旧块
//!   （连同以前的表格、碰到表格的块剩下的字）改成 `matter` 排在那一页后面：不进检索、通读时不出现，引用照样点得开。
//!   换了内容的 PDF 照上一条；切过表格的按页和字对（`by_page`）。

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::index;
use crate::common::err;
use crate::pdf::tables::is_table;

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
    /// 扫描页上字进了表格的块（`kb::pdf`，`matter`）：只有以前就切过、有编号的才留，没有就不写
    pub swallowed: bool,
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

/// 一本解析好的书：一段一块。从 PDF 解析的书（页码是物理页码）：块记上附件和物理页码，页码显示成页标签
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
    if let (Some("concept_text"), Some(r)) = (source_kind.as_deref(), source_ref.as_deref()) {
        return from_text(c, r);
    }
    // 对话里取回的网页：块就是那一页的块（小标题记在名下；搜索快照的 heading 存结果网址，不当章名，整份一章）
    if let (Some("web_page"), Some(r)) = (source_kind.as_deref(), source_ref.as_deref()) {
        let Ok(page) = r.parse::<i64>() else { return Ok(None) };
        let is_search = crate::web::store::page(c, page)?.is_some_and(|p| p.is_search());
        let blocks = crate::web::store::blocks(c, page)?;
        if blocks.is_empty() {
            return Ok(None);
        }
        // 1.3.0 起取回的网页每段有引擎的编号：重抓、再种一次时按它对回
        return Ok(Some(
            blocks
                .into_iter()
                .map(|b| Block {
                    role: b.role,
                    unit_label: if is_search { String::new() } else { b.heading },
                    page: b.page.map(|p| p.to_string()),
                    text: b.text,
                    anchor: b.key,
                    loc: b.label,
                    ..Block::default()
                })
                .collect(),
        ));
    }
    // 文献库的 PDF（1.2.0 第 3 期）：每页的字切块；后台还没读完先不切
    if let (Some(super::pdf::SOURCE), Some(r)) = (source_kind.as_deref(), source_ref.as_deref()) {
        let Ok(a) = r.parse::<i64>() else { return Ok(None) };
        return super::pdf::blocks(c, a);
    }
    Ok(Some(if body.trim().is_empty() { Vec::new() } else { chunk(&body) }))
}

/// 重切一份材料（块见 `write`）。来源没了（书的文本删了）、本机文件：留着原来的块。返回块数
pub fn sync(c: &Connection, material: i64) -> Result<usize, String> {
    let Some(blocks) = blocks_of(c, material)? else {
        return c.query_row("SELECT COUNT(*) FROM passages WHERE material_id = ?1", [material], |r| r.get::<_, i64>(0)).map(|n| n as usize).map_err(err);
    };
    // 文献库附件的内容不会变（换一份文件就是另一个附件）：总是同一份 PDF
    let pdf = c.query_row("SELECT source_kind = ?2 FROM kb_materials WHERE id = ?1", params![material, super::pdf::SOURCE], |r| r.get::<_, Option<bool>>(0)).map_err(err)?.unwrap_or(false);
    if pdf { write_pdf(c, material, &blocks, true) } else { write(c, material, &blocks) }
}

/// 重切时一块怎么来
enum Step<'a> {
    /// 写这一块，对上了旧块（`old` 的下标）的用它的编号
    Put(&'a Block, Option<usize>),
    /// 对不上的旧块：原文、编号都留着，改成 `matter`
    Retire(usize),
}

/// 把一份材料的块换成 `blocks`：块都有引擎的编号（anchor）时按编号对回，别的按位置（seq）对回；对上的块留着原来的 id
/// （编号 `[P123]` 不变），只改变了的字；多出来的删、少的补。检索的索引跟着改（向量按文字的散列，变了的下次重算）。返回块数
pub fn write(c: &Connection, material: i64, blocks: &[Block]) -> Result<usize, String> {
    let old = all(c, material)?;
    if !blocks.is_empty() && blocks.iter().all(|b| b.anchor.is_some()) {
        let mut pool: HashMap<&str, usize> = HashMap::new();
        for (i, o) in old.iter().enumerate() {
            if let Some(a) = &o.anchor {
                pool.entry(a).or_insert(i);
            }
        }
        let steps = blocks.iter().map(|b| Step::Put(b, b.anchor.as_deref().and_then(|a| pool.remove(a)))).collect();
        return apply(c, material, &old, steps, true, false);
    }
    apply(c, material, &old, by_seq(&old, blocks), false, false)
}

/// 重切一份 PDF。`same`：旧段落就是从这份内容切的，一块都不删、不改字；换了内容的照 `write`（切过表格的位置早错开了，按页和字对）
pub fn write_pdf(c: &Connection, material: i64, blocks: &[Block], same: bool) -> Result<usize, String> {
    let old = all(c, material)?;
    if same {
        return apply(c, material, &old, keep_all(&old, blocks), true, true);
    }
    let tabled = blocks.iter().any(|b| b.swallowed) || old.iter().any(|o| o.role == "matter" || is_table(&o.text));
    let steps = if tabled { by_page(&old, blocks) } else { by_seq(&old, blocks) };
    apply(c, material, &old, steps, tabled, false)
}

/// 照 `steps` 写。`moved`：块的先后可能变，先把旧的 seq 挪开（UNIQUE (material_id, seq)）；`keep_text`：对上的旧块字不动（只差空白）
fn apply(c: &Connection, material: i64, old: &[Passage], steps: Vec<Step>, moved: bool, keep_text: bool) -> Result<usize, String> {
    if moved {
        c.execute("UPDATE passages SET seq = -1 - seq WHERE material_id = ?1", [material]).map_err(err)?;
    }
    let mut kept: HashSet<i64> = HashSet::new();
    let mut changed: Vec<(i64, String, String)> = Vec::new(); // (id, role, text)：索引要重写的
    {
        let mut upd = c
            .prepare("UPDATE passages SET seq = ?2, role = ?3, key = ?4, unit_key = ?5, unit_label = ?6, page = ?7, text = ?8, attachment_id = ?9, pdf_page = ?10, anchor = ?11, loc = ?12 WHERE id = ?1")
            .map_err(err)?;
        for (seq, step) in (0_i64..).zip(&steps) {
            match step {
                Step::Put(b, Some(i)) => {
                    let o = &old[*i];
                    let text = if keep_text { &o.text } else { &b.text };
                    upd.execute(params![o.id, seq, b.role, b.key, b.unit_key, b.unit_label, b.page, text, b.attachment, b.pdf_page, b.anchor, b.loc]).map_err(err)?;
                    kept.insert(o.id);
                    if o.role != b.role || o.text != *text {
                        changed.push((o.id, b.role.clone(), text.clone()));
                    }
                }
                Step::Put(b, None) => changed.push((insert(c, material, seq, b)?, b.role.clone(), b.text.clone())),
                Step::Retire(i) => {
                    kept.insert(old[*i].id);
                    changed.extend(retire(c, &old[*i], seq)?);
                }
            }
        }
    }
    let gone: Vec<i64> = old.iter().map(|o| o.id).filter(|id| !kept.contains(id)).collect();
    for id in &gone {
        c.execute("DELETE FROM passages WHERE id = ?1", [id]).map_err(err)?;
    }
    index::update(c, &changed, &gone)?;
    Ok(steps.len())
}

/// 旧块改成不进检索的，挪到 `seq`；本来就是的不用动索引
fn retire(c: &Connection, o: &Passage, seq: i64) -> Result<Option<(i64, String, String)>, String> {
    c.prepare_cached("UPDATE passages SET seq = ?2, role = 'matter' WHERE id = ?1").map_err(err)?.execute(params![o.id, seq]).map_err(err)?;
    Ok((o.role != "matter").then(|| (o.id, "matter".into(), o.text.clone())))
}

fn insert(c: &Connection, material: i64, seq: i64, b: &Block) -> Result<i64, String> {
    c.prepare_cached("INSERT INTO passages (material_id, seq, role, key, unit_key, unit_label, page, text, attachment_id, pdf_page, anchor, loc) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)")
        .map_err(err)?
        .execute(params![material, seq, b.role, b.key, b.unit_key, b.unit_label, b.page, b.text, b.attachment, b.pdf_page, b.anchor, b.loc])
        .map_err(err)?;
    Ok(c.last_insert_rowid())
}

/// 按位置对回：第几块就用原来第几块的编号
fn by_seq<'a>(old: &[Passage], blocks: &'a [Block]) -> Vec<Step<'a>> {
    let mut at: HashMap<i64, usize> = old.iter().enumerate().map(|(i, o)| (o.seq, i)).collect();
    blocks.iter().enumerate().map(|(seq, b)| Step::Put(b, at.remove(&(seq as i64)))).collect()
}

/// 同一份 PDF 重切：同一页上字一样（只差空白）的留着编号，别的块编新号，对不上的旧块一个不少排在那一页后面。
/// 以前对不上、这次又切出来的，编号照样接回去。`blocks` 按页排
fn keep_all<'a>(old: &[Passage], blocks: &'a [Block]) -> Vec<Step<'a>> {
    let mut same: HashMap<(Option<i64>, String), Vec<usize>> = HashMap::new();
    for (i, o) in old.iter().enumerate() {
        same.entry((o.pdf_page, squeeze(&o.text))).or_default().push(i);
    }
    let hits: Vec<Option<usize>> = blocks
        .iter()
        .map(|b| {
            let left = same.get_mut(&(b.pdf_page, squeeze(&b.text))).filter(|l| !l.is_empty())?;
            // 同样的字有几块：先用角色也一样的
            Some(left.remove(left.iter().position(|&i| old[i].role == b.role).unwrap_or(0)))
        })
        .collect();
    let used: HashSet<usize> = hits.iter().flatten().copied().collect();
    let mut left: BTreeMap<Option<i64>, Vec<usize>> = BTreeMap::new();
    for (i, o) in old.iter().enumerate().filter(|(i, _)| !used.contains(i)) {
        left.entry(o.pdf_page).or_default().push(i);
    }
    let mut out: Vec<Step> = Vec::new();
    let mut hits = hits.into_iter();
    for page in blocks.chunk_by(|a, b| a.pdf_page == b.pdf_page) {
        // 前面几页这次一块都没有的
        while let Some(e) = left.first_entry().filter(|e| *e.key() < page[0].pdf_page) {
            out.extend(e.remove().into_iter().map(Step::Retire));
        }
        out.extend(page.iter().zip(&mut hits).filter(|(b, hit)| hit.is_some() || !b.swallowed).map(|(b, hit)| Step::Put(b, hit)));
        out.extend(left.remove(&page[0].pdf_page).unwrap_or_default().into_iter().map(Step::Retire));
    }
    out.extend(left.into_values().flatten().map(Step::Retire));
    out
}

/// 比字用的：空白都去掉，只有西文字母、数字之间的留一个（「1 200」和「1200」不算一样）
fn squeeze(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut gap = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            gap = true;
            continue;
        }
        if std::mem::take(&mut gap) && ch.is_ascii_alphanumeric() && out.ends_with(|c: char| c.is_ascii_alphanumeric()) {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

/// 换了内容、切过表格的 PDF 重切：多出来的表格会把后面的位置都推开，所以按「哪一页、什么字」对回。
/// 字没变的先对上；剩下的在同一页里按先后对（表格对表格、正文对正文），识别的字和上次略有出入时编号也留得住。
/// 被表格吃掉的（`swallowed`）只留以前就有编号的；旧块对不上、字却大半在被吃掉的那几块里的，也照这样留着
fn by_page<'a>(old: &[Passage], blocks: &'a [Block]) -> Vec<Step<'a>> {
    let mut same: HashMap<(Option<i64>, &str), VecDeque<usize>> = HashMap::new();
    for (i, o) in old.iter().enumerate() {
        same.entry((o.pdf_page, &o.text)).or_default().push_back(i);
    }
    let hits: Vec<Option<usize>> = blocks.iter().map(|b| same.get_mut(&(b.pdf_page, b.text.as_str())).and_then(VecDeque::pop_front)).collect();
    let used: HashSet<usize> = hits.iter().flatten().copied().collect();
    let mut left: HashMap<Option<i64>, Vec<usize>> = HashMap::new();
    for (i, o) in old.iter().enumerate().filter(|(i, _)| !used.contains(i)) {
        left.entry(o.pdf_page).or_default().push(i);
    }
    let mut out: Vec<Step> = Vec::new();
    let mut at = 0;
    for page in blocks.chunk_by(|a, b| a.pdf_page == b.pdf_page) {
        let rest = left.remove(&page[0].pdf_page).unwrap_or_default();
        let eaten: HashSet<(char, char)> = page.iter().filter(|b| b.swallowed).flat_map(|b| pairs(&b.text)).collect();
        let (mut keep, mut free): (Vec<usize>, Vec<usize>) = rest.into_iter().partition(|&i| {
            let ps = pairs(&old[i].text);
            !is_table(&old[i].text) && !ps.is_empty() && ps.iter().filter(|p| eaten.contains(p)).count() * 10 >= ps.len() * 6
        });
        for b in page {
            let hit = hits[at];
            at += 1;
            if b.swallowed {
                // 对不上的旧块跟在同一页第一块被吃掉的后面
                if hit.is_some() {
                    out.push(Step::Put(b, hit));
                }
                out.extend(keep.drain(..).map(Step::Retire));
                continue;
            }
            let hit = hit.or_else(|| free.iter().position(|&i| is_table(&old[i].text) == is_table(&b.text)).map(|k| free.remove(k)));
            out.push(Step::Put(b, hit));
        }
    }
    out
}

/// 去掉空白以后挨着的两个字
fn pairs(text: &str) -> Vec<(char, char)> {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    chars.windows(2).map(|w| (w[0], w[1])).collect()
}

/// 扫描件补认了表格（`kb::pdf::table_pages`）：只换这几页的块（页码从小到大，每页是整页重切好的），怎么对回照 `keep_all`；
/// 别的页一个字、一个编号都不动，只往后挪位置，几页一起挪一次。还没切过的材料不管（切的时候表格已经在了），交回换了没有
pub fn replace_pages(c: &Connection, material: i64, pages: &[(i64, Vec<Block>)]) -> Result<bool, String> {
    let rows: Vec<(i64, i64, Option<i64>)> = {
        let mut st = c.prepare("SELECT id, seq, pdf_page FROM passages WHERE material_id = ?1 ORDER BY seq").map_err(err)?;
        st.query_map([material], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    if rows.is_empty() || pages.is_empty() {
        return Ok(false);
    }
    // 章名、页码照这一页原来的块
    let mut cut: Vec<(Vec<Passage>, Vec<Block>)> = Vec::new();
    for (page, blocks) in pages {
        let old = many(c, "material_id = ?1 AND pdf_page = ?2 ORDER BY seq", params![material, page])?;
        let mut blocks = blocks.clone();
        if let Some(o) = old.first() {
            for b in &mut blocks {
                (b.key, b.unit_key, b.unit_label, b.page, b.attachment) = (o.key.clone(), o.unit_key.clone(), o.unit_label.clone(), o.page.clone(), o.attachment);
            }
        }
        cut.push((old, blocks));
    }
    let steps: Vec<Vec<Step>> = cut.iter().map(|(old, blocks)| keep_all(old, blocks)).collect();
    // 这几页各从第几个位置起；别的页的块挪到哪
    let mut starts: Vec<i64> = Vec::new();
    let mut moves: Vec<(i64, i64)> = Vec::new();
    let mut seq = 0;
    for (id, was, page) in rows {
        while starts.len() < pages.len() && page.is_some_and(|x| x >= pages[starts.len()].0) {
            starts.push(seq);
            seq += steps[starts.len() - 1].len() as i64;
        }
        if page.is_some_and(|x| pages.iter().any(|p| p.0 == x)) {
            continue;
        }
        if was != seq {
            moves.push((id, seq));
        }
        seq += 1;
    }
    while starts.len() < pages.len() {
        starts.push(seq);
        seq += steps[starts.len() - 1].len() as i64;
    }
    // 先把这几页的挪开；别的页只会往后挪，从最后一块挪起就撞不上
    for (page, _) in pages {
        c.execute("UPDATE passages SET seq = -1 - seq WHERE material_id = ?1 AND pdf_page = ?2", params![material, page]).map_err(err)?;
    }
    let mut upd = c.prepare("UPDATE passages SET seq = ?2 WHERE id = ?1").map_err(err)?;
    for (id, to) in moves.iter().rev() {
        upd.execute(params![id, to]).map_err(err)?;
    }
    let mut upd = c.prepare("UPDATE passages SET seq = ?2, role = ?3 WHERE id = ?1").map_err(err)?;
    let mut changed: Vec<(i64, String, String)> = Vec::new();
    for ((start, steps), (old, _)) in starts.into_iter().zip(steps).zip(&cut) {
        for (seq, step) in (start..).zip(steps) {
            match step {
                Step::Put(b, Some(i)) => {
                    upd.execute(params![old[i].id, seq, b.role]).map_err(err)?;
                    if old[i].role != b.role {
                        changed.push((old[i].id, b.role.clone(), old[i].text.clone()));
                    }
                }
                Step::Put(b, None) => changed.push((insert(c, material, seq, b)?, b.role.clone(), b.text.clone())),
                Step::Retire(i) => changed.extend(retire(c, &old[i], seq)?),
            }
        }
    }
    index::update(c, &changed, &[])?;
    Ok(!changed.is_empty())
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

/// 一块前后各 `around` 块（同一章里）；通读时不出现的（`matter`）不占数
pub fn around(c: &Connection, p: &Passage, around: i64) -> Result<Vec<Passage>, String> {
    let mut all = many(c, "material_id = ?1 AND seq < ?2 AND role <> 'matter' ORDER BY seq DESC LIMIT ?3", params![p.material_id, p.seq, around])?;
    all.reverse();
    all.push(p.clone());
    all.extend(many(c, "material_id = ?1 AND seq > ?2 AND role <> 'matter' ORDER BY seq LIMIT ?3", params![p.material_id, p.seq, around])?);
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
    /// 第一块（通读时不出现的不算）
    pub first: i64,
}

/// 一份材料的目录：按出现的顺序，一章一行（前后附、只有标题的不列）
pub fn outline(c: &Connection, material: i64) -> Result<Vec<UnitInfo>, String> {
    let mut out: Vec<UnitInfo> = Vec::new();
    for p in all(c, material)?.into_iter().filter(|p| p.role != "matter") {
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
