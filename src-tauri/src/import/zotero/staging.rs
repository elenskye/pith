//! 导入前暂存附件与资源文件。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};
use zotero_import::model::{ItemBase, ZoteroLibrary};
use zotero_import::util;

use crate::common::err;
use crate::originals::{self, Staged};
use crate::store;
use crate::studio::Studio;

/// 复制进 `Library/` 的一份（主文件的临时文件另放在 `Staged` 里；资源文件写库时从 `src` 复制到主文件旁边）
pub(super) struct Copied {
    pub(super) sha256: String,
    pub(super) md5: String,
    pub(super) size: u64,
    pub(super) ext: String,
    pub(super) src: PathBuf,
}

pub(super) type Key = (i64, String);

pub(super) fn key_of(b: &ItemBase) -> Key {
    (b.library_id, b.key.clone())
}

fn known_ext(c: &Connection, sha: &str) -> Result<Option<String>, String> {
    c.query_row("SELECT ext FROM files WHERE sha256 = ?1", [sha], |r| r.get(0))
        .optional()
        .map_err(err)
}

pub(super) fn original_name(path: Option<&str>) -> Option<String> {
    let p = path?;
    let name = p.strip_prefix("storage:").map(String::from).unwrap_or_else(|| {
        let rel = p.strip_prefix("attachments:").unwrap_or(p);
        Path::new(rel)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| rel.to_string())
    });
    Some(name).filter(|n| !n.is_empty())
}

/// 主文件复制进 `Library/` 的临时文件（核对过哈希），快照资源文件先算好哈希。返回 (主文件, 主文件的临时文件, 资源文件)。
#[allow(clippy::type_complexity)]
pub(super) fn stage_files(
    c: &Connection,
    studio: &Studio,
    storage: &Path,
    lib: &ZoteroLibrary,
) -> Result<(HashMap<Key, Copied>, HashMap<Key, Staged>, HashMap<Key, Vec<(String, Copied)>>), String> {
    let mut main = HashMap::new();
    let mut staged = HashMap::new();
    let mut extras: HashMap<Key, Vec<(String, Copied)>> = HashMap::new();
    // 同样的内容一个扩展名：以库里已有的、或这次第一次见到的为准
    let mut seen_ext: HashMap<String, String> = HashMap::new();
    let mut ext_of = |sha: &str, name: Option<&str>, ctype: Option<&str>| -> Result<String, String> {
        let ext = match seen_ext.get(sha).cloned().map(Some).map_or_else(|| known_ext(c, sha), Ok)? {
            Some(e) => e,
            None => store::ext_for(name, ctype),
        };
        seen_ext.insert(sha.to_string(), ext.clone());
        Ok(ext)
    };
    for a in &lib.attachments {
        let Some(f) = a.file.as_ref().filter(|f| f.exists) else { continue };
        let (Some(src), Some(sha)) = (f.resolved_path.as_deref(), f.sha256.as_deref()) else {
            continue;
        };
        let name = original_name(a.path.as_deref());
        let ext = ext_of(sha, name.as_deref(), a.content_type.as_deref())?;
        let st = originals::stage(studio, Path::new(src), sha)?;
        main.insert(key_of(&a.base), Copied { sha256: st.sha256.clone(), md5: st.md5.clone(), size: st.size, ext, src: PathBuf::from(src) });
        staged.insert(key_of(&a.base), st);
        for rel in &a.extra_files {
            let src = storage.join(&a.base.key).join(rel);
            let (sha, md5) = util::hash_file(&src).map_err(|e| format!("读不了附件资源文件 {}：{e}", src.display()))?;
            let size = std::fs::metadata(&src).map_err(|e| format!("读不了附件资源文件 {}：{e}", src.display()))?.len();
            let ext = ext_of(&sha, Some(rel), None)?;
            extras.entry(key_of(&a.base)).or_default().push((rel.clone(), Copied { sha256: sha, md5, size, ext, src }));
        }
    }
    Ok((main, staged, extras))
}
