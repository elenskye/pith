use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::params;
use serde_json::{Value, json};
use tauri::Url;

use super::labs::failure as lab_failure;
use super::{Ctx, Failure, Family, Out};
use crate::chat::handbook;
use crate::common::{err, new_uid};
use crate::kb::retrieve;
use crate::lab;
use crate::notes::markdown::{body_length, split_head, yaml};
use crate::notes::{self, Edit, LinkTarget, LogEntry, Write, wiki_links};
use crate::{studio_index, text};

pub(super) fn save_note(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let saved = notes::store_seen(
        &ctx.state.paths.root,
        &studio,
        Edit::Save(args["id"].as_str()),
        args["markdown"].as_str().unwrap(),
        args["rev"].as_str(),
        &ctx.client.name,
        &ctx.model(args),
        &ctx.state.local(),
        ctx.cancel(),
    )?;
    let done = if saved.log_id.is_some() { "已存笔记" } else { "这篇存过，没有变化：笔记" };
    let mut text = format!("{done} {} · `{}`", saved.id, saved.path);
    for warning in &saved.warnings {
        text.push_str(&format!("\n- {warning}"));
    }
    let mut similar = Vec::new();
    if !saved.similar.is_empty() {
        let claims = ctx.state.with_db(|c| {
            let mut stmt = c.prepare(
                "SELECT claim FROM search.studio_files WHERE root = ?1 AND (note = ?2 OR path = ?2) ORDER BY path LIMIT 1",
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
    }.with_log(ctx, saved.log_id))
}

pub(super) fn save_skill(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let name = args["name"].as_str().unwrap();
    if crate::reports::templates::native_skill(name) {
        return Err(Failure::Rejected("原生模板的技能改不了。".into()));
    }
    if !crate::skills::valid_name(name) {
        return Err(Failure::Invalid(
            "技能名限 64 个小写字母、数字或连字符".into(),
        ));
    }
    let (path, log_id) = handbook::save_user_logged(
        &ctx.state.paths.root,
        &ctx.state.studio(),
        name,
        args["body"].as_str().unwrap(),
        &ctx.client.name,
        ctx.api_model().unwrap_or_default(),
        ctx.cancel(),
    )?;
    Ok(Out {
        text: format!("已存技能 `{path}`"),
        data: json!({ "path": path }),
    }.with_log(ctx, log_id))
}

pub(super) fn skills(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    use crate::skills::{SKILL_MAX, parse};
    use crate::skills::valid_name;

    let name = args["name"].as_str();
    let requested = args["file"].as_str();
    if requested.is_some_and(|f| name.is_none() || f.split('/').any(|p| p.is_empty() || p.starts_with('.') || p.contains('\\'))
        || !Path::new(f).extension().is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("txt"))) {
        return Err(Failure::Invalid("请填写技能名及附属文字文件的相对路径。".into()));
    }
    if name.is_some_and(|name| !valid_name(name)) {
        return Err(Failure::Invalid(
            "技能名限 64 个小写字母、数字或连字符".into(),
        ));
    }

    let manual = if ctx.client.family == Family::Pith && name.is_none() {
        crate::skills::manual(ctx.state)
    } else {
        Vec::new()
    };
    let studio = ctx.state.studio();
    if name == Some("pith-ppt") {
        crate::decks::templates::ensure(&studio)?;
    }
    let _guard = notes::writing(&studio)
        .lock()
        .map_err(|_| "Studio 暂不能读，请重开 Pith。".to_string())?;
    let mut skills = Vec::new();
    let mut seen = HashSet::new();
    if let Some((root, _)) = studio_index::current(&studio, "Skills")
        .map_err(err)?
        .filter(|(_, m)| m.is_dir())
    {
        let mut dirs: Vec<_> = fs::read_dir(root).map_err(err)?.filter_map(Result::ok).collect();
        dirs.sort_by_key(|entry| entry.file_name());
        for entry in dirs {
            let folder = entry.file_name();
            let Some(folder) = folder.to_str().filter(|folder| valid_name(folder)) else {
                continue;
            };
            let path = format!("Skills/{folder}/SKILL.md");
            let Ok(Some((file, meta))) = studio_index::current(&studio, &path) else {
                continue;
            };
            if !meta.is_file() || meta.len() > SKILL_MAX {
                continue;
            }
            let mut content = String::new();
            if fs::File::open(&file)
                .and_then(|f| f.take(SKILL_MAX + 1).read_to_string(&mut content))
                .is_err()
                || content.len() as u64 > SKILL_MAX
                || split_head(&content).and_then(|(head, _)| yaml(head)).is_err()
            {
                continue;
            }
            let Some(skill) = parse(&content, folder, None)
                .filter(|skill| valid_name(&skill.name))
            else {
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
                        let rel = entry.path().strip_prefix(&dir).ok()?;
                        if rel.iter().any(|p| p.to_string_lossy().starts_with('.')) { return None; }
                        Some(rel.to_string_lossy().into_owned())
                    })
                    .take(50)
                    .collect::<Vec<_>>();
                if let Some(requested) = requested {
                    if !files.iter().any(|f| f == requested) {
                        return Err(Failure::Missing);
                    }
                    let rel = format!("Skills/{folder}/{requested}");
                    let (file, _) = studio_index::current(&studio, &rel).map_err(err)?
                        .filter(|(_, m)| m.is_file() && m.len() <= SKILL_MAX).ok_or(Failure::Missing)?;
                    let mut content = String::new();
                    fs::File::open(file).and_then(|f| f.take(SKILL_MAX + 1).read_to_string(&mut content)).map_err(err)?;
                    if content.len() as u64 > SKILL_MAX {
                        return Err(Failure::Invalid("文件太长。".into()));
                    }
                    return Ok(Out { text: content.clone(), data: json!({"name":skill.name, "file":requested, "path":rel, "content":content}) });
                }
                let mut text = content.clone();
                for file in &files {
                    text.push_str(&format!("\n- `{file}`"));
                }
                return Ok(Out {
                    text,
                    data: json!({ "name": skill.name, "path": path, "content": content, "files": files }),
                });
            }
            if name.is_none() && !manual.contains(&skill.name) && seen.insert(skill.name.clone()) {
                skills.push((skill, path));
            }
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
    let raw_summary = args["summary"].as_str().unwrap();
    if raw_summary.chars().count() > 8000 {
        return Err(Failure::Rejected("摘要超过硬上限 8000 个字符，请精简。".into()));
    }
    let summary = trim_blank_lines(raw_summary);
    let model = ctx.model(args);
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
        static ISO: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?x)\A
                [0-9]{4}-[0-9]{2}-[0-9]{2}
                (?:T(?:[01][0-9]|2[0-3]):[0-5][0-9]
                    (?::[0-5][0-9](?:\.[0-9]+)?)?
                    (?:Z|[+-][0-9]{2}:[0-5][0-9])?
                )?\z").unwrap()
        });
        let invalid = || Failure::Invalid("started 请填写 ISO 8601 时间".into());
        if !ISO.is_match(started) {
            return Err(invalid());
        }
        let c = rusqlite::Connection::open_in_memory().map_err(err)?;
        let valid: bool = c
            .query_row(
                "SELECT COALESCE(date(substr(?1, 1, 10), '+0 days') = substr(?1, 1, 10), 0)
                        AND julianday(?1) IS NOT NULL",
                [started],
                |r| r.get(0),
            )
            .map_err(err)?;
        if !valid {
            return Err(invalid());
        }
    }
    if link.is_some_and(|link| {
        !(link.starts_with("http://") || link.starts_with("https://"))
            || link.contains(char::is_whitespace)
            || !Url::parse(link).is_ok_and(|url| url.has_host())
    }) {
        return Err(Failure::Invalid(
            "link 须为含主机名的 http 或 https 网址，不能含空白".into(),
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
    let mut on_disk_max = 0;
    let mut existing = None;
    let mut other_family = false;
    let check_link_owner = requested_id.is_some() && link.is_some();
    let mut link_owners = Vec::new();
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
            on_disk_max = on_disk_max.max(number.parse::<u32>().unwrap());
        }
        let same_link = link.is_some() && fields["link"].as_str() == link;
        if check_link_owner && same_link {
            link_owners.push(path.clone());
        }
        if !file.starts_with(&dir) || (ctx.client.family == Family::Pith && fields["saved"].as_str().is_none()) {
            other_family |= requested_id.is_some() && requested_id == id;
            continue;
        }
        if existing.is_some() {
            continue;
        }
        let matches = if let Some(wanted) = requested_id {
            id == Some(wanted)
        } else if link.is_some() {
            same_link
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
            existing = Some((path, file, fields));
            if has_id && !check_link_owner {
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
    if let Some((path, _, _)) = &existing
        && let Some(owner) = link_owners.iter().find(|owner| *owner != path)
    {
        return Err(Failure::Rejected(format!("这个链接已属于对话 `{owner}`。")));
    }
    let old_fields = existing.as_ref().map(|(_, _, fields)| fields);
    let id = if let Some(id) = old_fields.and_then(|fields| fields["id"].as_str()) {
        id.to_string()
    } else {
        let number = notes::next_serial(&studio, "c", &day, on_disk_max)?;
        if number > 9999 {
            return Err(Failure::Rejected(
                "今天的对话编号已用完，请明天再存。".into(),
            ));
        }
        format!("c-{day}-{number:04}")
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
    let old = existing.as_ref().map(|(_, file, _)| file);
    let target = if let Some(old) = old {
        old.clone()
    } else {
        let base = format!("{} {stem}", &updated[..10]);
        let mut number = 1;
        loop {
            let suffix = if number == 1 {
                String::new()
            } else {
                format!(" ({number})")
            };
            let target = dir.join(format!("{base}{suffix}.md"));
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
    // 除了头部的更新时间一字未改的（回话丢了再存一次）不写，快照也没有可撤销的差异。
    let settled = |text: &str| {
        let (head, body) = split_head(text).unwrap_or(("", text));
        (head.split_inclusive('\n').filter(|line| !line.starts_with("updated: ")).collect::<String>(), body.to_string())
    };
    let mut log_id = None;
    if !changed || settled(&String::from_utf8_lossy(&fs::read(&target).map_err(err)?)) != settled(&markdown) {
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
            deleted: false, skill_manual: None,
            round: None,
            undoes: None, merged: None,
            hashes: Default::default(),
        };
        log_id = Some(entry.id.clone());
        ctx.go_on()?;
        notes::commit_files(
            &ctx.state.paths.root,
            &studio,
            &dir,
            &[Write {
                expected: None,
                old: old.cloned(),
                target,
                text: Some(markdown),
            }],
            entry,
            true,
            ctx.cancel(),
        )?;
    }
    Ok(chat_out(&id, &path, false, changed, warnings).with_log(ctx, log_id))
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

/// 激活（3.2.0）：按意思和词从脉里找，带上邻居（`crate::activate`）
pub(super) fn activate(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let q = args["q"].as_str().unwrap().trim();
    if q.is_empty() {
        return Err(Failure::Invalid("请给一个问题或一句话".into()));
    }
    let limit = args["limit"].as_u64().unwrap() as usize;
    let until = std::time::Instant::now() + crate::activate::BUDGET;
    let studio = crate::activate::studio_until(ctx.state, until).ok_or_else(|| Failure::Locked("Pith 的库正忙，等一下再试。".into()))?;
    let today = crate::text::local_day(&crate::text::now_iso());
    let found = crate::activate::activate(ctx.state, &studio, &ctx.state.local(), q, limit, &today, until)?;
    let text = crate::activate::render(&found, crate::activate::Reader::Mcp).unwrap_or_else(|| "脉里没有找到相关的点。".into());
    Ok(Out { text, data: serde_json::to_value(&found).map_err(|e| Failure::Failed(e.to_string()))? })
}

/// 一段原文命中：给模型看的几行、交回的数据（`pith_search` 的「原文」组）
pub(crate) fn source_entry(hit: retrieve::Hit) -> (String, Value, Option<retrieve::Hit>) {
    let p = &hit.passage;
    let title = retrieve::title_line(&hit.source);
    let raw = crate::kb::cite::defang(&p.text);
    let mut snippet: String = raw.chars().take(retrieve::CLIP).collect();
    if snippet.len() < raw.len() {
        snippet.push('…');
    }
    let mut data = json!({ "kind": "source", "target": format!("P{}", p.id), "title": title, "material": p.material_id,
        "locator": retrieve::locator(p), "snippet": snippet, "via": hit.via });
    if let Some(page) = p.pdf_page {
        data["pdf_page"] = page.into();
    }
    if let Some(a) = p.attachment {
        data["pdf"] = crate::pdf::tools::file_id(a).into();
    }
    (retrieve::hit_text(&hit), data, Some(hit))
}

pub(super) fn search(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let q = args["q"].as_str().unwrap().trim();
    let limit = args["limit"].as_u64().unwrap() as usize;
    let kinds = args["kinds"].as_array().unwrap();
    // 空着：列出原文层里有哪些材料（看看有什么再找）
    if q.is_empty() {
        let text = if ctx.map.is_some() {
            "请给要找的笔记关键词。".into()
        } else {
            ctx.state.with_db(|c| retrieve::list_materials(c))?
        };
        // 有的客户端（如 Claude Code）只把结构化数据给模型：清单也放进 `note`
        let data = json!({ "hits": [], "pages": [], "pictures": [], "note": text });
        return Ok(Out { text, data });
    }
    let studio = ctx.state.studio();
    // 原文：按意思和词找、重排（本机服务不在时只按词，`note` 说一声），和原来对话里的找原文是同一套
    let mut source_note = None;
    let mut mode = "keyword";
    let wanted: Vec<&str> = if ctx.map.is_some() { vec!["note"] } else {
        kinds.iter().filter_map(Value::as_str).collect()
    };
    // Studio 各类共用一个词索引，归并到点以后按相关性取。
    let studio_hits = if wanted.iter().all(|k| *k == "source") { Vec::new() } else {
        ctx.state.with_db(|c| studio_index::query_kinds(c, &studio, q, limit, &wanted))?
    };
    let mut studio_entries = studio_hits.into_iter().map(|hit| {
        let target = if hit.kind == "lab" { &hit.key } else { hit.note.as_deref().filter(|id| notes::id_parts(id).is_some()).unwrap_or(&hit.path) };
        (
            format!("- `{target}` · {}\n  {}\n", hit.title, crate::kb::cite::defang(&hit.snippet)),
            json!({ "kind": hit.kind, "key": hit.key, "target": target, "path": hit.path, "tool": hit.tool, "title": hit.title, "snippet": hit.snippet }),
            None,
        )
    }).enumerate().peekable();
    let mut source_entries = if wanted.contains(&"source") {
        let found = retrieve::search(ctx.state, &ctx.state.local(), q, limit)?;
        if found.note.is_some() && let Some(host) = ctx.host { host.backfill(); }
        source_note = found.note.clone();
        mode = found.mode;
        found.hits
    } else { Vec::new() }.into_iter().map(source_entry).enumerate().peekable();

    // 原文和 Studio 的分数尺度不同：两路按名次轮着取，同名次的看查询词在题名、摘要里命中多少。
    let words: Vec<_> = q.split_whitespace().map(crate::search::folded).collect();
    let relevance = |entry: &Value| {
        let title = crate::search::folded(entry["title"].as_str().unwrap_or(""));
        let snippet = crate::search::folded(entry["snippet"].as_str().unwrap_or(""));
        words.iter().map(|w| 2 * usize::from(title.contains(w)) + usize::from(snippet.contains(w))).sum::<usize>()
    };
    let mut entries = Vec::new();
    while entries.len() < limit {
        let next = match (studio_entries.peek(), source_entries.peek()) {
            (Some((a_rank, a)), Some((b_rank, b)))
                if (std::cmp::Reverse(b_rank), relevance(&b.1)) > (std::cmp::Reverse(a_rank), relevance(&a.1)) => source_entries.next(),
            (Some(_), _) => studio_entries.next(),
            (_, Some(_)) => source_entries.next(),
            _ => break,
        };
        entries.push(next.unwrap().1);
    }
    // 取好以后同一类归到一起，类按最靠前的那条排
    let group = |entry: &Value| (entry["kind"].clone(), entry["tool"].clone());
    let mut order = Vec::new();
    for (_, entry, _) in &entries {
        if !order.contains(&group(entry)) { order.push(group(entry)); }
    }
    entries.sort_by_key(|(_, entry, _)| order.iter().position(|g| *g == group(entry)));
    let mut text = String::new();
    let mut hits = Vec::new();
    // 原文命中出自文献库 PDF 的哪几页（附件, 物理页码；对话里给能看图的模型附页图），段落旁边的图
    let mut pages: Vec<(i64, i64)> = Vec::new();
    let mut shown_passages = Vec::new();
    let mut last = None;
    for (line, entry, hit) in entries {
        let kind = entry["kind"].as_str().unwrap_or_default();
        let (label, tool) = match kind {
            "source" => ("原文", "pith_read_source"),
            "note" => ("笔记", "pith_read"),
            "form" => ("待办和问卷", "pith_read"),
            "chat" => ("对话", "pith_read"),
            "skill" => ("技能", "pith_read"),
            "report" => ("报告", "pith_read"),
            "lab" => ("实验", "pith_read"),
            _ => ("演示", if entry["tool"] == "ppt_read" { "ppt_read" } else { "pith_read" }),
        };
        if last != Some((label, tool)) {
            if !text.is_empty() { text.push('\n'); }
            text.push_str(&format!("## {label}（用 {tool}）\n\n"));
            if kind == "source" && let Some(n) = &source_note { text.push_str(&format!("（{n}）\n\n")); }
            last = Some((label, tool));
        }
        text.push_str(&line);
        if let Some(h) = hit {
            text.push('\n');
            if let (Some(a), Some(p)) = (h.passage.attachment, h.passage.pdf_page)
                && !pages.contains(&(a, p))
            {
                pages.push((a, p));
            }
            shown_passages.push(h.passage.id);
        }
        hits.push(entry);
    }
    if !shown_passages.is_empty() {
        text.push_str(retrieve::CITE_HINT.trim_start());
    } else if !hits.is_empty() && let Some(n) = &source_note {
        text.push_str(&format!("\n## 原文\n\n（{n}）\n"));
    }
    if hits.is_empty() {
        text = match &source_note {
            Some(n) => format!("没有找到相关内容。\n（{n}）"),
            None => "没有找到相关内容。".into(),
        };
    }
    let pictures = ctx.state.with_db(|c| crate::kb::images::for_passages(c, &shown_passages))?;
    let mut data = json!({
        "hits": hits,
        "pages": pages.iter().map(|(a, p)| json!([a, p])).collect::<Vec<_>>(),
        "pictures": pictures,
        "mode": mode,
    });
    if let Some(n) = source_note {
        data["note"] = n.into();
    }
    Ok(Out { text, data })
}

fn readable_path(rel: &str) -> bool {
    if studio_index::kind(rel).is_some() {
        return true;
    }
    let Some(("Projects", _)) = rel.split_once('/') else {
        return false;
    };
    let Some(ext) = Path::new(rel).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "md" | "markdown" | "txt" | "json" | "jsonl" | "csv" | "tsv"
            | "yaml" | "yml" | "toml" | "xml" | "html" | "htm" | "tex"
            | "bib" | "log" | "rst" | "org"
    )
}

const READ_MAX_BYTES: u64 = 8 << 20;

pub(super) fn read(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let target = args["target"].as_str().unwrap();
    let studio = ctx.state.studio();
    // 没有这份的先照日志认旧名（要用主库，在写锁外面）；实验在 `lab::net::find` 里认
    let id = notes::id_parts(target).is_some();
    let there = if id { notes::scan(&studio)?.iter().any(|n| n.id.as_deref() == Some(target)) }
        else { studio_index::current(&studio, target).is_ok_and(|f| f.is_some_and(|(_, m)| m.is_file())) };
    let former = if there || !(id || target.contains('/')) || !studio_index::visible(target) || lab::net::folder(target).is_some() { None } else {
        let log = crate::graph::log(&studio);
        ctx.state.with_db(|c| {
            let files = crate::graph::studio_files(c, &studio)?;
            Ok(crate::graph::Names::new(&files).with_log(&log).former(target).map(str::to_string))
        })?
    };
    let _guard = notes::writing(&studio)
        .lock()
        .map_err(|_| "Studio 暂不能读，请重开 Pith。".to_string())?;
    let mut found = None;
    let path = if let Some(path) = former {
        path
    } else if id {
        notes::scan(&studio)?
            .into_iter()
            .find(|note| note.id.as_deref() == Some(target))
            .and_then(|note| studio.rel(&note.path))
            .ok_or(Failure::Missing)?
    } else if let Some(name) = lab::net::asked(target) {
        let name = lab::net::find(&studio, name).map_err(lab_failure)?.ok_or(Failure::Missing)?;
        let path = format!("{}/{name}/spec.json", lab::TREE);
        found = Some(name);
        path
    } else {
        target.to_string()
    };
    if ctx.map.is_some() && studio_index::kind(&path) != Some("note") {
        return Err(Failure::Rejected("导图小窗只读 Notes/ 里的笔记。".into()));
    }
    if studio_index::is_ppt(&path) {
        return Err(Failure::Rejected("用 ppt_read。".into()));
    }
    if path.starts_with("Reports/") && studio_index::visible(&path)
        && let Some((_, ext)) = path.rsplit_once('.')
        && let Some(tool) = [("docx", "word_read"), ("bib", "txt_read"), ("pdf", "pdf_read")].iter().find_map(|(e, tool)| ext.eq_ignore_ascii_case(e).then_some(tool))
    {
        return Err(Failure::Rejected(format!("用 {tool}。")));
    }
    if !studio_index::visible(&path)
        || studio.abs(&path).is_none()
        || !readable_path(&path)
    {
        return Err(Failure::Invalid(
            "请给笔记编号或允许的 Studio 相对路径".into(),
        ));
    }
    let (file, meta) = studio_index::current(&studio, &path)
        .map_err(err)?
        .filter(|(_, m)| m.is_file())
        .ok_or(Failure::Missing)?;
    // 每一页都整份读进来、还占着写锁：大文件（项目里的数据表）改用 txt_read 分段读
    if meta.len() > READ_MAX_BYTES {
        return Err(Failure::Rejected(format!("文件有 {} MB，太大了，用 txt_read 分段读。", meta.len() / (1 << 20))));
    }
    // 实验读回的是文字版，不是 JSON
    let text = match found {
        Some(name) => lab::net::page(&studio, &name).map_err(lab_failure)?,
        None => fs::read_to_string(file).map_err(err)?,
    };
    let rev = matches!(studio_index::kind(&path), Some("note" | "report")).then(|| notes::form::rev(&text));
    let total = text.chars().count();
    let offset = args["offset"].as_u64().unwrap().min(total as u64) as usize;
    let limit = args["limit"].as_u64().unwrap() as usize;
    let content: String = text.chars().skip(offset).take(limit).collect();
    let end = (offset + limit).min(total);
    let next = (end < total).then_some(end);
    let shown = rev.as_ref().map(|rev| format!(" · rev `{rev}`")).unwrap_or_default();
    let mut text = format!("## `{path}`\n\n字符位置 {offset}–{end}（共 {total} 字）{shown}\n\n{content}");
    if let Some(next) = next {
        text.push_str(&format!(
            "\n\n继续用 pith_read，target={target}，offset={next}。"
        ));
    }
    let mut data = json!({ "path": path, "offset": offset, "total": total, "content": content });
    if let Some(next) = next {
        data["next_offset"] = next.into();
    }
    if let Some(rev) = rev {
        data["rev"] = rev.into();
    }
    Ok(Out { text, data })
}

pub(super) fn merge_notes(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let keep = args["keep"].as_str().unwrap();
    let saved = notes::store_seen(
        &ctx.state.paths.root,
        &ctx.state.studio(),
        Edit::Merge {
            keep,
            drop: args["drop"].as_str().unwrap(),
        },
        args["markdown"].as_str().unwrap(),
        None,
        &ctx.client.name,
        &ctx.model(args),
        &ctx.state.local(),
        ctx.cancel(),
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
    }.with_log(ctx, saved.log_id))
}

pub(super) fn supersede(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let new = args["new"].as_str().unwrap();
    let old = args["old"].as_str().unwrap();
    let (path, log_id) = notes::supersede(
        &ctx.state.paths.root,
        &ctx.state.studio(),
        new,
        old,
        &ctx.client.name,
        ctx.api_model(),
        ctx.cancel(),
    )?;
    Ok(Out {
        text: format!("{new} 已标记取代 {old} · `{path}`"),
        data: json!({ "path": path, "new": new, "old": old }),
    }.with_log(ctx, log_id))
}

pub(super) fn unsorted_chats(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let folder = args["family"]
        .as_str()
        .and_then(|slug| Family::ALL.iter().find(|family| family.slug() == slug))
        .map(|family| format!("Chats/{}/", family.folder()));
    let limit = args["limit"].as_u64().unwrap() as usize;
    let _guard = notes::writing(&studio)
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
            let target = target.split_once('#').map_or(target, |(file, _)| file.trim_end());
            linked.insert(target.to_string());
        }
    }

    let mut files = BTreeMap::new();
    studio_index::collect(&studio, "Chats", &mut files).map_err(err)?;
    let mut stems = BTreeMap::new();
    for path in files.keys().map(Path::new) {
        if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
            *stems.entry(stem.to_string()).or_insert(0) += 1;
        }
    }
    let c = rusqlite::Connection::open_in_memory().map_err(err)?;
    let mut date_key = c.prepare("SELECT julianday(?1)").map_err(err)?;
    let mut chats = Vec::new();
    for (path, (file, meta)) in files {
        if folder.as_ref().is_some_and(|folder| !path.starts_with(folder)) {
            continue;
        }
        let stem = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let without_ext = Path::new(&path).with_extension("");
        if linked.contains(&path)
            || without_ext.to_str().is_some_and(|p| linked.contains(p))
            || (stems.get(stem) == Some(&1) && linked.contains(stem))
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
