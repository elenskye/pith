//! 非学术的原件：Studio 的 `Sources/`（3.0.0）。不进文献库，名字能读。
//!
//! - **网页**（对话里、知识库里取回的）：`Sources/Web/<主机名>/<标题>.<扩展名>`，页里的图放旁边的 `<标题>.assets/`。
//!   标题照 `originals::clean` 清洗、截到 100 个字符，没有标题用网址最后一段；同一主机下重名的加 ` 2`。
//! - **本机文件**：站主自己放进 `Sources/` 的，都进原文层。
//!   重名而内容不同的加 ` 2`；内容相同的不重复放（同一份内容只存一份由调用方按库里的记录认）。图（EPUB 的插图、Markdown 里的本机图）放 `<主干>.assets/`。
//! - 写进来设只读；先写到同一个文件夹里的 `.incoming-<uid>`，再改名。
//! - **认回来**：记着的位置上没有（或大小不对），按大小和 SHA-256 在整个 `Sources/` 里找（`locate`），和 `Library/` 一个规矩。
//! - 抽出来的正文是派生的，不在这里（数据目录的缓存，`web::snapshot`）。

use crate::common::new_uid;
use crate::originals::{cap_to, clean, find_in, fits, remove_empty, remove_read_only, set_read_only, split_name, unique};
use crate::studio::Studio;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::path::{Path, PathBuf};

/// 网页
pub const WEB: &str = "Sources/Web";
/// 名字截到多少个字符
const MAX_CHARS: usize = 100;

/// 清洗、截短一段名字
fn name_of(s: &str) -> String {
    cap_to(&clean(s), MAX_CHARS)
}

/// 网页的文件夹（相对 Studio）：`Sources/Web/<主机名>`
pub fn web_dir(url: &str) -> String {
    let host = name_of(&crate::web::store::site(url));
    format!("{WEB}/{}", if host.is_empty() { "web" } else { &host })
}

/// 网页的主干：标题；没有用网址最后一段；再没有用主机名
pub fn web_stem(title: &str, url: &str) -> String {
    let t = name_of(title);
    if !t.is_empty() {
        return t;
    }
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let last = path.trim_end_matches('/').rsplit('/').next().filter(|_| path.trim_end_matches('/').contains('/')).unwrap_or("");
    let last = name_of(&crate::protocol::decoded(last));
    if !last.is_empty() {
        return Path::new(&last).file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.is_empty()).unwrap_or(last);
    }
    let host = name_of(&crate::web::store::site(url));
    if host.is_empty() { "网页".into() } else { host }
}

/// 一份文件旁边放图的文件夹：`<主干>.assets`（相对 Studio）
pub fn assets_dir(rel: &str) -> String {
    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let (stem, _) = split_name(name);
    if dir.is_empty() { format!("{stem}.assets") } else { format!("{dir}/{stem}.assets") }
}

/// 字节写进 `dir`（绝对）下没人用的名字（`主干.扩展名`、`主干 2.扩展名`）：先写临时文件、设只读，再改名。
/// 两边同时存同一个标题时（App 和 MCP 是两个进程）各得各的名字，不互相盖掉：硬链接占名字，已经有了就换下一个
fn write_file(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("建不了 Studio 的文件夹：{e}"))?;
    let tmp = dir.join(format!(".incoming-{}", new_uid()?));
    let place = || loop {
        let dst = dir.join(unique(dir, stem, ext, None));
        match std::fs::hard_link(&tmp, &dst) {
            Ok(()) => {
                std::fs::remove_file(&tmp)?;
                return Ok(dst);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            // 外接盘的格式不认硬链接
            Err(_) => return std::fs::rename(&tmp, &dst).map(|_| dst),
        }
    };
    let done = std::fs::write(&tmp, bytes).and_then(|_| {
        set_read_only(&tmp, true);
        place()
    });
    done.map_err(|e| {
        remove_read_only(&tmp);
        format!("写不进 Studio 的 Sources：{e}")
    })
}

/// 路径上有符号链接时不写
const LINKED: &str = "原件的位置里有符号链接，没写。";

/// 新放一份：`dir_rel`（相对 Studio）下叫 `主干.扩展名`，重名的加 ` 2`、` 3`。交回相对路径
pub fn write_new(studio: &Studio, dir_rel: &str, stem: &str, ext: &str, bytes: &[u8]) -> Result<String, String> {
    let dir = studio.abs(dir_rel).ok_or("原件的位置不对")?;
    let ext: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(10).collect();
    let stem = if stem.trim().is_empty() { "无题".to_string() } else { stem.to_string() };
    if !no_links(studio, dir_rel) {
        return Err(LINKED.into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了 Studio 的文件夹：{e}"))?;
    if !no_links(studio, dir_rel) {
        return Err(LINKED.into());
    }
    let abs = write_file(&dir, &stem, &ext, bytes)?;
    studio.rel(&abs).ok_or_else(|| "原件的位置不对".into())
}

/// Studio 下这条路径每一级都不是符号链接（不存在的那几级不算）；有一级是链接或不是文件夹（最后一级除外）就交回 false
fn no_links(studio: &Studio, rel: &str) -> bool {
    let mut path = studio.root.clone();
    let parts: Vec<&str> = rel.split('/').collect();
    for (i, part) in parts.iter().enumerate() {
        path.push(part);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_symlink() => return false,
            Ok(m) if i + 1 < parts.len() && !m.is_dir() => return false,
            Ok(_) => {}
            Err(_) => return true,
        }
    }
    true
}

/// 应用管的放图文件夹：`Sources/` 下、以 `.assets` 结尾
fn assets_ok(studio: &Studio, dir_rel: &str) -> bool {
    dir_rel.starts_with("Sources/") && dir_rel.ends_with(".assets") && studio.abs(dir_rel).is_some() && no_links(studio, dir_rel)
}

/// 写放图文件夹的结果：路径不安全（某一级是符号链接、不是 `.assets`）时不写
#[derive(Debug)]
pub enum AssetWrite {
    Written(String),
    Refused,
}

/// 图写进 `<主干>.assets/`（`write_new` 每一级都查符号链接，建好文件夹再查一次）。IO 出错交回 Err
pub fn write_asset(studio: &Studio, dir_rel: &str, stem: &str, ext: &str, bytes: &[u8]) -> Result<AssetWrite, String> {
    if !assets_ok(studio, dir_rel) {
        return Ok(AssetWrite::Refused);
    }
    match write_new(studio, dir_rel, stem, ext, bytes) {
        Err(e) if e == LINKED => Ok(AssetWrite::Refused),
        got => got.map(AssetWrite::Written),
    }
}

/// 删放图文件夹里的一张图：只删直接在 `.assets` 文件夹里的（`remove` 查符号链接）
pub fn remove_asset(studio: &Studio, rel: &str) {
    if rel.rsplit_once('/').is_some_and(|(dir, _)| assets_ok(studio, dir)) {
        remove(studio, rel);
    }
}

/// 取一份的结果
#[derive(Debug, PartialEq)]
pub enum Found {
    /// 在记着的位置
    Here(PathBuf),
    /// 挪了地方，按内容认回来（新的相对路径）
    Moved(PathBuf, String),
    Missing,
}

impl Found {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Found::Here(p) | Found::Moved(p, _) => Some(p),
            Found::Missing => None,
        }
    }
}

/// 一份原件在哪：记着的位置上有（大小对）就是它；不在就按内容在整个 `Sources/` 里找（`taken`：别的行记着的不认）
pub fn locate(studio: &Studio, rel: &str, sha: Option<&str>, size: Option<u64>, taken: &HashSet<PathBuf>) -> Found {
    let sources = studio.sources();
    // 原位和候选都逐层绕开符号链接（和 `relocate` 一个规矩）
    let at = studio.abs(rel).filter(|p| p.starts_with(&sources));
    if let Some(p) = at.as_ref().filter(|p| no_links(studio, rel) && fits(p, size) && exact(studio, rel)) {
        return Found::Here(p.clone());
    }
    let Some(sha) = sha else { return Found::Missing };
    if !std::fs::symlink_metadata(&sources).is_ok_and(|m| m.is_dir()) {
        return Found::Missing;
    }
    let hint = at.as_ref().and_then(|p| p.parent().map(Path::to_path_buf))
        .filter(|d| studio.rel(d).is_some_and(|r| no_links(studio, &r)));
    match find_in(&sources, hint.as_deref(), sha, size, taken) {
        Some(p) => match studio.rel(&p).filter(|r| no_links(studio, r)) {
            Some(r) => Found::Moved(p, r),
            None => Found::Missing,
        },
        None => Found::Missing,
    }
}

/// 不要了的一份（再种一次换了内容、图换掉了）：删掉，空了的文件夹一起删
pub fn remove(studio: &Studio, rel: &str) {
    let Some(p) = studio.abs(rel).filter(|p| p.starts_with(studio.sources()) && no_links(studio, rel)) else { return };
    if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()) {
        remove_read_only(&p);
    }
    if let Some(d) = p.parent() {
        remove_empty(d, &studio.sources());
    }
}

// ---------------- 启动后扫一遍 ----------------

/// 库里记着 `Sources/` 原件的几张表：（表, 路径列, 大小列, 修改时间列）
const TABLES: [(&str, &str, &str, Option<&str>); 4] =
    [("web_pages", "path", "size", None), ("web_images", "path", "size", None), ("kb_files", "copy_path", "bytes", Some("modified")), ("kb_images", "path", "size", None)];

/// 路径上每一段都和磁盘上的名字一字不差（大小写不敏感的卷上，只改了大小写的旧名字也能 `stat` 到，不能算在）。
/// `seen`：读过的文件夹里有哪些名字
pub(crate) fn real_case(studio: &Studio, rel: &str, seen: &mut HashMap<PathBuf, HashSet<std::ffi::OsString>>) -> bool {
    let mut dir = studio.root.clone();
    for part in rel.split('/') {
        let names = seen.entry(dir.clone()).or_insert_with(|| {
            std::fs::read_dir(&dir).map(|rd| rd.flatten().map(|e| e.file_name()).collect()).unwrap_or_default()
        });
        if !names.contains(std::ffi::OsStr::new(part)) {
            return false;
        }
        dir.push(part);
    }
    true
}

/// 同上，单查一个
pub fn exact(studio: &Studio, rel: &str) -> bool {
    real_case(studio, rel, &mut HashMap::new())
}

/// 认回来的：新位置（去重），交给原文层这一批一起对上
#[derive(Debug, Default)]
pub struct Relocated {
    pub paths: Vec<String>,
}

/// 记着的原件全过一遍（启动后、Sources 有动静时）：先 `stat`（名字一字不差、大小对；本机文件的修改时间变了再核对内容），不在的才按内容在 `Sources/` 里找
/// （整个 `Sources/` 只走一遍，按大小分好），找到记新位置。原位上换成了别的文件，先按内容找原来那份去了哪。
/// 找、算哈希不占库锁；整批在一个事务里写，写时核对行还是读的时候那样（位置、内容）；有一行写不进整批不改
pub fn relocate(db: &impl crate::kb::Db, data: &Path, cancel: &AtomicBool) -> Result<Relocated, String> {
    // （表, 路径列, 行, 记着的位置, SHA, 大小, 修改时间）
    type Rec = (&'static str, &'static str, i64, String, Option<String>, Option<u64>, Option<String>);
    let (studio, rows): (Studio, Vec<Rec>) = db.with(|c| {
        let mut rows = Vec::new();
        for (t, col, size, modified) in TABLES {
            let m = modified.unwrap_or("NULL");
            let mut st = c.prepare(&format!("SELECT id, {col}, sha256, {size}, {m} FROM {t} WHERE {col} IS NOT NULL")).map_err(crate::common::err)?;
            let got = st
                .query_map([], |r| {
                    Ok((t, col, r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<i64>>(3)?.map(|s| s as u64), r.get::<_, Option<String>>(4)?))
                })
                .map_err(crate::common::err)?;
            for g in got {
                rows.push(g.map_err(crate::common::err)?);
            }
        }
        Ok((crate::studio::resolve(c, data), rows))
    })?;
    let mut seen = HashMap::new();
    let mut taken: HashSet<PathBuf> = HashSet::new();
    let mut lost = Vec::new();
    for r in &rows {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Relocated::default());
        }
        let here = studio.abs(&r.3).filter(|p| {
            p.starts_with(studio.sources()) && no_links(&studio, &r.3) && fits(p, r.5) && real_case(&studio, &r.3, &mut seen)
        }).filter(|p| {
            // 修改时间变了：内容还对才算在原位（原位换成了等长的别的文件，原来那份可能挪走了）
            let changed = r.6.as_deref().is_some_and(|m| std::fs::metadata(p).and_then(|x| x.modified()).ok().map(crate::kb::files::iso).as_deref() != Some(m));
            !changed || r.4.as_deref().is_none_or(|sha| crate::originals::hash_is(p, sha))
        });
        match here {
            Some(p) => {
                taken.insert(p);
            }
            None => lost.push(r),
        }
    }
    if lost.is_empty() {
        return Ok(Relocated::default());
    }
    let mut all = Vec::new();
    let sources = studio.sources();
    if std::fs::symlink_metadata(&sources).is_ok_and(|m| m.is_dir()) {
        crate::originals::walk(&sources, &mut all);
    }
    let mut moves: Vec<(&Rec, String)> = Vec::new();
    // 同一份内容（几行记着同一个位置）找到一次就够
    let mut found: HashMap<String, String> = HashMap::new();
    for r in lost {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Relocated::default());
        }
        if let Some(new) = found.get(&r.3) {
            moves.push((r, new.clone()));
            continue;
        }
        let hit = r.4.as_deref().and_then(|sha| all.iter().filter(|p| !taken.contains(*p)).find_map(|p| {
            let rel = studio.rel(p)?;
            (no_links(&studio, &rel) && fits(p, r.5) && crate::originals::hash_is(p, sha)).then_some((p, rel))
        }));
        if let Some((p, rel)) = hit {
            taken.insert(p.clone());
            found.insert(r.3.clone(), rel.clone());
            moves.push((r, rel));
        }
    }
    if moves.is_empty() {
        return Ok(Relocated::default());
    }
    db.with(|c| {
        let tx = crate::common::Tx::begin(c)?;
        for (r, rel) in &moves {
            let changed = if r.0 == "kb_files" {
                // 本机文件的 `path` 也跟着（记着的是原来那个位置时）
                let old_abs = studio.abs(&r.3).map(|p| p.to_string_lossy().into_owned());
                let new_abs = studio.abs(rel).map(|p| p.to_string_lossy().into_owned());
                tx.execute(
                    "UPDATE kb_files SET copy_path = ?1, path = CASE WHEN path = ?4 AND ?5 IS NOT NULL THEN ?5 ELSE path END WHERE id = ?2 AND copy_path = ?3 AND sha256 IS ?6",
                    rusqlite::params![rel, r.2, r.3, old_abs, new_abs, r.4],
                )
            } else {
                tx.execute(&format!("UPDATE {} SET {} = ?1 WHERE id = ?2 AND {} = ?3 AND sha256 IS ?4", r.0, r.1, r.1), rusqlite::params![rel, r.2, r.3, r.4])
            }
            .map_err(crate::common::err)?;
            if changed != 1 {
                return Err(format!("原件「{}」的记录已变，这一批下次再扫。", r.3));
            }
        }
        tx.commit()
    })?;
    let mut paths: Vec<String> = moves.into_iter().map(|(_, rel)| rel).collect();
    paths.sort();
    paths.dedup();
    Ok(Relocated { paths })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kb::{Db, layer};

    #[test]
    fn 认回有一行被并发改动时整批回滚并重扫() {
        struct ChangeBeforeWrite<'a> {
            state: &'a crate::AppState,
            read: std::cell::Cell<bool>,
        }
        impl Db for ChangeBeforeWrite<'_> {
            fn with<T>(&self, f: impl FnOnce(&rusqlite::Connection) -> Result<T, String>) -> Result<T, String> {
                if self.read.replace(true) {
                    let c = rusqlite::Connection::open(&self.state.paths.library_db).unwrap();
                    c.execute("UPDATE kb_files SET sha256 = '另一轮更新' WHERE copy_path = 'Sources/b.md'", []).unwrap();
                }
                self.state.with(f)
            }
        }
        let data = crate::db::tests::temp_dir("sources-stale-batch");
        let state = crate::AppState::init(crate::paths::DataPaths::new(data.to_path_buf()));
        let studio = state.studio();
        let sources = studio.sources();
        std::fs::create_dir_all(&sources).unwrap();
        for name in ["a", "b"] {
            std::fs::write(sources.join(format!("{name}.md")), format!("# {name}\n\n正文 {name}。\n")).unwrap();
        }
        let cancel = AtomicBool::new(false);
        layer::sync_paths(&state, &studio, &["Sources"], &cancel).unwrap();
        for name in ["a", "b"] {
            std::fs::rename(sources.join(format!("{name}.md")), sources.join(format!("{name}-new.md"))).unwrap();
        }
        let db = ChangeBeforeWrite { state: &state, read: std::cell::Cell::new(false) };
        assert!(relocate(&db, &data, &cancel).unwrap_err().contains("下次再扫"));
        state.with(|c| {
            let count: i64 = c.query_row("SELECT COUNT(*) FROM kb_files WHERE copy_path IN ('Sources/a.md', 'Sources/b.md')", [], |r| r.get(0)).unwrap();
            assert_eq!(count, 2);
            assert!(c.is_autocommit());
            let sha = zotero_import::util::hash_file(&sources.join("b-new.md")).unwrap().0;
            c.execute("UPDATE kb_files SET sha256 = ?1 WHERE copy_path = 'Sources/b.md'", [sha]).unwrap();
            Ok(())
        }).unwrap();
        assert_eq!(relocate(&state, &data, &cancel).unwrap().paths, ["Sources/a-new.md", "Sources/b-new.md"]);
    }

    /// 单件找回：原位上一级换成符号链接不算在原位；候选也不从链接里来；整个 Sources 是链接就找不回
    #[cfg(unix)]
    #[test]
    fn 单件找回不跟符号链接() {
        use std::os::unix::fs::symlink;
        let data = crate::db::tests::temp_dir("sources-locate-linked");
        let studio = Studio::new(data.join("Studio"));
        let rel = "Sources/Files/a.md";
        let path = studio.root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "# 原件\n\n原件正文。\n").unwrap();
        let (sha, _) = zotero_import::util::hash_file(&path).unwrap();
        let size = std::fs::metadata(&path).unwrap().len();
        let none = HashSet::new();
        assert_eq!(locate(&studio, rel, Some(&sha), Some(size), &none), Found::Here(path.clone()));

        let files = studio.root.join("Sources/Files");
        let outside = data.join("外面");
        std::fs::rename(&files, &outside).unwrap();
        symlink(&outside, &files).unwrap();
        assert_eq!(locate(&studio, rel, Some(&sha), Some(size), &none), Found::Missing, "链接那头的不算");
        let copy = studio.root.join("Sources/b.md");
        std::fs::copy(outside.join("a.md"), &copy).unwrap();
        assert_eq!(locate(&studio, rel, Some(&sha), Some(size), &none), Found::Moved(copy.clone(), "Sources/b.md".into()));

        let sources = studio.sources();
        let moved = data.join("别的 Sources");
        std::fs::rename(&sources, &moved).unwrap();
        symlink(&moved, &sources).unwrap();
        assert_eq!(locate(&studio, "Sources/b.md", Some(&sha), Some(size), &none), Found::Missing);
    }

    #[cfg(unix)]
    #[test]
    fn 认回跳过根目录和中间目录的符号链接() {
        use std::os::unix::fs::symlink;
        for parent in ["Sources/Files", "Sources"] {
            let data = crate::db::tests::temp_dir("sources-linked");
            let studio = Studio::new(data.join("Studio"));
            let db = std::sync::Mutex::new(crate::db::tests::memory_db());
            let rel = "Sources/Files/a.md";
            let path = studio.root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "# 原件\n\n原件正文。\n").unwrap();
            let cancel = AtomicBool::new(false);
            layer::sync_paths(&db, &studio, &[rel], &cancel).unwrap();

            let linked = studio.root.join(parent);
            let outside = data.join("外面");
            std::fs::rename(&linked, &outside).unwrap();
            symlink(&outside, &linked).unwrap();
            if parent == "Sources/Files" {
                std::fs::File::open(&path).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
                let moved = "Sources/a.md";
                std::fs::copy(&path, studio.root.join(moved)).unwrap();
                assert_eq!(relocate(&db, &data, &cancel).unwrap().paths, [moved], "原位的链接不占用原件");
            } else {
                std::fs::rename(outside.join("Files/a.md"), outside.join("Files/b.md")).unwrap();
                assert!(relocate(&db, &data, &cancel).unwrap().paths.is_empty(), "不在链接根目录里找候选");
            }
        }
    }
}
