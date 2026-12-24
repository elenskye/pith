//! ASK 卡：参数照 Claude Code 的 AskUserQuestion，工具停在闸门上等站主，
//! 答了作为工具结果回去、同一回接着写；等的时候不发请求。一回最多问 `MAX_ASKS` 次。
//!
//! 闸门在 `tools::Env::ask`：App 里（`chat::run`）把卡片存进库、等站主；退出、点停以后卡片还在，答了从这个工具结果接着开一回。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::gateway::{Message, Part, Role};

/// 一回最多问几次（超了让模型自己判断、写明假设）
pub const MAX_ASKS: usize = 5;
/// 页签最长几个字
pub const HEADER_MAX: usize = 12;

/// 一张卡：1–4 题
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskCard {
    pub questions: Vec<Question>,
    /// `spend`：引擎要先问的花钱（只有「允许 / 不要」，没有「其他」「跳过」）
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// 这张卡的号（闸门发卡时填的随机号）：回答带着它来，对不上的是答给已经收起来的卡，不认。旧数据里的卡没有号
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// 改库卡（`kind = change`，2.0.0 第 14 期）：哪个工具
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tool: String,
    /// 改库卡的标题（几个字，如「加标签 · 3 条」）
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// 改库卡上的每一项（每项一个勾）；确认时照它们做
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<super::perms::ChangeItem>,
    /// 改库卡做的时候还要花钱（花钱的卡另问）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend: Option<super::perms::Spend>,
    /// 加文献的卡：没法加的那几条（界面不用，`perms::Plan::rest`）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rest: Vec<serde_json::Value>,
    /// 改库卡只能整张要或不要（一项勾掉 = 全勾掉）：Word 开着的那份的改动卡，对不回请求里哪一项的时候
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
    /// 改库卡：发出这次调用的那一轮服务端回报的模型（Studio 写入记它）
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// 改库卡再出一次时（Word 还开着，卡换成「先关 Word」）站主上次勾的那几项；空的是全勾
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checked: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub question: String,
    /// 页签（≤ 12 字）
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub multi_select: bool,
    #[serde(default)]
    pub options: Vec<Choice>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// 落在这个选项上时右边的预览（Markdown）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// 站主的回答（界面交来的）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// 点了「跳过，直接说」
    #[serde(default)]
    pub skipped: bool,
    /// 一题一项，和卡上的题目同序
    #[serde(default)]
    pub items: Vec<Picked>,
    /// 答改库卡（2.0.0 第 14 期）：`change`
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// 改库卡上勾了的那几项（全不勾 = 不要）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checked: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picked {
    /// 选了哪些（选项的 label）
    #[serde(default)]
    pub picked: Vec<String>,
    /// 「其他」里写的
    #[serde(default)]
    pub other: String,
    /// 预览下记的一句话
    #[serde(default)]
    pub note: String,
}

/// 一回里问过的一张（存进回答的 body：`asks`）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    pub card: AskCard,
    pub call_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Answer>,
    /// 没回答：站主直接发了新消息
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retired: bool,
}

/// 闸门交给 App 的：这张卡、这次调用、到现在为止这一回的样子、这一批工具的结果（这张卡那一格是占位）
pub struct Gate<'a> {
    pub card: &'a AskCard,
    pub call_id: &'a str,
    pub out: &'a super::Outcome,
    pub results: &'a [Part],
}

/// 闸门的结果
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Answered(Answer),
    /// 点了停、App 要退出：卡片留着，这一回先停在这里
    Interrupted,
    /// 站主没回答、直接发了新消息
    Retired,
    /// 这里问不了（测试）
    Unavailable(String),
}

/// 等着时那一格的占位（答了换成回答）
pub const PLACEHOLDER: &str = "（这张卡还在等站主回答。）";
/// 点了「跳过，直接说」
pub const SKIPPED: &str = "站主没选，点了「跳过，直接说」：他想自己说。不要替他选，简短收个尾，等他下一句。";
/// 答了的卡的结果开头
pub const ANSWERED: &str = "站主回答了：";
/// 没回答、直接说了别的
pub const RETIRED: &str = "站主没回答这张卡，直接说了下面的话。";
/// 问不了站主（这里没有站主、卡存不下、这一回问满了）时结果的末尾：模型自己判断
pub const ON_YOUR_OWN: &str = "自己判断，在回答里写明你的假设。";
/// 同一批里排在后面的卡：前一张没回答，没给站主
pub const NOT_SHOWN: &str = "这张卡没给站主（这一回在前一张卡上停过）。还要问就再调一次。";

impl AskCard {
    /// 读工具参数：Claude Code 的 `questions[1–4]`；旧的 `question + options` 照样认（一题，选项只有字）
    pub fn parse(input: &Value) -> Result<AskCard, String> {
        let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        if let Some(qs) = input.get("questions").and_then(Value::as_array) {
            if qs.is_empty() || qs.len() > 4 {
                return Err("questions 要 1 到 4 题。".into());
            }
            let mut questions = Vec::new();
            for (i, q) in qs.iter().enumerate() {
                let question = s(q, "question");
                if question.is_empty() {
                    return Err(format!("第 {} 题没有问话。", i + 1));
                }
                let options: Vec<Choice> = q
                    .get("options")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|o| match o {
                        Value::String(l) => Choice { label: l.trim().to_string(), ..Default::default() },
                        o => Choice { label: s(o, "label"), description: s(o, "description"), preview: o.get("preview").and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty()).map(str::to_string) },
                    })
                    .filter(|c| !c.label.is_empty())
                    .collect();
                if options.len() < 2 || options.len() > 4 {
                    return Err(format!("第 {} 题要 2 到 4 个选项（「其他」卡片自带，不用写）。", i + 1));
                }
                let header: String = s(q, "header").chars().take(HEADER_MAX).collect();
                questions.push(Question { question, header, multi_select: q.get("multiSelect").and_then(Value::as_bool).unwrap_or(false), options });
            }
            return Ok(AskCard { questions, ..Default::default() });
        }
        let question = s(input, "question");
        if question.is_empty() {
            return Err("问题卡要有问题：questions 写 1 到 4 题。".into());
        }
        let options = input.get("options").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::trim).filter(|o| !o.is_empty()).take(4).map(|l| Choice { label: l.into(), ..Default::default() }).collect();
        Ok(AskCard { questions: vec![Question { question, header: String::new(), multi_select: false, options }], ..Default::default() })
    }

    /// 回答写成工具结果：「站主回答了：〈页签〉问题 → 答案」，多选用顿号连，「其他」写的原样附上，预览上记的话附在后面
    pub fn result_text(&self, a: &Answer) -> String {
        if self.kind == super::perms::CHANGE {
            return super::perms::pending_text(a);
        }
        if a.skipped {
            return SKIPPED.into();
        }
        let lines: Vec<String> = self
            .questions
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let p = a.items.get(i).cloned().unwrap_or_default();
                let mut said: Vec<String> = p.picked.iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
                if !p.other.trim().is_empty() {
                    said.push(format!("其他：{}", p.other.trim()));
                }
                let mut line = format!("{}{} → {}", if q.header.is_empty() { String::new() } else { format!("〈{}〉", q.header) }, q.question, if said.is_empty() { "（没答）".into() } else { said.join("、") });
                if !p.note.trim().is_empty() {
                    line.push_str(&format!("（记了一句：{}）", p.note.trim()));
                }
                line
            })
            .collect();
        if lines.len() == 1 { format!("{ANSWERED}{}", lines[0]) } else { format!("{ANSWERED}\n{}", lines.join("\n")) }
    }

    /// 花钱的确认卡（只有「允许 / 不要」）
    pub fn spend(header: &str, question: &str, why: &str) -> AskCard {
        AskCard {
            questions: vec![Question {
                question: question.into(),
                header: header.chars().take(HEADER_MAX).collect(),
                multi_select: false,
                options: vec![Choice { label: "允许".into(), description: why.into(), preview: None }, Choice { label: "不要".into(), description: "一个请求都不发".into(), preview: None }],
            }],
            kind: "spend".into(),
            ..Default::default()
        }
    }
}

impl AskCard {
    /// Pith 自己要先问的事（挂文件夹、撤销时文件又被改过、引擎每次要问的）：只有给的这几项，没有「其他」「跳过」
    pub fn confirm(header: &str, question: &str, options: &[(&str, &str)]) -> AskCard {
        AskCard {
            questions: vec![Question {
                question: question.into(),
                header: header.chars().take(HEADER_MAX).collect(),
                multi_select: false,
                options: options
                    .iter()
                    .map(|(l, d)| Choice {
                        label: (*l).into(),
                        description: (*d).into(),
                        preview: None,
                    })
                    .collect(),
            }],
            kind: "confirm".into(),
            ..Default::default()
        }
    }

    /// 发卡前给它一个号（已经有的不换）
    pub fn stamp(&mut self) {
        if self.id.is_empty() {
            self.id = crate::common::new_uid().unwrap_or_default();
        }
    }
}

/// 第一题点的那一项（跳过、没点是 None）
pub fn picked(a: &Answer) -> Option<String> {
    if a.skipped {
        return None;
    }
    a.items.first().and_then(|p| p.picked.first().cloned())
}

/// 站主答应了花钱
pub fn allowed(a: &Answer) -> bool {
    !a.skipped && a.items.first().is_some_and(|p| p.picked.iter().any(|l| l == "允许"))
}

/// 这一问（站主最后一句话）以来问了几次：数对话里站主那句以后的 `ask_user` 调用（对峙 Hook 退回的那条不算站主的话）
pub fn asked_since_user(msgs: &[Message]) -> usize {
    let mut n = 0;
    for m in msgs.iter().rev() {
        if super::confront::from_owner(m) {
            break;
        }
        if m.role == Role::Assistant {
            n += m.tool_calls().iter().filter(|(_, name, _)| *name == "ask_user").count();
        }
    }
    n
}

/// 工具说明和参数（照 Claude Code）
pub const DESCRIPTION: &str = "给站主一张 ASK 卡，问 1 到 4 题，每题 2 到 4 个选项（卡上自带「其他」，站主也能跳过）。只在真要他拍板时用：几个方向选一个、缺关键信息、要他点头的提议；小事自己判断。推荐的选项放第一个，label 末尾写「（推荐）」。header 是页签，12 个字以内。选项的 description 写选了会怎样；要对比具体样子（几种写法、几种结构）时给 preview（Markdown）。调了以后等站主回答，回答作为这个工具的结果回来，接着做。一回最多问 5 次。";

pub fn schema() -> Value {
    serde_json::json!({ "type": "object", "properties": {
        "questions": { "type": "array", "minItems": 1, "maxItems": 4, "items": { "type": "object", "properties": {
            "question": { "type": "string", "description": "完整的一句问话" },
            "header": { "type": "string", "description": "页签，12 个字以内，如「范围」「口径」" },
            "multiSelect": { "type": "boolean", "description": "能多选" },
            "options": { "type": "array", "minItems": 2, "maxItems": 4, "items": { "type": "object", "properties": {
                "label": { "type": "string", "description": "选项，几个字" },
                "description": { "type": "string", "description": "选了会怎样" },
                "preview": { "type": "string", "description": "可选：这个选项具体的样子（Markdown）" }
            }, "required": ["label", "description"] } }
        }, "required": ["question", "header", "multiSelect", "options"] } }
    }, "required": ["questions"] })
}
