//! 对话里模型读文献库 PDF 的工具（1.2.0 第 2 期，`decisions/0042`）：直接用 engine-pdf 的（总仓库 `decisions/0010`），
//! 工具名、参数、结果的写法都是引擎的；Pith 只按工具名覆盖说明和默认值、关掉不给的，管权限、密钥、钱。
//!
//! - 给的：`pdf_info`、`pdf_read`、`pdf_render`、`pdf_find`、`pdf_outline`、`pdf_annotations`、`pdf_mathpix_quote`、`pdf_mathpix`、
//!   `pdf_ocr`（1.3.0 第 5 期：engine-pdf v1.0.1 的结果在「文字层只有几行、页图上还有大段字」的页后面提示用它，本机识别、免费）；
//!   改文件的都不给。扫描页在本机识别成字。
//! - **页图**（1.2.0 第 3 期，站主 2026-11-29 定）：只给能看图的模型（Claude、GPT、Gemini）。`pdf_render` 看一页，
//!   `pdf_read` 加 `images` 才附图、一次最多 `MAX_IMAGES` 张；看不了图的模型（DeepSeek）没有 `pdf_render`，`pdf_read` 只给字。
//!   图存成文件（`gateway::images`），对话里只记 SHA-256。
//! - **文件**：模型写 `PDF-12`（12 是附件号，`library_search`、`library_item` 给的）；只放行文献库里不在回收站、文件在的 PDF。
//!   1.3.0 第 5 期：种进知识库的本机 PDF 写 `FILE-3`（`kb_files.id`，`kb_search` 给的），放行它存进来的那一份；
//!   内部按负数传（`parse_file_id("FILE-3")` 是 -3，`library_pdf` 认）。
//! - **钱**：Mathpix 先查 Pith 的月上限；引擎说要问站主（一次超过 $0.5、或 24 小时合计超过 $5）时这一期不在对话里问，
//!   直接不调，告诉模型为什么。账记在引擎的共用账本，Pith 的用量从那里读（`agent::usage::Ledger`）。

use std::path::PathBuf;
use std::sync::LazyLock;

use engine_pdf::mathpix::{self as mx, Options};
use engine_pdf::Cancel;
use engine_pdf::tools::{self as kit, Approve, Ctx, Files, Keys, Override, Overrides, Prices, Quote, ToolError, ToolSpec, Toolkit};
use serde_json::{Map, Value, json};
use zeroize::Zeroizing;

use crate::research::meter::Meter;

/// 给模型的（顺序固定：缓存的前缀里不能变）
pub const NAMES: [&str; 9] = ["pdf_info", "pdf_read", "pdf_render", "pdf_find", "pdf_outline", "pdf_annotations", "pdf_mathpix_quote", "pdf_mathpix", "pdf_ocr"];
/// `pdf_read` 一次最多附几张页图
/// 一次最多附几张页图（1.3.2 从 4 张放开到 8 张，`decisions/0048`）
pub const MAX_IMAGES: u64 = 8;
/// 页图最长边（Claude 建议的上限）
const MAX_SIDE: u64 = 1568;

const FILE_NOTE: &str = "file 写文献库里 PDF 的编号，如 PDF-12（library_search、library_item 给的）；知识库里的本机 PDF 写 FILE-3（kb_search 给的）。";

/// 文件标识：`PDF-12`
pub fn file_id(attachment_id: i64) -> String {
    format!("PDF-{attachment_id}")
}

/// `PDF-12` → 12；`FILE-3`（知识库里的本机 PDF）→ -3
pub fn parse_file_id(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Some(f) = s.strip_prefix("FILE-").or_else(|| s.strip_prefix("file-")) {
        return f.trim().parse::<i64>().ok().filter(|n| *n > 0).map(|n| -n);
    }
    let s = s.strip_prefix("PDF-").or_else(|| s.strip_prefix("pdf-")).unwrap_or(s);
    s.trim().parse().ok().filter(|n| *n > 0)
}

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

/// 按工具名的覆盖：说明里加上怎么写 file；`pdf_read` 不附页图、扫描页在本机识别
fn overrides() -> Overrides {
    let base = kit::toolkit().manifest();
    let mut o = Overrides::new();
    for spec in base {
        let name = spec.name.as_str();
        if !NAMES.contains(&name) {
            o.insert(name.into(), Override { disabled: true, ..Default::default() });
            continue;
        }
        let mut desc = format!("{} {FILE_NOTE}", spec.description);
        let mut change = Override::default();
        if name == "pdf_read" {
            desc = format!("按原文件物理页读取文字（扫描页在本机识别成字）。要看图、表、公式、扫描页原来的样子：images=true 附页图（一次最多 {MAX_IMAGES} 张），或用 pdf_render 看一页。要精确找一句话用 pdf_find。{FILE_NOTE}");
            change.defaults = Some(obj(json!({ "images": false, "max_images": MAX_IMAGES, "ocr": true, "format": "jpeg", "max_side": MAX_SIDE })));
            change.limits = Some(obj(json!({ "max_images": { "maximum": MAX_IMAGES }, "max_side": { "maximum": MAX_SIDE } })));
        }
        if name == "pdf_render" {
            desc = format!("看一页 PDF 原来的样子（页图）：图表、公式、版面、扫描页。page 是物理页码（kb_search、library_search 给的「物理第 N 页」）。{FILE_NOTE}");
            change.defaults = Some(obj(json!({ "format": "jpeg", "max_side": MAX_SIDE })));
            change.limits = Some(obj(json!({ "max_side": { "maximum": MAX_SIDE } })));
        }
        change.description = Some(desc);
        o.insert(name.into(), change);
    }
    o
}

fn build(options: Options) -> Toolkit<Options> {
    kit::toolkit_with_mathpix(options).with_overrides(&overrides()).expect("PDF 工具的覆盖和清单对不上")
}

/// 只为了给模型看清单（说明和参数）：用默认选项造一份
static MANIFEST: LazyLock<Toolkit<Options>> = LazyLock::new(|| build(Options::default()));

pub fn spec(name: &str) -> Option<&'static ToolSpec> {
    MANIFEST.manifest().iter().find(|s| s.name == name)
}

/// 给模型看的说明：看不了图的模型，`pdf_read` 说只给字
pub fn description(name: &str, vision: bool) -> String {
    if name == "pdf_read" && !vision {
        return format!("按原文件物理页读取文字（扫描页在本机识别成字；这个模型看不了图，不附页图）。要精确找一句话用 pdf_find。{FILE_NOTE}");
    }
    spec(name).map(|s| s.description.clone()).unwrap_or_default()
}

/// 参数：看不了图的模型，`pdf_read` 去掉和图有关的几项
pub fn params(name: &str, vision: bool) -> Value {
    let mut p = spec(name).map(|s| s.params.clone()).unwrap_or_else(|| json!({ "type": "object" }));
    if name == "pdf_read" && !vision
        && let Some(props) = p.get_mut("properties").and_then(Value::as_object_mut)
    {
        for k in ["images", "max_images", "format", "max_side"] {
            props.remove(k);
        }
    }
    p
}

/// 一次工具调用交回的：给模型看的文字、页图
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub text: String,
    pub images: Vec<crate::gateway::images::Image>,
}

/// 一段对话里的 PDF 工具
pub struct PdfTools<'a> {
    kit: Toolkit<Options>,
    /// `PDF-12` → 文件在哪（权限在这里查）
    resolve: Box<dyn Fn(i64) -> Result<PathBuf, String> + Send + Sync + 'a>,
    /// Mathpix 的 `app_id:app_key`（没填就是 None）。只在真要识别时才读（正式版第一次读钥匙串会问）
    mathpix: Box<dyn Fn() -> Option<String> + Send + Sync + 'a>,
    /// 月上限（模拟模式不查）
    meter: Option<Meter>,
    /// 页图存在哪（`数据目录/chat-images/`）
    images: PathBuf,
}

impl<'a> PdfTools<'a> {
    pub fn new(options: Options, resolve: Box<dyn Fn(i64) -> Result<PathBuf, String> + Send + Sync + 'a>, mathpix: Box<dyn Fn() -> Option<String> + Send + Sync + 'a>, meter: Option<Meter>, images: PathBuf) -> PdfTools<'a> {
        PdfTools { kit: build(options), resolve, mathpix, meter, images }
    }

    /// 调一个工具，交回给模型看的文字和页图。`vision`：这个模型能不能看图（不能就不给页图）
    pub fn call(&self, name: &str, input: &Value, vision: bool) -> Result<Said, String> {
        if !NAMES.contains(&name) {
            return Err(format!("没有叫 {name} 的工具。"));
        }
        if name == "pdf_render" && !vision {
            return Err("这个模型看不了图，没有 pdf_render。用 pdf_read 读字。".into());
        }
        let mut input = input.clone();
        if name == "pdf_read" && !vision && let Some(o) = input.as_object_mut() {
            o.insert("images".into(), json!(false));
            o.insert("max_images".into(), json!(0));
        }
        let input = &input;
        let files = LibFiles { resolve: &*self.resolve };
        let pair = if name == "pdf_mathpix" { (self.mathpix)() } else { None };
        let keys = MathpixKeys(pair.as_deref());
        let cancel = Cancel::new();
        let prices = Prices::default();
        let progress = |_| {};
        let ctx = Ctx { cancel: &cancel, keys: &keys, files: &files, approve: &Never, prices: &prices, progress: &progress };
        let prepared = self.kit.prepare(name, input, &ctx).map_err(|e| said(&e))?;
        if let Some(q) = prepared.quote() {
            if name == "pdf_mathpix" && pair.is_none() {
                return Err("没填 Mathpix 的密钥（设置 › API 接口）。扫描页已经在本机识别过了，先用 pdf_read 读字。".into());
            }
            if let Some(m) = &self.meter
                && q.usd > 0.0
            {
                m.check(q.usd, "Mathpix 识别这几页").map_err(|e| e.message)?;
            }
        }
        if prepared.needs_confirm() {
            let why = prepared.why().map(|w| w.to_string()).unwrap_or_default();
            let cost = prepared.quote().map(cost_of).unwrap_or_default();
            return Err(format!("这一次{cost}要先问站主才能花：{why}对话里这一版不问，所以没有调。一次少识别几页，或者告诉站主在概念研究里转这份 PDF。"));
        }
        let out = self.kit.run(prepared, &ctx).map_err(|e| said(&e))?;
        let file = input.get("file").and_then(Value::as_str).unwrap_or("PDF");
        let mut text = out.text;
        let mut images = Vec::new();
        for a in out.attachments {
            let bytes = match a.content {
                engine_pdf::tools::AttachmentContent::Bytes(b) => b,
                engine_pdf::tools::AttachmentContent::TempFile(f) => std::fs::read(f.path()).unwrap_or_default(),
            };
            match a.mime_type.as_str() {
                m @ ("image/jpeg" | "image/png") if vision => {
                    let page = page_of(&a.filename).map(|n| format!("{file} 第 {n} 页")).unwrap_or_else(|| file.to_string());
                    images.push(crate::gateway::images::save(&self.images, bytes, m, &page)?);
                }
                // 一页太长时引擎把全文放在附件里：接在后面给模型
                "text/plain" => text.push_str(&format!("\n\n附件 `{}`：\n{}", a.filename, String::from_utf8_lossy(&bytes))),
                _ => {}
            }
        }
        Ok(Said { text, images })
    }
}

/// 引擎的附件名「page-12.jpg」里的页码
fn page_of(filename: &str) -> Option<u32> {
    filename.strip_prefix("page-")?.split(['.', '-']).next()?.parse().ok()
}

fn cost_of(q: &Quote) -> String {
    format!("（{} {}，约 ${:.3}）", q.units, q.unit, q.usd)
}

fn said(e: &ToolError) -> String {
    if e.hint.trim().is_empty() { e.message.clone() } else { format!("{}（{}）", e.message, e.hint) }
}

struct LibFiles<'a> {
    resolve: &'a (dyn Fn(i64) -> Result<PathBuf, String> + Send + Sync),
}

impl LibFiles<'_> {
    fn path(&self, id: &str) -> Result<PathBuf, ToolError> {
        let n = parse_file_id(id).ok_or_else(|| ToolError::new("file_not_allowed", "file 要写文献库里 PDF 的编号，如 PDF-12，或者知识库里本机 PDF 的编号，如 FILE-3。", "先用 library_search 找到文献，它会列出 PDF 的编号；知识库里的用 kb_search。", false))?;
        (self.resolve)(n).map_err(|e| ToolError::new("file_not_allowed", e, "用 library_search、library_item 给的 PDF 编号。", false))
    }
}

impl Files for LibFiles<'_> {
    fn read(&self, path: &str) -> Result<Vec<u8>, ToolError> {
        let p = self.path(path)?;
        std::fs::read(&p).map_err(|_| ToolError::new("file_unreadable", "这份 PDF 的文件读不了。", "换一份，或者告诉站主文件可能丢了。", false))
    }

    fn local_path(&self, path: &str) -> Option<PathBuf> {
        self.path(path).ok()
    }
}

struct MathpixKeys<'a>(Option<&'a str>);

impl Keys for MathpixKeys<'_> {
    fn get(&self, name: &str) -> Option<Zeroizing<String>> {
        let (id, key) = self.0?.split_once(':')?;
        match name {
            "mathpix_app_id" => Some(Zeroizing::new(id.trim().to_string())),
            "mathpix_app_key" => Some(Zeroizing::new(key.trim().to_string())),
            _ => None,
        }
    }
}

/// 不在对话里问：要问的在 `call` 里先挡下了
struct Never;

impl Approve for Never {
    fn ask(&self, _tool: &ToolSpec, _quote: Option<&Quote>) -> bool {
        false
    }
}

/// App 里：Mathpix 的选项（模拟模式用假服务、不记账）
pub fn options(data_dir: &std::path::Path, mock: bool) -> Options {
    let mut o = super::mathpix::options(data_dir, None, mock);
    if mock {
        o.ledger = mx::spend::Ledger::Off;
    }
    o
}

/// 文献库里这个附件能不能给模型读：不在回收站、是 PDF、文件在。负数是知识库里的本机 PDF（`FILE-3` 是 -3）：
/// 还在知识库里、存进来的那一份在
pub fn library_pdf(c: &rusqlite::Connection, paths: &crate::paths::DataPaths, id: i64) -> Result<PathBuf, String> {
    if id < 0 {
        let f = crate::kb::files::file(c, -id)?.filter(|f| f.format == "pdf").ok_or_else(|| format!("知识库里没有 PDF 的 FILE-{}。", -id))?;
        if crate::kb::files::material_of(c, &f)?.is_none() {
            return Err(format!("FILE-{} 已经不在知识库里了。", -id));
        }
        let p = crate::kb::files::store_at(&paths.root).original(&f.sha256, &f.ext)?;
        return if p.is_file() { Ok(p) } else { Err(format!("FILE-{} 存进来的那一份不在了。", -id)) };
    }
    let attachments = &paths.attachments;
    let ok: bool = c
        .query_row(&format!("SELECT EXISTS (SELECT 1 FROM ({}) x WHERE x.attachment_id = ?1)", super::store::LIBRARY_PDFS), [id], |r| r.get(0))
        .map_err(crate::common::err)?;
    if !ok {
        return Err(format!("文献库里没有 PDF-{id}（不是 PDF、在回收站里，或者文件丢了）。"));
    }
    match crate::library::attachment_target(c, attachments, id)? {
        crate::library::Openable::File(p) => Ok(p),
        _ => Err(format!("PDF-{id} 不是文件。")),
    }
}
