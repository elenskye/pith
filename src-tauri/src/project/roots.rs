//! 项目文件夹的规矩：源自 Peck 的 `workspace.rs`，照 Pith 改写（不能互相套着、不能是 `/`、家目录、Pith 的数据目录、
//! `~/Zotero`、别的项目的文件夹；也不能是 `~/Library`（iCloud、网盘同步的文件夹除外）、家目录下以 `.` 开头的文件夹
//! （`.ssh`、`.config` 这些）和它们里面，`~/Documents`、`~/Desktop`、`~/Downloads` 本身）。
//! 路径都先规范化（`normalize`：展开 `~`、跟着符号链接走到真身），再比。
//!
//! Studio（`studio`）里面照 Studio 的规矩：Studio 本身、`Projects/` 本身不行，放原件、模型、命令行工具的
//! `Library/`、`Sources/`、`LLM/`、`CLI/`、`Decks/` 和它们里面不行，别的都可以（开发版、测试的 Studio 在数据目录下：`~/Documents/Sandbox/Pith Dev/Studio/`）。

use std::path::{Component, Path, PathBuf};

/// 规范化：展开 `~`，必须是绝对路径；已经在的部分跟着符号链接走到真身，还不在的部分照写（不认 `.`、`..`）
pub fn normalize(raw: &str, home: &Path) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("要写一个文件夹的路径。".into());
    }
    let p = if raw == "~" {
        home.to_path_buf()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(raw)
    };
    if !p.is_absolute() {
        return Err("要写完整的路径（从 / 或 ~ 开始）。".into());
    }
    let mut existing = p.clone();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    while std::fs::symlink_metadata(&existing).is_err() {
        let name = existing.file_name().ok_or("路径里不能有 . 或 ..。")?.to_os_string();
        rest.push(name);
        existing = existing.parent().ok_or("路径不对。")?.to_path_buf();
    }
    let mut out = existing.canonicalize().map_err(|e| format!("读不了这个路径：{e}"))?;
    for name in rest.iter().rev() {
        if name == "." || name == ".." {
            return Err("路径里不能有 . 或 ..。".into());
        }
        out.push(name);
    }
    if out.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return Err("路径里不能有 . 或 ..。".into());
    }
    Ok(out)
}

/// 解开符号链接的路径（比的时候两边一样规范）：还不存在的部分照原样接在最近一层存在的后面（macOS 的 /var 是 /private/var）
pub(crate) fn real(p: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut cur = p.to_path_buf();
    loop {
        if let Ok(r) = cur.canonicalize() {
            return rest.iter().rev().fold(r, |acc: PathBuf, x| acc.join(x));
        }
        match (cur.file_name().map(|n| n.to_os_string()), cur.parent()) {
            (Some(n), Some(parent)) => {
                rest.push(n);
                cur = parent.to_path_buf();
            }
            _ => return p.to_path_buf(),
        }
    }
}

/// [`off_limits`] 里 Zotero 那一处的名字
pub const ZOTERO: &str = "Zotero 的文献库";

/// 谁都不能碰的地方（规则 4；项目的文件夹、入库都从这一份取）：Zotero、正式版和开发版的数据目录（名字, 真身）。
/// 现在用的数据目录各处另算（开发版的项目默认就建在它下面的 `Studio/`）
pub fn off_limits(home: &Path) -> Vec<(&'static str, PathBuf)> {
    vec![(ZOTERO, real(&home.join("Zotero"))), ("Pith 的数据目录", real(&home.join("Pith"))), ("Pith 开发版的数据目录", real(&crate::paths::dev_data_dir(home)))]
}

/// `path` 在 `folder` 里面（或就是它）：按路径的每一段比
pub fn inside(folder: &Path, path: &Path) -> bool {
    path.starts_with(folder)
}

/// 两边都是真身；遍历不跟软链接。
pub(crate) fn studio_private(studio: &Path, path: &Path) -> bool {
    path.strip_prefix(studio).is_ok_and(|rel| {
        let mut parts = rel.iter();
        parts.next().is_some_and(|first| first.eq_ignore_ascii_case(".pith")
            || (first.eq_ignore_ascii_case("Decks") && parts.any(|part| part.eq_ignore_ascii_case(".pith"))))
    })
}

/// 规矩要用的几个地方
#[derive(Clone, Debug)]
pub struct Fence {
    pub home: PathBuf,
    /// 这个 Pith 的数据目录
    pub data: PathBuf,
    /// Studio（里面可以放项目，`sealed` 除外）
    pub studio: PathBuf,
    /// Studio 里不能当项目的：`Library/`、`Sources/`、`LLM/`、`CLI/`、`Decks/`
    pub sealed: Vec<PathBuf>,
    /// 别的不能碰的：Zotero、正式版和开发版的数据目录（名字, 路径）
    pub off_limits: Vec<(&'static str, PathBuf)>,
}

impl Fence {
    pub fn new(home: &Path, data: &Path, studio: &Path) -> Fence {
        let home = real(home);
        let data = real(data);
        let studio = real(studio);
        Fence {
            sealed: crate::studio::SEALED.iter().map(|d| studio.join(d)).collect(),
            studio,
            off_limits: off_limits(&home),
            home,
            data,
        }
    }

    /// 一个文件夹能不能挂进项目。`taken`：别的项目（和自己别的文件夹）占着的（名字, 路径）
    pub fn check(&self, path: &Path, taken: &[(String, String)]) -> Result<(), String> {
        if path.parent().is_none() {
            return Err("不能把整个磁盘当项目。".into());
        }
        if path == self.home {
            return Err("不能把整个家目录当项目。".into());
        }
        if inside(path, &self.home) {
            return Err("这个文件夹包着家目录，不能当项目。".into());
        }
        self.check_location(path, false)?;
        for (name, other) in taken {
            let other = Path::new(other);
            if other == path {
                return Err(format!("这个文件夹已经是项目「{name}」的了。"));
            }
            if inside(other, path) || inside(path, other) {
                return Err(format!("和项目「{name}」的文件夹套在一起了。"));
            }
        }
        Ok(())
    }
    pub fn check_file(&self, path: &Path) -> Result<(), String> {
        self.check_location(path, true).map_err(|_| "这个位置的文件不能附进对话。".into())
    }

    fn check_location(&self, path: &Path, file: bool) -> Result<(), String> {
        let studio = crate::Studio::new(self.studio.clone());
        if studio_private(&self.studio, path) || (studio.in_decks(path) && !file) {
            return Err("Studio 的 Decks 是受保护目录。".into());
        }
        if let Some(s) = self.sealed.iter().find(|s| inside(s, path) && !(file && s.file_name().is_some_and(|n| n == "Decks"))) {
            let name = s.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return Err(format!("Studio 的 {name} 是受保护目录，不能当项目。"));
        }
        if !file && path == self.studio.join("Projects") {
            return Err("Studio 的 Projects 是放项目的地方：在里面建一个文件夹。".into());
        }
        let in_studio = inside(&self.studio, path) && path != self.studio;
        if !in_studio && (inside(&self.data, path) || (!file && inside(path, &self.data))) {
            return Err("Pith 的数据目录不能当项目，也不能和它套在一起。".into());
        }
        if !file && inside(path, &self.studio) {
            return Err("Studio 和包着它的文件夹不能当项目：在 Studio 里面选一个文件夹。".into());
        }
        if !in_studio && let Ok(rel) = path.strip_prefix(&self.home) {
            let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            let first = parts.first().map(String::as_str).unwrap_or("");
            // 系统和各个 App 放设置、密钥、数据的地方。iCloud 云盘、网盘同步下来的文件夹在 ~/Library 里，那两处里面的可以
            let synced = parts.len() >= 3 && first == "Library" && matches!(parts[1].as_str(), "Mobile Documents" | "CloudStorage");
            if first == "Library" && !synced {
                return Err("~/Library 是系统和各个 App 放数据的地方，不能当项目。".into());
            }
            if first.starts_with('.') {
                return Err(format!("~/{first} 是藏起来的文件夹（放设置、密钥的地方），它和它里面的都不能当项目。"));
            }
            if !file && parts.len() == 1 && matches!(first, "Documents" | "Desktop" | "Downloads") {
                return Err(format!("不能把整个 ~/{first} 当项目：在里面建一个文件夹。"));
            }
        }
        for (what, p) in &self.off_limits {
            // Studio 在开发版的数据目录下
            if in_studio && inside(p, &self.studio) {
                continue;
            }
            if inside(p, path) || (!file && inside(path, p)) {
                return Err(format!("{what}不能当项目，也不能和它套在一起。"));
            }
        }
        Ok(())
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;

    #[test]
    fn normalizes_tilde_symlinks_and_missing_tails() {
        let dir = temp_dir("roots-norm");
        let home = real(&dir);
        std::fs::create_dir_all(home.join("a/b")).unwrap();
        assert_eq!(normalize("~/a/b", &home).unwrap(), home.join("a/b"));
        assert_eq!(normalize("~/a/new/deeper", &home).unwrap(), home.join("a/new/deeper"), "还不在的部分照写");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(home.join("a/b"), home.join("link")).unwrap();
            assert_eq!(normalize(&home.join("link").to_string_lossy(), &home).unwrap(), home.join("a/b"), "符号链接走到真身");
        }
        assert!(normalize("relative/x", &home).is_err());
        assert!(normalize("~/a/new/../x", &home).is_err());
        assert!(normalize("", &home).is_err());
    }

    #[test]
    fn refuses_root_home_data_zotero_and_nesting() {
        let dir = temp_dir("roots-fence");
        let home = real(&dir);
        let data = home.join("Pith Dev");
        std::fs::create_dir_all(&data).unwrap();
        let f = Fence::new(&home, &data, &data.join("Studio"));
        let none: Vec<(String, String)> = vec![];
        assert!(f.check(Path::new("/"), &none).is_err());
        assert!(f.check(&home, &none).is_err());
        assert!(f.check(home.parent().unwrap(), &none).is_err(), "包着家目录");
        assert!(f.check(&data, &none).is_err(), "数据目录本身");
        assert!(f.check(&data.join("backups"), &none).is_err(), "数据目录里面");
        assert!(f.check(&data.join("Studio"), &none).is_err(), "Studio 本身不行");
        assert!(f.check(&data.join("Studio/demo"), &none).is_ok(), "Studio 里面可以");
        assert!(f.check(&data.join("Studio/Projects/demo"), &none).is_ok(), "Studio/Projects 里面可以");
        assert!(f.check(&data.join("Studio/Projects"), &none).is_err(), "Projects 本身不行");
        for sealed in ["Library", "Library/12", "Sources/Web", "LLM", "CLI/codex", "Decks", "decks/稿"] {
            assert!(f.check(&data.join("Studio").join(sealed), &none).unwrap_err().contains("Studio 的"), "{sealed}");
        }
        // 正式版的 Studio 在 ~/Documents 下：同样的规矩
        let official = Fence::new(&home, &home.join("Pith"), &home.join("Documents/Studio"));
        assert!(official.check(&home.join("Documents/Studio/Projects/a"), &none).is_ok());
        assert!(official.check(&home.join("Documents/Studio/Library"), &none).is_err());
        assert!(official.check(&home.join("Documents/Studio"), &none).is_err(), "Studio 本身不行");
        assert!(official.check(&crate::paths::dev_data_dir(&home).join("exports"), &none).is_err(), "开发版的数据目录");
        assert!(official.check(&home.join("Documents"), &none).is_err(), "包着 Studio 的也不行");
        assert!(f.check(&home.join("Zotero"), &none).is_err());
        assert!(f.check(&home.join("Zotero/storage"), &none).is_err());
        assert!(f.check(&home.join("Pith"), &none).is_err(), "正式版的数据目录");
        assert!(f.check(&home.join("Documents/Studio/x"), &none).is_ok());
        let taken = vec![("甲".to_string(), home.join("Documents/Studio/x").to_string_lossy().into_owned())];
        assert!(f.check(&home.join("Documents/Studio/x"), &taken).unwrap_err().contains("「甲」"));
        assert!(f.check(&home.join("Documents/Studio/x/sub"), &taken).is_err(), "套在别的项目里面");
        assert!(f.check(&home.join("Documents/Studio"), &taken).is_err(), "包着别的项目");
        assert!(f.check(&home.join("Documents/Studio/xy"), &taken).is_ok(), "按路径的段比，不按字");
    }

    #[test]
    fn refuses_library_dot_folders_and_the_big_three_themselves() {
        let dir = temp_dir("roots-fence-home");
        let home = real(&dir);
        let data = home.join("Pith Dev");
        std::fs::create_dir_all(&data).unwrap();
        let f = Fence::new(&home, &data, &data.join("Studio"));
        let none: Vec<(String, String)> = vec![];
        for no in ["Library", "Library/Application Support/Some App", "Library/Keychains", "Library/Mobile Documents", "Library/CloudStorage", ".ssh", ".config/gh", ".claude/projects/x", "Documents", "Desktop", "Downloads"] {
            assert!(f.check(&home.join(no), &none).is_err(), "{no}");
        }
        for yes in ["Documents/论文", "Desktop/demo", "Downloads/unpacked", "Library/Mobile Documents/com~apple~CloudDocs/Studio/x", "Library/CloudStorage/Dropbox/x", "code/.hidden-inside-is-fine", "Developer/x"] {
            assert!(f.check(&home.join(yes), &none).is_ok(), "{yes}");
        }
        // 数据目录在藏起来的文件夹里时（没人这么放，但规矩不该自己打架）：Studio 里面照样可以
        let odd = Fence::new(&home, &home.join(".pith-data"), &home.join(".pith-data/Studio"));
        assert!(odd.check(&home.join(".pith-data/Studio/demo"), &none).is_ok());
    }
}
