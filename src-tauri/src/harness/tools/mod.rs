//! 工具箱：一次对话能用哪些工具（对话自己的 `table`、Pith 自有工具 `pith_tools`、这次启动读到的引擎工具），照对话的种类、权限、关掉的插件筛；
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
#[cfg(test)]
pub use env::KbFound;
pub use table::{TOOLS, Tool};
use table::PROJECT;
use serde_json::Value;

pub struct ToolOut {
    pub output: String,
    pub is_error: bool,
    pub step: Option<Step>,
    pub ask: Option<AskCard>,
    /// 页图（能看图的模型才有）
    pub images: Vec<Image>,
    /// 提议写的项目技能（propose_skill；3.4.0 第 2 期起不在工具箱里，卡和存的路还在）
    pub skill: Option<Value>,
    /// 任务清单的新样子（`update_plan`，2.0.0 第 11 期）
    pub plan: Option<Vec<super::PlanItem>>,
    /// 写的工具直接做了（Auto，2.0.0 第 14 期）：回答里的那一行
    pub change: Option<perms::Row>,
}

impl ToolOut {
    pub(super) fn ok(output: impl Into<String>, step: Step) -> ToolOut {
        ToolOut { output: output.into(), is_error: false, step: Some(step), ask: None, images: Vec::new(), skill: None, plan: None, change: None }
    }

    pub fn error(output: impl Into<String>) -> ToolOut {
        ToolOut { output: output.into(), is_error: true, step: None, ask: None, images: Vec::new(), skill: None, plan: None, change: None }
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

/// 一次对话能用的工具：上面这些固定的（`table`，12 个），加 Pith 自有工具（`pith_tools`，Pith 这一家开着的，
/// 和 MCP 给 Pith 这一家列的是同一份），加这次启动读到的引擎工具（Pith 这一家能用的，`engines::pith_offers`）
pub struct Toolbox {
    names: Vec<&'static str>,
    /// Pith 自有工具（3.4.0 第 2 期）：说明、参数、出错都照 `pith_tools` 的清单
    pith: Vec<&'static PithSpec>,
    engine: std::sync::Arc<crate::engines::Catalog>,
    /// 项目里的对话：才有出新文件的引擎工具
    project: bool,
    /// 写的工具的档（2.0.0 第 14 期）：没写的取默认；Never 的已经从 `names`、`pith` 里拿掉
    saved: perms::Saved,
    /// 关掉的插件（`plugins::off_in`）：它的固定工具、`plugin.json` 里归它的 Pith 工具已经拿掉，引擎那几组照它筛
    off: Vec<String>,
}

/// Pith 自有工具的清单（engine-core 的格式）
pub use engine_core::tool::ToolSpec as PithSpec;

/// Pith 这一家默认开着的 Pith 自有工具（没读设置时；App 里照设置取，`pith_tools::access::enabled_tools`）
fn pith_defaults() -> Vec<&'static PithSpec> {
    crate::pith_tools::access::defaults(crate::pith_tools::Family::Pith)
}

/// `plugin.json` 里写了这个 Pith 工具的插件（没写的不归哪个插件，关插件也不拿掉）
fn pith_plugin(name: &str) -> Option<&'static str> {
    crate::plugins::builtin().iter().find(|p| p.tools.iter().any(|t| t == name)).map(|p| p.name.as_str())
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
                    t.plugin != PROJECT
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
            off: Vec::new(),
        }
    }

    /// 照 Pith 这一家的工具开关（设置 › Pith 工具，和 MCP 列给 Pith 这一家的同一份）
    pub fn with_pith(mut self, on: Vec<&'static PithSpec>) -> Toolbox {
        self.pith = on;
        self.retain_perms();
        self
    }

    /// 照设置里的权限（2.0.0 第 14 期）：Never 的从清单里拿掉（模型看不到），
    /// 别的记下档，`perms::call` 照它走
    pub fn with_perms(mut self, saved: &perms::Saved) -> Toolbox {
        self.saved = saved.clone();
        self.retain_perms();
        self
    }

    fn retain_perms(&mut self) {
        let saved = &self.saved;
        let keep = |n: &str| perms::managed(n).is_none_or(|undo| perms::level_of(saved, n, undo) != Level::Never);
        self.names.retain(|n| keep(n));
        self.pith.retain(|s| keep(&s.name));
    }

    /// 照设置里关掉的插件：它的工具拿掉（和权限「不给」一样，模型看不到；系统提示的插件清单、工具 spec 都从这里出，跟着没有）。
    pub fn without_plugins(mut self, off: &[String]) -> Toolbox {
        self.names.retain(|n| TOOLS.iter().find(|t| t.name == *n).is_none_or(|t| !off.iter().any(|o| o == t.plugin)));
        self.pith.retain(|s| pith_plugin(&s.name).is_none_or(|p| !off.iter().any(|o| o == p)));
        self.off = off.to_vec();
        self
    }

    /// 这个插件关掉了
    pub fn plugin_off(&self, plugin: &str) -> bool {
        self.off.iter().any(|o| o == plugin)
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

    /// 这是一个 Pith 自有工具（在工具箱里的）
    pub fn pith(&self, name: &str) -> Option<&'static PithSpec> {
        self.pith.iter().copied().find(|s| s.name == name)
    }

    fn fixed(&self) -> impl Iterator<Item = &'static Tool> + '_ {
        TOOLS.iter().filter(|t| self.names.contains(&t.name))
    }

    /// 引擎工具：和上面的重名的让给上面的（一次请求里工具名不能重）
    fn engine_tools(&self) -> impl Iterator<Item = &crate::engines::Tool> + '_ {
        self.engine
            .tools
            .iter()
            .filter(|t| !self.plugin_off(&t.plugin))
            .filter(|t| !t.writes || self.project)
            .filter(|t| !TOOLS.iter().any(|f| f.name == t.name()) && crate::pith_tools::spec(t.name()).is_none())
    }

    /// 全部（顺序固定：对话自己的、Pith 自有的、引擎的）
    pub fn tools(&self) -> Vec<Listed> {
        let fixed = self.fixed().map(|t| Listed { plugin: t.plugin.into(), name: t.name.into() });
        let pith = self.pith.iter().map(|s| Listed { plugin: pith_plugin(&s.name).unwrap_or("pith").into(), name: s.name.clone() });
        let engine = self.engine_tools().map(|t| Listed { plugin: t.plugin.clone(), name: t.name().into() });
        fixed.chain(pith).chain(engine).collect()
    }

    #[cfg(test)]
    pub fn specs(&self) -> Vec<ToolSpec> {
        self.specs_for(true)
    }

    /// 给这个模型的工具：看不了图的没有 `pdf_render`，`pdf_read` 只给字。Pith 自有工具给长版说明（和 MCP 列的一样）
    pub fn specs_for(&self, vision: bool) -> Vec<ToolSpec> {
        let fixed = self.fixed().map(|t| ToolSpec { name: t.name.into(), description: t.description.into(), input_schema: (t.schema)() });
        let pith = self.pith.iter().map(|s| {
            let r = s.render(engine_core::tool::Detail::Full);
            ToolSpec { name: r.name, description: r.description, input_schema: r.params }
        });
        let engine = self.engine_tools().filter(|t| crate::engines::Catalog::offered(t, vision)).map(|t| {
            let (description, input_schema) = self.engine.for_model(t, vision);
            ToolSpec { name: t.name().into(), description, input_schema }
        });
        fixed.chain(pith).chain(engine).collect()
    }

    /// 查、读、算这类（只读的）工具，和改东西的：跟着它写的文字是过程话
    pub fn gathers(&self, name: &str) -> bool {
        // 列清单不算查：跟着它写的字留着（有的模型把回答和最后一次勾清单写在同一轮）
        (name != "update_plan" && self.read_only(name).unwrap_or(false))
            || self.level(name).is_some()
            || self.pith(name).is_some()
            || (self.has(name)
                && (name == "undo_round"
                    || self.engine_tools().any(|t| t.writes && t.name() == name)))
    }

    /// 有这个工具时：它是不是只读的（只读的一批里并行跑）
    fn read_only(&self, name: &str) -> Option<bool> {
        if let Some(t) = self.fixed().find(|t| t.name == name) {
            return Some(t.read_only);
        }
        if let Some(s) = self.pith(name) {
            return Some(s.effects.writes == engine_core::tool::Writes::None && perms::managed(name).is_none());
        }
        self.engine_tools().find(|t| t.name() == name).map(|t| t.read_only)
    }
}
