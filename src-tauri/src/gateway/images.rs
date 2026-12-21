//! 工具结果里的图：PDF 的页图给能看图的模型（Claude、GPT、Gemini；DeepSeek 不给）。
//!
//! - 图存成文件（`数据目录/chat-images/<sha256>.<扩展名>`，同一张只存一份），对话里存的只是 SHA-256 和类型，
//!   数据库不放图。下一回拼对话时按 SHA-256 读回来（`hydrate`）；文件没了就换成一句说明。
//! - 一次请求最多带 `MAX_PER_REQUEST` 张（最近的那几张），更早的换成一句说明：长对话的钱有个顶。
//! - 各家的编码在各自的模块里；`data` 不进 JSON。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Message, Part};

/// 一次请求最多带几张图
pub const MAX_PER_REQUEST: usize = 16;
/// 估计用：一张约 1568 像素长边的页图大约多少 token（各家算法不同，取偏高的）
pub const TOKENS_PER_IMAGE: u64 = 1_600;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    /// image/jpeg、image/png
    pub media_type: String,
    pub sha256: String,
    /// 给模型看的一句：「PDF-12 第 5 页」
    #[serde(default)]
    pub label: String,
    #[serde(skip)]
    pub data: Option<Arc<Vec<u8>>>,
}

impl Image {
    pub fn base64(&self) -> Option<String> {
        self.data.as_deref().map(|d| encode(d))
    }
}

/// 存一张（同样的内容只存一份），交回带数据的 Image
pub fn save(dir: &Path, bytes: Vec<u8>, media_type: &str, label: &str) -> Result<Image, String> {
    let sha = zotero_import::util::hex(&Sha256::digest(&bytes));
    let path = file(dir, &sha, media_type);
    if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("存不了页图：{e}"))?;
        let tmp = path.with_extension(format!("{}.part", crate::common::new_uid()?));
        if let Err(e) = std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, &path)) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("存不了页图：{e}"));
        }
    }
    Ok(Image { media_type: media_type.into(), sha256: sha, label: label.into(), data: Some(Arc::new(bytes)) })
}

/// 删了对话以后（1.2.0 第 7 期）：哪条消息都不再用到的页图删掉。同一张图几段对话共用，按消息里记的 SHA-256 找；
/// 放了不到一小时的不删（正在回答的那一回还没存进消息）。交回删了几张
pub fn sweep(c: &rusqlite::Connection, dir: &Path) -> Result<usize, String> {
    sweep_older(c, dir, std::time::Duration::from_secs(3600))
}

pub(crate) fn sweep_older(c: &rusqlite::Connection, dir: &Path, age: std::time::Duration) -> Result<usize, String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(0) };
    let re = regex::Regex::new(r#""sha256"\s*:\s*"([0-9a-f]{64})""#).map_err(|e| e.to_string())?;
    let mut used = std::collections::HashSet::new();
    let mut st = c.prepare("SELECT body FROM messages WHERE body LIKE '%\"sha256\"%'").map_err(crate::common::err)?;
    let mut rows = st.query([]).map_err(crate::common::err)?;
    while let Some(r) = rows.next().map_err(crate::common::err)? {
        let body: String = r.get(0).map_err(crate::common::err)?;
        used.extend(re.captures_iter(&body).map(|m| m[1].to_string()));
    }
    let now = std::time::SystemTime::now();
    let mut n = 0;
    for e in entries.flatten() {
        let path = e.path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        let partial = path.extension().is_some_and(|e| e == "part");
        let stem = if partial { stem.split('.').next().unwrap_or(stem) } else { stem };
        if stem.len() != 64 || !stem.bytes().all(|b| b.is_ascii_hexdigit()) || (!partial && used.contains(stem)) {
            continue;
        }
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok()).is_some_and(|d| d >= age);
        if old && std::fs::remove_file(&path).is_ok() {
            n += 1;
        }
    }
    Ok(n)
}

pub(crate) fn file(dir: &Path, sha: &str, media_type: &str) -> PathBuf {
    let ext = if media_type == "image/png" { "png" } else { "jpg" };
    dir.join(format!("{sha}.{ext}"))
}

/// 读存下的一张：不是普通文件（链接、文件夹）就当没有
pub(crate) fn read_cached(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let mut f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
    if !f.metadata()?.is_file() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// 拼对话时：把存下的图读回来；读不到的去掉，在结果后面说一声
pub fn hydrate(messages: &mut [Message], dir: &Path) {
    for m in messages {
        for p in &mut m.parts {
            if let Part::Image { image } = p {
                if image.data.is_none() {
                    match read_cached(&file(dir, &image.sha256, &image.media_type)) {
                        Ok(b) => image.data = Some(Arc::new(b)),
                        Err(_) => *p = Part::Text { text: format!("（{}的图片文件不在了，请站主重新拖入。）", image.label) },
                    }
                }
                continue;
            }
            let Part::ToolResult { output, images, .. } = p else { continue };
            let mut lost = Vec::new();
            images.retain_mut(|img| {
                if img.data.is_some() {
                    return true;
                }
                match read_cached(&file(dir, &img.sha256, &img.media_type)) {
                    Ok(b) => {
                        img.data = Some(Arc::new(b));
                        true
                    }
                    Err(_) => {
                        lost.push(img.label.clone());
                        false
                    }
                }
            });
            if !lost.is_empty() {
                output.push_str(&format!("\n（这里原来附了 {} 的页图，文件不在了；要看再调 pdf_render。）", lost.join("、")));
            }
        }
    }
}

/// 一次请求只带最近的 `max` 张，更早的换成一句说明（只改要发的这一份，不改存下的）
pub fn cap(messages: &mut [Message], max: usize) {
    let mut seen = 0;
    for m in messages.iter_mut().rev() {
        for p in m.parts.iter_mut().rev() {
            if let Part::Image { image } = p {
                if seen >= max {
                    *p = Part::Text { text: format!("（{}的图片对话长了没再发，要看请站主重新拖入。）", image.label) };
                }
                seen += 1;
                continue;
            }
            let Part::ToolResult { output, images, .. } = p else { continue };
            if images.is_empty() {
                continue;
            }
            let keep = max.saturating_sub(seen).min(images.len());
            seen += images.len();
            if keep < images.len() {
                let dropped: Vec<String> = images.drain(..images.len() - keep).map(|i| i.label).collect();
                output.push_str(&format!("\n（这里原来附了 {} 的页图，对话长了没再发；要看再调 pdf_render。）", dropped.join("、")));
            }
        }
    }
}

/// 看不了图的模型：图都去掉，说一声
pub fn strip(messages: &mut [Message]) {
    for m in messages {
        for p in &mut m.parts {
            if let Part::Image { image } = p {
                *p = Part::Text { text: format!("（{}有一张这个模型看不了的图。）", image.label) };
                continue;
            }
            let Part::ToolResult { output, images, .. } = p else { continue };
            if images.is_empty() {
                continue;
            }
            let labels: Vec<String> = images.drain(..).map(|i| i.label).collect();
            output.push_str(&format!("\n（这里附了 {} 的页图，这个模型看不了图。）", labels.join("、")));
        }
    }
}

/// 标准 base64（带补齐）
pub fn encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(n: usize) -> Message {
        let images = (0..n).map(|i| Image { media_type: "image/jpeg".into(), sha256: format!("s{i}"), label: format!("第 {i} 页"), data: Some(Arc::new(vec![1, 2, 3])) }).collect();
        Message { role: super::super::Role::User, parts: vec![Part::ToolResult { call_id: "c".into(), output: "字".into(), is_error: false, loaded: Vec::new(), images }] }
    }

    #[test]
    fn deleting_chats_sweeps_page_images_nobody_uses() {
        let c = crate::db::tests::memory_db();
        let dir = std::env::temp_dir().join(format!("pith-chat-images-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let kept = save(&dir, vec![1, 2, 3], "image/jpeg", "第 1 页").unwrap();
        let gone = save(&dir, vec![4, 5, 6], "image/png", "第 2 页").unwrap();
        std::fs::write(dir.join("notes.txt"), "别的文件不动").unwrap();
        c.execute_batch("INSERT INTO conversations (id, uid, title, created_at, updated_at) VALUES (1, 'C1', 'x', 't', 't');").unwrap();
        let body = serde_json::json!({ "parts": [{ "images": [{ "mediaType": "image/jpeg", "sha256": kept.sha256, "label": "第 1 页" }] }] });
        c.execute("INSERT INTO messages (conversation_id, position, author, body, created_at) VALUES (1, 0, 'pith', ?1, 't')", [body.to_string()]).unwrap();
        // 刚存的（正在回答的那一回）不删
        assert_eq!(sweep(&c, &dir).unwrap(), 0);
        assert_eq!(sweep_older(&c, &dir, std::time::Duration::ZERO).unwrap(), 1);
        assert!(file(&dir, &kept.sha256, "image/jpeg").exists(), "消息里用到的留着");
        assert!(!file(&dir, &gone.sha256, "image/png").exists());
        assert!(dir.join("notes.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(encode(b""), "");
        assert_eq!(encode(b"f"), "Zg==");
        assert_eq!(encode(b"fo"), "Zm8=");
        assert_eq!(encode(b"foo"), "Zm9v");
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(encode(&[0xff, 0xfe, 0x00]), "//4A");
    }

    #[test]
    fn requests_keep_only_the_latest_images() {
        let mut ms = vec![result(3), result(2)];
        cap(&mut ms, 4);
        let counts: Vec<usize> = ms.iter().map(|m| match &m.parts[0] { Part::ToolResult { images, .. } => images.len(), _ => 0 }).collect();
        assert_eq!(counts, [2, 2]);
        let Part::ToolResult { output, images, .. } = &ms[0].parts[0] else { panic!() };
        assert!(output.contains("第 0 页") && output.contains("没再发"));
        assert_eq!(images[0].label, "第 1 页", "留下的是最近的");
        strip(&mut ms);
        assert!(ms.iter().all(|m| matches!(&m.parts[0], Part::ToolResult { images, .. } if images.is_empty())));
    }

    #[test]
    fn saved_images_come_back_and_lost_ones_are_said() {
        let dir = std::env::temp_dir().join(format!("pith-images-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let img = save(&dir, vec![9, 8, 7], "image/jpeg", "PDF-1 第 2 页").unwrap();
        let again = save(&dir, vec![9, 8, 7], "image/jpeg", "PDF-1 第 2 页").unwrap();
        assert_eq!(img.sha256, again.sha256);
        let json = serde_json::to_string(&img).unwrap();
        assert!(!json.contains("data"), "图的数据不进 JSON");
        let back: Image = serde_json::from_str(&json).unwrap();
        let gone = Image { sha256: "0".repeat(64), ..back.clone() };
        let mut ms = vec![Message { role: super::super::Role::User, parts: vec![Part::ToolResult { call_id: "c".into(), output: "字".into(), is_error: false, loaded: Vec::new(), images: vec![back, gone] }] }];
        hydrate(&mut ms, &dir);
        let Part::ToolResult { output, images, .. } = &ms[0].parts[0] else { panic!() };
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].data.as_deref(), Some(&vec![9, 8, 7]));
        assert!(output.contains("文件不在了"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
