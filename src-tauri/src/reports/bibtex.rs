//! `pith_report_bibtex`：把正文引用过的文献写成 `<报告名>.bib`。
//! 哪几条、键是什么以稿子为准；键只用来找条目，找到了还要和著录文字核一遍，对不上的写成只有著录文字的 `@misc`，不编字段。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::LazyLock;

use pulldown_cmark::Event;
use regex::Regex;
use rusqlite::Connection;
use serde::Serialize;

use crate::bibtex::{self, Keys};
use crate::common::err;
use crate::import::intake::identify::find_doi;
use crate::notes::{self, WriteGuard};
use crate::text::{halfwidth, is_han, title_norm};
use crate::{AppState, Studio};

use super::layout::{self, Cited, REFERENCES};
use super::{Problem, Rejected, ReportGuard, report_folder};

#[derive(Debug, Serialize)]
pub(crate) struct Written {
    pub(crate) path: String,
    pub(crate) total: usize,
    /// 和库里对上的
    pub(crate) matched: Vec<Matched>,
    /// 只写了著录文字的
    pub(crate) unmatched: Vec<Unmatched>,
    pub(crate) notices: Vec<String>,
    #[serde(skip)]
    pub(crate) log_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Matched {
    pub(crate) key: String,
    pub(crate) id: i64,
}

#[derive(Debug, Serialize)]
pub(crate) struct Unmatched {
    pub(crate) key: String,
    pub(crate) reason: String,
}

impl Written {
    pub(crate) fn text(&self, most: usize) -> String {
        let mut out = format!("已写 {}：{} 条，{} 条和文献库对上。", self.path, self.total, self.matched.len());
        if !self.unmatched.is_empty() {
            out.push_str(&format!("\n{} 条没对上，只写了著录文字：", self.unmatched.len()));
        }
        let lines = self.unmatched.iter().map(|u| format!("{}：{}", u.key, u.reason)).chain(self.notices.iter().cloned());
        let all = self.unmatched.len() + self.notices.len();
        for line in lines.take(most) {
            out.push_str(&format!("\n- {line}"));
        }
        if all > most {
            out.push_str(&format!("\n另有 {} 条没列。", all - most));
        }
        out
    }
}

pub(crate) fn run(state: &AppState, folder: &str, client: &str, model: &str) -> Result<Written, Rejected> {
    let studio = state.studio();
    // 库在拿锁之前读完（拿着报告锁不碰库）；拿到锁再核一遍稿子，变了就重来
    for _ in 0..3 {
        let cited = read(&studio, folder)?;
        let made = state.with_db(|c| build(c, &cited)).map_err(Rejected::Failed)?;
        let _report = ReportGuard::take(&studio)?;
        let _guard = WriteGuard::take(&studio).map_err(Rejected::Failed)?;
        if read(&studio, folder)? == cited {
            return save(&state.paths.root, &studio, folder, made, client, model);
        }
    }
    Err(Rejected::Refused("稿子正在改，停下来再写。".into()))
}

fn read(studio: &Studio, folder: &str) -> Result<Cited, Rejected> {
    let (_, dir) = report_folder(studio, folder, false)?;
    let root = dir.canonicalize().map_err(|_| Rejected::Failed("读不了报告文件夹。".into()))?;
    let mut problems = Vec::new();
    let cited = layout::citations(&root, &mut problems);
    let mut seen: HashMap<String, &str> = HashMap::new();
    for (key, _, line) in &cited.entries {
        if let Some(bad) = key.chars().find(|c| bibtex::unsafe_char(*c)) {
            problems.push(Problem::new(REFERENCES, *line, "cite", format!("键「{key}」里的「{bad}」BibTeX 不认，换一个键。")));
        }
        if let Some(other) = seen.insert(key.to_lowercase(), key) {
            problems.push(Problem::new(REFERENCES, *line, "cite", format!("键「{key}」和「{other}」只差大小写，BibTeX 当成同一个，换一个键。")));
        }
    }
    if !problems.is_empty() {
        problems.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        return Err(Rejected::Problems(problems));
    }
    if cited.entries.is_empty() {
        return Err(Rejected::Refused("正文里没有引用，没有可写的条目。".into()));
    }
    Ok(cited)
}

struct Made {
    text: String,
    matched: Vec<Matched>,
    unmatched: Vec<Unmatched>,
    notices: Vec<String>,
}

fn build(c: &Connection, cited: &Cited) -> Result<Made, String> {
    let library = Library::load(c)?;
    let mut made = Made { text: String::new(), matched: Vec::new(), unmatched: Vec::new(), notices: Vec::new() };
    let mut entries = Vec::new();
    let mut used: HashMap<i64, &str> = HashMap::new();
    for (key, entry, _) in &cited.entries {
        let plain = plain(entry);
        match library.find(key, &plain) {
            Ok((id, notice)) => {
                entries.push(bibtex::load(c, id)?.render(key));
                made.notices.extend(notice.map(|n| format!("{key}：{n}")));
                if let Some(other) = used.insert(id, key) {
                    made.notices.push(format!("{key}：和「{other}」对上的是同一条文献。"));
                }
                made.matched.push(Matched { key: key.clone(), id });
            }
            Err(reason) => {
                entries.push(bibtex::verbatim_entry(key, &plain));
                made.unmatched.push(Unmatched { key: key.clone(), reason });
            }
        }
    }
    made.notices.extend(cited.unused.iter().map(|key| format!("参考文献「{key}」未被引用，没写进去。")));
    made.text = entries.join("\n");
    Ok(made)
}

/// 著录文字去掉 Markdown 记号
fn plain(entry: &str) -> String {
    let mut out = String::new();
    for (event, _) in layout::events(entry) {
        match event {
            Event::Text(t) | Event::Code(t) | Event::InlineMath(t) => out.push_str(&t),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct Item {
    id: i64,
    trashed: bool,
    title: String,
    norm: String,
    doi: Option<String>,
    year: Option<i64>,
    /// 第一位署名的姓（单栏的是全名），归一过
    name: Option<String>,
}

struct Library {
    keys: Keys,
    items: Vec<Item>,
}

/// 两边是不是同一篇
enum Same {
    Yes,
    /// 题名差一点，用了要说一声
    Nearly,
    No,
}

type Found = Result<(i64, Option<String>), String>;

impl Library {
    fn load(c: &Connection) -> Result<Self, String> {
        let mut names: HashMap<i64, String> = HashMap::new();
        let mut st = c.prepare("SELECT item_id, COALESCE(NULLIF(family, ''), literal, given) FROM creators ORDER BY item_id, position").map_err(err)?;
        let mut rows = st.query([]).map_err(err)?;
        while let Some(r) = rows.next().map_err(err)? {
            if let Some(name) = r.get::<_, Option<String>>(1).map_err(err)? {
                names.entry(r.get(0).map_err(err)?).or_insert_with(|| title_norm(&name));
            }
        }
        let mut st = c.prepare("SELECT id, deleted_at IS NOT NULL, title, doi, year FROM items ORDER BY id").map_err(err)?;
        let items = st.query_map([], |r| {
            let (id, title): (i64, Option<String>) = (r.get(0)?, r.get(2)?);
            let title = crate::text::html_to_text(&title.unwrap_or_default());
            Ok(Item {
                id, trashed: r.get(1)?, norm: title_norm(&title), title, doi: r.get::<_, Option<String>>(3)?.map(|d| d.to_lowercase()), year: r.get(4)?,
                name: names.get(&id).filter(|n| !n.is_empty()).cloned(),
            })
        }).and_then(Iterator::collect).map_err(err)?;
        Ok(Library { keys: Keys::load(c)?, items })
    }

    fn item(&self, id: i64) -> &Item {
        &self.items[self.items.binary_search_by_key(&id, |i| i.id).expect("键和条目是同一次读的")]
    }

    /// 这个键、这段著录是库里哪一条；对不上交回为什么
    fn find(&self, key: &str, entry: &str) -> Found {
        let reference = Reference::new(entry);
        let by_key: Vec<&Item> = self.keys.find(key).into_iter().map(|id| self.item(id)).collect();
        let doi = reference.doi.as_deref();
        let other_doi = |item: &Item| doi.is_some() && item.doi.is_some() && item.doi.as_deref() != doi;
        let use_item = |item: &Item, note: Option<String>| {
            let mut notes: Vec<String> = note.into_iter().collect();
            if let Some(year) = item.year.filter(|y| !reference.raw.contains(&y.to_string())) {
                notes.push(format!("库里的年份是 {year}，和著录不同"));
            }
            if item.trashed {
                notes.push("条目在回收站里".into());
            }
            Ok((item.id, (!notes.is_empty()).then(|| format!("{}。", notes.join("；")))))
        };

        if doi.is_some() && let Some(item) = by_key.iter().find(|i| i.doi.as_deref() == doi) {
            return use_item(item, None);
        }
        let titled = self.by_title(&reference, other_doi);
        let judged: Vec<(&Item, Same)> = by_key.iter().filter(|i| !other_doi(i)).map(|i| (*i, reference.same(&i.norm))).collect();
        if let Some((item, _)) = judged.iter().find(|(_, same)| matches!(same, Same::Yes)) {
            // 库里另有题名更长、也对得上的一篇（「社会信任」和「社会信任：流动人口的证据」）：那篇才是
            match titled.as_slice() {
                [better] if better.id != item.id && better.norm.len() > item.norm.len() => {
                    return use_item(better, Some(format!("键对上的是《{}》，照题名用了《{}》", item.title, better.title)));
                }
                _ => return use_item(item, None),
            }
        }
        let wrong = by_key.first().map(|i| format!("键对上的是《{}》，和著录不是同一篇", i.title));
        if doi.is_some() && let Some(item) = self.items.iter().find(|i| !i.trashed && i.doi.as_deref() == doi) {
            return use_item(item, wrong.map(|w| format!("{w}，照 DOI 用了《{}》", item.title)));
        }
        match titled.as_slice() {
            [item] => return use_item(item, wrong.map(|w| format!("{w}，照题名用了《{}》", item.title))),
            [] => {}
            many => {
                let ids: Vec<String> = many.iter().map(|i| i.id.to_string()).collect();
                return Err(format!("库里有 {} 条题名相同（编号 {}），分不出是哪条。", many.len(), ids.join("、")));
            }
        }
        if let Some((item, _)) = judged.iter().find(|(_, same)| matches!(same, Same::Nearly)) {
            return use_item(item, Some(format!("题名和库里的《{}》不完全一样，核对一下", item.title)));
        }
        Err(wrong.map_or("文献库里没有。".into(), |w| format!("{w}，库里也没有别的对得上。")))
    }

    /// 题名完整出现在著录里、作者也对的：最靠前的，一样靠前取最长的；还有几条就都交回
    fn by_title(&self, reference: &Reference, skip: impl Fn(&Item) -> bool) -> Vec<&Item> {
        let mut found: Vec<(usize, usize, &Item)> = self.items.iter()
            .filter(|i| !i.trashed && long_enough(&i.norm) && !skip(i))
            .filter_map(|i| Some((reference.at(&i.norm)?, i)))
            .filter(|(_, i)| i.name.as_ref().is_none_or(|name| reference.text.contains(name.as_str())))
            .map(|(at, i)| (at, usize::MAX - i.norm.len(), i))
            .collect();
        found.sort_by_key(|(at, len, i)| (*at, *len, i.id));
        let Some(best) = found.first().map(|(at, len, _)| (*at, *len)) else { return Vec::new() };
        found.retain(|(at, len, _)| (*at, *len) == best);
        if found.len() > 1 && found.iter().any(|(_, _, i)| reference.has_year(i)) {
            found.retain(|(_, _, i)| reference.has_year(i));
        }
        found.into_iter().map(|(_, _, i)| i).collect()
    }
}

/// 太短的题名（「信任」「Trust」）在别的著录里也常见，只凭它不认
fn long_enough(norm: &str) -> bool {
    if norm.chars().any(is_han) { norm.chars().filter(|c| is_han(*c)).count() >= 4 } else { norm.split(' ').count() >= 2 && norm.len() >= 8 }
}

/// 一段著录文字，归一成和 `title_norm` 一样，另记住哪里原来有标点
struct Reference {
    raw: String,
    text: String,
    /// `text` 里的字节位置：这里正好在标点边上（或开头、末尾）→ 原文的字节位置
    edges: BTreeMap<usize, usize>,
    doi: Option<String>,
}

impl Reference {
    fn new(raw: &str) -> Self {
        let mut text = String::new();
        let mut edges = BTreeMap::from([(0, 0)]);
        let (mut gap, mut mark) = (false, false);
        for (at, c) in raw.char_indices() {
            let c = halfwidth(c);
            if c.is_alphanumeric() {
                if mark {
                    edges.insert(text.len(), at);
                }
                if gap && !text.is_empty() {
                    text.push(' ');
                }
                if mark {
                    edges.insert(text.len(), at);
                }
                (gap, mark) = (false, false);
                text.extend(c.to_lowercase());
            } else {
                gap = true;
                mark |= !c.is_whitespace();
            }
        }
        edges.insert(text.len(), raw.len());
        Self { doi: find_doi(raw).map(|d| d.to_lowercase()), raw: raw.into(), text, edges }
    }

    fn has_year(&self, item: &Item) -> bool {
        item.year.is_some_and(|y| self.raw.contains(&y.to_string()))
    }

    /// 题名整个出现、两头都在标点边上，而且不是所在的那本书（「// 书名」「In: 书名」）
    fn at(&self, norm: &str) -> Option<usize> {
        if norm.is_empty() {
            return None;
        }
        self.text.match_indices(norm).map(|(at, _)| at).find(|at| {
            self.edges.contains_key(&(at + norm.len()))
                && self.edges.get(at).is_some_and(|raw| !self.inside(*raw))
        })
    }

    /// 从这里往后写的是所在的书、刊，不是这一篇
    fn inside(&self, raw: usize) -> bool {
        static HOST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"//|(?:^|[.?!)\]”"’])\s*In\b:?\s|\bin:\s|[载載见見]《$"#).unwrap());
        HOST.is_match(&self.raw[..raw])
    }

    fn same(&self, norm: &str) -> Same {
        if self.at(norm).is_some() {
            return Same::Yes;
        }
        // 差一两个字的：拿标点隔开的一两段比（每处标点前后各记一个位置），数字不同的（年鉴的年份、第几卷）不算
        let digits = |s: &str| s.split(|c: char| !c.is_ascii_digit()).filter(|d| !d.is_empty()).map(String::from).collect::<Vec<_>>();
        let cuts: Vec<usize> = self.edges.iter().filter(|(_, raw)| !self.inside(**raw)).map(|(at, _)| *at).collect();
        let near = |a: usize, b: usize| {
            let part = self.text[a..b].trim();
            likeness(part, norm) >= 0.8 && digits(part) == digits(norm)
        };
        let close = (0..cuts.len()).any(|i| (i + 1..cuts.len().min(i + 6)).any(|j| near(cuts[i], cuts[j])));
        if close { Same::Nearly } else { Same::No }
    }
}

/// 相邻两字重合的比例（Dice）
fn likeness(a: &str, b: &str) -> f64 {
    let pairs = |s: &str| {
        let chars: Vec<char> = s.chars().filter(|c| *c != ' ').collect();
        chars.windows(2).map(|w| (w[0], w[1])).collect::<HashSet<_>>()
    };
    let (a, b) = (pairs(a), pairs(b));
    if a.is_empty() || b.is_empty() { 0.0 } else { 2.0 * a.intersection(&b).count() as f64 / (a.len() + b.len()) as f64 }
}

/// 调用方拿着报告锁和写锁。自己上次写的直接覆盖；站主改过的、别处来的不动，另存带编号的一份
fn save(data: &Path, studio: &Studio, folder: &str, made: Made, client: &str, model: &str) -> Result<Written, Rejected> {
    let (name, dir) = report_folder(studio, folder, false)?;
    let written = last_written(studio)?;
    let mut notices = made.notices;
    let mut kept = Vec::new();
    let mut n = 1;
    let (target, old) = loop {
        let file = if n == 1 { format!("{name}.bib") } else { format!("{name} ({n}).bib") };
        let target = dir.join(&file);
        match fs::symlink_metadata(&target) {
            Err(e) if e.kind() == ErrorKind::NotFound => break (target, None),
            Err(_) => return Err(Rejected::Failed("读不了原来的 .bib。".into())),
            Ok(meta) => {
                let current = fs::read_to_string(&target).ok().filter(|_| meta.is_file());
                let ours = |text: &String| written.get(&format!("Reports/{name}/{file}")) == Some(&crate::kb::index::sig(text));
                if let Some(text) = current.filter(|text| *text == made.text || ours(text)) {
                    break (target, Some(text));
                }
                kept.push(file);
                n += 1;
            }
        }
    };
    let file = target.file_name().and_then(|f| f.to_str()).unwrap_or_default().to_string();
    if !kept.is_empty() {
        notices.insert(0, format!("{} 改过（或不是 Pith 写的），没动，另存为 {file}。", kept.join("、")));
    }
    let path = format!("Reports/{name}/{file}");
    let mut out = Written { path: path.clone(), total: made.matched.len() + made.unmatched.len(), matched: made.matched, unmatched: made.unmatched, notices, log_id: None };
    if old.as_ref() == Some(&made.text) {
        return Ok(out);
    }
    let entry = notes::LogEntry {
        id: crate::common::new_uid().map_err(Rejected::Failed)?,
        at: crate::text::now_iso(),
        action: if old.is_some() { "update" } else { "create" }.into(),
        kind: "report".into(), path, note: None, title: name.into(), client: client.into(), model: model.into(),
        deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes: Default::default(),
    };
    out.log_id = Some(entry.id.clone());
    let writes = [notes::Write { expected: Some(old.clone()), old: old.map(|_| target.clone()), target, text: Some(made.text) }];
    notes::commit_files(data, studio, &dir, &writes, entry, true).map_err(Rejected::Failed)?;
    Ok(out)
}

/// 日志里每个路径最后一次落盘的散列（撤销也记）
fn last_written(studio: &Studio) -> Result<HashMap<String, i64>, Rejected> {
    let mut out = HashMap::new();
    for entry in notes::log::entries(studio).map_err(Rejected::Failed)? {
        for (path, hash) in entry.hashes {
            match hash {
                Some(hash) => out.insert(path, hash),
                None => out.remove(&path),
            };
        }
    }
    Ok(out)
}
