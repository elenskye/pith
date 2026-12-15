//! Pith 自有工具，供各入口共用。
pub(crate) mod access;
pub(crate) mod engine;
mod format;
mod library;
mod maps;
pub(crate) mod mcp;
pub(crate) mod remote;
mod reports;
mod studio;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;

use engine_core::tool::{SpecError, ToolSpec};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AppState, notes};

type Handler = fn(&Value, &Ctx<'_>) -> Result<Out, Failure>;

const IMPLEMENTED: &[(&str, &str, Handler)] = &[
    (
        "pith_save_note",
        include_str!("specs/pith_save_note.json"),
        studio::save_note,
    ),
    (
        "pith_save_skill",
        include_str!("specs/pith_save_skill.json"),
        studio::save_skill,
    ),
    (
        "pith_skills",
        include_str!("specs/pith_skills.json"),
        studio::skills,
    ),
    (
        "pith_save_chat",
        include_str!("specs/pith_save_chat.json"),
        studio::save_chat,
    ),
    (
        "pith_activate",
        include_str!("specs/pith_activate.json"),
        studio::activate,
    ),
    (
        "pith_search",
        include_str!("specs/pith_search.json"),
        studio::search,
    ),
    (
        "pith_read",
        include_str!("specs/pith_read.json"),
        studio::read,
    ),
    (
        "pith_read_source",
        include_str!("specs/pith_read_source.json"),
        library::read_source,
    ),
    (
        "pith_library_search",
        include_str!("specs/pith_library_search.json"),
        library::search,
    ),
    (
        "pith_citation",
        include_str!("specs/pith_citation.json"),
        library::citation,
    ),
    (
        "pith_merge_notes",
        include_str!("specs/pith_merge_notes.json"),
        studio::merge_notes,
    ),
    (
        "pith_supersede",
        include_str!("specs/pith_supersede.json"),
        studio::supersede,
    ),
    (
        "pith_unsorted_chats",
        include_str!("specs/pith_unsorted_chats.json"),
        studio::unsorted_chats,
    ),
    (
        "pith_map_read",
        include_str!("specs/pith_map_read.json"),
        maps::read,
    ),
    (
        "pith_map_edit",
        include_str!("specs/pith_map_edit.json"),
        maps::edit,
    ),
    (
        "pith_map_patch",
        include_str!("specs/pith_map_patch.json"),
        maps::patch,
    ),
    (
        "pith_map_search",
        include_str!("specs/pith_map_search.json"),
        maps::search,
    ),
    (
        "pith_report_write",
        include_str!("specs/pith_report_write.json"),
        reports::write,
    ),
    (
        "pith_report_typeset",
        include_str!("specs/pith_report_typeset.json"),
        reports::typeset,
    ),
    (
        "pith_report_readback",
        include_str!("specs/pith_report_readback.json"),
        reports::readback,
    ),
    (
        "pith_report_templates",
        include_str!("specs/pith_report_templates.json"),
        reports::templates,
    ),
    (
        "pith_format_spec",
        include_str!("specs/pith_format_spec.json"),
        format::spec,
    ),
    (
        "pith_format_plan",
        include_str!("specs/pith_format_plan.json"),
        format::plan,
    ),
    (
        "pith_format_apply",
        include_str!("specs/pith_format_apply.json"),
        format::apply,
    ),
];

pub(crate) fn manifest() -> &'static [ToolSpec] {
    static MANIFEST: OnceLock<Vec<ToolSpec>> = OnceLock::new();
    MANIFEST.get_or_init(|| {
        IMPLEMENTED
            .iter()
            .map(|(name, text, _)| {
                serde_json::from_str(text).unwrap_or_else(|e| panic!("工具清单 {name} 有误：{e}"))
            })
            .collect()
    })
}

pub(crate) fn spec(name: &str) -> Option<&'static ToolSpec> {
    manifest().iter().find(|spec| spec.name == name)
}

pub(crate) struct Ctx<'a> {
    pub(crate) state: &'a AppState,
    pub(crate) client: Client,
    pub(crate) origin: Origin,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    Local,
    Cloud,
}

#[derive(Clone)]
pub(crate) struct Client {
    pub(crate) name: String,
    pub(crate) family: Family,
}

impl Client {
    pub(crate) fn new(name: &str) -> Self {
        Self {
            name: name.to_lowercase(),
            family: Family::from_client_name(name),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Family {
    Claude,
    ChatGpt,
    Gemini,
    Agy,
    Muse,
    Other,
    Pith,
}

impl Family {
    const ALL: [Self; 7] = [
        Self::Claude,
        Self::ChatGpt,
        Self::Gemini,
        Self::Agy,
        Self::Muse,
        Self::Other,
        Self::Pith,
    ];

    pub(crate) fn from_client_name(name: &str) -> Self {
        let name = name.to_lowercase();
        if name.contains("claude") {
            Self::Claude
        } else if ["chatgpt", "openai", "codex"]
            .iter()
            .any(|s| name.contains(s))
        {
            Self::ChatGpt
        } else if name.contains("antigravity") || name.contains("agy") {
            Self::Agy
        } else if name.contains("gemini") {
            Self::Gemini
        } else if name.contains("muse") {
            Self::Muse
        } else {
            Self::Other
        }
    }

    pub(crate) fn slug(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::ChatGpt => "chatgpt",
            Self::Gemini => "gemini",
            Self::Agy => "agy",
            Self::Muse => "muse",
            Self::Other => "other",
            Self::Pith => "pith",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Other => "其他",
            _ => self.folder(),
        }
    }

    fn folder(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::ChatGpt => "ChatGPT",
            Self::Gemini => "Gemini",
            Self::Agy => "AGY",
            Self::Muse => "Muse",
            Self::Other => "Other",
            Self::Pith => "Pith",
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Out {
    pub(crate) text: String,
    pub(crate) data: Value,
}

#[derive(Debug, Serialize)]
pub(crate) struct ToolError {
    pub(crate) kind: String,
    pub(crate) message: String,
    pub(crate) hint: String,
    pub(crate) retry: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) details: Option<Value>,
}

enum Failure {
    Stale,
    Invalid(String),
    Missing,
    Rejected(String),
    Edited(String),
    Locked(String),
    ReportProblems(Vec<crate::reports::Problem>),
    Failed(String),
}

impl From<String> for Failure {
    fn from(reason: String) -> Self {
        Self::Failed(reason)
    }
}

impl From<notes::EditError> for Failure {
    fn from(error: notes::EditError) -> Self {
        match error {
            notes::EditError::Missing => Self::Missing,
            notes::EditError::Rejected(reason) => Self::Rejected(reason),
            notes::EditError::Failed(reason) => Self::Failed(reason),
        }
    }
}

pub(crate) fn call(name: &str, args: &Value, ctx: &Ctx<'_>) -> Result<Out, ToolError> {
    let spec = spec(name).ok_or_else(|| ToolError {
        kind: "not_found".into(),
        message: "找不到这个 Pith 工具。".into(),
        hint: "请核对工具名。".into(),
        retry: false,
        details: None,
    })?;
    let (_, _, handler) = IMPLEMENTED
        .iter()
        .find(|(tool, _, _)| *tool == name)
        .expect("工具有实现");
    // 清单只支持单一类型；段落的数字编号先转成同义的文字编号。
    let mut normalized;
    let args = if name == "pith_read_source"
        && let Some(id) = args["passage"].as_i64()
    {
        normalized = args.clone();
        normalized["passage"] = id.to_string().into();
        &normalized
    } else {
        args
    };
    let result = spec
        .prepare_args(args)
        .map_err(|error| match error {
            SpecError::InvalidSpec { detail, .. } => Failure::Invalid(detail),
            other => Failure::Failed(other.to_string()),
        })
        .and_then(|args| handler(&args, ctx));
    result.map_err(|error| {
        let (kind, detail, details) = match error {
            Failure::Stale => ("stale", None, None),
            Failure::Invalid(detail) => ("invalid_args", Some(detail), None),
            Failure::Missing => ("not_found", None, None),
            Failure::Rejected(reason) => ("rejected", Some(reason), None),
            Failure::Edited(reason) => ("edited", Some(reason), None),
            Failure::Locked(reason) => ("locked", Some(reason), None),
            Failure::ReportProblems(problems) => ("report_problems", None, Some(serde_json::json!({ "problems": problems }))),
            Failure::Failed(reason) => {
                eprintln!("{name} 执行失败：{reason}");
                ("failed", None, None)
            }
        };
        let declared = spec
            .errors
            .iter()
            .find(|error| error.kind == kind)
            .expect("工具错误已声明");
        ToolError {
            kind: kind.into(),
            message: if matches!(kind, "rejected" | "edited" | "locked") {
                detail.clone().unwrap_or_else(|| declared.message.clone())
            } else {
                declared.message.clone()
            },
            hint: if kind == "invalid_args" {
                detail.map_or_else(
                    || declared.hint.clone(),
                    |s| format!("{}。{}", s.trim_end_matches('。'), declared.hint),
                )
            } else {
                declared.hint.clone()
            },
            retry: declared.retry,
            details,
        }
    })
}
