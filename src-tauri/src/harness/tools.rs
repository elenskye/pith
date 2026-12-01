//! 工具，按插件分组（`decisions/0035`「插件」：1.1.0 先按插件分组，1.4.0 立格式和插件库）。
//!
//! - 基础：`calculate`（精确计算）、`ask_user`（问题卡）、`deliver`（交付卡，站主点「存进」才存）、`delegate`（派子代理）；
//! - 知识库：`kb_search`（按意思和词找段落）、`kb_read`（上下文、整章、目录、对照译文），只读；回答里写段落的编号 `[P123]`，
//!   程序换成 [1] 和页边注（`crate::kb::cite`）；
//! - 文献库：`library_search`、`library_item`（只读）；
//! - 联网：`web_search`（搜）、`web_fetch`（取回一页、存快照，每段一个编号 `[W12]`），1.1.0 第 4 期；1.3.0 第 2 期起取回和
//!   `web_find`（在一页里找字）交给 engine-web，文中的图给能看图的模型；
//! - PDF：engine-pdf 的 `pdf_*`（1.2.0 第 2 期，`crate::pdf::tools`）：说明和参数照引擎的清单，文件写文献库里的 `PDF-12`。
//!   页图（1.2.0 第 3 期）只给能看图的模型：`pdf_render`、`pdf_read` 的 images，`kb_search` 命中 PDF 的段落自动附那几页（最多 8 张，1.3.2 从 4 张放开）。
//! - 文件：engine-txt 的 `txt_info`、`txt_outline`、`txt_read`、`txt_find`（1.3.0 第 3 期，`crate::kb::files`）：读知识库里的本机文件
//!   （txt、Markdown、RTF、字幕），文件写 `FILE-3`（`kb_search`、`kb_read` 给的），说明和参数照引擎的清单。
//!
//! 只读的（计算、查知识库、查文献库、联网、子代理）一批里并行跑，最多 `Limits::parallel` 个一起；问题卡、交付卡按顺序。
//! 工具名用英文（各家接口都认），说明用中文。工具是 Rust 写的，只做程序该做的：给数、给条目，不规定回答怎么写（`0030`）。

use serde_json::{Value, json};

use super::{AskCard, Ctx, Delivery, Limits, Outcome, Step, calc, prompt};
use crate::gateway::images::Image;
use crate::gateway::{BAD_INPUT_KEY, Message, SystemBlock, Tokens, ToolSpec};
pub use crate::pdf::tools::Said;

/// 工具要碰的外面的东西（App 里是数据库和本机模型；测试里是假的）
pub trait Env: Send + Sync {
    fn library_search(&self, query: &str, limit: usize) -> Result<Vec<LibHit>, String>;
    fn library_item(&self, id: i64) -> Result<String, String>;
    /// 在这段对话勾的知识库里找（空的搜索词：列出有哪些材料）。`vision`：能看图的模型，命中 PDF 的段落附那几页的页图
    fn kb_search(&self, query: &str, limit: usize, vision: bool) -> Result<KbFound, String>;
    fn kb_read(&self, req: &KbRead) -> Result<String, String>;
    /// 子代理读整章：（章名, 带编号的全文）
    fn kb_chapter(&self, passage: i64) -> Result<(String, String), String>;
    /// 联网搜（写成给模型看的文字、几条）
    fn web_search(&self, query: &str, limit: usize) -> Result<(String, usize), String>;
    /// 取回一页（`from`：从这一块接着读）：给模型看的文字、网站、文中的图（`vision` 才给）
    fn web_fetch(&self, ask: &WebAsk) -> Result<WebRead, String>;
    /// 在一页里找字（1.3.0）：（给模型看的文字, 网站）
    fn web_find(&self, _url: &str, _query: &str, _under: Option<&str>, _max_hits: usize) -> Result<(String, String), String> {
        Err("这里用不了 web_find。".into())
    }
    /// 文献库里的 PDF（engine-pdf 的工具，1.2.0）：交回给模型看的文字和页图（`vision` 才给图）
    fn pdf(&self, name: &str, _input: &Value, _vision: bool) -> Result<Said, String> {
        Err(format!("这里用不了 {name}。"))
    }
    /// 知识库里的本机文件（engine-txt 的 `txt_*`，1.3.0）：交回给模型看的文字
    fn txt(&self, name: &str, _input: &Value) -> Result<String, String> {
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
}

impl ToolOut {
    fn ok(output: impl Into<String>, step: Step) -> ToolOut {
        ToolOut { output: output.into(), is_error: false, step: Some(step), ask: None, delivery: None, cost_usd: 0.0, tokens: Tokens::default(), sub_steps: Vec::new(), announced: false, images: Vec::new() }
    }

    pub fn error(output: impl Into<String>) -> ToolOut {
        ToolOut { output: output.into(), is_error: true, step: None, ask: None, delivery: None, cost_usd: 0.0, tokens: Tokens::default(), sub_steps: Vec::new(), announced: false, images: Vec::new() }
    }

    fn with_images(mut self, images: Vec<Image>) -> ToolOut {
        self.images = images;
        self
    }
}

pub struct Tool {
    pub plugin: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub schema: fn() -> Value,
    pub read_only: bool,
}

/// 全部工具（顺序固定：缓存的前缀里不能变）
pub static TOOLS: &[Tool] = &[
    Tool {
        plugin: "基础",
        name: "calculate",
        description: "精确计算一个算式（加减乘除、括号、百分数如 12%、整数次方 ^）。凡是要算的数都用它，不要心算。",
        schema: || json!({ "type": "object", "properties": { "expression": { "type": "string", "description": "算式，例如 (1234 - 1000) / 1000 * 100" } }, "required": ["expression"] }),
        read_only: true,
    },
    Tool {
        plugin: "基础",
        name: "ask_user",
        description: "给站主一张问题卡：一句问话和两到四个选项（站主也能自己写）。只在真要他拍板时用（几个方向选一个、缺关键信息）；问了这一回就停下等他。",
        schema: || json!({ "type": "object", "properties": { "question": { "type": "string" }, "options": { "type": "array", "items": { "type": "string" }, "maxItems": 4 } }, "required": ["question"] }),
        read_only: false,
    },
    Tool {
        plugin: "基础",
        name: "deliver",
        description: "把这一回值得留下的成果做成一张交付卡（整理好的回答、概念卡、清单、摘抄）。站主点「存进」才会种进知识库，你不能自己存。body 空着就存这一回的回答。",
        schema: || {
            json!({ "type": "object", "properties": {
                "kind": { "type": "string", "enum": ["answer", "note", "concept", "excerpt"], "description": "answer 存下的回答 / note 笔记 / concept 概念卡 / excerpt 摘抄" },
                "title": { "type": "string" },
                "summary": { "type": "string", "description": "一两句话说它是什么" },
                "body": { "type": "string" }
            }, "required": ["kind", "title", "summary"] })
        },
        read_only: false,
    },
    Tool {
        plugin: "基础",
        name: "delegate",
        description: "派一个子代理去做一件独立的事，它用强一档的模型、看不到这段对话，做完交回一份报告。适合：读整章、读很长的东西、写一段要深想的分析。task 写清楚要什么；要它读知识库里的一整章，chapter 写那一章里任意一段的编号（如 P123），程序把整章原文交给它；别的材料原文放 materials。可以一次派几个，并行做。",
        schema: || {
            json!({ "type": "object", "properties": {
                "kind": { "type": "string", "enum": ["read"], "description": "read：读、想、写报告" },
                "title": { "type": "string", "description": "几个字的标题，给站主看" },
                "task": { "type": "string" },
                "chapter": { "type": "string", "description": "要它读的整章：这一章里任意一段的编号，如 P123" },
                "materials": { "type": "string" }
            }, "required": ["kind", "title", "task"] })
        },
        read_only: true,
    },
    Tool {
        plugin: "知识库",
        name: "kb_search",
        description: "在站主的知识库里找段落（读过的书、摘抄、笔记、调查报告、存下的回答），按意思和词找，返回最相关的几段原文，每段前面是编号（如 [P123]）、出处（段落号、页码），书有译本时带对照。范围是这段对话勾的知识库，没勾就是全部。query 空着：列出有哪些材料。",
        schema: || json!({ "type": "object", "properties": { "query": { "type": "string", "description": "要找什么：一句话或几个词；书是英文的也可以用中文问" }, "limit": { "type": "integer", "minimum": 1, "maximum": 20 } }, "required": ["query"] }),
        read_only: true,
    },
    Tool {
        plugin: "知识库",
        name: "kb_read",
        description: "读知识库里的原文。passage 给一段的编号（如 P123）：scope=context 读它前后各 around 段（默认 2），scope=chapter 读它所在的整章（太长只给前一部分，整章交给 delegate）。material 给材料号（kb_search 结果里 [材料 12] 的数）：读这份材料的目录，短的直接给全文；再加 chapter（目录里的章号，如 I.iii）读那一章。translation=true 每段带上对照译文。",
        schema: || {
            json!({ "type": "object", "properties": {
                "passage": { "type": "string", "description": "段落编号，如 P123" },
                "scope": { "type": "string", "enum": ["context", "chapter"] },
                "around": { "type": "integer", "minimum": 1, "maximum": 8 },
                "material": { "type": "integer" },
                "chapter": { "type": "string" },
                "translation": { "type": "boolean" }
            } })
        },
        read_only: true,
    },
    Tool {
        plugin: "文献库",
        name: "library_search",
        description: "在站主的文献库里搜条目（标题、作者、标签、摘要、笔记、PDF 里的字）。返回条目号、第一作者、年份、标题、期刊或书名、PDF 的编号（如 PDF-12），PDF 里的字命中时列出是哪一页和那一页里的一句。",
        schema: || json!({ "type": "object", "properties": { "query": { "type": "string", "description": "搜索词；英文文献用英文词" }, "limit": { "type": "integer", "minimum": 1, "maximum": 20 } }, "required": ["query"] }),
        read_only: true,
    },
    Tool {
        plugin: "文献库",
        name: "library_item",
        description: "看文献库里一个条目的详情（作者、日期、出处、DOI、摘要、标签、附件和笔记的数目）。id 是 library_search 给的条目号。",
        schema: || json!({ "type": "object", "properties": { "id": { "type": "integer" } }, "required": ["id"] }),
        read_only: true,
    },
    Tool {
        plugin: "联网",
        name: "web_search",
        description: "在网上搜（需要最新的、知识库和文献库里没有的事实时用）。返回几条结果的标题、网址和摘要；摘要不能当原文引用，要用哪一条就用 web_fetch 取回。",
        schema: || json!({ "type": "object", "properties": { "query": { "type": "string", "description": "搜索词；查外文资料用外文" }, "limit": { "type": "integer", "minimum": 1, "maximum": 20 } }, "required": ["query"] }),
        read_only: true,
    },
    Tool {
        plugin: "联网",
        name: "web_fetch",
        description: "取回一个网页（或 PDF）的原文，存一份快照，每段前面是编号（如 [W12]），引用时写编号。只读这段对话里出现过的网址（站主给的、web_search 搜到的、读过的网页里的），不要自己拼网址；网站的 robots.txt 不让读的不读。要开 JavaScript 才有正文的页会在本机渲染；文章分了几页会接着抓、合成一篇（写着第几页）；本机没取到会改用别的办法取。太长的分几次读：from 写上次结尾给的编号。15 分钟内读过的网页不重抓，要最新的加 fresh。图片写成〔图：说明〕，能看图时附在结果里。",
        schema: || json!({ "type": "object", "properties": {
            "url": { "type": "string" },
            "from": { "type": "string", "description": "接着读：从这一段起，如 W123" },
            "fresh": { "type": "boolean", "description": "不用 15 分钟内读过的那一份，重抓" },
            "render": { "type": "boolean", "description": "先用 WebKit 渲染再读（内容要开 JavaScript 才出来、读到的只有菜单时用）" }
        }, "required": ["url"] }),
        read_only: true,
    },
    Tool {
        plugin: "联网",
        name: "web_find",
        description: "在一个网页里找一个词或一句话，交回每处的位置（〈小标题〉第几段）、编号 [W12] 和前后文。比的是归一化后的文字：简繁、全角半角、大小写、弯直引号都不影响；整句找不到时按词找，并标「按词」。网址的规矩和 web_fetch 一样（没取回过会先取回）。要读命中处前后的原文：web_fetch 同一个网址、from 写那一段的编号。",
        schema: || json!({ "type": "object", "properties": {
            "url": { "type": "string" },
            "query": { "type": "string", "description": "要找的词或一句话" },
            "under": { "type": "string", "description": "只在这个小标题下面找（可以只写最后一级）" },
            "max_hits": { "type": "integer", "minimum": 1, "maximum": 50, "description": "最多列几处，默认 20" }
        }, "required": ["url", "query"] }),
        read_only: true,
    },
    // PDF：说明和参数从 engine-pdf 的清单来（`specs` 里换上），这里的 description 空着
    Tool { plugin: "PDF", name: "pdf_info", description: "", schema: || crate::pdf::tools::params("pdf_info", true), read_only: true },
    Tool { plugin: "PDF", name: "pdf_read", description: "", schema: || crate::pdf::tools::params("pdf_read", true), read_only: true },
    // 页图：只给能看图的模型（`Toolbox::specs_for`）
    Tool { plugin: "PDF", name: "pdf_render", description: "", schema: || crate::pdf::tools::params("pdf_render", true), read_only: true },
    Tool { plugin: "PDF", name: "pdf_find", description: "", schema: || crate::pdf::tools::params("pdf_find", true), read_only: true },
    // 本机识别几页（1.3.0 第 5 期）：engine-pdf v1.0.1 的结果提示「文字层不全」时用它，免费
    Tool { plugin: "PDF", name: "pdf_ocr", description: "", schema: || crate::pdf::tools::params("pdf_ocr", true), read_only: true },
    Tool { plugin: "PDF", name: "pdf_outline", description: "", schema: || crate::pdf::tools::params("pdf_outline", true), read_only: true },
    Tool { plugin: "PDF", name: "pdf_annotations", description: "", schema: || crate::pdf::tools::params("pdf_annotations", true), read_only: true },
    Tool { plugin: "PDF", name: "pdf_mathpix_quote", description: "", schema: || crate::pdf::tools::params("pdf_mathpix_quote", true), read_only: true },
    // 花钱：按顺序跑，子代理不给
    Tool { plugin: "PDF", name: "pdf_mathpix", description: "", schema: || crate::pdf::tools::params("pdf_mathpix", true), read_only: false },
    // 文件（1.3.0）：engine-txt 的 txt_*，读知识库里的本机文件（FILE-3）；说明和参数从引擎的清单来
    Tool { plugin: "文件", name: "txt_info", description: "", schema: || crate::kb::files::tool_params("txt_info"), read_only: true },
    Tool { plugin: "文件", name: "txt_outline", description: "", schema: || crate::kb::files::tool_params("txt_outline"), read_only: true },
    Tool { plugin: "文件", name: "txt_read", description: "", schema: || crate::kb::files::tool_params("txt_read"), read_only: true },
    Tool { plugin: "文件", name: "txt_find", description: "", schema: || crate::kb::files::tool_params("txt_find"), read_only: true },
];

/// 一次对话能用的工具（子代理用的是去掉问题卡、交付卡、再派的一份）
pub struct Toolbox {
    names: Vec<&'static str>,
}

impl Toolbox {
    pub fn main() -> Toolbox {
        Toolbox { names: TOOLS.iter().map(|t| t.name).collect() }
    }

    pub fn subagent() -> Toolbox {
        Toolbox { names: TOOLS.iter().filter(|t| t.read_only && t.name != "delegate").map(|t| t.name).collect() }
    }

    pub fn tools(&self) -> impl Iterator<Item = &'static Tool> + '_ {
        TOOLS.iter().filter(|t| self.names.contains(&t.name))
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.specs_for(true)
    }

    /// 给这个模型的工具：看不了图的没有 `pdf_render`，`pdf_read` 只给字
    pub fn specs_for(&self, vision: bool) -> Vec<ToolSpec> {
        self.tools()
            .filter(|t| vision || t.name != "pdf_render")
            .map(|t| {
                let (description, input_schema) = match t.plugin {
                    "PDF" => (crate::pdf::tools::description(t.name, vision), crate::pdf::tools::params(t.name, vision)),
                    "文件" => (crate::kb::files::tool_spec(t.name).map(|s| s.description).unwrap_or_default(), (t.schema)()),
                    _ => (t.description.into(), (t.schema)()),
                };
                ToolSpec { name: t.name.into(), description, input_schema }
            })
            .collect()
    }

    /// 查、读、算这类（只读的）工具：跟着它写的文字是过程话
    pub fn gathers(&self, name: &str) -> bool {
        TOOLS.iter().any(|t| t.name == name && t.read_only)
    }

    fn get(&self, name: &str) -> Option<&'static Tool> {
        self.tools().find(|t| t.name == name)
    }

    /// 一批调用：只读的并行（每次最多 `parallel` 个），别的按顺序；结果按原来的顺序
    pub fn run_all(&self, ctx: &Ctx, calls: &[(String, String, Value)], out: &mut Outcome) -> Vec<ToolOut> {
        let mut results: Vec<Option<ToolOut>> = (0..calls.len()).map(|_| None).collect();
        // （第几个调用, 子代理的序号：这一回里第几个子代理）
        let mut parallel: Vec<(usize, usize)> = Vec::new();
        for (i, (_, name, input)) in calls.iter().enumerate() {
            match self.get(name) {
                Some(t) if t.read_only => {
                    if name == "delegate" {
                        if out.subagents >= ctx.limits.subagents {
                            results[i] = Some(ToolOut::error(format!("这一回已经派了 {} 个子代理，到上限了。用已经有的结果回答。", ctx.limits.subagents)));
                            continue;
                        }
                        out.subagents += 1;
                    }
                    parallel.push((i, out.subagents));
                }
                Some(_) => results[i] = Some(self.run_one(ctx, name, input, out.subagents)),
                None => results[i] = Some(ToolOut::error(format!("没有叫 {name} 的工具。"))),
            }
        }
        for chunk in parallel.chunks(ctx.limits.parallel.max(1)) {
            let done: Vec<(usize, ToolOut)> = std::thread::scope(|s| {
                let handles: Vec<_> = chunk.iter().map(|&(i, seq)| (i, s.spawn(move || self.run_one(ctx, &calls[i].1, &calls[i].2, seq)))).collect();
                handles.into_iter().map(|(i, h)| (i, h.join().unwrap_or_else(|_| ToolOut::error("工具出了内部错误。")))).collect()
            });
            for (i, r) in done {
                results[i] = Some(r);
            }
        }
        results.into_iter().map(|r| r.unwrap_or_else(|| ToolOut::error("工具没有执行。"))).collect()
    }

    fn run_one(&self, ctx: &Ctx, name: &str, input: &Value, seq: usize) -> ToolOut {
        if let Some(raw) = input.get(BAD_INPUT_KEY) {
            return ToolOut::error(format!("参数不是完整的 JSON（可能被截断）：{}。重新调用一次。", raw.as_str().unwrap_or("")));
        }
        let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        match name {
            "calculate" => {
                let e = s("expression");
                match calc::eval(&e) {
                    Ok(v) => ToolOut::ok(format!("{e} = {v}"), Step::new("compute", format!("算了 {} = {v}", short(&e, 40)))),
                    Err(why) => ToolOut::error(format!("算不了：{why}")),
                }
            }
            "ask_user" => {
                let question = s("question");
                if question.is_empty() {
                    return ToolOut::error("问题卡要有一句问话。");
                }
                let options: Vec<String> = input.get("options").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).take(4).collect();
                let mut r = ToolOut::ok("问题卡已经给站主了。这一回到此为止，等他回答。", Step::new("ask", "问你一句"));
                r.ask = Some(AskCard { question, options });
                r
            }
            "deliver" => {
                let (title, summary) = (s("title"), s("summary"));
                if title.is_empty() {
                    return ToolOut::error("交付卡要有标题。");
                }
                let kind = match s("kind").as_str() {
                    k @ ("answer" | "note" | "concept" | "excerpt") => k.to_string(),
                    _ => "answer".into(),
                };
                let mut r = ToolOut::ok("交付卡已经放在回答下面了。站主点「存进」才会种进知识库。", Step::new("save", format!("做了一张交付卡：{}", short(&title, 24))));
                r.delivery = Some(Delivery { kind, title, desc: summary, body: input.get("body").and_then(Value::as_str).unwrap_or("").to_string() });
                r
            }
            "library_search" => {
                let q = s("query");
                let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(8).clamp(1, 20) as usize;
                match ctx.env.library_search(&q, limit) {
                    Ok(hits) => ToolOut::ok(format_hits(&q, &hits), Step::new("lib", if q.is_empty() { format!("翻了翻文献库：{} 条", hits.len()) } else { format!("在文献库里找「{}」：{} 条", short(&q, 20), hits.len()) })),
                    Err(e) => ToolOut::error(format!("文献库查不了：{e}")),
                }
            }
            "library_item" => match input.get("id").and_then(Value::as_i64) {
                Some(id) => match ctx.env.library_item(id) {
                    Ok(text) => ToolOut::ok(text, Step::new("lib", format!("看了条目 {id}"))),
                    Err(e) => ToolOut::error(e),
                },
                None => ToolOut::error("要给条目号 id（library_search 给的）。"),
            },
            "kb_search" => {
                let q = s("query");
                let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(8).clamp(1, 20) as usize;
                match ctx.env.kb_search(&q, limit, ctx.model.spec().vision()) {
                    Ok(f) => {
                        let mut text = if q.is_empty() { "看了看知识库里有什么".to_string() } else { format!("在知识库里找「{}」：{} 段", short(&q, 20), f.hits) };
                        if !f.images.is_empty() {
                            text.push_str(&format!("，看了 {} 张图", f.images.len()));
                        }
                        ToolOut::ok(f.text, Step::new("search", text)).with_images(f.images)
                    }
                    Err(e) => ToolOut::error(format!("知识库查不了：{e}")),
                }
            }
            "kb_read" => {
                let req = KbRead {
                    passage: input.get("passage").and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string()))).and_then(|h| crate::kb::read::handle(&h)),
                    material: input.get("material").and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches("材料").trim().parse().ok()))),
                    chapter: input.get("chapter").and_then(Value::as_str).map(str::to_string),
                    scope: if s("scope") == "chapter" { "chapter".into() } else { "context".into() },
                    around: input.get("around").and_then(Value::as_i64).unwrap_or(2),
                    translation: input.get("translation").and_then(Value::as_bool).unwrap_or(false),
                };
                let what = match (&req.passage, &req.material, req.scope.as_str()) {
                    (Some(p), _, "chapter") => format!("读了 P{p} 所在的整章"),
                    (Some(p), ..) => format!("读了 P{p} 的上下文"),
                    (None, Some(_), _) if req.chapter.is_some() => format!("读了「{}」一章", short(req.chapter.as_deref().unwrap_or(""), 16)),
                    (None, Some(m), _) => format!("翻了翻材料 {m} 的目录"),
                    _ => "读原文".into(),
                };
                match ctx.env.kb_read(&req) {
                    Ok(text) => ToolOut::ok(text, Step::new("read", what)),
                    Err(e) => ToolOut::error(e),
                }
            }
            "web_search" => {
                let q = s("query");
                let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(6).clamp(1, 20) as usize;
                match ctx.env.web_search(&q, limit) {
                    Ok((text, n)) => ToolOut::ok(text, Step::new("web", format!("在网上搜「{}」：{n} 条", short(&q, 20)))),
                    Err(e) => ToolOut::error(format!("搜不了：{e}")),
                }
            }
            n if n.starts_with("pdf_") => {
                let file = s("file");
                let pages = pdf_pages(input);
                let (kind, what) = match n {
                    "pdf_read" => ("read", format!("读了 {file}{pages}")),
                    "pdf_render" => ("read", format!("看了 {file}{pages}的页图")),
                    "pdf_find" => ("search", format!("在 {file} 里找「{}」", short(&s("query"), 20))),
                    "pdf_mathpix" => ("read", format!("用 Mathpix 识别了 {file}{pages}")),
                    "pdf_ocr" => ("read", format!("在本机识别了 {file}{pages}")),
                    "pdf_mathpix_quote" => ("lib", format!("问了 {file}{pages} 用 Mathpix 要多少钱")),
                    "pdf_outline" => ("lib", format!("看了 {file} 的目录")),
                    "pdf_annotations" => ("lib", format!("看了 {file}{pages} 上的标注")),
                    _ => ("lib", format!("看了 {file} 的页数和信息")),
                };
                match ctx.env.pdf(n, input, ctx.model.spec().vision()) {
                    Ok(said) => ToolOut::ok(said.text, Step::new(kind, what)).with_images(said.images),
                    Err(e) => ToolOut::error(e),
                }
            }
            n if n.starts_with("txt_") => {
                let file = s("file");
                let (kind, what) = match n {
                    "txt_read" => ("read", format!("读了 {file}{}", txt_range(input))),
                    "txt_find" => ("search", format!("在 {file} 里找「{}」", short(&s("query"), 20))),
                    "txt_outline" => ("lib", format!("看了 {file} 的目录")),
                    _ => ("lib", format!("看了 {file} 的格式和信息")),
                };
                match ctx.env.txt(n, input) {
                    Ok(text) => ToolOut::ok(text, Step::new(kind, what)),
                    Err(e) => ToolOut::error(e),
                }
            }
            "web_fetch" => {
                let from = input.get("from").and_then(Value::as_str).and_then(|h| h.trim().trim_start_matches(['W', 'w']).parse().ok());
                let flag = |k: &str| input.get(k).and_then(Value::as_bool).unwrap_or(false);
                let ask = WebAsk { url: s("url"), from, fresh: flag("fresh"), render: flag("render"), vision: ctx.model.spec().vision() };
                match ctx.env.web_fetch(&ask) {
                    Ok(r) => ToolOut::ok(r.text, Step::new("web", if from.is_some() { format!("接着读 {} 的网页", r.site) } else { format!("取回了 {} 的网页", r.site) })).with_images(r.images),
                    Err(e) => ToolOut::error(format!("这个网页没取到：{e}")),
                }
            }
            "web_find" => {
                let q = s("query");
                let under = input.get("under").and_then(Value::as_str);
                let max = input.get("max_hits").and_then(Value::as_u64).unwrap_or(20).clamp(1, 50) as usize;
                match ctx.env.web_find(&s("url"), &q, under, max) {
                    Ok((text, site)) => ToolOut::ok(text, Step::new("search", format!("在 {site} 的网页里找「{}」", short(&q, 20)))),
                    Err(e) => ToolOut::error(format!("没找成：{e}")),
                }
            }
            "delegate" => {
                let mut materials = s("materials");
                let chapter = input.get("chapter").and_then(Value::as_str).and_then(crate::kb::read::handle);
                let mut title = s("title");
                if let Some(p) = chapter {
                    match ctx.env.kb_chapter(p) {
                        Ok((name, text)) => {
                            if title.is_empty() {
                                title = name;
                            }
                            materials = if materials.is_empty() { text } else { format!("{text}\n\n{materials}") };
                        }
                        Err(e) => return ToolOut::error(format!("整章拿不到：{e}")),
                    }
                }
                delegate(ctx, &title, &s("task"), &materials, seq)
            }
            other => ToolOut::error(format!("没有叫 {other} 的工具。")),
        }
    }
}

fn short(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s }
}

fn format_hits(q: &str, hits: &[LibHit]) -> String {
    if hits.is_empty() {
        return format!("文献库里没有找到和「{q}」有关的条目。");
    }
    let mut out = format!("文献库里和「{q}」有关的 {} 条：\n", hits.len());
    for h in hits {
        let year = h.year.map(|y| format!("（{y}）")).unwrap_or_default();
        let by = if h.creator.is_empty() { String::new() } else { format!("{} ", h.creator) };
        let container = if h.container.is_empty() { String::new() } else { format!(" · {}", h.container) };
        out.push_str(&format!("[条目 {}] {by}{year}《{}》{container} · {}\n", h.id, h.title, h.item_type));
        if !h.pdfs.is_empty() {
            out.push_str(&format!("   {}\n", h.pdfs.join("；")));
        }
        for p in &h.pages {
            out.push_str(&format!("   {p}\n"));
        }
    }
    if hits.iter().any(|h| !h.pages.is_empty()) {
        out.push_str("（PDF 里的字是后台读出来的，扫描页是本机识别的。要读那几页用 pdf_read。）\n");
    }
    out
}

/// 步骤里写的范围（txt_read）：「第 120–135 行」「「第3回」」「00:12:00 起」
fn txt_range(input: &Value) -> String {
    let g = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    if let Some(l) = g("lines") {
        format!(" 第 {l} 行")
    } else if let Some(x) = g("section") {
        format!("「{}」", short(x, 16))
    } else if let Some(t) = g("time") {
        format!(" {t}")
    } else if let Some(c) = g("cues") {
        format!(" 第 {c} 条字幕")
    } else if let Some(p) = g("pages") {
        format!(" 第 {p} 页")
    } else {
        String::new()
    }
}

/// 步骤里写的页：「第 3–5 页」
fn pdf_pages(input: &Value) -> String {
    let pages: Vec<i64> = match input.get("pages").or_else(|| input.get("page")) {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_i64).collect(),
        Some(v) => v.as_i64().into_iter().collect(),
        None => Vec::new(),
    };
    match (pages.iter().min(), pages.iter().max()) {
        (Some(a), Some(b)) if a == b => format!(" 第 {a} 页"),
        (Some(a), Some(b)) => format!(" 第 {a}–{b} 页"),
        _ => String::new(),
    }
}

/// 子代理交回的报告最多这么长（太长的截断，主对话的上下文不被撑爆）
pub const REPORT_CHARS: usize = 8000;

/// 派一个子代理：强一档的模型、看不到主对话、只带只读的工具；它的步骤收在派它的这一格下面，花的钱算进这一回
fn delegate(ctx: &Ctx, title: &str, task: &str, materials: &str, seq: usize) -> ToolOut {
    if task.is_empty() {
        return ToolOut::error("要写清楚 task：让子代理做什么。");
    }
    let title = if title.is_empty() { short(task, 16) } else { title.to_string() };
    let id = format!("s{seq}");
    let (model, effort) = ctx.strong.unwrap_or((ctx.model, ctx.effort));
    let parent = ctx.sink;
    // 先露出这一格，它的步骤接在下面
    let announce = Step::new("bg", format!("请{}读：{}", model.spec().label, short(&title, 20)));
    parent(super::Event::Step(announce.clone()));
    let sub_id = id.clone();
    let sink = move |e: super::Event| {
        if let super::Event::Step(mut s) = e {
            s.sub = Some(sub_id.clone());
            parent(super::Event::Step(s));
        }
    };
    let sub = Ctx {
        model,
        effort,
        strong: None,
        meter: ctx.meter,
        conversation: ctx.conversation,
        env: ctx.env,
        cancel: ctx.cancel,
        sink: &sink,
        limits: Limits { rounds: ctx.limits.sub_rounds, ..ctx.limits },
    };
    let system: Vec<SystemBlock> = prompt::subagent_system();
    let mut ask = format!("任务：{task}");
    if !materials.is_empty() {
        ask.push_str(&format!("\n\n材料：\n{materials}"));
    }
    let o = super::run(&sub, &system, &Toolbox::subagent(), vec![Message::user(ask)], "chat_subagent");
    let mut report = o.text.trim().to_string();
    if report.chars().count() > REPORT_CHARS {
        report = format!("{}……（报告太长，后面截掉了）", report.chars().take(REPORT_CHARS).collect::<String>());
    }
    let failed = report.is_empty();
    let note = o.note.clone().unwrap_or_default();
    let output = if failed { format!("子代理「{title}」没有交回报告。{note}") } else { format!("子代理「{title}」交回的报告：\n\n{report}") };
    let mut r = ToolOut::ok(output, announce);
    r.announced = true;
    r.is_error = failed;
    r.cost_usd = o.cost_usd;
    r.tokens = o.tokens;
    r.sub_steps = o.steps.into_iter().map(|mut s| {
        s.sub = Some(id.clone());
        s
    }).collect();
    r
}
