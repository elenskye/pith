//! 整库导出带上数据目录里按内容存的原件（2.0.0 第 9 期，`decisions/0059`）：知识库的本机文件和图、网页快照、
//! 调查和概念研究的来源文件、对话里的图。导出时原样抄进 `data/`（目录结构不变），`data/files.json` 记每份的
//! SHA-256 和大小；导出的自检把它们重算一遍。恢复时放回数据目录：已经有的不换，哈希对不上的不放。
//!
//! 以前的导出没有 `data/`，照样能恢复（只是没有这些文件）。不跟着导出的（派生的、这台机器才有意义的）列在
//! `docs/architecture.md`「整库导出」。

use serde::{Deserialize, Serialize};
use std::path::{Component, Path};

/// 跟着导出的文件夹（相对数据目录）
pub const DIRS: [&str; 5] = ["kb/files", "web", "research/sources", "concept/sources", "chat-images"];
/// 导出里放它们的文件夹
pub const ROOT: &str = "data";
const MANIFEST: &str = "files.json";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Entry {
    /// 相对数据目录，`/` 分隔
    path: String,
    sha256: String,
    size: u64,
}

/// 只认 `DIRS` 里面（比它至少多一层：不能是那个文件夹本身）、不带 `..` 的相对路径（导出文件夹是外来的，别让它写到数据目录以外）
fn safe(rel: &str) -> bool {
    let p = Path::new(rel);
    p.components().all(|c| matches!(c, Component::Normal(_))) && DIRS.iter().any(|d| p.starts_with(d) && p.components().count() > Path::new(d).components().count())
}

fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name();
        // 写到一半的（`.incoming-…`）、系统的（`.DS_Store`）不要
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            walk(&e.path(), base, out);
        } else if t.is_file()
            && let Ok(rel) = e.path().strip_prefix(base)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// 抄进导出文件夹的 `data/`，写清单；交回抄了几份
pub fn export(data: &Path, to: &Path) -> Result<usize, String> {
    let mut rels = Vec::new();
    for d in DIRS {
        walk(&data.join(d), data, &mut rels);
    }
    let root = to.join(ROOT);
    let mut entries = Vec::new();
    for rel in rels {
        let dst = root.join(&rel);
        std::fs::create_dir_all(dst.parent().ok_or("位置不对")?).map_err(|e| format!("无法创建导出文件夹：{e}"))?;
        let (sha256, _, size) = crate::store::copy_hashing(&data.join(&rel), &dst)?;
        entries.push(Entry { path: rel, sha256, size });
    }
    if entries.is_empty() {
        return Ok(0);
    }
    let json = serde_json::to_vec_pretty(&entries).map_err(|e| e.to_string())?;
    std::fs::write(root.join(MANIFEST), json).map_err(|e| format!("写不了清单：{e}"))?;
    Ok(entries.len())
}

fn manifest(export: &Path) -> Result<Vec<Entry>, String> {
    let at = export.join(ROOT).join(MANIFEST);
    if !at.exists() {
        return Ok(vec![]);
    }
    let bytes = std::fs::read(&at).map_err(|e| format!("读不了 {ROOT}/{MANIFEST}：{e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{ROOT}/{MANIFEST} 读不懂：{e}"))
}

fn hash(p: &Path) -> Option<(String, u64)> {
    let meta = std::fs::symlink_metadata(p).ok().filter(|m| m.is_file())?;
    let (sha, _) = zotero_import::util::hash_file(p).ok()?;
    Some((sha, meta.len()))
}

/// 导出的自检：清单里每一份都在、哈希和大小都对
pub fn verify(export: &Path) -> Result<usize, String> {
    let list = manifest(export)?;
    for e in &list {
        if !safe(&e.path) || hash(&export.join(ROOT).join(&e.path)) != Some((e.sha256.clone(), e.size)) {
            return Err(format!("导出自检没通过：{} 对不上，已删除这次导出", e.path));
        }
    }
    Ok(list.len())
}

#[derive(Debug, Default, PartialEq)]
pub struct Restored {
    pub copied: usize,
    /// 导出里坏了、缺了的
    pub bad: usize,
}

/// 从导出放回数据目录：已经有的不换，哈希对不上的不放
pub fn restore(export: &Path, data: &Path) -> Result<Restored, String> {
    let mut r = Restored::default();
    for e in manifest(export)? {
        let dst = data.join(&e.path);
        if !safe(&e.path) {
            r.bad += 1;
            continue;
        }
        if dst.exists() {
            continue;
        }
        let src = export.join(ROOT).join(&e.path);
        if hash(&src) != Some((e.sha256.clone(), e.size)) {
            r.bad += 1;
            continue;
        }
        // 一份放不回去（盘满、那里有个同名的文件夹）不挡别的，记进「坏了的」
        let tmp = dst.with_file_name(format!(".incoming-{}", crate::common::new_uid()?));
        let put = dst.parent().map_or(Err(std::io::ErrorKind::NotFound.into()), std::fs::create_dir_all).and_then(|_| std::fs::copy(&src, &tmp)).and_then(|_| std::fs::rename(&tmp, &dst));
        if put.is_err() {
            let _ = std::fs::remove_file(&tmp);
            r.bad += 1;
            continue;
        }
        r.copied += 1;
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("pith-stores-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    #[test]
    fn files_go_out_with_the_export_and_come_back() {
        let data = tmp("data");
        put(&data, "kb/files/ab/abcd.pdf", "pdf");
        put(&data, "web/cd/cdef.html", "<p>网页</p>");
        put(&data, "research/sources/ef/ef01.html", "来源");
        put(&data, "concept/sources/12/1234.txt", "书");
        put(&data, "chat-images/x.png", "图");
        put(&data, "kb/files/ab/.incoming-x", "写到一半");
        put(&data, "snapshots/p/HEAD", "项目的撤销不跟着走");
        let out = tmp("out");
        assert_eq!(export(&data, &out).unwrap(), 5);
        assert_eq!(verify(&out).unwrap(), 5);
        assert!(!out.join("data/kb/files/ab/.incoming-x").exists());
        assert!(!out.join("data/snapshots").exists());

        let other = tmp("other");
        put(&other, "web/cd/cdef.html", "本来就有的");
        let r = restore(&out, &other).unwrap();
        assert_eq!(r, Restored { copied: 4, bad: 0 });
        assert_eq!(std::fs::read_to_string(other.join("kb/files/ab/abcd.pdf")).unwrap(), "pdf");
        assert_eq!(std::fs::read_to_string(other.join("web/cd/cdef.html")).unwrap(), "本来就有的", "已经有的不换");

        // 导出里的文件被改过：自检不过，恢复时不放
        std::fs::write(out.join("data/chat-images/x.png"), "别的").unwrap();
        assert!(verify(&out).is_err());
        let third = tmp("third");
        assert_eq!(restore(&out, &third).unwrap(), Restored { copied: 4, bad: 1 });
        // 以前没有 data/ 的导出：什么都不放
        assert_eq!(restore(&tmp("old"), &third).unwrap(), Restored::default());
    }

    #[test]
    fn a_crafted_manifest_cannot_write_outside_the_data_folders() {
        for bad in ["../x", "/etc/x", "kb/../../x", "snapshots/x", "kbx/files/a"] {
            assert!(!safe(bad), "{bad}");
        }
        assert!(safe("kb/files/ab/abcd.pdf") && safe("chat-images/a.png"));
        // 正好是那个文件夹本身：不认（不然一个文件会被放成 `chat-images`）
        for whole in ["chat-images", "kb/files", "web", "research/sources"] {
            assert!(!safe(whole), "{whole}");
        }
        let out = tmp("crafted");
        std::fs::create_dir_all(out.join("data")).unwrap();
        std::fs::write(out.join("data/files.json"), r#"[{"path":"../evil","sha256":"00","size":1}]"#).unwrap();
        let data = tmp("crafted-data");
        assert_eq!(restore(&out, &data).unwrap().bad, 1);
        assert!(!data.parent().unwrap().join("evil").exists());
        // 清单写 `chat-images`，文件也在：不放成数据目录里的 `chat-images` 文件
        std::fs::write(out.join("data/chat-images"), "x").unwrap();
        let sha = zotero_import::util::hash_file(&out.join("data/chat-images")).unwrap().0;
        std::fs::write(out.join("data/files.json"), format!(r#"[{{"path":"chat-images","sha256":"{sha}","size":1}}]"#)).unwrap();
        assert_eq!(restore(&out, &data).unwrap(), Restored { copied: 0, bad: 1 });
        assert!(!data.join("chat-images").exists());
    }

    /// 一份放不回去（那里被一个同名的文件夹占着）：不挡别的，算进坏了的
    #[test]
    fn a_file_that_cannot_be_put_back_is_counted_and_the_rest_go_on() {
        let data = tmp("putback-data");
        put(&data, "web/aa/one.html", "一");
        put(&data, "web/bb/two.html", "二");
        let out = tmp("putback-out");
        assert_eq!(export(&data, &out).unwrap(), 2);
        let other = tmp("putback-other");
        std::fs::create_dir_all(other.join("web/aa")).unwrap();
        // 父文件夹的位置是个文件：建不了文件夹
        std::fs::write(other.join("web/bb"), "占着").unwrap();
        let r = restore(&out, &other).unwrap();
        assert_eq!(r, Restored { copied: 1, bad: 1 });
        assert_eq!(std::fs::read_to_string(other.join("web/aa/one.html")).unwrap(), "一");
    }
}
