//! 读回站主改过的报告：调引擎 `word_readback`，按留底段号对回章节 Markdown，并记下读回指纹。

use std::collections::HashMap;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;

use engine_core::call::{Ctx, Files, LocalHost, ToolError};
use engine_word::{Cancel, Document, read::{Container, ReadOptions}, readback::Cursor};
use serde_json::{Value, json};

use crate::Studio;

use super::data::DataScope;
use super::record::{self, ChapterRange};
use super::{Names, Rejected, report_folder, select_version, word_state};

#[derive(Debug, Default)]
pub(crate) struct ReadbackArgs {
    pub(crate) version: Option<u64>,
    pub(crate) limit: Option<usize>,
    pub(crate) after: Option<Value>,
}

#[derive(Debug)]
pub(crate) struct ReadbackOut {
    pub(crate) text: String,
    pub(crate) data: Value,
}

struct MemFiles {
    original_key: String,
    original_bytes: Vec<u8>,
    file_key: String,
    file_bytes: Vec<u8>,
}

impl Files for MemFiles {
    fn read(&self, path: &str) -> Result<Vec<u8>, ToolError> {
        if path == self.original_key {
            Ok(self.original_bytes.clone())
        } else if path == self.file_key {
            Ok(self.file_bytes.clone())
        } else {
            Err(ToolError {
                kind: "not_found".into(),
                message: format!("找不到文件：{path}"),
                hint: String::new(),
                retry: false,
                usage: None,
                extra_usage: Vec::new(),
            })
        }
    }

    fn local_path(&self, path: &str) -> Option<PathBuf> {
        if path == self.original_key || path == self.file_key {
            Some(PathBuf::from(path))
        } else {
            None
        }
    }
}

fn chapter_of(ranges: &[ChapterRange], old_para: usize) -> Option<&str> {
    ranges
        .iter()
        .find(|r| r.start <= old_para && old_para <= r.end)
        .map(|r| r.file.as_str())
}

fn is_main_container(container: &Value) -> bool {
    matches!(container["in"].as_str(), Some("body" | "table"))
}

fn is_main_label(label: &str) -> bool {
    label.starts_with("表 ")
        || (label.starts_with("第 ") && !label.contains("页眉") && !label.contains("页脚"))
}

// 只用两版各出现一次、前后顺序一致的原文段当锚点。
fn paragraph_anchors(original: &[u8], user: &[u8]) -> Result<Vec<(usize, usize)>, Rejected> {
    let read = |bytes: &[u8]| Document::open(bytes).and_then(|doc| doc.read(&ReadOptions::ALL))
        .map_err(|e| Rejected::Failed(format!("找不到新增段落的相邻段：{e}")));
    let original = read(original)?;
    let user = read(user)?;
    let index = |reading: engine_word::read::Reading| {
        let mut index = HashMap::new();
        for p in reading.paras {
            if matches!(p.container, Container::Body | Container::Table { .. }) && !p.plain.trim().is_empty() {
                index.entry(p.plain).and_modify(|number| *number = None).or_insert(Some(p.para));
            }
        }
        index
    };
    let old = index(original);
    let mut pairs: Vec<_> = index(user).into_iter()
        .filter_map(|(text, new)| Some((new?, old.get(&text).copied().flatten()?)))
        .collect();
    pairs.sort_unstable();
    // 移动过的文字不能给插入位置当锚点。
    let mut max = 0;
    let mut prefix = Vec::with_capacity(pairs.len());
    for &(_, old) in &pairs {
        prefix.push(max);
        max = max.max(old);
    }
    let mut min = usize::MAX;
    let mut reliable: Vec<_> = pairs.into_iter().zip(prefix).rev().filter_map(|(pair, before)| {
        let keep = before < pair.1 && pair.1 < min;
        min = min.min(pair.1);
        keep.then_some(pair)
    }).collect();
    reliable.reverse();
    Ok(reliable)
}

#[cfg(test)]
pub(crate) fn run(studio: &Studio, folder: &str, args: &ReadbackArgs, cancel: &Cancel) -> Result<ReadbackOut, Rejected> {
    read(studio, &DataScope::studio_only(studio), folder, args, cancel, || !cancel.is_cancelled())
}

pub(crate) fn read(
    studio: &Studio, scope: &DataScope, folder: &str, args: &ReadbackArgs, cancel: &Cancel, deliver: impl FnOnce() -> bool,
) -> Result<ReadbackOut, Rejected> {
    report_folder(studio, folder, false)?;
    let _guard = super::ReportGuard::take(studio)?;
    let (name, dir) = report_folder(studio, folder, false)?;
    if args.version == Some(0) {
        return Err(Rejected::Invalid);
    }
    let mut record = record::load(&dir)?.unwrap_or_default();
    let (version, user_path) = select_version(&dir, Names { name, record: &record }, args.version)?.ok_or_else(|| {
        Rejected::Refused(args.version.map_or_else(
            || "这份报告还没排过版，没法读回。".into(),
            |v| format!("找不到 v{v} 的 Word 文件。"),
        ))
    })?;
    let filename = user_path.file_name().and_then(|s| s.to_str()).ok_or(Rejected::Invalid)?;
    let (entry, pristine_bytes, against) = match record::origin(&dir, name, version, filename, &record, cancel)? {
        Some(record::Origin { entry, pristine: Some(pristine), lower }) => (entry, pristine, lower),
        Some(_) => return Err(Rejected::Refused(format!(
            "v{version} 的留底不在了，没法读回：站主在 Word 里改过的，照着写进 Markdown，再请站主把这份 Word 挪走或改名。",
        ))),
        None => return Err(Rejected::Refused("这一版没有留底，没法读回。".into())),
    };
    record.upsert(entry);
    let user_bytes = fs::read(&user_path)
        .map_err(|_| Rejected::Failed(format!("读不了 v{version} 的 Word 文件。")))?;
    let original_sha = zotero_import::util::sha256_hex(&pristine_bytes);
    let user_sha = zotero_import::util::sha256_hex(&user_bytes);
    let entry = record.get_mut(version).unwrap();
    let mut next = Vec::new();
    let mut tool_args = json!({ "original": "原样副本.docx", "file": filename });
    if let Some(limit) = args.limit {
        tool_args["limit"] = json!(limit);
    }
    if let Some(after) = &args.after {
        let cursor: Cursor = serde_json::from_value(after.clone()).map_err(|_| Rejected::Invalid)?;
        let reading = entry.reading.as_ref().filter(|reading|
            reading.original_sha == original_sha && reading.user_sha == user_sha
        ).ok_or_else(|| Rejected::Refused("稿件或续取位置已变，请从头读回。".into()))?;
        if !reading.next.contains(&cursor) {
            return Err(Rejected::Refused("请用 data.next 里的续取位置。".into()));
        }
        next.extend(reading.next.iter().copied().filter(|pending| *pending != cursor));
        tool_args["after"] = after.clone();
    }

    let host = LocalHost::default();
    let base_ctx = host.ctx(cancel);
    let mem = MemFiles {
        original_key: "原样副本.docx".into(),
        original_bytes: pristine_bytes,
        file_key: filename.into(),
        file_bytes: user_bytes,
    };
    let ctx = Ctx {
        files: &mem,
        ..base_ctx
    };

    let mut out = engine_word::tools::call("word_readback", &tool_args, &ctx).map_err(|e| {
        match e.kind.as_str() {
            "bad_args" | "invalid_args" => Rejected::Invalid,
            "not_docx" | "damaged" | "locked" => {
                let msg = if e.hint.is_empty() {
                    e.message
                } else {
                    format!("{} {}", e.message, e.hint)
                };
                Rejected::Refused(msg)
            }
            _ => Rejected::Failed(e.message),
        }
    })?;

    out.data["version"] = json!(version);
    out.data["file"] = json!(format!("Reports/{name}/{filename}"));
    if let Some(lower) = against {
        out.data["compared_with"] = json!(lower);
    }

    let ranges = &entry.chapter_ranges;
    let has_ranges = !ranges.is_empty();
    // 第一章前面的标题段、封面里填的值来自大纲 YAML
    let first = ranges.iter().map(|r| r.start).min();
    let values = match first {
        Some(_) => dir.canonicalize().map(|root| super::layout::outline_values(&root)).unwrap_or_default(),
        None => Vec::new(),
    };
    let from_outline = |item: &Value, old_para: usize| {
        first.is_some_and(|start| old_para < start)
            && item["before"].as_str().is_some_and(|text| values.iter().any(|v| text.contains(v.as_str())))
    };
    let mut chapter_lines: Vec<(String, String)> = Vec::new();
    if let Some(items) = out.data["text"].as_array_mut() {
        let anchors = if !ranges.is_empty() && items.iter().any(|item|
            is_main_container(&item["container"]) && item["kind"] == "added"
        ) {
            paragraph_anchors(&mem.original_bytes, &mem.file_bytes)?
        } else {
            Vec::new()
        };
        for item in items {
            if !is_main_container(&item["container"]) {
                continue;
            }
            let chapter = if let Some(old_para) = item["old_para"].as_u64().map(|n| n as usize) {
                chapter_of(ranges, old_para)
                    .or_else(|| from_outline(item, old_para).then_some(super::layout::OUTLINE))
            } else if let Some(para) = item["para"].as_u64().filter(|_| !ranges.is_empty()) {
                let idx = anchors.partition_point(|&(new, _)| new < para as usize);
                let before = idx.checked_sub(1).and_then(|i| chapter_of(ranges, anchors[i].1));
                let after = anchors.get(idx).and_then(|&(_, old)| chapter_of(ranges, old));
                if before.is_some() && before == after {
                    before
                } else {
                    item["chapter_note"] = json!("新增段落的章节不明确。");
                    chapter_lines.push((item["label"].as_str().unwrap_or("新增段落").into(), "章节不明确".into()));
                    None
                }
            } else {
                None
            };
            if let Some(chapter) = chapter {
                item["chapter"] = json!(chapter);
                let label = item["label"].as_str().unwrap_or("正文段落").to_string();
                chapter_lines.push((label, chapter.to_string()));
            }
        }
    }
    if let Some(items) = out.data["format"].as_array_mut() {
        for item in items {
            let label = item["label"].as_str().unwrap_or_default();
            if is_main_label(label)
                && let Some(old_para) = item["old_para"].as_u64().map(|n| n as usize)
                && let Some(chapter) = chapter_of(ranges, old_para)
            {
                item["chapter"] = json!(chapter);
            }
        }
    }

    let following: Vec<Cursor> = serde_json::from_value(out.data["next"].clone())
        .map_err(|_| Rejected::Failed("读回的 data.next 格式有误。".into()))?;
    next.extend(following);
    out.data["next"] = json!(next);
    out.data["truncated"] = json!(!next.is_empty());
    if next.is_empty() {
        entry.reading = None;
        if out.data["same_content"] == true {
            entry.same_as = Some(user_sha.clone());
            entry.sha256 = user_sha;
        } else {
            entry.read_back = Some(user_sha);
        }
    } else {
        entry.reading = Some(record::Reading { original_sha, user_sha, next });
    }

    let mut text = match against {
        Some(lower) => format!("【v{version} · {filename}】（这一版不是 Pith 排的，跟 v{lower} 的留底比）\n{}", out.text),
        None => format!("【v{version} · {filename}】\n{}", out.text),
    };
    if !has_ranges {
        text.push_str("\n\n这一版没有章节段号记录，仍可读回 Word 改动。");
    }
    if !chapter_lines.is_empty() {
        text.push_str("\n\n文字改动对应章节：");
        for (label, chapter) in chapter_lines {
            let _ = write!(text, "\n- {label} → {chapter}");
        }
    }
    let word = word_state::compare(studio, scope, name, &dir);
    text = format!("{}\n{text}", word.read_back(version));
    out.data["word"] = json!(word);
    if !crate::harness::clear::fits(&text) {
        return Err(Rejected::Refused(crate::decks::readback::TOO_LONG.into()));
    }
    if !deliver() {
        return Err(Rejected::Failed("已取消。".into()));
    }
    record::save_record(&dir, &record)?;

    Ok(ReadbackOut { text, data: out.data })
}
