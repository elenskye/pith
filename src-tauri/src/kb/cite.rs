//! 引用编号：模型在回答里写工具给的编号，程序换成 `[1]`、`[2]`，页边注是那一段原文。
//!
//! - `[P123]`：原文层里的一块（检索、读原文给的）：段落号、页码、对照译文、一步到原文和文献库；
//!   出自文献库的 PDF 的块带附件和物理页码，「在阅读器里打开」跳到那一页、亮出这一段（1.2.0 第 3 期）；
//! - `[W45]`：对话里搜索结果或取回的网页的一块（联网搜索、论文条目、网页和 PDF 快照给的）：网站或来源、日期、打开网页。
//! - 编号按第一次出现的顺序；一处写几个（`[P12, W34]`、`[P12/P34]`、`[P12][P34]`）就是几个编号；一段范围（`[P12–P15]`）换成 `[a]–[b]`。
//! - 库里没有的编号原样留着（程序不改模型的话，`docs/decisions/product.md`）。
//! - 对话里整段连着编（2.0.3）：一支对话一张「编号 → 第几号」的表（`Numbers`），同一段原文在这一支里永远是同一个号，
//!   新引的接着往下编；表怎么从存下的回答里拼、老对话怎么补在 `chat::numbers`。

use rusqlite::Connection;
use serde::Serialize;

use super::passages;
use super::retrieve::{self, Partner};

/// 一个编号：知识库的一块（P）或网页的一块（W）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Handle {
    P(i64),
    W(i64),
}

impl Handle {
    /// `P123` / `W45` → 编号；别的不认（工具给的编号没有前导零、正负号）
    pub fn parse(s: &str) -> Option<Handle> {
        let s = s.trim();
        let (k, n) = s.split_at_checked(1)?;
        let n = plain(n)?;
        match k {
            "P" | "p" => Some(Handle::P(n)),
            "W" | "w" => Some(Handle::W(n)),
            _ => None,
        }
    }
}

impl std::fmt::Display for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Handle::P(n) => write!(f, "P{n}"),
            Handle::W(n) => write!(f, "W{n}"),
        }
    }
}

/// 一处 `[P12, W34]`：在文字里的位置（字节）和里面的编号；`ranges` 是写成范围的那几对（前一个的下标）
struct Group {
    start: usize,
    end: usize,
    ids: Vec<Handle>,
    ranges: Vec<usize>,
}

/// 一处里几个编号之间的分隔（模型偶尔写 `[W27/W12]`）
const SEPS: [&str; 7] = [",", "，", ";", "；", "、", "/", "／"];

fn groups(text: &str) -> Vec<(usize, usize, Vec<Handle>)> {
    groups_full(text).into_iter().map(|g| (g.start, g.end, g.ids)).collect()
}

fn groups_full(text: &str) -> Vec<Group> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < text.len() {
        let olen = if b[i] == b'[' {
            1
        } else if text[i..].starts_with('【') {
            '【'.len_utf8()
        } else {
            i += text[i..].chars().next().map_or(1, char::len_utf8);
            continue;
        };
        let start = i;
        let mut j = i + olen;
        let mut ids = Vec::new();
        let mut ranges: Vec<usize> = Vec::new();
        let mut ok = false;
        loop {
            while j < text.len() && b[j] == b' ' {
                j += 1;
            }
            let kind = match b.get(j) {
                Some(b'P' | b'p') => Handle::P as fn(i64) -> Handle,
                Some(b'W' | b'w') => Handle::W as fn(i64) -> Handle,
                _ => break,
            };
            let k = j + 1;
            let mut e = k;
            while e < text.len() && b[e].is_ascii_digit() {
                e += 1;
            }
            if e == k {
                break;
            }
            ids.push(kind(text[k..e].parse::<i64>().unwrap_or(0)));
            j = e;
            while j < text.len() && b[j] == b' ' {
                j += 1;
            }
            if let Some(s) = SEPS.iter().find(|s| text[j..].starts_with(**s)) {
                j += s.len();
                continue;
            }
            // 范围：P12–P15、P12-P15、P12~P15（后一个可以不写字母）
            if let Some(s) = ["–", "—", "-", "~", "～"].iter().find(|s| text[j..].starts_with(**s)) {
                let mut k = j + s.len();
                while k < text.len() && b[k] == b' ' {
                    k += 1;
                }
                if k < text.len() && b[k].is_ascii_digit() {
                    // 「P12–15」：补上同样的字母，接着读数字
                    let prefix = match ids.last() {
                        Some(Handle::W(_)) => "W",
                        _ => "P",
                    };
                    let mut e = k;
                    while e < text.len() && b[e].is_ascii_digit() {
                        e += 1;
                    }
                    let n: i64 = text[k..e].parse().unwrap_or(0);
                    ranges.push(ids.len() - 1);
                    ids.push(if prefix == "W" { Handle::W(n) } else { Handle::P(n) });
                    j = e;
                    while j < text.len() && b[j] == b' ' {
                        j += 1;
                    }
                    if let Some(s) = SEPS.iter().find(|s| text[j..].starts_with(**s)) {
                        j += s.len();
                        continue;
                    }
                    if text[j..].starts_with(']') {
                        j += 1;
                        ok = true;
                    } else if text[j..].starts_with('】') {
                        j += '】'.len_utf8();
                        ok = true;
                    }
                    break;
                }
                ranges.push(ids.len() - 1);
                j = k;
                continue;
            }
            if text[j..].starts_with(']') {
                j += 1;
                ok = true;
            } else if text[j..].starts_with('】') {
                j += '】'.len_utf8();
                ok = true;
            }
            break;
        }
        if ok && !ids.is_empty() {
            out.push(Group { start, end: j, ids, ranges });
            i = j;
        } else {
            i += olen;
        }
    }
    out
}

/// 文字里的编号（按第一次出现的顺序，不重复）
pub fn handles(text: &str) -> Vec<Handle> {
    let mut out = Vec::new();
    for (_, _, ids) in groups(text) {
        for id in ids {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// 没有前导零的正整数
fn plain(digits: &str) -> Option<i64> {
    (digits.bytes().all(|b| b.is_ascii_digit()) && !digits.starts_with('0')).then(|| digits.parse().ok()).flatten()
}

/// 范围最多展开这么多个（「P1–9999」这种笔误不展开成一万个）
const RANGE_MAX: i64 = 50;

/// 存下来的文字（笔记、对话摘要、报告、演示稿的大纲……）里引的原文编号，按第一次出现的顺序、不重复，范围展开成每一个。
/// 这些字不全是照工具给的编号写的，所以比 [`handles`] 严：代码里的、当链接文字的（`[P08](https://…)`、引用式链接和它的定义）、
/// 带前导零的都不算。`C1` 是 Pith 那一段对话里的计算编号，出了对话就不指什么，也不收（和 P、W 写在一处的只略过它自己）
pub fn cited(text: &str) -> Vec<Handle> {
    let code = code_spans(text);
    let boxes: Vec<(usize, usize, &str)> = brackets(text).into_iter().filter(|(s, ..)| !code.iter().any(|(a, b)| (a..b).contains(&s))).collect();
    let label = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let defined: Vec<String> = boxes.iter().filter(|(s, e, _)| defines(text, *s, *e)).map(|(_, _, inner)| label(inner)).collect();
    let is_link = |inner: &str| defined.contains(&label(inner));
    let mut out = Vec::new();
    for (i, (_, end, inner)) in boxes.iter().enumerate() {
        // 挨着写的 `[P12][P34]` 是两个编号；后一个是定义过的链接名才是链接
        let named = boxes.get(i + 1).is_some_and(|(s, _, next)| s == end && is_link(next));
        if text[*end..].starts_with('(') || named || is_link(inner) {
            continue;
        }
        for h in listed(inner).unwrap_or_default() {
            if !out.contains(&h) {
                out.push(h);
            }
        }
    }
    out
}

/// 一行里的 `[…]`、`【…】`（里面不再套括号的）：（字节起止, 里面的字）
fn brackets(text: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut open = None;
    for (i, c) in text.char_indices() {
        match c {
            '[' | '【' => open = Some(i + c.len_utf8()),
            ']' | '】' => {
                if let Some(from) = open.take() {
                    let start = from - text[..from].chars().next_back().map_or(1, char::len_utf8);
                    out.push((start, i + c.len_utf8(), &text[from..i]));
                }
            }
            '\n' => open = None,
            _ => {}
        }
    }
    out
}

/// 引用式链接的定义：行首 `[名字]: 网址`。后面接的是话的（`[P12]: 原文说……`）不是
fn defines(text: &str, start: usize, end: usize) -> bool {
    let line = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line..start];
    let Some(to) = text[end..].strip_prefix(':') else { return false };
    let to = to.trim_start_matches([' ', '\t']).trim_start_matches('<');
    let scheme = to.split_once(':').is_some_and(|(s, _)| s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b)));
    before.len() <= 3 && before.bytes().all(|b| b == b' ') && (scheme || to.starts_with("www.") || to.starts_with(['/', '.', '#']))
}

/// 括号里全是编号才认（`P12`、`P12–15`，几个之间用 [`SEPS`] 分开）；有一个写得不对，这一处都不是
fn listed(inner: &str) -> Option<Vec<Handle>> {
    let one = |s: &str| {
        let s = s.trim();
        let letter = s.chars().next().filter(|c| matches!(c, 'P' | 'p' | 'W' | 'w' | 'C' | 'c'))?.to_ascii_uppercase();
        Some((letter, plain(&s[1..])?))
    };
    let mut out = Vec::new();
    for part in inner.split(|c: char| SEPS.iter().any(|s| s.starts_with(c))) {
        let (from, to) = match part.split_once(['–', '—', '-', '~', '～']) {
            None => (one(part)?, None),
            Some((a, b)) => {
                let a = one(a)?;
                (a, Some(one(b).or_else(|| Some((a.0, plain(b.trim())?)))?))
            }
        };
        let make = |(letter, n)| match letter {
            'P' => Some(Handle::P(n)),
            'W' => Some(Handle::W(n)),
            _ => None,
        };
        match to {
            Some(to) if from.0 == to.0 && from.1 < to.1 && to.1 - from.1 <= RANGE_MAX => out.extend((from.1..=to.1).filter_map(|n| make((from.0, n)))),
            _ => out.extend([Some(from), to].into_iter().flatten().filter_map(make)),
        }
    }
    Some(out)
}

/// 打头的编号：一行开头（前面只有空白，或「对照」两个字）的那一处里的编号。交回原文的工具把编号写在每段开头
/// （`pith_search`、`pith_read_source`、联网带编号的工具、读回的报告），夹在一行中间的是材料、网页、回答里本来就有的字
pub fn leading(text: &str) -> Vec<Handle> {
    let mut out = Vec::new();
    for g in groups_full(text) {
        let line = text[..g.start].rfind('\n').map_or(0, |i| i + 1);
        let before = text[line..g.start].trim();
        if before.is_empty() || before == "对照" {
            for id in g.ids {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        }
    }
    out
}

/// 材料、网页正文里本来就有的编号写法换成全角（交给模型的原文里不被当成编号认）
pub fn defang(text: &str) -> String {
    let gs = groups_full(text);
    if gs.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut last = 0;
    for g in gs {
        out.push_str(&text[last..g.start]);
        out.push_str(&text[g.start..g.end].replacen('[', "［", 1).replacen('【', "〖", 1).replacen(']', "］", 1).replacen('】', "〗", 1));
        last = g.end;
    }
    out.push_str(&text[last..]);
    out
}

/// 只留认得的编号（压缩摘要核编号用，2.0.0 第 10 期）：一处里不认得的去掉，一个都不剩的那一处整个去掉。
/// 留下的写成 `[P1, W2]`（范围拆成两头）
pub fn retain(text: &str, keep: impl Fn(Handle) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for g in groups_full(text) {
        if g.ids.iter().all(|h| keep(*h)) {
            continue;
        }
        out.push_str(&text[last..g.start]);
        let kept: Vec<String> = g.ids.iter().filter(|h| keep(**h)).map(Handle::to_string).collect();
        if !kept.is_empty() {
            out.push_str(&format!("[{}]", kept.join(", ")));
        }
        last = g.end;
    }
    out.push_str(&text[last..]);
    out
}

/// 换成 [1]、[2]：`order` 是编号的顺序（第几个就是几）；里面有不认识的那一处原样留着
pub fn number(text: &str, order: &[Handle]) -> String {
    number_by(text, |h| order.iter().position(|x| *x == h).map(|i| i + 1))
}

/// 换成 [n]：`n_of` 给每个编号的号；一处里有给不出号的，那一处原样留着
pub fn number_by(text: &str, n_of: impl Fn(Handle) -> Option<usize>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for g in groups_full(text) {
        let ns: Option<Vec<usize>> = g.ids.iter().map(|id| n_of(*id)).collect();
        if let Some(ns) = ns {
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
    }
    out.push_str(&text[last..]);
    out
}

/// 给人看的摘要（2.0.3）：有号的换成 [n]，一个号都没有的那一处连同前面的空格去掉
pub fn number_or_drop(text: &str, n_of: impl Fn(Handle) -> Option<usize>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for g in groups_full(text) {
        let ns: Vec<usize> = g.ids.iter().filter_map(|id| n_of(*id)).fold(Vec::new(), |mut v, n| {
            if !v.contains(&n) {
                v.push(n);
            }
            v
        });
        let before = &text[last..g.start];
        if ns.is_empty() {
            out.push_str(before.trim_end_matches(' '));
        } else {
            out.push_str(before);
            for n in ns {
                out.push_str(&format!("[{n}]"));
            }
        }
        last = g.end;
    }
    out.push_str(&text[last..]);
    out
}

/// 照页边注上的号换（`Cite.n`，2.0.3 起是整段对话连着编的号）
pub fn number_cites(text: &str, cites: &[Cite]) -> String {
    number_by(text, |h| cites.iter().find(|x| x.key == Some(h)).map(|x| x.n))
}

/// 一支对话的编号表（2.0.3）：编号 → 第几号，按这一支第一次被引的先后；新的接着往下编
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Numbers {
    by: Vec<(Handle, usize)>,
    /// 下一个新编号给几（表里号的最大值 + 1；老消息里认不出是哪一段的号也算进去，不撞）
    next: usize,
}

impl Numbers {
    pub fn get(&self, h: Handle) -> Option<usize> {
        self.by.iter().find(|(x, _)| *x == h).map(|(_, n)| *n)
    }

    /// 第 n 号是哪一段
    pub fn handle_of(&self, n: usize) -> Option<Handle> {
        self.by.iter().find(|(_, m)| *m == n).map(|(h, _)| *h)
    }

    /// 给号：表里有就是那个号，没有就接着往下编
    pub fn assign(&mut self, h: Handle) -> usize {
        if let Some(n) = self.get(h) {
            return n;
        }
        let n = self.next.max(1);
        self.by.push((h, n));
        self.next = n + 1;
        n
    }

    /// 存下的一条：编号和号都没人占才记（老消息各自从 1 编，撞了的不记）。号照样算进「下一个」
    pub fn note(&mut self, h: Option<Handle>, n: usize) {
        self.next = self.next.max(n + 1).max(1);
        if let Some(h) = h
            && self.get(h).is_none()
            && self.handle_of(n).is_none()
        {
            self.by.push((h, n));
        }
    }
}

/// 光秃秃的 `[3]`（只有数字）：（字节起止, 号）。紧挨在字母、数字、`_`、`]` 后面的（`a[1]`、`x[0][1]`）不算，
/// 行内代码和围栏代码块里的不算；中文后面的（`见[3]`）算
fn bare_groups(text: &str) -> Vec<(usize, usize, usize)> {
    let b = text.as_bytes();
    let code = code_spans(text);
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'[' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < b.len() && b[j] == b']' && j - i <= 6 {
                let glued = i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b']');
                let in_code = code.iter().any(|&(s, e)| s <= i && i < e);
                if !glued
                    && !in_code
                    && let Ok(n) = text[i + 1..j].parse::<usize>()
                {
                    out.push((i, j + 1, n));
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// 代码的字节范围：围栏代码块（行首 ``` 或 ~~~ 起、同样的收；没收的到文末）和行内代码（几个反引号起、同样多个收；没收的不算）
fn code_spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut fence: Option<(usize, &str)> = None;
    let mut prose: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start_matches(' ');
        let mark = ["```", "~~~"].into_iter().find(|m| line.len() - t.len() <= 3 && t.starts_with(m));
        match (fence, mark) {
            (None, Some(m)) => fence = Some((at, m)),
            (Some((s, m)), Some(n)) if m == n => {
                out.push((s, at + line.len()));
                fence = None;
            }
            (Some(_), _) => {}
            (None, None) => prose.push((at, at + line.len())),
        }
        at += line.len();
    }
    if let Some((s, _)) = fence {
        out.push((s, text.len()));
    }
    // 行内代码只在围栏外面找（同一段里可以跨行）
    let b = text.as_bytes();
    let run = |i: usize| b[i..].iter().take_while(|&&x| x == b'`').count();
    for (s, e) in merged(&prose) {
        let mut i = s;
        while i < e {
            if b[i] != b'`' {
                i += 1;
                continue;
            }
            let n = run(i);
            let mut k = i + n;
            let mut close = None;
            while k < e {
                if b[k] == b'`' {
                    let m = run(k).min(e - k);
                    if m == n {
                        close = Some(k + m);
                        break;
                    }
                    k += m;
                } else {
                    k += 1;
                }
            }
            match close {
                Some(end) => {
                    out.push((i, end));
                    i = end;
                }
                None => i += n,
            }
        }
    }
    out
}

/// 挨着的几段并成一段
fn merged(spans: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for &(s, e) in spans {
        match out.last_mut() {
            Some(last) if last.1 == s => last.1 = e,
            _ => out.push((s, e)),
        }
    }
    out
}

/// 模型自己写的光秃秃的 `[n]`（论文的参考文献号之类，不是引用）前面加一个反斜杠：界面照字面画、不当编号
/// （不加的话和换好的 `[n]` 分不出来，会画成上标、点开是不相干的那一段）。`keep` 里的号不动：站主这一回照界面上的号
/// 写过的（`chat::numbers::Turn::aliases`）。要在换号（[`number_by`]）之前做；后面跟着 `(` 的是链接，不动
pub fn escape_bare(text: &str, keep: &[usize]) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 8);
    let mut last = 0;
    for (s, e, n) in bare_groups(text) {
        if keep.contains(&n) || (s > 0 && b[s - 1] == b'\\') || b.get(e) == Some(&b'(') {
            continue;
        }
        out.push_str(&text[last..s]);
        out.push('\\');
        last = s;
    }
    out.push_str(&text[last..]);
    out
}

/// 文字里光秃秃的 `[n]`（站主照界面上的号写的），按出现的顺序、不重复
pub fn bare(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for (_, _, n) in bare_groups(text) {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// 认编号用的一份：光秃秃的 `[n]` 在 `aliases` 里的换成它对着的编号（`[P123]`），别的原样。只用来找编号，不存、不给人看
pub fn with_aliases(text: &str, aliases: &[(usize, Handle)]) -> String {
    if aliases.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut last = 0;
    for (s, e, n) in bare_groups(text) {
        if let Some((_, h)) = aliases.iter().find(|(m, _)| *m == n) {
            out.push_str(&text[last..s]);
            out.push_str(&format!("[{h}]"));
            last = e;
        }
    }
    out.push_str(&text[last..]);
    out
}

/// 页边注的一条
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cite {
    pub n: usize,
    /// 原文 / 旁注 / 注释 / 导读 / 译文 / 网页……
    pub kind: String,
    /// 《书名》 作者；网页的标题
    pub src: String,
    /// 段落号 · 第几页；网站 · 取回的日子
    pub loc: String,
    pub text: String,
    /// 对照译文（或原著）
    pub translation: Option<String>,
    pub translation_loc: Option<String>,
    /// 原文层里的材料，打开时去那一段
    pub material: Option<String>,
    /// 知识库的块
    pub passage: Option<i64>,
    /// 文献库里的条目（一步到文献库）
    pub item: Option<i64>,
    /// 网页：网址、取回的那一页
    pub url: Option<String>,
    pub web_page: Option<i64>,
    /// 出自文献库的 PDF：附件、物理页码（「在阅读器里打开」跳到那一页、亮出这一段，1.2.0 第 3 期）
    pub attachment: Option<i64>,
    pub pdf_page: Option<i64>,
    /// 出自Sources 里的本机 PDF（`kb_files.id`，1.3.0 第 5 期）：「在阅读器里打开」只看
    pub file: Option<i64>,
    /// 网页这一段后面的图（下载了的，1.3.0）：界面用 `rl-file://localhost/web-image/<id>` 显示
    pub images: Vec<CiteImage>,
    /// 出自Sources 里的本机文件（1.3.0）：页边注里「打开原文件」
    pub open_file: bool,
    /// 是哪一段（`P123` / `W45`）：存下来，以后拼编号表、老对话补号都认它
    #[serde(rename = "handle", skip_serializing_if = "Option::is_none", serialize_with = "handle_ser")]
    pub key: Option<Handle>,
}

fn handle_ser<S: serde::Serializer>(h: &Option<Handle>, s: S) -> Result<S::Ok, S::Error> {
    match h {
        Some(h) => s.serialize_str(&h.to_string()),
        None => s.serialize_none(),
    }
}

/// 页边注里的一张图
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiteImage {
    /// web：网页里的图（`web_images`）；kb：知识库里的图（`kb_images`，1.3.0 第 4 期）
    pub kind: &'static str,
    pub id: i64,
    pub caption: String,
}

fn kind_of(src: &retrieve::Source, role: &str) -> String {
    match (src.kind.as_str(), role) {
        ("full", "sidenote") => "旁注".into(),
        ("full", "note") => "注释".into(),
        ("full", "guide") => "导读".into(),
        ("full", _) if src.translation => "译文".into(),
        ("full", _) => "原文".into(),
        (k, _) => retrieve::kind_name(k).into(),
    }
}

/// 查出编号对着的段落，按 `ids` 的顺序编号；库里没有的跳过
pub fn cites(c: &Connection, ids: &[Handle]) -> Result<Vec<Cite>, String> {
    let mut k = 0;
    cites_with(c, ids, |_| {
        k += 1;
        k
    })
}

/// 同上，号照这支对话的表给（新的接着往下编，记进表里）
pub fn cites_in(c: &Connection, ids: &[Handle], table: &mut Numbers) -> Result<Vec<Cite>, String> {
    cites_with(c, ids, |h| table.assign(h))
}

/// 这个编号库里还有没有
pub fn exists(c: &Connection, h: Handle) -> Result<bool, String> {
    Ok(match h {
        Handle::P(pid) => passages::get(c, pid)?.is_some(),
        Handle::W(bid) => crate::web::store::block(c, bid)?.is_some(),
    })
}

/// 这一段出自搜索快照：Some(那一条的结果网址，按段落编号对回 `web_blocks`；对不上是 None)；不是搜索快照：None
fn search_hit(c: &Connection, material: i64, anchor: Option<&str>) -> Result<Option<Option<String>>, String> {
    use rusqlite::OptionalExtension;
    let url: Option<Option<String>> = c
        .query_row(
            "SELECT (SELECT b.heading FROM web_blocks b WHERE b.page_id = w.id AND b.key = ?2 ORDER BY b.seq LIMIT 1)
             FROM kb_materials m JOIN web_pages w ON w.id = CAST(m.source_ref AS INTEGER)
             WHERE m.id = ?1 AND m.source_kind = 'web_page' AND w.kind = 'search'",
            rusqlite::params![material, anchor],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(crate::common::err)?;
    Ok(url.map(|u| u.map(|h| h.trim().to_string()).filter(|h| h.starts_with("http://") || h.starts_with("https://"))))
}

/// 查出编号对着的段落；`n_of` 只在查到了的时候调（库里没有的不占号）
fn cites_with(c: &Connection, ids: &[Handle], mut n_of: impl FnMut(Handle) -> usize) -> Result<Vec<Cite>, String> {
    let mut partners: std::collections::HashMap<i64, Option<Partner>> = std::collections::HashMap::new();
    let mut out = Vec::new();
    for id in ids {
        match *id {
            Handle::P(pid) => {
                let Some(p) = passages::get(c, pid)? else { continue };
                let n = n_of(*id);
                let src = retrieve::source(c, p.material_id)?;
                let pair = retrieve::pair_of(c, &p, &mut partners)?;
                let by = if src.sub.is_empty() { String::new() } else { format!(" {}", src.sub) };
                // 搜索快照里的一条：和 [W..] 一样写「搜索结果」、带那一条的网址（快照自己的 search:// 不给）
                let hit = search_hit(c, p.material_id, p.anchor.as_deref())?;
                out.push(Cite {
                    n,
                    kind: if hit.is_some() { "搜索结果".into() } else { kind_of(&src, &p.role) },
                    src: format!("《{}》{by}", src.title),
                    loc: retrieve::locator(&p),
                    text: p.text.clone(),
                    translation: (!pair.is_empty()).then(|| pair.iter().map(|q| q.text.as_str()).collect::<Vec<_>>().join("\n")),
                    translation_loc: pair.first().map(retrieve::locator),
                    material: Some(src.uid.clone()),
                    passage: Some(p.id),
                    item: src.item,
                    url: hit.flatten().or_else(|| src.url.clone()),
                    web_page: None,
                    attachment: p.attachment,
                    pdf_page: p.pdf_page,
                    file: if p.attachment.is_none() && p.pdf_page.is_some() { src.pdf_file } else { None },
                    // 这一段后面的图、图片材料那张（1.3.0 第 4 期）
                    images: super::images::for_passages(c, &[p.id])?.into_iter().map(|x| CiteImage { kind: x.kind, id: x.id, caption: x.caption }).collect(),
                    open_file: src.local_file,
                    key: Some(*id),
                });
            }
            Handle::W(bid) => {
                let Some((b, page)) = crate::web::store::block(c, bid)? else { continue };
                let n = n_of(*id);
                let saved = match super::store::by_source(c, "web_page", &page.id.to_string())? {
                    Some(uid) => Some(super::store::material_get(c, &uid)?),
                    None => None,
                };
                let is_search = page.is_search();
                let mut loc = vec![if is_search { crate::web::provider_label(&page.site).to_string() } else { page.site.clone() }];
                // 1.3.0 起是引擎的位置写法（「第 2 页〈小标题〉第 3 段」）；以前存的写小标题、页码；搜索快照写「第 N 条」
                if !b.label.is_empty() {
                    loc.push(b.label.clone());
                } else {
                    if !b.heading.is_empty() {
                        loc.push(b.heading.clone());
                    }
                    if let Some(pg) = b.page {
                        loc.push(format!("第 {pg} 页"));
                    }
                }
                let images = crate::web::store::images_after(c, &[b.id])?.into_iter().filter(|im| im.sha256.is_some()).map(|im| CiteImage { kind: "web", caption: im.words(), id: im.id }).collect();
                loc.push(format!("{} {}", if is_search { "搜于" } else { "取于" }, crate::text::local_day(&page.fetched_at)));
                let url = if is_search {
                    let h = b.heading.trim();
                    (h.starts_with("http://") || h.starts_with("https://")).then(|| h.to_string())
                } else {
                    Some(page.final_url.clone())
                };
                out.push(Cite {
                    n,
                    kind: if is_search { "搜索结果" } else { "网页" }.into(),
                    src: if page.title.is_empty() { page.site.clone() } else { page.title.clone() },
                    loc: loc.join(" · "),
                    text: b.text.clone(),
                    translation: None,
                    translation_loc: None,
                    material: saved.as_ref().map(|m| m.uid.clone()),
                    passage: None,
                    item: None,
                    url,
                    web_page: Some(page.id),
                    attachment: None,
                    pdf_page: None,
                    file: None,
                    images,
                    open_file: false,
                    key: Some(*id),
                });
            }
        }
    }
    Ok(out)
}

/// 页边注的编号顺序
#[cfg(test)]
pub fn order_of(cites: &[Cite]) -> Vec<Handle> {
    cites.iter().filter_map(|x| x.key).collect()
}

/// 一段回答里的编号：查库、换成 [n]，返回（换好的文字, 页边注）
#[cfg(test)]
pub fn resolve(c: &Connection, text: &str) -> Result<(String, Vec<Cite>), String> {
    let cites = cites(c, &handles(text))?;
    Ok((number(text, &order_of(&cites)), cites))
}

#[cfg(test)]
mod tests {
    use super::Handle::{P, W};
    use super::*;

    #[test]
    fn saved_writing_cites_only_handles_that_are_not_links_code_or_labels() {
        for (text, want) in [
            ("分组 [W3, C1；P5–7] 再引 [W3、P5，C2]", vec![W(3), P(5), P(6), P(7)]),
            ("挨着写 [P12][P34]、【W56】、[w27/W12]、[ p8 ]", vec![P(12), P(34), W(56), W(27), W(12), P(8)]),
            ("[P12–P15]；[P1–9999]", vec![P(12), P(13), P(14), P(15), P(1), P(9999)]),
            ("条件 [C1] 和 [C2]", vec![]),
            ("见 [P08](https://example.org/p8)、![P3](images/x.png)", vec![]),
            ("[P08] 和 [W012, P5] 带前导零", vec![]),
            ("代码 `[P12]`\n```\n[P13]\n```\n正文 [P14]", vec![P(14)]),
            ("引用式 [说明][P7]、[P7]、[P9][src]\n\n[P7]: https://example.org/7\n[src]: <../a.md>\n", vec![]),
            ("[P7]: 原文说分工受市场限制", vec![P(7)]),
            ("[P7]（见原文）后面是全角括号", vec![P(7)]),
            ("[P12, 条件] [P] [PW1] [P7 没收\n]", vec![]),
        ] {
            assert_eq!(cited(text), want, "{text}");
        }
    }

    #[test]
    fn handles_become_numbers_in_order() {
        let t = "分工靠交换 [P12]，市场小就分不细【P34】。又见 [P12, W56] 和 [W56][P99]。这里 [1] 和 [P] 不动，[P7 不完整。";
        assert_eq!(handles(t), [P(12), P(34), W(56), P(99)]);
        assert_eq!(number(t, &[P(12), P(34), W(56), P(99)]), "分工靠交换 [1]，市场小就分不细[2]。又见 [1][3] 和 [3][4]。这里 [1] 和 [P] 不动，[P7 不完整。");
        // 不认识的那一处原样留着；P5 和 W5 是两个编号
        assert_eq!(number("甲 [P12] 乙 [P5, P12] 丙 [W12]", &[P(12)]), "甲 [1] 乙 [P5, P12] 丙 [W12]");
        assert_eq!(handles("[p7]；[ P8 ]"), [P(7), P(8)]);
        assert_eq!(W(3).to_string(), "W3");
        // 范围：两头各一个编号，中间一条线
        let r = "航海条例 [P2685–P2690]，又见 [P10-12, W4]。";
        assert_eq!(handles(r), [P(2685), P(2690), P(10), P(12), W(4)]);
        assert_eq!(number(r, &[P(2685), P(2690), P(10), P(12), W(4)]), "航海条例 [1]–[2]，又见 [3]–[4][5]。");
        // 斜线和逗号一样分隔
        let s = "见 [W27/W12]、[P12 / P13] 和【P5／W6】。";
        assert_eq!(handles(s), [W(27), W(12), P(12), P(13), P(5), W(6)]);
        assert_eq!(number(s, &[W(27), W(12), P(12), P(13), P(5), W(6)]), "见 [1][2]、[3][4] 和[5][6]。");
    }

    #[test]
    fn only_leading_handles_are_delivered_and_quoted_ones_are_defanged() {
        let t = "\n[P1] 《国富论》 · 第 3 段\n正文里转述的 [W5]\n  对照 [P2, P3]：译文\n- [P9] 列表里的\n[W4] 那一段说 [P8]";
        assert_eq!(leading(t), [P(1), P(2), P(3), W(4)]);
        let d = defang("见 [W5] 和【P6】，[1] 不动");
        assert_eq!(d, "见 ［W5］ 和〖P6〗，[1] 不动");
        assert!(handles(&d).is_empty());
        assert_eq!(defang("没有编号"), "没有编号");
    }
}
