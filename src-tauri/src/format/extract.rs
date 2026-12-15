//! 排版第一步的确定性部分：读规范文档、核对逐字摘录、按表换算数值、校验设置、由要求清单合成 `Spec`。
//!
//! 规范文档是资料，不是指令。文档没规定的属性不进规范，排版器就不改它；
//! 几处必须有确定值的由 [`defaults`] 按固定规矩补上，单独标为「排版程序的默认做法」。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use engine_word::checks;
use engine_word::outline;
use engine_word::package::Package;
use engine_word::spec::{HeadingStyle, Spec, TextStyle, TocStyle};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// 要求文档合计最多读这么多字（三份真实规范约 4.4 万字）；超过就拒绝，不悄悄截断
pub const MAX_DOC_CHARS: usize = 300_000;
/// 一次 `read` 默认交回的最多字数（长的按 `offset` 分段取）
pub const READ_PAGE_CHARS: usize = 24_000;

// ---------- 要求文档 ----------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceDoc {
    /// R1、R2……清单里的出处用它指文档
    pub label: String,
    pub name: String,
    pub chars: usize,
    pub sha256: String,
    pub text: String,
}

/// 存进规范文件的文档摘要（不存全文，核对用）
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DocMeta {
    pub label: String,
    pub name: String,
    pub chars: usize,
    pub sha256: String,
}

impl From<&SourceDoc> for DocMeta {
    fn from(d: &SourceDoc) -> Self {
        DocMeta { label: d.label.clone(), name: d.name.clone(), chars: d.chars, sha256: d.sha256.clone() }
    }
}

pub(crate) fn read_text(path: &Path) -> Result<String, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = || std::fs::read(path).map_err(|e| format!("读不了 {name}：{e}"));
    match ext.as_str() {
        "docx" => {
            let pkg = Package::read(&bytes()?).map_err(|e| format!("{name} 不是有效的 .docx：{e}"))?;
            outline::doc_text(&pkg).map_err(|e| format!("读不了 {name}：{e}"))
        }
        "txt" | "md" => engine_txt::decode(&bytes()?, None).map(|d| d.text).map_err(|e| format!("读不了 {name}：{e}")),
        "doc" | "rtf" => {
            let o = Command::new("/usr/bin/textutil").args(["-convert", "txt", "-stdout"]).arg(path).output().map_err(|e| format!("无法运行 textutil：{e}"))?;
            if !o.status.success() {
                return Err(format!("读不了 {name}：{}", String::from_utf8_lossy(&o.stderr).trim()));
            }
            Ok(String::from_utf8_lossy(&o.stdout).into_owned())
        }
        "pdf" => {
            let pages = crate::pdf::pages(&bytes()?, 0, &AtomicBool::new(false)).map_err(|e| format!("读不了 {name}：{e}"))?;
            let text = pages.pages.into_iter().map(|p| p.text).filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join("\n\n");
            Ok(text)
        }
        _ => Err(format!("不支持 {name} 这种文件。可以用 .docx、.doc、.rtf、.txt、.md、.pdf。")),
    }
}

/// 读入要求文档，按给的顺序标成 R1、R2……
pub fn load_docs<P: AsRef<Path>>(paths: &[P]) -> Result<Vec<SourceDoc>, String> {
    if paths.is_empty() {
        return Err("还没有给规范文档。".into());
    }
    let mut docs = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        let path = p.as_ref();
        let raw = read_text(path)?;
        let mut text = String::new();
        let mut blank = 0;
        for line in raw.lines() {
            let line = line.trim_end();
            if line.trim().is_empty() {
                blank += 1;
                if blank > 1 {
                    continue;
                }
            } else {
                blank = 0;
            }
            text.push_str(line);
            text.push('\n');
        }
        let text = text.trim().to_string();
        if text.chars().filter(|c| !c.is_whitespace()).count() < 20 {
            return Err(format!("{} 里几乎没有文字（扫描件或空文档？）", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
        }
        docs.push(SourceDoc {
            label: format!("R{}", i + 1),
            name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            chars: text.chars().count(),
            sha256: Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect(),
            text,
        });
    }
    let total: usize = docs.iter().map(|d| d.chars).sum();
    if total > MAX_DOC_CHARS {
        return Err(format!("要求文档合计 {total} 字，超过一次能处理的 {MAX_DOC_CHARS} 字。请只选与排版格式有关的文档。"));
    }
    Ok(docs)
}

// ---------- 清单的数据结构 ----------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Certainty {
    /// 明文：规范正文写明
    Explicit,
    /// 只在模板里出现
    Template,
    /// 推断补全
    Inferred,
    /// 未规定
    Unspecified,
}

impl Certainty {
    pub fn label(self) -> &'static str {
        match self {
            Certainty::Explicit => "明文",
            Certainty::Template => "模板",
            Certainty::Inferred => "推断",
            Certainty::Unspecified => "未规定",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Handling {
    /// 自动应用
    Auto,
    /// 要改内容或结构（这一版不做）
    Structure,
    /// 只检查不改
    Check,
    /// 不动（学校统一格式、需本人完成）
    Keep,
}

impl Handling {
    pub fn label(self) -> &'static str {
        match self {
            Handling::Auto => "自动",
            Handling::Structure => "结构",
            Handling::Check => "检查",
            Handling::Keep => "不动",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub doc: String,
    pub section: String,
    pub quote: String,
    /// 摘录在原文里原样找到了（Rust 核对，不是模型说的）
    #[serde(default)]
    pub verified: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub target: String,
    pub prop: String,
    pub value: String,
    /// 值读不懂（不进规范）
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CheckSpec {
    pub kind: checks::Kind,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Requirement {
    pub id: String,
    pub group: String,
    pub text: String,
    pub sources: Vec<Source>,
    pub certainty: Certainty,
    pub handling: Handling,
    pub note: String,
    pub settings: Vec<Setting>,
    pub check: Option<CheckSpec>,
    /// 用户可以关掉某条要求（或勾掉推断项）：它的设置就不进规范
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

// ---------- 对象与属性表 ----------

pub const TARGETS: &[(&str, &str)] = &[
    ("page", "页面"),
    ("body", "正文"),
    ("heading1", "一级标题"),
    ("heading2", "二级标题"),
    ("heading3", "三级标题"),
    ("heading4", "四级标题"),
    ("caption", "图题、表题"),
    ("table_text", "表内文字"),
    ("figure", "图片所在段落"),
    ("footnote", "脚注"),
    ("bibliography", "参考文献表"),
    ("header_footer", "页眉页脚文字"),
    ("toc", "目录"),
    ("header", "页眉内容"),
    ("page_number", "页码"),
    ("layout", "版式"),
    ("table", "表格"),
    ("footnote_number", "脚注编号"),
];

pub const PROPS: &[(&str, &str)] = &[
    ("paper", "纸张"),
    ("margin_top", "上边距"),
    ("margin_bottom", "下边距"),
    ("margin_left", "左边距"),
    ("margin_right", "右边距"),
    ("gutter", "装订线"),
    ("header_distance", "页眉距边界"),
    ("footer_distance", "页脚距边界"),
    ("font_east_asia", "中文字体"),
    ("font_latin", "西文字体"),
    ("size", "字号"),
    ("bold", "加粗"),
    ("color", "颜色"),
    ("align", "对齐"),
    ("line_spacing", "行距（倍数）"),
    ("line_spacing_exact", "行距（固定值）"),
    ("space_before", "段前"),
    ("space_after", "段后"),
    ("first_line_indent", "首行缩进（字符）"),
    ("page_break_before", "段前分页"),
    ("tight_after_parent", "紧跟上一级标题时段前不空"),
    ("single_left", "单面 · 左"),
    ("single_center", "单面 · 中"),
    ("single_right", "单面 · 右"),
    ("odd_left", "双面奇数页 · 左"),
    ("odd_center", "双面奇数页 · 中"),
    ("odd_right", "双面奇数页 · 右"),
    ("even_left", "双面偶数页 · 左"),
    ("even_center", "双面偶数页 · 中"),
    ("even_right", "双面偶数页 · 右"),
    ("rule", "页眉下的横线"),
    ("front_format", "前置部分的数字"),
    ("body_format", "正文的数字"),
    ("body_on_odd_page", "正文从奇数页开始"),
    ("duplex_from_pages", "多少页起双面印制"),
    ("three_line", "三线表"),
    ("format", "编号形式"),
    ("restart", "重新编号"),
];

const PAGE_PROPS: &[&str] = &["paper", "margin_top", "margin_bottom", "margin_left", "margin_right", "gutter", "header_distance", "footer_distance"];
const TEXT_PROPS: &[&str] = &["font_east_asia", "font_latin", "size", "bold", "color", "align", "line_spacing", "line_spacing_exact", "space_before", "space_after", "first_line_indent", "page_break_before"];
const HEADER_PROPS: &[&str] = &["single_left", "single_center", "single_right", "odd_left", "odd_center", "odd_right", "even_left", "even_center", "even_right", "rule"];

/// 一个对象能有哪些属性
fn props_of(target: &str) -> Vec<&'static str> {
    match target {
        "page" => PAGE_PROPS.to_vec(),
        "header" => HEADER_PROPS.to_vec(),
        "page_number" => vec!["align", "front_format", "body_format"],
        "layout" => vec!["body_on_odd_page", "duplex_from_pages"],
        "table" => vec!["three_line"],
        "footnote_number" => vec!["format", "restart"],
        "heading2" | "heading3" | "heading4" => TEXT_PROPS.iter().copied().chain(["tight_after_parent"]).collect(),
        _ => TEXT_PROPS.to_vec(),
    }
}

pub fn label_of(table: &[(&str, &str)], key: &str) -> String {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string()).unwrap_or_else(|| key.to_string())
}

/// 要求条目的 JSON Schema（给工具定义用）
pub fn requirement_item_schema() -> Value {
    let targets: Vec<&str> = TARGETS.iter().map(|t| t.0).chain(["normal", "heading 1", "heading 2", "heading 3", "heading 4"]).collect();
    let props: Vec<&str> = PROPS.iter().map(|p| p.0).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["id", "group", "text", "sources", "certainty", "handling", "note", "settings", "check"],
        "properties": {
            "id": { "type": "string" },
            "group": { "type": "string" },
            "text": { "type": "string" },
            "sources": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["doc", "section", "quote"],
                    "properties": {
                        "doc": { "type": "string" },
                        "section": { "type": "string" },
                        "quote": { "type": "string" }
                    }
                }
            },
            "certainty": { "type": "string", "enum": ["explicit", "template", "inferred", "unspecified"] },
            "handling": { "type": "string", "enum": ["auto", "structure", "check", "keep"] },
            "note": { "type": "string" },
            "settings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["target", "prop", "value"],
                    "properties": {
                        "target": { "type": "string", "enum": targets },
                        "prop": { "type": "string", "enum": props },
                        "value": { "description": "字符串或数字。长度带单位，字号和段距可写磅数。" }
                    }
                }
            },
            "check": {
                "type": "object",
                "additionalProperties": false,
                "required": ["kind", "min", "max"],
                "properties": {
                    "kind": { "type": "string", "enum": ["none", "abstract_zh_chars", "keywords_count", "references_count", "caption_by_chapter"] },
                    "min": { "description": "下限，数值或字符串。" },
                    "max": { "description": "上限，数值或字符串。" }
                }
            }
        }
    })
}

/// 设置项的 JSON Schema（给 `set` 动作和工具定义用）
pub fn setting_item_schema() -> Value {
    let targets: Vec<&str> = TARGETS.iter().map(|t| t.0).chain(["normal", "heading 1", "heading 2", "heading 3", "heading 4"]).collect();
    let props: Vec<&str> = PROPS.iter().map(|p| p.0).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["target", "prop", "value"],
        "properties": {
            "target": { "type": "string", "enum": targets },
            "prop": { "type": "string", "enum": props },
            "value": { "description": "字符串或数字。长度带单位，字号和段距可写磅数。" }
        }
    })
}

// ---------- 核对模型交来的清单 ----------

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawSource {
    pub doc: String,
    #[serde(default)]
    pub section: String,
    pub quote: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawSetting {
    pub target: String,
    pub prop: String,
    #[serde(deserialize_with = "setting_value")]
    pub value: String,
}

fn setting_value<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    match Value::deserialize(d)? {
        Value::String(s) => Ok(s),
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        value => Err(serde::de::Error::custom(format!("值须写字符串、数字或 true/false，收到 {value}"))),
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawCheck {
    #[serde(default)]
    pub kind: String,
    #[serde(default, deserialize_with = "setting_value")]
    pub min: String,
    #[serde(default, deserialize_with = "setting_value")]
    pub max: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawRequirement {
    pub id: String,
    pub group: String,
    pub text: String,
    #[serde(default)]
    pub sources: Vec<RawSource>,
    pub certainty: Certainty,
    pub handling: Handling,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub settings: Vec<RawSetting>,
    #[serde(default)]
    pub check: Option<RawCheck>,
}

/// 去掉空白、统一引号标点后比较：Word 转出的文字里空格、全半角引号常和看到的不一样
fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{feff}')
        .map(|c| match c {
            '“' | '”' | '„' | '＂' => '"',
            '‘' | '’' | '＇' => '\'',
            '（' => '(',
            '）' => ')',
            '：' => ':',
            '；' => ';',
            '，' => ',',
            c => c,
        })
        .collect()
}

/// 摘录是否在那份文档里原样出现
pub fn quote_found(docs: &[SourceDoc], doc: &str, quote: &str) -> bool {
    let q = normalize(quote);
    q.chars().count() >= 4 && docs.iter().find(|d| d.label.eq_ignore_ascii_case(doc.trim())).is_some_and(|d| normalize(&d.text).contains(&q))
}

fn number(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() { None } else { t.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0) }
}

/// 核对模型交来的要求清单：逐条核对摘录、设置值、编号和检查项。
/// 有任何核对不上的地方全部列出来退回，不静默丢弃。
pub fn validate_requirements(raw: Vec<RawRequirement>, docs: &[SourceDoc]) -> Result<Vec<Requirement>, String> {
    if raw.is_empty() {
        return Err("要求清单为空，请至少提炼一条要求。".into());
    }
    let mut errors = Vec::new();
    let mut seen = BTreeSet::new();
    let mut requirements = Vec::new();
    for (i, r) in raw.into_iter().enumerate() {
        let id = r.id.trim().to_string();
        if id.is_empty() {
            errors.push(format!("第 {} 条要求的编号为空。", i + 1));
            continue;
        }
        if !seen.insert(id.clone()) {
            errors.push(format!("要求编号「{id}」重复。"));
            continue;
        }
        let text = r.text.trim().to_string();
        if text.is_empty() {
            errors.push(format!("{id} 的说明文字为空。"));
        }
        if matches!(r.certainty, Certainty::Explicit | Certainty::Template) && r.sources.is_empty() {
            errors.push(format!("{id} 标为「{}」，必须给出原文出处和逐字摘录。", r.certainty.label()));
        }
        let mut sources = Vec::new();
        for s in r.sources {
            let doc = s.doc.trim().to_string();
            let section = s.section.trim().to_string();
            let quote = s.quote.trim().to_string();
            if !quote_found(docs, &doc, &quote) {
                errors.push(format!("{id} 的摘录在 {doc} 原文里找不到：「{quote}」"));
            }
            sources.push(Source { doc, section, quote, verified: true });
        }
        if r.certainty == Certainty::Unspecified && r.handling == Handling::Auto {
            errors.push(format!("{id} 的 certainty=unspecified 不能用 handling=auto，请用 keep。"));
        }
        if r.handling != Handling::Auto && !r.settings.is_empty() {
            errors.push(format!("{id} 处理方式是「{}」，不能带 settings。", r.handling.label()));
        }
        if r.handling == Handling::Auto && r.settings.is_empty() {
            errors.push(format!("{id} 标为「自动」但没有给任何设置。"));
        }
        let mut settings = Vec::new();
        for s in r.settings {
            let target = target_key(&s.target);
            let val = s.value.trim().to_string();
            if let Err(e) = parse_setting(&s.target, &s.prop, &val) {
                errors.push(format!("{id} 的设置「{} · {} = {val}」不对：{e}", label_of(TARGETS, &s.target), label_of(PROPS, &s.prop)));
            }
            settings.push(Setting { target, prop: s.prop, value: val, error: None });
        }
        let check = match r.check {
            None => None,
            Some(c) => match c.kind.trim() {
                "" | "none" => None,
                k if r.handling == Handling::Check => match serde_json::from_value::<checks::Kind>(Value::String(k.to_string())) {
                    Ok(checks::Kind::WordCount) | Err(_) => {
                        errors.push(format!("{id} 不认识检查项「{k}」。"));
                        None
                    }
                    Ok(kind) => {
                        let min = number(&c.min);
                        let max = number(&c.max);
                        for (field, raw, parsed) in [("min", &c.min, min), ("max", &c.max, max)] {
                            if !raw.trim().is_empty() && parsed.is_none() {
                                errors.push(format!("{id} 的 check.{field}「{raw}」须为非负数字。"));
                            }
                        }
                        if matches!((min, max), (Some(a), Some(b)) if a > b) {
                            errors.push(format!("{id} 的 check.min 大于 check.max。"));
                        }
                        Some(CheckSpec { kind, min, max })
                    }
                },
                k => {
                    errors.push(format!("{id} 不是「检查」却写了 check.kind = {k}。"));
                    None
                }
            },
        };
        requirements.push(Requirement { id, group: r.group.trim().to_string(), text, sources, certainty: r.certainty, handling: r.handling, note: r.note.trim().to_string(), settings, check, enabled: true });
    }
    if !errors.is_empty() {
        return Err(format!("要求清单有 {} 处核对不过：\n- {}", errors.len(), errors.join("\n- ")));
    }
    Ok(requirements)
}

/// 一条要求的设置拼成白话（改库卡的 `after`、摘要用）
pub fn settings_summary(settings: &[Setting]) -> String {
    settings
        .iter()
        .map(|s| {
            let shown = parse_setting(&s.target, &s.prop, &s.value).map(|p| p.display(&s.prop)).unwrap_or_else(|_| s.value.clone());
            format!("{}·{}={shown}", label_of(TARGETS, &s.target), label_of(PROPS, &s.prop))
        })
        .collect::<Vec<_>>()
        .join("，")
}

// ---------- 数值换算（确定性的表，不由模型算） ----------

const SIZES: &[(&str, f64)] = &[
    ("初号", 42.0),
    ("小初", 36.0),
    ("一号", 26.0),
    ("小一", 24.0),
    ("二号", 22.0),
    ("小二", 18.0),
    ("三号", 16.0),
    ("小三", 15.0),
    ("四号", 14.0),
    ("小四", 12.0),
    ("五号", 10.5),
    ("小五", 9.0),
    ("六号", 7.5),
    ("小六", 6.5),
    ("七号", 5.5),
    ("八号", 5.0),
];

/// 「30mm」「2.5 cm」「20磅」→（数值，单位）。单位：mm / cm / pt
fn quantity(s: &str) -> Option<(f64, &'static str)> {
    let t = s.trim().to_lowercase().replace(' ', "");
    for (suffix, unit) in [("mm", "mm"), ("毫米", "mm"), ("cm", "cm"), ("厘米", "cm"), ("pt", "pt"), ("磅", "pt"), ("inch", "in"), ("in", "in"), ("英寸", "in")] {
        if let Some(n) = t.strip_suffix(suffix) {
            return n.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).map(|v| (v, unit));
        }
    }
    None
}

fn length_cm(s: &str) -> Result<f64, String> {
    match quantity(s) {
        Some((v, "mm")) => Ok(v / 10.0),
        Some((v, "cm")) => Ok(v),
        Some((v, "in")) => Ok(v * 2.54),
        Some((v, _)) => Ok(v * 2.54 / 72.0),
        None => Err("长度要带单位，如 30mm、2.5cm、1in".into()),
    }
    .and_then(|cm| if cm <= 20.0 { Ok((cm * 1000.0_f64).round() / 1000.0) } else { Err("长度超出页面".into()) })
}

fn points(s: &str) -> Result<f64, String> {
    match quantity(s) {
        Some((v, "pt")) => Ok(v),
        Some((v, "mm")) => Ok(v * 72.0 / 25.4),
        Some((v, "in")) => Ok(v * 72.0),
        Some((v, _)) => Ok(v * 72.0 / 2.54),
        None => s.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).ok_or_else(|| "要写磅值，如 20pt".to_string()),
    }
    .and_then(|pt| if pt <= 400.0 { Ok((pt * 100.0_f64).round() / 100.0) } else { Err("数值太大".into()) })
}

pub fn size_pt(s: &str) -> Result<f64, String> {
    let t = s.trim().replace(' ', "");
    if let Some((_, pt)) = SIZES.iter().find(|(name, _)| t == *name || t == name.trim_end_matches('号')) {
        return Ok(*pt);
    }
    points(&t).and_then(|pt| if (4.0..=72.0).contains(&pt) { Ok(pt) } else { Err("字号不在 4–72 磅之间".into()) }).map_err(|_| "字号写成「小四」「三号」或「12pt」".to_string())
}

fn boolean(s: &str) -> Result<bool, String> {
    match s.trim().to_lowercase().as_str() {
        "true" | "是" => Ok(true),
        "false" | "否" => Ok(false),
        _ => Err("只能是 true 或 false".into()),
    }
}

/// 读懂的设置值
#[derive(Clone, Debug, PartialEq)]
pub enum Parsed {
    Text(String),
    Number(f64),
    Flag(bool),
}

impl Parsed {
    /// 给人看的值（「12 磅」「3 cm」）
    pub fn display(&self, prop: &str) -> String {
        let num = |v: &f64| if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v}") };
        match (self, prop) {
            (Parsed::Number(v), "size" | "line_spacing_exact" | "space_before" | "space_after") => format!("{} 磅", num(v)),
            (Parsed::Number(v), "line_spacing") => format!("{} 倍", num(v)),
            (Parsed::Number(v), "first_line_indent") => format!("{} 字符", num(v)),
            (Parsed::Number(v), "duplex_from_pages") => format!("{} 页", num(v)),
            (Parsed::Number(v), _) => format!("{} cm", num(v)),
            (Parsed::Flag(b), _) => if *b { "是" } else { "否" }.to_string(),
            (Parsed::Text(t), "front_format" | "body_format") => match t.as_str() {
                "upper_roman" => "大写罗马数字（Ⅰ、Ⅱ）",
                "lower_roman" => "小写罗马数字（ⅰ、ⅱ）",
                _ => "阿拉伯数字（1、2）",
            }
            .to_string(),
            (Parsed::Text(t), "format") => if t == "circled" { "带圈数字（①②③）" } else { "阿拉伯数字" }.to_string(),
            (Parsed::Text(t), "restart") => match t.as_str() {
                "each_page" => "每页重新编号",
                "each_section" => "每节重新编号",
                _ => "连续编号",
            }
            .to_string(),
            (Parsed::Text(t), "align") => match t.as_str() {
                "left" => "居左",
                "center" => "居中",
                "right" => "居右",
                _ => "两端对齐",
            }
            .to_string(),
            (Parsed::Text(t), _) => t.clone(),
        }
    }
}

/// 规范允许使用计划里的同义角色名。
pub(super) fn target_key(target: &str) -> String {
    let key = target.trim().to_ascii_lowercase();
    match key.as_str() {
        "normal" => "body".into(),
        "heading 1" | "heading 2" | "heading 3" | "heading 4" => key.replace(' ', ""),
        _ => key,
    }
}

pub fn parse_setting(target: &str, prop: &str, value: &str) -> Result<Parsed, String> {
    let key = target_key(target);
    let target = key.as_str();
    if !TARGETS.iter().any(|t| t.0 == target) {
        return Err(format!("target「{target}」不认识。可选：{}", TARGETS.iter().map(|t| t.0).collect::<Vec<_>>().join("、")));
    }
    let allowed = props_of(target);
    if !allowed.contains(&prop) {
        return Err(format!("target「{target}」的 prop「{prop}」不认识。可选：{}", allowed.join("、")));
    }
    let v = value.trim();
    let one_of = |table: &[(&str, &[&str])], hint: &str| -> Result<Parsed, String> {
        let low = v.to_lowercase();
        table.iter().find(|(_, names)| names.contains(&low.as_str())).map(|(k, _)| Parsed::Text(k.to_string())).ok_or_else(|| hint.to_string())
    };
    match prop {
        "align" if target == "page_number" => one_of(&[("left", &["left", "居左", "左"]), ("center", &["center", "居中", "中"]), ("right", &["right", "居右", "右"])], "页码位置只能是 left / center / right"),
        "single_left" | "single_center" | "single_right" | "odd_left" | "odd_center" | "odd_right" | "even_left" | "even_center" | "even_right" => {
            if v.is_empty() || v.chars().count() > 80 || v.contains(['\n', '\t']) {
                Err("页眉文字空着、太长或带换行".into())
            } else {
                Ok(Parsed::Text(v.to_string()))
            }
        }
        "rule" | "body_on_odd_page" | "three_line" | "tight_after_parent" => boolean(v).map(Parsed::Flag),
        "front_format" | "body_format" => one_of(
            &[("upper_roman", &["upper_roman", "大写罗马数字", "罗马数字", "roman"]), ("lower_roman", &["lower_roman", "小写罗马数字"]), ("decimal", &["decimal", "阿拉伯数字", "arabic"])],
            "页码的数字形式只能是 upper_roman / lower_roman / decimal",
        ),
        "duplex_from_pages" => v.trim_end_matches('页').trim().parse::<f64>().ok().filter(|x| (1.0..=2000.0).contains(x) && x.fract() == 0.0).map(Parsed::Number).ok_or_else(|| "写页数，如 30".to_string()),
        "format" => one_of(&[("circled", &["circled", "带圈数字", "①②③", "圈码"]), ("decimal", &["decimal", "阿拉伯数字"])], "脚注编号形式只能是 circled（①②③）/ decimal"),
        "restart" => one_of(&[("each_page", &["each_page", "每页"]), ("each_section", &["each_section", "每节"]), ("continuous", &["continuous", "连续"])], "脚注重新编号只能是 each_page / each_section / continuous"),
        "paper" => one_of(&[("A4", &["a4"]), ("Letter", &["letter"]), ("Legal", &["legal"])], "纸张可选 A4、Letter、Legal"),
        "margin_top" | "margin_bottom" | "margin_left" | "margin_right" | "gutter" | "header_distance" | "footer_distance" => length_cm(v).map(Parsed::Number),
        "font_east_asia" | "font_latin" => {
            if v.is_empty() || v.chars().count() > 40 {
                Err("字体名空着或太长".into())
            } else {
                Ok(Parsed::Text(v.to_string()))
            }
        }
        "size" => size_pt(v).map(Parsed::Number),
        "bold" | "page_break_before" => boolean(v).map(Parsed::Flag),
        "color" => {
            let hex = v.trim_start_matches('#').to_uppercase();
            if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) { Ok(Parsed::Text(hex)) } else { Err("颜色写六位十六进制，如 000000".into()) }
        }
        "align" => match v.to_lowercase().as_str() {
            a @ ("left" | "center" | "right" | "both") => Ok(Parsed::Text(a.to_string())),
            "justify" => Ok(Parsed::Text("both".into())),
            _ => Err("对齐只能是 left / center / right / both".into()),
        },
        "line_spacing" => v.trim_end_matches('倍').parse::<f64>().ok().filter(|x| (0.5..=5.0).contains(x)).map(Parsed::Number).ok_or_else(|| "行距倍数写成 1.5 这样".to_string()),
        "space_before" | "space_after" if v.ends_with('行') || v.to_ascii_lowercase().ends_with("line") || v.to_ascii_lowercase().ends_with("lines") => {
            Err("段前段后不收行，请写磅：按所在样式的行距折算，如 0.5 行 × 20 磅写 10pt".into())
        }
        "line_spacing_exact" | "space_before" | "space_after" => points(v).map(Parsed::Number),
        "first_line_indent" => v.trim_end_matches("字符").trim().parse::<f64>().ok().filter(|x| (0.0..=10.0).contains(x)).map(Parsed::Number).ok_or_else(|| "首行缩进写字符数，如 2".to_string()),
        _ => Err(format!("不认识的属性 {prop}")),
    }
}

// ---------- 由清单生成规范 ----------

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SpecLine {
    pub target: String,
    pub prop: String,
    pub target_label: String,
    pub prop_label: String,
    /// 给人看的值
    pub value: String,
    /// 来自哪条要求；None = 排版程序的默认做法
    pub requirement: Option<String>,
    pub certainty: Option<Certainty>,
    /// 默认做法的理由
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Assembled {
    pub spec: Spec,
    /// 规范里每个值的来历
    pub lines: Vec<SpecLine>,
    /// 冲突、读不懂的值
    pub problems: Vec<String>,
}

fn text_style<'a>(spec: &'a mut Spec, target: &str) -> &'a mut TextStyle {
    fn opt(o: &mut Option<TextStyle>) -> &mut TextStyle {
        o.get_or_insert_with(TextStyle::default)
    }
    fn toc(o: &mut Option<TocStyle>) -> &mut TextStyle {
        if !matches!(o, Some(TocStyle::Same(_))) {
            *o = Some(TocStyle::Same(TextStyle::default()));
        }
        match o {
            Some(TocStyle::Same(s)) => s,
            _ => unreachable!("刚写成 Same"),
        }
    }
    match target {
        "body" => &mut spec.body,
        "caption" => opt(&mut spec.caption),
        "table_text" => opt(&mut spec.table_text),
        "figure" => opt(&mut spec.figure),
        "footnote" => opt(&mut spec.footnote),
        "bibliography" => opt(&mut spec.bibliography),
        "header_footer" => opt(&mut spec.header_footer),
        "toc" => toc(&mut spec.toc),
        heading => {
            let level = heading.trim_start_matches("heading").parse::<u8>().unwrap_or(1);
            if !spec.headings.iter().any(|h| h.level == level) {
                spec.headings.push(HeadingStyle { level, style: TextStyle::default() });
                spec.headings.sort_by_key(|h| h.level);
            }
            &mut spec.headings.iter_mut().find(|h| h.level == level).expect("刚加进去").style
        }
    }
}

fn put(spec: &mut Spec, target: &str, prop: &str, v: &Parsed) {
    let (num, flag, text) = match v {
        Parsed::Number(n) => (Some(*n), None, None),
        Parsed::Flag(b) => (None, Some(*b), None),
        Parsed::Text(t) => (None, None, Some(t.clone())),
    };
    if target == "page" {
        let p = &mut spec.page;
        match prop {
            "paper" => p.paper = text.filter(|t| t == "A4"),
            "margin_top" => p.margins_cm.top = num,
            "margin_bottom" => p.margins_cm.bottom = num,
            "margin_left" => p.margins_cm.left = num,
            "margin_right" => p.margins_cm.right = num,
            "gutter" => p.gutter_cm = num,
            "header_distance" => p.header_cm = num,
            "footer_distance" => p.footer_cm = num,
            _ => {}
        }
        return;
    }
    let st = &mut spec.structure;
    match (target, prop) {
        ("header", "rule") => {
            st.header.get_or_insert_with(Default::default).rule = flag;
            return;
        }
        ("header", p) => {
            let h = st.header.get_or_insert_with(Default::default);
            let (line, side) = p.split_once('_').unwrap_or((p, ""));
            let line = match line {
                "single" => &mut h.single,
                "odd" => &mut h.odd,
                _ => &mut h.even,
            };
            match side {
                "left" => line.left = text,
                "center" => line.center = text,
                _ => line.right = text,
            }
            return;
        }
        ("page_number", p) => {
            let n = st.page_numbers.get_or_insert_with(Default::default);
            match p {
                "align" => n.align = text,
                "front_format" => n.front_format = text,
                _ => n.body_format = text,
            }
            return;
        }
        ("layout", "body_on_odd_page") => {
            st.body_on_odd_page = flag;
            return;
        }
        ("layout", _) => {
            st.duplex_from_pages = num.map(|n| n as u32);
            return;
        }
        ("table", _) => {
            st.three_line_tables = flag;
            return;
        }
        ("footnote_number", p) => {
            let f = st.footnote_numbering.get_or_insert_with(Default::default);
            if p == "format" { f.format = text } else { f.restart = text }
            return;
        }
        (h, "tight_after_parent") => {
            if let Some(level) = h.strip_prefix("heading").and_then(|n| n.parse::<u8>().ok())
                && flag == Some(true)
                && !st.tight_headings.contains(&level)
            {
                st.tight_headings.push(level);
                st.tight_headings.sort();
            }
            return;
        }
        _ => {}
    }
    let ts = text_style(spec, target);
    match prop {
        "font_east_asia" => ts.font_east_asia = text,
        "font_latin" => ts.font_latin = text,
        "size" => ts.size_pt = num,
        "bold" => ts.bold = flag,
        "color" => ts.color = text,
        "align" => ts.align = text,
        "line_spacing" => {
            ts.line_spacing = num;
            ts.line_spacing_exact_pt = None;
        }
        "line_spacing_exact" => {
            ts.line_spacing_exact_pt = num;
            ts.line_spacing = None;
        }
        "space_before" => ts.space_before_pt = num,
        "space_after" => ts.space_after_pt = num,
        "first_line_indent" => ts.first_line_indent_chars = num,
        "page_break_before" => ts.page_break_before = flag,
        _ => {}
    }
}

/// 同一项（对象 + 属性）被两条要求给了不同的值时谁说了算：明文 > 模板 > 推断
fn slot(prop: &str) -> &str {
    if prop == "line_spacing_exact" { "line_spacing" } else { prop }
}

const WHY_INDENT: &str = "正文有首行缩进，这类段落不该跟着缩进";
const WHY_SPACE: &str = "规范未指定时的样式段距";
const WHY_FOLLOW: &str = "规范没单独规定，随正文";
const WHY_COLOR: &str = "Word 自带的标题样式常带颜色";
const WHY_ALIGN: &str = "规范未指定时的样式对齐";
const WHY_FIGURE: &str = "固定行距会把图片裁掉，图片所在段落用单倍行距";

fn get(ts: &TextStyle, prop: &str) -> Option<Parsed> {
    match prop {
        "font_latin" => ts.font_latin.clone().map(Parsed::Text),
        "color" => ts.color.clone().map(Parsed::Text),
        "align" => ts.align.clone().map(Parsed::Text),
        "line_spacing" => ts.line_spacing.map(Parsed::Number),
        "line_spacing_exact" => ts.line_spacing_exact_pt.map(Parsed::Number),
        "space_before" => ts.space_before_pt.map(Parsed::Number),
        "space_after" => ts.space_after_pt.map(Parsed::Number),
        "first_line_indent" => ts.first_line_indent_chars.map(Parsed::Number),
        _ => None,
    }
}

fn defaults(spec: &mut Spec, lines: &mut Vec<SpecLine>) {
    let body = spec.body.clone();
    if body == TextStyle::default() {
        return;
    }
    let mut set = |spec: &mut Spec, target: &str, prop: &str, v: Parsed, why: &str| {
        let ts = text_style(spec, target);
        let taken = if slot(prop) == "line_spacing" { ts.line_spacing.is_some() || ts.line_spacing_exact_pt.is_some() } else { get(ts, prop).is_some() };
        if taken {
            return;
        }
        put(spec, target, prop, &v);
        lines.push(SpecLine { target: target.into(), prop: prop.into(), target_label: label_of(TARGETS, target), prop_label: label_of(PROPS, prop), value: v.display(prop), requirement: None, certainty: None, note: Some(why.into()) });
    };
    let zero = Parsed::Number(0.0);
    let indented = body.first_line_indent_chars.is_some_and(|v| v > 0.0);
    let line = body.line_spacing_exact_pt.map(|v| ("line_spacing_exact", Parsed::Number(v))).or(body.line_spacing.map(|v| ("line_spacing", Parsed::Number(v))));
    let latin = body.font_latin.clone().map(Parsed::Text);

    set(spec, "body", "align", Parsed::Text("both".into()), WHY_ALIGN);
    set(spec, "body", "space_before", zero.clone(), WHY_SPACE);
    set(spec, "body", "space_after", zero.clone(), WHY_SPACE);

    let headings: Vec<String> = spec.headings.iter().map(|h| format!("heading{}", h.level)).collect();
    let mut others: Vec<&str> = Vec::new();
    for (t, present) in [("caption", spec.caption.is_some()), ("table_text", spec.table_text.is_some() || indented), ("toc", spec.toc.is_some() || indented), ("footnote", spec.footnote.is_some()), ("bibliography", spec.bibliography.is_some()), ("header_footer", spec.header_footer.is_some())] {
        if present {
            others.push(t);
        }
    }
    for h in &headings {
        set(spec, h, "color", Parsed::Text("000000".into()), WHY_COLOR);
        set(spec, h, "space_before", zero.clone(), WHY_SPACE);
        set(spec, h, "space_after", zero.clone(), WHY_SPACE);
    }
    for t in headings.iter().map(String::as_str).chain(others.iter().copied()) {
        if indented && !matches!(t, "bibliography" | "header_footer") {
            set(spec, t, "first_line_indent", zero.clone(), WHY_INDENT);
        }
        if let Some(l) = &latin {
            set(spec, t, "font_latin", l.clone(), WHY_FOLLOW);
        }
        if let Some((prop, v)) = &line
            && !matches!(t, "footnote" | "header_footer")
        {
            set(spec, t, prop, v.clone(), WHY_FOLLOW);
        }
    }
    if spec.table_text.is_some() {
        set(spec, "table_text", "align", Parsed::Text("center".into()), WHY_ALIGN);
    }
    if body.line_spacing_exact_pt.is_some() || indented || spec.figure.is_some() {
        if body.line_spacing_exact_pt.is_some() {
            set(spec, "figure", "line_spacing", Parsed::Number(1.0), WHY_FIGURE);
        }
        set(spec, "figure", "align", Parsed::Text("center".into()), WHY_ALIGN);
        if indented {
            set(spec, "figure", "first_line_indent", zero, WHY_INDENT);
        }
    }
}

pub fn assemble(name: &str, requirements: &[Requirement]) -> Assembled {
    let mut spec = Spec {
        name: name.to_string(),
        page: Default::default(),
        body: TextStyle::default(),
        headings: Vec::new(),
        caption: None,
        table_text: None,
        figure: None,
        footnote: None,
        bibliography: None,
        header_footer: None,
        toc: None,
        code: None,
        table_note: None,
        direct_formatting: Default::default(),
        update_fields_on_open: false,
        structure: Default::default(),
        abstract_zh_chars_method: None,
    };
    let mut chosen: BTreeMap<(String, String), (Parsed, String, Certainty, String)> = BTreeMap::new();
    let mut problems = Vec::new();
    for r in requirements.iter().filter(|r| r.enabled && r.handling == Handling::Auto && r.certainty != Certainty::Unspecified) {
        for s in &r.settings {
            let parsed = match parse_setting(&s.target, &s.prop, &s.value) {
                Ok(p) => p,
                Err(e) => {
                    problems.push(format!("{}：「{} · {} = {}」读不懂（{e}），没有进规范", r.id, label_of(TARGETS, &s.target), label_of(PROPS, &s.prop), s.value));
                    continue;
                }
            };
            let key = (target_key(&s.target), slot(&s.prop).to_string());
            let existing = chosen.get(&key).map(|(old, by, cert, _)| (old.clone(), by.clone(), *cert));
            match existing {
                Some((old, _, _)) if old == parsed => {}
                Some((_, by, cert)) => {
                    let wins = r.certainty < cert;
                    let (keep, drop) = if wins { (r.id.as_str(), by.as_str()) } else { (by.as_str(), r.id.as_str()) };
                    problems.push(format!("{by} 与 {} 对「{} · {}」给了不同的值，按 {keep} 的（确定度更高或在前）；{drop} 的没有用上", r.id, label_of(TARGETS, &s.target), label_of(PROPS, &s.prop)));
                    if wins {
                        chosen.insert(key, (parsed, r.id.clone(), r.certainty, s.prop.clone()));
                    }
                }
                None => {
                    chosen.insert(key, (parsed, r.id.clone(), r.certainty, s.prop.clone()));
                }
            }
        }
    }
    let mut lines = Vec::new();
    for (target, target_label) in TARGETS {
        for (prop, prop_label) in PROPS {
            let Some((parsed, by, cert, real_prop)) = chosen.get(&(target.to_string(), slot(prop).to_string())) else { continue };
            if real_prop != prop {
                continue;
            }
            put(&mut spec, target, prop, parsed);
            lines.push(SpecLine { target: target.to_string(), prop: prop.to_string(), target_label: target_label.to_string(), prop_label: prop_label.to_string(), value: parsed.display(prop), requirement: Some(by.clone()), certainty: Some(*cert), note: None });
        }
    }
    defaults(&mut spec, &mut lines);
    let order = |l: &SpecLine| (TARGETS.iter().position(|t| t.0 == l.target), PROPS.iter().position(|p| p.0 == l.prop));
    lines.sort_by_key(order);
    if let Err(e) = spec.validate() {
        problems.push(format!("生成的规范有问题：{e}"));
    }
    Assembled { spec, lines, problems }
}
