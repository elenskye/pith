//! 对话里模型用的引擎工具（2.0.0 第 1 期，`decisions/0053`）：不编译进 Pith，从装好的 `engine` 命令来
//! （agent-engine，`engine-core` 的 runtime）。启动后第一次用到时读一次 `engine tools`，重装 `engine` 就有新工具，Pith 不用改。
//!
//! - **给哪些**：清单里**不改文件、不出新文件**的（`effects.writes = none`），按引擎分组（`plugin`）。网页引擎不给：
//!   Pith 自己的「联网」插件（`web_search`、`web_fetch`、`web_find`）存快照、给段落编号，同名的引擎工具让给它。
//!   花钱的（`pdf_mathpix`）只在正式版给；子代理不给。`engine` 没装、太旧、读不出清单：对话里没有引擎工具
//!   （`Catalog::problem` 说为什么）。
//! - **Pith 改的**（交给引擎的覆盖，`overrides`）：有 `file` 参数的说明后面写 Pith 里怎么写文件（`PDF-12`、`FILE-3`）；
//!   `pdf_read` 默认不附页图、扫描页本机识别、页图上限 `MAX_IMAGES` 张；看不了图的模型没有 `pdf_render`，`pdf_read` 只给字。
//! - **文件**：模型写编号，Pith 换成真路径再交给引擎，只把这几个路径放进 `read`；结果里的路径换回编号。
//! - **钱**：Mathpix 先免费报价（`pdf_mathpix_quote`）查 Pith 的月上限；引擎说要先问站主的这一版不在对话里问，直接不调。
//!   账记在引擎的共用账本，Pith 的用量从那里读（`agent::usage::Ledger`）。开发版、测试不记账。
//! - **页图**存成文件（`gateway::images`），对话里只记 SHA-256。

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use engine_core::call::{ToolError, Zeroizing};
use engine_core::overrides::{self, Override, Overrides};
use engine_core::runtime::{Called, Context, Engine, Manifest, Options};
use engine_core::tool::{Cost, ToolSpec, Writes};
use serde_json::{Map, Value, json};

use crate::gateway::images::Image;
use crate::research::meter::Meter;

/// 要的 `engine` 最低版本
pub const MIN_VERSION: &str = "1.0.0";
/// `pdf_read` 一次最多附几张页图（1.3.2 起 8 张，`decisions/0048`）
pub const MAX_IMAGES: u64 = 8;
/// 页图最长边（Claude 建议的上限）
const MAX_SIDE: u64 = 1568;
/// 这一版不给的引擎：网页（Pith 的「联网」插件自己做）
const OFF_ENGINES: [&str; 1] = ["web"];

const PDF_NOTE: &str = "file 写文献库里 PDF 的编号，如 PDF-12（library_search、library_item 给的）；知识库里的本机 PDF 写 FILE-3（kb_search 给的）。";
const FILE_NOTE: &str = "file 写知识库里本机文件的编号，如 FILE-3（kb_search、kb_read 给的）。";

/// 一次工具调用交回的：给模型看的文字、页图
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub text: String,
    pub images: Vec<Image>,
}

/// 给模型的一个引擎工具
#[derive(Clone, Debug)]
pub struct Tool {
    pub engine: String,
    /// 插件名（「PDF」「文件」「Word」「表格」）
    pub plugin: String,
    /// 覆盖过的说明和参数
    pub spec: ToolSpec,
    /// 不花钱：一批里并行跑、子代理也能用
    pub read_only: bool,
}

impl Tool {
    pub fn name(&self) -> &str {
        &self.spec.name
    }
}

/// 这次启动读到的引擎工具
#[derive(Debug, Default)]
pub struct Catalog {
    pub engine: Option<Engine>,
    /// `engine` 的版本（设置里显示）
    pub version: Option<String>,
    /// 顺序照清单（缓存的前缀里不能变）
    pub tools: Vec<Tool>,
    /// 调用时一起交给引擎（默认值、上限、说明）
    pub overrides: Overrides,
    /// 没有引擎工具的原因
    pub problem: Option<String>,
}

impl Catalog {
    pub fn unavailable(problem: impl Into<String>) -> Catalog {
        Catalog { problem: Some(problem.into()), ..Default::default() }
    }

    /// 照清单挑出给模型的、写好 Pith 的覆盖。`real`：正式版（才给花钱的）
    pub fn from_manifest(engine: Option<Engine>, manifest: &Manifest, real: bool) -> Result<Catalog, String> {
        let raw: Vec<ToolSpec> = manifest.tools.iter().map(|t| t.spec.clone()).collect();
        let mut o = Overrides::new();
        for t in &manifest.tools {
            let s = &t.spec;
            let metered = matches!(s.cost, Cost::Metered { .. });
            let off = OFF_ENGINES.contains(&t.engine.as_str()) || s.effects.writes != Writes::None || (metered && !real);
            if off {
                o.insert(s.name.clone(), Override { disabled: true, ..Default::default() });
                continue;
            }
            let mut change = Override::default();
            if s.params.pointer("/properties/file").is_some() {
                let note = if t.engine == "pdf" { PDF_NOTE } else { FILE_NOTE };
                change.description = Some(format!("{} {note}", s.description));
            }
            match s.name.as_str() {
                "pdf_read" => {
                    change.description = Some(format!("按原文件物理页读取文字（扫描页在本机识别成字）。要看图、表、公式、扫描页原来的样子：images=true 附页图（一次最多 {MAX_IMAGES} 张），或用 pdf_render 看一页。要精确找一句话用 pdf_find。{PDF_NOTE}"));
                    change.defaults = Some(obj(json!({ "images": false, "max_images": MAX_IMAGES, "ocr": true, "format": "jpeg", "max_side": MAX_SIDE })));
                    change.limits = Some(obj(json!({ "max_images": { "maximum": MAX_IMAGES }, "max_side": { "maximum": MAX_SIDE } })));
                }
                "pdf_render" => {
                    change.description = Some(format!("看一页 PDF 原来的样子（页图）：图表、公式、版面、扫描页。page 是物理页码（kb_search、library_search 给的「物理第 N 页」）。{PDF_NOTE}"));
                    change.defaults = Some(obj(json!({ "format": "jpeg", "max_side": MAX_SIDE })));
                    change.limits = Some(obj(json!({ "max_side": { "maximum": MAX_SIDE } })));
                }
                _ => {}
            }
            if change != Override::default() {
                o.insert(s.name.clone(), change);
            }
        }
        let specs = overrides::apply(&raw, &o).map_err(|e| format!("Pith 对引擎工具的覆盖和清单对不上：{e:?}"))?;
        let tools = specs
            .into_iter()
            .filter_map(|spec| {
                let engine = manifest.get(&spec.name)?.engine.clone();
                let read_only = !matches!(spec.cost, Cost::Metered { .. });
                Some(Tool { plugin: plugin(&engine), engine, spec, read_only })
            })
            .collect();
        Ok(Catalog { engine, version: Some(manifest.version.clone()), tools, overrides: o, problem: None })
    }

    pub fn get(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().find(|t| t.spec.name == name)
    }

    /// 给这个模型看的说明和参数：看不了图的模型，`pdf_read` 说只给字、去掉和图有关的参数
    pub fn for_model(&self, t: &Tool, vision: bool) -> (String, Value) {
        let mut params = t.spec.params.clone();
        if t.spec.name == "pdf_read" && !vision {
            if let Some(props) = params.get_mut("properties").and_then(Value::as_object_mut) {
                for k in ["images", "max_images", "format", "max_side"] {
                    props.remove(k);
                }
            }
            return (format!("按原文件物理页读取文字（扫描页在本机识别成字；这个模型看不了图，不附页图）。要精确找一句话用 pdf_find。{PDF_NOTE}"), params);
        }
        (t.spec.description.clone(), params)
    }

    /// 这个模型有没有这个工具（看不了图的没有 `pdf_render`）
    pub fn offered(t: &Tool, vision: bool) -> bool {
        vision || t.spec.name != "pdf_render"
    }
}

fn plugin(engine: &str) -> String {
    match engine {
        "pdf" => "PDF",
        "txt" => "文件",
        "word" => "Word",
        "excel" => "表格",
        other => other,
    }
    .to_string()
}

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

/// 找 `engine`、看版本、读清单
pub fn load(real: bool) -> Catalog {
    let Some(engine) = Engine::find() else {
        return Catalog::unavailable("没装 engine（agent-engine 的 scripts/install.sh）");
    };
    let read = || -> Result<Catalog, String> {
        let (version, _) = engine.version()?;
        if !engine_core::runtime::at_least(&version, MIN_VERSION) {
            return Err(format!("engine {version} 太旧，要 {MIN_VERSION} 以上"));
        }
        let manifest = engine.manifest(&Context::default())?;
        Catalog::from_manifest(Some(engine.clone()), &manifest, real)
    };
    read().unwrap_or_else(Catalog::unavailable)
}

/// 这次启动的引擎工具（第一次用到时读）
pub fn catalog() -> Arc<Catalog> {
    static CATALOG: OnceLock<Arc<Catalog>> = OnceLock::new();
    // 测试里不看装没装：用编进来的几个引擎的清单（真要调的测试用 `installed_for_tests`）
    #[cfg(test)]
    let make = || Catalog::from_manifest(None, &built_in_manifest(), true).expect("编进来的清单");
    #[cfg(not(test))]
    let make = || load(crate::agent::use_real_model());
    CATALOG.get_or_init(|| Arc::new(make())).clone()
}

/// 一段对话里调引擎工具要的东西
pub struct Caller<'a> {
    pub catalog: Arc<Catalog>,
    /// 模型写的编号（`PDF-12`、`FILE-3`）→ 真路径（权限在这里查）
    pub resolve: Box<dyn Fn(&str) -> Result<PathBuf, String> + Send + Sync + 'a>,
    /// Mathpix 的 `app_id:app_key`（没填是 None）。只在真要识别时才读（正式版第一次读钥匙串会问）
    pub mathpix: Box<dyn Fn() -> Option<String> + Send + Sync + 'a>,
    /// 月上限（开发版不查）
    pub meter: Option<Meter>,
    /// 页图存在哪（`数据目录/chat-images/`）
    pub images: PathBuf,
    /// 账本：`None` 是各 App 共用的那份；`"off"` 不记（开发版）；别的是账本的底（测试，`ledger_of`）
    pub ledger: Option<String>,
}

impl Caller<'_> {
    /// 调一个工具，交回给模型看的文字和页图。`vision`：这个模型能不能看图
    pub fn call(&self, name: &str, input: &Value, vision: bool, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<Said, String> {
        let Some(tool) = self.catalog.get(name) else {
            return Err(match &self.catalog.problem {
                Some(why) => format!("没有叫 {name} 的工具（{why}）。"),
                None => format!("没有叫 {name} 的工具。"),
            });
        };
        let engine = self.catalog.engine.as_ref().ok_or("没有 engine。")?;
        if !Catalog::offered(tool, vision) {
            return Err("这个模型看不了图，没有 pdf_render。用 pdf_read 读字。".into());
        }
        let mut input = input.clone();
        if name == "pdf_read" && !vision && let Some(o) = input.as_object_mut() {
            o.insert("images".into(), json!(false));
            o.insert("max_images".into(), json!(0));
        }
        // 编号换成真路径，只放行这几个
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        if let Some(o) = input.as_object_mut() {
            for key in ["file", "files"] {
                let Some(v) = o.get_mut(key) else { continue };
                let ids: Vec<&mut Value> = match v {
                    Value::Array(a) => a.iter_mut().collect(),
                    one => vec![one],
                };
                for id in ids {
                    let Some(s) = id.as_str().map(str::trim).map(str::to_string) else { continue };
                    let path = (self.resolve)(&s)?;
                    *id = json!(path.to_string_lossy());
                    files.push((s, path));
                }
            }
        }
        let mut context = Context {
            app: Some(crate::pdf::app_name().into()),
            read: Some(files.iter().map(|(_, p)| p.clone()).collect()),
            ledger: self.ledger.clone(),
            overrides: self.catalog.overrides.clone(),
            ..Default::default()
        };
        if tool.engine == "pdf" && !tool.read_only {
            let pair = (self.mathpix)().ok_or("没填 Mathpix 的密钥（设置 › API 接口）。扫描页已经在本机识别过了，先用 pdf_read 读字。")?;
            let (id, key) = pair.split_once(':').ok_or("Mathpix 的密钥不完整（设置 › API 接口）。")?;
            context.keys.insert("mathpix_app_id".into(), Zeroizing::new(id.trim().to_string()));
            context.keys.insert("mathpix_app_key".into(), Zeroizing::new(key.trim().to_string()));
            // 先免费报价：查月上限、引擎要不要先问
            let quote = engine.call("pdf_mathpix_quote", &input, &context, &Options { cancelled: Some(cancelled), ..Default::default() })?;
            let data = match quote {
                Called::Done(d) => d.data,
                Called::Failed(e) => return Err(said(&e, &files)),
                Called::Quote { .. } => Value::Null,
            };
            let usd = data["usd"].as_f64().unwrap_or(0.0);
            if let Some(m) = &self.meter
                && usd > 0.0
            {
                m.check(usd, "Mathpix 识别这几页").map_err(|e| e.message)?;
            }
            if data["ask"].as_bool() == Some(true) {
                let why = data["why"].as_str().unwrap_or("");
                return Err(format!("这一次（{} 页，约 ${usd:.3}）要先问站主才能花：{why}对话里这一版不问，所以没有调。一次少识别几页，或者告诉站主在概念研究里转这份 PDF。", data["units"].as_f64().unwrap_or(0.0)));
            }
        }
        let called = engine.call(name, &input, &context, &Options { cancelled: Some(cancelled), ..Default::default() })?;
        let done = match called {
            Called::Done(d) => d,
            Called::Failed(e) => return Err(said(&e, &files)),
            Called::Quote { why, .. } => return Err(format!("这一次要先问站主才能花：{}对话里这一版不问，所以没有调。", why.unwrap_or_default())),
        };
        let label = files.first().map(|(id, _)| id.clone()).unwrap_or_else(|| "PDF".into());
        let mut text = back_to_ids(&done.text, &files);
        let mut images = Vec::new();
        for a in &done.attachments {
            match a.mime_type.as_str() {
                m @ ("image/jpeg" | "image/png") if vision => {
                    let bytes = std::fs::read(&a.path).map_err(|e| format!("页图读不了：{e}"))?;
                    let page = page_of(a.filename()).map(|n| format!("{label} 第 {n} 页")).unwrap_or_else(|| label.clone());
                    images.push(crate::gateway::images::save(&self.images, bytes, m, &page)?);
                }
                // 一页太长时引擎把全文放在附件里：接在后面给模型
                m if m.starts_with("text/") => {
                    let body = std::fs::read_to_string(&a.path).unwrap_or_default();
                    text.push_str(&format!("\n\n附件 `{}`：\n{}", a.filename(), back_to_ids(&body, &files)));
                }
                _ => {}
            }
        }
        if let Some(next) = &done.next {
            text.push_str(&format!("\n\n（没读完：接着读把这些参数加进去再调一次 {name}：{}）", back_to_ids(&next.to_string(), &files)));
        }
        Ok(Said { text, images })
    }
}

/// 结果里的真路径换回模型写的编号
fn back_to_ids(text: &str, files: &[(String, PathBuf)]) -> String {
    let mut t = text.to_string();
    for (id, path) in files {
        t = t.replace(&*path.to_string_lossy(), id);
    }
    t
}

fn said(e: &ToolError, files: &[(String, PathBuf)]) -> String {
    let s = if e.hint.trim().is_empty() { e.message.clone() } else { format!("{}（{}）", e.message, e.hint) };
    back_to_ids(&s, files)
}

/// 引擎的附件名「page-12.jpg」里的页码
fn page_of(filename: &str) -> Option<u32> {
    filename.strip_prefix("page-")?.split(['.', '-']).next()?.parse().ok()
}

/// App 里：模型写的编号 → 能给引擎读的路径。`PDF-12`：文献库里的 PDF；`FILE-3`：知识库里存进来的本机文件
pub fn resolve(c: &rusqlite::Connection, paths: &crate::paths::DataPaths, id: &str) -> Result<PathBuf, String> {
    let bad = || "file 要写文献库里 PDF 的编号（如 PDF-12，library_search 给的），或者知识库里本机文件的编号（如 FILE-3，kb_search 给的）。".to_string();
    let s = id.trim();
    if let Some(n) = s.strip_prefix("FILE-").or_else(|| s.strip_prefix("file-")) {
        let n: i64 = n.trim().parse().ok().filter(|n| *n > 0).ok_or_else(bad)?;
        return crate::kb::files::tool_file(c, &paths.root, n);
    }
    let n = s.strip_prefix("PDF-").or_else(|| s.strip_prefix("pdf-")).ok_or_else(bad)?;
    let n: i64 = n.trim().parse().ok().filter(|n| *n > 0).ok_or_else(bad)?;
    crate::pdf::tools::library_pdf(c, paths, n)
}

/// 交给 `engine` 的账本：正式版共用的那份，开发版不记，`cargo test` 在数据目录里（`pdf::ledger`）
pub fn ledger_of(data_dir: &std::path::Path, real: bool) -> Option<String> {
    use engine_pdf::mathpix::spend::Ledger;
    if !real {
        return Some("off".into());
    }
    match crate::pdf::ledger(data_dir) {
        Ledger::Shared => None,
        Ledger::Off => Some("off".into()),
        Ledger::At(dir) => Some(dir.to_string_lossy().into_owned()),
    }
}

/// 测试：不起 `engine`，用编进 Pith 的几个引擎的清单造一份（和装好的同一个版本时一样）
#[cfg(test)]
pub fn built_in_manifest() -> Manifest {
    use engine_core::runtime::RemoteSpec;
    let mut tools = Vec::new();
    let pdf = engine_pdf::tools::toolkit_with_mathpix(Default::default());
    for (engine, specs) in [("pdf", pdf.manifest().to_vec()), ("txt", engine_txt::tools::manifest().to_vec())] {
        tools.extend(specs.into_iter().map(|spec| RemoteSpec { spec, engine: engine.into() }));
    }
    Manifest { version: engine_core::VERSION.into(), features: Map::new(), tools }
}

/// 测试里要真的调引擎：装好的 `engine`（没装就是 None，测试跳过）
#[cfg(test)]
pub fn installed_for_tests(real: bool) -> Option<Catalog> {
    let c = load(real);
    if c.problem.is_some() {
        eprintln!("跳过：{}", c.problem.unwrap_or_default());
        return None;
    }
    Some(c)
}
