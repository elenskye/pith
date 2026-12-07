//! 暂存箱（2.0.0 第 4 期，`decisions/0055`）：项目文件夹里的 `inbox/`。
//!
//! - 站主或外面的 Agent 直接放的文件，和 `pith inbox add` 放的（旁边写一份同名 `.md`：来源、时间、备注）；
//! - `list`：第一层的文件（不算藏起来的、`organized/`、写来源的 `.md`），每份带大小、来源、是不是已经在知识库里；
//! - `add`：放一份进来，按内容（SHA-256）去重；知识库里已经有的不放、说一声；
//! - `plant`：一份种进一个库（存一份、切块都是现成的 `kb::files`），种完连写来源的 `.md` 挪到 `inbox/organized/<日期>/`。
//!
//! 进哪个库模型判断（`inbox_plant` 工具），拿不准的进「暂存箱」库；程序只管去重、存、挪。

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::common::err;
use crate::kb::files::{self, Format};

pub const DIR: &str = "inbox";
pub const ORGANIZED: &str = "organized";

/// 写来源的 `.md` 里的几样
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Side {
    pub source: Option<String>,
    pub note: Option<String>,
}

/// 知识库里已经有的那一份
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Known {
    /// 「M12」
    pub material: String,
    pub title: String,
    pub kb: String,
}

/// 暂存箱里的一份
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub bytes: u64,
    /// Pith 认得的格式（「PDF」「Markdown」）；收不了的是 None
    pub format: Option<String>,
    pub source: Option<String>,
    pub note: Option<String>,
    pub known: Option<Known>,
}

/// 放进来的结果
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Added {
    /// added 放进来了 / same 暂存箱里已经有一样的 / known 知识库里已经有
    pub status: String,
    /// 在 `inbox/` 里叫什么（known 是 None）
    pub name: Option<String>,
    pub known: Option<Known>,
}

/// 种进去的结果
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Planted {
    pub name: String,
    /// new / updated / same（照 `kb::files::plant`）
    pub status: String,
    pub material: String,
    pub title: String,
    pub kb: String,
    /// 挪到哪了（相对项目主文件夹）；没挪走的是它还在的地方
    pub moved_to: String,
    /// 种完没挪走的原因（已经种进去了）
    pub stuck: Option<String>,
}

fn inbox(root: &Path) -> PathBuf {
    root.join(DIR)
}

/// 第一层的文件名（排好序）：不算藏起来的、子文件夹、软链接、写来源的同名 `.md`
pub fn names(root: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(inbox(root)) else { return Vec::new() };
    let all: Vec<String> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
    let mut out: Vec<String> = all.iter().filter(|n| !is_side(n, &all)).cloned().collect();
    out.sort();
    out
}

/// 「报告.pdf.md」「报告.md」旁边有「报告.pdf」：是写来源的
fn is_side(name: &str, all: &[String]) -> bool {
    let Some(stem) = name.strip_suffix(".md") else { return false };
    all.iter().any(|o| o != name && (o == stem || Path::new(o).file_stem().is_some_and(|s| s == stem) && !o.ends_with(".md")))
}

/// 一份文件写来源的 `.md`（有的话）。只认真的文件：软链接不读（它可能指到项目外面）
fn side_path(dir: &Path, name: &str) -> Option<PathBuf> {
    let plain = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
    let a = dir.join(format!("{name}.md"));
    if plain(&a) {
        return Some(a);
    }
    if name.ends_with(".md") {
        return None;
    }
    let stem = Path::new(name).file_stem()?.to_string_lossy().into_owned();
    let b = dir.join(format!("{stem}.md"));
    plain(&b).then_some(b)
}

/// `inbox/`（和它里面的一个文件夹）得真在项目里：是指到外面的软链接就不往里放、不从里面种
fn inside(root: &Path, dir: &Path) -> Result<(), String> {
    match super::real_inside(root, dir) {
        Some(_) => Ok(()),
        None => Err(format!("{} 指到项目外面了，不动它。", dir.strip_prefix(root).unwrap_or(dir).display())),
    }
}

/// `pith inbox add` 写的那几行；站主自己写的，第一行当来源
pub fn read_side(text: &str) -> Side {
    let mut s = Side::default();
    let pick = |l: &str, keys: &[&str]| keys.iter().find_map(|k| l.strip_prefix(k)).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    for l in text.lines().map(str::trim) {
        if let Some(v) = pick(l, &["来源：", "来源:", "source:", "Source:"]) {
            s.source = Some(v);
        } else if let Some(v) = pick(l, &["备注：", "备注:", "note:", "Note:"]) {
            s.note = Some(v);
        }
    }
    if s.source.is_none() {
        s.source = text.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty() && !l.starts_with("---")).map(|l| l.chars().take(200).collect());
    }
    s
}

pub fn side_text(source: &str, note: Option<&str>, now: &str) -> String {
    let when = now.get(..16).unwrap_or(now).replace('T', " ");
    let mut t = format!("来源：{}\n放进来：{when}（UTC）\n", source.trim());
    if let Some(n) = note.map(str::trim).filter(|n| !n.is_empty()) {
        t.push_str(&format!("备注：{n}\n"));
    }
    t
}

/// 摘要：边读边算，不整份读进内存
fn sha_of(path: &Path) -> Result<String, String> {
    files::sha_file(path).map_err(|e| format!("读不了 {}：{e}", path.file_name().unwrap_or_default().to_string_lossy()))
}

/// 暂存箱里扫到的一份（不碰库：在库的锁外面扫）
#[derive(Clone, Debug, PartialEq)]
pub struct Scanned {
    pub name: String,
    pub bytes: u64,
    pub format: Option<Format>,
    /// 内容的摘要：Pith 收不了的格式、太大的、读不了的不算
    pub sha: Option<String>,
    pub side: Side,
}

/// 扫一遍暂存箱：名字、大小、摘要、来源。一份读不了不挡别的
pub fn scan(root: &Path) -> Vec<Scanned> {
    let dir = inbox(root);
    if inside(root, &dir).is_err() {
        return Vec::new();
    }
    names(root)
        .into_iter()
        .map(|name| {
            let path = dir.join(&name);
            let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let format = Format::of(&name);
            let sha = format.filter(|f| bytes <= f.max_bytes()).and_then(|_| sha_of(&path).ok());
            let side = side_path(&dir, &name).and_then(|p| std::fs::read_to_string(p).ok()).map(|t| read_side(&t)).unwrap_or_default();
            Scanned { name, bytes, format, sha, side }
        })
        .collect()
}

/// 知识库里有没有这份内容：本机文件（`kb_files`）、文献库的附件种进来的；`kbs` 给了就只看这几个库
pub fn known(c: &Connection, sha: &str, kbs: Option<&[String]>) -> Result<Option<Known>, String> {
    let mut materials: Vec<String> = Vec::new();
    let mut st = c.prepare("SELECT id FROM kb_files WHERE sha256 = ?1 ORDER BY id").map_err(err)?;
    let ids: Vec<i64> = st.query_map([sha], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    for id in ids {
        if let Some(f) = files::file(c, id)?
            && let Some(m) = files::material_of(c, &f)?
        {
            materials.push(m);
        }
    }
    let atts: Vec<i64> = c.prepare("SELECT id FROM attachments WHERE sha256 = ?1 AND deleted_at IS NULL").map_err(err)?.query_map([sha], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    for a in atts {
        if let Some(m) = crate::kb::store::by_source(c, crate::kb::pdf::SOURCE, &a.to_string())? {
            materials.push(m);
        }
    }
    for uid in materials {
        let mut st = c.prepare("SELECT x.id, x.title, k.uid, k.name FROM kb_materials x JOIN kb_members m ON m.material_id = x.id JOIN knowledge_bases k ON k.id = m.kb_id WHERE x.uid = ?1 ORDER BY k.position, k.id").map_err(err)?;
        let rows: Vec<(i64, String, String, String)> = st.query_map([&uid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
        if let Some((id, title, _, kb)) = rows.into_iter().find(|(.., k, _)| kbs.is_none_or(|ks| ks.contains(k))) {
            return Ok(Some(Known { material: format!("M{id}"), title, kb }));
        }
    }
    Ok(None)
}

/// 扫到的配上「是不是已经在知识库里」（库里查）
pub fn list(c: &Connection, scanned: Vec<Scanned>) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    for s in scanned {
        let known = match &s.sha {
            Some(sha) => known(c, sha, None)?,
            None => None,
        };
        out.push(Entry { format: s.format.map(|f| f.label().to_string()), known, name: s.name, bytes: s.bytes, source: s.side.source, note: s.side.note });
    }
    Ok(out)
}

/// 不重名的名字：「报告.pdf」「报告 (2).pdf」……（悬空的软链接也算占着）
fn free_name(dir: &Path, name: &str) -> String {
    let taken = |n: &str| std::fs::symlink_metadata(dir.join(n)).is_ok() || std::fs::symlink_metadata(dir.join(format!("{n}.md"))).is_ok();
    if !taken(name) {
        return name.to_string();
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name.to_string());
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..)
        .map(|i| format!("{stem} ({i}){ext}"))
        .find(|n| !taken(n))
        .unwrap_or_else(|| name.to_string())
}

/// 放一份进来（`pith inbox add`）。`kbs`：「知识库里已经有」只看项目引用的库
pub fn add(c: &Connection, root: &Path, file: &Path, source: &str, note: Option<&str>, now: &str, kbs: &[String]) -> Result<Added, String> {
    if source.trim().is_empty() {
        return Err("要写来源（--source，网址或出处）。".into());
    }
    let meta = std::fs::metadata(file).map_err(|_| format!("没有这个文件：{}", file.display()))?;
    if !meta.is_file() {
        return Err(format!("{} 不是文件。", file.display()));
    }
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or("文件名不对。")?;
    if name.starts_with('.') {
        return Err(format!("「{name}」是藏起来的文件（名字以 . 开头），放进暂存箱也看不到：先改个名。"));
    }
    let format = Format::of(&name).ok_or_else(|| format!("Pith 的知识库收不了「{name}」这种文件：收 PDF、Word、EPUB、Markdown、txt、RTF、网页（.html）、字幕、图片、表格（CSV、Excel）。"))?;
    if meta.len() > format.max_bytes() {
        return Err(format!("「{name}」太大了（{} MB），{}最大 {} MB。", meta.len() / 1_000_000, format.label(), format.max_bytes() / 1_000_000));
    }
    let sha = sha_of(file)?;
    let dir = inbox(root);
    for n in names(root) {
        if std::fs::metadata(dir.join(&n)).is_ok_and(|m| m.len() == meta.len()) && sha_of(&dir.join(&n)).is_ok_and(|s| s == sha) {
            return Ok(Added { status: "same".into(), name: Some(n), known: None });
        }
    }
    if let Some(k) = known(c, &sha, Some(kbs))? {
        return Ok(Added { status: "known".into(), name: None, known: Some(k) });
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了 inbox/：{e}"))?;
    inside(root, &dir)?;
    let dest = free_name(&dir, &name);
    std::fs::copy(file, dir.join(&dest)).map_err(|e| format!("放不进 inbox/：{e}"))?;
    std::fs::write(dir.join(format!("{dest}.md")), side_text(source, note, now)).map_err(|e| format!("写不了来源：{e}"))?;
    Ok(Added { status: "added".into(), name: Some(dest), known: None })
}

/// `inbox_plant` 的 kb：库名（也认 uid）；空的、「暂存箱」、没这个库都不算猜：空的和「暂存箱」进暂存箱库（删了就重建），没这个库报错
pub fn kb_for(c: &Connection, kb: &str, now: &str) -> Result<String, String> {
    let kb = kb.trim().trim_start_matches('#').trim_matches(['「', '」']);
    if kb.is_empty() || kb == crate::kb::store::INBOX {
        return crate::kb::store::inbox_ensure(c, now);
    }
    let all = crate::kb::store::kbs_list(c)?;
    all.iter().find(|k| k.name == kb || k.uid == kb).map(|k| k.uid.clone()).ok_or_else(|| format!("没有叫「{kb}」的知识库。有：{}；拿不准写「{}」。", all.iter().map(|k| format!("「{}」", k.name)).collect::<Vec<_>>().join(""), crate::kb::store::INBOX))
}

/// 要种的一份：读好、切好了（库的锁外面做：解析可能慢，扫描件还要识别）
pub struct Prepared {
    name: String,
    path: PathBuf,
    read: files::Read,
}

/// 读好暂存箱里的一份（不碰库），原件先存进数据目录
pub fn prepare(data: &Path, root: &Path, name: &str) -> Result<Prepared, String> {
    let dir = inbox(root);
    inside(root, &dir)?;
    if name.is_empty() || name.contains('/') || name.starts_with('.') || !names(root).iter().any(|n| n == name) {
        return Err(format!("暂存箱里没有「{name}」。用 inbox_list 看有哪些。"));
    }
    let path = dir.join(name);
    if std::fs::symlink_metadata(&path).map_err(err)?.file_type().is_symlink() {
        return Err(format!("「{name}」是软链接，不种。"));
    }
    // Markdown 里插的图只认项目里的
    let read = files::read_within(&path, Some(root))?;
    files::store_at(data).put(&read.bytes, &read.ext)?;
    Ok(Prepared { name: name.to_string(), path, read })
}

/// 读好的一份种进 `kb`（库的 uid），种完连写来源的 `.md` 挪到 `inbox/organized/<日期>/`。在库的锁里调
pub fn plant(c: &Connection, data: &crate::paths::DataPaths, root: &Path, prep: Prepared, kb: &str, now: &str) -> Result<Planted, String> {
    let Prepared { name, path, read } = prep;
    let dir = inbox(root);
    let kb_name: String = c.query_row("SELECT name FROM knowledge_bases WHERE uid = ?1", [kb], |r| r.get(0)).optional().map_err(err)?.ok_or("这个知识库不存在了。")?;
    // 书（EPUB）照概念研究的规矩先做一份「导入前」备份（要在事务外面）
    if read.book.is_some() {
        crate::import::backup_before(c, &data.backups)?;
    }
    let got = {
        let tx = crate::common::Tx::begin(c)?;
        let got = files::plant(c, &data.root, &read, kb, now)?;
        tx.commit()?;
        got
    };
    if let Some(e) = got.error {
        return Err(e);
    }
    let m = got.material.ok_or("没种进去。")?;
    let id = crate::kb::store::material_id(c, &m.uid)?;
    // 挪走：连写来源的 .md。挪不走不算没种：照实说它还在原处
    let day = now.get(..10).unwrap_or(now);
    let to_dir = dir.join(ORGANIZED).join(day);
    let moved = std::fs::create_dir_all(&to_dir).map_err(|e| format!("建不了 inbox/organized/：{e}")).and_then(|_| inside(root, &to_dir)).and_then(|_| {
        let side = side_path(&dir, &name);
        let to = free_name(&to_dir, &name);
        std::fs::rename(&path, to_dir.join(&to)).map_err(|e| format!("挪不走「{name}」：{e}"))?;
        if let Some(s) = side {
            let _ = std::fs::rename(&s, to_dir.join(format!("{to}.md")));
        }
        Ok(to)
    });
    let (moved_to, stuck) = match moved {
        Ok(to) => {
            c.execute("UPDATE kb_files SET path = ?2 WHERE path = ?1", [path.to_string_lossy(), to_dir.join(&to).to_string_lossy()]).map_err(err)?;
            (format!("{DIR}/{ORGANIZED}/{day}/{to}"), None)
        }
        Err(e) => (format!("{DIR}/{name}"), Some(e)),
    };
    Ok(Planted { name, status: got.status, material: format!("M{id}"), title: m.title, kb: kb_name, moved_to, stuck })
}

/// `inbox_list` 写给模型看：每份一行，后面附能种进的库（项目引用的在前）
fn list_text(c: &Connection, p: &crate::project::store::Project, scanned: Vec<Scanned>) -> Result<String, String> {
    let entries = list(c, scanned)?;
    if entries.is_empty() {
        return Ok("暂存箱（inbox/）是空的。".into());
    }
    let mut out = format!("暂存箱（inbox/）里有 {} 份：\n", entries.len());
    for e in &entries {
        let size = if e.bytes >= 1_000_000 { format!("{:.1} MB", e.bytes as f64 / 1e6) } else { format!("{} KB", e.bytes.div_ceil(1000)) };
        out.push_str(&format!("- {} · {size} · {}", e.name, e.format.as_deref().unwrap_or("Pith 收不了这种文件")));
        if let Some(s) = &e.source {
            out.push_str(&format!(" · 来源：{s}"));
        }
        if let Some(n) = &e.note {
            out.push_str(&format!(" · 备注：{n}"));
        }
        if let Some(k) = &e.known {
            out.push_str(&format!(" · 已经在「{}」里（{}《{}》）", k.kb, k.material, k.title));
        }
        out.push('\n');
    }
    let kbs = crate::kb::store::kbs_list(c)?;
    let (mine, rest): (Vec<_>, Vec<_>) = kbs.iter().partition(|k| p.kbs.contains(&k.uid));
    let names = |v: &[&crate::kb::store::KnowledgeBase]| v.iter().map(|k| format!("「{}」", k.name)).collect::<Vec<_>>().join("");
    out.push_str(&format!("\n能种进的知识库：项目引用的 {}；别的 {}。拿不准的写「{}」。", if mine.is_empty() { "（没有）".into() } else { names(&mine) }, if rest.is_empty() { "（没有）".into() } else { names(&rest) }, crate::kb::store::INBOX));
    Ok(out)
}

/// 项目工具 `inbox_list`、`inbox_plant`（App 和测试的 Env 都走这里）。扫文件夹、算摘要、读和解析都在库的锁外面，
/// `db.with` 里只查库、写库
pub fn run(db: &impl crate::kb::Db, data: &crate::paths::DataPaths, p: &crate::project::store::Project, name: &str, input: &serde_json::Value, now: &str) -> Result<String, String> {
    let root = Path::new(&p.root);
    if name == "inbox_list" {
        let scanned = scan(root);
        return db.with(|c| list_text(c, p, scanned));
    }
    let s = |k: &str| input.get(k).and_then(serde_json::Value::as_str).unwrap_or("").trim().to_string();
    let uid = db.with(|c| kb_for(c, &s("kb"), now))?;
    let prep = prepare(&data.root, root, &s("name"))?;
    let got = db.with(|c| plant(c, data, root, prep, &uid, now))?;
    let how = match got.status.as_str() {
        "new" => "种进了",
        "updated" => "更新了",
        _ => "知识库里已经有一样的，放进了",
    };
    let moved = match &got.stuck {
        None => format!("文件挪到了 {}", got.moved_to),
        Some(e) => format!("文件没挪走，还在 {}（{e}）", got.moved_to),
    };
    Ok(format!("「{}」{how}「{}」（{}《{}》），{moved}。", got.name, got.kb, got.material, got.title))
}

/// 同上，手里只有一个连接时（测试）
#[cfg(test)]
pub fn call(c: &Connection, data: &crate::paths::DataPaths, p: &crate::project::store::Project, name: &str, input: &serde_json::Value, now: &str) -> Result<String, String> {
    run(&crate::kb::Borrowed(c), data, p, name, input, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_are_read_and_not_counted() {
        let s = read_side(&side_text("https://example.org/a", Some("讲分工"), "2026-12-03T08:00:00.000Z"));
        assert_eq!((s.source.as_deref(), s.note.as_deref()), (Some("https://example.org/a"), Some("讲分工")));
        assert_eq!(read_side("# 从图书馆借的\n\n第二行").source.as_deref(), Some("从图书馆借的"));
        let all: Vec<String> = ["报告.pdf", "报告.pdf.md", "数据.csv", "数据.md", "笔记.md"].map(String::from).into();
        let kept: Vec<&String> = all.iter().filter(|n| !is_side(n, &all)).collect();
        assert_eq!(kept, ["报告.pdf", "数据.csv", "笔记.md"]);
    }

    use crate::db::tests::{memory_db, temp_dir};
    use crate::project::store::{self, New, Project};

    const NOW: &str = "2026-12-04T08:00:00.000Z";

    fn project(c: &Connection, root: &Path) -> Project {
        std::fs::create_dir_all(root.join(DIR)).unwrap();
        let uid = store::insert(c, &New { name: "读书会".into(), slug: "r".into(), kind: Some("research".into()), root: root.canonicalize().unwrap().to_string_lossy().into(), initialized: true, ..Default::default() }, NOW).unwrap();
        store::get(c, &uid).unwrap()
    }

    /// 扫暂存箱：一份读不了、认不得、太大的不挡别的，也不为它算摘要；列出来照样有它
    #[test]
    fn one_bad_file_does_not_break_the_list() {
        let dir = temp_dir("inbox-scan");
        let c = memory_db();
        let p = project(&c, &dir.join("p"));
        let root = Path::new(&p.root);
        let at = inbox(root);
        std::fs::write(at.join("笔记.md"), "# 笔记\n\n扣针工场。\n").unwrap();
        std::fs::write(at.join("程序.exe"), vec![0u8; 4096]).unwrap();
        std::fs::write(at.join("锁着.md"), "# 锁着\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(at.join("锁着.md"), std::fs::Permissions::from_mode(0o000)).unwrap();
        }
        let scanned = scan(root);
        assert_eq!(scanned.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["程序.exe", "笔记.md", "锁着.md"]);
        let of = |n: &str| scanned.iter().find(|s| s.name == n).unwrap();
        assert!(of("笔记.md").sha.is_some());
        assert!(of("程序.exe").sha.is_none() && of("程序.exe").format.is_none(), "收不了的格式不算摘要");
        // root 跑测试时权限挡不住读：那就只看它没让整份清单报错
        #[cfg(unix)]
        if std::fs::read(at.join("锁着.md")).is_err() {
            assert!(of("锁着.md").sha.is_none());
        }
        let text = run(&crate::kb::Borrowed(&c), &crate::paths::DataPaths::new(dir.join("data")), &p, "inbox_list", &serde_json::json!({}), NOW).unwrap();
        assert!(text.contains("有 3 份") && text.contains("- 笔记.md") && text.contains("Pith 收不了这种文件") && text.contains("- 锁着.md"), "{text}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(at.join("锁着.md"), std::fs::Permissions::from_mode(0o644)).unwrap();
        }
    }

    /// 软链接、藏起来的文件、指到项目外面的 `inbox/`：不读、不种、不往里放
    #[cfg(unix)]
    #[test]
    fn links_and_hidden_files_stay_out() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("inbox-links");
        let c = memory_db();
        let data = crate::paths::DataPaths::new(dir.join("data"));
        let p = project(&c, &dir.join("p"));
        let root = Path::new(&p.root);
        let at = inbox(root);
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.md"), "来源：紫色大象的密码\n").unwrap();
        std::fs::write(outside.join("paper.md"), "# 论文\n\n正文。\n").unwrap();
        // 写来源的 .md 是指到外面的软链接：不读它
        std::fs::write(at.join("报告.txt"), "报告的正文。").unwrap();
        symlink(outside.join("secret.md"), at.join("报告.txt.md")).unwrap();
        assert_eq!(side_path(&at, "报告.txt"), None);
        assert!(scan(root)[0].side.source.is_none());
        // 暂存箱里的软链接不算一份，点名也不种；藏起来的、带路径的名字也不种
        symlink(outside.join("paper.md"), at.join("论文.md")).unwrap();
        std::fs::write(at.join(".env.txt"), "KEY=1").unwrap();
        assert_eq!(names(root), ["报告.txt"]);
        for bad in ["论文.md", ".env.txt", "../outside/paper.md", "organized/x.md", ""] {
            assert!(prepare(&data.root, root, bad).is_err(), "{bad}");
        }
        // 放进来：藏起来的文件名不收；同名的悬空软链接算占着，不跟着它写到外面
        std::fs::write(dir.join(".secret.md"), "x").unwrap();
        assert!(add(&c, root, &dir.join(".secret.md"), "某处", None, NOW, &[]).unwrap_err().contains("藏起来"));
        symlink(outside.join("new.md"), at.join("新的.md")).unwrap();
        std::fs::write(dir.join("新的.md"), "# 新的\n\n一段。\n").unwrap();
        let got = add(&c, root, &dir.join("新的.md"), "某处", None, NOW, &[]).unwrap();
        assert_eq!(got.name.as_deref(), Some("新的 (2).md"));
        assert!(!outside.join("new.md").exists());
        // inbox/ 整个指到项目外面：扫不出东西，不往里放，不从里面种
        std::fs::rename(&at, dir.join("real-inbox")).unwrap();
        std::fs::write(outside.join("混进来的.md"), "# 混进来的\n").unwrap();
        symlink(&outside, &at).unwrap();
        assert!(scan(root).is_empty());
        std::fs::write(dir.join("又一份.md"), "# 又一份\n\n一段。\n").unwrap();
        assert!(add(&c, root, &dir.join("又一份.md"), "某处", None, NOW, &[]).unwrap_err().contains("指到项目外面"));
        assert!(!outside.join("又一份.md").exists());
        assert!(prepare(&data.root, root, "混进来的.md").err().is_some_and(|e| e.contains("指到项目外面")));
    }

    /// 种完挪不走（`inbox/organized` 那里是个文件）：种了就是种了，照实说文件还在原处，不报错
    #[test]
    fn a_planted_file_that_cannot_be_moved_is_still_planted() {
        let dir = temp_dir("inbox-stuck");
        let c = memory_db();
        let data = crate::paths::DataPaths::new(dir.join("data"));
        let p = project(&c, &dir.join("p"));
        let root = Path::new(&p.root);
        let at = inbox(root);
        std::fs::write(at.join("杂记.md"), "# 杂记\n\n不知道放哪。\n").unwrap();
        std::fs::write(at.join(ORGANIZED), "占着名字的文件").unwrap();
        let text = run(&crate::kb::Borrowed(&c), &data, &p, "inbox_plant", &serde_json::json!({ "name": "杂记.md", "kb": "" }), NOW).unwrap();
        assert!(text.contains("种进了「暂存箱」") && text.contains("文件没挪走，还在 inbox/杂记.md"), "{text}");
        assert!(at.join("杂记.md").is_file());
        assert_eq!(c.query_row("SELECT COUNT(*) FROM kb_materials WHERE title = '杂记'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        // 再列一次：它还在暂存箱里，标着已经在知识库里
        let listed = run(&crate::kb::Borrowed(&c), &data, &p, "inbox_list", &serde_json::json!({}), NOW).unwrap();
        assert!(listed.contains("- 杂记.md") && listed.contains("已经在「暂存箱」里"), "{listed}");
        // 能挪了：再种一次是「已经有一样的」，挪走
        std::fs::remove_file(at.join(ORGANIZED)).unwrap();
        let again = run(&crate::kb::Borrowed(&c), &data, &p, "inbox_plant", &serde_json::json!({ "name": "杂记.md", "kb": "" }), NOW).unwrap();
        assert!(again.contains("文件挪到了 inbox/organized/2026-12-04/杂记.md"), "{again}");
        assert!(names(root).is_empty());
    }
}
