//! 文件夹进知识库（1.3.0 第 5 期，`decisions/0044`）：一次性导入，不连着文件夹。
//!
//! - **先扫一遍列清单**（`scan`，不读内容、不改库）：每种几份、要读的（新的、改过的）、没改的几份、以前种过但原文件不在了的、
//!   跳过的和为什么（隐藏文件夹、`.git`、`node_modules`、软件包、替身、不认得的格式、太大的、空文件）。改没改按大小和修改时间看
//!   （和种进来时记的比），种的时候按内容（SHA-256）认：同样的内容就是那一份。
//! - **种进**（命令层 `kb_folder_plant`）：一份一份调 `kb::files`（读在锁外、存在锁里），能停；改过的重读（块按引擎的编号对回，
//!   没改的块 id 不变），新的加；原文件没了的材料留着，`kb_files.missing_at` 标出来（`mark_missing`，文件回来了清掉）。
//! - **导过的文件夹**记在 `kb_folders`（路径、上次种进哪个库、上次种完）：「种进来」里一键再导。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::files::{self, Format};
use crate::common::err;

/// 种文件夹的进度事件：{ folder, done, total, name }
pub const PROGRESS_EVENT: &str = "kb-folder-progress";

/// 正在种文件夹：一次只种一个、能停（App 管一份）
#[derive(Default)]
pub struct Run {
    pub stop: std::sync::atomic::AtomicBool,
    pub busy: std::sync::atomic::AtomicBool,
}

/// 种完（或出错）放开 `busy`
pub struct Busy<'a>(pub &'a std::sync::atomic::AtomicBool);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// 一次最多列多少份文件（再多的写进跳过）
pub const MAX_FILES: usize = 5000;
/// 往下最多几层
const MAX_DEPTH: usize = 16;
/// 不进去的文件夹（不是隐藏的）：名字 → 为什么
const SKIP_DIRS: [(&str, &str); 5] = [
    ("node_modules", "程序的依赖（node_modules）"),
    ("__MACOSX", "压缩包解开时留下的（__MACOSX）"),
    ("__pycache__", "程序的缓存（__pycache__）"),
    ("$RECYCLE.BIN", "回收站"),
    ("System Volume Information", "系统文件夹"),
];
/// 访达里显示成一个文件的软件包（扩展名）
const PACKAGES: [&str; 12] = ["app", "bundle", "framework", "photoslibrary", "pages", "numbers", "key", "xcodeproj", "xcworkspace", "rtfd", "fcpbundle", "logicx"];
/// 不列出来的杂文件
const JUNK: [&str; 4] = [".DS_Store", "Thumbs.db", "desktop.ini", "Icon\r"];

/// 扫一遍的清单
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    pub folder: String,
    /// 文件夹的名字
    pub name: String,
    /// 要读的：新的、改过的（按相对路径排）
    pub todo: Vec<Entry>,
    /// 种过、没改的几份
    pub same: usize,
    /// 每种几份（要读的 + 没改的），按份数多的在前
    pub kinds: Vec<KindCount>,
    /// 以前种过、原文件不在了（材料留着）
    pub missing: Vec<Gone>,
    /// 跳过的和为什么
    pub skipped: Vec<Skip>,
    /// 以前导过这个文件夹
    pub known: bool,
    /// 文件太多，只列了前 `MAX_FILES` 份
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub path: String,
    /// 相对文件夹的路径
    pub rel: String,
    /// 格式（界面上的名字：Markdown、PDF……）
    pub format: String,
    pub bytes: u64,
    /// new 新的 / changed 改过了
    pub status: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KindCount {
    pub label: String,
    pub count: usize,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Gone {
    pub rel: String,
    /// 那份材料的标题（材料拿掉了是空的）
    pub title: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Skip {
    pub rel: String,
    pub why: String,
}

/// 看到的一份文件
struct Seen {
    path: PathBuf,
    rel: String,
    format: Format,
    bytes: u64,
    modified: Option<String>,
}

/// 扫一遍（不读内容、不改库）
pub fn scan(c: &Connection, folder: &Path) -> Result<Scan, String> {
    let meta = std::fs::metadata(folder).map_err(|e| format!("文件夹打不开：{e}"))?;
    if !meta.is_dir() {
        return Err("这不是文件夹。".into());
    }
    let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
    let mut seen = Vec::new();
    let mut skipped = Vec::new();
    let mut truncated = false;
    walk(&folder, &folder, 0, &mut seen, &mut skipped, &mut truncated);
    seen.sort_by(|a, b| a.rel.cmp(&b.rel));
    skipped.sort_by(|a, b| a.rel.cmp(&b.rel));
    let mut out = Scan { folder: path_str(&folder), name: folder.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string(), skipped, truncated, ..Scan::default() };
    out.known = c.query_row("SELECT 1 FROM kb_folders WHERE path = ?1", [&out.folder], |_| Ok(())).optional().map_err(err)?.is_some();
    let mut kinds: Vec<KindCount> = Vec::new();
    let mut here: HashSet<String> = HashSet::new();
    for s in seen {
        let path = path_str(&s.path);
        here.insert(path.clone());
        let known: Option<(i64, Option<String>)> = c.query_row("SELECT bytes, modified FROM kb_files WHERE path = ?1 ORDER BY id LIMIT 1", [&path], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(err)?;
        let has_material = known.is_some() && files_material(c, &path)?;
        let status = match known {
            Some((bytes, modified)) if has_material && bytes as u64 == s.bytes && modified == s.modified => None,
            Some(_) if has_material => Some("changed"),
            _ => Some("new"),
        };
        let label = s.format.label().to_string();
        match kinds.iter_mut().find(|k| k.label == label) {
            Some(k) => k.count += 1,
            None => kinds.push(KindCount { label, count: 1 }),
        }
        match status {
            None => out.same += 1,
            Some(st) => out.todo.push(Entry { path, rel: s.rel, format: s.format.label().into(), bytes: s.bytes, status: st.into() }),
        }
    }
    kinds.sort_by(|a, b| b.count.cmp(&a.count).then(a.label.cmp(&b.label)));
    out.kinds = kinds;
    // 以前种过、这一次没看到、原文件也不在了
    for (path, title) in under(c, &out.folder)? {
        if !here.contains(&path) && !Path::new(&path).exists() {
            out.missing.push(Gone { rel: rel_of(&out.folder, &path), title });
        }
    }
    Ok(out)
}

/// 这条路径记过的本机文件还有没有材料（拿掉了的当新的）
fn files_material(c: &Connection, path: &str) -> Result<bool, String> {
    let ids: Vec<i64> = {
        let mut st = c.prepare("SELECT id FROM kb_files WHERE path = ?1").map_err(err)?;
        st.query_map([path], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    for id in ids {
        if let Some(f) = files::file(c, id)?
            && files::material_of(c, &f)?.is_some()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// 记在这个文件夹下面的本机文件：（路径, 材料标题）
fn under(c: &Connection, folder: &str) -> Result<Vec<(String, String)>, String> {
    let prefix = format!("{}/", folder.trim_end_matches('/'));
    let rows: Vec<i64> = {
        let mut st = c.prepare("SELECT id FROM kb_files WHERE substr(path, 1, length(?1)) = ?1 ORDER BY path").map_err(err)?;
        st.query_map([&prefix], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    let mut out = Vec::new();
    for id in rows {
        let Some(f) = files::file(c, id)? else { continue };
        let title = match files::material_of(c, &f)? {
            Some(uid) => super::store::material_get(c, &uid).map(|m| m.title).unwrap_or_default(),
            None => continue,
        };
        out.push((f.path, title));
    }
    Ok(out)
}

fn walk(root: &Path, dir: &Path, depth: usize, seen: &mut Vec<Seen>, skipped: &mut Vec<Skip>, truncated: &mut bool) {
    let rel = |p: &Path| p.strip_prefix(root).map(|r| r.to_string_lossy().to_string()).unwrap_or_else(|_| p.to_string_lossy().to_string());
    let Ok(rd) = std::fs::read_dir(dir) else {
        skipped.push(Skip { rel: rel(dir), why: "打不开（没有权限？）".into() });
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(ft) = e.file_type() else { continue };
        if JUNK.contains(&name.as_str()) || name.starts_with("~$") {
            continue;
        }
        if ft.is_symlink() {
            skipped.push(Skip { rel: rel(&path), why: "替身（链接），不跟进去".into() });
            continue;
        }
        if ft.is_dir() {
            let ext = Path::new(&name).extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
            let why = if name == ".git" {
                Some("Git 仓库的记录（.git）".to_string())
            } else if name.starts_with('.') {
                Some("隐藏文件夹".to_string())
            } else if let Some((_, w)) = SKIP_DIRS.iter().find(|(n, _)| *n == name) {
                Some(w.to_string())
            } else if PACKAGES.contains(&ext.as_str()) {
                Some(format!("软件包（.{ext}，访达里是一个文件）"))
            } else if depth + 1 > MAX_DEPTH {
                Some(format!("太深了（超过 {MAX_DEPTH} 层）"))
            } else {
                None
            };
            match why {
                Some(why) => skipped.push(Skip { rel: rel(&path), why }),
                None => walk(root, &path, depth + 1, seen, skipped, truncated),
            }
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        if name.starts_with('.') {
            skipped.push(Skip { rel: rel(&path), why: "隐藏文件".into() });
            continue;
        }
        let Some(format) = Format::of(&name) else {
            let ext = Path::new(&name).extension().and_then(|x| x.to_str()).map(|x| format!("（.{}）", x.to_ascii_lowercase())).unwrap_or_default();
            skipped.push(Skip { rel: rel(&path), why: format!("不认得的格式{ext}") });
            continue;
        };
        let Ok(meta) = e.metadata() else {
            skipped.push(Skip { rel: rel(&path), why: "读不了".into() });
            continue;
        };
        if meta.len() == 0 {
            skipped.push(Skip { rel: rel(&path), why: "空文件".into() });
            continue;
        }
        if meta.len() > format.max_bytes() {
            skipped.push(Skip { rel: rel(&path), why: format!("太大了（超过 {} MB）", format.max_bytes() / 1024 / 1024) });
            continue;
        }
        if seen.len() >= MAX_FILES {
            *truncated = true;
            skipped.push(Skip { rel: rel(&path), why: format!("文件太多，一次只列前 {MAX_FILES} 份") });
            continue;
        }
        seen.push(Seen { path: path.clone(), rel: rel(&path), format, bytes: meta.len(), modified: meta.modified().ok().map(files::iso) });
    }
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn rel_of(folder: &str, path: &str) -> String {
    path.strip_prefix(folder).map(|r| r.trim_start_matches('/').to_string()).unwrap_or_else(|| path.to_string())
}

/// 种之前：记下这个文件夹（再导时认得出），这一次种进哪个库
pub fn remember(c: &Connection, folder: &str, kb: &str, now: &str) -> Result<i64, String> {
    c.execute(
        "INSERT INTO kb_folders (path, kb, added_at) VALUES (?1, ?2, ?3) ON CONFLICT (path) DO UPDATE SET kb = excluded.kb",
        params![folder, kb, now],
    )
    .map_err(err)?;
    c.query_row("SELECT id FROM kb_folders WHERE path = ?1", [folder], |r| r.get(0)).map_err(err)
}

/// 种完（停下的也算）
pub fn planted(c: &Connection, folder: &str, now: &str) -> Result<(), String> {
    c.execute("UPDATE kb_folders SET planted_at = ?2 WHERE path = ?1", params![folder, now]).map_err(err)?;
    Ok(())
}

/// 原文件不在了的标出来（文件回来了清掉），返回现在标着的几份
pub fn mark_missing(c: &Connection, folder: &str, now: &str) -> Result<usize, String> {
    let prefix = format!("{}/", folder.trim_end_matches('/'));
    let rows: Vec<(i64, String, Option<String>)> = {
        let mut st = c.prepare("SELECT id, path, missing_at FROM kb_files WHERE substr(path, 1, length(?1)) = ?1").map_err(err)?;
        st.query_map([&prefix], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    let mut n = 0;
    for (id, path, was) in rows {
        let gone = !Path::new(&path).exists();
        match (gone, was.is_some()) {
            (true, false) => {
                c.execute("UPDATE kb_files SET missing_at = ?2 WHERE id = ?1", params![id, now]).map_err(err)?;
            }
            (false, true) => {
                c.execute("UPDATE kb_files SET missing_at = NULL WHERE id = ?1", [id]).map_err(err)?;
            }
            _ => {}
        }
        n += usize::from(gone);
    }
    Ok(n)
}

/// 导过的一个文件夹（「种进来」里一键再导）
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub path: String,
    pub name: String,
    /// 上次种进哪个库
    pub kb: String,
    pub added_at: String,
    pub planted_at: Option<String>,
    /// 现在还在知识库里的几份、原文件不在了的几份
    pub files: i64,
    pub missing: i64,
    /// 文件夹本身还在不在
    pub exists: bool,
}

pub fn list(c: &Connection) -> Result<Vec<Folder>, String> {
    let rows: Vec<(String, String, String, Option<String>)> = {
        let mut st = c.prepare("SELECT path, kb, added_at, planted_at FROM kb_folders ORDER BY COALESCE(planted_at, added_at) DESC, id DESC").map_err(err)?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    let mut out = Vec::new();
    for (path, kb, added_at, planted_at) in rows {
        let prefix = format!("{}/", path.trim_end_matches('/'));
        let (files, missing): (i64, i64) = c
            .query_row("SELECT COUNT(*), COALESCE(SUM(missing_at IS NOT NULL), 0) FROM kb_files WHERE substr(path, 1, length(?1)) = ?1", [&prefix], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        let name = Path::new(&path).file_name().and_then(|n| n.to_str()).unwrap_or(&path).to_string();
        out.push(Folder { exists: Path::new(&path).is_dir(), path, name, kb, added_at, planted_at, files, missing });
    }
    Ok(out)
}

/// 不再记这个文件夹（种进来的材料不动）
pub fn forget(c: &Connection, folder: &str) -> Result<(), String> {
    c.execute("DELETE FROM kb_folders WHERE path = ?1", [folder]).map_err(err)?;
    Ok(())
}

/// 种一份本机文件（读在锁外面，存在锁里、一个事务）；种不了的写明为什么
pub fn plant_one(state: &crate::AppState, kb: &str, p: &str) -> files::Planted {
    plant_one_with(state, kb, p, &std::cell::Cell::new(false))
}

/// 一批里种几份：`backed` 记这一批做过「导入前」备份没有（1.3.5 审查：以前每本 EPUB 各做一份整库备份，
/// 种一个有好几本书的文件夹要写好几份、卡住界面，还把这一批开头的那份备份挤掉了）
pub fn plant_one_with(state: &crate::AppState, kb: &str, p: &str, backed: &std::cell::Cell<bool>) -> files::Planted {
    let path = PathBuf::from(p);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(p).to_string();
    let done = files::read(&path).and_then(|r| {
        files::store_at(&state.paths.root).put(&r.bytes, &r.ext)?;
        state.with_db(|c| {
            // 书（EPUB）照概念研究的规矩先做一份「导入前」备份：要在事务外面（`VACUUM INTO` 不能在事务里跑）
            if r.book.is_some() && !backed.get() {
                crate::import::backup_before(c, &state.paths.backups)?;
                backed.set(true);
            }
            let tx = crate::common::Tx::begin(c)?;
            let planted = files::plant(c, &state.paths.root, &r, kb, &crate::text::now_iso())?;
            tx.commit()?;
            Ok(planted)
        })
    });
    done.unwrap_or_else(|e| files::Planted { name, status: "failed".into(), material: None, error: Some(e) })
}

/// 种完一个文件夹
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    pub planted: Vec<files::Planted>,
    /// 点了停：后面还有几份没种
    pub stopped: bool,
    pub left: usize,
    /// 原文件不在了的几份（材料留着、标出来）
    pub missing: usize,
}

/// 种进一个文件夹的清单：先做「导入前」备份、记下文件夹，一份一份种（`progress(已种几份, 一共几份, 这一份的名字)`），
/// `stop` 置上就在下一份之前停；最后标出原文件不在了的
pub fn plant_all(state: &crate::AppState, folder: &str, kb: &str, paths: &[String], stop: &std::sync::atomic::AtomicBool, progress: &mut dyn FnMut(usize, usize, &str)) -> Result<Done, String> {
    let now = crate::text::now_iso;
    state.with_db(|c| {
        if !paths.is_empty() {
            crate::import::backup_before(c, &state.paths.backups)?;
        }
        remember(c, folder, kb, &now())?;
        Ok(())
    })?;
    let total = paths.len();
    let mut planted = Vec::new();
    let mut stopped = false;
    // 开头已经备份过了
    let backed = std::cell::Cell::new(true);
    for p in paths {
        if stop.load(std::sync::atomic::Ordering::SeqCst) {
            stopped = true;
            break;
        }
        let name = Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or(p).to_string();
        progress(planted.len(), total, &name);
        planted.push(plant_one_with(state, kb, p, &backed));
    }
    progress(planted.len(), total, "");
    let missing = state.with_db(|c| {
        let n = mark_missing(c, folder, &now())?;
        self::planted(c, folder, &now())?;
        Ok(n)
    })?;
    Ok(Done { left: total - planted.len(), planted, stopped, missing })
}
