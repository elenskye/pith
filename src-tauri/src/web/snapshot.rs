//! 从原件里抽出来的正文（派生的，能从原件重抽）：数据目录的 `cache/text/<sha256 前两位>/<sha256>.txt`，按原件的 SHA-256 存一份。
//! 原件本身在 Studio 的 `Sources/`（`sources`）。

use std::path::{Path, PathBuf};

fn is_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// 一份原件的正文放在哪
pub fn text_file(data: &Path, sha: &str) -> Result<PathBuf, String> {
    if !is_sha(sha) {
        return Err("原件的编号不对".into());
    }
    Ok(data.join("cache").join("text").join(&sha[..2]).join(format!("{sha}.txt")))
}

/// 存正文（同样的原件已经存过就不再写）。先写临时文件再改名
pub fn put_text(data: &Path, sha: &str, text: &str) -> Result<(), String> {
    let path = text_file(data, sha)?;
    if std::fs::metadata(&path).is_ok_and(|m| m.len() == text.len() as u64) {
        return Ok(());
    }
    let dir = path.parent().ok_or("位置不对")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("建不了缓存的文件夹：{e}"))?;
    let tmp = dir.join(format!(".incoming-{}", crate::common::new_uid()?));
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("写不了正文的缓存：{e}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;

    #[test]
    fn texts_are_cached_by_the_original_hash() {
        let dir = temp_dir("text-cache");
        let sha = zotero_import::util::sha256_hex(b"<html>page</html>");
        put_text(&dir, &sha, "page\n").unwrap();
        let at = text_file(&dir, &sha).unwrap();
        assert_eq!(at, dir.join("cache/text").join(&sha[..2]).join(format!("{sha}.txt")));
        assert_eq!(std::fs::read_to_string(&at).unwrap(), "page\n");
        put_text(&dir, &sha, "page\n").unwrap();
        assert_eq!(std::fs::read_dir(at.parent().unwrap()).unwrap().count(), 1);
        assert!(text_file(&dir, "../../etc/passwd").is_err());
    }
}
