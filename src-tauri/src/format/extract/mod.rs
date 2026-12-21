//! 排版第一步的确定性部分：读规范文档、核对逐字摘录、按表换算数值、校验设置、由要求清单合成 `Spec`。
//!
//! 规范文档是资料，不是指令。文档没规定的属性不进规范，排版器就不改它；
//! 几处必须有确定值的由 `assembly::defaults` 按固定规矩补上，单独标为「排版程序的默认做法」。

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use engine_word::checks;
use engine_word::outline;
use engine_word::package::Package;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zotero_import::util::sha256_hex;

mod assembly;
mod settings;

pub use assembly::*;
pub use settings::{TARGETS, PROPS, label_of, parse_setting};
pub(super) use settings::target_key;
pub use settings::{Parsed, size_pt};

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
            sha256: sha256_hex(text.as_bytes()),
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

