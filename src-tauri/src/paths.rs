//! 数据目录。正式版用 ~/Pith/；调试构建（tauri dev、cargo test）用 ~/Documents/Sandbox/Pith Dev/，
//! 开发期间绝不碰正式目录。环境变量 PITH_DATA_DIR 可覆盖位置（临时运行、测量）。
//! 3.0.0 起只放库、派生数据、备份、导出和缓存；站主的文件（文献原件等）在 Studio（`studio`）。

use std::path::{Path, PathBuf};

pub const DATA_DIR_ENV: &str = "PITH_DATA_DIR";

/// 文件扩展名的小写形式，缺失或非 UTF-8 时为空
pub fn extension_lowercase(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub fn is_dev() -> bool {
    cfg!(debug_assertions)
}

pub fn data_dir(home: &Path) -> PathBuf {
    if is_dev() { dev_data_dir(home) } else { home.join("Pith") }
}

pub fn dev_data_dir(home: &Path) -> PathBuf {
    home.join("Documents/Sandbox/Pith Dev")
}

/// 开发版不碰正式数据（`CLAUDE.md` 规则 4）：数据目录落在 `~/Pith`、`~/Zotero`、正式 Studio 里的不开。
/// 按路径比，也按真身比（软链接、`/private` 这类）。
pub fn check_root(home: &Path, root: &Path) -> Result<(), String> {
    refuse_sealed(is_dev(), home, root)
}

fn refuse_sealed(dev: bool, home: &Path, root: &Path) -> Result<(), String> {
    if !dev {
        return Ok(());
    }
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let inside = |sealed: PathBuf| root.starts_with(&sealed) || real(root).starts_with(real(&sealed));
    if [home.join("Pith"), home.join("Zotero"), home.join("Documents").join("Studio")].into_iter().any(inside) {
        return Err("开发版不能用正式的数据目录。".into());
    }
    Ok(())
}

/// `home` = 用户主目录。
pub fn resolve_root(home: &Path, env_override: Option<PathBuf>) -> PathBuf {
    env_override.filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| data_dir(home))
}

#[derive(Debug, Clone)]
pub struct DataPaths {
    pub root: PathBuf,
    pub library_db: PathBuf,
    /// 搜索索引：派生数据，可删了重建，不进备份
    pub search_db: PathBuf,
    /// 每份 PDF 每页的字（1.2.0）：派生数据，不进备份，和搜索索引分开（识别很贵，重建索引不删它）
    pub pdf_text_db: PathBuf,
    pub backups: PathBuf,
    pub exports: PathBuf,
    /// 对话里给模型看的页图（1.2.0 第 3 期，`gateway::images`）：按 SHA-256 存一份，不进备份（能从 PDF 重画）
    pub chat_images: PathBuf,
}

impl DataPaths {
    pub fn new(root: PathBuf) -> Self {
        Self {
            library_db: root.join("library.db"),
            search_db: root.join("search.db"),
            pdf_text_db: root.join("pdf-text.db"),
            backups: root.join("backups"),
            exports: root.join("exports"),
            chat_images: root.join("chat-images"),
            root,
        }
    }

    pub fn ensure(&self) -> Result<(), String> {
        for d in [&self.root, &self.backups, &self.exports] {
            std::fs::create_dir_all(d).map_err(|e| format!("无法创建数据目录 {}：{e}", d.display()))?;
        }
        Ok(())
    }
}

/// 测试用：没设位置时的 Studio（`<数据目录>/Studio`）、永久删除放的废纸篓（`<数据目录>/Trash`）
#[cfg(test)]
impl DataPaths {
    pub fn studio(&self) -> crate::studio::Studio {
        crate::studio::Studio::new(self.root.join("Studio"))
    }
    pub fn trash(&self) -> crate::originals::Trash {
        crate::originals::Trash::for_data(&self.root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_builds_use_dev_dir() {
        let home = Path::new("/Users/x");
        assert_eq!(resolve_root(home, None), PathBuf::from("/Users/x/Documents/Sandbox/Pith Dev"));
        assert_eq!(resolve_root(home, Some("/tmp/rl".into())), PathBuf::from("/tmp/rl"));
        assert_eq!(resolve_root(home, Some("".into())), PathBuf::from("/Users/x/Documents/Sandbox/Pith Dev"));
    }

    #[test]
    fn dev_builds_refuse_the_real_data_dirs() {
        let home = Path::new("/Users/x");
        for sealed in ["/Users/x/Pith", "/Users/x/Pith/sub", "/Users/x/Zotero", "/Users/x/Documents/Studio/Projects/a"] {
            assert!(refuse_sealed(true, home, Path::new(sealed)).is_err(), "{sealed}");
            assert!(refuse_sealed(false, home, Path::new(sealed)).is_ok(), "正式版照常用 {sealed}");
        }
        for fine in ["/Users/x/Documents/Sandbox/Pith Dev", "/tmp/rl", "/Users/x/Documents/Sandbox/pith"] {
            assert!(refuse_sealed(true, home, Path::new(fine)).is_ok(), "{fine}");
        }
    }

    #[test]
    fn extensions() {
        for (name, ext) in [("file.PDF", "pdf"), ("a.tar.GZ", "gz"), ("no_ext", ""), (".hidden", ""), ("file.", ""), ("a.b/c", "")] {
            assert_eq!(extension_lowercase(Path::new(name)), ext);
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            assert_eq!(extension_lowercase(Path::new(std::ffi::OsStr::from_bytes(b"a.\xff"))), "");
        }
    }

    #[test]
    fn layout() {
        let p = DataPaths::new("/r".into());
        assert_eq!(p.library_db, PathBuf::from("/r/library.db"));
        assert_eq!(p.search_db, PathBuf::from("/r/search.db"));
        assert_eq!(p.backups, PathBuf::from("/r/backups"));
        assert_eq!(p.exports, PathBuf::from("/r/exports"));
    }
}
