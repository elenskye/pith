//! 读回站主改过的报告：调引擎 `word_readback`，按留底段号对回章节 Markdown，并记下读回指纹。

use std::fmt::Write;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use engine_core::call::{Ctx, Files, LocalHost, ToolError};
use engine_word::Cancel;
use serde_json::{Value, json};

use crate::Studio;

use super::record::{self, ChapterRange};
use super::{Rejected, newest, report_folder};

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

pub(crate) fn run(
    studio: &Studio, folder: &str, args: &ReadbackArgs, cancel: &Cancel,
) -> Result<ReadbackOut, Rejected> {
    let (name, dir) = report_folder(studio, folder)?;
    if args.version == Some(0) {
        return Err(Rejected::Invalid);
    }
    let mut record = record::load(&dir)?;
    let (version, filename, user_path) = match args.version {
        Some(v) => match record::find_version_file(&dir, name, v)
            .map_err(|_| Rejected::Failed("读不了报告文件夹。".into()))?
        {
            Some((filename, path)) => (v, filename, path),
            None => return Err(Rejected::Refused(format!("找不到 v{v} 的 Word 文件。"))),
        },
        None => match newest(&dir, name)
            .map_err(|_| Rejected::Failed("读不了报告文件夹。".into()))?
        {
            Some((v, path)) => {
                let filename = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| Rejected::Failed("读不了报告文件名。".into()))?
                    .to_string();
                (v, filename, path)
            }
            None => return Err(Rejected::Refused("这份报告还没排过版，没法读回。".into())),
        },
    };

    let recorded_file = record
        .as_ref()
        .and_then(|r| r.get(version))
        .map(|entry| entry.file.as_str());
    let pristine_path = recorded_file
        .map(|f| record::pristine_path(&dir, f))
        .filter(|p| p.symlink_metadata().is_ok_and(|m| m.is_file()))
        .unwrap_or_else(|| record::pristine_path(&dir, &filename));
    match fs::symlink_metadata(&pristine_path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(Rejected::Failed("原样副本须为实际文件。".into())),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Err(Rejected::Refused("这一版没有留底，没法读回。".into()));
        }
        Err(_) => return Err(Rejected::Failed("读不了原样副本。".into())),
    }

    let pristine_bytes = fs::read(&pristine_path)
        .map_err(|_| Rejected::Failed("读不了原样副本。".into()))?;
    let user_bytes = fs::read(&user_path)
        .map_err(|_| Rejected::Failed(format!("读不了 v{version} 的 Word 文件。")))?;

    let original_key = pristine_path.to_string_lossy().into_owned();
    let file_key = user_path.to_string_lossy().into_owned();
    let mut tool_args = json!({
        "original": original_key,
        "file": file_key,
    });
    if let Some(limit) = args.limit {
        tool_args["limit"] = json!(limit);
    }
    if let Some(after) = &args.after {
        tool_args["after"] = after.clone();
    }

    let host = LocalHost::default();
    let base_ctx = host.ctx(cancel);
    let mem = MemFiles {
        original_key,
        original_bytes: pristine_bytes,
        file_key,
        file_bytes: user_bytes.clone(),
    };
    let ctx = Ctx {
        files: &mem,
        ..base_ctx
    };

    let mut out = engine_word::tools::call("word_readback", &tool_args, &ctx).map_err(|e| {
        match e.kind.as_str() {
            "bad_args" | "invalid_args" => Rejected::Invalid,
            "not_docx" | "damaged" | "locked" | "strict_ooxml" => {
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

    let ranges: Vec<ChapterRange> = record
        .as_ref()
        .and_then(|r| r.get(version))
        .map(|entry| entry.chapter_ranges.clone())
        .unwrap_or_default();

    let mut chapter_lines: Vec<(String, String)> = Vec::new();
    if let Some(items) = out.data["text"].as_array_mut() {
        for item in items {
            if is_main_container(&item["container"])
                && let Some(old_para) = item["old_para"].as_u64().map(|n| n as usize)
                && let Some(chapter) = chapter_of(&ranges, old_para)
            {
                item["chapter"] = json!(chapter);
                let label = item["label"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("第 {old_para} 段"));
                chapter_lines.push((label, chapter.to_string()));
            }
        }
    }
    if let Some(items) = out.data["format"].as_array_mut() {
        for item in items {
            let label = item["label"].as_str().unwrap_or_default();
            if is_main_label(label)
                && let Some(old_para) = item["old_para"].as_u64().map(|n| n as usize)
                && let Some(chapter) = chapter_of(&ranges, old_para)
            {
                item["chapter"] = json!(chapter);
            }
        }
    }

    // 动手前核对的延续：原样另存更新 sha256，有改动把站主稿内容指纹记为 read_back。
    if let Some(rec) = record.as_mut()
        && let Some(entry) = rec.get_mut(version)
    {
        let same = out.data["same_content"].as_bool().unwrap_or(false);
        let user_sha = record::sha256_hex(&user_bytes);
        let mut dirty = false;
        if same {
            if entry.sha256 != user_sha {
                entry.sha256 = user_sha;
                dirty = true;
            }
        } else if let Some(fp) = out.data["fingerprint"]["file"].as_str()
            && entry.read_back.as_deref() != Some(fp)
        {
            entry.read_back = Some(fp.to_string());
            dirty = true;
        }
        if dirty {
            record::save_record(&dir, rec)?;
        }
    }

    let mut text = format!("【v{version} · {filename}】\n{}", out.text);
    if !chapter_lines.is_empty() {
        text.push_str("\n\n文字改动对应章节：");
        for (label, chapter) in chapter_lines {
            let _ = write!(text, "\n- {label} → {chapter}");
        }
    }

    Ok(ReadbackOut { text, data: out.data })
}
