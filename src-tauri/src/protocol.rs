//! `rl-file://` 协议：界面按附件 id 取文件库里的文件（`rl-file://localhost/<附件 id>`），不暴露本机路径。
//! 只给 PDF 和常见图片（HTML 快照等不在 App 里显示，避免在界面里跑网页脚本）；支持单段 Range，HEAD 只回头部。
//! 查库（`locate`）要拿数据库锁，读文件（`read`）不拿：大文件读的时候界面别的请求不用等。

use crate::common::err;
use rusqlite::{Connection, OptionalExtension};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

pub const SCHEME: &str = "rl-file";

#[derive(Debug, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn error(status: u16, msg: &str) -> Self {
        Reply { status, headers: vec![("Content-Type", "text/plain; charset=utf-8".into())], body: msg.as_bytes().to_vec() }
    }
}

/// 找到的文件
#[derive(Debug)]
pub struct Located {
    pub path: PathBuf,
    pub mime: &'static str,
    opened: Option<std::fs::File>,
    local_pdf: bool,
}

/// 界面用 `convertFileSrc` 拼地址，它把整段 `encodeURIComponent` 过：`kb-image/11` 到这里是 `/kb-image%2F11`。
/// 先解回来再认（1.3.0 第 6 期在真窗口里看到图、本机 PDF 都 404；`?mock` 里换掉了 `convertFileSrc`，没看出来）
pub fn decoded(path: &str) -> String {
    let b = path.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 一个地址是什么：网页的图、知识库的图、知识库的本机文件，都不是就当附件 id
pub fn locate_any(c: &Connection, studio: &crate::studio::Studio, uri_path: &str) -> Result<Located, Reply> {
    let p = decoded(uri_path);
    locate_web_image(c, studio, &p).or_else(|| locate_map_image(studio, &p)).or_else(|| locate_kb_image(c, studio, &p)).or_else(|| locate_kb_file(c, studio, &p)).unwrap_or_else(|| locate(c, studio, &p))
}

fn mime_of(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        // 导图里从 XMind 带过来的图（3.2.0 第 7 期）；只当图用，响应里不许脚本
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

/// 对话里取回的网页的图（1.3.0）：`/web-image/<id>` → 下载好了的那张（Studio 的 `Sources/Web/…/<标题>.assets/`，挪了的认回来）。没下载的 404
pub fn locate_web_image(c: &Connection, studio: &crate::studio::Studio, uri_path: &str) -> Option<Result<Located, Reply>> {
    let rest = uri_path.trim_start_matches('/').strip_prefix("web-image/")?;
    let Some(id) = rest.split(['/', '?', '#']).next().and_then(|s| s.parse::<i64>().ok()) else { return Some(Err(Reply::error(400, "地址不对：应为 rl-file://localhost/web-image/<id>"))) };
    Some(match crate::web::store::image(c, id) {
        Err(e) => Err(Reply::error(500, &e)),
        Ok(None) => Err(Reply::error(404, "找不到这张图")),
        Ok(Some(im)) => match (im.path.is_some(), im.ext.as_deref().and_then(mime_of)) {
            (true, Some(mime)) => match crate::web::store::image_file(c, studio, &im) {
                Ok(Some(path)) => Ok(Located { path, mime, opened: None, local_pdf: false }),
                Ok(None) => Err(Reply::error(404, "这张图的文件不在了")),
                Err(e) => Err(Reply::error(500, &e)),
            },
            _ => Err(Reply::error(404, "这张图还没下载")),
        },
    })
}

/// 导图里的图（3.2.0）：`/map-image/<导图名>/<文件>` → `Maps/<导图名>/resources/<文件>`
fn locate_map_image(studio: &crate::studio::Studio, uri_path: &str) -> Option<Result<Located, Reply>> {
    let rest = uri_path.trim_start_matches('/').strip_prefix("map-image/")?;
    let Some((name, file)) = rest.split_once('/') else {
        return Some(Err(Reply::error(400, "导图图片地址不对。")));
    };
    Some(crate::maps::open_image(studio, name, file)
        .and_then(|(path, opened, ext)| Some(Located { path, mime: mime_of(&ext)?, opened: Some(opened), local_pdf: false }))
        .ok_or_else(|| Reply::error(404, "找不到这张图。")))
}

/// 知识库里的图（1.3.0 第 4 期）：`/kb-image/<id>` → 存进来的那张（`kb::images`，PNG、JPEG、GIF、WebP）
pub fn locate_kb_image(c: &Connection, studio: &crate::studio::Studio, uri_path: &str) -> Option<Result<Located, Reply>> {
    let rest = uri_path.trim_start_matches('/').strip_prefix("kb-image/")?;
    let Some(id) = rest.split(['/', '?', '#']).next().and_then(|s| s.parse::<i64>().ok()) else { return Some(Err(Reply::error(400, "地址不对：应为 rl-file://localhost/kb-image/<id>"))) };
    Some(match crate::kb::images::file(c, studio, id) {
        Err(e) => Err(Reply::error(500, &e)),
        Ok(None) => Err(Reply::error(404, "找不到这张图")),
        Ok(Some((path, ext, _))) => match mime_of(&ext) {
            Some(mime) => Ok(Located { path, mime, opened: None, local_pdf: false }),
            None => Err(Reply::error(404, "这张图不能显示")),
        },
    })
}

/// `rl-file://localhost/kb-file/<kb_files.id>`：Sources 里的本机 PDF（1.3.0 第 5 期，阅读器只看）
pub fn locate_kb_file(c: &Connection, studio: &crate::studio::Studio, uri_path: &str) -> Option<Result<Located, Reply>> {
    let rest = uri_path.trim_start_matches('/').strip_prefix("kb-file/")?;
    let Some(id) = rest.split(['/', '?', '#']).next().and_then(|s| s.parse::<i64>().ok()) else { return Some(Err(Reply::error(400, "地址不对：应为 rl-file://localhost/kb-file/<id>"))) };
    Some(match crate::kb::files::file(c, id) {
        Err(e) => Err(Reply::error(500, &e)),
        Ok(None) => Err(Reply::error(404, "原文里没有这份文件")),
        Ok(Some(f)) if f.format != "pdf" => Err(Reply::error(415, "这份不是 PDF")),
        Ok(Some(f)) => match crate::kb::files::stored(c, studio, &f) {
            Ok(path) => Ok(Located { path, mime: "application/pdf", opened: None, local_pdf: true }),
            Err(e) => Err(Reply::error(404, &e)),
        },
    })
}

/// URI 路径 `/123`（Windows 上是 `http://rl-file.localhost/123`，路径相同）→ 附件 id → Studio 的 `Library/` 里的文件（挪了的认回来）。
pub fn locate(c: &Connection, studio: &crate::studio::Studio, uri_path: &str) -> Result<Located, Reply> {
    let id: i64 = uri_path
        .trim_start_matches('/')
        .split(['/', '?', '#'])
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Reply::error(400, "地址不对：应为 rl-file://localhost/<附件 id>"))?;
    let row: Option<(Option<String>, Option<String>)> = c
        .query_row("SELECT a.path, f.ext FROM attachments a LEFT JOIN files f ON f.sha256 = a.sha256 WHERE a.id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(|e| Reply::error(500, &err(e)))?;
    let ext = match row {
        None => return Err(Reply::error(404, "找不到这个附件")),
        Some((Some(_), Some(ext))) => ext,
        Some(_) => return Err(Reply::error(404, "这个附件没有文件")),
    };
    let mime = mime_of(&ext).ok_or_else(|| Reply::error(415, "这种文件不能在 App 里显示，请用系统程序打开"))?;
    match crate::originals::file(c, studio, id) {
        Ok(Some(path)) => Ok(Located { path, mime, opened: None, local_pdf: false }),
        Ok(None) => Err(Reply::error(404, crate::originals::MISSING)),
        Err(e) => Err(Reply::error(500, &e)),
    }
}

/// `bytes=a-b` / `bytes=a-` / `bytes=-n` → [start, end]（含两端）。多段、格式不对返回 None（按整个文件回）；越界返回 Err。
fn parse_range(h: &str, len: u64) -> Option<Result<(u64, u64), ()>> {
    let spec = h.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let r = match (a.is_empty(), b.is_empty()) {
        (true, false) => {
            let n: u64 = b.parse().ok()?;
            if n == 0 || len == 0 { Err(()) } else { Ok((len.saturating_sub(n), len - 1)) }
        }
        (false, _) => {
            let start: u64 = a.parse().ok()?;
            let end: u64 = if b.is_empty() { len.saturating_sub(1) } else { b.parse().ok()? };
            if start >= len || end < start { Err(()) } else { Ok((start, end.min(len - 1))) }
        }
        (true, true) => return None,
    };
    Some(r)
}

/// 读文件。`head` = 只要头部。
pub fn read(found: &Located, range: Option<&str>, head: bool) -> Reply {
    let opened = match &found.opened {
        Some(f) => f.try_clone(),
        None => std::fs::File::open(&found.path),
    };
    let mut f = match opened {
        Ok(f) => f,
        Err(e) => return Reply::error(500, &format!("读不了这个文件：{e}")),
    };
    let len = match f.metadata() {
        Ok(m) => m.len(),
        Err(e) => return Reply::error(500, &format!("读不了这个文件：{e}")),
    };
    let mut headers = vec![
        ("Content-Type", found.mime.to_string()),
        ("Accept-Ranges", "bytes".into()),
        ("Cache-Control", "no-cache".into()),
        ("X-Content-Type-Options", "nosniff".into()),
    ];
    if found.mime == "image/svg+xml" {
        headers.push(("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; img-src data:; sandbox".into()));
    }
    let (status, start, end) = match range.and_then(|h| parse_range(h, len)) {
        None => (200, 0, len.saturating_sub(1)),
        Some(Ok((s, e))) => {
            headers.push(("Content-Range", format!("bytes {s}-{e}/{len}")));
            (206, s, e)
        }
        Some(Err(())) => {
            let mut r = Reply::error(416, "请求的范围超出文件大小");
            r.headers.push(("Content-Range", format!("bytes */{len}")));
            return r;
        }
    };
    let count = if len == 0 { 0 } else { end - start + 1 };
    headers.push(("Content-Length", count.to_string()));
    if head {
        return Reply { status, headers, body: Vec::new() };
    }
    let mut body = Vec::with_capacity(count as usize);
    if let Err(e) = f.seek(SeekFrom::Start(start)).and_then(|_| f.take(count).read_to_end(&mut body)) {
        return Reply::error(500, &format!("读不了这个文件：{e}"));
    }
    // 阅读位置按实际交给阅读器的完整字节记，索引可能还记着旧内容。
    if found.local_pdf && status == 200 {
        headers.push(("X-Pith-Pdf-Sha256", zotero_import::util::sha256_hex(&body)));
        headers.push(("Access-Control-Expose-Headers", "X-Pith-Pdf-Sha256".into()));
    }
    Reply { status, headers, body }
}

/// 允许读这些文件的页面来源：打包后的 App 页面；开发时还有 Vite 开发服务器。
pub fn allowed_origin(origin: &str, dev: bool) -> bool {
    matches!(origin, "tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost") || (dev && origin == "http://localhost:1430")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::{TempDir, memory_db, temp_dir};

    fn setup(name: &str) -> (Connection, TempDir, crate::studio::Studio) {
        let c = memory_db();
        let dir = temp_dir(name);
        let studio = crate::studio::Studio::new(dir.join("Studio"));
        let pdf = b"%PDF-1.4 0123456789";
        let sha = zotero_import::util::sha256_hex(pdf);
        let p = studio.library().join("a1/文.pdf");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, pdf).unwrap();
        let html_sha = "cd".repeat(32);
        c.execute_batch(&format!(
            "INSERT INTO files (sha256, size, ext, created_at) VALUES ('{sha}', 19, 'pdf', 't'), ('{html_sha}', 5, 'html', 't'), ('{}', 3, 'png', 't');
             INSERT INTO attachments (id, uid, kind, sha256, status, path, created_at, updated_at) VALUES
               (1, 'A1', 'stored', '{sha}', 'ok', 'Library/a1/文.pdf', 't', 't'),
               (2, 'A2', 'stored', '{html_sha}', 'ok', 'Library/a2/x.html', 't', 't'),
               (3, 'A3', 'stored', NULL, 'missing', NULL, 't', 't'),
               (4, 'A4', 'stored', '{}', 'ok', 'Library/a4/x.png', 't', 't');",
            "ef".repeat(32),
            "ef".repeat(32)
        ))
        .unwrap();
        (c, dir, studio)
    }

    fn header<'a>(r: &'a Reply, k: &str) -> Option<&'a str> {
        r.headers.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str())
    }

    #[test]
    fn serves_pdf_by_attachment_id() {
        let (c, _dir, st) = setup("protocol-serve");
        let found = locate(&c, &st, "/1").unwrap();
        assert_eq!(found.mime, "application/pdf");
        assert!(found.path.starts_with(st.library()));
        let r = read(&found, None, false);
        assert_eq!((r.status, r.body.as_slice()), (200, b"%PDF-1.4 0123456789".as_slice()));
        assert_eq!(header(&r, "Content-Length"), Some("19"));
        assert_eq!(header(&r, "Accept-Ranges"), Some("bytes"));
        let h = read(&found, None, true);
        assert!(h.body.is_empty() && h.status == 200 && header(&h, "Content-Length") == Some("19"));
        // 查询串、尾斜杠不影响
        assert_eq!(locate(&c, &st, "/1?x=1").unwrap().path, found.path);
    }

    #[test]
    fn local_pdf_hash_describes_bytes_even_if_replaced_after_lookup() {
        let (c, _dir, st) = setup("protocol-local-pdf");
        let rel = "Sources/Files/a.pdf";
        let path = st.root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let old = b"%PDF-old";
        let new = b"%PDF-new";
        let old_sha = zotero_import::util::sha256_hex(old);
        let new_sha = zotero_import::util::sha256_hex(new);
        std::fs::write(&path, old).unwrap();
        c.execute(
            "INSERT INTO kb_files (id, path, name, format, sha256, ext, bytes, added_at, updated_at, copy_path)
             VALUES (1, ?1, 'a.pdf', 'pdf', ?2, 'pdf', ?3, 't', 't', ?4)",
            rusqlite::params![path.to_string_lossy(), old_sha, old.len() as i64, rel],
        ).unwrap();
        let found = locate_any(&c, &st, "/kb-file%2F1").unwrap();
        let original = read(&found, None, false);
        assert_eq!(header(&original, "X-Pith-Pdf-Sha256"), Some(old_sha.as_str()));
        // 查完路径才在原位替换为等长的新内容。
        std::fs::write(&path, new).unwrap();
        let reply = read(&found, None, false);
        assert_eq!((reply.status, reply.body.as_slice()), (200, new.as_slice()));
        assert_eq!(header(&reply, "X-Pith-Pdf-Sha256"), Some(new_sha.as_str()));
        assert_eq!(header(&reply, "Access-Control-Expose-Headers"), Some("X-Pith-Pdf-Sha256"));
        assert_eq!(header(&read(&found, Some("bytes=0-3"), false), "X-Pith-Pdf-Sha256"), None);
        assert_eq!(header(&read(&found, None, true), "X-Pith-Pdf-Sha256"), None);
        // 文件索引仍是旧的，重新查路径也应得到新内容。
        let current = locate_any(&c, &st, "/kb-file%2F1").unwrap();
        assert_eq!(header(&read(&current, None, false), "X-Pith-Pdf-Sha256"), Some(new_sha.as_str()));
        assert_eq!(header(&read(&locate(&c, &st, "/1").unwrap(), None, false), "X-Pith-Pdf-Sha256"), None);
    }

    #[test]
    fn ranges() {
        let (c, _dir, st) = setup("protocol-range");
        let found = locate(&c, &st, "/1").unwrap();
        let r = read(&found, Some("bytes=0-3"), false);
        assert_eq!((r.status, r.body.as_slice()), (206, b"%PDF".as_slice()));
        assert_eq!(header(&r, "Content-Range"), Some("bytes 0-3/19"));
        let r = read(&found, Some("bytes=15-"), false);
        assert_eq!((r.status, r.body.as_slice()), (206, b"6789".as_slice()));
        let r = read(&found, Some("bytes=-2"), false);
        assert_eq!((r.status, r.body.as_slice()), (206, b"89".as_slice()));
        let r = read(&found, Some("bytes=10-999"), false);
        assert_eq!((r.status, header(&r, "Content-Range")), (206, Some("bytes 10-18/19")));
        let r = read(&found, Some("bytes=19-"), false);
        assert_eq!((r.status, header(&r, "Content-Range")), (416, Some("bytes */19")));
        // 多段、看不懂的按整个文件
        assert_eq!(read(&found, Some("bytes=0-1,4-5"), false).status, 200);
        assert_eq!(read(&found, Some("items=0-1"), false).status, 200);
    }

    #[test]
    fn refuses_what_it_should_not_serve() {
        let (c, _dir, st) = setup("protocol-refuse");
        let status = |p: &str| locate(&c, &st, p).unwrap_err().status;
        assert_eq!(status("/2"), 415, "HTML 快照不在 App 里显示");
        assert_eq!(status("/3"), 404, "文件缺失");
        assert_eq!(status("/4"), 404, "库里有记录但文件被删了");
        assert_eq!(c.query_row("SELECT status FROM attachments WHERE id = 4", [], |r| r.get::<_, String>(0)).unwrap(), "missing", "找不到的记成缺失");
        assert_eq!(status("/999"), 404);
        assert_eq!(status("/abc"), 400);
        assert_eq!(status("/../../etc/passwd"), 400, "路径只认附件 id");
        assert_eq!(status("/"), 400);
    }

    /// `convertFileSrc` 编过码的地址（`kb-image%2F11`）认得出来，附件 id 照旧
    #[test]
    fn encoded_paths_are_decoded_first() {
        assert_eq!(decoded("/kb-image%2F11"), "/kb-image/11");
        assert_eq!(decoded("/web-image%2f3?x=%E5%9B%BE"), "/web-image/3?x=图");
        assert_eq!(decoded("/1"), "/1");
        assert_eq!(decoded("/50%"), "/50%", "不完整的不动");
        let (c, _dir, st) = setup("protocol-decode");
        assert_eq!(locate_any(&c, &st, "/1").unwrap().mime, "application/pdf");
        // 编过码的知识库图走到知识库那一支（这张库里没有知识库的表：不是把它当附件 id 报 400）
        assert_ne!(locate_any(&c, &st, "/kb-image%2F11").unwrap_err().status, 400);
        assert_ne!(locate_any(&c, &st, "/kb-file%2F2").unwrap_err().status, 400);
    }

    #[test]
    fn reads_encoded_map_image_names_and_nested_resources() {
        let (c, _dir, st) = setup("protocol-map-image");
        let folder = st.root.join("Maps/读书/resources/章一");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("图#1? 草.png"), b"image").unwrap();
        let uri = "/map-image%2F%E8%AF%BB%E4%B9%A6%2F%E7%AB%A0%E4%B8%80%2F%E5%9B%BE%231%3F%20%E8%8D%89.png";
        let image = locate_any(&c, &st, uri).unwrap();
        let path = folder.join("图#1? 草.png");
        std::fs::rename(&path, folder.join("旧.png")).unwrap();
        std::os::unix::fs::symlink(folder.join("旧.png"), &path).unwrap();
        assert_eq!(read(&image, None, false).body, b"image");
        assert_eq!(locate_any(&c, &st, uri).unwrap_err().status, 404);
    }

    #[test]
    fn origins() {
        assert!(allowed_origin("tauri://localhost", false));
        assert!(allowed_origin("http://tauri.localhost", false));
        assert!(!allowed_origin("http://localhost:1430", false));
        assert!(allowed_origin("http://localhost:1430", true));
        assert!(!allowed_origin("https://example.org", true));
    }
}
