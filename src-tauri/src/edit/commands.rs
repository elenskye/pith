//! 文献库的改动：条目、标签、集合、回收站的命令，和它们共用的「改完更新索引」「压进撤销那一摞」（⌘Z / ⌘⇧Z）。

use rusqlite::Connection;
use tauri::State;

use crate::{AppState, enqueue_lookups, metadata, search};
use crate::edit;

/// 改完库之后：更新搜索索引，涉及的条目的原件照新题名改名（`originals::sync`，在撤销记录之外做）。
/// 索引是派生数据：失败只记日志（下次启动会检查重建），不让已经成功的修改报错；改名不成下次再试。
pub(crate) fn after_change(state: &AppState, c: &Connection, refs: &[search::DocRef]) {
    if let Err(e) = search::update(c, refs) {
        eprintln!("更新搜索索引失败：{e}");
    }
    let items = crate::originals::items_of(c, refs);
    if !items.is_empty() {
        crate::originals::sync(c, &crate::studio::resolve(c, &state.paths.root), &items);
    }
}

/// 执行一个会改库的操作，并按它返回的文档更新索引。
pub(crate) fn mutate<T>(state: &AppState, f: impl FnOnce(&Connection) -> Result<(T, Vec<search::DocRef>), String>) -> Result<T, String> {
    state.with_db(|c| {
        let (out, refs) = f(c)?;
        after_change(state, c, &refs);
        Ok(out)
    })
}

/// 文献库里能撤销的改动：记下改了什么，压进撤销的一摞（`edit::undo`），再更新索引。锁的先后：库 → 撤销记录
pub(crate) fn undoable<T>(state: &AppState, label: &str, f: impl FnOnce(&Connection) -> Result<(T, Vec<search::DocRef>), String>) -> Result<T, String> {
    undoable_kept(state, label, "MCP", f).map(|(out, _)| out)
}

/// 压进撤销那一摞的一步：（号, changeset）
pub(crate) type Kept = (String, Vec<u8>);

/// 同上，交回压进去的那一步的号和 changeset（对话里改库，2.0.0 第 14 期：回答里那一行的「撤销」认它）；什么都没改是 None。
/// `caller` 是调用方的显示名，只在本机 MCP 里记进 `library_steps`
pub(crate) fn undoable_kept<T>(state: &AppState, label: &str, caller: &str, f: impl FnOnce(&Connection) -> Result<(T, Vec<search::DocRef>), String>) -> Result<(T, Option<Kept>), String> {
    state.with_db(|c| {
        let ((out, refs), kept) = keep(state, c, label, caller, f)?;
        after_change(state, c, &refs);
        Ok((out, kept))
    })
}

/// 改库的结果和要更新索引的文档
type Changed<T> = (T, Vec<search::DocRef>);

/// 记一步。改库和记这一步在同一个写事务里（开头就拿写锁，App 和本机 MCP 两个进程的步先后不乱）：
/// 本机 MCP（另一个进程，`AppState::apart`）记进 `library_steps`，回滚了这一行也没有；
/// App 里先收进那张表里已有的（都在这一步之前），再压这一步
fn keep<T>(state: &AppState, c: &Connection, label: &str, caller: &str, f: impl FnOnce(&Connection) -> Result<Changed<T>, String>) -> Result<(Changed<T>, Option<Kept>), String> {
    if state.apart {
        return write_tx(c, |c| {
            let (done, cs) = edit::undo::record(c, f)?;
            let kept = match cs {
                Some(bytes) => Some((format!("mcp-{}", edit::undo::stash(c, label, caller, &bytes, &done.1)?), bytes)),
                None => None,
            };
            Ok((done, kept))
        });
    }
    let mut h = history(state)?;
    let (done, cs, stashed) = write_tx(c, |c| {
        let (done, cs) = edit::undo::record(c, f)?;
        Ok((done, cs, edit::undo::unstash(c)?))
    })?;
    h.absorb(stashed);
    let kept = cs.map(|bytes| (h.push(label, bytes.clone(), done.1.clone()), bytes));
    Ok((done, kept))
}

pub(super) fn history(state: &AppState) -> Result<std::sync::MutexGuard<'_, edit::undo::History>, String> {
    state.history.lock().map_err(|_| "撤销记录异常，请重启 App".to_string())
}

/// 一开头就拿写锁的事务（别的进程插不进来），出错整个回滚；已在事务里的嵌一层（`Tx`）
pub(super) fn write_tx<T>(c: &Connection, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
    if !c.is_autocommit() {
        let tx = crate::common::Tx::begin(c)?;
        let out = f(&tx)?;
        tx.commit()?;
        return Ok(out);
    }
    c.execute_batch("BEGIN IMMEDIATE").map_err(crate::common::err)?;
    let out = f(c).and_then(|out| c.execute_batch("COMMIT").map(|_| out).map_err(crate::common::err));
    if out.is_err() {
        let _ = c.execute_batch("ROLLBACK");
    }
    out
}

/// 撤掉文献库里指定的一步（不必是上一步，2.0.0 第 14 期），照记下的文档更新索引
pub(crate) fn revert_step(state: &AppState, id: &str, forward: &[u8], refs: Vec<search::DocRef>) -> Result<edit::undo::Reverted, String> {
    let verified = edit::undo::verify_originals(state, Some((id, forward)), false)?;
    state.with_db(|c| {
        let mut h = history(state)?;
        let r = edit::undo::revert(c, &mut h, id, forward, refs, &verified)?;
        if let edit::undo::Reverted::Done(refs) = &r {
            after_change(state, c, refs);
        }
        Ok(r)
    })
}

/// ⌘Z / ⌘⇧Z：撤销、重做文献库的上一步，照它记下的文档更新索引
pub(crate) fn step_back(state: &AppState, redo: bool) -> Result<edit::undo::Done, String> {
    let verified = edit::undo::verify_originals(state, None, redo)?;
    state.with_db(|c| {
        let mut h = history(state)?;
        let done = edit::undo::step_back(c, &mut h, redo, &verified)?;
        after_change(state, c, &done.refs);
        Ok(done)
    })
}

#[tauri::command(async)]
pub fn library_undo(state: State<AppState>) -> Result<edit::undo::Done, String> {
    step_back(&state, false)
}

#[tauri::command(async)]
pub fn library_redo(state: State<AppState>) -> Result<edit::undo::Done, String> {
    step_back(&state, true)
}

#[tauri::command(async)]
pub fn items_create(state: State<AppState>, item_type: String, collection_id: Option<i64>) -> Result<i64, String> {
    undoable(&state, "新建条目", |c| edit::item_create(c, &item_type, collection_id).map(|id| (id, vec![search::DocRef::item(id)])))
}

#[tauri::command(async)]
pub fn items_update(app: crate::AppHandle, state: State<AppState>, id: i64, patch: edit::ItemPatch) -> Result<(), String> {
    // 站主在界面上改的：字段记 user（入库、补全不再换掉）
    undoable(&state, "改条目", |c| Ok(((), edit::item_update_by(c, id, &patch, &edit::By::user())?)))?;
    // 填了 / 改了 DOI、ISBN（或 extra 里的「DOI: …」）：打开了自动补全就去查（标识没变的不会重复查）
    let touched = patch.fields.iter().any(|(k, v)| ["DOI", "ISBN", "extra"].contains(&k.as_str()) && !v.trim().is_empty());
    if touched && state.with_db(|c| Ok(metadata::auto_allowed(c)))? {
        enqueue_lookups(&app, &[id], "edit");
    }
    Ok(())
}

#[tauri::command(async)]
pub fn items_set_field(state: State<AppState>, ids: Vec<i64>, field: String, value: String) -> Result<(), String> {
    undoable(&state, "批量改", |c| Ok(((), edit::items_set_field_by(c, &ids, &field, &value, &edit::By::user())?)))
}

#[tauri::command(async)]
pub fn items_merge(state: State<AppState>, master_id: i64, other_ids: Vec<i64>) -> Result<(), String> {
    undoable(&state, "合并", |c| Ok(((), edit::items_merge(c, master_id, &other_ids)?)))
}

#[tauri::command(async)]
pub fn tags_add(state: State<AppState>, targets: Vec<edit::Target>, name: String) -> Result<(), String> {
    undoable(&state, "加标签", |c| Ok(((), edit::tags_add(c, &targets, &name)?)))
}

#[tauri::command(async)]
pub fn tags_remove(state: State<AppState>, targets: Vec<edit::Target>, name: String) -> Result<(), String> {
    undoable(&state, "去掉标签", |c| Ok(((), edit::tags_remove(c, &targets, &name)?)))
}

#[tauri::command(async)]
pub fn tags_rename(state: State<AppState>, id: i64, name: String) -> Result<(), String> {
    undoable(&state, "改标签名", |c| Ok(((), edit::tag_rename(c, id, &name)?)))
}

#[tauri::command(async)]
pub fn tags_delete(state: State<AppState>, id: i64) -> Result<(), String> {
    undoable(&state, "删标签", |c| Ok(((), edit::tag_delete(c, id)?)))
}

#[tauri::command(async)]
pub fn collections_create(state: State<AppState>, name: String, parent_id: Option<i64>) -> Result<i64, String> {
    undoable(&state, "新建集合", |c| Ok((edit::collection_create(c, &name, parent_id)?, vec![])))
}

#[tauri::command(async)]
pub fn collections_rename(state: State<AppState>, id: i64, name: String) -> Result<(), String> {
    undoable(&state, "改集合名", |c| Ok((edit::collection_rename(c, id, &name)?, vec![])))
}

#[tauri::command(async)]
pub fn collections_move(state: State<AppState>, id: i64, parent_id: Option<i64>) -> Result<(), String> {
    undoable(&state, "挪集合", |c| Ok((edit::collection_move(c, id, parent_id)?, vec![])))
}

#[tauri::command(async)]
pub fn collections_add(state: State<AppState>, id: i64, targets: Vec<edit::Target>) -> Result<usize, String> {
    undoable(&state, "放进集合", |c| Ok((edit::collection_add(c, id, &targets)?, vec![])))
}

#[tauri::command(async)]
pub fn collections_remove(state: State<AppState>, id: i64, targets: Vec<edit::Target>) -> Result<usize, String> {
    undoable(&state, "移出集合", |c| Ok((edit::collection_remove(c, id, &targets)?, vec![])))
}

#[tauri::command(async)]
pub fn trash_move(state: State<AppState>, targets: Vec<edit::Target>) -> Result<(), String> {
    undoable(&state, "移进回收站", |c| Ok(((), edit::trash(c, &targets)?)))
}

#[tauri::command(async)]
pub fn trash_restore(state: State<AppState>, targets: Vec<edit::Target>) -> Result<(), String> {
    undoable(&state, "拿回来", |c| Ok(((), edit::restore(c, &targets)?)))
}

#[tauri::command(async)]
pub fn trash_delete(state: State<AppState>, targets: Vec<edit::Target>) -> Result<edit::DeleteReport, String> {
    let trash = crate::originals::Trash::for_data(&state.paths.root);
    mutate(&state, |c| edit::delete_forever(c, &state.paths.backups, &crate::studio::resolve(c, &state.paths.root), &trash, &targets))
}

#[tauri::command(async)]
pub fn trash_empty(state: State<AppState>) -> Result<edit::DeleteReport, String> {
    let trash = crate::originals::Trash::for_data(&state.paths.root);
    mutate(&state, |c| edit::empty_trash(c, &state.paths.backups, &crate::studio::resolve(c, &state.paths.root), &trash))
}
