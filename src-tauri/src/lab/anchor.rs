//! 回跳原文（3.6.0 第 4 期）：一条出处现在该打开什么，字段照前端各个打开的口子给。资料不在了说清楚是哪一种。

use rusqlite::{Connection, params};
use serde::Serialize;

use super::spec;
use crate::{AppState, Studio};
use crate::common::err;
use crate::concept::commands::BookPassageAt;
use crate::kb::cite::Handle;
use crate::kb::{commands::passage_where, files, passages, retrieve};
use crate::notes::{self, LinkTarget};

const NO_PDF: &str = "这份 PDF 不在了。";
const NO_PASSAGE: &str = "这一段原文不在了。";
const NO_NOTE: &str = "这篇笔记不在了。";

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Spot {
    /// 文献库的 PDF：物理页码，认得出是哪一段就带段落号
    Attachment { attachment: i64, page: i64, passage: Option<i64> },
    /// `Sources/` 里的 PDF
    File { file: i64, page: i64, passage: Option<i64> },
    /// 笔记：相对 Studio 的路径，双链写了小标题、出处引了原话的带上
    Note { note: Option<String>, path: String, heading: Option<String>, quote: Option<String> },
    /// 原文面板里的一段（书、网页、别的文件），字段和 `kb_passage_where` 一样
    Material { material: String, passage: i64, book: Option<BookPassageAt> },
    /// 取回过、没挂进原文的网页
    Web { url: String },
}

/// 文献库里这个附件阅读器打不打得开：是 PDF、不在回收站、文件在
fn in_library(c: &Connection, studio: &Studio, id: i64) -> Result<bool, String> {
    let listed: bool = c.query_row(&format!("SELECT EXISTS (SELECT 1 FROM ({}) x WHERE x.attachment_id = ?1)", crate::pdf::store::LIBRARY_PDFS), [id], |r| r.get(0)).map_err(err)?;
    Ok(listed && matches!(crate::library::attachment_target(c, studio, id), Ok(crate::library::Openable::File(_))))
}

/// 这一页里哪一段有这句原话（空白不算）；还没切段、对不上的没有
fn quoted(c: &Connection, column: &str, id: i64, page: i64, quote: &str) -> Result<Option<i64>, String> {
    let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let quote = bare(quote);
    if quote.is_empty() {
        return Ok(None);
    }
    let mut st = c.prepare(&format!("SELECT id, text FROM passages WHERE {column} = ?1 AND pdf_page = ?2 ORDER BY seq")).map_err(err)?;
    let rows = st.query_map(params![id, page], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
    for row in rows {
        let (id, text) = row.map_err(err)?;
        if bare(&text).contains(&quote) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

fn passage(c: &Connection, studio: &Studio, handle: Handle) -> Result<Spot, String> {
    if let Handle::P(id) = handle {
        let p = passages::get(c, id)?.ok_or(NO_PASSAGE)?;
        // 出自 PDF 的进阅读器；PDF 不在了还有切好的字，落到原文面板
        if let Some(page) = p.pdf_page {
            if let Some(attachment) = p.attachment {
                if in_library(c, studio, attachment)? {
                    return Ok(Spot::Attachment { attachment, page, passage: Some(id) });
                }
            } else if let Some(file) = retrieve::source(c, p.material_id)?.pdf_file {
                return Ok(Spot::File { file, page, passage: Some(id) });
            }
        }
    }
    if let Some(at) = passage_where(c, handle)? {
        return Ok(Spot::Material { material: at.material, passage: at.passage, book: at.book });
    }
    let Handle::W(id) = handle else { return Err(NO_PASSAGE.into()) };
    let (block, page) = crate::web::store::block(c, id)?.ok_or(NO_PASSAGE)?;
    // 搜索快照的一条，网址在小标题里
    let url = if page.is_search() { block.heading } else { page.final_url };
    if url.starts_with("http") { Ok(Spot::Web { url }) } else { Err(NO_PASSAGE.into()) }
}

fn note(studio: &Studio, link: &str, quote: &str) -> Result<Spot, String> {
    let link = notes::wiki_links(link).next().ok_or(NO_NOTE)?;
    let (LinkTarget::File(target) | LinkTarget::Id(target)) = link.target;
    let (target, heading) = target.split_once('#').map_or((target, None), |(t, h)| (t.trim_end(), Some(h.trim().to_string())));
    let bare = target.strip_suffix(".md").unwrap_or(target);
    let notes = notes::scan(studio)?;
    let rel = |n: &notes::Existing| studio.rel(&n.path).unwrap_or_default();
    let found = notes.iter().find(|n| n.id.as_deref() == Some(bare))
        .or_else(|| notes.iter().find(|n| rel(n).strip_suffix(".md") == Some(bare)))
        .or_else(|| notes.iter().find(|n| n.path.file_stem().and_then(|s| s.to_str()) == Some(bare)));
    let found = match found {
        Some(found) => found,
        // 改过名的、并进别篇的
        None => *notes::log::aliases(&notes::log::entries(studio)?, |now| match now {
            notes::log::Now::Id(id) => notes.iter().find(|n| n.id.as_deref() == Some(id)),
            notes::log::Now::Folder(_) => None,
        }).get(bare).ok_or(NO_NOTE)?,
    };
    Ok(Spot::Note { note: found.id.clone(), path: rel(found), heading, quote: Some(quote.trim()).filter(|q| !q.is_empty()).map(str::to_string) })
}

/// 出处写的笔记名换成编号：以后改了名、别处又有了同名的也指得对。找不到、有几篇同名的照原样留着
pub(super) fn settle(studio: &Studio, spec: &mut serde_json::Value) {
    let Some(anchors) = spec.get_mut("anchor").and_then(|a| a.as_array_mut()) else { return };
    let mut notes = None;
    for at in anchors.iter_mut().filter_map(|a| a.get_mut("ref")) {
        let Some(link) = at.as_str().and_then(spec::place).filter(|t| t.starts_with("[[")) else { continue };
        let Some(notes::WikiLink { target: LinkTarget::File(target), label, .. }) = notes::wiki_links(&link).next() else { continue };
        let (name, heading) = target.split_once('#').map_or((target, ""), |(t, _)| (t.trim_end(), &target[t.len()..]));
        // 已经是编号的带着小标题也算「文件名」
        if notes::id_parts(name).is_some() { continue; }
        let bare = name.strip_suffix(".md").unwrap_or(name);
        let notes = notes.get_or_insert_with(|| notes::scan(studio).unwrap_or_default());
        let mut same: Vec<_> = notes.iter().filter(|n| studio.rel(&n.path).is_some_and(|rel| rel.strip_suffix(".md") == Some(bare))).collect();
        if same.is_empty() {
            same = notes.iter().filter(|n| n.path.file_stem().and_then(|s| s.to_str()) == Some(bare)).collect();
        }
        let [note] = same[..] else { continue };
        let Some(id) = note.id.as_deref().filter(|id| notes::id_parts(id).is_some()) else { continue };
        let settled = format!("[[{id}{heading}|{}]]", label.unwrap_or(target));
        if settled.chars().count() <= spec::REF_CHARS {
            *at = settled.into();
        }
    }
}

pub(super) fn find(state: &AppState, studio: &Studio, anchor: &spec::Anchor) -> Result<Spot, String> {
    match &anchor.at {
        Some(at) => match Handle::parse(at) {
            Some(handle) => state.with_db(|c| passage(c, studio, handle)),
            // 要翻全部笔记，不占着主库
            None => note(studio, at, &anchor.quote),
        },
        None => state.with_db(|c| pdf(c, studio, anchor)),
    }
}

fn pdf(c: &Connection, studio: &Studio, anchor: &spec::Anchor) -> Result<Spot, String> {
    let page = anchor.page.unwrap_or(1) as i64;
    if let Some(id) = anchor.attachment {
        let id = id as i64;
        if !in_library(c, studio, id)? {
            return Err(NO_PDF.into());
        }
        return Ok(Spot::Attachment { attachment: id, page, passage: quoted(c, "attachment_id", id, page, &anchor.quote)? });
    }
    let id = anchor.file.ok_or(NO_PASSAGE)? as i64;
    let file = files::file(c, id)?.filter(|f| f.format == "pdf").ok_or(NO_PDF)?;
    // 后来收进了文献库的，开文献库那份
    if let Some(attachment) = file.attachment_id {
        if !in_library(c, studio, attachment)? {
            return Err(NO_PDF.into());
        }
        return Ok(Spot::Attachment { attachment, page, passage: quoted(c, "attachment_id", attachment, page, &anchor.quote)? });
    }
    let material = files::material_of(c, &file)?.ok_or(NO_PDF)?;
    files::stored(c, studio, &file).map_err(|_| NO_PDF)?;
    let material = crate::kb::store::material_id(c, &material)?;
    Ok(Spot::File { file: id, page, passage: quoted(c, "material_id", material, page, &anchor.quote)? })
}
