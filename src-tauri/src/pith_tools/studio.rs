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
use crate::notes::markdown::{split_head, yaml};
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

pub(super) fn save_chat(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let title = args["title"].as_str().unwrap().trim();
    let markdown = args["markdown"].as_str().unwrap();
    let model = args["model"].as_str().unwrap_or_default();
    let clean: String = title
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();
    let stem = text::head_bytes(clean.trim_matches(['.', ' ']), 180).trim_end_matches(['.', ' ']);
    if stem.is_empty() || markdown.trim().is_empty() {
        return Err(Failure::Invalid(
            "标题须有可用的文件名，正文须有文字".into(),
        ));
    }

    let studio = ctx.state.studio();
    let family = ctx.client.family.folder();
    let folder = format!("Chats/{family}");
    let dir = studio.chats(family);
    let _guard = notes::WRITING
        .lock()
        .map_err(|_| "对话暂不能写，请重开 Pith。".to_string())?;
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
    let mut files = BTreeMap::new();
    studio_index::collect(&studio, &folder, &mut files).map_err(err)?;
    for (path, (file, _)) in files {
        let Ok(existing) = fs::read_to_string(file) else {
            continue;
        };
        let (_, body) = split_head(&existing).unwrap_or(("", &existing));
        if body.trim_matches(['\r', '\n']) == markdown.trim_matches(['\r', '\n']) {
            return Ok(Out {
                text: format!("已有相同对话 `{path}`"),
                data: json!({ "path": path, "duplicate": true }),
            });
        }
    }

    let at = text::now_iso();
    let saved = notes::local_minute(&at)?;
    let base = format!("{} {stem}", &saved[..10]);
    let mut number = 1;
    let target = loop {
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
    };
    let path = studio
        .rel(&target)
        .ok_or_else(|| Failure::Failed("对话位置不在 Studio。".into()))?;
    let text = format!(
        "---\ntitle: {}\nclient: {}\nmodel: {}\nsaved: {}\n---\n{markdown}",
        json!(title),
        json!(ctx.client.name),
        json!(model),
        json!(saved)
    );
    let entry = LogEntry {
        id: new_uid()?,
        at,
        action: "save".into(),
        kind: "chat".into(),
        path: path.clone(),
        note: None,
        title: title.into(),
        client: ctx.client.name.clone(),
        model: model.into(),
        deleted: false,
        round: None,
        undoes: None,
    };
    let _ = notes::commit_files(
        &ctx.state.paths.root,
        &studio,
        &dir,
        &[Write {
            old: None,
            target,
            text: Some(text),
        }],
        entry,
        true,
    )?;
    Ok(Out {
        text: format!("已存对话 `{path}`"),
        data: json!({ "path": path, "duplicate": false }),
    })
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
