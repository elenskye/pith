//! Studio 的派生索引：按词找 Markdown，只给笔记存本机向量；记下每份文件里写的线（双链、原文编号、对话写出的笔记），
//! 脉（`graph`）照它现算。报告、导图、演示、实验也进这里。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::Studio;
use crate::common::{Tx, err};
use crate::kb::index::sig;
use crate::local::{LocalModels, ServiceModel, Svc, embed};
use crate::notes::{log, markdown};
use crate::search::{self, index_text};

pub(crate) const CREATE: &str = "
CREATE TABLE search.studio_files (
    path TEXT PRIMARY KEY, root TEXT NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL,
    size INTEGER NOT NULL, mtime TEXT NOT NULL, hash INTEGER NOT NULL,
    note TEXT, claim TEXT NOT NULL, answers TEXT NOT NULL,
    edits INTEGER NOT NULL DEFAULT 0, as_of TEXT, supersedes TEXT NOT NULL DEFAULT '',
    created TEXT NOT NULL DEFAULT ''
);
CREATE TABLE search.studio_links (
    path TEXT NOT NULL, kind TEXT NOT NULL, target TEXT NOT NULL
);
CREATE INDEX search.studio_links_path ON studio_links(path);
CREATE VIRTUAL TABLE search.studio_fts USING fts5(
    title, conclusion, body, raw UNINDEXED, tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TABLE search.studio_vecs (
    path TEXT NOT NULL, slot TEXT NOT NULL, model TEXT NOT NULL, sig INTEGER NOT NULL, vec BLOB NOT NULL,
    PRIMARY KEY (path, slot)
);";

const CONTENT_VERSION: i64 = 5;

pub(crate) fn content_outdated(c: &Connection) -> Result<bool, String> {
    let exists: bool = c.query_row("SELECT EXISTS (SELECT 1 FROM search.sqlite_master WHERE name = 'studio_content')", [], |r| r.get(0)).map_err(err)?;
    if !exists { return Ok(true); }
    let version: i64 = c.query_row("SELECT version FROM search.studio_content", [], |r| r.get(0)).map_err(err)?;
    Ok(version < CONTENT_VERSION)
}

pub(crate) const TREES: [&str; 7] = ["Notes", "Chats", "Skills", "Reports", "Maps", "Decks", crate::lab::TREE];
/// 3.2.0 做激活时重新量。
const SIMILAR_MIN: f32 = 0.75;

pub(crate) fn open(data: &Path) -> Result<Connection, String> {
    let c = Connection::open_in_memory().map_err(err)?;
    c.busy_timeout(Duration::from_secs(5)).map_err(err)?;
    search::attach(&c, &crate::paths::DataPaths::new(data.to_path_buf()).search_db)?;
    Ok(c)
}

pub(crate) fn chat_id(id: &str) -> bool {
    id.strip_prefix("c-").is_some_and(|tail| crate::notes::id_parts(&format!("n-{tail}")).is_some())
}

pub(crate) fn duplicate_ids(c: &Connection, studio: &Studio) -> Result<std::collections::HashSet<String>, String> {
    let mut st = c.prepare("SELECT note FROM search.studio_files WHERE root = ?1 AND note IS NOT NULL GROUP BY note HAVING COUNT(*) > 1").map_err(err)?;
    st.query_map([studio.root.to_string_lossy()], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

pub(crate) fn visible(rel: &str) -> bool {
    rel.split('/').all(|s| !s.starts_with('.') && !s.contains('\\'))
}

pub(crate) fn is_ppt(rel: &str) -> bool {
    Path::new(rel).extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx"))
}

pub(crate) fn kind(rel: &str) -> Option<&'static str> {
    if !visible(rel) { return None; }
    let (tree, _) = rel.split_once('/')?;
    let path = Path::new(rel);
    match tree {
        "Notes" | "Chats" if path.extension()?.eq_ignore_ascii_case("md") => Some(if tree == "Notes" { "note" } else { "chat" }),
        "Skills" if path.file_name()?.eq("SKILL.md") => Some("skill"),
        "Reports" if path.extension()?.eq_ignore_ascii_case("md") => Some("report"),
        "Decks" if rel.matches('/').count() == 2 => {
            let (name, file) = crate::decks::split_ref(rel).ok()?;
            (!file.starts_with("~$") && (matches!(file, "大纲.md" | "设计说明.md") || crate::decks::version_number(name, file).is_some())).then_some("deck")
        }
        // 导图：只认 `Maps/<名>/content.json`（包里 XMind 的 metadata、manifest 和别的文件、说明都不算）；
        // 顶层单个 `Maps/<名>.json` 是早先的写法，照旧认
        "Maps" if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("json"))
            && match rel.matches('/').count() {
                1 => true,
                2 => path.file_name()?.eq(crate::maps::CONTENT),
                _ => false,
            } => Some("map"),
        crate::lab::TREE if crate::lab::net::is_spec(rel) => Some("lab"),
        _ => None,
    }
}

fn heading(body: &str) -> Option<&str> {
    let mut fence = None;
    let mut previous = "";
    for raw in body.lines() {
        let line = raw.trim_start_matches(' ');
        if raw.len() - line.len() > 3 {
            previous = "";
            continue;
        }
        let ch = line.as_bytes().first().copied().unwrap_or_default();
        let run = line.bytes().take_while(|&b| b == ch).count();
        if let Some((open, width)) = fence {
            if ch == open && run >= width && line[run..].trim().is_empty() {
                fence = None;
            }
        } else if matches!(ch, b'`' | b'~') && run >= 3 {
            fence = Some((ch, run));
        } else if ch == b'#' && (1..=6).contains(&run) && line[run..].starts_with([' ', '\t']) {
            let title = line[run..].trim_end();
            let stripped = title.trim_end_matches('#');
            let title = if stripped.ends_with([' ', '\t']) { stripped.trim() } else { title.trim() };
            if !title.is_empty() {
                return Some(title);
            }
        } else if matches!(ch, b'=' | b'-') && line[run..].trim().is_empty() && !previous.is_empty() {
            return Some(previous);
        }
        previous = if fence.is_none() && !matches!(ch, b'`' | b'~') { line.trim() } else { "" };
    }
    None
}

/// 不沿软链接读文件，也不把不可读的目录误当成已删除。
pub(crate) fn current(studio: &Studio, rel: &str) -> io::Result<Option<(PathBuf, fs::Metadata)>> {
    let mut path = studio.root.clone();
    let mut meta = None;
    for part in rel.split('/') {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(m) if !m.is_symlink() => meta = Some(m),
            Ok(_) => return Ok(None),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    Ok(meta.map(|m| (path, m)))
}

/// 外面只改了大小写：路径里有一段在磁盘上没有一字不差的目录项、却有只差大小写的（大小写不敏感的卷上旧拼法也 stat 得到），
/// 交回 false，当这条路径已经不在。别的情形（不在、Unicode 归一的别名）交回 true，照旧由 `collect` 判断。
/// 读不了目录交回错误，不当成已删除。`seen`：读过的文件夹里有哪些名字
fn exact_case(studio: &Studio, rel: &str, seen: &mut HashMap<PathBuf, Vec<String>>) -> io::Result<bool> {
    let mut dir = studio.root.clone();
    for part in rel.split('/') {
        if !seen.contains_key(&dir) {
            let names = match fs::read_dir(&dir) {
                Ok(entries) => entries.map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned())).collect::<io::Result<_>>()?,
                Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Ok(true),
                Err(e) => return Err(e),
            };
            seen.insert(dir.clone(), names);
        }
        let names = &seen[&dir];
        if !names.iter().any(|n| n == part) {
            let lower = part.to_lowercase();
            return Ok(!names.iter().any(|n| n.to_lowercase() == lower));
        }
        dir.push(part);
    }
    Ok(true)
}

/// 这个路径在一份提交稿里（`Reports/<名>/.pith/base.json` 是实际文件）：内容和终稿几乎一样，整个不收，按路径照样读得到
fn in_submission(studio: &Studio, rel: &str) -> io::Result<bool> {
    let Some(name) = rel.strip_prefix("Reports/").and_then(|rest| rest.split('/').next()) else { return Ok(false) };
    Ok(current(studio, &format!("Reports/{name}/.pith/base.json"))?.is_some_and(|(_, meta)| meta.is_file()))
}

pub(crate) fn collect(studio: &Studio, rel: &str, files: &mut BTreeMap<String, (PathBuf, fs::Metadata)>) -> io::Result<()> {
    if !visible(rel) || files.contains_key(rel) || in_submission(studio, rel)? {
        return Ok(());
    }
    let Some((path, meta)) = current(studio, rel)? else { return Ok(()) };
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            if let Some(name) = entry.file_name().to_str() {
                collect(studio, &format!("{rel}/{name}"), files)?;
            }
        }
    } else if meta.is_file() && kind(rel).is_some() {
        files.insert(rel.into(), (path, meta));
    }
    Ok(())
}

struct Indexed {
    rowid: i64,
    kind: String,
    title: String,
    note: Option<String>,
    size: i64,
    mtime: String,
    hash: i64,
}

/// 调用方持有笔记写锁。范围可以是文件，也可以是目录（含已经删掉的）。
pub(crate) fn sync(c: &Connection, studio: &Studio, scopes: &[String], external: bool, reset: bool) -> Result<(), String> {
    sync_in(c, None, studio, scopes, external, reset)
}

/// 同 [`sync`]，外面改的记进日志；报告的章节另配一份能撤的快照
pub(crate) fn sync_outside(c: &Connection, data: &Path, studio: &Studio, scopes: &[String]) -> Result<(), String> {
    sync_in(c, Some(data), studio, scopes, true, false)
}

/// 索引里的全部章节
pub(crate) fn chapters(c: &Connection, studio: &Studio) -> Result<Vec<(String, i64)>, String> {
    let mut st = c.prepare("SELECT path, hash FROM search.studio_files WHERE root = ?1 AND kind = 'report'").map_err(err)?;
    st.query_map([studio.root.to_string_lossy()], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

fn sync_in(c: &Connection, data: Option<&Path>, studio: &Studio, scopes: &[String], external: bool, reset: bool) -> Result<(), String> {
    let upgrade = reset && TREES.iter().all(|tree| scopes.iter().any(|s| s == tree)) && content_outdated(c)?;
    let root = studio.root.to_string_lossy();
    let mut files = BTreeMap::new();
    // 去掉已经包含在上一级里的事件路径。
    let mut scopes: Vec<_> = scopes.iter().map(|scope| {
        if scope.starts_with("Decks/") { crate::graph::studio_key("deck", scope) } else { scope.clone() }
    }).collect();
    scopes.sort_unstable();
    let mut parents: Vec<String> = Vec::new();
    let mut names = HashMap::new();
    for scope in scopes {
        if !parents.iter().any(|p| Path::new(&scope).starts_with(p)) {
            // 名字要和磁盘上的一字不差：外面只改了大小写，旧拼法在大小写不敏感的卷上还能 stat 到，当已经不在
            if exact_case(studio, &scope, &mut names).map_err(err)? {
                collect(studio, &scope, &mut files).map_err(err)?;
            }
            parents.push(scope);
        }
    }
    // 每份稿的成品只收数字版号最大的一份，建立时间取最早的一版。
    let mut latest = HashMap::new();
    let mut born: HashMap<String, std::time::SystemTime> = HashMap::new();
    for (rel, (_, meta)) in &files {
        if let Ok((name, file)) = crate::decks::split_ref(rel)
            && let Some(v) = crate::decks::version_number(name, file)
        {
            let candidate = (v, rel.clone());
            if let Ok(at) = meta.created().or_else(|_| meta.modified()) {
                born.entry(name.to_string()).and_modify(|t| *t = at.min(*t)).or_insert(at);
            }
            latest.entry(name.to_string()).and_modify(|n: &mut (u64, String)| {
                if candidate > *n { *n = candidate.clone(); }
            }).or_insert(candidate);
        }
    }
    files.retain(|rel, _| {
        if let Ok((name, file)) = crate::decks::split_ref(rel)
            && let Some(v) = crate::decks::version_number(name, file)
        {
            return latest.get(name).is_some_and(|(version, path)| *version == v && path == rel);
        }
        true
    });
    let mut old = BTreeMap::new();
    {
        let mut st = c.prepare(
            "SELECT rowid, kind, title, note, size, mtime, hash, path FROM search.studio_files
              WHERE root = ?1 AND (path = ?2 OR (path >= ?2 || '/' AND path < ?2 || '0'))",
        ).map_err(err)?;
        for scope in &parents {
            for row in st.query_map(params![root, scope], |r| Ok((r.get::<_, String>(7)?, Indexed {
                rowid: r.get(0)?, kind: r.get(1)?, title: r.get(2)?, note: r.get(3)?, size: r.get(4)?, mtime: r.get(5)?, hash: r.get(6)?,
            }))).map_err(err)? {
                let (path, row) = row.map_err(err)?;
                old.insert(path, row);
            }
        }
    }

    // 拍快照要起 git，赶在写事务前面：开着它别的连接都写不进 `search.db`
    let (mut texts, mut shots) = match data {
        Some(data) if external => shoot(data, studio, &files, &old)?,
        _ => Default::default(),
    };
    // 写锁已经串行了文件表的读写，避免从旧的 SQLite 读快照升级成写事务。
    let tx = Tx::begin(c)?;
    if reset {
        tx.execute("DELETE FROM search.studio_vecs WHERE path IN (SELECT path FROM search.studio_files WHERE root <> ?1)", [&root]).map_err(err)?;
        tx.execute("DELETE FROM search.studio_links WHERE path IN (SELECT path FROM search.studio_files WHERE root <> ?1)", [&root]).map_err(err)?;
        tx.execute("DELETE FROM search.studio_fts WHERE rowid IN (SELECT rowid FROM search.studio_files WHERE root <> ?1)", [&root]).map_err(err)?;
        tx.execute("DELETE FROM search.studio_files WHERE root <> ?1", [&root]).map_err(err)?;
    }
    let (mut came, mut went) = (Vec::new(), Vec::new());
    // 只认记录里的旧稿名，并且旧路径消失、新路径此前未入索引。
    let mut renamed = HashMap::new();
    if external {
        for (rel, (path, _)) in &files {
            let Ok((name, file)) = crate::decks::split_ref(rel) else { continue };
            if is_ppt(rel) || old.contains_key(rel) { continue; }
            let Some(parent) = path.parent() else { continue };
            for previous in crate::decks::index_rename_sources(parent) {
                if previous == name { continue; }
                let from = format!("Decks/{previous}/{file}");
                if old.contains_key(&from) && !files.contains_key(&from) && (!exact_case(studio, &from, &mut names).map_err(err)? || !studio.root.join(&from).exists()) {
                    renamed.insert(rel.clone(), from);
                    break;
                }
            }
        }
    }
    let mut renamed_old = std::collections::HashSet::new();
    let mut owners = None;
    for (rel, (path, meta)) in files {
        let kind = kind(&rel).unwrap_or_default();
        let ppt = is_ppt(&rel);
        // 太大的实验不读
        let text = if ppt { Some(String::new()) } else if kind == "lab" && meta.len() > crate::lab::net::MOST { None } else {
            // 拍过的用拍的那份，读第二遍可能又变了
            match texts.remove(&rel).unwrap_or_else(|| fs::read_to_string(path)) {
                Ok(text) => Some(text),
                Err(e) if kind == "lab" && e.kind() != ErrorKind::NotFound => None,
                // 原地保存到一半、或刚改名的文件，交给下一次事件。
                Err(_) => {
                    old.remove(&rel);
                    continue;
                }
            }
        };
        let mut lab = if kind == "lab" { text.as_deref().and_then(crate::lab::net::words) } else { None };
        // 声明写坏了的：点还在，编号照上一次的（坏着改了名，照日志），旧的字不留；从没好过的不收
        if kind == "lab" && lab.is_none() {
            let id = match old.get(&rel) {
                Some(before) => before.note.clone(),
                None => match crate::lab::net::folder(&rel).and_then(|name| crate::lab::logged_id(studio, name)) {
                    None => continue,
                    id => id,
                },
            };
            lab = Some(crate::lab::net::Words { id, title: String::new(), body: String::new(), links: Vec::new() });
        }
        // 一个编号只记一份：没换成编号的副本先空着
        if let Some(lab) = &mut lab && let Some(id) = &lab.id {
            if owners.is_none() { owners = Some(crate::lab::twins::owners(&tx, studio)?); }
            if owners.as_ref().and_then(|o| o.get(id)).is_some_and(|name| Some(name.as_str()) != crate::lab::net::folder(&rel)) { lab.id = None; }
        }
        let size = meta.len() as i64;
        let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|t| t.as_nanos().to_string()).unwrap_or_default();
        let hash = if let Some(text) = text.as_deref().filter(|_| !ppt) { sig(text) } else { sig(&format!("{size}:{mtime}")) };
        let text = text.unwrap_or_default();
        let previous = old.remove(&rel);
        let fresh = previous.is_none();
        let unchanged = previous.as_ref().is_some_and(|row| row.hash == hash);
        // 原来那份没了，副本的编号这时才记上
        let same = |row: &Indexed| row.hash == hash && lab.as_ref().is_none_or(|lab| lab.id == row.note);
        if !upgrade && let Some(before) = previous.filter(same) {
            if (before.size, before.mtime) != (size, mtime.clone()) {
                tx.execute("UPDATE search.studio_files SET size = ?2, mtime = ?3 WHERE rowid = ?1", params![before.rowid, size, mtime]).map_err(err)?;
            }
            continue;
        }

        let json = kind == "map" && rel.to_ascii_lowercase().ends_with(".json");
        let map_text;
        let (head, body) = if json {
            map_text = json_text(&text);
            ("", map_text.as_str())
        } else if let Some(lab) = &lab {
            ("", lab.body.as_str())
        } else {
            markdown::split_head(&text).unwrap_or(("", &text))
        };
        let fields = markdown::yaml(head).unwrap_or(yaml_rust2::Yaml::Null);
        // 待办、问卷也在 `Notes/`，搜得到，不成脉上的点、不进激活和相似
        let kind = if kind == "note" && crate::notes::form::kind_of(&fields).is_some() { "form" } else { kind };
        let field = |key: &str| fields[key].as_str().map(str::trim).filter(|s| !s.is_empty());
        let path = Path::new(&rel);
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let title = match kind {
            "note" => field("claim"),
            "chat" | "report" | "form" => field("title").or_else(|| heading(body)),
            "deck" if ppt => path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()),
            "deck" => field("title").or_else(|| heading(body)),
            "map" => Some(crate::maps::name_from_path(&rel)),
            "lab" => lab.as_ref().map(|l| l.title.as_str()).filter(|t| !t.is_empty()).or_else(|| crate::lab::net::folder(&rel)),
            _ => field("name").or_else(|| path.parent()?.file_name()?.to_str()),
        }.unwrap_or(stem);
        // 实验这一列放它的编号
        let note = match &lab {
            Some(lab) => lab.id.as_deref(),
            None if kind == "chat" => field("id").filter(|id| chat_id(id)),
            None => matches!(kind, "note" | "form").then(|| field("id")).flatten(),
        };
        let claim = if kind == "note" { field("claim").unwrap_or_default() } else { "" };
        let answers = if kind == "note" {
            fields["answers"].as_vec().into_iter().flatten().filter_map(|y| y.as_str()).map(str::trim)
                .filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")
        } else {
            String::new()
        };
        let (edits, as_of, supersedes) = if kind == "note" {
            (fields["edits"].as_i64().unwrap_or(0), scalar(&fields["as_of"]), list(&fields["supersedes"]).join("\n"))
        } else {
            (0, None, String::new())
        };
        // 建立时间（脉按时间重放用）：头部的 created / started / saved，没写就用修改时间
        let created = if ppt { crate::decks::split_ref(&rel).ok().and_then(|(name, _)| born.get(name)).map(|t| crate::text::iso_of(*t)).unwrap_or_default() } else { ["created", "started", "saved", "date"].iter().find_map(|k| scalar(&fields[*k])).unwrap_or_else(|| meta.modified().map(crate::text::iso_of).unwrap_or_default()) };
        let rowid: i64 = tx.query_row(
            "INSERT INTO search.studio_files (path, root, kind, title, size, mtime, hash, note, claim, answers, edits, as_of, supersedes, created)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(path) DO UPDATE SET root = excluded.root, kind = excluded.kind, title = excluded.title,
                 size = excluded.size, mtime = excluded.mtime, hash = excluded.hash, note = excluded.note,
                 claim = excluded.claim, answers = excluded.answers, edits = excluded.edits, as_of = excluded.as_of,
                 supersedes = excluded.supersedes, created = CASE WHEN excluded.kind = 'deck' AND lower(excluded.path) LIKE '%.pptx' THEN MIN(studio_files.created, excluded.created) ELSE excluded.created END RETURNING rowid",
            params![rel, root, kind, title, size, mtime, hash, note, claim, answers, edits, as_of, supersedes, created], |r| r.get(0),
        ).map_err(err)?;
        tx.execute("DELETE FROM search.studio_links WHERE path = ?1", [&rel]).map_err(err)?;
        if kind != "skill" {
            let mut put = tx.prepare_cached("INSERT INTO search.studio_links (path, kind, target) VALUES (?1, ?2, ?3)").map_err(err)?;
            for (k, target) in lab.as_ref().map_or_else(|| links(kind, &fields, body), |l| l.links.clone()) {
                put.execute(params![rel, k, target]).map_err(err)?;
            }
        }
        tx.execute("DELETE FROM search.studio_fts WHERE rowid = ?1", [rowid]).map_err(err)?;
        // 按词找：笔记能回答的问题和题名同一栏（问题对问题），「结论 / Conclusion」一栏比正文重
        let conclusion = if kind == "note" { section(body, "conclusion") } else { String::new() };
        let indexed_title = if matches!(kind, "report" | "deck" | "lab") {
            let folder = crate::graph::studio_key(kind, &rel);
            let name = folder.split_once('/').map_or(folder.as_str(), |(_, n)| n);
            if title == name { title.to_string() } else { format!("{name}\n{title}") }
        } else { format!("{title}\n{answers}") };
        tx.execute("INSERT INTO search.studio_fts (rowid, title, conclusion, body, raw) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![rowid, index_text(&indexed_title), index_text(&conclusion), index_text(body), body]).map_err(err)?;
        if kind == "note" {
            tx.execute("DELETE FROM search.studio_vecs WHERE path = ?1 AND ((slot = 'claim' AND sig <> ?2) OR (slot = 'answers' AND sig <> ?3))",
                params![rel, sig(claim), sig(&answers)]).map_err(err)?;
        } else {
            tx.execute("DELETE FROM search.studio_vecs WHERE path = ?1", [&rel]).map_err(err)?;
        }
        if (external || reset) && !unchanged && !is_ppt(&rel) && !rel.starts_with("Chats/Pith/") {
            let own = crate::studio_watch::self_write(studio, &rel, Some(hash));
            if !own && let Some(from) = renamed.get(&rel) {
                renamed_old.insert(from.clone());
                if old.get(from).is_some_and(|b| b.hash == hash) { continue; }
            }
            came.push(Seen { kind: logged(kind), title: title.to_string(), note: note.map(str::to_string), hash, fresh, own, path: rel });
        }
    }
    for (rel, before) in old {
        tx.execute("DELETE FROM search.studio_vecs WHERE path = ?1", [&rel]).map_err(err)?;
        tx.execute("DELETE FROM search.studio_links WHERE path = ?1", [&rel]).map_err(err)?;
        tx.execute("DELETE FROM search.studio_fts WHERE rowid = ?1", [before.rowid]).map_err(err)?;
        tx.execute("DELETE FROM search.studio_files WHERE rowid = ?1", [before.rowid]).map_err(err)?;
        // 变成提交稿的文件还在，不记成删掉
        if (external || reset) && !is_ppt(&rel) && !rel.starts_with("Chats/Pith/") && !renamed_old.contains(&rel) && !in_submission(studio, &rel).map_err(err)? {
            let own = crate::studio_watch::self_write(studio, &rel, None);
            went.push(Seen { kind: logged(&before.kind), title: before.title, note: before.note, hash: before.hash, fresh: true, own, path: rel });
        }
    }
    if upgrade {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS search.studio_content (version INTEGER NOT NULL); DELETE FROM search.studio_content;").map_err(err)?;
        tx.execute("INSERT INTO search.studio_content VALUES (?1)", [CONTENT_VERSION]).map_err(err)?;
    }
    let mut entries = moves(&tx, studio, &mut came, &mut went, &mut names)?;
    // 同一份报告里内容没变、两边都只有一个候选的章节改名。旧树管旧名，新树管新名。
    if external {
        let mut removed = HashMap::new();
        for (i, chapter) in went.iter().enumerate().filter(|(_, s)| s.kind == "report" && !s.own) {
            removed.entry((log::folder_of(&chapter.path), chapter.hash)).and_modify(|slot| *slot = None).or_insert(Some(i));
        }
        let mut added = HashMap::new();
        for (i, chapter) in came.iter().enumerate().filter(|(_, s)| s.kind == "report" && s.fresh && !s.own) {
            added.entry((log::folder_of(&chapter.path), chapter.hash)).and_modify(|slot| *slot = None).or_insert(Some(i));
        }
        let mut paired = std::collections::HashSet::new();
        for ((folder, hash), position) in added {
            let (Some(i), Some(Some(j))) = (position, removed.get(&(folder, hash))) else { continue };
            let (from, to) = (&went[*j].path, &came[i].path);
            if let (Some(mut after), Some(before)) = (shots.remove(to), shots.remove(from)) {
                after.folders[0].before = before.folders[0].before.clone();
                after.files.extend(before.files);
                shots.insert(to.clone(), after);
            }
            paired.insert(from.clone());
            paired.insert(to.clone());
            entries.push((came[i].clone(), BTreeMap::from([(from.clone(), None), (to.clone(), Some(hash))])));
        }
        came.retain(|s| !paired.contains(&s.path));
        went.retain(|s| !paired.contains(&s.path));
    }
    // 没开着的时候的新增、删除不记，只记改名
    if external {
        entries.extend(came.into_iter().map(|s| (s, false)).chain(went.into_iter().map(|s| (s, true))).filter(|(s, _)| !s.own).map(|(s, gone)| {
            let hashes = BTreeMap::from([(s.path.clone(), (!gone).then_some(s.hash))]);
            (s, hashes)
        }));
    }
    if !entries.is_empty() {
        match log::recent_hashes(studio) {
            Ok(recent) => entries.retain(|(_, hashes)| hashes.iter().any(|(path, hash)| recent.get(path) != Some(hash))),
            Err(e) => eprintln!("Studio 日志没法核对近期写入：{e}"),
        }
    }
    // 先记日志再提交索引：记不上就整批退回，调用方重试时还看得出变了什么；提交失败重试时靠上面的核对不重记
    if !entries.is_empty() {
        let entries = entries.into_iter().map(|(Seen { kind, path, title, note, .. }, hashes)| Ok(log::LogEntry {
            id: crate::common::new_uid()?, at: crate::text::now_iso(), kind, title, note, deleted: hashes.values().all(Option::is_none), skill_manual: None,
            // 整个文件夹改名的一条里有好几章，跨着两个文件夹，配不了
            action: "external".into(), client: "外部".into(), model: String::new(), round: shots.remove(&path).filter(|r| r.files.len() == hashes.len()), undoes: None, merged: None, hashes, path,
        })).collect::<Result<Vec<_>, String>>()?;
        log::append_all(&mut log::open(studio)?, &entries)?;
    }
    tx.commit()
}

/// 读到的字（路径 → 内容）、快照（路径 → 一回）
type Shots = (HashMap<String, io::Result<String>>, HashMap<String, crate::project::undo::Round>);

/// 报告的章节在外面改了的，各配一份能撤的快照。Pith 自己写的、另一个进程刚记过的不拍：写的时候已经拍过
fn shoot(data: &Path, studio: &Studio, files: &BTreeMap<String, (PathBuf, fs::Metadata)>, old: &BTreeMap<String, Indexed>) -> Result<Shots, String> {
    let mut texts = HashMap::new();
    for (rel, (path, _)) in files.iter().filter(|(rel, _)| kind(rel) == Some("report")) {
        texts.insert(rel.clone(), fs::read_to_string(path));
    }
    let mut changed: Vec<(&str, Option<i64>)> = Vec::new();
    for (rel, text) in &texts {
        let Ok(text) = text else { continue };
        let hash = sig(text);
        if old.get(rel).is_none_or(|row| row.hash != hash) && !crate::studio_watch::self_write(studio, rel, Some(hash)) {
            changed.push((rel, Some(hash)));
        }
    }
    for rel in old.iter().filter(|(rel, row)| row.kind == "report" && !files.contains_key(*rel)).map(|(rel, _)| rel) {
        if !crate::studio_watch::self_write(studio, rel, None) && !in_submission(studio, rel).map_err(err)? {
            changed.push((rel, None));
        }
    }
    if !changed.is_empty() && let Ok(recent) = log::recent_hashes(studio) {
        changed.retain(|(rel, hash)| recent.get(*rel) != Some(hash));
    }
    let changed: Vec<_> = changed.into_iter().map(|(path, _)| crate::project::undo::Outside {
        path, was: old.get(path).map(|row| row.hash), now: texts.get(path).and_then(|t| t.as_deref().ok()),
    }).collect();
    let shots = crate::project::undo::outside(data, studio, &changed);
    Ok((texts, shots))
}

/// 笔记里某一栏的字（小标题中英都认，`notes::markdown::section_key`；结构照 `notes::markdown::structure`，和笔记校验同一套）
pub(crate) fn section(body: &str, key: &str) -> String {
    let (mut on, mut out) = (false, Vec::new());
    for (raw, line) in markdown::structure(body) {
        if let markdown::Line::Heading(title) = line {
            on = markdown::section_key(title) == Some(key);
            continue;
        }
        if on {
            out.push(raw);
        }
    }
    out.join("\n").trim().to_string()
}

/// 头部字段是一个值（YAML 把 2025 读成整数）
fn scalar(y: &yaml_rust2::Yaml) -> Option<String> {
    match y {
        yaml_rust2::Yaml::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        yaml_rust2::Yaml::Integer(n) => Some(n.to_string()),
        yaml_rust2::Yaml::Real(r) => Some(r.clone()),
        _ => None,
    }
}

/// 头部字段是一串（也认只写了一个的）
fn list(y: &yaml_rust2::Yaml) -> Vec<String> {
    match y.as_vec() {
        Some(v) => v.iter().filter_map(scalar).collect(),
        None => scalar(y).into_iter().collect(),
    }
}

/// 导图 JSON 里给人看的字：主题的 `title`、富文本的 `text`、备注的 `content`、`labels`（XMind 的编号、样式、类名不进索引），加主题挂的原文编号
fn json_text(text: &str) -> String {
    const KEYS: [&str; 4] = ["title", "text", "content", "labels"];
    fn strings(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::String(s) if !s.trim().is_empty() => out.push(s.trim().to_string()),
            serde_json::Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
            _ => {}
        }
    }
    fn walk(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            serde_json::Value::Object(o) => {
                for (k, x) in o {
                    if KEYS.contains(&k.as_str()) && !x.is_object() {
                        strings(x, out);
                    } else if k != "refs" {
                        walk(x, out);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
        walk(&v, &mut out);
    }
    // 主题挂的原文编号（真主题的 `pith.refs`，3.2.0 第 8 期）写成 [P12]，成脉里的线；扩展字段里同名的不算
    out.extend(crate::maps::sources::topic_refs(text).into_iter().map(|r| format!("[{r}]")));
    out.join("\n")
}

/// 这次同步里来了、没了的一份
#[derive(Clone)]
struct Seen {
    kind: String,
    path: String,
    title: String,
    note: Option<String>,
    hash: i64,
    /// 索引里原来没有这个路径
    fresh: bool,
    /// Pith 自己写的，写的时候已经记过日志
    own: bool,
}

type Moved = (Seen, BTreeMap<String, Option<i64>>);

/// 没了的和新来的是同一份：在外面改了名，记成一条，旧双链才认得出（`log::aliases`）。
/// 笔记、实验照编号认，导图、报告没有编号，照文件夹里的内容认；认不准的不猜，照一删一建记
fn moves(c: &Connection, studio: &Studio, came: &mut Vec<Seen>, went: &mut Vec<Seen>, names: &mut HashMap<PathBuf, Vec<String>>) -> Result<Vec<Moved>, String> {
    let mut out: Vec<Moved> = Vec::new();
    let mut at = 0;
    while at < went.len() {
        let gone = &went[at];
        let same = |s: &Seen| s.fresh && s.kind == gone.kind && s.note == gone.note;
        let Some(to) = came.iter().position(same).filter(|_| gone.note.is_some() && matches!(gone.kind.as_str(), "note" | "lab")) else {
            at += 1;
            continue;
        };
        let (gone, new) = (went.remove(at), came.remove(to));
        if !(gone.own && new.own) {
            let hashes = BTreeMap::from([(gone.path, None), (new.path.clone(), Some(new.hash))]);
            out.push((new, hashes));
        }
    }

    let key = |s: &Seen| crate::graph::studio_key(&s.kind, &s.path);
    let folders = |all: &[Seen]| {
        let mut out: BTreeMap<String, Vec<(String, i64)>> = BTreeMap::new();
        for s in all.iter().filter(|s| matches!(s.kind.as_str(), "map" | "report")) {
            let folder = key(s);
            let rest = s.path[folder.len()..].to_string();
            out.entry(folder).or_default().push((rest, s.hash));
        }
        out
    };
    // 旧文件夹整个没了，新文件夹整个是新来的
    let mut old = folders(went);
    for folder in old.keys().cloned().collect::<Vec<_>>() {
        let path = studio.root.join(&folder);
        if exact_case(studio, &folder, names).map_err(err)? && path.symlink_metadata().is_ok() {
            old.remove(&folder);
        }
    }
    let mut new = folders(came);
    // 这回没变的、只少了几份的，文件夹也早就在
    let mut inside = c.prepare("SELECT path FROM search.studio_files WHERE root = ?1 AND path >= ?2 || '/' AND path < ?2 || '0'").map_err(err)?;
    for folder in new.keys().cloned().collect::<Vec<_>>() {
        let rows = inside.query_map([studio.root.to_string_lossy().as_ref(), &folder], |r| r.get::<_, String>(0)).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
        if went.iter().any(|s| key(s) == folder) || !rows.iter().all(|path| came.iter().any(|s| s.fresh && s.path == *path)) {
            new.remove(&folder);
        }
    }
    let blank = sig("");
    let alike = |a: &[(String, i64)], b: &[(String, i64)]| a.iter().filter(|x| x.1 != blank && b.contains(x)).count();
    let tree = |s: &str| s.split('/').next().map(str::to_string);
    // 唯一最像的那个
    let best = |files: &[(String, i64)], folder: &str, among: &BTreeMap<String, Vec<(String, i64)>>| {
        let mut all: Vec<_> = among.iter().filter(|(other, _)| tree(other) == tree(folder))
            .map(|(other, theirs)| (alike(files, theirs), other.clone())).filter(|(n, _)| *n > 0).collect();
        all.sort();
        let (n, other) = all.pop()?;
        all.last().is_none_or(|(next, _)| *next < n).then_some(other)
    };
    let pairs: Vec<(String, String)> = old.iter().filter_map(|(from, files)| {
        let to = best(files, from, &new)?;
        (best(&new[&to], &to, &old)? == *from).then(|| (from.clone(), to))
    }).collect();
    for (from, to) in pairs {
        let (gone, rest) = std::mem::take(went).into_iter().partition(|s| key(s) == from);
        *went = rest;
        let (here, rest): (Vec<Seen>, _) = std::mem::take(came).into_iter().partition(|s| key(s) == to);
        *came = rest;
        let gone: Vec<Seen> = gone;
        if gone.iter().chain(&here).all(|s| s.own) {
            continue;
        }
        let hashes = gone.into_iter().map(|s| (s.path, None)).chain(here.iter().map(|s| (s.path.clone(), Some(s.hash)))).collect();
        if let Some(first) = here.into_iter().next() {
            let title = if first.kind == "map" { crate::maps::name_from_path(&to) } else { to.rsplit('/').next().unwrap_or(&to) }.to_string();
            out.push((Seen { title, ..first }, hashes));
        }
    }
    Ok(out)
}

/// 日志里待办、问卷也记成笔记（撤销、日志页照 `Notes/` 的办法认）
fn logged(kind: &str) -> String {
    if kind == "form" { "note" } else { kind }.to_string()
}

/// 一份文件里写的线（原样记下，脉现算时解析成点）：`wiki` 双链的目标、`cite` 原文编号（正文和头部 `sources`）、
/// `note` 对话头部 `notes` 里写出的笔记编号、`lab` 快照笔记头部的实验编号。实验的在 `lab::net::words`，另有 `attachment`、`file`
pub(crate) fn links(kind: &str, fields: &yaml_rust2::Yaml, body: &str) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
    let mut push = |k: &'static str, t: String| {
        if !out.iter().any(|(a, b)| *a == k && *b == t) {
            out.push((k, t));
        }
    };
    for l in markdown::wiki_links(body) {
        let t = match l.target {
            markdown::LinkTarget::File(t) | markdown::LinkTarget::Id(t) => t,
        };
        push("wiki", t.to_string());
    }
    for h in crate::kb::cite::handles(body) {
        push("cite", h.to_string());
    }
    for s in list(&fields["sources"]) {
        if let Some(h) = crate::kb::cite::Handle::parse(s.trim_matches(['[', ']'])) {
            push("cite", h.to_string());
        }
    }
    if kind == "chat" {
        for id in list(&fields["notes"]) {
            push("note", id);
        }
    }
    if kind == "note" && let Some(id) = fields["lab"]["id"].as_str() {
        push("lab", id.to_string());
    }
    if matches!(kind, "note" | "report" | "chat" | "deck") {
        out.extend(crate::address::body(body).into_iter().map(|key| ("url", key)));
    }
    out
}

type Slot = (String, String, String);

fn missing(c: &Connection, studio: &Studio, model: &str, only: Option<&str>) -> Result<Vec<Slot>, String> {
    let mut st = c.prepare(
        "WITH slots AS (
            SELECT path, 'claim' AS slot, claim AS text FROM search.studio_files WHERE root = ?1 AND claim <> ''
            UNION ALL
            SELECT path, 'answers', answers FROM search.studio_files WHERE root = ?1 AND answers <> ''
         )
         SELECT s.path, s.slot, s.text FROM slots s LEFT JOIN search.studio_vecs v
         ON v.path = s.path AND v.slot = s.slot AND v.model = ?2
         WHERE v.path IS NULL AND (?3 IS NULL OR s.path = ?3) ORDER BY s.path, s.slot",
    ).map_err(err)?;
    st.query_map(params![studio.root.to_string_lossy(), model, only], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 返回是否已经补齐。等本机服务时不占库锁；写回时检查这一栏的文字还在。
pub(crate) fn fill(c: &Connection, studio: &Studio, local: &LocalModels, path: Option<&str>, background: bool) -> Result<bool, String> {
    let model = if background { local.model(Svc::Embedding).ok() } else { local.running_model(Svc::Embedding) };
    let Some(mut model) = model else { return Ok(missing(c, studio, "", path)?.is_empty()) };
    let mut tag = model.vec_tag();
    let mut slots = missing(c, studio, &tag, path)?;
    if background && !slots.is_empty() {
        let Ok(active) = local.ensure(Svc::Embedding) else { return Ok(false) };
        model = active;
        if tag != model.vec_tag() {
            tag = model.vec_tag();
            slots = missing(c, studio, &tag, path)?;
        }
    }
    let mut complete = true;
    for batch in slots.chunks(embed::BATCH) {
        let texts: Vec<_> = batch.iter().map(|(_, _, text)| text.clone()).collect();
        match embed::embed(local, &model, &texts, None) {
            Ok(vectors) => store_vectors(c, studio, &model, batch, vectors)?,
            Err(_) if local.is_mock() && batch.len() > 1 => {
                for (slot, text) in batch.iter().zip(texts) {
                    match embed::embed(local, &model, &[text], None) {
                        Ok(vectors) => store_vectors(c, studio, &model, std::slice::from_ref(slot), vectors)?,
                        Err(_) => complete = false,
                    }
                }
            }
            Err(_) => return Ok(false),
        }
    }
    Ok(complete)
}

fn store_vectors(c: &Connection, studio: &Studio, model: &ServiceModel, slots: &[Slot], vectors: Vec<Vec<f32>>) -> Result<(), String> {
    let tx = Tx::begin(c)?;
    for ((path, slot, text), vector) in slots.iter().zip(vectors) {
        tx.execute(
            "INSERT OR REPLACE INTO search.studio_vecs (path, slot, model, sig, vec)
             SELECT path, ?2, ?3, ?4, ?5 FROM search.studio_files WHERE path = ?1 AND root = ?6
             AND CASE ?2 WHEN 'claim' THEN claim ELSE answers END = ?7",
            params![path, slot, model.vec_tag(), sig(text), embed::to_blob(&vector), studio.root.to_string_lossy(), text],
        ).map_err(err)?;
    }
    tx.commit()
}

#[derive(Serialize)]
pub(crate) struct Hit {
    pub(crate) kind: String,
    pub(crate) path: String,
    pub(crate) key: String,
    pub(crate) tool: &'static str,
    pub(crate) title: String,
    pub(crate) snippet: String,
    #[serde(skip)]
    pub(crate) note: Option<String>,
}

fn snippet_text(text: &str) -> String {
    static MARKERS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:>\s*|#{1,6}(?:\s+|$)|[-*+](?:\s+|$))+").unwrap());
    text.lines().map(|line| MARKERS.replace(line.trim_start(), ""))
        .collect::<Vec<_>>().join(" ").replace("[[", "").replace("]]", "")
        .split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `only`：只要这几行，照相关性排（放宽的查询里题名撞上一个词不算数，不先排笔记）
fn keyword(c: &Connection, studio: &Studio, query: &str, limit: usize, note: Option<(&str, &str)>, kinds: &[&str], only: Option<&[i64]>) -> Result<Vec<Hit>, String> {
    let kinds = serde_json::to_string(kinds).map_err(err)?;
    let only = only.map(serde_json::to_string).transpose().map_err(err)?;
    let mut st = c.prepare(
        "SELECT f.kind, f.path, f.title, f.note, f.rowid
           FROM search.studio_fts s JOIN search.studio_files f ON f.rowid = s.rowid
          WHERE f.root = ?1 AND studio_fts MATCH ?2 AND
                (?3 IS NULL OR (f.path <> ?3 AND (f.note IS NULL OR f.note <> ?4))) AND
                f.kind IN (SELECT value FROM json_each(?5)) AND
                (?6 IS NULL OR f.rowid IN (SELECT value FROM json_each(?6)))
          ORDER BY CASE WHEN ?6 IS NULL AND f.kind = 'note' AND f.rowid IN
                (SELECT rowid FROM search.studio_fts WHERE studio_fts MATCH 'title : (' || ?2 || ')')
                THEN 0 ELSE 1 END, bm25(studio_fts, 8, 4, 1), f.path",
    ).map_err(err)?;
    let (exclude, id) = note.unzip();
    let mut rows = st.query(params![studio.root.to_string_lossy(), query, exclude, id, kinds, only]).map_err(err)?;
    let mut excerpt = c.prepare(
        "SELECT snippet(studio_fts, 2, char(1), char(2), '…', 16), raw FROM search.studio_fts WHERE studio_fts MATCH ?1 AND rowid = ?2",
    ).map_err(err)?;
    let mut summary = |rowid: i64, title: &str| excerpt.query_row(params![query, rowid], |r| {
        let excerpt: String = r.get(0)?;
        let matched = excerpt.split_once('\x01').and_then(|(_, tail)| tail.split_once('\x02'))
            .and_then(|(hit, _)| hit.split_whitespace().next());
        Ok(if let Some(term) = matched {
            let raw: String = r.get(1)?;
            let raw = snippet_text(&raw);
            // 索引里是折过的字（简体、别的拼法）：在原文里照同一套规则找回来
            let offset = raw.find(term).or_else(|| {
                let (index, _) = search::locate(&raw.chars().collect::<Vec<_>>(), term)?;
                raw.char_indices().nth(index).map(|(i, _)| i)
            }).unwrap_or(0);
            let start = raw[..offset].char_indices().rev().nth(14).map_or(0, |(i, _)| i);
            let snippet: String = raw[start..].chars().take(90).collect();
            format!("{}{snippet}{}", if start > 0 { "…" } else { "" },
                if start + snippet.len() < raw.len() { "…" } else { "" })
        } else {
            snippet_text(title)
        })
    });
    // 先归并到点再取摘要：命中多的时候，排在后面的不用算
    let mut seen = std::collections::HashSet::new();
    let mut hits = Vec::new();
    while hits.len() < limit && let Some(r) = rows.next().map_err(err)? {
        let kind: String = r.get(0).map_err(err)?;
        let path: String = r.get(1).map_err(err)?;
        let key = crate::graph::studio_key(&kind, &path);
        if !seen.insert(key.clone()) { continue; }
        let title: String = r.get(2).map_err(err)?;
        let snippet = summary(r.get(4).map_err(err)?, &title).map_err(err)?;
        let title = if kind == "map" {
            crate::maps::name_from_path(&path).to_string()
        } else if matches!(kind.as_str(), "report" | "deck") && key != path {
            key.split_once('/').map_or(key.as_str(), |(_, n)| n).to_string()
        } else { title };
        let tool = if is_ppt(&path) { "ppt_read" } else { "pith_read" };
        hits.push(Hit { kind, path, key, tool, title, snippet, note: r.get(3).map_err(err)? });
    }
    Ok(hits)
}

pub(crate) fn query(c: &Connection, studio: &Studio, q: &str, limit: usize) -> Result<Vec<Hit>, String> {
    query_kind(c, studio, q, limit, None)
}

/// 按词找哪几种：不给就是 ⌘K 的种类（导图只给脉和激活）
pub(crate) fn query_kind(c: &Connection, studio: &Studio, q: &str, limit: usize, kind: Option<&str>) -> Result<Vec<Hit>, String> {
    match kind {
        Some(k) => query_kinds(c, studio, q, limit, &[k]),
        None => query_kinds(c, studio, q, limit, &["note", "form", "chat", "skill", "report", "deck", "lab"]),
    }
}

pub(crate) fn query_kinds(c: &Connection, studio: &Studio, q: &str, limit: usize, kinds: &[&str]) -> Result<Vec<Hit>, String> {
    let parsed = search::parse_query(q);
    if parsed.fts.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let hits = keyword(c, studio, &parsed.expr(), limit.min(100), None, kinds, None)?;
    // 带着章节号的整行标题：正文里的标题常常不带号，找不到就去掉号再找一遍
    match search::without_number(q) {
        Some(rest) if hits.is_empty() => keyword(c, studio, &search::parse_query(rest).expr(), limit.min(100), None, kinds, None),
        _ => Ok(hits),
    }
}

/// 按词放宽（整句找到的不够时接在后面用，`search::loose_query`）：命中几个词算几个
pub(crate) fn query_kinds_loose(c: &Connection, studio: &Studio, q: &str, limit: usize, kinds: &[&str]) -> Result<Vec<Hit>, String> {
    match search::loose_query(q) {
        Some(fts) if limit > 0 => keyword(c, studio, &fts, limit.min(100), None, kinds, None),
        _ => Ok(Vec::new()),
    }
}

/// 合并几路名次的常数（RRF）；每一路至少取几条
const RRF: f64 = 60.0;
const PER_LIST: usize = 20;
/// 笔记向量低于这个余弦的和问题无关（`docs/decisions/kb-chat.md`）
const NEAR_MIN: f32 = 0.45;

/// 给模型的搜索（`pith_search`）：整句、按词放宽、笔记的向量三路按名次合并。`near` 是向量的标签和问题的向量，没有就只按词
pub(crate) fn query_ranked(c: &Connection, studio: &Studio, q: &str, limit: usize, kinds: &[&str], near: Option<(&str, &[f32])>) -> Result<Vec<Hit>, String> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let depth = limit.max(PER_LIST);
    let mut lists = vec![query_kinds(c, studio, q, depth, kinds)?, scattered(c, studio, q, depth, kinds)?];
    if let Some((tag, v)) = near && kinds.contains(&"note") {
        lists.push(nearest(c, studio, tag, v, depth)?);
    }
    let mut merged: Vec<(f64, Hit)> = Vec::new();
    for list in lists {
        for (rank, hit) in list.into_iter().enumerate() {
            let score = 1.0 / (RRF + rank as f64 + 1.0);
            match merged.iter_mut().find(|(_, x)| x.key == hit.key) {
                Some((sum, _)) => *sum += score,
                None => merged.push((score, hit)),
            }
        }
    }
    // 同分的保持先来的在前：整句、放宽、向量
    merged.sort_by(|a, b| b.0.total_cmp(&a.0));
    let duplicates = duplicate_ids(c, studio)?;
    Ok(merged.into_iter().take(limit).map(|(_, mut hit)| {
        if hit.note.as_ref().is_some_and(|id| duplicates.contains(id)) { hit.note = None; }
        hit
    }).collect())
}

/// 放宽找到的，至少要命中四分之一的词（两个词以上的问法至少两个）：只撞上一个常见词的不给
fn scattered(c: &Connection, studio: &Studio, q: &str, limit: usize, kinds: &[&str]) -> Result<Vec<Hit>, String> {
    let terms = search::loose_terms(q);
    if terms.len() < 2 {
        return Ok(Vec::new());
    }
    let least = terms.len().div_ceil(4).max(2.min(terms.len() - 1));
    let mut found: HashMap<i64, usize> = HashMap::new();
    let mut st = c.prepare("SELECT rowid FROM search.studio_fts WHERE studio_fts MATCH ?1").map_err(err)?;
    for term in &terms {
        let mut rows = st.query([term]).map_err(err)?;
        while let Some(r) = rows.next().map_err(err)? {
            *found.entry(r.get(0).map_err(err)?).or_default() += 1;
        }
    }
    let only: Vec<i64> = found.into_iter().filter(|(_, n)| *n >= least).map(|(id, _)| id).collect();
    if only.is_empty() {
        return Ok(Vec::new());
    }
    keyword(c, studio, &terms.join(" OR "), limit.min(100), None, kinds, Some(&only))
}

/// 意思最近的笔记（一篇取 claim、answers 里高的那个），摘要是它能回答的第一个问题
fn nearest(c: &Connection, studio: &Studio, tag: &str, q: &[f32], keep: usize) -> Result<Vec<Hit>, String> {
    let root = studio.root.to_string_lossy();
    let mut st = c.prepare(
        "SELECT v.path, v.vec FROM search.studio_vecs v JOIN search.studio_files f ON f.path = v.path WHERE f.root = ?1 AND f.kind = 'note' AND v.model = ?2",
    ).map_err(err)?;
    let mut rows = st.query(params![root, tag]).map_err(err)?;
    let mut best: BTreeMap<String, f32> = BTreeMap::new();
    while let Some(row) = rows.next().map_err(err)? {
        let score = embed::dot(q, &embed::from_blob(row.get_ref(1).map_err(err)?.as_blob().map_err(err)?));
        if score >= NEAR_MIN {
            best.entry(row.get(0).map_err(err)?).and_modify(|x| *x = x.max(score)).or_insert(score);
        }
    }
    let mut best: Vec<(String, f32)> = best.into_iter().collect();
    best.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    best.truncate(keep);
    let mut st = c.prepare("SELECT title, note, answers FROM search.studio_files WHERE root = ?1 AND path = ?2").map_err(err)?;
    best.into_iter().map(|(path, _)| {
        st.query_row(params![root, path], |r| {
            let answers: String = r.get(2)?;
            Ok(Hit { kind: "note".into(), key: path.clone(), path: path.clone(), tool: "pith_read", title: r.get(0)?, snippet: snippet_text(answers.lines().next().unwrap_or_default()), note: r.get(1)? })
        }).map_err(err)
    }).collect()
}

pub(crate) fn similar(c: &Connection, studio: &Studio, path: &str, use_vectors: bool) -> Result<Vec<String>, String> {
    let Some((id, claim)): Option<(String, String)> = c.query_row(
        "SELECT note, claim FROM search.studio_files WHERE root = ?1 AND path = ?2 AND note IS NOT NULL",
        params![studio.root.to_string_lossy(), path], |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional().map_err(err)? else { return Ok(Vec::new()) };
    if use_vectors {
        let mut own = c.prepare("SELECT model, vec FROM search.studio_vecs WHERE path = ?1 ORDER BY slot DESC").map_err(err)?;
        let own: Vec<(String, Vec<f32>)> = own.query_map([path], |r| Ok((r.get(0)?, embed::from_blob(r.get_ref(1)?.as_blob()?))))
            .map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
        if let Some((tag, _)) = own.first() {
            // 没有编号的（外面放进来的）交回路径
            let mut st = c.prepare(
                "SELECT COALESCE(f.note, f.path), v.vec FROM search.studio_vecs v JOIN search.studio_files f ON f.path = v.path
                 WHERE f.root = ?1 AND f.kind = 'note' AND f.path <> ?2 AND (f.note IS NULL OR f.note <> ?3) AND v.model = ?4",
            ).map_err(err)?;
            let mut rows = st.query(params![studio.root.to_string_lossy(), path, id, tag]).map_err(err)?;
            let mut scores: HashMap<String, f32> = HashMap::new();
            let mut comparable = false;
            while let Some(row) = rows.next().map_err(err)? {
                comparable = true;
                let candidate = embed::from_blob(row.get_ref(1).map_err(err)?.as_blob().map_err(err)?);
                let score = own.iter().filter(|(model, _)| model == tag).map(|(_, v)| embed::dot(v, &candidate)).fold(0.0, f32::max);
                if score >= SIMILAR_MIN {
                    scores.entry(row.get(0).map_err(err)?).and_modify(|s| *s = s.max(score)).or_insert(score);
                }
            }
            if comparable {
                let mut scores: Vec<_> = scores.into_iter().collect();
                scores.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
                return Ok(scores.into_iter().take(5).map(|(id, _)| id).collect());
            }
        }
    }
    let fts = search::loose_query(&claim).unwrap_or_else(|| search::parse_query(&claim).expr());
    if fts.is_empty() {
        return Ok(Vec::new());
    }
    Ok(keyword(c, studio, &fts, 3, Some((path, &id)), &["note"], None)?.into_iter().map(|hit| hit.note.unwrap_or(hit.path)).collect())
}

#[tauri::command(async)]
pub fn studio_search(state: tauri::State<crate::AppState>, q: String, limit: Option<usize>) -> Result<Vec<Hit>, String> {
    state.with_db(|c| query(c, &crate::studio::resolve(c, &state.paths.root), &q, limit.unwrap_or(18)))
}

#[tauri::command(async)]
pub fn studio_open_file(app: crate::AppHandle, state: tauri::State<crate::AppState>, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let studio = state.studio();
    if !visible(&path) || studio.abs(&path).is_none() || kind(&path).is_none() {
        return Err("文件位置不对。".into());
    }
    let (file, _) = current(&studio, &path).map_err(err)?.filter(|(_, m)| m.is_file()).ok_or("找不到文件。")?;
    app.opener().open_path(file.to_string_lossy().into_owned(), None::<&str>).map_err(|e| format!("打不开文件：{e}"))
}
