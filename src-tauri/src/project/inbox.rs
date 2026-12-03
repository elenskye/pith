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
    /// 挪到哪了（相对项目主文件夹）
    pub moved_to: String,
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

/// 一份文件写来源的 `.md`（有的话）
fn side_path(dir: &Path, name: &str) -> Option<PathBuf> {
    let a = dir.join(format!("{name}.md"));
    if a.is_file() {
        return Some(a);
    }
    if name.ends_with(".md") {
        return None;
    }
    let stem = Path::new(name).file_stem()?.to_string_lossy().into_owned();
    let b = dir.join(format!("{stem}.md"));
    b.is_file().then_some(b)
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

fn sha_of(path: &Path) -> Result<(String, u64), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("读不了 {}：{e}", path.file_name().unwrap_or_default().to_string_lossy()))?;
    Ok((zotero_import::util::sha256_hex(&bytes), bytes.len() as u64))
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

/// 列出来。`kbs`：「已经在知识库里」只看这几个库（None = 全部）
pub fn list(c: &Connection, root: &Path, kbs: Option<&[String]>) -> Result<Vec<Entry>, String> {
    let dir = inbox(root);
    let mut out = Vec::new();
    for name in names(root) {
        let path = dir.join(&name);
        let (sha, bytes) = sha_of(&path)?;
        let side = side_path(&dir, &name).and_then(|p| std::fs::read_to_string(p).ok()).map(|t| read_side(&t)).unwrap_or_default();
        out.push(Entry { format: Format::of(&name).map(|f| f.label().to_string()), known: known(c, &sha, kbs)?, name, bytes, source: side.source, note: side.note });
    }
    Ok(out)
}

/// 不重名的名字：「报告.pdf」「报告 (2).pdf」……
fn free_name(dir: &Path, name: &str) -> String {
    if !dir.join(name).exists() && !dir.join(format!("{name}.md")).exists() {
        return name.to_string();
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name.to_string());
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..)
        .map(|i| format!("{stem} ({i}){ext}"))
        .find(|n| !dir.join(n).exists() && !dir.join(format!("{n}.md")).exists())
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
    let format = Format::of(&name).ok_or_else(|| format!("Pith 的知识库收不了「{name}」这种文件：收 PDF、Word、EPUB、Markdown、txt、RTF、网页（.html）、字幕、图片。"))?;
    if meta.len() > format.max_bytes() {
        return Err(format!("「{name}」太大了（{} MB），{}最大 {} MB。", meta.len() / 1_000_000, format.label(), format.max_bytes() / 1_000_000));
    }
    let (sha, _) = sha_of(file)?;
    let dir = inbox(root);
    for n in names(root) {
        if sha_of(&dir.join(&n)).is_ok_and(|(s, _)| s == sha) {
            return Ok(Added { status: "same".into(), name: Some(n), known: None });
        }
    }
    if let Some(k) = known(c, &sha, Some(kbs))? {
        return Ok(Added { status: "known".into(), name: None, known: Some(k) });
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了 inbox/：{e}"))?;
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

/// 一份种进 `kb`（库的 uid），种完挪到 `inbox/organized/<日期>/`。在库的锁里调；`data` 是 Pith 的数据目录
pub fn plant(c: &Connection, data: &crate::paths::DataPaths, root: &Path, name: &str, kb: &str, now: &str) -> Result<Planted, String> {
    let dir = inbox(root);
    if name.is_empty() || name.contains('/') || name.starts_with('.') || !names(root).iter().any(|n| n == name) {
        return Err(format!("暂存箱里没有「{name}」。用 inbox_list 看有哪些。"));
    }
    let path = dir.join(name);
    if std::fs::symlink_metadata(&path).map_err(err)?.file_type().is_symlink() {
        return Err(format!("「{name}」是软链接，不种。"));
    }
    let kb_name: String = c.query_row("SELECT name FROM knowledge_bases WHERE uid = ?1", [kb], |r| r.get(0)).optional().map_err(err)?.ok_or("这个知识库不存在了。")?;
    let read = files::read(&path)?;
    files::store_at(&data.root).put(&read.bytes, &read.ext)?;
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
    // 挪走：连写来源的 .md
    let day = now.get(..10).unwrap_or(now);
    let to_dir = dir.join(ORGANIZED).join(day);
    std::fs::create_dir_all(&to_dir).map_err(|e| format!("建不了 inbox/organized/：{e}"))?;
    let side = side_path(&dir, name);
    let to = free_name(&to_dir, name);
    std::fs::rename(&path, to_dir.join(&to)).map_err(|e| format!("挪不走「{name}」：{e}"))?;
    if let Some(s) = side {
        let _ = std::fs::rename(&s, to_dir.join(format!("{to}.md")));
    }
    let moved = to_dir.join(&to);
    c.execute("UPDATE kb_files SET path = ?2 WHERE path = ?1", [path.to_string_lossy(), moved.to_string_lossy()]).map_err(err)?;
    Ok(Planted { name: name.to_string(), status: got.status, material: format!("M{id}"), title: m.title, kb: kb_name, moved_to: format!("{DIR}/{ORGANIZED}/{day}/{to}") })
}

/// `inbox_list` 写给模型看：每份一行，后面附能种进的库（项目引用的在前）
fn list_text(c: &Connection, p: &crate::project::store::Project) -> Result<String, String> {
    let entries = list(c, Path::new(&p.root), None)?;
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

/// 项目工具 `inbox_list`、`inbox_plant`（App 和测试的 Env 都走这里）
pub fn call(c: &Connection, data: &crate::paths::DataPaths, p: &crate::project::store::Project, name: &str, input: &serde_json::Value, now: &str) -> Result<String, String> {
    if name == "inbox_list" {
        return list_text(c, p);
    }
    let s = |k: &str| input.get(k).and_then(serde_json::Value::as_str).unwrap_or("").trim().to_string();
    let uid = kb_for(c, &s("kb"), now)?;
    let got = plant(c, data, Path::new(&p.root), &s("name"), &uid, now)?;
    let how = match got.status.as_str() {
        "new" => "种进了",
        "updated" => "更新了",
        _ => "知识库里已经有一样的，放进了",
    };
    Ok(format!("「{}」{how}「{}」（{}《{}》），文件挪到了 {}。", got.name, got.kb, got.material, got.title, got.moved_to))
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
}
