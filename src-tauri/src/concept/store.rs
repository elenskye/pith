//! 文本层的存取（`0008_concept.sql`、`0009_alignment.sql`）：文本（单元、段落、页码）、对齐。

use concept_engine::align::{self, Alignment, UnitAlignment};
use concept_engine::text::{Numbering, PageBreak, Paragraph, Role, Text, Unit, UnitKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::common::{Tx, err};

fn json<T: Serialize>(v: &T) -> Result<String, String> {
    serde_json::to_string(v).map_err(err)
}

fn from_json<T: for<'de> Deserialize<'de>>(s: &str) -> Result<T, String> {
    serde_json::from_str(s).map_err(|e| format!("存下的数据读不懂：{e}"))
}

// ---------- 文本 ----------

/// 存文本时附带的信息（不在 `Text` 里的）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Meta {
    pub creators: Vec<String>,
    pub publisher: String,
    pub date: String,
    pub identifiers: Vec<String>,
    pub warnings: Vec<String>,
    /// PDF：mathpix / local
    pub converter: Option<String>,
    pub pages: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextRow {
    pub id: i64,
    pub uid: String,
    pub item_id: Option<i64>,
    pub attachment_id: Option<i64>,
    pub source_sha256: String,
    pub format: String,
    pub parser: String,
    pub title: String,
    pub language: String,
    pub numbering: String,
    pub page_source: String,
    pub meta: Meta,
    pub original_uid: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

pub struct NewText<'a> {
    pub uid: &'a str,
    pub item_id: Option<i64>,
    pub attachment_id: Option<i64>,
    pub source_sha256: &'a str,
    pub text: &'a Text,
    pub meta: Meta,
    pub original_uid: Option<&'a str>,
    pub now: &'a str,
}

pub fn text_id(c: &Connection, uid: &str) -> Result<i64, String> {
    c.query_row("SELECT id FROM concept_texts WHERE uid = ?1", [uid], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| "找不到这份文本（可能已经删掉了）".to_string())
}

pub fn text_save(c: &Connection, n: &NewText) -> Result<i64, String> {
    let tx = Tx::begin(c)?;
    let original_id = match n.original_uid {
        Some(u) => Some(text_id(&tx, u)?),
        None => None,
    };
    let t = n.text;
    tx.execute(
        "INSERT INTO concept_texts (uid, item_id, attachment_id, source_sha256, format, parser, title, language, numbering, page_source, meta, original_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13)",
        params![n.uid, n.item_id, n.attachment_id, n.source_sha256, t.format, t.parser, t.title, t.language, t.numbering.unwrap_or(Numbering::Chapter).key(), t.page_source, json(&n.meta)?, original_id, n.now],
    )
    .map_err(err)?;
    let id = tx.last_insert_rowid();
    text_rows_insert(&tx, id, t)?;
    tx.commit()?;
    Ok(id)
}

/// 一份文本的单元和段落
fn text_rows_insert(c: &Connection, id: i64, t: &Text) -> Result<(), String> {
    for u in &t.units {
        c.execute(
            "INSERT INTO concept_units (text_id, position, kind, label, key, depth, parent, book, chapter) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![id, u.index as i64, u.kind.key(), u.label, u.key, u.depth, u.parent.map(|p| p as i64), u.book, u.chapter],
        )
        .map_err(err)?;
    }
    let mut st = c.prepare("INSERT INTO concept_paragraphs (text_id, seq, unit, role, number, key, attached, body, page, breaks, marker, noterefs) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)").map_err(err)?;
    for p in &t.paragraphs {
        st.execute(params![id, p.seq as i64, p.unit as i64, p.role.key(), p.number, p.key, p.attached.map(|a| a as i64), p.text, p.page, json(&p.breaks)?, p.marker, json(&p.noterefs)?]).map_err(err)?;
    }
    Ok(())
}

/// 重新解析：就地换掉一份文本的单元和段落。uid、id、文献和附件、译本关联、建的时间都不变；
/// 对齐由调用的一方接着刷新（`concept::reparse`，同一个事务里）
pub fn text_replace(c: &Connection, uid: &str, t: &Text, meta: &Meta, source_sha256: &str, now: &str) -> Result<i64, String> {
    let tx = Tx::begin(c)?;
    let id = text_id(&tx, uid)?;
    tx.execute(
        "UPDATE concept_texts SET source_sha256 = ?1, format = ?2, parser = ?3, title = ?4, language = ?5, numbering = ?6, page_source = ?7, meta = ?8, updated_at = ?9 WHERE id = ?10",
        params![source_sha256, t.format, t.parser, t.title, t.language, t.numbering.unwrap_or(Numbering::Chapter).key(), t.page_source, json(meta)?, now, id],
    )
    .map_err(err)?;
    tx.execute("DELETE FROM concept_units WHERE text_id = ?1", [id]).map_err(err)?;
    tx.execute("DELETE FROM concept_paragraphs WHERE text_id = ?1", [id]).map_err(err)?;
    text_rows_insert(&tx, id, t)?;
    tx.commit()?;
    Ok(id)
}

/// 把它当原著的译本（uid）
pub fn translations_of(c: &Connection, uid: &str) -> Result<Vec<String>, String> {
    let id = text_id(c, uid)?;
    let mut st = c.prepare("SELECT uid FROM concept_texts WHERE original_id = ?1 ORDER BY id").map_err(err)?;
    st.query_map([id], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

fn text_row(r: &rusqlite::Row) -> rusqlite::Result<(TextRow, String)> {
    Ok((
        TextRow {
            id: r.get(0)?,
            uid: r.get(1)?,
            item_id: r.get(2)?,
            attachment_id: r.get(3)?,
            source_sha256: r.get(4)?,
            format: r.get(5)?,
            parser: r.get(6)?,
            title: r.get(7)?,
            language: r.get(8)?,
            numbering: r.get(9)?,
            page_source: r.get(10)?,
            meta: Meta::default(),
            original_uid: r.get(12)?,
            created_at: r.get(13)?,
            updated_at: r.get(14)?,
        },
        r.get(11)?,
    ))
}

const TEXT_COLUMNS: &str = "t.id, t.uid, t.item_id, t.attachment_id, t.source_sha256, t.format, t.parser, t.title, t.language, t.numbering, t.page_source, t.meta, o.uid, t.created_at, t.updated_at";

pub fn texts_list(c: &Connection) -> Result<Vec<TextRow>, String> {
    let mut st = c.prepare(&format!("SELECT {TEXT_COLUMNS} FROM concept_texts t LEFT JOIN concept_texts o ON o.id = t.original_id ORDER BY t.created_at, t.id")).map_err(err)?;
    let rows = st.query_map([], text_row).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
    rows.into_iter().map(|(mut t, meta)| {
        t.meta = from_json(&meta).unwrap_or_default();
        Ok(t)
    }).collect()
}

pub fn text_row_get(c: &Connection, uid: &str) -> Result<TextRow, String> {
    let (mut t, meta) = c
        .query_row(&format!("SELECT {TEXT_COLUMNS} FROM concept_texts t LEFT JOIN concept_texts o ON o.id = t.original_id WHERE t.uid = ?1"), [uid], text_row)
        .optional()
        .map_err(err)?
        .ok_or_else(|| "找不到这份文本（可能已经删掉了）".to_string())?;
    t.meta = from_json(&meta).unwrap_or_default();
    Ok(t)
}

/// 整份文本（单元、段落、页码）
pub fn text_load(c: &Connection, uid: &str) -> Result<Text, String> {
    let row = text_row_get(c, uid)?;
    let mut st = c.prepare("SELECT position, kind, label, key, depth, parent, book, chapter FROM concept_units WHERE text_id = ?1 ORDER BY position").map_err(err)?;
    let units = st
        .query_map([row.id], |r| {
            let kind: String = r.get(1)?;
            Ok(Unit { index: r.get::<_, i64>(0)? as usize, kind: UnitKind::from_key(&kind).unwrap_or(UnitKind::Part), label: r.get(2)?, key: r.get(3)?, depth: r.get(4)?, parent: r.get::<_, Option<i64>>(5)?.map(|p| p as usize), book: r.get(6)?, chapter: r.get(7)? })
        })
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    let mut st = c.prepare("SELECT seq, unit, role, number, key, attached, body, page, breaks, marker, noterefs FROM concept_paragraphs WHERE text_id = ?1 ORDER BY seq").map_err(err)?;
    let raw = st
        .query_map([row.id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<u32>>(3)?, r.get::<_, String>(4)?, r.get::<_, Option<i64>>(5)?, r.get::<_, String>(6)?, r.get::<_, Option<String>>(7)?, r.get::<_, String>(8)?, r.get::<_, Option<String>>(9)?, r.get::<_, String>(10)?))
        })
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    let mut paragraphs = Vec::with_capacity(raw.len());
    for (seq, unit, role, number, key, attached, body, page, breaks, marker, noterefs) in raw {
        let breaks: Vec<PageBreak> = from_json(&breaks)?;
        let noterefs: Vec<(usize, String)> = from_json(&noterefs)?;
        paragraphs.push(Paragraph { seq: seq as usize, unit: unit as usize, role: Role::from_key(&role).unwrap_or(Role::Body), number, key, attached: attached.map(|a| a as usize), text: body, page, breaks, marker, noterefs });
    }
    Ok(Text {
        title: row.title,
        language: row.language,
        creators: row.meta.creators.clone(),
        publisher: row.meta.publisher.clone(),
        date: row.meta.date.clone(),
        identifiers: row.meta.identifiers.clone(),
        format: row.format,
        parser: row.parser,
        numbering: Numbering::from_key(&row.numbering),
        page_source: row.page_source,
        units,
        paragraphs,
        warnings: row.meta.warnings,
    })
}

pub fn text_link(c: &Connection, translation_uid: &str, original_uid: Option<&str>, now: &str) -> Result<(), String> {
    let original_id = match original_uid {
        Some(u) => Some(text_id(c, u)?),
        None => None,
    };
    c.execute("UPDATE concept_texts SET original_id = ?1, updated_at = ?2 WHERE uid = ?3", params![original_id, now, translation_uid]).map_err(err)?;
    Ok(())
}

pub fn text_delete(c: &Connection, uid: &str) -> Result<(), String> {
    let n = c.execute("DELETE FROM concept_texts WHERE uid = ?1", [uid]).map_err(err)?;
    if n == 0 {
        return Err("找不到这份文本（可能已经删掉了）".into());
    }
    Ok(())
}

/// 这个附件已经解析过的文本
pub fn text_of_attachment(c: &Connection, attachment_id: i64) -> Result<Option<String>, String> {
    c.query_row("SELECT uid FROM concept_texts WHERE attachment_id = ?1 ORDER BY id DESC LIMIT 1", [attachment_id], |r| r.get(0)).optional().map_err(err)
}

/// 和它关联的另一份文本：原著 → 译本（取最新的一份）；译本 → 原著
pub fn partner(c: &Connection, uid: &str) -> Result<Option<(String, bool)>, String> {
    let id = text_id(c, uid)?;
    let original: Option<String> = c.query_row("SELECT o.uid FROM concept_texts t JOIN concept_texts o ON o.id = t.original_id WHERE t.id = ?1", [id], |r| r.get(0)).optional().map_err(err)?;
    if let Some(o) = original {
        return Ok(Some((o, false)));
    }
    let translation: Option<String> = c.query_row("SELECT uid FROM concept_texts WHERE original_id = ?1 ORDER BY id DESC LIMIT 1", [id], |r| r.get(0)).optional().map_err(err)?;
    Ok(translation.map(|t| (t, true)))
}

// ---------- 对齐 ----------

/// 存一份对齐（只用长度和锚点算的）。同时记下算法版本
pub fn alignment_save(c: &Connection, original_uid: &str, translation_uid: &str, a: &Alignment, now: &str) -> Result<(), String> {
    alignment_save_with(c, original_uid, translation_uid, a, None, now)
}

/// `similarity`：算的时候用了哪个向量模型的语义相似度（没用是 None）。
/// 段落存在 `concept_aligned_pairs`（一段可以对几段）；v0.4 的 `concept_aligned` 不再写（0009）
pub fn alignment_save_with(c: &Connection, original_uid: &str, translation_uid: &str, a: &Alignment, similarity: Option<&str>, now: &str) -> Result<(), String> {
    let tx = Tx::begin(c)?;
    let (o, t) = (text_id(&tx, original_uid)?, text_id(&tx, translation_uid)?);
    tx.execute("DELETE FROM concept_alignments WHERE original_id = ?1 AND translation_id = ?2", params![o, t]).map_err(err)?;
    tx.execute(
        "INSERT INTO concept_alignments (original_id, translation_id, units, created_at, algorithm, similarity) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![o, t, json(&a.units)?, now, align::VERSION as i64, similarity],
    )
    .map_err(err)?;
    let id = tx.last_insert_rowid();
    {
        let mut st = tx.prepare("INSERT INTO concept_aligned_pairs (alignment_id, original_seq, translation_seq) VALUES (?1, ?2, ?3)").map_err(err)?;
        for (a, b) in &a.pairs {
            st.execute(params![id, *a as i64, *b as i64]).map_err(err)?;
        }
    }
    tx.commit()
}

/// 存下的对齐是哪一版算法算的、用没用语义相似度（没有这一份对齐是 None）
pub fn alignment_meta(c: &Connection, original_uid: &str, translation_uid: &str) -> Result<Option<(u32, Option<String>)>, String> {
    let (o, t) = (text_id(c, original_uid)?, text_id(c, translation_uid)?);
    c.query_row("SELECT algorithm, similarity FROM concept_alignments WHERE original_id = ?1 AND translation_id = ?2", params![o, t], |r| Ok((r.get::<_, i64>(0)? as u32, r.get(1)?))).optional().map_err(err)
}

/// 存下的对齐。旧算法算的（v0.4：段落在 `concept_aligned` 里，段数不同的章没对）当作没有：调用方用 `alignment_ensure` 重算
pub fn alignment_load(c: &Connection, original_uid: &str, translation_uid: &str) -> Result<Option<Alignment>, String> {
    let (o, t) = (text_id(c, original_uid)?, text_id(c, translation_uid)?);
    let Some((id, units, algorithm)): Option<(i64, String, i64)> =
        c.query_row("SELECT id, units, algorithm FROM concept_alignments WHERE original_id = ?1 AND translation_id = ?2", params![o, t], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(err)?
    else {
        return Ok(None);
    };
    if algorithm < align::VERSION as i64 {
        return Ok(None);
    }
    let units: Vec<UnitAlignment> = from_json(&units)?;
    let mut st = c.prepare("SELECT original_seq, translation_seq FROM concept_aligned_pairs WHERE alignment_id = ?1 ORDER BY original_seq, translation_seq").map_err(err)?;
    let pairs = st.query_map([id], |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, i64>(1)? as usize))).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
    Ok(Some(Alignment { units, pairs }))
}

/// 读对齐；没有、或者是旧算法算的，就用两份文本按现在的算法重算一遍、存回去（对齐是派生数据，重算不丢东西）。
/// 这里只用长度和锚点；要加语义相似度的，算好后用 `alignment_save_with` 存
pub fn alignment_ensure(c: &Connection, original_uid: &str, original: &Text, translation_uid: &str, translation: &Text, now: &str) -> Result<Alignment, String> {
    if let Some(a) = alignment_load(c, original_uid, translation_uid)? {
        return Ok(a);
    }
    let a = align::align(original, translation);
    alignment_save(c, original_uid, translation_uid, &a, now)?;
    Ok(a)
}
