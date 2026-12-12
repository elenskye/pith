//! 重新解析：同一份附件再解析一次，就地换掉这份文本的单元和段落（uid、id、译本关联都不变）。
//!
//! 一次重新解析（`apply`）：先做「导入前」备份；然后在一个事务里
//!
//! 1. 换掉文本，知识库里这本书的段落块跟着换；
//! 2. 重新对齐：它是原著，就和每一份译本重新对齐；它是译本，就和原著重新对齐。
//!
//! 中途出错整个回滚，旧文本、对齐都原样。

use std::path::Path;

use concept_engine::align;
use concept_engine::text::{Numbering, Text};
use rusqlite::Connection;
use serde::Serialize;

use super::store::{self, Meta};
use crate::common::Tx;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reparsed {
    pub uid: String,
    /// 「导入前」备份的文件名
    pub backup: String,
    pub paragraphs: usize,
}

/// 同一个附件不存第二份文本（`concept_text_save` 之前查）：已经解析过的走重新解析
pub fn refuse_second(c: &Connection, attachment_id: i64) -> Result<(), String> {
    match store::text_of_attachment(c, attachment_id)? {
        Some(_) => Err("这个附件已经解析过了，请用「重新解析」。".into()),
        None => Ok(()),
    }
}

/// 已经解析过的文本用的段落号写法（重新解析默认沿用，免得段落号全变）
pub fn numbering_of(c: &Connection, attachment_id: i64) -> Result<Option<Numbering>, String> {
    let Some(uid) = store::text_of_attachment(c, attachment_id)? else { return Ok(None) };
    Ok(Numbering::from_key(&store::text_row_get(c, &uid)?.numbering))
}

/// 重新解析 `uid` 这份文本：`text` 是新解析出来的
pub fn apply(c: &Connection, backups: &Path, uid: &str, text: &Text, meta: &Meta, source_sha256: &str) -> Result<Reparsed, String> {
    store::text_id(c, uid)?;
    let backup = crate::import::backup_before(c, backups)?;
    apply_in(c, uid, text, meta, source_sha256, backup)
}

/// 同 `apply`，不备份：调用的人在事务外面先备份过了（`backup` 是那一份的名字；知识库再种改过的 EPUB）
pub fn apply_in(c: &Connection, uid: &str, text: &Text, meta: &Meta, source_sha256: &str, backup: String) -> Result<Reparsed, String> {
    let now = crate::text::now_iso();
    let tx = Tx::begin(c)?;

    // 1. 换掉文本；知识库里这本书的那一份重抄（同一个位置的段落块留着原来的编号）；向量按文字的散列，变了的下次补
    store::text_replace(&tx, uid, text, meta, source_sha256, &now)?;
    crate::kb::passages::sync_source(&tx, "concept_text", uid)?;

    // 2. 重新对齐（原著 → 每一份译本；译本 → 原著）
    for t in store::translations_of(&tx, uid)? {
        store::alignment_save(&tx, uid, &t, &align::align(text, &store::text_load(&tx, &t)?), &now)?;
    }
    if let Some((o, false)) = store::partner(&tx, uid)? {
        store::alignment_save(&tx, &o, uid, &align::align(&store::text_load(&tx, &o)?, text), &now)?;
    }
    tx.commit()?;
    Ok(Reparsed { uid: uid.to_string(), backup, paragraphs: text.paragraphs.len() })
}
