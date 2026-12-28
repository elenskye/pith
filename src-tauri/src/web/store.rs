//! 取回的网页（migration 0012；1.3.0 起 0016）：一页一行，正文分成块，每块一个编号 `[W12]`。
//! 同一个网址、同样的内容只存一份（再取一次还是那些编号）；内容变了就是新的一页。
//! 1.3.0 起块就是 engine-web 分好的段：带引擎的段落编号 `key`（重抓以后同一段的编号一样）和位置的写法 `label`；
//! 文中的图记在 `web_images`，模型读到那几段时才下载。

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::common::err;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: i64,
    pub url: String,
    pub final_url: String,
    pub title: String,
    /// 网站（去掉 www.）
    pub site: String,
    pub sha256: String,
    pub ext: String,
    pub kind: String,
    pub fetched_at: String,
    /// 用 WebKit 渲染过（脚本页）
    pub rendered: bool,
    /// 引擎说看着是列表页（搜索结果、新闻列表这类，没有合并下一页；1.3.0 第 3 期起记）
    pub listing: bool,
    /// 原件在 Studio 里的位置（相对 Studio，`Sources/Web/<主机名>/<标题>.html`；3.0.0 以前取回的没有）
    pub path: Option<String>,
    pub size: Option<i64>,
}

impl Page {
    /// 这是搜索或论文条目的快照，区别于取回的单页网页
    pub fn is_search(&self) -> bool {
        self.kind == "search"
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub id: i64,
    pub page_id: i64,
    pub seq: i64,
    pub role: String,
    pub heading: String,
    pub text: String,
    /// 取回的是 PDF：这一块在第几页（物理页码，从 1 起）；合了几页的文章：第几页
    pub page: Option<i64>,
    /// engine-web 的段落编号（1.3.0 以前存的没有）
    pub key: Option<String>,
    /// 「〈小标题〉第 3 段」（1.3.0 以前存的是空的）
    pub label: String,
}

/// 文中的一张图
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub id: i64,
    pub page_id: i64,
    pub url: String,
    pub alt: String,
    pub caption: String,
    /// 图前面最近的一块
    pub block_id: Option<i64>,
    pub sha256: Option<String>,
    pub ext: Option<String>,
    pub error: Option<String>,
    /// 下好的图在 Studio 里的位置（相对 Studio，网页旁边的 `<标题>.assets/`）
    pub path: Option<String>,
    pub size: Option<i64>,
    /// 下好的图在盘上的位置（取的时候找好，不存）
    #[serde(skip)]
    pub file: Option<std::path::PathBuf>,
}

impl Image {
    /// 给人、给模型看的一句说明
    pub fn words(&self) -> String {
        let s = if !self.caption.trim().is_empty() { &self.caption } else { &self.alt };
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// 网址里的网站：`https://www.stats.gov.cn/x` → `stats.gov.cn`
pub fn site(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map(|(_, h)| h).unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    host.strip_prefix("www.").unwrap_or(host).to_lowercase()
}

/// 要存的一块
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewBlock {
    pub role: String,
    pub heading: String,
    pub text: String,
    pub page: Option<i64>,
    pub key: Option<String>,
    pub label: String,
}

/// 要存的一张图：`after` 是它前面那一块在 `NewPage::blocks` 里的位置
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewImage {
    pub url: String,
    pub alt: String,
    pub caption: String,
    pub after: Option<usize>,
}

/// 要存的一页（下载好了的）
#[derive(Default)]
pub struct NewPage<'a> {
    pub url: &'a str,
    pub final_url: &'a str,
    pub title: &'a str,
    pub sha256: &'a str,
    pub ext: &'a str,
    pub kind: &'a str,
    pub fetched_at: &'a str,
    pub rendered: bool,
    pub listing: bool,
    /// 文献信息（engine-web 的 JSON）
    pub paper: Option<String>,
    /// 原件在 Studio 里的位置（相对 Studio）和大小
    pub path: Option<&'a str>,
    pub size: Option<i64>,
    pub blocks: Vec<NewBlock>,
    pub images: Vec<NewImage>,
}

/// 不是网页的（PDF、表格、Word、纯文本）切块：PDF 的正文里有换页符（`pdf::PAGE_BREAK`），先按页分开、每页各自切，块记页码；别的整份切
pub fn paged_chunks(text: &str) -> Vec<NewBlock> {
    let block = |page: Option<i64>, b: crate::kb::passages::Block| NewBlock { role: b.role, heading: b.unit_label, text: b.text, page, ..Default::default() };
    if !text.contains(crate::pdf::PAGE_BREAK) {
        return crate::kb::passages::chunk(text).into_iter().map(|b| block(None, b)).collect();
    }
    text.split(crate::pdf::PAGE_BREAK).enumerate().flat_map(|(i, page)| crate::kb::passages::chunk(page).into_iter().map(move |b| block(Some(i as i64 + 1), b))).collect()
}

/// 存一页、切块；同一个网址同样的内容已经有了就返回那一页
pub fn save(c: &Connection, p: &NewPage, conversation: Option<&str>) -> Result<i64, String> {
    if let Some(id) = existing(c, p)? {
        return Ok(id);
    }
    let conv: Option<i64> = match conversation {
        Some(uid) => c.query_row("SELECT id FROM conversations WHERE uid = ?1", [uid], |r| r.get(0)).optional().map_err(err)?,
        None => None,
    };
    let tx = crate::common::Tx::begin(c)?;
    tx.execute(
        "INSERT INTO web_pages (url, final_url, title, sha256, ext, kind, conversation_id, fetched_at, rendered, paper, listing, path, size) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![p.url, p.final_url, p.title.trim(), p.sha256, p.ext, p.kind, conv, p.fetched_at, p.rendered as i64, p.paper, p.listing as i64, p.path, p.size],
    )
    .map_err(err)?;
    let id = tx.last_insert_rowid();
    {
        let mut ins = tx.prepare("INSERT INTO web_blocks (page_id, seq, role, heading, text, page, key, label) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)").map_err(err)?;
        let mut ids = Vec::with_capacity(p.blocks.len());
        for (seq, b) in p.blocks.iter().enumerate() {
            ins.execute(params![id, seq as i64, b.role, b.heading, b.text, b.page, b.key, b.label]).map_err(err)?;
            ids.push(tx.last_insert_rowid());
        }
        let mut img = tx.prepare("INSERT INTO web_images (page_id, seq, url, alt, caption, block_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)").map_err(err)?;
        for (seq, im) in p.images.iter().enumerate() {
            img.execute(params![id, seq as i64, im.url, im.alt, im.caption, im.after.and_then(|i| ids.get(i).copied())]).map_err(err)?;
        }
    }
    tx.commit()?;
    Ok(id)
}

fn page_row(r: &rusqlite::Row) -> rusqlite::Result<Page> {
    let final_url: String = r.get(2)?;
    Ok(Page { id: r.get(0)?, url: r.get(1)?, site: site(&final_url), final_url, title: r.get(3)?, sha256: r.get(4)?, ext: r.get(5)?, kind: r.get(6)?, fetched_at: r.get(7)?, rendered: r.get::<_, i64>(8)? != 0, listing: r.get::<_, i64>(9)? != 0, path: r.get(10)?, size: r.get(11)? })
}

const PAGE: &str = "SELECT id, url, final_url, title, sha256, ext, kind, fetched_at, rendered, listing, path, size FROM web_pages";

/// 同一个网址、同样内容的那一页已经存过了（存原件之前先看一眼，不重复放进 Studio）
pub fn existing(c: &Connection, p: &NewPage) -> Result<Option<i64>, String> {
    if p.kind == "search" || p.url.starts_with("search://") || p.final_url.starts_with("search://") {
        return c.query_row("SELECT id FROM web_pages WHERE final_url=?1 AND sha256=?2 AND kind=?3 ORDER BY id LIMIT 1",
            params![p.final_url, p.sha256, p.kind], |r| r.get(0)).optional().map_err(err);
    }
    let key = crate::address::url_key(p.final_url);
    // 主机名写在网址里的才逐条比
    let host = tauri::Url::parse(p.final_url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default();
    let mut st = c.prepare("SELECT id, final_url FROM web_pages WHERE kind=?1 AND (?3 OR sha256=?4) AND url NOT LIKE 'search://%' AND instr(lower(final_url), ?2) > 0 ORDER BY id").map_err(err)?;
    // 网页原文会带动态内容；下载文件即使文字相同，图表和批注也可能变了。
    let page = !matches!(p.kind, "pdf" | "docx" | "xlsx" | "csv" | "text");
    let mut rows = st.query(params![p.kind, host, page, p.sha256]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let url: String = row.get(1).map_err(err)?;
        if url != p.final_url && (key.is_none() || crate::address::url_key(&url) != key) { continue; }
        let id = row.get(0).map_err(err)?;
        if blocks(c, id)?.iter().map(|b| (&b.text, b.page)).eq(p.blocks.iter().map(|b| (&b.text, b.page))) {
            // 上次没画出图、这次有了：是新的一份
            if !p.images.is_empty() && !c.query_row("SELECT EXISTS (SELECT 1 FROM web_images WHERE page_id = ?1)", [id], |r| r.get::<_, bool>(0)).map_err(err)? { continue; }
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// 认回旧的那一页时，段落的键跟这次抓到的走：网页里找到的字照键对回 `W` 编号
pub fn refresh_keys(c: &Connection, id: i64, new: &[NewBlock]) -> Result<(), String> {
    let mut st = c.prepare("UPDATE web_blocks SET key = ?3 WHERE page_id = ?1 AND seq = ?2 AND ?3 IS NOT NULL AND key IS NOT ?3").map_err(err)?;
    for (seq, b) in new.iter().enumerate() {
        st.execute(params![id, seq as i64, b.key]).map_err(err)?;
    }
    Ok(())
}

/// 图挪了地方、认回来了：记新位置
pub fn set_image_path(c: &Connection, image: i64, rel: &str) -> Result<(), String> {
    c.execute("UPDATE web_images SET path = ?2 WHERE id = ?1", params![image, rel]).map_err(err)?;
    Ok(())
}

/// 一张图在盘上的位置（挪了的认回来、记新位置；没下载、找不到是 None）
pub fn image_file(c: &Connection, studio: &crate::studio::Studio, im: &Image) -> Result<Option<std::path::PathBuf>, String> {
    let Some(rel) = im.path.as_deref() else { return Ok(None) };
    let found = crate::sources::locate(studio, rel, im.sha256.as_deref(), im.size.map(|s| s as u64), &std::collections::HashSet::new());
    if let crate::sources::Found::Moved(_, new) = &found {
        set_image_path(c, im.id, new)?;
    }
    Ok(found.path().map(std::path::Path::to_path_buf))
}

/// 这一页的文献信息（engine-web 的 JSON；没有是 None）
pub fn paper(c: &Connection, page: i64) -> Result<Option<serde_json::Value>, String> {
    let s: Option<String> = c.query_row("SELECT paper FROM web_pages WHERE id = ?1", [page], |r| r.get(0)).optional().map_err(err)?.flatten();
    Ok(s.and_then(|s| serde_json::from_str(&s).ok()))
}

/// 同一个网址最近取回的那一页（`web_find` 的命中对回块用；排除搜索快照）
pub fn latest(c: &Connection, final_url: &str) -> Result<Option<Page>, String> {
    c.query_row(&format!("{PAGE} WHERE (final_url = ?1 OR url = ?1) AND kind <> 'search' ORDER BY id DESC LIMIT 1"), [final_url], page_row).optional().map_err(err)
}

pub fn page(c: &Connection, id: i64) -> Result<Option<Page>, String> {
    c.query_row(&format!("{PAGE} WHERE id = ?1"), [id], page_row).optional().map_err(err)
}

fn block_row(r: &rusqlite::Row) -> rusqlite::Result<Block> {
    Ok(Block { id: r.get(0)?, page_id: r.get(1)?, seq: r.get(2)?, role: r.get(3)?, heading: r.get(4)?, text: r.get(5)?, page: r.get(6)?, key: r.get(7)?, label: r.get(8)? })
}

const BLOCK: &str = "SELECT id, page_id, seq, role, heading, text, page, key, label FROM web_blocks";

pub fn blocks(c: &Connection, page: i64) -> Result<Vec<Block>, String> {
    let mut st = c.prepare(&format!("{BLOCK} WHERE page_id = ?1 ORDER BY seq")).map_err(err)?;
    st.query_map([page], block_row).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 一块和它那一页
pub fn block(c: &Connection, id: i64) -> Result<Option<(Block, Page)>, String> {
    let Some(b) = c.query_row(&format!("{BLOCK} WHERE id = ?1"), [id], block_row).optional().map_err(err)? else { return Ok(None) };
    Ok(page(c, b.page_id)?.map(|p| (b, p)))
}

/// 这一页里段落编号是 `key` 的那一块（重抓以后对回同一段）
pub fn block_by_key(c: &Connection, page: i64, key: &str) -> Result<Option<Block>, String> {
    c.query_row(&format!("{BLOCK} WHERE page_id = ?1 AND key = ?2 ORDER BY seq LIMIT 1"), params![page, key], block_row).optional().map_err(err)
}

fn image_row(r: &rusqlite::Row) -> rusqlite::Result<Image> {
    Ok(Image { id: r.get(0)?, page_id: r.get(1)?, url: r.get(2)?, alt: r.get(3)?, caption: r.get(4)?, block_id: r.get(5)?, sha256: r.get(6)?, ext: r.get(7)?, error: r.get(8)?, path: r.get(9)?, size: r.get(10)?, file: None })
}

const IMAGE: &str = "SELECT id, page_id, url, alt, caption, block_id, sha256, ext, error, path, size FROM web_images";

/// 一页的图（照文中的顺序）
pub fn images(c: &Connection, page: i64) -> Result<Vec<Image>, String> {
    let mut st = c.prepare(&format!("{IMAGE} WHERE page_id = ?1 ORDER BY seq")).map_err(err)?;
    st.query_map([page], image_row).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 跟在这几块后面的图
pub fn images_after(c: &Connection, blocks: &[i64]) -> Result<Vec<Image>, String> {
    let mut out = Vec::new();
    let mut st = c.prepare(&format!("{IMAGE} WHERE block_id = ?1 ORDER BY seq")).map_err(err)?;
    for b in blocks {
        out.extend(st.query_map([b], image_row).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?);
    }
    Ok(out)
}

pub fn image(c: &Connection, id: i64) -> Result<Option<Image>, String> {
    c.query_row(&format!("{IMAGE} WHERE id = ?1"), [id], image_row).optional().map_err(err)
}

/// 下好的一张：SHA-256、扩展名、在 Studio 里的位置、大小
pub struct Got<'a> {
    pub sha256: &'a str,
    pub ext: &'a str,
    pub path: &'a str,
    pub size: i64,
}

/// 下载完一张（或没成）记下来
pub fn image_done(c: &Connection, id: i64, got: Result<Got, &str>) -> Result<(), String> {
    match got {
        Ok(g) => c.execute("UPDATE web_images SET sha256 = ?2, ext = ?3, path = ?4, size = ?5, error = NULL WHERE id = ?1", params![id, g.sha256, g.ext, g.path, g.size]),
        Err(why) => c.execute("UPDATE web_images SET error = ?2 WHERE id = ?1", params![id, why]),
    }
    .map_err(err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_are_hosts_without_www() {
        assert_eq!(site("https://www.Stats.gov.cn/sj/zxfb/202401/t1.html?x=1"), "stats.gov.cn");
        assert_eq!(site("http://user@example.org:8080/a"), "example.org");
        assert_eq!(site("plato.stanford.edu/entries/smith"), "plato.stanford.edu");
    }
}
