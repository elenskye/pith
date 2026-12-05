//! 任务清单（2.0.0 第 11 期，`update_plan`，照 Claude Code 的 TodoWrite）：几项，每项没做 / 在做 / 做完，一次只一项在做。
//! 存在这一回的 body 里（`plan`），界面画在状态行上面。三步以上的活才用，不强制。
//! 清单不进证据账（结果里不回显内容，没有编号），压缩时也不原样留（摘要的「还没做的」写它）。

use serde_json::{Value, json};

use super::PlanItem;

pub const DESCRIPTION: &str = "列一份任务清单，或者更新它（每次交回整份）。三步以上的活才用：开始前列出几项，做一项把它标成 in_progress，做完标 completed，同时只能有一项 in_progress；中途发现要多做的就加上，不做了的删掉。一两步的事、只是回答问题的，不用列。站主在回答上面看着它一项项勾掉。";

pub const MAX_ITEMS: usize = 20;
pub const MAX_CHARS: usize = 80;

pub fn schema() -> Value {
    json!({ "type": "object", "properties": {
        "items": { "type": "array", "description": "整份清单，照做的先后", "items": { "type": "object", "properties": {
            "content": { "type": "string", "description": "这一项做什么，几个字到一句话" },
            "status": { "type": "string", "enum": ["pending", "in_progress", "completed"] }
        }, "required": ["content", "status"] } }
    }, "required": ["items"] })
}

/// 读模型写的清单：1–20 项、每项有字、状态认得、最多一项在做
pub fn parse(input: &Value) -> Result<Vec<PlanItem>, String> {
    let items = input.get("items").and_then(Value::as_array).ok_or("要给 items：整份清单。")?;
    if items.is_empty() || items.len() > MAX_ITEMS {
        return Err(format!("清单要有 1 到 {MAX_ITEMS} 项。"));
    }
    let mut out = Vec::new();
    for it in items {
        let content: String = it.get("content").and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_CHARS).collect();
        if content.is_empty() {
            return Err("每一项都要写做什么。".into());
        }
        let status = it.get("status").and_then(Value::as_str).unwrap_or("pending");
        if !["pending", "in_progress", "completed"].contains(&status) {
            return Err(format!("状态只能是 pending、in_progress、completed，没有 {status}。"));
        }
        out.push(PlanItem { content, status: status.into() });
    }
    if out.iter().filter(|i| i.status == "in_progress").count() > 1 {
        return Err("同时只能有一项 in_progress：先把做完的标成 completed。".into());
    }
    Ok(out)
}

/// 交回给模型的一句（不回显内容）
pub fn said(items: &[PlanItem]) -> String {
    let done = items.iter().filter(|i| i.status == "completed").count();
    if done == items.len() {
        format!("清单记下了：{} 项都做完了。", items.len())
    } else {
        format!("清单记下了：{} 项，做完 {done} 项。接着做。", items.len())
    }
}

/// 后台的长活每一轮附在最后的清单（`Limits::recite`）
pub fn recite(items: &[PlanItem]) -> String {
    let lines: Vec<String> = items
        .iter()
        .map(|i| {
            let mark = match i.status.as_str() {
                "completed" => "[x]",
                "in_progress" => "[>]",
                _ => "[ ]",
            };
            format!("- {mark} {}", i.content)
        })
        .collect();
    format!("（你的清单，照着往下做：\n{}）", lines.join("\n"))
}

/// 给压缩写摘要的人看（还没做完的几项）
pub fn open_items(items: &[PlanItem]) -> Vec<&str> {
    items.iter().filter(|i| i.status != "completed").map(|i| i.content.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_item_in_progress_and_the_reply_does_not_echo() {
        let ok = parse(&json!({ "items": [
            { "content": "找三篇  综述", "status": "completed" },
            { "content": "读第二篇 [P12]", "status": "in_progress" },
            { "content": "写对比", "status": "pending" }
        ] }))
        .unwrap();
        assert_eq!(ok[0].content, "找三篇 综述");
        assert!(!said(&ok).contains("综述") && !said(&ok).contains("P12"), "结果里不回显，不进证据账");
        assert_eq!(open_items(&ok), ["读第二篇 [P12]", "写对比"]);
        let two = parse(&json!({ "items": [{ "content": "a", "status": "in_progress" }, { "content": "b", "status": "in_progress" }] }));
        assert!(two.unwrap_err().contains("同时只能有一项"));
        assert!(parse(&json!({ "items": [] })).is_err());
        assert!(parse(&json!({ "items": [{ "content": " ", "status": "pending" }] })).is_err());
        assert!(parse(&json!({ "items": [{ "content": "a", "status": "doing" }] })).is_err());
    }
}
