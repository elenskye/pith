//! `pith_report_check` 的引用体检（`scope: cites`）：正文引的每个键，本报告有没有著录、文献库里是哪一条。
//! 只读，不拿报告锁，不写文件。数哪些引用走排版那段代码，认库里哪一条走 `bib_match`，和写 `.bib` 一样。

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::AppState;
use crate::common::Tx;

use super::bib_match::{Library, Miss};
use super::data::DataScope;
use super::word_state::{self, Newest, Seen, WordState};
use super::{Rejected, layout, report_folder};

/// 一次最多交回几条
const MOST: usize = 200;

/// 各类，照列出来的先后
const MISSING: &str = "missing";
const PROBLEM: &str = "problem";
const UNCERTAIN: &str = "uncertain";
const LIBRARY: &str = "library";
const REPORT: &str = "report";
const UNUSED: &str = "unused";

#[derive(Debug, Serialize)]
pub(crate) struct Cites {
    pub(crate) folder: String,
    pub(crate) scope: &'static str,
    /// 正文引了几个不同的键
    pub(crate) cited: usize,
    /// 一共几行（键、没被引用的著录、写法问题）
    pub(crate) total: usize,
    pub(crate) offset: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) next_offset: Option<usize>,
    pub(crate) truncated: bool,
    pub(crate) counts: BTreeMap<&'static str, usize>,
    pub(crate) cites: Vec<Row>,
    pub(crate) word: WordState,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Row {
    pub(crate) class: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) key: String,
    /// 对上的条目号，和凭什么对上的
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) by: Option<&'static str>,
    /// 对上了、但要核对的；或为什么核不下来、哪里写错
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) notes: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) candidates: Vec<Candidate>,
    /// 缺著录的在正文哪里引的、写法问题在哪；别的是著录在参考文献.md 的哪一行
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) places: Vec<Place>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Candidate {
    pub(crate) id: i64,
    pub(crate) title: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Place {
    pub(crate) file: String,
    pub(crate) line: usize,
}

impl Place {
    fn new(file: &str, line: usize) -> Self {
        Self { file: file.into(), line }
    }

    fn text(&self) -> String {
        if self.line == 0 { self.file.clone() } else { format!("{}:{}", self.file, self.line) }
    }
}

pub(crate) fn run(state: &AppState, scope: &DataScope, folder: &str, offset: usize) -> Result<Cites, Rejected> {
    let studio = state.studio();
    let (name, dir) = report_folder(&studio, folder, false)?;
    let root = dir.canonicalize().map_err(|_| Rejected::Failed("读不了报告文件夹。".into()))?;
    let mut problems = Vec::new();
    let layout::Reading { cited, absent, outline, texts } = layout::cited(&root, &mut problems);
    problems.retain(|problem| !absent.iter().any(|absent| absent.is(problem)));
    let library = state.with_db(|c| Library::load(&*Tx::begin(c)?)).map_err(Rejected::Failed)?;

    let mut missing: Vec<Row> = Vec::new();
    for absent in absent {
        let place = Place::new(&absent.file, absent.line);
        match missing.iter_mut().find(|row| row.key == absent.key) {
            Some(row) if row.places.contains(&place) => {}
            Some(row) => row.places.push(place),
            None => missing.push(Row { class: MISSING, key: absent.key, places: vec![place], ..Default::default() }),
        }
    }
    let mut rows = Vec::new();
    let mut used: HashMap<i64, String> = HashMap::new();
    for (key, entry, line) in &cited.entries {
        let mut row = Row { key: key.clone(), places: vec![Place::new(layout::REFERENCES, *line)], ..Default::default() };
        if entry.trim().is_empty() {
            problems.retain(|problem| !(problem.file == layout::REFERENCES && problem.message == format!("参考文献「{key}」缺少著录文字。")));
            row.class = MISSING;
            row.notes.push("参考文献.md 里只有键，没写著录文字".into());
            missing.push(row);
            continue;
        }
        match library.find(key, entry) {
            Ok(hit) => {
                (row.class, row.id, row.by, row.notes) = (LIBRARY, Some(hit.id), Some(hit.by), hit.notes);
                if let Some(other) = used.insert(hit.id, key.clone()) {
                    row.notes.push(format!("和「{other}」对上的是同一条文献"));
                }
            }
            Err(miss) => match Some(miss).filter(|miss| !miss.candidates.is_empty()).or_else(|| library.similar(entry)) {
                Some(Miss { reason, candidates }) => {
                    row.class = UNCERTAIN;
                    row.notes.push(reason.trim_end_matches('。').into());
                    row.candidates = candidates.into_iter().map(|id| Candidate { id, title: library.title(id).into() }).collect();
                }
                None => row.class = REPORT,
            },
        }
        rows.push(row);
    }
    let count = cited.entries.len() + missing.iter().filter(|row| row.notes.is_empty()).count();
    rows.extend(missing);
    problems.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    rows.extend(problems.into_iter().map(|p| Row {
        class: PROBLEM, notes: vec![p.message.trim_end_matches('。').into()], places: vec![Place::new(&p.file, p.line)], ..Default::default()
    }));
    rows.extend(cited.unused.into_iter().map(|key| Row { class: UNUSED, key, ..Default::default() }));
    // 要动手的在前；对上的里要核对的在前
    rows.sort_by_key(|row| ([MISSING, PROBLEM, UNCERTAIN, LIBRARY, REPORT, UNUSED].iter().position(|class| *class == row.class), row.class == LIBRARY && row.notes.is_empty()));

    let mut counts: BTreeMap<_, _> = [MISSING, UNCERTAIN, LIBRARY, REPORT, UNUSED, PROBLEM].map(|class| (class, 0)).into();
    for row in &rows {
        *counts.entry(row.class).or_default() += 1;
    }
    let seen = Seen { outline: Some(&outline), data: None, texts: texts.iter().map(|(file, md)| (file.as_str(), md.as_str())).collect() };
    let word = word_state::judge(&studio, scope, name, &dir, &Newest::find(&dir, name), &seen);
    let total = rows.len();
    let offset = offset.min(total);
    let mut out = Cites {
        folder: format!("Reports/{name}"), scope: "cites", cited: count, total, offset, next_offset: None, truncated: false, counts,
        cites: rows.split_off(offset), word,
    };
    out.cut(MOST);
    Ok(out)
}

impl Cites {
    pub(crate) fn text(&self) -> String {
        let count = |class: &str| self.counts.get(class).copied().unwrap_or_default();
        let mut out = match (self.cited, count(MISSING)) {
            (0, _) => "正文里没有引用。".to_string(),
            (cited, 0) => format!("正文引的 {cited} 个键在参考文献.md 里都有著录。"),
            (cited, missing) => format!("正文引了 {cited} 个键，{missing} 个缺著录，要补。"),
        };
        if count(PROBLEM) > 0 {
            out.push_str(&format!("另有 {} 处写法问题。", count(PROBLEM)));
        }
        if self.cited > count(MISSING) {
            out.push_str(&format!(
                "\n和文献库对上 {} 个；像但核不下来 {} 个；文献库里没有、只在本报告著录 {} 个，这是正常的，不算缺引用，不要据此改键、改稿或补库。",
                count(LIBRARY), count(UNCERTAIN), count(REPORT),
            ));
        }
        if count(UNUSED) > 0 {
            out.push_str(&format!("\n没被引用的著录 {} 条。", count(UNUSED)));
        }
        out.push_str(&format!("\n{}", self.word.line()));
        let of = |class: &'static str, noted: bool| self.cites.iter().filter(move |row| row.class == class && row.notes.is_empty() != noted);
        let places = |row: &Row| row.places.iter().map(Place::text).collect::<Vec<_>>().join("、");
        for row in self.cites.iter().filter(|row| row.class == MISSING) {
            let why = row.notes.first().map(|why| format!("（{why}）")).unwrap_or_default();
            out.push_str(&format!("\n- [缺著录] {}：{}{why}", row.key, places(row)));
        }
        for row in of(PROBLEM, true) {
            out.push_str(&format!("\n- [写法] {}：{}", places(row), row.notes.join("；")));
        }
        for row in of(UNCERTAIN, true) {
            let like: Vec<String> = row.candidates.iter().map(|c| format!("{}《{}》", c.id, c.title)).collect();
            out.push_str(&format!("\n- [核不下来] {}：{}。候选 {}", row.key, row.notes.join("；"), like.join("、")));
        }
        let hit = |row: &Row| format!("{} → {}（{}）", row.key, row.id.unwrap_or_default(), row.by.unwrap_or_default());
        for row in of(LIBRARY, true) {
            out.push_str(&format!("\n- [对上，要核对] {}：{}", hit(row), row.notes.join("；")));
        }
        for (name, list) in [
            ("对上", of(LIBRARY, false).map(hit).collect::<Vec<_>>()),
            ("只在本报告著录", of(REPORT, false).map(|row| row.key.clone()).collect()),
            ("没被引用", of(UNUSED, false).map(|row| row.key.clone()).collect()),
        ] {
            if !list.is_empty() {
                out.push_str(&format!("\n- [{name}] {}", list.join("、")));
            }
        }
        if let Some(next) = self.next_offset {
            out.push_str(&format!("\n列了第 {} 到 {next} 条，还有 {} 条：offset 填 {next} 接着看。", self.offset + 1, self.total - next));
        } else if self.offset > 0 {
            out.push_str(&format!("\n从第 {} 条起列完了。", self.offset + 1));
        }
        out
    }

    /// 少列一半（放不进这次对话的单份上限时）
    pub(crate) fn halve(&mut self) {
        self.cut(self.cites.len().div_ceil(2));
    }

    fn cut(&mut self, most: usize) {
        self.cites.truncate(most);
        let next = self.offset + self.cites.len();
        self.next_offset = (next < self.total && !self.cites.is_empty()).then_some(next);
        self.truncated = self.next_offset.is_some();
    }
}
