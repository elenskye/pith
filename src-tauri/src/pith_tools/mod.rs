//! Pith 自有工具，供各入口共用：本机 MCP、云端 MCP、Pith 自己的对话（3.4.0 第 2 期起同一份清单、同一条路）。
//! 对话里调时 `Ctx` 带上对话的 uid 和 [`Host`]（联网用对话那份、排版认对话的文件编号和确认卡）；对话这边只做包装
//! （页图、证据账、写工具的权限、花钱的卡），见 `harness::tools`。
pub(crate) mod access;
mod annotations;
mod calls;
mod connection;
pub(crate) mod engine;
mod format;
mod inflight;
pub(crate) mod library;
mod labs;
mod library_list;
mod library_write;
mod maps;
pub(crate) mod mcp;
mod parent;
pub(crate) mod remote;
mod reports;
mod decks;
mod studio;
#[cfg(test)]
pub(crate) use studio::source_entry;
#[cfg(test)]
mod eval_search;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_annotations;
#[cfg(test)]
mod tests_citation;
#[cfg(test)]
mod tests_library;
#[cfg(test)]
mod tests_search;
mod web;


use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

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
        "pith_library_list",
        include_str!("specs/pith_library_list.json"),
        library_list::list,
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
        "pith_decks",
        include_str!("specs/pith_decks.json"),
        decks::list,
    ),
    (
        "pith_deck_write",
        include_str!("specs/pith_deck_write.json"),
        decks::write,
    ),
    (
        "pith_deck_readback",
        include_str!("specs/pith_deck_readback.json"),
        decks::readback,
    ),
    (
        "pith_deck_publish",
        include_str!("specs/pith_deck_publish.json"),
        decks::publish,
    ),
    (
        "pith_deck_style",
        include_str!("specs/pith_deck_style.json"),
        decks::style,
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
        "pith_report_check",
        include_str!("specs/pith_report_check.json"),
        reports::check,
    ),
    (
        "pith_report_bibtex",
        include_str!("specs/pith_report_bibtex.json"),
        reports::bibtex,
    ),
    (
        "pith_report_fork",
        include_str!("specs/pith_report_fork.json"),
        reports::fork,
    ),
    (
        "pith_report_round",
        include_str!("specs/pith_report_round.json"),
        reports::round,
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
    (
        "pith_library_item",
        include_str!("specs/pith_library_item.json"),
        library::item,
    ),
    (
        "pith_annotations",
        include_str!("specs/pith_annotations.json"),
        annotations::list,
    ),
    (
        "pith_web_search",
        include_str!("specs/pith_web_search.json"),
        web::search,
    ),
    (
        "pith_web_fetch",
        include_str!("specs/pith_web_fetch.json"),
        web::fetch,
    ),
    (
        "pith_web_find",
        include_str!("specs/pith_web_find.json"),
        web::find,
    ),
    (
        "pith_web_paper",
        include_str!("specs/pith_web_paper.json"),
        web::paper,
    ),
    (
        "pith_web_citations",
        include_str!("specs/pith_web_citations.json"),
        web::citations,
    ),
    (
        "pith_web_paper_pdf",
        include_str!("specs/pith_web_paper_pdf.json"),
        web::paper_pdf,
    ),
    (
        "pith_web_crawl",
        include_str!("specs/pith_web_crawl.json"),
        web::crawl,
    ),
    (
        "pith_web_map",
        include_str!("specs/pith_web_map.json"),
        web::map,
    ),
    (
        "pith_lab_read",
        include_str!("specs/pith_lab_read.json"),
        labs::read,
    ),
    (
        "pith_lab_write",
        include_str!("specs/pith_lab_write.json"),
        labs::write,
    ),
    (
        "pith_library_update",
        include_str!("specs/pith_library_update.json"),
        library_write::update,
    ),
    (
        "pith_library_tag",
        include_str!("specs/pith_library_tag.json"),
        library_write::tag,
    ),
    (
        "pith_library_collect",
        include_str!("specs/pith_library_collect.json"),
        library_write::collect,
    ),
    (
        "pith_library_merge",
        include_str!("specs/pith_library_merge.json"),
        library_write::merge,
    ),
    (
        "pith_library_trash",
        include_str!("specs/pith_library_trash.json"),
        library_write::trash,
    ),
    (
        "pith_library_complete",
        include_str!("specs/pith_library_complete.json"),
        library_write::complete,
    ),
    (
        "pith_library_add",
        include_str!("specs/pith_library_add.json"),
        library_write::add,
    ),
];

/// 改文献库的几件（对话里由 `harness::perms` 管：Ask 出改库卡、Auto 直接做；MCP 里直接做）
pub(crate) const LIBRARY_WRITES: [&str; 7] = [
    "pith_library_update",
    "pith_library_tag",
    "pith_library_collect",
    "pith_library_merge",
    "pith_library_trash",
    "pith_library_complete",
    "pith_library_add",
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
    /// 对话里调时这段对话的 uid（MCP 里没有）
    pub(crate) conversation: Option<&'a str>,
    /// 对话那边交进来的（MCP 里没有）
    pub(crate) host: Option<&'a dyn Host>,
    pub(crate) reader: bool,
    pub(crate) map: Option<&'a crate::maps::ai::Scope<'a>>,
    /// MCP 里这一次调用的取消标记（对话里看 `host`）
    pub(crate) stop: Option<&'a inflight::Running>,
}

impl<'a> Ctx<'a> {
    /// MCP 里的一次调用：没有对话
    pub(crate) fn outside(state: &'a AppState, client: Client, origin: Origin) -> Self {
        Self { state, client, origin, conversation: None, host: None, map: None, reader: false, stop: None }
    }

    /// 停的标记：对话里是这一回的，MCP 里是客户端取消的
    fn cancel(&self) -> &AtomicBool {
        self.host.map(|h| h.cancel()).or_else(|| self.stop.map(inflight::Running::stop)).unwrap_or(&notes::NEVER)
    }

    /// 读回交付和保存游标共用一次决定。MCP 在这里停止接收这次调用的取消。
    fn deliver_readback(&self) -> bool {
        match self.stop {
            Some(call) => !call.settle(),
            None => self.go_on().is_ok(),
        }
    }

    /// 写之前看一次。写成了就不再看：已经提交的不回滚，站主能撤
    fn go_on(&self) -> Result<(), Failure> {
        if self.cancel().load(std::sync::atomic::Ordering::Relaxed) { Err(Failure::Cancelled) } else { Ok(()) }
    }

    fn api_model(&self) -> Option<&str> {
        self.host.and_then(|h| h.api_model())
    }

    fn model(&self, args: &Value) -> String {
        self.api_model().map_or_else(|| notes::markdown::model_name(args["model"].as_str().unwrap()), str::to_string)
    }
}

/// 对话里调 `pith_*` 时对话那边给的：联网用这段对话的那份（出现过的网址、花钱弹卡），
/// 排版认对话里的文件编号（`FILE-3`、`PDF-12`、项目里的文件）、推断项弹确认卡
pub(crate) trait Host: Sync {
    /// 当前调用工具的模型编号，来自预设。
    fn api_model(&self) -> Option<&str> { None }
    fn deck_file(&self, raw: &str) -> Result<PathBuf, String> {
        self.resolve(raw).map(|(p, _)| p).map_err(|_| "找不到文件。".into())
    }
    /// 这段对话的联网工具（第一次用到时才造）
    fn web(&self) -> &crate::web::Web;
    fn cancel(&self) -> &AtomicBool;
    /// 存了网页、搜索快照：后台补向量
    fn backfill(&self) {}
    /// 排版工具的文件：（真路径, Studio 相对路径）
    fn resolve(&self, raw: &str) -> Result<(PathBuf, Option<String>), crate::format::tools::ToolErr>;
    /// 排版写出新文件之前（项目里的拍快照、查写权限）
    fn check_write(&self, _path: &Path) -> Result<(), crate::format::tools::ToolErr> {
        Ok(())
    }
    /// 文件在这段对话的项目文件夹里：排版能往它旁边写
    fn in_project(&self, _path: &Path) -> bool {
        false
    }
    /// 推断项的确认卡：交回勾了的；问不了、没答是 None
    fn confirm(&self, _card: &crate::harness::AskCard) -> Option<Vec<String>> {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    Local,
    Cloud,
}

impl Origin {
    fn slug(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Cloud => "cloud",
        }
    }
}

/// 凭什么认出是哪一家
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// 客户端报来的名字
    Name,
    /// 启动它的程序
    Parent,
    /// 云端授权时的回调地址
    Callback,
}

impl By {
    fn slug(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Parent => "parent",
            Self::Callback => "callback",
        }
    }
}

#[derive(Clone)]
pub(crate) struct Client {
    /// 客户端报来的名字，认不认得出都照记
    pub(crate) name: String,
    pub(crate) family: Family,
    /// 没认出来的是 None
    pub(crate) by: Option<By>,
}

impl Client {
    pub(crate) fn new(name: &str) -> Self {
        let family = Family::from_client_name(name);
        Self {
            name: name.to_lowercase(),
            family,
            by: (family != Family::Other).then_some(By::Name),
        }
    }

    /// 本机连上来的：名字认不出就看是谁启动的
    fn local(name: &str) -> Self {
        let client = Self::new(name);
        match client.family {
            Family::Other => match parent::family() {
                Some(family) => Self { family, by: Some(By::Parent), ..client },
                None => client,
            },
            _ => client,
        }
    }

    /// 云端连上来的：哪一家在授权时照回调地址定了
    fn granted(name: &str, family: Family) -> Self {
        Self { name: name.into(), family, by: (family != Family::Other).then_some(By::Callback) }
    }

    /// Pith 自己的对话
    pub(crate) fn pith() -> Self {
        Self {
            name: "pith".into(),
            family: Family::Pith,
            by: None,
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
        Self::Pith,
        Self::Claude,
        Self::ChatGpt,
        Self::Gemini,
        Self::Agy,
        Self::Muse,
        Self::Other,
    ];

    /// 客户端常在名字前后拼别的字，长的包含就算；`agy`、`muse` 短，别的词里也有（MuseScore、pedagogy），要整个词对上
    pub(crate) fn from_client_name(name: &str) -> Self {
        let name = name.to_lowercase();
        let word = |w: &str| name.split(|c: char| !c.is_alphanumeric()).any(|s| s == w);
        // Claude 桌面版的协作模式报 `local-agent-mode-<连接器名>`，后半截可能带着别家的名字，所以先认它
        if name.starts_with("local-agent-mode") || name.contains("claude") {
            Self::Claude
        } else if ["chatgpt", "openai", "codex"]
            .iter()
            .any(|s| name.contains(s))
        {
            Self::ChatGpt
        } else if name.contains("antigravity") || word("agy") {
            Self::Agy
        } else if name.contains("gemini") {
            Self::Gemini
        } else if word("muse") {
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

impl Out {
    fn with_log(mut self, ctx: &Ctx<'_>, log_id: Option<String>) -> Self {
        if ctx.host.is_some() && let Some(log_id) = log_id {
            self.data["log_id"] = Value::String(log_id);
        }
        self
    }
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
    Cancelled,
    Stale,
    Invalid(String),
    Missing,
    /// 找不到，附上最像的几份
    Alike(String),
    Rejected(String),
    Edited(String),
    /// 改的不是他读到的那一版：现在是哪一版、谁改的、变了哪几行
    Conflict(Box<notes::Conflict>),
    Locked(String),
    ReportProblems(Vec<crate::reports::Problem>),
    /// 实验没过检查：连续第几次、哪几处
    LabProblems { tries: u32, problems: Vec<crate::lab::Problem> },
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
            notes::EditError::Conflict(conflict) => Self::Conflict(conflict),
            notes::EditError::Rejected(reason) => Self::Rejected(reason),
            notes::EditError::Failed(reason) => Self::Failed(reason),
        }
    }
}

fn not_found() -> ToolError {
    ToolError {
        kind: "not_found".into(),
        message: "找不到这个 Pith 工具。".into(),
        hint: "请核对工具名。".into(),
        retry: false,
        details: None,
    }
}

/// 写之前就取消了的。哪个工具都可能，不在清单里声明
fn cancelled() -> ToolError {
    ToolError {
        kind: "cancelled".into(),
        message: "已取消。".into(),
        hint: "什么都没写。".into(),
        retry: true,
        details: None,
    }
}

/// 照清单核参数、补默认值（对话里由权限管的写工具先过这一步再算计划）
pub(crate) fn prepare(name: &str, args: &Value, api_model: &str) -> Result<Value, ToolError> {
    let spec = spec(name).ok_or_else(not_found)?;
    prepared(spec, args, Some(api_model)).map_err(|error| tool_error(spec, error, false))
}

fn prepared(spec: &ToolSpec, args: &Value, api_model: Option<&str>) -> Result<Value, Failure> {
    // 清单只支持单一类型；段落的数字编号先转成同义的文字编号。
    let mut normalized;
    let args = if let Some(model) = api_model
        && !spec.params["properties"]["model"].is_null()
        && let Some(args) = args.as_object()
    {
        let mut args = args.clone();
        args.insert("model".into(), model.into());
        normalized = Value::Object(args);
        &normalized
    } else if spec.name == "pith_read_source"
        && let Some(id) = args["passage"].as_i64()
    {
        normalized = args.clone();
        normalized["passage"] = id.to_string().into();
        &normalized
    } else {
        args
    };
    let args = spec.prepare_args(args).map_err(|error| match error {
        SpecError::InvalidSpec { detail, .. } => Failure::Invalid(detail),
        other => Failure::Failed(other.to_string()),
    })?;
    decks::validate(&spec.name, &args)?;
    Ok(args)
}

pub(crate) fn call(name: &str, args: &Value, ctx: &Ctx<'_>) -> Result<Out, ToolError> {
    let spec = spec(name).ok_or_else(not_found)?;
    let (_, _, handler) = IMPLEMENTED
        .iter()
        .find(|(tool, _, _)| *tool == name)
        .expect("工具有实现");
    prepared(spec, args, ctx.api_model())
        .and_then(|args| {
            ctx.go_on()?;
            // 等锁、等引擎的工夫取消了的，写之前退出来：报成取消，不报成出错
            handler(&args, ctx).map_err(|e| ctx.go_on().err().unwrap_or(e))
        })
        .map_err(|error| tool_error(spec, error, ctx.host.is_none()))
}

/// 出错写成给模型看的字：原因、下一步，排版退回的问题、别人改过的几行逐条（只看文字的客户端也拿得到）
pub(crate) fn error_text(error: &ToolError) -> String {
    let lines: String = error
        .details
        .as_ref()
        .and_then(|d| d["problems"].as_array())
        .into_iter()
        .flatten()
        .map(|p| {
            let (file, line) = (p["file"].as_str().unwrap_or_default(), p["line"].as_u64().unwrap_or(0));
            let at = match (file.is_empty(), line) {
                (true, _) => String::new(),
                (false, 0) => format!("{file}："),
                (false, n) => format!("{file}:{n}："),
            };
            format!("\n- {at}{}", p["message"].as_str().unwrap_or_default())
        })
        .collect();
    let changes = error.details.as_ref().map(conflict_text).unwrap_or_default();
    format!("{}\n{}{lines}{changes}", error.message, error.hint)
}

/// 撞上别人的改动时列给模型的内容：变了哪几行，或现在的样子和要写的差在哪。调用日志不记这一段
pub(crate) fn conflict_text(details: &Value) -> String {
    let conflict = Some(details).filter(|d| d["kind"] == "conflict");
    conflict.into_iter().chain(conflict.and_then(|d| d["also"].as_array()).into_iter().flatten())
        .filter_map(|one| {
            let target = one["target"].as_str().unwrap_or_default();
            if let Some(now) = one["now"].as_object() {
                let said = |key: &str| now.get(key).and_then(Value::as_str).unwrap_or_default();
                return Some(format!("\n\n{target} 的 {} 现在是：{}\n和要写的差在：{}", said("field"), said("shown"), said("differs")));
            }
            let lines: Vec<_> = one["changes"].as_array()?.iter().filter_map(Value::as_str).collect();
            Some(if lines.is_empty() {
                format!("\n\n{target} 从你读的那版到现在，文字没变。")
            } else {
                format!("\n\n{target} 从你读的那版到现在（- 没了的，+ 新的）：\n{}", lines.join("\n"))
            })
        })
        .collect()
}

/// 没做成的原因照实给模型，路径里的家目录写成 `~`
fn plain(reason: &str) -> String {
    reason.replace(&*crate::project::home().to_string_lossy(), "~")
}

/// `outside`：不在 Pith 自己的对话里（MCP）
fn tool_error(spec: &ToolSpec, error: Failure, outside: bool) -> ToolError {
    let name = spec.name.as_str();
    {
        let (kind, detail, details) = match error {
            Failure::Cancelled => return cancelled(),
            Failure::Stale => ("stale", None, None),
            Failure::Invalid(detail) => ("invalid_args", Some(detail), None),
            Failure::Missing => ("not_found", None, None),
            Failure::Alike(near) => ("not_found", Some(near), None),
            Failure::Rejected(reason) => ("rejected", Some(plain(&reason)), None),
            Failure::Edited(reason) => ("edited", Some(reason), None),
            Failure::Conflict(conflict) => ("conflict", Some(plain(&conflict.message())), Some(serde_json::json!(conflict))),
            Failure::Locked(reason) => ("locked", Some(reason), None),
            Failure::ReportProblems(problems) => ("report_problems", None, Some(serde_json::json!({ "problems": problems }))),
            Failure::LabProblems { tries, problems } => (
                "not_passed",
                Some(format!("没过检查，什么都没写（这个实验连续第 {tries} 次）。")),
                Some(serde_json::json!({ "tries": tries, "problems": problems })),
            ),
            Failure::Failed(reason) => {
                eprintln!("{name} 执行失败：{reason}");
                ("failed", Some(plain(&reason)), None)
            }
        };
        let Some(declared) = spec
            .errors
            .iter()
            .find(|error| error.kind == kind)
        else {
            eprintln!("{name} 返回了清单未声明的错误：{kind}");
            return ToolError {
                kind: kind.into(),
                message: detail.unwrap_or_else(|| "Pith 无法完成这项操作。".into()),
                hint: "请检查工具参数或 Pith 的日志。".into(),
                retry: false,
                details,
            };
        };
        ToolError {
            kind: kind.into(),
            message: if kind == "failed" {
                detail.as_ref().map_or_else(|| declared.message.clone(), |s| format!("{}{s}", declared.message))
            } else if matches!(kind, "rejected" | "edited" | "conflict" | "locked" | "not_passed") {
                detail.clone().unwrap_or_else(|| declared.message.clone())
            } else {
                declared.message.clone()
            },
            hint: if kind == "invalid_args" {
                detail.map_or_else(
                    || declared.hint.clone(),
                    |s| format!("{}。{}", s.trim_end_matches('。'), declared.hint),
                )
            } else if kind == "not_found" {
                format!("{}{}", detail.unwrap_or_default(), declared.hint)
            } else if kind == "rejected" && let Some(hint) = web::outside_hint(name, outside) {
                hint.into()
            } else {
                declared.hint.clone()
            },
            retry: declared.retry,
            details,
        }
    }
}
