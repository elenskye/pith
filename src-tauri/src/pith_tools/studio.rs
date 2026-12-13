use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use rusqlite::params;
use serde_json::{Value, json};

use super::{Ctx, Failure, Family, Out};
use crate::chat::handbook;
use crate::common::{err, new_uid};
use crate::kb::retrieve;
use crate::notes::markdown::{body_length, model_name, split_head, yaml};
use crate::notes::{self, Edit, LinkTarget, LogEntry, Write, wiki_links};
use crate::{studio_index, text};

pub(super) fn save_note(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let saved = notes::store(
        &ctx.state.paths.root,
        &studio,
        Edit::Save(args["id"].as_str()),
        args["markdown"].as_str().unwrap(),
        &ctx.client.name,
        args["model"].as_str().unwrap(),
        &ctx.state.local,
    )?;
    let mut text = format!("已存笔记 {} · `{}`", saved.id, saved.path);
    for warning in &saved.warnings {
        text.push_str(&format!("\n- {warning}"));
    }
    let mut similar = Vec::new();
    if !saved.similar.is_empty() {
        let claims = ctx.state.with_db(|c| {
            let mut stmt = c.prepare(
                "SELECT claim FROM search.studio_files WHERE root = ?1 AND note = ?2 ORDER BY path LIMIT 1",
            ).map_err(err)?;
            Ok(saved.similar.iter().map(|id| {
                stmt.query_row(params![studio.root.to_string_lossy(), id], |r| r.get::<_, String>(0)).unwrap_or_default()
            }).collect::<Vec<_>>())
        }).unwrap_or_else(|_| vec![String::new(); saved.similar.len()]);
        text.push_str("\n\n已有相似笔记：");
        for (id, claim) in saved.similar.iter().zip(claims) {
            text.push_str(&format!("\n- {id} · {claim}"));
            similar.push(json!({ "id": id, "claim": claim }));
        }
        text.push_str("\n\n合并用 pith_merge_notes，推翻旧的写 supersedes，不相干就照存。");
    }
    Ok(Out {
        text,
        data: json!({
            "id": saved.id, "path": saved.path, "warnings": saved.warnings, "similar": similar,
        }),
    })
}

pub(super) fn save_skill(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let name = args["name"].as_str().unwrap();
    if name.contains(':') {
        return Err(Failure::Rejected("自带的技能改不了，请复制一份。".into()));
    }
    if !crate::project::skills::valid_name(name) {
        return Err(Failure::Invalid(
            "技能名限 64 个小写字母、数字或连字符".into(),
        ));
    }
    let path = handbook::save_user_logged(
        &ctx.state.paths.root,
        &ctx.state.studio(),
        name,
        args["body"].as_str().unwrap(),
        &ctx.client.name,
    )?;
    Ok(Out {
        text: format!("已存技能 `{path}`"),
        data: json!({ "path": path }),
    })
}

pub(super) fn skills(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let name = args["name"].as_str();
    if name.is_some_and(|name| !crate::project::skills::valid_name(name)) {
        return Err(Failure::Invalid(
            "技能名限 64 个小写字母、数字或连字符".into(),
        ));
    }

    let studio = ctx.state.studio();
    let _guard = notes::WRITING
        .lock()
        .map_err(|_| "Studio 暂不能读，请重开 Pith。".to_string())?;
    let mut skills = Vec::new();
    if let Some((root, _)) = studio_index::current(&studio, "Skills")
        .map_err(err)?
        .filter(|(_, m)| m.is_dir())
    {
        let mut dirs = fs::read_dir(root)
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        dirs.sort_by_key(|entry| entry.file_name());
        for entry in dirs {
            let folder = entry.file_name();
            let Some(folder) = folder.to_str().filter(|folder| !folder.starts_with('.')) else {
                continue;
            };
            if !entry.file_type().map_err(err)?.is_dir() {
                continue;
            }
            let path = format!("Skills/{folder}/SKILL.md");
            let Some((file, _)) = studio_index::current(&studio, &path)
                .map_err(err)?
                .filter(|(_, m)| m.is_file())
            else {
                continue;
            };
            let content = fs::read_to_string(&file).map_err(err)?;
            let Some(skill) = crate::plugins::parse(&content, folder, "user", None) else {
                continue;
            };
            if name == Some(skill.name.as_str()) {
                let dir = entry.path();
                let files = ignore::WalkBuilder::new(&dir)
                    .standard_filters(false)
                    .follow_links(false)
                    .sort_by_file_name(|a, b| a.cmp(b))
                    .build()
                    .filter_map(|entry| {
                        let entry = entry.ok()?;
                        if !entry.file_type()?.is_file() || entry.path() == file {
                            return None;
                        }
                        Some(
                            entry
                                .path()
                                .strip_prefix(&dir)
                                .ok()?
                                .to_string_lossy()
                                .into_owned(),
                        )
                    })
                    .take(50)
                    .collect::<Vec<_>>();
                let mut text = content.clone();
                for file in &files {
                    text.push_str(&format!("\n- `{file}`"));
                }
                return Ok(Out {
                    text,
                    data: json!({ "name": skill.name, "path": path, "content": content, "files": files }),
                });
            }
            skills.push((skill, path));
        }
    }
    if name.is_some() {
        return Err(Failure::Missing);
    }
    skills.sort_by(|(a, _), (b, _)| a.name.cmp(&b.name));
    let mut text = String::new();
    let data: Vec<_> = skills.into_iter().map(|(skill, path)| {
        text.push_str(&format!("- {} · {}：{}\n", skill.name, skill.title, skill.description));
        json!({ "name": skill.name, "title": skill.title, "description": skill.description, "path": path })
    }).collect();
    if data.is_empty() {
        text.push_str("Studio 里还没有技能。");
    } else {
        text.push_str("\n读全文用 pith_skills，name=<名字>");
    }
    Ok(Out {
        text,
        data: json!({ "skills": data }),
    })
}

fn trim_blank_lines(text: &str) -> &str {
    let start = text.len() - text.trim_start().len();
    let end = text.trim_end().len();
    if start >= end {
        return "";
    }
    let first = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let last = text[end..].find('\n').map_or(text.len(), |i| end + i);
    text[first..last].trim_end_matches('\r')
}

pub(super) fn save_chat(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let title = args["title"].as_str().unwrap().trim();
    let summary = trim_blank_lines(args["summary"].as_str().unwrap());
    let model = model_name(args["model"].as_str().unwrap());
    let started = args["started"].as_str();
    let link = args["link"].as_str();
    let requested_id = args["id"].as_str();
    let note_ids: Vec<_> = args["notes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|id| id.as_str().unwrap())
        .collect();
    let clean: String = title
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();
    let stem = text::head_bytes(clean.trim_matches(['.', ' ']), 180).trim_end_matches(['.', ' ']);
    if stem.is_empty() || summary.is_empty() {
        return Err(Failure::Invalid(
            "标题须有可用的文件名，摘要须有文字".into(),
        ));
    }
    if let Some(started) = started {
        let c = rusqlite::Connection::open_in_memory().map_err(err)?;
        let time: Option<f64> = c
            .query_row("SELECT julianday(?1)", [started], |r| r.get(0))
            .map_err(err)?;
        if time.is_none() {
            return Err(Failure::Invalid("started 请填写 ISO 8601 时间".into()));
        }
    }
    if link.is_some_and(|link| {
        !(link.starts_with("http://") || link.starts_with("https://"))
            || link.contains(char::is_whitespace)
    }) {
        return Err(Failure::Invalid(
            "link 须以 http:// 或 https:// 开头，不能含空白".into(),
        ));
    }
    for id in &note_ids {
        if notes::id_parts(id).is_none() {
            return Err(Failure::Invalid(format!(
                "笔记编号 {id} 请写成 n-YYYYMMDD-NNNN"
            )));
        }
    }
    let (len, unit) = body_length(summary);
    let limit = if unit == "字" { 1500 } else { 1000 };
    if len > 2 * limit {
        return Err(Failure::Rejected(format!(
            "摘要超过硬上限 {} {unit}，请精简。",
            2 * limit
        )));
    }
    let mut warnings = Vec::new();
    if len > limit {
        warnings.push(format!(
            "摘要超过建议长度 {} {unit}，建议精简。",
            len - limit
        ));
    }

    if ctx.client.family == Family::Pith {
        return Err(Failure::Rejected("Pith 自己的对话由 Pith 保存。".into()));
    }

    let studio = ctx.state.studio();
    let family = ctx.client.family.folder();
    let folder = format!("Chats/{family}");
    let dir = studio.chats(family);
    let _guard = notes::WriteGuard::take(&studio)?;
    if !note_ids.is_empty() {
        let notes = notes::scan(&studio)?;
        let mut missing = HashSet::new();
        for id in &note_ids {
            if !notes.iter().any(|note| note.id.as_deref() == Some(id)) && missing.insert(id) {
                warnings.push(format!("找不到笔记 {id}，请核对编号。"));
            }
        }
    }

    let at = text::now_iso();
    let updated = notes::local_minute(&at)?;
    let day = updated[..10].replace('-', "");
    let mut max_number = 0;
    let mut existing = None;
    let mut other_family = false;
    let mut files = BTreeMap::new();
    studio_index::collect(&studio, "Chats", &mut files).map_err(err)?;
    for (path, (file, _)) in files {
        if Path::new(&path).components().count() < 3 {
            continue;
        }
        let bytes = fs::read(&file).map_err(err)?;
        let markdown = String::from_utf8_lossy(&bytes);
        let (head, body) = split_head(&markdown).unwrap_or(("", &markdown));
        let fields = yaml(head).unwrap_or(yaml_rust2::Yaml::Null);
        let id = fields["id"].as_str();
        if let Some((date, number)) = id.and_then(|id| id.strip_prefix("c-")?.split_once('-'))
            && date == day
            && number.len() == 4
            && number.bytes().all(|b| b.is_ascii_digit())
        {
            max_number = max_number.max(number.parse::<u32>().unwrap());
        }
        if !file.starts_with(&dir) {
            other_family |= requested_id.is_some() && requested_id == id;
            continue;
        }
        if existing.is_some() {
            continue;
        }
        let matches = if let Some(wanted) = requested_id {
            id == Some(wanted)
        } else if let Some(link) = link {
            fields["link"].as_str() == Some(link)
        } else {
            if let Some(id) = id
                && trim_blank_lines(body) == summary
            {
                return Ok(chat_out(id, &path, true, false, warnings));
            }
            false
        };
        if matches {
            let has_id = id.is_some();
            existing = Some((file, fields));
            if has_id {
                break;
            }
        }
    }
    if requested_id.is_some() && existing.is_none() {
        return Err(if other_family {
            Failure::Rejected("这份对话不是这一家存的，请另存。".into())
        } else {
            Failure::Missing
        });
    }
    let old_fields = existing.as_ref().map(|(_, fields)| fields);
    let id = if let Some(id) = old_fields.and_then(|fields| fields["id"].as_str()) {
        id.to_string()
    } else {
        if max_number >= 9999 {
            return Err(Failure::Rejected(
                "今天的对话编号已用完，请明天再存。".into(),
            ));
        }
        format!("c-{day}-{:04}", max_number + 1)
    };
    let saved = old_fields
        .and_then(|fields| fields["saved"].as_str())
        .unwrap_or(&updated);
    // 更新时这次没给的沿用旧的；写出的笔记新旧合在一起。
    let started = started.or_else(|| old_fields.and_then(|fields| fields["started"].as_str()));
    let link = link.or_else(|| old_fields.and_then(|fields| fields["link"].as_str()));
    let mut note_seen = HashSet::new();
    let note_ids: Vec<&str> = old_fields
        .and_then(|fields| fields["notes"].as_vec())
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str())
        .chain(note_ids.iter().copied())
        .filter(|id| note_seen.insert(*id))
        .collect();
    let mut seen = HashSet::new();
    let sources: Vec<_> = crate::chat::calcs::groups(summary)
        .iter()
        .flat_map(|group| group.numbers())
        .filter(|number| seen.insert(number.clone()))
        .collect();

    for (rel, abs) in [
        ("Chats", studio.root.join("Chats")),
        (folder.as_str(), dir.clone()),
    ] {
        match fs::symlink_metadata(&abs) {
            Ok(m) if m.is_dir() => {}
            Err(e) if e.kind() == ErrorKind::NotFound => fs::create_dir(&abs).map_err(err)?,
            _ => return Err(Failure::Failed(format!("对话目录 {rel} 不是实际文件夹。"))),
        }
    }
    let old = existing.as_ref().map(|(file, _)| file);
    let target = if let Some(old) = old
        && old_fields.and_then(|fields| fields["title"].as_str()) == Some(title)
    {
        old.clone()
    } else {
        let date = saved
            .get(..10)
            .filter(|date| {
                date.bytes().enumerate().all(|(i, b)| {
                    if matches!(i, 4 | 7) {
                        b == b'-'
                    } else {
                        b.is_ascii_digit()
                    }
                })
            })
            .ok_or_else(|| "旧对话的 saved 缺少可用的日期。".to_string())?;
        let base = format!("{date} {stem}");
        let parent = old.and_then(|file| file.parent()).unwrap_or(&dir);
        let mut number = 1;
        loop {
            let suffix = if number == 1 {
                String::new()
            } else {
                format!(" ({number})")
            };
            let target = parent.join(format!("{base}{suffix}.md"));
            if old == Some(&target) {
                break target;
            }
            match fs::symlink_metadata(&target) {
                Ok(_) => number += 1,
                Err(e) if e.kind() == ErrorKind::NotFound => break target,
                Err(e) => return Err(err(e).into()),
            }
        }
    };
    let path = studio
        .rel(&target)
        .ok_or_else(|| Failure::Failed("对话位置不在 Studio。".into()))?;
    let mut markdown = String::from("---\n");
    let mut field = |key, value| markdown.push_str(&format!("{key}: {value}\n"));
    field("id", json!(id));
    field("title", json!(title));
    field("client", json!(ctx.client.name));
    field("model", json!(model));
    if let Some(started) = started {
        field("started", json!(started));
    }
    field("saved", json!(saved));
    field("updated", json!(updated));
    field("sources", json!(sources));
    field("notes", json!(note_ids));
    if let Some(link) = link {
        field("link", json!(link));
    }
    markdown.push_str(&format!("---\n\n{summary}\n"));

    let changed = old.is_some();
    // 同一分钟重试可能一字未改，快照没有可撤销的差异。
    if old != Some(&target) || fs::read(&target).map_err(err)? != markdown.as_bytes() {
        let entry = LogEntry {
            id: new_uid()?,
            at,
            action: if changed { "update" } else { "save" }.into(),
            kind: "chat".into(),
            path: path.clone(),
            note: None,
            title: title.into(),
            client: ctx.client.name.clone(),
            model,
            deleted: false,
            round: None,
            undoes: None,
            hashes: Default::default(),
        };
        let _ = notes::commit_files(
            &ctx.state.paths.root,
            &studio,
            &dir,
            &[Write {
                old: old.cloned(),
                target,
                text: Some(markdown),
            }],
            entry,
            true,
        )?;
    }
    Ok(chat_out(&id, &path, false, changed, warnings))
}

fn chat_out(id: &str, path: &str, duplicate: bool, updated: bool, warnings: Vec<String>) -> Out {
    let status = match (duplicate, updated) {
        (true, _) => "已有相同对话",
        (_, true) => "已更新对话",
        _ => "已存对话",
    };
    let mut text = format!("{status} {id} · `{path}`");
    for warning in &warnings {
        text.push_str(&format!("\n- {warning}"));
    }
    Out {
        text,
        data: json!({ "id": id, "path": path, "duplicate": duplicate, "updated": updated, "warnings": warnings }),
    }
}

pub(super) fn search(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let q = args["q"].as_str().unwrap().trim();
    if q.is_empty() {
        return Err(Failure::Invalid("请给搜索词".into()));
    }
    let limit = args["limit"].as_u64().unwrap() as usize;
    let kinds = args["kinds"].as_array().unwrap();
    let studio = ctx.state.studio();
    let mut groups = Vec::new();
    for (kind, label) in [
        ("note", "笔记"),
        ("chat", "对话"),
        ("skill", "技能"),
        ("source", "原文"),
    ] {
        if !kinds.iter().any(|value| value == kind) {
            continue;
        }
        let entries = if kind == "source" {
            let found = retrieve::search(ctx.state, &ctx.state.local, q, &[], limit)?;
            found.hits.into_iter().map(|hit| {
                let p = hit.passage;
                let target = format!("P{}", p.id);
                let title = retrieve::title_line(&hit.source);
                let locator = retrieve::locator(&p);
                let physical = retrieve::physical_page(&p, Some(&hit.source));
                let raw = crate::kb::cite::defang(&p.text);
                let mut snippet: String = raw.chars().take(retrieve::CLIP).collect();
                if snippet.len() < raw.len() {
                    snippet.push('…');
                }
                let mut data = json!({ "kind": kind, "target": target, "title": title, "material": p.material_id,
                    "locator": locator, "snippet": snippet, "via": hit.via });
                if let Some(page) = p.pdf_page {
                    data["pdf_page"] = page.into();
                }
                (
                    format!("- [P{}] {title} · {locator}{physical}\n  {snippet}\n", p.id),
                    data,
                )
            }).collect::<Vec<_>>()
        } else {
            ctx.state.with_db(|c| studio_index::query_kind(c, &studio, q, limit, Some(kind)))?
                .into_iter().map(|hit| {
                    let target = hit.note.as_deref().filter(|id| notes::id_parts(id).is_some()).unwrap_or(&hit.path);
                    (
                        format!("- `{target}` · {}\n  {}\n", hit.title, hit.snippet),
                        json!({ "kind": kind, "target": target, "path": hit.path, "title": hit.title, "snippet": hit.snippet }),
                    )
                }).collect()
        };
        groups.push((
            label,
            if kind == "source" {
                "pith_read_source"
            } else {
                "pith_read"
            },
            entries,
        ));
    }

    // 各类先各取一条，再按各自的相关顺序补满。
    let mut counts = vec![0; groups.len()];
    let mut left = limit;
    for rank in 0..limit {
        for ((_, _, entries), count) in groups.iter().zip(&mut counts) {
            if left > 0 && rank < entries.len() {
                *count += 1;
                left -= 1;
            }
        }
    }
    let mut text = String::new();
    let mut hits = Vec::new();
    for ((label, tool, entries), count) in groups.into_iter().zip(counts) {
        if count == 0 {
            continue;
        }
        text.push_str(&format!("## {label}（用 {tool}）\n\n"));
        for (line, entry) in entries.into_iter().take(count) {
            text.push_str(&line);
            hits.push(entry);
        }
        text.push('\n');
    }
    if hits.is_empty() {
        text = "没有找到相关内容。".into();
    }
    Ok(Out {
        text,
        data: json!({ "hits": hits }),
    })
}

pub(super) fn read(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let target = args["target"].as_str().unwrap();
    let studio = ctx.state.studio();
    let _guard = notes::WRITING
        .lock()
        .map_err(|_| "Studio 暂不能读，请重开 Pith。".to_string())?;
    let path = if notes::id_parts(target).is_some() {
        notes::scan(&studio)?
            .into_iter()
            .find(|note| note.id.as_deref() == Some(target))
            .and_then(|note| studio.rel(&note.path))
            .ok_or(Failure::Missing)?
    } else {
        target.to_string()
    };
    if !studio_index::visible(&path)
        || studio.abs(&path).is_none()
        || studio_index::kind(&path).is_none()
    {
        return Err(Failure::Invalid(
            "请给笔记编号或允许的 Studio 相对路径".into(),
        ));
    }
    let (file, _) = studio_index::current(&studio, &path)
        .map_err(err)?
        .filter(|(_, m)| m.is_file())
        .ok_or(Failure::Missing)?;
    let text = fs::read_to_string(file).map_err(err)?;
    let total = text.chars().count();
    let offset = args["offset"].as_u64().unwrap().min(total as u64) as usize;
    let limit = args["limit"].as_u64().unwrap() as usize;
    let content: String = text.chars().skip(offset).take(limit).collect();
    let end = (offset + limit).min(total);
    let next = (end < total).then_some(end);
    let mut text = format!("## `{path}`\n\n字符位置 {offset}–{end}（共 {total} 字）\n\n{content}");
    if let Some(next) = next {
        text.push_str(&format!(
            "\n\n继续用 pith_read，target={target}，offset={next}。"
        ));
    }
    let mut data = json!({ "path": path, "offset": offset, "total": total, "content": content });
    if let Some(next) = next {
        data["next_offset"] = next.into();
    }
    Ok(Out { text, data })
}

pub(super) fn merge_notes(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let keep = args["keep"].as_str().unwrap();
    let saved = notes::store(
        &ctx.state.paths.root,
        &ctx.state.studio(),
        Edit::Merge {
            keep,
            drop: args["drop"].as_str().unwrap(),
        },
        args["markdown"].as_str().unwrap(),
        &ctx.client.name,
        args["model"].as_str().unwrap(),
        &ctx.state.local,
    )?;
    let mut text = format!("已合并到 {keep} · `{}`", saved.path);
    for path in &saved.changed {
        text.push_str(&format!("\n- 已改链接 `{path}`"));
    }
    for warning in &saved.warnings {
        text.push_str(&format!("\n- {warning}"));
    }
    Ok(Out {
        text,
        data: json!({ "id": keep, "path": saved.path, "changed": saved.changed, "warnings": saved.warnings }),
    })
}

pub(super) fn supersede(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let new = args["new"].as_str().unwrap();
    let old = args["old"].as_str().unwrap();
    let path = notes::supersede(
        &ctx.state.paths.root,
        &ctx.state.studio(),
        new,
        old,
        &ctx.client.name,
    )?;
    Ok(Out {
        text: format!("{new} 已标记取代 {old} · `{path}`"),
        data: json!({ "path": path, "new": new, "old": old }),
    })
}

pub(super) fn unsorted_chats(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let folder = args["family"]
        .as_str()
        .and_then(|slug| Family::ALL.iter().find(|family| family.slug() == slug))
        .map_or_else(
            || "Chats".to_string(),
            |family| format!("Chats/{}", family.folder()),
        );
    let limit = args["limit"].as_u64().unwrap() as usize;
    let _guard = notes::WRITING
        .lock()
        .map_err(|_| "Studio 暂不能读，请重开 Pith。".to_string())?;
    let mut linked = HashSet::new();
    let mut files = BTreeMap::new();
    studio_index::collect(&studio, "Notes", &mut files).map_err(err)?;
    for (file, _) in files.into_values() {
        let text = fs::read_to_string(file).map_err(err)?;
        let (_, body) = split_head(&text).unwrap_or(("", &text));
        for link in wiki_links(body) {
            let LinkTarget::File(target) = link.target else {
                continue;
            };
            linked.insert(target.to_string());
            if let Some((file, _)) = target.split_once('#') {
                linked.insert(file.to_string());
            }
        }
    }

    let mut files = BTreeMap::new();
    studio_index::collect(&studio, &folder, &mut files).map_err(err)?;
    let c = rusqlite::Connection::open_in_memory().map_err(err)?;
    let mut date_key = c.prepare("SELECT julianday(?1)").map_err(err)?;
    let mut chats = Vec::new();
    for (path, (file, meta)) in files {
        let stem = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let without_ext = Path::new(&path).with_extension("");
        if linked.contains(&path)
            || linked.contains(stem)
            || without_ext.to_str().is_some_and(|p| linked.contains(p))
        {
            continue;
        }
        let markdown = fs::read_to_string(file.as_path()).map_err(err)?;
        let (head, _) = split_head(&markdown).unwrap_or(("", &markdown));
        let fields = yaml(head).unwrap_or(yaml_rust2::Yaml::Null);
        let title = fields["title"].as_str().unwrap_or(stem);
        let modified = text::iso_of(meta.modified().map_err(err)?);
        let mut dates = [
            fields["started"].as_str(),
            fields["date"].as_str(),
            fields["saved"].as_str(),
            Some(&modified),
        ]
        .into_iter()
        .flatten();
        let (date, key) = loop {
            let date = dates.next().expect("修改时间可转换");
            let key = date_key
                .query_row([date], |r| r.get::<_, Option<f64>>(0))
                .map_err(err)?;
            if let Some(key) = key {
                break (date, key);
            }
        };
        let size = markdown.chars().count();
        let line = format!("- {date} · {title} · {size} 字 · `{path}`\n");
        chats.push((
            key,
            path.clone(),
            line,
            json!({ "path": path, "title": title, "date": date, "size": size }),
        ));
    }
    chats.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut text = String::from("## 未整理的旧对话\n\n");
    let mut data = Vec::new();
    for (_, _, line, chat) in chats.into_iter().take(limit) {
        text.push_str(&line);
        data.push(chat);
    }
    if data.is_empty() {
        text.push_str("没有未整理的对话。");
    }
    Ok(Out {
        text,
        data: json!({ "chats": data }),
    })
}
