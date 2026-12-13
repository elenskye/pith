//! Studio 笔记的 Markdown、改名和撤回。
pub(crate) mod log;
pub(crate) mod markdown;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use serde_json::json;

use crate::Studio;
use crate::local::LocalModels;
use crate::project::undo;
use crate::{studio_index, studio_watch};

pub use log::{LogEntry, LogRow, log_list, log_undo};
pub use markdown::{LinkTarget, WikiLink, section_key, wiki_links};
use markdown::{model_name, split_head, validate, yaml};

/// 串行分配编号、拍快照和记日志。
pub(crate) static WRITING: Mutex<()> = Mutex::new(());
const SCAN_BYTES: u64 = 8 * 1024;

#[derive(Debug, Default)]
pub struct Draft {
    pub claim: String,
    pub answers: Vec<String>,
    pub as_of: Option<String>,
    pub confidence: String,
    pub supersedes: Option<String>,
    pub body: String,
}

#[derive(Debug, Serialize)]
pub struct Saved {
    pub id: String,
    /// 相对 Studio 的路径
    pub path: String,
    pub warnings: Vec<String>,
    pub similar: Vec<String>,
}

pub fn save(data: &Path, studio: &Studio, text: &str, client: &str, model: &str) -> Result<Saved, String> {
    save_draft(data, studio, Draft::from_markdown(text)?, client, model)
}

pub fn save_draft(data: &Path, studio: &Studio, draft: Draft, client: &str, model: &str) -> Result<Saved, String> {
    write(data, studio, None, draft, client, model)
}

pub fn update(data: &Path, studio: &Studio, id: &str, text: &str, client: &str, model: &str) -> Result<Saved, String> {
    update_draft(data, studio, id, Draft::from_markdown(text)?, client, model)
}

pub fn update_draft(data: &Path, studio: &Studio, id: &str, draft: Draft, client: &str, model: &str) -> Result<Saved, String> {
    write(data, studio, Some(id), draft, client, model)
}

fn id_parts(id: &str) -> Option<(&str, u32)> {
    let (day, number) = id.strip_prefix("n-")?.split_once('-')?;
    if day.len() != 8 || !day.bytes().all(|b| b.is_ascii_digit()) || number.len() != 4 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((day, number.parse().ok()?))
}

struct Existing {
    path: PathBuf,
    id: Option<String>,
}

fn scan(dir: &Path) -> Result<Vec<Existing>, String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("读不了笔记目录：{e}"))?;
    let mut notes = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("读不了笔记目录：{e}"))?;
        let path = entry.path();
        if !path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            || !entry.file_type().map_err(|e| format!("读不了笔记目录：{e}"))?.is_file()
        {
            continue;
        }
        let mut bytes = Vec::new();
        File::open(&path).and_then(|f| f.take(SCAN_BYTES).read_to_end(&mut bytes))
            .map_err(|e| format!("读不了笔记 {}：{e}", path.display()))?;
        let text = String::from_utf8_lossy(&bytes);
        let head = match split_head(&text) {
            Ok((head, _)) => head,
            // 程序写的 id 永远在第一行，头部很长时也能取到。
            Err(_) => text.lines().nth(1).filter(|line| line.starts_with("id:")).unwrap_or_default(),
        };
        let id = yaml(head).ok().and_then(|fields| fields["id"].as_str().map(str::to_string));
        notes.push(Existing { path, id });
    }
    Ok(notes)
}

fn note_path(dir: &Path, claim: &str, old: Option<&Path>) -> Result<PathBuf, String> {
    let clean: String = claim.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')).collect();
    let spaced = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let stem = spaced.trim_matches([' ', '.']);
    if stem.is_empty() {
        return Err("claim 清洗后没有可用的文件名，请补上文字。".into());
    }

    let mut number = 1;
    let mut max_chars: usize = 100;
    loop {
        let suffix = if number == 1 { String::new() } else { format!(" ({number})") };
        let base: String = stem.chars().take(max_chars - suffix.len()).collect();
        let path = dir.join(format!("{}{suffix}.md", base.trim_end_matches([' ', '.'])));
        if old == Some(path.as_path()) {
            return Ok(path);
        }
        match fs::symlink_metadata(&path) {
            Ok(_) => number += 1,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(path),
            // 有些 Studio 所在的磁盘还有文件名的字节上限。
            Err(e) if e.raw_os_error() == Some(libc::ENAMETOOLONG) && base.len() > 1 => max_chars = base.chars().count() + suffix.len() - 1,
            Err(e) => return Err(format!("用不了笔记文件名：{e}")),
        }
    }
}

struct Header<'a> {
    id: &'a str,
    claim: &'a str,
    answers: &'a [String],
    as_of: Option<&'a str>,
    confidence: &'a str,
    sources: Vec<String>,
    supersedes: Option<&'a str>,
    client: &'a str,
    model: &'a str,
    created: &'a str,
    updated: &'a str,
    edits: u64,
}

impl Header<'_> {
    fn render(&self, body: &str) -> String {
        let mut out = String::from("---\n");
        let mut field = |key, value| out.push_str(&format!("{key}: {value}\n"));
        field("id", json!(self.id));
        field("claim", json!(self.claim));
        if !self.answers.is_empty() {
            field("answers", json!(self.answers));
        }
        if let Some(as_of) = self.as_of {
            field("as_of", json!(as_of));
        }
        field("confidence", json!(self.confidence));
        field("sources", json!(self.sources));
        if let Some(supersedes) = self.supersedes {
            field("supersedes", json!(supersedes));
        }
        field("client", json!(self.client));
        field("model", json!(self.model));
        field("created", json!(self.created));
        field("updated", json!(self.updated));
        field("edits", json!(self.edits));
        out.push_str(&format!("---\n\n{}\n", body.trim_matches(['\r', '\n'])));
        out
    }
}

/// 从同一个时刻算本地分钟和时差，跨天时笔记编号跟着本地日期。
fn local_minute(utc: &str) -> Result<String, String> {
    let c = rusqlite::Connection::open_in_memory().map_err(|e| format!("取不了本地时间：{e}"))?;
    let (local, offset): (String, i64) = c.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M', ?1, 'localtime'), (unixepoch(?1, 'localtime') - unixepoch(?1)) / 60",
        [utc], |row| Ok((row.get(0)?, row.get(1)?)),
    ).map_err(|e| format!("取不了本地时间：{e}"))?;
    let sign = if offset < 0 { '-' } else { '+' };
    let offset = offset.abs();
    Ok(format!("{local}{sign}{:02}:{:02}", offset / 60, offset % 60))
}

struct Write {
    old: Option<PathBuf>,
    target: PathBuf,
    text: String,
}

fn write(data: &Path, studio: &Studio, id: Option<&str>, draft: Draft, client: &str, model: &str) -> Result<Saved, String> {
    let mut warnings = validate(&draft)?;
    let claim = draft.claim.trim();
    let as_of = draft.as_of.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let supersedes = draft.supersedes.as_deref().map(str::trim).filter(|s| !s.is_empty());

    let guard = WRITING.lock().map_err(|_| "笔记暂不能写，请重开 Pith。")?;
    let dir = studio.notes();
    fs::create_dir_all(&dir).map_err(|e| format!("建不了笔记目录：{e}"))?;
    if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return Err("笔记目录请用实际文件夹。".into());
    }
    let notes = scan(&dir)?;
    if let Some(id) = supersedes && !notes.iter().any(|note| note.id.as_deref() == Some(id)) {
        warnings.push(format!("找不到 supersedes 指向的笔记 {id}，请核对编号。"));
    }

    let at = crate::text::now_iso();
    let updated = local_minute(&at)?;
    let (id, created, edits, old, target, action) = if let Some(id) = id {
        let old = notes.iter().find(|note| note.id.as_deref() == Some(id)).ok_or_else(|| format!("找不到笔记 {id}，请核对编号。"))?;
        let text = fs::read_to_string(&old.path).map_err(|e| format!("读不了旧笔记：{e}"))?;
        let fields = yaml(split_head(&text)?.0)?;
        let created = fields["created"].as_str().ok_or("旧笔记缺 created，请补上创建时间。")?;
        let edits = fields["edits"].as_i64().and_then(|n| u64::try_from(n).ok()).ok_or("旧笔记 edits 有误，请填修改次数。")? + 1;
        let target = if fields["claim"].as_str() == Some(claim) { old.path.clone() } else { note_path(&dir, claim, Some(&old.path))? };
        (id.to_string(), created.to_string(), edits, Some(old.path.clone()), target, "update")
    } else {
        let day = updated[..10].replace('-', "");
        let number = notes.iter().filter_map(|note| id_parts(note.id.as_deref()?))
            .filter(|(d, _)| *d == day).map(|(_, n)| n).max().unwrap_or(0) + 1;
        if number > 9999 {
            return Err("今天的笔记编号已用完，请明天再存。".into());
        }
        (format!("n-{day}-{number:04}"), updated.clone(), 1, None, note_path(&dir, claim, None)?, "save")
    };

    let model = model_name(model);
    let mut seen = HashSet::new();
    let sources = crate::chat::calcs::groups(&draft.body).iter().flat_map(|group| group.numbers())
        .filter(|number| seen.insert(number.clone())).collect();
    let header = Header { id: &id, claim, answers: &draft.answers, as_of, confidence: draft.confidence.trim(), sources,
        supersedes, client, model: &model, created: &created, updated: &updated, edits };
    let mut writes = vec![Write { old: old.clone(), target: target.clone(), text: header.render(&draft.body) }];

    if let Some(old) = old.as_ref().filter(|p| **p != target) {
        let old_name = old.file_stem().unwrap_or_default().to_string_lossy();
        let new_name = target.file_stem().unwrap_or_default().to_string_lossy();
        for other in notes.iter().filter(|note| &note.path != old) {
            let mut text = fs::read_to_string(&other.path).map_err(|e| format!("读不了笔记 {}：{e}", other.path.display()))?;
            let body = split_head(&text).map_or(text.as_str(), |(_, body)| body);
            let offset = text.len() - body.len();
            let links: Vec<_> = wiki_links(body).filter(|link| link.target == LinkTarget::File(&old_name)).map(|link| link.target_range).collect();
            if !links.is_empty() {
                for range in links.into_iter().rev() {
                    text.replace_range(offset + range.start..offset + range.end, &new_name);
                }
                writes.push(Write { old: Some(other.path.clone()), target: other.path.clone(), text });
            }
        }
    }

    let path = studio.rel(&target).ok_or("笔记位置不在 Studio。")?;
    let mut entry = LogEntry { id: crate::common::new_uid()?, at, action: action.into(), kind: "note".into(),
        path: path.clone(), note: Some(id.clone()), title: claim.into(), client: client.into(), model, deleted: false, round: None, undoes: None };
    let mut journal = log::open(studio)?;
    let shot = undo::before_write(data, studio, &dir).unwrap_or_else(|e| {
        eprintln!("笔记没拍成快照：{e}");
        None
    });

    let stage = studio.root.join(".pith").join(format!(".notes-{}", entry.id));
    fs::create_dir(&stage).map_err(|e| format!("建不了笔记暂存目录：{e}"))?;
    let mut applied = 0;
    let done = (|| {
        for (i, change) in writes.iter().enumerate() {
            let new = stage.join(format!("new-{i}"));
            fs::write(&new, &change.text)?;
            if let Some(old) = &change.old {
                fs::set_permissions(new, fs::metadata(old)?.permissions())?;
            }
        }
        for (i, change) in writes.iter().enumerate() {
            if let Some(old) = &change.old {
                fs::rename(old, stage.join(format!("old-{i}")))?;
            }
            fs::rename(stage.join(format!("new-{i}")), &change.target)?;
            applied += 1;
        }
        Ok::<(), std::io::Error>(())
    })().map_err(|e| format!("写不了笔记：{e}")).and_then(|()| {
        let planned: HashSet<_> = writes.iter().flat_map(|w| w.old.iter().chain([&w.target]))
            .filter_map(|p| p.file_name()?.to_str()).collect();
        entry.round = shot.and_then(undo::StudioWrite::finish).filter(|r| {
            r.files.len() == planned.len() && r.files.iter().all(|f| planned.contains(f.path.as_str()))
        });
        log::append(&mut journal, &entry)
    });
    if done.is_err() {
        let mut restored = true;
        for (i, change) in writes.iter().enumerate().rev() {
            if i < applied && change.old.as_ref() != Some(&change.target) && let Err(e) = fs::remove_file(&change.target) {
                eprintln!("笔记没恢复到写入前 {}：{e}", change.target.display());
                restored = false;
            }
            let backup = stage.join(format!("old-{i}"));
            if let Some(old) = &change.old && backup.exists() && let Err(e) = fs::rename(&backup, old) {
                eprintln!("笔记没恢复到写入前 {}：{e}", old.display());
                restored = false;
            }
        }
        if !restored {
            return Err(format!("笔记写入失败，部分文件未能恢复，暂存目录：{}", stage.display()));
        }
    }
    if let Err(e) = fs::remove_dir_all(&stage) {
        eprintln!("笔记暂存目录没清掉 {}：{e}", stage.display());
    }
    done?;
    let mut paths = Vec::new();
    for change in &writes {
        if let Some(old) = change.old.as_ref().filter(|p| **p != change.target).and_then(|p| studio.rel(p)) {
            studio_watch::wrote(studio, &old, None);
            paths.push(old);
        }
        if let Some(rel) = studio.rel(&change.target) {
            studio_watch::wrote(studio, &rel, Some(crate::kb::index::sig(&change.text)));
            paths.push(rel);
        }
    }
    let indexed = studio_index::open(data).and_then(|c| {
        studio_index::sync(&c, studio, &paths, false, false)?;
        Ok(c)
    });
    drop(guard);
    let similar = indexed.and_then(|c| {
        let local = LocalModels::detect(studio.llm());
        let vectors = studio_index::fill(&c, studio, &local, Some(&path), false)?;
        studio_index::similar(&c, studio, &path, vectors)
    }).unwrap_or_else(|e| {
        eprintln!("笔记没建好索引：{e}");
        Vec::new()
    });
    Ok(Saved { id, path, warnings, similar })
}

/// 查已经建好索引的笔记，交回相近笔记的编号。
pub fn similar(data: &Path, studio: &Studio, path: &str) -> Result<Vec<String>, String> {
    let c = studio_index::open(data)?;
    studio_index::similar(&c, studio, path, true)
}

#[tauri::command(async)]
pub fn notes_log(state: tauri::State<crate::AppState>, limit: Option<usize>) -> Result<Vec<LogRow>, String> {
    log_list(&state.studio(), limit.unwrap_or(100))
}

#[tauri::command(async)]
pub fn notes_log_undo(state: tauri::State<crate::AppState>, entry: String) -> Result<(), String> {
    log_undo(&state.paths.root, &state.studio(), &entry)
}
