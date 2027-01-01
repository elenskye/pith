//! 文献、附件、笔记与集合详情，以及附件的打开位置。

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::{LIVE_COLLECTIONS, CREATOR_NAME, note_title};
use crate::common::err;
use crate::fields;
use crate::text::html_to_text;

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Creator {
    pub role: String,
    /// 显示用的全名
    pub name: String,
    pub family: Option<String>,
    pub given: Option<String>,
    pub literal: Option<String>,
}

/// 集合的引用（详情里显示、移出集合用）
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NamedRef {
    pub id: i64,
    pub name: String,
}

/// 「其他字段」里的一项（显示值：日期字段去掉了排序值）
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FieldValue {
    pub name: String,
    pub value: String,
}

/// 条目详情里的子附件
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChildAttachment {
    pub id: i64,
    pub title: Option<String>,
    /// stored / linked_file / linked_url / embedded_image
    pub kind: String,
    pub content_type: Option<String>,
    /// ok / missing
    pub status: String,
    pub size: Option<i64>,
    pub url: Option<String>,
    /// 能在 App 的阅读器里打开（PDF 且文件在）
    pub readable: bool,
    pub annotation_count: i64,
    /// 后台读字读到哪（1.2.0 第 7 期）：只有能读的 PDF 有
    pub pdf_text: Option<PdfText>,
}

/// 一份 PDF 后台读字读到哪：queued（排着）/ reading / done / locked（要密码）/ failed（打不开）
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PdfText {
    pub status: String,
    pub done: u32,
    pub pages: u32,
}

/// 能读的 PDF 读到哪；PDF 文字库没打开（测试、刚启动）时 None
fn pdf_text(c: &Connection, readable: bool, sha256: Option<&str>) -> Option<PdfText> {
    let sha = sha256.filter(|_| readable)?;
    if !crate::pdf::store::ready(c) {
        return None;
    }
    Some(match crate::pdf::store::status(c, sha).ok().flatten() {
        Some((status, done, pages)) => PdfText { status, done, pages },
        None => PdfText { status: "queued".into(), done: 0, pages: 0 },
    })
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChildNote {
    pub id: i64,
    pub title: Option<String>,
    /// 纯文本开头一段
    pub preview: String,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetail {
    pub id: i64,
    pub uid: String,
    pub item_type: String,
    pub title: Option<String>,
    pub creators: Vec<Creator>,
    /// 日期原文
    pub date: Option<String>,
    pub year: Option<i64>,
    pub container_title: Option<String>,
    /// 「期刊 / 书名」用的字段（publicationTitle / bookTitle / …）；这种类型没有就是空，界面不显示这一栏
    pub container_field: Option<String>,
    /// 下面几个是字段里的原值（列里的 DOI / ISBN 是规范化过的）
    pub doi: Option<String>,
    pub isbn: Option<String>,
    pub language: Option<String>,
    #[serde(rename = "abstract")]
    pub abstract_text: Option<String>,
    pub extra: Option<String>,
    /// 常用字段以外的全部字段，按名字排序
    pub other_fields: Vec<FieldValue>,
    pub tags: Vec<String>,
    pub collections: Vec<NamedRef>,
    pub attachments: Vec<ChildAttachment>,
    pub notes: Vec<ChildNote>,
    pub source: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

fn strings(c: &Connection, sql: &str, id: i64) -> Result<Vec<String>, String> {
    let mut st = c.prepare(sql).map_err(err)?;
    st.query_map(params![id], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 一条文献的版本：由类型、全部字段、作者（含顺序、分栏）算出来，内容没变就不变。标签、集合、附件不算。
/// `pith_library_item` 读到时带上，整组换作者时交回来核对
pub fn item_rev(c: &Connection, id: i64) -> Result<String, String> {
    let ty: String = c.query_row("SELECT item_type FROM items WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(err)?.ok_or("找不到这条文献，可能已被删除")?;
    let mut st = c.prepare_cached("SELECT role, family, given, literal FROM creators WHERE item_id = ?1 ORDER BY position").map_err(err)?;
    #[allow(clippy::type_complexity)]
    let creators: Vec<(String, Option<String>, Option<String>, Option<String>)> =
        st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    let whole = serde_json::to_vec(&(ty, fields::load(c, id)?, creators)).map_err(err)?;
    Ok(zotero_import::util::sha256_hex(&whole)[..16].to_string())
}

/// 所在的集合（不含回收站里的集合）
fn collection_refs(c: &Connection, table: &str, col: &str, id: i64) -> Result<Vec<NamedRef>, String> {
    let mut st = c
        .prepare(&format!(
            "{LIVE_COLLECTIONS} SELECT c.id, c.name FROM {table} x JOIN collections c ON c.id = x.collection_id WHERE x.{col} = ?1 AND c.id IN live ORDER BY c.name"
        ))
        .map_err(err)?;
    st.query_map(params![id], |r| Ok(NamedRef { id: r.get(0)?, name: r.get(1)? })).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

pub fn item_get(c: &Connection, id: i64) -> Result<ItemDetail, String> {
    let mut st = c
        .prepare(&format!(
            "SELECT cr.role, {CREATOR_NAME}, cr.family, cr.given, cr.literal FROM creators cr WHERE cr.item_id = ?1 ORDER BY cr.position"
        ))
        .map_err(err)?;
    let creators = st
        .query_map(params![id], |r| {
            Ok(Creator {
                role: r.get(0)?,
                name: r.get(1)?,
                family: r.get(2)?,
                given: r.get(3)?,
                literal: r.get(4)?,
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let tags = strings(
        c,
        "SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id WHERE it.item_id = ?1 ORDER BY t.name",
        id,
    )?;
    let collections = collection_refs(c, "collection_items", "item_id", id)?;
    let mut st = c
        .prepare(&format!(
            "SELECT a.id, COALESCE(a.title, a.original_name), a.kind, a.content_type, a.status, f.size, a.url, {},
                    (SELECT COUNT(*) FROM annotations x WHERE x.attachment_id = a.id AND x.deleted_at IS NULL), a.sha256
               FROM attachments a LEFT JOIN files f ON f.sha256 = a.sha256
              WHERE a.item_id = ?1 AND a.deleted_at IS NULL ORDER BY a.created_at, a.id",
            crate::reader::READABLE
        ))
        .map_err(err)?;
    let attachments = st
        .query_map(params![id], |r| {
            Ok(ChildAttachment {
                id: r.get(0)?,
                title: r.get(1)?,
                kind: r.get(2)?,
                content_type: r.get(3)?,
                status: r.get(4)?,
                size: r.get(5)?,
                url: r.get(6)?,
                readable: r.get(7)?,
                annotation_count: r.get(8)?,
                pdf_text: pdf_text(c, r.get(7)?, r.get::<_, Option<String>>(9)?.as_deref()),
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let mut st = c
        .prepare("SELECT id, title, html FROM notes WHERE item_id = ?1 AND deleted_at IS NULL ORDER BY created_at, id")
        .map_err(err)?;
    let notes = st
        .query_map(params![id], |r| {
            let html: String = r.get(2)?;
            let title = note_title(r.get(1)?, &html);
            // 预览不重复标题：Zotero 的笔记标题就是正文第一行
            let text = html_to_text(&html);
            let body = match (text.split_once('\n'), &title) {
                (Some((first, rest)), Some(t)) if first.trim() == t.trim() => rest.to_string(),
                (None, Some(t)) if text.trim() == t.trim() => String::new(),
                _ => text,
            };
            Ok(ChildNote {
                id: r.get(0)?,
                title,
                preview: body.chars().take(160).collect(),
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let f = fields::load(c, id)?;
    let item_type: String =
        c.query_row("SELECT item_type FROM items WHERE id = ?1", params![id], |r| r.get(0)).optional().map_err(err)?.ok_or("找不到这条文献，可能已被删除")?;
    let (title_f, date_f) = (fields::title_field(&f), fields::date_field(&f));
    let container_f = fields::container_field(&item_type, &f);
    let shown: Vec<&str> = [Some(title_f), Some(date_f), container_f, Some("DOI"), Some("ISBN"), Some("language"), Some("abstractNote"), Some("extra")].into_iter().flatten().collect();
    let get = |k: &str| f.get(k).map(|v| fields::display_value(k, v)).filter(|v| !v.trim().is_empty());
    let other_fields = f.iter().filter(|(k, _)| !shown.contains(&k.as_str())).map(|(k, v)| FieldValue { name: k.clone(), value: fields::display_value(k, v) }).collect();
    // 字段里的原值优先；没有字段时（不经导入、直接写列的数据）退回到列
    c.query_row(
        "SELECT id, uid, item_type, year, container_title, source, created_at, updated_at, deleted_at, title, date_raw, doi, isbn, language, abstract, extra
           FROM items WHERE id = ?1",
        params![id],
        |r| {
            Ok(ItemDetail {
                id: r.get(0)?,
                uid: r.get(1)?,
                item_type: r.get(2)?,
                title: get(title_f).or(r.get(9)?),
                creators,
                date: get(date_f).or(r.get(10)?),
                year: r.get(3)?,
                container_title: r.get(4)?,
                container_field: container_f.map(String::from),
                doi: get("DOI").or(r.get(11)?),
                isbn: get("ISBN").or(r.get(12)?),
                language: get("language").or(r.get(13)?),
                abstract_text: get("abstractNote").or(r.get(14)?),
                extra: get("extra").or(r.get(15)?),
                other_fields,
                tags,
                collections,
                attachments,
                notes,
                source: r.get(5)?,
                created_at: r.get(6)?,
                updated_at: r.get(7)?,
                deleted_at: r.get(8)?,
            })
        },
    )
    .optional()
    .map_err(err)?
    .ok_or_else(|| "找不到这条文献，可能已被删除".to_string())
}

/// 上级（附件、笔记的所属条目或笔记）
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Parent {
    /// item / note
    pub kind: String,
    pub id: i64,
    pub title: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentDetail {
    pub id: i64,
    pub uid: String,
    pub kind: String,
    pub title: Option<String>,
    pub original_name: Option<String>,
    /// 链接文件的原始位置
    pub original_path: Option<String>,
    pub url: Option<String>,
    pub content_type: Option<String>,
    pub status: String,
    pub size: Option<i64>,
    pub sha256: Option<String>,
    pub parent: Option<Parent>,
    pub tags: Vec<String>,
    pub collections: Vec<NamedRef>,
    /// 旧版 Zotero 附件自带的笔记（纯文本）
    pub note: Option<String>,
    pub annotation_count: i64,
    /// 能在 App 的阅读器里打开（PDF 且文件在）
    pub readable: bool,
    /// 后台读字读到哪（1.2.0 第 7 期）
    pub pdf_text: Option<PdfText>,
    pub created_at: String,
    pub deleted_at: Option<String>,
}

pub fn attachment_get(c: &Connection, id: i64) -> Result<AttachmentDetail, String> {
    let tags = strings(
        c,
        "SELECT t.name FROM attachment_tags x JOIN tags t ON t.id = x.tag_id WHERE x.attachment_id = ?1 ORDER BY t.name",
        id,
    )?;
    let collections = collection_refs(c, "collection_attachments", "attachment_id", id)?;
    c.query_row(
        &format!(
            "SELECT a.id, a.uid, a.kind, a.title, a.original_name, a.original_path, a.url, a.content_type, a.status, f.size, a.sha256,
                    a.item_id, i.title, a.note_id, n.title, n.html, a.note,
                    (SELECT COUNT(*) FROM annotations x WHERE x.attachment_id = a.id AND x.deleted_at IS NULL), a.created_at, a.deleted_at, {}
               FROM attachments a LEFT JOIN files f ON f.sha256 = a.sha256 LEFT JOIN items i ON i.id = a.item_id LEFT JOIN notes n ON n.id = a.note_id
              WHERE a.id = ?1",
            crate::reader::READABLE
        ),
        params![id],
        |r| {
            let parent = match (r.get::<_, Option<i64>>(11)?, r.get::<_, Option<i64>>(13)?) {
                (Some(i), _) => Some(Parent {
                    kind: "item".into(),
                    id: i,
                    title: r.get(12)?,
                }),
                (None, Some(n)) => Some(Parent {
                    kind: "note".into(),
                    id: n,
                    title: note_title(r.get(14)?, &r.get::<_, Option<String>>(15)?.unwrap_or_default()),
                }),
                _ => None,
            };
            Ok(AttachmentDetail {
                id: r.get(0)?,
                uid: r.get(1)?,
                kind: r.get(2)?,
                title: r.get(3)?,
                original_name: r.get(4)?,
                original_path: r.get(5)?,
                url: r.get(6)?,
                content_type: r.get(7)?,
                status: r.get(8)?,
                size: r.get(9)?,
                sha256: r.get(10)?,
                parent,
                tags,
                collections,
                note: r.get::<_, Option<String>>(16)?.map(|h| html_to_text(&h)).filter(|t| !t.is_empty()),
                annotation_count: r.get(17)?,
                readable: r.get(20)?,
                pdf_text: pdf_text(c, r.get(20)?, r.get::<_, Option<String>>(10)?.as_deref()),
                created_at: r.get(18)?,
                deleted_at: r.get(19)?,
            })
        },
    )
    .optional()
    .map_err(err)?
    .ok_or_else(|| "找不到这个附件，可能已被删除".to_string())
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NoteDetail {
    pub id: i64,
    pub uid: String,
    pub title: Option<String>,
    /// 纯文本（v0.1 只读显示；HTML 原样保存在库里）
    pub text: String,
    pub parent: Option<Parent>,
    pub tags: Vec<String>,
    pub collections: Vec<NamedRef>,
    pub image_count: i64,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

pub fn note_get(c: &Connection, id: i64) -> Result<NoteDetail, String> {
    let tags = strings(
        c,
        "SELECT t.name FROM note_tags x JOIN tags t ON t.id = x.tag_id WHERE x.note_id = ?1 ORDER BY t.name",
        id,
    )?;
    let collections = collection_refs(c, "collection_notes", "note_id", id)?;
    c.query_row(
        "SELECT n.id, n.uid, n.title, n.html, n.item_id, i.title, (SELECT COUNT(*) FROM attachments a WHERE a.note_id = n.id),
                n.created_at, n.updated_at, n.deleted_at
           FROM notes n LEFT JOIN items i ON i.id = n.item_id WHERE n.id = ?1",
        params![id],
        |r| {
            let html: String = r.get(3)?;
            Ok(NoteDetail {
                id: r.get(0)?,
                uid: r.get(1)?,
                title: note_title(r.get(2)?, &html),
                text: html_to_text(&html),
                parent: r
                    .get::<_, Option<i64>>(4)?
                    .map(|i| {
                        Ok::<_, rusqlite::Error>(Parent {
                            kind: "item".into(),
                            id: i,
                            title: r.get(5)?,
                        })
                    })
                    .transpose()?,
                tags,
                collections,
                image_count: r.get(6)?,
                created_at: r.get(7)?,
                updated_at: r.get(8)?,
                deleted_at: r.get(9)?,
            })
        },
    )
    .optional()
    .map_err(err)?
    .ok_or_else(|| "找不到这条笔记，可能已被删除".to_string())
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CollectionDetail {
    pub id: i64,
    pub name: String,
    pub parent_name: Option<String>,
    /// 下级集合个数（含随它进回收站的）
    pub children: i64,
    /// 直接成员（文献 + 独立附件 / 笔记）
    pub members: i64,
    pub created_at: String,
    pub deleted_at: Option<String>,
}

pub fn collection_get(c: &Connection, id: i64) -> Result<CollectionDetail, String> {
    c.query_row(
        "SELECT c.id, c.name, p.name, (SELECT COUNT(*) FROM collections k WHERE k.parent_id = c.id),
                (SELECT COUNT(*) FROM collection_items WHERE collection_id = c.id) + (SELECT COUNT(*) FROM collection_attachments WHERE collection_id = c.id)
                  + (SELECT COUNT(*) FROM collection_notes WHERE collection_id = c.id),
                c.created_at, c.deleted_at
           FROM collections c LEFT JOIN collections p ON p.id = c.parent_id WHERE c.id = ?1",
        params![id],
        |r| {
            Ok(CollectionDetail {
                id: r.get(0)?,
                name: r.get(1)?,
                parent_name: r.get(2)?,
                children: r.get(3)?,
                members: r.get(4)?,
                created_at: r.get(5)?,
                deleted_at: r.get(6)?,
            })
        },
    )
    .optional()
    .map_err(err)?
    .ok_or_else(|| "找不到这个集合".to_string())
}

/// 打开附件要用的位置：Studio 的 `Library/` 里的文件（`originals::file`，挪了的认回来），或网址。
#[derive(Debug, PartialEq)]
pub enum Openable {
    File(std::path::PathBuf),
    Url(String),
}

pub fn attachment_target(c: &Connection, studio: &crate::studio::Studio, id: i64) -> Result<Openable, String> {
    let (status, path, url): (String, Option<String>, Option<String>) = c
        .query_row("SELECT status, path, url FROM attachments WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()
        .map_err(err)?
        .ok_or("找不到这个附件")?;
    if path.is_some() {
        return crate::originals::file(c, studio, id)?.map(Openable::File).ok_or_else(|| crate::originals::MISSING.to_string());
    }
    match url.filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
        Some(u) => Ok(Openable::Url(u)),
        None if status == "missing" => Err("这个附件的文件缺失，导入时就没有找到".into()),
        None => Err("这个附件没有可以打开的文件或网址".into()),
    }
}
