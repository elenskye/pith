//! 提交稿对照基准（建它时终稿的原文）：保护项一个不少，段落一一对应。只看字，不碰文件、不调模型。
//!
//! **一块**：段落、列表每条、引用块和脚注里的每段、标题、表格、代码、独立公式、单独成段的图、HTML。
//! `$$…$$` 写在一段中间的也单独算一块，前后各成一段（空不空行都一样）。分隔线不算。
//!
//! **怎么对上**：同类的块按先后对齐，相似度看字（汉字两两成组、西文按词，少见的分量重）和保护项。
//! 原文一字不差的先配；脚注定义不论写在哪儿、什么先后，按标签配，不算正文的邻居。差一块也只点那一块；对上的（含并了、拆了、挪了位置的）照样往下比保护项。
//! 长而几乎不像的一对：紧挨着的前后两块都稳稳对上、中间正好一对一的，当作改写往下比，保护项都在就提醒看一眼；否则算换掉了：少一段、多一段。
//! 块数差得太多、对齐表放不下的（`CELLS`），这一章报一条「没有核对」。
//!
//! **一段里比什么**（都按次数，术语除外）：
//!
//! - 引用：键加页码；只有页码不一样的说页码变了。写法不对的照原样比。和排版一样只认连着的一段原文：中间夹了加粗、转义的不算（占位符也是）。
//! - 占位符：连 `|值` 和前面的负号；前面有反斜杠的另算一种。
//! - 公式、行内代码：连续空白算一个，别的逐字。里面的数字、引用不另算。
//! - 数字：年份、编号、日期都算。全角、千分位、`百分之`、科学计数、万和亿换算后一样的算没变（`3.5 万` 和 `35000`）；
//!   小数末尾的零算变了（`5.30` 和 `5.3`），`%` 和百分点不一样，负号算数的一部分（写成「负 0.12」也是）。`3-5%` 和 `3%-5%` 一样。
//!   `-5--3` 的右端是负数，`3--5`、`{{m:a}}–{{m:b}}` 是连接号；`3 -5%`、「总和 - 5%」、紧跟在公式和占位符后面的横线说不准，
//!   和 `3-5%` 算一样，和没有横线的不一样。怎么读一个数、横线算不算负号，和核对手写数字同一套，见 `numbers/written.rs`。
//!   整数改成汉字、反过来（`3 个` 和 `三个`）不算变，按整个数词比；「数百」「三十多」和省了一位的「一百三」不是一个准数。
//!   只比有哪些数，一段里两个数对调看不出来。数一样、前面的 `<`、`>`、`=`（和「低于、超过」这类字）反了，也报。
//! - 数字后面紧跟的单位：只认 `MEASURES` 里那些，同义的算一样（`kg`、千克、公斤）。换了、没了都报；人次件户这类只报互相换错，
//!   改成别的量词不算。年份后面的「年」不管，原来没单位、现在有了不报。`3、5 元` 和 `3 元、5 元` 一样。
//! - 汉字写的比例：几成、几分之几、一半（半数、过半、减半）、几倍、翻几番。换算后一样的算没变（`三成` 和 `30%`、`两倍` 和 `2 倍`）；
//!   翻一番和一倍、两倍都算对得上；光写一个小数的（`0.5`），前面几个字里有占、比例、率这类才换算。别的汉字数词不管。
//! - 链接的地址、脚注号。
//! - 引用、脚注一样不少，可两处标的话对调了的，只提醒：改写时句子换先后很平常，跟着原来的话一起挪的不说。看的是每处旁边那几个字。
//! - 术语：这段有过的还得有，次数不管；整个裹在更长的术语里的短词不另查，只搭上一截的各查各的；西文认整词（复数的 s 放过），中西文之间空不空格都一样。
//!
//! 一段的问题合成一条：有少的、改了的是 `lost`，只有多的是 `extra`。多出来的引用另起一条：著录表里有的是 `cite_added`，
//! 没有的（只有键、没有字的也算没有）是 `extra`。
//! 一段拆成了几段的合起来比；少了的指到原来那句话现在在的那段，看不出就指第一段。
//! 表格行列数没变就逐格比，整张表合成一条；变了只报 `frozen`。图题照段落比，地址不许变。
//!
//! **已知的局限**：1、2、10 这类到处都有的数在句末、前面那个字又改了的，换成汉字会误报少了（「共有 2。」和「数目是二。」）；
//! `0.5` 离「占、比例」这类字太远的，换成「一半」会误报；拆开以后多出来的东西只指到第一段；
//! 段首 `– 5%` 这样隔着空格的横线当列表符（`−` 不当），紧跟在字母后面的（`A-5`）当编号，去掉了都不报；
//! 当破折号用的横线（「总和 - 5%」）换成别的标点会误报少了负号；单位自己的指数（`L⁻¹`）不比；
//! 对调的两处引用旁边的字几乎一样，或两处都改得没有原来的字，看不出来。
//!
//! 拿到报告以后另和送检版比，标出的段里终稿别处有的数、占位符单列 `borrowed`，见 `against/since.rs`。
//!
//! 引用块里的字改了只提醒（多半是别人的原话）。大纲头里只看 `数据`、`术语`；参考文献只看原有的条目还在不在、变没变。

mod since;

use std::collections::{BTreeMap, HashMap, HashSet};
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
use super::numbers::{self, DASHES, FILLED, Finding, Line, Minus, OPAQUE, RANGE_SEP, Seg, begins, chain, clip, normalize, ranged, undashed};

pub(super) use since::{Piece, Sent, pieces};
use since::{Lend, Since, Told};

/// 一处最多列几样
const LISTED: usize = 5;
/// 对齐时，对上一块至少比空着强这么多
const PAIRED: f32 = 0.02;
/// 两块长段落低于这个相似度，不算同一段
const UNLIKE: f32 = 0.08;
/// 多少个字以上才拿 `UNLIKE` 说话
const LONG: usize = 25;
/// 短一些的，要连一组相同的字都没有才说
const SHORT: usize = 10;
/// 低于这个相似度的一对，先看看是不是旁边那段拆出来、并进来的
const WEAK: f32 = 0.25;
/// 挪了位置的至少这么像（不相干的两段在 0.05 上下，认真改写过的多在 0.15 以上）
const MOVED: f32 = 0.12;
/// 并进去、拆出来的让相似度多这么些就算；
const GAIN: f32 = 0.02;
/// 或者它的字有这么多在对面、相似度也没低多少（拆出来的一句改得多，两边一比反而略低）
const COVER: f32 = 0.15;
/// 一处引用原来的字，和另一处现在的字比和自己的还像这么些，才算对调
const SWAPPED: f32 = 0.1;
/// 对齐时最多偏离对角线几块
const BAND: usize = 80;
/// 对齐表最多几格，超了这一章不比、明说
const CELLS: usize = 4_000_000;
/// 原文在另一边一字不差的块，和别的块对上只算这么多：一样的先配
const TWIN: f32 = 0.4;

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

/// `terms`：基准大纲头里的术语。`sent`：开过送检轮次的，最近那一轮的送检版
pub(super) fn compare(base: &Side<'_>, now: &Side<'_>, terms: &[String], sent: Option<&Sent>) -> Compared {
    let mut out = Compared::default();
    outlines(base.outline.unwrap_or_default(), now.outline.unwrap_or_default(), &mut out);
    order(base, now, &mut out.findings);
    // 只有键、没有著录文字的不算有
    let keys: Vec<&str> = entries(now.references).into_iter().filter(|(_, entry)| !entry.is_empty()).map(|(key, _)| key).collect();
    let mut terms: Vec<(String, &str)> = terms.iter().map(|term| (fold(term), term.trim())).filter(|(plain, _)| !plain.is_empty()).collect();
    terms.sort_by_key(|(plain, _)| std::cmp::Reverse(plain.len()));
    terms.dedup();
    let since = sent.map(|sent| Since::new(sent, base));
    let edited = |file: &str, new: &str| since.as_ref().is_some_and(|since| since.edited(file, new));
    for (file, old) in &base.chapters {
        let Some((_, new)) = now.chapters.iter().find(|(name, _)| name == file) else {
            out.findings.push(finding("paragraph", file, 0, "", "少了这一章。照终稿补回来。".into()));
            continue;
        };
        if old != new || edited(file, new) {
            chapter(file, old, new, &terms, &keys, since.as_ref(), &mut out);
        }
    }
    for (file, new) in &now.chapters {
        if !base.chapters.iter().any(|(name, _)| name == file) {
            out.findings.push(finding("paragraph", file, 0, "", "多了这一章，终稿里没有。".into()));
            if let Some(link) = since.as_ref().filter(|_| edited(file, new)).and_then(|since| since.link(file, new)) {
                link.unmarked(file, &Told::default(), &mut out.findings);
            }
        }
    }
    if let Some(since) = &since {
        since.chapters(base, now, &mut out.findings);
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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Sort {
    Cite,
    Mark,
    Formula,
    Number,
    Ratio,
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
            Self::Ratio => "比例",
            Self::Code => "代码",
            Self::Link => "链接",
            Self::Note => "脚注",
            Self::Picture => "图",
        }
    }
}

/// 数字前面的横线算什么
#[derive(Clone, Copy, PartialEq)]
enum Dash {
    No,
    /// 连着前一个数（`3-5`、`3 至 5`）
    Range,
    /// 当负号认了，也可能是连接号、减号、破折号（`3 -5`、「总和 - 5」）
    Either,
}

impl Dash {
    fn read(minus: Minus, before: &str) -> Self {
        match minus {
            Minus::Yes => Self::No,
            Minus::Likely | Minus::Unsure => Self::Either,
            Minus::No if ranged(before) => Self::Range,
            Minus::No => Self::No,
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
    /// 引用的页码；数字、占位符前面的比较号
    extra: Option<String>,
    beside: Beside,
    /// 数字在原文的哪儿结束；和前一个数只隔一个空格或逗号时，前一个在哪儿结束
    end: usize,
    touching: Option<usize>,
    /// 和前一个数只隔一个 `/`
    over: bool,
    /// 数字、占位符前面的横线
    dash: Dash,
    /// 引用、脚注在 `plain` 的哪儿
    at: usize,
    measure: Option<Measure>,
    /// 比例，和写了几倍、几成、百分之几的数
    share: Option<Share>,
    /// 汉字写的比例前面的比较号
    toward: Option<&'static str>,
    /// 是编号的一截：整个编号（`表2-1`、`第3章`）
    label: Option<String>,
}

impl Item {
    fn new(sort: Sort, key: String, shown: String) -> Self {
        Self { sort, key, shown, cited: None, extra: None, beside: (None, None), end: 0, touching: None, over: false, dash: Dash::No, at: 0, measure: None, share: None, toward: None, label: None }
    }

    /// 数、比例前面的比较号
    fn sign(&self) -> Option<&str> {
        if self.sort == Sort::Ratio { self.toward } else { self.extra.as_deref() }
    }
}

/// 一段字、一格、一个图题
#[derive(Default)]
struct Passage {
    /// 看得见的字，引用、占位符、公式、代码换成一个占位的字
    plain: String,
    items: Vec<Item>,
}

static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r#"https?://[^\s，。；、（）《》<>"“”{OPAQUE}{FILLED}]+"#)).unwrap());

impl Passage {
    /// `runs`：原文里连着的几段。引用和占位符和排版一样在原文上认：中间夹了格式标记的、写成 `&#91;` 的不算，键的全角半角照原样
    fn new(seg: &Seg, runs: &[Range<usize>], mut items: Vec<Item>, md: &Masked<'_>) -> Self {
        let text = seg.text.as_str();
        let mut holes: Vec<Range<usize>> = Vec::new();
        let cites = runs.iter().flat_map(|run| CITE.find_iter(&md.text[run.clone()]).map(move |m| (run.start + m.start(), m)));
        for (start, found) in cites.filter(|(start, _)| !escaped(&md.text, *start)) {
            holes.push(seg.within(start..start + found.len()));
            let hole = holes[holes.len() - 1].start;
            let source = &found.as_str()[1..found.len() - 1];
            let Some(keys) = cite::keys(source) else {
                items.push(Item { cited: Some(source.into()), at: hole, ..Item::new(Sort::Cite, source.into(), found.as_str().into()) });
                continue;
            };
            for (key, page) in keys {
                let page = page.map(fold).filter(|page| !page.is_empty());
                let shown = page.as_ref().map_or_else(|| format!("[@{key}]"), |page| format!("[@{key}, {page}]"));
                items.push(Item { cited: Some(key.into()), extra: page, at: hole, ..Item::new(Sort::Cite, shown.clone(), shown) });
            }
        }
        let mut filled = Vec::new();
        let placed = runs.iter().flat_map(|run| marks(&md.text[run.clone()], md).into_iter().map(move |(range, _)| run.start + range.start..run.start + range.end));
        for range in placed {
            let hole = seg.within(range.clone());
            if holes.iter().any(|other| other.start < hole.end && hole.start < other.end) {
                continue;
            }
            let slash = if escaped(&md.text, range.start) { "\\" } else { "" };
            let raw = format!("{slash}{}", md.raw(range).replace("\\|", "|"));
            filled.push((hole.start, raw));
            holes.push(hole);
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
        // `plain` 里从哪儿起，对着 `text` 的哪儿
        let mut from = vec![(0, 0)];
        for hole in holes {
            plain.push_str(&text[last..hole.start]);
            plain.push(if filled.iter().any(|(at, _)| *at == hole.start) { FILLED } else { OPAQUE });
            last = hole.end;
            from.push((plain.len(), last));
        }
        plain.push_str(&text[last..]);
        let math = |at: usize| {
            let (start, there) = from[from.partition_point(|&(start, _)| start <= at) - 1];
            md.text[seg.source(there + at - start)..].starts_with('−')
        };
        // `text` 里的位置到了 `plain` 的哪儿；换掉的那几处，是占位的那个字
        let moved = |at: usize| {
            let next = from.partition_point(|&(_, there)| there <= at);
            let (start, there) = from[next - 1];
            // 落在换掉的一处中间的，算那一处
            from.get(next).map_or(usize::MAX, |(end, _)| end - OPAQUE.len_utf8()).min(start + at - there)
        };
        items.iter_mut().filter(|item| matches!(item.sort, Sort::Cite | Sort::Note)).for_each(|item| item.at = moved(item.at));
        let line = Line { text: &plain, open: seg.open, math: &math, unit: &|_| true };
        for (at, raw) in filled {
            let at = moved(at);
            let before = &plain[..at];
            let minus = match line.minus(at, at + FILLED.len_utf8()) {
                // 两个占位符中间的是连接号
                Minus::Likely if before.trim_end_matches(DASHES).ends_with(FILLED) => Minus::No,
                minus => minus,
            };
            let (dash, neg) = (Dash::read(minus, before), minus != Minus::No);
            let raw = if neg { format!("-{raw}") } else { raw };
            let sign = sign(if neg { undashed(before) } else { before });
            items.push(Item { extra: sign.map(Into::into), dash, ..Item::new(Sort::Mark, raw.clone(), raw) });
        }
        items.extend(digits(&line, seg.source(0)));
        items.extend(ratios(&plain));
        Self { plain, items }
    }
}

static LESS_MORE: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"(?i)(?:(<=?|≤|小于或?等于|不超过|不高于|不大于|不多于|小于|低于|少于|不足|不到|至多|less than|below|at most)|(>=?|≥|大于或?等于|不低于|不小于|不少于|大于|高于|多于|超过|至少|greater than|more than|above|at least)|(=|等于|equals?))\s*$",
).unwrap());

/// 紧跟在后面的数，前面的比较号
fn sign(before: &str) -> Option<&'static str> {
    let near = before.char_indices().rev().nth(20).map_or(before, |(i, _)| &before[i..]);
    LESS_MORE.captures(near).map(|m| if m.get(1).is_some() { "<" } else if m.get(2).is_some() { ">" } else { "=" })
}

static RAISED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[⁺⁻]?[⁰¹²³⁴⁵⁶⁷⁸⁹]+").unwrap());

// ---------- 单位 ----------

/// （同一个单位的几种写法, 是不是数人数件的）
type Unit = (&'static [&'static str], bool);

const MEASURES: [Unit; 60] = [
    (&["千米", "公里", "km"], false), (&["米", "m"], false), (&["厘米", "公分", "cm"], false), (&["毫米", "mm"], false),
    (&["微米", "μm", "µm", "um"], false), (&["纳米", "nm"], false), (&["英里"], false), (&["英尺"], false), (&["英寸"], false),
    (&["平方米", "平米", "㎡", "m²", "m2"], false), (&["平方千米", "平方公里", "km²", "km2"], false), (&["公顷", "ha", "hm²"], false), (&["亩"], false),
    (&["立方米", "m³", "m3"], false), (&["升", "L"], false), (&["毫升", "ml", "mL"], false),
    (&["千克", "公斤", "kg"], false), (&["克", "g"], false), (&["毫克", "mg"], false), (&["微克", "μg", "µg", "ug"], false),
    (&["吨", "t"], false), (&["斤"], false),
    (&["年", "years", "year"], false), (&["个月", "months", "month"], false), (&["个季度"], false),
    (&["周", "个星期", "星期", "weeks", "week"], false), (&["天", "days", "day"], false), (&["个工作日", "工作日"], false),
    (&["小时", "个小时", "个钟头", "hours", "hour", "h"], false), (&["分钟", "minutes", "minute", "min"], false),
    (&["秒", "秒钟", "seconds", "second", "s"], false), (&["毫秒", "ms"], false), (&["岁", "周岁"], false),
    (&["元", "元人民币", "人民币", "块钱", "RMB", "CNY"], false), (&["美元", "美金", "USD", "dollars", "dollar"], false), (&["欧元", "EUR"], false),
    (&["英镑", "GBP"], false), (&["日元", "JPY"], false), (&["港元", "港币", "HKD"], false), (&["韩元"], false),
    (&["千瓦时", "kWh"], false), (&["兆瓦时", "MWh"], false), (&["千瓦", "kW"], false), (&["兆瓦", "MW"], false), (&["吉瓦", "GW"], false),
    (&["摄氏度", "℃", "°C"], false), (&["华氏度", "℉", "°F"], false),
    (&["KB", "kB"], false), (&["MB"], false), (&["GB"], false), (&["TB"], false),
    (&["倍"], false), (&["成"], false), (&["番"], false),
    (&["人", "名", "位", "个人"], true), (&["人次"], true), (&["件"], true), (&["户"], true), (&["次", "回", "遍"], true), (&["例"], true),
];

/// 后面跟着这些字就不是单位（「3 升至 5」「3 元模型」「3 回归」）
const NOT_UNITS: [(&str, &str); 17] = [
    ("升", "至到高级为值幅降"), ("元", "模组线素方"), ("成", NOT_SHARE), ("克", "隆朗"), ("年", "代级生"), ("周", "期边围"), ("次", "方级"),
    ("回", "归到答"), ("位", "于数置"), ("名", "义称"), ("户", "籍"), ("人", "民均"), ("天", "津"), ("例", "如外"), ("米", "尔"), ("件", "套"), ("星期", "一二三四五六日天"),
];
const NOT_SHARE: &str = "功员分为本立果长熟不了型绩都就";

#[derive(Clone, Copy)]
struct Measure {
    unit: usize,
    written: &'static str,
}

impl Measure {
    fn read(rest: &str) -> Option<Self> {
        let rest = rest.trim_start();
        // `12-month`
        let rest = rest.strip_prefix('-').filter(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic())).unwrap_or(rest);
        let (unit, written) = MEASURES.iter().enumerate().flat_map(|(unit, (words, _))| words.iter().map(move |word| (unit, *word)))
            .filter(|(_, word)| rest.starts_with(word)).max_by_key(|(_, word)| word.len())?;
        let next = rest[written.len()..].chars().next();
        let glued = written.ends_with(|c: char| c.is_ascii_alphanumeric()) && next.is_some_and(|c| c.is_ascii_alphanumeric() || "²³".contains(c));
        let other = NOT_UNITS.iter().any(|(word, after)| *word == written && next.is_some_and(|c| after.contains(c)));
        (!glued && !other).then_some(Self { unit, written })
    }

    fn is(self, word: &str) -> bool {
        MEASURES[self.unit].0[0] == word
    }

    fn counts(self) -> bool {
        MEASURES[self.unit].1
    }
}

/// 数还在，紧跟的单位换了、没了
fn remeasured(old: &[&Item], new: &[&Item]) -> Vec<String> {
    let mut keys: BTreeMap<&str, (Vec<&Item>, Vec<Option<Measure>>)> = BTreeMap::new();
    for item in old {
        keys.entry(&item.key).or_default().0.push(item);
    }
    for item in new {
        if let Some((_, left)) = keys.get_mut(item.key.as_str()) {
            left.push(item.measure);
        }
    }
    let mut out = Vec::new();
    for (mut before, mut left) in keys.into_values().filter(|(before, _)| before.iter().any(|item| item.measure.is_some())) {
        before.retain(|item| match left.iter().position(|m| m.map(|m| m.unit) == item.measure.map(|m| m.unit)) {
            Some(at) => {
                left.remove(at);
                false
            }
            None => true,
        });
        // 有单位的先配，剩下的才算没了；次数少了的另外报
        left.sort_by_key(|m| m.is_none());
        for (item, now) in before.into_iter().filter(|item| item.measure.is_some()).zip(left) {
            let Some(was) = item.measure else { continue };
            match now {
                Some(now) => out.push(format!("数字 {} 的单位从「{}」成了「{}」", item.shown, was.written, now.written)),
                None if !was.counts() => out.push(format!("数字 {} 后面的单位「{}」没了", item.shown, was.written)),
                None => {}
            }
        }
    }
    out
}

// ---------- 汉字写的比例 ----------

#[derive(Clone, Copy)]
enum Share {
    Of(f64),
    /// 翻几番
    Doubled(f64),
}

impl Share {
    /// 找得到 `same` 的那几个的索引
    fn keys(self) -> Vec<String> {
        match self {
            Self::Of(x) => vec![format!("{x:.6e}")],
            Self::Doubled(n) => vec![format!("翻{n}"), format!("{:.6e}", n.exp2()), format!("{:.6e}", n.exp2() - 1.0)],
        }
    }

    fn same(self, other: Self) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs());
        match (self, other) {
            (Self::Of(a), Self::Of(b)) | (Self::Doubled(a), Self::Doubled(b)) => near(a, b),
            // 翻一番：是原来的两倍，也是多了一倍
            (Self::Doubled(n), Self::Of(x)) | (Self::Of(x), Self::Doubled(n)) => near(n.exp2(), x) || near(n.exp2() - 1.0, x),
        }
    }
}

static SHARE: LazyLock<Regex> = LazyLock::new(|| {
    const N: &str = "[零〇一二两三四五六七八九十百千万点]+";
    const TO: &str = "(?:到|至|-|–|—|~|～)";
    Regex::new(&format!(
        "(?P<den>{N})分之(?P<num>{N})|(?P<half>一半|过半|半数|减半|折半)|翻了?(?:近|约)?(?P<turn>{N})?(?P<how>番|倍)\
         |(?:(?P<low>{N}){TO})?(?P<high>{N})(?P<unit>[成倍])(?P<rest>[一二三四五六七八九半])?"
    )).unwrap()
});

/// 汉字写的数；不是一个数的（「三四」）是 `None`
fn spoken(text: &str) -> Option<f64> {
    let digit = |c: char| "零一二三四五六七八九".chars().position(|d| d == c || (d == '零' && c == '〇') || (d == '二' && c == '两'));
    let (whole, part) = text.split_once('点').map_or((text, None), |(a, b)| (a, Some(b)));
    // 「一百三」是一百三十：缺了位又没写「零」的说不准
    let chars: Vec<char> = whole.chars().collect();
    if chars.windows(2).enumerate().any(|(at, two)| {
        "百千万".contains(two[0]) && digit(two[1]).is_some_and(|n| n > 0) && !chars.get(at + 2).is_some_and(|c| "十百千".contains(*c))
    }) {
        return None;
    }
    let (mut total, mut last) = (0.0, None);
    for c in chars {
        let unit = match c {
            '十' => 10.0,
            '百' => 100.0,
            '千' => 1000.0,
            '万' => {
                total = (total + last.take().unwrap_or(0) as f64).max(1.0) * 10000.0;
                continue;
            }
            c => {
                if last.is_some_and(|n| n > 0) {
                    return None;
                }
                last = Some(digit(c)?);
                continue;
            }
        };
        total += last.take().unwrap_or(1) as f64 * unit;
    }
    total += last.unwrap_or(0) as f64;
    if let Some(part) = part {
        let digits = part.chars().map(|c| digit(c).map(|n| n.to_string())).collect::<Option<String>>().filter(|s| !s.is_empty())?;
        total += format!("0.{digits}").parse::<f64>().ok()?;
    }
    (!whole.is_empty()).then_some(total)
}

/// 一段字里汉字写的比例
fn ratios(text: &str) -> Vec<Item> {
    let mut out = Vec::new();
    // 「过半」自己就说了大于
    let toward = |start: usize| if text[start..].starts_with("过半") && !text[..start].ends_with(['不', '未', '没']) { Some(">") } else { sign(&text[..start]) };
    let mut put = |start: usize, written: &str, share: Option<Share>, fraction: Option<String>| {
        let key = match share {
            Some(Share::Of(n)) => format!("{n:.9}"),
            Some(Share::Doubled(n)) => format!("翻{n}"),
            None => written.into(),
        };
        out.push(Item { share, extra: fraction, toward: toward(start), ..Item::new(Sort::Ratio, key, format!("「{written}」")) });
    };
    let mut at = 0;
    while let Some(m) = SHARE.captures_at(text, at) {
        let all = m.get(0).map_or(at..at, |all| all.range());
        at = all.end;
        let get = |name: &str| m.name(name).map(|m| m.as_str());
        if let (Some(den), Some(num)) = (get("den"), get("num")) {
            // 后面的字也像数的（「三分之一一直」）：从尾巴去掉几个
            let fit = num.char_indices().map(|(i, c)| i + c.len_utf8()).rev().find_map(|end| spoken(&num[..end]).map(|n| (end, n)));
            if let (Some((end, n)), Some(d)) = (fit, spoken(den).filter(|d| *d > 0.0)) {
                let end = all.end - (num.len() - end);
                put(all.start, &text[all.start..end], Some(Share::Of(n / d)), Some(format!("{n}/{d}")));
            }
        } else if m.name("half").is_some() {
            // 「超过半数」：说的是半数，「过」是前面那个词的
            let start = if text[all.clone()].starts_with('过') && text[..all.start].ends_with('超') { all.start + '过'.len_utf8() } else { all.start };
            put(start, &text[start..all.end], Some(Share::Of(0.5)), None);
        } else if let Some(how) = get("how") {
            let n = get("turn").map_or(Some(1.0), spoken);
            put(all.start, &text[all], n.map(|n| if how == "番" || n == 1.0 { Share::Doubled(n) } else { Share::Of(n) }), None);
        } else if let (Some(high), Some(unit)) = (m.name("high"), get("unit")) {
            let (end, tenth) = (high.end() + unit.len(), unit == "成");
            let (before, after) = (text[..all.start].chars().next_back(), text[end..].chars().next());
            at = end;
            // 「统一成」「第三成」「一成不变」；「百倍」是虚指
            if tenth && (before.is_some_and(|c| "统单唯专同之第其".contains(c)) || after.is_some_and(|c| NOT_SHARE.contains(c)))
                || matches!(high.as_str(), "百" | "千" | "万" | "点")
            {
                continue;
            }
            let scale = if tenth { 0.1 } else { 1.0 };
            if let Some(low) = m.name("low") {
                put(low.start(), &format!("{}{unit}", low.as_str()), spoken(low.as_str()).map(|n| Share::Of(n * scale)), None);
            }
            // 「三成五」；「三成一线城市」的「一」不是
            let rest = m.name("rest").filter(|rest| tenth && {
                let next = text[rest.end()..].chars().next().filter(|c| c.is_alphanumeric());
                if rest.as_str() == "一" { next.is_none_or(|c| "左以的".contains(c)) } else { !next.is_some_and(|c| "个年月名位家人种".contains(c)) }
            });
            let more = rest.map_or(Some(0.0), |rest| if rest.as_str() == "半" { Some(0.5) } else { spoken(rest.as_str()).map(|n| n / 10.0) });
            let end = rest.map_or(end, |rest| rest.end());
            at = end;
            put(high.start(), &text[high.start()..end], spoken(high.as_str()).zip(more).map(|(n, more)| Share::Of((n + more) * scale)), None);
        }
    }
    out
}

/// 写成 `1/3` 的有几处
fn fractions<'p>(numbers: &[&'p Item]) -> HashMap<(&'p str, &'p str), usize> {
    let mut out = HashMap::new();
    for two in numbers.windows(2).filter(|two| two[1].over) {
        *out.entry((two[0].shown.as_str(), two[1].shown.as_str())).or_default() += 1;
    }
    out
}

/// 比较号反了的一处
type Turned = (String, String, String);

/// 同一个比例换了写法（`三成` 和 `30%`、`三分之一` 和 `1/3`）：两边都放过，前面的比较号反了的交回（原来的写法, 原来的, 现在的）。`here`、`there`：两边所有的数
fn converted(lost: &mut Vec<&Item>, extra: &mut Vec<&Item>, here: &[&Item], there: &[&Item]) -> Vec<Turned> {
    let mut turned = Vec::new();
    let mut compare = |item: &Item, other: &Item| if let (Some(was), Some(now)) = (item.sign(), other.sign()) && was != now {
        turned.push((format!("{} {}", item.sort.name(), item.shown), was.to_string(), now.to_string()));
    };
    let mut index: HashMap<String, Vec<usize>> = HashMap::new();
    for (at, item) in extra.iter().enumerate() {
        for key in item.share.into_iter().flat_map(Share::keys) {
            index.entry(key).or_default().push(at);
        }
    }
    let mut gone = vec![false; extra.len()];
    lost.retain(|item| {
        let Some(share) = item.share else { return true };
        let same = share.keys().iter().filter_map(|key| index.get(key)).flatten().copied().find(|&at| {
            let other = extra[at];
            // 都是数字、单位也一样的不算：`5.30%` 和 `5.3%`
            let changed = item.sort == Sort::Ratio || other.sort == Sort::Ratio || item.measure.map(|m| m.unit) != other.measure.map(|m| m.unit);
            !gone[at] && changed && other.share.is_some_and(|other| share.same(other))
        });
        let Some(at) = same else { return true };
        gone[at] = true;
        compare(item, extra[at]);
        false
    });
    let mut gone = gone.into_iter();
    extra.retain(|_| !gone.next().unwrap_or(false));
    // 对面本来就有的 `1/3` 不能再拿来抵
    let (had, mut spare) = (fractions(here), fractions(there));
    lost.retain(|item| {
        let Some((a, b)) = item.extra.as_deref().filter(|_| item.sort == Sort::Ratio).and_then(|f| f.split_once('/')) else { return true };
        let Some(n) = spare.get_mut(&(a, b)).filter(|n| **n > had.get(&(a, b)).copied().unwrap_or(0)) else { return true };
        let Some(first) = extra.iter().position(|other| other.shown == a) else { return true };
        let Some(second) = extra.iter().enumerate().position(|(at, other)| at != first && other.shown == b) else { return true };
        *n -= 1;
        compare(item, extra[first]);
        extra.remove(first.max(second));
        extra.remove(first.min(second));
        false
    });
    turned
}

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
    measure: Option<Measure>,
    touching: Option<usize>,
    over: bool,
    dash: Dash,
    /// 前面说的是比例：光写一个 `0.5` 也算一半
    part: bool,
}

/// 数字后面那个字；在句末的，前面那个字
type Beside = (Option<char>, Option<char>);

fn beside(before: &str, after: &str) -> Beside {
    let next = after.trim_start().chars().next();
    let end = next.is_none_or(|c| "。；！？;!?".contains(c));
    let word = |c: &char| c.is_alphanumeric();
    (next.filter(word), before.trim_end().chars().next_back().filter(|c| end && word(c)))
}

static PART: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:占|比例|比重|份额|率)[^，。；、,;]{0,6}$").unwrap());
static LISTED_WITH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:、|和|与|及|以及|或)\s*$").unwrap());

/// 一段字里写的每个数。`from`：这段字在原文里从哪儿开始
fn digits(line: &Line<'_>, from: usize) -> Vec<Item> {
    let text = line.text;
    let mut out: Vec<Number> = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if !begins(text, at) {
            at += c.len_utf8();
            continue;
        }
        if let Some(end) = chain(text, at) {
            out.push(Number { value: None, exp: 0, unit: "", own: false, shown: text[at..end].into(), end, sign: None, measure: None, touching: None, over: false, dash: Dash::No, part: false });
            at = end;
            continue;
        }
        let n = line.read(at);
        let (own, end, scale) = (n.own, n.end, if n.percent { 0 } else { n.scale });
        let unit = match (n.percent, n.points) {
            (true, true) => "pp",
            (true, false) => "%",
            _ => "",
        };
        let neg = n.minus != Minus::No;
        // 「低于百分之 5」：从「百分之」前面看起
        let before = &text[..n.start];
        let between = out.last().map_or("", |last| &text[last.end..at]);
        let dash = Dash::read(n.minus, before);
        let over = between == "/";
        let touching = out.last().filter(|_| matches!(between, " " | "," | "，")).map(|last| from + last.end);
        let mut value = Dec::parse(&n.mantissa);
        if let Some(value) = &mut value {
            value.neg = neg && value.digits != "0";
        }
        let before = if neg { undashed(before) } else { before };
        let near = before.char_indices().rev().nth(20).map_or(before, |(i, _)| &before[i..]);
        let sign = sign(near);
        if let Some(last) = out.last_mut().filter(|last| own && !last.own && last.unit.is_empty()) {
            let between = &text[last.end..at];
            if RANGE_SEP.is_match(between) || between.trim() == "±" {
                (last.unit, last.own) = (unit, true);
                last.exp += scale;
            }
        }
        let year = !own && !n.sci && n.mantissa.len() == 4 && ("1500".."2100").contains(&n.mantissa.as_str());
        let measure = Measure::read(&text[end..]).filter(|m| unit.is_empty() && !(year && (m.written == "年" || m.written == "s")))
            .or_else(|| before.ends_with(['¥', '￥']).then(|| Measure::read("元")).flatten());
        // 「3 至 5 元」「3、5 元」：前面几个跟着后一个的单位
        if measure.is_some() {
            let mut next = at;
            for last in out.iter_mut().rev() {
                let between = &text[last.end..next];
                if last.measure.is_some() || !last.unit.is_empty() || !(RANGE_SEP.is_match(between) || between.trim() == "±" || LISTED_WITH.is_match(between)) {
                    break;
                }
                last.measure = measure;
                next = last.end - last.shown.trim_start_matches('-').len();
            }
        }
        let shown = format!("{}{}", if neg { "-" } else { "" }, &text[at..end]);
        out.push(Number { value, exp: n.exponent + scale, unit, own, shown, end, sign, measure, touching, over, dash, part: PART.is_match(near) });
        at = end;
        // `10⁻⁵`：上标另算一个数
        if let Some(m) = RAISED.find(&text[at..]) {
            at += m.end();
            out.push(Number { value: None, exp: 0, unit: "", own: false, shown: m.as_str().into(), end: at, sign: None, measure: None, touching: None, over: false, dash: Dash::No, part: false });
        }
    }
    let labels = labels(text, &out);
    out.into_iter().zip(labels).map(|(n, label)| {
        let mut share = None;
        let key = match n.value {
            None => n.shown.clone(),
            Some(value) => {
                let plain = value.digits.parse::<f64>().unwrap_or(0.0) * 10f64.powi(n.exp - value.point) * if value.neg { -1.0 } else { 1.0 };
                share = match n.measure {
                    Some(m) if m.is("成") => Some(Share::Of(plain / 10.0)),
                    Some(m) if m.is("番") => Some(Share::Doubled(plain)),
                    Some(m) if !m.is("倍") => None,
                    _ => match n.unit {
                        "pp" => None,
                        "%" => Some(Share::Of(plain / 100.0)),
                        _ => (n.part || n.measure.is_some()).then_some(Share::Of(plain)),
                    },
                };
                let (mut digits, mut point) = (value.digits, value.point - n.exp);
                while point <= 0 && digits.len() > 1 && digits.ends_with('0') {
                    digits.pop();
                    point -= 1;
                }
                format!("{}{digits}/{point}{}", if value.neg { "-" } else { "" }, n.unit)
            }
        };
        let start = n.end - n.shown.trim_start_matches('-').len();
        Item { extra: n.sign.map(Into::into), beside: beside(&text[..start], &text[n.end..]), end: from + n.end, touching: n.touching, over: n.over, dash: n.dash, measure: n.measure, share, label, ..Item::new(Sort::Number, key, n.shown) }
    }).collect()
}

static LETTER_BEFORE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z][-.–]?$").unwrap());

/// 「表 2-1」「图 3.4、3.5」「第 3 章」这类编号：每个数是哪个编号的一截
fn labels(text: &str, numbers: &[Number]) -> Vec<Option<String>> {
    let start = |n: &Number| n.end - n.shown.trim_start_matches('-').len();
    let mut out = vec![None; numbers.len()];
    // 上一个编号的种类和它在哪儿结束
    let mut last: Option<(String, usize)> = None;
    let mut at = 0;
    while at < numbers.len() {
        let before = text[..start(&numbers[at])].trim_end_matches(['-', '–']);
        let near = before.char_indices().rev().nth(20).map_or(before, |(i, _)| &before[i..]);
        let letter = LETTER_BEFORE.find(near).map_or(near.len(), |m| m.start());
        let kind = [near.len(), letter].into_iter().find_map(|cut| {
            let word: String = numbers::LABEL_BEFORE.find(&near[..cut])?.as_str().chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
            // 「见表」的「见」是认的时候带上的
            let word = if word.ends_with('表') { "表" } else { word.trim_end_matches('s') };
            let word = match word { "figure" => "fig", "equation" => "eq", "section" => "sec", "chapter" => "ch", word => word };
            Some(format!("{word}{}", near[cut..].trim_end_matches(['-', '.', '–'])))
        });
        let from = at;
        at += 1;
        let Some(kind) = kind.or_else(|| {
            let (kind, end) = last.take()?;
            let n = &numbers[from];
            (n.unit.is_empty() && n.measure.is_none() && numbers::LIST_SEP.is_match(text.get(end..start(n))?)).then_some(kind)
        }) else { continue };
        while at < numbers.len() && matches!(text.get(numbers[at - 1].end..start(&numbers[at])), Some("-" | "–" | "—" | ".")) {
            at += 1;
        }
        let end = numbers[at - 1].end;
        let after = if kind == "第" { text[end..].trim_start_matches([' ', ')', '）']).chars().next() } else { None };
        let label = format!("{kind}{}{}", text[start(&numbers[from])..end].replace(['–', '—'], "-"), after.map(String::from).unwrap_or_default());
        out[from..at].fill(Some(label));
        last = Some((kind, end));
    }
    out
}

fn is_spoken(c: char) -> bool {
    "零〇○一二两三四五六七八九十百千万".contains(c)
}

static SPOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new("[零〇一二两三四五六七八九十百千万]+").unwrap());

/// 一位一位念的年份：`二〇二〇年`
static SPOKEN_YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new("[一二][零〇○一二三四五六七八九]{3}").unwrap());

/// 汉字写的整数：值 →（旁边的字, 单位）→ 几处。「三四个」「数百」「三十多」「三分之一」「三点五」不是一个准数，不收
type Spoken = BTreeMap<u64, BTreeMap<(Beside, Option<usize>), usize>>;

fn spoken_in(text: &str) -> Spoken {
    let mut out = Spoken::new();
    for m in SPOKEN_YEAR.find_iter(text) {
        let (before, after) = (&text[..m.start()], &text[m.end()..]);
        // 「二〇一九—二〇二〇年」前一个后面没有「年」
        let year = Measure::read(after).filter(|m| m.is("年"));
        if before.ends_with(is_spoken) || after.starts_with(is_spoken) || year.is_none() && !after.trim_start().starts_with(['-', '–', '—', '~', '～', '至', '到']) {
            continue;
        }
        let digits = m.as_str().chars().filter_map(|c| "零一二三四五六七八九".chars().position(|d| d == c || d == '零' && "〇○".contains(c)));
        let value = digits.fold(0, |sum, digit| sum * 10 + digit as u64);
        *out.entry(value).or_default().entry((beside(before, after), year.map(|m| m.unit))).or_default() += 1;
    }
    for m in SPOKEN.find_iter(text) {
        let (before, after) = (&text[..m.start()], &text[m.end()..]);
        let Some(value) = spoken(m.as_str()) else { continue };
        let point = after.strip_prefix('点').is_some_and(|rest| SPOKEN.find(rest).is_some_and(|m| m.start() == 0));
        if before.ends_with(['数', '几', '多', '点']) || before.ends_with("分之") || after.starts_with("分之") || point {
            continue;
        }
        *out.entry(value as u64).or_default().entry((beside(before, after), Measure::read(after).map(|m| m.unit))).or_default() += 1;
    }
    out
}

/// 一段前后差在哪，写成一句句话
#[derive(Default)]
struct Diff {
    lost: Vec<String>,
    extra: Vec<String>,
    cites: Vec<String>,
    /// 多出来的、著录表里没有的引用
    unlisted: Vec<String>,
    /// 多出来的数、占位符，终稿别处有
    borrowed: Vec<String>,
    /// 对调了位置的引用、脚注
    swapped: Vec<String>,
    /// 少了的第一样
    first: Option<String>,
}

impl Diff {
    fn counts(&self) -> [usize; 5] {
        [&self.lost, &self.extra, &self.unlisted, &self.cites, &self.borrowed].map(Vec::len)
    }
}

fn list(items: &[&Item]) -> String {
    let shown: Vec<&str> = items.iter().take(LISTED).map(|item| item.shown.as_str()).collect();
    let more = if items.len() > LISTED { format!("等 {} 个", items.len()) } else { String::new() };
    format!(" {}{more}", shown.join("、"))
}

/// `a` 比 `b` 多出来的，按出现的先后。先抵前面的比较号（引用是页码）也一样的，剩下的才是真变了的那个
fn surplus<'p>(a: &[&'p Item], b: &[&Item]) -> Vec<&'p Item> {
    let mut left: HashMap<&str, Vec<Option<&str>>> = HashMap::new();
    for item in b {
        left.entry(&item.key).or_default().push(item.sign());
    }
    let mut rest: Vec<&Item> = a.to_vec();
    for exact in [true, false] {
        rest.retain(|item| {
            let Some(signs) = left.get_mut(item.key.as_str()) else { return true };
            let Some(at) = signs.iter().position(|sign| !exact || *sign == item.sign()) else { return true };
            signs.remove(at);
            false
        });
    }
    rest
}

/// `base`、`now` 各是对上的几段（并了、拆了的不止一段）
fn differ(base: &[&Passage], now: &[&Passage], terms: &[(String, &str)], keys: &[&str], place: &str, mut lend: Option<&mut Lend<'_>>, out: &mut Diff) {
    let all = |side: &[&Passage]| side.iter().map(|passage| passage.plain.as_str()).collect::<Vec<_>>().join("\n");
    let (old_text, new_text) = (all(base), all(now));
    let mut lost_here = Vec::new();
    let mut extra_here = Vec::new();
    fn of<'p>(side: &[&'p Passage], sort: Sort) -> Vec<&'p Item> {
        side.iter().flat_map(|passage| &passage.items).filter(|item| item.sort == sort).collect()
    }
    for sort in [Sort::Cite, Sort::Mark, Sort::Formula, Sort::Number, Sort::Ratio, Sort::Code, Sort::Link, Sort::Note, Sort::Picture] {
        let (old, new) = (of(base, sort), of(now, sort));
        let (mut lost, mut extra) = (surplus(&old, &new), surplus(&new, &old));
        if matches!(sort, Sort::Number | Sort::Ratio) {
            // 数字和汉字写的比例互相换：连着另一种一起看，看完只留这一种的
            let other = if sort == Sort::Number { Sort::Ratio } else { Sort::Number };
            let (more_old, more_new) = (of(base, other), of(now, other));
            lost.extend(surplus(&more_old, &more_new));
            extra.extend(surplus(&more_new, &more_old));
            let (here, there) = if sort == Sort::Number { (&old, &new) } else { (&more_old, &more_new) };
            let turned = converted(&mut lost, &mut extra, here, there);
            // 两种一起看的，只说一次
            let back = converted(&mut extra, &mut lost, there, here);
            if sort == Sort::Number {
                let back = back.into_iter().map(|(what, now, was)| (what, was, now));
                lost_here.extend(turned.into_iter().chain(back).map(|(what, was, now)| format!("{what} 前面的「{was}」成了「{now}」")));
            }
            lost.retain(|item| item.sort == sort);
            extra.retain(|item| item.sort == sort);
        }
        match sort {
            Sort::Cite => {
                out.swapped.extend(swapped(base, now, Sort::Cite));
                // 键没变，只是页码不一样
                lost.retain(|item| {
                    let Some(at) = extra.iter().position(|other| other.cited == item.cited) else { return true };
                    let key = item.cited.as_deref().unwrap_or_default();
                    out.first.get_or_insert_with(|| key.into());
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
                    out.unlisted.push(format!("{place}多了引用{}", list(&extra)));
                    extra.clear();
                }
            }
            Sort::Number => {
                dashed(&mut lost, &mut extra);
                rewritten(&mut lost, &old_text, &new_text);
                rewritten(&mut extra, &new_text, &old_text);
                let joined_new = regrouped(&mut lost, &mut extra);
                let joined_old = regrouped(&mut extra, &mut lost);
                let (old, new) = (rejoined(&old, &joined_old), rejoined(&new, &joined_new));
                lost_here.extend(turned(&old, &new));
                lost_here.extend(remeasured(&old, &new));
            }
            Sort::Mark => {
                dashed(&mut lost, &mut extra);
                lost_here.extend(turned(&old, &new));
            }
            Sort::Ratio => lost_here.extend(turned(&old, &new)),
            Sort::Note => out.swapped.extend(swapped(base, now, Sort::Note)),
            _ => {}
        }
        if let Some(lend) = lend.as_deref_mut() {
            let borrowed = lend.take(&mut extra);
            if !borrowed.is_empty() {
                out.borrowed.push(format!("{place}多了{}{}", sort.name(), list(&borrowed)).replace(" 「", "「"));
            }
        }
        if let Some(item) = lost.first() {
            out.first.get_or_insert_with(|| item.cited.as_deref().unwrap_or(item.shown.trim_matches(['「', '」'])).into());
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
        out.first.get_or_insert_with(|| gone[0].into());
        lost_here.push(format!("少了术语「{}」", gone.join("」「")));
    }
    // 带引号的两边不空格
    let tidy = |text: String| format!("{place}{}", text.replace(" 「", "「").replace("」 ", "」"));
    out.lost.extend(lost_here.into_iter().map(tidy));
    out.extra.extend(extra_here.into_iter().map(tidy));
}

/// 换成汉字写的数不算少：整个数词一样，单位也一样。`here` 里本来就有的先抵掉。
/// 「一、两、十、百」到处都是，要连着后面那个字才认；都在句末的看前面那个字
fn rewritten(gone: &mut Vec<&Item>, here: &str, there: &str) {
    if gone.is_empty() {
        return;
    }
    let common = |n: u64| matches!(n, 0..=2 | 10 | 100 | 1000 | 10000);
    let mut spare = spoken_in(there);
    for (value, mut had) in spoken_in(here) {
        let Some(left) = spare.get_mut(&value) else { continue };
        for (key, n) in &mut had {
            if let Some(m) = left.get_mut(key) {
                let used = (*n).min(*m);
                (*m, *n) = (*m - used, *n - used);
            }
        }
        let mut rest: usize = if common(value) { 0 } else { had.values().sum() };
        for m in left.values_mut() {
            let used = rest.min(*m);
            (*m, rest) = (*m - used, rest - used);
        }
    }
    gone.retain(|item| {
        // 几倍、几成归「比例」管
        if item.measure.is_some_and(|m| ["倍", "成", "番"].iter().any(|word| m.is(word))) {
            return true;
        }
        let Some(value) = item.shown.replace(',', "").parse::<u64>().ok() else { return true };
        let unit = item.measure.map(|m| m.unit);
        let fit = |near: Beside, other: Option<usize>| match (unit, other) {
            (Some(a), Some(b)) => a == b,
            // 「3 名学生」和「三个学生」
            (Some(a), None) => MEASURES[a].1 && !common(value),
            _ if common(value) || [item.beside.0, near.0].iter().any(|next| matches!(next, Some('多' | '余' | '几' | '来'))) => near != (None, None) && near == item.beside,
            _ => true,
        };
        let found = spare.get_mut(&value).and_then(|left| left.iter_mut().find(|((near, other), n)| **n > 0 && fit(*near, *other)));
        match found {
            Some((_, n)) => {
                *n -= 1;
                false
            }
            None => true,
        }
    });
}

/// 横线是负号还是连接号说不准的（`3 -5%`）：另一边是范围的那头（`3-5%`），两边都放过
fn dashed(lost: &mut Vec<&Item>, extra: &mut Vec<&Item>) {
    let mut open: HashMap<(&str, bool), Vec<usize>> = HashMap::new();
    let plain = |item: &'_ Item| item.dash != Dash::No;
    for (at, item) in extra.iter().enumerate().filter(|(_, item)| plain(item)) {
        open.entry((item.key.trim_start_matches('-'), item.dash == Dash::Either)).or_default().push(at);
    }
    let mut gone = HashSet::new();
    lost.retain(|item| {
        let other = (item.key.trim_start_matches('-'), item.dash != Dash::Either);
        match open.get_mut(&other).filter(|_| plain(item)).and_then(Vec::pop) {
            Some(at) => !gone.insert(at),
            None => true,
        }
    });
    let mut at = 0..;
    extra.retain(|_| !gone.contains(&at.next().unwrap_or(0)));
}

/// `12 345`、`12，345` 认成了几个数：在原文里挨着、只隔一个空格或逗号，拼起来和另一边的一个数一样，两边都放过。
/// 交回拼好的数（第一截的比较号、末一截的单位）和拼它的那几截，单位、比较号照整个数去比
fn regrouped<'p>(whole: &mut Vec<&Item>, pieces: &mut Vec<&'p Item>) -> Vec<(Item, Vec<&'p Item>)> {
    let lead = |item: &Item| item.shown.trim_start_matches('-').bytes().take_while(u8::is_ascii_digit).count();
    let mut joined: HashMap<String, Vec<Range<usize>>> = HashMap::new();
    for (from, first) in pieces.iter().enumerate().filter(|(_, item)| (1..=3).contains(&lead(item))) {
        let mut text = first.shown.clone();
        // 一个数最多拼七截
        for to in from + 1..pieces.len().min(from + 7) {
            if pieces[to].touching != Some(pieces[to - 1].end) || lead(pieces[to]) != 3 {
                break;
            }
            text.push_str(&pieces[to].shown.replace(' ', ""));
            joined.entry(text.clone()).or_default().push(from..to + 1);
        }
    }
    let mut gone = vec![false; pieces.len()];
    let mut out = Vec::new();
    whole.retain(|item| {
        let text = item.shown.replace([',', ' '], "");
        let spot = joined.get(&text).and_then(|spots| spots.iter().find(|spot| !gone[(*spot).clone()].contains(&true)));
        spot.is_none_or(|spot| {
            gone[spot.clone()].fill(true);
            let used = pieces[spot.clone()].to_vec();
            let (extra, measure) = (used[0].extra.clone(), used[used.len() - 1].measure);
            out.push((Item { extra, measure, ..Item::new(Sort::Number, item.key.clone(), text.clone()) }, used));
            false
        })
    });
    let mut gone = gone.into_iter();
    pieces.retain(|_| !gone.next().unwrap_or(false));
    out
}

/// 一边所有的数，拼好的换掉拼它的那几截
fn rejoined<'p>(all: &[&'p Item], joined: &'p [(Item, Vec<&'p Item>)]) -> Vec<&'p Item> {
    let used: HashSet<*const Item> = joined.iter().flat_map(|(_, used)| used).map(|item| std::ptr::from_ref(*item)).collect();
    all.iter().copied().filter(|item| !used.contains(&std::ptr::from_ref(*item))).chain(joined.iter().map(|(item, _)| item)).collect()
}

/// 引用、脚注标在哪些字上：前面到上一处为止的那几个字；句子以它开头的，看后面到下一处的
fn marked<'p>(side: &[&'p Passage], sort: Sort) -> Vec<(&'p Item, HashSet<String>)> {
    const ENDS: [char; 8] = ['。', '！', '？', '；', '!', '?', ';', '\n'];
    let wordy = |text: &str| text.contains(|c: char| c.is_alphanumeric());
    let mut out = Vec::new();
    for passage in side {
        let text = passage.plain.as_str();
        // 挨着的算一处
        let mut spots: Vec<(Range<usize>, Vec<&Item>)> = Vec::new();
        let mut items: Vec<&Item> = passage.items.iter().filter(|item| item.sort == sort).collect();
        items.sort_by_key(|item| item.at);
        for item in items {
            let end = item.at + OPAQUE.len_utf8();
            match spots.last_mut().filter(|(range, _)| range.end >= end || !text[range.end..item.at].contains(|c: char| c.is_alphanumeric() || ENDS.contains(&c))) {
                Some((range, list)) => {
                    range.end = end;
                    list.push(item);
                }
                None => spots.push((item.at..end, vec![item])),
            }
        }
        let mut leads = false;
        for (at, (range, list)) in spots.iter().enumerate() {
            let from = at.checked_sub(1).map_or(0, |at| spots[at].0.end);
            let before = &text[from..range.start];
            let sentence = before.rfind(ENDS).map(|end| &before[end..]);
            if at == 0 || sentence.is_some() {
                leads = !wordy(sentence.unwrap_or(before));
            }
            let words = if leads {
                let after = &text[range.end..spots.get(at + 1).map_or(text.len(), |(next, _)| next.start)];
                &after[..after.find(ENDS).unwrap_or(after.len())]
            } else {
                sentence.unwrap_or(before)
            };
            let mut grams = Vec::new();
            pairs_of(words, &mut grams);
            grams.extend(words.chars().filter(|c| c.is_alphanumeric() && !c.is_ascii()).map(String::from));
            let grams = HashSet::from_iter(grams);
            out.extend(list.iter().map(|item| (*item, HashSet::clone(&grams))));
        }
    }
    out
}

/// 一样不少，可标的那句话对调了：原来跟着它的字，现在跟着另一个。跟着话一起挪的不算。写成一句话
fn swapped(base: &[&Passage], now: &[&Passage], sort: Sort) -> Option<String> {
    let (old, new) = (marked(base, sort), marked(now, sort));
    let same = base.iter().map(|passage| &passage.plain).eq(now.iter().map(|passage| &passage.plain))
        && old.iter().map(|(item, _)| &item.key).eq(new.iter().map(|(item, _)| &item.key));
    if same || old.len().saturating_mul(new.len()) > CELLS {
        return None;
    }
    let like = |a: &HashSet<String>, b: &HashSet<String>| 2.0 * a.intersection(b).count() as f32 / (a.len() + b.len()).max(1) as f32;
    // 谁的话 → 现在跟着谁
    let mut went: BTreeMap<&str, HashSet<&str>> = BTreeMap::new();
    for (item, words) in &old {
        let (own, others): (Vec<_>, Vec<_>) = new.iter().map(|(other, now)| (like(words, now), other.key.as_str())).partition(|(_, key)| *key == item.key);
        let Some(own) = own.into_iter().map(|(like, _)| like).reduce(f32::max) else { continue };
        let to: Vec<&str> = others.into_iter().filter(|(like, _)| *like > own + SWAPPED).map(|(_, key)| key).collect();
        if !to.is_empty() {
            went.entry(&item.key).or_default().extend(to);
        }
    }
    let keys: Vec<&str> = went.iter().filter(|(_, to)| to.iter().any(|key| went.contains_key(key))).map(|(key, _)| *key).collect();
    if keys.len() < 2 {
        return None;
    }
    let mut shown: Vec<&str> = Vec::new();
    for (item, _) in old.iter().filter(|(item, _)| keys.contains(&item.key.as_str())) {
        if !shown.contains(&item.shown.as_str()) {
            shown.push(&item.shown);
        }
    }
    let more = if shown.len() > LISTED { format!("等 {} 个", shown.len()) } else { String::new() };
    Some(format!("{} {}{more}", sort.name(), shown[..shown.len().min(LISTED)].join("、")))
}

/// 数、占位符还在，前面的比较号反了
fn turned(old: &[&Item], new: &[&Item]) -> Vec<String> {
    const SIGNS: [&str; 3] = ["<", ">", "="];
    let mut counts: HashMap<&str, [i64; 3]> = HashMap::new();
    for (side, step) in [(old, 1), (new, -1)] {
        for item in side {
            if let Some(at) = SIGNS.iter().position(|sign| item.sign() == Some(sign)) {
                counts.entry(&item.key).or_default()[at] += step;
            }
        }
    }
    let mut out = Vec::new();
    for item in old {
        let Some(count) = counts.get_mut(item.key.as_str()) else { continue };
        if let (Some(was), Some(now)) = (count.iter().position(|n| *n > 0), count.iter().position(|n| *n < 0)) {
            out.push(format!("{} {} 前面的「{}」成了「{}」", item.sort.name(), item.shown, SIGNS[was], SIGNS[now]));
        }
        // 一个数只说一次
        *count = [0; 3];
    }
    out
}

/// 原来有、现在没有的术语。原来的先认长词，整个裹在长词里的短词不算，只搭上一截的各算各的；现在的只要出现就算
fn missing_terms<'t>(old: &str, new: &str, terms: &[(String, &'t str)]) -> Vec<&'t str> {
    if terms.is_empty() {
        return Vec::new();
    }
    let (old, new) = (fold(old), fold(new));
    let mut taken: Vec<Range<usize>> = Vec::new();
    let mut out = Vec::new();
    for (plain, term) in terms {
        let free: Vec<_> = spots(&old, plain).into_iter().filter(|spot| !taken.iter().any(|t| t.start <= spot.start && spot.end <= t.end)).collect();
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
    /// 从第几行到第几行
    line: usize,
    end: usize,
    /// 原文，换行一律 `\n`
    raw: String,
    /// 比相似度用的词的编号，排好、不重复
    grams: Vec<u32>,
    /// 脚注定义的标签
    label: Option<String>,
    /// 另一边有一字不差的
    twin: bool,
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

    /// 哪一种块，列表、引用、脚注也分开
    fn kind(&self) -> u8 {
        match self.body {
            Body::Prose(prose, _) => 10 + prose as u8,
            _ => self.class(),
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
    /// 原文里连着的几段字
    runs: Vec<Range<usize>>,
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
    label: Option<String>,
}

impl Cutter<'_> {
    fn line(&self, at: usize) -> usize {
        self.breaks.partition_point(|&b| b < at) + 1
    }

    fn raw(&self, text: &str) -> String {
        self.md.restore(text, false).unwrap_or_else(|| text.into())
    }

    fn put(&mut self, body: Body, range: Range<usize>) {
        let text = self.md.raw(range.clone());
        let (line, end) = (self.line(range.start), self.line(range.start + text.trim_end().len()));
        let raw = text.trim().replace('\r', "");
        self.out.push(Block { body, line, end, raw, grams: Vec::new(), label: self.label.clone(), twin: false });
    }

    fn reach(&mut self, span: &Range<usize>, in_picture: bool) {
        let range = self.draft.range.get_or_insert(span.clone());
        range.end = range.end.max(span.end);
        self.draft.outside |= !in_picture;
    }

    /// `open`：表格的一格、列表的一条
    fn passage(&mut self, open: bool) -> Passage {
        let Draft { mut seg, runs, mut items, pictures, .. } = std::mem::take(&mut self.draft);
        items.extend(pictures.into_iter().map(|url| Item::new(Sort::Picture, url.clone(), url)));
        seg.open = open;
        Passage::new(&seg, &runs, items, self.md)
    }

    fn flush(&mut self) {
        let Some(range) = self.draft.range.clone() else { return };
        if !self.draft.outside && self.draft.pictures.len() == 1 {
            let url = self.draft.pictures.remove(0);
            let passage = self.passage(self.depth[2] > 0);
            return self.put(Body::Picture(url, passage), range);
        }
        let kind = match self.depth {
            [0, 0, 0] => Prose::Plain,
            [0, 0, _] => Prose::Item,
            [0, ..] => Prose::Note,
            _ => Prose::Quote,
        };
        let passage = self.passage(self.depth[2] > 0);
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
                    let passage = self.passage(true);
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
                    if let Tag::FootnoteDefinition(label) = tag {
                        self.label = Some(label.to_string());
                    }
                }
                Event::End(tag @ (TagEnd::BlockQuote(_) | TagEnd::FootnoteDefinition | TagEnd::List(_))) => {
                    self.flush();
                    self.depth[match tag { TagEnd::BlockQuote(_) => 0, TagEnd::List(_) => 2, _ => 1 }] -= 1;
                    if matches!(tag, TagEnd::FootnoteDefinition) {
                        self.label = None;
                    }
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
                // 包住一整段的 `~~`、`**` 也在原文范围里；算不算图以外的东西照里面的字
                Event::Start(Tag::Strikethrough | Tag::Strong | Tag::Emphasis) => self.reach(span, true),
                Event::Text(_) if address => {}
                Event::Text(text) => {
                    self.reach(span, picture > 0);
                    match self.draft.runs.last_mut().filter(|run| run.end == span.start) {
                        Some(run) => run.end = span.end,
                        None => self.draft.runs.push(span.clone()),
                    }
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
                    let at = self.draft.seg.text.len();
                    self.draft.seg.push(OPAQUE, span.start);
                    self.draft.items.push(Item { at, ..Item::new(Sort::Note, label.to_string(), format!("[^{label}]")) });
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
    // 引用续行开头的制表符占四格，pulldown 会把后面的 > 误读成引用。行号不变。
    let expanded = md.contains("\n\t>").then(|| md.replace("\n\t>", "\n    >"));
    let md = expanded.as_deref().unwrap_or(md);
    let masked = Masked::new(md);
    let events = events(&masked.text);
    let breaks = md.match_indices('\n').map(|(at, _)| at).collect();
    let mut out = Cutter { md: &masked, breaks, draft: Draft::default(), out: Vec::new(), depth: [0; 3], label: None }.cut(&events);
    // 脚注定义排到正文后面：写在哪儿都一样，正文的前后邻居不受它影响
    out.sort_by_key(|block| block.label.is_some());
    out
}

/// 切出来的块：起止行和种类，照行号排
#[cfg(test)]
pub(super) fn outline_of(md: &str) -> Vec<(usize, usize, &'static str)> {
    let mut out: Vec<_> = blocks(bare(md)).iter().map(|block| (block.line, block.end, match &block.body {
        Body::Prose(Prose::Item, _) => "list",
        Body::Prose(Prose::Quote, _) => "quote",
        Body::Prose(..) => "text",
        Body::Heading(..) => "heading",
        Body::Table(_) => "table",
        Body::Picture(..) => "image",
        Body::Code(_) => "code",
        Body::Math(_) => "formula",
        Body::Html(_) => "html",
    })).collect();
    out.sort_by_key(|(line, ..)| *line);
    out
}

// ---------- 对齐 ----------

/// 汉字两两成组，西文按词
fn pairs_of(text: &str, out: &mut Vec<String>) {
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

/// 一块里的词；保护项各算一个
fn grams(block: &Block) -> Vec<String> {
    fn passage(p: &Passage, out: &mut Vec<String>) {
        pairs_of(&p.plain, out);
        out.extend(p.items.iter().map(|item| format!("\0{}{}", item.sort as u8, item.key)));
    }
    let mut out = Vec::new();
    match &block.body {
        Body::Prose(_, p) => passage(p, &mut out),
        Body::Picture(url, p) => {
            passage(p, &mut out);
            out.push(format!("\0{url}"));
        }
        Body::Heading(_, raw) | Body::Html(raw) => pairs_of(raw, &mut out),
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
    weight: &'a [f32],
}

/// 对上的一组：一对一，或并了（基准几块）、拆了（现在几块）
struct Group {
    base: Vec<usize>,
    now: Vec<usize>,
    moved: bool,
    /// 几乎不像，只因为两边的邻居都对上才算一对
    doubtful: bool,
}

fn union<'a>(sets: impl Iterator<Item = &'a Vec<u32>>) -> Vec<u32> {
    let mut out: Vec<u32> = sets.flatten().copied().collect();
    out.sort_unstable();
    out.dedup();
    out
}

impl Aligner<'_> {
    /// 两边正文各几块，后面的都是脚注
    fn bodies(&self) -> (usize, usize) {
        let count = |side: &[Block]| side.partition_point(|block| block.label.is_none());
        (count(self.base), count(self.now))
    }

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

    /// 按先后对齐，一对一，相似度的和最大。脚注定义不论先后，按标签配。块数差得太多、表放不下的是 `None`
    fn pairs(&self) -> Option<Vec<(usize, usize)>> {
        let (n, m) = self.bodies();
        let (base, now) = (&self.base[..n], &self.now[..m]);
        let same = |(a, b): &(&Block, &Block)| a.class() == b.class() && a.raw == b.raw;
        let front = base.iter().zip(now).take_while(same).count();
        let back = base[front..].iter().rev().zip(now[front..].iter().rev()).take_while(same).count();
        let (rows, cols) = (n - front - back, m - front - back);
        let reach = BAND + rows.abs_diff(cols);
        if (rows + 1).saturating_mul((2 * reach + 1).min(cols + 1)) > CELLS {
            return None;
        }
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
                if i > 0 && j > 0 && let Some(score) = above(j - 1) {
                    let (b, n) = (front + i - 1, front + j - 1);
                    if self.base[b].class() == self.now[n].class() {
                        let like = self.like(&[b], &[n]);
                        let twin = (self.base[b].twin || self.now[n].twin) && self.base[b].raw != self.now[n].raw;
                        let score = score + if twin { like * TWIN } else { like } + PAIRED;
                        if score >= best.0 {
                            best = (score, 2);
                        }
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
        let mut notes: HashMap<(&str, u8), std::collections::VecDeque<usize>> = HashMap::new();
        for (at, block) in self.now.iter().enumerate() {
            if let Some(label) = &block.label {
                notes.entry((label, block.class())).or_default().push_back(at);
            }
        }
        for (at, block) in self.base.iter().enumerate() {
            if let Some(label) = &block.label && let Some(n) = notes.get_mut(&(label.as_str(), block.class())).and_then(|list| list.pop_front()) {
                out.push((at, n));
            }
        }
        out.sort_unstable();
        Some(out)
    }

    fn prose(&self, group: &Group) -> bool {
        matches!(self.base[group.base[0]].body, Body::Prose(..))
    }

    /// 基准的（`old`）或现在的第 `at` 块该不该并进这一组：交回有多该，0 是不该
    fn joins(&self, group: &Group, old: bool, at: usize) -> f32 {
        let block = if old { &self.base[at] } else { &self.now[at] };
        let (mine, other) = if old { (&group.base, &group.now) } else { (&group.now, &group.base) };
        let beside = mine.first().is_some_and(|&first| first == at + 1) || mine.last().is_some_and(|&last| last + 1 == at);
        if group.moved || other.len() > 1 || !beside || !matches!(block.body, Body::Prose(..)) || !self.prose(group)
            || block.label != self.base[group.base[0]].label
        {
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

    fn groups(&self) -> Option<Vec<Group>> {
        let (all_base, all_now) = self.bodies();
        let mut groups: Vec<Group> = self.pairs()?.into_iter().map(|(b, n)| Group { base: vec![b], now: vec![n], moved: false, doubtful: false }).collect();
        // 不像的一对留不留：0 是留，1 是拆开，2 是留着但说不准
        let verdicts: Vec<u8> = groups.iter().enumerate().map(|(at, group)| {
            let (b, n) = (group.base[0], group.now[0]);
            let like = self.like(&group.base, &group.now);
            if like >= WEAK || !self.prose(group) || self.base[b].label.is_some() {
                return 0;
            }
            let near = groups[at.saturating_sub(1)..(at + 2).min(groups.len())].iter();
            let better = near.map(|other| self.joins(other, true, b).max(self.joins(other, false, n))).fold(0.0, f32::max);
            if better > like.max(COVER) + 0.1 {
                return 1;
            }
            let size = |block: &Block| block.passage().map_or(0, |p| p.plain.chars().filter(|c| c.is_alphanumeric()).count());
            let size = size(&self.base[b]).min(size(&self.now[n]));
            if like >= UNLIKE || size < SHORT {
                return 0;
            }
            if size < LONG {
                return if like == 0.0 { 2 } else { 0 };
            }
            // 紧挨着的前后两块（或者就是开头、结尾）都稳稳对上，中间正好一对一
            let firm = |other: Option<&Group>, b: usize, n: usize| other.is_some_and(|other| {
                other.base[0] == b && other.now[0] == n && self.like(&other.base, &other.now) >= WEAK
            });
            let above = if b == 0 || n == 0 { b == n } else { at > 0 && firm(groups.get(at - 1), b - 1, n - 1) };
            let below = if b + 1 == all_base || n + 1 == all_now {
                all_base - b == all_now - n
            } else {
                firm(groups.get(at + 1), b + 1, n + 1)
            };
            if above && below { 2 } else { 1 }
        }).collect();
        for (group, verdict) in groups.iter_mut().zip(&verdicts) {
            group.doubtful = *verdict == 2;
        }
        let mut verdicts = verdicts.into_iter();
        groups.retain(|_| verdicts.next() != Some(1));

        // 挪了位置的：最像的先认。两边剩得都太多就不找了，照少了、多了报。脚注照标签配过了，剩下的只在一边有
        let (mut free_base, mut free_now) = self.free(&groups);
        free_base.retain(|&b| b < all_base);
        free_now.retain(|&n| n < all_now);
        let mut moved: Vec<(f32, usize, usize)> = Vec::new();
        if free_base.len().saturating_mul(free_now.len()) <= CELLS {
            for &b in &free_base {
                for &n in free_now.iter().filter(|&&n| self.base[b].class() == self.now[n].class()) {
                    let like = self.like(&[b], &[n]);
                    if like >= MOVED {
                        moved.push((like, b, n));
                    }
                }
            }
        }
        moved.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut taken: (HashSet<usize>, HashSet<usize>) = Default::default();
        for (_, b, n) in moved {
            if taken.0.contains(&b) || taken.1.contains(&n) {
                continue;
            }
            taken.0.insert(b);
            taken.1.insert(n);
            // 夹在没对上的中间、前后没乱的，不算挪
            let crossed = groups.iter().any(|group| {
                !group.moved && self.base[group.base[0]].label.is_none() && (group.base[0] < b) != (group.now[0] < n)
            });
            groups.push(Group { base: vec![b], now: vec![n], moved: crossed, doubtful: false });
        }

        // 并了、拆了的：并进挨着的那组。一轮里最该并的先并，一组一轮只并一块
        loop {
            let (free_base, free_now) = self.free(&groups);
            let mut owner = (vec![None; self.base.len()], vec![None; self.now.len()]);
            for (g, group) in groups.iter().enumerate() {
                group.base.iter().for_each(|&at| owner.0[at] = Some(g));
                group.now.iter().for_each(|&at| owner.1[at] = Some(g));
            }
            let mut fits: Vec<(f32, usize, bool, usize)> = Vec::new();
            for (old, at) in free_base.iter().map(|&b| (true, b)).chain(free_now.iter().map(|&n| (false, n))) {
                let owner = if old { &owner.0 } else { &owner.1 };
                for g in [at.checked_sub(1), Some(at + 1)].into_iter().flatten().filter_map(|at| owner.get(at).copied().flatten()) {
                    let fit = self.joins(&groups[g], old, at);
                    if fit > 0.0 {
                        fits.push((fit, g, old, at));
                    }
                }
            }
            if fits.is_empty() {
                break;
            }
            fits.sort_by(|a, b| b.0.total_cmp(&a.0));
            let (mut grown, mut placed) = (HashSet::new(), HashSet::new());
            for (_, g, old, at) in fits {
                if grown.contains(&g) || placed.contains(&(old, at)) {
                    continue;
                }
                grown.insert(g);
                placed.insert((old, at));
                let side = if old { &mut groups[g].base } else { &mut groups[g].now };
                side.push(at);
                side.sort_unstable();
            }
        }
        groups.sort_by_key(|group| group.now[0]);
        Some(groups)
    }

    /// 两边没对上的
    fn free(&self, groups: &[Group]) -> (Vec<usize>, Vec<usize>) {
        let mut left = (vec![true; self.base.len()], vec![true; self.now.len()]);
        for group in groups {
            group.base.iter().for_each(|&at| left.0[at] = false);
            group.now.iter().for_each(|&at| left.1[at] = false);
        }
        let list = |left: Vec<bool>| left.into_iter().enumerate().filter_map(|(at, left)| left.then_some(at)).collect();
        (list(left.0), list(left.1))
    }
}

/// 相邻的排成一串；正文只有 `body` 块，不和后面的脚注连
fn runs(list: &[usize], body: usize) -> impl Iterator<Item = &[usize]> {
    list.chunk_by(move |a, b| a + 1 == *b && *b != body)
}

// ---------- 一章 ----------

/// 拆开了的：少了的那样东西原来在哪句话里，那句话现在在第几块。看不出是 `None`
fn piece(old: &str, first: &str, now: &[&str]) -> Option<usize> {
    const ENDS: [char; 5] = ['。', '！', '？', '；', '\n'];
    let at = old.find(first)?;
    let from = old[..at].rfind(ENDS).unwrap_or(0);
    let to = old[at..].find(ENDS).map_or(old.len(), |end| at + end);
    let read = |text: &str| {
        let mut out = Vec::new();
        pairs_of(text, &mut out);
        HashSet::<String>::from_iter(out)
    };
    let sentence = read(&old[from..to]);
    let scores: Vec<usize> = now.iter().map(|text| read(text).intersection(&sentence).count()).collect();
    let best = *scores.iter().max()?;
    let mut spots = scores.iter().enumerate().filter(|(_, score)| **score == best);
    spots.next().filter(|_| best > 0 && spots.next().is_none()).map(|(at, _)| at)
}

/// 两边的稿子切成块，备好对齐要的词和分量
struct Paired {
    base: Vec<Block>,
    now: Vec<Block>,
    weight: Vec<f32>,
}

impl Paired {
    fn new(old: &str, new: &str) -> Self {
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
        let twins = |side: &[Block]| -> HashSet<(u8, String)> { side.iter().map(|block| (block.class(), block.raw.clone())).collect() };
        let (mine, theirs) = (twins(&base), twins(&now));
        base.iter_mut().for_each(|block| block.twin = theirs.contains(&(block.class(), block.raw.clone())));
        now.iter_mut().for_each(|block| block.twin = mine.contains(&(block.class(), block.raw.clone())));
        let count = (base.len() + now.len()) as f32;
        let weight = seen.iter().zip(&double).map(|(n, double)| (1.0 + count / n).ln() * if *double { 2.0 } else { 1.0 }).collect();
        Self { base, now, weight }
    }

    /// 块数一样、每块的种类（脚注连标签）一样：第几块就对第几块，不找相似的；结构变了是 `None`
    fn in_step(&self) -> Option<Vec<Group>> {
        let same = self.base.len() == self.now.len() && self.base.iter().zip(&self.now).all(|(a, b)| a.kind() == b.kind() && a.label == b.label);
        same.then(|| (0..self.base.len()).map(|at| Group { base: vec![at], now: vec![at], moved: false, doubtful: false }).collect())
    }

    fn aligner(&self) -> Aligner<'_> {
        Aligner { base: &self.base, now: &self.now, weight: &self.weight }
    }
}

fn chapter(file: &str, old: &str, new: &str, terms: &[(String, &str)], keys: &[&str], since: Option<&Since<'_>>, out: &mut Compared) {
    let pair = Paired::new(old, new);
    let link = since.and_then(|since| since.link(file, new));
    let (aligner, base, now) = (pair.aligner(), &pair.base, &pair.now);
    let Some(groups) = aligner.groups() else {
        out.findings.push(finding("paragraph", file, 0, "", format!(
            "段落差得太多（终稿 {} 块，现在 {} 块），没法逐段对上，这一章没有核对。照终稿重来。", base.len(), now.len(),
        )));
        return;
    };
    let ((free_base, free_now), (all_base, all_now)) = (aligner.free(&groups), aligner.bodies());
    let mut found: Vec<Finding> = Vec::new();

    // 基准的每一块现在在哪一行；挪走的不算
    let mut lines = vec![0; base.len()];
    for group in groups.iter().filter(|group| !group.moved) {
        lines[group.base[0]] = group.now.last().map_or(0, |&n| now[n].line);
    }
    for run in runs(&free_base, all_base) {
        // 写相邻那块的行号：前面最近的一块还在的
        let near = lines[..run[0]].iter().rev().copied().find(|line| *line > 0).unwrap_or(0);
        let place = if near == 0 { "开头" } else { "这后面" };
        let first = &base[run[0]];
        let message = match run {
            [_] => format!("{place}少了一{}：终稿第 {} 行{}。补回来。", first.name(), first.line, head(&first.raw)),
            _ => format!("{place}连着少了 {} 块：终稿第 {} 行{}起。补回来。", run.len(), first.line, head(&first.raw)),
        };
        found.push(finding("paragraph", file, near, "", message));
    }
    for run in runs(&free_now, all_now) {
        let first = &now[run[0]];
        let message = match run {
            [_] => format!("多了一{}，终稿里没有。拆出来的并回去，不是就删掉。", first.name()),
            _ => format!("从这里起连着多了 {} 块，终稿里没有。拆出来的并回去，不是就删掉。", run.len()),
        };
        found.push(finding("paragraph", file, first.line, &first.raw, message));
    }
    let mut quotes = Vec::new();
    let mut crossed = Vec::new();
    let mut doubtful = Vec::new();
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
        // 少了的、多了的、没著录的、多了引用的、终稿别处有的，各写自己第一处的行号
        let mut spots = [n.line; 5];
        let mut lend = link.as_ref().map(|link| link.lend(group.base.iter().map(|&at| &base[at]), &group.now));
        let mut home = &n.raw;
        let mut whole = String::new();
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
                    if let Some(lend) = &mut lend {
                        lend.row(r);
                    }
                    for (c, (a, b)) in old.iter().zip(new).enumerate() {
                        let before = diff.counts();
                        differ(&[a], &[b], terms, keys, &format!("第 {} 行第 {} 列", r + 1, c + 1), lend.as_mut(), &mut diff);
                        for (spot, (was, is)) in spots.iter_mut().zip(before.into_iter().zip(diff.counts())) {
                            if was == 0 && is > 0 {
                                *spot = *at;
                            }
                        }
                    }
                }
            }
            (Body::Picture(old, a), Body::Picture(new, b)) => {
                if old != new {
                    frozen(format!("图的地址从 {old} 变成了 {new}。改回去。"));
                }
                what = "那个图题";
                differ(&[a], &[b], terms, keys, "", lend.as_mut(), &mut diff);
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
                differ(&old, &new, terms, keys, "", lend.as_mut(), &mut diff);
                if group.now.len() > 1 {
                    whole = format!("拆成的 {} 段合起来，", group.now.len());
                    let texts: Vec<&str> = group.now.iter().map(|&at| now[at].raw.as_str()).collect();
                    if let Some(at) = diff.first.as_deref().and_then(|first| piece(&b.raw, first, &texts)) {
                        (spots[0], home) = (now[group.now[at]].line, &now[group.now[at]].raw);
                    }
                }
            }
            _ => {}
        }
        let short = |list: &[String]| match list.len() {
            0..=LISTED => list.join("；"),
            n => format!("{}；还有 {} 处", list[..LISTED].join("；"), n - LISTED),
        };
        if group.doubtful && diff.lost.is_empty() && diff.extra.is_empty() {
            doubtful.push(format!("第 {} 行（终稿第 {} 行）", n.line, b.line));
        }
        if !diff.swapped.is_empty() {
            crossed.push(format!("第 {} 行的{}", n.line, diff.swapped.join("、")));
        }
        if !diff.unlisted.is_empty() {
            let message = format!("{whole}{}，{REFERENCES} 里还没有这一条的著录。先补著录。", short(&diff.unlisted));
            found.push(finding("extra", file, spots[2], &n.raw, message));
        }
        if !diff.lost.is_empty() {
            diff.lost.append(&mut diff.extra);
            found.push(finding("lost", file, spots[0], home, format!("{whole}{}。{}", short(&diff.lost), again(what))));
        } else if !diff.extra.is_empty() {
            found.push(finding("extra", file, spots[1], &n.raw, format!("{whole}{}。删掉，或{}", short(&diff.extra), again(what))));
        }
        if !diff.cites.is_empty() {
            found.push(finding("cite_added", file, spots[3], &n.raw, format!("{whole}{}。终稿也该补上。", short(&diff.cites))));
        }
        if !diff.borrowed.is_empty() {
            found.push(finding("borrowed", file, spots[4], &n.raw, format!("{whole}{}，终稿别处有。看看放在这里对不对。", short(&diff.borrowed))));
        }
    }
    if let Some(link) = &link {
        // 段落的事上面已经说过的：少了的、多了的、并了拆了的、挪了位置的
        let shaped = || groups.iter().filter(|group| group.moved || group.base.len() + group.now.len() > 2);
        link.unmarked(file, &Told {
            old: Some(old),
            base: free_base.iter().copied().chain(shaped().flat_map(|group| group.base.iter().copied())).collect(),
            now: free_now.iter().copied().chain(shaped().flat_map(|group| group.now.iter().copied())).collect(),
        }, &mut found);
    }
    if !quotes.is_empty() {
        out.notices.push(format!("{file} 第 {} 行：引用块里的字改了，是别人的原话就改回去。", quotes.join("、")));
    }
    if !crossed.is_empty() {
        out.notices.push(format!("{file} {}：好像对调了，看看各自标的还是不是原来那句话。", crossed.join("；")));
    }
    if !doubtful.is_empty() {
        out.notices.push(format!("{file} {}：和终稿那一段几乎没有一样的字，看看说的还是不是一回事。", doubtful.join("、")));
    }
    found.sort_by_key(|finding| finding.line);
    out.findings.append(&mut found);
}
