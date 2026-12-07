//! `report_write`、`source_rank` 的参数（JSON Schema）。

use research_engine::trust::ProducerKind;
use serde_json::{Value, json};

fn producers() -> Vec<&'static str> {
    ProducerKind::ALL.iter().map(|k| k.key()).collect()
}

fn producer_help() -> String {
    ProducerKind::ALL.iter().map(|k| format!("{}（{}）", k.key(), k.label())).collect::<Vec<_>>().join("、")
}

/// 一块
fn block() -> Value {
    json!({ "type": "object", "properties": {
        "type": { "type": "string", "enum": ["heading", "para", "quote", "list", "table", "figure"] },
        "text": { "type": "string", "description": "heading、para、quote 的字（编号照原样写，如 [W3]、[C1]）" },
        "ref": { "type": "string", "description": "quote：这句原话的编号，如 W3" },
        "items": { "type": "array", "items": { "type": "string" }, "description": "list 的几项" },
        "head": { "type": "array", "items": { "type": "string" }, "description": "table 的表头" },
        "rows": { "type": "array", "items": { "type": "array", "items": { "type": "string" } }, "description": "table 的行，每行和表头一样宽" },
        "kind": { "type": "string", "enum": ["line", "bar", "dot", "compare"], "description": "figure：line 随时间变、bar 比大小、dot 散点、compare 两列以上并排的对照表" },
        "title": { "type": "string", "description": "figure 的图题" },
        "unit": { "type": "string", "description": "figure 的单位，如 %" },
        "note": { "type": "string", "description": "figure：读图要知道的一句（口径改过、哪年起不含谁）" },
        "series": { "type": "array", "description": "figure 的数据：每条一个 name 和几个点", "items": { "type": "object", "properties": {
            "name": { "type": "string" },
            "points": { "type": "array", "items": { "type": "object", "properties": {
                "x": { "type": "string", "description": "横轴（年份、类别）；compare 是行" },
                "y": { "type": "string", "description": "数，如 21.3；compare 里可以是字" },
                "ref": { "type": "string", "description": "这个数的出处：原文的编号（P12、W3）或计算的编号（C1）" }
            }, "required": ["x", "y"] } }
        }, "required": ["name", "points"] } }
    }, "required": ["type"] })
}

fn sources() -> Value {
    json!({ "type": "array", "description": "用到的来源，每个一条；等级和理由由程序填", "items": { "type": "object", "properties": {
        "ref": { "type": "string", "description": "原文的编号，如 W3" },
        "title": { "type": "string" },
        "url": { "type": "string" },
        "producer": { "type": "string", "enum": producers(), "description": format!("数据的生产者：{}", producer_help()) }
    }, "required": ["ref", "producer"] } })
}

pub fn write() -> Value {
    json!({ "type": "object", "properties": {
        "action": { "type": "string", "enum": ["new", "edit"] },
        "report": { "type": "string", "description": "edit：报告的 uid；不写是这段对话的那份" },
        "title": { "type": "string", "description": "标题：写这份报告回答的问题" },
        "short": { "type": "string", "description": "短答：最多三句、两百字以内，先回答问题本身，带编号" },
        "blocks": { "type": "array", "items": block(), "description": "new：正文的块（程序给每块编号 b1、b2……）" },
        "ops": { "type": "array", "description": "edit：怎么改", "items": { "type": "object", "properties": {
            "op": { "type": "string", "enum": ["add", "replace", "remove"] },
            "after": { "type": "string", "description": "add：加在这一块后面（块的 id）；不写加在最后" },
            "id": { "type": "string", "description": "replace、remove：哪一块" },
            "blocks": { "type": "array", "items": block(), "description": "add：要加的块" },
            "block": block()
        }, "required": ["op"] } },
        "sources": sources(),
        "gaps": { "type": "string", "description": "没查到的：哪些小问题没找到可靠的来源、哪些数对不上；几条就写成列表，一条一行" }
    }, "required": ["action"] })
}

pub fn rank() -> Value {
    json!({ "type": "object", "properties": {
        "sources": { "type": "array", "minItems": 1, "maxItems": 50, "items": { "type": "object", "properties": {
            "ref": { "type": "string", "description": "原文的编号，如 W3" },
            "producer": { "type": "string", "enum": producers(), "description": format!("数据的生产者：{}", producer_help()) }
        }, "required": ["ref", "producer"] } }
    }, "required": ["sources"] })
}
