//! 非学术的原件：Studio 的 `Sources/`（3.0.0）。不进文献库，名字能读。
//!
//! - **网页**（对话里、知识库里取回的）：`Sources/Web/<主机名>/<标题>.<扩展名>`，页里的图放旁边的 `<标题>.assets/`。
//!   标题照 `originals::clean` 清洗、截到 100 个字符，没有标题用网址最后一段；同一主机下重名的加 ` 2`。
//! - **本机文件**（种进知识库的）：`Sources/Files/<原文件名>`；整个文件夹种进来的 `Sources/Files/<文件夹名>/<相对路径>`。
//!   重名而内容不同的加 ` 2`；内容相同的不重复放（同一份内容只存一份由调用方按库里的记录认）。图（EPUB 的插图、Markdown 里的本机图）放 `<主干>.assets/`。
//! - 写进来设只读；先写到同一个文件夹里的 `.incoming-<uid>`，再改名。
//! - **认回来**：记着的位置上没有（或大小不对），按大小和 SHA-256 在整个 `Sources/` 里找（`locate`），和 `Library/` 一个规矩。
//! - 抽出来的正文是派生的，不在这里（数据目录的缓存，`web::snapshot`）。

use crate::common::new_uid;
use crate::originals::{cap_to, clean, find_in, fits, remove_empty, remove_read_only, set_read_only, split_name, unique};
use crate::studio::Studio;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// 网页
pub const WEB: &str = "Sources/Web";
/// 本机文件
pub const FILES: &str = "Sources/Files";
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

/// 字节写进 `dir`（绝对）下叫 `name` 的文件：先写临时文件、设只读，再改名
fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("建不了 Studio 的文件夹：{e}"))?;
    let tmp = dir.join(format!(".incoming-{}", new_uid()?));
    let dst = dir.join(name);
    let done = std::fs::write(&tmp, bytes).and_then(|_| {
        set_read_only(&tmp, true);
        std::fs::rename(&tmp, &dst)
    });
    if let Err(e) = done {
        remove_read_only(&tmp);
        return Err(format!("写不进 Studio 的 Sources：{e}"));
    }
    Ok(dst)
}

/// 新放一份：`dir_rel`（相对 Studio）下叫 `主干.扩展名`，重名的加 ` 2`、` 3`。交回相对路径
pub fn write_new(studio: &Studio, dir_rel: &str, stem: &str, ext: &str, bytes: &[u8]) -> Result<String, String> {
    let dir = studio.abs(dir_rel).ok_or("原件的位置不对")?;
    let ext: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(10).collect();
    let stem = if stem.trim().is_empty() { "无题".to_string() } else { stem.to_string() };
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了 Studio 的文件夹：{e}"))?;
    let name = unique(&dir, &stem, &ext, None);
    let abs = write_file(&dir, &name, bytes)?;
    studio.rel(&abs).ok_or_else(|| "原件的位置不对".into())
}

/// 放到 `rel`（相对 Studio；上级文件夹照建）：那里已经是同样的内容就是它，内容不同的加 ` 2`。交回相对路径
pub fn put_at(studio: &Studio, rel: &str, bytes: &[u8]) -> Result<String, String> {
    let at = studio.abs(rel).ok_or("原件的位置不对")?;
    let dir = at.parent().ok_or("原件的位置不对")?.to_path_buf();
    let (stem, ext) = split_name(&at.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let sha = zotero_import::util::sha256_hex(bytes);
    let dot = if ext.is_empty() { String::new() } else { format!(".{ext}") };
    for n in 1u32.. {
        let name = if n == 1 { format!("{stem}{dot}") } else { format!("{stem} {n}{dot}") };
        let p = dir.join(&name);
        match std::fs::symlink_metadata(&p) {
            Err(_) => {
                let abs = write_file(&dir, &name, bytes)?;
                return studio.rel(&abs).ok_or_else(|| "原件的位置不对".into());
            }
            Ok(m) if m.is_file() && m.len() == bytes.len() as u64 && crate::originals::hash_is(&p, &sha) => return studio.rel(&p).ok_or_else(|| "原件的位置不对".into()),
            Ok(_) => {}
        }
    }
    unreachable!()
}

/// 种进知识库的本机文件放在哪（相对 Studio）：整个文件夹种进来的 `Sources/Files/<文件夹名>/<相对路径>`，单个的 `Sources/Files/<原文件名>`
pub fn file_rel(path: &Path, folder: Option<&Path>) -> String {
    let parts = |p: &Path| p.components().filter_map(|c| match c {
        std::path::Component::Normal(s) => Some(name_of_segment(&s.to_string_lossy())),
        _ => None,
    }).filter(|s| !s.is_empty()).collect::<Vec<_>>();
    let name = path.file_name().map(|n| name_of_segment(&n.to_string_lossy())).filter(|n| !n.is_empty()).unwrap_or_else(|| "文件".into());
    match folder.and_then(|f| path.strip_prefix(f).ok().map(|r| (f, r))) {
        Some((f, r)) if r.components().count() > 0 => {
            let top = f.file_name().map(|n| name_of_segment(&n.to_string_lossy())).filter(|n| !n.is_empty()).unwrap_or_else(|| "文件夹".into());
            let mut segs = vec![top];
            segs.extend(parts(r));
            format!("{FILES}/{}", segs.join("/"))
        }
        _ => format!("{FILES}/{name}"),
    }
}

/// 路径里的一段：去掉不能有的字（保留扩展名，只截主干）
fn name_of_segment(s: &str) -> String {
    let c = clean(s);
    let (stem, ext) = split_name(&c);
    if ext.is_empty() || stem.is_empty() {
        return cap_to(&c, MAX_CHARS);
    }
    format!("{}.{ext}", cap_to(&stem, MAX_CHARS))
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
    let at = studio.abs(rel);
    if let Some(p) = at.as_ref().filter(|p| fits(p, size)) {
        return Found::Here(p.clone());
    }
    let Some(sha) = sha else { return Found::Missing };
    let hint = at.as_ref().and_then(|p| p.parent().map(Path::to_path_buf));
    match find_in(&studio.sources(), hint.as_deref(), sha, size, taken) {
        Some(p) => match studio.rel(&p) {
            Some(r) => Found::Moved(p, r),
            None => Found::Missing,
        },
        None => Found::Missing,
    }
}

/// 不要了的一份（再种一次换了内容、图换掉了）：删掉，空了的文件夹一起删
pub fn remove(studio: &Studio, rel: &str) {
    let Some(p) = studio.abs(rel).filter(|p| p.starts_with(studio.sources())) else { return };
    if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()) {
        remove_read_only(&p);
    }
    if let Some(d) = p.parent() {
        remove_empty(d, &studio.sources());
    }
}

// ---------------- 启动后扫一遍 ----------------

/// 库里记着 `Sources/` 原件的几张表：（表, 路径列, 大小列）
const TABLES: [(&str, &str, &str); 4] = [("web_pages", "path", "size"), ("web_images", "path", "size"), ("kb_files", "copy_path", "bytes"), ("kb_images", "path", "size")];

/// 记着的原件全过一遍：先 `stat`，不在的才按内容在 `Sources/` 里找（整个 `Sources/` 只走一遍，按大小分好），找到记新位置。
/// 交回（认回来的, 找不到的）。找、算哈希不占库锁；写库时核对行还是读的时候那样
pub fn scan(db: &impl crate::kb::Db, data: &Path) -> Result<(usize, usize), String> {
    type Rec = (&'static str, &'static str, i64, String, Option<String>, Option<u64>);
    let (studio, rows): (Studio, Vec<Rec>) = db.with(|c| {
        let mut rows = Vec::new();
        for (t, col, size) in TABLES {
            let mut st = c.prepare(&format!("SELECT id, {col}, sha256, {size} FROM {t} WHERE {col} IS NOT NULL")).map_err(crate::common::err)?;
            let got = st.query_map([], |r| Ok((t, col, r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<i64>>(3)?.map(|s| s as u64)))).map_err(crate::common::err)?;
            for g in got {
                rows.push(g.map_err(crate::common::err)?);
            }
        }
        Ok((crate::studio::resolve(c, data), rows))
    })?;
    let mut taken: HashSet<PathBuf> = HashSet::new();
    let mut lost = Vec::new();
    for r in &rows {
        match studio.abs(&r.3).filter(|p| fits(p, r.5)) {
            Some(p) => {
                taken.insert(p);
            }
            None => lost.push(r),
        }
    }
    if lost.is_empty() {
        return Ok((0, 0));
    }
    let mut all = Vec::new();
    crate::originals::walk(&studio.sources(), &mut all);
    let mut moves: Vec<(&Rec, String)> = Vec::new();
    let mut missing = 0;
    // 同一份内容（几行记着同一个位置）找到一次就够
    let mut found: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for r in lost {
        if let Some(new) = found.get(&r.3) {
            moves.push((r, new.clone()));
            continue;
        }
        let hit = r.4.as_deref().and_then(|sha| all.iter().find(|p| !taken.contains(*p) && fits(p, r.5) && crate::originals::hash_is(p, sha)).cloned());
        match hit.and_then(|p| studio.rel(&p).map(|rel| (p, rel))) {
            Some((p, rel)) => {
                taken.insert(p);
                found.insert(r.3.clone(), rel.clone());
                moves.push((r, rel));
            }
            None => missing += 1,
        }
    }
    let moved = db.with(|c| {
        let mut n = 0;
        for (r, rel) in &moves {
            n += c.execute(&format!("UPDATE {} SET {} = ?1 WHERE id = ?2 AND {} = ?3", r.0, r.1, r.1), rusqlite::params![rel, r.2, r.3]).map_err(crate::common::err)?;
        }
        Ok(n)
    })?;
    Ok((moved, missing))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;

    #[test]
    fn web_names_come_from_title_or_url() {
        assert_eq!(web_dir("https://www.Stats.gov.cn/a/b.html"), "Sources/Web/stats.gov.cn");
        assert_eq!(web_stem("  统计公报: 2024 / 年 ", "https://x.org/a"), "统计公报 2024 年");
        assert_eq!(web_stem("", "https://x.org/news/t20240101_1.html?x=1"), "t20240101_1");
        assert_eq!(web_stem("", "https://x.org/"), "x.org");
        assert_eq!(web_stem(&"a".repeat(300), "https://x.org/").chars().count(), 100);
        // 中文另受 200 字节的限制（文件名最长 255 字节）
        assert_eq!(web_stem(&"长".repeat(300), "https://x.org/").chars().count(), 66);
        assert_eq!(assets_dir("Sources/Web/x.org/A b.html"), "Sources/Web/x.org/A b.assets");
    }

    #[test]
    fn files_keep_folder_structure_and_same_content_is_not_doubled() {
        let dir = temp_dir("sources-files");
        let s = Studio::new(dir.join("Studio"));
        assert_eq!(file_rel(Path::new("/u/notes/读书.md"), None), "Sources/Files/读书.md");
        assert_eq!(file_rel(Path::new("/u/notes/a/b?.md"), Some(Path::new("/u/notes"))), "Sources/Files/notes/a/b.md");
        let a = put_at(&s, "Sources/Files/a.md", b"one").unwrap();
        assert_eq!(a, "Sources/Files/a.md");
        assert!(std::fs::metadata(s.abs(&a).unwrap()).unwrap().permissions().readonly());
        assert_eq!(put_at(&s, "Sources/Files/a.md", b"one").unwrap(), a, "同样的内容不重复放");
        assert_eq!(put_at(&s, "Sources/Files/a.md", b"two").unwrap(), "Sources/Files/a 2.md");
        let w = write_new(&s, "Sources/Web/x.org", "页", "html", b"<p>").unwrap();
        assert_eq!(w, "Sources/Web/x.org/页.html");
        assert_eq!(write_new(&s, "Sources/Web/x.org", "页", "html", b"<q>").unwrap(), "Sources/Web/x.org/页 2.html");
        assert!(std::fs::read_dir(s.abs("Sources/Web/x.org").unwrap()).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with('.')), "没留临时文件");
    }

    #[test]
    fn moved_sources_are_found_by_content() {
        let dir = temp_dir("sources-locate");
        let s = Studio::new(dir.join("Studio"));
        let rel = write_new(&s, "Sources/Web/x.org", "页", "html", b"<p>hello</p>").unwrap();
        let sha = zotero_import::util::sha256_hex(b"<p>hello</p>");
        assert_eq!(locate(&s, &rel, Some(&sha), Some(12), &HashSet::new()), Found::Here(s.abs(&rel).unwrap()));
        std::fs::create_dir_all(s.root.join("Sources/挪走")).unwrap();
        std::fs::rename(s.abs(&rel).unwrap(), s.root.join("Sources/挪走/改了名.html")).unwrap();
        assert_eq!(locate(&s, &rel, Some(&sha), Some(12), &HashSet::new()), Found::Moved(s.root.join("Sources/挪走/改了名.html"), "Sources/挪走/改了名.html".into()));
        assert_eq!(locate(&s, &rel, Some(&sha), None, &HashSet::new()).path(), Some(s.root.join("Sources/挪走/改了名.html").as_path()), "不知道大小的也认得");
        remove_read_only(&s.root.join("Sources/挪走/改了名.html"));
        assert_eq!(locate(&s, &rel, Some(&sha), Some(12), &HashSet::new()), Found::Missing);
    }
}
