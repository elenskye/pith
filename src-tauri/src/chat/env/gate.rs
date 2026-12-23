//! ASK 卡的等待、确认与存盘。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::ChatEnv;
use crate::chat::run::{LiveView, Resume, Signal, Slot, held, reply_body, resumed, save_reply};
use crate::chat::{body, numbers, store};
use crate::harness::ask::{Answer, Gate};
use crate::harness::perms::Row;
use crate::harness::tools::Toolbox;
use crate::harness::{self, AskCard, Asked, Ending};

/// App 里的闸门：卡片给界面（`LiveView::ask`）、存进库，等站主
pub struct ChatGate<'a> {
    pub conv: String,
    pub view: Arc<Mutex<LiveView>>,
    pub signal: Slot,
    /// 这一回存成的那条消息（接着开的一回一开始就有）
    pub message: Mutex<Option<i64>>,
    pub label: String,
    pub toolbox: &'a Toolbox,
    /// 接着开的一回：停下那一回存的、补上的结果、那张卡做成的改动。再停在卡上时先并进去，不然存的那条只剩后半段
    pub earlier: Mutex<Option<(Value, Resume, Option<Row>)>>,
}

impl ChatGate<'_> {
    /// 等站主：`Some(回答)`，或者没在等了（点停、没回答直接说了别的）
    ///
    /// 卡进门先清掉槽里剩的（上一张卡迟到的回答不能算到这一张头上）；挂卡、取回答、收卡都在 `view` 的锁里，
    /// `Runs::signal` 也先拿这把锁：回答要么交给它冲着的那张卡，要么不交
    pub(crate) fn wait(&self, card: &AskCard, cancel: &AtomicBool) -> Option<Signal> {
        wait_card(&self.view, &self.signal, card, cancel)
    }

    /// Pith 自己出的确认卡（花钱、Word 开着的那份的改动、撤销冲突）不存库，只在这一回里等。站主没答、直接说了别的：
    /// 这一回跟着停（不然它当成「不要」接着往下做，站主的新一句却在等它收尾）
    pub(crate) fn decide(&self, card: &AskCard, cancel: &AtomicBool) -> Option<Answer> {
        decide_card(&self.view, &self.signal, card, cancel)
    }
}

fn wait_card(view: &Arc<Mutex<LiveView>>, signal: &Slot, card: &AskCard, cancel: &AtomicBool) -> Option<Signal> {
    let mut card = card.clone();
    card.stamp();
    {
        let mut v = held(view);
        *held(signal) = None;
        v.ask = Some(card);
    }
    loop {
        {
            let mut v = held(view);
            let got = held(signal).take();
            if got.is_some() || cancel.load(Ordering::SeqCst) {
                v.ask = None;
                return got;
            }
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}

pub(super) fn decide_card(view: &Arc<Mutex<LiveView>>, signal: &Slot, card: &AskCard, cancel: &AtomicBool) -> Option<Answer> {
    match wait_card(view, signal, card, cancel) {
        Some(Signal::Answer(a)) => Some(a),
        Some(Signal::Retire) => {
            cancel.store(true, Ordering::SeqCst);
            None
        }
        None => None,
    }
}

impl ChatEnv<'_> {
    /// 等着时先存一份（App 退出了卡片还在）：这一回到现在的样子存成一条消息、卡片和这一批的结果存进 `chat_asks`
    pub(super) fn keep(&self, g: &ChatGate, gate: &Gate) -> Result<(), String> {
        let mut o = gate.out.clone();
        o.asks.push(Asked { card: gate.card.clone(), call_id: gate.call_id.into(), answer: None, retired: false });
        o.waiting = true;
        o.ending = Ending::Asked;
        o.text = harness::answer_text(&o.turns, g.toolbox);
        if let Some((old, r, row)) = held(&g.earlier).as_ref() {
            o.changes.splice(0..0, row.clone());
            o = resumed(old, r, o, g.toolbox);
        }
        let now = crate::text::now_iso();
        let results = serde_json::to_value(gate.results).map_err(crate::common::err)?;
        let card = serde_json::to_value(gate.card).map_err(crate::common::err)?;
        // 快照在库的锁外面拍（要跑 git）
        let undo = self.undo.as_ref().and_then(|u| u.finish());
        let at = self.state.with_db(|c| {
            // 消息和卡一起存：只存下一半（有消息没卡）的话，站主看到一张答不了的卡
            let tx = crate::common::Tx::begin(c)?;
            let mut message = g.message.lock().map_err(|_| "内部错误".to_string())?;
            // 号照这一支的表接着编（2.0.3）：先存过的那一条不算（整条重写）
            let mut turn = numbers::Turn::load(c, &g.conv, *message)?;
            let cites = turn.cites(c, &body::cite_text(&o))?;
            let kept = turn.kept();
            let mut body = reply_body(
                &o,
                &g.label,
                &cites,
                &kept,
            );
            if let Some(r) = &undo {
                body["undo"] = json!(r);
            }
            let id = save_reply(c, &g.conv, store::ASSISTANT, *message, &body, &now)?;
            store::pending_put(c, &g.conv, &store::Pending { message: id, call_id: gate.call_id.into(), card, results }, &now)?;
            tx.commit()?;
            *message = Some(id);
            store::position_of(c, id)
        })?;
        // 界面：这一回接着写进存下的那条，对话刷新以后不再单画它（库的锁外面拿 view 的锁）
        if let Ok(mut v) = g.view.lock() {
            v.into = Some(at);
        }
        Ok(())
    }

    /// 引擎说要先问的花钱：一张「允许 / 不要」的卡，只在这一回里等（不存：点停、关了 App 就当「不要」）
    pub(super) fn confirm(&self, card: &AskCard) -> bool {
        let Some(g) = &self.gate else { return false };
        g.decide(card, self.cancel).is_some_and(|a| harness::ask::allowed(&a))
    }

    /// Pith 自己要先问的（撤销冲突）：同样只在这一回里等，交回点的那一项
    pub(super) fn choose(&self, card: &AskCard) -> Option<String> {
        let g = self.gate.as_ref()?;
        g.decide(card, self.cancel).and_then(|a| harness::ask::picked(&a))
    }
}
