//! 笔记里两种能填的写法：待办（`form: todo`）和问卷（`form: survey`）。写法见 `docs/schema.md`「待办和问卷」。
//!
//! 正本就是那份 `.md`。填只改勾选框、答案块和头部的 `submitted`、`updated`，别的一个字不动；
//! 认不出的行照原文交给阅读器，不丢。界面按序号指一处，带上那份的版本和那一处的字，对不上就不写。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use yaml_rust2::Yaml;

use super::markdown::{split_head, yaml};
use super::{Conflict, EditError, Saved, Seen, Write, WriteGuard};
use crate::Studio;

/// 一份最多多大
const MAX_BYTES: usize = 128 * 1024;
/// 一处答案最多几个字
const MAX_ANSWER: usize = 20_000;
/// 矩阵最多几列；再宽的当一张普通的表
const MAX_COLS: usize = 20;
/// 每页末尾那一栏的小标题
const NOTE: &str = "补充";

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Todo,
    Survey,
}

#[derive(Serialize, Debug)]
pub struct Form {
    pub kind: Kind,
    pub due: Option<String>,
    pub submitted: Option<String>,
    /// 待办是勾了几件、一共几件；问卷是答了几题、一共几题（文字题不算）
    pub done: usize,
    pub total: usize,
    /// 待办的分组；问卷是空的
    pub groups: Vec<Group>,
    /// 问卷的页；待办是空的
    pub pages: Vec<Page>,
}

#[derive(Serialize, Debug, Default)]
pub struct Group {
    pub title: String,
    pub due: Option<String>,
    pub done: usize,
    pub total: usize,
    pub blocks: Vec<Block>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Block {
    Text(String),
    Item(Item),
}

#[derive(Serialize, Debug)]
pub struct Item {
    /// 全份第几个勾选框，从 0 起
    pub n: usize,
    pub depth: usize,
    pub on: bool,
    pub text: String,
    pub due: Option<String>,
    pub detail: String,
    #[serde(skip)]
    line: usize,
}

#[derive(Serialize, Debug, Default)]
pub struct Page {
    pub title: String,
    pub lead: String,
    pub questions: Vec<Question>,
    /// 这一页的补充
    pub note: String,
    /// 这一页的行：[起, 止)
    #[serde(skip)]
    lines: (usize, usize),
    /// 补充那一节的行、里面的答案块，和是不是只有答案（站主自己在那一节写了别的就不是）
    #[serde(skip)]
    note_at: Option<(usize, usize)>,
    #[serde(skip)]
    note_answer: Option<(usize, usize)>,
    #[serde(skip)]
    note_only: bool,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Ask {
    Single,
    Multi,
    Matrix,
    Text,
    /// 没有要填的，只是一段说明
    Prose,
}

#[derive(Serialize, Debug)]
pub struct Question {
    /// 全份第几题，从 0 起
    pub n: usize,
    pub title: String,
    pub ask: Ask,
    pub max: Option<usize>,
    pub hint: String,
    pub options: Vec<Choice>,
    /// 矩阵：列名和各行
    pub scale: Vec<String>,
    pub rows: Vec<Row>,
    pub answer: String,
    #[serde(skip)]
    typed: bool,
    #[serde(skip)]
    lines: (usize, usize),
    #[serde(skip)]
    answer_at: Option<(usize, usize)>,
}

#[derive(Serialize, Debug)]
pub struct Choice {
    pub text: String,
    pub detail: String,
    pub on: bool,
    pub rec: bool,
    #[serde(skip)]
    line: usize,
}

#[derive(Serialize, Debug)]
pub struct Row {
    pub text: String,
    /// 和 `scale` 一一对应；不是勾选框的格子是 null
    pub cells: Vec<Option<Cell>>,
    #[serde(skip)]
    line: usize,
}

#[derive(Serialize, Debug, Clone, Copy)]
pub struct Cell {
    pub on: bool,
    pub rec: bool,
}

impl Question {
    fn picked(&self) -> bool {
        self.options.iter().any(|o| o.on) || (!self.rows.is_empty() && self.rows.iter().all(|r| r.cells.iter().flatten().any(|c| c.on)))
    }
    fn counts(&self) -> bool {
        matches!(self.ask, Ask::Single | Ask::Multi | Ask::Matrix)
    }
}

/// 填一处。`label` 是界面上那一处的字：这中间文件换了样就对不上，不写
#[derive(Deserialize, Debug)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Fill {
    /// 待办的第 n 件
    Tick { n: usize, label: String, on: bool },
    /// 问卷第 q 题的第 n 个选项
    Pick { q: usize, n: usize, label: String, on: bool },
    /// 矩阵第 q 题第 row 行选第 col 列
    Cell { q: usize, row: usize, col: usize, label: String, on: bool },
    Answer { q: usize, label: String, text: String },
    /// 第 page 页的补充
    Note { page: usize, label: String, text: String },
    /// 没选的照建议填；没给 page 是全份
    Suggest { page: Option<usize> },
    Submit,
}

static TASK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([ \t]*)(?:[-*+]|\d{1,9}[.)])[ \t]+\[([ xX])\][ \t]+(\S.*?)\s*$").unwrap());
static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ {0,3}(#{1,3})[ \t]+(\S.*?)(?:[ \t]+#+)?\s*$").unwrap());
static DUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.*?)[ \t]*@(\d{4}-\d{2}-\d{2})$").unwrap());
static KIND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(.*?)\s*[（(]\s*(单选|多选|矩阵|文字|single|multi|matrix|text)(?:\s*[，,]?\s*(?:最多|max)\s*(\d{1,2})\s*[个项]?)?\s*[）)]$").unwrap()
});
static REC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(.*?)\s*[（(]\s*(?:建议|recommended)\s*[）)]$").unwrap());
static CELL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\[([ x])\]\s*(建议|recommended)?$").unwrap());

pub(crate) fn kind_of(fields: &Yaml) -> Option<Kind> {
    match fields["form"].as_str().map(str::trim) {
        Some("todo") => Some(Kind::Todo),
        Some("survey") => Some(Kind::Survey),
        _ => None,
    }
}

pub(crate) fn is_date(s: &str) -> bool {
    let part = |r: std::ops::Range<usize>| s.get(r).and_then(|p| p.parse::<u32>().ok());
    let (Some(y), Some(m), Some(d)) = (part(0..4), part(5..7), part(8..10)) else { return false };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m { 2 => 28 + u32::from(leap), 4 | 6 | 9 | 11 => 30, 1..=12 => 31, _ => 0 };
    s.len() == 10 && (1..=days).contains(&d)
}

/// 末尾的 `@2027-01-10` 拆出来
fn due_of(text: &str) -> (String, Option<String>) {
    match DUE.captures(text) {
        Some(m) if is_date(&m[2]) => (m[1].to_string(), Some(m[2].to_string())),
        _ => (text.to_string(), None),
    }
}

fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| matches!(c, ' ' | '\t')).map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// 去掉公共的缩进和首尾空行
fn dedent(lines: &[&str]) -> String {
    let cut = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start_matches([' ', '\t']).len()).min().unwrap_or(0);
    let out: Vec<&str> = lines.iter().map(|l| l.get(cut..).unwrap_or("").trim_end()).collect();
    out.join("\n").trim_matches('\n').to_string()
}

/// 一行和围栏的关系：在不在里面（开、关的那两行也算）；开围栏的那行带上它的标记
#[derive(Default)]
struct Mark {
    fenced: bool,
    info: Option<String>,
    closes: bool,
}

/// 不限缩进：备注里的围栏跟着缩进走
fn fences(lines: &[&str]) -> Vec<Mark> {
    let mut open: Option<(u8, usize)> = None;
    lines.iter().map(|line| {
        let t = line.trim();
        let ch = t.bytes().next().unwrap_or(0);
        let run = t.bytes().take_while(|&b| b == ch).count();
        match open {
            Some((o, width)) => {
                let closes = ch == o && run >= width && t[run..].is_empty();
                if closes { open = None; }
                Mark { fenced: true, info: None, closes }
            }
            None if matches!(ch, b'`' | b'~') && run >= 3 && !(ch == b'`' && t[run..].contains('`')) => {
                open = Some((ch, run));
                Mark { fenced: true, info: Some(t[run..].trim().to_string()), closes: false }
            }
            None => Mark::default(),
        }
    }).collect()
}

/// 有一段围栏到最后都没关上：后面的全算在它里面，答案的边界认不准
fn unclosed(lines: &[&str]) -> bool {
    fences(lines).last().is_some_and(|m| m.fenced && !m.closes)
}

/// 表格的一行拆成格子的字节范围（不含两头的竖线；转义的竖线不算）
fn cells(line: &str) -> Vec<std::ops::Range<usize>> {
    let mut cuts = Vec::new();
    let mut escaped = false;
    for (i, b) in line.bytes().enumerate() {
        if b == b'|' && !escaped { cuts.push(i); }
        escaped = b == b'\\' && !escaped;
    }
    let (start, end) = (line.len() - line.trim_start().len(), line.trim_end().len());
    let mut out = Vec::new();
    let mut from = start;
    for cut in cuts {
        if cut != start { out.push(from..cut); }
        from = cut + 1;
    }
    if from < end { out.push(from..end); }
    out
}

fn is_rule(line: &str) -> bool {
    let all = cells(line);
    line.contains('|') && !all.is_empty() && all.into_iter().all(|r| {
        let c = line[r].trim().trim_start_matches(':').trim_end_matches(':');
        !c.is_empty() && c.bytes().all(|b| b == b'-')
    })
}

/// 头部认得出是哪一种、正文里真有能填的，才交回
pub(crate) fn read(fields: &Yaml, body: &str) -> Option<Form> {
    let kind = kind_of(fields)?;
    let word = |key: &str| fields[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let title = word("title").unwrap_or_default();
    let mut form = Form { kind, due: word("due").filter(|d| is_date(d)), submitted: word("submitted"), done: 0, total: 0, groups: Vec::new(), pages: Vec::new() };
    let lines: Vec<&str> = body.lines().collect();
    match kind {
        Kind::Todo => {
            form.groups = todo(&lines, &title);
            form.done = form.groups.iter().map(|g| g.done).sum();
            form.total = form.groups.iter().map(|g| g.total).sum();
            (form.total > 0).then_some(form)
        }
        Kind::Survey => {
            form.pages = survey(&lines, &title);
            let asked = || form.pages.iter().flat_map(|p| &p.questions);
            if !asked().any(|q| q.ask != Ask::Prose) { return None; }
            (form.done, form.total) = (asked().filter(|q| q.counts() && q.picked()).count(), asked().filter(|q| q.counts()).count());
            Some(form)
        }
    }
}

fn todo(lines: &[&str], title: &str) -> Vec<Group> {
    enum At { Text, Item(usize) }
    let marks = fences(lines);
    // (组, 块们)；备注先按行攒着
    let mut groups = vec![Group::default()];
    let mut details: Vec<Vec<&str>> = Vec::new();
    let mut text: Vec<&str> = Vec::new();
    // 缩进一层层套着的勾选框：(缩进, 第几个)
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut at = At::Text;
    let flush = |text: &mut Vec<&str>, group: &mut Group| {
        let t = dedent(text);
        if !t.is_empty() { group.blocks.push(Block::Text(t)); }
        text.clear();
    };
    for (i, line) in lines.iter().enumerate() {
        let fenced = marks[i].fenced;
        if !fenced && let Some(m) = HEADING.captures(line).filter(|m| m[1].len() <= 2) {
            // 开头重复一遍题目的一级标题不要
            if m[1].len() == 1 && groups.len() == 1 && groups[0].blocks.is_empty() && text.iter().all(|l| l.trim().is_empty()) && m[2].trim() == title { continue; }
            flush(&mut text, groups.last_mut().unwrap());
            let (title, due) = due_of(&m[2]);
            groups.push(Group { title, due, ..Default::default() });
            stack.clear();
            at = At::Text;
            continue;
        }
        if !fenced && let Some(m) = TASK.captures(line) {
            flush(&mut text, groups.last_mut().unwrap());
            let indent = indent_of(&m[1]);
            stack.retain(|(w, _)| *w < indent);
            let (words, due) = due_of(&m[3]);
            let on = &m[2] != " ";
            let n = details.len();
            let group = groups.last_mut().unwrap();
            group.total += 1;
            group.done += usize::from(on);
            group.blocks.push(Block::Item(Item { n, depth: stack.len(), on, text: words, due, detail: String::new(), line: i }));
            stack.push((indent, n));
            details.push(Vec::new());
            at = At::Item(n);
            continue;
        }
        if !line.trim().is_empty() && (!fenced || marks[i].info.is_some()) {
            let indent = indent_of(line);
            at = stack.iter().rev().find(|(w, _)| *w < indent).map_or(At::Text, |(_, n)| At::Item(*n));
            if matches!(at, At::Text) { stack.clear(); }
        }
        match at {
            At::Text => text.push(line),
            At::Item(n) => details[n].push(line),
        }
    }
    flush(&mut text, groups.last_mut().unwrap());
    for block in groups.iter_mut().flat_map(|g| &mut g.blocks) {
        if let Block::Item(item) = block { item.detail = dedent(&details[item.n]); }
    }
    groups.retain(|g| !g.title.is_empty() || !g.blocks.is_empty());
    groups
}

fn survey(lines: &[&str], title: &str) -> Vec<Page> {
    let marks = fences(lines);
    let mut heads: Vec<(usize, usize, String)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if !marks[i].fenced && let Some(m) = HEADING.captures(line) { heads.push((i, m[1].len(), m[2].to_string())); }
    }
    let mut pages = vec![Page::default()];
    let mut n = 0;
    let mut lead = 0;
    let close = |page: &mut Page, lead: usize, end: usize| {
        if page.questions.is_empty() && page.note_at.is_none() { page.lead = dedent(&lines[lead..end]); }
        page.lines.1 = end;
    };
    for (h, (i, level, text)) in heads.iter().enumerate() {
        let end = heads.get(h + 1).map_or(lines.len(), |x| x.0);
        if *level < 3 {
            let page = pages.last_mut().unwrap();
            close(page, lead, *i);
            lead = i + 1;
            // 开头重复一遍题目的一级标题不要
            if *level == 1 && pages.len() == 1 && pages[0].questions.is_empty() && pages[0].lead.is_empty() && text.trim() == title { continue; }
            pages.push(Page { title: text.clone(), lines: (*i, end), ..Default::default() });
            continue;
        }
        let page = pages.last_mut().unwrap();
        if page.questions.is_empty() && page.note_at.is_none() { page.lead = dedent(&lines[lead..*i]); }
        let q = question(lines, &marks, (*i, end), text, n);
        page.lines.1 = end;
        if q.ask == Ask::Text && q.title == NOTE && page.note_at.is_none() {
            page.note_only = q.hint.is_empty() && q.options.is_empty() && q.rows.is_empty();
            (page.note, page.note_at, page.note_answer) = (q.answer, Some(q.lines), q.answer_at);
        } else {
            n += 1;
            page.questions.push(q);
        }
    }
    close(pages.last_mut().unwrap(), lead, lines.len());
    pages.retain(|p| !p.title.is_empty() || !p.lead.is_empty() || !p.questions.is_empty() || p.note_at.is_some());
    pages
}

fn question(lines: &[&str], marks: &[Mark], span: (usize, usize), head: &str, n: usize) -> Question {
    let (title, kind, max) = match KIND.captures(head) {
        Some(m) => (m[1].to_string(), Some(m[2].to_ascii_lowercase()), m.get(3).and_then(|d| d.as_str().parse().ok()).filter(|n| *n > 0)),
        None => (head.to_string(), None, None),
    };
    let mut q = Question { n, title, ask: Ask::Prose, max, hint: String::new(), options: Vec::new(), scale: Vec::new(), rows: Vec::new(),
        answer: String::new(), typed: kind.is_some(), lines: span, answer_at: None };
    let mut hint: Vec<&str> = Vec::new();
    let mut detail: Vec<&str> = Vec::new();
    let mut i = span.0 + 1;
    let settle = |q: &mut Question, detail: &mut Vec<&str>| {
        if let Some(o) = q.options.last_mut() { o.detail = dedent(detail); }
        detail.clear();
    };
    while i < span.1 {
        let line = lines[i];
        let Mark { fenced, info, .. } = &marks[i];
        let indent = indent_of(line);
        if info.as_deref() == Some("answer") && indent < 4 && q.answer_at.is_none() {
            let shut = (i + 1..span.1).find(|&j| marks[j].closes);
            let end = shut.unwrap_or(span.1);
            q.answer = lines[i + 1..end].join("\n");
            q.answer_at = shut.map(|j| (i, j + 1));
            i = shut.map_or(end, |j| j + 1);
            continue;
        }
        if !fenced && let Some(m) = TASK.captures(line).filter(|_| indent < 2) {
            settle(&mut q, &mut detail);
            let (text, rec) = REC.captures(&m[3]).map_or((m[3].to_string(), false), |r| (r[1].to_string(), true));
            q.options.push(Choice { text, detail: String::new(), on: &m[2] != " ", rec, line: i });
            i += 1;
            continue;
        }
        if !fenced && q.scale.is_empty() && line.contains('|') && i + 1 < span.1 && is_rule(lines[i + 1])
            && (2..=MAX_COLS + 1).contains(&cells(line).len()) && cells(line).len() == cells(lines[i + 1]).len()
        {
            let words = |line: &str| cells(line).into_iter().map(|r| line[r].trim().replace("\\|", "|")).collect::<Vec<_>>();
            let scale: Vec<String> = words(line).into_iter().skip(1).collect();
            let mut rows = Vec::new();
            let mut end = i + 2;
            while end < span.1 && !marks[end].fenced && lines[end].contains('|') {
                let all = words(lines[end]);
                let mut cells: Vec<Option<Cell>> = all.iter().skip(1).take(scale.len())
                    .map(|c| CELL.captures(c).map(|m| Cell { on: &m[1] != " ", rec: m.get(2).is_some() })).collect();
                cells.resize(scale.len(), None);
                rows.push(Row { text: all.into_iter().next().unwrap_or_default(), cells, line: end });
                end += 1;
            }
            // 只是一张说明用的表
            if !rows.iter().any(|r| r.cells.iter().any(Option::is_some)) {
                hint.extend(&lines[i..end]);
            } else {
                (q.scale, q.rows) = (scale, rows);
            }
            i = end;
            continue;
        }
        // 选项下面缩进的是那个选项的说明，别的是题目的
        if !q.options.is_empty() && (line.trim().is_empty() || indent >= 2 || (*fenced && !detail.is_empty())) { detail.push(line); } else { hint.push(line); }
        i += 1;
    }
    settle(&mut q, &mut detail);
    q.hint = dedent(&hint);
    q.ask = match kind.as_deref() {
        Some("多选" | "multi") => Ask::Multi,
        Some("矩阵" | "matrix") => Ask::Matrix,
        Some("文字" | "text") => Ask::Text,
        Some(_) => Ask::Single,
        None if !q.rows.is_empty() => Ask::Matrix,
        None if !q.options.is_empty() => Ask::Single,
        None => Ask::Prose,
    };
    q
}

/// 换掉一行里的勾选框
fn tick(line: &mut String, on: bool) {
    if let Some(at) = line.find('[') { line.replace_range(at + 1..at + 2, if on { "x" } else { " " }); }
}

fn tick_cell(line: &mut String, col: usize, on: bool) {
    let Some(r) = cells(line).into_iter().nth(col + 1) else { return };
    let cell = &line[r.clone()];
    if CELL.is_match(cell.trim()) {
        let at = r.start + cell.len() - cell.trim_start().len();
        line.replace_range(at + 1..at + 2, if on { "x" } else { " " });
    }
}

/// 一段答案里算数的：首尾的空行和行末的空白不算，开头的缩进算；全是空白就是没填
fn words(text: &str) -> &str {
    if text.trim().is_empty() { "" } else { text.trim_matches('\n').trim_end() }
}

fn answer_block(text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = words(&text);
    if text.is_empty() { return Vec::new(); }
    let run = text.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1;
    let bar = "`".repeat(run);
    std::iter::once(format!("{bar}answer\n")).chain(text.split('\n').map(|l| format!("{l}\n"))).chain([format!("{bar}\n")]).collect()
}

/// 把 [起, 止) 这几行换掉；放在一段的末尾时前后各空一行
fn splice(lines: &mut Vec<String>, at: Option<(usize, usize)>, end: usize, block: Vec<String>) {
    let (from, to) = at.unwrap_or_else(|| {
        let mut from = end;
        while from > 0 && lines[from - 1].trim().is_empty() { from -= 1; }
        (from, end)
    });
    let crlf = lines.iter().any(|l| l.ends_with("\r\n"));
    if block.is_empty() {
        if at.is_some() { lines.drain(from..to); }
        return;
    }
    if let Some(last) = from.checked_sub(1).and_then(|i| lines.get_mut(i)) && !last.ends_with('\n') { last.push_str(if crlf { "\r\n" } else { "\n" }); }
    let more = to < lines.len();
    let mut new = block;
    if at.is_none() {
        new.insert(0, "\n".into());
        if more { new.push("\n".into()); }
    }
    if crlf { new.iter_mut().for_each(|l| *l = l.replace('\n', "\r\n")); }
    lines.splice(from..to, new);
}

pub(crate) const MOVED: &str = "内容刚改过，请再点一次。";

/// 填一处，交回新的正文
fn fill_body(kind: Kind, title: &str, body: &str, fill: &Fill) -> Result<String, String> {
    let mut lines: Vec<String> = body.split_inclusive('\n').map(str::to_string).collect();
    let raw: Vec<&str> = body.lines().collect();
    if kind == Kind::Todo {
        let Fill::Tick { n, label, on } = fill else { return Err(MOVED.into()) };
        let groups = todo(&raw, title);
        let item = groups.iter().flat_map(|g| &g.blocks).find_map(|b| match b { Block::Item(i) if i.n == *n => Some(i), _ => None }).filter(|i| i.text == *label).ok_or(MOVED)?;
        tick(&mut lines[item.line], *on);
        return Ok(lines.concat());
    }
    let pages = survey(&raw, title);
    let find = |n: usize| pages.iter().flat_map(|p| &p.questions).find(|q| q.n == n).ok_or(MOVED);
    if matches!(fill, Fill::Answer { .. } | Fill::Note { .. }) && unclosed(&raw) { return Err("有一段代码块没关上，请先补好。".into()); }
    let clip = |text: &str| if text.chars().count() > MAX_ANSWER { Err(format!("最多 {MAX_ANSWER} 字。")) } else { Ok(answer_block(text)) };
    match fill {
        Fill::Tick { .. } => return Err(MOVED.into()),
        Fill::Pick { q, n, label, on } => {
            let q = find(*q)?;
            let one = q.options.get(*n).filter(|o| o.text == *label).ok_or(MOVED)?;
            if q.ask == Ask::Single {
                for o in &q.options { tick(&mut lines[o.line], false); }
            } else if *on && !one.on && q.max.is_some_and(|max| q.options.iter().filter(|o| o.on).count() >= max) {
                return Err(format!("最多选 {} 个。", q.max.unwrap()));
            }
            tick(&mut lines[one.line], *on);
        }
        Fill::Cell { q, row, col, label, on } => {
            let row = find(*q)?.rows.get(*row).filter(|r| r.text == *label).ok_or(MOVED)?;
            row.cells.get(*col).copied().flatten().ok_or(MOVED)?;
            for (i, _) in row.cells.iter().enumerate().filter(|(_, c)| c.is_some()) { tick_cell(&mut lines[row.line], i, i == *col && *on); }
        }
        Fill::Answer { q, label, text } => {
            let q = find(*q).ok().filter(|q| q.title == *label && q.ask == Ask::Text).ok_or(MOVED)?;
            splice(&mut lines, q.answer_at, q.lines.1, clip(text)?);
        }
        Fill::Note { page, label, text } => {
            let page = pages.get(*page).filter(|p| p.title == *label).ok_or(MOVED)?;
            let mut block = clip(text)?;
            match page.note_at {
                Some(at) if block.is_empty() && page.note_only => splice(&mut lines, Some(at), at.1, block),
                Some(at) => splice(&mut lines, page.note_answer, at.1, block),
                None => {
                    if !block.is_empty() { block.splice(0..0, [format!("### {NOTE}（文字）\n"), "\n".into()]); }
                    splice(&mut lines, None, page.lines.1, block);
                }
            }
        }
        Fill::Suggest { page } => {
            if page.is_some_and(|p| p >= pages.len()) { return Err(MOVED.into()); }
            let wanted = pages.iter().enumerate().filter(|(i, _)| page.is_none_or(|p| p == *i)).flat_map(|(_, p)| &p.questions);
            for q in wanted {
                if q.counts() && !q.options.iter().any(|o| o.on) {
                    for o in q.options.iter().filter(|o| o.rec) { tick(&mut lines[o.line], true); }
                }
                for row in q.rows.iter().filter(|r| !r.cells.iter().flatten().any(|c| c.on)) {
                    if let Some(col) = row.cells.iter().position(|c| c.is_some_and(|c| c.rec)) { tick_cell(&mut lines[row.line], col, true); }
                }
            }
        }
        Fill::Submit => {}
    }
    Ok(lines.concat())
}

/// 头部里换掉一行（没有就加在最后），别的行不动
fn set_field(head: &str, key: &str, value: &str) -> String {
    let line = format!("{key}: {}{}", json!(value), if head.contains("\r\n") { "\r\n" } else { "\n" });
    let mut found = false;
    let mut out: String = head.split_inclusive('\n').map(|l| {
        let hit = !found && l.strip_prefix(key).is_some_and(|r| r.starts_with(':'));
        found |= hit;
        if hit { line.clone() } else { l.to_string() }
    }).collect();
    if !found { out.push_str(&line); }
    out
}

/// 填一处，交回新的全文；一个字没变就是 None
fn filled(text: &str, fill: &Fill, now: &str) -> Result<Option<String>, String> {
    let (old, body) = split_head(text)?;
    let fields = yaml(old)?;
    let kind = kind_of(&fields).ok_or(MOVED)?;
    let new = fill_body(kind, fields["title"].as_str().unwrap_or_default().trim(), body, fill)?;
    let submit = matches!(fill, Fill::Submit) && kind == Kind::Survey;
    if new == body && !submit { return Ok(None); }
    let mut head = set_field(old, "updated", now);
    if submit { head = set_field(&head, "submitted", now); }
    // 站主手写的头部可能不是一行一个字段：换完读不回来就不写
    let sound = yaml(&head).is_ok_and(|f| f["updated"].as_str() == Some(now) && (!submit || f["submitted"].as_str() == Some(now)) && f["form"] == fields["form"] && f["title"] == fields["title"]);
    if !sound { return Err("头部的写法 Pith 改不了，请把 updated 写成一行。".into()); }
    // BOM、分隔线照原样
    let from = old.as_ptr() as usize - text.as_ptr() as usize;
    let all = format!("{}{head}{}{new}", &text[..from], &text[from + old.len()..text.len() - body.len()]);
    // 同一分钟里又交一次的一样
    Ok((all != text).then_some(all))
}

/// 填在这一题里的字；没填是空的
fn said(q: &Question) -> Vec<String> {
    let rows = q.rows.iter().filter_map(|r| Some(format!("{}\n{}", r.text, q.scale.get(r.cells.iter().position(|c| c.is_some_and(|c| c.on))?)?)));
    q.options.iter().filter(|o| o.on).map(|o| o.text.clone()).chain(rows).chain(Some(words(&q.answer).to_string()).filter(|a| !a.is_empty())).collect()
}

/// 几处同名的里认得准的那一处；认不准就是 `None`
fn sure<T>(all: Vec<T>, same: impl Fn(&T) -> bool) -> Option<T> {
    let one = all.len() == 1;
    let mut all = all.into_iter().filter(|x| one || same(x));
    all.next().filter(|_| all.next().is_none())
}

/// 旧的那份里填过的，搬到新的正文上，交回搬了几处。同一件事、同一题照字认，同样的字有几处时按组、上一层和次序认。
/// `fresh`：交稿的读的就是现在这份，它勾的算数，空着的照旧；读的是更早的，认得出的全照现在这份。
/// 手写的问卷里有同名的页、同名的题：对不上是哪一处的就退回，不搬错也不丢
fn carry(kind: Kind, title: &str, old: &str, new: &str, fresh: bool) -> Result<(String, usize), String> {
    let mut lines: Vec<String> = new.split_inclusive('\n').map(str::to_string).collect();
    let (olds, news): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let mut moved = 0;
    if kind == Kind::Todo {
        struct Task { key: (String, usize), text: String, on: bool, line: usize }
        let all = |lines: &[&str]| {
            let mut seen = HashMap::new();
            let mut out = Vec::new();
            for g in todo(lines, title) {
                let mut above: Vec<String> = Vec::new();
                for b in g.blocks {
                    let Block::Item(i) = b else { continue };
                    above.truncate(i.depth);
                    above.push(i.text.clone());
                    let place = format!("{}\n{}", g.title, above.join("\n"));
                    let nth = seen.entry(place.clone()).and_modify(|n| *n += 1).or_insert(0);
                    out.push(Task { key: (place, *nth), text: i.text, on: i.on, line: i.line });
                }
            }
            out
        };
        let (a, b) = (all(&olds), all(&news));
        // 挪了组的：全份只有这一处才认
        let only = |list: &[Task], text: &str| list.iter().filter(|t| t.text == text).count() == 1;
        for t in &b {
            let Some(was) = a.iter().find(|o| o.key == t.key).or_else(|| a.iter().find(|o| o.text == t.text && only(&a, &t.text) && only(&b, &t.text))) else { continue };
            let on = was.on || (fresh && t.on);
            if on != t.on { tick(&mut lines[t.line], on); moved += 1; }
        }
        return Ok((lines.concat(), moved));
    }
    let (a, b) = (survey(&olds, title), survey(&news, title));
    let mut answers = Vec::new();
    // 对上的：旧的第几页、第几题 → 新的
    let (mut pages, mut asked) = (HashMap::new(), HashMap::new());
    for (p, q) in b.iter().flat_map(|p| p.questions.iter().map(move |q| (p, q))) {
        let same = a.iter().flat_map(|p| p.questions.iter().map(move |o| (p, o))).filter(|(_, o)| o.title == q.title && o.ask == q.ask).collect();
        let Some((_, o)) = sure(same, |(was, _)| was.title == p.title) else { continue };
        asked.insert(o.n, q.n);
        if !fresh || !q.options.iter().any(|x| x.on) {
            for x in &q.options {
                let on = o.options.iter().any(|y| y.on && y.text == x.text);
                if on != x.on { tick(&mut lines[x.line], on); moved += 1; }
            }
        }
        for row in q.rows.iter().filter(|r| q.ask == Ask::Matrix && (!fresh || !r.cells.iter().flatten().any(|c| c.on))) {
            let Some(was) = o.rows.iter().find(|r| r.text == row.text) else { continue };
            let name = was.cells.iter().position(|c| c.is_some_and(|c| c.on)).and_then(|i| o.scale.get(i));
            for (i, cell) in row.cells.iter().enumerate() {
                let on = name.is_some() && q.scale.get(i) == name;
                if cell.is_some_and(|c| c.on != on) { tick_cell(&mut lines[row.line], i, on); moved += 1; }
            }
        }
        if q.ask == Ask::Text && (!fresh || q.answer.trim().is_empty()) && words(&q.answer) != words(&o.answer) {
            answers.push(Fill::Answer { q: q.n, label: q.title.clone(), text: o.answer.clone() });
        }
    }
    let titles = |p: &Page| p.questions.iter().map(|q| q.title.clone()).collect::<Vec<_>>();
    for (i, p) in b.iter().enumerate() {
        let same = a.iter().enumerate().filter(|(_, o)| o.title == p.title).collect();
        let Some((at, o)) = sure(same, |(_, o)| titles(o) == titles(p)) else { continue };
        pages.insert(at, i);
        if (!fresh || p.note.trim().is_empty()) && words(&o.note) != words(&p.note) {
            answers.push(Fill::Note { page: i, label: p.title.clone(), text: o.note.clone() });
        }
    }
    let mut body = lines.concat();
    for fill in &answers {
        body = fill_body(kind, title, &body, fill)?;
        moved += 1;
    }
    let done = survey(&body.lines().collect::<Vec<_>>(), title);
    let lost = |name: &str| Err(format!("文件里有两处「{name}」，填的话对不上是哪一处。请给同名的页、同名的题换成不同的名字，别的页名、题目、说明和填过的都照文件里的原样带上。"));
    // 比同名的还多出一样的：是新加的，还是换了名的，分不出
    let mixed = |name: &str| Err(format!("文件里有两处「{name}」，又新加了和它一样的，分不出哪一处是哪一处。请先只给同名的换名字、填过的原样带上，存一次；新加的下一次再存。"));
    let same_name = |o: &Question| a.iter().flat_map(|p| &p.questions).filter(|x| x.title == o.title && x.ask == o.ask).count() > 1;
    let same_page = |p: &Page| a.iter().filter(|o| o.title == p.title).count() > 1;
    // 只有同名的才许换名字：换了名的题看说明和选项，换了名的页看有哪些题
    let texts = |q: &Question| (q.ask, q.hint.clone(), q.options.iter().map(|o| o.text.clone()).collect::<Vec<_>>(), q.rows.iter().map(|r| r.text.clone()).collect::<Vec<_>>());
    let alike = |p: &Page, d: &Page| p.questions.len() == d.questions.len()
        && p.questions.iter().zip(&d.questions).all(|(o, q)| o.title == q.title || (same_name(o) && texts(o) == texts(q)));
    // 新的一处只能证明旧的一处还在：对上过的、已经抵过一处的不再算
    let (mut used_pages, mut used_asked) = (pages.values().copied().collect::<HashSet<_>>(), asked.values().copied().collect::<HashSet<_>>());
    // 没重名的先占：它改了名也还在，它那处不能拿来证明同名的没丢。没重名又没着落的是删了，照收
    for twice in [false, true] {
        for (i, p) in a.iter().enumerate() {
            if !words(&p.note).is_empty() && !pages.contains_key(&i) && same_page(p) == twice {
                let was = a.iter().enumerate().filter(|(n, o)| (o.title == p.title || alike(p, o)) && !pages.contains_key(n)).count();
                let now = done.iter().enumerate().filter(|(n, d)| !pages.values().any(|x| x == n) && alike(p, d)).count();
                if twice && now > was { return mixed(&p.title); }
                match done.iter().enumerate().find(|(n, d)| !used_pages.contains(n) && words(&d.note) == words(&p.note) && alike(p, d)) {
                    Some((n, _)) => _ = used_pages.insert(n),
                    None if twice => return lost(&p.title),
                    None => {}
                }
            }
            for q in p.questions.iter().filter(|q| !said(q).is_empty() && !asked.contains_key(&q.n) && same_name(q) == twice) {
                let near = |d: &Question| d.ask == q.ask && d.hint == q.hint;
                let by = |d: &&Page| d.title == p.title || (same_page(p) && alike(p, d));
                let here: Vec<_> = done.iter().filter(by).flat_map(|d| &d.questions)
                    .filter(|d| near(d) && !asked.values().any(|n| *n == d.n)).collect();
                let was = a.iter().filter(by).flat_map(|o| &o.questions).filter(|o| near(o) && !asked.contains_key(&o.n)).count();
                if twice && here.len() > was { return mixed(&q.title); }
                match here.into_iter().find(|d| !used_asked.contains(&d.n) && said(d) == said(q)) {
                    Some(d) => _ = used_asked.insert(d.n),
                    None if twice => return lost(&q.title),
                    None => {}
                }
            }
        }
    }
    Ok((body, moved))
}

/// 存之前的检查：写法不对的退回，说清哪一题
fn check(fields: &Yaml, body: &str) -> Result<(), String> {
    if fields["title"].as_str().is_none_or(|t| t.trim().is_empty()) { return Err("title 不能为空，请写一个题目。".into()); }
    if !matches!(&fields["due"], Yaml::BadValue | Yaml::Null) && fields["due"].as_str().is_none_or(|d| !is_date(d.trim())) {
        return Err("due 请写成 2027-01-29 这样的日期。".into());
    }
    if body.len() > MAX_BYTES { return Err("太长了，请拆成几份。".into()); }
    let Some(form) = read(fields, body) else {
        return Err(match kind_of(fields) {
            Some(Kind::Survey) => "问卷里没有题。每页用 ##，每题用「### 题目（单选）」，选项用 - [ ]。",
            _ => "待办里没有勾选框。每件事写一行 - [ ]。",
        }.into());
    };
    if unclosed(&body.lines().collect::<Vec<_>>()) { return Err("有一段代码块没关上，请补上结束的那行。".into()); }
    let twice = |words: Vec<&str>| { let mut seen = HashSet::new(); words.into_iter().any(|w| !seen.insert(w)) };
    let mut titles = HashSet::new();
    if let Some(p) = form.pages.iter().find(|p| !titles.insert(p.title.as_str())) { return Err(format!("「{}」出现了两次，页名不能重复。", p.title)); }
    titles.clear();
    for q in form.pages.iter().flat_map(|p| &p.questions).filter(|q| q.ask != Ask::Prose) {
        let bad = |why: &str| Err(format!("「{}」{why}", q.title));
        if q.title.is_empty() { return Err("有一题没有题目。".into()); }
        if !titles.insert(q.title.as_str()) { return bad("出现了两次，题目不能重复。"); }
        if !q.typed { return bad("没写题型，请在题目后面加（单选）、（多选，最多 2 个）、（矩阵）或（文字）。"); }
        match q.ask {
            Ask::Single | Ask::Multi if q.options.len() < 2 => return bad("至少要两个选项，每个写一行 - [ ]。"),
            Ask::Single if q.options.iter().filter(|o| o.rec).count() > 1 => return bad("是单选，只能有一个（建议）。"),
            Ask::Single if q.options.iter().filter(|o| o.on).count() > 1 => return bad("是单选，只能勾一个。"),
            Ask::Multi if q.max.is_some_and(|m| q.options.iter().filter(|o| o.rec).count() > m) => return bad("的（建议）超过了最多能选的个数。"),
            Ask::Multi if q.max.is_some_and(|m| q.options.iter().filter(|o| o.on).count() > m) => return bad("已经勾的超过了最多能选的个数。"),
            Ask::Single | Ask::Multi if twice(q.options.iter().map(|o| o.text.as_str()).collect()) => return bad("有两个选项一样。"),
            Ask::Matrix if q.rows.is_empty() || q.scale.len() < 2 => return bad("是矩阵，请写成表格：第一行是几个选择，每格写 [ ]。"),
            Ask::Matrix if q.rows.iter().any(|r| r.cells.iter().any(Option::is_none)) => return bad("的表格有一格不是 [ ]。"),
            Ask::Matrix if q.rows.iter().any(|r| r.cells.iter().flatten().filter(|c| c.on).count() > 1) => return bad("每行只能勾一格。"),
            Ask::Matrix if twice(q.scale.iter().map(String::as_str).collect()) || twice(q.rows.iter().map(|r| r.text.as_str()).collect()) => return bad("有两行或两列一样。"),
            _ => {}
        }
    }
    Ok(())
}

/// [`check`]、[`carry`] 退回的原因里带着题目、页名的原文，调用日志只要原因：引号里的去掉。别的原样
pub(crate) fn untitled(reason: &str) -> String {
    let Some(from) = reason.find('「').filter(|at| reason[..*at].is_empty() || &reason[..*at] == "文件里有两处") else { return reason.into() };
    let Some(to) = reason.rfind('」').filter(|to| *to > from) else { return reason.into() };
    format!("{}…{}", &reason[..from + '「'.len_utf8()], &reason[to..])
}

struct Head<'a> {
    id: &'a str,
    kind: Kind,
    title: &'a str,
    due: Option<&'a str>,
    client: &'a str,
    model: &'a str,
    created: &'a str,
    updated: &'a str,
    edits: i64,
    submitted: Option<&'a str>,
}

impl Head<'_> {
    fn render(&self, body: &str) -> String {
        let mut out = format!("---\nid: {}\nform: {}\ntitle: {}\n", json!(self.id), if self.kind == Kind::Todo { "todo" } else { "survey" }, json!(self.title));
        for (key, value) in [("due", self.due), ("client", Some(self.client)), ("model", Some(self.model)), ("created", Some(self.created)), ("updated", Some(self.updated)), ("submitted", self.submitted)] {
            if let Some(value) = value { out.push_str(&format!("{key}: {}\n", json!(value))); }
        }
        out.push_str(&format!("edits: {}\n---\n\n{}\n", self.edits, body.trim_matches(['\r', '\n'])));
        out
    }
}

fn entry(action: &str, at: String, path: &str, id: &str, title: &str, client: &str, model: &str) -> Result<super::log::LogEntry, String> {
    Ok(super::log::LogEntry { id: crate::common::new_uid()?, at, action: action.into(), kind: "note".into(), path: path.into(), note: (!id.is_empty()).then(|| id.into()),
        title: title.into(), client: client.into(), model: model.into(), deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes: Default::default() })
}

/// 存一份待办或问卷（`notes::store` 看到头部有 `form` 就转到这里）。改旧的时，站主填过的留着。
/// `seen`：交稿的读到的那一版。工具交来的没带就退回（内容已经一样的认回）；对不上的照写，填过的以文件里的为准
#[allow(clippy::too_many_arguments)]
pub(super) fn store(data: &Path, studio: &Studio, wanted: Option<&str>, text: &str, seen: Seen<'_>, client: &str, model: &str, stop: &std::sync::atomic::AtomicBool) -> Result<Saved, EditError> {
    let (head, body) = split_head(text).map_err(EditError::Rejected)?;
    let fields = yaml(head).map_err(EditError::Rejected)?;
    let kind = kind_of(&fields).ok_or_else(|| EditError::Rejected("form 只能是 todo（待办）或 survey（问卷）。".into()))?;
    check(&fields, body).map_err(EditError::Rejected)?;
    let title = fields["title"].as_str().unwrap_or_default().trim();
    let due = fields["due"].as_str().map(str::trim);

    let _guard = WriteGuard::take_unless(studio, stop)?;
    let dir = studio.notes();
    std::fs::create_dir_all(&dir).map_err(crate::common::err)?;
    if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) { return Err("笔记目录请用实际文件夹。".into()); }
    let notes = super::scan(studio)?;
    let at = crate::text::now_iso();
    let updated = super::local_minute(&at)?;

    // 要改的那份；没给编号时，除了填过的地方一字不差的认回来（回话丢了又存一次）
    let mut old = None;
    let word = |f: &Yaml, key: &str| f[key].as_str().map(|s| s.trim().to_string());
    if let Some(id) = wanted && notes.iter().filter(|n| n.id.as_deref() == Some(id)).count() > 1 {
        return Err(EditError::Rejected(format!("{id} 有两份文件，请先删掉或改掉一份。")));
    }
    for n in &notes {
        let Some(id) = n.id.as_deref().filter(|id| wanted.map_or(super::id_parts(id).is_some(), |w| w == *id)) else { continue };
        if kind_of(&n.fields) != Some(kind) {
            if wanted.is_some() { return Err(EditError::Rejected(format!("{id} 不是同一种，请另存一份。"))); }
            continue;
        }
        let same_head = word(&n.fields, "title").as_deref() == Some(title) && word(&n.fields, "due").as_deref() == due;
        if wanted.is_none() && !same_head { continue; }
        let Ok(text) = std::fs::read_to_string(&n.path) else { continue };
        let Ok((_, was)) = split_head(&text) else { continue };
        let f = &n.fields;
        let fresh = matches!(seen, Seen::Tool { rev: Some(seen), .. } if seen == rev(&text));
        let unread = matches!(seen, Seen::Tool { rev: None, .. });
        let conflict = || EditError::Conflict(Box::new(Conflict::of(data, studio, &dir, id, &n.path, &text, None)));
        let (new, kept) = match carry(kind, title, was, body, fresh) {
            Ok(done) => done,
            Err(_) if wanted.is_none() => continue,
            Err(_) if unread => return Err(conflict()),
            Err(e) => return Err(EditError::Rejected(e)),
        };
        let trim = |s: &str| s.trim_matches(['\r', '\n']).to_string();
        let same = same_head && trim(&new) == trim(was);
        if wanted.is_none() && !same { continue; }
        if !same && unread { return Err(conflict()); }
        // 搬过来的答案也要合新稿的规矩（如最多能选几个改少了）
        if !same { check(&fields, &new).map_err(EditError::Rejected)?; }
        old = Some((id.to_string(), n.path.clone(), f["created"].as_str().map(str::to_string), f["edits"].as_i64().unwrap_or(1), word(f, "title"), new, kept, same, text));
        break;
    }
    if wanted.is_some() && old.is_none() { return Err(EditError::Missing); }

    let mut warnings = Vec::new();
    let stays = |kept: usize| format!("已填的 {kept} 处照旧留着。");
    // 存成的就是他交的那一份，才把版本给他：留着站主填的，他还没看到
    let whole = |new: &str| new.trim_matches(['\r', '\n']) == body.trim_matches(['\r', '\n']);
    let (id, path, target, text, action, expected, seen_all) = match old {
        Some((id, path, _, _, _, new, kept, true, text)) => {
            if kept > 0 { warnings.push(stays(kept)); }
            let path = studio.rel(&path).ok_or("笔记位置不在 Studio。")?;
            // 上回写好了、索引没跟上的，这回补，改名留下的旧路径一起清
            if let Err(e) = super::repair_index(data, studio, &id, &path) { eprintln!("文件没建好索引：{e}"); }
            return Ok(Saved { path, id, warnings, similar: Vec::new(), changed: Vec::new(), rev: whole(&new).then(|| rev(&text)), log_id: None });
        }
        Some((id, path, created, edits, was, new, kept, _, before)) => {
            if kept > 0 { warnings.push(stays(kept)); }
            let target = if was.as_deref() == Some(title) { path.clone() } else { super::note_path(path.parent().unwrap_or(&dir), title, Some(&path))? };
            let head = Head { id: &id, kind, title, due, client, model, created: created.as_deref().unwrap_or(&updated), updated: &updated, edits: edits.saturating_add(1), submitted: None };
            let text = head.render(&new);
            (id, Some(path), target, text, "update", Some(before), whole(&new))
        }
        None => {
            let day = updated[..10].replace('-', "");
            let top = notes.iter().filter_map(|n| super::id_parts(n.id.as_deref()?)).filter(|(d, _)| *d == day).map(|(_, n)| n).max().unwrap_or(0);
            let number = super::next_serial(studio, "n", &day, top)?;
            if number > 9999 { return Err("今天的笔记编号已用完，请明天再存。".into()); }
            let id = format!("n-{day}-{number:04}");
            let head = Head { id: &id, kind, title, due, client, model, created: &updated, updated: &updated, edits: 1, submitted: None };
            let text = head.render(body);
            (id, None, super::note_path(&dir, title, None)?, text, "save", None, true)
        }
    };
    let rel = studio.rel(&target).ok_or("笔记位置不在 Studio。")?;
    let entry = entry(action, at, &rel, &id, title, client, model)?;
    let log_id = entry.id.clone();
    let now = seen_all.then(|| rev(&text));
    let writes = [Write { expected: expected.map(Some), old: path, target, text: Some(text) }];
    super::commit_files(data, studio, &dir, &writes, entry, true, stop).map_err(|e| {
        let own: Vec<_> = writes[0].old.iter().map(|file| (id.as_str(), file.as_path())).collect();
        super::unwritten(data, studio, seen, e, &own, &writes)
    })?;
    Ok(Saved { id, path: rel.clone(), warnings, similar: Vec::new(), changed: vec![rel], rev: now, log_id: Some(log_id) })
}

/// 一份文件的版本：阅读器、`pith_read` 读到时带上，填和改稿的时候交回来核对
pub(crate) fn rev(text: &str) -> String {
    format!("{:x}", crate::kb::index::sig(text))
}

/// 在阅读器里填一处。`path` 是 Studio 相对路径，只认 `Notes/` 里的；`seen` 是界面上那份的版本，对不上就不写。
/// 交回写成的那份的版本
pub(crate) fn fill(data: &Path, studio: &Studio, path: &str, seen: &str, fill: &Fill) -> Result<String, String> {
    if crate::studio_index::kind(path) != Some("note") || studio.abs(path).is_none() { return Err("文件位置不对。".into()); }
    let _guard = WriteGuard::take(studio)?;
    let (file, _) = crate::studio_index::current(studio, path).map_err(crate::common::err)?.filter(|(_, m)| m.is_file()).ok_or("找不到文件。")?;
    let old = std::fs::read_to_string(&file).map_err(|e| format!("读不了文件：{e}"))?;
    if rev(&old) != seen { return Err(MOVED.into()); }
    let at = crate::text::now_iso();
    let Some(new) = filled(&old, fill, &super::local_minute(&at)?)? else { return Ok(seen.into()) };
    let now = rev(&new);
    let fields = yaml(split_head(&new)?.0)?;
    let word = |key: &str| fields[key].as_str().unwrap_or_default().trim().to_string();
    let entry = entry("fill", at, path, &word("id"), &word("title"), "Pith", "")?;
    super::commit_files(data, studio, &studio.notes(), &[Write { expected: Some(Some(old)), old: Some(file.clone()), target: file, text: Some(new) }], entry, true, &super::NEVER)?;
    Ok(now)
}

#[cfg(test)]
#[path = "form_tests.rs"]
mod tests;
