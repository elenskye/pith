//! 核对章节里手写的数字：该绑没绑、抄错、张冠李戴。只看字，不调模型、不写文件。
//!
//! 宁可少报。先认出每个数（百分号、百分点、千分位、万和亿、科学计数、±、区间、p 的不等式），再拿它和数据里的指标比：
//!
//! - **对得上**：指标的值换到这个数的单位、舍入到它写出来的位数，数字完全一样。p 值只和 p 格式的指标比，百分数只和百分数比。
//! - **说的是谁**：句子里离它最近的指标名（`label`、`aliases`，长的优先），中间不隔别的数或占位符，最多隔 30 个字；
//!   「5.3% 的失业率」这种名字紧跟在后面的也算。表格里看这一行的行头和这一列的表头；第一列平时是行头，
//!   表头以一个指标名收尾、格子里除了数没有别的字时才算数据（年份、区间、一两位的整数不算，多半是分组）。
//! - **够独特**（没有指标名时才要）：三位以上有效数字；或两位、带小数，并且单位对得上或在 ±、区间、p 里；
//!   整数要三位有效数字（末尾的零不算），或四位以上。年份样子的整数、一位数从不算，只有 `p < 0.001` 恰好对上一个指标时算。
//!
//! 三种结论：
//!
//! - **该绑没绑** `unbound`：对得上句子里说的那个指标；或没说是谁、但够独特又对得上某一个。
//! - **张冠李戴** `swapped`：对得上甲、够独特，而名字和它之间只有「为、是、约、达到」这类字（表格里是另一头没有别的限定），说的是乙。
//! - **抄错** `miscopied`：说的是乙、对不上任何指标、单位说得通，并且下面有一条：
//!   换了相邻两位（三位以上有效数字）或只差一位（四位以上）；
//!   或 p 的不等式和实际的 p 值反着；或名字和它之间只有「为、是」这类字，名字前面没有别的限定（「男性失业率」不算失业率），句子里没有年份，不止一位数。
//!   这句里已经有乙的占位符或对得上的数、这个数是范围的一头，都不报。
//!
//! 占位符填出来的数和稿子那个位置差了数量级的（表头写「亿元」、数据是元），只说对得上，不给照抄的写法。
//!
//! 有 `[@key]` 的句子多半在说别人的数字，只报「该绑没绑」。整个跳过：引用、代码、公式、引用块、网址，图表、公式、章节、页码、
//! 列表的编号，年份和日期，「第 N」，比值、时刻，字母后面的数（`COVID-19`），表注里的星号说明，置信水平和显著性水平，「超过 5%」这类粗略的界。

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::LazyLock;

use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
use regex::{Regex, RegexBuilder};
use serde::Serialize;

use super::cite::CITE;
use super::layout::line_at;
use super::metrics::{Dec, Format, Mark, Masked, Metric, Metrics, escaped, marks};

/// 名字和数之间最多隔几个字
const REACH: usize = 30;
/// 原文片段最多几个字
const EXCERPT: usize = 60;
/// 判断数前面是什么，最多往回看几个字：每个数都从段首扫起，长段落会慢成平方级
const LOOK_BACK: usize = 48;

macro_rules! regex {
    ($name:ident, $text:expr) => {
        pub(in crate::reports) static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}

mod written;

pub(super) use written::{DASHES, FILLED, Line, Minus, begins, chain, ranged, undashed};

/// 核对出来的一处
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Finding {
    pub(crate) kind: &'static str,
    pub(crate) file: String,
    pub(crate) line: usize,
    pub(crate) excerpt: String,
    pub(crate) message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) key: Option<String>,
    /// 这个键现在写出来的样子
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) expect: Option<String>,
    /// 稿子里该写的
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) write: Option<String>,
}

pub(crate) fn kind_name(kind: &str) -> &'static str {
    match kind {
        "placeholder" => "占位符",
        "simulated" => "模拟数据",
        "data" => "数据文件",
        "unbound" => "该绑没绑",
        "miscopied" => "抄错",
        "swapped" => "张冠李戴",
        "outdated" => "旧数据",
        "lost" => "少了",
        "extra" => "多了",
        "cite_added" => "多出的引用",
        "moved" => "数据变过",
        "unaccepted" => "验收后变过",
        "paragraph" => "段落对不上",
        "frozen" => "不该改的改了",
        "unmarked" => "没标出的改了",
        "kept" => "站主要改的",
        "borrowed" => "终稿别处有的",
        _ => "",
    }
}

// ---------- 指标 ----------

struct Entry<'a> {
    metric: &'a Metric,
    /// 单位里的数量级：`%` 是 -2，`万元` 是 4
    scale: i32,
    percent: bool,
    /// 单位去掉数量级剩下的
    unit: String,
}

/// 一份数据和它的指标名，整份报告只备一次
pub(super) struct Names<'a> {
    entries: Vec<Entry<'a>>,
    /// （认名字的式子, 是谁）
    names: Vec<(Regex, usize)>,
}

/// 单位开头的数量级：（数量级, 是百分数, 占几个字节）
pub(super) fn unit_scale(unit: &str) -> (i32, bool, usize) {
    const SCALES: [(&str, i32, bool); 18] = [
        ("%", -2, true), ("‰", -3, false), ("个百分点", -2, true), ("百分点", -2, true),
        ("percentage points", -2, true), ("percentage point", -2, true), ("percent", -2, true), ("pp", -2, true),
        ("万亿", 12, false), ("千亿", 11, false), ("百亿", 10, false), ("千万", 7, false), ("百万", 6, false),
        ("亿", 8, false), ("万", 4, false), ("billion", 9, false), ("million", 6, false), ("thousand", 3, false),
    ];
    for (word, scale, percent) in SCALES {
        if let Some(rest) = unit.strip_prefix(word)
            && (!word.is_ascii() || word == "%" || !rest.starts_with(|c: char| c.is_ascii_alphanumeric()))
        {
            return (scale, percent, word.len());
        }
    }
    // 「3 千」是数量级，「3 千克」是单位
    if let Some(rest) = unit.strip_prefix('千')
        && !rest.starts_with(['克', '米', '瓦', '卡', '赫', '伏', '字', '帕', '焦'])
    {
        return (3, false, '千'.len_utf8());
    }
    (0, false, 0)
}

impl<'a> Names<'a> {
    pub(super) fn new(metrics: &'a Metrics) -> Self {
        let mut entries = Vec::new();
        let mut names = Vec::new();
        for metric in metrics.values() {
            let mut unit = String::new();
            normalize(&metric.unit, |c, _| unit.push(c));
            let unit = unit.trim();
            let (scale, percent, len) = unit_scale(unit);
            let percent = percent || metric.format == Format::Percent;
            for name in std::iter::once(&metric.label).chain(&metric.aliases) {
                if let Some(regex) = name_regex(name) {
                    names.push((regex, entries.len()));
                }
            }
            entries.push(Entry { metric, scale, percent, unit: unit[len..].trim().to_string() });
        }
        Self { entries, names }
    }

    /// 开头是认得的单位：数量级，或哪个指标的单位
    fn unit_starts(&self, text: &str) -> bool {
        unit_scale(text).2 > 0 || self.entries.iter().any(|e| {
            !e.unit.is_empty() && text.strip_prefix(e.unit.as_str()).is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric()))
        })
    }

    fn metric(&self, id: usize) -> &'a Metric {
        self.entries[id].metric
    }

    /// 一段字里说到的指标：（位置, 是谁），长的名字盖住里面短的，按位置排好
    fn mentions(&self, text: &str) -> Vec<(Range<usize>, BTreeSet<usize>)> {
        let mut hits: Vec<(Range<usize>, usize)> = Vec::new();
        for (regex, id) in &self.names {
            hits.extend(regex.find_iter(text).filter(|m| {
                let letter = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
                !(letter(m.as_str().chars().next()) && letter(text[..m.start()].chars().next_back())
                    || letter(m.as_str().chars().next_back()) && letter(text[m.end()..].chars().next()))
            }).map(|m| (m.range(), *id)));
        }
        hits.sort_by_key(|(range, _)| (std::cmp::Reverse(range.len()), range.start));
        let mut out: Vec<(Range<usize>, BTreeSet<usize>)> = Vec::new();
        for (range, id) in hits {
            match out.iter_mut().find(|(kept, _)| kept.start < range.end && range.start < kept.end) {
                Some((kept, ids)) if *kept == range => {
                    ids.insert(id);
                }
                Some(_) => {}
                None => out.push((range, BTreeSet::from([id]))),
            }
        }
        out.sort_by_key(|(range, _)| range.start);
        out
    }

    /// 这个数对得上的指标
    fn agreeing(&self, n: &Number) -> BTreeSet<usize> {
        (0..self.entries.len()).filter(|&id| self.agrees(n, &self.entries[id])).collect()
    }

    fn agrees(&self, n: &Number, e: &Entry<'_>) -> bool {
        let is_p = e.metric.format == Format::P;
        if is_p || n.p {
            if !is_p || !n.p {
                return false;
            }
            return match n.op {
                // 舍成零的 p 值写出来是「< 0.001」，写成零就是错的
                '=' if n.value.digits == "0" => false,
                // `2.34e-2`：先挪到同一个指数
                '=' => e.metric.value.shift(-n.scale).round(n.places) == n.value,
                '<' => e.metric.shown(true).strip_prefix('<').and_then(Dec::parse)
                    .is_some_and(|least| least.cmp_abs(&n.value.shift(n.scale)) == Ordering::Equal),
                _ => false,
            };
        }
        if n.percent && (!e.percent || n.points != e.unit_is_points()) || (n.unit_clash(e) && !n.percent) {
            return false;
        }
        let value = e.metric.value.shift(e.scale - n.scale).round(n.places);
        value.digits == n.value.digits && (value.neg == n.value.neg || (value.neg && n.falling))
    }

    /// 写的是同一类数，能拿来说「抄错」
    fn comparable(&self, n: &Number, e: &Entry<'_>) -> bool {
        if e.metric.format == Format::P || n.p {
            return e.metric.format == Format::P && n.p;
        }
        if n.percent || e.percent {
            let points = e.unit_is_points();
            return n.percent && e.percent && n.points == points;
        }
        if e.unit.is_empty() { n.bare } else { n.after.starts_with(&e.unit) || n.after.is_empty() || n.bare && !n.after.starts_with(is_word) }
    }

    /// 抄错的样子：换了相邻两位（三位以上有效数字），或只差一位（四位以上）。
    /// 三位的只差一位不算：上一年、别的组的数常常就差这么一点
    fn near(&self, n: &Number, e: &Entry<'_>) -> bool {
        let shift = if e.metric.format == Format::P { -n.scale } else { e.scale - n.scale };
        let right = e.metric.value.shift(shift).round(n.places).digits;
        let (a, b) = (right.as_bytes(), n.value.digits.as_bytes());
        if a.len() != b.len() || n.sig < 3 {
            return false;
        }
        let off: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        match off[..] {
            [_] => n.sig >= 4,
            [i, j] => j == i + 1 && a[i] == b[j] && a[j] == b[i],
            _ => false,
        }
    }

    /// 没有指标名也敢说对得上
    fn distinctive(&self, n: &Number, e: &Entry<'_>) -> bool {
        if n.year {
            return false;
        }
        // `p < 0.001` 有效数字只有一位，对得上就算（只有一个指标是它才报，见 `judge`）
        if n.op == '<' {
            return true;
        }
        if n.places == 0 && !n.sci {
            let bare = n.value.digits.trim_end_matches('0').len();
            return bare >= 3 || (n.scale == 0 && n.value.digits.len() >= 4);
        }
        n.sig >= 3 || (n.sig == 2 && (n.percent || n.stat || n.p || (!e.unit.is_empty() && n.after.starts_with(&e.unit))))
    }
}

impl Entry<'_> {
    fn unit_is_points(&self) -> bool {
        is_points(self.metric.unit.trim())
    }
}

/// 单位说的是百分点，不是百分数
fn is_points(unit: &str) -> bool {
    unit.contains("百分点") || unit.contains("point") || unit == "pp"
}

/// 名字认不认大小写、两边留不留空格都不较真；太短的不认
fn name_regex(name: &str) -> Option<Regex> {
    let mut plain = String::new();
    normalize(name, |c, _| plain.push(c));
    let chars: Vec<char> = plain.trim().chars().collect();
    if chars.is_empty() || (chars.len() == 1 && !chars[0].is_ascii_alphabetic()) {
        return None;
    }
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_whitespace() {
            out.push_str(r"\s*");
            continue;
        }
        if i > 0 && !chars[i - 1].is_whitespace() && (!c.is_ascii() || !chars[i - 1].is_ascii()) {
            out.push_str(r"\s?");
        }
        out.push_str(&regex::escape(&c.to_string()));
    }
    RegexBuilder::new(&out).case_insensitive(chars.len() >= 3).build().ok()
}

// ---------- 一段字 ----------

/// 全角的数字和符号换成半角，别的照旧。逗号不换：全角逗号是断句，不是千分位
pub(super) fn normalize(text: &str, mut put: impl FnMut(char, usize)) {
    for (at, c) in text.char_indices() {
        put(match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            '％' => '%',
            '．' => '.',
            '＋' => '+',
            // 不断行的连字符、Word 里插的短横
            '－' | '−' | '‐' | '‑' | '‒' | '﹣' => '-',
            '＜' => '<',
            '＞' => '>',
            '＝' => '=',
            '\u{a0}' | '\u{3000}' | '\u{2009}' | '\u{202f}' | '\n' | '\r' | '\t' => ' ',
            c => c,
        }, at);
    }
}

/// 一段、一个标题、一格：看得见的字，每个字节对着原文里的位置
#[derive(Clone, Default)]
pub(super) struct Seg {
    pub(super) text: String,
    at: Vec<usize>,
    heading: bool,
    /// 表格的一格、列表的一条
    pub(super) open: bool,
}

/// 代码、公式、脚注号占的位置
pub(super) const OPAQUE: char = '\u{fffc}';

impl Seg {
    pub(super) fn push(&mut self, c: char, at: usize) {
        self.text.push(c);
        self.at.resize(self.text.len(), at);
    }

    /// 解析出来的一段字原样接上；转义的字（`&amp;`）和原文不一样长，整个指到它开头
    pub(super) fn text_at(&mut self, text: &str, span: &Range<usize>, md: &str) {
        let same = md.get(span.clone()) == Some(text);
        text.char_indices().for_each(|(at, c)| self.push(c, if same { span.start + at } else { span.start }));
    }

    pub(super) fn source(&self, at: usize) -> usize {
        self.at.get(at).or(self.at.last()).copied().unwrap_or(0)
    }

    /// 原文里的这一段是这里的哪几个字节
    pub(super) fn within(&self, source: Range<usize>) -> Range<usize> {
        self.at.partition_point(|&at| at < source.start)..self.at.partition_point(|&at| at < source.end)
    }
}

struct Table {
    /// 第一行是表头
    rows: Vec<Vec<Seg>>,
}

enum Part {
    Text(Seg),
    Table(Table),
}

fn parts(md: &str, events: &[(Event<'_>, Range<usize>)]) -> Vec<Part> {
    let mut out = Vec::new();
    let mut seg = Seg::default();
    let mut table: Option<Table> = None;
    let (mut quote, mut list, mut skip) = (0, 0, false);
    fn flush(seg: &mut Seg, out: &mut Vec<Part>) {
        let done = std::mem::take(seg);
        if !done.text.trim().is_empty() {
            out.push(Part::Text(done));
        }
    }
    for (event, span) in events {
        match event {
            Event::Start(Tag::BlockQuote(_)) => {
                flush(&mut seg, &mut out);
                quote += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                seg = Seg::default();
                quote -= 1;
            }
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock) => {
                flush(&mut seg, &mut out);
                skip = true;
            }
            Event::End(TagEnd::CodeBlock | TagEnd::HtmlBlock) => skip = false,
            // `<https://…>`：显示的字就是地址
            Event::Start(Tag::Link { link_type: LinkType::Autolink | LinkType::Email, .. }) if quote == 0 && !skip => {
                seg.push(OPAQUE, span.start);
                skip = true;
            }
            Event::End(TagEnd::Link) if skip => skip = false,
            _ if quote > 0 || skip => {}
            Event::Start(Tag::Table(_)) => {
                flush(&mut seg, &mut out);
                table = Some(Table { rows: Vec::new() });
            }
            Event::End(TagEnd::Table) => out.extend(table.take().map(Part::Table)),
            Event::Start(Tag::TableHead | Tag::TableRow) => if let Some(table) = &mut table {
                table.rows.push(Vec::new());
            },
            Event::End(TagEnd::TableCell) => if let Some(row) = table.as_mut().and_then(|t| t.rows.last_mut()) {
                row.push(std::mem::take(&mut seg));
            },
            Event::Start(Tag::Heading { .. }) => {
                flush(&mut seg, &mut out);
                seg.heading = true;
            }
            Event::Start(tag @ (Tag::Paragraph | Tag::Item | Tag::List(_) | Tag::FootnoteDefinition(_))) => {
                flush(&mut seg, &mut out);
                list += usize::from(matches!(tag, Tag::Item));
            }
            Event::End(tag @ (TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_) | TagEnd::FootnoteDefinition)) => {
                flush(&mut seg, &mut out);
                list -= usize::from(matches!(tag, TagEnd::Item));
            }
            Event::Text(text) => {
                seg.open = list > 0 || table.is_some();
                // 转义的字（`&amp;`）和原文不一样长，整个指到它开头
                let same = md.get(span.clone()) == Some(text.as_ref());
                normalize(text, |c, at| seg.push(c, if same { span.start + at } else { span.start }));
            }
            Event::SoftBreak | Event::HardBreak => seg.push(' ', span.start),
            // `$p$ = 0.03` 里的字母是记号，留着认；别的公式整个跳过
            Event::InlineMath(tex) if tex.len() <= 3 && tex.bytes().all(|b| b.is_ascii_alphabetic()) => {
                tex.chars().for_each(|c| seg.push(c, span.start));
            }
            Event::Code(_) | Event::InlineMath(_) | Event::DisplayMath(_) | Event::InlineHtml(_) | Event::FootnoteReference(_) => {
                seg.push(OPAQUE, span.start);
            }
            _ => {}
        }
    }
    flush(&mut seg, &mut out);
    out
}

// ---------- 认数 ----------

struct Number {
    range: Range<usize>,
    /// 照写出来的数字，不含数量级
    value: Dec,
    /// 写了几位小数
    places: usize,
    /// 有效数字
    sig: usize,
    /// 数量级（`%` 是 -2、`万` 是 4，含科学计数的指数）
    scale: i32,
    sci: bool,
    percent: bool,
    points: bool,
    /// 数量级是自己写的（「12.86 亿」「5.34%」）
    own: bool,
    /// 表头写的数量级（不含科学计数的指数）
    header: Option<i32>,
    p: bool,
    /// p 的比较号：`=`、`<`、`>`（`≤`、`≥` 也归进来，`strict` 是假）
    op: char,
    strict: bool,
    /// 像年份的整数
    year: bool,
    /// 在 ± 后面或置信区间里
    stat: bool,
    /// 「3.2–4.5」的一头
    ranged: bool,
    /// 后面没有跟着量词、单位
    bare: bool,
    /// 前面说的是下降，正数可以对负值
    falling: bool,
    /// 后面紧跟着的几十个字（去掉空格）
    after: String,
}

impl Number {
    fn unit_clash(&self, e: &Entry<'_>) -> bool {
        let latin = self.after.starts_with(|c: char| c.is_ascii_alphabetic());
        !self.bare && (latin || !e.unit.is_empty()) && !(!e.unit.is_empty() && self.after.starts_with(&e.unit))
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

/// 末尾的几个字
fn tail(text: &str) -> &str {
    text.char_indices().rev().nth(LOOK_BACK - 1).map_or(text, |(at, _)| &text[at..])
}

regex!(RANGE_SEP, r"^\s*(?:-|–|—|~|～|至|到|to)\s*(?:[+\-–负]\s*)?$");
regex!(LIST_SEP, r"^\s*(?:、|,|，|和|与|及|以及|至|到|and|&|-|–|—|~)\s*$");
regex!(LABEL_BEFORE, r"(?i)(?:(?:^|[^代发])表|图|式|方程|附录|模型|假设|命题|定理|引理|注|第|§|#|编号|\b(?:No|Figs?|Eqs?|Sec|Ch|Vol|pp?)\.|\b(?:Figures?|Tables?|Equations?|Sections?|Chapters?|Appendix|Models?|Hypothes[ie]s|Panel|Column|Step|Page|Part))\s*[（(]?\s*$");
regex!(PLACE_AFTER, r"^\s*(?:章|节|小节|页|条|款)");
regex!(DATE_AFTER, r"^\s*(?:年|月|日|号|时|点|期|版|卷|届|世纪|周年)");
regex!(LEVEL_AFTER, r"(?i)^\s*(?:的)?\s*(?:置信|显著|水平|分位|CI\b|confidence|significan|level|percentile)");
regex!(ROUGH_BEFORE, r"(?i)(?:超过|不足|低于|高于|至少|至多|不到|接近|多于|少于|大于|小于|将近|<|>|≤|≥|\b(?:over|under|below|above|than|least|most|nearly)|[<>]=)\s*$");
regex!(ROUGH_AFTER, r"^\s*(?:以上|以下|以内|多|余|左右)");
regex!(P_BEFORE, r"(?i)(?:^|[^a-z])p\s*(?:值|[- ]?values?)?\s*(?:均|都)?\s*(为|是|等于|=|<=|>=|<|>|≤|≥|小于|低于|大于|高于|is|was|of)?\s*$");
regex!(FALL, r"降|减|跌|缩|少|低|负|(?i:\b(?:fell|drop|decreas|declin|lower|reduc|less))");
regex!(HEADING_NUMBER, r"^\s*(?:\d+(?:[.\-]\d+)*[.、．)）]?|[（(]\d+[)）])(?:\s|$|[^\d%.])");
regex!(ITEM_NUMBER, r"^\s*(?:[（(]\d{1,2}[)）]|\d{1,2}[)）、]|\d{1,2}\.\s)");
// 网址、DOI、邮箱；`[12]`、`[1-3]` 这类手写的引用号；`（1）`；日期、时刻、比值
regex!(SKIP, r"(?x)
    (?:https?://|www\.|doi:)[^\s，。；（）]+ | \b10\.\d{4,9}/[^\s，。；]+ | [\w.+-]+@[\w-]+\.[\w.]+
    | \[\s*\d{1,3}(?:\s*[-–—~,，、]\s*\d{1,3})*\s*\] | [（(]\s*\d{1,2}\s*[)）]
    | \b(?:1[5-9]|20)\d{2}[-/.](?:0?[1-9]|1[0-2])(?:[-/.]\d{1,2})?\b
    | \d+(?:\.\d+)?\s?[:/：]\s?\d+(?:\.\d+)?(?:\s?[:/：]\s?\d+)*");
regex!(INTERVAL, r"[\[（(]\s*[+-]?[\d.]+%?\s*[,，~–—]\s*[+-]?[\d.]+%?\s*[\])）]");

/// 表头末尾括号里、斜线后面的单位；没有是空的
fn header_unit(header: &str) -> &str {
    let inside = header.rsplit(['（', '(', '/']).next().filter(|s| s.len() < header.len()).unwrap_or("");
    inside.trim_start_matches("单位：").trim_start_matches("单位:").trim_end_matches(['）', ')']).trim()
}

/// 表头里写的数量级（「失业率（%）」「金额（万元）」）
fn header_scale(header: &str) -> Option<(i32, bool)> {
    if header.contains('%') || header.contains("百分点") {
        return Some((-2, true));
    }
    let (scale, percent, len) = unit_scale(header_unit(header));
    (len > 0).then_some((scale, percent))
}

/// 数前面的比较号：（`<`、`>`、`=`，是不是严格的）
fn bound(before: &str) -> (char, bool) {
    let before = before.trim_end();
    let op = if before.ends_with(['<', '≤']) || before.ends_with("<=") || matches!(before, "小于" | "低于") {
        '<'
    } else if before.ends_with(['>', '≥']) || before.ends_with(">=") || matches!(before, "大于" | "高于") {
        '>'
    } else {
        '='
    };
    (op, op == '=' || !before.ends_with(['≤', '≥', '=']))
}

/// 一段里要核对的数。`md` 是原文；`blocked`：引用、占位符、说到的指标名占的位置
fn numbers(names: &Names<'_>, md: &str, seg: &Seg, blocked: &[Range<usize>], header: Option<(i32, bool)>, header_points: bool, header_p: bool) -> Vec<Number> {
    let text = seg.text.as_str();
    let mut skips: Vec<Range<usize>> = SKIP.find_iter(text).map(|m| m.range()).collect();
    skips.extend(blocked.iter().cloned());
    let intervals: Vec<Range<usize>> = INTERVAL.find_iter(text).map(|m| m.range()).collect();
    let lead = if seg.heading { &HEADING_NUMBER } else { &ITEM_NUMBER };
    // 开头的编号后面还有字才算编号：整格就一个数的不是
    let lead = lead.find(text).filter(|m| m.end() < text.len()).map_or(0, |m| m.end());
    let math = |at: usize| md[seg.source(at)..].starts_with('−');
    let line = Line { text, open: seg.open, math: &math, unit: &|next| names.unit_starts(next) };
    let mut out: Vec<Number> = Vec::new();
    // 上一个数是不是编号（「表 3.1、3.2」后面那个也是）
    let mut labelled: Option<usize> = None;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let c = rest.chars().next().unwrap_or(' ');
        let before = &text[..at];
        let previous = before.chars().next_back();
        if !begins(text, at) {
            at += c.len_utf8();
            continue;
        }
        if let Some(end) = chain(text, at) {
            labelled = Some(end);
            at = end;
            continue;
        }
        let start = at;
        let written::Written { mantissa, grouped, exponent, sci, minus, start: from, end, mut scale, mut percent, mut points, own } = line.read(at);
        at = end;
        let Some(mut value) = Dec::parse(&mantissa) else { continue };
        let places = mantissa.split_once('.').map_or(0, |(_, frac)| frac.len());
        let whole = places == 0 && !sci;

        let after = &text[end..];
        let glued = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        // `COVID-19`、`R2`、`GPT-4.1`
        let in_word = glued(previous) || (matches!(previous, Some('-' | '–' | '.')) && glued(before.trim_end_matches(['-', '–', '.']).chars().next_back()));
        let label = !percent && LABEL_BEFORE.is_match(tail(before));
        let chained = labelled.is_some_and(|last| LIST_SEP.is_match(&text[last..start])) && !percent && !own;
        if label || chained {
            labelled = Some(end);
            continue;
        }
        labelled = None;
        let year = whole && !own && !grouped && value.digits.len() == 4 && ("1500".."2100").contains(&value.digits.as_str());
        if in_word || start < lead || skips.iter().any(|s| s.start < end && start < s.end)
            || (!own && !percent && PLACE_AFTER.is_match(after))
            || (whole && !own && DATE_AFTER.is_match(after))
            // 「2019—2023 年」的前一个
            || (year && RANGE_YEAR.is_match(after))
            || LEVEL_AFTER.is_match(after)
        {
            continue;
        }
        value.neg = matches!(minus, Minus::Yes | Minus::Likely) && value.digits != "0";
        let sig = value.digits.trim_start_matches('0').len();
        let mut p = false;
        let (mut op, mut strict) = ('=', true);
        let near = tail(before);
        if let Some(m) = P_BEFORE.captures(near).filter(|_| !percent) {
            p = true;
            (op, strict) = bound(m.get(1).map_or("", |m| m.as_str()));
            // 表注里的星号说明：`*** p < 0.001`
            let mark = &near[..m.get(0).map_or(0, |m| m.start())];
            if op == '<' && (m[0].starts_with('*') || mark.trim_end().ends_with('*')) {
                continue;
            }
        } else if header_p && out.is_empty() {
            p = true;
            (op, strict) = bound(before);
        }
        if !p && sig < 3 && (ROUGH_BEFORE.is_match(tail(before)) || ROUGH_AFTER.is_match(after)) {
            continue;
        }
        let mut from_header = None;
        if !own && !percent && !p && let Some((s, pc)) = header {
            (scale, percent, from_header) = (s, pc, Some(s));
            points = header_points;
        }
        let after = after.trim_start();
        // 只留一小段：每个数都存到段尾，长段落会占平方级的内存
        let after = after.char_indices().nth(LOOK_BACK).map_or(after, |(at, _)| &after[..at]);
        const LOOSE: [&str; 14] = ["左右", "的", "和", "与", "且", "而", "到", "至", "上", "以", "并", "，", "。", "、"];
        let bare = !after.starts_with(is_word) || LOOSE.iter().any(|w| after.starts_with(w))
            || (after.starts_with(|c: char| c.is_ascii_alphabetic()) && text[end..].starts_with(' '));
        let stat = before.trim_end().ends_with('±') || after.starts_with('±') || intervals.iter().any(|r| r.start <= start && end <= r.end);
        let mut ranged = false;
        if let Some(last) = out.last_mut()
            && let between = &text[last.range.end..start]
            && (RANGE_SEP.is_match(between) || between.trim() == "±")
        {
            if between.trim() != "±" {
                (ranged, last.ranged) = (true, true);
            }
            // 「3.2–4.5%」「5.34 ± 0.12%」：前一个跟着后一个的单位，自己的指数留着
            if own && !last.own && last.header.is_none() && !last.p && !last.percent {
                last.scale += scale;
                (last.percent, last.points) = (percent, points);
                (last.after, last.bare) = (after.into(), bare);
            }
        }
        let clause = before.rfind(['，', '。', '；', ',', ';']).map_or(before, |i| &before[i..]);
        let falling = FALL.is_match(clause);
        out.push(Number {
            range: from..end, value, places, sig, scale: scale + exponent, sci, percent, points, own, header: from_header, p, op, strict,
            year, stat, ranged, bare, falling, after: after.into(),
        });
    }
    out
}

regex!(RANGE_YEAR, r"^\s*(?:-|–|—|~|～|至|到)+\s*(?:1[5-9]|20)\d{2}(?:\D|$)");

// ---------- 判断 ----------

regex!(SIMPLE_GAP, r"(?i)^(?:\s|:|：|=|（[^（）\d]*）|\([^()\d]*\)|的?(?:值|数值|估计值|取值|均值|点估计)|为|是|约|大约|大概|大致|仅|只有|在|也|就|则|共|共计|合计|达到|达|高达|等于|分别|依次|\d{4}\s*年|年|a|an|the|is|was|were|are|of|at|about|around|approximately|roughly|only|equals?|stood|reached|estimated|to|be)*$");
regex!(CLEAN, r"(?i)(?:^|[，,。；;：:、（(“「]|\d\s*年|当年|同年|今年|其|其中|样本中|该|此|本文|总体|整体|全体|全样本|全市|全省|样本|可见|表明|显示|发现|因此|所以|即|而|但|且|则|和|与|\b(?:the|our|overall|that|and|an?))\s*$");
regex!(IN_ORDER, r"(?i)分别|依次|respectively");

/// 一个数说的是哪个指标
struct Said {
    ids: BTreeSet<usize>,
    /// 名字和数之间没有别的意思
    simple: bool,
    /// 名字前面没有别的限定（「男性失业率」说的不是失业率）
    clean: bool,
}

impl Said {
    /// `p < 0.05` 说的确实是这个指标，能和它的 p 值比。`cited`：句子里有引用；`dated`：有年份
    fn bounds(&self, cited: bool, dated: bool) -> bool {
        !cited && !dated && self.simple && self.clean && self.ids.len() == 1
    }
}

/// 表格里读过一遍的一格
struct Cell {
    numbers: Vec<Number>,
    /// 写了数或占位符
    filled: bool,
    /// 已经写对了的指标
    settled: BTreeSet<usize>,
    cited: bool,
    /// 不是行头，照表头核对
    data: bool,
}

/// 一行或一列里填了几格、每个指标写对了几格
#[derive(Clone, Default)]
struct Tally {
    filled: usize,
    settled: BTreeMap<usize, usize>,
}

impl Tally {
    fn add(&mut self, cell: &Cell) {
        self.filled += usize::from(cell.filled);
        for &id in &cell.settled {
            *self.settled.entry(id).or_default() += 1;
        }
    }

    /// 除了这一格，别的格子里填了几格
    fn others(&self, cell: &Cell) -> usize {
        self.filled - usize::from(cell.filled)
    }

    /// 除了这一格，别的格子里写对过它
    fn settled_elsewhere(&self, id: usize, cell: &Cell) -> bool {
        self.settled.get(&id).copied().unwrap_or(0) > usize::from(cell.settled.contains(&id))
    }
}

/// 手写的数字核了多少。年份和跳过不查的（编号、日期、代码……）不算
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Cover {
    pub(super) written: usize,
    /// 和某个指标比出了结果的：有结论的，和写着 `p < 0.05`、实际的 p 值也说得通的。总在 `written` 里
    pub(super) compared: usize,
}

impl std::ops::AddAssign for Cover {
    fn add_assign(&mut self, other: Self) {
        self.written += other.written;
        self.compared += other.compared;
    }
}

struct Checker<'a, 'b> {
    names: &'a Names<'a>,
    md: &'b Masked<'b>,
    file: &'b str,
    out: Vec<(usize, Finding)>,
    cover: Cover,
}

/// 一章里要核对的数字，按出现的先后，和核了多少。没有数据的拿空的 `names` 来，只数有几个
pub(super) fn check(md: &Masked<'_>, events: &[(Event<'_>, Range<usize>)], file: &str, names: &Names<'_>) -> (Vec<Finding>, Cover) {
    let mut checker = Checker { names, md, file, out: Vec::new(), cover: Cover::default() };
    for part in parts(&md.text, events) {
        match part {
            Part::Text(seg) => checker.text(&seg),
            Part::Table(table) => checker.table(&table),
        }
    }
    checker.out.sort_by_key(|(at, _)| *at);
    (checker.out.into_iter().map(|(_, finding)| finding).collect(), checker.cover)
}

fn sentences(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        let stop = matches!(c, '。' | '！' | '？' | '!' | '?' | '；' | ';')
            || (c == '.' && text[end..].starts_with(' ') && !ABBREVIATION.is_match(&text[..at]));
        if stop {
            out.push(start..end);
            start = end;
        }
    }
    out.push(start..text.len());
    out
}

/// 一行原文，太长的截掉
pub(super) fn clip(text: &str) -> String {
    clip_at(text, 0)
}

/// 截出 `at` 前后的一段
fn clip_at(text: &str, at: usize) -> String {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    if chars.len() <= EXCERPT {
        return text.trim().replace(['\n', '\r'], " ");
    }
    let first = chars.iter().position(|(i, _)| *i >= at).unwrap_or(0);
    let from = first.saturating_sub(EXCERPT / 2).min(chars.len() - EXCERPT);
    let slice: String = chars[from..from + EXCERPT].iter().map(|(_, c)| *c).collect();
    format!("{}{}{}", if from > 0 { "…" } else { "" }, slice.trim().replace(['\n', '\r'], " "), if from + EXCERPT < chars.len() { "…" } else { "" })
}

impl Checker<'_, '_> {
    /// 这段字里挡着的：引用、占位符
    fn blocked(&self, seg: &Seg) -> (Vec<Range<usize>>, Vec<Mark>) {
        // 转义的方括号不是引用
        let cites = CITE.find_iter(&seg.text).map(|m| m.range()).filter(|cite| !escaped(&self.md.text, seg.source(cite.start)));
        (cites.collect(), marks(&seg.text, self.md))
    }

    /// 一段字（不空）在原文里的位置
    fn span(&self, seg: &Seg, range: Range<usize>) -> Range<usize> {
        let last = seg.source(range.end - 1);
        seg.source(range.start)..last + self.md.raw(last..self.md.text.len()).chars().next().map_or(0, char::len_utf8)
    }

    fn text(&mut self, seg: &Seg) {
        let text = seg.text.as_str();
        let (cites, marks) = self.blocked(seg);
        let mut blocked = cites.clone();
        blocked.extend(marks.iter().map(|(range, _)| range.clone()));
        let mentions: Vec<_> = self.names.mentions(text).into_iter()
            .filter(|(range, _)| !blocked.iter().any(|b| b.start < range.end && range.start < b.end)).collect();
        blocked.extend(mentions.iter().map(|(range, _)| range.clone()));
        let numbers = numbers(self.names, &self.md.text, seg, &blocked, None, false, false);
        for sentence in sentences(text) {
            let within = |range: &Range<usize>| sentence.start <= range.start && range.start < sentence.end;
            let here: Vec<&Number> = numbers.iter().filter(|n| within(&n.range)).collect();
            if here.is_empty() {
                continue;
            }
            let said: Vec<_> = mentions.iter().filter(|(range, _)| within(range)).collect();
            let filled: Vec<_> = marks.iter().filter(|(range, _)| within(range)).collect();
            let cited = cites.iter().any(within);
            let dated = YEAR.is_match(&text[sentence.clone()]);
            let in_order = IN_ORDER.is_match(&text[sentence.clone()]);
            let named: BTreeSet<usize> = said.iter().flat_map(|(_, ids)| ids).copied().collect();
            let subjects: Vec<Option<Said>> = here.iter().enumerate().map(|(i, n)| if in_order && said.len() > 1 {
                // 「甲和乙分别为 1 和 2」：几个名字对几个数，照顺序
                (said.len() == here.len() && filled.is_empty() && said.iter().all(|(m, _)| m.end <= here[0].range.start))
                    .then(|| Said { ids: said[i].1.clone(), simple: true, clean: true })
            } else {
                // 一个名字「分别为」几个数：说的是几个组
                subject(text, sentence.start, n, &said, &here, &filled).map(|s| Said { clean: s.clean && !in_order, ..s })
            }).collect();
            // 这句里已经写对了的指标：说的就是它，或没说是谁
            let mut settled: BTreeSet<usize> = here.iter().zip(&subjects).flat_map(|(n, subject)| {
                self.names.agreeing(n).into_iter().filter(|id| subject.as_ref().is_none_or(|s| s.ids.contains(id))).collect::<Vec<_>>()
            }).collect();
            settled.extend((0..self.names.entries.len()).filter(|&id| filled.iter().any(|(_, key)| *key == self.names.metric(id).key)));
            // 「*** p < 0.001，** p < 0.01」：显著性的说明
            let legend = here.iter().filter(|n| n.op == '<').count() > 1;
            for (n, subject) in here.iter().zip(&subjects) {
                let named_p = subject.as_ref().is_some_and(|s| s.ids.iter().any(|&id| self.names.metric(id).format == Format::P));
                if legend && n.op == '<' && !named_p {
                    continue;
                }
                let excerpt = || {
                    let range = self.span(seg, sentence.clone());
                    clip_at(self.md.raw(range.clone()), seg.source(n.range.start) - range.start)
                };
                let verdict = self.judge(n, subject.as_ref(), &named, &settled, cited, dated, true);
                let found = verdict.map(|v| self.finding(v, n, seg, excerpt()));
                self.count(n, subject.as_ref(), cited, dated, found.is_some());
                self.out.extend(found);
            }
        }
    }

    fn table(&mut self, table: &Table) {
        let empty = Seg::default();
        let wide = table.rows.iter().map(Vec::len).max().unwrap_or(0) > 1;
        let top = |c: usize| table.rows[0].get(c).unwrap_or(&empty);
        // 每格先读一遍：核对一格要看同行同列别的格子。第一列没有行头，它是数据的那一行也没有
        let mut grid: Vec<Vec<Cell>> = Vec::new();
        let mut sides: Vec<&Seg> = Vec::new();
        for (r, row) in table.rows.iter().enumerate() {
            let first = row.first().filter(|_| r > 0).map(|seg| {
                let cell = self.read(seg, &empty, top(0));
                let data = !wide || self.is_data(&cell, seg, top(0));
                Cell { data, ..cell }
            });
            let side = if first.as_ref().is_some_and(|cell| !cell.data) { &row[0] } else { &empty };
            grid.push(first.into_iter().chain(row.iter().enumerate().skip(1).filter(|_| r > 0).map(|(c, seg)| self.read(seg, side, top(c)))).collect());
            sides.push(side);
        }
        // 行头不算进它那一行；第一列里的行头也不算进那一列，写了占位符的算
        let rows: Vec<Tally> = grid.iter().map(|row| {
            let mut tally = Tally::default();
            row.iter().skip(1).for_each(|cell| tally.add(cell));
            tally
        }).collect();
        let mut columns = vec![Tally::default(); table.rows.iter().map(Vec::len).max().unwrap_or(0)];
        for (c, cell) in grid.iter().flat_map(|row| row.iter().enumerate()).filter(|(_, cell)| cell.data || (cell.filled && cell.numbers.is_empty())) {
            columns[c].add(cell);
        }
        for (r, row) in table.rows.iter().enumerate() {
            for (c, seg) in row.iter().enumerate() {
                match grid[r].get(c).filter(|cell| cell.data && self.names.mentions(&seg.text).is_empty()) {
                    Some(cell) => self.cell(cell, (&rows[r], &columns[c]), seg, sides[r], top(c)),
                    None => self.text(seg),
                }
            }
        }
    }

    /// 第一列的一格是数据，不是行头：表头以一个指标名收尾，格子里除了数没有别的字，数也像一个结果
    fn is_data(&self, cell: &Cell, seg: &Seg, top: &Seg) -> bool {
        let top = top.text.trim();
        let named = self.names.mentions(top).last().is_some_and(|(m, _)| {
            let rest = top[m.end..].trim_start();
            rest.is_empty() || rest.starts_with(['（', '(', '[', '/'])
        });
        let only = seg.text.char_indices().all(|(at, c)| !c.is_alphabetic() || cell.numbers.iter().any(|n| n.range.contains(&at)));
        named && only && cell.numbers.first().is_some_and(|n| {
            !n.year && !n.ranged && (n.places > 0 || n.value.digits.trim_end_matches('0').len() >= 3)
        })
    }

    fn read(&self, seg: &Seg, side: &Seg, top: &Seg) -> Cell {
        let (side, top) = (side.text.trim(), top.text.trim());
        let (cites, marks) = self.blocked(seg);
        let blocked: Vec<_> = cites.iter().cloned().chain(marks.iter().map(|(r, _)| r.clone())).collect();
        let header_p = P_HEADER.is_match(top) || P_HEADER.is_match(side);
        let (scale, unit) = header_scale(top).map(|s| (Some(s), top)).unwrap_or_else(|| (header_scale(side), side));
        let numbers = numbers(self.names, &self.md.text, seg, &blocked, scale, is_points(header_unit(unit)) || unit.contains("百分点"), header_p);
        let mut settled = numbers.first().map(|n| self.names.agreeing(n)).unwrap_or_default();
        settled.extend((0..self.names.entries.len()).filter(|&id| marks.iter().any(|(_, key)| *key == self.names.metric(id).key)));
        Cell { filled: !numbers.is_empty() || !marks.is_empty(), settled, cited: !cites.is_empty(), numbers, data: true }
    }

    /// 核对一格。`row`、`column`：它那一行、那一列的合计
    fn cell(&mut self, read: &Cell, (row, column): (&Tally, &Tally), cell: &Seg, side: &Seg, top: &Seg) {
        let (side, top) = (side.text.trim(), top.text.trim());
        let numbers = &read.numbers;
        if numbers.is_empty() {
            return;
        }
        let cited = read.cited || CITE.is_match(side) || CITE.is_match(top);
        let ids = |text: &str| -> BTreeSet<usize> { self.names.mentions(text).into_iter().flat_map(|(_, ids)| ids).collect() };
        let (by_side, by_top) = (ids(side), ids(top));
        // 「教育年限」那一行、「标准误」那一列，合起来是「教育年限的标准误」
        let (s, t) = (HEADER_UNIT.replace_all(side, ""), HEADER_UNIT.replace_all(top, ""));
        let mut joint: BTreeSet<usize> = BTreeSet::new();
        if !s.is_empty() && !t.is_empty() {
            for (a, b) in [(&s, &t), (&t, &s)] {
                for joiner in ["", "的"] {
                    let whole = format!("{a}{joiner}{b}");
                    let edge = a.len();
                    joint.extend(self.names.mentions(&whole).into_iter().filter(|(m, _)| m.start < edge && edge < m.end).flat_map(|(_, ids)| ids));
                }
            }
        }
        let plain = |text: &str| PLAIN_HEADER.is_match(text.trim());
        let both: BTreeSet<usize> = by_side.intersection(&by_top).copied().collect();
        let (ids, simple) = if !joint.is_empty() {
            (joint, true)
        } else if !both.is_empty() {
            (both, true)
        } else if by_side.is_empty() {
            (by_top.clone(), plain(&s))
        } else if by_top.is_empty() {
            (by_side.clone(), plain(&t))
        } else {
            (by_side.union(&by_top).copied().collect(), false)
        };
        // 同一行（名字在行头）或同一列（名字在表头）里别的格子已经写对了的指标，和那里一共几个数
        let around: Vec<&Tally> = [(row, &by_side), (column, &by_top)].into_iter().filter(|(_, by)| !by.is_empty()).map(|(tally, _)| tally).collect();
        let rivals: usize = around.iter().map(|tally| tally.others(read)).sum();
        let settled: BTreeSet<usize> = ids.iter().copied().filter(|&id| around.iter().any(|tally| tally.settled_elsewhere(id, read))).collect();
        let named = ids.clone();
        let mut found = Vec::new();
        for (i, n) in numbers.iter().enumerate() {
            // 一格里第二个数（括号里的标准误）说的不是表头那个
            let subject = (i == 0 && !ids.is_empty()).then(|| Said { ids: ids.clone(), simple: simple && (rivals == 0 || !self.names.agreeing(n).is_empty()), clean: true });
            // 另一头还有限定、又是同一组的指标（系数和标准误）：不说张冠李戴
            let kin = !simple && self.names.agreeing(n).iter().any(|&a| ids.iter().any(|&b| parent(&self.names.metric(a).key) == parent(&self.names.metric(b).key)));
            let verdict = self.judge(n, subject.as_ref(), &named, &settled, cited, false, kin);
            self.count(n, subject.as_ref(), cited, false, verdict.is_some());
            if let Some(verdict) = verdict {
                let raw = self.md.raw(self.span(cell, 0..cell.text.len())).trim();
                let place: Vec<&str> = [side, top].into_iter().filter(|s| !s.is_empty()).collect();
                found.push(self.finding(verdict, n, cell, clip(&format!("{}：{raw}", place.join(" · ")))));
            }
        }
        self.out.extend(found);
    }

    fn count(&mut self, n: &Number, said: Option<&Said>, cited: bool, dated: bool, judged: bool) {
        // 「p < 0.05」和那个指标的 p 值说得通：比过了，只是没什么要说。反着会报的才算比过
        let holds = || n.p && n.op != '=' && !n.year && said.is_some_and(|said| said.bounds(cited, dated) && said.ids.iter().all(|&id| {
            let metric = self.names.metric(id);
            let order = metric.value.cmp_abs(&n.value.shift(n.scale));
            metric.format == Format::P && (order == if n.op == '<' { Ordering::Less } else { Ordering::Greater } || !n.strict && order == Ordering::Equal)
        }));
        let compared = judged || holds();
        self.cover.written += usize::from(compared || !n.year);
        self.cover.compared += usize::from(compared);
    }

    /// 结论：（种类, 是谁, 张冠李戴时值是谁的）。`strict`：名字和数之间有别的字就不说张冠李戴
    #[allow(clippy::too_many_arguments)]
    fn judge(
        &self, n: &Number, said: Option<&Said>, named: &BTreeSet<usize>, settled: &BTreeSet<usize>,
        cited: bool, dated: bool, strict: bool,
    ) -> Option<(&'static str, BTreeSet<usize>, Option<usize>)> {
        let names = self.names;
        let agreeing = names.agreeing(n);
        let strong: BTreeSet<usize> = agreeing.iter().copied().filter(|&id| {
            // `p < 0.001` 到处都是：只有一个指标是它才说
            let e = &names.entries[id];
            // 没写百分号的小数和百分数指标碰巧一样，要有名字才认
            names.distinctive(n, e) && !(n.op == '<' && agreeing.len() > 1) && (!e.percent || n.percent)
        }).collect();
        let pick = |ids: BTreeSet<usize>| (!ids.is_empty()).then_some(("unbound", ids, None));
        if let Some(said) = said {
            // `Sample size in 2023`：是年份，不是样本量
            let hit: BTreeSet<usize> = agreeing.intersection(&said.ids).copied().filter(|_| !n.year || said.simple).collect();
            if !hit.is_empty() {
                return pick(hit);
            }
            // 「p < 0.05」是在说显著，不是在抄数：和实际的 p 值反着才算抄错
            if n.op != '=' && said.ids.iter().any(|&id| names.metric(id).format == Format::P) {
                let bound = n.value.shift(n.scale);
                let against = if n.op == '<' { Ordering::Greater } else { Ordering::Less };
                let wrong: BTreeSet<usize> = said.ids.iter().copied().filter(|&id| {
                    let order = names.metric(id).value.cmp_abs(&bound);
                    order == against || (n.strict && order == Ordering::Equal)
                }).collect();
                return (said.bounds(cited, dated) && !wrong.is_empty()).then_some(("miscopied", wrong, None));
            }
            if !strong.is_empty() {
                if !cited && (said.simple || !strict) && let Some(&owner) = strong.first() {
                    return Some(("swapped", said.ids.clone(), Some(owner)));
                }
                return pick(strong);
            }
            if n.op != '=' {
                return None;
            }
            let wrong: BTreeSet<usize> = said.ids.iter().copied().filter(|&id| {
                let e = &names.entries[id];
                if settled.contains(&id) || n.ranged {
                    return false;
                }
                // 数据里没写单位的，抄错的样子对得上就不较真单位
                let loose = e.unit.is_empty() && !n.p && !n.percent && !e.percent && e.metric.format != Format::P;
                (names.near(n, e) && (loose || names.comparable(n, e)))
                    || (said.simple && said.clean && !dated && !n.year && (n.sig > 1 || n.places > 0 || n.p && n.value.digits == "0") && names.comparable(n, e))
            }).collect();
            // 一个名字对着几个键，说不准是哪个
            return (!cited && agreeing.is_empty() && wrong.len() == 1).then_some(("miscopied", wrong, None));
        }
        let hit: BTreeSet<usize> = agreeing.intersection(named).copied().filter(|_| n.sig > 1 && !n.year).collect();
        pick(hit).or_else(|| pick(strong))
    }

    fn finding(
        &self, (kind, ids, owner): (&'static str, BTreeSet<usize>, Option<usize>), n: &Number, seg: &Seg, excerpt: String,
    ) -> (usize, Finding) {
        let at = seg.source(n.range.start);
        let id = *ids.first().unwrap_or(&0);
        let entry = &self.names.entries[id];
        let metric = entry.metric;
        let mut written = self.md.raw(self.span(seg, n.range.clone())).to_string();
        if n.value.neg {
            written.insert(0, '-');
        }
        if n.p && n.op != '=' {
            written = format!("{} {written}", match (n.op, n.strict) { ('<', false) => '≤', ('>', false) => '≥', (op, _) => op });
        }
        // 稿子里单位不在数后面（写在表头、省了）的，用不带单位的那种
        let has_unit = entry.percent || !metric.unit.trim().is_empty() || metric.format == Format::P;
        let unit_here = n.header.is_none() && (n.percent
            || if entry.unit.is_empty() { n.own && entry.scale != 0 } else { n.after.starts_with(&entry.unit) });
        let bare = has_unit && !unit_here && !(n.p && !self.in_cell(seg));
        // 填出来的数带的数量级，和这个位置的（表头写了「亿元」「%」）对不上：照抄会差出几个零
        let filled = if !bare { 0 } else if metric.format == Format::Percent { -2 } else { entry.scale };
        // 「下降 12.7%」对着负数：填出来会多一个负号
        let turned = metric.value.neg && !n.value.neg;
        let fits = !turned && (n.p || filled == n.header.unwrap_or(0));
        let write = format!("{{{{m:{}{}}}}}", metric.key, if bare { "|值" } else { "" });
        let write = if n.p && !bare { format!("p {write}") } else { write };
        let shown = metric.shown(bare);
        let name = |id: usize| {
            let metric = self.names.metric(id);
            if metric.name() == metric.key { format!("`{}`", metric.key) } else { format!("{}（`{}`）", metric.name(), metric.key) }
        };
        let mut message = match (kind, owner) {
            ("swapped", Some(owner)) => format!("「{written}」是{}的值，这里说的是{}，它是 {shown}。", name(owner), name(id)),
            ("miscopied", _) => format!("这里说的是{}，它是 {shown}，写成了「{written}」。", name(id)),
            _ if turned => format!("「{written}」和{}对得上，可数据里是「{shown}」：改写句子，或在脚本里另算一个正的指标。", name(id)),
            _ if !fits => format!("「{written}」和{}对得上，可占位符在这里填出来是「{shown}」，差了数量级：在脚本里把它的单位换成稿子用的，再写占位符。", name(id)),
            _ if written.replace(' ', "") == shown.replace(' ', "") => format!("「{written}」和{}对得上，写成 {write}。", name(id)),
            _ => format!("「{written}」和{}对得上，写成 {write}，填出来是「{shown}」。", name(id)),
        };
        if ids.len() > 1 {
            let others: Vec<String> = ids.iter().skip(1).take(3).map(|&id| name(id)).collect();
            message.push_str(&format!("也可能是{}。", others.join("、")));
        }
        if metric.simulated {
            message.push_str("它是模拟数据，不能写进报告。");
        }
        (at, Finding {
            kind, file: self.file.into(), line: line_at(&self.md.text, at), excerpt, message,
            key: Some(metric.key.clone()), expect: Some(shown), write: (!metric.simulated && fits).then_some(write),
        })
    }

    /// 整段就是一个数的是表格里的一格
    fn in_cell(&self, seg: &Seg) -> bool {
        !seg.text.chars().any(|c| c.is_alphabetic())
    }
}

regex!(ABBREVIATION, r"(?i)\b(?:pp?|e\.g|i\.e|figs?|eqs?|no|vs|al|cf|sec|ch|vol)$");
regex!(YEAR, r"(?:^|[^\d.,])(?:1[5-9]|20)\d{2}(?:$|[^\d.,]|[.,](?:\D|$))");
regex!(P_HEADER, r"(?i)^p\s*(?:值|[- ]?values?)?$");
regex!(HEADER_UNIT, r"\s+|（[^（）]*）|\([^()]*\)");
regex!(PLAIN_HEADER, r"(?i)^(?:数值|值|估计值|结果|取值|均值|合计|总体|全样本|本文|全国|value|values|estimate|result|results|mean|total|all|)$");

fn parent(key: &str) -> &str {
    key.rsplit_once('.').map_or(key, |(parent, _)| parent)
}

/// 离这个数最近的指标名
fn subject(
    text: &str, start: usize, n: &Number, said: &[&(Range<usize>, BTreeSet<usize>)], here: &[&Number], filled: &[&Mark],
) -> Option<Said> {
    let clear = |gap: Range<usize>| {
        !here.iter().any(|o| o.range != n.range && gap.start <= o.range.start && o.range.start < gap.end)
            && !filled.iter().any(|(m, _)| gap.start <= m.start && m.start < gap.end)
    };
    let before = said.iter().rev().find(|(m, _)| m.end <= n.range.start);
    if let Some((m, ids)) = before
        && clear(m.end..n.range.start)
    {
        let gap = &text[m.end..n.range.start];
        let gap = if n.value.neg { undashed(gap) } else { gap }.trim_end_matches([' ', '-', '+', '<', '>', '≤', '≥']);
        let gap = ["小于", "低于", "大于", "高于", "<=", ">="].iter().find_map(|word| gap.strip_suffix(word).filter(|_| n.p)).unwrap_or(gap);
        if gap.chars().count() <= REACH {
            return Some(Said { ids: ids.clone(), simple: SIMPLE_GAP.is_match(gap), clean: CLEAN.is_match(tail(&text[start..m.start])) });
        }
    }
    let (m, ids) = said.iter().find(|(m, _)| m.start >= n.range.end)?;
    matches!(text[n.range.end..m.start].trim(), "" | "的").then(|| Said { ids: ids.clone(), simple: true, clean: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reports::{layout::events, metrics::parse};

    const DATA: &str = r#"{"schema": 1, "metrics": {
        "income.mean": {"value": 52340.6, "decimals": 0, "format": "grouped", "unit": " 元", "label": "平均收入", "aliases": ["收入均值", "mean income"]},
        "income.total": {"value": 1286000000, "decimals": 0, "label": "总收入"},
        "jobs.rate": {"value": 0.0534, "decimals": 2, "format": "percent", "label": "失业率"},
        "jobs.part": {"value": 0.6127, "decimals": 1, "format": "percent", "label": "劳动参与率"},
        "jobs.gap": {"value": 3.42, "decimals": 2, "unit": " 个百分点", "label": "城乡差距"},
        "sample.n": {"value": 12873, "format": "grouped", "label": "样本量"},
        "sample.pop": {"value": 3.56, "unit": "万人", "label": "常住人口"},
        "reg.edu": {"value": 0.0873, "decimals": 3, "label": "教育年限", "aliases": ["coefficient"]},
        "reg.edu_se": {"value": 0.0121, "decimals": 3, "label": "教育年限的标准误"},
        "reg.edu_p": {"value": 0.0234, "format": "p", "label": "教育年限的 p 值"},
        "reg.sex_p": {"value": 0.00002, "format": "p", "label": "性别的 p 值"},
        "trend.drop": {"value": -0.127, "decimals": 1, "format": "percent", "label": "降幅"},
        "trade.out": {"value": 25.71, "unit": "亿", "label": "出口"},
        "tiny": {"value": 0.0000123, "label": "扩散系数"},
        "lab.conc": {"value": 0.00123, "unit": " mg/L", "label": "Concentration"},
        "fake.score": {"value": 71.38, "decimals": 2, "label": "模拟得分", "simulated": true}
    }}"#;

    fn look(md: &str) -> Vec<Finding> {
        let metrics = parse(DATA.as_bytes()).unwrap();
        let masked = Masked::new(md);
        check(&masked, &events(&masked.text), "01.md", &Names::new(&metrics)).0
    }

    /// `种类 键 写法`
    fn brief(md: &str) -> Vec<String> {
        look(md).into_iter().map(|f| format!("{} {} {}", f.kind, f.key.unwrap(), f.write.unwrap_or_default())).collect()
    }

    fn each(cases: &[(&str, &[&str])]) {
        let mut wrong = String::new();
        for (md, want) in cases {
            let got = brief(md);
            if got != *want {
                wrong.push_str(&format!("{md}\n  得 {got:?}\n  要 {want:?}\n"));
            }
        }
        assert!(wrong.is_empty(), "\n{wrong}");
    }

    #[test]
    fn unbound_numbers_are_found() {
        each(&[
            ("全市失业率为 5.34%。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("全市失业率约 5.3%，低于全国。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("结果是 5.34%。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("百分之 5.34 的人没有工作。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("达到 5.34% 的失业率。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("平均收入为 52,341 元。", &["unbound income.mean {{m:income.mean}}"]),
            ("平均收入为５２３４１元。", &["unbound income.mean {{m:income.mean}}"]),
            ("平均收入约 5.23 万元。", &["unbound income.mean {{m:income.mean}}"]),
            ("总收入达 12.86 亿元。", &["unbound income.total {{m:income.total}}"]),
            ("城乡差距是 3.42 个百分点。", &["unbound jobs.gap {{m:jobs.gap}}"]),
            ("常住人口 3.56 万人。", &["unbound sample.pop {{m:sample.pop}}"]),
            ("常住人口 35,600 人。", &["unbound sample.pop {{m:sample.pop}}"]),
            ("一共 12873 份问卷。", &["unbound sample.n {{m:sample.n}}"]),
            ("扩散系数为 1.23×10^-5。", &["unbound tiny {{m:tiny}}"]),
            ("扩散系数为 1.23 × 10⁻⁵。", &["unbound tiny {{m:tiny}}"]),
            ("扩散系数为 1.23e-5。", &["unbound tiny {{m:tiny}}"]),
            ("系数为 0.087 ± 0.012。", &["unbound reg.edu {{m:reg.edu}}", "unbound reg.edu_se {{m:reg.edu_se}}"]),
            ("教育年限的影响显著（*p* = 0.023）。", &["unbound reg.edu_p p {{m:reg.edu_p}}"]),
            ("性别的影响显著（p < 0.001）。", &["unbound reg.sex_p p {{m:reg.sex_p}}"]),
            ("同比下降 12.7%。", &["unbound trend.drop "]),
            ("变化为 -12.7%。", &["unbound trend.drop {{m:trend.drop}}"]),
            ("在 5.34%–61.3% 之间。", &["unbound jobs.rate {{m:jobs.rate}}", "unbound jobs.part {{m:jobs.part}}"]),
            ("在 5.34 到 61.3% 之间。", &["unbound jobs.rate {{m:jobs.rate}}", "unbound jobs.part {{m:jobs.part}}"]),
            ("失业率和劳动参与率分别为 5.3% 和 61.3%。", &["unbound jobs.rate {{m:jobs.rate}}", "unbound jobs.part {{m:jobs.part}}"]),
            ("# 失业率 5.34% 的来历", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("- 失业率：5.34%\n- 样本量：12,873", &["unbound jobs.rate {{m:jobs.rate}}", "unbound sample.n {{m:sample.n}}"]),
            ("模拟得分为 71.38。", &["unbound fake.score "]),
            ("![失业率 5.34%](images/a.png)", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("失业率 **5.34%** 见附注 [@a]。", &["unbound jobs.rate {{m:jobs.rate}}"]),
        ]);
    }

    #[test]
    fn wrong_numbers_are_found() {
        each(&[
            // 抄错一位、相邻两位换了、连词简单
            ("全市失业率为 5.43%。", &["miscopied jobs.rate {{m:jobs.rate}}"]),
            ("平均收入为 52,841 元。", &["miscopied income.mean {{m:income.mean}}"]),
            ("2023 年城镇的平均收入在调整口径以后是 52,841 元。", &["miscopied income.mean {{m:income.mean}}"]),
            ("The mean income was 52,431, up sharply.", &["miscopied income.mean {{m:income.mean|值}}"]),
            ("失业率为 7.1%。", &["miscopied jobs.rate {{m:jobs.rate}}"]),
            ("城乡差距为 3.24 个百分点。", &["miscopied jobs.gap {{m:jobs.gap}}"]),
            ("总收入为 12.68 亿元。", &["miscopied income.total {{m:income.total}}"]),
            ("教育年限的 p 值为 0.032。", &["miscopied reg.edu_p p {{m:reg.edu_p}}"]),
            // 张冠李戴
            ("失业率为 61.3%。", &["swapped jobs.rate {{m:jobs.rate}}"]),
            ("失业率为 61.3%，劳动参与率为 5.34%。", &["swapped jobs.rate {{m:jobs.rate}}", "swapped jobs.part {{m:jobs.part}}"]),
            ("失业率和劳动参与率分别为 61.3% 和 5.34%。", &["swapped jobs.rate {{m:jobs.rate}}", "swapped jobs.part {{m:jobs.part}}"]),
        ]);
        let found = look("前言。\n\n全市失业率为 5.43%，比上年高。");
        assert_eq!((found[0].file.as_str(), found[0].line), ("01.md", 3));
        assert_eq!(found[0].excerpt, "全市失业率为 5.43%，比上年高。");
        assert_eq!(found[0].expect.as_deref(), Some("5.34%"));
        assert_eq!(found[0].message, "这里说的是失业率（`jobs.rate`），它是 5.34%，写成了「5.43%」。");
        assert!(look("失业率为 61.3%。")[0].message.contains("是劳动参与率（`jobs.part`）的值"));
    }

    #[test]
    fn ordinary_numbers_are_left_alone() {
        let none: &[&str] = &[];
        let cases: Vec<(&str, &[&str])> = [
            // 年份、日期、编号
            "2023 年失业率上升，2019—2023 年一直在涨。",
            "失业率从 2019 年起逐年公布，截至 2023-12-31。",
            "失业率见表 3、图 3.42 和式（3.42），另见第 3.42 节。",
            "失业率见 Table 5.34 和 Figure 3.42、3.56。",
            "## 3.42 失业率\n\n正文。",
            "3.42 平均收入的来历见上文。\n",
            "1. 失业率\n2. 平均收入\n3. 样本量",
            "失业率的定义见[12]、[3-5]，以及第 12 页。",
            "失业率的调查分 3 轮，每轮 2 周，覆盖 14 个县。",
            "失业率上升了，原因有 3 个。",
            // 引用、代码、公式、引用块、网址
            "已有研究的失业率为 7.1% [@wang2020]。",
            "失业率 [@wang2020, 53] 上升。",
            "失业率取自 `5.34%`，公式 $x = 5.34$。",
            "```\n失业率 5.34%\n```",
            "> 失业率为 5.34%。",
            "失业率见 https://example.com/5.34/61.3 。",
            "失业率见 [数据](https://example.com/12873)。",
            // 别人的数、别的单位、粗略的界
            "失业率的 95% 置信区间很宽，在 5% 的显著性水平上显著。",
            "失业率超过 5%，不足 10%。",
            "教育年限的影响显著（p < 0.05）。",
            "两组都显著（p < 0.01），另一组 p > 0.1。",
            "平均收入差 3.42 倍。",
            "COVID-19 以后 R2 上升，GPT-4.1 也一样；男女比例 53:47。",
            "全国的比例是 7.1%，其他地方是 9.8%。",
            "一共 5 个人，3.4 分，87 次。",
            "平均收入和 2019 年的 48,210 元比有增长。",
            // 别的组、别的年份、范围
            "男性失业率为 6.2%，女性失业率为 4.1%。",
            "甲县和乙县的失业率分别为 6.2% 和 4.1%。",
            "失业率分别为 6.2% 和 4.1%。",
            "失业率比上年的 5.24% 高，2022 年失业率为 5.24%。",
            "失业率在 4.1%–6.2% 之间，比劳动参与率低 55.9 个百分点。",
            "失业率从 4.1% 上升到 6.2%。",
            "注：\\*\\*\\* p < 0.001，\\*\\* p < 0.01，\\* p < 0.05。",
            "\\*\\*\\* p < 0.001",
            "Unemployment rates vary across regions. The 失业率 is on p. 12, see Fig. 3.42.",
            // 已经写成占位符
            "失业率为 {{m:jobs.rate}}，比全国的 5.12% 高。",
            "失业率为 {{m:jobs.rate}}（样本量 {{m:sample.n}}）。",
        ].into_iter().map(|md| (md, none)).collect();
        each(&cases);
    }

    /// 像样的一章：只报埋进去的两处
    #[test]
    fn a_plausible_chapter_reports_only_what_is_wrong() {
        let md = "# 第4章 结果\n\n\
            本章用 2019—2023 年五轮调查的数据，覆盖 28 个省、156 个县，最终样本 {{m:sample.n}} 人，剔除缺失值 312 份（占 2.4%）。\
            其中男性占 51.3%，平均年龄 38.6 岁（标准差 11.2），受过高等教育的占 23.7%。\n\n\
            ## 4.1 描述统计\n\n\
            全市失业率为 {{m:jobs.rate}}，比 2019 年的 4.87% 高 0.47 个百分点；其中 16—24 岁青年失业率为 14.9%，约是总体的 2.8 倍。\
            城镇平均收入为 61,204 元，农村平均收入为 38,915 元，两者相差约 1.6 倍。劳动参与率变化不大，五年间一直在 60% 上下。\n\n\
            从表 4-1 可见，失业率在东部为 4.62%，在中部为 5.71%，在西部为 6.03%（见图 4.2）。国家统计局公布的失业率为 5.1% [@nbs2023]。\n\n\
            **表 4-1 各地区失业率**\n\n| 地区 | 失业率（%） | 平均收入（元） | 样本量 |\n| --- | --- | --- | --- |\n\
            | 东部 | 4.62 | 58,310 | 5,120 |\n| 中部 | 5.71 | 47,226 | 4,011 |\n| 西部 | 6.03 | 44,870 | 3,742 |\n\n\
            ## 4.2 回归结果\n\n\
            按模型（4-1）估计，教育年限每增加 1 年，收入提高 {{m:reg.edu}}（p {{m:reg.edu_p}}），在 5% 水平上显著；\
            换成 Tobit 模型以后系数是 0.0911，标准误 0.0134，仍在 1% 水平上显著。工具变量的 F 统计量为 38.72，大于 10。\
            教育年限的标准误为 0.021。R² 为 0.314，调整后为 0.309。\n\n\
            注：*** p<0.01，** p<0.05，* p<0.1；括号内为标准误。\n\n\
            劳动参与率为 61.3%。\n";
        let got: Vec<String> = look(md).iter().map(|f| format!("{} {}", f.kind, f.key.as_deref().unwrap())).collect();
        assert_eq!(got, ["miscopied reg.edu_se", "unbound jobs.part"], "{:#?}", look(md));
    }

    /// 拼凑的稿子：不出错，说到的行都在稿子里
    #[test]
    fn scrambled_text_is_survived() {
        const BITS: [&str; 44] = [
            "失业率", "平均收入", "教育年限", "的标准误", "为", "是", "分别为", "和", "，", "。", " ", "\n", "\n\n", "| ", " |\n| --- | --- |\n| ",
            "5.34", "５．３４", "%", "％", "‰", "52,341", "1e999", "1.2×10⁻⁵", "10^", "±", "–", "-", "p <", "p=0.023", ".5", "1.2.3",
            "2023 年", "第 3", "表 ", "{{m:jobs.rate}}", "{{m:jobs.rate|值}}", "\\{{m:sample.n}}", "[@a]", "`x`", "$x$", "**", "&amp;", "[1-3]", "\u{feff}é",
        ];
        let metrics = parse(DATA.as_bytes()).unwrap();
        let names = Names::new(&metrics);
        let mut seed = 7u64;
        for _ in 0..3000 {
            let mut md = String::new();
            for _ in 0..16 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                md.push_str(BITS[(seed >> 33) as usize % BITS.len()]);
            }
            let count = md.lines().count();
            let masked = Masked::new(&md);
            let (found, cover) = check(&masked, &events(&masked.text), "01.md", &names);
            assert!(found.len() <= cover.compared && cover.compared <= cover.written, "{md}");
            assert!(found.iter().all(|f| f.line >= 1 && f.line <= count), "{md}");
        }
    }

    /// 单位、正负、不等式：审查时找出来的
    #[test]
    fn units_signs_and_bounds() {
        each(&[
            // 负号紧挨着汉字
            ("教育年限为-0.087。", &["miscopied reg.edu {{m:reg.edu}}"]),
            ("降幅为-12.7%。", &["unbound trend.drop {{m:trend.drop}}"]),
            ("降幅为 12.7%。", &["unbound trend.drop "]),
            ("百分之 5.34 的人没有工作，失业率高。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            // 单位紧跟着科学计数；单位只有数量级
            ("平均收入为 5.2341e4元。", &["unbound income.mean {{m:income.mean}}"]),
            ("出口为 25.71 亿。", &["unbound trade.out {{m:trade.out}}"]),
            // 地址、转义的方括号
            ("见 <ftp://example.com/12873>。", &[]),
            ("失业率为 7.1%，标记写作 \\[@示例]。", &["miscopied jobs.rate {{m:jobs.rate}}"]),
            // 没说是谁的小数碰巧等于一个比例；没写百分号的，不给会差一百倍的写法
            ("相关系数为 0.0534。", &[]),
            ("失业率为 0.0534。", &["unbound jobs.rate "]),
            // 百分数不是百分点
            ("城乡差距为 3.42%。", &[]),
            ("城乡差距为 3.42 个百分点。", &["unbound jobs.gap {{m:jobs.gap}}"]),
            ("失业率为 5.34 percent。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            // p 值
            ("教育年限的 p 值为 2.34e-2。", &["unbound reg.edu_p p {{m:reg.edu_p}}"]),
            ("教育年限的 p 值 < 0.001。", &["miscopied reg.edu_p p {{m:reg.edu_p}}"]),
            ("教育年限的 p 值 > 0.05。", &["miscopied reg.edu_p p {{m:reg.edu_p}}"]),
            ("教育年限的 p 值小于 0.001。", &["miscopied reg.edu_p p {{m:reg.edu_p}}"]),
            ("教育年限的 p 值 < 0.0234。", &["miscopied reg.edu_p p {{m:reg.edu_p}}"]),
            ("教育年限的 p 值 ≤ 0.0234。", &[]),
            ("教育年限的 p 值 < 0.05，性别的 p 值 < 0.01。", &[]),
            ("教育年限的 p 值 < 0.001，性别的 p 值 < 0.01。", &["miscopied reg.edu_p p {{m:reg.edu_p}}"]),
            // ± 两边共用单位
            ("失业率为 5.34 ± 0.12%。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            // 后一个数碰巧是失业率的值，不能盖住前面抄错的
            ("失业率为 7.1%，劳动参与率为 5.34%。", &["miscopied jobs.rate {{m:jobs.rate}}", "swapped jobs.part {{m:jobs.part}}"]),
            // 小数里的 2021 不是年份
            ("教育年限为 0.2021。", &["miscopied reg.edu {{m:reg.edu}}"]),
        ]);
    }

    /// 比显示下限还小的 p 值，Word 里是「< 0.001」：写成零是抄错，不是对得上
    #[test]
    fn a_tiny_p_value_written_as_zero_is_miscopied() {
        each(&[
            ("性别的 p 值为 0.000。", &["miscopied reg.sex_p p {{m:reg.sex_p}}"]),
            ("性别的 p 值 = .000。", &["miscopied reg.sex_p p {{m:reg.sex_p}}"]),
            ("| 变量 | p 值 |\n| --- | --- |\n| 性别 | 0.000 |", &["miscopied reg.sex_p {{m:reg.sex_p|值}}"]),
            // 写成整数零的一样
            ("教育年限的 p 值 = 0。", &["miscopied reg.edu_p p {{m:reg.edu_p}}"]),
            ("性别的 p 值为 0。", &["miscopied reg.sex_p p {{m:reg.sex_p}}"]),
            ("性别的 p 值等于 0，差别显著。", &["miscopied reg.sex_p p {{m:reg.sex_p}}"]),
            ("| 变量 | p 值 |\n| --- | --- |\n| 性别 | 0 |\n| 教育年限 | 0 |", &["miscopied reg.sex_p {{m:reg.sex_p|值}}", "miscopied reg.edu_p {{m:reg.edu_p|值}}"]),
            ("两组有差别（p = 0）。", &[]),
            ("| 变量 | p 值 |\n| --- | --- |\n| 年龄 | 0 |", &[]),
            ("已有研究里性别的 p 值为 0 [@a]。", &[]),
            // 写得出有效数字的照旧，没说是谁的零不报
            ("性别的 p 值为 0.00002。", &["unbound reg.sex_p p {{m:reg.sex_p}}"]),
            ("性别的 p 值 < 0.001。", &["unbound reg.sex_p p {{m:reg.sex_p}}"]),
            ("两组有差别（p = 0.000）。", &[]),
        ]);
        assert!(look("教育年限的 p 值 <= 0.001。")[0].message.contains("写成了「≤ 0.001」"));
        assert!(look("性别的 p 值为 0.000。")[0].message.contains("它是 < 0.001，写成了「0.000」"));
    }

    /// 后一个数的单位也归前一个：前一个自己的指数不能丢
    #[test]
    fn shared_units_keep_the_exponent() {
        each(&[
            ("失业率为 5.34e-2 ± 0.12%。", &["miscopied jobs.rate {{m:jobs.rate}}"]),
            ("失业率为 5.34e0 ± 0.12%。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("失业率为 53.4×10⁻¹ ± 0.12%。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("在 5.34e-2 到 61.3% 之间。", &["unbound jobs.part {{m:jobs.part}}"]),
            ("在 5.34e0 到 61.3% 之间。", &["unbound jobs.rate {{m:jobs.rate}}", "unbound jobs.part {{m:jobs.part}}"]),
            ("在 1.286e1–25.71 亿之间。", &["unbound income.total {{m:income.total}}", "unbound trade.out {{m:trade.out}}"]),
        ]);
    }

    /// 负号后面空了一格的还是负数；区间、减号、列表符、编号里的不是
    #[test]
    fn a_spaced_minus_is_still_a_minus() {
        each(&[
            ("教育年限为 − 0.087。", &["miscopied reg.edu {{m:reg.edu}}"]),
            ("教育年限为 - 0.087。", &["miscopied reg.edu {{m:reg.edu}}"]),
            ("The coefficient was − 0.087.", &["miscopied reg.edu {{m:reg.edu}}"]),
            ("教育年限 − 0.087。", &["miscopied reg.edu {{m:reg.edu}}"]),
            ("变化为 − 12.7%。", &["unbound trend.drop {{m:trend.drop}}"]),
            ("| 指标 | 值 |\n| --- | --- |\n| 降幅 | − 12.7% |\n| 教育年限 | - 0.087 |", &["unbound trend.drop {{m:trend.drop}}", "miscopied reg.edu {{m:reg.edu}}"]),
            // 格子里后面跟着单位的；短横、不断行的连字符
            ("| 指标 | 值 |\n| --- | --- |\n| 平均收入 | − 52,341 元 |", &["miscopied income.mean {{m:income.mean}}"]),
            ("教育年限为 –0.087。", &["miscopied reg.edu {{m:reg.edu}}"]),
            ("变化为 – 12.7%。", &["unbound trend.drop {{m:trend.drop}}"]),
            ("变化为 ‑12.7%。", &["unbound trend.drop {{m:trend.drop}}"]),
            // 横线当破折号用的
            ("失业率–5.34%", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("教育年限为负 0.087。", &["miscopied reg.edu {{m:reg.edu}}"]),
            ("变化为负 12.7%。", &["unbound trend.drop {{m:trend.drop}}"]),
            // 区间两头是上下限，不当成抄错的估计值
            ("教育年限为 -0.12 至 -0.08。", &[]),
            ("教育年限为负 0.12 至负 0.08。", &[]),
            ("- 失业率 - 5.34%", &["unbound jobs.rate {{m:jobs.rate}}"]),
            // 区间
            ("失业率在 4.1% - 6.2% 之间。", &[]),
            ("失业率在 5.34% − 61.3% 之间。", &["unbound jobs.rate {{m:jobs.rate}}", "unbound jobs.part {{m:jobs.part}}"]),
            ("教育年限为 −0.12 至 −0.08。", &[]),
            ("教育年限为 − 0.12 至 − 0.08。", &[]),
            ("失业率的调查分 3 - 5 轮。", &[]),
            ("在 5.34%--61.3% 之间。", &["unbound jobs.rate {{m:jobs.rate}}", "unbound jobs.part {{m:jobs.part}}"]),
            // 列表符
            ("- 5.34% 的人没有工作。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("− 5.34% 的人没有工作。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("- 5\n- 6", &[]),
            // 编号、减号
            ("失业率见表 3 - 2。", &[]),
            ("差额是 A - 5.34%。", &["unbound jobs.rate {{m:jobs.rate}}"]),
            ("差额是 A − 5.34%。", &["unbound jobs.rate {{m:jobs.rate}}"]),
        ]);
    }

    /// `at` 是最后一段数字开头
    #[test]
    fn a_minus_needs_a_place_for_a_value() {
        let read = |text: &str| {
            let mut seg = Seg::default();
            normalize(text, |c, at| seg.push(c, at));
            let plain = seg.text.as_str();
            let end = plain.trim_end_matches('%').len();
            let at = plain[..end].rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |i| i + plain[i..].chars().next().unwrap().len_utf8());
            Line { text: plain, open: false, math: &|at| text[seg.source(at)..].starts_with('−'), unit: &|_| false }.minus(at, end)
        };
        for yes in [
            "为 - 0.12", "β = - 0.12", "(- 0.12", "[0.1, - 0.12", "由 0.3 降至 - 0.12", "0.3 到 - 0.12", "effect of - 0.12", "- 0.12", "− 0.12", "系数 − 0.12", "coefficient − 0.12", "0.3 ± - 0.12", "为 - 0.1 和 - 0.12",
            "为-0.12", "为–0.12", "为 – 0.12", "系数-0.12", "上月-0.12", "-5--3", "-5–-3", "-5—-3", "5 – -3", "5 - − 3", "10^-3", "为负 0.12", "由 0.3 降至负0.12", "负 0.12",
        ] {
            assert_eq!(read(yes), Minus::Yes, "{yes}");
        }
        for likely in ["3 -5", "\u{fffc}-0.12", "(a)-0.5", "2023 年-0.12"] {
            assert_eq!(read(likely), Minus::Likely, "{likely}");
        }
        for unsure in [
            "A - 0.5", "A − 0.5", "β − 0.5", "(a) − 0.5", "3 月 − 5", "5 公里 − 3", "4.1% - 6.2", "20 mg − 5", "20 years − 5", "系数 - 0.12", "系数–0.12",
            "coefficient - 0.12", "创新行为 - 0.12", "总和 - 0.12", "上文。− 0.12", "\u{fffc} − 0.12",
        ] {
            assert_eq!(read(unsure), Minus::Unsure, "{unsure}");
        }
        for no in ["4.1% - 6.2%", "3 - 5", "3 − 5", "3–5", "3--5", "3 -- 5", "表 3 - 2", "COVID-19", "为 0.12", "为 + 0.12", "– 0.12 的人", "误差为正负 0.12", "每人担负 3"] {
            assert_eq!(read(no), Minus::No, "{no}");
        }
    }

    /// 单位紧跟着指数：指数还是指数；认不出的字母照旧当编号
    #[test]
    fn exponents_glued_to_a_unit_are_read_whole() {
        each(&[
            ("Concentration was 1.23e-3mg/L.", &["unbound lab.conc {{m:lab.conc}}"]),
            ("Concentration was 1.23e-3 mg/L.", &["unbound lab.conc {{m:lab.conc}}"]),
            ("Concentration was 1.23×10⁻³ mg/L.", &["unbound lab.conc {{m:lab.conc}}"]),
            ("Concentration was 1.23e–3mg/L.", &["unbound lab.conc {{m:lab.conc}}"]),
            ("扩散系数为 10⁻⁵。", &["unbound tiny {{m:tiny}}"]),
            ("扩散系数为 10⁻⁴。", &[]),
            ("Concentration was 1.23e-2mg/L.", &["miscopied lab.conc {{m:lab.conc}}"]),
            ("城乡差距为 3.42e0pp。", &["unbound jobs.gap {{m:jobs.gap}}"]),
            ("Concentration in sample 1.23e-3mga was low.", &[]),
            ("提交 5e3ab7 和 12e4f 见附录。", &[]),
            ("Concentration was 1.23e-3456mg/L.", &[]),
        ]);
    }

    /// `<=`、`>=` 和 `≤`、`≥` 一样读，正好等于边界的不算反
    #[test]
    fn ascii_bounds_on_p_values_are_read() {
        let table = |cell: &str| format!("| 变量 | p 值 |\n| --- | --- |\n| 教育年限 | {cell} |");
        let wrong: &[&str] = &["miscopied reg.edu_p p {{m:reg.edu_p}}"];
        let cell: &[&str] = &["miscopied reg.edu_p {{m:reg.edu_p|值}}"];
        each(&[
            ("教育年限的 p 值 <= 0.001。", wrong),
            ("教育年限的 p 值 ≤ 0.001。", wrong),
            ("教育年限的 p 值>=0.05。", wrong),
            ("教育年限的 p 值 <= 0.0234。", &[]),
            ("教育年限的 p 值 >= 0.0234。", &[]),
            ("教育年限的 p 值 > 0.0234。", wrong),
            ("教育年限的 p 值 <= 0.05。", &[]),
            ("性别的影响显著（p <= 0.001）。", &["unbound reg.sex_p p {{m:reg.sex_p}}"]),
            ("注：\\*\\*\\* p <= 0.001，\\*\\* p <= 0.01。", &[]),
            (&table("<= 0.001"), cell),
            (&table(">= 0.05"), cell),
            (&table("<= 0.0234"), &[]),
            (&table(">= 0.0234"), &[]),
            (&table("< 0.0234"), cell),
            (&table("≤0.05"), &[]),
            // 别的指标的粗略的界照旧不报
            ("失业率 <= 5%，不足 10%。", &[]),
        ]);
    }

    /// 第一列也可以是数据：表头说的就是一个指标、格子里就是一个像样的数
    #[test]
    fn a_first_column_of_data_is_checked() {
        each(&[
            ("| 失业率（%） | 地区 |\n| --- | --- |\n| 5.43 | 全市 |", &["miscopied jobs.rate {{m:jobs.rate|值}}"]),
            ("| 失业率（%） | 平均收入（元） |\n| --- | --- |\n| 5.34 | 52,841 |", &["unbound jobs.rate {{m:jobs.rate|值}}", "miscopied income.mean {{m:income.mean|值}}"]),
            ("| 失业率（%） | 地区 |\n| --- | --- |\n| 61.3 | 全市 |", &["swapped jobs.rate {{m:jobs.rate|值}}"]),
            ("| 失业率 | 地区 |\n| --- | --- |\n| 5.43% | 全市 |", &["miscopied jobs.rate {{m:jobs.rate}}"]),
            // 好几行的，说的是几个组
            ("| 失业率（%） | 地区 |\n| --- | --- |\n| 7.12 | 甲县 |\n| 6.08 | 乙县 |", &[]),
            ("| 失业率（%） | 地区 |\n| --- | --- |\n| {{m:jobs.rate|值}} | 全市 |\n| 5.43 | 甲县 |", &[]),
            // 只有一列的
            ("| 失业率 |\n| --- |\n| 5.43% |", &["miscopied jobs.rate {{m:jobs.rate}}"]),
            ("| 失业率 |\n| --- |\n| 7.1% |\n| 6.2% |", &[]),
            // 序号、年份、分组、带数字的名字
            ("| 序号 | 失业率（%） |\n| --- | --- |\n| 1 | {{m:jobs.rate|值}} |\n| 2 | 7.1 |", &[]),
            ("| 失业率（%） | 全市 |\n| --- | --- |\n| 2021 | 7.12 |", &[]),
            ("| 样本量 | 全市 |\n| --- | --- |\n| 2021 | 甲 |", &[]),
            ("| 教育年限 | 人数 |\n| --- | --- |\n| 12 | 甲 |", &[]),
            ("| 样本量 | 组别 |\n| --- | --- |\n| 500 | 甲 |", &[]),
            ("| 样本量 | 组别 |\n| --- | --- |\n| 101-200 | 甲 |", &[]),
            ("| 平均收入分组 | 组别 |\n| --- | --- |\n| 48,210 | 甲 |", &[]),
            ("| 失业率（%） | 组别 |\n| --- | --- |\n| 第 7.12 组 | 甲 |\n| 16-24 岁 | 乙 |", &[]),
        ]);
    }

    /// 大表格、长段落不能越查越慢
    #[test]
    fn long_chapters_stay_quick() {
        let row = "| 甲县 | 5.12 | 48,210 | 0.081 | 3.1 | 4.2 | 6.3 |\n";
        let table = format!("| 地区 | 失业率（%） | 平均收入（元） | 教育年限 | 甲 | 乙 | 丙 |\n| --- | --- | --- | --- | --- | --- | --- |\n{}", row.repeat(400));
        let text = "其他地方的比例是 7.12%，比上一年高 3.31，和平均收入没有关系，".repeat(400);
        let tall = format!("| 地区 | 失业率（%） | 平均收入（元） |\n| --- | --- | --- |\n{}", "| 甲县 | 5.12 | 48,210 |\n".repeat(12000));
        for (name, md, most) in [("表", table, 5), ("高表", tall, 10), ("段", text, 5)] {
            // 取两次里快的：正巧降频、换到能效核的那次不算
            let took = (0..2).map(|_| { let from = super::super::tests::cpu(); look(&md); super::super::tests::cpu() - from }).min().unwrap();
            eprintln!("{name} {took:?}");
            assert!(took.as_secs() < most, "{name} {took:?}");
        }
    }

    #[test]
    fn tables_read_both_headers() {
        each(&[
            ("| 指标 | 值 |\n| --- | --- |\n| 失业率 | 5.43% |\n| 样本量 | 12,873 |\n| 平均收入（元） | 52,341 |",
                &["miscopied jobs.rate {{m:jobs.rate}}", "unbound sample.n {{m:sample.n}}", "unbound income.mean {{m:income.mean|值}}"]),
            ("| 地区 | 失业率（%） | 总收入（亿元） |\n| --- | --- | --- |\n| 全市 | 5.34 | 12.86 |",
                &["unbound jobs.rate {{m:jobs.rate|值}}", "unbound income.total "]),
            // 数据是元、表头是万元：照抄会大一万倍，不给写法
            ("| 地区 | 平均收入（万元） |\n| --- | --- |\n| 全市 | 5.23 |", &["unbound income.mean "]),
            // 科学计数的指数不能抵掉表头的数量级
            ("| 地区 | 平均收入（万元） |\n| --- | --- |\n| 全市 | 52341e-4 |", &["unbound income.mean "]),
            ("| 地区 | 城乡差距（pp） |\n| --- | --- |\n| 全市 | 3.42 |", &["unbound jobs.gap {{m:jobs.gap|值}}"]),
            ("| 变量 | p 值 |\n| --- | --- |\n| 教育年限 | > 0.05 |", &["miscopied reg.edu_p {{m:reg.edu_p|值}}"]),
            ("| 变量 | 系数 | 标准误 | p 值 |\n| --- | --- | --- | --- |\n| 教育年限 | 0.087 | 0.012 | 0.023 |",
                &["unbound reg.edu {{m:reg.edu}}", "unbound reg.edu_se {{m:reg.edu_se}}", "unbound reg.edu_p {{m:reg.edu_p|值}}"]),
            ("| 变量 | 系数 | p |\n| --- | --- | --- |\n| 性别 | 0.51 | <0.001 |", &["unbound reg.sex_p {{m:reg.sex_p|值}}"]),
            // 行是年份、别的地区：不是同一个数，不说抄错
            ("| 年份 | 失业率（%） |\n| --- | --- |\n| 2021 | 7.12 |\n| 2022 | 6.08 |\n| 2023 | 5.34 |", &["unbound jobs.rate {{m:jobs.rate|值}}"]),
            ("| 地区 | 失业率（%） |\n| --- | --- |\n| 甲县 | 7.12 |\n| 乙县 | 6.08 |", &[]),
            // 张冠李戴
            ("| 指标 | 值 |\n| --- | --- |\n| 失业率 | 61.3% |", &["swapped jobs.rate {{m:jobs.rate}}"]),
            ("| 指标 | 值 |\n| --- | --- |\n| 失业率 | {{m:jobs.rate|值}} |\n| 样本量 | {{m:sample.n}} |", &[]),
        ]);
        let found = look("| 指标 | 值 |\n| --- | --- |\n| 样本量 | {{m:sample.n}} |\n| 失业率 | 5.43% |");
        assert_eq!((found[0].line, found[0].excerpt.as_str()), (4, "失业率 · 值：5.43%"));
    }
}
