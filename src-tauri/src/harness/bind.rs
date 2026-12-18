//! 思考块绑着前文（2.0.0 第 16 期真实验收时撞上的 400）。
//!
//! Claude 5 系的思考块签名记着它前面的全部内容（系统、工具、更早的每条消息）；前面改了一个字，再把它发回去就是
//! 「bound to a different conversation」。一回之内要发的那一份会改前文：清掉较早的工具结果（`clear`）、页图只带最近几张
//! （`images::cap`）。所以每次发之前和上一次发的比：从第一处不一样起，后面模型消息里 Anthropic 的思考块都拿掉，
//! 拿掉过的以后一直拿掉（发出去的前文只往后长，新的思考块绑在拿掉以后的样子上，下一次照样有效）。
//! 一回开头的旧对话（系统提示可能变了）交给 API 的 `drop_block` 兜底（`gateway::anthropic`）。

use std::collections::BTreeSet;

use crate::gateway::{Message, Part, Provider, Role};

#[derive(Default)]
pub struct Bind {
    sent: Vec<Message>,
    stale: BTreeSet<usize>,
}

/// 拿掉一条模型消息里 Anthropic 的思考块；交回拿没拿
fn strip(m: &mut Message) -> bool {
    let before = m.parts.len();
    m.parts.retain(|p| !matches!(p, Part::Reasoning { opaque: Some(o), .. } if o.origin.provider == Provider::Anthropic));
    m.parts.len() != before
}

impl Bind {
    /// 改好要发的这一份（就地），记下它。交回这一次新拿掉了几条消息的思考
    pub fn fix(&mut self, cur: &mut [Message]) -> usize {
        for &i in &self.stale {
            if let Some(m) = cur.get_mut(i) {
                strip(m);
            }
        }
        let mut n = 0;
        if let Some(d) = self.sent.iter().zip(cur.iter()).position(|(a, b)| a != b) {
            for (i, m) in cur.iter_mut().enumerate().skip(d) {
                if m.role == Role::Assistant && strip(m) {
                    self.stale.insert(i);
                    n += 1;
                }
            }
        }
        self.sent = cur.to_vec();
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::{Opaque, Origin};
    use serde_json::json;

    fn thought(id: &str, provider: Provider) -> Message {
        let opaque = Opaque { origin: Origin { provider, model: "m".into() }, data: json!({ "type": "thinking", "signature": id }) };
        Message { role: Role::Assistant, parts: vec![Part::Reasoning { text: "想".into(), opaque: Some(opaque) }, Part::ToolCall { call_id: id.into(), name: "kb_read".into(), input: json!({}), signature: None }] }
    }
    fn result(id: &str, out: &str) -> Message {
        Message { role: Role::User, parts: vec![Part::ToolResult { call_id: id.into(), output: out.into(), is_error: false, loaded: Vec::new(), images: Vec::new() }] }
    }
    fn thinks(m: &Message) -> bool {
        m.parts.iter().any(|p| matches!(p, Part::Reasoning { .. }))
    }

    #[test]
    fn an_untouched_prefix_keeps_every_thought() {
        let mut b = Bind::default();
        let mut msgs = vec![Message::user("问"), thought("a", Provider::Anthropic), result("a", "原文")];
        assert_eq!(b.fix(&mut msgs.clone()), 0);
        msgs.extend([thought("b", Provider::Anthropic), result("b", "原文")]);
        let mut cur = msgs.clone();
        assert_eq!(b.fix(&mut cur), 0);
        assert!(thinks(&cur[1]) && thinks(&cur[3]));
    }

    #[test]
    fn an_edit_drops_later_thoughts_for_good_and_new_ones_stay() {
        let mut b = Bind::default();
        let mut msgs = vec![Message::user("问"), thought("a", Provider::Anthropic), result("a", "原文"), thought("b", Provider::Anthropic), result("b", "原文")];
        b.fix(&mut msgs.clone());
        // 清掉了第一份结果：它后面的思考（b）拿掉；它前面的（a）留着
        let mut cur = msgs.clone();
        cur[2] = result("a", "〔收起〕");
        assert_eq!(b.fix(&mut cur), 1);
        assert!(thinks(&cur[1]) && !thinks(&cur[3]));
        // 下一次：c 绑在拿掉以后的样子上，留着；b 还是拿掉
        msgs.extend([thought("c", Provider::Anthropic), result("c", "原文")]);
        let mut cur = msgs.clone();
        cur[2] = result("a", "〔收起〕");
        assert_eq!(b.fix(&mut cur), 0);
        assert!(thinks(&cur[1]) && !thinks(&cur[3]) && thinks(&cur[5]));
    }

    #[test]
    fn other_providers_keep_their_reasoning() {
        let mut b = Bind::default();
        let msgs = vec![Message::user("问"), thought("a", Provider::Openai), result("a", "原文"), thought("b", Provider::Openai), result("b", "原文")];
        b.fix(&mut msgs.clone());
        let mut cur = msgs.clone();
        cur[2] = result("a", "〔收起〕");
        assert_eq!(b.fix(&mut cur), 0);
        assert!(thinks(&cur[3]));
    }
}
