//! 知识库里的图：
//!
//! - **图片文件**种进来是第十一种材料「图片」：图存一份，本机识别图里的字（engine-pdf：`compose::images` 拼成一页 PDF，
//!   `Document::ocr`，系统的 Vision，免费），识别出的字切成段落块，能搜、能引用；`kb_images` 里那张图 `passage_id` 是空的。
//!   HEIC 这类 PDF 拼不了的，先用系统的 `sips` 转成 JPEG。
//! - **材料里带的图**：EPUB 的插图（engine-txt 的 `Unit::images`）、Markdown 里插的本机图（相对原文件的路径），
//!   记在它所在的那一块后面（`passage_id`）；种进来的网页照旧在 `web_images`，按段落编号对回块。
//! - 图的文件放在本机文件抄进 Studio 的那一份旁边（`Sources/Files/…/<主干>.assets/`，只读）；界面按编号取（`rl-file://localhost/kb-image/<id>`）。
//! - 检索命中带图的块（或图片材料）时，能看图的模型一起看：和 PDF 的页图合起来一次最多 8 张（`chat::env::PAGE_IMAGES`，1.3.2 从 4 张放开）。
//!   不让模型写图的描述（站主 2026-11-30 定）。

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::common::err;

/// 认得的图片（扩展名）
pub const EXTENSIONS: [&str; 9] = ["png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff"];

/// 要存的一张图（锁外面读好）
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewImage {
    /// 跟在哪一块后面：块的引擎编号（本机文件）或第几块（书，`seq`）；都没有是材料自己那张（图片材料）
    pub anchor: Option<String>,
    pub seq: Option<i64>,
    /// 原来写的位置：EPUB 里的路径、Markdown 的相对路径、图片文件名
    pub src: String,
    pub caption: String,
    /// 拿到的字节（没拿到是 None，`error` 写为什么）
    pub bytes: Option<Vec<u8>>,
    pub error: Option<String>,
}

/// 界面、页边注里的一张图
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    /// kb：`kb_images` 的；web：`web_images` 的（种进来的网页）
    pub kind: &'static str,
    pub id: i64,
    pub caption: String,
}

/// 图的类型按开头的字节认（界面和模型能用的四种；HEIC、TIFF 先转成 JPEG）
pub fn ext_of(b: &[u8]) -> Option<&'static str> {
    crate::web::image_ext(b)
}

/// HEIC、TIFF 这类：系统的 sips 转成 JPEG（Mac 上）
pub fn to_jpeg(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let dir = std::env::temp_dir().join(format!("pith-img-{}", crate::common::new_uid()?));
    std::fs::create_dir_all(&dir).map_err(|e| format!("转不了这张图：{e}"))?;
    let (src, dst) = (dir.join("in"), dir.join("out.jpg"));
    let done = std::fs::write(&src, bytes)
        .map_err(|e| e.to_string())
        .and_then(|_| std::process::Command::new("/usr/bin/sips").args(["-s", "format", "jpeg"]).arg(&src).arg("--out").arg(&dst).output().map_err(|e| e.to_string()))
        .and_then(|o| if o.status.success() { std::fs::read(&dst).map_err(|e| e.to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) });
    let _ = std::fs::remove_dir_all(&dir);
    done.map_err(|e| format!("这张图转不成 JPEG：{e}"))
}

/// 一张图能直接用的字节和扩展名：PNG、JPEG、GIF、WebP 照原样，别的（HEIC、TIFF）转成 JPEG
pub fn usable(bytes: &[u8]) -> Result<(Vec<u8>, &'static str), String> {
    match ext_of(bytes) {
        Some(e) => Ok((bytes.to_vec(), e)),
        None => {
            let j = to_jpeg(bytes)?;
            let e = ext_of(&j).ok_or("这张图转不成能显示的格式。")?;
            Ok((j, e))
        }
    }
}

/// 本机识别图里的字（engine-pdf：拼成一页 PDF 再识别）。没认出字是空串
pub fn ocr(bytes: &[u8]) -> Result<String, String> {
    let cancel = engine_pdf::Cancel::new();
    let pdf = engine_pdf::compose::images(&[engine_pdf::compose::ImageSource::Bytes(bytes)], &cancel).map_err(|e| format!("这张图识别不了：{e}"))?;
    let doc = engine_pdf::Document::from_bytes(&pdf).map_err(|e| format!("这张图识别不了：{e}"))?;
    let got = doc.ocr(1, &engine_pdf::OcrOptions::default()).map_err(|e| format!("这张图识别不了：{e}"))?;
    Ok(got.text.trim().to_string())
}

/// 换图换下来的文件：提交以后清旧的（`done`），没提交清这一轮新写的（`undo`）
#[must_use]
#[derive(Debug, Default)]
pub struct Swap {
    old: Vec<String>,
    new: Vec<String>,
}

impl Swap {
    /// 事务提交了：清掉这一轮之后已无引用的旧图
    pub fn done(self, studio: &crate::studio::Studio) {
        for rel in &self.old {
            crate::sources::remove_asset(studio, rel);
        }
    }

    /// 事务没提交：清掉这一轮新写的，旧图留着
    pub fn undo(self, studio: &crate::studio::Studio) {
        for rel in &self.new {
            crate::sources::remove_asset(studio, rel);
        }
    }
}

/// 换掉一份材料的图（种进来、再种一次时）。新图先写进 Studio 的 `assets`（相对 Studio，本机文件旁边的 `<主干>.assets/`），
/// 再在调用方的事务里换记录；旧图的文件等提交以后由 `Swap::done` 删。写图出错时清掉这一轮新写的、交回 Err（旧记录、旧图都不动）。
/// 块按引擎编号或第几块对上
pub fn replace(c: &Connection, studio: &crate::studio::Studio, material: i64, images: &[NewImage], assets: &str) -> Result<Swap, String> {
    let mut swap = Swap::default();
    match swap_in(c, studio, material, images, assets, &mut swap) {
        Ok(()) => Ok(swap),
        Err(e) => {
            swap.undo(studio);
            Err(e)
        }
    }
}

fn swap_in(c: &Connection, studio: &crate::studio::Studio, material: i64, images: &[NewImage], assets: &str, swap: &mut Swap) -> Result<(), String> {
    type Row = (Option<String>, Option<String>, Option<String>, Option<i64>, Option<String>);
    let mut rows: Vec<Row> = Vec::new();
    for (seq, im) in images.iter().enumerate() {
        let stem = Path::new(im.src.rsplit('/').next().unwrap_or("")).file_stem().map(|s| crate::originals::cap_to(&crate::originals::clean(&s.to_string_lossy()), 60)).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("图 {}", seq + 1));
        rows.push(match &im.bytes {
            Some(b) => match usable(b) {
                Ok((bytes, ext)) => match crate::sources::write_asset(studio, assets, &stem, ext, &bytes)? {
                    crate::sources::AssetWrite::Written(rel) => {
                        swap.new.push(rel.clone());
                        (Some(zotero_import::util::sha256_hex(&bytes)), Some(ext.to_string()), Some(rel), Some(bytes.len() as i64), None)
                    }
                    crate::sources::AssetWrite::Refused => (None, None, None, None, Some("放图的文件夹是符号链接，图没存。".to_string())),
                },
                Err(e) => (None, None, None, None, Some(e)),
            },
            None => (None, None, None, None, im.error.clone()),
        });
    }
    swap.old = {
        let mut st = c.prepare("SELECT path FROM kb_images WHERE material_id = ?1 AND path IS NOT NULL").map_err(err)?;
        st.query_map([material], |r| r.get::<_, String>(0)).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?
    };
    c.execute("DELETE FROM kb_images WHERE material_id = ?1", [material]).map_err(err)?;
    for (seq, (im, (sha, ext, path, size, error))) in images.iter().zip(rows).enumerate() {
        let passage: Option<i64> = match (&im.anchor, im.seq) {
            (Some(a), _) => c.query_row("SELECT id FROM passages WHERE material_id = ?1 AND anchor = ?2", params![material, a], |r| r.get(0)).optional().map_err(err)?,
            (None, Some(s)) => c.query_row("SELECT id FROM passages WHERE material_id = ?1 AND seq = ?2", params![material, s], |r| r.get(0)).optional().map_err(err)?,
            _ => None,
        };
        c.execute(
            "INSERT INTO kb_images (material_id, passage_id, seq, src, caption, sha256, ext, error, path, size) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![material, passage, seq as i64, im.src, im.caption.trim(), sha, ext, error, path, size],
        )
        .map_err(err)?;
    }
    if !swap.old.is_empty() {
        let mut referenced = c.prepare(
            "SELECT EXISTS (SELECT 1 FROM kb_images WHERE path = ?1
             UNION ALL SELECT 1 FROM web_images WHERE path = ?1
             UNION ALL SELECT 1 FROM web_pages WHERE path = ?1
             UNION ALL SELECT 1 FROM kb_files WHERE copy_path = ?1)",
        ).map_err(err)?;
        let mut unused = Vec::new();
        for path in swap.old.drain(..) {
            if !referenced.query_row([&path], |r| r.get::<_, bool>(0)).map_err(err)? {
                unused.push(path);
            }
        }
        swap.old = unused;
    }
    Ok(())
}

/// 一张存下的图：（文件, 扩展名, 说明）。挪了的按内容认回来（记新位置），找不到的是 None
pub fn file(c: &Connection, studio: &crate::studio::Studio, id: i64) -> Result<Option<(std::path::PathBuf, String, String)>, String> {
    #[allow(clippy::type_complexity)]
    let row: Option<(Option<String>, Option<String>, Option<String>, Option<i64>, String)> =
        c.query_row("SELECT sha256, ext, path, size, caption FROM kb_images WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).optional().map_err(err)?;
    let Some((sha, Some(ext), Some(rel), size, caption)) = row else { return Ok(None) };
    let found = crate::sources::locate(studio, &rel, sha.as_deref(), size.map(|s| s as u64), &std::collections::HashSet::new());
    if let crate::sources::Found::Moved(_, new) = &found {
        c.execute("UPDATE kb_images SET path = ?2 WHERE id = ?1", params![id, new]).map_err(err)?;
    }
    Ok(found.path().map(|p| (p.to_path_buf(), ext, caption)))
}

/// 一份材料的图，按块：（块的 id 或 None = 材料自己那张, 图）。种进来的网页的图从 `web_images` 按段落编号对回
pub fn of_material(c: &Connection, material: i64) -> Result<Vec<(Option<i64>, Picture)>, String> {
    let mut out = Vec::new();
    let mut st = c.prepare("SELECT id, passage_id, caption FROM kb_images WHERE material_id = ?1 AND sha256 IS NOT NULL ORDER BY seq").map_err(err)?;
    let rows = st.query_map([material], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, String>(2)?))).map_err(err)?;
    for row in rows {
        let (id, passage, caption) = row.map_err(err)?;
        out.push((passage, Picture { kind: "kb", id, caption }));
    }
    let (sk, sr): (Option<String>, Option<String>) = c.query_row("SELECT source_kind, source_ref FROM kb_materials WHERE id = ?1", [material], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    if let (Some("web_page"), Some(page)) = (sk.as_deref(), sr.as_deref().and_then(|r| r.parse::<i64>().ok())) {
        let mut st = c
            .prepare(
                "SELECT i.id, i.alt, i.caption, (SELECT p.id FROM passages p WHERE p.material_id = ?1 AND p.anchor = b.key)
                 FROM web_images i JOIN web_blocks b ON b.id = i.block_id WHERE i.page_id = ?2 AND i.sha256 IS NOT NULL ORDER BY i.seq",
            )
            .map_err(err)?;
        let rows = st.query_map(params![material, page], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<i64>>(3)?))).map_err(err)?;
        for row in rows {
            let (id, alt, caption, passage) = row.map_err(err)?;
            let words = if caption.trim().is_empty() { alt } else { caption };
            out.push((passage, Picture { kind: "web", id, caption: words.trim().to_string() }));
        }
    }
    Ok(out)
}

/// 一张图给能看图的模型（照对话里网页的图）：长边超过 1568 像素或太大的先用 sips 缩成 JPEG，缩不了又太大的不给
pub fn for_model(c: &Connection, root: &Path, images_dir: &Path, pic: &Picture, label: &str) -> Option<crate::gateway::images::Image> {
    let studio = crate::studio::resolve(c, root);
    let (path, ext) = match pic.kind {
        "web" => {
            let im = crate::web::store::image(c, pic.id).ok()??;
            let path = crate::web::store::image_file(c, &studio, &im).ok()??;
            (path, im.ext?)
        }
        _ => {
            let (path, ext, _) = file(c, &studio, pic.id).ok()??;
            (path, ext)
        }
    };
    let media = match ext.as_str() {
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "image/jpeg",
    };
    let bytes = std::fs::read(&path).ok()?;
    let (bytes, media) = match crate::web::shrink(&path) {
        Some(small) => (small, "image/jpeg"),
        None if bytes.len() <= 3_500_000 => (bytes, media),
        None => return None,
    };
    crate::gateway::images::save(images_dir, bytes, media, label).ok()
}

/// 这几块后面的图（检索命中时给能看图的模型）；图片材料命中任何一块都给它那张
pub fn for_passages(c: &Connection, passages: &[i64]) -> Result<Vec<Picture>, String> {
    let mut out: Vec<Picture> = Vec::new();
    for p in passages {
        let material: i64 = match c.query_row("SELECT material_id FROM passages WHERE id = ?1", [p], |r| r.get(0)).optional().map_err(err)? {
            Some(m) => m,
            None => continue,
        };
        let kind: String = c.query_row("SELECT kind FROM kb_materials WHERE id = ?1", [material], |r| r.get(0)).map_err(err)?;
        for (at, pic) in of_material(c, material)? {
            let wanted = at == Some(*p) || (kind == "image" && at.is_none());
            if wanted && !out.contains(&pic) {
                out.push(pic);
            }
        }
    }
    Ok(out)
}
