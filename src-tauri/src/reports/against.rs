//! 提交稿对照基准（建它时终稿的原文）：保护项一个不少，段落一一对应。只看字，不碰文件、不调模型。
//!
//! **一块**：段落、列表每条、引用块和脚注里的每段、标题、表格、代码、独立公式、单独成段的图、HTML。
//! `$$…$$` 写在一段中间的也单独算一块，前后各成一段（空不空行都一样）。分隔线不算。
//!
//! **怎么对上**：同类的块按先后对齐，相似度看字（汉字两两成组、西文按词，少见的分量重）和保护项。
//! 差一块也只点那一块；对上的（含并了、拆了、挪了位置的）照样往下比保护项。夹在中间、长而完全不像的一对算换掉了：少一段、多一段。
//!
//! **一段里比什么**（都按次数，术语除外）：
//!
//! - 引用：键加页码；只有页码不一样的说页码变了。写法不对的照原样比。
//! - 占位符：连 `|值`；前面有反斜杠的另算一种。
//! - 公式、行内代码：连续空白算一个，别的逐字。里面的数字、引用不另算。
//! - 数字：年份、编号、日期都算。全角、千分位、`百分之`、科学计数、万和亿换算后一样的算没变（`3.5 万` 和 `35000`）；
//!   小数末尾的零算变了（`5.30` 和 `5.3`），`%` 和百分点不一样，负号算数的一部分。`3-5%` 和 `3%-5%` 一样。
//!   一百以内的整数改成汉字、反过来（`3 个` 和 `三个`）不算变。
//!   只比有哪些数，一段里两个数对调看不出来。数一样、前面的 `<`、`>`、`=`（和「低于、超过」这类字）反了，也报。
//! - 链接的地址、脚注号。
//! - 术语：这段有过的还得有，次数不管；西文认整词（复数的 s 放过），中西文之间空不空格都一样。
//!
//! 一段的问题合成一条：有少的、改了的是 `lost`，只有多的是 `extra`。多出来的引用在著录表里有的另起一条 `cite_added`。
//! 表格行列数没变就逐格比，整张表合成一条；变了只报 `frozen`。图题照段落比，地址不许变。
//!
//! 引用块里的字改了只提醒（多半是别人的原话）。大纲头里只看 `数据`、`术语`；参考文献只看原有的条目还在不在、变没变。

use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use pulldown_cmark::{CodeBlockKind, Event, LinkType, Tag, TagEnd};
use regex::Regex;
use yaml_rust2::Yaml;

use crate::import::commands::percent_decode;
use crate::notes::markdown::{split_head, yaml};
use crate::text::halfwidth;

use super::cite::{self, Bibliography, CITE};
use super::layout::{OUTLINE, REFERENCES, events};
use super::metrics::{Dec, Masked, escaped, marks};
use super::numbers::{self, EXPONENT, FRACTION, Finding, GROUPED, MULTI, OPAQUE, PLAIN, RANGE_SEP, Seg, TIMES_TEN, clip, normalize};

/// 一处最多列几样
const LISTED: usize = 5;
/// 对齐时，对上一块至少比空着强这么多
const PAIRED: f32 = 0.02;
/// 两块长段落低于这个相似度，不算同一段
const UNLIKE: f32 = 0.08;
/// 多少个字以上才拿 `UNLIKE` 说话
const LONG: usize = 25;
/// 低于这个相似度的一对，先看看是不是旁边那段拆出来、并进来的
const WEAK: f32 = 0.25;
/// 挪了位置的至少这么像（不相干的两段在 0.05 上下，认真改写过的多在 0.15 以上）
const MOVED: f32 = 0.12;
/// 并进去、拆出来的让相似度多这么些就算；
const GAIN: f32 = 0.02;
/// 或者它的字有这么多在对面、相似度也没低多少（拆出来的一句改得多，两边一比反而略低）
const COVER: f32 = 0.15;
/// 对齐时最多偏离对角线几块
const BAND: usize = 80;

/// 一边的稿子：文件名和全文。章节按大纲的先后
pub(super) struct Side<'a> {
    pub(super) outline: Option<&'a str>,
    pub(super) references: Option<&'a str>,
    pub(super) chapters: Vec<(&'a str, &'a str)>,
}

#[derive(Default)]
pub(super) struct Compared {
    pub(super) findings: Vec<Finding>,
    pub(super) notices: Vec<String>,
}

/// `terms`：基准大纲头里的术语
pub(super) fn compare(base: &Side<'_>, now: &Side<'_>, terms: &[String]) -> Compared {
    let mut out = Compared::default();
    outlines(base.outline.unwrap_or_default(), now.outline.unwrap_or_default(), &mut out);
    order(base, now, &mut out.findings);
    let keys: Vec<&str> = entries(now.references).into_iter().map(|(key, _)| key).collect();
    let mut terms: Vec<(String, &str)> = terms.iter().map(|term| (fold(term), term.trim())).filter(|(plain, _)| !plain.is_empty()).collect();
    terms.sort_by_key(|(plain, _)| std::cmp::Reverse(plain.len()));
    terms.dedup();
    for (file, old) in &base.chapters {
        let Some((_, new)) = now.chapters.iter().find(|(name, _)| name == file) else {
            out.findings.push(finding("paragraph", file, 0, "", "少了这一章。照终稿补回来。".into()));
            continue;
        };
        if old != new {
            chapter(file, old, new, &terms, &keys, &mut out);
        }
    }
    for (file, _) in &now.chapters {
        if !base.chapters.iter().any(|(name, _)| name == file) {
            out.findings.push(finding("paragraph", file, 0, "", "多了这一章，终稿里没有。".into()));
        }
    }
    references(base.references, now.references, &mut out.findings);
    out
}

fn finding(kind: &'static str, file: &str, line: usize, excerpt: &str, message: String) -> Finding {
    Finding { kind, file: file.into(), line, excerpt: clip(excerpt), message, key: None, expect: None, write: None }
}

// ---------- 大纲、参考文献 ----------

fn outlines(base: &str, now: &str, out: &mut Compared) {
    let read = |md| split_head(md).and_then(|(head, _)| yaml(head));
    let (Ok(old), Ok(new)) = (read(base), read(now)) else {
        out.notices.push(format!("{OUTLINE} 的头读不了，没对照「数据」「术语」。"));
        return;
    };
    for field in ["数据", "术语"] {
        let (old, new) = (words(&old[field], field == "术语"), words(&new[field], field == "术语"));
        if old == new {
            continue;
        }
        let line = split_head(now).ok().and_then(|(head, _)| {
            head.lines().position(|line| line.trim_start_matches(['"', '\'']).starts_with(field)).map(|at| at + 2)
        }).unwrap_or(1);
        let shown = |list: &[String]| if list.is_empty() { "空的".into() } else { format!("「{}」", list.join("、")) };
        let message = if field == "数据" {
            format!("头里的「数据」原来是{}，现在是{}。改回去。", shown(&old), shown(&new))
        } else {
            let only = |a: &[String], b: &[String]| a.iter().filter(|word| !b.contains(word)).cloned().collect::<Vec<_>>();
            let parts: Vec<String> = [("少了", only(&old, &new)), ("多了", only(&new, &old))].into_iter()
                .filter(|(_, list)| !list.is_empty()).map(|(verb, list)| format!("{verb}{}", shown(&list))).collect();
            format!("头里的「术语」{}。改回去。", parts.join("，"))
        };
        out.findings.push(finding("frozen", OUTLINE, line, "", message));
    }
}

/// 头里的一项写成一列词，次序不管；`split`：一行字照顿号、逗号、分号拆开
fn words(value: &Yaml, split: bool) -> Vec<String> {
    let mut out: Vec<String> = match value {
        Yaml::Array(list) => list.iter().flat_map(|item| words(item, false)).collect(),
        Yaml::String(s) | Yaml::Real(s) if split => s.split(['、', '，', ',', '；', ';', '\n']).map(|s| s.trim().into()).collect(),
        Yaml::String(s) | Yaml::Real(s) => vec![s.trim().into()],
        Yaml::Integer(n) => vec![n.to_string()],
        Yaml::Boolean(b) => vec![b.to_string()],
        _ => Vec::new(),
    };
    out.retain(|word| !word.is_empty());
    out.sort();
    out.dedup();
    out
}

/// 两边都有的章，先后要一样
fn order(base: &Side<'_>, now: &Side<'_>, findings: &mut Vec<Finding>) {
    let shared = |a: &Side<'_>, b: &Side<'_>| -> Vec<String> {
        a.chapters.iter().filter(|(file, _)| b.chapters.iter().any(|(other, _)| other == file)).map(|(file, _)| file.to_string()).collect()
    };
    let (old, new) = (shared(base, now), shared(now, base));
    if old != new {
        findings.push(finding("paragraph", OUTLINE, 0, "", format!("章的先后变了，终稿是：{}。改回去。", old.join("、"))));
    }
}

fn bare(md: &str) -> &str {
    md.strip_prefix('\u{feff}').unwrap_or(md)
}

fn entries(md: Option<&str>) -> Vec<(&str, &str)> {
    Bibliography::read(md.map(bare), &mut Vec::new()).entries
}

fn references(base: Option<&str>, now: Option<&str>, findings: &mut Vec<Finding>) {
    let Some(old) = base.filter(|md| !bare(md).trim().is_empty()) else { return };
    let Some(new) = now else {
        findings.push(finding("frozen", REFERENCES, 0, "", "没有这个文件了。照终稿补回来。".into()));
        return;
    };
    let (before, after) = (entries(base), entries(now));
    if before.is_empty() && squeeze(bare(old)) != squeeze(bare(new)) {
        findings.push(finding("frozen", REFERENCES, 0, "", "和终稿的不一样。原有的条目不改。".into()));
    }
    for (key, entry) in before {
        let Some((_, changed)) = after.iter().find(|(other, _)| *other == key) else {
            findings.push(finding("frozen", REFERENCES, 0, "", format!("少了「{key}」这一条：{}。补回来。", head(entry))));
            continue;
        };
        if squeeze(entry) != squeeze(changed) {
            // `changed` 是 `new` 里的一段
            let line = new[..changed.as_ptr() as usize - new.as_ptr() as usize].matches('\n').count() + 1;
            findings.push(finding("frozen", REFERENCES, line, changed, format!("「{key}」这一条的著录改了，照终稿改回去。")));
        }
    }
}

// ---------- 字 ----------

/// 连续的空白并成一个空格，去掉首尾的
fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 开头几个字
fn head(text: &str) -> String {
    let text = squeeze(text);
    match text.char_indices().nth(16) {
        Some((at, _)) => format!("「{}…」", &text[..at]),
        None => format!("「{text}」"),
    }
}

/// 找词用：小写、半角，各种连字符算一样，中文旁边的空白不要
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars().map(halfwidth) {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if std::mem::take(&mut space) && c.is_ascii() && out.chars().next_back().is_some_and(|last| last.is_ascii()) {
            out.push(' ');
        }
        match c {
            '\u{2010}'..='\u{2013}' | '−' => out.push('-'),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// 词在哪几处；西文要是整词，后面跟复数的 s 放过
fn spots(text: &str, word: &str) -> Vec<Range<usize>> {
    let letter = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    text.match_indices(word).map(|(at, _)| at..at + word.len()).filter(|spot| {
        let rest = &text[spot.end..];
        let rest = rest.strip_prefix('s').unwrap_or(rest);
        !(letter(word.chars().next()) && letter(text[..spot.start].chars().next_back())
            || letter(word.chars().next_back()) && letter(rest.chars().next()))
    }).collect()
}

// ---------- 保护项 ----------

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Sort {
    Cite,
    Mark,
    Formula,
    Number,
    Code,
    Link,
    Note,
    Picture,
}

impl Sort {
    fn name(self) -> &'static str {
        match self {
            Self::Cite => "引用",
            Self::Mark => "占位符",
            Self::Formula => "公式",
            Self::Number => "数字",
            Self::Code => "代码",
            Self::Link => "链接",
            Self::Note => "脚注",
            Self::Picture => "图",
        }
    }
}

struct Item {
    sort: Sort,
    /// 归一以后的样子，拿它比
    key: String,
    shown: String,
    /// 引用的键
    cited: Option<String>,
    /// 引用的页码；数字前面的比较号
    extra: Option<String>,
    /// 数字后面的那个字
    next: Option<char>,
}

impl Item {
    fn new(sort: Sort, key: String, shown: String) -> Self {
        Self { sort, key, shown, cited: None, extra: None, next: None }
    }
}

/// 一段字、一格、一个图题
#[derive(Default)]
struct Passage {
    /// 看得见的字，引用、占位符、公式、代码换成一个占位的字
    plain: String,
    items: Vec<Item>,
}

static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https?://[^\s，。；、（）《》<>"“”]+"#).unwrap());

impl Passage {
    fn new(seg: &Seg, mut items: Vec<Item>, md: &Masked<'_>) -> Self {
        let text = seg.text.as_str();
        let mut holes: Vec<Range<usize>> = Vec::new();
        for found in CITE.find_iter(text).filter(|m| !escaped(&md.text, seg.source(m.start()))) {
            holes.push(found.range());
            let source = &found.as_str()[1..found.len() - 1];
            let Some(keys) = cite::keys(source) else {
                items.push(Item { cited: Some(source.into()), ..Item::new(Sort::Cite, source.into(), found.as_str().into()) });
                continue;
            };
            for (key, page) in keys {
                let page = page.map(fold).filter(|page| !page.is_empty());
                let shown = page.as_ref().map_or_else(|| format!("[@{key}]"), |page| format!("[@{key}, {page}]"));
                items.push(Item { cited: Some(key.into()), extra: page, ..Item::new(Sort::Cite, shown.clone(), shown) });
            }
        }
        for (range, _) in marks(text, md) {
            if holes.iter().any(|hole| hole.start < range.end && range.start < hole.end) {
                continue;
            }
            let raw = md.restore(&text[range.clone()], true).unwrap_or_else(|| text[range.clone()].into()).replace("\\|", "|");
            let raw = if escaped(&md.text, seg.source(range.start)) { format!("\\{raw}") } else { raw };
            items.push(Item::new(Sort::Mark, raw.clone(), raw));
            holes.push(range);
        }
        for found in URL.find_iter(text) {
            let url = found.as_str().trim_end_matches(['.', ',', ';', ')', ']', ':']);
            let range = found.start()..found.start() + url.len();
            if !holes.iter().any(|hole| hole.start < range.end && range.start < hole.end) {
                items.push(Item::new(Sort::Link, url.into(), url.into()));
                holes.push(range);
            }
        }
        holes.sort_by_key(|hole| hole.start);
        let mut plain = String::with_capacity(text.len());
        let mut last = 0;
        for hole in holes {
            plain.push_str(&text[last..hole.start]);
            plain.push(OPAQUE);
            last = hole.end;
        }
        plain.push_str(&text[last..]);
        items.extend(digits(&plain));
        Self { plain, items }
    }
}

static LESS_MORE: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"(?i)(?:(<=?|≤|小于或?等于|不超过|不高于|不大于|不多于|小于|低于|少于|不足|不到|至多|less than|below|at most)|(>=?|≥|大于或?等于|不低于|不小于|不少于|大于|高于|多于|超过|至少|greater than|more than|above|at least)|(=|等于|equals?))\s*$",
).unwrap());
static RAISED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[⁺⁻]?[⁰¹²³⁴⁵⁶⁷⁸⁹]+").unwrap());

struct Number {
    /// `3.2.1` 这种不是一个数的，照原样比
    value: Option<Dec>,
    /// 数量级（万是 4；百分数不算在里面）
    exp: i32,
    unit: &'static str,
    /// 单位是自己写的
    own: bool,
    shown: String,
    end: usize,
    sign: Option<&'static str>,
}

/// 一段字里写的每个数
fn digits(text: &str) -> Vec<Item> {
    let mut out: Vec<Number> = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let (before, rest) = (&text[..at], &text[at..]);
        let previous = before.chars().next_back();
        // `.05` 的点前面有字的是句点（`Fig.3`）
        if !(c.is_ascii_digit() || c == '.' && FRACTION.is_match(rest) && !previous.is_some_and(char::is_alphanumeric)) {
            at += c.len_utf8();
            continue;
        }
        if let Some(m) = MULTI.find(rest) {
            at += m.end();
            out.push(Number { value: None, exp: 0, unit: "", own: false, shown: m.as_str().into(), end: at, sign: None });
            continue;
        }
        let grouped = GROUPED.find(rest).filter(|m| !rest[m.end()..].starts_with(|c: char| c.is_ascii_digit()));
        let mut len = grouped.or_else(|| PLAIN.find(rest)).map_or(1, |m| m.end());
        if grouped.is_some() && let Some(m) = FRACTION.find(&rest[len..]) {
            len += m.end();
        }
        let mantissa = rest[..len].replace(',', "");
        let mut exp = 0;
        if let Some(m) = EXPONENT.captures(&rest[len..]).filter(|m| !rest[len + m[0].len()..].starts_with(|c: char| c.is_ascii_alphanumeric())) {
            exp = m[1].parse().unwrap_or(0);
            len += m[0].len();
        } else if let Some(m) = TIMES_TEN.captures(&rest[len..]) {
            exp = m.get(1).and_then(|e| e.as_str().parse().ok()).or_else(|| m.get(2).and_then(|e| numbers::superscript(e.as_str()))).unwrap_or(0);
            len += m[0].len();
        }
        let tail = rest[len..].trim_start();
        let (scale, percent, wide) = numbers::unit_scale(tail);
        let own = wide > 0;
        let end = if own { text.len() - tail.len() + wide } else { at + len };
        let mut unit = match (percent, numbers::is_points(&tail[..wide])) {
            (true, true) => "pp",
            (true, false) => "%",
            _ => "",
        };
        if !own && before.trim_end().ends_with("百分之") {
            unit = "%";
        }
        // 「系数为-0.12」是负号；「3-5」「3 月-5 月」「COVID-19」是连接号
        let neg = matches!(previous, Some('-' | '–')) && !before.trim_end_matches(['-', '–']).ends_with(|c: char| {
            c.is_ascii_alphanumeric() || "%)）]—年月日号元万亿千百人个点章节".contains(c) || c == OPAQUE
        });
        let mut value = Dec::parse(&mantissa);
        if let Some(value) = &mut value {
            value.neg = neg && value.digits != "0";
        }
        let near = before.char_indices().rev().nth(20).map_or(before, |(i, _)| &before[i..]);
        let near = if neg { near.trim_end_matches(['-', '–']) } else { near };
        let sign = LESS_MORE.captures(near).map(|m| if m.get(1).is_some() { "<" } else if m.get(2).is_some() { ">" } else { "=" });
        if let Some(last) = out.last_mut().filter(|last| own && !last.own && last.unit.is_empty()) {
            let between = &text[last.end..at];
            if RANGE_SEP.is_match(between) || between.trim() == "±" {
                (last.unit, last.own) = (unit, true);
                last.exp += if percent { 0 } else { scale };
            }
        }
        let shown = format!("{}{}", if neg { "-" } else { "" }, &text[at..end]);
        out.push(Number { value, exp: exp + if percent { 0 } else { scale }, unit, own, shown, end, sign });
        at = end;
        // `10⁻⁵`：上标另算一个数
        if let Some(m) = RAISED.find(&text[at..]) {
            at += m.end();
            out.push(Number { value: None, exp: 0, unit: "", own: false, shown: m.as_str().into(), end: at, sign: None });
        }
    }
    out.into_iter().map(|n| {
        let key = match n.value {
            None => n.shown.clone(),
            Some(value) => {
                let (mut digits, mut point) = (value.digits, value.point - n.exp);
                while point <= 0 && digits.len() > 1 && digits.ends_with('0') {
                    digits.pop();
                    point -= 1;
                }
                format!("{}{digits}/{point}{}", if value.neg { "-" } else { "" }, n.unit)
            }
        };
        let next = text[n.end..].trim_start().chars().next().filter(|c| c.is_alphanumeric());
        Item { extra: n.sign.map(Into::into), next, ..Item::new(Sort::Number, key, n.shown) }
    }).collect()
}

/// 一百以内的整数、百分数写成汉字；别的是空。「一、两、十」到处都是，要连着后面那个字才认
fn spelled(item: &Item) -> Vec<String> {
    let shown = item.shown.as_str();
    const HAN: [&str; 11] = ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九", "十"];
    let (number, prefix) = shown.strip_suffix('%').map_or((shown, ""), |number| (number.trim_end(), "百分之"));
    let Some(n) = number.parse::<usize>().ok().filter(|n| *n < 100 && number.len() <= 2) else { return Vec::new() };
    let word = match n {
        0..=10 => HAN[n].to_string(),
        _ => format!("{}十{}", if n < 20 { "" } else { HAN[n / 10] }, if n % 10 == 0 { "" } else { HAN[n % 10] }),
    };
    let mut out = vec![format!("{prefix}{word}")];
    if prefix.is_empty() && matches!(n, 0..=2 | 10) {
        let Some(next) = item.next else { return Vec::new() };
        if n == 2 {
            out.push("两".into());
        }
        out.iter_mut().for_each(|word| word.push(next));
    }
    out
}

/// 一段前后差在哪，写成一句句话
#[derive(Default)]
struct Diff {
    lost: Vec<String>,
    extra: Vec<String>,
    cites: Vec<String>,
}

fn list(items: &[&Item]) -> String {
    let shown: Vec<&str> = items.iter().take(LISTED).map(|item| item.shown.as_str()).collect();
    let more = if items.len() > LISTED { format!("等 {} 个", items.len()) } else { String::new() };
    format!(" {}{more}", shown.join("、"))
}

/// `a` 比 `b` 多出来的，按出现的先后
fn surplus<'p>(a: &[&'p Item], b: &[&Item]) -> Vec<&'p Item> {
    let mut left: HashMap<&str, usize> = HashMap::new();
    for item in b {
        *left.entry(&item.key).or_default() += 1;
    }
    a.iter().copied().filter(|item| match left.get_mut(item.key.as_str()) {
        Some(n) if *n > 0 => {
            *n -= 1;
            false
        }
        _ => true,
    }).collect()
}

/// `base`、`now` 各是对上的几段（并了、拆了的不止一段）
fn differ(base: &[&Passage], now: &[&Passage], terms: &[(String, &str)], keys: &[&str], place: &str, out: &mut Diff) {
    let all = |side: &[&Passage]| side.iter().map(|passage| passage.plain.as_str()).collect::<Vec<_>>().join("\n");
    let (old_text, new_text) = (all(base), all(now));
    let mut lost_here = Vec::new();
    let mut extra_here = Vec::new();
    fn of<'p>(side: &[&'p Passage], sort: Sort) -> Vec<&'p Item> {
        side.iter().flat_map(|passage| &passage.items).filter(|item| item.sort == sort).collect()
    }
    for sort in [Sort::Cite, Sort::Mark, Sort::Formula, Sort::Number, Sort::Code, Sort::Link, Sort::Note, Sort::Picture] {
        let (old, new) = (of(base, sort), of(now, sort));
        let (mut lost, mut extra) = (surplus(&old, &new), surplus(&new, &old));
        match sort {
            Sort::Cite => {
                // 键没变，只是页码不一样
                lost.retain(|item| {
                    let Some(at) = extra.iter().position(|other| other.cited == item.cited) else { return true };
                    let key = item.cited.as_deref().unwrap_or_default();
                    lost_here.push(match (&item.extra, &extra.remove(at).extra) {
                        (Some(old), Some(new)) => format!("引用 {key} 的页码从「{old}」变成了「{new}」"),
                        (Some(old), None) => format!("引用 {key} 少了页码「{old}」"),
                        (_, new) => format!("引用 {key} 多了页码「{}」", new.as_deref().unwrap_or_default()),
                    });
                    false
                });
                let known: Vec<&Item> = extra.iter().copied().filter(|item| item.cited.as_deref().is_some_and(|key| keys.contains(&key))).collect();
                if !known.is_empty() {
                    out.cites.push(format!("{place}多了引用{}", list(&known)));
                }
                extra.retain(|item| !item.cited.as_deref().is_some_and(|key| keys.contains(&key)));
                if !extra.is_empty() {
                    extra_here.push(format!("多了引用{}，参考文献.md 里没有", list(&extra)));
                    extra.clear();
                }
            }
            Sort::Number => {
                rewritten(&mut lost, &old_text, &new_text);
                rewritten(&mut extra, &new_text, &old_text);
                regrouped(&mut lost, &mut extra);
                regrouped(&mut extra, &mut lost);
                lost_here.extend(turned(&old, &new));
            }
            _ => {}
        }
        if let ([a], [b]) = (&lost[..], &extra[..]) {
            lost_here.push(format!("{} {} 成了 {}", sort.name(), a.shown, b.shown));
            continue;
        }
        if !lost.is_empty() {
            lost_here.push(format!("少了{}{}", sort.name(), list(&lost)));
        }
        if !extra.is_empty() {
            extra_here.push(format!("多了{}{}", sort.name(), list(&extra)));
        }
    }
    let gone = missing_terms(&old_text, &new_text, terms);
    if !gone.is_empty() {
        lost_here.push(format!("少了术语「{}」", gone.join("」「")));
    }
    out.lost.extend(lost_here.into_iter().map(|text| format!("{place}{text}")));
    out.extra.extend(extra_here.into_iter().map(|text| format!("{place}{text}")));
}

/// 换成汉字写的数不算少：另一边多出来几处汉字，就放过几个
fn rewritten(gone: &mut Vec<&Item>, here: &str, there: &str) {
    let mut used: HashMap<String, usize> = HashMap::new();
    gone.retain(|item| !spelled(item).into_iter().any(|word| {
        let spare = there.matches(&word).count().saturating_sub(here.matches(&word).count());
        let used = used.entry(word).or_default();
        *used += 1;
        *used <= spare
    }));
}

/// `12 345`、`12，345` 认成两个数：拼起来和另一边的一个数一样，两边都放过
fn regrouped(whole: &mut Vec<&Item>, pieces: &mut Vec<&Item>) {
    whole.retain(|item| {
        let target = item.shown.replace([',', ' '], "");
        for from in 0..pieces.len() {
            let mut joined = String::new();
            for to in from..pieces.len() {
                let part = &pieces[to].shown;
                let lead = part.bytes().take_while(u8::is_ascii_digit).count();
                if !(if to == from { 1..=3 } else { 3..=3 }).contains(&lead) {
                    break;
                }
                joined.push_str(&part.replace(' ', ""));
                if to > from && joined == target {
                    pieces.drain(from..=to);
                    return false;
                }
            }
        }
        true
    });
}

/// 数还在，前面的比较号反了
fn turned(old: &[&Item], new: &[&Item]) -> Vec<String> {
    let count = |side: &[&Item], key: &str, sign: &str| side.iter().filter(|item| item.key == key && item.extra.as_deref() == Some(sign)).count();
    let mut out: Vec<String> = Vec::new();
    for item in old {
        let Some(sign) = item.extra.as_deref().filter(|sign| count(new, &item.key, sign) < count(old, &item.key, sign)) else { continue };
        if let Some(other) = ["<", ">", "="].into_iter().find(|other| *other != sign && count(new, &item.key, other) > count(old, &item.key, other)) {
            out.push(format!("数字 {} 前面的「{sign}」成了「{other}」", item.shown));
        }
    }
    out.dedup();
    out
}

/// 原来有、现在没有的术语。原来的先认长词，长词盖住的短词不算；现在的只要出现就算
fn missing_terms<'t>(old: &str, new: &str, terms: &[(String, &'t str)]) -> Vec<&'t str> {
    if terms.is_empty() {
        return Vec::new();
    }
    let (old, new) = (fold(old), fold(new));
    let mut taken: Vec<Range<usize>> = Vec::new();
    let mut out = Vec::new();
    for (plain, term) in terms {
        let free: Vec<_> = spots(&old, plain).into_iter().filter(|spot| !taken.iter().any(|t| t.start < spot.end && spot.start < t.end)).collect();
        if !free.is_empty() && spots(&new, plain).is_empty() {
            out.push(*term);
        }
        taken.extend(free);
    }
    out
}

// ---------- 切块 ----------

#[derive(Clone, Copy, PartialEq)]
enum Prose {
    Plain,
    Item,
    Quote,
    Note,
}

impl Prose {
    fn name(self) -> &'static str {
        match self {
            Self::Plain => "普通段落",
            Self::Item => "列表的一条",
            Self::Quote => "引用块",
            Self::Note => "脚注",
        }
    }
}

enum Body {
    Prose(Prose, Passage),
    Heading(u8, String),
    Table(Vec<(usize, Vec<Passage>)>),
    /// 地址、图题
    Picture(String, Passage),
    /// 语言和代码
    Code(String),
    Math(String),
    Html(String),
}

struct Block {
    body: Body,
    line: usize,
    /// 原文，换行一律 `\n`
    raw: String,
    /// 比相似度用的词的编号，排好、不重复
    grams: Vec<u32>,
}

impl Block {
    /// 同类的才能对上
    fn class(&self) -> u8 {
        match self.body {
            Body::Prose(..) => 0,
            Body::Heading(..) => 1,
            Body::Table(_) => 2,
            Body::Picture(..) => 3,
            Body::Code(_) => 4,
            Body::Math(_) => 5,
            Body::Html(_) => 6,
        }
    }

    fn name(&self) -> &'static str {
        ["段", "个标题", "张表", "张图", "块代码", "个独立公式", "块 HTML"][self.class() as usize]
    }

    fn passage(&self) -> Option<&Passage> {
        match &self.body {
            Body::Prose(_, passage) | Body::Picture(_, passage) => Some(passage),
            _ => None,
        }
    }
}

/// 正在攒的一段字
#[derive(Default)]
struct Draft {
    seg: Seg,
    items: Vec<Item>,
    range: Option<Range<usize>>,
    /// 图的地址
    pictures: Vec<String>,
    /// 图以外还有东西
    outside: bool,
}

struct Cutter<'a> {
    md: &'a Masked<'a>,
    /// 每个换行的位置
    breaks: Vec<usize>,
    draft: Draft,
    out: Vec<Block>,
    /// 引用块、脚注、列表各套了几层
    depth: [usize; 3],
}

impl Cutter<'_> {
    fn line(&self, at: usize) -> usize {
        self.breaks.partition_point(|&b| b < at) + 1
    }

    fn raw(&self, text: &str) -> String {
        self.md.restore(text, false).unwrap_or_else(|| text.into())
    }

    fn put(&mut self, body: Body, range: Range<usize>) {
        let raw = self.md.raw(range.clone()).trim().replace('\r', "");
        self.out.push(Block { body, line: self.line(range.start), raw, grams: Vec::new() });
    }

    fn reach(&mut self, span: &Range<usize>, in_picture: bool) {
        let range = self.draft.range.get_or_insert(span.clone());
        range.end = range.end.max(span.end);
        self.draft.outside |= !in_picture;
    }

    fn passage(&mut self) -> Passage {
        let Draft { seg, mut items, pictures, .. } = std::mem::take(&mut self.draft);
        items.extend(pictures.into_iter().map(|url| Item::new(Sort::Picture, url.clone(), url)));
        Passage::new(&seg, items, self.md)
    }

    fn flush(&mut self) {
        let Some(range) = self.draft.range.clone() else { return };
        if !self.draft.outside && self.draft.pictures.len() == 1 {
            let url = self.draft.pictures.remove(0);
            let passage = self.passage();
            return self.put(Body::Picture(url, passage), range);
        }
        let kind = match self.depth {
            [0, 0, 0] => Prose::Plain,
            [0, 0, _] => Prose::Item,
            [0, ..] => Prose::Note,
            _ => Prose::Quote,
        };
        let passage = self.passage();
        if !passage.plain.trim().is_empty() || !passage.items.is_empty() {
            self.put(Body::Prose(kind, passage), range);
        }
    }

    fn cut(mut self, events: &[(Event<'_>, Range<usize>)]) -> Vec<Block> {
        let (mut picture, mut address) = (0, false);
        let mut table: Option<Vec<(usize, Vec<Passage>)>> = None;
        let mut i = 0;
        while let Some((event, span)) = events.get(i) {
            i += 1;
            match event {
                Event::Start(Tag::CodeBlock(kind)) => {
                    self.flush();
                    let mut text = match kind {
                        CodeBlockKind::Fenced(info) => format!("{}\n", info.trim()),
                        CodeBlockKind::Indented => "\n".into(),
                    };
                    while let Some((Event::Text(t), _)) = events.get(i) {
                        text.push_str(t);
                        i += 1;
                    }
                    let text = self.raw(&text).replace('\r', "");
                    self.put(Body::Code(text.trim_end().into()), span.clone());
                }
                Event::Start(Tag::HtmlBlock) => {
                    self.flush();
                    while !matches!(events.get(i), None | Some((Event::End(TagEnd::HtmlBlock), _))) {
                        i += 1;
                    }
                    let text = squeeze(self.md.raw(span.clone()));
                    self.put(Body::Html(text), span.clone());
                }
                Event::Start(Tag::Table(_)) => {
                    self.flush();
                    table = Some(Vec::new());
                }
                Event::Start(Tag::TableHead | Tag::TableRow) => {
                    let line = self.line(span.start);
                    if let Some(rows) = &mut table {
                        rows.push((line, Vec::new()));
                    }
                }
                Event::End(TagEnd::TableCell) => {
                    let passage = self.passage();
                    if let Some((_, row)) = table.as_mut().and_then(|rows| rows.last_mut()) {
                        row.push(passage);
                    }
                }
                Event::End(TagEnd::Table) => {
                    let rows = table.take().unwrap_or_default();
                    self.put(Body::Table(rows), span.clone());
                }
                Event::Start(Tag::Heading { .. }) => self.flush(),
                Event::End(TagEnd::Heading(level)) => {
                    let range = self.draft.range.clone().unwrap_or(span.clone());
                    self.draft = Draft::default();
                    let text = squeeze(self.md.raw(range.clone()));
                    self.put(Body::Heading(*level as u8, text), range);
                }
                Event::Start(tag @ (Tag::BlockQuote(_) | Tag::FootnoteDefinition(_) | Tag::List(_))) => {
                    self.flush();
                    self.depth[match tag { Tag::BlockQuote(_) => 0, Tag::List(_) => 2, _ => 1 }] += 1;
                }
                Event::End(tag @ (TagEnd::BlockQuote(_) | TagEnd::FootnoteDefinition | TagEnd::List(_))) => {
                    self.flush();
                    self.depth[match tag { TagEnd::BlockQuote(_) => 0, TagEnd::List(_) => 2, _ => 1 }] -= 1;
                }
                Event::Start(Tag::Paragraph | Tag::Item) | Event::End(TagEnd::Paragraph | TagEnd::Item) | Event::Rule => self.flush(),
                Event::Start(Tag::Image { dest_url, .. }) => {
                    self.reach(span, true);
                    let url = percent_decode(&self.raw(dest_url));
                    self.draft.pictures.push(url);
                    picture += 1;
                }
                Event::End(TagEnd::Image) => picture -= 1,
                Event::Start(Tag::Link { link_type, dest_url, .. }) => {
                    self.reach(span, picture > 0);
                    let url = self.raw(dest_url);
                    self.draft.items.push(Item::new(Sort::Link, url.clone(), url));
                    // `<https://…>`：显示的字就是地址
                    address = matches!(link_type, LinkType::Autolink | LinkType::Email);
                }
                Event::End(TagEnd::Link) => address = false,
                Event::Text(_) if address => {}
                Event::Text(text) => {
                    self.reach(span, picture > 0);
                    // 转义的字（`&amp;`）和原文不一样长，整个指到它开头
                    let same = self.md.text.get(span.clone()) == Some(text.as_ref());
                    normalize(text, |c, at| self.draft.seg.push(c, if same { span.start + at } else { span.start }));
                }
                Event::DisplayMath(tex) if table.is_none() && picture == 0 => {
                    self.flush();
                    let tex = squeeze(&self.raw(tex));
                    self.put(Body::Math(tex), span.clone());
                }
                Event::InlineMath(text) | Event::DisplayMath(text) | Event::Code(text) => {
                    self.reach(span, picture > 0);
                    self.draft.seg.push(OPAQUE, span.start);
                    let text = squeeze(&self.raw(text));
                    self.draft.items.push(match event {
                        Event::Code(_) => Item::new(Sort::Code, text.clone(), format!("`{text}`")),
                        _ => Item::new(Sort::Formula, text.clone(), format!("${text}$")),
                    });
                }
                Event::FootnoteReference(label) => {
                    self.reach(span, picture > 0);
                    self.draft.seg.push(OPAQUE, span.start);
                    self.draft.items.push(Item::new(Sort::Note, label.to_string(), format!("[^{label}]")));
                }
                // 引用不跨行，照排版的规矩
                Event::SoftBreak | Event::HardBreak | Event::InlineHtml(_) => self.draft.seg.push('\n', span.start),
                _ => {}
            }
        }
        self.flush();
        self.out
    }
}

fn blocks(md: &str) -> Vec<Block> {
    let masked = Masked::new(md);
    let events = events(&masked.text);
    let breaks = md.match_indices('\n').map(|(at, _)| at).collect();
    Cutter { md: &masked, breaks, draft: Draft::default(), out: Vec::new(), depth: [0; 3] }.cut(&events)
}

// ---------- 对齐 ----------

/// 一块里的词：汉字两两成组，西文按词；保护项各算一个
fn grams(block: &Block) -> Vec<String> {
    fn text(text: &str, out: &mut Vec<String>) {
        let mut word = String::new();
        let mut last: Option<char> = None;
        for c in text.chars().map(halfwidth).chain(std::iter::once(' ')) {
            if c.is_ascii_alphanumeric() {
                word.push(c.to_ascii_lowercase());
                last = None;
                continue;
            }
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            if !c.is_alphanumeric() {
                last = None;
                continue;
            }
            if let Some(last) = last {
                out.push([last, c].iter().collect());
            }
            last = Some(c);
        }
    }
    fn passage(p: &Passage, out: &mut Vec<String>) {
        text(&p.plain, out);
        out.extend(p.items.iter().map(|item| format!("\0{}{}", item.sort as u8, item.key)));
    }
    let mut out = Vec::new();
    match &block.body {
        Body::Prose(_, p) => passage(p, &mut out),
        Body::Picture(url, p) => {
            passage(p, &mut out);
            out.push(format!("\0{url}"));
        }
        Body::Heading(_, raw) | Body::Html(raw) => text(raw, &mut out),
        Body::Table(rows) => rows.iter().flat_map(|(_, row)| row).for_each(|p| passage(p, &mut out)),
        // 符号也算数
        Body::Code(raw) | Body::Math(raw) => {
            let chars: Vec<char> = raw.chars().filter(|c| !c.is_whitespace()).collect();
            out.extend(chars.windows(2).map(|pair| pair.iter().collect()));
        }
    }
    out
}

struct Aligner<'a> {
    base: &'a [Block],
    now: &'a [Block],
    /// 每个词的分量：越少见越重，保护项加倍
    weight: Vec<f32>,
}

/// 对上的一组：一对一，或并了（基准几块）、拆了（现在几块）
struct Group {
    base: Vec<usize>,
    now: Vec<usize>,
    moved: bool,
}

fn union<'a>(sets: impl Iterator<Item = &'a Vec<u32>>) -> Vec<u32> {
    let mut out: Vec<u32> = sets.flatten().copied().collect();
    out.sort_unstable();
    out.dedup();
    out
}

impl Aligner<'_> {
    fn total(&self, set: &[u32]) -> f32 {
        set.iter().map(|&id| self.weight[id as usize]).sum()
    }

    fn shared(&self, a: &[u32], b: &[u32]) -> f32 {
        let (mut i, mut j, mut shared) = (0, 0, 0.0);
        while i < a.len() && j < b.len() {
            match a[i].cmp(&b[j]) {
                std::cmp::Ordering::Less => i += 1,
                std::cmp::Ordering::Greater => j += 1,
                std::cmp::Ordering::Equal => {
                    shared += self.weight[a[i] as usize];
                    i += 1;
                    j += 1;
                }
            }
        }
        shared
    }

    fn sets(&self, a: &[u32], b: &[u32]) -> f32 {
        let all = self.total(a) + self.total(b);
        if all > 0.0 { 2.0 * self.shared(a, b) / all } else { 0.0 }
    }

    fn like(&self, base: &[usize], now: &[usize]) -> f32 {
        if let (&[b], &[n]) = (base, now) {
            let (b, n) = (&self.base[b], &self.now[n]);
            return if b.raw == n.raw { 1.0 } else { self.sets(&b.grams, &n.grams) };
        }
        self.sets(&union(base.iter().map(|&b| &self.base[b].grams)), &union(now.iter().map(|&n| &self.now[n].grams)))
    }

    /// 按先后对齐，一对一，相似度的和最大
    fn pairs(&self) -> Vec<(usize, usize)> {
        let (n, m) = (self.base.len(), self.now.len());
        let same = |(a, b): &(&Block, &Block)| a.class() == b.class() && a.raw == b.raw;
        let front = self.base.iter().zip(self.now).take_while(same).count();
        let back = self.base[front..].iter().rev().zip(self.now[front..].iter().rev()).take_while(same).count();
        let (rows, cols) = (n - front - back, m - front - back);
        let reach = BAND + rows.abs_diff(cols);
        let window = |i: usize| {
            let middle = (i * cols).checked_div(rows).unwrap_or(0);
            middle.saturating_sub(reach)..(middle + reach + 1).min(cols + 1)
        };
        // 每行只存对角线附近的；0 是空着这一块，1 是空着那一块，2 是对上
        let mut table: Vec<(usize, Vec<(f32, u8)>)> = Vec::with_capacity(rows + 1);
        for i in 0..=rows {
            let span = window(i);
            let mut row: Vec<(f32, u8)> = Vec::with_capacity(span.len());
            for j in span.clone() {
                let above = |j: usize| table.last().and_then(|(from, cells)| cells.get(j.checked_sub(*from)?)).map(|cell| cell.0);
                let mut best = if i == 0 && j == 0 { (0.0, 1) } else { (f32::MIN, 1) };
                if let Some(score) = above(j) {
                    best = (score, 0);
                }
                if let Some(&(score, _)) = row.last().filter(|cell| cell.0 > best.0) {
                    best = (score, 1);
                }
                if i > 0 && j > 0 && self.base[front + i - 1].class() == self.now[front + j - 1].class()
                    && let Some(score) = above(j - 1)
                {
                    let score = score + self.like(&[front + i - 1], &[front + j - 1]) + PAIRED;
                    if score >= best.0 {
                        best = (score, 2);
                    }
                }
                row.push(best);
            }
            table.push((span.start, row));
        }
        let mut out: Vec<_> = (0..front).map(|i| (i, i)).chain((0..back).map(|i| (n - 1 - i, m - 1 - i))).collect();
        let (mut i, mut j) = (rows, cols);
        while i > 0 || j > 0 {
            let (from, row) = &table[i];
            match row[j - from].1 {
                2 => {
                    (i, j) = (i - 1, j - 1);
                    out.push((front + i, front + j));
                }
                0 if i > 0 => i -= 1,
                _ => j -= 1,
            }
        }
        out.sort_unstable();
        out
    }

    fn prose(&self, group: &Group) -> bool {
        matches!(self.base[group.base[0]].body, Body::Prose(..))
    }

    /// 基准的（`old`）或现在的第 `at` 块该不该并进这一组：交回有多该，0 是不该
    fn joins(&self, group: &Group, old: bool, at: usize) -> f32 {
        let block = if old { &self.base[at] } else { &self.now[at] };
        let (mine, other) = if old { (&group.base, &group.now) } else { (&group.now, &group.base) };
        let beside = mine.first().is_some_and(|&first| first == at + 1) || mine.last().is_some_and(|&last| last + 1 == at);
        if group.moved || other.len() > 1 || !beside || !matches!(block.body, Body::Prose(..)) || !self.prose(group) {
            return 0.0;
        }
        let mut more = mine.clone();
        more.push(at);
        let (base, now) = if old { (&more, &group.now) } else { (&group.base, &more) };
        let gain = self.like(base, now) - self.like(&group.base, &group.now);
        let facing = union(other.iter().map(|&at| if old { &self.now[at].grams } else { &self.base[at].grams }));
        let cover = self.shared(&block.grams, &facing) / self.total(&block.grams).max(f32::MIN_POSITIVE);
        if gain > GAIN || (gain > -GAIN && cover > COVER) { gain.max(0.0) + cover } else { 0.0 }
    }

    fn groups(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = self.pairs().into_iter().map(|(b, n)| Group { base: vec![b], now: vec![n], moved: false }).collect();
        let keep: Vec<bool> = groups.iter().enumerate().map(|(at, group)| {
            let (b, n) = (group.base[0], group.now[0]);
            let like = self.like(&group.base, &group.now);
            if like >= WEAK || !self.prose(group) {
                return true;
            }
            let long = |block: &Block| block.passage().is_some_and(|p| p.plain.chars().filter(|c| c.is_alphanumeric()).count() >= LONG);
            if like < UNLIKE && long(&self.base[b]) && long(&self.now[n]) {
                return false;
            }
            let near = groups[at.saturating_sub(1)..(at + 2).min(groups.len())].iter();
            let better = near.map(|other| self.joins(other, true, b).max(self.joins(other, false, n))).fold(0.0, f32::max);
            better <= like.max(COVER) + 0.1
        }).collect();
        let mut keep = keep.into_iter();
        groups.retain(|_| keep.next().unwrap_or(true));

        let (mut free_base, mut free_now) = self.free(&groups);
        // 挪了位置的：最像的先认
        let mut moved: Vec<(f32, usize, usize)> = Vec::new();
        for &b in &free_base {
            for &n in free_now.iter().filter(|&&n| self.base[b].class() == self.now[n].class()) {
                let like = self.like(&[b], &[n]);
                if like >= MOVED {
                    moved.push((like, b, n));
                }
            }
        }
        moved.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, b, n) in moved {
            if free_base.contains(&b) && free_now.contains(&n) {
                free_base.retain(|&other| other != b);
                free_now.retain(|&other| other != n);
                // 夹在没对上的中间、前后没乱的，不算挪
                let crossed = groups.iter().any(|group| !group.moved && (group.base[0] < b) != (group.now[0] < n));
                groups.push(Group { base: vec![b], now: vec![n], moved: crossed });
            }
        }
        // 并了、拆了的：一块块并进旁边那组
        loop {
            let best = free_base.iter().map(|&b| (true, b)).chain(free_now.iter().map(|&n| (false, n)))
                .flat_map(|(old, at)| groups.iter().enumerate().map(move |(g, group)| (self.joins(group, old, at), g, old, at)))
                .filter(|(fit, ..)| *fit > 0.0).max_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, g, old, at)) = best else { break };
            let (side, free) = if old { (&mut groups[g].base, &mut free_base) } else { (&mut groups[g].now, &mut free_now) };
            side.push(at);
            side.sort_unstable();
            free.retain(|&other| other != at);
        }
        groups.sort_by_key(|group| group.now[0]);
        groups
    }

    /// 两边没对上的
    fn free(&self, groups: &[Group]) -> (Vec<usize>, Vec<usize>) {
        (
            (0..self.base.len()).filter(|at| !groups.iter().any(|g| g.base.contains(at))).collect(),
            (0..self.now.len()).filter(|at| !groups.iter().any(|g| g.now.contains(at))).collect(),
        )
    }
}

/// 相邻的排成一串
fn runs(list: &[usize]) -> impl Iterator<Item = &[usize]> {
    list.chunk_by(|a, b| a + 1 == *b)
}

// ---------- 一章 ----------

fn chapter(file: &str, old: &str, new: &str, terms: &[(String, &str)], keys: &[&str], out: &mut Compared) {
    let (mut base, mut now) = (blocks(bare(old)), blocks(bare(new)));
    let mut ids: HashMap<String, u32> = HashMap::new();
    let mut seen: Vec<f32> = Vec::new();
    let mut double: Vec<bool> = Vec::new();
    for block in base.iter_mut().chain(&mut now) {
        let list: Vec<u32> = grams(block).into_iter().map(|gram| {
            let next = ids.len() as u32;
            let protected = gram.starts_with('\0');
            *ids.entry(gram).or_insert_with(|| {
                seen.push(0.0);
                double.push(protected);
                next
            })
        }).collect();
        block.grams = union(std::iter::once(&list));
        for &id in &block.grams {
            seen[id as usize] += 1.0;
        }
    }
    let count = (base.len() + now.len()) as f32;
    let weight = seen.iter().zip(&double).map(|(n, double)| (1.0 + count / n).ln() * if *double { 2.0 } else { 1.0 }).collect();
    let aligner = Aligner { base: &base, now: &now, weight };
    let groups = aligner.groups();
    let (free_base, free_now) = aligner.free(&groups);
    let mut found: Vec<Finding> = Vec::new();

    for run in runs(&free_base) {
        // 写相邻那块的行号：前面最近的一块还在的
        let near = groups.iter().filter(|g| !g.moved && g.base[0] < run[0]).max_by_key(|g| g.base[0])
            .and_then(|g| g.now.last()).map_or(0, |&n| now[n].line);
        let place = if near == 0 { "开头" } else { "这后面" };
        let first = &base[run[0]];
        let message = match run {
            [_] => format!("{place}少了一{}：终稿第 {} 行{}。补回来。", first.name(), first.line, head(&first.raw)),
            _ => format!("{place}连着少了 {} 块：终稿第 {} 行{}起。补回来。", run.len(), first.line, head(&first.raw)),
        };
        found.push(finding("paragraph", file, near, "", message));
    }
    for run in runs(&free_now) {
        let first = &now[run[0]];
        let message = match run {
            [_] => format!("多了一{}，终稿里没有。拆出来的并回去，不是就删掉。", first.name()),
            _ => format!("从这里起连着多了 {} 块，终稿里没有。拆出来的并回去，不是就删掉。", run.len()),
        };
        found.push(finding("paragraph", file, first.line, &first.raw, message));
    }
    let mut quotes = Vec::new();
    let mut last_moved = None;
    for group in &groups {
        let (b, n) = (&base[group.base[0]], &now[group.now[0]]);
        if group.moved {
            // 连着挪的只说一次
            let follows = last_moved == Some((group.base[0], group.now[0]));
            last_moved = Some((group.base[0] + 1, group.now[0] + 1));
            if !follows {
                let place = group.base[0].checked_sub(1).map_or("最前面".into(), |at| format!("{}后面", head(&base[at].raw)));
                found.push(finding("paragraph", file, n.line, &n.raw, format!("位置变了，终稿里在{place}。挪回去。")));
            }
        }
        if group.base.len() > 1 {
            let heads: Vec<String> = group.base.iter().map(|&at| head(&base[at].raw)).collect();
            found.push(finding("paragraph", file, n.line, &n.raw, format!("终稿的 {} 段并成了这一段：{}。照原来分开。", heads.len(), heads.join("、"))));
        }
        if group.now.len() > 1 {
            found.push(finding("paragraph", file, n.line, &n.raw, format!("终稿的一段从这里起拆成了 {} 段：{}。并回一段。", group.now.len(), head(&b.raw))));
        }
        let again = |what: &str| format!("照终稿第 {} 行的{what}重来。", b.line);
        let mut frozen = |message: String| found.push(finding("frozen", file, n.line, &n.raw, message));
        let mut diff = Diff::default();
        let mut line = n.line;
        let mut what = "那一段";
        match (&b.body, &n.body) {
            (Body::Heading(old, a), Body::Heading(new, b)) => {
                if old != new {
                    frozen(format!("标题从 {old} 级变成了 {new} 级。改回去。"));
                }
                if a != b {
                    frozen(format!("标题改了，终稿是「{a}」。改回去。"));
                }
            }
            (Body::Code(a), Body::Code(b)) if a != b => frozen(format!("代码块改了。{}", again("那块"))),
            (Body::Math(a), Body::Math(b)) if a != b => frozen(format!("独立公式改了。{}", again("那个"))),
            (Body::Html(a), Body::Html(b)) if a != b => frozen(format!("HTML 改了。{}", again("那块"))),
            (Body::Table(old), Body::Table(new)) => {
                let size = |rows: &[(usize, Vec<Passage>)]| (rows.len(), rows.first().map_or(0, |(_, row)| row.len()));
                if size(old) != size(new) {
                    let ((r, c), (rows, cols)) = (size(old), size(new));
                    frozen(format!("表格从 {r} 行 {c} 列变成了 {rows} 行 {cols} 列。{}", again("那张表")));
                    continue;
                }
                what = "那张表";
                for (r, ((_, old), (at, new))) in old.iter().zip(new).enumerate() {
                    for (c, (a, b)) in old.iter().zip(new).enumerate() {
                        let before = diff.lost.len() + diff.extra.len() + diff.cites.len();
                        differ(&[a], &[b], terms, keys, &format!("第 {} 行第 {} 列", r + 1, c + 1), &mut diff);
                        if before == 0 && diff.lost.len() + diff.extra.len() + diff.cites.len() > 0 {
                            line = *at;
                        }
                    }
                }
            }
            (Body::Picture(old, a), Body::Picture(new, b)) => {
                if old != new {
                    frozen(format!("图的地址从 {old} 变成了 {new}。改回去。"));
                }
                what = "那个图题";
                differ(&[a], &[b], terms, keys, "", &mut diff);
            }
            (Body::Prose(old, _), Body::Prose(new, _)) => {
                let single = group.base.len() == 1 && group.now.len() == 1;
                if single && old != new {
                    found.push(finding("paragraph", file, n.line, &n.raw, format!("原来是{}，现在成了{}。改回去。", old.name(), new.name())));
                }
                if single && *old == Prose::Quote && squeeze(&b.raw) != squeeze(&n.raw) {
                    quotes.push(n.line.to_string());
                }
                let old: Vec<&Passage> = group.base.iter().filter_map(|&at| base[at].passage()).collect();
                let new: Vec<&Passage> = group.now.iter().filter_map(|&at| now[at].passage()).collect();
                differ(&old, &new, terms, keys, "", &mut diff);
            }
            _ => {}
        }
        let short = |list: &[String]| match list.len() {
            0..=LISTED => list.join("；"),
            n => format!("{}；还有 {} 处", list[..LISTED].join("；"), n - LISTED),
        };
        if !diff.lost.is_empty() {
            diff.lost.append(&mut diff.extra);
            found.push(finding("lost", file, line, &n.raw, format!("{}。{}", short(&diff.lost), again(what))));
        } else if !diff.extra.is_empty() {
            found.push(finding("extra", file, line, &n.raw, format!("{}。删掉，或{}", short(&diff.extra), again(what))));
        }
        if !diff.cites.is_empty() {
            found.push(finding("cite_added", file, line, &n.raw, format!("{}。终稿也该补上。", short(&diff.cites))));
        }
    }
    if !quotes.is_empty() {
        out.notices.push(format!("{file} 第 {} 行：引用块里的字改了，是别人的原话就改回去。", quotes.join("、")));
    }
    found.sort_by_key(|finding| finding.line);
    out.findings.append(&mut found);
}
