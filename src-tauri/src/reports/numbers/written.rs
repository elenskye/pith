//! 从一个位置读出写着的数：负号、数字、指数、百分号和数量级。核对手写数字（`numbers.rs`）和提交稿对照基准（`against.rs`）
//! 都从这里读，不各写一套：写法的组合太多，两边分开补，总有一边漏。
//!
//! 横线算不算负号常常说不准，照实交回有多说不准（[`Minus`]），由两边各自取舍。`text` 都是 `normalize` 过的。

use std::sync::LazyLock;

use regex::Regex;

use super::{OPAQUE, is_points, tail, unit_scale};

/// `against.rs` 里占位符占的位置：排出来是一个数。`numbers.rs` 里占位符是原样的 `{{…}}`
pub(in crate::reports) const FILLED: char = '\u{fffb}';

/// 当负号用的横线。全角的、U+2212、不断行的已经由 `normalize` 换成了 `-`
pub(in crate::reports) const DASHES: [char; 2] = ['-', '–'];

regex!(MULTI, r"^\d+(?:\.\d+){2,}");
regex!(GROUPED, r"^\d{1,3}(?:,\d{3})+");
regex!(PLAIN, r"^(?:\d+(?:\.\d+)?|\.\d+)");
regex!(FRACTION, r"^\.\d+");
regex!(EXPONENT, r"^[eEｅＥ]([+\-–]?\d{1,3})");
const POWER: &str = r"(?:\^\s*(?:\{\s*([+\-–]?\s*\d{1,3})\s*\}|\(\s*([+\-–]?\s*\d{1,3})\s*\)|([+\-–]?\s*\d{1,3}))|([⁺⁻]?[⁰¹²³⁴⁵⁶⁷⁸⁹]{1,3}))";
static TIMES_TEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^\s*[×xX*]\s*10\s*{POWER}")).unwrap());
static POWER_OF_TEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^{POWER}")).unwrap());

/// 数后面常跟的单位：两个数中间隔着它，横线才可能是连接号（「3 月-5 月」「5 mg-8 mg」）
const UNIT: &str = r"(?:[%‰]|[年月日号时分秒天周岁元人名位户件次例倍成万亿千百个点章节页期米里克斤吨升顷亩钟度平方立公毫厘微纳小美欧港摄氏华瓦兆吉英寸尺韩镑民币]{1,4}|[A-Za-zμµ°℃℉][A-Za-zμ/·²³]{0,11})";
static COUNTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(
    r"(?:(?:[\d⁰¹²³⁴⁵⁶⁷⁸⁹{FILLED}]|\}}\}})\s*(?P<unit>{UNIT})?|[一二三四五六七八九十](?P<said>{UNIT}))$"
)).unwrap());
/// 前面有个数（或公式），隔着连接的词
static RANGED: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(
    r"[\d{FILLED}{OPAQUE}⁰¹²³⁴⁵⁶⁷⁸⁹]\s*{UNIT}?\s*(?:--|-|–|—|~|～|至|到|to)\s*$"
)).unwrap());
// 前面那个数自己是负的：「-5--3」
static NEGATIVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(
    r"(?:(?:^|[^0-9A-Za-z%)）\]])[-–]|负)\s?(?:[\d.,]+(?:[eE][+\-–]?\d+)?|{FILLED})\s?{UNIT}?$"
)).unwrap());
// `{{m:a}}e-3`：占位符后面的指数
static MANTISSA: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?:\d|{FILLED}|\}}\}})[eEｅＥ]$")).unwrap());
// 后面该接一个值的：`为 - 0.12`、`[0.1, - 0.12`。「创新行为 - 5.3%」「总和 - 5.3%」的横线是破折号
regex!(EXPECTS_VALUE, r"(?i)(?:(?:^|[^行])为|大约|\d[%‰)）]?\s*[和与]|[是于至到从、，,:：=≈±<>≤≥(（\[~～]|\b(?:was|is|were|are|be|of|to|from|by|at|and|about|around|approximately|equals?|between))$");
// 一般的字：前面没有数的汉字（「5 公里」不算）、三个字母以上的词（`A`、`20 years` 不算）
regex!(PLAIN_WORD, r"(?:(?:^|[^\d\s\p{Han}])\s*\p{Han}+|\p{Han}{4,}|(?:^|[^\d\s]\s+|[^\w\s])[A-Za-z]{3,})$");

/// 数前面的横线是不是负号
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::reports) enum Minus {
    /// 没有横线，或者是连接号、列表符
    No,
    /// 多半是破折号、减号：「创新行为 - 5.3%」「A − 0.5」
    Unsure,
    /// 多半是负号，也可能是区间：「3 -5%」、公式和右括号后面紧挨着的
    Likely,
    Yes,
}

/// 一段字，和认负号要知道的
pub(in crate::reports) struct Line<'a> {
    pub(in crate::reports) text: &'a str,
    /// 表格的一格、列表的一条：开头的横线不会是列表符
    pub(in crate::reports) open: bool,
    /// 这个位置的横线在原文里是不是 U+2212
    pub(in crate::reports) math: &'a dyn Fn(usize) -> bool,
    /// 紧跟在指数后面的字母是不是单位；不是的（`5e3ab7`）当编号
    pub(in crate::reports) unit: &'a dyn Fn(&str) -> bool,
}

pub(in crate::reports) struct Written {
    /// 去掉千分位的数字，不含指数
    pub(in crate::reports) mantissa: String,
    pub(in crate::reports) grouped: bool,
    pub(in crate::reports) exponent: i32,
    pub(in crate::reports) sci: bool,
    pub(in crate::reports) minus: Minus,
    /// 数字前面还有「百分之」的，从那儿起；横线不算
    pub(in crate::reports) start: usize,
    /// 连后面的数量级
    pub(in crate::reports) end: usize,
    /// 数量级：`%` 是 -2，`万` 是 4
    pub(in crate::reports) scale: i32,
    pub(in crate::reports) percent: bool,
    /// 说的是百分点，不是百分数
    pub(in crate::reports) points: bool,
    /// 数量级写在数后面
    pub(in crate::reports) own: bool,
}

/// `at` 处是不是一个数的开头。`.05` 的点前面是字母、数字的是句点（`Fig.3`）
pub(in crate::reports) fn begins(text: &str, at: usize) -> bool {
    let rest = &text[at..];
    rest.starts_with(|c: char| c.is_ascii_digit()) || FRACTION.is_match(rest) && !text[..at].ends_with(|c: char| c.is_ascii_alphanumeric())
}

/// `3.2.1` 这种不是一个数的，到哪儿结束
pub(in crate::reports) fn chain(text: &str, at: usize) -> Option<usize> {
    MULTI.find(&text[at..]).map(|m| at + m.end())
}

fn power(m: &regex::Captures<'_>) -> i32 {
    m.iter().skip(1).flatten().next().and_then(|m| superscript(m.as_str())).unwrap_or(0)
}

fn superscript(text: &str) -> Option<i32> {
    text.chars().filter(|c| !c.is_whitespace()).map(|c| match c {
        '⁺' => '+',
        '⁻' | '–' => '-',
        '¹' => '1',
        '²' => '2',
        '³' => '3',
        '⁰' | '⁴'..='⁹' => char::from(b'0' + (c as u32 - '⁰' as u32) as u8),
        c => c,
    }).collect::<String>().parse().ok()
}

impl Line<'_> {
    /// 读 `at` 处的数（[`begins`] 过、不是 [`chain`]）
    pub(in crate::reports) fn read(&self, at: usize) -> Written {
        let (before, rest) = (&self.text[..at], &self.text[at..]);
        let digit = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
        let grouped = GROUPED.find(rest).filter(|m| !digit(&rest[m.end()..]));
        let mut len = grouped.or_else(|| PLAIN.find(rest)).map_or(1, |m| m.end());
        if grouped.is_some() && let Some(m) = FRACTION.find(&rest[len..]) {
            len += m.end();
        }
        let mut mantissa = rest[..len].replace(',', "");
        let (mut exponent, mut sci) = (0, true);
        // `1.23e-3mg/L`：后面紧跟着字母的，是单位才认
        if let Some(m) = EXPONENT.captures(&rest[len..]).filter(|m| {
            let next = &rest[len + m[0].len()..];
            !digit(next) && (!next.starts_with(|c: char| c.is_ascii_alphabetic()) || (self.unit)(next))
        }) {
            exponent = power(&m);
            len += m[0].len();
        } else if let Some(m) = TIMES_TEN.captures(&rest[len..]) {
            exponent = power(&m);
            len += m[0].len();
        } else if mantissa == "10" && let Some(m) = POWER_OF_TEN.captures(&rest[len..]) {
            (mantissa, exponent) = ("1".into(), power(&m));
            len += m[0].len();
        } else {
            sci = false;
        }
        let mut end = at + len;
        let unit = self.text[end..].trim_start();
        let (mut scale, mut percent, wide) = unit_scale(unit);
        let own = wide > 0;
        // 「百分之 5.34」：整个算这个数
        let head = before.trim_end().strip_suffix("百分之").filter(|_| !own);
        if head.is_some() {
            (scale, percent) = (-2, true);
        }
        let mut minus = self.minus(at, end);
        // 「-百分之 5」「-¥300」
        let front = head.unwrap_or(before).trim_end_matches(['¥', '￥', '$', '€', '£']);
        if minus == Minus::No && front.len() < before.len() {
            minus = self.minus(front.len(), end);
        }
        if own {
            end = self.text.len() - unit.len() + wide;
        }
        Written { mantissa, grouped: grouped.is_some(), exponent, sci, minus, start: head.map_or(at, str::len), end, scale, percent, points: own && is_points(&unit[..wide]), own }
    }

    /// `at` 处的数、占位符前面的横线。`end`：它（不带单位）到哪儿结束
    pub(in crate::reports) fn minus(&self, at: usize, end: usize) -> Minus {
        let before = self.text[..at].trim_end();
        // 「系数为负 0.12」
        if let Some(left) = before.strip_suffix('负') {
            return if left.ends_with(BURDEN) { Minus::No } else { Minus::Yes };
        }
        let Some(left) = before.strip_suffix(DASHES) else { return Minus::No };
        let glued = before.len() == at;
        // 「-5--3」「-5–-3」：前一条是连接号，后一条是负号；「3--5」是 LaTeX 的连接号
        let inner = left.trim_end_matches(DASHES);
        if inner.len() < left.len() {
            // 「-5℃ -- 3℃」：两边都空着的是一个连接号
            let alone = !glued && inner.ends_with(char::is_whitespace);
            let inner = tail(inner.trim_end());
            let joined = COUNTED.is_match(inner) || inner.ends_with(closes) || inner.ends_with(|c: char| c.is_ascii_alphanumeric());
            let second = !alone && (left.ends_with('–') && before.ends_with('-') || NEGATIVE.is_match(inner));
            return if !joined || second { Minus::Yes } else { Minus::No };
        }
        let ahead = left.trim_end();
        let apart = ahead.len() < left.len();
        if ahead.is_empty() {
            // 开头隔着空格的多半是列表符；U+2212 很少拿来当列表符，说不准
            return if glued || self.open || !self.text.chars().any(char::is_alphabetic) { Minus::Yes }
                else if (self.math)(left.len()) { Minus::Unsure } else { Minus::No };
        }
        let near = tail(ahead);
        if glued && !apart && near.ends_with(|c: char| c.is_ascii_alphabetic()) {
            // `COVID-19`
            return if MANTISSA.is_match(near) { Minus::Yes } else { Minus::No };
        }
        if near.ends_with(['-', '–', '—']) || EXPECTS_VALUE.is_match(near) {
            return Minus::Yes;
        }
        let doubt = if glued { Minus::Likely } else { Minus::Unsure };
        if let Some(m) = COUNTED.captures(near) {
            let (unit, after) = (m.name("unit").or(m.name("said")).map(|m| m.as_str()), self.text[end..].trim_start());
            // 「3 月-5 月」两边单位一样，「5 月-2024 年」都是日期；「2023 年-0.12%」就说不准
            let range = unit.is_none_or(|unit| after.starts_with(unit) || unit.ends_with(DATE) && after.starts_with(DATE));
            return if range && !(glued && (apart || near.ends_with(FILLED))) { Minus::No } else { doubt };
        }
        if near.ends_with(closes) {
            return doubt;
        }
        match glued {
            true if apart || before.ends_with('-') => Minus::Yes,
            false if (self.math)(left.len()) && PLAIN_WORD.is_match(near) => Minus::Yes,
            _ => Minus::Unsure,
        }
    }
}

/// 「正负 0.5」「担负 3 项」「胜负 3 比 2」：不是负号
const BURDEN: [char; 10] = ['正', '担', '肩', '背', '自', '抱', '胜', '欠', '不', '应'];
const DATE: [char; 4] = ['年', '月', '日', '号'];

/// 右括号、引用、公式：后面的横线多半是连接号、减号
fn closes(c: char) -> bool {
    matches!(c, ')' | '）' | ']' | '}' | OPAQUE | FILLED)
}

/// 这个位置和前一个数、公式、占位符之间是「-、至、到」这类
pub(in crate::reports) fn ranged(before: &str) -> bool {
    RANGED.is_match(tail(before))
}

/// 去掉末尾的负号
pub(in crate::reports) fn undashed(before: &str) -> &str {
    let before = before.trim_end();
    before.strip_suffix('负').unwrap_or_else(|| before.trim_end_matches(DASHES))
}
