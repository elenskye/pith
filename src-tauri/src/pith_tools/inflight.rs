//! 正在办的工具调用：MCP 客户端发 `notifications/cancelled` 时照它找到那一次、置位。
//! 本机一个进程只有一家客户端（授权、会话号都空着）；云端几家共用一张表，按（授权, 会话号, 请求 id）认。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;

struct Entry {
    grant: String,
    session: Option<String>,
    /// JSON 文字：数字 1 和字符串 "1" 是两个
    id: String,
    stop: Arc<AtomicBool>,
}

#[derive(Default, Clone)]
pub(super) struct Inflight(Arc<Mutex<Vec<Entry>>>);

/// 登记着的一次调用，丢掉就是办完了
pub(crate) struct Running {
    table: Inflight,
    stop: Arc<AtomicBool>,
}

impl Inflight {
    fn entries(&self) -> MutexGuard<'_, Vec<Entry>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn enter(&self, grant: &str, session: Option<&str>, id: &Value) -> Running {
        let stop = Arc::new(AtomicBool::new(false));
        self.entries().push(Entry { grant: grant.into(), session: session.map(Into::into), id: id.to_string(), stop: stop.clone() });
        Running { table: self.clone(), stop }
    }

    /// 只在恰好对上一次时停它。云端的客户端不带会话号时，别的窗口可能也用着同一个 id：分不清就都不动
    pub(super) fn cancel(&self, grant: &str, session: Option<&str>, id: &Value) {
        let id = id.to_string();
        let entries = self.entries();
        let mut found = entries.iter().filter(|e| e.grant == grant && e.id == id && (session.is_none() || e.session.as_deref() == session));
        if let (Some(entry), None) = (found.next(), found.next()) {
            entry.stop.store(true, Ordering::Relaxed);
        }
    }
}

impl Running {
    pub(super) fn stop(&self) -> &AtomicBool {
        &self.stop
    }

    /// 办完了：先从表里拿掉再看取消没有。之后来的取消不算，记日志和回不回话看到的是同一个答案
    pub(super) fn settle(&self) -> bool {
        self.leave();
        self.stop.load(Ordering::Relaxed)
    }

    fn leave(&self) {
        self.table.entries().retain(|e| !Arc::ptr_eq(&e.stop, &self.stop));
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.leave();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_one_call_that_was_named_stops() {
        let table = Inflight::default();
        let calls = [
            ("甲", Some("s1"), json!(1)), ("甲", Some("s2"), json!(1)), ("甲", Some("s1"), json!("1")),
            ("乙", Some("s1"), json!(1)), ("甲", None, json!(7)),
        ];
        let running: Vec<_> = calls.iter().map(|(grant, session, id)| table.enter(grant, *session, id)).collect();
        let stopped = || running.iter().map(|r| r.stop().load(Ordering::Relaxed)).collect::<Vec<_>>();
        table.cancel("甲", None, &json!(1));
        table.cancel("丙", Some("s1"), &json!(1));
        table.cancel("甲", Some("s1"), &json!(7));
        table.cancel("甲", Some("s1"), &json!(2));
        assert_eq!(stopped(), [false; 5], "分不清是哪一次、别人的、没有的：都不动");
        table.cancel("甲", Some("s1"), &json!(1));
        assert_eq!(stopped(), [true, false, false, false, false]);
        table.cancel("甲", None, &json!("1"));
        table.cancel("甲", None, &json!(7));
        assert_eq!(stopped(), [true, false, true, false, true], "数字和字符串是两个 id；没有会话号的只剩一处就认");
        drop(running);
        assert!(table.entries().is_empty(), "办完就拿掉");
    }

    #[test]
    fn a_cancel_after_the_work_is_done_changes_nothing() {
        let table = Inflight::default();
        let (late, early) = (table.enter("", None, &json!(1)), table.enter("", None, &json!(2)));
        table.cancel("", None, &json!(2));
        assert!(early.settle());
        assert!(!late.settle(), "记日志时没取消");
        table.cancel("", None, &json!(1));
        assert!(!late.settle(), "照样回话");
    }
}
