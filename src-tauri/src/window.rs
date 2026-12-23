//! 关主窗口只藏起来，回答在后台接着跑。菜单栏可以重新打开 Pith；开发版默认从程序坞回来。
//! ⌘Q 和菜单栏的「退出 Pith」都会退出，有回答在跑时先问。
//!
//! 菜单照 Tauri 的默认菜单，只把「退出」换成 Pith 自己的（默认的那个直接结束进程，问不了）。
//! 退出时停掉所有在跑的回答，最多等几秒让它们存下来。
//! 真退出前先给主窗口发 `app:flush`，等前端存完盘调 `app_flushed`，最多等 `FLUSH_WAIT`；没存上、没等到就留着窗口，
//! 再退一次才真的走。程序坞、脚本、注销走 AppKit 那条路，接在 `terminate`。

#[cfg(target_os = "macos")]
pub mod terminate;

use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, mpsc};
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
/// 退出前叫前端存盘的事件，和最多等多久。存盘要等别的进程放开 Studio 写锁，给长一点；
/// 再长不行：注销时系统在等，后面还有 `DRAIN`，装正式版的脚本（`scripts/install-app.sh`）一共也只等 10 秒
const FLUSH_EVENT: &str = "app:flush";
const FLUSH_WAIT: Duration = Duration::from_secs(5);

/// 退出前等前端存盘：主窗口加载完了没有、谁在等回执
struct Flush {
    loaded: AtomicBool,
    /// 发出去还没收到回执的有几份：超时那一轮的回执晚到了，不能当成下一轮的（下一轮的字可能还没存）
    owed: AtomicU32,
    state: Mutex<FlushState>,
}

enum FlushState {
    Ready { failed: bool },
    /// `system`：注销、关机在等，这一轮不论存没存上都放行
    Waiting { reply: Option<mpsc::Sender<bool>>, failed: bool, system: bool },
    Exiting,
}

/// 要退出时：自己起一轮存盘，搭上正在等的那一轮，或者已经在退了
enum Begin {
    Wait(mpsc::Receiver<bool>),
    Joined,
    Exiting,
}

/// 一轮等完了怎么办
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// 没存上：窗口留着
    Stay,
    Exit,
    /// 告诉系统可以退了，由 AppKit 结束进程
    Release,
}

impl Flush {
    const fn new() -> Self {
        Self { loaded: AtomicBool::new(false), owed: AtomicU32::new(0), state: Mutex::new(FlushState::Ready { failed: false }) }
    }

    fn state(&self) -> MutexGuard<'_, FlushState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 只有第一份退出请求启动存盘。
    fn begin(&self, system: bool) -> Begin {
        let mut state = self.state();
        match &mut *state {
            FlushState::Ready { failed } => {
                let (tx, rx) = mpsc::channel();
                self.owed.fetch_add(1, Ordering::SeqCst);
                *state = FlushState::Waiting { reply: Some(tx), failed: *failed, system };
                Begin::Wait(rx)
            }
            FlushState::Waiting { system: waiting, .. } => {
                *waiting |= system;
                Begin::Joined
            }
            FlushState::Exiting => Begin::Exiting,
        }
    }

    /// 一轮只收一份回执，等待由发起退出的那一轮结束。
    fn done(&self, ok: bool) {
        let mut state = self.state();
        let owed = self.owed.load(Ordering::SeqCst).saturating_sub(1);
        self.owed.store(owed, Ordering::SeqCst);
        if owed == 0
            && let FlushState::Waiting { reply, .. } = &mut *state
            && let Some(tx) = reply.take()
        {
            let _ = tx.send(ok);
        }
    }

    /// `ok`：前端的回执，None 是没等到，和没存上一样：第一次留着窗口，再退一次才走（前端死了也退得掉）
    fn finish(&self, ok: Option<bool>) -> Next {
        let mut state = self.state();
        let next = match *state {
            FlushState::Waiting { system: true, .. } => Next::Release,
            FlushState::Waiting { failed: false, .. } if ok != Some(true) => Next::Stay,
            _ => Next::Exit,
        };
        *state = if next == Next::Stay { FlushState::Ready { failed: true } } else { FlushState::Exiting };
        next
    }

    /// 没有前端可等，直接退
    fn skip(&self) {
        *self.state() = FlushState::Exiting;
    }

    /// 页面重新加载，之前那一页欠的回执不会来了
    fn page(&self, loaded: bool) {
        self.loaded.store(loaded, Ordering::SeqCst);
        if !loaded {
            self.owed.store(0, Ordering::SeqCst);
        }
    }
}

static FLUSH: Flush = Flush::new();
static ASKING: AtomicBool = AtomicBool::new(false);

/// 页面加载事件：记下主窗口加载完了没有
pub fn page_load<R: Runtime>(webview: &Webview<R>, payload: &PageLoadPayload<'_>) {
    if webview.label() == MAIN {
        FLUSH.page(payload.event() == PageLoadEvent::Finished);
    }
}

/// 前端存完盘的回执
#[tauri::command]
pub fn app_flushed(window: crate::WebviewWindow, ok: bool) {
    if window.label() == MAIN {
        FLUSH.done(ok);
    }
}

/// 起一轮存盘（或搭上正在等的那一轮），等待在别的线程，不挡主线程。
/// 交回 false：不用等，现在就能退（主窗口不在、没加载完，或已经在退了）
fn flush(app: &crate::AppHandle, system: bool) -> bool {
    let rx = match FLUSH.begin(system) {
        Begin::Wait(rx) => rx,
        Begin::Joined => return true,
        Begin::Exiting => return false,
    };
    if app.get_webview_window(MAIN).is_none()
        || !FLUSH.loaded.load(Ordering::SeqCst)
        || app.emit_to(MAIN, FLUSH_EVENT, ()).is_err()
    {
        FLUSH.skip();
        return false;
    }
    let handle = app.clone();
    std::thread::spawn(move || match FLUSH.finish(rx.recv_timeout(FLUSH_WAIT).ok()) {
        Next::Stay => show(&handle),
        Next::Exit => handle.exit(0),
        Next::Release => {
            #[cfg(target_os = "macos")]
            terminate::release(&handle);
        }
    });
    true
}

/// 先让前端存盘再退出
fn exit_after_flush(app: &crate::AppHandle) {
    if !flush(app, false) {
        app.exit(0);
    }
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
    if !matches!(*FLUSH.state(), FlushState::Ready { .. }) {
        return;
    }
    let running = app.state::<Runs>().count() + app.state::<crate::maps::ai::Rooms>().count();
    let Some(q) = quit_question(running) else {
        exit_after_flush(app);
        return;
    };
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    show(app);
    // 这个框是系统进程画的，挡不住程序坞那边再来一次退出：已经问着就不叠第二个
    if ASKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let handle = app.clone();
    app.dialog()
        .message(q)
        .title("退出 Pith")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom("退出".into(), "不退出".into()))
        .show(move |yes| {
            ASKING.store(false, Ordering::SeqCst);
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

    fn start(flush: &Flush, system: bool) -> mpsc::Receiver<bool> {
        match flush.begin(system) {
            Begin::Wait(rx) => rx,
            _ => panic!("该起新的一轮"),
        }
    }

    #[test]
    fn 连续退出合用首轮等待且只收一份回执() {
        let flush = Flush::new();
        flush.done(false);
        let first = start(&flush, false);
        assert!(matches!(flush.begin(false), Begin::Joined));
        assert_eq!(first.try_recv(), Err(mpsc::TryRecvError::Empty));
        flush.done(true);
        flush.done(false);
        assert!(matches!(flush.begin(false), Begin::Joined));
        assert_eq!(first.try_recv(), Ok(true));
        assert_eq!(first.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        assert_eq!(flush.finish(Some(true)), Next::Exit);
    }

    #[test]
    fn 首次存盘失败留窗口而下次仍存盘再退出() {
        for retry_ok in [true, false] {
            let flush = Flush::new();
            let first = start(&flush, false);
            flush.done(false);
            assert_eq!(flush.finish(first.try_recv().ok()), Next::Stay);
            flush.done(true);
            let retry = start(&flush, false);
            assert_eq!(retry.try_recv(), Err(mpsc::TryRecvError::Empty));
            flush.done(retry_ok);
            assert_eq!(flush.finish(retry.try_recv().ok()), Next::Exit);
            assert!(matches!(flush.begin(false), Begin::Exiting));
        }
    }

    #[test]
    fn 存盘没回执先留窗口_再退一次才走() {
        let flush = Flush::new();
        let wait = |rx: mpsc::Receiver<bool>| rx.recv_timeout(Duration::from_millis(10)).ok();
        assert_eq!(flush.finish(wait(start(&flush, false))), Next::Stay);
        // 前端一直不响应也退得掉
        assert_eq!(flush.finish(wait(start(&flush, false))), Next::Exit);
        flush.done(false);
        assert!(matches!(flush.begin(false), Begin::Exiting));
    }

    #[test]
    fn 上一轮晚到的回执不算这一轮的() {
        let flush = Flush::new();
        drop(start(&flush, false));
        assert_eq!(flush.finish(None), Next::Stay);
        let again = start(&flush, false);
        flush.done(true);
        assert_eq!(again.try_recv(), Err(mpsc::TryRecvError::Empty), "这是上一轮的，这一轮的还没存完");
        flush.done(true);
        assert_eq!(again.try_recv(), Ok(true));

        // 页面重新加载过：上一页欠的不再等
        let flush = Flush::new();
        drop(start(&flush, false));
        assert_eq!(flush.finish(None), Next::Stay);
        flush.page(false);
        flush.page(true);
        let again = start(&flush, false);
        flush.done(true);
        assert_eq!(again.try_recv(), Ok(true));
    }

    #[test]
    fn 注销不论存没存上都放行() {
        for ok in [Some(true), Some(false), None] {
            let flush = Flush::new();
            drop(start(&flush, true));
            assert_eq!(flush.finish(ok), Next::Release);
            assert!(matches!(flush.begin(true), Begin::Exiting), "再问就放行，不再起一轮");
            // ⌘Q 等到一半时注销：搭上那一轮，没存上也不留窗口
            let flush = Flush::new();
            drop(start(&flush, false));
            assert!(matches!(flush.begin(true), Begin::Joined));
            assert!(matches!(flush.begin(false), Begin::Joined), "后来的普通退出不把它改回去");
            assert_eq!(flush.finish(ok), Next::Release);
        }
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
