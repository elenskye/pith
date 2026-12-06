//! 写报告之前的核对（`decisions/0069`「核对」）：过不了整个调用不写，错误交回模型，说哪一块哪个编号。
//!
//! 1. 正文、短答、表格、引文、来源、没查到的里每个 `[P..]` / `[W..]` 都是这段对话读过、库里还在、不是这份报告自己的那一段；
//!    `[C..]` 是这段对话算过的。光写数字的 `[3]`、`【3】`、范围 `[P12–P15]`（只核得了两头）不收；标题、图的系列名、横轴、对照表的格子里不写编号。
//! 2. 图上每个是数的点都写 `ref`：段的那段原文里找得到这个数（千分位、百分号、全半角、万亿都认；日期不算；
//!    图上的位数可以比原文少、照四舍五入，不能多；原文写「下降 3.2%」的图上可以写 −3.2），计算的那次结果也一样。
//!    对照表里写成字的格子不核数，写成字的数（「21.3%」）照数核。
//! 3. 来源的 `producer` 认得（`research_engine::trust::ProducerKind` 的键）。
//! 4. `edit`：上一版里原样留着的部分不再核（那时核过；迁过来的旧调查里有不合新规矩的），只核新的和改了的。

use research_engine::dec::Dec;
use research_engine::numbers;
use research_engine::trust::ProducerKind;
use serde_json::Value;

use super::refs::{self, Ref};
use super::{Block, Calcs, Doc, FigureKind, Source, producer_keys};
use crate::kb::cite::Handle;

const TAIL: &str = "整份报告没有写，改了再交。";

/// 一段为什么引不了（`None` 是引得了）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    /// 这段对话没读过
    NotRead,
    /// 库里没有这一段了（或者根本没有）
    Gone,
    /// 是这份报告自己种进知识库的那一段
    Own,
}

/// 图上的数对得上原文的数：一样，或原文的数四舍五入到图上的位数正好是它（原文 21.3 → 图 21 行；原文 21 → 图 21.4 不行）
pub fn close(source: Dec, y: Dec) -> bool {
    let y = y.trimmed();
    source == y || (y.places() < source.places() && source.round(y.places()) == y)
}

/// 像日期的数（「2023 年」「6 月」「15 号」）：整数，后面（隔着空格也算）紧跟年、月、日、号，大小也像（年份、1–12 月、1–31 日）。
/// 不拿来对图上的数；「10.9 年」「工龄 12 年」「4 个月」不是日期
fn is_date(cs: &[char], q: &numbers::Quantity) -> bool {
    if q.number.trimmed().places() != 0 {
        return false;
    }
    let mut i = q.span.start;
    while i < cs.len() && !(cs[i].is_ascii_digit() || ('０'..='９').contains(&cs[i])) {
        i += 1;
    }
    while i < cs.len() && (cs[i].is_ascii_digit() || ('０'..='９').contains(&cs[i]) || matches!(cs[i], ',' | '，')) {
        i += 1;
    }
    while i < cs.len() && matches!(cs[i], ' ' | '\u{3000}') {
        i += 1;
    }
    let Ok(n) = q.number.trimmed().to_string().parse::<i64>() else { return false };
    match cs.get(i) {
        Some('年') => (1000..=2200).contains(&n),
        Some('月') => (1..=12).contains(&n),
        Some('日' | '号' | '號') => (1..=31).contains(&n),
        _ => false,
    }
}

/// 写在前面就说明是往下的词：原文「下降 3.2%」，图上可以写 −3.2
const DOWN: [&str; 6] = ["下降", "减少", "下跌", "降低", "回落", "缩小"];

/// 这段原文里有没有这个数（写出来的数，或换成基本单位的值；日期不算）。负数：原文里是正的、前面几个字里有「下降」「减少」这类词的也算
pub fn number_in(text: &str, y: Dec) -> bool {
    let cs: Vec<char> = text.chars().collect();
    let hit = |q: &numbers::Quantity, y: Dec| close(q.number, y) || q.base().is_some_and(|b| close(b, y));
    let all: Vec<numbers::Quantity> = numbers::scan(text).iter().flat_map(|f| f.quantities().into_iter().cloned()).filter(|q| !is_date(&cs, q)).collect();
    if all.iter().any(|q| hit(q, y)) {
        return true;
    }
    let Some(up) = Dec::ZERO.sub(y).filter(|_| y < Dec::ZERO) else { return false };
    all.iter().filter(|q| q.number >= Dec::ZERO && hit(q, up)).any(|q| {
        let from = q.span.start.saturating_sub(8);
        let before: String = cs[from..q.span.start.min(cs.len())].iter().collect();
        DOWN.iter().any(|w| before.contains(w))
    })
}

/// 写成字的数怎么认（和报告页画图的 `numOf` 同一个规矩）：可选负号、数字（可带千分位）、可选小数、可选百分号，前后可以有空白
pub fn number_text(s: &str) -> Option<Dec> {
    let t = s.trim().strip_suffix(['%', '％']).unwrap_or(s.trim()).trim_end();
    let (neg, body) = match t.strip_prefix(['-', '−']) {
        Some(rest) => (true, rest),
        None => (false, t),
    };
    let (int, frac) = body.split_once('.').unwrap_or((body, ""));
    let ok_int = !int.is_empty() && int.chars().all(|c| c.is_ascii_digit() || c == ',') && int.starts_with(|c: char| c.is_ascii_digit());
    if !ok_int || (body.contains('.') && (frac.is_empty() || !frac.chars().all(|c| c.is_ascii_digit()))) {
        return None;
    }
    Dec::parse(&format!("{}{}", if neg { "-" } else { "" }, body.replace(',', "")))
}

/// 点上的 y 当数读：数，或写成字的数（[`number_text`]）
pub fn y_number(y: &Value) -> Option<Dec> {
    match y {
        Value::Number(n) => Dec::parse(&n.to_string()),
        Value::String(s) => number_text(s),
        _ => None,
    }
}

fn shown(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

/// 模型写的字里不能有光写数字的方括号（页上会当成旁注的号）
fn no_bare(t: &str, at: &str) -> Result<(), String> {
    match refs::bare(t) {
        Some(b) => Err(format!("{at}里的「{b}」只有数字：引原文写原来的编号（[P12]、[W3]、计算的 [C1]），页上的 [1]、[2] 由程序换；不是引用的数别加方括号。{TAIL}")),
        None => Ok(()),
    }
}

/// 不出旁注的地方（标题、图的系列名、横轴、对照表的格子）不能写编号
fn no_refs(t: &str, at: &str) -> Result<(), String> {
    no_bare(t, at)?;
    match refs::refs_in(t).first() {
        Some(r) => Err(format!("{at}里不能写编号 [{r}]：编号写在正文、短答、表格、图注里，图上的点写在 ref 里。{TAIL}")),
        None => Ok(()),
    }
}

/// 来源除了程序填的等级、理由以外一样
fn same_source(a: &Source, b: &Source) -> bool {
    (a.cite.as_str(), a.title.as_str(), a.url.as_str(), a.producer.as_str()) == (b.cite.as_str(), b.title.as_str(), b.url.as_str(), b.producer.as_str())
}

/// 核一份报告。`before` 是上一版（`edit`）：上一版里原样留着的块、来源、短答、没查到的那时已经核过，只核新的和改了的
/// （迁过来的旧调查里有空着 ref 的引文和来源，不改它们就不再核）
pub fn check(doc: &Doc, before: Option<&Doc>, known: &dyn Fn(Handle) -> Option<Miss>, calcs: &Calcs, text_of: &dyn Fn(Handle) -> Option<String>) -> Result<(), String> {
    if doc.title.trim().is_empty() {
        return Err(format!("报告要有标题（title）。{TAIL}"));
    }
    if doc.short.trim().is_empty() {
        return Err(format!("报告要有短答（short）：三到五句，先回答问题本身。{TAIL}"));
    }
    if doc.blocks.is_empty() {
        return Err(format!("报告要有正文：blocks 至少一块。{TAIL}"));
    }
    let changed = |now: &str, old: Option<&str>| old != Some(now);
    let in_ledger = |r: Ref, at: &str| -> Result<(), String> {
        match r {
            Ref::C(n) if !calcs.contains_key(&n) => Err(format!("{at}的 [{r}] 不是这段对话算过的（calculate 的结果开头是 C1、C2……）：先用 calculate 算，引它给的编号。{TAIL}")),
            Ref::C(_) => Ok(()),
            _ => match known(r.handle().expect("段")) {
                None => Ok(()),
                Some(Miss::NotRead) => Err(format!("{at}的 [{r}] 不在这段对话读过的原文里：只引读过的（kb_search、kb_read、web_fetch、子代理找到读到的编号）；没读过的先读，查不到的写进 gaps。{TAIL}")),
                Some(Miss::Gone) => Err(format!("{at}的 [{r}] 找不到原文（库里没有这一段）：只引读过、还在的原文；查不到的写进 gaps。{TAIL}")),
                Some(Miss::Own) => Err(format!("{at}的 [{r}] 是这份报告自己种进知识库的那一段：不能拿报告证明报告，引它原来的出处。{TAIL}")),
            },
        }
    };
    let texts = |t: &str, at: &str| -> Result<(), String> {
        no_bare(t, at)?;
        if let Some(g) = refs::groups(t).into_iter().find(|g| !g.ranges.is_empty()) {
            return Err(format!("{at}的「{}」是一段范围：报告里逐个写读过的编号（[P12, P13]），程序逐个核。{TAIL}", &t[g.start..g.end]));
        }
        for r in refs::refs_in(t) {
            in_ledger(r, at)?;
        }
        Ok(())
    };
    if changed(&doc.title, before.map(|d| d.title.as_str())) {
        no_refs(&doc.title, "标题")?;
    }
    if changed(&doc.short, before.map(|d| d.short.as_str())) {
        texts(&doc.short, "短答")?;
    }
    for b in &doc.blocks {
        if before.is_some_and(|d| d.blocks.contains(b)) {
            continue;
        }
        let id = b.id();
        let at = format!("块 {id} ");
        for t in b.texts() {
            texts(t, &at)?;
        }
        match b {
            Block::Quote { cite, .. } => match Ref::parse(cite) {
                Some(r @ (Ref::P(_) | Ref::W(_))) => in_ledger(r, &format!("引文 {id} "))?,
                _ => return Err(format!("引文 {id} 的 ref 要写原文的编号（如 W3、P12）。{TAIL}")),
            },
            Block::Table { head, rows, .. } => {
                if let Some(i) = rows.iter().position(|r| !head.is_empty() && r.len() != head.len()) {
                    return Err(format!("表 {id} 的第 {} 行有 {} 格，表头有 {} 格：每行和表头一样宽。{TAIL}", i + 1, rows[i].len(), head.len()));
                }
            }
            Block::Figure { kind, series, .. } => figure(id, *kind, series, &in_ledger, calcs, text_of)?,
            _ => {}
        }
    }
    for (i, s) in doc.sources.iter().enumerate() {
        if before.is_some_and(|d| d.sources.iter().any(|o| same_source(o, s))) {
            continue;
        }
        let at = format!("来源第 {} 条", i + 1);
        no_bare(&s.title, &at)?;
        match Ref::parse(&s.cite) {
            Some(r @ (Ref::P(_) | Ref::W(_))) => in_ledger(r, &at)?,
            _ => return Err(format!("{at}的 ref 要写原文的编号（如 W3、P12）。{TAIL}")),
        }
        if !ProducerKind::ALL.iter().any(|k| k.key() == s.producer) {
            return Err(format!("{at}的 producer「{}」不认得：写 {} 之一（拿不准用 source_rank 看看）。{TAIL}", s.producer, producer_keys()));
        }
    }
    if changed(&doc.gaps, before.map(|d| d.gaps.as_str())) {
        texts(&doc.gaps, "没查到的")?;
    }
    Ok(())
}

fn figure(id: &str, kind: FigureKind, series: &[super::Series], in_ledger: &dyn Fn(Ref, &str) -> Result<(), String>, calcs: &Calcs, text_of: &dyn Fn(Handle) -> Option<String>) -> Result<(), String> {
    if series.is_empty() || series.iter().all(|s| s.points.is_empty()) {
        return Err(format!("图 {id} 没有数据：series 里每条写 name 和 points（x、y、ref）。{TAIL}"));
    }
    for s in series {
        no_refs(&s.name, &format!("图 {id} 的系列名「{}」", s.name))?;
        for p in &s.points {
            let at = format!("图 {id}「{}」{} 那一点", s.name, shown(&p.x));
            no_refs(&shown(&p.x), &format!("{at}的 x "))?;
            let cite = p.cite.trim();
            let y = y_number(&p.y);
            // 对照表里写成字的格子（「16–24 岁」）：不核数（格子里也不写编号，写在 ref 里），写了编号就要在账里；
            // 写成字的数（「21.3%」「1,234」）页上照数画，和 line、bar 一样核
            if kind == FigureKind::Compare && y.is_none() {
                no_refs(&shown(&p.y), &format!("{at}的格子"))?;
                if !cite.is_empty() {
                    let r = Ref::parse(cite).ok_or_else(|| format!("{at}的 ref「{cite}」认不出：写 P12、W3 或 C1。{TAIL}"))?;
                    in_ledger(r, &at)?;
                }
                continue;
            }
            let Some(y) = y else {
                return Err(format!("{at}的 y「{}」不是数：line、bar、dot 的点只放数（要写字的用 compare）。{TAIL}", shown(&p.y)));
            };
            if cite.is_empty() {
                return Err(format!("{at}没写 ref：每个数写出处（原文的编号，或计算的 C1、C2）。{TAIL}"));
            }
            let r = Ref::parse(cite).ok_or_else(|| format!("{at}的 ref「{cite}」认不出：写 P12、W3 或 C1。{TAIL}"))?;
            in_ledger(r, &at)?;
            match r {
                Ref::C(n) => {
                    let c = &calcs[&n];
                    let ok = Dec::parse(&c.value).is_some_and(|v| close(v, y));
                    // 图上的位数可以比算出来的少（四舍五入），不能多
                    if !ok {
                        return Err(format!("{at}写的是 {y}，[{r}] 算出来是 {}（{}）：对不上。{TAIL}", c.value, c.expr));
                    }
                }
                _ => {
                    let h = r.handle().expect("段");
                    let Some(text) = text_of(h) else {
                        return Err(format!("{at}：找不到 [{r}] 的原文，图上的数核不了。换一段读过的原文，或先读一遍。{TAIL}"));
                    };
                    if !number_in(&text, y) {
                        return Err(format!("{at}写的是 {y}，[{r}] 那段原文里没有这个数：图上的数要照原文写（要换算的先用 calculate 算，ref 写 C 的编号）。{TAIL}"));
                    }
                }
            }
        }
    }
    Ok(())
}
