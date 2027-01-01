use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::params;
use serde_json::{Value, json};
use tauri::Url;
use unicode_normalization::UnicodeNormalization;
use yaml_rust2::Yaml;

use super::labs::failure as lab_failure;
use super::{Ctx, Failure, Family, Out};
use crate::chat::handbook;
use crate::common::{err, new_uid};
use crate::kb::retrieve;
use crate::lab;
use crate::local::{Svc, embed};
use crate::notes::markdown::{body_length, split_head, yaml};
use crate::notes::{self, Conflict, Edit, LinkTarget, LogEntry, Seen, Write, wiki_links};
use crate::{studio_index, text};

fn rev_text(rev: Option<&str>) -> String {
    rev.map(|rev| format!(" · rev `{rev}`")).unwrap_or_default()
}

pub(super) fn save_note(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let saved = notes::store_seen(
        &ctx.state.paths.root,
        &studio,
        Edit::Save(args["id"].as_str()),
        args["markdown"].as_str().unwrap(),
        Seen::tool(args["rev"].as_str(), None),
        &ctx.client.name,
        &ctx.model(args),
        &ctx.state.local(),
        ctx.cancel(),
    )?;
    let done = if saved.log_id.is_some() { "已存笔记" } else { "这篇存过，没有变化：笔记" };
    let mut text = format!("{done} {} · `{}`{}", saved.id, saved.path, rev_text(saved.rev.as_deref()));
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
    let mut data = json!({ "id": saved.id, "path": saved.path, "warnings": saved.warnings, "similar": similar });
    if let Some(rev) = saved.rev { data["rev"] = rev.into(); }
    if studio_index::kind(&saved.path) == Some("note")
        && let Ok((head, body)) = split_head(args["markdown"].as_str().unwrap())
        && crate::notes::markdown::yaml(head).is_ok_and(|f| crate::notes::form::kind_of(&f).is_none())
        && let Ok(unlinked) = ctx.state.with_db(|c| crate::graph::unlinked(c, body))
        && !unlinked.is_empty()
    {
        text.push_str("\n\n这几份原文在库里，正文里补上编号能直接点开");
        for entry in &unlinked {
            text.push_str(&format!("\n- [{}] {}", entry["handle"].as_str().unwrap(), entry["title"].as_str().unwrap()));
        }
        data["unlinked"] = Value::Array(unlinked);
    }
    Ok(Out { text, data }.with_log(ctx, saved.log_id))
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
    let (path, rev, log_id) = handbook::save_user_logged(
        &ctx.state.paths.root,
        &ctx.state.studio(),
        name,
        args["body"].as_str().unwrap(),
        args["rev"].as_str(),
        &ctx.client.name,
        ctx.api_model().unwrap_or_default(),
        ctx.cancel(),
    )?;
    Ok(Out {
        text: format!("已存技能 `{path}` · rev `{rev}`"),
        data: json!({ "path": path, "rev": rev }),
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
                let rev = notes::form::rev(&content);
                text.push_str(&format!("\n\nrev `{rev}`"));
                return Ok(Out {
                    text,
                    data: json!({ "name": skill.name, "path": path, "content": content, "files": files, "rev": rev }),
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
    // 按编号、没给编号按链接找到的：自己家的优先
    let (mut mine, mut theirs) = (None, None);
    let (mut sealed, mut sealed_link) = (false, None);
    let mut link_owners = Vec::new();
    let mut files = BTreeMap::new();
    studio_index::collect(&studio, "Chats", &mut files).map_err(err)?;
    for (path, (file, _)) in files {
        if Path::new(&path).components().count() < 3 {
            continue;
        }
        let bytes = fs::read(&file).map_err(err)?;
        let exact = std::str::from_utf8(&bytes).is_ok();
        let markdown = String::from_utf8_lossy(&bytes).into_owned();
        let (head, body) = split_head(&markdown).unwrap_or(("", &markdown));
        let fields = yaml(head).unwrap_or(Yaml::Null);
        let id = fields["id"].as_str();
        if let Some((date, number)) = id.and_then(|id| id.strip_prefix("c-")?.split_once('-'))
            && date == day
            && number.len() == 4
            && number.bytes().all(|b| b.is_ascii_digit())
        {
            on_disk_max = on_disk_max.max(number.parse::<u32>().unwrap());
        }
        let same_link = link.is_some() && fields["link"].as_str() == link;
        if same_link {
            link_owners.push(path.clone());
        }
        if sealed_chat(&path, &fields, ctx.client.family) {
            sealed |= requested_id.is_some() && requested_id == id;
            if same_link { sealed_link = Some(path); }
            continue;
        }
        let own = chat_owner(&path) == family;
        let matches = if let Some(wanted) = requested_id {
            id == Some(wanted)
        } else if link.is_some() {
            same_link
        } else {
            if own && let Some(id) = id
                && trim_blank_lines(body) == summary
            {
                if !exact { return Err(garbled(&path)); }
                return Ok(chat_out(id, &path, &notes::form::rev(&markdown), true, false, warnings));
            }
            false
        };
        let found = if own { &mut mine } else { &mut theirs };
        if matches && found.is_none() {
            *found = Some(StoredChat { path, file, fields, markdown, exact });
        }
    }
    if let Some(chat) = mine.as_ref().or(theirs.as_ref()).filter(|chat| !chat.exact) {
        return Err(garbled(&chat.path));
    }
    let existing = match (mine, theirs) {
        (None, Some(chat)) if requested_id.is_none() => {
            let owner = chat_owner(&chat.path);
            let Some(id) = chat.fields["id"].as_str() else {
                return Err(Failure::Rejected(format!("这个链接已属于 {owner} 存的对话 `{}`，那份没有编号，续接不了。要另存就不带 link。", chat.path)));
            };
            let why = format!("这段对话 {owner} 已经存过，没有另存。要续接就带 id {id} 和 rev。");
            return Err(chat.conflict(ctx, &studio, None, why));
        }
        (mine, theirs) => mine.or(theirs),
    };
    if existing.is_none() && requested_id.is_none() && let Some(path) = sealed_link {
        return Err(Failure::Rejected(format!("这个链接已属于 Pith 自己存的对话 `{path}`，别处改不了，没有另存。确实要另存一份就去掉 link。")));
    }
    if requested_id.is_some() && existing.is_none() {
        return Err(if sealed {
            Failure::Rejected("Chats/Pith/ 里的由 Pith 自己存，不能这样改。要另存就去掉 id。".into())
        } else {
            Failure::Missing
        });
    }
    let old_fields = existing.as_ref().map(|chat| &chat.fields);
    let owner = existing.as_ref().map_or(family, |chat| chat_owner(&chat.path)).to_string();
    let foreign = owner != family;
    // 更新时这次没给的沿用旧的；别家那份的开始时间、链接是它那段对话的，留着
    let keep = |given: Option<&str>, key: &str| {
        let old = old_fields.and_then(|fields| fields[key].as_str());
        if foreign { old.or(given) } else { given.or(old) }.map(str::to_string)
    };
    let (given_started, given_link) = (started, link);
    let (started, link) = (keep(started, "started"), keep(link, "link"));
    if given_started.is_some() && started.as_deref() != given_started || given_link.is_some() && link.as_deref() != given_link {
        warnings.push("started、link 照原来的，这次给的没换上。".into());
    }
    if let Some(chat) = existing.as_ref().filter(|_| requested_id.is_some())
        && given_link.is_some()
        && link.as_deref() == given_link
        && chat.fields["link"].as_str() != given_link
        && let Some(owner) = link_owners.iter().find(|owner| **owner != chat.path)
    {
        return Err(Failure::Rejected(format!("这个链接已属于对话 `{owner}`。")));
    }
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
    // 写过这份的各家，最后写的排最后；只有存它的那一家写过就不记
    let mut families: Vec<String> = old_fields.map(|fields| {
        fields["families"].as_vec().into_iter().flatten().filter_map(Yaml::as_str).map(str::to_string).collect()
    }).unwrap_or_default();
    if families.is_empty() {
        families.push(owner.clone());
    }
    let last = families.last().cloned();
    families.retain(|name| name != family);
    families.push(family.to_string());
    // 写出的笔记新旧合在一起
    let mut note_seen = HashSet::new();
    let note_ids: Vec<&str> = old_fields
        .and_then(|fields| fields["notes"].as_vec())
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str())
        .chain(note_ids.iter().copied())
        .filter(|id| note_seen.insert(*id))
        .collect();
    let sources: Vec<_> = crate::kb::cite::cited(summary).iter().map(ToString::to_string).collect();

    let dir = studio.chats(&owner);
    let folder = format!("Chats/{owner}");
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
    let old = existing.as_ref().map(|chat| &chat.file);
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
    if families.len() > 1 {
        field("families", json!(families));
    }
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
    let rev = notes::form::rev(&markdown);
    // 除了头部的更新时间一字未改的（回话丢了再存一次）不写，快照也没有可撤销的差异。
    let without = |text: &str, keys: &[&str]| {
        let (head, body) = split_head(text).unwrap_or(("", text));
        (head.split_inclusive('\n').filter(|line| !keys.iter().any(|key| line.starts_with(key))).collect::<String>(), body.to_string())
    };
    let same = |keys: &[&str]| existing.as_ref().is_some_and(|chat| without(&chat.markdown, keys) == without(&markdown, keys));
    if let Some(chat) = &existing {
        let now = notes::form::rev(&chat.markdown);
        let seen = notes::conflict::given(args["rev"].as_str());
        let own = !foreign && last.as_deref() == Some(family);
        let free = match seen {
            Some(seen) => seen == now,
            None => own && as_saved(&notes::log::entries(&studio)?, &chat.path, &chat.markdown),
        };
        // 没带、对不上的：内容已经一样就是重试，认回；不一样才退回
        if same(&["updated: "]) || !free && same(&["updated: ", "client: ", "model: ", "families: "]) {
            return Ok(chat_out(&id, &path, &now, false, true, warnings));
        }
        if !free {
            let why = match seen {
                Some(_) => format!("{id} 后来又改过，没有写。"),
                None if foreign => format!("{id} 是 {owner} 存的，续接要带 rev，没有写。"),
                None if own => format!("盘上的 {id} 不是 {family} 最后存的那一版（在别处改过，或日志里认不出），要带 rev，没有写。"),
                None => format!("{id} 后来由 {} 接着写过，要带 rev，没有写。", last.unwrap_or_default()),
            };
            return Err(chat.conflict(ctx, &studio, seen, why));
        }
    }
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
    let log_id = Some(entry.id.clone());
    ctx.go_on()?;
    let done = notes::commit_files(
        &ctx.state.paths.root,
        &studio,
        &dir,
        &[Write {
            expected: existing.as_ref().map(|chat| Some(chat.markdown.clone())),
            old: old.cloned(),
            target,
            text: Some(markdown),
        }],
        entry,
        true,
        ctx.cancel(),
    );
    done.map_err(|e| match (e, &existing) {
        (notes::Unwritten::Changed(reason), Some(chat)) => {
            match Conflict::raced(&ctx.state.paths.root, &studio, &dir, &format!("{reason}没有写。"), &[(&id, &chat.file, &chat.markdown)]) {
                Some(conflict) => Failure::Conflict(Box::new(conflict)),
                None => Failure::Rejected(format!("{reason}没有写，照原样再交一次。")),
            }
        }
        (e, _) => Failure::Failed(e.into()),
    })?;
    Ok(chat_out(&id, &path, &rev, false, changed, warnings).with_log(ctx, log_id))
}

/// 认不出原来的字节就比不准版本，也没法保证不盖掉别处刚存的
fn garbled(path: &str) -> Failure {
    Failure::Rejected(format!("`{path}` 不是 UTF-8 编码，没有写。先在编辑器里另存成 UTF-8 再接着存。"))
}

/// 找到的一份对话摘要
struct StoredChat {
    path: String,
    file: PathBuf,
    fields: Yaml,
    markdown: String,
    /// 读出来的就是盘上的字节（不是 UTF-8 的不是）
    exact: bool,
}

impl StoredChat {
    fn conflict(&self, ctx: &Ctx<'_>, studio: &crate::Studio, seen: Option<&str>, why: String) -> Failure {
        let target = self.fields["id"].as_str().unwrap_or(&self.path);
        let folder = studio.chats(chat_owner(&self.path));
        let mut conflict = Conflict::of(&ctx.state.paths.root, studio, &folder, target, &self.file, &self.markdown, seen);
        conflict.why = why;
        Failure::Conflict(Box::new(conflict))
    }
}

/// 盘上这份就是最后一次经 `pith_save_chat` 写下的：字没变过，头部说的谁写的才可信。
/// 日志里没有它（太早的、挪过位置的）、最后一条是撤销的都不算
fn as_saved(log: &[LogEntry], path: &str, text: &str) -> bool {
    let now = Some(Some(crate::kb::index::sig(text)));
    let hash = |e: &LogEntry| e.hashes.get(path).copied();
    // 盯盘晚到、把同一份又记成外面改的，不算后来改过
    log.iter().rev().filter(|e| hash(e).is_some()).find(|e| e.action != "external" || hash(e) != now)
        .is_some_and(|e| e.kind == "chat" && matches!(e.action.as_str(), "save" | "update") && hash(e) == now)
}

/// `Chats/<家>/…` 是哪家存的
fn chat_owner(path: &str) -> &str {
    path.split('/').nth(1).unwrap_or_default()
}

/// `Chats/Pith/` 里的：别家一律不改；Pith 自己也不拿摘要盖掉 App 写的全文（全文没有 `saved`）
fn sealed_chat(path: &str, fields: &Yaml, family: Family) -> bool {
    chat_owner(path) == Family::Pith.folder() && (family != Family::Pith || fields["saved"].as_str().is_none())
}

fn chat_out(id: &str, path: &str, rev: &str, duplicate: bool, updated: bool, warnings: Vec<String>) -> Out {
    let status = match (duplicate, updated) {
        (true, _) => "已有相同对话",
        (_, true) => "已更新对话",
        _ => "已存对话",
    };
    let mut text = format!("{status} {id} · `{path}` · rev `{rev}`");
    for warning in &warnings {
        text.push_str(&format!("\n- {warning}"));
    }
    Out {
        text,
        data: json!({ "id": id, "path": path, "duplicate": duplicate, "updated": updated, "warnings": warnings, "rev": rev }),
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

/// 命中的一份用什么读回来：实验是文件夹，笔记是编号（没有编号是路径），别的是路径
fn target_of(hit: &studio_index::Hit) -> &str {
    if hit.kind == "lab" { &hit.key } else { hit.note.as_deref().filter(|id| notes::id_parts(id).is_some()).unwrap_or(&hit.path) }
}

/// 笔记的问题向量（和激活同一句指示）
const QUERY_TASK: &str = "Given a question, retrieve notes and passages that answer it";
/// 搜索词的向量最多等多久
const NEAR_BUDGET: std::time::Duration = std::time::Duration::from_millis(600);

/// 搜索词的向量和它的标签：只用已经在跑的服务，来不及、出错就没有
fn near(ctx: &Ctx<'_>, q: &str) -> Option<(String, Vec<f32>)> {
    let (local, until) = (ctx.state.local(), std::time::Instant::now() + NEAR_BUDGET);
    let model = local.ready_until(Svc::Embedding, until)?;
    let mut v = embed::embed_within(&local, &model, &[q.to_string()], Some(QUERY_TASK), Some(until)).ok()?;
    Some((model.vec_tag(), v.pop()?))
}

pub(super) fn search(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let q = args["q"].as_str().unwrap().trim();
    let limit = args["limit"].as_u64().unwrap() as usize;
    let kinds = args["kinds"].as_array().unwrap();
    // 空着：列出原文层里有哪些材料（看看有什么再找）
    if q.is_empty() {
        let text = if ctx.notes_only() {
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
    let until = ctx.host.is_none().then(|| std::time::Instant::now() + std::time::Duration::from_secs(5));
    let mut source_note = None;
    let mut mode = "keyword";
    let wanted: Vec<&str> = if ctx.notes_only() { vec!["note"] } else {
        kinds.iter().filter_map(Value::as_str).collect()
    };
    // Studio 各类共用一个词索引，归并到点以后按相关性取；笔记另按意思找（本机服务没起就算了，不等它启动）
    let studio_hits = if wanted.iter().all(|k| *k == "source") { Vec::new() } else {
        let near = wanted.contains(&"note").then(|| near(ctx, q)).flatten();
        if near.is_some() { mode = "semantic"; }
        ctx.state.with_db(|c| studio_index::query_ranked(c, &studio, q, limit, &wanted, near.as_ref().map(|(tag, v)| (tag.as_str(), v.as_slice()))))?
    };
    let mut studio_entries = studio_hits.into_iter().map(|hit| {
        let target = target_of(&hit);
        (
            format!("- `{target}` · {}\n  {}\n", hit.title, crate::kb::cite::defang(&hit.snippet)),
            json!({ "kind": hit.kind, "key": hit.key, "target": target, "path": hit.path, "tool": hit.tool, "title": hit.title, "snippet": hit.snippet }),
            None,
        )
    }).enumerate().peekable();
    let mut source_entries = if wanted.contains(&"source") {
        let found = match until {
            Some(end) => retrieve::search_until(ctx.state, &ctx.state.local(), q, limit, None, Some(end))?,
            None => retrieve::search(ctx.state, &ctx.state.local(), q, limit)?,
        };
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
const READABLE: [&str; 7] = ["Notes", "Chats", "Reports", "Decks", "Skills", "WonderLab", "Projects"];

/// `pith_read` 的 target 认到了什么
struct Asked {
    path: String,
    /// 实验的文件夹名：读回文字版
    lab: Option<String>,
    /// `#` 后面的小标题：从那里读起
    section: Option<String>,
    /// 写的是报告、演示的文件夹：里面还有哪几份
    files: Vec<String>,
}

/// 别处交出去过的写法收成一种：反引号、`[[…|…]]`、`./`、`Studio/`、Studio 的绝对路径
fn bare_target<'a>(studio: &crate::Studio, target: &'a str) -> &'a str {
    let mut t = target.trim().trim_matches(['`', '"', '“', '”']);
    if let Some(inner) = t.strip_prefix("[[").and_then(|t| t.strip_suffix("]]")) {
        t = inner.split('|').next().unwrap_or(inner).trim();
    } else if let Some(inner) = t.strip_prefix('[').and_then(|t| t.strip_suffix(']')).filter(|t| crate::kb::cite::Handle::parse(t).is_some()) {
        t = inner;
    }
    let root = studio.root.to_string_lossy();
    t = t.strip_prefix(&*root).and_then(|rest| rest.strip_prefix('/')).unwrap_or(t);
    t = t.strip_prefix("./").unwrap_or(t);
    let t = t.strip_prefix("Studio/").unwrap_or(t).trim_end_matches('/');
    if t.is_empty() { target } else { t }
}

fn is_file(studio: &crate::Studio, rel: &str) -> bool {
    studio_index::visible(rel) && studio_index::current(studio, rel).is_ok_and(|f| f.is_some_and(|(_, m)| m.is_file()))
}

impl Ctx<'_> {
    fn notes_only(&self) -> bool {
        self.reader || self.map.is_some()
    }
}

fn ambiguous(paths: &[String]) -> Failure {
    Failure::Rejected(format!("有多份，请用完整路径：\n{}", paths.join("\n")))
}

/// 照别的工具交回来的各种写法认到一份文件；都认不出就原样交回，由 `read` 报错
fn asked(ctx: &Ctx<'_>, studio: &crate::Studio, target: &str) -> Result<Asked, Failure> {
    let plain = |path: String| Asked { path, lab: None, section: None, files: Vec::new() };
    if is_file(studio, target) && lab::net::folder(target).is_none() {
        return Ok(plain(target.to_string()));
    }
    let bare = bare_target(studio, target);
    // 文件名里可以有 `#`：带着 `#` 的那份在，就是它
    let (bare, section) = match bare.split_once('#') {
        Some((path, section)) if !path.is_empty() && !is_file(studio, bare) => (path.trim_end().trim_end_matches('/'), Some(section.trim().to_string())),
        _ => (bare, None),
    };
    let found = |path: String, files| Ok(Asked { path, lab: None, section: section.clone(), files });
    if !ctx.notes_only() && let Some(name) = lab::net::asked(bare) {
        let name = lab::net::find(studio, name).map_err(lab_failure)?.ok_or(Failure::Missing)?;
        return Ok(Asked { path: format!("{}/{name}/spec.json", lab::TREE), lab: Some(name), section, files: Vec::new() });
    }
    if notes::id_parts(bare).is_some() {
        let mut paths: Vec<_> = notes::scan(studio)?.iter().filter(|n| n.id.as_deref() == Some(bare)).filter_map(|n| studio.rel(&n.path)).collect();
        if paths.len() > 1 { return Err(ambiguous(&paths)); }
        if let Some(path) = paths.pop() { return found(path, Vec::new()); }
    }
    for path in [bare.to_string(), format!("{bare}.md"), format!("{bare}/SKILL.md"), format!("Skills/{bare}/SKILL.md")] {
        if (!ctx.notes_only() || studio_index::kind(&path) == Some("note")) && readable_path(&path) && is_file(studio, &path) {
            return found(path, Vec::new());
        }
    }
    if !studio_index::visible(bare) {
        return Ok(plain(target.to_string()));
    }
    // 索引里认：文件夹、文件名、对话编号、照日志认旧名。磁盘上的名字两种 Unicode 写法都有
    let log = crate::graph::log(studio);
    let mut choices = Vec::new();
    let hit = ctx.state.with_db(|c| {
        let mut files = crate::graph::studio_files(c, studio)?;
        if ctx.notes_only() { files.retain(|path, _| studio_index::kind(path) == Some("note")); }
        let names = crate::graph::Names::new(&files).with_log(&log);
        let spelled: [String; 3] = [bare.to_string(), bare.nfc().collect(), bare.nfd().collect()];
        if studio_index::chat_id(bare) {
            choices.extend(files.iter().filter(|(p, f)| f.kind == "chat" && f.note.as_deref() == Some(bare) && is_file(studio, p)).map(|(p, _)| p.clone()));
            return Ok(choices.first().map(|path| (path.clone(), Vec::new())));
        }
        for path in spelled.iter().flat_map(|t| names.filenames(t)) {
            if !choices.iter().any(|p| p == path) && is_file(studio, path) { choices.push(path.to_string()); }
        }
        let Some(path) = choices.first().map(String::as_str).or_else(|| spelled.iter().find_map(|t| names.wiki(t))) else {
            let want = crate::search::same_words(bare);
            for (path, f) in &files {
                if !want.is_empty() && crate::search::same_words(f.shown(path)) == want && is_file(studio, path) {
                    choices.push(path.clone());
                }
            }
            return Ok(choices.first().map(|path| (path.clone(), Vec::new())));
        };
        let key = crate::graph::studio_key(&files[path].kind, path);
        let folder = key != path && spelled.iter().any(|t| *t == key || key.rsplit('/').next() == Some(t));
        let inside: Vec<String> = if folder && matches!(files[path].kind.as_str(), "report" | "deck") {
            files.range(format!("{key}/")..).map(|(p, _)| p).take_while(|p| p.starts_with(&format!("{key}/"))).cloned().collect()
        } else {
            Vec::new()
        };
        // 文件夹里先给 Markdown（PPT 要用 ppt_read）
        let first = inside.iter().find(|p| !studio_index::is_ppt(p)).cloned().unwrap_or_else(|| path.to_string());
        Ok(Some((first.clone(), inside.into_iter().filter(|p| *p != first).collect())))
    })?;
    if choices.len() > 1 { return Err(ambiguous(&choices)); }
    match hit {
        Some((path, _)) if lab::net::folder(&path).is_some() => {
            let name = lab::net::folder(&path).unwrap_or_default().to_string();
            Ok(Asked { path, lab: Some(name), section, files: Vec::new() })
        }
        Some((path, _)) if studio_index::kind(&path) == Some("map") => Err(Failure::Rejected(format!("导图用 pith_map_read，map 填「{}」。", crate::maps::name_from_path(&path)))),
        Some((path, files)) => found(path, files),
        None => Ok(plain(bare.to_string())),
    }
}

/// 原文的编号和点（`P123`、`W12`、`source:…`、`item:…`）：也读得回来，读法和 `pith_read_source` 一样
fn read_original(ctx: &Ctx<'_>, target: &str, args: &Value) -> Result<Option<Out>, Failure> {
    use crate::kb::cite::Handle;
    let out = |text: String| page(args, Asked { path: target.into(), section: None, files: Vec::new(), lab: None }, text, None);
    let source = |args: Value| super::library::read_source(&args, ctx).map(|o| {
        let mut shown = out(o.text);
        if let Some(next) = o.data.get("next_passage") { shown.data["next_passage"] = next.clone(); }
        Some(shown)
    });
    let context = json!({ "scope": "context", "around": 2, "translation": false });
    let with = |key: &str, value: Value| {
        let mut args = context.clone();
        args[key] = value;
        args
    };
    match Handle::parse(target) {
        Some(Handle::P(_)) => return source(with("passage", target.into())),
        Some(Handle::W(n)) => {
            let shown = ctx.state.with_db(|c| {
                let Some((_, page)) = crate::web::store::block(c, n)? else { return Ok(None) };
                crate::web::shown(c, page.id, Some(n)).map(Some)
            })?;
            return shown.ok_or(Failure::Missing).map(|s| Some(out(s.text)));
        }
        None => {}
    }
    let Some((kind @ ("source" | "item"), uid)) = target.split_once(':') else { return Ok(None) };
    let (material, item) = ctx.state.with_db(|c| {
        let all = crate::graph::materials(c)?;
        // 并进别的点的快照照它自己的编号也认；读点开时读的那一份
        let node = all.values().find(|m| m.key() == target).or_else(|| all.values().find(|m| m.own_key() == target)).map(|m| m.key());
        let material = node.and_then(|key| all.iter().find(|(id, m)| m.is_reader(**id) && m.key() == key)).map(|(id, _)| *id);
        let item = c.prepare("SELECT id FROM items WHERE uid = ?1 AND deleted_at IS NULL").map_err(err)?
            .query_map([uid], |r| r.get::<_, i64>(0)).map_err(err)?.next().transpose().map_err(err)?;
        Ok((material, item.filter(|_| kind == "item")))
    })?;
    match (material, item) {
        (Some(id), _) => source(with("material", id.into())),
        // 还没有原文的条目给题录
        (None, Some(id)) => super::library::item(&json!({ "id": id }), ctx).map(|o| Some(out(o.text))),
        _ => Err(Failure::Missing),
    }
}

/// 后面跟着带标题的几行，调用日志照它认出来不记
pub(super) const NEAR: &str = "最像的几份，target 照填：";

/// 找不到时最像的几份：题名和能直接填进 target 的写法
fn alike(ctx: &Ctx<'_>, studio: &crate::Studio, target: &str) -> Failure {
    let bare = bare_target(studio, target);
    // 编号写错了照字面找不出像的
    if notes::id_parts(bare).is_some() || studio_index::chat_id(bare) || crate::common::is_uid(bare) {
        return Failure::Missing;
    }
    let only_notes = ctx.notes_only() || bare.starts_with("Notes/");
    let kinds: &[&str] = if only_notes { &["note"] } else { &["note", "form", "chat", "skill", "report", "deck", "lab"] };
    let name = bare.split('#').next().unwrap_or(bare);
    let name = name.split_once('/').map_or(name, |(_, rest)| rest);
    let words = name.trim_end_matches(".md").replace(['/', '-', '_', '.'], " ");
    // 先看名字差不多的（写错一两个字、少了几个字），再按词找
    let want = crate::search::same_words(name.trim_end_matches(".md").rsplit('/').next().unwrap_or(name));
    let near = ctx.state.with_db(|c| {
        let duplicates = studio_index::duplicate_ids(c, studio)?;
        let mut near: Vec<(f64, String, String)> = Vec::new();
        for (path, f) in crate::graph::studio_files(c, studio)?.iter().filter(|(_, f)| kinds.contains(&f.kind.as_str())) {
            let folder = crate::graph::studio_key(&f.kind, path);
            let stem = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md");
            let (score, target) = [(likeness(&want, stem), path), (likeness(&want, f.shown(path)), &folder)].into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
            let target = f.note.as_deref().filter(|id| notes::id_parts(id).is_some() && !duplicates.contains(*id)).unwrap_or(target);
            if score >= 0.5 && !near.iter().any(|x| x.1 == target) {
                near.push((score, target.to_string(), f.shown(path).to_string()));
            }
        }
        near.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut out: Vec<(String, String, bool)> = near.into_iter().map(|(_, target, title)| (target, title, false)).collect();
        for hit in studio_index::query_ranked(c, studio, &words, 3, kinds, None)? {
            if !out.iter().any(|x| x.0 == target_of(&hit) || x.0 == hit.key) {
                out.push((target_of(&hit).to_string(), hit.title.clone(), hit.tool == "ppt_read"));
            }
        }
        out.truncate(3);
        Ok(out)
    }).unwrap_or_default();
    if near.is_empty() {
        return Failure::Missing;
    }
    let lines: String = near.iter().map(|(target, title, ppt)| format!("\n- `{target}` · {}{}", text::short(title, 80), if *ppt { "（用 ppt_read）" } else { "" })).collect();
    Failure::Alike(format!("{NEAR}{lines}\n"))
}

/// 两个名字有多像：相邻两个字的组合重合多少（0 到 1）
fn likeness(a: &str, b: &str) -> f64 {
    let pairs = |s: &str| { let chars: Vec<char> = s.chars().collect(); chars.windows(2).map(|w| (w[0], w[1])).collect::<HashSet<_>>() };
    let (a, b) = (pairs(a), pairs(&crate::search::same_words(b)));
    if a.is_empty() || b.is_empty() { 0.0 } else { 2.0 * a.intersection(&b).count() as f64 / (a.len() + b.len()) as f64 }
}

/// 小标题在第几个字
fn section_at(text: &str, section: &str) -> Option<usize> {
    let want = crate::search::same_words(section);
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.starts_with('#') && !want.is_empty() && crate::search::same_words(line) == want {
            return Some(at);
        }
        at += line.chars().count();
    }
    None
}

pub(super) fn read(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let target = args["target"].as_str().unwrap();
    let studio = ctx.state.studio();
    if !ctx.notes_only() && let Some(out) = read_original(ctx, bare_target(&studio, target), args)? {
        return Ok(out);
    }
    // 认写法要用主库，在写锁外面
    let mut asked = asked(ctx, &studio, target)?;
    let path = asked.path.as_str();
    // 像是份能读的（或只写了名字、文件夹）却没有的算找不到；读不得的位置在下面退回
    let sought = studio_index::visible(path) && (readable_path(path) || !path.contains('/')
        || Path::new(path).extension().is_none() && READABLE.iter().any(|tree| path.starts_with(&format!("{tree}/"))));
    if sought && !is_file(&studio, path) {
        return Err(alike(ctx, &studio, target));
    }
    let _guard = notes::writing(&studio)
        .lock()
        .map_err(|_| "Studio 暂不能读，请重开 Pith。".to_string())?;
    if ctx.notes_only() && studio_index::kind(path) != Some("note") {
        return Err(Failure::Rejected("只读 Notes/ 里的笔记。".into()));
    }
    if studio_index::is_ppt(path) {
        return Err(Failure::Rejected("用 ppt_read。".into()));
    }
    if path.starts_with("Reports/") && studio_index::visible(path)
        && let Some((_, ext)) = path.rsplit_once('.')
        && let Some(tool) = [("docx", "word_read"), ("bib", "txt_read"), ("pdf", "pdf_read")].iter().find_map(|(e, tool)| ext.eq_ignore_ascii_case(e).then_some(tool))
    {
        return Err(Failure::Rejected(format!("用 {tool}。")));
    }
    if !studio_index::visible(path)
        || studio.abs(path).is_none()
        || !readable_path(path)
    {
        return Err(Failure::Invalid(
            "请给笔记编号或允许的 Studio 相对路径".into(),
        ));
    }
    let (file, meta) = studio_index::current(&studio, path)
        .map_err(err)?
        .filter(|(_, m)| m.is_file())
        .ok_or(Failure::Missing)?;
    // 每一页都整份读进来、还占着写锁：大文件（项目里的数据表）改用 txt_read 分段读
    if meta.len() > READ_MAX_BYTES {
        return Err(Failure::Rejected(format!("文件有 {} MB，太大了，用 txt_read 分段读。", meta.len() / (1 << 20))));
    }
    // 实验读回的是文字版，不是 JSON
    let text = match asked.lab.take() {
        Some(name) => lab::net::page(&studio, &name).map_err(lab_failure)?,
        None => fs::read_to_string(file).map_err(err)?,
    };
    let editable = match studio_index::kind(path) {
        Some("note" | "report") => true,
        Some("chat") => !sealed_chat(path, &split_head(&text).ok().and_then(|(head, _)| yaml(head).ok()).unwrap_or(Yaml::Null), ctx.client.family),
        _ => false,
    };
    let rev = editable.then(|| notes::form::rev(&text));
    Ok(page(args, asked, text, rev))
}

fn page(args: &Value, asked: Asked, text: String, rev: Option<String>) -> Out {
    let Asked { path, section, files, .. } = asked;
    let target = args["target"].as_str().unwrap();
    let total = text.chars().count();
    let mut offset = args["offset"].as_u64().unwrap().min(total as u64) as usize;
    if offset == 0 && let Some(at) = section.and_then(|s| section_at(&text, &s)) {
        offset = at;
    }
    let limit = args["limit"].as_u64().unwrap() as usize;
    let content: String = text.chars().skip(offset).take(limit).collect();
    let end = (offset + limit).min(total);
    let next = (end < total).then_some(end);
    let shown = rev_text(rev.as_deref());
    let mut text = format!("## `{path}`\n\n字符位置 {offset}–{end}（共 {total} 字）{shown}\n\n{content}");
    if let Some(next) = next {
        text.push_str(&format!(
            "\n\n继续用 pith_read，target={target}，offset={next}。"
        ));
    }
    if !files.is_empty() {
        text.push_str(&format!("\n\n这个文件夹里还有：{}", files.iter().map(|f| format!("`{f}`")).collect::<Vec<_>>().join("、")));
    }
    let mut data = json!({ "path": path, "offset": offset, "total": total, "content": content });
    if let Some(next) = next {
        data["next_offset"] = next.into();
    }
    if let Some(rev) = rev {
        data["rev"] = rev.into();
    }
    if !files.is_empty() {
        data["files"] = files.into();
    }
    Out { text, data }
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
        Seen::tool(args["keep_rev"].as_str(), args["drop_rev"].as_str()),
        &ctx.client.name,
        &ctx.model(args),
        &ctx.state.local(),
        ctx.cancel(),
    )?;
    let mut text = format!("已合并到 {keep} · `{}`{}", saved.path, rev_text(saved.rev.as_deref()));
    for path in &saved.changed {
        text.push_str(&format!("\n- 已改链接 `{path}`"));
    }
    for warning in &saved.warnings {
        text.push_str(&format!("\n- {warning}"));
    }
    Ok(Out {
        text,
        data: json!({ "id": keep, "path": saved.path, "changed": saved.changed, "warnings": saved.warnings, "rev": saved.rev }),
    }.with_log(ctx, saved.log_id))
}

pub(super) fn supersede(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let new = args["new"].as_str().unwrap();
    let old = args["old"].as_str().unwrap();
    let (path, log_id, rev) = notes::supersede(
        &ctx.state.paths.root,
        &ctx.state.studio(),
        new,
        old,
        Seen::tool(args["rev"].as_str(), None),
        &ctx.client.name,
        ctx.api_model(),
        ctx.cancel(),
    )?;
    Ok(Out {
        text: format!("{new} 已标记取代 {old} · `{path}`{}", rev_text(Some(&rev))),
        data: json!({ "path": path, "new": new, "old": old, "rev": rev }),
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
