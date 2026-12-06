//! 关窗口不退出（2.0.0 第 7 期，`decisions/0055`）：关主窗口只是藏起来，回答在后台接着跑；点程序坞的图标回来；
//! ⌘Q（菜单里的「退出 Pith」）才退出，有回答在跑时先问。不加菜单栏图标。
//!
//! 菜单照 Tauri 的默认菜单，只把「退出」换成 Pith 自己的（默认的那个直接结束进程，问不了）。
//! 退出时停掉所有在跑的回答（项目里的命令跟着结束整个进程组），最多等几秒让它们存下来。

use std::time::{Duration, Instant};

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow, WindowEvent};

use crate::chat::run::Runs;
use crate::chat::tasks::Tasks;

pub const MAIN: &str = "main";
const QUIT: &str = "pith-quit";
/// 退出时等在跑的回答存下来，最多这么久
const DRAIN: Duration = Duration::from_secs(4);

/// 关窗口怎么办
#[derive(Debug, PartialEq, Eq)]
pub enum OnClose {
    /// 主窗口：藏起来
    Hide,
    /// 别的窗口：照常关
    Close,
}

pub fn on_close(label: &str) -> OnClose {
    if label == MAIN { OnClose::Hide } else { OnClose::Close }
}

/// 窗口事件：关主窗口只藏起来
pub fn handle_window<R: Runtime>(window: &tauri::Window<R>, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event
        && on_close(window.label()) == OnClose::Hide
    {
        api.prevent_close();
        let _ = window.hide();
    }
}

/// 主窗口拿回来（点程序坞的图标、点通知）
pub fn show<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(MAIN) {
        reveal(&w);
    }
}

fn reveal<R: Runtime>(w: &WebviewWindow<R>) {
    let _ = w.show();
    let _ = w.unminimize();
    let _ = w.set_focus();
}

/// 菜单：照 Tauri 的默认菜单，「退出」换成自己的
pub fn menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let name = app.package_info().name.clone();
    let quit = MenuItem::with_id(app, QUIT, format!("退出 {name}"), true, Some("CmdOrCtrl+Q"))?;
    let app_menu = Submenu::with_items(
        app,
        &name,
        true,
        &[
            &PredefinedMenuItem::about(app, None, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::services(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    let file = Submenu::with_items(app, "File", true, &[&PredefinedMenuItem::close_window(app, None)?])?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let view = Submenu::with_items(app, "View", true, &[&PredefinedMenuItem::fullscreen(app, None)?])?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::close_window(app, None)?,
        ],
    )?;
    Menu::with_items(app, &[&app_menu, &file, &edit, &view, &window])
}

/// 菜单里点的
pub fn handle_menu(app: &crate::AppHandle, id: &str) {
    if id == QUIT {
        quit(app);
    }
}

/// 问一句的话（没有回答、没有后台的活在跑：None，直接退出）
pub fn quit_question(running: usize, tasks: usize) -> Option<String> {
    let what = match (running, tasks) {
        (0, 0) => return None,
        (r, 0) => format!("还有 {r} 段对话在回答"),
        (0, t) => format!("还有 {t} 件后台的活在做"),
        (r, t) => format!("还有 {r} 段对话在回答、{t} 件后台的活在做"),
    };
    Some(format!("{what}。退出会停掉它们（已经写出来的回答留着；后台的活标「没做完」，下次不重跑）。"))
}

/// ⌘Q：有回答在跑先问
pub fn quit(app: &crate::AppHandle) {
    let running = app.state::<Runs>().count();
    let tasks = app.try_state::<Tasks>().map_or(0, |t| t.count());
    let Some(q) = quit_question(running, tasks) else {
        app.exit(0);
        return;
    };
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    show(app);
    let handle = app.clone();
    app.dialog()
        .message(q)
        .title("退出 Pith")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom("退出".into(), "不退出".into()))
        .show(move |yes| {
            if yes {
                handle.exit(0);
            }
        });
}

/// 真退出之前：停掉在跑的回答，等它们存下来（最多 `DRAIN`）；没等到的，已经写出来的替它存成一条「停了」的回答。
/// 回答都收了尾（各自停了这一回起的后台命令、拍了快照）以后，才停留着的 dev server（2.0.0 第 8 期）：
/// 先停后台命令，还在跑的那一回会读到它们「停了」，白走几步
pub fn drain(app: &crate::AppHandle) {
    // 后台的活先标「在退出」：停下的记「没做完」，不出卡、不接一回（2.0.0 第 13 期）
    let tasks = app.try_state::<Tasks>();
    if let Some(t) = &tasks {
        t.quit_all();
    }
    if let Some(runs) = app.try_state::<Runs>() {
        runs.stop_all();
        let start = Instant::now();
        while (runs.count() > 0 || tasks.as_ref().is_some_and(|t| t.count() > 0)) && start.elapsed() < DRAIN {
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Some(state) = app.try_state::<crate::AppState>() {
            let now = crate::text::now_iso();
            for half in runs.abandon() {
                if !matches!(state.with_db(|c| crate::chat::run::save_half(c, &half, &now)), Ok(true)) {
                    half.give_back();
                }
            }
        }
    }
    crate::project::background::stop_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_hides_the_main_window_and_quitting_asks_while_answers_run() {
        assert_eq!(on_close(MAIN), OnClose::Hide);
        assert_eq!(on_close("reader-12"), OnClose::Close);
        assert!(quit_question(0, 0).is_none(), "没在回答的直接退出");
        assert!(quit_question(2, 0).unwrap().contains("2 段对话"));
        assert!(quit_question(0, 3).unwrap().contains("3 件后台的活"), "只有后台的活在做也问");
        assert!(quit_question(1, 1).unwrap().contains("1 段对话在回答、1 件后台的活"));
    }
}
