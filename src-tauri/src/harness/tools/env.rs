//! 工具要碰的外面的东西：`Env`（App 里是数据库和本机模型，`chat::env`；测试里是假的），和几个工具的参数、结果。

use serde_json::Value;

use super::Said;
use crate::harness::AskCard;
use crate::harness::ask::{Gate, Reply};
use crate::harness::perms;
use crate::gateway::images::Image;

/// 工具要碰的外面的东西（App 里是数据库和本机模型；测试里是假的）
pub trait Env: Send + Sync {
    fn library_search(&self, query: &str, limit: usize) -> Result<Vec<LibHit>, String>;
    fn library_item(&self, id: i64) -> Result<String, String>;
    /// 在原文层里找（空的搜索词：列出有哪些材料）。`vision`：能看图的模型，命中 PDF 的段落附那几页的页图
    fn kb_search(&self, query: &str, limit: usize, vision: bool) -> Result<KbFound, String>;
    fn kb_read(&self, req: &KbRead) -> Result<String, String>;
    /// 联网搜索（普通网页或学术论文）：存快照、带 `[W..]` 编号，结果网址记进 `SeenUrls`
    fn web_search(&self, _ask: &WebSearchAsk) -> Result<WebSearchOut, String> {
        Err("这里用不了 web_search。".into())
    }
    /// 取回一页（`from`：从这一块接着读）：给模型看的文字、网站、文中的图（`vision` 才给）
    fn web_fetch(&self, ask: &WebAsk) -> Result<WebRead, String>;
    /// 在一页里找字（1.3.0）：（给模型看的文字, 网站）
    fn web_find(&self, _url: &str, _query: &str, _under: Option<&str>, _max_hits: usize) -> Result<(String, String), String> {
        Err("这里用不了 web_find。".into())
    }
    /// 引擎工具（2.0.0 起走 `engine` 命令）：交回给模型看的文字和页图（`vision` 才给图）
    fn engine(&self, name: &str, _input: &Value, _vision: bool) -> Result<Said, String> {
        Err(format!("这里用不了 {name}。"))
    }
    /// 起项目（2.0.0 第 2 期，`crate::project::init`）：交回给模型看的一句；这段对话从此属于这个项目
    fn project_init(&self, _req: &crate::project::init::Request) -> Result<String, String> {
        Err("这里起不了项目。".into())
    }
    /// ASK 卡的闸门（2.0.0 第 5 期，`super::ask`）：等站主回答，等的时候不发请求
    fn ask(&self, _gate: &Gate) -> Reply {
        Reply::Unavailable(format!("这里问不了站主：{}", crate::harness::ask::ON_YOUR_OWN))
    }
    /// 技能的全文（`load_skill`）：默认只认自带插件的
    fn skill(&self, name: &str) -> Result<String, String> {
        let all = crate::plugins::builtin_skills();
        all.iter().find(|s| s.name == name.trim()).map(crate::plugins::render).ok_or_else(|| format!("没有叫 {} 的技能。名录里有：{}", name.trim(), all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("、")))
    }
    /// 项目里的工具（2.0.0 第 3 期起，`crate::project`）：读、列、找、搜、交出去、接回来。交回给模型看的文字和回答下面的卡
    /// `vision`：这个模型能不能看图（`read_notebook` 的图）
    fn project(
        &self,
        _name: &str,
        _input: &Value,
        _vision: bool,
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
    /// 排版插件工具（`format_spec`、`format_plan`、`format_apply`）
    fn format_tool(&self, name: &str, _input: &Value) -> Result<String, String> {
        Err(format!("这里用不了 {name}。"))
    }
}

/// 知识库检索的结果（已经写成给模型看的文字）
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KbFound {
    pub text: String,
    pub hits: usize,
    /// 按意思找的（不是只按词）
    pub semantic: bool,
    /// 命中 PDF 的段落那几页的页图（能看图的模型才有，最多 8 张）
    pub images: Vec<Image>,
    /// 命中的段落出自文献库 PDF 的哪几页（附件, 物理页码），按相关度
    pub pages: Vec<(i64, i64)>,
    /// 命中的段落后面的图、命中的图片材料那张（1.3.0 第 4 期），按相关度
    pub pictures: Vec<crate::kb::images::Picture>,
}

/// `web_search` 的参数和交回
pub use crate::web::search::{Kind as WebSearchKind, SearchArgs as WebSearchAsk, SearchOut as WebSearchOut};

/// `web_fetch` 的参数
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WebAsk {
    pub url: String,
    /// 接着读：从这一块起（`W123`）
    pub from: Option<i64>,
    /// 不用缓存、重抓
    pub fresh: bool,
    /// 先用 WebKit 渲染（脚本页）
    pub render: bool,
    /// 能看图的模型：附上读到的那几段旁边的图
    pub vision: bool,
}

/// `web_fetch` 交回的
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WebRead {
    pub text: String,
    pub site: String,
    pub images: Vec<Image>,
}

/// `kb_read` 的参数（和知识库那边是同一个）
pub use crate::kb::read::Req as KbRead;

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
