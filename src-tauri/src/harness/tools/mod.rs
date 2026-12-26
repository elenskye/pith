//! 工具箱：一次对话能用哪些工具（对话自己的 `table`、Pith 自有工具 `pith_tools`、这次启动读到的引擎工具），照对话的种类、权限筛；
//! 工具碰外面的东西经 `Env`（`env`），一批调用怎么跑在 `run`。
//! 工具名用英文（各家接口都认），说明用中文。工具是 Rust 写的，只做程序该做的：给数、给条目，不规定回答怎么写（`docs/decisions/product.md`）。

mod env;
mod run;
mod table;

use super::{AskCard, Step};
use super::perms::{self, Level};
// 截短一段话只写一份（`text::short`）；`perms` 经这里用
pub(crate) use crate::text::short;
use crate::gateway::images::Image;
use crate::gateway::ToolSpec;
pub use crate::engines::Said;
pub use env::{Env, LibHit};
pub use table::{TOOLS, Tool};
use table::PROJECT;

#[derive(Default)]
pub struct ToolOut {
    pub loaded: Vec<String>,
    pub output: String,
    pub is_error: bool,
    pub step: Option<Step>,
    pub ask: Option<AskCard>,
    /// 页图（能看图的模型才有）
    pub images: Vec<Image>,
    /// 任务清单的新样子（`update_plan`，2.0.0 第 11 期）
    pub plan: Option<Vec<super::PlanItem>>,
    /// 写的工具直接做了（Auto，2.0.0 第 14 期）：回答里的那一行
    pub change: Option<perms::Row>,
    pub artifacts: Vec<String>,
    pub delegated: Option<Box<super::Outcome>>,
    /// 这次调用联网花的钱（记了账的，失败的也算）：进回答和 `delegate` 交回的用量
    pub cost_usd: f64,
}

impl ToolOut {
    pub(super) fn ok(output: impl Into<String>, step: Step) -> ToolOut {
        ToolOut { output: output.into(), step: Some(step), ..Default::default() }
    }

    pub fn error(output: impl Into<String>) -> ToolOut {
        ToolOut { output: output.into(), is_error: true, ..Default::default() }
    }

    fn with_images(mut self, images: Vec<Image>) -> ToolOut {
        self.images = images;
        self
    }
}

/// 工具箱里的一个：分组、名字
pub struct Listed {
    pub group: String,
    pub name: String,
}

/// 一次对话能用的工具：固定的工具（`table`），加 Pith 自有工具（`pith_tools`，Pith 这一家开着的，
/// 和 MCP 给 Pith 这一家列的是同一份），加这次启动读到的引擎工具（Pith 这一家能用的，`engines::pith_offers`）
#[derive(Clone)]
pub struct Toolbox {
    names: Vec<&'static str>,
    /// Pith 自有工具（3.4.0 第 2 期）：说明、参数、出错都照 `pith_tools` 的清单
    pith: Vec<&'static PithSpec>,
    engine: std::sync::Arc<crate::engines::Catalog>,
    /// 项目里的对话：才有出新文件的引擎工具
    project: bool,
    /// 写的工具的档（2.0.0 第 14 期）：没写的取默认；Never 的从给模型的清单里滤掉
    saved: perms::Saved,
    pub(super) delegated: bool,
    vision: bool,
    loaded: Vec<String>,
    core_pith: &'static [&'static str],
}

/// Pith 自有工具的清单（engine-core 的格式）
pub use engine_core::tool::ToolSpec as PithSpec;

/// 首页对话和子代理常驻的 Pith 工具。
pub const CORE_PITH: [&str; 11] = [
    "pith_search", "pith_read", "pith_read_source", "pith_library_search",
    "pith_library_item", "pith_citation", "pith_skills", "pith_web_search",
    "pith_web_fetch", "pith_web_find", "pith_save_note",
];
const CORE_ENGINE: [&str; 3] = ["pdf_read", "pdf_find", "word_read"];

/// 导图 AI 小窗能用的 Pith 自有工具（站主 12-16 定）：导图的四件、读挂的原文、联网搜索（花钱）、笔记只读、读技能
pub const MAP_TOOLS: [&str; 9] = [
    "pith_map_read",
    "pith_map_edit",
    "pith_map_patch",
    "pith_map_search",
    "pith_read_source",
    "pith_web_search",
    "pith_search",
    "pith_read",
    "pith_skills",
];

/// 原文阅读器 AI 侧栏能用的 Pith 自有工具（3.4.0 第 8 期，站主 12-16 定）：读原文（这份和别的）、笔记只读、联网三件、读技能。
/// 没有任何写工具
pub const READER_TOOLS: [&str; 7] = [
    "pith_read_source",
    "pith_search",
    "pith_read",
    "pith_web_search",
    "pith_web_fetch",
    "pith_web_find",
    "pith_skills",
];

/// 小窗按需给的联网工具；PDF 全文依赖原文快照及续读编号。
pub(crate) const ASIDE_WEB_TOOLS: [&str; 4] = ["pith_web_paper", "pith_web_citations", "pith_web_crawl", "pith_web_map"];

/// 普通对话里按需给的对话工具：目录行，和换掉原说明的那一段（不写就照原样）。`undo_round` 在项目里常驻，`project_init` 项目里不给
const ON_DEMAND: [(&str, &str, Option<&str>); 2] = [
    (
        "undo_round",
        "站主要撤销上一回写进 Studio 的改动时用",
        Some("撤销这段对话里最近一回经 Pith 工具和演示草稿写进 Studio 的改动（站主说「撤销这一回」「改回去」时用）。"),
    ),
    ("project_init", "起一个项目，或把已有的文件夹挂成项目时用", None),
];

/// 按需加载目录里的一项：分组、名字、目录行
struct Entry<'a> {
    group: &'a str,
    name: &'a str,
    line: &'a str,
}

/// 以前版本有过、现在不给模型的查和写（旧对话里还留着它们的调用）
const RETIRED: [&str; 12] = [
    "kb_add", "kb_place", "kb_stage", "report_write", "report_read", "source_rank",
    "write_file", "write_patch", "apply_patch", "bash_run", "bash_background", "page_screenshot",
];

/// Pith 这一家默认开着的 Pith 自有工具（没读设置时；App 里照设置取，`pith_tools::access::enabled_tools`）
fn pith_defaults() -> Vec<&'static PithSpec> {
    crate::pith_tools::access::defaults(crate::pith_tools::Family::Pith)
}

impl Toolbox {
    /// 不在项目里的一段对话的工具箱（测试用；App 里照对话在不在项目里取 `for_chat`）
    #[cfg(test)]
    pub fn main() -> Toolbox {
        Toolbox::main_with(crate::engines::catalog())
    }

    #[cfg(test)]
    pub fn main_with(engine: std::sync::Arc<crate::engines::Catalog>) -> Toolbox {
        Toolbox::for_chat_with(engine, false)
    }

    /// 一段对话的工具箱：项目里的对话没有 `project_init`（2.0.0 第 2 期）
    pub fn for_chat(in_project: bool) -> Toolbox {
        Toolbox::for_chat_with(crate::engines::catalog(), in_project)
    }

    /// 项目里的：没有 `project_init`，多「项目」一组（排在固定工具最后、Pith 工具前面）、多出新文件的引擎工具；
    /// 不在项目里的没有「项目」
    pub fn for_chat_with(
        engine: std::sync::Arc<crate::engines::Catalog>,
        in_project: bool,
    ) -> Toolbox {
        let names = TOOLS
            .iter()
            .filter(|t| {
                if in_project {
                    t.name != "project_init"
                } else {
                    t.group != PROJECT || ON_DEMAND.iter().any(|(n, ..)| *n == t.name)
                }
            })
            .map(|t| t.name)
            .collect();
        Toolbox {
            names,
            pith: pith_defaults(),
            engine,
            project: in_project,
            saved: perms::Saved::new(),
            delegated: false,
            vision: true,
            loaded: Vec::new(),
            core_pith: &CORE_PITH,
        }
    }

    /// 照 Pith 这一家的工具开关（设置 › Pith 工具，和 MCP 列给 Pith 这一家的同一份）
    pub fn with_pith(mut self, on: Vec<&'static PithSpec>) -> Toolbox {
        self.pith = on;
        self
    }

    /// 照设置里的权限（2.0.0 第 14 期）：Never 的从清单里拿掉（模型看不到），
    /// 别的记下档，`perms::call` 照它走
    pub fn with_perms(mut self, saved: &perms::Saved) -> Toolbox {
        self.saved = saved.clone();
        self
    }

    /// 导图页 AI 小窗的工具箱（3.4.0 第 6 期，站主 12-16 定）：常驻 `calculate`、`load_tools` 和 [`MAP_TOOLS`] 里 Pith 这一家开着的；
    /// 四件联网工具按需加载。没有引擎工具、不派子代理、不问站主。写工具照子代理的规矩只给 Auto 档的（`perms::offered`），工具里也问不了站主
    /// （`delegated`：花钱过门槛等要站主确认的不做）。`writes` 为假（点评）时连 Auto 的写工具也不给
    pub fn for_map(pith: Vec<&'static PithSpec>, saved: &perms::Saved, writes: bool) -> Toolbox {
        let pith = pith
            .into_iter()
            .filter(|s| MAP_TOOLS.contains(&s.name.as_str()) || ASIDE_WEB_TOOLS.contains(&s.name.as_str()))
            .filter(|s| writes || !crate::pith_tools::access::writes(s))
            .collect();
        Toolbox {
            names: vec!["calculate", "load_tools"],
            pith,
            engine: std::sync::Arc::new(crate::engines::Catalog::default()),
            project: false,
            saved: saved.clone(),
            delegated: true,
            vision: true,
            loaded: Vec::new(),
            core_pith: &MAP_TOOLS,
        }
    }

    /// 原文阅读器 AI 侧栏的工具箱（3.4.0 第 8 期）：常驻 `calculate`、`load_tools` 和 [`READER_TOOLS`] 里 Pith 这一家开着的；写工具一件不给
    /// 四件联网工具按需加载，同样只读。不派子代理、不问站主（`delegated`：花钱过门槛的不做）
    pub fn for_reader(pith: Vec<&'static PithSpec>, saved: &perms::Saved) -> Toolbox {
        let pith = pith
            .into_iter()
            .filter(|s| (READER_TOOLS.contains(&s.name.as_str()) || ASIDE_WEB_TOOLS.contains(&s.name.as_str())) && !crate::pith_tools::access::writes(s))
            .collect();
        Toolbox {
            names: vec!["calculate", "load_tools"],
            pith,
            engine: std::sync::Arc::new(crate::engines::Catalog::default()),
            project: false,
            saved: saved.clone(),
            delegated: true,
            vision: true,
            loaded: Vec::new(),
            core_pith: &READER_TOOLS,
        }
    }

    pub(crate) fn for_delegate(&self) -> Toolbox {
        let mut toolbox = self.clone();
        toolbox.names.retain(|n| !matches!(*n, "delegate" | "ask_user" | "chat_preset" | "project_init" | "update_plan" | "undo_round"));
        toolbox.delegated = true;
        toolbox.loaded.clear();
        toolbox
    }

    /// 同一份，一件按需的都还没加载
    pub(crate) fn unloaded(&self) -> Toolbox {
        Toolbox { loaded: Vec::new(), ..self.clone() }
    }

    fn permitted(&self, name: &str) -> bool {
        perms::offered(&self.saved, name, self.delegated)
    }

    fn allowed_pith(&self) -> impl Iterator<Item = &'static PithSpec> + '_ {
        self.pith.iter().copied().filter(|s| self.permitted(&s.name))
    }

    /// 写的工具现在的档（工具箱里没有它、不是权限管的：None）
    pub fn level(&self, name: &str) -> Option<Level> {
        let undo = perms::managed(name)?;
        self.has(name).then(|| perms::level_of(&self.saved, name, undo))
    }

    /// 有这个工具
    pub fn has(&self, name: &str) -> bool {
        self.read_only(name).is_some()
    }

    /// 包括尚未加载的联网工具。
    pub(crate) fn has_web(&self) -> bool {
        self.allowed_pith().any(|s| s.name.starts_with("pith_web_"))
    }

    /// 这是一个 Pith 自有工具（在工具箱里的）
    pub fn pith(&self, name: &str) -> Option<&'static PithSpec> {
        self.pith_tools().find(|s| s.name == name)
    }

    fn fixed(&self) -> impl Iterator<Item = &'static Tool> + '_ {
        TOOLS.iter().filter(|t| self.names.contains(&t.name) && self.permitted(t.name)
            && (!self.deferred(t.name) || self.loaded.iter().any(|n| n == t.name)))
    }

    /// 普通对话里要先加载的对话工具（[`ON_DEMAND`]）
    fn deferred(&self, name: &str) -> bool {
        !self.project && self.loading() && ON_DEMAND.iter().any(|(n, ..)| *n == name)
    }

    /// 引擎工具：和上面的重名的让给上面的（一次请求里工具名不能重）
    fn allowed_engine(&self) -> impl Iterator<Item = &crate::engines::Tool> + '_ {
        self.engine
            .tools
            .iter()
            .filter(|t| (!t.writes || self.project || crate::decks::WRITES.contains(&t.name())) && crate::engines::Catalog::offered(t, self.vision))
            .filter(|t| !self.delegated || !crate::engines::STANDALONE.contains(&t.name()))
            .filter(|t| !TOOLS.iter().any(|f| f.name == t.name()) && crate::pith_tools::spec(t.name()).is_none())
    }

    pub fn with_vision(mut self, vision: bool) -> Self {
        self.vision = vision;
        self
    }

    pub fn in_project(&self) -> bool {
        self.project
    }

    fn loading(&self) -> bool {
        self.names.contains(&"load_tools")
    }

    fn core(&self, name: &str) -> bool {
        !self.loading() || self.core_pith.contains(&name) || CORE_ENGINE.contains(&name)
    }

    fn active(&self, name: &str) -> bool {
        self.core(name) || self.loaded.iter().any(|n| n == name)
    }

    fn pith_tools(&self) -> impl Iterator<Item = &'static PithSpec> + '_ {
        self.allowed_pith().filter(|s| self.active(&s.name))
    }

    fn engine_tools(&self) -> impl Iterator<Item = &crate::engines::Tool> + '_ {
        self.allowed_engine().filter(|t| self.active(t.name()))
    }

    fn directory(&self) -> Vec<Entry<'_>> {
        if !self.loading() {
            return Vec::new();
        }
        let entry = |group, s: &'static PithSpec| Entry { group, name: &s.name, line: s.summary.as_deref().unwrap_or(&s.title) };
        let fixed = ON_DEMAND.iter()
            .filter(|(n, ..)| self.deferred(n) && self.names.contains(n) && self.permitted(n))
            .map(|(name, line, _)| Entry { group: "basic", name, line });
        self.allowed_pith().filter(|s| !self.core(&s.name)).map(|s| entry("pith", s))
            .chain(self.allowed_engine().filter(|t| !self.core(t.name())).map(|t| Entry { group: t.engine.as_str(), name: t.name(), line: t.spec.summary.as_deref().unwrap_or(&t.spec.title) }))
            .chain(fixed)
            .collect()
    }

    /// 只认当前场合允许的按需工具，按首次点名顺序追加。
    pub fn preload(&mut self, names: &[String]) -> Vec<String> {
        let directory: Vec<String> = self.directory().iter().map(|e| e.name.to_string()).collect();
        let mut ignored = Vec::new();
        for name in names {
            if directory.contains(name) {
                if !self.loaded.contains(name) {
                    self.loaded.push(name.clone());
                }
            } else if !self.has(name) && !ignored.contains(name) {
                ignored.push(name.clone());
            }
        }
        ignored
    }

    pub fn restore(&mut self, history: &[crate::gateway::Message]) {
        for part in history.iter().flat_map(|m| &m.parts) {
            if let crate::gateway::Part::ToolResult { loaded, .. } = part && !loaded.is_empty() {
                self.preload(loaded);
            }
        }
    }

    /// 全部实际可调用的工具，已加载的按首次加载顺序追加。
    pub fn tools(&self) -> Vec<Listed> {
        let fixed = self.fixed().filter(|t| !self.deferred(t.name)).map(|t| Listed { group: t.group.into(), name: t.name.into() });
        let pith = self.pith_tools().filter(|s| self.core(&s.name)).map(|s| Listed { group: "pith".into(), name: s.name.clone() });
        let engine = self.engine_tools().filter(|t| self.core(t.name())).map(|t| Listed { group: t.engine.clone(), name: t.name().into() });
        let directory = self.directory();
        let loaded = self.loaded.iter().filter_map(|name| {
            directory.iter().find(|e| e.name == name).map(|e| Listed { group: e.group.into(), name: name.clone() })
        });
        fixed.chain(pith).chain(engine).chain(loaded).collect()
    }

    #[cfg(test)]
    pub fn specs(&self) -> Vec<ToolSpec> {
        self.specs_for(true)
    }

    pub fn specs_for(&self, vision: bool) -> Vec<ToolSpec> {
        if self.vision != vision {
            return self.clone().with_vision(vision).specs_for(vision);
        }
        self.tools().into_iter().map(|listed| {
            let name = listed.name;
            if let Some(t) = self.fixed().find(|t| t.name == name) {
                let mut description = t.description.to_string();
                if name == "load_tools" {
                    let directory = self.directory();
                    let mut groups = Vec::new();
                    for e in &directory {
                        if !groups.contains(&e.group) {
                            groups.push(e.group);
                        }
                    }
                    for group in groups {
                        let title = match group { "pith" => "Pith", "basic" => "对话", g => crate::engine_tools::engine_title(g) };
                        let lines: Vec<String> = directory.iter().filter(|e| e.group == group).map(|e| format!("{}：{}", e.name, e.line)).collect();
                        description.push_str(&format!("\n{title}\n{}", lines.join("\n")));
                    }
                } else if !self.project && let Some((.., Some(brief))) = ON_DEMAND.iter().find(|(n, ..)| *n == name) {
                    description = brief.to_string();
                }
                return ToolSpec { name, description, input_schema: (t.schema)() };
            }
            if let Some(s) = self.pith(&name) {
                let aside = self.core_pith != CORE_PITH.as_slice();
                let detail = if !aside && self.loading() && self.core(&name) { engine_core::tool::Detail::Brief } else { engine_core::tool::Detail::Full };
                let mut r = s.render(detail);
                if aside {
                    let description = match name.as_str() {
                        "pith_web_search" => Some("搜网页或论文，结果只在此处参考。"),
                        "pith_web_paper" => Some("取 OpenAlex 论文题录及摘要。"),
                        "pith_web_citations" => Some("查 OpenAlex 论文引用关系。"),
                        "pith_web_crawl" => Some("从已出现的网址爬同一网站，取 Tavily 返回的各页正文。"),
                        "pith_web_map" => Some("从已出现的网址列同一网站内的网址。"),
                        "pith_web_fetch" => Some("取已出现的网址的正文，只在此处参考。"),
                        "pith_web_find" => Some("在已出现的网址的正文中找字。"),
                        _ => None,
                    };
                    if let Some(description) = description {
                        r.description = description.into();
                    }
                    if name == "pith_web_fetch" {
                        r.params["properties"].as_object_mut().unwrap().remove("from");
                    }
                }
                if let Some(properties) = r.params["properties"].as_object_mut()
                    && properties.remove("model").is_some()
                    && let Some(required) = r.params["required"].as_array_mut()
                {
                    required.retain(|p| p != "model");
                }
                engine_core::overrides::slim_params(&mut r.params);
                return ToolSpec { name, description: r.description, input_schema: r.params };
            }
            let t = self.engine_tools().find(|t| t.name() == name).expect("工具箱中的引擎工具");
            let (mut description, mut input_schema) = self.engine.for_model(t, vision);
            if crate::decks::WRITES.contains(&name.as_str()) {
                description.push_str(if name == "ppt_create" {
                    " deck 写稿名建草稿，用 pith_deck_publish 交稿。"
                } else if self.project {
                    " file 写最新稿件引用即可改草稿。"
                } else {
                    " file 写最新稿件引用；外部 PPT 先用 pith_deck_publish 导入。"
                });
                if !self.project {
                    input_schema["properties"].as_object_mut().unwrap().remove("save_as");
                }
            }
            if name == "ppt_create" {
                input_schema["properties"]["deck"] = serde_json::json!({"type":"string","description":"Decks 稿名或草稿引用"});
                if !self.project { input_schema["required"].as_array_mut().unwrap().push(serde_json::json!("deck")); }
            }
            ToolSpec { name, description, input_schema }
        }).collect()
    }

    /// 测试其他功能时预带所需工具，仍走同一份权限筛选。
    #[cfg(test)]
    pub fn with_all_loaded(mut self) -> Self {
        let names: Vec<_> = self.directory().iter().map(|e| e.name.to_string()).collect();
        self.preload(&names);
        self
    }

    /// 查、读、算这类（只读的）工具，和改东西的：跟着它写的文字是过程话。
    /// 旧对话里的工具名也认（续答重算时不把过程话并进正文）：3.4.0 改了名的（`format_*`、`library_update` 这些，[`perms::canonical`]）、
    /// 以前版本退役的查和写（[`RETIRED`]）；执行清单只认新名
    pub fn gathers(&self, name: &str) -> bool {
        // 列清单不算查：跟着它写的字留着（有的模型把回答和最后一次勾清单写在同一轮）
        matches!(name, "kb_search" | "kb_read" | "library_search" | "library_item" | "web_search" | "web_fetch" | "web_find" | "load_skill")
            || perms::canonical(name) != name
            || RETIRED.contains(&name)
            || self.directory().iter().any(|e| e.name == name)
            || (name != "update_plan" && self.read_only(name).unwrap_or(false))
            || self.level(name).is_some()
            || self.pith(name).is_some()
            || (self.has(name)
                && (matches!(name, "undo_round" | "delegate")
                    || self.engine_tools().any(|t| t.writes && t.name() == name)))
    }

    /// 有这个工具时：它是不是只读的（只读的一批里并行跑）
    fn read_only(&self, name: &str) -> Option<bool> {
        if let Some(t) = self.fixed().find(|t| t.name == name) {
            return Some(t.read_only);
        }
        if let Some(s) = self.pith(name) {
            return Some(!crate::pith_tools::access::writes(s));
        }
        self.engine_tools().find(|t| t.name() == name).map(|t| t.read_only)
    }
}
