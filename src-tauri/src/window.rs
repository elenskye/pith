//! 关主窗口只藏起来，回答在后台接着跑。菜单栏可以重新打开 Pith；开发版默认从程序坞回来。
//! ⌘Q 和菜单栏的「退出 Pith」都会退出，有回答在跑时先问。
//!
//! 菜单照 Tauri 的默认菜单，只把「退出」换成 Pith 自己的（默认的那个直接结束进程，问不了）。
//! 退出时停掉所有在跑的回答，最多等几秒让它们存下来。
//! 真退出前先给主窗口发 `app:flush`，等前端存完盘调 `app_flushed`，最多等 2 秒。

use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::webview::{PageLoadEvent, PageLoadPayload};
use tauri::{AppHandle, Emitter, Manager, Runtime, Webview, WebviewWindow, WindowEvent};

use crate::chat::run::Runs;

pub const MAIN: &str = "main";
const QUIT: &str = "pith-quit";
const TRAY: &str = "pith-tray";
const TRAY_OPEN: &str = "pith-tray-open";
const TRAY_QUIT: &str = "pith-tray-quit";
/// 退出时等在跑的回答存下来，最多这么久
const DRAIN: Duration = Duration::from_secs(4);
/// 退出前叫前端存盘的事件，和最多等多久
const FLUSH_EVENT: &str = "app:flush";
const FLUSH_WAIT: Duration = Duration::from_secs(2);

/// 退出前等前端存盘：主窗口加载完了没有、谁在等回执
struct Flush {
    loaded: AtomicBool,
    state: Mutex<FlushState>,
}

enum FlushState {
    Ready { failed: bool },
    Waiting { reply: Option<mpsc::Sender<bool>>, failed: bool },
    Exiting,
}

impl Flush {
    const fn new() -> Self {
        Self { loaded: AtomicBool::new(false), state: Mutex::new(FlushState::Ready { failed: false }) }
    }

    /// 只有第一份退出请求启动存盘。
    fn begin(&self) -> Option<mpsc::Receiver<bool>> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let FlushState::Ready { failed } = *state else { return None };
        let (tx, rx) = mpsc::channel();
        *state = FlushState::Waiting { reply: Some(tx), failed };
        Some(rx)
    }

    /// 一轮只收一份回执，等待由发起退出的那一轮结束。
    fn done(&self, ok: bool) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let FlushState::Waiting { reply, .. } = &mut *state
            && let Some(tx) = reply.take()
        {
            let _ = tx.send(ok);
        }
    }

    fn finish(&self, ok: Option<bool>) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if ok == Some(false) && matches!(*state, FlushState::Waiting { failed: false, .. }) {
            *state = FlushState::Ready { failed: true };
            false
        } else {
            *state = FlushState::Exiting;
            true
        }
    }
}

static FLUSH: Flush = Flush::new();

/// 页面加载事件：记下主窗口加载完了没有
pub fn page_load<R: Runtime>(webview: &Webview<R>, payload: &PageLoadPayload<'_>) {
    if webview.label() == MAIN {
        FLUSH.loaded.store(payload.event() == PageLoadEvent::Finished, Ordering::SeqCst);
    }
}

/// 前端存完盘的回执
#[tauri::command]
pub fn app_flushed(window: crate::WebviewWindow, ok: bool) {
    if window.label() == MAIN {
        FLUSH.done(ok);
    }
}

/// 先让前端存盘再退出；主窗口不在、没加载完就直接退出。等待在别的线程，不挡主线程
fn exit_after_flush(app: &crate::AppHandle) {
    let Some(rx) = FLUSH.begin() else { return };
    if app.get_webview_window(MAIN).is_none()
        || !FLUSH.loaded.load(Ordering::SeqCst)
        || app.emit_to(MAIN, FLUSH_EVENT, ()).is_err()
    {
        FLUSH.finish(None);
        app.exit(0);
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        if FLUSH.finish(rx.recv_timeout(FLUSH_WAIT).ok()) {
            handle.exit(0);
        } else {
            show(&handle);
        }
    });
}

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

fn should_create_tray(is_dev: bool, tray_env: Option<&OsStr>) -> bool {
    !is_dev || tray_env == Some(OsStr::new("1"))
}

pub fn create_tray(app: &crate::AppHandle) -> tauri::Result<bool> {
    if !should_create_tray(crate::paths::is_dev(), std::env::var_os("PITH_TRAY").as_deref()) {
        return Ok(false);
    }
    let open = MenuItem::with_id(app, TRAY_OPEN, "打开 Pith", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, TRAY_QUIT, "退出 Pith", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    TrayIconBuilder::with_id(TRAY)
        .icon(Image::from_bytes(include_bytes!("../icons/tray.png"))?)
        .icon_as_template(true)
        .tooltip("Pith")
        .menu(&menu)
        .build(app)?;
    Ok(true)
}

pub fn starts_hidden(hidden_requested: bool, has_tray: bool) -> bool {
    hidden_requested && has_tray
}

/// 窗口事件：关主窗口只藏起来
pub fn handle_window<R: Runtime>(window: &tauri::Window<R>, event: &WindowEvent) {
    match event {
        WindowEvent::CloseRequested { api, .. } if on_close(window.label()) == OnClose::Hide => {
            api.prevent_close();
            let _ = window.hide();
        }
        #[cfg(target_os = "macos")]
        WindowEvent::Destroyed => {}
        _ => return,
    }
    #[cfg(target_os = "macos")]
    hide_dock_if_no_windows(window.app_handle());
}

#[cfg(target_os = "macos")]
pub fn hide_dock_if_no_windows<R: Runtime>(app: &AppHandle<R>) {
    if app.tray_by_id(TRAY).is_some()
        && app.webview_windows().values().all(|w| {
            matches!(w.is_visible(), Ok(false)) && (w.label() != MAIN || matches!(w.is_minimized(), Ok(false)))
        })
    {
        let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    }
}

/// 主窗口拿回来（点菜单栏或程序坞的图标、退出前问的时候）
pub fn show<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(MAIN) {
        reveal(&w);
    }
}

fn reveal<R: Runtime>(w: &WebviewWindow<R>) {
    #[cfg(target_os = "macos")]
    if w.app_handle().tray_by_id(TRAY).is_some() {
        let _ = w.app_handle().set_activation_policy(tauri::ActivationPolicy::Regular);
    }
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
    match id {
        TRAY_OPEN => show(app),
        QUIT | TRAY_QUIT => quit(app),
        _ => {}
    }
}

/// 问一句的话（没有回答在跑：None，直接退出）
pub fn quit_question(running: usize) -> Option<String> {
    (running > 0).then(|| format!("还有 {running} 段对话在回答。退出会停掉它们。"))
}

/// ⌘Q：有回答在跑先问
pub fn quit(app: &crate::AppHandle) {
    if !matches!(*FLUSH.state.lock().unwrap_or_else(|e| e.into_inner()), FlushState::Ready { .. }) {
        return;
    }
    let running = app.state::<Runs>().count() + app.state::<crate::maps::ai::Rooms>().count();
    let Some(q) = quit_question(running) else {
        exit_after_flush(app);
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
                exit_after_flush(&handle);
            }
        });
}

/// 真退出之前：停掉在跑的回答，等它们存下来（最多 `DRAIN`）；没等到的，已经写出来的替它存成一条「停了」的回答
pub fn drain(app: &crate::AppHandle) {
    let runs = app.try_state::<Runs>();
    let maps = app.try_state::<crate::maps::ai::Rooms>();
    let start = Instant::now();
    if let Some(runs) = &runs {
        runs.stop_all();
    }
    if let Some(maps) = &maps {
        maps.shutdown();
    }
    while (runs.as_ref().is_some_and(|r| r.count() > 0) || maps.as_ref().is_some_and(|r| r.count() > 0))
        && start.elapsed() < DRAIN
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    if let Some(runs) = runs
        && let Some(state) = app.try_state::<crate::AppState>()
    {
        let now = crate::text::now_iso();
        for half in runs.abandon() {
            if !matches!(state.with_db(|c| crate::chat::run::save_half(c, &half, &now)), Ok(true)) {
                half.give_back();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_hides_the_main_window_and_quitting_asks_while_answers_run() {
        assert_eq!(on_close(MAIN), OnClose::Hide);
        assert_eq!(on_close("reader-12"), OnClose::Close);
        assert!(quit_question(0).is_none(), "没在回答的直接退出");
        assert!(quit_question(2).unwrap().contains("2 段对话"));
    }

    #[test]
    fn 连续退出合用首轮等待且只收一份回执() {
        let flush = Flush::new();
        flush.done(false);
        let first = flush.begin().unwrap();
        assert!(flush.begin().is_none());
        assert_eq!(first.try_recv(), Err(mpsc::TryRecvError::Empty));
        flush.done(true);
        flush.done(false);
        assert!(flush.begin().is_none());
        assert_eq!(first.try_recv(), Ok(true));
        assert_eq!(first.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        assert!(flush.finish(Some(true)));
    }

    #[test]
    fn 首次存盘失败留窗口而下次仍存盘再退出() {
        for retry_ok in [true, false] {
            let flush = Flush::new();
            let first = flush.begin().unwrap();
            flush.done(false);
            assert!(!flush.finish(first.try_recv().ok()));
            flush.done(true);
            let retry = flush.begin().unwrap();
            assert_eq!(retry.try_recv(), Err(mpsc::TryRecvError::Empty));
            flush.done(retry_ok);
            assert!(flush.finish(retry.try_recv().ok()));
            assert!(flush.begin().is_none());
        }
    }

    #[test]
    fn 存盘没回执到时仍退出() {
        let flush = Flush::new();
        let rx = flush.begin().unwrap();
        assert_eq!(FLUSH_WAIT, Duration::from_secs(2));
        let reply = rx.recv_timeout(Duration::from_millis(10));
        assert_eq!(reply, Err(mpsc::RecvTimeoutError::Timeout));
        assert!(flush.finish(reply.ok()));
        flush.done(false);
        assert!(flush.begin().is_none());
    }

    #[test]
    fn tray_is_default_in_release_and_opt_in_for_dev() {
        assert!(should_create_tray(false, None));
        assert!(should_create_tray(false, Some(OsStr::new("0"))));
        assert!(!should_create_tray(true, None));
        assert!(!should_create_tray(true, Some(OsStr::new("true"))));
        assert!(should_create_tray(true, Some(OsStr::new("1"))));
    }

    #[test]
    fn hidden_start_requires_a_request_and_a_tray() {
        assert!(starts_hidden(true, true));
        assert!(!starts_hidden(true, false));
        assert!(!starts_hidden(false, true));
        assert!(!starts_hidden(false, false));
    }
}
