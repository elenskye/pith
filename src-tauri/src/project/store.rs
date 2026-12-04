//! 项目的表（migration 0020）：项目、挂的其他文件夹、对话属于哪个项目。源自 Peck 的 `projects.rs`，照 Pith 的库改写。
//!
//! 路径一律存规范化以后的绝对路径（`roots::normalize`）。删项目只删记录：对话变成「没有项目的」，文件夹一个字不动。

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::common::{err, new_uid};

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub path: String,
    pub writable: bool,
    /// 文件夹不在了（读的时候看的）
    pub missing: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub uid: String,
    pub name: String,
    pub slug: String,
    pub kind: Option<String>,
    /// 主文件夹（能改）
    pub root: String,
    /// Pith 在空文件夹里写了骨架；false：只挂上
    pub initialized: bool,
    /// 引用的知识库
    pub kbs: Vec<String>,
    pub preset: Option<String>,
    pub suggest_handoff: bool,
    /// 挂的其他文件夹
    pub folders: Vec<Folder>,
    /// 主文件夹不在了
    pub missing: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// 新建一条的样子（`init::create` 用）
#[derive(Clone, Debug, Default)]
pub struct New {
    /// 空的：新起一个；`.pith/project.json` 里的：沿用（删过记录、又挂回来的文件夹）
    pub uid: Option<String>,
    pub name: String,
    pub slug: String,
    pub kind: Option<String>,
    pub root: String,
    pub initialized: bool,
    pub kbs: Vec<String>,
}

/// 改一个项目（没给的不动）
#[derive(serde::Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Patch {
    pub name: Option<String>,
    pub slug: Option<String>,
    /// 空字符串：清掉
    pub kind: Option<String>,
    pub kbs: Option<Vec<String>>,
    /// 空字符串：清掉
    pub preset: Option<String>,
    pub suggest_handoff: Option<bool>,
}

const COLS: &str = "id, uid, name, slug, kind, root, initialized, kbs, preset, suggest_handoff, created_at, updated_at";

fn row(c: &Connection, r: &rusqlite::Row) -> rusqlite::Result<Project> {
    let id: i64 = r.get(0)?;
    let root: String = r.get(5)?;
    let kbs: String = r.get(7)?;
    let mut st = c.prepare_cached("SELECT path, writable FROM project_folders WHERE project_id = ?1 ORDER BY id")?;
    let folders = st
        .query_map([id], |f| {
            let path: String = f.get(0)?;
            Ok(Folder { missing: !std::path::Path::new(&path).is_dir(), path, writable: f.get::<_, i64>(1)? != 0 })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Project {
        uid: r.get(1)?,
        name: r.get(2)?,
        slug: r.get(3)?,
        kind: r.get(4)?,
        missing: !std::path::Path::new(&root).is_dir(),
        root,
        initialized: r.get::<_, i64>(6)? != 0,
        kbs: serde_json::from_str(&kbs).unwrap_or_default(),
        preset: r.get(8)?,
        suggest_handoff: r.get::<_, i64>(9)? != 0,
        folders,
        created_at: r.get(10)?,
        updated_at: r.get(11)?,
    })
}

/// 全部项目，先建的在前
pub fn list(c: &Connection) -> Result<Vec<Project>, String> {
    let mut st = c.prepare(&format!("SELECT {COLS} FROM projects ORDER BY created_at, id")).map_err(err)?;
    st.query_map([], |r| row(c, r)).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)
}

pub fn get(c: &Connection, uid: &str) -> Result<Project, String> {
    c.query_row(&format!("SELECT {COLS} FROM projects WHERE uid = ?1"), [uid], |r| row(c, r)).optional().map_err(err)?.ok_or_else(|| "这个项目不在了。".to_string())
}

pub fn find(c: &Connection, uid: &str) -> Result<Option<Project>, String> {
    c.query_row(&format!("SELECT {COLS} FROM projects WHERE uid = ?1"), [uid], |r| row(c, r)).optional().map_err(err)
}

fn id_of(c: &Connection, uid: &str) -> Result<i64, String> {
    c.query_row("SELECT id FROM projects WHERE uid = ?1", [uid], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| "这个项目不在了。".to_string())
}

pub fn insert(c: &Connection, p: &New, now: &str) -> Result<String, String> {
    let uid = match &p.uid {
        Some(u) => u.clone(),
        None => new_uid()?,
    };
    c.execute(
        "INSERT INTO projects (uid, name, slug, kind, root, initialized, kbs, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
        params![uid, p.name, p.slug, p.kind, p.root, p.initialized as i64, serde_json::to_string(&p.kbs).map_err(err)?, now],
    )
    .map_err(|e| if e.to_string().contains("UNIQUE") { "这个文件夹已经是一个项目了。".to_string() } else { err(e) })?;
    Ok(uid)
}

pub fn update(c: &Connection, uid: &str, p: &Patch, now: &str) -> Result<Project, String> {
    let id = id_of(c, uid)?;
    // 几项一起改：有一项不对（比如类型写错）前面的也不留
    let tx = crate::common::Tx::begin(c)?;
    if let Some(name) = &p.name {
        let name = super::init::check_name(name)?;
        c.execute("UPDATE projects SET name = ?2 WHERE id = ?1", params![id, name]).map_err(err)?;
    }
    if let Some(slug) = &p.slug {
        let slug = super::init::check_slug(slug)?;
        c.execute("UPDATE projects SET slug = ?2 WHERE id = ?1", params![id, slug]).map_err(err)?;
    }
    if let Some(kind) = &p.kind {
        let kind = kind.trim();
        if !kind.is_empty() && super::init::Templates::builtin().kind(kind).is_none() {
            return Err(format!("没有「{kind}」这种类型。"));
        }
        c.execute("UPDATE projects SET kind = ?2 WHERE id = ?1", params![id, (!kind.is_empty()).then_some(kind)]).map_err(err)?;
    }
    if let Some(kbs) = &p.kbs {
        c.execute("UPDATE projects SET kbs = ?2 WHERE id = ?1", params![id, serde_json::to_string(kbs).map_err(err)?]).map_err(err)?;
    }
    if let Some(preset) = &p.preset {
        let preset = preset.trim();
        c.execute("UPDATE projects SET preset = ?2 WHERE id = ?1", params![id, (!preset.is_empty()).then_some(preset)]).map_err(err)?;
    }
    if let Some(on) = p.suggest_handoff {
        c.execute("UPDATE projects SET suggest_handoff = ?2 WHERE id = ?1", params![id, on as i64]).map_err(err)?;
    }
    c.execute("UPDATE projects SET updated_at = ?2 WHERE id = ?1", params![id, now]).map_err(err)?;
    tx.commit()?;
    get(c, uid)
}

/// 换主文件夹（文件夹挪了地方、认回来）。规矩由调用方先查过（`roots::Fence`）
pub fn set_root(c: &Connection, uid: &str, root: &str, now: &str) -> Result<(), String> {
    let n = c.execute("UPDATE projects SET root = ?2, updated_at = ?3 WHERE uid = ?1", params![uid, root, now]).map_err(|e| if e.to_string().contains("UNIQUE") { "这个文件夹已经是一个项目了。".to_string() } else { err(e) })?;
    if n == 0 { Err("这个项目不在了。".into()) } else { Ok(()) }
}

/// 删项目：只删 Pith 里的记录，对话变成没有项目的，文件夹一个字不动
pub fn remove(c: &Connection, uid: &str) -> Result<(), String> {
    let id = id_of(c, uid)?;
    let tx = crate::common::Tx::begin(c)?;
    c.execute("UPDATE conversations SET project_id = NULL WHERE project_id = ?1", [id]).map_err(err)?;
    c.execute("DELETE FROM projects WHERE id = ?1", [id]).map_err(err)?;
    tx.commit()
}

pub fn folder_add(c: &Connection, uid: &str, path: &str, writable: bool, now: &str) -> Result<(), String> {
    let id = id_of(c, uid)?;
    c.execute("INSERT INTO project_folders (project_id, path, writable) VALUES (?1, ?2, ?3)", params![id, path, writable as i64])
        .map_err(|e| if e.to_string().contains("UNIQUE") { "这个文件夹已经挂在一个项目上了。".to_string() } else { err(e) })?;
    touch(c, id, now)
}

pub fn folder_remove(c: &Connection, uid: &str, path: &str, now: &str) -> Result<(), String> {
    let id = id_of(c, uid)?;
    let n = c.execute("DELETE FROM project_folders WHERE project_id = ?1 AND path = ?2", params![id, path]).map_err(err)?;
    if n == 0 {
        return Err("这个项目没有挂这个文件夹。".into());
    }
    touch(c, id, now)
}

pub fn folder_set(c: &Connection, uid: &str, path: &str, writable: bool, now: &str) -> Result<(), String> {
    let id = id_of(c, uid)?;
    let n = c.execute("UPDATE project_folders SET writable = ?3 WHERE project_id = ?1 AND path = ?2", params![id, path, writable as i64]).map_err(err)?;
    if n == 0 {
        return Err("这个项目没有挂这个文件夹。".into());
    }
    touch(c, id, now)
}

fn touch(c: &Connection, id: i64, now: &str) -> Result<(), String> {
    c.execute("UPDATE projects SET updated_at = ?2 WHERE id = ?1", params![id, now]).map_err(err)?;
    Ok(())
}

/// 别的项目占着的文件夹：（项目名, 路径）。`except` 是自己（换自己的文件夹时不和自己比）
pub fn taken(c: &Connection, except: Option<&str>) -> Result<Vec<(String, String)>, String> {
    let mut st = c
        .prepare(
            "SELECT p.name, p.root FROM projects p WHERE p.uid IS NOT ?1
             UNION ALL SELECT p.name, f.path FROM project_folders f JOIN projects p ON p.id = f.project_id WHERE p.uid IS NOT ?1",
        )
        .map_err(err)?;
    st.query_map([except], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)
}

/// 这段对话属于哪个项目
pub fn of_conversation(c: &Connection, conv: &str) -> Result<Option<Project>, String> {
    let uid: Option<String> = c
        .query_row("SELECT p.uid FROM conversations v JOIN projects p ON p.id = v.project_id WHERE v.uid = ?1", [conv], |r| r.get(0))
        .optional()
        .map_err(err)?;
    match uid {
        Some(u) => find(c, &u),
        None => Ok(None),
    }
}

/// 把对话放进一个项目（None：拿出来）
pub fn set_conversation(c: &Connection, conv: &str, project: Option<&str>) -> Result<(), String> {
    let id = match project {
        Some(u) => Some(id_of(c, u)?),
        None => None,
    };
    let n = c.execute("UPDATE conversations SET project_id = ?2 WHERE uid = ?1", params![conv, id]).map_err(err)?;
    if n == 0 { Err("这段对话不存在了。".into()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 几项一起改，后面一项不对（类型写错）：前面改了的名字也不留
    #[test]
    fn a_bad_field_leaves_the_whole_patch_undone() {
        let c = crate::db::tests::memory_db();
        let now = "2026-12-04T08:00:00.000Z";
        let uid = insert(&c, &New { name: "旧名".into(), slug: "old".into(), kind: Some("work".into()), root: "/tmp/pith-store-patch".into(), ..Default::default() }, now).unwrap();
        let bad = Patch { name: Some("新名".into()), slug: Some("new".into()), kind: Some("nope".into()), ..Default::default() };
        assert!(update(&c, &uid, &bad, now).is_err());
        let p = get(&c, &uid).unwrap();
        assert_eq!((p.name.as_str(), p.slug.as_str()), ("旧名", "old"));
        let ok = Patch { name: Some("新名".into()), ..Default::default() };
        assert_eq!(update(&c, &uid, &ok, now).unwrap().name, "新名");
    }
}
