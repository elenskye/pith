//! 网页附图的下载、存放及模型附图缩放。

use std::path::Path;
use std::sync::atomic::AtomicBool;

use rusqlite::Connection;

use super::{Web, store, IMAGES_PER_READ};
use crate::gateway::images::Image;
use crate::net;

/// 这次给出的块旁边的图：下载（还没下的，最多 `IMAGES_PER_READ` 张），交回下好的。不拿数据库的锁去联网
pub fn fetch_images(web: &Web, db: &impl crate::kb::Db, blocks: &[i64], cancel: &AtomicBool) -> Result<Vec<store::Image>, String> {
    let (studio, all) = db.with(|c| Ok((crate::studio::resolve(c, &web.data), store::images_after(c, blocks)?)))?;
    let mut out = Vec::new();
    for mut im in all.into_iter().filter(|im| im.error.is_none()).take(IMAGES_PER_READ) {
        if im.sha256.is_some() {
            // 下过的：在 Studio 里找到它（挪了的认回来）；找不到的不给
            im.file = db.with(|c| store::image_file(c, &studio, &im))?;
            if im.file.is_some() {
                out.push(im);
            }
            continue;
        }
        let got = net::linked(cancel, |c| engine_web::fetch(&im.url, &web.image_opts, web.transport.as_ref(), c)).map_err(|e| net::message(&e));
        let saved = got.and_then(|f| {
            let ext = image_ext(&f.bytes).ok_or("不是能显示的图（PNG、JPEG、GIF、WebP）")?;
            if f.truncated {
                return Err("图太大，没下载".into());
            }
            let dir = db.with(|c| image_dir(c, im.page_id))?;
            let rel = crate::sources::write_new(&studio, &dir, &image_stem(&im), ext, &f.bytes)?;
            Ok((zotero_import::util::sha256_hex(&f.bytes), ext, rel, f.bytes.len() as i64))
        });
        match saved {
            Ok((sha, ext, rel, size)) => {
                db.with(|c| store::image_done(c, im.id, Ok(store::Got { sha256: &sha, ext, path: &rel, size })))?;
                let file = studio.abs(&rel);
                out.push(store::Image { sha256: Some(sha), ext: Some(ext.into()), path: Some(rel), size: Some(size), file, ..im });
            }
            Err(why) if why == "已停止" => return Err(why),
            Err(why) => db.with(|c| store::image_done(c, im.id, Err(&why)))?,
        }
    }
    Ok(out)
}

/// 一页的图放在哪（相对 Studio）：网页原件旁边的 `<标题>.assets/`（3.0.0 以前存的页没有位置：照网址和标题算）
fn image_dir(c: &Connection, page: i64) -> Result<String, String> {
    let p = store::page(c, page)?.ok_or("这一页不在了。")?;
    let main = p.path.clone().unwrap_or_else(|| format!("{}/{}.{}", crate::sources::web_dir(&p.final_url), crate::sources::web_stem(&p.title, &p.final_url), p.ext));
    Ok(crate::sources::assets_dir(&main))
}

/// 图的文件名：网址最后一段的主干；没有用「图 <第几张>」
fn image_stem(im: &store::Image) -> String {
    let last = im.url.split(['?', '#']).next().unwrap_or("").trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let last = crate::originals::cap_to(&crate::originals::clean(&crate::protocol::decoded(last)), 60);
    let stem = std::path::Path::new(&last).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if stem.is_empty() || im.url.ends_with('/') { format!("图 {}", im.id) } else { stem }
}

/// 图的类型按开头的字节认
pub fn image_ext(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG") {
        Some("png")
    } else if b.starts_with(b"\xFF\xD8\xFF") {
        Some("jpg")
    } else if b.starts_with(b"GIF8") {
        Some("gif")
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// 下好的图给能看图的模型：长边超过 1568 像素或太大的先用系统的 sips 缩成 JPEG（Mac 上），缩不了又太大的不给
pub fn for_model(web: &Web, im: &store::Image, label: &str) -> Option<Image> {
    let ext = im.ext.as_deref()?;
    let path = im.file.clone()?;
    let bytes = std::fs::read(&path).ok()?;
    let media = |e: &str| match e {
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "image/jpeg",
    };
    let (bytes, media_type) = match shrink(&path) {
        Some(small) => (small, "image/jpeg"),
        None if bytes.len() <= 3_500_000 => (bytes, media(ext)),
        None => return None,
    };
    crate::gateway::images::save(&web.images_dir, bytes, media_type, label).ok()
}

pub(crate) fn shrink(path: &Path) -> Option<Vec<u8>> {
    shrink_checked(path).ok().flatten()
}

#[cfg(target_os = "macos")]
pub(crate) fn shrink_checked(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let dims = std::process::Command::new("/usr/bin/sips").args(["-g", "pixelWidth", "-g", "pixelHeight"]).arg(path).output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&dims.stdout);
    let side = text.lines().filter_map(|l| l.split(':').nth(1)?.trim().parse::<u32>().ok()).max().ok_or("读不了图片大小。")?;
    let big = std::fs::metadata(path).map(|m| m.len() > 3_500_000).unwrap_or(false);
    if side <= 1568 && !big {
        return Ok(None);
    }
    let out = std::env::temp_dir().join(format!("pith-web-image-{}.jpg", crate::common::new_uid()?));
    let result = std::process::Command::new("/usr/bin/sips").args(["-Z", "1568", "-s", "format", "jpeg", "-s", "formatOptions", "80"]).arg(path).arg("--out").arg(&out).output();
    let bytes = result.map_err(|e| e.to_string()).and_then(|o| {
        if o.status.success() { std::fs::read(&out).map_err(|e| e.to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_owned()) }
    });
    let _ = std::fs::remove_file(&out);
    bytes.map(Some)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn shrink_checked(_: &Path) -> Result<Option<Vec<u8>>, String> {
    Err("这个系统还不能缩图。".into())
}
