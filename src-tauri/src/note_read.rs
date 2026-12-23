//! 阅读器读 Studio 里的一份 Markdown（笔记、外部各家的对话摘要、技能和它附的 `.md`）：头部拆成字段，正文原样，双链各指哪个点。
//!
//! 只读。位置必须在 Studio 里、逐级不是软链接、不是隐藏的（`studio_index::current`、`visible`）。
//! 双链照脉的规则认（`graph::Names`）：脉上能连的，阅读器里就能点。

use std::collections::BTreeMap;
use std::io::Read;

use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use yaml_rust2::Yaml;

use crate::Studio;
use crate::common::err;
use crate::graph::{self, Names};
use crate::notes::markdown::{self, LinkTarget};
use crate::pith_tools::Family;
use crate::studio_index::{current, kind, visible};

/// 一份最多读多大：正常的笔记几 KB，长对话的全文几百 KB
const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// 双链指的点，`kind`、`key` 同脉上的点
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Link {
    pub kind: String,
    pub key: String,
    pub title: String,
}

#[derive(Serialize, Debug)]
pub struct NoteDoc {
    pub path: String,
    /// 待办、问卷：`Notes/` 里这个编号只有这一份（直接扫文件，不看索引）。界面照它认改了名的是不是同一份
    pub sole: bool,
    /// 这份的版本，填待办、问卷时交回来核对
    pub rev: String,
    pub kind: &'static str,
    pub id: Option<String>,
    pub title: String,
    pub claim: Option<String>,
    pub confidence: Option<String>,
    pub as_of: Option<String>,
    /// 哪一家（`codex-mcp-client` → `ChatGPT`）；认不出的照原样
    pub client: Option<String>,
    pub model: Option<String>,
    pub created: Option<String>,
    pub updated: Option<String>,
    /// 取代了哪几篇、被哪几篇取代：笔记编号，是哪一篇查 `links`
    pub supersedes: Option<Vec<String>>,
    pub superseded_by: Option<Vec<String>>,
    /// 头部的 `lab`，原样转成 JSON
    pub lab: Option<Value>,
    /// 快照的那个实验，照编号认；删了的没有
    pub shot: Option<Link>,
    pub body: String,
    /// 待办、问卷：能勾、能填的（`notes::form`）
    pub form: Option<crate::notes::form::Form>,
    /// 正文里每个双链的目标原文（和上面两样里的编号）→ 哪个点；脉上没有的是 null
    pub links: BTreeMap<String, Option<Link>>,
}

fn text(y: &Yaml) -> Option<String> {
    match y {
        Yaml::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Yaml::Integer(n) => Some(n.to_string()),
        Yaml::Real(r) => Some(r.clone()),
        _ => None,
    }
}

fn texts(y: &Yaml) -> Option<Vec<String>> {
    let all: Vec<String> = match y {
        Yaml::Array(a) => a.iter().filter_map(text).collect(),
        one => text(one).into_iter().collect(),
    };
    (!all.is_empty()).then_some(all)
}

/// 这个写法就是一份在的 `.md`（带不带 `.md` 都认）：交回相对路径
fn at_path(studio: &Studio, target: &str) -> Result<Option<String>, String> {
    let is_md = target.len() > 3 && target.is_char_boundary(target.len() - 3) && target[target.len() - 3..].eq_ignore_ascii_case(".md");
    let rel = if is_md { target.to_string() } else { format!("{target}.md") };
    if !rel.contains('/') || !visible(&rel) || studio.abs(&rel).is_none() {
        return Ok(None);
    }
    Ok(current(studio, &rel).map_err(err)?.filter(|(_, m)| m.is_file()).map(|_| rel))
}

/// 路径、笔记编号、双链里写的名字 → 哪一份。索引还没跟上时，编号再从笔记里直接找一遍
fn locate(studio: &Studio, names: &Names<'_>, target: &str) -> Result<Option<String>, String> {
    // 文件名里可以有 #，先照原样找，再当成「名字#小标题」
    let bare = target.split('#').next().unwrap_or(target).trim();
    for t in [target, bare] {
        if let Some(rel) = at_path(studio, t)? {
            return Ok(Some(rel));
        }
    }
    if let Some(path) = names.wiki(target)
        && matches!(kind(path), Some("note" | "chat"))
        && let Some(rel) = at_path(studio, path)?
    {
        return Ok(Some(rel));
    }
    if crate::notes::id_parts(bare).is_some() {
        let found = crate::notes::scan(studio)?.into_iter().find(|n| n.id.as_deref() == Some(bare));
        return Ok(found.and_then(|n| studio.rel(&n.path)));
    }
    Ok(None)
}

/// 读一篇要用到的索引行：主库锁里只取这个，读盘和解析在锁外
pub(crate) struct Index {
    files: BTreeMap<String, graph::StudioRow>,
    /// 有取代关系的笔记：(编号, 它取代的编号，一行一个)
    replacing: Vec<(String, String)>,
}

pub(crate) fn index(c: &Connection, studio: &Studio) -> Result<Index, String> {
    let mut st = c
        .prepare_cached("SELECT note, supersedes FROM search.studio_files WHERE root = ?1 AND kind = 'note' AND note IS NOT NULL AND supersedes <> '' ORDER BY path")
        .map_err(err)?;
    let rows = st.query_map([studio.root.to_string_lossy()], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    Ok(Index { files: graph::studio_files(c, studio)?, replacing: rows.collect::<Result<_, _>>().map_err(err)? })
}

fn client_name(raw: String) -> String {
    match Family::from_client_name(&raw) {
        Family::Other if raw.eq_ignore_ascii_case("pith") => Family::Pith.label().into(),
        Family::Other => raw,
        family => family.label().into(),
    }
}

pub(crate) fn read(Index { files, replacing }: &Index, studio: &Studio, target: &str) -> Result<NoteDoc, String> {
    let target = target.trim();
    if target.is_empty() || target.starts_with('/') || target.contains('\\') || target.split('/').any(|s| s == "..") {
        return Err("文件位置不对。".into());
    }
    let mut names = Names::new(files);
    let mut log = Vec::new();
    let path = match locate(studio, &names, target)? {
        Some(path) => path,
        // 改过名的：旧名、旧路径翻日志再找一次
        None => {
            log = graph::log(studio);
            locate(studio, &Names::new(files).with_log(&log), target)?.ok_or("找不到文件。")?
        }
    };
    let (file, meta) = current(studio, &path).map_err(err)?.filter(|(_, m)| m.is_file()).ok_or("找不到文件。")?;
    let mut bytes = Vec::new();
    if meta.len() <= MAX_BYTES {
        std::fs::File::open(file).and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes)).map_err(|e| format!("读不了文件：{e}"))?;
    }
    if meta.len().max(bytes.len() as u64) > MAX_BYTES {
        return Err("文件太大。".into());
    }
    let raw = String::from_utf8_lossy(&bytes);

    // 头部写坏了照样能读：拆不开的整份当正文，YAML 不对的只是没有字段
    let (head, body) = markdown::split_head(&raw).unwrap_or(("", &raw));
    let fields = markdown::yaml(head).unwrap_or(Yaml::Null);
    let field = |key: &str| text(&fields[key]);
    let kind = match kind(&path) {
        Some("note") if crate::notes::form::kind_of(&fields).is_some() => "form",
        Some(k @ ("note" | "chat" | "skill")) => k,
        _ => "file",
    };
    let claim = field("claim");
    let stem = |p: &str| p.rsplit('/').next().unwrap_or(p).trim_end_matches(".md").trim_end_matches(".MD").to_string();
    let heading = || {
        markdown::structure(body).into_iter().find_map(|(_, line)| match line {
            markdown::Line::Heading(t) if !t.is_empty() => Some(t.to_string()),
            _ => None,
        })
    };
    let title = match kind {
        "note" => claim.clone(),
        "skill" => field("name").or_else(|| path.rsplit('/').nth(1).map(str::to_string)),
        _ => field("title").or_else(heading),
    }
    .unwrap_or_else(|| stem(&path));

    // 有认不出的双链才翻日志：可能是旧名
    if markdown::wiki_links(body).any(|l| { let (LinkTarget::File(t) | LinkTarget::Id(t)) = l.target; names.wiki(t).is_none() }) {
        if log.is_empty() {
            log = graph::log(studio);
        }
        names = names.with_log(&log);
    }
    let point = |p: &str| {
        let f = files.get(p)?;
        Some(Link { kind: f.kind.clone(), key: graph::studio_key(&f.kind, p), title: f.shown(p).to_string() })
    };
    let mut links = BTreeMap::new();
    let mut link = |target: &str| {
        if !links.contains_key(target) {
            links.insert(target.to_string(), names.wiki(target).and_then(point));
        }
    };
    for l in markdown::wiki_links(body) {
        let (LinkTarget::File(t) | LinkTarget::Id(t)) = l.target;
        link(t);
    }
    let id = field("id");
    let supersedes = texts(&fields["supersedes"]);
    let superseded_by = match (&id, kind) {
        (Some(id), "note") => Some(replacing.iter().filter(|(_, old)| old.lines().any(|x| x == id)).map(|(new, _)| new.clone()).collect()).filter(|v: &Vec<_>| !v.is_empty()),
        _ => None,
    };
    for id in supersedes.iter().chain(&superseded_by).flatten() {
        link(id);
    }

    Ok(NoteDoc {
        sole: kind == "form" && id.is_some() && crate::notes::scan(studio).is_ok_and(|all| all.iter().filter(|n| n.id == id).count() == 1),
        rev: crate::notes::form::rev(&raw),
        kind,
        id,
        title,
        claim,
        confidence: field("confidence"),
        as_of: field("as_of"),
        client: field("client").map(client_name),
        model: field("model"),
        // 和索引同一个顺序（`studio_index::sync`）
        created: ["created", "started", "saved", "date"].iter().find_map(|k| field(k)),
        updated: field("updated"),
        supersedes,
        superseded_by,
        shot: fields["lab"]["id"].as_str().and_then(|id| names.by_lab.get(id).copied()).and_then(point),
        lab: markdown::mapping(&fields["lab"]),
        form: if kind == "form" { crate::notes::form::read(&fields, body) } else { None },
        body: body.to_string(),
        links,
        path,
    })
}

fn open(state: &crate::AppState, target: &str) -> Result<NoteDoc, String> {
    let studio = state.studio();
    read(&state.with_db(|c| index(c, &studio))?, &studio, target)
}

#[tauri::command(async)]
pub fn note_read(state: tauri::State<crate::AppState>, target: String) -> Result<NoteDoc, String> {
    open(&state, &target)
}

/// 在待办、问卷里填一处，交回填好的那份。`rev` 是界面上那份的版本
#[tauri::command(async)]
pub fn note_fill(state: tauri::State<crate::AppState>, path: String, rev: String, fill: crate::notes::form::Fill) -> Result<NoteDoc, String> {
    let rev = crate::notes::form::fill(&state.paths.root, &state.studio(), &path, &rev, &fill)?;
    filled(open(&state, &path)?, &rev)
}

/// 写完放开锁、重读之前，那里又被换了：不能当成填好的那份交回去，界面会接着往里写
fn filled(doc: NoteDoc, rev: &str) -> Result<NoteDoc, String> {
    if doc.rev == rev { Ok(doc) } else { Err(crate::notes::form::MOVED.into()) }
}

#[cfg(test)]
mod tests;
