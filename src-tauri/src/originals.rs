//! 文献原件：Studio 的 `Library/<条目号>/<文件名>`（3.0.0）。没有父条目的附件放 `Library/a<附件 id>/`。
//!
//! - **名字**：条目的主文件（第一个 PDF / EPUB 附件）叫「作者 年份 题名」，别的附件用原文件名（再没有用标题、`附件 <id>`）；
//!   去掉 `/ \ : * ? " < > |` 和控制字符，截到 120 个字符（也不超过 200 字节，macOS 一个文件名最多 255 字节）；同一个文件夹里重名的加 ` 2`、` 3`。
//! - **改题名跟着改名**：现在的文件名还是程序上次起的（`auto_name`）就改成新名字；站主在 Finder 里改过的不动。改不成不报错，下次再试。
//! - **写入后只读**；内容照旧按 SHA-256 记在 `files` 表（去重、`pdf-text.db`、知识库都按它）。同样的内容挂在两个条目上，各自的文件夹里各一份（APFS 上是克隆）。
//! - **认回来**：取路径时 `path` 上没有（或大小不对），先在原来的文件夹里、再在整个 `Library/` 里按大小和 SHA-256 找；
//!   找到就记新位置（名字保留站主的），找不到附件记 `missing`，文件回来以后再访问时变回 `ok`。启动后后台扫一遍（`scan`）。
//! - **删**：永久删除时文件挪进废纸篓（正式版是系统废纸篓，别的是数据目录的 `Trash/`，`Trash`），空了的条目文件夹删掉。
//!
//! 取附件的文件一律经 `file`（`library::attachment_target`、`rl-file://`、阅读器、知识库……），放文件一律经 `stage` + `place`。

use crate::common::{err, new_uid};
use crate::studio::Studio;
use crate::text;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const MAX_CHARS: usize = 120;
const MAX_BYTES: usize = 200;

// ---------------- 名字 ----------------

/// 文件名里不能有的字去掉，连续空白并成一个空格，去掉首尾的空格和句点
pub fn clean(s: &str) -> String {
    let kept: String = s.chars().map(|ch| if ch.is_control() { ' ' } else { ch }).filter(|ch| !matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')).collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches([' ', '.']).to_string()
}

/// 截到 120 个字符、200 字节（截在字符边界）
fn cap(stem: &str) -> String {
    cap_to(stem, MAX_CHARS)
}

/// 截到 `chars` 个字符、200 字节（截在字符边界），去掉尾巴上的空格和句点（`Sources/` 的名字截到 100 个字符）
pub(crate) fn cap_to(stem: &str, chars: usize) -> String {
    let mut out = String::new();
    for ch in stem.chars().take(chars) {
        if out.len() + ch.len_utf8() > MAX_BYTES {
            break;
        }
        out.push(ch);
    }
    out.trim_end_matches([' ', '.']).to_string()
}

/// 作者那一段：一位写姓，两位 `A & B`，三位以上 `A et al.`
fn author_label(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [a] => Some(a.clone()),
        [a, b] => Some(format!("{a} & {b}")),
        [a, ..] => Some(format!("{a} et al.")),
    }
}

/// 主文件的主干「作者 年份 题名」；三样都没有交回 None
pub fn main_stem(names: &[String], year: Option<i64>, title: Option<&str>) -> Option<String> {
    let mut parts = Vec::new();
    parts.extend(author_label(names));
    parts.extend(year.filter(|y| (1000..=9999).contains(y)).map(|y| y.to_string()));
    parts.extend(title.map(str::to_string));
    let s = cap(&clean(&parts.join(" ")));
    (!s.is_empty()).then_some(s)
}

/// 原文件名、标题的主干：扩展名和这份文件的一样就去掉
fn stem_of(name: &str, ext: &str) -> String {
    let p = Path::new(name);
    let base = match (p.file_stem(), p.extension()) {
        (Some(stem), Some(e)) if e.to_string_lossy().eq_ignore_ascii_case(ext) => stem.to_string_lossy().into_owned(),
        _ => name.to_string(),
    };
    cap(&clean(&base))
}

/// 一个附件的文件夹（相对 Studio）
pub fn folder(item: Option<i64>, att: i64) -> String {
    match item {
        Some(i) => format!("Library/{i}"),
        None => format!("Library/a{att}"),
    }
}

/// 程序建的条目文件夹：`Library/<数字>` 或 `Library/a<数字>`
fn program_folder(rel: &str) -> bool {
    let Some(name) = rel.strip_prefix("Library/") else { return false };
    let digits = name.strip_prefix('a').unwrap_or(name);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

#[derive(Debug, Clone)]
struct Row {
    item_id: Option<i64>,
    sha256: Option<String>,
    ext: Option<String>,
    size: Option<u64>,
    path: Option<String>,
    auto_name: Option<String>,
    original_name: Option<String>,
    title: Option<String>,
    status: String,
}

fn row(c: &Connection, id: i64) -> Result<Option<Row>, String> {
    c.query_row(
        "SELECT a.item_id, a.sha256, f.ext, f.size, a.path, a.auto_name, a.original_name, a.title, a.status
           FROM attachments a LEFT JOIN files f ON f.sha256 = a.sha256 WHERE a.id = ?1",
        [id],
        |r| {
            Ok(Row {
                item_id: r.get(0)?,
                sha256: r.get(1)?,
                ext: r.get(2)?,
                size: r.get::<_, Option<i64>>(3)?.map(|s| s as u64),
                path: r.get(4)?,
                auto_name: r.get(5)?,
                original_name: r.get(6)?,
                title: r.get(7)?,
                status: r.get(8)?,
            })
        },
    )
    .optional()
    .map_err(err)
}

/// 这个附件是条目的主文件：条目下第一个（id 最小的）有文件的 PDF / EPUB
fn is_main(c: &Connection, id: i64, r: &Row) -> Result<bool, String> {
    let Some(item) = r.item_id else { return Ok(false) };
    let first: Option<i64> = c
        .query_row(
            "SELECT MIN(a.id) FROM attachments a JOIN files f ON f.sha256 = a.sha256 WHERE a.item_id = ?1 AND f.ext IN ('pdf', 'epub')",
            [item],
            |r| r.get(0),
        )
        .map_err(err)?;
    Ok(first == Some(id))
}

/// 作者的姓（单栏的用整个名字）：先看著者，没有著者看编者
fn authors(c: &Connection, item: i64) -> Result<Vec<String>, String> {
    let mut st = c
        .prepare("SELECT role, COALESCE(NULLIF(TRIM(family), ''), NULLIF(TRIM(literal), ''), NULLIF(TRIM(given), '')) FROM creators WHERE item_id = ?1 ORDER BY position")
        .map_err(err)?;
    let all: Vec<(String, Option<String>)> = st.query_map([item], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    let of = |role: &str| -> Vec<String> { all.iter().filter(|(r, _)| r == role).filter_map(|(_, n)| n.as_deref().map(clean)).filter(|n| !n.is_empty()).collect() };
    let names = of("author");
    Ok(if names.is_empty() { of("editor") } else { names })
}

/// 这个附件现在该叫的名字（不管重名）：（主干, 扩展名）
fn desired(c: &Connection, id: i64, r: &Row) -> Result<(String, String), String> {
    let ext = r.ext.clone().unwrap_or_else(|| "bin".into());
    let from = |s: &Option<String>| s.as_deref().map(|n| stem_of(n, &ext)).filter(|n| !n.is_empty());
    let stem = if is_main(c, id, r)? {
        let item = r.item_id.unwrap_or_default();
        let (year, title): (Option<i64>, Option<String>) = c.query_row("SELECT year, title FROM items WHERE id = ?1", [item], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        main_stem(&authors(c, item)?, year, title.as_deref()).or_else(|| from(&r.original_name))
    } else {
        from(&r.original_name).or_else(|| from(&r.title))
    };
    Ok((stem.unwrap_or_else(|| format!("附件 {id}")), ext))
}

#[cfg(unix)]
fn same_file(a: &std::fs::Metadata, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(b).is_ok_and(|m| m.dev() == a.dev() && m.ino() == a.ino())
}

#[cfg(not(unix))]
fn same_file(_a: &std::fs::Metadata, _b: &Path) -> bool {
    false
}

/// 文件夹里不重名的名字：`主干.扩展名`、`主干 2.扩展名`……；`current`（要改名的那份自己）占着的不算重名
pub(crate) fn unique(dir: &Path, stem: &str, ext: &str, current: Option<&Path>) -> String {
    let dot = if ext.is_empty() { String::new() } else { format!(".{ext}") };
    for n in 1u32.. {
        let name = if n == 1 { format!("{stem}{dot}") } else { format!("{stem} {n}{dot}") };
        match std::fs::symlink_metadata(dir.join(&name)) {
            Err(_) => return name,
            Ok(m) if current.is_some_and(|cur| same_file(&m, cur)) => return name,
            Ok(_) => {}
        }
    }
    unreachable!()
}

pub(crate) fn split_name(name: &str) -> (String, String) {
    let p = Path::new(name);
    match (p.file_stem(), p.extension()) {
        (Some(s), Some(e)) => (s.to_string_lossy().into_owned(), e.to_string_lossy().into_owned()),
        _ => (name.to_string(), String::new()),
    }
}

// ---------------- 放文件 ----------------

pub(crate) fn set_read_only(p: &Path, on: bool) {
    if let Ok(meta) = std::fs::metadata(p) {
        let mut perm = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(on);
        let _ = std::fs::set_permissions(p, perm);
    }
}

pub(crate) fn remove_read_only(p: &Path) -> bool {
    set_read_only(p, false);
    std::fs::remove_file(p).is_ok()
}

/// `dir` 空了（只剩 Finder 的 `.DS_Store` 也算）就删掉，往上直到 `stop`（不含）
pub(crate) fn remove_empty(dir: &Path, stop: &Path) {
    let mut d = dir.to_path_buf();
    // 每一级都须是实际文件夹：链到别处的不删也不清 .DS_Store
    while d != stop && d.starts_with(stop) && crate::studio::real_chain(stop, &d) {
        let Ok(rd) = std::fs::read_dir(&d) else { return };
        let names: Vec<_> = rd.flatten().map(|e| e.file_name()).collect();
        if names.iter().any(|n| n != ".DS_Store") {
            return;
        }
        let _ = std::fs::remove_file(d.join(".DS_Store"));
        if std::fs::remove_dir(&d).is_err() {
            return;
        }
        let Some(p) = d.parent() else { return };
        d = p.to_path_buf();
    }
}

/// `Library/` 须是 Studio 里的实际文件夹（不是软链接）：原件都在 Studio 里，备份、整库导出才不漏
fn real_library(studio: &Studio) -> Result<(), String> {
    crate::studio::real_dirs(&studio.root, "Library").map(drop)
}

/// 附件的条目文件夹 `Library/<条目号>`：`Library` 和它都须是实际文件夹，没有就建
fn item_dir(studio: &Studio, folder: &str) -> Result<PathBuf, String> {
    studio.abs(folder).filter(|d| d.parent() == Some(studio.library().as_path())).ok_or("附件的位置不对")?;
    crate::studio::real_dirs(&studio.root, folder)
}

/// `p` 所在的文件夹从 `Library` 起逐级都是实际文件夹：写、改名、挪走 `p` 之前查
fn in_real_library(studio: &Studio, p: &Path) -> bool {
    p.parent().is_some_and(|d| crate::studio::real_chain(&studio.library(), d))
}

/// 复制进 `Library/` 的临时文件，核对过哈希、设了只读，等 `place` 起名字放好。没放就丢掉（Drop 时删）
pub struct Staged {
    pub sha256: String,
    pub md5: String,
    pub size: u64,
    tmp: PathBuf,
}

impl Drop for Staged {
    fn drop(&mut self) {
        if std::fs::symlink_metadata(&self.tmp).is_ok() {
            remove_read_only(&self.tmp);
        }
    }
}

/// 把 `src` 复制进 `Library/` 的临时文件（APFS 上是克隆；不行就普通复制），核对 SHA-256（与 `expected_sha256` 不符就放弃：文件在读取后被改过）
pub fn stage(studio: &Studio, src: &Path, expected_sha256: &str) -> Result<Staged, String> {
    let lib = studio.library();
    real_library(studio)?;
    let mut staged = Staged { sha256: expected_sha256.into(), md5: String::new(), size: 0, tmp: lib.join(format!(".incoming-{}", new_uid()?)) };
    // std::fs::copy 在 macOS 上先试 clonefile
    std::fs::copy(src, &staged.tmp).map_err(|e| format!("复制不了文件 {}：{e}", src.display()))?;
    let (sha, md5) = zotero_import::util::hash_file(&staged.tmp).map_err(|e| format!("读不了复制好的文件：{e}"))?;
    if sha != expected_sha256 {
        return Err(format!("文件在读取之后被改动过，已放弃复制：{}", src.display()));
    }
    staged.size = std::fs::metadata(&staged.tmp).map_err(|e| e.to_string())?.len();
    staged.md5 = md5;
    set_read_only(&staged.tmp, true);
    Ok(staged)
}

/// 放好的文件。事务没成时 `undo` 删掉
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub abs: PathBuf,
    pub rel: String,
}

impl Placed {
    pub fn undo(&self, studio: &Studio) {
        if !in_real_library(studio, &self.abs) {
            return;
        }
        remove_read_only(&self.abs);
        if let Some(d) = self.abs.parent() {
            remove_empty(d, &studio.library());
        }
    }
}

/// 临时文件放到附件的位置、起名字，记进 `attachments.path`、`auto_name`。附件的行（和 `files` 的行）要先写好
pub fn place(c: &Connection, studio: &Studio, att: i64, mut staged: Staged) -> Result<Placed, String> {
    let r = row(c, att)?.ok_or("找不到这个附件")?;
    let folder = folder(r.item_id, att);
    let dir = item_dir(studio, &folder)?;
    let (stem, ext) = desired(c, att, &r)?;
    let name = unique(&dir, &stem, &ext, None);
    let abs = dir.join(&name);
    // 起名字要查库、列文件夹：动手前再核一次
    if !in_real_library(studio, &abs) {
        return Err("附件的文件夹须是实际文件夹。".into());
    }
    std::fs::rename(&staged.tmp, &abs).map_err(|e| format!("放不进 Studio：{e}"))?;
    staged.tmp = PathBuf::new();
    let placed = Placed { abs, rel: format!("{folder}/{name}") };
    if let Err(e) = c.execute(&format!("UPDATE attachments SET path = ?1, auto_name = ?2, {BACK} WHERE id = ?4"), params![placed.rel, name, text::now_iso(), att]) {
        placed.undo(studio);
        return Err(err(e));
    }
    Ok(placed)
}

/// 附件旁边的资源文件（Zotero 网页快照的图、样式）：放在主文件所在的文件夹里、照相对路径；已经有了不换。交回新放的
pub fn place_beside(main: &Path, rel: &str, src: &Path, sha: &str) -> Result<Option<PathBuf>, String> {
    let ok = Path::new(rel).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    let Some(dir) = main.parent().filter(|_| ok && !rel.is_empty()) else { return Ok(None) };
    // 主文件所在的条目文件夹和资源的各级子文件夹（`images/` 之类）都须是实际文件夹，没有的逐级建
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("条目文件夹须是实际文件夹。".into());
    }
    let sub = Path::new(rel).parent().and_then(Path::to_str).unwrap_or("");
    crate::studio::real_dirs(dir, sub).map_err(|e| format!("复制不了附件的资源文件 {rel}：{e}"))?;
    let dst = dir.join(rel);
    if std::fs::symlink_metadata(&dst).is_ok() {
        return Ok(None);
    }
    let tmp = dst.with_file_name(format!(".incoming-{}", new_uid()?));
    let done = std::fs::copy(src, &tmp).map_err(|e| e.to_string()).and_then(|_| {
        let (got, _) = zotero_import::util::hash_file(&tmp).map_err(|e| e.to_string())?;
        if got != sha {
            return Err("资源文件在读取之后被改动过".to_string());
        }
        set_read_only(&tmp, true);
        std::fs::rename(&tmp, &dst).map_err(|e| e.to_string())
    });
    if let Err(e) = done {
        remove_read_only(&tmp);
        return Err(format!("复制不了附件的资源文件 {rel}：{e}"));
    }
    Ok(Some(dst))
}

/// 撤掉这次新放的文件（导入失败回滚时用），连同空了的条目文件夹
pub fn undo_all(studio: &Studio, placed: &[PathBuf]) {
    let lib = studio.library();
    for p in placed.iter().filter(|p| p.starts_with(&lib) && in_real_library(studio, p)) {
        remove_read_only(p);
        if let Some(d) = p.parent() {
            remove_empty(d, &lib);
        }
    }
}

// ---------------- 取文件、认回来 ----------------

pub(crate) fn fits(p: &Path, size: Option<u64>) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && size.is_none_or(|s| m.len() == s))
}

fn hidden(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().starts_with('.')
}

/// 一个文件夹（`Library/`、`Sources/`）里全部的文件（藏起来的、写到一半的不要；不跟着符号链接走）
pub(crate) fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if hidden(&e.file_name()) {
            continue;
        }
        match e.file_type() {
            Ok(t) if t.is_dir() => walk(&e.path(), out),
            Ok(t) if t.is_file() => out.push(e.path()),
            _ => {}
        }
    }
}

pub(crate) fn hash_is(p: &Path, sha: &str) -> bool {
    zotero_import::util::hash_file(p).is_ok_and(|(h, _)| h == sha)
}

/// 按内容找一份：先在 `hint` 文件夹里，再在整个 `Library/` 里；先比大小，大小对的才算哈希。别的附件记着的（`taken`）不认
pub fn find(studio: &Studio, hint: Option<&Path>, sha: &str, size: u64, taken: &HashSet<PathBuf>) -> Option<PathBuf> {
    find_in(&studio.library(), hint, sha, Some(size), taken)
}

/// 同 `find`，在 `base` 里找（`Library/`、`Sources/`）。不知道大小的（老的行）每份都算哈希
pub(crate) fn find_in(base: &Path, hint: Option<&Path>, sha: &str, size: Option<u64>, taken: &HashSet<PathBuf>) -> Option<PathBuf> {
    let lib = base.to_path_buf();
    let ok = |p: &Path| !taken.contains(p) && fits(p, size) && hash_is(p, sha);
    if let Some(h) = hint.filter(|h| h.starts_with(&lib))
        && let Ok(rd) = std::fs::read_dir(h)
    {
        for e in rd.flatten() {
            if !hidden(&e.file_name()) && e.file_type().is_ok_and(|t| t.is_file()) && ok(&e.path()) {
                return Some(e.path());
            }
        }
    }
    let mut all = Vec::new();
    walk(&lib, &mut all);
    all.into_iter().find(|p| hint.is_none_or(|h| p.parent() != Some(h)) && ok(p))
}

/// 别的附件记着的文件（同样内容的，认回来时不能抢）
fn taken_by_others(c: &Connection, studio: &Studio, id: i64, sha: &str) -> Result<HashSet<PathBuf>, String> {
    let mut st = c.prepare("SELECT path FROM attachments WHERE sha256 = ?1 AND id <> ?2 AND path IS NOT NULL").map_err(err)?;
    let rows: Vec<String> = st.query_map(params![sha, id], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    Ok(rows.iter().filter_map(|r| studio.abs(r)).collect())
}

/// 找回来了：原来缺着的才算更新（`?3` 是现在）；原件丢了、回来了都记更新时间，`pith_library_list` 按它增量列
const BACK: &str = "updated_at = CASE WHEN status = 'ok' THEN updated_at ELSE ?3 END, status = 'ok'";

/// 附件的文件在哪：在记着的位置就交回；不在就按内容在 `Library/` 里找（找到记新位置），找不到记缺失。
/// 没有文件的附件（网址、导入时就缺的）交回 None
pub fn file(c: &Connection, studio: &Studio, id: i64) -> Result<Option<PathBuf>, String> {
    let r = row(c, id)?.ok_or("找不到这个附件")?;
    let Some(rel) = r.path.as_deref() else { return Ok(None) };
    let at = studio.abs(rel);
    if let Some(p) = at.as_ref().filter(|p| fits(p, r.size)) {
        if r.status != "ok" {
            c.execute("UPDATE attachments SET status = 'ok', updated_at = ?2 WHERE id = ?1", params![id, text::now_iso()]).map_err(err)?;
        }
        return Ok(Some(p.clone()));
    }
    if let (Some(sha), Some(size)) = (r.sha256.as_deref(), r.size) {
        let taken = taken_by_others(c, studio, id, sha)?;
        let hint = at.as_ref().and_then(|p| p.parent().map(Path::to_path_buf));
        if let Some(found) = find(studio, hint.as_deref(), sha, size, &taken)
            && let Some(new_rel) = studio.rel(&found)
        {
            c.execute(&format!("UPDATE attachments SET path = ?1, {BACK} WHERE id = ?2"), params![new_rel, id, text::now_iso()]).map_err(err)?;
            return Ok(Some(found));
        }
    }
    if r.status != "missing" {
        c.execute("UPDATE attachments SET status = 'missing', updated_at = ?2 WHERE id = ?1", params![id, text::now_iso()]).map_err(err)?;
    }
    Ok(None)
}

/// 找不到文件时给站主看的那句
pub const MISSING: &str = "Studio 的 Library 里找不到这个附件的文件（可能被挪出去或删了）";

// ---------------- 改题名跟着改名 ----------------

/// 这几条条目的原件照现在的作者、年份、题名改名（只改程序起的名字），被并进别的条目的挪进它的文件夹。尽力而为
pub fn sync(c: &Connection, studio: &Studio, items: &[i64]) {
    for &item in items {
        let ids: Result<Vec<i64>, String> = c
            .prepare("SELECT id FROM attachments WHERE item_id = ?1 AND path IS NOT NULL ORDER BY id")
            .and_then(|mut st| st.query_map([item], |r| r.get(0))?.collect())
            .map_err(err);
        for id in ids.unwrap_or_default() {
            if let Err(e) = sync_one(c, studio, id) {
                eprintln!("原件没改成名字：{e}");
            }
        }
    }
}

/// 一个附件：文件在记着的位置才动（不在的等下次访问时认回来）。交回改没改
pub fn sync_one(c: &Connection, studio: &Studio, id: i64) -> Result<bool, String> {
    let Some(r) = row(c, id)? else { return Ok(false) };
    let Some(abs) = r.path.as_deref().and_then(|p| studio.abs(p)).filter(|p| fits(p, r.size)) else { return Ok(false) };
    let (Some(cur_dir), Some(cur_name)) = (abs.parent(), abs.file_name().map(|n| n.to_string_lossy().into_owned())) else { return Ok(false) };
    let want_folder = folder(r.item_id, id);
    let cur_folder = studio.rel(cur_dir).unwrap_or_default();
    let move_dir = program_folder(&cur_folder) && cur_folder != want_folder;
    let ours = r.auto_name.as_deref() == Some(cur_name.as_str());
    if (!ours && !move_dir) || !in_real_library(studio, &abs) {
        return Ok(false);
    }
    let dir = if move_dir {
        // 条目文件夹不是实际文件夹（软链接）就不挪，下次再试
        match item_dir(studio, &want_folder) {
            Ok(dir) => dir,
            Err(_) => return Ok(false),
        }
    } else {
        cur_dir.to_path_buf()
    };
    let (stem, ext) = if ours { desired(c, id, &r)? } else { split_name(&cur_name) };
    let name = unique(&dir, &stem, &ext, Some(&abs));
    let target = dir.join(&name);
    if target == abs {
        return Ok(false);
    }
    // 起名字要查库、列文件夹：动手前原位置、新位置都再核一次（条目文件夹换成软链接的不动）
    if !in_real_library(studio, &abs) || !in_real_library(studio, &target) {
        return Ok(false);
    }
    // 改不成（文件被占着、权限）：不报错，下次再试
    if std::fs::rename(&abs, &target).is_err() {
        return Ok(false);
    }
    let rel = studio.rel(&target).ok_or("附件的位置不对")?;
    let auto = if ours { Some(name) } else { r.auto_name.clone() };
    if let Err(e) = c.execute("UPDATE attachments SET path = ?1, auto_name = ?2 WHERE id = ?3", params![rel, auto, id]) {
        let _ = std::fs::rename(&target, &abs);
        return Err(err(e));
    }
    if move_dir {
        remove_empty(cur_dir, &studio.library());
    }
    Ok(true)
}

/// 改过的文档里涉及的条目（条目本身、附件所属的条目），交给 `sync`
pub fn items_of(c: &Connection, refs: &[crate::search::DocRef]) -> Vec<i64> {
    use crate::search::DocKind;
    let mut out: Vec<i64> = Vec::new();
    for r in refs {
        let item = match r.kind {
            DocKind::Item => Some(r.id),
            DocKind::Attachment => c.query_row("SELECT item_id FROM attachments WHERE id = ?1", [r.id], |x| x.get(0)).ok().flatten(),
            DocKind::Note => None,
        };
        if let Some(i) = item
            && !out.contains(&i)
        {
            out.push(i);
        }
    }
    out
}

// ---------------- 删 ----------------

/// 永久删除的文件放哪：正式版放系统废纸篓（能在 Finder 里找回）；调试构建、测试、换了数据目录的放数据目录的 `Trash/`
#[derive(Debug, Clone, PartialEq)]
pub enum Trash {
    System,
    Folder(PathBuf),
}

impl Trash {
    pub fn for_data(data: &Path) -> Trash {
        if crate::studio::official(data) { Trash::System } else { Trash::Folder(data.join("Trash")) }
    }

    pub fn put(&self, p: &Path) -> Result<(), String> {
        match self {
            Trash::System => system_trash(p),
            Trash::Folder(dir) => {
                std::fs::create_dir_all(dir).map_err(|e| format!("建不了废纸篓：{e}"))?;
                let (stem, ext) = split_name(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                let target = dir.join(unique(dir, &stem, &ext, None));
                if std::fs::rename(p, &target).is_ok() {
                    return Ok(());
                }
                std::fs::copy(p, &target).map_err(|e| format!("放不进废纸篓：{e}"))?;
                remove_read_only(p);
                Ok(())
            }
        }
    }
}

/// 系统废纸篓（`NSFileManager trashItemAtURL`）。只有正式的发布构建有：调试构建、测试里永远不往系统废纸篓里放
#[cfg(all(target_os = "macos", not(debug_assertions)))]
fn system_trash(p: &Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()));
    NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).map_err(|e| format!("放不进废纸篓：{}", e.localizedDescription()))
}

#[cfg(not(all(target_os = "macos", not(debug_assertions))))]
fn system_trash(_p: &Path) -> Result<(), String> {
    Err("这个版本不往系统废纸篓里放".into())
}

/// 删之前记下的一个附件的文件
#[derive(Debug, Clone)]
pub struct Owned {
    id: i64,
    path: String,
    sha256: Option<String>,
    size: Option<u64>,
    /// 旁边的资源文件（相对主文件所在的文件夹）
    extras: Vec<String>,
}

/// 库里全部记着文件的附件（永久删除前取一次，删完比对哪些没了）
pub fn owned(c: &Connection) -> Result<Vec<Owned>, String> {
    let mut st = c
        .prepare("SELECT a.id, a.path, a.sha256, f.size, a.source_meta FROM attachments a LEFT JOIN files f ON f.sha256 = a.sha256 WHERE a.path IS NOT NULL")
        .map_err(err)?;
    st.query_map([], |r| {
        let meta: Option<String> = r.get(4)?;
        let extras = meta
            .and_then(|m| serde_json::from_str::<serde_json::Value>(&m).ok())
            .and_then(|m| m.get("extraFiles").and_then(|e| e.as_array()).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|e| e.get(0).and_then(|v| v.as_str()).map(str::to_string))
            .collect();
        Ok(Owned { id: r.get(0)?, path: r.get(1)?, sha256: r.get(2)?, size: r.get::<_, Option<i64>>(3)?.map(|s| s as u64), extras })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

/// 删完（事务提交以后）：`before` 里库里已经没了的附件，它们的文件挪进废纸篓，空了的条目文件夹删掉。交回挪了几份。
/// 别的附件还记着的文件不动
pub fn trash_gone(c: &Connection, studio: &Studio, trash: &Trash, before: &[Owned]) -> usize {
    let after: HashMap<i64, String> = owned(c).unwrap_or_default().into_iter().map(|o| (o.id, o.path)).collect();
    let taken: HashSet<PathBuf> = after.values().filter_map(|p| studio.abs(p)).collect();
    let lib = studio.library();
    let mut moved = 0;
    for o in before.iter().filter(|o| !after.contains_key(&o.id)) {
        let at = studio.abs(&o.path);
        let main = match at.clone().filter(|p| fits(p, o.size)) {
            Some(p) => Some(p),
            None => match (o.sha256.as_deref(), o.size) {
                (Some(sha), Some(size)) => find(studio, at.as_ref().and_then(|p| p.parent()), sha, size, &taken),
                _ => None,
            },
        };
        let Some(main) = main.filter(|p| !taken.contains(p) && in_real_library(studio, p)) else { continue };
        let dir = main.parent().map(Path::to_path_buf);
        match trash.put(&main) {
            Ok(()) => moved += 1,
            Err(e) => eprintln!("{e}"),
        }
        if let Some(dir) = dir {
            for rel in &o.extras {
                let ok = Path::new(rel).components().all(|c| matches!(c, std::path::Component::Normal(_)));
                let p = dir.join(rel);
                if ok && !taken.contains(&p) && in_real_library(studio, &p) && p.symlink_metadata().is_ok_and(|m| m.is_file())
                    && let Err(e) = trash.put(&p)
                {
                    eprintln!("{e}");
                }
                if let Some(d) = p.parent() {
                    remove_empty(d, &dir);
                }
            }
            remove_empty(&dir, &lib);
        }
    }
    moved
}

// ---------------- 启动后扫一遍 ----------------

#[derive(Debug, Default, PartialEq)]
pub struct Scanned {
    /// 挪了位置、认回来的
    pub found: usize,
    /// 找不到、记成缺失的
    pub missing: usize,
    /// 文件回来了、变回正常的
    pub back: usize,
    /// 照题名改了名的
    pub renamed: usize,
}

/// 全部附件过一遍：先 `stat`，不在的才去找（整个 `Library/` 只走一遍，按大小分好）；再照题名改名。
/// 找、算哈希不占库锁；写库时核对行还是读的时候那样（中间被改过、库被换掉的不写）
pub fn scan(db: &impl crate::kb::Db, data: &Path) -> Result<Scanned, String> {
    type Rec = (i64, String, Option<String>, Option<u64>, String);
    let (studio, rows): (Studio, Vec<Rec>) = db.with(|c| {
        let mut st = c.prepare("SELECT a.id, a.path, a.sha256, f.size, a.status FROM attachments a LEFT JOIN files f ON f.sha256 = a.sha256 WHERE a.path IS NOT NULL").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, Option<i64>>(3)?.map(|s| s as u64), r.get(4)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
        Ok((crate::studio::resolve(c, data), rows))
    })?;
    let mut out = Scanned::default();
    let mut taken: HashSet<PathBuf> = HashSet::new();
    let (mut back, mut lost) = (Vec::new(), Vec::new());
    for r in &rows {
        match studio.abs(&r.1).filter(|p| fits(p, r.3)) {
            Some(p) => {
                taken.insert(p);
                if r.4 != "ok" {
                    back.push(r);
                }
            }
            None => lost.push(r),
        }
    }
    let mut moves: Vec<(&Rec, Option<String>)> = Vec::new();
    if !lost.is_empty() {
        let mut all = Vec::new();
        walk(&studio.library(), &mut all);
        let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        for p in all.into_iter().filter(|p| !taken.contains(p)) {
            if let Ok(m) = std::fs::metadata(&p) {
                by_size.entry(m.len()).or_default().push(p);
            }
        }
        for r in lost {
            let hit = match (r.2.as_deref(), r.3) {
                (Some(sha), Some(size)) => by_size.get(&size).and_then(|v| v.iter().find(|p| !taken.contains(*p) && hash_is(p, sha)).cloned()),
                _ => None,
            };
            let rel = hit.as_ref().and_then(|p| studio.rel(p));
            if let Some(p) = hit.filter(|_| rel.is_some()) {
                taken.insert(p);
            }
            moves.push((r, rel));
        }
    }
    db.with(|c| {
        let now = text::now_iso();
        for r in &back {
            out.back += c.execute(&format!("UPDATE attachments SET {BACK} WHERE id = ?1 AND path = ?2"), params![r.0, r.1, now]).map_err(err)?;
        }
        for (r, rel) in &moves {
            match rel {
                Some(rel) => out.found += c.execute(&format!("UPDATE attachments SET path = ?4, {BACK} WHERE id = ?1 AND path = ?2"), params![r.0, r.1, now, rel]).map_err(err)?,
                None => out.missing += c.execute("UPDATE attachments SET status = 'missing', updated_at = ?3 WHERE id = ?1 AND path = ?2 AND status <> 'missing'", params![r.0, r.1, now]).map_err(err)?,
            }
        }
        Ok(())
    })?;
    let items: Vec<i64> = db.with(|c| {
        let mut st = c.prepare("SELECT DISTINCT item_id FROM attachments WHERE item_id IS NOT NULL AND path IS NOT NULL ORDER BY item_id").map_err(err)?;
        st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
    })?;
    // 一次 100 条，中间放开库锁
    for chunk in items.chunks(100) {
        out.renamed += db.with(|c| {
            let mut n = 0;
            for &item in chunk {
                let ids: Vec<i64> = c.prepare("SELECT id FROM attachments WHERE item_id = ?1 AND path IS NOT NULL ORDER BY id").and_then(|mut st| st.query_map([item], |r| r.get(0))?.collect()).map_err(err)?;
                for id in ids {
                    n += usize::from(sync_one(c, &studio, id).unwrap_or(false));
                }
            }
            Ok(n)
        })?;
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests;
