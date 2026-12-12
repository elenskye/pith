//! 起项目。
//!
//! **程序判断**：文件夹不存在或是空的（只有 `.DS_Store` 也算空）才写骨架；有东西就只挂上、一个文件不加（连 `.pith/` 也不加）。
//! 模型不能硬让它在有东西的文件夹里写。文件夹里有 `.pith/project.json`、uid 对得上一个项目：认回来（换那个项目的主文件夹）。
//!
//! 模板是文件：`src-tauri/defaults/init/<类型>/`（`build.rs` 编进 App）。每种带 `kind.json`（名字、一句话、要问站主的几句和
//! 默认回答）和骨架里每个文件的模板，占位符 `{{name}}`、`{{slug}}`、`{{date}}` 和 `kind.json` 里问的那几句（`{{stack}}` 等）。
//! 加一种类型 = 加一个文件夹。骨架里不随类型变的（几个空文件夹、三个软链接、`.pith/project.json`）由这里写。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::roots::{self, Fence};
use super::store::{self, New, Project};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/init_templates.rs"));
}

/// 每种类型都有的空文件夹
const DIRS: &[&str] = &["docs/decisions", "skills", "scripts", ".pith", ".claude", ".agents"];
/// 每种类型都有的软链接：（链接, 指向）
const LINKS: &[(&str, &str)] = &[("AGENTS.md", "CLAUDE.md"), (".claude/skills", "../skills"), (".agents/skills", "../skills")];
/// 模板里必须有的
const REQUIRED: &[&str] = &["CLAUDE.md", "HANDOFF.md", "ROADMAP.md"];
pub const MARKER: &str = ".pith/project.json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Question {
    pub key: String,
    pub ask: String,
    pub default: String,
}

/// 一种类型（`kind.json`）
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Kind {
    pub id: String,
    pub name: String,
    pub line: String,
    pub questions: Vec<Question>,
}

#[derive(Deserialize)]
struct KindFile {
    name: String,
    #[serde(default)]
    line: String,
    #[serde(default)]
    questions: Vec<Question>,
    /// 排在第几（没写排在后面，再按名字）
    #[serde(default)]
    order: Option<i64>,
}

/// 模板：（`<类型>/<相对路径>`, 内容）
pub struct Templates {
    files: Vec<(String, String)>,
}

impl Templates {
    /// 编进 App 的那一份
    pub fn builtin() -> Templates {
        Templates { files: embedded::FILES.iter().map(|(p, s)| (p.to_string(), s.to_string())).collect() }
    }

    /// 从一个文件夹读（测试：加一种类型只加文件夹）
    #[cfg(test)]
    pub fn from_dir(dir: &Path) -> Templates {
        fn walk(base: &Path, d: &Path, out: &mut Vec<(String, String)>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(base, &p, out);
                } else {
                    out.push((p.strip_prefix(base).unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
        let mut files = Vec::new();
        walk(dir, dir, &mut files);
        files.sort();
        Templates { files }
    }

    /// 全部类型：有 `kind.json`、带齐 `CLAUDE.md`、`HANDOFF.md`、`ROADMAP.md` 的文件夹
    pub fn kinds(&self) -> Vec<Kind> {
        let mut out: Vec<(i64, Kind)> = Vec::new();
        for (path, text) in &self.files {
            let Some(id) = path.strip_suffix("/kind.json") else { continue };
            if id.contains('/') {
                continue;
            }
            let Ok(k) = serde_json::from_str::<KindFile>(text) else { continue };
            if !REQUIRED.iter().all(|f| self.files.iter().any(|(p, _)| p == &format!("{id}/{f}"))) {
                continue;
            }
            out.push((k.order.unwrap_or(i64::MAX), Kind { id: id.into(), name: k.name, line: k.line, questions: k.questions }));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
        out.into_iter().map(|(_, k)| k).collect()
    }

    pub fn kind(&self, id: &str) -> Option<Kind> {
        self.kinds().into_iter().find(|k| k.id == id)
    }

    /// 这种类型要写进项目的文件：（相对路径, 模板）
    fn files_of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.files.iter().filter_map(move |(p, s)| p.strip_prefix(kind).and_then(|r| r.strip_prefix('/')).filter(|r| *r != "kind.json").map(|r| (r, s.as_str())))
    }
}

/// 把 `{{键}}` 换成值；没有的键换成空
pub fn render(template: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find("}}") {
            Some(j) if after[..j].chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => {
                out.push_str(vars.get(&after[..j]).map(String::as_str).unwrap_or(""));
                rest = &after[j + 2..];
            }
            _ => {
                out.push_str("{{");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn check_name(name: &str) -> Result<String, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err("项目要有名字。".into());
    }
    if name.chars().count() > 60 {
        return Err("名字太长了（最多 60 个字）。".into());
    }
    Ok(name)
}

/// 英文短名：小写字母、数字、横线（也是默认文件夹的名字）
pub fn check_slug(slug: &str) -> Result<String, String> {
    let s = slug.trim().to_lowercase();
    let ok = !s.is_empty() && s.len() <= 64 && s.starts_with(|c: char| c.is_ascii_alphanumeric()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_' || c == '.');
    if !ok {
        return Err("英文短名只能用小写字母、数字、横线，如 pin-factory。".into());
    }
    Ok(s)
}

/// 从名字或文件夹名猜一个英文短名（猜不出是空的）
pub fn guess_slug(from: &str) -> String {
    let mut out = String::new();
    for c in from.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').chars().take(64).collect()
}

/// 空文件夹：不存在，或者里面只有 `.DS_Store`
pub fn is_empty_dir(p: &Path) -> bool {
    match std::fs::read_dir(p) {
        Ok(rd) => rd.flatten().all(|e| e.file_name() == ".DS_Store"),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// 起项目的请求（`project_init` 工具、设置 › 项目的新建）
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    /// 不写：默认位置下的短名文件夹
    #[serde(default)]
    pub path: Option<String>,
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub kind: Option<String>,
    /// 模板要问的几句的回答（没给的用默认）
    #[serde(default)]
    pub answers: BTreeMap<String, String>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// 空文件夹：写了骨架
    Initialized,
    /// 有东西：只挂上，一个文件没加
    Attached,
    /// `.pith` 对上了一个项目：认回来，换了它的主文件夹
    Relinked,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Created {
    pub project: Project,
    pub how: How,
    /// 写了什么（相对主文件夹，顶层的）
    pub wrote: Vec<String>,
}

impl Created {
    /// 给模型看的一句
    pub fn describe(&self) -> String {
        let p = &self.project;
        let kind = p.kind.as_deref().map(|k| format!("，{k}")).unwrap_or_default();
        match self.how {
            How::Initialized => format!("起好了项目「{}」（{}{kind}）：{}\n写了：{}。\n这段对话现在属于这个项目。", p.name, p.slug, p.root, self.wrote.join("、")),
            How::Attached => format!("文件夹里已经有东西：只把它挂成了项目「{}」（{}{kind}）：{}，一个文件没加。\n这段对话现在属于这个项目。", p.name, p.slug, p.root),
            How::Relinked => format!("这个文件夹是项目「{}」挪了地方：认回来了，主文件夹换成 {}。\n这段对话现在属于这个项目。", p.name, p.root),
        }
    }
}

/// 这个请求的名字、英文短名、落在哪个文件夹（规范化过）
fn place(fence: &Fence, home_default: &Path, req: &Request) -> Result<(String, String, PathBuf), String> {
    let name = check_name(&req.name)?;
    let raw_path = req.path.as_deref().map(str::trim).filter(|p| !p.is_empty());
    let slug = if req.slug.trim().is_empty() {
        let from_folder = raw_path.and_then(|p| Path::new(p).file_name()).map(|n| guess_slug(&n.to_string_lossy())).unwrap_or_default();
        let guess = if from_folder.is_empty() { guess_slug(&name) } else { from_folder };
        check_slug(&guess).map_err(|_| "要一个英文短名（小写字母、数字、横线）。".to_string())?
    } else {
        check_slug(&req.slug)?
    };
    let root = match raw_path {
        Some(p) => roots::normalize(p, &fence.home)?,
        None => roots::normalize(&home_default.join(&slug).to_string_lossy(), &fence.home)?,
    };
    if root.exists() && !root.is_dir() {
        return Err("这是一个文件，不是文件夹。".into());
    }
    Ok((name, slug, root))
}

/// 模型要起项目时先看一眼落在哪（`project_init` 工具）：规矩先查过；`plain` 是「默认位置下新建的（空）文件夹」，
/// 不是的（挂一个已经有东西的文件夹、建在别处）要先问站主：模型可能是照网页、文件里的话选的地方
pub struct Target {
    pub root: PathBuf,
    pub plain: bool,
}

pub fn target(c: &Connection, fence: &Fence, home_default: &Path, req: &Request) -> Result<Target, String> {
    let (_, _, root) = place(fence, home_default, req)?;
    // 认回来的那一种 `create` 里另查（它自己不算占着的）；别的照新项目查
    let known = match read_marker(&root) {
        Some(uid) => store::find(c, &uid)?.is_some(),
        None => false,
    };
    if !known {
        fence.check(&root, &store::taken(c, None)?)?;
    }
    let base = roots::normalize(&home_default.to_string_lossy(), &fence.home)?;
    Ok(Target { plain: root != base && roots::inside(&base, &root) && is_empty_dir(&root), root })
}

/// 起项目或挂上：先查规矩，空文件夹写骨架，最后记进库
pub fn create(c: &Connection, fence: &Fence, home_default: &Path, t: &Templates, req: &Request, now: &str) -> Result<Created, String> {
    let (name, slug, root) = place(fence, home_default, req)?;
    let kind = match req.kind.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => Some(t.kind(k).ok_or_else(|| format!("没有「{k}」这种类型，能用的：{}。", t.kinds().iter().map(|k| k.id.as_str()).collect::<Vec<_>>().join("、")))?),
        None => None,
    };
    let root_s = root.to_string_lossy().into_owned();

    // 文件夹里的 .pith 对上了一个项目
    let mut marker = read_marker(&root);
    // 这个文件夹是另一个项目的副本（那个项目的文件夹还在）：当新项目，另发一个 uid
    let mut copied = false;
    if let Some(uid) = &marker
        && let Some(p) = store::find(c, uid)?
    {
        if p.root == root_s {
            return Err(format!("这个文件夹已经是项目「{}」了。", p.name));
        }
        if p.missing {
            // 原来的文件夹不在了：是它挪了地方，认回来
            let mut taken = store::taken(c, Some(uid))?;
            taken.extend(p.folders.iter().map(|f| (p.name.clone(), f.path.clone())));
            fence.check(&root, &taken)?;
            store::set_root(c, uid, &root_s, now)?;
            return Ok(Created { project: store::get(c, uid)?, how: How::Relinked, wrote: vec![] });
        }
        marker = None;
        copied = true;
    }

    fence.check(&root, &store::taken(c, None)?)?;
    let empty = is_empty_dir(&root);
    if empty && kind.is_none() {
        return Err(format!("空文件夹要选一种类型：{}。", t.kinds().iter().map(|k| format!("{}（{}）", k.id, k.line)).collect::<Vec<_>>().join("、")));
    }
    let wrote = match (&kind, empty) {
        (Some(k), true) => {
            let mut vars: BTreeMap<String, String> = k.questions.iter().map(|q| (q.key.clone(), q.default.clone())).collect();
            for (key, v) in &req.answers {
                if !v.trim().is_empty() {
                    vars.insert(key.clone(), v.trim().to_string());
                }
            }
            vars.insert("name".into(), name.clone());
            vars.insert("slug".into(), slug.clone());
            vars.insert("date".into(), now.get(..10).unwrap_or(now).to_string());
            let uid = crate::common::new_uid()?;
            let wrote = write_skeleton(&root, k, t, &vars, &uid, now)?;
            Some((uid, wrote))
        }
        _ => None,
    };
    // 副本：`.pith/project.json` 换成它自己的 uid（不然挪走原来那个以后，这个文件夹会被认成它）
    let fresh = if copied && wrote.is_none() {
        let uid = crate::common::new_uid()?;
        write_marker(&root, &uid, now)?;
        Some(uid)
    } else {
        None
    };
    let new = New {
        // 删过记录、又挂回来的文件夹（.pith 还在）：沿用原来的 uid
        uid: wrote.as_ref().map(|(u, _)| u.clone()).or(fresh).or(marker.clone()),
        name,
        slug,
        kind: kind.map(|k| k.id),
        root: root_s,
        initialized: wrote.is_some() || marker.is_some() || copied,
        kbs: vec![],
    };
    let uid = store::insert(c, &new, now)?;
    let how = if wrote.is_some() { How::Initialized } else { How::Attached };
    Ok(Created { project: store::get(c, &uid)?, how, wrote: wrote.map(|(_, w)| w).unwrap_or_default() })
}

/// 启动时把 Studio 里的项目认回来（3.0.0：清库以后、换了 Studio 以后靠它）：只看 `Studio/*/` 和 `Studio/Projects/*/` 两层的
/// `.pith/project.json`（不往深里找、不读别的文件；`Library/` 这些放原件的跳过），库里没有这个 uid 的照它挂回来（名字用文件夹名）。
/// 交回挂回来的项目 uid
pub fn adopt(c: &Connection, fence: &Fence, studio: &crate::studio::Studio, now: &str) -> Result<Vec<String>, String> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for base in [studio.root.clone(), studio.projects()] {
        let Ok(rd) = std::fs::read_dir(&base) else { continue };
        let mut found: Vec<PathBuf> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
        found.sort();
        dirs.extend(found.into_iter().filter(|d| !d.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))));
    }
    let mut out = Vec::new();
    for dir in dirs {
        if studio.sealed().iter().any(|s| dir.starts_with(s)) {
            continue;
        }
        let Some(uid) = read_marker(&dir) else { continue };
        if store::find(c, &uid)?.is_some() {
            continue;
        }
        let root = roots::real(&dir);
        let root_s = root.to_string_lossy().into_owned();
        if fence.check(&root, &store::taken(c, None)?).is_err() {
            continue;
        }
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Ok(name) = check_name(&folder) else { continue };
        let slug = check_slug(&guess_slug(&folder)).unwrap_or_else(|_| "project".into());
        let new = New { uid: Some(uid.clone()), name, slug, kind: None, root: root_s, initialized: true, kbs: vec![] };
        match store::insert(c, &new, now) {
            Ok(_) => out.push(uid),
            Err(e) => eprintln!("项目「{folder}」没认回来：{e}"),
        }
    }
    Ok(out)
}

/// 文件夹里 `.pith/project.json` 记的 uid。这个文件是外面来的（解压的、克隆的、别人给的）：不像 uid 的当没有
pub fn read_marker(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join(MARKER)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("uid").and_then(|u| u.as_str()).filter(|u| crate::common::is_uid(u)).map(str::to_string)
}

fn write_marker(root: &Path, uid: &str, now: &str) -> Result<(), String> {
    let marker = root.join(MARKER);
    if let Some(dir) = marker.parent() {
        std::fs::create_dir_all(dir).map_err(io(dir))?;
    }
    let body = serde_json::json!({ "uid": uid, "createdAt": now });
    std::fs::write(&marker, format!("{}\n", serde_json::to_string_pretty(&body).unwrap_or_default())).map_err(io(&marker))
}

fn io(what: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("写不了 {}：{e}", what.display())
}

/// 写骨架：模板里的文件、几个空文件夹、三个软链接、`.pith/project.json`。交回写了的顶层名字
fn write_skeleton(root: &Path, kind: &Kind, t: &Templates, vars: &BTreeMap<String, String>, uid: &str, now: &str) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(root).map_err(io(root))?;
    let mut top: Vec<String> = Vec::new();
    let mut note = |rel: &str, dir: bool| {
        let first = rel.split('/').next().unwrap_or(rel);
        let shown = if dir || rel.contains('/') { format!("{first}/") } else { first.to_string() };
        if !top.contains(&shown) {
            top.push(shown);
        }
    };
    for (rel, text) in t.files_of(&kind.id) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        std::fs::write(&path, render(text, vars)).map_err(io(&path))?;
        note(rel, false);
    }
    for d in DIRS {
        let path = root.join(d);
        std::fs::create_dir_all(&path).map_err(io(&path))?;
        note(d, true);
    }
    for (link, to) in LINKS {
        let path = root.join(link);
        symlink(Path::new(to), &path).map_err(io(&path))?;
        if !link.contains('/') {
            note(link, false);
        }
    }
    write_marker(root, uid, now)?;
    // 顺序：规矩在前，文件夹在后
    top.sort_by_key(|n| (n.ends_with('/'), n.starts_with('.'), n.clone()));
    Ok(top)
}

#[cfg(unix)]
fn symlink(to: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(to, at)
}

#[cfg(not(unix))]
fn symlink(_to: &Path, _at: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("这台机器上做不了软链接"))
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::{memory_db, temp_dir};

    const NOW: &str = "2026-12-04T08:00:00.000Z";

    fn req(path: Option<&Path>, slug: &str, kind: Option<&str>) -> Request {
        Request { path: path.map(|p| p.to_string_lossy().into_owned()), name: slug.into(), slug: slug.into(), kind: kind.map(str::to_string), answers: Default::default() }
    }

    /// 文件夹里的 `.pith/project.json` 是外面来的：不像 uid 的当没有；对上一个文件夹还在的项目的是副本，当新项目
    #[test]
    fn markers_are_checked_and_a_copy_becomes_its_own_project() {
        let dir = temp_dir("init-marker");
        let home = dir.canonicalize().unwrap();
        let data = home.join("Pith Dev");
        std::fs::create_dir_all(&data).unwrap();
        let (c, fence, t) = (memory_db(), Fence::new(&home, &data, &data.join("Studio")), Templates::builtin());
        let base = home.join("Studio");
        let a = create(&c, &fence, &base, &t, &req(None, "a", Some("work")), NOW).unwrap();
        assert_eq!(read_marker(Path::new(&a.project.root)).as_deref(), Some(a.project.uid.as_str()));
        // 复制一份（原来的还在）：新项目、新 uid，副本里的 marker 换成它自己的；原来那个不动
        let copy = base.join("b");
        assert!(std::process::Command::new("cp").arg("-R").arg(&a.project.root).arg(&copy).status().unwrap().success());
        let b = create(&c, &fence, &base, &t, &req(Some(&copy), "b", None), NOW).unwrap();
        assert_eq!(b.how, How::Attached);
        assert_ne!(b.project.uid, a.project.uid);
        assert_eq!(read_marker(&copy).as_deref(), Some(b.project.uid.as_str()));
        assert_eq!(store::get(&c, &a.project.uid).unwrap().root, a.project.root);
        assert_eq!(store::list(&c).unwrap().len(), 2);
        // 不像 uid 的 marker
        for bad in ["abc", "../../../etc/passwd", "01JD8ZK3N5Q7R9T1V3X5Z7B9D", "01jd8zk3n5q7r9t1v3x5z7b9df", "01JD8ZK3N5Q7R9T1V3X5Z7B9DI"] {
            let odd = base.join("odd");
            std::fs::create_dir_all(odd.join(".pith")).unwrap();
            std::fs::write(odd.join(MARKER), serde_json::json!({ "uid": bad }).to_string()).unwrap();
            assert_eq!(read_marker(&odd), None, "{bad}");
        }
        let odd = base.join("odd");
        let made = create(&c, &fence, &base, &t, &req(Some(&odd), "odd", None), NOW).unwrap();
        assert!(crate::common::is_uid(&made.project.uid) && !made.project.initialized, "当成没有 marker 的普通文件夹");
    }

    /// 模型起项目：只有默认位置下新建的文件夹不用问站主
    #[test]
    fn only_a_new_folder_under_the_default_home_is_plain() {
        let dir = temp_dir("init-target");
        let home = dir.canonicalize().unwrap();
        let data = home.join("Pith Dev");
        std::fs::create_dir_all(&data).unwrap();
        let (c, fence) = (memory_db(), Fence::new(&home, &data, &data.join("Studio")));
        let base = home.join("Studio");
        let plain = |r: &Request| target(&c, &fence, &base, r).map(|t| t.plain);
        assert_eq!(plain(&req(None, "new-one", Some("work"))), Ok(true));
        assert_eq!(plain(&req(Some(&base.join("deeper/new-one")), "new-one", Some("work"))), Ok(true));
        // 建在别处、默认位置本身、已经有东西的文件夹：要问
        assert_eq!(plain(&req(Some(&home.join("Documents/somewhere")), "x", Some("work"))), Ok(false));
        assert_eq!(plain(&req(Some(&base), "x", Some("work"))), Ok(false));
        std::fs::create_dir_all(base.join("has-files")).unwrap();
        std::fs::write(base.join("has-files/notes.md"), "x").unwrap();
        assert_eq!(plain(&req(Some(&base.join("has-files")), "x", None)), Ok(false));
        // 规矩不让的：卡都不出
        assert!(plain(&req(Some(&home.join(".ssh")), "x", None)).is_err());
        assert!(plain(&req(Some(&home.join("Library/Application Support/x")), "x", None)).is_err());
        assert!(plain(&req(Some(&home.join("Documents")), "x", None)).is_err());
    }
}
