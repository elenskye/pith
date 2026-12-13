//! 这段对话的计算编号 `[C1]`：`calculate` 的结果「C3 = 1+2 = 3」接着这段对话编号（`harness::tools::run`），
//! 回答里给站主看的段落把 `[C1]` 换成式子（`body::show_calcs`）。
//! 编号写法照 `kb::cite`：一处写几个（`[P12, W3, C1]`）、写成范围（`[P12–P15]`，后一个可以不写字母）。

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::Connection;

use crate::gateway::{Message, Part};
use crate::kb::cite::Handle;

/// 一次计算：式子和结果
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calc {
    pub expr: String,
    pub value: String,
}

/// 这段对话算过的：编号 → 那一次
pub type Calcs = BTreeMap<u32, Calc>;

/// 这一回到现在（还没存进库）读过的编号、算过的
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub handles: HashSet<Handle>,
    pub calcs: Calcs,
}

/// `calculate` 的结果「C3 = 1+2 = 3」→ (3, 那一次)
pub fn parse_calc(output: &str) -> Option<(u32, Calc)> {
    let (n, rest) = output.trim().strip_prefix('C')?.split_once(" = ")?;
    let n: u32 = n.trim().parse().ok()?;
    let (expr, value) = rest.rsplit_once(" = ")?;
    Some((n, Calc { expr: expr.trim().into(), value: value.trim().into() }))
}

/// 一段对话（或这一回）的工具结果里：读到的编号、算过的。只认工具真交回了原文的（`chat::evidence::delivered`）：
/// 模型自己写的字带回来的、材料和网页正文里本来就有的编号写法都不算
pub fn seen_in(msgs: &[Message]) -> Seen {
    let mut names: HashMap<&str, &str> = HashMap::new();
    let mut out = Seen::default();
    for m in msgs {
        for p in &m.parts {
            match p {
                Part::ToolCall { call_id, name, .. } => {
                    names.insert(call_id, name);
                }
                Part::ToolResult { call_id, output, is_error: false, .. } => match names.get(call_id.as_str()).copied() {
                    Some(name) if crate::chat::evidence::echoes(name) => {}
                    Some("calculate") => {
                        if let Some((n, c)) = parse_calc(output) {
                            out.calcs.insert(n, c);
                        }
                    }
                    Some(name) => out.handles.extend(crate::chat::evidence::delivered(name, output)),
                    None => {}
                },
                _ => {}
            }
        }
    }
    out
}

/// 库里存下的这段对话看着的这一支的回答里算过的（压缩掉的早先几回也在；重答丢掉的那一支算的不算）
pub fn saved_calcs(c: &Connection, conv: &str) -> Result<Calcs, String> {
    let mut out = Calcs::new();
    for m in crate::chat::store::get(c, conv)?.messages.iter().filter(|m| m.author != "you") {
        out.extend(seen_in(&crate::chat::evidence::turns_of(&m.body)).calcs);
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ref {
    P(i64),
    W(i64),
    C(u32),
}

impl std::fmt::Display for Ref {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ref::P(n) => write!(f, "P{n}"),
            Ref::W(n) => write!(f, "W{n}"),
            Ref::C(n) => write!(f, "C{n}"),
        }
    }
}

fn make(letter: char, digits: &str) -> Option<Ref> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match letter {
        'P' => digits.parse().ok().map(Ref::P),
        'W' => digits.parse().ok().map(Ref::W),
        'C' => digits.parse().ok().map(Ref::C),
        _ => None,
    }
}

/// 文字里的一处：位置（字节）、里面的编号
pub(crate) struct Group {
    start: usize,
    end: usize,
    refs: Vec<Ref>,
    /// 和 `refs` 一样长：这一个是不是范围的后一头（「P12–15」里的 15）
    closes: Vec<bool>,
}

/// 范围最多展开这么多个（「P1–9999」这种笔误不展开成一万个）
const RANGE_MAX: i64 = 50;

impl Group {
    /// 这一处的编号，范围展开成每一个（「P12–15」→ P12、P13、P14、P15）
    pub(crate) fn numbers(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (i, r) in self.refs.iter().enumerate() {
            let from = i.checked_sub(1).filter(|_| self.closes[i]).map(|j| self.refs[j]);
            let span = match (from, r) {
                (Some(Ref::P(a)), Ref::P(b)) => Some((a, *b, 'P')),
                (Some(Ref::W(a)), Ref::W(b)) => Some((a, *b, 'W')),
                (Some(Ref::C(a)), Ref::C(b)) => Some((i64::from(a), i64::from(*b), 'C')),
                _ => None,
            };
            match span {
                Some((a, b, letter)) if a < b && b - a <= RANGE_MAX => out.extend((a + 1..=b).map(|n| format!("{letter}{n}"))),
                _ => out.push(r.to_string()),
            }
        }
        out
    }
}

const SEPS: [&str; 5] = [",", "，", ";", "；", "、"];
const DASHES: [&str; 5] = ["–", "—", "-", "~", "～"];

pub(crate) fn groups(text: &str) -> Vec<Group> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let open = if b[i] == b'[' {
            1
        } else if text[i..].starts_with('【') {
            '【'.len_utf8()
        } else {
            i += text[i..].chars().next().map_or(1, char::len_utf8);
            continue;
        };
        match group_at(text, i, open) {
            Some(g) => {
                i = g.end;
                out.push(g);
            }
            None => i += open,
        }
    }
    out
}

fn group_at(text: &str, start: usize, open: usize) -> Option<Group> {
    let b = text.as_bytes();
    let skip = |mut j: usize| {
        while j < text.len() && b[j] == b' ' {
            j += 1;
        }
        j
    };
    let digits = |j: usize| {
        let mut e = j;
        while e < text.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        e
    };
    let sep = |j: usize| SEPS.iter().find(|s| text[j..].starts_with(**s)).map(|s| j + s.len());
    let mut refs = Vec::new();
    let mut closes = Vec::new();
    let mut j = start + open;
    loop {
        j = skip(j);
        // 不是英文字母就不是编号（「[条目]」「【注】」这样的）；先看这一个字节，下面按字节切才不会切在汉字中间
        let first = *b.get(j)?;
        if !first.is_ascii_alphabetic() {
            return None;
        }
        let letter = (first as char).to_ascii_uppercase();
        let e = digits(j + 1);
        refs.push(make(letter, &text[j + 1..e])?);
        closes.push(false);
        j = skip(e);
        if let Some(k) = sep(j) {
            j = k;
            continue;
        }
        if let Some(d) = DASHES.iter().find(|s| text[j..].starts_with(**s)) {
            let k = skip(j + d.len());
            if k < text.len() && b[k].is_ascii_digit() {
                // 「P12–15」：补上同样的字母
                let e = digits(k);
                refs.push(make(letter, &text[k..e])?);
                closes.push(true);
                j = skip(e);
                if let Some(k) = sep(j) {
                    j = k;
                    continue;
                }
            } else {
                j = k;
                continue;
            }
        }
        let close = if text[j..].starts_with(']') {
            1
        } else if text[j..].starts_with('】') {
            '】'.len_utf8()
        } else {
            return None;
        };
        return Some(Group { start, end: j + close, refs, closes });
    }
}

/// 文字里的计算编号换成 `calc` 给的字；一处里有 P、W 的留成 `[P12, W3]`，计算的接在后面。`calc` 给不出的原样留着
pub fn replace_calcs(text: &str, calc: &dyn Fn(u32) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for g in groups(text) {
        let cs: Vec<String> = g.refs.iter().filter_map(|r| if let Ref::C(n) = r { calc(*n) } else { None }).collect();
        if cs.is_empty() {
            continue;
        }
        out.push_str(&text[last..g.start]);
        let rest: Vec<String> = g.refs.iter().filter(|r| !matches!(r, Ref::C(n) if calc(*n).is_some())).map(Ref::to_string).collect();
        if !rest.is_empty() {
            out.push_str(&format!("[{}]", rest.join(", ")));
        }
        out.push_str(&cs.concat());
        last = g.end;
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 括号里是汉字、符号的不是编号，也不能让程序崩（真窗口里模型答「[1 条]」「【条目】」时崩过）
    #[test]
    fn brackets_with_other_text_are_left_alone() {
        for t in ["文献库里现在有 [条目] 一条", "【条】", "[ 条 1]", "[é1]", "[P1、条]", "[P1–条]", "【", "[", "[P", "[P1", "数组 a[一]"] {
            assert_eq!(replace_calcs(t, &|_| Some("（算）".to_string())), t, "{t}");
        }
        assert_eq!(replace_calcs("一共 [C1] 条【条目】", &|_| Some("3".to_string())), "一共 3 条【条目】");
    }

    #[test]
    fn calcs_are_replaced_and_other_numbers_stay() {
        let calc = |n: u32| (n == 1).then(|| "（21.3 − 13.2 = 8.1）".to_string());
        assert_eq!(replace_calcs("差 [C1] 个点 [W3, C1] [C2] [P5–7]", &calc), "差 （21.3 − 13.2 = 8.1） 个点 [W3]（21.3 − 13.2 = 8.1） [C2] [P5–7]");
        assert_eq!(replace_calcs("[1] [x3] [C] [C1", &calc), "[1] [x3] [C] [C1");
        assert_eq!(parse_calc("C3 = 1+2 = 3"), Some((3, Calc { expr: "1+2".into(), value: "3".into() })));
    }
}
