//! 项目的 Tauri 命令（设置 › 项目、对话历史的分组）。规矩都在 `store`、`roots`、`init` 里，这里只取连接、记时间。

use serde::Serialize;
use tauri::State;

use super::init::{self, Created, Kind, Request, Templates};
use super::store::{self, Patch, Project};
use super::{fence, roots};
use crate::AppState;
use crate::text::now_iso;

/// 新建用的：有哪些类型、默认建在哪
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    pub kinds: Vec<Kind>,
    pub home: String,
    /// 设置里改过默认位置
    pub home_set: bool,
    /// 机器上的 git 能用（不能用就没有快照、回答下面没有「撤销」，2.0.0 第 6 期）
    pub snapshots: bool,
}

/// 撤销一回的结果：做完了，或者这些文件后来又改过（界面问过站主再带 force 调一次）
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoReply {
    pub done: bool,
    /// 回去了几个文件
    pub count: usize,
    /// 后来又改过的
    pub changed: Vec<String>,
}

#[tauri::command]
pub fn project_list(state: State<AppState>) -> Result<Vec<Project>, String> {
    state.with_db(|c| store::list(c))
}

#[tauri::command]
pub fn project_setup(state: State<AppState>) -> Result<Setup, String> {
    state.with_db(|c| {
        let home_set =
            crate::metadata::setting(c, init::HOME_KEY)?.is_some_and(|s| !s.trim().is_empty());
        Ok(Setup {
            kinds: Templates::builtin().kinds(),
            home: super::default_home(c, &state.paths.root)
                .to_string_lossy()
                .into_owned(),
            home_set,
            snapshots: super::undo::available(),
        })
    })
}

/// 默认建在哪（空：回到默认）
#[tauri::command]
pub fn project_home_set(state: State<AppState>, path: Option<String>) -> Result<(), String> {
    state.with_db(|c| {
        let path = match path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => Some(roots::normalize(p, &super::home())?.to_string_lossy().into_owned()),
            None => None,
        };
        crate::metadata::put_setting(c, init::HOME_KEY, path.as_deref())
    })
}

/// 新建（设置 › 项目：选文件夹、类型、名字，用模板的默认回答，不经模型）。空文件夹写骨架，有东西的只挂上
#[tauri::command]
pub fn project_create(state: State<AppState>, path: Option<String>, name: String, slug: Option<String>, kind: Option<String>) -> Result<Created, String> {
    state.with_db(|c| {
        let home_default = super::default_home(c, &state.paths.root);
        let req = Request { path, name, slug: slug.unwrap_or_default(), kind, answers: Default::default() };
        init::create(c, &fence(&state.paths.root), &home_default, &Templates::builtin(), &req, &now_iso())
    })
}

#[tauri::command]
pub fn project_update(state: State<AppState>, uid: String, patch: Patch, root: Option<String>) -> Result<Project, String> {
    state.with_db(|c| {
        let now = now_iso();
        if let Some(raw) = root.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
            move_root(c, &state.paths.root, &uid, raw, &now)?;
        }
        store::update(c, &uid, &patch, &now)
    })
}

/// 换主文件夹：照规矩查过（不和别的项目、自己挂的文件夹套着）
fn move_root(c: &rusqlite::Connection, data: &std::path::Path, uid: &str, raw: &str, now: &str) -> Result<(), String> {
    let p = store::get(c, uid)?;
    let f = fence(data);
    let root = roots::normalize(raw, &f.home)?;
    if !root.is_dir() {
        return Err("这个文件夹不在。".into());
    }
    let mut taken = store::taken(c, Some(uid))?;
    taken.extend(p.folders.iter().map(|x| (p.name.clone(), x.path.clone())));
    f.check(&root, &taken)?;
    store::set_root(c, uid, &root.to_string_lossy(), now)
}

#[tauri::command]
pub fn project_remove(state: State<AppState>, uid: String) -> Result<(), String> {
    state.with_db(|c| store::remove(c, &uid))?;
    // 它的后台命令（连留着的 dev server）一起停：项目不在了，界面上再也停不到它们
    super::background::stop_project(&uid);
    Ok(())
}

#[tauri::command]
pub fn project_folder_add(state: State<AppState>, uid: String, path: String, writable: bool) -> Result<Project, String> {
    state.with_db(|c| {
        let f = fence(&state.paths.root);
        let p = roots::normalize(&path, &f.home)?;
        if !p.is_dir() {
            return Err("这个文件夹不在。".into());
        }
        f.check(&p, &store::taken(c, None)?)?;
        store::folder_add(c, &uid, &p.to_string_lossy(), writable, &now_iso())?;
        store::get(c, &uid)
    })
}

#[tauri::command]
pub fn project_folder_remove(state: State<AppState>, uid: String, path: String) -> Result<Project, String> {
    state.with_db(|c| {
        store::folder_remove(c, &uid, &path, &now_iso())?;
        store::get(c, &uid)
    })
}

#[tauri::command]
pub fn project_folder_set(state: State<AppState>, uid: String, path: String, writable: bool) -> Result<Project, String> {
    state.with_db(|c| {
        store::folder_set(c, &uid, &path, writable, &now_iso())?;
        store::get(c, &uid)
    })
}

/// 交接单的文件夹、交回的文件在访达里显示（只认这个项目的文件夹里的）
#[tauri::command]
pub fn project_reveal(app: tauri::AppHandle, state: State<AppState>, uid: String, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let p = state.with_db(|c| store::get(c, &uid))?;
    let real = super::read::Files::of(&p)?.resolve(&path)?;
    app.opener().reveal_item_in_dir(real).map_err(|e| format!("无法打开访达：{e}"))
}

/// 暂存箱里有几份（输入框上的小标记，2.0.0 第 4 期）；主文件夹不在了是 0
#[tauri::command]
pub fn project_inbox(state: State<AppState>, uid: String) -> Result<usize, String> {
    let p = state.with_db(|c| store::get(c, &uid))?;
    Ok(super::inbox::names(std::path::Path::new(&p.root)).len())
}

/// 回答下面的「撤销这一回」（2.0.0 第 6 期）：`position` 是那条回答在对话里的位置。后来又改过的先交回来问站主，`force` 才照样撤销
#[tauri::command]
pub fn project_undo(
    app: tauri::AppHandle,
    state: State<AppState>,
    conversation: String,
    position: i64,
    force: bool,
) -> Result<UndoReply, String> {
    use tauri::Manager;
    let runs: State<crate::chat::run::Runs> = app.state();
    if runs.running(&conversation) {
        return Err("这段对话正在回答，等它停下再撤销。".into());
    }
    let (id, body) =
        state.with_db(|c| crate::chat::store::message_at(c, &conversation, position))?;
    // 同一个项目的另一段对话正在改文件：不等，告诉站主（撤销和它同时写会互相盖掉）
    let held = state.with_db(|c| {
        let Some(p) = store::of_conversation(c, &conversation)? else { return Ok(None) };
        let title: String = c.query_row("SELECT title FROM conversations WHERE uid = ?1", [&conversation], |r| r.get(0)).unwrap_or_default();
        Ok(Some((p.uid, title)))
    })?;
    let _pen = match &held {
        Some((project, title)) => Some(super::workers::try_take(project, &conversation, title).map_err(|o| super::workers::busy(&o))?),
        None => None,
    };
    let round: super::undo::Round = serde_json::from_value(body["undo"].clone())
        .map_err(|_| "这一回没有改文件。".to_string())?;
    match super::undo::undo(&state.paths.root, &round, force)? {
        super::undo::Undone::Conflict(changed) => Ok(UndoReply {
            done: false,
            count: 0,
            changed,
        }),
        super::undo::Undone::Done(count) => {
            state.with_db(|c| crate::chat::store::mark_undone(c, id, &now_iso()))?;
            Ok(UndoReply {
                done: true,
                count,
                changed: Vec::new(),
            })
        }
    }
}

/// 一个项目的后台命令（项目对话顶上的小标记：留着的 dev server、这一回起的，2.0.0 第 8 期）
#[tauri::command]
pub fn project_background(project: String) -> Vec<super::background::Info> {
    super::background::list(&project).iter().map(|b| b.info()).collect()
}

/// 点了停。等它真停最多 3 秒：在线程池里跑，不占主线程
#[tauri::command(async)]
pub fn project_background_stop(id: String) -> Result<(), String> {
    let b = super::background::get(&id).ok_or("这个后台命令不在了。")?;
    super::background::stop_and_wait(&b);
    Ok(())
}
