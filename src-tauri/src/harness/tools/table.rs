//! 对话自己的工具（3.4.0 第 3 期起共 13 个）：计算、问题卡、派子代理、任务清单、读点名的对话、换预设、起项目，和项目里的六个。
//!
//! 找原文、文献库、联网、技能、排版这些是 Pith 自有工具（`pith_tools`，和 MCP 同一份清单、同一条路），
//! 排在这些后面；再后面是引擎工具（`crate::engines`）。两份怎么并进工具箱见 `super::Toolbox`。

use serde_json::{Value, json};

pub struct Tool {
    pub group: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub schema: fn() -> Value,
    /// 改不改东西：怎么撤、归不归权限管见 `perms::managed`
    pub read_only: bool,
}

/// 项目工具分组
pub const PROJECT: &str = "project";

/// 全部工具（顺序固定：缓存的前缀里不能变）
pub static TOOLS: &[Tool] = &[
    Tool {
        group: "basic",
        name: "load_tools",
        description: "按名加载工具，下一轮可调用；重复加载无副作用。",
        schema: || json!({"type":"object","properties":{"names":{"type":"array","items":{"type":"string"},"minItems":1,"maxItems":8}},"required":["names"]}),
        read_only: true,
    },
    Tool {
        group: "basic",
        name: "calculate",
        description: "精确计算一个算式（加减乘除、括号、百分数如 12%、整数次方 ^）。凡是要算的数都用它，不要心算。结果开头是这次计算的编号（C1、C2……，这段对话里接着编），报告里引这个数写 [C1]。",
        schema: || json!({ "type": "object", "properties": { "expression": { "type": "string", "description": "算式，例如 (1234 - 1000) / 1000 * 100" } }, "required": ["expression"] }),
        read_only: true,
    },
    Tool {
        group: "basic",
        name: "ask_user",
        description: crate::harness::ask::DESCRIPTION,
        schema: crate::harness::ask::schema,
        read_only: false,
    },
    Tool {
        group: "basic",
        name: "delegate",
        description: "派子代理独立做一件事。worker 做简单活，member 做重活，auditor 审产出。任务写清需要的背景、路径和目标，子代理看不到这段对话。交回摘要、实际产出、读到的原文编号和用量。",
        schema: || json!({ "type": "object", "properties": {
            "role": { "type": "string", "enum": ["worker", "member", "auditor"] },
            "task": { "type": "string", "description": "完整的任务说明" },
            "title": { "type": "string", "description": "几个字的标题" },
            "tools": { "type": "array", "items": {"type":"string"}, "description": "预先给子代理带上的按需工具" }
        }, "required": ["role", "task", "title"] }),
        read_only: false,
    },
    Tool {
        group: "basic",
        name: "update_plan",
        description: crate::harness::plan::DESCRIPTION,
        schema: crate::harness::plan::schema,
        read_only: true,
    },
    Tool {
        group: "basic",
        name: "conversation_read",
        description: "读站主在这一句里用 @ 点名的一段以前的对话（只读）：交回站主说过的话、最后的回答，和那段对话读过、引过的原文编号。只能读点名了的（站主的话里会写 uid），读不了别的。引用里面的原文照样写编号，如 [P123]。",
        schema: || json!({ "type": "object", "properties": { "uid": { "type": "string", "description": "站主点名的那一段的 uid" } }, "required": ["uid"] }),
        read_only: true,
    },
    // 写的工具（2.0.0 第 14 期）：权限只在 `perms::call` 查（Never 的不给、Ask 出改库卡、Auto 直接做）
    Tool {
        group: "basic",
        name: "chat_preset",
        description: "换这段对话下一回起用的模型预设（和输入框下面那个预设按钮一样）：preset 写预设的名字（站主设置里的那些）。只换这段对话用的，别的对话和默认预设都不跟着变。站主说「换成 xx」「用便宜点的」时用。能撤销（换回原来的）。",
        schema: || json!({ "type": "object", "properties": { "preset": { "type": "string", "description": "预设的名字" } }, "required": ["preset"] }),
        read_only: false,
    },
    Tool {
        group: "basic",
        name: "project_init",
        description: "起一个项目：在一个文件夹里摆好骨架和规矩，或者把一个已有的文件夹挂成项目；这段对话从此属于它。先用 ask_user 一张卡把名字、英文短名、类型、位置和这种类型要问的几句给站主看，他答了再调。文件夹不存在或是空的才写骨架；有东西的只挂上，一个文件都不加。",
        schema: || {
            let kinds: Vec<String> = crate::project::init::Templates::builtin().kinds().into_iter().map(|k| k.id).collect();
            json!({ "type": "object", "properties": {
                "name": { "type": "string", "description": "项目的名字（给人看的，中文也行）" },
                "slug": { "type": "string", "description": "英文短名：小写字母、数字、横线，如 pin-factory；也是默认文件夹的名字" },
                "kind": { "type": "string", "enum": kinds, "description": "类型；挂上已有的文件夹时可以不写" },
                "path": { "type": "string", "description": "文件夹的完整路径（~/ 开头也行）。不写：默认位置下的短名文件夹。挂上已有的文件夹就写它的路径" },
                "answers": { "type": "object", "additionalProperties": { "type": "string" }, "description": "这种类型要问的几句的回答，键是 stack、check、boundaries；没写的用模板的默认" }
            }, "required": ["name", "slug"] })
        },
        read_only: false,
    },
    // 项目（2.0.0 第 3 期）：只在对话属于一个项目时给；路径写相对主文件夹的（挂的文件夹写完整路径），走不出项目的文件夹
    Tool {
        group: "project",
        name: "list_directory",
        description: "列项目文件夹里有什么（守 .gitignore，不进 .git，软链接标 →、不跟进去）。path 写相对主文件夹的路径，挂的文件夹写完整路径；不写是主文件夹。",
        schema: || json!({ "type": "object", "properties": {
            "path": { "type": "string", "description": "文件夹；不写是主文件夹" },
            "depth": { "type": "integer", "minimum": 1, "maximum": 3, "description": "列几层，默认 1" }
        } }),
        read_only: true,
    },
    Tool {
        group: "project",
        name: "read_file",
        description: "读项目里的一个文字文件，每行带行号；一次最多 2000 行或 50 KB，长的用 start_line 接着读。PDF、Word、表格这类读不了，用引擎工具（file 写同一个相对路径）。项目的文件夹以外的读不了。",
        schema: || json!({ "type": "object", "properties": {
            "path": { "type": "string", "description": "文件：相对主文件夹的路径，挂的文件夹写完整路径" },
            "start_line": { "type": "integer", "minimum": 1, "description": "从第几行读，默认 1" },
            "line_count": { "type": "integer", "minimum": 1, "maximum": 2000, "description": "读几行，默认 2000" }
        }, "required": ["path"] }),
        read_only: true,
    },
    Tool {
        group: "project",
        name: "find_files",
        description: "按文件名找项目里的文件（glob：*.md、src/**/*.ts），新改的在前，最多 100 个；守 .gitignore。",
        schema: || json!({ "type": "object", "properties": {
            "pattern": { "type": "string", "description": "glob；不带 / 的只比文件名" },
            "path": { "type": "string", "description": "在哪个文件夹下找；不写是主文件夹" }
        }, "required": ["pattern"] }),
        read_only: true,
    },
    Tool {
        group: "project",
        name: "search_text",
        description: "在项目的文件里搜字（默认照原样比，regex 为 true 是正则），守 .gitignore、跳过二进制文件。mode：content 列命中的行（context 带前后几行），files 只列文件，count 每个文件几处。结果多时照提示用 offset 往后翻。",
        schema: || json!({ "type": "object", "properties": {
            "pattern": { "type": "string" },
            "regex": { "type": "boolean", "description": "pattern 是正则，默认 false" },
            "ignore_case": { "type": "boolean", "description": "不分大小写，默认 false" },
            "path": { "type": "string", "description": "文件夹或一个文件；不写是主文件夹" },
            "glob": { "type": "string", "description": "只搜这些文件，如 *.rs" },
            "mode": { "type": "string", "enum": ["content", "files", "count"], "description": "默认 content" },
            "context": { "type": "integer", "minimum": 0, "maximum": 10, "description": "命中行前后各带几行，默认 0" },
            "max": { "type": "integer", "minimum": 1, "maximum": 500, "description": "最多几条，默认 100" },
            "offset": { "type": "integer", "minimum": 0, "description": "跳过前几条（翻页）" }
        }, "required": ["pattern"] }),
        read_only: true,
    },
    // Notebook、撤销（`crate::project::{notebook, undo}`）
    Tool {
        group: "project",
        name: "read_notebook",
        description: "读项目里的 Jupyter Notebook（.ipynb）：每个单元的代码或文字和输出（文字、出错）；输出里的图给能看图的模型附上（一次最多 6 张）。cells 写单元号：3、1-10、5-。",
        schema: || {
            json!({ "type": "object", "properties": {
            "path": { "type": "string", "description": ".ipynb 文件：相对主文件夹的路径" },
            "cells": { "type": "string", "description": "单元号范围，不写是全部" }
        }, "required": ["path"] })
        },
        read_only: true,
    },
    Tool {
        group: "project",
        name: "undo_round",
        description: "撤销这段对话里最近一回的改动（站主说「撤销这一回」「改回去」时用）：项目里那一回新建的删掉、改的和删的写回原样，别的文件不动，之后又被别人改过的先问站主；那一回 Pith 工具写进 Studio 的（笔记、导图、报告稿件、排版）也一起撤。项目文件的撤销算在这一回里，还能再撤销。",
        schema: || json!({ "type": "object", "properties": {} }),
        read_only: false,
    },
];
