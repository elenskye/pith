//! 拿到报告以后的改动和送检版比：只该改报告标出的段。对齐、切块用 `against.rs` 的。
//!
//! - 没标出的块，字和送检版不一样的（行尾空白、换行符不算）是 `unmarked`，要改回来；站主自己要改的是 `kept`，只提醒。
//!   表格一行一行看，行数、列数变了的整张看。
//!   少了、多了、并了、拆了、挪了位置的，对照基准已经说过就不重复；说不到的（第一层里改过、现在又变回去）在这里说。
//! - 标出的段里多出来的数、比例、占位符，基准的任一章有同样的一项，是 `borrowed`，只提醒；送检版里就带着的也算
//!   （上一轮放进来的）。数量单位和 `against.rs` 同一套：人次件户这类一边写了一边没写的算一样（表里的 `12,480` 和「12,480 人」）。

use std::collections::{BTreeMap, HashMap, HashSet};

use super::{Block, Body, Finding, Group, Item, MEASURES, Paired, Passage, Share, Side, Sort, blocks, bare, finding, head, order, rewritten, runs};
use crate::reports::layout::OUTLINE;

/// 拿来比的送检版，和各家报告在它上面标出的段、站主要改的段
#[derive(Default)]
pub(in crate::reports) struct Sent {
    /// （文件, 全文），照大纲的先后
    pub(in crate::reports) chapters: Vec<(String, String)>,
    /// 先后准不准；不准就不查调没调过序
    pub(in crate::reports) ordered: bool,
    /// 标出的行：文件 → （起, 止），含首尾。一份清单都还没有是 `None`，只认送检版里带着的数
    pub(in crate::reports) marks: Option<BTreeMap<String, Vec<(usize, usize)>>>,
    /// 站主自己要改的：文件 → 段里任意一行
    pub(in crate::reports) owner: BTreeMap<String, Vec<usize>>,
}

impl Sent {
    fn text(&self, file: &str) -> Option<&str> {
        self.chapters.iter().find(|(name, _)| name == file).map(|(_, text)| text.as_str())
    }
}

/// 能单独标出的一处：一块，表格是一行
pub(in crate::reports) struct Piece {
    pub(in crate::reports) line: usize,
    pub(in crate::reports) end: usize,
    pub(in crate::reports) row: bool,
    /// 哪一种块
    pub(in crate::reports) kind: u8,
    /// 行尾的空白不要；脚注前面带标签
    pub(in crate::reports) text: String,
}

pub(in crate::reports) fn pieces(md: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    for block in blocks(bare(md)) {
        let kind = block.kind();
        match &block.body {
            Body::Table(rows) => out.extend(rows.iter().map(|(line, _)| Piece { line: *line, end: *line, row: true, kind, text: row_text(&block, *line).into() })),
            _ => {
                let text = block.raw.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
                let text = block.label.as_ref().map_or(text.clone(), |label| format!("[^{label}]: {text}"));
                out.push(Piece { line: block.line, end: block.end, row: false, kind, text });
            }
        }
    }
    out
}

/// 表格里在原文第 `line` 行的那一行
fn row_text(table: &Block, line: usize) -> &str {
    table.raw.lines().nth(line - table.line).unwrap_or_default().trim()
}

/// 基准各章里出现过的数、比例、占位符
struct Finals {
    units: HashMap<(Sort, String), HashSet<Option<usize>>>,
    /// 图、表、章节的编号，要整个一样：「表 2-2」不能拿两个 2 凑
    labels: HashSet<String>,
    shares: Vec<(Sort, Share)>,
    /// 看得见的字，认汉字写的数用
    plain: String,
}

fn passages(block: &Block) -> Vec<&Passage> {
    match &block.body {
        Body::Table(rows) => rows.iter().flat_map(|(_, row)| row).collect(),
        _ => block.passage().into_iter().collect(),
    }
}

fn lendable(item: &Item) -> bool {
    matches!(item.sort, Sort::Mark | Sort::Number | Sort::Ratio)
}

fn items<'b>(blocks: impl IntoIterator<Item = &'b Block>) -> impl Iterator<Item = &'b Item> {
    blocks.into_iter().flat_map(passages).flat_map(|passage| &passage.items).filter(|item| lendable(item))
}

impl Finals {
    fn new(base: &Side<'_>) -> Self {
        let mut out = Self { units: HashMap::new(), labels: HashSet::new(), shares: Vec::new(), plain: String::new() };
        for (_, md) in &base.chapters {
            let blocks = blocks(bare(md));
            for item in items(&blocks) {
                if let Some(label) = &item.label {
                    out.labels.insert(label.clone());
                    continue;
                }
                out.units.entry((item.sort, item.key.clone())).or_default().insert(item.measure.map(|m| m.unit));
                out.shares.extend(item.share.map(|share| (item.sort, share)));
            }
            for passage in blocks.iter().flat_map(passages) {
                out.plain.push_str(&passage.plain);
                out.plain.push('\n');
            }
        }
        out
    }

    fn has(&self, item: &Item) -> bool {
        if let Some(label) = &item.label {
            return self.labels.contains(label);
        }
        let unit = item.measure.map(|m| m.unit);
        let fits = |other: &Option<usize>| *other == unit
            || matches!((*other, unit), (Some(unit), None) | (None, Some(unit)) if MEASURES[unit].1);
        self.units.get(&(item.sort, item.key.clone())).is_some_and(|units| units.iter().any(fits))
            // `三成` 和 `30%`、`3 个` 和「三个」
            || item.share.is_some_and(|share| self.shares.iter().any(|(sort, other)| *sort != item.sort && share.same(*other)))
            || item.sort == Sort::Number && {
                let mut gone = vec![item];
                rewritten(&mut gone, "", &self.plain);
                gone.is_empty()
            }
    }
}

/// 一段里多出来的，哪些可以从终稿别处拿
pub(super) struct Lend<'a> {
    finals: &'a Finals,
    /// 标出的段：终稿里有的都行。否则只认送检版里就多出来的，每样几个
    marked: bool,
    /// 表格的每一行标没标出；不是表格、行对不上的是空的
    rows: Vec<bool>,
    carried: HashMap<(Sort, String), usize>,
}

impl Lend<'_> {
    /// 接着看表格的第几行
    pub(super) fn row(&mut self, at: usize) {
        if let Some(&marked) = self.rows.get(at) {
            self.marked = marked;
        }
    }

    pub(super) fn take<'p>(&mut self, extra: &mut Vec<&'p Item>) -> Vec<&'p Item> {
        let mut out = Vec::new();
        extra.retain(|item| {
            if !lendable(item) || !self.finals.has(item) {
                return true;
            }
            if !self.marked {
                match self.carried.get_mut(&(item.sort, item.key.clone())) {
                    Some(n) if *n > 0 => *n -= 1,
                    _ => return true,
                }
            }
            out.push(*item);
            false
        });
        out
    }
}

/// 对照基准那一遍里，段落的事已经说过的块
#[derive(Default)]
pub(super) struct Told<'a> {
    /// 基准的这一章；基准里没有是 `None`
    pub(super) old: Option<&'a str>,
    pub(super) base: HashSet<usize>,
    pub(super) now: HashSet<usize>,
}

pub(super) struct Since<'a> {
    sent: &'a Sent,
    finals: Finals,
}

impl<'a> Since<'a> {
    pub(super) fn new(sent: &'a Sent, base: &Side<'_>) -> Self {
        Self { sent, finals: Finals::new(base) }
    }

    /// 这一章和送检版不一样
    pub(super) fn edited(&self, file: &str, new: &str) -> bool {
        self.sent.text(file).is_some_and(|text| text != new)
    }

    /// 把现在的块对回送检版。送检版里没有这一章是 `None`
    pub(super) fn link(&self, file: &str, new: &str) -> Option<Link<'_>> {
        let text = self.sent.text(file)?;
        let pair = Paired::new(text, new);
        let marks = self.sent.marks.as_ref().map(|marks| marks.get(file).map_or(&[][..], Vec::as_slice));
        let hit = |line: usize, end: usize| marks.unwrap_or_default().iter().any(|(from, to)| *from <= end && line <= *to);
        let marked: Vec<bool> = pair.base.iter().map(|block| hit(block.line, block.end)).collect();
        let lines = self.sent.owner.get(file).map_or(&[][..], Vec::as_slice);
        let wanted = |line: usize, end: usize| lines.iter().any(|at| (line..=end).contains(at));
        let owner = pair.base.iter().map(|block| wanted(block.line, block.end)).collect();
        let rows = pair.base.iter().map(|block| match &block.body {
            Body::Table(rows) => rows.iter().map(|(line, _)| (hit(*line, *line), wanted(*line, *line))).collect(),
            _ => Vec::new(),
        }).collect();

        let aligner = pair.aligner();
        let (all_sent, all_now) = aligner.bodies();
        let groups = pair.in_step().or_else(|| aligner.groups());
        let mut from: Vec<Vec<usize>> = vec![Vec::new(); pair.now.len()];
        let mut swapped = Vec::new();
        let mut gone = Vec::new();
        if let Some(groups) = &groups {
            let mut spots = vec![None; pair.now.len()];
            for group in groups {
                for &n in &group.now {
                    from[n] = group.base.clone();
                    if !group.moved {
                        spots[n] = group.base.first().copied().zip(group.base.last().copied());
                    }
                }
            }
            let (free_sent, free_now) = aligner.free(groups);
            gone = free_sent;
            // 改得几乎没有一样的字、没对上的：夹在同一个空当里的当作改写，先认标出的
            for run in runs(&free_now, all_now).filter(|run| run[0] < all_now) {
                let low = spots[..run[0]].iter().rev().flatten().next().map_or(0, |(_, last)| last + 1);
                let high = spots[run[run.len() - 1] + 1..all_now].iter().flatten().next().map_or(all_sent, |(first, _)| *first);
                for &n in run {
                    let fits = |s: &usize| (low..high).contains(s) && pair.base[*s].class() == pair.now[n].class();
                    let at = gone.iter().position(|s| fits(s) && marked[*s]).or_else(|| gone.iter().position(fits));
                    if let Some(at) = at {
                        let s = gone.remove(at);
                        from[n] = vec![s];
                        swapped.push((s, n));
                    }
                }
            }
        }
        Some(Link { finals: &self.finals, text, known: marks.is_some(), pair, groups, marked, owner, rows, from, swapped, gone })
    }

    /// 整章少了、多了、先后变了，对照基准说不到的
    pub(super) fn chapters(&self, base: &Side<'_>, now: &Side<'_>, found: &mut Vec<Finding>) {
        if self.sent.marks.is_none() {
            return;
        }
        let has = |side: &Side<'_>, file: &str| side.chapters.iter().any(|(name, _)| *name == file);
        for (file, _) in &self.sent.chapters {
            if !has(now, file) && !has(base, file) {
                found.push(finding("unmarked", file, 0, "", "送检版里有这一章，现在没了。放回来。".into()));
            }
        }
        for (file, _) in &now.chapters {
            if self.sent.text(file).is_none() && has(base, file) {
                found.push(finding("unmarked", file, 0, "", "送检版里没有这一章，是后来加的。拿掉。".into()));
            }
        }
        let sent = Side { outline: None, references: None, chapters: self.sent.chapters.iter().map(|(file, text)| (file.as_str(), text.as_str())).collect() };
        let changed = |from: &Side<'_>| {
            let mut found = Vec::new();
            order(from, now, &mut found);
            !found.is_empty()
        };
        if self.sent.ordered && changed(&sent) && !changed(base) {
            let files: Vec<&str> = sent.chapters.iter().map(|(file, _)| *file).collect();
            found.push(finding("unmarked", OUTLINE, 0, "", format!("章的先后和送检版不一样，送检版是：{}。改回去。", files.join("、"))));
        }
    }
}

/// 一章的送检版和现在的对上了
pub(super) struct Link<'a> {
    finals: &'a Finals,
    /// 送检版的这一章
    text: &'a str,
    /// 有标出的清单
    known: bool,
    /// `base` 是送检版
    pair: Paired,
    /// 块数差得太多、对不上是 `None`
    groups: Option<Vec<Group>>,
    /// 表格是有没有一行标出
    marked: Vec<bool>,
    owner: Vec<bool>,
    /// 表格的每一行（标没标出, 是不是站主要改的）
    rows: Vec<Vec<(bool, bool)>>,
    /// 现在的每一块是送检版的哪几块
    from: Vec<Vec<usize>>,
    /// 不像、照位置当作改写的：（送检版的, 现在的）
    swapped: Vec<(usize, usize)>,
    /// 送检版里有、现在没了的
    gone: Vec<usize>,
}

fn lines_same(a: &Block, b: &Block) -> bool {
    a.raw.lines().map(str::trim_end).eq(b.raw.lines().map(str::trim_end))
}

/// 行数、列数一样的两张表：一行行（送检版的行号, 现在的行号）
fn same_shape(a: &Block, b: &Block) -> Option<Vec<(usize, usize)>> {
    let (Body::Table(a), Body::Table(b)) = (&a.body, &b.body) else { return None };
    let same = a.len() == b.len() && a.iter().zip(b).all(|((_, a), (_, b))| a.len() == b.len());
    same.then(|| a.iter().zip(b).map(|((a, _), (b, _))| (*a, *b)).collect())
}

/// 几块合起来的字，不要空白
fn joined(blocks: &[Block], at: &[usize]) -> String {
    at.iter().flat_map(|&at| blocks[at].raw.chars()).filter(|c| !c.is_whitespace()).collect()
}

impl Link<'_> {
    /// `base`：基准的那几块；`now`：现在的第几块
    pub(super) fn lend<'b>(&'b self, base: impl Iterator<Item = &'b Block>, now: &[usize]) -> Lend<'b> {
        let from: HashSet<usize> = now.iter().flat_map(|&n| self.from[n].iter().copied()).collect();
        let mut carried: HashMap<(Sort, String), usize> = HashMap::new();
        for item in items(from.iter().map(|&s| &self.pair.base[s])) {
            *carried.entry((item.sort, item.key.clone())).or_default() += 1;
        }
        for item in items(base) {
            if let Some(n) = carried.get_mut(&(item.sort, item.key.clone())) {
                *n = n.saturating_sub(1);
            }
        }
        let rows = match (from.iter().next(), now) {
            (Some(&s), &[n]) if from.len() == 1 && same_shape(&self.pair.base[s], &self.pair.now[n]).is_some() => self.rows[s].iter().map(|(marked, _)| *marked).collect(),
            _ => Vec::new(),
        };
        Lend { finals: self.finals, marked: from.iter().any(|&s| self.marked[s]), rows, carried }
    }

    /// 没标出的块动过的，逐块列出
    pub(super) fn unmarked(&self, file: &str, told: &Told<'_>, found: &mut Vec<Finding>) {
        if !self.known {
            return;
        }
        let (sent, now) = (&self.pair.base, &self.pair.now);
        let Some(groups) = &self.groups else {
            found.push(finding("unmarked", file, 0, "", format!(
                "和送检版差得太多（送检版 {} 块，现在 {} 块），没法逐段对上，这一章没查只改标出的段。", sent.len(), now.len(),
            )));
            return;
        };
        let mut tell = |owner: bool, was: (usize, &str), line: usize, excerpt: &str, what: &str| {
            let place = format!("送检版第 {} 行{}", was.0, head(was.1));
            found.push(if owner {
                finding("kept", file, line, excerpt, format!("站主要改的，{place}{what}。"))
            } else {
                finding("unmarked", file, line, excerpt, format!("报告没标出，{place}{what}。改回去。"))
            });
        };
        // 行列没变的表已经一行行说过
        let mut tables = HashSet::new();
        for group in groups {
            let (&[s], &[n]) = (&group.base[..], &group.now[..]) else { continue };
            let Some(lines) = same_shape(&sent[s], &now[n]) else { continue };
            let mut changed = false;
            for ((was, line), (marked, owner)) in lines.into_iter().zip(&self.rows[s]) {
                let (old, new) = (row_text(&sent[s], was), row_text(&now[n], line));
                if old != new {
                    changed = true;
                    if !marked {
                        tell(*owner, (was, old), line, new, "的字改了");
                    }
                }
            }
            if changed {
                tables.insert(s);
            }
        }
        let mut say = |s: usize, line: usize, excerpt: &str, what: &str| tell(self.owner[s], (sent[s].line, &sent[s].raw), line, excerpt, what);
        let mut last_moved = None;
        for group in groups {
            let clean: Vec<usize> = group.base.iter().copied().filter(|&s| !self.marked[s]).collect();
            let Some(&first) = clean.first() else { continue };
            let n = &now[group.now[0]];
            let quiet = !group.now.iter().any(|at| told.now.contains(at));
            if let (&[s], &[_]) = (&group.base[..], &group.now[..]) {
                // 连着挪的只说一次
                let follows = group.moved && last_moved.replace((s + 1, group.now[0] + 1)) == Some((s, group.now[0]));
                if tables.contains(&s) {
                    continue;
                }
                if !lines_same(&sent[s], n) {
                    say(s, n.line, &n.raw, "的字改了");
                } else if group.moved && quiet && !follows {
                    say(s, n.line, &n.raw, "挪了位置");
                }
                continue;
            }
            let whole = joined(now, &group.now);
            let changed: Vec<usize> = clean.iter().copied().filter(|&s| !whole.contains(&joined(sent, &[s]))).collect();
            for &s in &changed {
                say(s, n.line, &n.raw, "的字改了");
            }
            if changed.is_empty() && quiet {
                say(first, n.line, &n.raw, if group.base.len() > 1 { "和相邻的并成了一段" } else { "拆成了几段" });
            }
        }
        for &(s, n) in self.swapped.iter().filter(|(s, n)| !self.marked[*s] && !told.now.contains(n)) {
            say(s, now[n].line, &now[n].raw, "的字改了");
        }
        let gone: Vec<usize> = self.gone.iter().copied().filter(|&s| !self.marked[s]).collect();
        if !gone.is_empty() {
            // 它是基准的哪一块，那一块的事说过没有
            let known: HashSet<usize> = told.old.and_then(|old| Paired::new(old, self.text).aligner().groups()).into_iter().flatten()
                .filter(|group| group.base.iter().any(|b| told.base.contains(b))).flat_map(|group| group.now).collect();
            for s in gone.into_iter().filter(|s| !known.contains(s)) {
                let near = groups.iter().filter(|group| !group.moved && group.base[0] < s).max_by_key(|group| group.base[0])
                    .and_then(|group| group.now.last()).map_or(0, |&n| now[n].line);
                say(s, near, "", "没了");
            }
        }
        for (_, block) in now.iter().enumerate().filter(|(n, _)| self.from[*n].is_empty() && !told.now.contains(n)) {
            found.push(finding("unmarked", file, block.line, &block.raw, "送检版里没有这一块，是后来加的。删掉。".into()));
        }
    }
}
