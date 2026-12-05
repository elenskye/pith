//! 文献库里按网址找文献（概念研究把来源加进文献库时用，`concept::library`）。
//! 2.0.0 第 16 期以前这里还有事实调查的「加入文献库」，随调查的流程一起拿掉了（`decisions/0069`）。

use rusqlite::{Connection, OptionalExtension};

use crate::common::err;

/// 库里有没有这个网址的文献（不算回收站里的）
pub fn item_with_url(c: &Connection, urls: &[&str]) -> Result<Option<i64>, String> {
    for url in urls.iter().filter(|u| !u.trim().is_empty()) {
        let found = c
            .query_row("SELECT f.item_id FROM item_fields f JOIN items i ON i.id = f.item_id WHERE f.field = 'url' AND f.value = ?1 AND i.deleted_at IS NULL ORDER BY f.item_id LIMIT 1", [url.trim()], |r| r.get(0))
            .optional()
            .map_err(err)?;
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}
