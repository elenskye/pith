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
use serde_json::Value;
use zotero_import::util::sha256_hex;

use super::extract::{Assembled, PROPS, TARGETS, label_of};

/// 「结构和片段」里每段给开头多少字
pub const SNIPPET_CHARS: usize = 30;
/// 一次最多处理这么多字的论文
pub const MAX_THESIS_CHARS: usize = 600_000;
/// 单次按段号取全文最多交回多少段 / 多少字
const FULL_PARA_LIMIT: usize = 200;
const FULL_CHARS_LIMIT: usize = 32_000;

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
    open_thesis(path).map(|(thesis, _, _)| thesis)
}

/// 同 `read_thesis`，连读到的字节和拆开的包一起交回（出计划和排版用同一次读到的）
pub(super) fn open_thesis(path: &Path) -> Result<(Thesis, Package, Vec<u8>), String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
        return Err(format!("{name} 不是 .docx。旧版 .doc 请先在 Word 里另存为 .docx。"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("读不了 {name}：{e}"))?;
    let pkg = engine_word::Document::open(&bytes).map_err(|e| format!("{name} 不是有效的 .docx：{e}"))?.into_package();
    let outline = outline::read(&pkg).map_err(|e| format!("读不了 {name}：{e}"))?;
    let total_chars: usize = outline.paragraphs.iter().map(|p| p.chars()).sum();
    if total_chars > MAX_THESIS_CHARS {
        return Err(format!("{name} 有 {total_chars} 字，超过一次能处理的 {MAX_THESIS_CHARS} 字。"));
    }
    let sha256 = sha256_hex(&bytes);
    Ok((Thesis { name, sha256, total_chars, outline }, pkg, bytes))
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
        m.push(if p.chars() > 0 { "图文同段" } else { "含图" });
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
pub fn render(o: &Outline) -> (String, usize) {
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
    s.push_str("\n## 段落\n每行：¶编号 [第几节] 〈样式〉 标记 | 开头的文字（括号里是这段的总字数）。表格只列概况。连续的空段落合成一行。\n");
    let mut i = 0;
    let ps = &o.paragraphs;
    while i < ps.len() {
        let p = &ps[i];
        if p.is_empty() {
            let mut j = i;
            while j < ps.len() && ps[j].is_empty() && ps[j].section == p.section && ps[j].in_table == p.in_table {
                j += 1;
            }
            if !p.in_table {
                s.push_str(&if j - i == 1 { format!("¶{} [{}] 〈{}〉 （空段）\n", p.index, p.section, p.style) } else { format!("¶{}–{} [{}] （空段 ×{}）\n", p.index, ps[j - 1].index, p.section, j - i) });
            }
            i = j;
            continue;
        }
        if p.in_table {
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
        let count = p.chars();
        let head = snippet(&p.text, SNIPPET_CHARS);
        let text = if count > SNIPPET_CHARS { format!("{head}（{count} 字）") } else { head };
        sent += count.min(SNIPPET_CHARS);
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
            s.push_str(&format!("- {t}（{label}）：{}\n", v.join("，")));
        }
    }
    s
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
    /// 程序自己出计划时没把握、所以没动的段（`auto`）
    #[serde(default)]
    pub unsure: Vec<Unsure>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Unsure {
    pub paragraph: usize,
    /// 开头几个字
    pub text: String,
    pub reason: String,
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
    /// 论文里没有目录时，新目录放在这一段之前（规范要生成目录时才用）
    #[serde(default)]
    pub toc_at: Option<Anchor>,
    /// 不排的编号公式（公式所在的段号）
    #[serde(default)]
    pub skip_equations: Vec<usize>,
    /// 这篇论文认合计行的字；空着用规范的，规范也没写用引擎默认的
    #[serde(default)]
    pub total_labels: Vec<String>,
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
    /// `false`：程序认的这一节不护住
    #[serde(default = "yes")]
    protect: bool,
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
    #[serde(default)]
    toc_at: i64,
    #[serde(default)]
    skip_equations: Vec<i64>,
    #[serde(default)]
    total_labels: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSkip {
    table: i64,
    #[serde(default)]
    reason: String,
    /// `false`：程序不排的这个表照排
    #[serde(default = "yes")]
    skip: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDraft {
    #[serde(default, rename = "sha256")]
    _sha256: Option<String>,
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

pub(super) fn duplex_default(o: &Outline, st: &Structure) -> (bool, String) {
    match (st.duplex_from_pages, o.pages_hint) {
        (Some(min), Some(pages)) => (pages as u32 >= min, format!("规范要求 {min} 页及以上双面印制；Word 上次存盘时记的是 {pages} 页（排版后页数会变，以实际为准）")),
        (Some(min), None) => (false, format!("规范要求 {min} 页及以上双面印制；文档里没有记页数，先按单面")),
        (None, _) => (false, "规范没有说多少页起双面印制，按单面".to_string()),
    }
}

fn role_name(name: &str) -> Result<&'static str, String> {
    let key = name.trim().to_ascii_lowercase();
    ROLES.iter().find(|(role, _)| *role == key || super::extract::target_key(role) == key)
        .map(|(role, _)| *role)
        .ok_or_else(|| format!("目标样式「{name}」不认识。可选：{}", ROLES.iter().map(|r| r.0).collect::<Vec<_>>().join("、")))
}

/// 一条文字规则是否可用
pub fn check_rule(pattern: &str, style: &str) -> Result<(), String> {
    if pattern.trim().is_empty() {
        return Err("正则空着".into());
    }
    if pattern.chars().count() > 300 {
        return Err(format!("pattern 有 {} 字，最多 300 字", pattern.chars().count()));
    }
    Regex::new(pattern).map_err(|e| format!("正则写得不对：{}", e.to_string().lines().last().unwrap_or("").trim()))?;
    role_name(style)?;
    Ok(())
}

/// 计划 JSON → 计划草稿。任何一项对不上原稿就整份退回。
pub fn parse_value(value: &Value, o: &Outline, st: &Structure) -> Result<Draft, String> {
    let mut d = read_value(value, o, st)?;
    d.protect_sections.retain(|p| p.enabled);
    d.skip_tables.retain(|t| t.enabled);
    Ok(d)
}

/// 同 [`parse_value`]，写了「不护住」「照排」的分节和表格也留着（`enabled` 是 `false`）
fn read_value(value: &Value, o: &Outline, st: &Structure) -> Result<Draft, String> {
    if !value.is_object() {
        return Err("计划 draft 必须是一个 JSON 对象。".into());
    }
    let raw: RawDraft = serde_json::from_value(value.clone()).map_err(|e| format!("计划格式不对：{e}"))?;
    let draft = build_draft(raw, o, st)?;
    if !draft.problems.is_empty() {
        return Err(format!("draft 里有对不上论文的项：{}。", draft.problems.join("；")));
    }
    Ok(draft)
}

/// 程序出的计划 `base` 上盖一层模型写的 `value`（格式同 [`parse_value`]）：
/// 写了的字段以它为准，没写的留程序的；文字规则排在前面，先命中先算；受保护的分节、不排的表格在程序认的上面增减。
/// 有一项核对不过就整份退回：丢掉那一项会连程序认对的封面、分区一起盖掉
pub fn overlay(base: Draft, value: &Value, o: &Outline, st: &Structure) -> Result<Draft, String> {
    let mut d = read_value(value, o, st)?;
    let layout = |key: &str| value["layout"].get(key).is_some_and(|v| !v.is_null());
    // 映射到自己是「这个样式不动」，也算写了
    let from: Vec<String> = value["style_map"].as_array().into_iter().flatten().filter_map(|m| m["from"].as_str()).map(|s| s.trim().to_lowercase()).collect();
    let mine = d.to_plan("")?;
    d.unsure = base.unsure.into_iter().filter(|u| {
        let p = &o.paragraphs[u.paragraph - 1];
        mine.rule_for(&p.text).is_none() && !from.contains(&p.style.to_lowercase()) && !mine.is_protected(p.section)
    }).collect();
    if d.summary.is_empty() {
        d.summary = base.summary;
    }
    d.style_map.extend(base.style_map.into_iter().filter(|m| !from.contains(&m.from.to_lowercase())));
    d.paragraph_rules.extend(base.paragraph_rules);
    let mut sections: BTreeMap<usize, Protect> = base.protect_sections.into_iter().map(|p| (p.section, p)).collect();
    sections.extend(d.protect_sections.into_iter().map(|p| (p.section, p)));
    d.protect_sections = sections.into_values().filter(|p| p.enabled).collect();
    let mut tables: BTreeMap<usize, TableSkip> = base.skip_tables.into_iter().map(|t| (t.table, t)).collect();
    tables.extend(d.skip_tables.into_iter().map(|t| (t.table, t)));
    d.skip_tables = tables.into_values().filter(|t| t.enabled).collect();
    let mut observations = base.observations;
    observations.append(&mut d.observations);
    d.observations = observations;
    let (l, b) = (&mut d.layout, base.layout);
    if !layout("front_start") {
        l.front_start = b.front_start;
    }
    if !layout("body_start") {
        l.body_start = b.body_start;
    }
    if !layout("back_start") {
        l.back_start = b.back_start;
    }
    if !layout("toc_at") {
        l.toc_at = b.toc_at;
    }
    if !layout("duplex") {
        (l.duplex, l.duplex_note) = (b.duplex, b.duplex_note);
    }
    if !layout("skip_equations") {
        l.skip_equations = b.skip_equations;
    }
    if !layout("total_labels") {
        l.total_labels = b.total_labels;
    }
    if l.reason.is_empty() {
        l.reason = b.reason;
    }
    let order: Vec<usize> = [&l.front_start, &l.body_start, &l.back_start].into_iter().flatten().map(|a| a.paragraph).collect();
    if order.windows(2).any(|w| w[0] >= w[1]) {
        return Err(format!("draft.layout 的分界和程序认的接不上（前置、正文、正文之后依次是 {order:?} 段）。三个都写上，不要的写 0。"));
    }
    Ok(d)
}

fn build_draft(raw: RawDraft, o: &Outline, st: &Structure) -> Result<Draft, String> {
    let mut d = Draft { summary: raw.summary.trim().to_string(), ..Draft::default() };
    let mut mapped = BTreeSet::new();
    for (i, m) in raw.style_map.into_iter().enumerate() {
        let field = format!("draft.style_map[{}]", i + 1);
        let from = m.from.trim();
        // 映射到自己：这个样式不动
        let to = if m.to.trim().eq_ignore_ascii_case(from) { from } else { role_name(&m.to).map_err(|e| format!("{field}.to：{e}"))? };
        let Some(real) = o.styles.iter().find(|s| s.name.eq_ignore_ascii_case(from)) else {
            d.problems.push(format!("{field}.from「{from}」不在论文样式表里"));
            continue;
        };
        if !mapped.insert(&real.name) {
            return Err(format!("{field}.from「{from}」重复。"));
        }
        if !real.name.eq_ignore_ascii_case(to) {
            d.style_map.push(StyleMapping { from: real.name.clone(), to: to.to_string(), reason: m.reason.trim().to_string(), enabled: true });
        }
    }
    for (i, r) in raw.paragraph_rules.into_iter().enumerate() {
        let field = format!("draft.paragraph_rules[{}]", i + 1);
        let style = role_name(&r.style).map_err(|e| format!("{field}.style：{e}"))?;
        check_rule(&r.pattern, style).map_err(|e| format!("{field}.pattern「{}」：{e}", snippet(&r.pattern, 35)))?;
        if !(0..=2000).contains(&r.max_chars) {
            return Err(format!("{field}.max_chars「{}」须为 0–2000。", r.max_chars));
        }
        d.paragraph_rules.push(Rule { pattern: r.pattern, max_chars: r.max_chars as usize, style: style.to_string(), reason: r.reason.trim().to_string(), enabled: true });
    }
    for p in raw.protect_sections {
        if p.section >= 1 && (p.section as usize) <= o.sections.len() {
            if d.protect_sections.iter().any(|x| x.section == p.section as usize) {
                return Err(format!("draft.protect_sections 的 section {} 重复。", p.section));
            }
            d.protect_sections.push(Protect { section: p.section as usize, reason: p.reason.trim().to_string(), enabled: p.protect });
        } else {
            d.problems.push(format!("受保护的分节 {}：文档只有 {} 节", p.section, o.sections.len()));
        }
    }
    d.protect_sections.sort_by_key(|p| p.section);
    let mut last = 0usize;
    let mut pick = |n: i64, what: &str, problems: &mut Vec<String>| -> Option<Anchor> {
        if n == 0 {
            return None;
        }
        if n < 0 {
            problems.push(format!("{what}的起点不能是第 {n} 段"));
            return None;
        }
        match anchor_at(o, n as usize) {
            Ok(a) if a.paragraph > last => {
                last = a.paragraph;
                Some(a)
            }
            Ok(_) => {
                problems.push(format!("{what}的起点（第 {n} 段）排在前一个分界之前"));
                None
            }
            Err(e) => {
                problems.push(format!("{what}的起点：{e}"));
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
    let toc_at = match raw.layout.toc_at {
        0 => None,
        n if n < 0 => return Err(format!("draft.layout.toc_at 不能是 {n}。")),
        n => anchor_at(o, n as usize).map_err(|e| d.problems.push(format!("目录的位置：{e}"))).ok(),
    };
    let mut skip_equations = Vec::new();
    for n in raw.layout.skip_equations {
        if n >= 1 && (n as usize) <= o.paragraphs.len() {
            skip_equations.push(n as usize);
        } else {
            d.problems.push(format!("不排的编号公式：文档里没有第 {n} 段"));
        }
    }
    if let Some(i) = raw.layout.total_labels.iter().position(|s| s.trim().is_empty()) {
        return Err(format!("draft.layout.total_labels[{}] 不能为空。", i + 1));
    }
    let total_labels = raw.layout.total_labels.iter().map(|s| s.trim().to_string()).collect();
    d.layout = LayoutDraft { front_start, body_start, back_start, reason: raw.layout.reason.trim().to_string(), duplex, duplex_note, toc_at, skip_equations, total_labels };
    for t in raw.skip_tables {
        if t.table >= 1 && (t.table as usize) <= o.table_list.len() {
            if d.skip_tables.iter().any(|x| x.table == t.table as usize) {
                return Err(format!("draft.skip_tables 的 table {} 重复。", t.table));
            }
            d.skip_tables.push(TableSkip { table: t.table as usize, reason: t.reason.trim().to_string(), enabled: t.skip });
        } else {
            d.problems.push(format!("不排三线表的第 {} 个表格：文档只有 {} 个表格", t.table, o.table_list.len()));
        }
    }
    for ob in raw.observations {
        if let Some(n) = ob.paragraphs.iter().find(|&&n| n < 1 || n as usize > o.paragraphs.len()) {
            return Err(format!("draft.observations.paragraphs：文档里没有第 {n} 段。"));
        }
        if ob.text.trim().is_empty() {
            return Err("draft.observations.text 不能为空。".into());
        }
        let paragraphs = ob.paragraphs.into_iter().map(|i| i as usize).collect();
        d.observations.push(Observation { text: ob.text.trim().to_string(), paragraphs });
    }
    Ok(d)
}

impl Draft {
    /// 真正交给排版器的 `Plan`：只给规范管得到的角色套样式
    pub fn execution_plan(&self, name: &str, assembled: &super::extract::Assembled) -> Result<Plan, String> {
        let mut plan = self.to_plan(&format!("{name} 的文档计划"))?;
        // 识别结果还要给分区和检查用。只有规范点名或结构要求用到的角色才交给引擎套样式。
        let structure = &assembled.spec.structure;
        let chapter = structure.header.as_ref().is_some_and(|h| {
            [&h.single, &h.odd, &h.even].iter().any(|line| {
                [&line.left, &line.center, &line.right].into_iter().flatten().any(|v| v.contains(engine_word::spec::CHAPTER))
            })
        });
        let needed = |style: &str| {
            let role = super::extract::target_key(style);
            assembled.lines.iter().any(|l| l.requirement.is_some() && l.target == role && l.prop != "tight_after_parent")
                || super::auto::heading_level(style).is_some_and(|n| {
                    (chapter && n == 1) || structure.tight_headings.iter().any(|&level| n <= usize::from(level))
                        || structure.toc.as_ref().is_some_and(|t| n <= usize::from(t.depth.unwrap_or(3)))
                })
        };
        plan.style_map.retain(|_, to| needed(to));
        plan.paragraph_rules.retain(|r| needed(&r.style));
        plan.compile().map_err(|e| e.to_string())?;
        Ok(plan)
    }

    /// 认出来的全部角色（核对、分区用）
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
            toc_at: self.layout.toc_at.clone(),
            skip_equations: self.layout.skip_equations.clone(),
            total_labels: self.layout.total_labels.clone(),
        };
        plan.compile().map_err(|e| e.to_string())?;
        Ok(plan)
    }
}
