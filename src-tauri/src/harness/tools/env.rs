//! 工具要碰的外面的东西：`Env`（App 里是数据库和本机模型，`chat::env`；测试里是假的），和几个工具的参数、结果。

use serde_json::Value;

use super::Said;
use crate::harness::AskCard;
use crate::harness::ask::{Gate, Reply};
use crate::harness::delegate::Selected;
use crate::harness::perms;
use crate::gateway::images::Image;
use crate::gateway::presets::Slot;

/// 工具要碰的外面的东西（App 里是数据库和本机模型；测试里是假的）
pub trait Env: Send + Sync {
    /// 为角色挑模型和思考档。空着就退回当前对话的预设。
    fn delegate_model(&self, _slot: Slot) -> Result<Option<Selected>, String> {
        Ok(None)
    }

    /// 当前对话的附件及仍在上下文中的图片。
    fn attachments(&self) -> (Vec<crate::chat::refs::Ref>, Vec<Image>) {
        Default::default()
    }

    fn attachment_title(&self, _id: &str) -> Option<String> {
        None
    }

    /// Pith 自有工具（3.4.0 第 2 期，`pith_tools`）：和 MCP 同一条路，App 里带上这段对话（`pith_tools::Ctx` 的 `conversation`、`host`）。
    /// 改文献库的写工具走 `change_plan`、`change_apply`
    fn pith(&self, name: &str, _input: &Value, _interactive: bool, _api_model: &str) -> Result<crate::pith_tools::Out, crate::pith_tools::ToolError> {
        Err(crate::pith_tools::ToolError { kind: "not_found".into(), message: format!("这里用不了 {name}。"), hint: String::new(), retry: false, details: None })
    }
    /// 排版计划的编号对着的论文文件名（「应用排版」的确认卡上写它，不写编号）；读不到给 None
    fn format_plan_thesis(&self, _plan: &str) -> Option<String> {
        None
    }
    /// 对话里给能看图的模型附的图（`pith_search` 命中 PDF 的那几页、段落旁边的图；`pith_web_fetch` 读到的那几段旁边的图）：
    /// （图, 接在结果后面的一句）
    fn pith_images(&self, _name: &str, _data: &Value, _interactive: bool) -> (Vec<Image>, String) {
        (Vec::new(), String::new())
    }
    /// 引擎工具（2.0.0 起走 `engine` 命令）：交回给模型看的文字和页图（`vision` 才给图）
    fn engine(&self, name: &str, _input: &Value, _vision: bool, _interactive: bool, _model: &str) -> Result<Said, String> {
        Err(format!("这里用不了 {name}。"))
    }
    /// 受控演示工具的稿名或引用。
    fn deck_target(&self, _name: &str, _input: &Value) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn deck_source_name(&self, raw: &str) -> Option<String> {
        std::path::Path::new(raw).file_name()?.to_str().map(str::to_string)
    }
    /// 起项目（2.0.0 第 2 期，`crate::project::init`）：交回给模型看的一句；这段对话从此属于这个项目
    fn project_init(&self, _req: &crate::project::init::Request) -> Result<String, String> {
        Err("这里起不了项目。".into())
    }
    /// ASK 卡的闸门（2.0.0 第 5 期，`super::ask`）：等站主回答，等的时候不发请求
    fn ask(&self, _gate: &Gate) -> Reply {
        Reply::Unavailable(format!("这里问不了站主：{}", crate::harness::ask::ON_YOUR_OWN))
    }
    /// 项目里的工具（2.0.0 第 3 期起，`crate::project`）：读、列、找、搜、交出去、接回来。交回给模型看的文字和回答下面的卡
    /// `vision`：这个模型能不能看图（`read_notebook` 的图）
    fn project(
        &self,
        _name: &str,
        _input: &Value,
        _vision: bool,
        _interactive: bool,
    ) -> Result<crate::project::act::Said, String> {
        Err("这段对话不在项目里。".into())
    }
    /// 读站主 `@` 点名的一段以前的对话（2.0.0 第 11 期）：（标题, 给模型看的文字）。只认点名了的
    fn conversation_read(&self, _uid: &str) -> Result<(String, String), String> {
        Err("这里读不了以前的对话。".into())
    }
    /// 写的工具（2.0.0 第 14 期）：算出要改的每一项，在回滚的事务里试一遍；试不过交回原因。只由 `perms::call` 调
    fn change_plan(&self, _tool: &str, _input: &Value) -> Result<perms::Plan, String> {
        Err("这里改不了库。".into())
    }
    /// 改动卡答完后重读设置，开答时的工具箱只用来核对工具范围。
    fn change_enabled(&self, _tool: &str) -> Result<bool, String> {
        Ok(true)
    }
    /// 照计划做（`checked` 空 = 全部，只做勾了的）：一次算撤销的一步。只由 `perms::execute` 调（权限、花钱的门槛都在那里）
    fn change_apply(&self, _plan: &perms::Plan, _checked: &[String]) -> Result<perms::Applied, String> {
        Err("这里改不了库。".into())
    }
    /// 花钱的门槛：一张「允许 / 不要」的卡，只在这一回里等；问不了就是不要
    fn spend_ok(&self, _card: &AskCard) -> bool {
        false
    }
    /// 库里存下的这段对话算过的（`calculate` 接着编号；压缩掉的早先几回也算）
    fn saved_calcs(&self) -> crate::chat::calcs::Calcs {
        crate::chat::calcs::Calcs::new()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibHit {
    pub id: i64,
    pub title: String,
    pub creator: String,
    pub year: Option<i64>,
    pub container: String,
    pub item_type: String,
    /// 这条文献的 PDF（1.2.0）：「PDF-12（23 页）」，pdf_* 工具用这个编号
    pub pdfs: Vec<String>,
    /// PDF 里的字命中的页：「PDF-12 第 5 页（印刷页 112）：……」
    pub pages: Vec<String>,
}
