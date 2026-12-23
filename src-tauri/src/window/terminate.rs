//! 程序坞退出、脚本的 `quit`、注销关机走 AppKit 的 `terminate:`，不经过菜单。tao 的 delegate 没有
//! `applicationShouldTerminate:`，AppKit 就直接退，最后一点没存的字丢了；这里给它补上。

use std::sync::OnceLock;

use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use objc2_foundation::NSAppleEventManager;

use super::{FLUSH, FlushState, flush, quit};

static APP: OnceLock<crate::AppHandle> = OnceLock::new();

/// 退出事件里写原因的那一项（AERegistry.h 的 kAEQuitReason）
const WHY: u32 = u32::from_be_bytes(*b"why?");

/// 系统要结束会话：注销、重启、关机（各有「先问一句」「直接来」两种），和 kAEQuitAll
fn ends_session(reason: u32) -> bool {
    matches!(&reason.to_be_bytes(), b"logo" | b"rlgo" | b"rrst" | b"rest" | b"rsdn" | b"shut" | b"quia")
}

/// 这次退出的 Apple Event 里写的原因；不是 Apple Event、没写就是 None
fn reason() -> Option<u32> {
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent()?;
    // 系统发的写在属性里，脚本发的写在参数里
    let why = event.attributeDescriptorForKeyword(WHY).or_else(|| event.paramDescriptorForKeyword(WHY))?;
    Some(match why.typeCodeValue() {
        0 => why.enumCodeValue(),
        code => code,
    })
}

extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: &AnyObject) -> NSApplicationTerminateReply {
    let Some(app) = APP.get() else { return NSApplicationTerminateReply::TerminateNow };
    let system = reason().is_some_and(ends_session);
    if system {
        // 不问、不取消（取消会拦住注销）。回了 Later，主线程在 AppKit 的模态循环里转，但 tao 的事件、WebKit 的 IPC 都挂在
        // common modes 上，`app:flush` 发得出去、`app_flushed` 收得回来；这期间再来的退出 AppKit 自己挡掉，不会再问到这里
        return if flush(app, true) { NSApplicationTerminateReply::TerminateLater } else { NSApplicationTerminateReply::TerminateNow };
    }
    if matches!(*FLUSH.state(), FlushState::Exiting) {
        return NSApplicationTerminateReply::TerminateNow;
    }
    quit(app);
    NSApplicationTerminateReply::TerminateCancel
}

/// 告诉系统可以退了。接着 AppKit 发 applicationWillTerminate:，tao 照样送出 `RunEvent::Exit`，收尾在那里做
pub fn release(app: &crate::AppHandle) {
    let _ = app.run_on_main_thread(|| {
        if let Some(mtm) = MainThreadMarker::new() {
            NSApplication::sharedApplication(mtm).replyToApplicationShouldTerminate(true);
        }
    });
}

/// 在主线程调（tao 的 delegate 已经装上了）
pub fn install(app: &crate::AppHandle) {
    let Some(delegate) = MainThreadMarker::new().and_then(|mtm| NSApplication::sharedApplication(mtm).delegate()) else { return };
    let delegate: &AnyObject = delegate.as_ref();
    let class = delegate.class();
    let method = sel!(applicationShouldTerminate:);
    // tao 以后自己有了就用它的，不盖掉
    if class.responds_to(method) || APP.set(app.clone()).is_err() {
        return;
    }
    let f: extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> NSApplicationTerminateReply = should_terminate;
    // SAFETY: 类已注册、一直在；函数的参数和返回值照 "Q@:@"（NSUInteger，id、SEL、id）
    unsafe {
        let imp: Imp = std::mem::transmute(f);
        objc2::ffi::class_addMethod(std::ptr::from_ref(class).cast_mut(), method, imp, c"Q@:@".as_ptr());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 只有注销重启关机才不问() {
        for code in [b"logo", b"rlgo", b"rrst", b"rest", b"rsdn", b"shut", b"quia"] {
            assert!(ends_session(u32::from_be_bytes(*code)));
        }
        assert!(!ends_session(0));
        assert!(!ends_session(u32::from_be_bytes(*b"why?")));
    }
}
