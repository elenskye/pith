//! 研究项目的 `metrics.json`：读、舍入成写进 Word 的样子；章节里的占位符 `{{m:键}}`、`{{m:键|值}}`。
//!
//! 舍入全在十进制字符串上做（四舍五入，半数远离零），不经二进制浮点：1.005 取两位是 1.01。
//! 格式只来自 `metrics.json`，占位符没有别的写法（`docs/decisions/report.md`）。

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;
use std::sync::LazyLock;

use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
use regex::Regex;
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde_json::value::RawValue;

use super::Problem;
use super::cite::CITE;
use super::layout::line_at;

/// 小数位最多给几位
const MAX_DECIMALS: u64 = 12;
/// p 值不写 `decimals` 时留几位
const P_DECIMALS: usize = 3;

// ---------- 十进制 ----------

/// 一个十进制数：`digits × 10^-point`。`digits` 没有多余的前导零，零写成 `"0"`、不带负号
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Dec {
    pub(super) neg: bool,
    pub(super) digits: String,
    pub(super) point: i32,
}

impl Dec {
    pub(super) fn new(neg: bool, digits: &str, point: i32) -> Self {
        let digits = digits.trim_start_matches('0');
        if digits.is_empty() {
            return Self { neg: false, digits: "0".into(), point };
        }
        Self { neg, digits: digits.into(), point }
    }

    /// `-12.30`、`1.2e-5`；别的写法是 `None`
    pub(super) fn parse(text: &str) -> Option<Self> {
        let (neg, rest) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        let (mantissa, exp) = match rest.split_once(['e', 'E']) {
            Some((m, e)) => (m, e.parse::<i32>().ok()?),
            None => (rest, 0),
        };
        let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        if int.len() + frac.len() == 0 || !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(Self::new(neg, &format!("{int}{frac}"), i32::try_from(frac.len()).ok()?.checked_sub(exp)?))
    }

    /// 乘 10 的 `n` 次方：只挪小数点
    pub(super) fn shift(&self, n: i32) -> Self {
        Self { point: self.point - n, ..self.clone() }
    }

    /// 取 `places` 位小数，四舍五入、半数远离零
    pub(super) fn round(&self, places: usize) -> Self {
        let places = places as i32;
        if self.point <= places {
            let zeros = "0".repeat((places - self.point) as usize);
            return Self::new(self.neg, &format!("{}{zeros}", self.digits), places);
        }
        let cut = (self.point - places) as usize;
        if cut > self.digits.len() {
            return Self::new(false, "", places);
        }
        let (keep, drop) = self.digits.split_at(self.digits.len() - cut);
        let mut keep: Vec<u8> = std::iter::once(b'0').chain(keep.bytes()).collect();
        if drop.as_bytes()[0] >= b'5' {
            for digit in keep.iter_mut().rev() {
                if *digit < b'9' {
                    *digit += 1;
                    break;
                }
                *digit = b'0';
            }
        }
        Self::new(self.neg, std::str::from_utf8(&keep).unwrap_or_default(), places)
    }

    /// 最短的写法：去掉小数末尾的零
    fn shortest(&self) -> Self {
        let mut out = self.clone();
        while out.point > 0 && (out.digits.ends_with('0') || out.digits.is_empty()) && out.digits != "0" {
            out.digits.pop();
            out.point -= 1;
        }
        if out.digits == "0" {
            out.point = 0;
        }
        out
    }

    /// 不管正负，比大小
    pub(super) fn cmp_abs(&self, other: &Self) -> Ordering {
        // 整数部分的位数（零算最小）
        let whole = |d: &Self| if d.digits == "0" { i32::MIN } else { d.digits.len() as i32 - d.point };
        let digits = |d: &Self| d.digits.trim_end_matches('0').to_string();
        whole(self).cmp(&whole(other)).then_with(|| digits(self).cmp(&digits(other)))
    }

    /// 比 10 的 `-places` 次方小（只用在非负数上）
    fn below(&self, places: usize) -> bool {
        self.digits == "0" || self.digits.len() as i32 <= self.point - places as i32
    }

    fn text(&self, grouped: bool) -> String {
        let (int, frac) = if self.point <= 0 {
            let zeros = if self.digits == "0" { 0 } else { self.point.unsigned_abs() as usize };
            (format!("{}{}", self.digits, "0".repeat(zeros)), String::new())
        } else {
            let point = self.point as usize;
            let padded = format!("{:0>width$}", self.digits, width = point + 1);
            let (int, frac) = padded.split_at(padded.len() - point);
            (int.to_string(), format!(".{frac}"))
        };
        let int = if grouped {
            let first = int.len() % 3;
            let mut parts: Vec<&str> = if first > 0 { vec![&int[..first]] } else { Vec::new() };
            parts.extend((first..int.len()).step_by(3).map(|i| &int[i..i + 3]));
            parts.join(",")
        } else {
            int
        };
        format!("{}{int}{frac}", if self.neg { "-" } else { "" })
    }
}

// ---------- metrics.json ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Number,
    Grouped,
    Percent,
    P,
}

#[derive(Clone, Debug)]
pub(super) struct Metric {
    pub(super) key: String,
    pub(super) value: Dec,
    pub(super) format: Format,
    decimals: Option<usize>,
    pub(super) unit: String,
    pub(super) label: String,
    pub(super) aliases: Vec<String>,
    pub(super) simulated: bool,
}

impl Metric {
    pub(super) fn decimals(&self) -> Option<usize> {
        self.decimals.or((self.format == Format::P).then_some(P_DECIMALS))
    }

    /// 写进 Word 的样子。`bare` 是 `{{m:键|值}}`：不带单位和 `%`，p 值不带 `= `
    pub(super) fn shown(&self, bare: bool) -> String {
        let value = match self.format {
            Format::Percent => self.value.shift(2),
            _ => self.value.clone(),
        };
        if let (Format::P, Some(places)) = (self.format, self.decimals()) {
            let unit = if bare { "" } else { &self.unit };
            return if value.below(places) {
                let least = Dec::new(false, "1", places as i32).text(false);
                format!("<{}{least}{unit}", if bare { "" } else { " " })
            } else {
                format!("{}{}{unit}", if bare { "" } else { "= " }, value.round(places).text(false))
            };
        }
        let value = self.decimals.map_or_else(|| value.shortest(), |places| value.round(places));
        let mut out = value.text(self.format == Format::Grouped);
        if !bare {
            if self.format == Format::Percent {
                out.push('%');
            }
            out.push_str(&self.unit);
        }
        out
    }

    /// 给人看的名字：没写 `label` 用键
    pub(super) fn name(&self) -> &str {
        if self.label.trim().is_empty() { &self.key } else { self.label.trim() }
    }
}

pub(super) type Metrics = BTreeMap<String, Metric>;

/// 一层 JSON：数留着写出来的样子（先过一遍浮点，十进制的舍入就不准了），对象留着重复的键（serde 默认悄悄取后一个）
enum Json<'a> {
    Null,
    Bool(bool),
    Num(&'a str),
    Str(String),
    List(Vec<&'a RawValue>),
    Map(Vec<(String, &'a RawValue)>),
}

struct Pairs<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Pairs<'a> {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Vec<(String, &'de RawValue)>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    out.push(entry);
                }
                Ok(out)
            }
        }
        de.deserialize_map(V).map(Pairs)
    }
}

impl<'a> Json<'a> {
    /// `text` 已经整份解析过一遍，这里不会再出错
    fn open(text: &'a str) -> Self {
        let text = text.trim();
        match text.as_bytes().first() {
            Some(b'{') => serde_json::from_str::<Pairs<'_>>(text).map_or(Json::Null, |pairs| Json::Map(pairs.0)),
            Some(b'[') => serde_json::from_str(text).map_or(Json::Null, Json::List),
            Some(b'"') => serde_json::from_str(text).map_or(Json::Null, Json::Str),
            Some(b't' | b'f') => Json::Bool(text == "true"),
            Some(b'-' | b'0'..=b'9') => Json::Num(text),
            _ => Json::Null,
        }
    }
}

/// 有限的数；指数大到浮点装不下的（`1e999`、`1e-999`）不收
fn number(text: &str) -> Option<Dec> {
    let float: f64 = text.parse().ok()?;
    let exact = Dec::parse(text)?;
    let zero = exact.digits == "0";
    if !float.is_finite() || (float == 0.0 && !zero) {
        return None;
    }
    Some(if zero { Dec::new(false, "0", 0) } else { exact })
}

fn valid_key(key: &str) -> bool {
    static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9_]*(?:\.[a-z0-9][a-z0-9_]*)*$").unwrap());
    KEY.is_match(key)
}

/// 有问题交回全部：（行号, 说明）
pub(super) fn parse(bytes: &[u8]) -> Result<Metrics, Vec<(usize, String)>> {
    let text = std::str::from_utf8(bytes).map_err(|_| vec![(0, "数据文件不是 UTF-8。".to_string())])?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str::<IgnoredAny>(text).map_err(|e| {
        vec![(e.line(), "数据文件不是完整的 JSON（NaN、Infinity 也不收）。".to_string())]
    })?;
    // 切出来的一段在 `text` 里：看它从哪开始就知道在第几行
    let line = |raw: &RawValue| line_at(text, raw.get().as_ptr() as usize - text.as_ptr() as usize);
    let Json::Map(top) = Json::open(text) else {
        return Err(vec![(1, "数据文件的最外层要是一个对象。".into())]);
    };
    let mut bad = Vec::new();
    let mut metrics = None;
    let mut schema = false;
    for (name, raw) in top {
        match (name.as_str(), Json::open(raw.get())) {
            ("schema", Json::Num("1")) if !schema => schema = true,
            ("schema", _) => {
                bad.push((line(raw), "schema 只认一个 1。".into()));
                schema = true;
            }
            ("metrics", Json::Map(entries)) if metrics.is_none() => metrics = Some(entries),
            ("metrics", _) => bad.push((line(raw), "metrics 要是一个对象，只写一处。".into())),
            _ => {}
        }
    }
    if !schema {
        bad.push((0, "数据文件缺少 schema，写 \"schema\": 1。".into()));
    }
    let mut out = Metrics::new();
    let mut seen = BTreeSet::new();
    match metrics {
        None if bad.is_empty() => bad.push((0, "数据文件缺少 metrics。".into())),
        None => {}
        Some(entries) => for (key, raw) in entries {
            if !seen.insert(key.clone()) {
                bad.push((line(raw), format!("键「{key}」重复。")));
                continue;
            }
            if !valid_key(&key) {
                bad.push((line(raw), format!("键「{key}」写法不对：用小写英文、数字、下划线，点分，每段以字母或数字开头。")));
                continue;
            }
            match metric(&key, Json::open(raw.get())) {
                Ok(metric) => {
                    out.insert(key, metric);
                }
                Err(messages) => {
                    let line = line(raw);
                    bad.extend(messages.into_iter().map(|m| (line, format!("键「{key}」：{m}"))));
                }
            }
        },
    }
    if bad.is_empty() { Ok(out) } else { Err(bad) }
}

fn metric(key: &str, value: Json<'_>) -> Result<Metric, Vec<String>> {
    let Json::Map(fields) = value else { return Err(vec!["要是一个对象，至少写 value。".into()]) };
    let mut bad = Vec::new();
    let mut seen = BTreeSet::new();
    let (mut value, mut format, mut decimals) = (None, Format::Number, None);
    let (mut unit, mut label, mut aliases, mut simulated) = (String::new(), String::new(), Vec::new(), false);
    for (name, field) in fields {
        if !seen.insert(name.clone()) {
            bad.push(format!("{name} 重复。"));
            continue;
        }
        match (name.as_str(), Json::open(field.get())) {
            ("value", Json::Num(n)) => match number(n) {
                Some(n) => value = Some(n),
                None => bad.push("value 超出范围。".into()),
            },
            ("value", _) => bad.push("value 要是数。".into()),
            ("format", Json::Str(s)) => match s.as_str() {
                "number" => format = Format::Number,
                "grouped" => format = Format::Grouped,
                "percent" => format = Format::Percent,
                "p" => format = Format::P,
                _ => bad.push("format 只有 number、grouped、percent、p。".into()),
            },
            ("format", _) => bad.push("format 只有 number、grouped、percent、p。".into()),
            ("decimals", Json::Num(n)) if n.parse().is_ok_and(|n: u64| n <= MAX_DECIMALS) => decimals = n.parse().ok(),
            ("decimals", _) => bad.push(format!("decimals 要是 0 到 {MAX_DECIMALS} 的整数。")),
            ("unit", Json::Str(s)) if !s.contains(|c: char| c.is_control()) => unit = s,
            ("unit", _) => bad.push("unit 要是一行文字。".into()),
            ("label", Json::Str(s)) => label = s,
            ("aliases", Json::List(list)) => for alias in list {
                match Json::open(alias.get()) {
                    Json::Str(s) => aliases.push(s),
                    _ => bad.push("aliases 里每一项要是文字。".into()),
                }
            },
            ("aliases", _) => bad.push("aliases 要是一列文字。".into()),
            ("kind" | "source", Json::Str(_)) => {}
            ("label" | "kind" | "source", _) => bad.push(format!("{name} 要是文字。")),
            ("simulated", Json::Bool(b)) => simulated = b,
            ("simulated", _) => bad.push("simulated 要是 true 或 false。".into()),
            _ => {}
        }
    }
    if !seen.contains("value") {
        bad.push("缺少 value。".into());
    }
    if format == Format::P {
        if decimals == Some(0) {
            bad.push("p 值至少留一位小数。".into());
        }
        if value.as_ref().is_some_and(|v: &Dec| v.neg || (!v.below(0) && v.shortest() != Dec::new(false, "1", 0))) {
            bad.push("p 值要在 0 到 1 之间。".into());
        }
    }
    match value {
        Some(value) if bad.is_empty() => Ok(Metric { key: key.into(), value, format, decimals, unit, label, aliases, simulated }),
        _ => {
            if bad.is_empty() {
                bad.push("value 要是有限的数。".into());
            }
            Err(bad)
        }
    }
}

// ---------- 占位符 ----------

/// 像占位符的（写错的也算，好报出来）
static LIKE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{[ \t]*[mM][ \t]*[:：][^{}\r\n]*\}\}").unwrap());
static START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{[ \t]*[mM][ \t]*[:：]").unwrap());

/// 原文里的一处占位符：键、是不是 `|值`；写法不对是 `None`
fn split(raw: &str) -> Option<(&str, bool)> {
    let inner = raw.strip_prefix("{{m:")?.strip_suffix("}}")?;
    let (key, bare) = match inner.split_once('|') {
        Some((key, "值")) => (key.strip_suffix('\\').unwrap_or(key), true),
        Some(_) => return None,
        None => (inner, false),
    };
    valid_key(key).then_some((key, bare))
}

/// 占位符照 `filled`（`键` 或 `键|值` → 填出来的样子）换成那时的字；没填过的留着原样
pub(super) fn rendered(text: &str, filled: &BTreeMap<String, String>) -> String {
    LIKE.replace_all(text, |found: &regex::Captures<'_>| {
        let slot = split(&found[0]).map(|(key, bare)| format!("{key}{}", if bare { "|值" } else { "" }));
        slot.and_then(|slot| filled.get(&slot).cloned()).unwrap_or_else(|| found[0].to_string())
    }).into_owned()
}

/// 解析 Markdown 之前把占位符里的竖线（连同 `\|`）、下划线换成等长的字母：竖线会切开表格，下划线会被当成强调。
/// 换成的字母在这一篇的占位符里都没有出现，所以能照原样换回；字节偏移、行号不变
pub(super) struct Masked<'a> {
    pub(super) text: Cow<'a, str>,
    original: &'a str,
    /// 竖线、竖线前的反斜杠、下划线各换成了哪个字母
    letters: Option<[char; 3]>,
}

impl<'a> Masked<'a> {
    pub(super) fn new(md: &'a str) -> Self {
        let plain = Self { text: Cow::Borrowed(md), original: md, letters: None };
        let hits: Vec<_> = LIKE.find_iter(md).collect();
        if !hits.iter().any(|m| m.as_str().contains(['|', '_'])) {
            return plain;
        }
        let mut free = ('A'..='Z').chain('a'..='z').chain('0'..='9').filter(|c| !hits.iter().any(|m| m.as_str().contains(*c)));
        let (Some(pipe), Some(slash), Some(low)) = (free.next(), free.next(), free.next()) else { return plain };
        let text = LIKE.replace_all(md, |m: &regex::Captures<'_>| {
            m[0].replace("\\|", &format!("{slash}{pipe}")).replace('|', &pipe.to_string()).replace('_', &low.to_string())
        }).into_owned();
        Self { text: Cow::Owned(text), original: md, letters: Some([pipe, slash, low]) }
    }

    /// 这一段的原文
    pub(super) fn raw(&self, range: Range<usize>) -> &'a str {
        &self.original[range]
    }

    /// 解析出来的字里剩下的占位符换回原样（代码、公式、链接地址里的）。表格里的 `\|` 照 Markdown 的规矩就是竖线
    pub(super) fn restore(&self, text: &str, table: bool) -> Option<String> {
        let [pipe, slash, low] = self.letters?;
        match LIKE.replace_all(text, |m: &regex::Captures<'_>| {
            m[0].replace(slash, if table { "" } else { "\\" }).replace(pipe, "|").replace(low, "_")
        }) {
            Cow::Borrowed(_) => None,
            Cow::Owned(s) => Some(s),
        }
    }
}

/// 报告用的数据
pub(super) enum Data {
    /// 大纲里没写「数据」
    None,
    /// 写了但读不了，问题已经列出
    Bad,
    Ready(Loaded),
}

pub(super) struct Loaded {
    /// 大纲里写的路径
    pub(super) path: String,
    pub(super) sha256: String,
    pub(super) metrics: Metrics,
    pub(super) bytes: Vec<u8>,
}

impl Data {
    pub(super) fn ready(&self) -> Option<&Loaded> {
        match self {
            Self::Ready(loaded) => Some(loaded),
            _ => None,
        }
    }
}

/// 正文里要换掉的一处占位符
pub(super) struct Fill {
    pub(super) range: Range<usize>,
    pub(super) text: String,
    /// 前面有反斜杠：照原样写成字
    pub(super) escaped: bool,
}

/// 填值，记下填了哪些
pub(super) struct Filler<'a> {
    data: &'a Data,
    /// 占位符去掉花括号和 `m:`（`键` 或 `键|值`）→ 填出来的样子
    pub(super) used: BTreeMap<String, String>,
    /// 同上，填不了的 → 为什么（键没了、是模拟数据）
    pub(super) lost: BTreeMap<String, &'static str>,
    /// 正文里该填的占位符几处（写错、没写完的也算），填上了几处
    pub(super) slots: usize,
    pub(super) filled: usize,
}

/// 相邻的文字事件合成一段：花括号、方括号可能单独成事件
pub(super) fn text_runs(events: &[(Event<'_>, Range<usize>)]) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    let (mut code, mut address, mut joined) = (false, false, false);
    for (event, span) in events {
        match event {
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::End(TagEnd::CodeBlock) => code = false,
            // `<https://…>`：显示的字就是地址
            Event::Start(Tag::Link { link_type: LinkType::Autolink | LinkType::Email, .. }) => address = true,
            Event::End(TagEnd::Link) => address = false,
            Event::Text(_) if !code && !address => {
                match runs.last_mut().filter(|last| joined && last.end == span.start) {
                    Some(last) => last.end = span.end,
                    None => runs.push(span.clone()),
                }
                joined = true;
                continue;
            }
            _ => {}
        }
        joined = false;
    }
    runs
}

pub(super) fn escaped(md: &str, at: usize) -> bool {
    md.as_bytes()[..at].iter().rev().take_while(|&&b| b == b'\\').count() % 2 != 0
}

impl<'a> Filler<'a> {
    pub(super) fn new(data: &'a Data) -> Self {
        Self { data, used: BTreeMap::new(), lost: BTreeMap::new(), slots: 0, filled: 0 }
    }

    /// 一章里要填的几处，按位置排好。问题带行号进 `problems`；公式里的只提醒
    pub(super) fn scan(
        &mut self, md: &Masked<'_>, events: &[(Event<'_>, Range<usize>)], file: &str,
        problems: &mut Vec<Problem>, warnings: &mut Vec<String>,
    ) -> Vec<Fill> {
        let mut fills = Vec::new();
        for run in text_runs(events) {
            let text = &md.text[run.clone()];
            if !text.contains("{{") {
                continue;
            }
            let cites: Vec<_> = CITE.find_iter(text).map(|m| m.range()).filter(|cite| !escaped(&md.text, run.start + cite.start)).collect();
            let hits: Vec<_> = LIKE.find_iter(text).map(|m| m.range()).collect();
            for at in START.find_iter(text).map(|m| m.start()) {
                if !hits.iter().any(|hit| hit.start == at) && !escaped(&md.text, run.start + at) {
                    self.slots += 1;
                    problems.push(Problem::new(file, line_at(&md.text, run.start + at), "placeholder",
                        "占位符没写完：写成 {{m:键}} 或 {{m:键|值}}，写在一行里。"));
                }
            }
            for hit in hits {
                let range = run.start + hit.start..run.start + hit.end;
                let raw = md.raw(range.clone());
                if escaped(&md.text, range.start) {
                    fills.push(Fill { range, text: raw.into(), escaped: true });
                    continue;
                }
                self.slots += 1;
                let line = line_at(&md.text, range.start);
                if cites.iter().any(|cite| cite.start < hit.start && hit.end <= cite.end) {
                    problems.push(Problem::new(file, line, "placeholder", format!("引用里不能写占位符：{raw}。")));
                } else if let Some(text) = self.value(raw, file, line, problems) {
                    self.filled += 1;
                    fills.push(Fill { range, text, escaped: false });
                }
            }
        }
        for (event, span) in events {
            if let Event::InlineMath(tex) | Event::DisplayMath(tex) = event
                && START.is_match(tex)
            {
                warnings.push(format!("{file} 第 {} 行：公式里的占位符不填值，Word 里会照原样显示，移到公式外面。", line_at(&md.text, span.start)));
            }
        }
        fills
    }

    fn value(&mut self, raw: &str, file: &str, line: usize, problems: &mut Vec<Problem>) -> Option<String> {
        let mut problem = |kind, message, key: Option<&str>| {
            problems.push(Problem { key: key.map(str::to_string), ..Problem::new(file, line, kind, message) });
            None
        };
        let Some((key, bare)) = split(raw) else {
            return problem("placeholder", format!("占位符「{raw}」写法不对：只有 {{{{m:键}}}} 和 {{{{m:键|值}}}}，格式写在数据文件里。"), None);
        };
        let loaded = match self.data {
            Data::None => return problem("placeholder", format!("大纲.md 的头里没写「数据」，填不了 {raw}。"), Some(key)),
            // 数据文件的问题已经列出，不再逐处报
            Data::Bad => return None,
            Data::Ready(loaded) => loaded,
        };
        let slot = format!("{key}{}", if bare { "|值" } else { "" });
        let Some(metric) = loaded.metrics.get(key) else {
            self.lost.insert(slot, "现在的数据里没有");
            return problem("placeholder", format!("数据里没有「{key}」。"), Some(key));
        };
        if metric.simulated {
            self.lost.insert(slot, "现在是模拟数据");
            return problem("simulated", format!("「{key}」是模拟数据，不能写进报告。"), Some(key));
        }
        let shown = metric.shown(bare);
        self.used.insert(slot, shown.clone());
        Some(shown)
    }
}

/// 不填值的地方（大纲的头、参考文献）写了占位符：逐行列出。`first` 是第一行的行号
pub(super) fn forbid(text: &str, first: usize, file: &str, wher: &str, problems: &mut Vec<Problem>) {
    for (i, line) in text.lines().enumerate() {
        if START.is_match(line) {
            problems.push(Problem::new(file, first + i, "placeholder", format!("{wher}不填占位符，直接写字。")));
        }
    }
}

/// 一段字里的一处占位符：（位置, 键）。写错的键是空的
pub(super) type Mark = (Range<usize>, String);

pub(super) fn marks(text: &str, md: &Masked<'_>) -> Vec<Mark> {
    LIKE.find_iter(text).map(|m| {
        let raw = md.restore(m.as_str(), false).unwrap_or_else(|| m.as_str().into());
        (m.range(), split(&raw).map(|(key, _)| key.to_string()).unwrap_or_default())
    }).collect()
}

/// 记录里的一项（`键` 或 `键|值`）照现在的数据写出来；键没了是 `None`
pub(super) fn shown_now(metrics: &Metrics, slot: &str) -> Option<String> {
    let (key, bare) = slot.strip_suffix("|值").map_or((slot, false), |key| (key, true));
    metrics.get(key).map(|metric| metric.shown(bare))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(body: &str) -> Metric {
        parse(format!(r#"{{"schema": 1, "metrics": {{"k": {body}}}}}"#).as_bytes()).unwrap().remove("k").unwrap()
    }

    fn errors(text: &str) -> Vec<String> {
        parse(text.as_bytes()).unwrap_err().into_iter().map(|(_, m)| m).collect()
    }

    #[test]
    fn values_round_on_decimal_text() {
        for (body, full, bare) in [
            (r#"{"value": 1.005, "decimals": 2}"#, "1.01", "1.01"),
            (r#"{"value": 2.675, "decimals": 2}"#, "2.68", "2.68"),
            (r#"{"value": -1.005, "decimals": 2}"#, "-1.01", "-1.01"),
            (r#"{"value": -0.004, "decimals": 2}"#, "0.00", "0.00"),
            (r#"{"value": -0.0}"#, "0", "0"),
            (r#"{"value": 9.996, "decimals": 2}"#, "10.00", "10.00"),
            (r#"{"value": 0.05, "decimals": 1}"#, "0.1", "0.1"),
            (r#"{"value": 0.04, "decimals": 1}"#, "0.0", "0.0"),
            (r#"{"value": 0.0004, "decimals": 1}"#, "0.0", "0.0"),
            (r#"{"value": 3, "decimals": 2}"#, "3.00", "3.00"),
            (r#"{"value": 12.50}"#, "12.5", "12.5"),
            (r#"{"value": 1e-7}"#, "0.0000001", "0.0000001"),
            (r#"{"value": 1.5e3}"#, "1500", "1500"),
            (r#"{"value": 1e21}"#, "1000000000000000000000", "1000000000000000000000"),
            (r#"{"value": 3.214, "decimals": 2, "unit": " 分"}"#, "3.21 分", "3.21"),
            (r#"{"value": 1234567.891, "decimals": 1, "format": "grouped", "unit": "元"}"#, "1,234,567.9元", "1,234,567.9"),
            (r#"{"value": -123456, "format": "grouped"}"#, "-123,456", "-123,456"),
            (r#"{"value": 999, "format": "grouped"}"#, "999", "999"),
            (r#"{"value": 0.1234, "format": "percent"}"#, "12.34%", "12.34"),
            (r#"{"value": 0.01005, "decimals": 2, "format": "percent"}"#, "1.01%", "1.01"),
            (r#"{"value": 1, "format": "percent"}"#, "100%", "100"),
            (r#"{"value": 0.29, "format": "percent", "decimals": 0}"#, "29%", "29"),
            (r#"{"value": 0.0234, "format": "p"}"#, "= 0.023", "0.023"),
            (r#"{"value": 0.0009996, "format": "p"}"#, "< 0.001", "<0.001"),
            (r#"{"value": 0.001, "format": "p"}"#, "= 0.001", "0.001"),
            (r#"{"value": 0, "format": "p", "decimals": 2}"#, "< 0.01", "<0.01"),
            (r#"{"value": 1.0, "format": "p"}"#, "= 1.000", "1.000"),
            // 浮点装不下的位数也照写的来
            (r#"{"value": 1.00499999999999999, "decimals": 2}"#, "1.00", "1.00"),
            (r#"{"value": 1.49999999999999999, "decimals": 0}"#, "1", "1"),
            (r#"{"value": 12345678901234567890123}"#, "12345678901234567890123", "12345678901234567890123"),
            (r#"{"value": 0e999999999, "decimals": 1}"#, "0.0", "0.0"),
        ] {
            let metric = one(body);
            assert_eq!((metric.shown(false).as_str(), metric.shown(true).as_str()), (full, bare), "{body}");
        }
    }

    #[test]
    fn data_files_list_every_bad_key() {
        let text = r#"{"schema": 1, "metrics": {
            "a": {"value": 1},
            "a": {"value": 2},
            "Bad": {"value": 1},
            "b._x": {"value": 1},
            "c": {"value": "3"},
            "d": {"value": 1, "decimals": 1.5, "unit": null},
            "e": {"label": "缺值"},
            "f": {"value": 2, "format": "p"},
            "g": {"value": 1, "value": 2},
            "h": {"value": 1, "aliases": ["x", 1], "simulated": "yes", "以后加的": [1]}
        }}"#;
        let bad = parse(text.as_bytes()).unwrap_err();
        assert_eq!(bad[0], (3, "键「a」重复。".into()));
        for (line, needle) in [(4, "「Bad」写法"), (5, "「b._x」写法"), (6, "「c」：value 要是数"), (7, "decimals"), (7, "unit"), (8, "缺少 value"), (9, "0 到 1"), (10, "value 重复"), (11, "aliases"), (11, "simulated")] {
            assert!(bad.iter().any(|(at, m)| *at == line && m.contains(needle)), "{needle}：{bad:?}");
        }
        assert_eq!(bad.len(), 11, "{bad:?}");
        assert!(errors(r#"{"metrics": {}}"#)[0].contains("schema"));
        assert!(errors(r#"{"schema": 2, "metrics": {}}"#)[0].contains("schema"));
        assert!(errors(r#"{"schema": 1}"#)[0].contains("缺少 metrics"));
        assert!(errors(r#"{"schema": 1, "metrics": {"a": {"value": NaN}}}"#)[0].contains("NaN"));
        assert!(errors(r#"{"schema": 1, "metrics": {"a": {"value": 1e999}}}"#)[0].contains("超出范围"));
        assert!(errors("[]")[0].contains("最外层"));
        // 不认识的字段放过
        assert!(parse(br#"{"schema": 1, "note": "x", "metrics": {"a.b_2": {"value": 1, "more": {}}}}"#).is_ok());
    }

    #[test]
    fn masks_keep_offsets_and_come_back() {
        let md = "| `{{m:a_b|值}}` | {{m:a_b\\|值}} |";
        let masked = Masked::new(md);
        assert_eq!(masked.text.len(), md.len());
        assert_eq!(masked.text.matches('|').count(), 3);
        assert!(!masked.text.contains('_'));
        assert_eq!(masked.restore(&masked.text, false).unwrap(), md);
        assert_eq!(masked.restore(&masked.text, true).unwrap(), md.replace("\\|", "|"));
        assert!(matches!(Masked::new("| a_b | c |").text, Cow::Borrowed(_)));
    }
}
