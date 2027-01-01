//! `pith_report_bibtex`：把正文引用过的文献写成 `<报告名>.bib`。
//! 哪几条、键是什么以稿子为准；著录对库里哪一条在 `bib_match.rs`；对不上的写成只有著录文字的 `@misc`，不编字段。

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use rusqlite::Connection;
use serde::Serialize;

use crate::bibtex;
use crate::common::Tx;
use crate::notes::{self, WriteGuard};
use crate::{AppState, Studio};

use super::bib_match::{Hit, Library, Miss, plain};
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

pub(crate) fn run(state: &AppState, folder: &str, client: &str, model: &str, stop: &std::sync::atomic::AtomicBool) -> Result<Written, Rejected> {
    let studio = state.studio();
    // 库在拿锁之前读完（拿着报告锁不碰库）；拿到锁再核一遍稿子，变了就重来
    for _ in 0..3 {
        let cited = read(&studio, folder)?;
        let made = state.with_db(|c| build(&*Tx::begin(c)?, &cited)).map_err(Rejected::Failed)?;
        let _report = ReportGuard::take(&studio)?;
        let _guard = WriteGuard::take_unless(&studio, stop).map_err(Rejected::Failed)?;
        if read(&studio, folder)? == cited {
            return save(&state.paths.root, &studio, folder, made, client, model, stop);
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
        match library.find(key, entry) {
            Ok(Hit { id, notes, .. }) => {
                entries.push(bibtex::load(c, id)?.render(key));
                if !notes.is_empty() {
                    made.notices.push(format!("{key}：{}。", notes.join("；")));
                }
                if let Some(other) = used.insert(id, key) {
                    made.notices.push(format!("{key}：和「{other}」对上的是同一条文献。"));
                }
                made.matched.push(Matched { key: key.clone(), id });
            }
            Err(Miss { reason, .. }) => {
                entries.push(bibtex::verbatim_entry(key, &plain(entry)));
                made.unmatched.push(Unmatched { key: key.clone(), reason });
            }
        }
    }
    made.notices.extend(cited.unused.iter().map(|key| format!("参考文献「{key}」未被引用，没写进去。")));
    made.text = entries.join("\n");
    Ok(made)
}

/// 调用方拿着报告锁和写锁。自己上次写的直接覆盖；站主改过的、别处来的不动，另存带编号的一份
#[allow(clippy::too_many_arguments)]
fn save(data: &Path, studio: &Studio, folder: &str, made: Made, client: &str, model: &str, stop: &std::sync::atomic::AtomicBool) -> Result<Written, Rejected> {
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
    notes::commit_files(data, studio, &dir, &writes, entry, true, stop).map_err(|e| Rejected::Failed(e.into()))?;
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
