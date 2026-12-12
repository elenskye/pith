//! 文件的小工具：扩展名、边复制边算哈希。文献原件放在 Studio 的 `Library/`（`originals`）。

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;

/// 扩展名：优先用原文件名的（小写、只留字母数字、最长 10 位），没有就按 MIME 类型猜，再没有用 bin。
pub fn ext_for(name: Option<&str>, content_type: Option<&str>) -> String {
    let from_name = name
        .and_then(|n| Path::new(n).extension())
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| !e.is_empty() && e.len() <= 10 && e.bytes().all(|b| b.is_ascii_alphanumeric()));
    if let Some(e) = from_name {
        return e;
    }
    match content_type.unwrap_or("") {
        "application/pdf" => "pdf",
        "text/html" | "application/xhtml+xml" => "html",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/svg+xml" => "svg",
        "application/epub+zip" => "epub",
        "text/plain" => "txt",
        _ => "bin",
    }
    .to_string()
}

/// 边复制边算 SHA-256 / MD5，返回 (sha256, md5, 大小)。
pub(crate) fn copy_hashing(src: &Path, dst: &Path) -> Result<(String, String, u64), String> {
    let mut input = std::fs::File::open(src).map_err(|e| format!("读不了文件 {}：{e}", src.display()))?;
    let mut out = std::fs::File::create(dst).map_err(|e| format!("无法写入附件目录：{e}"))?;
    let mut sha = Sha256::new();
    let mut md5 = md5::Md5::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut size = 0u64;
    loop {
        let n = input.read(&mut buf).map_err(|e| format!("读文件出错 {}：{e}", src.display()))?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
        md5::Digest::update(&mut md5, &buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| format!("写入附件失败：{e}"))?;
        size += n as u64;
    }
    out.sync_all().map_err(|e| format!("写入附件失败：{e}"))?;
    let hex = zotero_import::util::hex;
    Ok((hex(&sha.finalize()), hex(&md5::Digest::finalize(md5)), size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions() {
        assert_eq!(ext_for(Some("Smith - 2019.PDF"), None), "pdf");
        assert_eq!(ext_for(Some("硕士学位论文.pdf"), Some("application/pdf")), "pdf");
        assert_eq!(ext_for(Some("noext"), Some("text/html")), "html");
        assert_eq!(ext_for(None, Some("image/png")), "png");
        assert_eq!(ext_for(Some("weird.ex t"), None), "bin");
        assert_eq!(ext_for(None, None), "bin");
    }
}
