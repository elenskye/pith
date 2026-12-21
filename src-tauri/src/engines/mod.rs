//! 对话里模型用的引擎工具：不编译进 Pith，从装好的 `engine` 命令来
//! （agent-engine，`engine-core` 的 runtime）。启动后第一次用到时读一次 `engine tools`，读成了这次启动就用它：重装 `engine` 以后
//! 重开 Pith 就有新工具，设置改了开关也会重读。没读成（没装、太旧、卡住）过 [`RETRY`] 再试。
//!
//! - **给哪些**：先看引擎给 Pith 的开关，再套 App 的规矩。清单按引擎分组。**出新文件**的只给项目里的
//!   主对话（2.0.0 第 6 期）：交回的文件 Pith 写进项目（默认换掉原文件，`save_as` 另存；原文件不在项目里的存进主文件夹），
//!   改之前拍快照、能撤销；要「每次问」的（`pdf_redact`）先弹「允许 / 不要」。搜索、取页、找字、论文信息与全文、引用关系、爬站和列网址让给 Pith 的 `pith_web_*`。
//!   外部各家（不是 Pith、不是 Pomelo）有 `web_fetch`，但只许本机抓（[`LOCAL_ONLY`]）：清单里去掉 `via`、`depth`，`via` 不是 `local` 的拒掉。
//!   Pith 这一家给哪些只在 [`pith_offers`] 一处算：对话、MCP 列 Pith 这一家、「引擎工具」页都调它。
//!   外部各家给哪些只在 [`external_offers`] 一处算：MCP 列外部各家、「引擎工具」页都调它。
//!   花钱的只给 Pith 会算钱的那一个（`pdf_mathpix`，过月上限），只在正式版给；引擎以后出的别的花钱工具
//!   先不给，免得绕过月上限。`engine` 没装、太旧、读不出清单：对话里没有引擎工具（`Catalog::problem` 说为什么），
//!   提示词里也不提它们（`has`）。清单里 Pith 读不懂的工具、和清单对不上的覆盖，只丢那一个。
//! - **Pith 改的**（交给引擎的覆盖，`overrides`）：文件编号和写回规矩在系统提示词里；
//!   `pdf_read` 默认不附页图、扫描页本机识别、页图上限 `MAX_IMAGES` 张；看不了图的模型没有只出页图的（[`PAGE_IMAGES`]），`pdf_read` 只给字。
//!   `word_edit`、`word_comment`、`word_compare` 写进文件的作者默认是 Pith（`pdf::app_name`；`word_revise` 的作者是筛选，不碰）。
//! - **文件**：模型写编号，Pith 换成真路径再交给引擎，只把这几个路径放进 `read`；结果里的路径换回编号。
//!   哪些参数是文件只在 [`file_slots`] 一处：`file`、`files`，各工具另外的（模板、对比的两份、要放进去的图片）。
//! - **钱**：Mathpix 先免费报价（`pdf_mathpix_quote`）查 Pith 的月上限；引擎说要先问站主的，弹一张「允许 / 不要」的 ASK 卡
//!   （2.0.0 第 5 期），「不要」一个请求都不发；问不了的地方照旧不调。
//!   账记在引擎的共用账本，Pith 的用量从那里读（`agent::usage::Ledger`）。模拟时只记调用次数。
//! - **页图**存成文件（`gateway::images`），对话里只记 SHA-256。

#[cfg(test)]
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engine_core::overrides::{self, Override, Overrides};
use engine_core::runtime::{Called, Context, Engine, Manifest};
use engine_core::tool::{Cost, ToolSpec, Writes};
use serde_json::{Map, Value, json};

use crate::gateway::images::Image;
mod caller;
mod files;

pub use caller::*;
pub use files::*;

/// 要的 `engine` 最低版本
pub const MIN_VERSION: &str = "1.6.0";
/// `pdf_read` 一次最多附几张页图（1.3.2 起 8 张）
pub const MAX_IMAGES: u64 = 8;
/// 页图最长边（Claude 建议的上限）
pub(crate) const MAX_SIDE: u64 = 1568;
/// 让给 `pith_web_*` 的引擎工具（`web_papers` 是 `pith_web_search` 的 academic）
pub(crate) const PITH_OWNED: [&str; 9] = ["web_fetch", "web_find", "web_search", "web_papers", "web_paper", "web_citations", "web_paper_pdf", "web_crawl", "web_map"];
/// 外部各家可以用但只许本机抓的引擎工具（去掉付费代取的参数，`via` 只能是 `local`）
pub(crate) const LOCAL_ONLY: [&str; 1] = ["web_fetch"];
pub(crate) const MATHPIX: &str = "pdf_mathpix";
pub(crate) const MATHPIX_QUOTE: &str = "pdf_mathpix_quote";
/// Pith 会算钱（先报价、过月上限）的花钱工具；别的花钱工具不给
const METERED: [&str; 1] = [MATHPIX];
/// 清单没读成时隔多久再试
const RETRY: Duration = Duration::from_secs(10);
/// 一次工具调用最长多久（到了当取消）：卡住的 `engine` 不能一直占着这一回
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(600);

/// 会在本机识别（Vision）的引擎工具：扫描页没字时 `pdf_read`（`ocr` 没关）、`pdf_find` 也识别
const LOCAL_OCR: [&str; 5] = ["pdf_ocr", "pdf_read", "pdf_find", "pdf_searchable", "pdf_redact"];
/// 本机识别排队（进程里同一时间只跑一个）：新装、重启后第一次识别要等系统编译识别模型（约 40 秒），
/// 这时同时起的第二个 `engine` 不到 2 秒就报「第 N 页识别失败」
static LOCAL_OCR_TURN: Mutex<()> = Mutex::new(());

/// 轮到这一次本机识别（不识别的工具交回 `None`，不排）：前一个没完就等，等的时候叫停了就不调
pub(crate) fn ocr_turn(name: &str, input: &Value, cancelled: &dyn Fn() -> bool) -> Result<Option<std::sync::MutexGuard<'static, ()>>, String> {
    if !LOCAL_OCR.contains(&name) || (name == "pdf_read" && input.get("ocr") == Some(&Value::Bool(false))) {
        return Ok(None);
    }
    loop {
        match LOCAL_OCR_TURN.try_lock() {
            Ok(turn) => return Ok(Some(turn)),
            Err(std::sync::TryLockError::Poisoned(p)) => return Ok(Some(p.into_inner())),
            Err(std::sync::TryLockError::WouldBlock) if cancelled() => return Err(format!("{name} 还在排队等本机识别，已叫停，没有调。")),
            Err(std::sync::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// Pith 代调的花钱工具必须能过月上限，并且在真调模式下。
pub(crate) fn can_bill(name: &str, cost: &Cost, real: bool) -> bool {
    !matches!(cost, Cost::Metered { .. }) || (real && METERED.contains(&name))
}

/// Pith 这一家能用哪个引擎工具（引擎开关之上再套的规矩；对话、MCP 列 Pith 这一家、「引擎工具」页共用这一处）：
/// 让给 `pith_web_*` 的不给，花钱的只给会算钱的（正式版），Mathpix 要有报价工具。`quote_on`：清单里有 `pdf_mathpix_quote`
pub fn pith_offers(name: &str, cost: &Cost, real: bool, quote_on: bool) -> bool {
    !PITH_OWNED.contains(&name) && can_bill(name, cost, real) && (name != MATHPIX || quote_on)
}

/// 外部各家（不是 Pith、不是 Pomelo）能用哪个引擎工具：花钱的只给会算钱的（Mathpix 要有报价工具）；
/// 只在本机抓的（[`LOCAL_ONLY`]）照样给，调用时只许 `via: local`。`quote_on`：清单里有 `pdf_mathpix_quote`
pub(crate) fn external_offers(name: &str, cost: &Cost, real: bool, quote_on: bool) -> bool {
    LOCAL_ONLY.contains(&name) || ((name != MATHPIX || quote_on) && can_bill(name, cost, real))
}

/// 一次工具调用交回的：给模型看的文字、页图、出的新文件
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub text: String,
    pub images: Vec<Image>,
    /// 写入项目后的实际路径。
    pub artifacts: Vec<String>,
    /// 出新文件的工具交回的文件（还没写进项目：调用方照 `source`、`save_as` 放）
    pub outputs: Vec<Output>,
    /// 改的是哪个文件（`file` 换成的真路径）
    pub source: Option<std::path::PathBuf>,
    /// 模型写的另存路径（`save_as`）
    pub save_as: Option<String>,
    /// 引擎交回的结构化数据（Word 写工具的逐段对照 `items` 在这里）
    pub data: Value,
    pub change: Option<crate::harness::perms::Row>,
}

/// 出新文件的工具交回的一份
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub filename: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

/// 出新文件的工具，Pith 在参数里多加的一项（交给引擎之前拿掉）
pub const SAVE_AS: &str = "save_as";
/// 只出页图的工具：看不了图的模型不给
const PAGE_IMAGES: [&str; 3] = ["pdf_render", "excel_pages", "word_pages"];

/// 给模型的一个引擎工具
#[derive(Clone, Debug)]
pub struct Tool {
    pub engine: String,
    /// 覆盖过的说明和参数
    pub spec: ToolSpec,
    /// 不花钱、不出新文件：一批里并行跑
    pub read_only: bool,
    /// 出新文件（只给项目里的主对话）
    pub writes: bool,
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
            if !pith_offers(&s.name, &s.cost, real, manifest.get(MATHPIX_QUOTE).is_some()) {
                o.insert(s.name.clone(), Override { disabled: true, ..Default::default() });
                continue;
            }
            let mut change = Override::default();
            match s.name.as_str() {
                "pdf_read" => {
                    change.description = Some(format!("按原文件物理页读取文字（扫描页在本机识别成字）。要看图、表、公式、扫描页原来的样子：images=true 附页图（一次最多 {MAX_IMAGES} 张），或用 pdf_render 看一页。要精确找一句话用 pdf_find。"));
                    change.defaults = Some(obj(json!({ "images": false, "max_images": MAX_IMAGES, "ocr": true, "format": "jpeg", "max_side": MAX_SIDE })));
                    change.limits = Some(obj(json!({ "max_images": { "maximum": MAX_IMAGES }, "max_side": { "maximum": MAX_SIDE } })));
                }
                "ppt_pages" => change = ppt_pages_override(),
                "pdf_render" => {
                    change.description = Some("看一页 PDF 原来的样子（页图）：图表、公式、版面、扫描页。page 是物理页码（pith_search、pith_library_search 给的「物理第 N 页」）。".into());
                    change.defaults = Some(obj(json!({ "format": "jpeg", "max_side": MAX_SIDE })));
                    change.limits = Some(obj(json!({ "max_side": { "maximum": MAX_SIDE } })));
                }
                // 写进文件的作者（修订、批注、对比出的修订）：Pith
                "word_edit" | "word_comment" | "word_compare" if s.params.pointer("/properties/author").is_some() => {
                    change.defaults = Some(obj(json!({ "author": crate::pdf::app_name() })));
                }
                _ => {}
            }
            if change != Override::default() {
                o.insert(s.name.clone(), change);
            }
        }
        // 引擎改了某个工具的参数、Pith 的覆盖对不上：只丢那一条覆盖，别的工具照给
        if overrides::apply(&raw, &o).is_err() {
            o.retain(|name, change| change.disabled || overrides::apply(&raw, &Overrides::from([(name.clone(), change.clone())])).is_ok());
        }
        let specs = overrides::apply(&raw, &o).map_err(|e| format!("Pith 对引擎工具的覆盖和清单对不上：{e:?}"))?;
        let tools = specs
            .into_iter()
            .filter_map(|spec| {
                let engine = manifest.get(&spec.name)?.engine.clone();
                let writes = spec.effects.writes != Writes::None;
                let read_only = !matches!(spec.cost, Cost::Metered { .. }) && !writes;
                Some(Tool {
                    engine,
                    spec,
                    read_only,
                    writes,
                })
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
            overrides::slim_params(&mut params);
            return ("按原文件物理页读取文字（扫描页在本机识别成字；这个模型看不了图，不附页图）。要精确找一句话用 pdf_find。".into(), params);
        }
        if !vision && matches!(t.name(), "ppt_read" | "ppt_pages") {
            let props = params["properties"].as_object_mut().unwrap();
            let description = if t.name() == "ppt_pages" {
                for k in ["show", "limit", "max_side", "format"] {
                    props.remove(k);
                }
                "只做体检：装不下、出界、重叠、空占位符、缺字体、低对比度。"
            } else {
                props.remove("images");
                "读取演示文稿的文字、元素、表格、图表、备注和批注，不附图。"
            };
            overrides::slim_params(&mut params);
            return (description.into(), params);
        }
        if t.writes
            && let Some(props) = params.get_mut("properties").and_then(Value::as_object_mut)
        {
            props.insert(SAVE_AS.into(), json!({ "type": "string", "description": "另存的项目相对路径" }));
        }
        overrides::slim_params(&mut params);
        (t.spec.description.clone(), params)
    }

    /// 这个模型有没有这个工具（看不了图的没有只出页图的 [`PAGE_IMAGES`]）
    pub fn offered(t: &Tool, vision: bool) -> bool {
        vision || !PAGE_IMAGES.contains(&t.spec.name.as_str())
    }
}


/// 付费预占撞上别的进程时，再调一次取报价。
pub(crate) fn retry_denied(paid: bool, mut call: impl FnMut() -> Result<Called, String>) -> Result<Called, String> {
    let first = call()?;
    if paid && matches!(&first, Called::Failed(e) if e.kind == "denied") { call() } else { Ok(first) }
}

pub(crate) fn ppt_pages_override() -> Override {
    Override {
        defaults: Some(obj(json!({"limit": 4, "max_side": MAX_SIDE}))),
        limits: Some(obj(json!({"limit": {"maximum": 4}, "max_side": {"maximum": MAX_SIDE}}))),
        ..Default::default()
    }
}

pub(crate) fn obj(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

/// 找到版本可用的 `engine`。
pub(crate) fn installed() -> Result<(Engine, String), String> {
    let engine = Engine::find().ok_or("没装 engine（agent-engine 的 scripts/install.sh）")?;
    let (version, _) = engine.version()?;
    if !engine_core::runtime::at_least(&version, MIN_VERSION) {
        return Err(format!("engine {version} 太旧，要 {MIN_VERSION} 以上"));
    }
    Ok((engine, version))
}

fn load(real: bool, ledger: Option<String>) -> Catalog {
    let read = || -> Result<Catalog, String> {
        let (engine, _) = installed()?;
        let manifest = engine.manifest(&Context {
            caller: Some("pith".into()),
            ledger,
            ..Default::default()
        })?;
        Catalog::from_manifest(Some(engine), &manifest, real)
    };
    read().unwrap_or_else(Catalog::unavailable)
}

/// 这次启动的引擎工具（第一次用到时读）。读成了一直用它；没读成的过 [`RETRY`] 再读一次
static CATALOG: Mutex<Option<(Arc<Catalog>, Instant)>> = Mutex::new(None);

pub fn refresh() {
    *CATALOG.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// 测试里改用装好的 `engine`（真实验收的驱动，和 App 读同一份清单、真的调）：设了以后清掉读过的
#[cfg(test)]
static INSTALLED: Mutex<Option<PathBuf>> = Mutex::new(None);

#[cfg(test)]
pub fn use_installed(root: &std::path::Path) {
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) = Some(root.to_path_buf());
    refresh();
}

pub fn catalog() -> Arc<Catalog> {
    // 测试里不看装没装：用编进来的几个引擎的清单（真要调的测试用 `installed_for_tests`、`use_installed`）
    #[cfg(test)]
    let make = || {
        if let Some(root) = INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let real = crate::agent::use_real_model();
            return installed_for_tests(real, ledger_of(root, real)).unwrap_or_else(|| Catalog::unavailable("设了 PITH_SKIP_ENGINE_TESTS"));
        }
        Catalog::from_manifest(None, &built_in_manifest(), true).expect("编进来的清单")
    };
    #[cfg(not(test))]
    let make = || {
        let real = crate::agent::use_real_model();
        let home = std::env::home_dir().unwrap_or_default();
        let root = crate::paths::resolve_root(&home, std::env::var_os(crate::paths::DATA_DIR_ENV).map(Into::into));
        load(real, ledger_of(&root, real))
    };
    let mut slot = CATALOG.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((c, at)) = slot.as_ref()
        && (c.problem.is_none() || at.elapsed() < RETRY)
    {
        return c.clone();
    }
    let c = Arc::new(make());
    *slot = Some((c.clone(), Instant::now()));
    c
}

/// 现在有没有这个引擎工具（提示词、工具结果里提到它之前先问）
pub fn has(name: &str) -> bool {
    catalog().get(name).is_some()
}

/// 真调时沿用共用账本（测试见 `net::ledger`），模拟时开关和调用日志存在数据目录。
pub fn ledger_of(data_dir: &std::path::Path, real: bool) -> Option<String> {
    use engine_pdf::mathpix::spend::Ledger;
    if !real {
        return Some(data_dir.to_string_lossy().into_owned());
    }
    match crate::net::ledger(data_dir) {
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
    for (engine, specs) in [("pdf", pdf.manifest().to_vec()), ("txt", engine_txt::tools::manifest().to_vec()), ("ppt", engine_ppt::tools::manifest())] {
        tools.extend(specs.into_iter().map(|spec| RemoteSpec { spec, engine: engine.into() }));
    }
    Manifest { version: engine_core::VERSION.into(), features: Map::new(), tools, skipped: Vec::new() }
}

/// 测试里要真的调引擎：装好的 `engine`。没装、比编进来的旧（`agent-engine/scripts/install.sh` 重装）就让测试不过，
/// 免得「全过」其实一个都没跑；这台机器上确实不装的，设 `PITH_SKIP_ENGINE_TESTS=1` 才跳过。
#[cfg(test)]
pub fn installed_for_tests(real: bool, ledger: Option<String>) -> Option<Catalog> {
    if std::env::var_os("PITH_SKIP_ENGINE_TESTS").is_some() {
        eprintln!("跳过：设了 PITH_SKIP_ENGINE_TESTS");
        return None;
    }
    let c = load(real, ledger);
    if let Some(why) = &c.problem {
        panic!("要装好的 engine 才能测（{why}）。在 agent-engine 里跑 ./scripts/install.sh，或设 PITH_SKIP_ENGINE_TESTS=1 跳过。");
    }
    let version = c.version.clone().unwrap_or_default();
    assert!(engine_core::runtime::at_least(&version, engine_core::VERSION), "装着的 engine 是 {version}，比编进来的 {} 旧：在 agent-engine 里跑 ./scripts/install.sh", engine_core::VERSION);
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::runtime::RemoteSpec;

    fn spec(name: &str, engine: &str, cost: Value, writes: &str) -> RemoteSpec {
        let v = json!({
            "name": name, "title": name, "description": "说明", "engine": engine,
            "params": { "type": "object", "properties": { "file": { "type": "string" } } }, "result": "文字", "result_schema": {},
            "errors": [], "cost": cost, "confirm": { "kind": "never" }, "effects": { "network": false, "writes": writes }, "examples": []
        });
        serde_json::from_value(v).expect("样本工具")
    }

    #[test]
    fn only_tools_pith_can_bill_are_offered_and_writers_are_marked() {
        let metered =
            json!({ "kind": "metered", "service": "X", "unit": "page", "usd_per_unit": 0.01 });
        let mut m = Manifest {
            version: "9.9.9".into(),
            features: Map::new(),
            tools: vec![
                spec("pdf_info", "pdf", json!({ "kind": "free" }), "none"),
                spec("pdf_mathpix", "pdf", metered.clone(), "none"),
                spec(MATHPIX_QUOTE, "pdf", json!({ "kind": "free" }), "none"),
                spec("ppt_speak", "ppt", metered, "none"),
                spec("word_edit", "word", json!({ "kind": "free" }), "new_bytes"),
                spec("web_find", "web", json!({ "kind": "free" }), "none"),
                spec("web_extract", "web", json!({ "kind": "free" }), "none"),
                spec("ppt_read", "ppt", json!({ "kind": "free" }), "none"),
            ],
            skipped: Vec::new(),
        };
        let names = |real| {
            Catalog::from_manifest(None, &m, real)
                .unwrap()
                .tools
                .iter()
                .map(|t| t.name().to_string())
                .collect::<Vec<_>>()
        };
        // 网页工具照清单，只有撞名的让给 Pith。出新文件的工具单独标出。
        assert_eq!(
            names(true),
            ["pdf_info", MATHPIX, MATHPIX_QUOTE, "word_edit", "web_extract", "ppt_read"]
        );
        assert_eq!(names(false), ["pdf_info", MATHPIX_QUOTE, "word_edit", "web_extract", "ppt_read"]);
        let c = Catalog::from_manifest(None, &m, false).unwrap();
        let w = c.get("word_edit").unwrap();
        assert!(w.writes && !w.read_only && !w.spec.description.contains("写进项目"));
        assert!(
            c.for_model(w, true)
                .1
                .pointer("/properties/save_as")
                .is_some()
        );
        assert!(
            c.for_model(c.get("pdf_info").unwrap(), true)
                .1
                .pointer("/properties/save_as")
                .is_none()
        );
        m.tools.retain(|t| t.spec.name != MATHPIX_QUOTE);
        assert!(Catalog::from_manifest(None, &m, true).unwrap().get(MATHPIX).is_none());
    }

    #[test]
    fn app_rules_keep_pith_names_and_allow_only_billable_paid_tools() {
        let paid = Cost::Metered { service: "Mathpix".into(), unit: "page".into(), usd_per_unit: 0.005 };
        let tavily = Cost::Metered { service: "tavily".into(), unit: "credit".into(), usd_per_unit: 0.008 };
        for real in [false, true] {
            assert!(!pith_offers("web_fetch", &Cost::Free, real, true));
            assert!(!pith_offers("web_find", &Cost::Free, real, true));
            assert!(!pith_offers("web_search", &Cost::Free, real, true));
            assert!(!pith_offers("web_papers", &Cost::Free, real, true));
            assert!(pith_offers("web_extract", &Cost::Free, real, true));
            assert_eq!(pith_offers("pdf_mathpix", &paid, real, true), real);
            assert!(!pith_offers("pdf_mathpix", &paid, real, false), "没有报价工具不给 Mathpix");
            assert!(!pith_offers("web_search", &paid, real, true));
            assert!(!pith_offers("web_papers", &paid, real, true));
            for name in ["web_paper", "web_citations", "web_paper_pdf", "web_crawl", "web_map"] {
                assert!(!pith_offers(name, &paid, real, true));
                assert!(!external_offers(name, &paid, real, true));
            }
            assert!(!pith_offers("web_tavily", &tavily, real, true));
            assert!(external_offers("web_fetch", &tavily, real, true), "外部各家有本机抓的 web_fetch");
            assert!(!external_offers("web_tavily", &tavily, real, true));
            assert!(!external_offers("web_search", &tavily, real, true));
            assert_eq!(external_offers("pdf_mathpix", &paid, real, true), real);
            assert!(!external_offers("pdf_mathpix", &paid, real, false), "没有报价工具不给 Mathpix");
        }
    }

    #[test]
    fn engine_defaults_match_pith_3_0() {
        let ledger = Some("off".to_string());
        for real in [true, false] {
            let Some(catalog) = installed_for_tests(real, ledger.clone()) else { return };
            let report = catalog.engine.as_ref().unwrap().callers(ledger.as_deref()).unwrap();
            // 引擎给 Pith 的默认开关（1.5.0 起网页只关 Tavily 那几个）叠上 Pith 自己的规矩
            let mut expected: Vec<_> = report.tools.iter().filter(|tool| {
                tool.callers["pith"].default && pith_offers(&tool.name, &tool.cost, real, true)
            }).map(|tool| tool.name.as_str()).collect();
            let mut actual: Vec<_> = catalog.tools.iter().map(Tool::name).collect();
            expected.sort_unstable();
            actual.sort_unstable();
            assert_eq!(actual, expected, "real={real}");
        }
    }

    #[test]
    fn pith_catalog_respects_the_switch_in_the_mock_data_dir() {
        let dir = crate::db::tests::temp_dir("pith-engine-switch");
        let ledger = ledger_of(&dir, false);
        assert_eq!(ledger.as_deref(), dir.to_str());
        let Some(catalog) = installed_for_tests(false, ledger.clone()) else { return };
        assert!(catalog.get("pdf_find").is_some());
        catalog.engine.unwrap().set_caller("pith", "pdf_find", false, ledger.as_deref()).unwrap();
        assert!(dir.join("engine/callers.json").is_file());
        assert!(load(false, ledger).get("pdf_find").is_none());
    }

    #[test]
    fn every_path_argument_is_a_file() {
        let slots = |name: &str, mut v: Value| file_slots(name, &mut v).into_iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>();
        assert_eq!(slots("word_compare", json!({ "old": "旧.docx", "new": "新.docx", "author": "x" })), ["新.docx", "旧.docx"]);
        assert_eq!(slots("word_image", json!({ "file": "a.docx", "ops": [{ "op": "insert", "src": "图/1.png", "para": 3 }, { "op": "delete", "image": 2 }] })), ["a.docx", "图/1.png"]);
        assert_eq!(slots("excel_image", json!({ "file": "a.xlsx", "add": [{ "path": "logo.png" }], "replace": [{ "path": "b.png" }] })), ["a.xlsx", "logo.png", "b.png"]);
        assert_eq!(slots("word_fill", json!({ "file": "模板.docx", "values": { "src": "不是文件" } })), ["模板.docx"]);
        let doc = json!({ "template": "t.docx", "doc": { "blocks": [{ "type": "picture", "src": "a.png", "width_pt": 1, "height_pt": 1 }, { "type": "paragraph", "inlines": [{ "type": "picture", "src": "b.png" }, { "type": "text", "src": "不是图" }] }] } });
        assert_eq!(slots("word_create", doc), ["t.docx", "a.png", "b.png"]);
    }

    #[test]
    fn ppt_file_slots_and_vision() {
        let slots = |name: &str, mut v: Value| file_slots(name, &mut v).into_iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>();
        assert_eq!(slots("ppt_create", json!({"template":"a.potx","pages":[{"objects":[{"picture":{"src":"a.png"}},{"picture":{"src":"b.jpg"}}]}]})), ["a.potx","a.png","b.jpg"]);
        assert_eq!(slots("ppt_object", json!({"file":"a.pptx","edits":[{"object":{"picture":{"src":"c.png"}}}]})), ["a.pptx","c.png"]);
        for name in ["ppt_readback", "word_readback"] {
            assert_eq!(slots(name, json!({"file":"a","original":"b"})), ["a","b"]);
        }
        let c = Catalog::from_manifest(None, &built_in_manifest(), true).unwrap();
        let pages = c.get("ppt_pages").unwrap();
        assert!(Catalog::offered(pages, false));
        assert_eq!(pages.spec.params["properties"]["limit"]["default"], 4);
        assert_eq!(pages.spec.params["properties"]["limit"]["maximum"], 4);
        assert_eq!(pages.spec.params["properties"]["max_side"]["maximum"], MAX_SIDE);
        let (description, params) = c.for_model(pages, false);
        assert!(description.starts_with("只做体检"));
        for k in ["show", "limit", "max_side", "format"] { assert!(params["properties"].get(k).is_none()); }
        assert!(c.for_model(c.get("ppt_read").unwrap(), false).1["properties"].get("images").is_none());
        assert_eq!(page_of("ppt_pages", "报告-2026-12.jpg"), Some(12));
        assert_eq!(page_of("ppt_pages", "报告-总览-1-12.jpg"), None);
        assert_eq!(page_of("pdf_render", "page-12.jpg"), Some(12));
    }

    #[test]
    fn word_writers_sign_as_pith_and_page_images_need_vision() {
        let m = Manifest {
            version: "9.9.9".into(),
            features: Map::new(),
            tools: ["word_edit", "word_comment", "word_compare", "word_revise", "word_pages"]
                .iter()
                .map(|n| {
                    let mut s = spec(n, "word", json!({ "kind": "free" }), if *n == "word_pages" { "none" } else { "new_bytes" });
                    s.spec.params = json!({ "type": "object", "properties": { "file": { "type": "string" }, "author": { "type": "string" } } });
                    s
                })
                .collect(),
            skipped: Vec::new(),
        };
        let c = Catalog::from_manifest(None, &m, true).unwrap();
        for n in ["word_edit", "word_comment", "word_compare"] {
            assert_eq!(c.overrides[n].defaults.as_ref().unwrap()["author"], crate::pdf::app_name(), "{n}");
        }
        assert!(c.overrides.get("word_revise").is_none_or(|o| o.defaults.is_none()));
        let pages = c.get("word_pages").unwrap();
        assert!(Catalog::offered(pages, true) && !Catalog::offered(pages, false));
    }

    #[test]
    fn an_override_that_no_longer_fits_is_dropped_alone() {
        // 引擎把 pdf_read 的参数改了（没有 max_images 了）：Pith 给它的默认值对不上，只丢这一条
        let m = Manifest { version: "9.9.9".into(), features: Map::new(), tools: vec![spec("pdf_read", "pdf", json!({ "kind": "free" }), "none"), spec("txt_read", "txt", json!({ "kind": "free" }), "none")], skipped: Vec::new() };
        let c = Catalog::from_manifest(None, &m, true).unwrap();
        assert_eq!(c.tools.len(), 2);
        assert!(!c.overrides.contains_key("pdf_read"));
        assert_eq!(c.get("txt_read").unwrap().spec.description, "说明");
    }

    #[test]
    fn confirm_always_distinguishes_subagent_from_owner_refusal() {
        let Some(installed) = installed_for_tests(false, Some("off".into())) else {
            return;
        };
        let mut s = spec("pdf_redact", "pdf", json!({ "kind": "free" }), "new_bytes");
        s.spec.confirm = engine_core::tool::Confirm::Always;
        let m = Manifest { version: "9.9.9".into(), features: Map::new(), tools: vec![s], skipped: Vec::new() };
        let catalog = Catalog::from_manifest(installed.engine, &m, false).unwrap();
        let dir = crate::db::tests::temp_dir("engine-confirm-copy");
        let pdf = dir.join("a.pdf");
        std::fs::write(&pdf, b"%PDF").unwrap();
        let caller = Caller {
            catalog: Arc::new(catalog),
            resolve: Box::new(move |_| Ok(pdf.clone())),
            mathpix: Box::new(|| None),
            meter: None,
            images: dir.join("images"),
            ledger: Some("off".into()),
        };
        let sub = caller.call("pdf_redact", &json!({ "file": "a.pdf" }), false, &|| false, None).unwrap_err();
        assert!(sub.contains("这一步要站主确认") && sub.contains("子代理做不了") && sub.contains("由主模型来问"), "{sub}");
        assert!(!sub.contains("站主没让做") && !sub.contains("站主没答应"), "{sub}");

        let denied = caller.call("pdf_redact", &json!({ "file": "a.pdf" }), false, &|| false, Some(&|_| false)).unwrap_err();
        assert!(denied.contains("站主没让做 pdf_redact"), "{denied}");
    }

    /// 确认卡出来期间附件原路径被换掉：卡回来以后再过一遍附件的边界，过不了、指到别处的都不调
    #[test]
    fn attachments_are_checked_again_after_the_confirm_card() {
        use std::sync::atomic::{AtomicU8, Ordering};
        let Some(installed) = installed_for_tests(false, Some("off".into())) else {
            return;
        };
        let mut s = spec("pdf_redact", "pdf", json!({ "kind": "free" }), "new_bytes");
        s.spec.confirm = engine_core::tool::Confirm::Always;
        let m = Manifest { version: "9.9.9".into(), features: Map::new(), tools: vec![s], skipped: Vec::new() };
        let catalog = Arc::new(Catalog::from_manifest(installed.engine, &m, false).unwrap());
        let dir = crate::db::tests::temp_dir("engine-confirm-recheck");
        let pdf = dir.join("a.pdf");
        std::fs::write(&pdf, b"%PDF").unwrap();
        // 0：没换；1：换成禁区（附件检查报错）；2：换成别的文件
        let mode = Arc::new(AtomicU8::new(0));
        let swapped = Arc::new(AtomicU8::new(0));
        let (seen, other) = (swapped.clone(), dir.join("b.pdf"));
        let caller = Caller {
            catalog,
            resolve: Box::new(move |_| match seen.load(Ordering::SeqCst) {
                0 => Ok(pdf.clone()),
                1 => Err("附件「a.pdf」读不了。这个位置的文件不能附进对话。".into()),
                _ => Ok(other.clone()),
            }),
            mathpix: Box::new(|| None),
            meter: None,
            images: dir.join("images"),
            ledger: Some("off".into()),
        };
        for (m, said) in [(1, "不能附进对话"), (2, "ATT-1 在确认期间变了")] {
            mode.store(m, Ordering::SeqCst);
            swapped.store(0, Ordering::SeqCst);
            let ask = |_: &crate::harness::AskCard| {
                swapped.store(mode.load(Ordering::SeqCst), Ordering::SeqCst);
                true
            };
            let err = caller.call("pdf_redact", &json!({ "file": "ATT-1" }), false, &|| false, Some(&ask)).unwrap_err();
            assert!(err.contains(said), "{err}");
        }
    }

    #[test]
    fn paid_denied_retries_once_and_asks() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::db::tests::temp_dir("engine-denied");
        let bin = dir.join("engine");
        let counter = dir.join("calls");
        let script = format!(r#"#!/bin/sh
cat >/dev/null
if [ "$2" = "pdf_mathpix_quote" ]; then
  echo '{{"text":"","data":{{"usd":0.01,"ask":false}}}}'
elif [ ! -e '{}' ]; then
  touch '{}'
  echo '{{"error":{{"kind":"denied","message":"余量不足","hint":"","retry":false}}}}'
  exit 1
else
  if [ -e '{}' ]; then
    echo '{{"error":{{"kind":"denied","message":"仍然不足","hint":"","retry":false}}}}'
    exit 1
  fi
  echo '{{"why":"余额变化"}}'
  exit 3
fi
"#, counter.display(), counter.display(), dir.join("again").display());
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let catalog = Catalog::from_manifest(Some(Engine::at(&bin)), &built_in_manifest(), true).unwrap();
        let path = dir.join("a.pdf");
        std::fs::write(&path, b"%PDF").unwrap();
        let caller = Caller {
            catalog: Arc::new(catalog), resolve: Box::new(move |_| Ok(path.clone())),
            mathpix: Box::new(|| Some("a:b".into())), meter: None, images: dir.join("images"), ledger: Some("off".into()),
        };
        let asked = std::cell::Cell::new(0);
        let error = caller.call(MATHPIX, &json!({"file":"PDF-1","pages":[1]}), false, &|| false, Some(&|_| {
            asked.set(asked.get() + 1); false
        })).unwrap_err();
        assert_eq!(asked.get(), 1);
        assert!(error.contains("没答应"), "{error}");
        std::fs::remove_file(&counter).unwrap();
        std::fs::write(dir.join("again"), b"").unwrap();
        let error = caller.call(MATHPIX, &json!({"file":"PDF-1","pages":[1]}), false, &|| false, None).unwrap_err();
        assert!(error.contains("仍然不足"), "{error}");
    }

    /// 本机识别排队：两路同时调 `pdf_ocr`（假的 `engine`，记下每次起止），一个完了另一个才起；
    /// 排队时叫停的不调；不识别的工具（`pdf_info`、关了 `ocr` 的 `pdf_read`）不排
    #[test]
    fn local_ocr_calls_run_one_at_a_time() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::db::tests::temp_dir("engine-ocr-turn");
        let log = dir.join("calls.log");
        let bin = dir.join("engine");
        std::fs::write(&bin, format!(
            "#!/bin/sh\ncat > /dev/null\necho \"start $2\" >> '{log}'\nsleep 0.3\necho \"end $2\" >> '{log}'\necho '{{\"text\":\"识别好了\",\"data\":{{}}}}'\n",
            log = log.display(),
        )).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let catalog = Catalog::from_manifest(Some(Engine::at(&bin)), &built_in_manifest(), true).unwrap();
        let pdf = dir.join("a.pdf");
        std::fs::write(&pdf, b"%PDF").unwrap();
        let caller = Caller {
            catalog: Arc::new(catalog),
            resolve: Box::new(move |_| Ok(pdf.clone())),
            mathpix: Box::new(|| None),
            meter: None,
            images: dir.join("images"),
            ledger: Some("off".into()),
        };
        let ocr = || caller.call("pdf_ocr", &json!({ "file": "PDF-1", "pages": [1] }), false, &|| false, None).map(|s| s.text);
        let (a, b) = std::thread::scope(|s| {
            let a = s.spawn(ocr);
            let b = s.spawn(ocr);
            (a.join().unwrap(), b.join().unwrap())
        });
        assert_eq!((a.unwrap(), b.unwrap()), ("识别好了".into(), "识别好了".into()));
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines, ["start pdf_ocr", "end pdf_ocr", "start pdf_ocr", "end pdf_ocr"], "一个完了另一个才起");

        // 前一个还在识别：排队时叫停的不调
        let turn = ocr_turn("pdf_ocr", &json!({}), &|| false).unwrap();
        assert!(turn.is_some());
        let stopped = caller.call("pdf_ocr", &json!({ "file": "PDF-1", "pages": [1] }), false, &|| true, None).unwrap_err();
        assert!(stopped.contains("已叫停"), "{stopped}");
        // 不识别的不排
        assert!(ocr_turn("pdf_info", &json!({}), &|| true).unwrap().is_none());
        assert!(ocr_turn("pdf_read", &json!({ "ocr": false }), &|| true).unwrap().is_none());
        drop(turn);
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 4, "叫停的那次没起 engine");
    }
}
