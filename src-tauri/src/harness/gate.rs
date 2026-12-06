//! 插件声明的「先问」（2.0.0 第 16 期，`decisions/0069`「先问三题」）：只有这一处。
//!
//! 插件的 `plugin.json` 写 `pith.ask_first: {questions, hint, before}`。这段对话（这一支）读进过这个插件的技能以后
//! （模型调了 `load_skill <插件>:…`，或站主打了它的斜杠命令、技能全文放在他那句前面），`before` 里的工具
//! （`delegate:search` 指 `delegate` 且 `kind = search`）在「问过」之前调用，直接交回一句错误，不算打转。
//!
//! 「问过」= 读进技能以后，这一支上站主答过的题数（几张卡加起来）≥ `questions`，或站主点了「跳过，直接说」，或问不了站主；
//! 这段对话已经有这个插件做的东西（调查：已经有报告，之后的追问）也算问过。流程不写进 `harness::run`。

use std::collections::HashMap;

use serde_json::Value;

use super::ask;
use crate::gateway::{Message, Part, Role};
use crate::plugins::{self, AskFirst};

/// 这个调用对得上 `before` 里的一项吗
fn listed(rule: &AskFirst, name: &str, input: &Value) -> bool {
    rule.before.iter().any(|b| match b.split_once(':') {
        Some((tool, kind)) => tool == name && input["kind"].as_str().unwrap_or("read") == kind,
        None => b == name,
    })
}

/// 一到十写成汉字（「至少三个问题」）
fn count(n: usize) -> String {
    const D: [&str; 11] = ["零", "一", "两", "三", "四", "五", "六", "七", "八", "九", "十"];
    D.get(n).map(|d| d.to_string()).unwrap_or_else(|| n.to_string())
}

/// 拒的那一句
pub fn refusal(rule: &AskFirst) -> String {
    let hint = if rule.hint.trim().is_empty() { String::new() } else { format!("（{}）", rule.hint.trim()) };
    format!("先用 ASK 卡问站主至少{}个问题{hint}，站主跳过了才能直接搜、读。", count(rule.questions))
}

/// 这一支上：读进过 `plugin` 的技能没有、读进以后问过没有。答过的题数几张卡加起来算；问不了站主（没有站主、卡存不下、
/// 这一回问满了，结果末尾是 `ask::ON_YOUR_OWN`）当跳过
fn state(plugin: &str, rule: &AskFirst, msgs: &[Message]) -> (bool, bool) {
    let prefix = format!("{plugin}:");
    let typed = format!("（站主用了 /{plugin}:");
    // 调用号 → （工具名, 参数）
    let mut calls: HashMap<&str, (&str, &Value)> = HashMap::new();
    let (mut loaded, mut asked, mut answered) = (false, false, 0);
    for m in msgs {
        for p in &m.parts {
            match p {
                Part::Text { text } if m.role == Role::User && text.contains(&typed) => loaded = true,
                Part::ToolCall { call_id, name, input, .. } => {
                    calls.insert(call_id.as_str(), (name.as_str(), input));
                }
                Part::ToolResult { call_id, output, is_error, .. } => {
                    let Some(&(name, input)) = calls.get(call_id.as_str()) else { continue };
                    match name {
                        "load_skill" if !is_error && input["name"].as_str().is_some_and(|n| n.trim().trim_start_matches('/').starts_with(&prefix)) => loaded = true,
                        "ask_user" if loaded => {
                            if output.trim_end().ends_with(ask::ON_YOUR_OWN) || (!is_error && output.starts_with(ask::SKIPPED)) {
                                asked = true;
                            } else if !is_error && output.starts_with(ask::ANSWERED) {
                                answered += input["questions"].as_array().map(Vec::len).unwrap_or(1);
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
    (loaded, asked || answered >= rule.questions)
}

/// 这个调用要不要先问：要就交回拒的那一句。`done`：这段对话已经有这个插件做的东西（调查：有报告），只在要拒时才问
pub fn ask_first(name: &str, input: &Value, msgs: &[Message], done: &dyn Fn(&str) -> bool) -> Option<String> {
    for p in plugins::builtin() {
        let Some(rule) = p.ask_first.as_ref().filter(|r| listed(r, name, input)) else { continue };
        let (loaded, asked) = state(&p.name, rule, msgs);
        if loaded && !asked && !done(&p.name) {
            return Some(refusal(rule));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(id: &str, name: &str, input: Value) -> Message {
        Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: id.into(), name: name.into(), input, signature: None }] }
    }

    fn result(id: &str, output: &str) -> Message {
        Message { role: Role::User, parts: vec![Part::ToolResult { call_id: id.into(), output: output.into(), is_error: false, images: vec![] }] }
    }

    fn card(n: usize) -> Value {
        json!({ "questions": (0..n).map(|i| json!({ "question": format!("第 {i} 题"), "header": "h", "multiSelect": false, "options": [{ "label": "a", "description": "" }, { "label": "b", "description": "" }] })).collect::<Vec<_>>() })
    }

    #[test]
    fn listed_tools_wait_for_three_answered_questions() {
        let never = |_: &str| false;
        let search = json!({ "kind": "search", "title": "t", "task": "x" });
        let mut msgs = vec![Message::user("青年失业率怎么算")];
        // 没读进技能：不管
        assert_eq!(ask_first("web_search", &json!({}), &msgs, &never), None);
        msgs.push(call("s", "load_skill", json!({ "name": "research:survey" })));
        msgs.push(result("s", "技能 research:survey（调查插件的技能）"));
        let why = ask_first("web_search", &json!({ "query": "x" }), &msgs, &never).unwrap();
        assert!(why.starts_with("先用 ASK 卡问站主至少三个问题（范围、口径和时间、拿来做什么）"), "{why}");
        assert!(ask_first("delegate", &search, &msgs, &never).is_some());
        assert!(ask_first("delegate", &json!({ "kind": "find" }), &msgs, &never).is_some());
        // 取网页、派「读」（没写 kind 也是读）也拦：问之前不往外读
        assert!(ask_first("web_fetch", &json!({ "url": "https://example.org" }), &msgs, &never).is_some());
        assert!(ask_first("delegate", &json!({ "kind": "read" }), &msgs, &never).is_some());
        assert!(ask_first("delegate", &json!({ "task": "读这几页" }), &msgs, &never).is_some());
        assert_eq!(ask_first("delegate", &json!({ "kind": "review" }), &msgs, &never), None, "「审」不拦");
        assert_eq!(ask_first("kb_search", &json!({}), &msgs, &never), None);
        // 有报告了（追问）：不拦
        assert_eq!(ask_first("web_search", &json!({}), &msgs, &|p| p == "research"), None);
        // 两题不够
        msgs.push(call("a", "ask_user", card(2)));
        msgs.push(result("a", "站主回答了：\n…"));
        assert!(ask_first("web_search", &json!({}), &msgs, &never).is_some(), "题数不够不算");
        assert!(ask_first("web_find", &json!({ "url": "https://example.org", "query": "x" }), &msgs, &never).is_some(), "web_find 也是往外读");
        // 三题、没回答（直接说了别的）：不算
        msgs.push(call("b", "ask_user", card(3)));
        msgs.push(result("b", ask::RETIRED));
        assert!(ask_first("web_search", &json!({}), &msgs, &never).is_some());
        // 三题答了：放行
        let mut ok = msgs.clone();
        ok.push(call("c", "ask_user", card(3)));
        ok.push(result("c", "站主回答了：\n〈范围〉…"));
        assert_eq!(ask_first("web_search", &json!({}), &ok, &never), None);
        assert_eq!(ask_first("delegate", &search, &ok, &never), None);
        assert_eq!(ask_first("web_fetch", &json!({}), &ok, &never), None);
        // 一题一题问、加起来三题：放行（前面答了两题，再答一题）
        let mut split = msgs.clone();
        split.push(call("e", "ask_user", card(1)));
        split.push(result("e", "站主回答了：〈h〉第 0 题 → a"));
        assert_eq!(ask_first("web_search", &json!({}), &split, &never), None);
        // 问不了站主（这一回问满了、这里没有站主）：当跳过
        for said in [format!("这一回已经问了 5 次，不再问站主了：{}", ask::ON_YOUR_OWN), format!("这里问不了站主：{}", ask::ON_YOUR_OWN)] {
            let mut full = msgs.clone();
            full.push(call("f", "ask_user", card(3)));
            full.push(Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "f".into(), output: said, is_error: true, images: vec![] }] });
            assert_eq!(ask_first("web_search", &json!({}), &full, &never), None);
        }
        // 卡写错了（出错）不算问过
        let mut bad = msgs.clone();
        bad.push(call("g", "ask_user", card(3)));
        bad.push(Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "g".into(), output: "问题卡要有问题".into(), is_error: true, images: vec![] }] });
        assert!(ask_first("web_search", &json!({}), &bad, &never).is_some());
        // 点了跳过：一题的卡也放行
        let mut skipped = msgs.clone();
        skipped.push(call("d", "ask_user", card(1)));
        skipped.push(result("d", ask::SKIPPED));
        assert_eq!(ask_first("web_search", &json!({}), &skipped, &never), None);
    }

    #[test]
    fn the_slash_command_counts_and_earlier_cards_do_not() {
        let never = |_: &str| false;
        // 读进技能之前答的卡不算
        let mut msgs = vec![call("c", "ask_user", card(3)), result("c", "站主回答了：…")];
        msgs.push(Message::user("（今天是 2026-12-05。）\n（站主用了 /research:survey：这一回先照下面这份技能做。）\n技能 research:survey……\n\n青年失业率"));
        assert!(ask_first("web_search", &json!({}), &msgs, &never).is_some());
        // 技能没读成（出错）不算读进
        let failed = vec![call("s", "load_skill", json!({ "name": "research:survey" })), Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "s".into(), output: "没有".into(), is_error: true, images: vec![] }] }];
        assert_eq!(ask_first("web_search", &json!({}), &failed, &never), None);
    }
}
