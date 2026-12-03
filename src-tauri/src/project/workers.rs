//! 「工」划文件、同一个项目同时只让一回改文件（2.0.0 第 7 期，`decisions/0055`、`0057`）。
//! 划文件源自 Peck 的 `harness/agents.rs`（`covers`、`overlap`），照 Pith 改写：Pith 的「工」一批里并行跑、跑完主对话才接着走，
//! 所以不排队，重叠的直接拒（`harness::tools::Toolbox::run_all`）。
//!
//! 几个项目的对话各跑各的；同一个项目里，一回第一次要改文件（写、补丁、跑命令、引擎出文件、撤销）时先拿到这个项目的「笔」，
//! 拿不到就等（状态行写明在等哪段对话），这一回结束才放下。只读的一回不用等。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, LazyLock, Mutex};
use std::time::Duration;

/// `outer` 盖住 `path`（同一个，或者在它下面）
pub fn covers(outer: &Path, path: &Path) -> bool {
    path.starts_with(outer)
}

/// 两组有没有重叠（谁盖住谁都算）
pub fn overlap(a: &[PathBuf], b: &[PathBuf]) -> bool {
    a.iter().any(|x| b.iter().any(|y| covers(x, y) || covers(y, x)))
}

/// 每个项目的笔在谁手里：项目 uid → （对话 uid, 对话标题, 同一段对话拿了几次）
type Holders = HashMap<String, (String, String, usize)>;
static PENS: LazyLock<(Mutex<Holders>, Condvar)> =
    LazyLock::new(|| (Mutex::new(HashMap::new()), Condvar::new()));

/// 拿着的笔：丢了（这一回结束）就放下
pub struct Pen {
    project: String,
    conversation: String,
}

impl Drop for Pen {
    fn drop(&mut self) {
        let (lock, cv) = &*PENS;
        if let Ok(mut m) = lock.lock() {
            if let Some((c, _, n)) = m.get_mut(&self.project)
                && *c == self.conversation
            {
                *n -= 1;
                if *n == 0 {
                    m.remove(&self.project);
                }
            }
        }
        cv.notify_all();
    }
}

/// 拿这个项目的笔。别的对话拿着：先调一次 `waiting(那段对话的标题)`，再等它放下；点了停交回 Err
pub fn take(project: &str, conversation: &str, title: &str, cancel: &AtomicBool, waiting: &dyn Fn(&str)) -> Result<Pen, String> {
    let (lock, cv) = &*PENS;
    let mut m = lock.lock().map_err(|_| "内部错误".to_string())?;
    let mut told = false;
    loop {
        let other = match m.get_mut(project) {
            Some((c, t, _)) if c != conversation => t.clone(),
            Some((_, _, n)) => {
                *n += 1;
                return Ok(Pen { project: project.into(), conversation: conversation.into() });
            }
            None => {
                m.insert(project.into(), (conversation.into(), title.into(), 1));
                return Ok(Pen { project: project.into(), conversation: conversation.into() });
            }
        };
        if !told {
            told = true;
            waiting(&other);
        }
        if cancel.load(Ordering::SeqCst) {
            return Err("停了：没等到这个项目的另一段对话改完。".into());
        }
        m = cv.wait_timeout(m, Duration::from_millis(200)).map_err(|_| "内部错误".to_string())?.0;
    }
}

/// 这个项目的笔现在在哪段对话手里
#[cfg(test)]
pub fn holder(project: &str) -> Option<String> {
    PENS.0.lock().ok()?.get(project).map(|(c, ..)| c.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn areas_overlap_when_one_covers_the_other() {
        let p = |s: &str| PathBuf::from(s);
        assert!(overlap(&[p("/r/src")], &[p("/r/src/a.rs")]));
        assert!(overlap(&[p("/r/src/a.rs")], &[p("/r/src")]));
        assert!(overlap(&[p("/r")], &[p("/r/tests")]));
        assert!(!overlap(&[p("/r/src/a.rs")], &[p("/r/src/ab.rs")]));
        assert!(!overlap(&[p("/r/src")], &[p("/r/tests"), p("/r/README.md")]));
    }

    #[test]
    fn one_round_per_project_holds_the_pen_and_others_wait() {
        let cancel = AtomicBool::new(false);
        let first = take("proj-pen", "conv-a", "甲", &cancel, &|_| ()).unwrap();
        // 同一段对话再拿：照样拿到，放下一支还拿着另一支
        let first2 = take("proj-pen", "conv-a", "甲", &cancel, &|_| ()).unwrap();
        drop(take("proj-pen", "conv-a", "甲", &cancel, &|_| ()).unwrap());
        drop(first);
        assert_eq!(holder("proj-pen").as_deref(), Some("conv-a"));
        // 别的项目不挡
        let other = take("proj-other", "conv-b", "乙", &cancel, &|_| ()).unwrap();
        drop(other);
        // 同一个项目的另一段对话：等，第一段放下以后拿到
        let waited = Arc::new(Mutex::new(Vec::<String>::new()));
        let w = waited.clone();
        let h = std::thread::spawn(move || {
            let cancel = AtomicBool::new(false);
            let pen = take("proj-pen", "conv-b", "乙", &cancel, &|t| w.lock().unwrap().push(t.to_string())).unwrap();
            let who = holder("proj-pen");
            drop(pen);
            who
        });
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(*waited.lock().unwrap(), vec!["甲".to_string()], "状态行写在等哪段对话");
        assert_eq!(holder("proj-pen").as_deref(), Some("conv-a"));
        drop(first2);
        assert_eq!(h.join().unwrap().as_deref(), Some("conv-b"));
        // 等的时候点停
        let a = take("proj-pen", "conv-a", "甲", &cancel, &|_| ()).unwrap();
        let stop = AtomicBool::new(true);
        assert!(take("proj-pen", "conv-c", "丙", &stop, &|_| ()).is_err());
        drop(a);
        assert_eq!(holder("proj-pen"), None, "都放下了");
    }
}
