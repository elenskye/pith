//! 原文材料的存取。切段和索引由来源决定。

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::passages;
use crate::common::{err, new_uid};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Material {
    #[serde(default)]
    pub uid: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub sub: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub source_ref: Option<String>,
    /// 这份材料对应的书还在，能从原文面板进阅读器。
    #[serde(default)]
    pub book_exists: bool,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub tended_at: String,
    /// 切成了几块（书是段落数）
    #[serde(default)]
    pub passages: i64,
    /// 网页快照的网址：取回的那一页、存下的网页里写的原网址（1.3.0，界面的「打开网页」）
    #[serde(default)]
    pub url: Option<String>,
    /// 图片材料自己那张图（`kb_images` 的 id，1.3.0 第 4 期，卡片上就是这张）
    #[serde(default)]
    pub picture: Option<i64>,
    /// Sources 里的本机文件：原件不在了（什么时候发现的）
    #[serde(default)]
    pub missing: Option<String>,
    /// 文献库里的条目：文献库的 PDF、解析好的书的条目，导入文献库建的条目（1.3.0 第 5 期）
    #[serde(default)]
    pub item: Option<i64>,
    #[serde(skip)]
    pub id: i64,
}


pub(crate) fn material_id(c: &Connection, uid: &str) -> Result<i64, String> {
    c.query_row("SELECT id FROM kb_materials WHERE uid = ?1", [uid], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| "这份材料不存在了。".to_string())
}

const MATERIAL_COLUMNS: &str = "m.uid, m.kind, m.title, m.sub, m.body, m.source_kind, m.source_ref, m.created_at, m.tended_at,
     (SELECT COUNT(*) FROM passages p WHERE p.material_id = m.id), m.id,
     CASE m.source_kind
       WHEN 'web_page' THEN (SELECT CASE WHEN w.kind = 'search' THEN NULL ELSE w.final_url END FROM web_pages w WHERE w.id = CAST(m.source_ref AS INTEGER))
       WHEN 'file' THEN (SELECT json_extract(f.meta, '$.pageUrl') FROM kb_files f WHERE f.id = CAST(m.source_ref AS INTEGER))
     END,
     (SELECT i.id FROM kb_images i WHERE i.material_id = m.id AND i.passage_id IS NULL AND i.sha256 IS NOT NULL ORDER BY i.seq LIMIT 1),
     CASE WHEN m.source_kind = 'file' THEN (SELECT f.missing_at FROM kb_files f WHERE f.id = CAST(m.source_ref AS INTEGER)) END,
     COALESCE(m.item_id, CASE m.source_kind
       WHEN 'attachment' THEN (SELECT a.item_id FROM attachments a WHERE a.id = CAST(m.source_ref AS INTEGER))
       WHEN 'concept_text' THEN (SELECT t.item_id FROM concept_texts t WHERE t.uid = m.source_ref)
     END),
     EXISTS (SELECT 1 FROM concept_texts t WHERE m.source_kind = 'concept_text' AND t.uid = m.source_ref)";

fn material_row(r: &rusqlite::Row) -> rusqlite::Result<Material> {
    Ok(Material {
        uid: r.get(0)?,
        kind: r.get(1)?,
        title: r.get(2)?,
        sub: r.get(3)?,
        body: r.get(4)?,
        source_kind: r.get(5)?,
        source_ref: r.get(6)?,
        created_at: r.get(7)?,
        tended_at: r.get(8)?,
        passages: r.get(9)?,
        id: r.get(10)?,
        url: r.get(11)?,
        picture: r.get(12)?,
        missing: r.get(13)?,
        item: r.get(14)?,
        book_exists: r.get(15)?,
    })
}


#[cfg(test)]
pub fn materials(c: &Connection) -> Result<Vec<Material>, String> {
    let mut st = c.prepare(&format!("SELECT {MATERIAL_COLUMNS} FROM kb_materials m ORDER BY m.tended_at DESC, m.id DESC")).map_err(err)?;
    st.query_map([], material_row).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

pub fn material_get(c: &Connection, uid: &str) -> Result<Material, String> {
    let sql = format!("SELECT {MATERIAL_COLUMNS} FROM kb_materials m WHERE m.uid = ?1");
    c.query_row(&sql, [uid], material_row).optional().map_err(err)?.ok_or_else(|| "这份材料不存在了。".to_string())
}

/// 同一个来源的材料（全库一份）
pub fn by_source(c: &Connection, kind: &str, r: &str) -> Result<Option<String>, String> {
    c.query_row("SELECT uid FROM kb_materials WHERE source_kind = ?1 AND source_ref = ?2 ORDER BY id LIMIT 1", params![kind, r], |r| r.get(0)).optional().map_err(err)
}

/// 同一个来源留一份。调用方在同一事务中写入来源和派生块。
pub fn material_add(c: &Connection, m: &Material, now: &str) -> Result<Material, String> {
    if let (Some(kind), Some(r)) = (&m.source_kind, &m.source_ref)
        && let Some(uid) = by_source(c, kind, r)?
    {
        return material_get(c, &uid);
    }
    let kb = super::layer::home(c)?;
    let uid = new_uid()?;
    c.execute(
        "INSERT INTO kb_materials (uid, kb_id, kind, title, sub, body, source_kind, source_ref, created_at, tended_at, chunking)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, 1)",
        params![uid, kb, m.kind, m.title.trim(), m.sub.trim(), m.body, m.source_kind, m.source_ref, now],
    )
    .map_err(err)?;
    passages::sync(c, c.last_insert_rowid())?;
    material_get(c, &uid)
}

/// 以前当正文存下的验证页、拒绝页、登录说明：段落改成 `matter`，不进检索、不上脉，编号照样点得开。交回改了几页
pub fn retire_blocked(c: &Connection) -> Result<usize, String> {
    // 只看网页：下载的 PDF、Word 正文里提到验证、环境异常是正常的。先挑出网页再逐份数长短，不扫全库的段落
    let pages: Vec<(i64, Option<String>, String)> = {
        let mut st = c.prepare("SELECT m.id, w.title, (SELECT group_concat(text, char(10)) FROM (SELECT text FROM passages WHERE material_id = m.id ORDER BY seq))
            FROM kb_materials m JOIN web_pages w ON w.id = CAST(m.source_ref AS INTEGER) AND w.kind = 'html'
            WHERE m.source_kind = 'web_page' AND EXISTS (SELECT 1 FROM passages x WHERE x.material_id = m.id AND x.role <> 'matter')
              AND (SELECT SUM(length(text)) FROM passages WHERE material_id = m.id) <= 5000").map_err(err)?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    let mut n = 0;
    for (id, title, text) in pages {
        // 引擎凭正文里一句话就认，短文章也会撞上：不长不短的要标题也像。再长的引擎只认期刊的登录说明
        let n_chars = text.chars().filter(|c| !c.is_whitespace()).count();
        let shown = if (301..=1500).contains(&n_chars) { "" } else { text.as_str() };
        if !engine_web::blocked_text(title.as_deref(), shown) { continue; }
        let changed: Vec<(i64, String, String)> = {
            let mut st = c.prepare("SELECT id, text FROM passages WHERE material_id = ?1").map_err(err)?;
            st.query_map([id], |r| Ok((r.get(0)?, "matter".into(), r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
        };
        c.execute("UPDATE passages SET role = 'matter' WHERE material_id = ?1", [id]).map_err(err)?;
        super::index::update(c, &changed, &[])?;
        n += 1;
    }
    Ok(n)
}

/// 每份快照使用自己的网页编号。
pub fn plant_web(c: &Connection, page: i64, now: &str) -> Result<Material, String> {
    if let Some(uid) = by_source(c, "web_page", &page.to_string())? {
        return material_get(c, &uid);
    }
    let p = crate::web::store::page(c, page)?.ok_or("这一页不在了。")?;
    let blocks = crate::web::store::blocks(c, page)?;
    let excerpt: String = blocks.iter().filter(|b| b.role == "body").map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n\n").chars().take(240).collect();
    let sub = if p.is_search() {
        format!("{} · 搜于 {}", crate::web::provider_label(&p.site), crate::text::local_day(&p.fetched_at))
    } else {
        format!("{} · 取于 {}", p.site, crate::text::local_day(&p.fetched_at))
    };
    let m = Material {
        kind: "web".into(),
        title: if p.title.trim().is_empty() { p.site.clone() } else { p.title.clone() },
        sub,
        body: excerpt,
        source_kind: Some("web_page".into()),
        source_ref: Some(page.to_string()),
        ..Default::default()
    };
    material_add(c, &m, now)
}

