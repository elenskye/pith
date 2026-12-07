//! 工具箱：一次对话能用哪些工具（固定的 `table`，加这次启动读到的引擎工具），照对话的种类、权限、关掉的插件筛；
//! 工具碰外面的东西经 `Env`（`env`），一批调用怎么跑在 `run`。
//! 工具名用英文（各家接口都认），说明用中文。工具是 Rust 写的，只做程序该做的：给数、给条目，不规定回答怎么写（`docs/decisions/product.md`）。

mod env;
mod run;
mod table;

use super::{AskCard, BoardItem, Delivery, Step};
use super::perms::{self, Level};
// 截短一段话只写一份（`text::short`）；`crew`、`perms` 经这里用
pub(crate) use crate::text::short;
use crate::gateway::images::Image;
use crate::gateway::{Tokens, ToolSpec};
pub use super::crew::{Crew, Guest, WORKER_PROJECT};
pub use crate::engines::Said;
pub use env::{Env, KbFound, KbRead, LibHit, WebAsk, WebRead};
pub use table::{ACTIONS, TOOLS, Tool};
use table::PROJECT;
use serde_json::Value;

pub struct ToolOut {
    pub output: String,
    pub is_error: bool,
    pub step: Option<Step>,
    pub ask: Option<AskCard>,
    pub delivery: Option<Delivery>,
    /// 子代理花的
    pub cost_usd: f64,
    pub tokens: Tokens,
    /// 子代理的步骤（收在派它的那一格下面）
    pub sub_steps: Vec<Step>,
    /// 这一格开始时已经发给界面了（子代理：先露出来，它的步骤才接得上），循环只记、不再发
    pub announced: bool,
    /// 页图（能看图的模型才有）
    pub images: Vec<Image>,
    /// 交出去、接回来的卡（项目的 handoff_write、takeover_read）
    pub task: Option<Value>,
    /// 提议写的项目技能（propose_skill）
    pub skill: Option<Value>,
    /// 「工」「审」做完时任务板上那一项（2.0.0 第 7 期）
    pub board: Option<BoardItem>,
    /// 任务清单的新样子（`update_plan`，2.0.0 第 11 期）
    pub plan: Option<Vec<super::PlanItem>>,
    /// 请来的角色答的那一条（`ask_role`，2.0.0 第 12 期）
    pub guest: Option<super::GuestReply>,
    /// 写的工具直接做了（Auto，2.0.0 第 14 期）：回答里的那一行
    pub change: Option<perms::Row>,
    /// 写好的报告（`report_write`，2.0.0 第 16 期）：回答下面的报告卡
    pub report: Option<crate::report::Card>,
    /// 插件的「先问」拦下的（`super::gate`）：不算打转
    pub gated: bool,
}

impl ToolOut {
    pub(super) fn ok(output: impl Into<String>, step: Step) -> ToolOut {
        ToolOut { output: output.into(), is_error: false, step: Some(step), ask: None, delivery: None, cost_usd: 0.0, tokens: Tokens::default(), sub_steps: Vec::new(), announced: false, images: Vec::new(), task: None, skill: None, board: None, plan: None, guest: None, change: None, report: None, gated: false }
    }

    pub fn error(output: impl Into<String>) -> ToolOut {
        ToolOut { output: output.into(), is_error: true, step: None, ask: None, delivery: None, cost_usd: 0.0, tokens: Tokens::default(), sub_steps: Vec::new(), announced: false, images: Vec::new(), task: None, skill: None, board: None, plan: None, guest: None, change: None, report: None, gated: false }
    }

    fn with_images(mut self, images: Vec<Image>) -> ToolOut {
        self.images = images;
        self
    }
}

/// 工具箱里的一个：插件、名字
pub struct Listed {
    pub plugin: String,
    pub name: String,
}

/// 一次对话能用的工具：上面这些固定的，加这次启动读到的引擎工具（子代理用的是去掉问题卡、交付卡、再派、花钱的一份）
pub struct Toolbox {
    names: Vec<&'static str>,
    engine: std::sync::Arc<crate::engines::Catalog>,
    sub: bool,
    /// 项目里的主对话：才有出新文件的引擎工具
    project: bool,
    /// 不要引擎工具（「查」「搜」，2.0.0 第 13 期）
    bare: bool,
    /// 写的工具的档（2.0.0 第 14 期）：没写的取默认；Never 的已经从 `names` 里拿掉
    saved: perms::Saved,
    /// 关掉的插件（`plugins::off_in`）：它的固定工具已经从 `names` 里拿掉，引擎那几组照它筛
    off: Vec<String>,
}

/// 「查」能用的：知识库、文献库的读工具（加精确计算）
pub const FIND_TOOLS: [&str; 5] = ["calculate", "kb_search", "kb_read", "library_search", "library_item"];
/// 「搜」能用的：联网搜、取回（存快照）、在一页里找（加精确计算）
pub const SEARCH_TOOLS: [&str; 4] = ["calculate", "web_search", "web_fetch", "web_find"];

impl Toolbox {
    /// 不在项目里的一段对话的工具箱（测试用；App 里照对话在不在项目里取 `for_chat`）
    #[cfg(test)]
    pub fn main() -> Toolbox {
        Toolbox::main_with(crate::engines::catalog())
    }

    pub fn subagent() -> Toolbox {
        Toolbox::subagent_with(crate::engines::catalog())
    }

    #[cfg(test)]
    pub fn main_with(engine: std::sync::Arc<crate::engines::Catalog>) -> Toolbox {
        Toolbox::for_chat_with(engine, false)
    }

    /// 一段对话的工具箱：项目里的对话没有 `project_init`（2.0.0 第 2 期）
    pub fn for_chat(in_project: bool) -> Toolbox {
        Toolbox::for_chat_with(crate::engines::catalog(), in_project)
    }

    /// 项目里的：没有 `project_init`，多「项目」一组（排在固定工具最后、引擎工具前面）、多出新文件的引擎工具；
    /// 不在项目里的没有「项目」。改几处默认 `write_patch`，GPT 这一家换成 `apply_patch`（[`Toolbox::v4a`]）
    pub fn for_chat_with(
        engine: std::sync::Arc<crate::engines::Catalog>,
        in_project: bool,
    ) -> Toolbox {
        let names = TOOLS
            .iter()
            .filter(|t| t.name != "apply_patch")
            .filter(|t| {
                if in_project {
                    t.name != "project_init"
                } else {
                    t.plugin != PROJECT
                }
            })
            .map(|t| t.name)
            .collect();
        Toolbox {
            names,
            engine,
            sub: false,
            project: in_project,
            bare: false,
            saved: perms::Saved::new(),
            off: Vec::new(),
        }
    }

    /// 照设置里的权限（2.0.0 第 14 期）：Never 的从清单里拿掉（模型看不到；只有一步归权限管的留着，`perms::partial`），
    /// 别的记下档，`perms::call` 照它走
    pub fn with_perms(mut self, saved: &perms::Saved) -> Toolbox {
        self.names.retain(|n| TOOLS.iter().find(|t| t.name == *n).is_none_or(|t| !perms::managed(t) || perms::partial(n) || perms::level_of(saved, n, t.undo) != Level::Never));
        self.saved = saved.clone();
        self
    }

    /// 照设置里关掉的插件：它的工具拿掉（和权限「不给」一样，模型看不到；系统提示的插件清单、工具 spec 都从这里出，跟着没有）。
    /// 主对话、子代理、被请的角色、后台的活都过这一道
    pub fn without_plugins(mut self, off: &[String]) -> Toolbox {
        self.names.retain(|n| TOOLS.iter().find(|t| t.name == *n).is_none_or(|t| !off.iter().any(|o| o == t.plugin)));
        self.off = off.to_vec();
        self
    }

    /// 这个插件关掉了
    pub fn plugin_off(&self, plugin: &str) -> bool {
        self.off.iter().any(|o| o == plugin)
    }

    /// 写的工具现在的档（工具箱里没有它、不是权限管的：None）
    pub fn level(&self, name: &str) -> Option<Level> {
        self.fixed().find(|t| t.name == name && perms::managed(t)).map(|t| perms::level_of(&self.saved, name, t.undo))
    }

    /// GPT 这一家（OpenAI 的线协议）改几处用 V4A 补丁：`write_patch` 换成 `apply_patch`
    pub fn v4a(mut self, on: bool) -> Toolbox {
        if on && self.names.contains(&"write_patch") {
            self.names = TOOLS
                .iter()
                .filter(|t| {
                    t.name != "write_patch"
                        && (self.names.contains(&t.name) || t.name == "apply_patch")
                })
                .map(|t| t.name)
                .collect();
        }
        self
    }

    /// 多给一个固定的工具（后台的长活多一个 `update_plan`，2.0.0 第 13 期）
    pub fn with_tool(mut self, name: &'static str) -> Toolbox {
        if TOOLS.iter().any(|t| t.name == name && !self.plugin_off(t.plugin)) && !self.names.contains(&name) {
            self.names.push(name);
        }
        self
    }

    /// 有这个工具
    pub fn has(&self, name: &str) -> bool {
        self.read_only(name).is_some()
    }

    pub fn subagent_with(engine: std::sync::Arc<crate::engines::Catalog>) -> Toolbox {
        Toolbox {
            names: TOOLS
                .iter()
                .filter(|t| {
                    t.read_only
                        && t.name != "delegate"
                        && t.name != "update_plan"
                        && t.name != "conversation_read"
                        && t.name != "ask_role"
                        && t.name != "load_skill"
                        && t.name != "web_search"
                        && t.plugin != PROJECT
                        && t.plugin != crate::report::PLUGIN
                })
                .map(|t| t.name)
                .collect(),
            engine,
            sub: true,
            project: false,
            bare: false,
            saved: perms::Saved::new(),
            off: Vec::new(),
        }
    }

    /// 「查」（2.0.0 第 13 期）：只有知识库、文献库的读工具，没有引擎工具
    pub fn finder() -> Toolbox {
        Toolbox::only(&FIND_TOOLS)
    }

    /// 「搜」（2.0.0 第 13 期）：只有联网的，没有引擎工具、不碰项目
    pub fn searcher() -> Toolbox {
        Toolbox::only(&SEARCH_TOOLS)
    }

    fn only(names: &[&str]) -> Toolbox {
        Toolbox { names: TOOLS.iter().filter(|t| names.contains(&t.name)).map(|t| t.name).collect(), engine: crate::engines::catalog(), sub: true, project: false, bare: true, saved: perms::Saved::new(), off: Vec::new() }
    }

    /// 「工」：子代理那一份加项目里读、写、跑命令的（没有撤销、交接、暂存箱、提议技能，也没有出新文件的引擎工具）；
    /// GPT 这一家改几处用 V4A
    pub fn worker(v4a: bool) -> Toolbox {
        Toolbox::crew_with(crate::engines::catalog(), &WORKER_PROJECT).v4a(v4a)
    }

    /// 「审」：子代理那一份加项目里只读的
    pub fn reviewer() -> Toolbox {
        Toolbox::crew_with(crate::engines::catalog(), &WORKER_PROJECT[..5])
    }

    /// 「工」「审」：子代理那一份加项目里的
    pub fn crew_with(engine: std::sync::Arc<crate::engines::Catalog>, project: &[&str]) -> Toolbox {
        let sub = Toolbox::subagent_with(engine.clone());
        Toolbox {
            names: TOOLS.iter().filter(|t| sub.names.contains(&t.name) || project.contains(&t.name)).map(|t| t.name).collect(),
            engine,
            sub: true,
            project: false,
            bare: false,
            saved: perms::Saved::new(),
            off: Vec::new(),
        }
    }

    fn fixed(&self) -> impl Iterator<Item = &'static Tool> + '_ {
        TOOLS.iter().filter(|t| self.names.contains(&t.name))
    }

    /// 引擎工具：子代理只要不花钱的；和上面固定的工具重名的让给固定的（一次请求里工具名不能重）
    fn engine_tools(&self) -> impl Iterator<Item = &crate::engines::Tool> + '_ {
        self.engine
            .tools
            .iter()
            .filter(|_| !self.bare)
            .filter(|t| !self.plugin_off(&t.plugin))
            .filter(|t| !self.sub || t.read_only)
            .filter(|t| !t.writes || self.project)
            .filter(|t| !TOOLS.iter().any(|f| f.name == t.name()))
    }

    /// 全部（顺序固定）
    pub fn tools(&self) -> Vec<Listed> {
        let fixed = self.fixed().map(|t| Listed { plugin: t.plugin.into(), name: t.name.into() });
        let engine = self.engine_tools().map(|t| Listed { plugin: t.plugin.clone(), name: t.name().into() });
        fixed.chain(engine).collect()
    }

    #[cfg(test)]
    pub fn specs(&self) -> Vec<ToolSpec> {
        self.specs_for(true)
    }

    /// 给这个模型的工具：看不了图的没有 `pdf_render`，`pdf_read` 只给字
    pub fn specs_for(&self, vision: bool) -> Vec<ToolSpec> {
        let fixed = self.fixed().map(|t| ToolSpec { name: t.name.into(), description: t.description.into(), input_schema: (t.schema)() });
        let engine = self.engine_tools().filter(|t| crate::engines::Catalog::offered(t, vision)).map(|t| {
            let (description, input_schema) = self.engine.for_model(t, vision);
            ToolSpec { name: t.name().into(), description, input_schema }
        });
        fixed.chain(engine).collect()
    }

    /// 查、读、算这类（只读的）工具，和改文件、跑命令的：跟着它写的文字是过程话
    pub fn gathers(&self, name: &str) -> bool {
        // 列清单不算查：跟着它写的字留着（有的模型把回答和最后一次勾清单写在同一轮）
        (name != "update_plan" && self.read_only(name).unwrap_or(false))
            || self.level(name).is_some()
            || (self.has(name)
                && (ACTIONS.contains(&name)
                    || self.engine_tools().any(|t| t.writes && t.name() == name)))
    }

    /// 有这个工具时：它是不是只读的
    fn read_only(&self, name: &str) -> Option<bool> {
        if let Some(t) = self.fixed().find(|t| t.name == name) {
            return Some(t.read_only);
        }
        self.engine_tools().find(|t| t.name() == name).map(|t| t.read_only)
    }
}
