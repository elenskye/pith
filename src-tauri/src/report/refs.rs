//! 报告里的编号：知识库的块 `[P12]`、网页的块 `[W3]`、这段对话算过的 `[C1]`。
//! 一处写几个（`[P12, W3]`）、写成范围（`[P12–P15]`，后一个可以不写字母）照 `kb::cite` 的写法；字段里单写的（`ref: "W3"`）用 [`Ref::parse`]。

use crate::kb::cite::Handle;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ref {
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

impl Ref {
    /// 账里的段（P、W）；计算的没有
    pub fn handle(self) -> Option<Handle> {
        match self {
            Ref::P(n) => Some(Handle::P(n)),
            Ref::W(n) => Some(Handle::W(n)),
            Ref::C(_) => None,
        }
    }

    pub fn of(h: Handle) -> Ref {
        match h {
            Handle::P(n) => Ref::P(n),
            Handle::W(n) => Ref::W(n),
        }
    }

    /// 字段里单写的一个：`W3`、`[W3]`、` c1 `
    pub fn parse(s: &str) -> Option<Ref> {
        let s = s.trim().trim_start_matches(['[', '【']).trim_end_matches([']', '】']).trim();
        let mut cs = s.chars();
        let letter = cs.next()?.to_ascii_uppercase();
        make(letter, cs.as_str().trim())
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

/// 文字里的一处：位置（字节）、里面的编号、写成范围的那几对（前一个的下标）
pub struct Group {
    pub start: usize,
    pub end: usize,
    pub refs: Vec<Ref>,
    pub ranges: Vec<usize>,
}

const SEPS: [&str; 5] = [",", "，", ";", "；", "、"];
const DASHES: [&str; 5] = ["–", "—", "-", "~", "～"];

pub fn groups(text: &str) -> Vec<Group> {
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
    let (mut refs, mut ranges) = (Vec::new(), Vec::new());
    let mut j = start + open;
    loop {
        j = skip(j);
        let letter = (*b.get(j)? as char).to_ascii_uppercase();
        let e = digits(j + 1);
        refs.push(make(letter, &text[j + 1..e])?);
        j = skip(e);
        if let Some(k) = sep(j) {
            j = k;
            continue;
        }
        if let Some(d) = DASHES.iter().find(|s| text[j..].starts_with(**s)) {
            ranges.push(refs.len() - 1);
            let k = skip(j + d.len());
            if k < text.len() && b[k].is_ascii_digit() {
                // 「P12–15」：补上同样的字母
                let e = digits(k);
                refs.push(make(letter, &text[k..e])?);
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
        return Some(Group { start, end: j + close, refs, ranges });
    }
}

/// 文字里的编号（按第一次出现的先后，不重复）
pub fn refs_in(text: &str) -> Vec<Ref> {
    let mut out = Vec::new();
    for g in groups(text) {
        for r in g.refs {
            if !out.contains(&r) {
                out.push(r);
            }
        }
    }
    out
}

/// 文字里第一处光写数字的方括号（`[3]`、`[1, 2]`、`【12】`、`[3–5]`）：页上会被当成旁注的号，模型要写原编号
pub fn bare(text: &str) -> Option<String> {
    let cs: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if matches!(cs[i], '[' | '【') {
            let mut j = i + 1;
            let mut digit = false;
            while j < cs.len() && j - i <= 24 {
                let c = cs[j];
                if c.is_ascii_digit() || ('０'..='９').contains(&c) {
                    digit = true;
                } else if !(c == ' ' || SEPS.iter().chain(DASHES.iter()).any(|s| s.starts_with(c))) {
                    break;
                }
                j += 1;
            }
            if digit && j < cs.len() && matches!(cs[j], ']' | '】') {
                return Some(cs[i..=j].iter().collect());
            }
        }
        i += 1;
    }
    None
}

/// 文字里的计算编号换成 `calc` 给的字（种进知识库用：别的对话里 `[C1]` 指的是它自己算的那次）；
/// 一处里有 P、W 的留成 `[P12, W3]`，计算的接在后面。`calc` 给不出的原样留着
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

/// 计算的编号前面补上算出的数（「差 [C7] 个百分点」→「差 13.9 [C7] 个百分点」）；前面已经写了数的不补
pub fn inline_calcs(text: &str, value: &dyn Fn(u32) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for g in groups(text) {
        let Some(Ref::C(n)) = g.refs.first() else { continue };
        let Some(v) = value(*n) else { continue };
        let before = text[..g.start].trim_end();
        // 前面紧挨着写了数，或者这一小段里已经写过这个数（「差的 6.4 个百分点 [C7]」）
        let near: String = before.chars().rev().take(16).collect::<Vec<_>>().into_iter().rev().collect();
        if before.ends_with(|c: char| c.is_ascii_digit() || c == '%' || c == '％') || near.contains(&v) {
            continue;
        }
        out.push_str(&text[last..g.start]);
        out.push_str(&v);
        last = g.start;
    }
    out.push_str(&text[last..]);
    out
}

/// 算式结果「17.2/5.1 = 3.37254902」→ 等号后面的数：小数至少留两位、至少留三位有效数字（0.00333 不写成 0），再去掉末尾的 0
pub fn calc_value(quote: &str) -> Option<String> {
    let v = quote.rsplit('=').next()?.trim();
    let x: f64 = v.parse().ok()?;
    if v.split('.').nth(1).is_none_or(|d| d.len() <= 2) {
        return Some(v.to_string());
    }
    let places = if x == 0.0 { 2 } else { (2 - x.abs().log10().floor() as i32).clamp(2, 12) as usize };
    let r = format!("{x:.places$}");
    let r = r.trim_end_matches('0').trim_end_matches('.');
    Some(if r == "-0" { "0".into() } else { r.to_string() })
}

/// 换成 [1]、[2]：`order` 里第几个就是几；里面有不认识的那一处原样留着
pub fn number(text: &str, order: &[Ref]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for g in groups(text) {
        let ns: Option<Vec<usize>> = g.refs.iter().map(|r| order.iter().position(|x| x == r).map(|i| i + 1)).collect();
        let Some(ns) = ns else { continue };
        out.push_str(&text[last..g.start]);
        let mut seen = Vec::new();
        for (k, n) in ns.iter().enumerate() {
            if seen.contains(n) {
                continue;
            }
            out.push_str(&format!("[{n}]"));
            seen.push(*n);
            if g.ranges.contains(&k) {
                out.push('–');
            }
        }
        last = g.end;
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn calc_values_show_up_where_the_sentence_has_no_number() {
        let v = |n: u32| (n == 7).then(|| "13.9".to_string());
        assert_eq!(inline_calcs("差 [C7] 个百分点", &v), "差 13.9[C7] 个百分点");
        assert_eq!(inline_calcs("差 13.9 [C7] 个百分点", &v), "差 13.9 [C7] 个百分点");
        assert_eq!(inline_calcs("上升 [W3][C8]", &v), "上升 [W3][C8]");
        assert_eq!(inline_calcs("差的 13.9 个百分点 [C7] 混着两件事", &v), "差的 13.9 个百分点 [C7] 混着两件事");
        assert_eq!(calc_value("17.2/5.1 = 3.37254902").as_deref(), Some("3.37"));
        assert_eq!(calc_value("17.2-3.3 = 13.9").as_deref(), Some("13.9"));
        assert_eq!(calc_value("600/9600 = 6.25").as_deref(), Some("6.25"));
        assert_eq!(calc_value("20/611 = 0.0327332242").as_deref(), Some("0.0327"));
        // 很小的数不抹成 0；负的一样；大的照旧两位小数
        assert_eq!(calc_value("1/300 = 0.00333333").as_deref(), Some("0.00333"));
        assert_eq!(calc_value("-1/300 = -0.00333333").as_deref(), Some("-0.00333"));
        assert_eq!(calc_value("1234.5678 * 1 = 1234.5678").as_deref(), Some("1234.57"));
        assert_eq!(calc_value("13.2 / 21.3 * 100 = 61.971831").as_deref(), Some("61.97"));
        assert_eq!(calc_value("3 + 4 = 7").as_deref(), Some("7"));
    }

    use super::*;

    #[test]
    fn groups_ranges_and_calcs() {
        assert_eq!(refs_in("口径改过 [W3]，差 [C1] 个百分点 [P12, w4]【P5–7】"), vec![Ref::W(3), Ref::C(1), Ref::P(12), Ref::W(4), Ref::P(5), Ref::P(7)]);
        assert!(refs_in("[1] [x3] [P] [P12").is_empty());
        assert_eq!(Ref::parse(" [c2] "), Some(Ref::C(2)));
        assert_eq!(Ref::parse("W3"), Some(Ref::W(3)));
        assert_eq!(Ref::parse("Q3"), None);
        let order = [Ref::W(3), Ref::C(1), Ref::P(5), Ref::P(7)];
        assert_eq!(number("a [W3] b [C1, W3] c [P5–P7] d [P9]", &order), "a [1] b [2][1] c [3]–[4] d [P9]");
    }

    #[test]
    fn bare_numbers_and_planted_calcs() {
        for t in ["见 [3]。", "[12]", "【3】", "[1, 2]", "[3–5]", "[ 4 ]", "［x］【１２】"] {
            assert!(bare(t).is_some(), "{t}");
        }
        assert_eq!(bare("前面 [W3] 后面 [3] 再后").as_deref(), Some("[3]"));
        for t in ["[W3]", "[P12, C1]", "[]", "[x3]", "数组 [a]", "21.3% 和 [ ]", "[3"] {
            assert_eq!(bare(t), None, "{t}");
        }
        let calc = |n: u32| (n == 1).then(|| "（计算：21.3 − 13.2 = 8.1）".to_string());
        assert_eq!(replace_calcs("差 [C1] 个点 [W3, C1] [C2]", &calc), "差 （计算：21.3 − 13.2 = 8.1） 个点 [W3]（计算：21.3 − 13.2 = 8.1） [C2]");
    }
}
