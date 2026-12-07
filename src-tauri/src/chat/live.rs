//! 正在回答的几回：界面每 0.2 秒问一次 `chat_live`，看状态行到哪一格、正文写到哪了；点停是 `chat_stop`。
//! 一段对话同时只有一回在答（`Runs`、`Claim`），退出时没等到收尾的存成一条「停了」的回答（`save_half`）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::{Value, json};

use super::body::paragraphs;
use super::store;
use crate::harness::ask::Answer;
use crate::harness::{self, AskCard, Ending, Step};
use crate::kb::cite;

/// 正在回答的那一回（界面轮询看到的样子）
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LiveView {
    pub run: String,
    /// 谁在答（角色 uid）
    pub author: String,
    pub steps: Vec<Step>,
    /// 正在写的正文
    pub text: String,
    pub started_at: String,
    /// 停在闸门上等站主的 ASK 卡（2.0.0 第 5 期）
    pub ask: Option<AskCard>,
    /// 任务板：这一回派的「工」「审」（2.0.0 第 7 期）
    pub board: Vec<harness::BoardItem>,
    /// 任务清单（2.0.0 第 11 期）
    pub plan: Vec<harness::PlanItem>,
    /// 这一回请来的角色答的（2.0.0 第 12 期）：和存下的那一条同一个样子（`guest::body`）
    pub guests: Vec<Value>,
    /// 这一回改的库（2.0.0 第 14 期）：「改了 3 条 · 撤销」，不带怎么撤
    pub changes: Vec<harness::perms::Row>,
    /// 同上，带怎么撤：只给 Rust（退出时没答完、出错了，存进 body 还能撤），不给界面
    #[serde(skip)]
    pub kept: Vec<harness::perms::Row>,
    /// 这一回接着写进的那条消息的位置（停在 ASK 卡上先存过的、答了卡接着开的一回）：界面不再单画那一条，只画这一回
    pub into: Option<i64>,
    /// 这一回请来的角色已经存进对话的有几条（停在 ASK 卡上时先存的）：对话刷新过（看得到 `into` 那一条）就不再画这几条
    pub guests_saved: usize,
    /// 编号表（2.0.3，这一支到这一回开始、加上这一回请来的角色引的）和站主这一回写的光秃秃的号：正在写的正文照它换号
    #[serde(skip)]
    pub turn: super::numbers::Turn,
    /// 正在写的正文里查过库的编号、其中库里没有的
    #[serde(skip)]
    pub checked: Vec<cite::Handle>,
    #[serde(skip)]
    pub gone: Vec<cite::Handle>,
}

impl LiveView {
    /// 正文里还没查过库的编号
    pub(super) fn unchecked(&self) -> Vec<cite::Handle> {
        cite::handles(&cite::with_aliases(&self.text, &self.turn.aliases)).into_iter().filter(|h| !self.checked.contains(h)).collect()
    }
}

/// 交给等着的闸门的
#[derive(Clone, Debug, PartialEq)]
pub enum Signal {
    Answer(Answer),
    /// 站主没回答，直接发了新消息
    Retire,
}

pub type Slot = Arc<Mutex<Option<Signal>>>;

struct Live {
    view: Arc<Mutex<LiveView>>,
    cancel: Arc<AtomicBool>,
    signal: Slot,
    author: String,
    /// 这一回的结果有人存了（平时是它自己的线程；退出时没等到它收尾，`window::drain` 替它存已经写出来的）
    saved: Arc<AtomicBool>,
}

/// 退出时还没收尾的一回：已经写出来的
pub struct Half {
    pub conv: String,
    pub author: String,
    pub view: LiveView,
    saved: Arc<AtomicBool>,
}

impl Half {
    /// 没存成（或者不该存）：还给它自己的线程，万一它赶在进程结束前收了尾
    pub fn give_back(&self) {
        self.saved.store(false, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub struct Runs {
    live: Mutex<HashMap<String, Live>>,
}

/// 占好的「在回答」的位置（[`Runs::claim`]）：起那一回的线程要用的几样（2.0.0 第 13 期：先占位、再存站主这一句、再起线程）
pub struct Claim {
    pub(super) view: Arc<Mutex<LiveView>>,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) signal: Slot,
    pub(super) saved: Arc<AtomicBool>,
    pub(super) author: String,
}

impl Claim {
    fn new(author: &str) -> Result<Claim, String> {
        Ok(Claim {
            view: Arc::new(Mutex::new(LiveView { run: crate::common::new_uid()?, author: author.into(), started_at: crate::text::now_iso(), ..Default::default() })),
            cancel: Arc::new(AtomicBool::new(false)),
            signal: Arc::new(Mutex::new(None)),
            saved: Arc::new(AtomicBool::new(false)),
            author: author.into(),
        })
    }

    /// 停这一回的开关（`chat_stop` 拨它）
    pub(super) fn cancel(&self) -> &AtomicBool {
        &self.cancel
    }

    fn live(&self) -> Live {
        Live { view: self.view.clone(), cancel: self.cancel.clone(), signal: self.signal.clone(), author: self.author.clone(), saved: self.saved.clone() }
    }
}

/// 这段对话正在回答
pub const BUSY: &str = "上一句还在回答。等它答完，或者先点停。";

/// 确认卡上「把这个文件夹挂成项目」那一项
pub(super) const ATTACH: &str = "挂上";

/// 答给一张已经不在等的卡
pub const CARD_GONE: &str = "这张卡已经收起来了。";

/// 中毒的锁照样用：某一回的线程崩了，不该让这段对话从此「一直在回答」、别的对话也跟着坏
pub(super) fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Runs {
    pub fn running(&self, conv: &str) -> bool {
        held(&self.live).contains_key(conv)
    }

    /// 占位：这段对话没在回答才占得到（查和占在同一把锁里，两处同时来只有一处占到）
    pub fn claim(&self, conv: &str, author: &str) -> Result<Claim, String> {
        let c = Claim::new(author)?;
        let mut live = held(&self.live);
        if live.contains_key(conv) {
            return Err(BUSY.into());
        }
        live.insert(conv.to_string(), c.live());
        Ok(c)
    }

    /// 占了没用上（存站主这一句没存成）：让出来。只让自己占的那一个
    pub fn release(&self, conv: &str, c: &Claim) {
        self.leave(conv, &c.view);
    }

    /// 一回收尾：拿掉自己（已经交给下一回的不动）
    pub(super) fn leave(&self, conv: &str, view: &Arc<Mutex<LiveView>>) {
        let mut live = held(&self.live);
        if live.get(conv).is_some_and(|l| Arc::ptr_eq(&l.view, view)) {
            live.remove(conv);
        }
    }

    /// 一回收尾、下一回直接接上（后台的活做完、主角色自己接）：位置原地换给新的那一回，中间没有「不在答」的空档
    pub(super) fn hand_over(&self, conv: &str, view: &Arc<Mutex<LiveView>>, author: &str) -> Option<Claim> {
        let c = Claim::new(author).ok()?;
        let mut live = held(&self.live);
        let mine = live.get(conv).is_some_and(|l| Arc::ptr_eq(&l.view, view));
        if !mine {
            return None;
        }
        live.insert(conv.to_string(), c.live());
        Some(c)
    }

    /// 正文里的段落编号（[P123]）已经照这段对话的表换成 [n]（新的接着往下编，和存下的一样）
    pub fn view(&self, conv: &str) -> Option<LiveView> {
        let mut v = held(&self.live).get(conv).map(|l| held(&l.view).clone())?;
        v.text = v.turn.live(&v.text, &v.gone);
        Some(v)
    }

    /// 交给等着的闸门（没在等：`Ok(false)`）。`card` 是这个回答冲着的那张卡的号：给了就得是正等着的那一张，
    /// 对不上的（连点两下、答的是上一张）不交、报 `CARD_GONE`。核对和交出去在同一把锁里，和 `ChatGate::wait` 不会岔开
    pub fn signal(&self, conv: &str, s: Signal, card: Option<&str>) -> Result<bool, String> {
        let l = held(&self.live);
        let Some(r) = l.get(conv) else { return Ok(false) };
        let v = held(&r.view);
        let Some(waiting) = &v.ask else { return Ok(false) };
        if card.is_some_and(|id| id != waiting.id) {
            return Err(CARD_GONE.into());
        }
        *held(&r.signal) = Some(s);
        Ok(true)
    }

    /// 测试：登记一段「在回答」的对话（App 里是 `start_with`）
    #[cfg(test)]
    pub fn watch(&self, conv: &str, view: Arc<Mutex<LiveView>>, signal: Slot, cancel: Arc<AtomicBool>) {
        held(&self.live).insert(conv.into(), Live { view, cancel, signal, author: "pith".into(), saved: Arc::default() });
    }

    /// 在跑的有几段（退出前问）
    pub fn count(&self) -> usize {
        held(&self.live).len()
    }

    /// 在跑的是哪几段对话（对话历史里标出来）
    pub fn list(&self) -> Vec<String> {
        held(&self.live).keys().cloned().collect()
    }

    /// 退出时没等到收尾的几回：把「存」的那一下拿过来（它的线程回头结束了也不再存一遍），交回各自写到哪了
    pub fn abandon(&self) -> Vec<Half> {
        held(&self.live)
            .iter()
            .filter(|(_, l)| !l.saved.swap(true, Ordering::SeqCst))
            .map(|(c, l)| Half { conv: c.clone(), author: l.author.clone(), view: held(&l.view).clone(), saved: l.saved.clone() })
            .collect()
    }

    /// 退出前：全部停掉（项目里的命令跟着结束整个进程组）
    pub fn stop_all(&self) {
        for r in held(&self.live).values() {
            r.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn stop(&self, conv: &str) {
        if let Some(r) = held(&self.live).get(conv) {
            r.cancel.store(true, Ordering::SeqCst);
        }
    }
}

/// 退出时没等到收尾的一回（[`Runs::abandon`]）：已经写出来的存成一条「停了」的回答，重开以后看得到。
/// 这一回已经有存下的那条（停在 ASK 卡上存过、接着开的一回：最后一条不是站主的）不动它，什么都没写出来的也不存
pub fn save_half(c: &rusqlite::Connection, half: &Half, now: &str) -> Result<bool, String> {
    let conv = super::numbers::numbered(c, &half.conv)?;
    // 后台的活做完、主角色自己接的一回：最后一条是任务卡（2.0.0 第 13 期）
    if conv.messages.last().is_none_or(|m| m.author != "you" && m.author != super::tasks::AUTHOR) || (half.view.text.trim().is_empty() && half.view.steps.is_empty()) {
        return Ok(false);
    }
    let mut turn = super::numbers::Turn::of(&conv.messages, None);
    let cites = turn.cites(c, &half.view.text)?;
    let text = cite::number_cites(&half.view.text, &cites);
    let body = json!({
        "steps": half.view.steps,
        "paragraphs": paragraphs(&text),
        "cites": cites,
        "board": half.view.board,
        "plan": half.view.plan,
        "ending": Ending::Stopped,
        "changes": half.view.kept,
    });
    store::add_message(c, &half.conv, &half.author, &body, now)?;
    Ok(true)
}
