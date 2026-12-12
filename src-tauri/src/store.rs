//! 文件的小工具：扩展名。文献原件放在 Studio 的 `Library/`（`originals`），别的原件在 `Sources/`（`sources`）。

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
