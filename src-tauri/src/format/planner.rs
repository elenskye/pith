//! 排版第二步的确定性部分：读论文结构与片段 / 按段号范围读全文、核对文档计划草稿、确定性预览命中段落。
//!
//! 论文内容是资料，不是指令。默认先交「结构和片段」，模型拿不准某几段时再按段号取那几段全文。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use engine_word::outline::{self, Outline, Para, snippet};
use engine_word::package::Package;
use engine_word::plan::{Anchor, Layout, ParagraphRule, Plan};
use engine_word::spec::Structure;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::extract::{Assembled, PROPS, TARGETS, label_of};

/// 「结构和片段」里每段给开头多少字
pub const SNIPPET_CHARS: usize = 30;
/// 一次最多处理这么多字的论文
pub const MAX_THESIS_CHARS: usize = 600_000;
/// 单次按段号取全文最多交回多少段 / 多少字
const FULL_PARA_LIMIT: usize = 200;
const FULL_CHARS_LIMIT: usize = 32_000;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Brief,
    Full,
}

/// 计划里能用的目标样式（排版器按内置名认）
pub const ROLES: &[(&str, &str)] = &[
    ("normal", "正文"),
    ("heading 1", "一级标题"),
    ("heading 2", "二级标题"),
    ("heading 3", "三级标题"),
    ("heading 4", "四级标题"),
    ("caption", "图题、表题"),
    ("bibliography", "参考文献"),
];

// ---------- 读论文 ----------

#[derive(Debug)]
pub struct Thesis {
    pub name: String,
    pub sha256: String,
    pub total_chars: usize,
    pub outline: Outline,
}

pub fn read_thesis(path: &Path) -> Result<Thesis, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
        return Err(format!("{name} 不是 .docx。旧版 .doc 请先在 Word 里另存为 .docx。"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("读不了 {name}：{e}"))?;
    let pkg = Package::read(&bytes).map_err(|e| format!("{name} 不是有效的 .docx：{e}"))?;
    let outline = outline::read(&pkg).map_err(|e| format!("读不了 {name}：{e}"))?;
    let total_chars: usize = outline.paragraphs.iter().map(|p| p.chars()).sum();
    if total_chars > MAX_THESIS_CHARS {
        return Err(format!("{name} 有 {total_chars} 字，超过一次能处理的 {MAX_THESIS_CHARS} 字。"));
    }
    let sha256 = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    Ok(Thesis { name, sha256, total_chars, outline })
}

pub fn file_sha256(path: &Path) -> Result<String, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = std::fs::read(path).map_err(|e| format!("读不了 {name}：{e}"))?;
    Ok(Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect())
}

// ---------- 论文 → 给模型看的文字 ----------

fn cm(twips: i64) -> String {
    format!("{:.1}", twips as f64 * 2.54 / 1440.0)
}

fn marks(p: &Para) -> String {
    let mut m = Vec::new();
    if let Some(a) = p.align.as_deref() {
        m.push(match a {
            "center" => "居中",
            "right" | "end" => "居右",
            "both" | "distribute" => "两端",
            _ => "居左",
        });
    }
    if p.in_table {
        m.push("表格内");
    }
    if p.in_textbox {
        m.push("文本框内");
    }
    if p.figure {
        m.push("含图");
    }
    if p.math {
        m.push("含公式");
    }
    if p.numbered {
        m.push("自动编号");
    }
    if m.is_empty() { String::new() } else { format!(" {}", m.join("·")) }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 论文的结构与内容，写成给模型看的文字。返回（文字，其中论文原文的字数）。
pub fn render(o: &Outline, mode: Mode) -> (String, usize) {
    let mut s = String::new();
    let mut sent = 0usize;
    s.push_str(&format!("## 概况\n正文里段落 {} 个，分节 {} 个，表格 {} 个，含图的段落 {} 个，脚注 {} 条。默认段落样式：{}。\n\n", o.paragraphs.len(), o.sections.len(), o.tables, o.figures, o.footnotes, o.default_style));
    s.push_str("## 分节\n");
    for sec in &o.sections {
        s.push_str(&format!("第 {} 节：纸张 {}×{} cm，段落 {} 个，{} 字。\n", sec.index, cm(sec.width_twips), cm(sec.height_twips), sec.paragraphs, sec.chars));
    }
    s.push_str("\n## 样式用量\n样式名 | 基于 | 大纲级别 | 段落数 | 其中表格内 | 字数 | 例子\n");
    for u in &o.styles {
        s.push_str(&format!(
            "{} | {} | {} | {} | {} | {} | {}\n",
            u.name,
            u.based_on.as_deref().unwrap_or("—"),
            u.outline_level.map(|l| l.to_string()).unwrap_or_else(|| "—".into()),
            u.count,
            u.in_table,
            u.chars,
            u.samples.iter().map(|x| format!("「{x}」")).collect::<Vec<_>>().join(" ")
        ));
    }
    s.push_str(match mode {
        Mode::Brief => "\n## 段落\n每行：¶编号 [第几节] 〈样式〉 标记 | 开头的文字（括号里是这段的总字数）。表格里的段落不逐段列出，只在表格开始处给一行概况。连续的空段落合成一行。\n",
        Mode::Full => "\n## 段落\n每行：¶编号 [第几节] 〈样式〉 标记 | 这段的全文。连续的空段落合成一行。\n",
    });
    let mut i = 0;
    let ps = &o.paragraphs;
    while i < ps.len() {
        let p = &ps[i];
        if p.is_empty() {
            let mut j = i;
            while j < ps.len() && ps[j].is_empty() && ps[j].section == p.section && ps[j].in_table == p.in_table {
                j += 1;
            }
            if !(mode == Mode::Brief && p.in_table) {
                s.push_str(&if j - i == 1 { format!("¶{} [{}] 〈{}〉 （空段）\n", p.index, p.section, p.style) } else { format!("¶{}–{} [{}] （空段 ×{}）\n", p.index, ps[j - 1].index, p.section, j - i) });
            }
            i = j;
            continue;
        }
        if mode == Mode::Brief && p.in_table {
            let mut j = i;
            let mut chars = 0;
            let mut styles: BTreeMap<&str, usize> = BTreeMap::new();
            while j < ps.len() && ps[j].in_table {
                chars += ps[j].chars();
                *styles.entry(ps[j].style.as_str()).or_default() += 1;
                j += 1;
            }
            let styles = styles.iter().map(|(k, v)| format!("{k} ×{v}")).collect::<Vec<_>>().join("、");
            let head = match o.table_list.iter().find(|t| t.paragraph == p.index) {
                Some(t) => {
                    sent += t.first_row.chars().count();
                    format!("第 {} 个表格：{} 行 × {} 列，{}；第一行「{}」", t.index, t.rows, t.cols, if t.bordered { "有边框" } else { "没有边框" }, t.first_row)
                }
                None => {
                    let first = snippet(&p.text, 16);
                    sent += first.chars().count();
                    format!("表格（接上）：第一格「{first}」")
                }
            };
            s.push_str(&format!("¶{}–{} [{}] （{head}；段落 {} 个，{} 字；样式 {}）\n", p.index, ps[j - 1].index, p.section, j - i, chars, styles));
            i = j;
            continue;
        }
        if mode == Mode::Full
            && let Some(t) = o.table_list.iter().find(|t| t.paragraph == p.index)
        {
            s.push_str(&format!("（第 {} 个表格：{} 行 × {} 列，{}，从 ¶{} 开始）\n", t.index, t.rows, t.cols, if t.bordered { "有边框" } else { "没有边框" }, p.index));
        }
        let text = match mode {
            Mode::Brief => {
                let n = p.text.chars().filter(|c| !c.is_whitespace()).count();
                let head = snippet(&p.text, SNIPPET_CHARS);
                if n > SNIPPET_CHARS { format!("{head}（{n} 字）") } else { head }
            }
            Mode::Full => one_line(&p.text),
        };
        sent += match mode {
            Mode::Brief => p.text.chars().filter(|c| !c.is_whitespace()).count().min(SNIPPET_CHARS),
            Mode::Full => p.text.chars().filter(|c| !c.is_whitespace()).count(),
        };
        s.push_str(&format!("¶{} [{}] 〈{}〉{} | {}\n", p.index, p.section, p.style, marks(p), text));
        i += 1;
    }
    (s, sent)
}

/// 解析段号范围，如 `120-135`、`42`、`10-20, 45-50`（1 起，闭区间）
pub fn parse_paragraph_ranges(spec: &str, total: usize) -> Result<Vec<usize>, String> {
    if total == 0 {
        return Err("这篇文档没有段落。".into());
    }
    let mut indices = BTreeSet::new();
    for part in spec.split([',', '，', '、', ';', '；']).map(str::trim).filter(|s| !s.is_empty()) {
        let part = part.trim_start_matches('¶');
        let dash = part.find(['-', '–', '—', '~']);
        if let Some(pos) = dash {
            let (a, rest) = part.split_at(pos);
            let b = rest.chars().skip(1).collect::<String>();
            let start: usize = a.trim().parse().map_err(|_| format!("段号范围「{part}」不对，写成如 120-135。"))?;
            let end: usize = b.trim().parse().map_err(|_| format!("段号范围「{part}」不对，写成如 120-135。"))?;
            if start == 0 || end == 0 || start > end || end > total {
                return Err(format!("段号范围「{part}」超出文档（共 {total} 段）。"));
            }
            for n in start..=end {
                indices.insert(n);
            }
        } else {
            let n: usize = part.parse().map_err(|_| format!("段号「{part}」不对，写成如 120 或 120-135。"))?;
            if n == 0 || n > total {
                return Err(format!("文档里没有第 {n} 段（共 {total} 段）。"));
            }
            indices.insert(n);
        }
    }
    if indices.is_empty() {
        return Err("段号范围为空，请写成如 120-135。".into());
    }
    Ok(indices.into_iter().collect())
}

/// 交回指定段号范围的全文（拿不准时按需读）
pub fn render_paragraphs(o: &Outline, range_spec: &str) -> Result<String, String> {
    let indices = parse_paragraph_ranges(range_spec, o.paragraphs.len())?;
    let mut out = String::new();
    let mut chars = 0usize;
    let mut last_shown = 0usize;
    for (shown, &n) in indices.iter().enumerate() {
        let p = &o.paragraphs[n - 1];
        let mut chunk = String::new();
        if let Some(t) = o.table_list.iter().find(|t| t.paragraph == p.index) {
            chunk.push_str(&format!("（第 {} 个表格：{} 行 × {} 列，{}，从 ¶{} 开始）\n", t.index, t.rows, t.cols, if t.bordered { "有边框" } else { "没有边框" }, p.index));
        }
        if p.is_empty() {
            chunk.push_str(&format!("¶{} [{}] 〈{}〉 （空段）\n", p.index, p.section, p.style));
        } else {
            chunk.push_str(&format!("¶{} [{}] 〈{}〉{} | {}\n", p.index, p.section, p.style, marks(p), one_line(&p.text)));
        }
        let c = chunk.chars().count();
        if shown > 0 && (shown >= FULL_PARA_LIMIT || chars + c > FULL_CHARS_LIMIT) {
            let remaining = indices.len() - shown;
            let next_start = n;
            let next_end = *indices.last().unwrap_or(&n);
            out.push_str(&format!("（已交回 {shown} 段至 ¶{last_shown}，剩余 {remaining} 段未显示；继续请用 paragraphs=\"{next_start}-{next_end}\"。）\n"));
            break;
        }
        out.push_str(&chunk);
        chars += c;
        last_shown = n;
    }
    Ok(out)
}

/// 规范里排版程序将要设置的角色，给模型看（它据此知道哪些角色值得认）
pub fn roles_text(assembled: &Assembled) -> String {
    let mut by_target: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for l in &assembled.lines {
        by_target.entry(l.target.as_str()).or_default().push(format!("{} {}", label_of(PROPS, &l.prop), l.value));
    }
    let mut s = String::new();
    for (t, label) in TARGETS {
        if let Some(v) = by_target.get(t) {
            s.push_str(&format!("- {label}：{}\n", v.join("，")));
        }
    }
    s
}

/// 文档计划草稿的 JSON Schema（给工具定义用）
pub fn draft_schema() -> Value {
    let roles: Vec<&str> = ROLES.iter().map(|r| r.0).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["summary", "style_map", "paragraph_rules", "protect_sections", "layout", "skip_tables", "observations"],
        "properties": {
            "summary": { "type": "string" },
            "style_map": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["from", "to", "reason"],
                    "properties": {
                        "from": { "type": "string" },
                        "to": { "type": "string", "enum": roles },
                        "reason": { "type": "string" }
                    }
                }
            },
            "paragraph_rules": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["pattern", "max_chars", "style", "reason"],
                    "properties": {
                        "pattern": { "type": "string" },
                        "max_chars": { "type": "integer" },
                        "style": { "type": "string", "enum": roles },
                        "reason": { "type": "string" }
                    }
                }
            },
            "protect_sections": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["section", "reason"],
                    "properties": {
                        "section": { "type": "integer" },
                        "reason": { "type": "string" }
                    }
                }
            },
            "layout": {
                "type": "object",
                "additionalProperties": false,
                "required": ["front_start", "body_start", "back_start", "reason"],
                "properties": {
                    "front_start": { "type": "integer" },
                    "body_start": { "type": "integer" },
                    "back_start": { "type": "integer" },
                    "reason": { "type": "string" },
                    "duplex": { "type": "boolean" }
                }
            },
            "skip_tables": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["table", "reason"],
                    "properties": {
                        "table": { "type": "integer" },
                        "reason": { "type": "string" }
                    }
                }
            },
            "observations": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["text", "paragraphs"],
                    "properties": {
                        "text": { "type": "string" },
                        "paragraphs": { "type": "array", "items": { "type": "integer" } }
                    }
                }
            }
        }
    })
}

// ---------- 计划草稿 ----------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StyleMapping {
    pub from: String,
    pub to: String,
    pub reason: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub pattern: String,
    /// 0 = 不限制
    pub max_chars: usize,
    pub style: String,
    pub reason: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Protect {
    pub section: usize,
    pub reason: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Observation {
    pub text: String,
    pub paragraphs: Vec<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub summary: String,
    pub style_map: Vec<StyleMapping>,
    pub paragraph_rules: Vec<Rule>,
    pub protect_sections: Vec<Protect>,
    #[serde(default)]
    pub layout: LayoutDraft,
    #[serde(default)]
    pub skip_tables: Vec<TableSkip>,
    pub observations: Vec<Observation>,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LayoutDraft {
    pub front_start: Option<Anchor>,
    pub body_start: Option<Anchor>,
    pub back_start: Option<Anchor>,
    pub reason: String,
    pub duplex: bool,
    pub duplex_note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TableSkip {
    pub table: usize,
    pub reason: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMap {
    from: String,
    to: String,
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    pattern: String,
    #[serde(default)]
    max_chars: i64,
    style: String,
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProtect {
    section: i64,
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawObservation {
    text: String,
    #[serde(default)]
    paragraphs: Vec<i64>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLayout {
    #[serde(default)]
    front_start: i64,
    #[serde(default)]
    body_start: i64,
    #[serde(default)]
    back_start: i64,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    duplex: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSkip {
    table: i64,
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDraft {
    #[serde(default)]
    summary: String,
    #[serde(default)]
    style_map: Vec<RawMap>,
    #[serde(default)]
    paragraph_rules: Vec<RawRule>,
    #[serde(default)]
    protect_sections: Vec<RawProtect>,
    #[serde(default)]
    layout: RawLayout,
    #[serde(default)]
    skip_tables: Vec<RawSkip>,
    #[serde(default)]
    observations: Vec<RawObservation>,
}

/// 分界点：第 n 段，文字取自文档（核对用）。得是不在表格、文本框里的非空段落
pub fn anchor_at(o: &Outline, n: usize) -> Result<Anchor, String> {
    let p = o.paragraphs.get(n.wrapping_sub(1)).ok_or_else(|| format!("文档里没有第 {n} 段"))?;
    if p.in_table || p.in_textbox {
        return Err(format!("第 {n} 段在表格或文本框里，不能作为分界"));
    }
    if p.chars() == 0 {
        return Err(format!("第 {n} 段是空段落，不能作为分界"));
    }
    Ok(Anchor { paragraph: n, text: p.text.trim().chars().take(40).collect() })
}

fn duplex_default(o: &Outline, st: &Structure) -> (bool, String) {
    match (st.duplex_from_pages, o.pages_hint) {
        (Some(min), Some(pages)) => (pages as u32 >= min, format!("规范要求 {min} 页及以上双面印制；Word 上次存盘时记的是 {pages} 页（排版后页数会变，以实际为准）")),
        (Some(min), None) => (false, format!("规范要求 {min} 页及以上双面印制；文档里没有记页数，先按单面")),
        (None, _) => (false, "规范没有说多少页起双面印制，按单面".to_string()),
    }
}

fn role_ok(name: &str) -> bool {
    ROLES.iter().any(|r| r.0 == name.trim().to_lowercase())
}

/// 一条文字规则是否可用
pub fn check_rule(pattern: &str, style: &str) -> Result<(), String> {
    if pattern.trim().is_empty() {
        return Err("正则空着".into());
    }
    if pattern.chars().count() > 300 {
        return Err("正则太长".into());
    }
    Regex::new(pattern).map_err(|e| format!("正则写得不对：{}", e.to_string().lines().last().unwrap_or("").trim()))?;
    if !role_ok(style) {
        return Err(format!("目标样式只能是 {}", ROLES.iter().map(|r| r.0).collect::<Vec<_>>().join(" / ")));
    }
    Ok(())
}

/// 计划 JSON → 计划草稿。结构不对整个拒绝；核对不过的项丢掉并记下原因。
pub fn parse_value(value: &Value, o: &Outline, st: &Structure) -> Result<Draft, String> {
    if !value.is_object() {
        return Err("计划 draft 必须是一个 JSON 对象。".into());
    }
    let raw: RawDraft = serde_json::from_value(value.clone()).map_err(|e| format!("计划格式不对：{e}"))?;
    build_draft(raw, o, st)
}

#[cfg(test)]
pub fn parse(reply: &str, o: &Outline, st: &Structure) -> Result<Draft, String> {
    let raw: RawDraft = serde_json::from_str(reply.trim()).map_err(|e| format!("计划格式不对：{e}"))?;
    build_draft(raw, o, st)
}

fn build_draft(raw: RawDraft, o: &Outline, st: &Structure) -> Result<Draft, String> {
    let mut d = Draft { summary: raw.summary.trim().to_string(), ..Draft::default() };
    for m in raw.style_map {
        let from = m.from.trim();
        let Some(real) = o.styles.iter().find(|s| s.name.eq_ignore_ascii_case(from)) else {
            d.problems.push(format!("样式映射「{from} → {}」：文档里没有叫「{from}」的样式，已去掉", m.to));
            continue;
        };
        if !role_ok(&m.to) {
            d.problems.push(format!("样式映射「{from} → {}」：目标不是排版程序认识的角色，已去掉", m.to));
            continue;
        }
        let to = m.to.trim().to_lowercase();
        if real.name.to_lowercase() == to || d.style_map.iter().any(|x| x.from.eq_ignore_ascii_case(&real.name)) {
            continue;
        }
        d.style_map.push(StyleMapping { from: real.name.clone(), to, reason: m.reason.trim().to_string(), enabled: true });
    }
    for r in raw.paragraph_rules {
        match check_rule(&r.pattern, &r.style) {
            Ok(()) => d.paragraph_rules.push(Rule { pattern: r.pattern, max_chars: r.max_chars.clamp(0, 2000) as usize, style: r.style.trim().to_lowercase(), reason: r.reason.trim().to_string(), enabled: true }),
            Err(e) => d.problems.push(format!("文字规则「{}」：{e}，已去掉", r.pattern)),
        }
    }
    for p in raw.protect_sections {
        if p.section >= 1 && (p.section as usize) <= o.sections.len() {
            if !d.protect_sections.iter().any(|x| x.section == p.section as usize) {
                d.protect_sections.push(Protect { section: p.section as usize, reason: p.reason.trim().to_string(), enabled: true });
            }
        } else {
            d.problems.push(format!("受保护的分节 {}：文档只有 {} 节，已去掉", p.section, o.sections.len()));
        }
    }
    d.protect_sections.sort_by_key(|p| p.section);
    let mut last = 0usize;
    let mut pick = |n: i64, what: &str, problems: &mut Vec<String>| -> Option<Anchor> {
        if n <= 0 {
            return None;
        }
        match anchor_at(o, n as usize) {
            Ok(a) if a.paragraph > last => {
                last = a.paragraph;
                Some(a)
            }
            Ok(_) => {
                problems.push(format!("{what}的起点（第 {n} 段）排在前一个分界之前，已去掉"));
                None
            }
            Err(e) => {
                problems.push(format!("{what}的起点：{e}，已去掉"));
                None
            }
        }
    };
    let front_start = pick(raw.layout.front_start, "前置部分", &mut d.problems);
    let body_start = pick(raw.layout.body_start, "正文", &mut d.problems);
    let back_start = pick(raw.layout.back_start, "正文之后", &mut d.problems);
    let (duplex, duplex_note) = match raw.layout.duplex {
        Some(flag) => (flag, if flag { "计划里指定双面印制".into() } else { "计划里指定单面印制".into() }),
        None => duplex_default(o, st),
    };
    d.layout = LayoutDraft { front_start, body_start, back_start, reason: raw.layout.reason.trim().to_string(), duplex, duplex_note };
    for t in raw.skip_tables {
        if t.table >= 1 && (t.table as usize) <= o.table_list.len() {
            if !d.skip_tables.iter().any(|x| x.table == t.table as usize) {
                d.skip_tables.push(TableSkip { table: t.table as usize, reason: t.reason.trim().to_string(), enabled: true });
            }
        } else {
            d.problems.push(format!("不排三线表的第 {} 个表格：文档只有 {} 个表格，已去掉", t.table, o.table_list.len()));
        }
    }
    for ob in raw.observations {
        let paragraphs: Vec<usize> = ob.paragraphs.into_iter().filter(|i| *i >= 1 && (*i as usize) <= o.paragraphs.len()).map(|i| i as usize).take(8).collect();
        if !ob.text.trim().is_empty() {
            d.observations.push(Observation { text: ob.text.trim().to_string(), paragraphs });
        }
    }
    Ok(d)
}

impl Draft {
    /// 草稿转成交给排版器的 `Plan`
    pub fn to_plan(&self, name: &str) -> Result<Plan, String> {
        let mut plan = Plan::default();
        plan.name = name.to_string();
        plan.style_map = self.style_map.iter().filter(|m| m.enabled).map(|m| (m.from.clone(), m.to.clone())).collect();
        plan.paragraph_rules = self.paragraph_rules.iter().filter(|r| r.enabled).map(|r| ParagraphRule { pattern: r.pattern.clone(), max_chars: (r.max_chars > 0).then_some(r.max_chars), style: r.style.clone() }).collect();
        plan.protect_sections = self.protect_sections.iter().filter(|p| p.enabled).map(|p| p.section).collect();
        plan.layout = Layout {
            front_start: self.layout.front_start.clone(),
            body_start: self.layout.body_start.clone(),
            back_start: self.layout.back_start.clone(),
            duplex: self.layout.duplex,
            skip_tables: self.skip_tables.iter().filter(|t| t.enabled).map(|t| t.table).collect(),
            ..Default::default()
        };
        plan.compile().map_err(|e| e.to_string())?;
        Ok(plan)
    }
}

/// 计划会改到哪些段落（确定性的预览）
#[cfg(test)]
pub fn preview(o: &Outline, draft: &Draft) -> Result<Vec<outline::Hit>, String> {
    Ok(outline::preview(o, &draft.to_plan("预览")?))
}
