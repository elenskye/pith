//! `spec.json`：一份实验的声明（格式见 docs/schema.md「实验的文件」）。
//! 读进来逐项核对，问题带着位置一次列全；写盘的字只从这里的类型化结构来，键序固定。

use std::collections::BTreeSet;

use serde::ser::{SerializeMap, Serializer};
use serde::Serialize;
use serde_json::{Map, Value};

/// 参数取值、步骤和轮次、随机序列、比较规则、画布函数的签名都归它管；改了这些就升
pub(crate) const API: u64 = 1;
pub(super) const SPEC_BYTES: usize = 64 * 1024;
/// 出处的 `ref` 最多几个字
pub(super) const REF_CHARS: usize = 300;
const ID_CHARS: usize = 32;
const SCENE_CHARS: usize = 240;
/// 一个数值参数最多分这么多档
const NOTCHES: f64 = 10_000.0;

/// 数：整数写成 `5`，不写 `5.0`
fn number<S: Serializer>(n: &f64, s: S) -> Result<S::Ok, S::Error> {
    if n.fract() == 0.0 && n.abs() < 9e15 { s.serialize_i64(*n as i64) } else { s.serialize_f64(*n) }
}

fn some_number<S: Serializer>(n: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match n {
        Some(n) => number(n, s),
        None => s.serialize_none(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Scalar {
    Num(f64),
    Bool(bool),
    Text(String),
}

impl Serialize for Scalar {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Num(n) => number(n, s),
            Self::Bool(b) => s.serialize_bool(*b),
            Self::Text(t) => s.serialize_str(t),
        }
    }
}

impl std::fmt::Display for Scalar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Num(n) => write!(f, "{n}"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Text(t) => write!(f, "{t}"),
        }
    }
}

/// 一组参数值，顺序照 `params`
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Values(pub Vec<(String, Scalar)>);

impl Values {
    pub fn get(&self, id: &str) -> Option<&Scalar> {
        self.0.iter().find(|(k, _)| k == id).map(|(_, v)| v)
    }

    pub fn set(&mut self, id: &str, value: Scalar) {
        match self.0.iter_mut().find(|(k, _)| k == id) {
            Some((_, v)) => *v = value,
            None => self.0.push((id.into(), value)),
        }
    }

    /// 盖上另一组
    pub fn over(mut self, other: &Values) -> Self {
        for (k, v) in &other.0 {
            self.set(k, v.clone());
        }
        self
    }
}

impl Serialize for Values {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    /// 调参
    Tune,
    /// 分步
    Steps,
    /// 推演
    Rounds,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(crate) enum Dial {
    Slider(Range),
    Stepper(Range),
    Toggle { default: bool },
    Choice { options: Vec<Choice>, default: String },
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Range {
    #[serde(serialize_with = "number")]
    pub min: f64,
    #[serde(serialize_with = "number")]
    pub max: f64,
    #[serde(serialize_with = "number")]
    pub step: f64,
    #[serde(serialize_with = "number")]
    pub default: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unit: String,
}

/// 小数位数（照最短写法）
fn decimals(n: f64) -> usize {
    n.to_string().split_once('.').map_or(0, |(_, d)| d.len())
}

impl Range {
    /// 第一档是 0，最后一档的号
    pub fn last(&self) -> u32 {
        ((self.max - self.min) / self.step).round() as u32
    }

    /// 第 `k` 档的值：`min + k × step`，四舍五入到 `min`、`step` 里较长的小数位。两边（Rust、JS 的 toFixed）照同一条算
    pub fn at(&self, k: u32) -> f64 {
        let digits = decimals(self.min).max(decimals(self.step));
        let n: f64 = format!("{:.digits$}", self.min + f64::from(k) * self.step).parse().unwrap_or(self.min);
        if n == 0.0 { 0.0 } else { n }
    }

    /// 是哪一档；不在档上是 None
    pub fn notch(&self, n: f64) -> Option<u32> {
        let k = (n - self.min) / self.step;
        (k.is_finite() && k > -0.5 && k.round() <= f64::from(self.last()) && (k - k.round()).abs() <= 1e-6).then(|| k.round() as u32)
    }

    /// 从 `from` 档到 `to` 档均匀取最多 `most` 档，两头都在
    pub fn spread(from: u32, to: u32, most: u32) -> Vec<u32> {
        let (span, parts) = (to - from, most - 1);
        if span < parts {
            return (from..=to).collect();
        }
        (0..=parts).map(|i| from + (u64::from(span) * u64::from(i) / u64::from(parts)) as u32).collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Param {
    pub id: String,
    pub label: String,
    #[serde(flatten)]
    pub dial: Dial,
}

impl Param {
    pub fn default(&self) -> Scalar {
        match &self.dial {
            Dial::Slider(r) | Dial::Stepper(r) => Scalar::Num(r.default),
            Dial::Toggle { default } => Scalar::Bool(*default),
            Dial::Choice { default, .. } => Scalar::Text(default.clone()),
        }
    }

    pub fn range(&self) -> Option<&Range> {
        match &self.dial {
            Dial::Slider(r) | Dial::Stepper(r) => Some(r),
            _ => None,
        }
    }

    /// 两头（数）、两边（开关）、每个选项；数另取中间三档，专看两头相同、中间不同的
    pub fn spots(&self) -> Vec<Scalar> {
        match &self.dial {
            Dial::Slider(r) | Dial::Stepper(r) => Range::spread(0, r.last(), 5).into_iter().map(|k| Scalar::Num(r.at(k))).collect(),
            Dial::Toggle { .. } => vec![Scalar::Bool(false), Scalar::Bool(true)],
            Dial::Choice { options, .. } => options.iter().map(|o| Scalar::Text(o.value.clone())).collect(),
        }
    }

    /// 核对一个值，合规的交回归好档的
    pub fn accept(&self, value: &Value) -> Result<Scalar, String> {
        match &self.dial {
            Dial::Slider(r) | Dial::Stepper(r) => {
                let n = value.as_f64().ok_or("要是一个数")?;
                r.notch(n).map(|k| Scalar::Num(r.at(k)))
                    .ok_or_else(|| format!("{n} 不在档上：从 {} 到 {}，每档 {}", r.min, r.max, r.step))
            }
            Dial::Toggle { .. } => value.as_bool().map(Scalar::Bool).ok_or_else(|| "要是 true 或 false".into()),
            Dial::Choice { options, .. } => {
                let text = value.as_str().ok_or("要是一个选项的 value")?;
                if options.iter().any(|o| o.value == text) {
                    Ok(Scalar::Text(text.into()))
                } else {
                    Err(format!("没有「{text}」这个选项"))
                }
            }
        }
    }

    /// 画布里 `data-set="参数=值"` 的值，写法是字
    pub fn accept_text(&self, text: &str) -> Result<Scalar, String> {
        let value = match &self.dial {
            Dial::Choice { .. } => Value::String(text.into()),
            _ => serde_json::from_str(text).unwrap_or(Value::Null),
        };
        self.accept(&value)
    }
}

/// 原文出处：`ref`（原文段落号、网页段落号、笔记双链），或者附件、本机文件加物理页码（还没切段的 PDF）
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct Anchor {
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub quote: String,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Intent {
    pub vars: Vec<String>,
    pub expect: String,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Preset {
    pub label: String,
    pub values: Values,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Step {
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<String>,
    /// 停在这一步时盖住参数区的值，不带到别的步
    #[serde(skip_serializing_if = "no_values")]
    pub values: Values,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<String>,
}

fn no_values(v: &Values) -> bool {
    v.0.is_empty()
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Rounds {
    /// 一次跑到第几轮停
    pub default: u32,
    /// 最多能推到第几轮
    pub max: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum From {
    Source,
    Simplified,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Assumption {
    pub from: From,
    pub text: String,
    /// 第几条出处（从 1 起）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Op {
    Eq,
    Approx,
    Gt,
    Gte,
    Lt,
    Lte,
    Between,
    Sum,
    Rises,
    Falls,
}

const OPS: [(&str, Op); 10] = [
    ("eq", Op::Eq), ("approx", Op::Approx), ("gt", Op::Gt), ("gte", Op::Gte), ("lt", Op::Lt), ("lte", Op::Lte),
    ("between", Op::Between), ("sum", Op::Sum), ("rises", Op::Rises), ("falls", Op::Falls),
];

/// `approx`、`sum` 没写 `tol` 时
pub(super) const TOL: f64 = 1e-6;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Case {
    #[serde(skip_serializing_if = "no_values")]
    pub values: Values,
    /// 分步型：看哪一步（从 0 起），没写是最后一步
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<usize>,
    /// 推演型：看第几轮（0 是开局），没写是 `rounds.default`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    pub op: Op,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub than: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "some_number")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "some_number")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "some_number")]
    pub tol: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub param: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "some_number")]
    pub from: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "some_number")]
    pub to: Option<f64>,
}

impl Case {
    /// 要从 `state` 里取的路径
    pub fn wants(&self) -> Vec<&str> {
        self.path.iter().chain(&self.paths).chain(&self.than).map(String::as_str).collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Invariant {
    pub rule: String,
    pub cases: Vec<Case>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Spec {
    pub api: u64,
    /// Pith 发的，改名、改内容都不变
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub title: String,
    pub kind: Kind,
    /// 谁、在哪、碰到什么事（3.7.2 起新写的必有，以前的是空的）
    #[serde(skip_serializing_if = "String::is_empty")]
    pub scene: String,
    pub goal: String,
    pub intent: Intent,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub anchor: Vec<Anchor>,
    pub params: Vec<Param>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<Preset>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rounds: Option<Rounds>,
    pub assumptions: Vec<Assumption>,
    pub seed: u32,
    pub invariants: Vec<Invariant>,
}

impl Spec {
    pub fn param(&self, id: &str) -> Option<&Param> {
        self.params.iter().find(|p| p.id == id)
    }

    pub fn defaults(&self) -> Values {
        Values(self.params.iter().map(|p| (p.id.clone(), p.default())).collect())
    }

    /// 真交给画布的一组：默认值，盖上给的，停在某一步时再盖上那一步写的
    pub fn values(&self, given: &Values, step: Option<usize>) -> Values {
        let values = self.defaults().over(given);
        match step.and_then(|i| self.steps.get(i)) {
            Some(step) => values.over(&step.values),
            None => values,
        }
    }

    /// 写给人看的一组：`学习率 0.3，噪声 开，第 3 步`
    pub fn say(&self, values: &Values, step: Option<usize>, round: Option<u32>) -> String {
        let mut out: Vec<String> = values.0.iter().filter_map(|(id, value)| {
            let param = self.param(id)?;
            let shown = match (&param.dial, value) {
                (Dial::Slider(r) | Dial::Stepper(r), Scalar::Num(n)) => with_unit(*n, &r.unit),
                (Dial::Choice { options, .. }, Scalar::Text(t)) => options.iter().find(|o| o.value == *t)?.label.clone(),
                (_, Scalar::Bool(on)) => if *on { "开" } else { "关" }.into(),
                (_, value) => value.to_string(),
            };
            Some(format!("{} {shown}", param.label))
        }).collect();
        out.extend(step.map(|n| format!("第 {} 步", n + 1)));
        out.extend(round.map(|n| format!("第 {n} 轮")));
        out.join("，")
    }

    /// 写盘的字
    pub fn text(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("实验的声明能写成 JSON");
        text.push('\n');
        text
    }
}

/// 数带单位，写法和外壳一样
pub(super) fn with_unit(n: f64, unit: &str) -> String {
    format!("{n}{unit}")
}

/// 一处问题：在哪（`params.0.min`）、怎么了
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Wrong {
    pub at: String,
    pub message: String,
}

/// 逐项读，问题攒着
#[derive(Default)]
struct Reader {
    wrong: Vec<Wrong>,
}

/// 一个对象和它的位置
struct Node<'a> {
    at: String,
    map: &'a Map<String, Value>,
}

impl Node<'_> {
    fn under(&self, key: &str) -> String {
        if self.at.is_empty() { key.into() } else { format!("{}.{key}", self.at) }
    }

    fn has(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }
}

impl Reader {
    fn say(&mut self, at: impl Into<String>, message: impl Into<String>) {
        self.wrong.push(Wrong { at: at.into(), message: message.into() });
    }

    fn node<'a>(&mut self, value: &'a Value, at: String, keys: &[&str]) -> Option<Node<'a>> {
        let Some(map) = value.as_object() else {
            self.say(at, "要是一个对象");
            return None;
        };
        let node = Node { at, map };
        for key in map.keys().filter(|k| !keys.contains(&k.as_str())) {
            self.say(node.under(key), format!("没有这一项，这里能写：{}", keys.join("、")));
        }
        Some(node)
    }

    /// 一段字：去掉两头空白，不空、不超过 `most` 字
    fn text(&mut self, node: &Node, key: &str, most: usize) -> String {
        let at = node.under(key);
        match node.map.get(key) {
            None => self.say(at, "没写"),
            Some(value) => match value.as_str().map(str::trim) {
                None => self.say(at, "要是一段字"),
                Some("") => self.say(at, "是空的"),
                Some(text) if text.chars().count() > most => self.say(at, format!("最多 {most} 字")),
                Some(text) => return text.into(),
            },
        }
        String::new()
    }

    fn maybe_text(&mut self, node: &Node, key: &str, most: usize) -> String {
        match node.map.get(key) {
            None => String::new(),
            Some(Value::String(s)) if s.trim().is_empty() => String::new(),
            Some(_) => self.text(node, key, most),
        }
    }

    fn number(&mut self, node: &Node, key: &str) -> Option<f64> {
        let n = node.map.get(key).and_then(Value::as_f64).filter(|n| n.abs() <= 1e12);
        if n.is_none() {
            self.say(node.under(key), if node.has(key) { "要是一个数" } else { "没写" });
        }
        n
    }

    fn maybe_number(&mut self, node: &Node, key: &str) -> Option<f64> {
        if node.has(key) { self.number(node, key) } else { None }
    }

    fn whole(&mut self, node: &Node, key: &str, from: u64, to: u64) -> Option<u64> {
        let n = node.map.get(key).and_then(|v| v.as_u64().or_else(|| v.as_f64().filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n < 9e15).map(|n| n as u64)))
            .filter(|n| (from..=to).contains(n));
        if n.is_none() {
            self.say(node.under(key), if node.has(key) { format!("要是 {from} 到 {to} 的整数") } else { "没写".into() });
        }
        n
    }

    fn maybe_whole(&mut self, node: &Node, key: &str, from: u64, to: u64) -> Option<u64> {
        if node.has(key) { self.whole(node, key, from, to) } else { None }
    }

    /// 一组东西，几个到几个
    fn list<'a>(&mut self, node: &Node<'a>, key: &str, from: usize, to: usize) -> Vec<(String, &'a Value)> {
        let at = node.under(key);
        let list = match node.map.get(key) {
            None if from == 0 => return Vec::new(),
            None => {
                self.say(at, "没写");
                return Vec::new();
            }
            Some(Value::Array(list)) => list,
            Some(_) => {
                self.say(at, "要是一个数组");
                return Vec::new();
            }
        };
        if !(from..=to).contains(&list.len()) {
            self.say(at.clone(), format!("有 {} 个，要 {from} 到 {to} 个", list.len()));
        }
        list.iter().take(to).enumerate().map(|(i, v)| (format!("{at}.{i}"), v)).collect()
    }

    fn texts(&mut self, node: &Node, key: &str, to: usize, most: usize) -> Vec<String> {
        self.list(node, key, 0, to).into_iter().filter_map(|(at, v)| match v.as_str().map(str::trim) {
            Some(text) if !text.is_empty() && text.chars().count() <= most => Some(text.to_string()),
            _ => {
                self.say(at, format!("要是一段不超过 {most} 字的字"));
                None
            }
        }).collect()
    }

    fn values(&mut self, node: &Node, params: &[Param]) -> Values {
        let at = node.under("values");
        let Some(value) = node.map.get("values") else { return Values::default() };
        let Some(map) = value.as_object() else {
            self.say(at, "要是一个对象：参数的 id 对着它的值");
            return Values::default();
        };
        for key in map.keys().filter(|k| !params.iter().any(|p| p.id == **k)) {
            self.say(format!("{at}.{key}"), "没有这个参数");
        }
        let mut out = Values::default();
        for param in params {
            match map.get(&param.id).map(|v| param.accept(v)) {
                None => {}
                Some(Ok(v)) => out.0.push((param.id.clone(), v)),
                Some(Err(e)) => self.say(format!("{at}.{}", param.id), e),
            }
        }
        out
    }

    fn range(&mut self, node: &Node, whole: bool) -> Option<Range> {
        let (min, max, step, default) = (self.number(node, "min"), self.number(node, "max"), self.number(node, "step"), self.number(node, "default"));
        let unit = self.maybe_text(node, "unit", 12);
        let (min, max, step, default) = (min?, max?, step?, default?);
        if whole && [min, max, step, default].iter().any(|n| n.fract() != 0.0) {
            self.say(node.at.clone(), "stepper 只收整数，小数用 slider");
            return None;
        }
        if step <= 0.0 || max <= min {
            self.say(node.at.clone(), "min 要小于 max，step 要大于 0");
            return None;
        }
        let notches = (max - min) / step;
        if decimals(step) > 9 || decimals(min) > 9 || notches > NOTCHES || notches < 0.5 || (notches - notches.round()).abs() > 1e-6 {
            self.say(node.under("step"), format!("max − min 要正好是 step 的整数倍，最多 {NOTCHES} 档"));
            return None;
        }
        let mut range = Range { min, max, step, default, unit };
        range.max = range.at(range.last());
        if range.at(1) <= min {
            self.say(node.under("step"), "step 太小，和 min 差得太远");
            return None;
        }
        match range.notch(default) {
            Some(k) => range.default = range.at(k),
            None => {
                self.say(node.under("default"), format!("{default} 不在档上：从 {min} 到 {max}，每档 {step}"));
                return None;
            }
        }
        Some(range)
    }

    fn param(&mut self, at: String, value: &Value) -> Option<Param> {
        let kind = value.get("type").and_then(Value::as_str).unwrap_or_default();
        let keys: &[&str] = match kind {
            "slider" | "stepper" => &["id", "label", "type", "min", "max", "step", "default", "unit"],
            "toggle" => &["id", "label", "type", "default"],
            "choice" => &["id", "label", "type", "options", "default"],
            _ => {
                self.say(format!("{at}.type"), "要是 slider、stepper、toggle、choice 之一");
                return None;
            }
        };
        let node = self.node(value, at, keys)?;
        let id = self.text(&node, "id", ID_CHARS);
        if !id.is_empty() && !is_id(&id) {
            self.say(node.under("id"), "小写英文字母开头，只用字母、数字、下划线");
        }
        let label = self.text(&node, "label", 20);
        let dial = match kind {
            "slider" => Dial::Slider(self.range(&node, false)?),
            "stepper" => Dial::Stepper(self.range(&node, true)?),
            "toggle" => match node.map.get("default").and_then(Value::as_bool) {
                Some(default) => Dial::Toggle { default },
                None => {
                    self.say(node.under("default"), "要是 true 或 false");
                    return None;
                }
            },
            _ => {
                let mut options: Vec<Choice> = Vec::new();
                for (at, v) in self.list(&node, "options", 2, 8) {
                    let Some(option) = self.node(v, at, &["value", "label"]) else { continue };
                    let value = self.text(&option, "value", 64);
                    let label = self.text(&option, "label", 20);
                    if value.contains('=') {
                        self.say(option.under("value"), "不能有等号");
                    }
                    if options.iter().any(|o| o.value == value) {
                        self.say(option.under("value"), "和前面的重复");
                    }
                    options.push(Choice { value, label });
                }
                let default = self.text(&node, "default", 64);
                if !default.is_empty() && !options.iter().any(|o| o.value == default) {
                    self.say(node.under("default"), "不是哪个选项的 value");
                }
                Dial::Choice { options, default }
            }
        };
        Some(Param { id, label, dial })
    }

    fn anchor(&mut self, at: String, value: &Value) -> Option<Anchor> {
        let node = self.node(value, at, &["ref", "attachment", "file", "page", "quote"])?;
        let quote = self.maybe_text(&node, "quote", 600);
        let ways = ["ref", "attachment", "file"].iter().filter(|k| node.has(k)).count();
        if ways != 1 {
            self.say(node.at.clone(), "ref、attachment、file 写一个");
            return None;
        }
        if node.has("ref") {
            if node.has("page") {
                self.say(node.under("page"), "写了 ref 就不用写 page");
            }
            let text = self.text(&node, "ref", REF_CHARS);
            let Some(at) = place(&text) else {
                if !text.is_empty() {
                    self.say(node.under("ref"), "写原文段落号 P12、网页段落号 W3，或笔记双链 [[n-20261201-0001]]");
                }
                return None;
            };
            return Some(Anchor { at: Some(at), quote, ..Default::default() });
        }
        const MOST: u64 = i64::MAX as u64;
        let attachment = self.maybe_whole(&node, "attachment", 1, MOST);
        let file = self.maybe_whole(&node, "file", 1, MOST);
        let page = self.whole(&node, "page", 1, 100_000)?;
        (attachment.is_some() || file.is_some()).then_some(Anchor { at: None, attachment, file, page: Some(page), quote })
    }

    fn step(&mut self, at: String, value: &Value, params: &[Param]) -> Option<Step> {
        let node = self.node(value, at, &["text", "marks", "values", "hints"])?;
        let marks = self.texts(&node, "marks", 8, 32);
        for mark in marks.iter().filter(|m| !m.starts_with(|c: char| c.is_ascii_alphabetic()) || !m.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))) {
            self.say(node.under("marks"), format!("「{mark}」：英文字母开头，只用字母、数字、- _"));
        }
        Some(Step {
            text: self.text(&node, "text", 400),
            marks,
            values: self.values(&node, params),
            hints: self.texts(&node, "hints", 3, 200),
        })
    }

    fn path(&mut self, at: String, text: &str) -> Option<String> {
        let good = !text.is_empty() && text.len() <= 200 && text.split('.').all(|part| !part.is_empty());
        if !good {
            self.say(at, "写成 a.b.0 这样的路径，-1 是最后一个");
        }
        good.then(|| text.to_string())
    }

    fn case(&mut self, at: String, value: &Value, params: &[Param], kind: Kind, steps: &[Step], rounds: Option<&Rounds>) -> Option<Case> {
        let raw = value.get("op").and_then(Value::as_str).unwrap_or_default();
        let Some((_, op)) = OPS.iter().find(|(name, _)| *name == raw).copied() else {
            self.say(format!("{at}.op"), format!("要是 {} 之一", OPS.map(|(name, _)| name).join("、")));
            return None;
        };
        let own: &[&str] = match op {
            Op::Eq | Op::Gt | Op::Gte | Op::Lt | Op::Lte => &["path", "value", "than"],
            Op::Approx => &["path", "value", "than", "tol"],
            Op::Between => &["path", "min", "max"],
            Op::Sum => &["path", "paths", "value", "than", "tol"],
            Op::Rises | Op::Falls => &["path", "param", "from", "to"],
        };
        let place: &[&str] = match kind {
            Kind::Tune => &["op", "values"],
            Kind::Steps => &["op", "values", "step"],
            Kind::Rounds => &["op", "values", "round"],
        };
        let node = self.node(value, at, &[place, own].concat())?;
        let mut case = Case {
            values: self.values(&node, params),
            step: self.maybe_whole(&node, "step", 0, steps.len().saturating_sub(1) as u64).map(|n| n as usize),
            round: self.maybe_whole(&node, "round", 0, rounds.map_or(0, |r| u64::from(r.max))).map(|n| n as u32),
            path: None, paths: Vec::new(), op, value: None, than: None, min: None, max: None, tol: None, param: None, from: None, to: None,
        };
        let several = op == Op::Sum && node.has("paths");
        if several && node.has("path") {
            self.say(node.at.clone(), "path、paths 写一个");
        }
        if several {
            for (at, v) in self.list(&node, "paths", 2, 24) {
                let text = v.as_str().unwrap_or_default();
                case.paths.extend(self.path(at, text));
            }
        } else {
            let text = self.text(&node, "path", 200);
            if !text.is_empty() {
                case.path = self.path(node.under("path"), &text);
            }
        }
        match op {
            Op::Between => {
                case.min = self.number(&node, "min");
                case.max = self.number(&node, "max");
                if let (Some(min), Some(max)) = (case.min, case.max) && min > max {
                    self.say(node.at.clone(), "min 大过了 max");
                }
            }
            Op::Rises | Op::Falls => {
                let id = self.text(&node, "param", ID_CHARS);
                let Some(range) = params.iter().find(|p| p.id == id).and_then(Param::range).cloned() else {
                    if !id.is_empty() {
                        self.say(node.under("param"), "要是一个 slider 或 stepper 参数的 id");
                    }
                    return None;
                };
                if case.values.get(&id).is_some() {
                    self.say(node.under("values"), format!("{id} 由宿主从头扫到尾，这里不写"));
                }
                let mut end = |key: &str| {
                    let n = self.maybe_number(&node, key)?;
                    let k = range.notch(n);
                    if k.is_none() {
                        self.say(node.under(key), format!("{n} 不在 {id} 的档上"));
                    }
                    k
                };
                let (from, to) = (end("from"), end("to"));
                if from.unwrap_or(0) >= to.unwrap_or(range.last()) {
                    self.say(node.at.clone(), "from 要小于 to");
                }
                case.param = Some(id);
                case.from = from.map(|k| range.at(k));
                case.to = to.map(|k| range.at(k));
            }
            _ => {
                if node.has("value") == node.has("than") {
                    self.say(node.at.clone(), "value（一个值）、than（另一个路径）写一个");
                } else if node.has("than") {
                    let text = self.text(&node, "than", 200);
                    if !text.is_empty() {
                        case.than = self.path(node.under("than"), &text);
                    }
                } else {
                    case.value = match &node.map["value"] {
                        Value::Bool(b) if op == Op::Eq => Some(Scalar::Bool(*b)),
                        Value::String(s) if op == Op::Eq => Some(Scalar::Text(s.clone())),
                        _ => self.number(&node, "value").map(Scalar::Num),
                    };
                }
                case.tol = self.maybe_number(&node, "tol");
                if case.tol.is_some_and(|t| t < 0.0) {
                    self.say(node.under("tol"), "不能小于 0");
                }
            }
        }
        // 在被这一步盖住的参数上比，等于没比
        let step = case.step.unwrap_or(steps.len().saturating_sub(1));
        if let Some(step_values) = steps.get(step).map(|s| &s.values) {
            let used = case.values.0.iter().map(|(id, _)| id).chain(&case.param);
            for id in used.filter(|id| step_values.get(id).is_some()) {
                self.say(node.at.clone(), format!("{id} 在第 {} 步被 steps.{step}.values 盖住了，写 step 换一步", step + 1));
            }
        }
        Some(case)
    }
}

fn is_id(id: &str) -> bool {
    id.starts_with(|c: char| c.is_ascii_lowercase()) && id.len() <= ID_CHARS && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// 出处的写法归一：`[P12]`、`p12` → `P12`；双链照原样
pub(super) fn place(text: &str) -> Option<String> {
    let text = text.trim();
    if text.starts_with("[[") {
        let mut links = crate::notes::markdown::wiki_links(text);
        return (links.next().is_some() && links.next().is_none() && text.ends_with("]]")).then(|| text.to_string());
    }
    let bare = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')).unwrap_or(text);
    crate::kb::cite::Handle::parse(bare).filter(|_| !bare.contains(['-', '+'])).map(|h| h.to_string())
}

/// 读一份 `spec.json`；不合规交回每一处
pub(crate) fn parse(text: &str) -> Result<Spec, Vec<Wrong>> {
    match serde_json::from_str(text) {
        Ok(value) => check(&value),
        Err(e) => Err(vec![Wrong { at: String::new(), message: format!("不是合规的 JSON（第 {} 行）", e.line()) }]),
    }
}

pub(crate) fn check(value: &Value) -> Result<Spec, Vec<Wrong>> {
    let mut r = Reader::default();
    let spec = build(&mut r, value);
    match spec {
        Some(spec) if r.wrong.is_empty() => Ok(spec),
        _ => Err(r.wrong),
    }
}

fn build(r: &mut Reader, value: &Value) -> Option<Spec> {
    let node = r.node(value, String::new(), &[
        "api", "id", "title", "kind", "scene", "goal", "intent", "anchor", "params", "presets", "steps", "rounds", "assumptions", "seed", "invariants",
    ])?;
    if node.map.get("api").and_then(Value::as_u64) != Some(API) {
        r.say("api", format!("写 {API}"));
    }
    let id = r.maybe_text(&node, "id", 40);
    if !id.is_empty() && !crate::common::is_uid(&id) {
        r.say("id", "由 Pith 发，新建时不写");
    }
    let title = r.text(&node, "title", 60);
    let scene = r.maybe_text(&node, "scene", SCENE_CHARS);
    let goal = r.text(&node, "goal", 200);
    let kind = match node.map.get("kind").and_then(Value::as_str) {
        Some("tune") => Kind::Tune,
        Some("steps") => Kind::Steps,
        Some("rounds") => Kind::Rounds,
        _ => {
            r.say("kind", "要是 tune（调参）、steps（分步）、rounds（推演）之一");
            return None;
        }
    };

    // 参数有一个读不出，后面指着它的都会跟着报错：先只报参数这一段
    let before = r.wrong.len();
    let mut params: Vec<Param> = Vec::new();
    for (at, v) in r.list(&node, "params", 1, 12) {
        let Some(param) = r.param(at.clone(), v) else { continue };
        if params.iter().any(|p| p.id == param.id) {
            r.say(format!("{at}.id"), "和前面的重复");
        }
        params.push(param);
    }
    if r.wrong.len() > before {
        return None;
    }

    let intent = node.map.get("intent").and_then(|v| r.node(v, "intent".into(), &["vars", "expect"])).map(|n| {
        let vars = r.texts(&n, "vars", 12, ID_CHARS);
        if vars.is_empty() {
            r.say("intent.vars", "写上核心变量的参数 id");
        }
        for var in vars.iter().filter(|v| !params.iter().any(|p| p.id == **v)) {
            r.say("intent.vars", format!("没有参数「{var}」"));
        }
        Intent { vars, expect: r.text(&n, "expect", 300) }
    });
    if !node.has("intent") {
        r.say("intent", "没写");
    }

    let anchor: Vec<Anchor> = r.list(&node, "anchor", 0, 12).into_iter().filter_map(|(at, v)| r.anchor(at, v)).collect();
    let presets: Vec<Preset> = r.list(&node, "presets", 0, 8).into_iter().filter_map(|(at, v)| {
        let n = r.node(v, at, &["label", "values"])?;
        Some(Preset { label: r.text(&n, "label", 20), values: r.values(&n, &params) })
    }).collect();
    let mut steps = Vec::new();
    if kind == Kind::Steps {
        steps = r.list(&node, "steps", 2, 12).into_iter().filter_map(|(at, v)| r.step(at, v, &params)).collect();
    } else if node.has("steps") {
        r.say("steps", "只有 kind 是 steps 时写");
    }
    let mut rounds = None;
    if kind == Kind::Rounds {
        if let Some(n) = node.map.get("rounds").and_then(|v| r.node(v, "rounds".into(), &["default", "max"])) {
            let max = r.whole(&n, "max", 1, 500);
            let default = r.whole(&n, "default", 1, max.unwrap_or(500));
            rounds = default.zip(max).map(|(default, max)| Rounds { default: default as u32, max: max as u32 });
        } else if !node.has("rounds") {
            r.say("rounds", "推演型要写 default（一次跑几轮）、max（最多几轮）");
        }
    } else if node.has("rounds") {
        r.say("rounds", "只有 kind 是 rounds 时写");
    }

    let anchors = node.map.get("anchor").and_then(Value::as_array).map_or(0, Vec::len);
    let assumptions: Vec<Assumption> = r.list(&node, "assumptions", 1, 16).into_iter().filter_map(|(at, v)| {
        let n = r.node(v, at, &["from", "text", "anchor"])?;
        let from = match n.map.get("from").and_then(Value::as_str) {
            Some("source") => From::Source,
            Some("simplified") => From::Simplified,
            _ => {
                r.say(n.under("from"), "要是 source（原文有依据）或 simplified（简化）");
                return None;
            }
        };
        let text = r.text(&n, "text", 300);
        if from == From::Simplified && !n.has("anchor") {
            return Some(Assumption { from, text, anchor: None });
        }
        if anchors == 0 {
            r.say(n.at.clone(), "没有出处（anchor），只能写 simplified");
            return None;
        }
        let anchor = r.whole(&n, "anchor", 1, anchors as u64).map(|n| n as usize);
        Some(Assumption { from, text, anchor })
    }).collect();
    let seed = if node.has("seed") { r.whole(&node, "seed", 0, u64::from(u32::MAX)).unwrap_or(0) as u32 } else { 1 };

    let mut invariants = Vec::new();
    for (at, v) in r.list(&node, "invariants", 3, 5) {
        let Some(n) = r.node(v, at, &["rule", "cases"]) else { continue };
        let rule = r.text(&n, "rule", 200);
        let cases = r.list(&n, "cases", 1, 8).into_iter()
            .filter_map(|(at, v)| r.case(at, v, &params, kind, &steps, rounds.as_ref())).collect();
        invariants.push(Invariant { rule, cases });
    }
    Some(Spec {
        api: API, id, title, kind, scene, goal, intent: intent?, anchor, params, presets, steps, rounds, assumptions, seed, invariants,
    })
}

/// 声明里自相矛盾、但不挡的：预设重名、预设和默认一样
pub(crate) fn notices(spec: &Spec) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for preset in &spec.presets {
        if !seen.insert(&preset.label) {
            out.push(format!("预设「{}」重名", preset.label));
        }
        if spec.values(&preset.values, None) == spec.defaults() {
            out.push(format!("预设「{}」和默认值一样", preset.label));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    pub(crate) fn plain() -> Value {
        json!({
            "api": 1, "title": "例", "kind": "tune", "goal": "看清一件事",
            "intent": { "vars": ["x"], "expect": "x 大 y 也大" },
            "params": [
                { "id": "x", "label": "甲", "type": "slider", "min": 0, "max": 1, "step": 0.1, "default": 0.3 },
                { "id": "n", "label": "乙", "type": "stepper", "min": -2, "max": 2, "step": 1, "default": 0 },
                { "id": "on", "label": "丙", "type": "toggle", "default": true },
                { "id": "me", "label": "丁", "type": "choice", "options": [{ "value": "a", "label": "甲" }, { "value": "b", "label": "乙" }], "default": "a" },
            ],
            "assumptions": [{ "from": "simplified", "text": "只看一个变量" }],
            "invariants": [
                { "rule": "一", "cases": [{ "path": "y", "op": "eq", "value": 1 }] },
                { "rule": "二", "cases": [{ "path": "y", "op": "lt", "than": "z.-1", "values": { "x": 0.7 } }] },
                { "rule": "三", "cases": [{ "path": "y", "op": "rises", "param": "x", "from": 0.1 }] },
            ],
        })
    }

    fn wrong(edit: impl FnOnce(&mut Value)) -> String {
        let mut v = plain();
        edit(&mut v);
        check(&v).unwrap_err().iter().map(|w| format!("{}：{}", w.at, w.message)).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn text_is_stable_and_reads_back_the_same() {
        let spec = check(&plain()).unwrap();
        let text = spec.text();
        assert!(text.starts_with("{\n  \"api\": 1,\n  \"title\": \"例\",\n  \"kind\": \"tune\""), "{text}");
        assert!(text.contains("\"max\": 1,") && !text.contains("1.0"), "{text}");
        assert_eq!(parse(&text).unwrap().text(), text);
        assert_eq!(spec.seed, 1);
    }

    #[test]
    fn values_land_on_notches_the_same_everywhere() {
        let spec = check(&plain()).unwrap();
        let range = spec.param("x").unwrap().range().unwrap();
        let all: Vec<f64> = (0..=range.last()).map(|k| range.at(k)).collect();
        assert_eq!(all, [0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0]);
        // 0.1 + 0.2 这样的尾数归到档上
        assert_eq!(spec.param("x").unwrap().accept(&json!(0.1 + 0.2)), Ok(Scalar::Num(0.3)));
        assert!(spec.param("x").unwrap().accept(&json!(0.35)).is_err());
        assert!(spec.param("x").unwrap().accept(&json!(1.1)).is_err() && spec.param("x").unwrap().accept(&json!(-0.1)).is_err());
        assert_eq!(Range::spread(0, 10, 9), [0, 1, 2, 3, 5, 6, 7, 8, 10]);
        assert_eq!(Range::spread(0, 2, 9), [0, 1, 2]);
        assert_eq!(spec.param("n").unwrap().accept_text("-1"), Ok(Scalar::Num(-1.0)));
        assert_eq!(spec.param("me").unwrap().accept_text("b"), Ok(Scalar::Text("b".into())));
        assert!(spec.param("on").unwrap().accept_text("是").is_err());
    }

    #[test]
    fn every_problem_is_listed_with_its_place() {
        let said = wrong(|v| {
            v["title"] = json!("");
            v["colour"] = json!(1);
            v["intent"]["vars"] = json!(["nobody"]);
            v["invariants"][0]["cases"][0]["path"] = json!("a..b");
            v["invariants"][1]["cases"][0]["value"] = json!(2);
            v["presets"] = json!([{ "label": "重", "values": { "x": 0.05, "nobody": 1 } }]);
        });
        for part in ["title：是空的", "colour：没有这一项", "没有参数「nobody」", "invariants.0.cases.0.path", "invariants.1.cases.0：value", "presets.0.values.x：0.05 不在档上", "presets.0.values.nobody"] {
            assert!(said.contains(part), "{part} 不在：\n{said}");
        }
    }

    #[test]
    fn params_must_be_adjustable() {
        assert!(wrong(|v| v["params"] = json!([])).contains("params：有 0 个"));
        assert!(wrong(|v| v["params"][0]["step"] = json!(0.3)).contains("整数倍"));
        assert!(wrong(|v| v["params"][0] = json!({ "id": "x", "label": "例", "type": "slider", "min": 0, "max": 0.0000001, "step": 1, "default": 0 })).contains("整数倍"));
        assert!(wrong(|v| v["params"][0]["step"] = json!(0)).contains("step 要大于 0"));
        assert!(wrong(|v| v["params"][0]["default"] = json!(0.35)).contains("不在档上"));
        assert!(wrong(|v| v["params"][1]["step"] = json!(0.5)).contains("stepper 只收整数"));
        assert!(wrong(|v| v["params"][3]["options"] = json!([{ "value": "a", "label": "甲" }])).contains("要 2 到 8 个"));
        assert!(wrong(|v| v["params"][3]["default"] = json!("c")).contains("不是哪个选项"));
        assert!(wrong(|v| v["params"][1]["id"] = json!("x")).contains("重复"));
        assert!(wrong(|v| v["params"][0]["id"] = json!("X-1")).contains("小写英文字母开头"));
    }

    #[test]
    fn invariants_are_required_and_typed() {
        assert!(wrong(|v| { v.as_object_mut().unwrap().remove("invariants"); }).contains("invariants：没写"));
        assert!(wrong(|v| { v["invariants"].as_array_mut().unwrap().pop(); }).contains("要 3 到 5 个"));
        assert!(wrong(|v| v["invariants"][0]["cases"][0]["op"] = json!("eval")).contains("要是 eq"));
        assert!(wrong(|v| v["invariants"][2]["cases"][0]["param"] = json!("on")).contains("slider 或 stepper"));
        assert!(wrong(|v| v["invariants"][2]["cases"][0]["values"] = json!({ "x": 0.2 })).contains("从头扫到尾"));
        assert!(wrong(|v| v["invariants"][0]["cases"][0]["round"] = json!(3)).contains("没有这一项"));
    }

    #[test]
    fn sources_and_assumptions() {
        let mut v = plain();
        v["anchor"] = json!([
            { "ref": "[p12]", "quote": "原话" }, { "ref": "W3" }, { "ref": "[[n-20261201-0001]]" }, { "ref": "[[Notes/a.md#依据]]" },
            { "attachment": 3, "page": 5, "quote": "还没切段" }, { "file": 8, "page": 1 },
        ]);
        v["assumptions"] = json!([{ "from": "source", "text": "有依据", "anchor": 5 }]);
        let spec = check(&v).unwrap();
        assert_eq!(spec.anchor[0].at.as_deref(), Some("P12"));
        assert_eq!((spec.anchor[4].attachment, spec.anchor[4].page), (Some(3), Some(5)));
        assert_eq!(parse(&spec.text()).unwrap().text(), spec.text());
        assert!(wrong(|v| v["assumptions"] = json!([{ "from": "source", "text": "有依据" }])).contains("只能写 simplified"));
        assert!(wrong(|v| v["anchor"] = json!([{ "ref": "第五页" }])).contains("anchor.0.ref"));
        assert!(wrong(|v| v["anchor"] = json!([{ "attachment": 3 }])).contains("anchor.0.page：没写"));
        assert!(wrong(|v| v["anchor"] = json!([{ "ref": "P1", "file": 3, "page": 1 }])).contains("写一个"));
    }

    #[test]
    fn steps_cover_the_dials_without_piling_up() {
        let mut v = plain();
        v["kind"] = json!("steps");
        v["steps"] = json!([{ "text": "一", "values": { "x": 0.9 } }, { "text": "二", "marks": ["bar"] }]);
        // 最后一步盖住的参数不能在那一步扫
        let mut covered = v.clone();
        covered["steps"][1]["values"] = json!({ "x": 0.2 });
        let said = check(&covered).unwrap_err().iter().map(|w| w.message.clone()).collect::<String>();
        assert!(said.contains("x 在第 2 步被 steps.1.values 盖住了"), "{said}");
        let spec = check(&v).unwrap();
        let mine = Values(vec![("x".into(), Scalar::Num(0.5))]);
        assert_eq!(spec.values(&mine, Some(0)).get("x"), Some(&Scalar::Num(0.9)));
        assert_eq!(spec.values(&mine, Some(1)).get("x"), Some(&Scalar::Num(0.5)));
        assert!(wrong(|v| v["steps"] = json!([])).contains("只有 kind 是 steps"));
        assert!(wrong(|v| v["kind"] = json!("rounds")).contains("推演型要写"));
    }
}
