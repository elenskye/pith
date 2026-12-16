//! 导图的四个工具（3.2.0 第 8 期）：读、改 Markdown、改动单、在挂的原文里找。

use serde_json::{Value, json};

use super::{Ctx, Failure, Out};
use crate::kb::cite::defang;
use crate::maps::{self, agent, sources};

fn sheet(args: &Value) -> Option<usize> {
    args["sheet"].as_u64().map(|n| n as usize)
}

fn read_error(error: maps::ReadError) -> Failure {
    match error {
        maps::ReadError::Missing => Failure::Missing,
        maps::ReadError::Invalid(e) => Failure::Invalid(e),
        maps::ReadError::Failed(e) => Failure::Failed(e),
    }
}

fn change_error(error: agent::ChangeError) -> Failure {
    match error {
        agent::ChangeError::Read(e) => read_error(e),
        agent::ChangeError::Stale => Failure::Stale,
        agent::ChangeError::Failed(e) => Failure::Failed(e),
    }
}

/// 挂着的原文的书名（key → 书名；不在原文层的用 key）
fn source_titles(ctx: &Ctx<'_>, keys: &[String]) -> Result<Vec<(String, String)>, Failure> {
    Ok(ctx.state.with_db(|c| sources::titles(c, keys))?)
}

pub(super) fn read(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let Some(name) = args["map"].as_str() else {
        let maps = maps::list(&studio)?;
        let text = if maps.is_empty() {
            "Studio 里还没有导图。".to_string()
        } else {
            maps.iter()
                .map(|m| format!("- {} · {} · {}\n", m.name, m.title, m.modified))
                .collect()
        };
        return Ok(Out {
            text,
            data: json!({ "maps": maps }),
        });
    };
    let s = agent::read(&studio, name, sheet(args)).map_err(read_error)?;
    let titles = source_titles(ctx, &s.sources)?;
    if let Some(scope) = ctx.map
        && s.map == scope.place.map && s.id == scope.place.id
    {
        scope.revs.lock().unwrap_or_else(|e| e.into_inner()).insert(s.rev.clone());
    }
    let mut text = format!(
        "rev {}（改已有导图时放进参数 rev）\n导图「{}」第 {}/{} 张画布「{}」\n",
        s.rev,
        s.map,
        s.sheet,
        s.sheets.len(),
        s.sheets[s.sheet - 1]
    );
    if s.sheets.len() > 1 {
        text.push_str(&format!(
            "画布：{}\n",
            s.sheets
                .iter()
                .enumerate()
                .map(|(i, t)| format!("{} {t}", i + 1))
                .collect::<Vec<_>>()
                .join(" · ")
        ));
    }
    if !titles.is_empty() {
        text.push_str("挂着的原文：\n");
        for (i, (_, t)) in titles.iter().enumerate() {
            text.push_str(&format!("{}. {t}\n", i + 1));
        }
    }
    text.push('\n');
    text.push_str(&s.markdown);
    let sources: Vec<Value> = titles
        .iter()
        .map(|(k, t)| json!({ "key": k, "title": t }))
        .collect();
    Ok(Out {
        text,
        data: json!({ "map": s.map, "sheet": s.sheet, "sheets": s.sheets, "sources": sources, "markdown": s.markdown, "rev": s.rev }),
    })
}

/// `sources` 参数（3.4.0 第 6 期）：要挂的原文 key，只收能挂的（文献库条目、`Sources/` 的，和界面「挂原文」同一份）；
/// 有一个不认得就整份不写
fn attachable(args: &Value, ctx: &Ctx<'_>) -> Result<Vec<String>, Failure> {
    let keys = match args.get("sources") {
        None => return Ok(Vec::new()),
        Some(keys) => keys.as_array().ok_or_else(|| Failure::Invalid("sources 请给一组原文 key。".into()))?,
    };
    let keys: Vec<String> = keys.iter().map(|k| {
        k.as_str().map(str::trim).filter(|k| !k.is_empty()).map(str::to_string)
            .ok_or_else(|| Failure::Invalid("sources 的每项都要是非空的原文 key。".into()))
    }).collect::<Result<_, _>>()?;
    if keys.is_empty() {
        return Ok(keys);
    }
    let all = ctx.state.with_db(|c| sources::candidates(c))?;
    let bad: Vec<&str> = keys.iter().filter(|k| !all.iter().any(|c| &c.key == *k)).map(String::as_str).collect();
    if !bad.is_empty() {
        return Err(Failure::Rejected(format!(
            "这几个不是能挂的原文，整份没写：{}。用 pith_map_search 不带 q 列出能挂的原文和它们的 key。",
            bad.join("、")
        )));
    }
    Ok(keys)
}

/// 小窗只接受这一回从这张画布读出的 rev，画布重排后按实际 id 核对。
fn check_target(ctx: &Ctx<'_>, target: &agent::Target<'_>) -> Result<(), Failure> {
    let Some(scope) = target.scope else { return Ok(()) };
    let current = agent::read(&ctx.state.studio(), target.name, target.sheet).map_err(read_error)?;
    scope.check_sheet(&current.map, &current.id).map_err(Failure::Rejected)?;
    let revs = scope.revs.lock().unwrap_or_else(|e| e.into_inner());
    if !target.rev.is_some_and(|rev| revs.contains(rev)) {
        return Err(Failure::Invalid("请交回本回从这张画布读到的 rev。".into()));
    }
    Ok(())
}

pub(super) fn edit(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let data = &ctx.state.paths.root;
    let md = args["markdown"].as_str().unwrap();
    if ctx.map.is_some() && args["sources"].as_array().is_some_and(|keys| !keys.is_empty()) {
        return Err(Failure::Rejected("请在画布上挂原文。".into()));
    }
    let keys = attachable(args, ctx)?;
    let who = (ctx.client.name.as_str(), ctx.api_model().unwrap_or_default());
    let wrap = |e: agent::EditError| match e {
        agent::EditError::Rejected(list) => Failure::Rejected(format!(
            "Markdown 有 {} 处不对，整份没写：\n{}",
            list.len(),
            list.join("\n")
        )),
        agent::EditError::Change(e) => change_error(e),
    };
    if args["create"].as_bool() == Some(true) {
        if ctx.map.is_some() {
            return Err(Failure::Rejected("导图小窗只改眼前这张图的这张画布。".into()));
        }
        let (name, changes, log_id) = agent::create_attaching(
            data,
            &studio,
            args["map"].as_str().unwrap(),
            md,
            args["structure"].as_str(),
            args["palette"].as_str(),
            &keys,
            who,
        )
        .map_err(wrap)?;
        let hung = if keys.is_empty() { String::new() } else { format!("，挂了 {} 本原文", keys.len()) };
        return Ok(Out {
            text: format!("新建了导图「{name}」{hung}"),
            data: json!({ "map": name, "sheet": 1, "added": changes.added, "changed": 0, "moved": 0, "removed": 0, "attached": keys.len() }),
        }.with_log(ctx, Some(log_id)));
    }
    let name = maps::clean_name(args["map"].as_str().unwrap()).map_err(Failure::Invalid)?;
    let n = sheet(args).unwrap_or(1);
    let target = agent::Target {
        name: &name,
        sheet: Some(n),
        rev: args["rev"].as_str(),
        scope: ctx.map,
    };
    check_target(ctx, &target)?;
    let (c, attached, log_id) = agent::edit_attaching(data, &studio, target, md, &keys, who).map_err(wrap)?;
    let text = if log_id.is_none() {
        format!("导图「{name}」第 {n} 张画布没有改动")
    } else {
        let hung = if attached > 0 { format!("，新挂了 {attached} 本原文") } else { String::new() };
        format!(
            "改好了导图「{name}」第 {n} 张画布：新加 {}、改字 {}、挪动 {}、删掉 {}{hung}",
            c.added, c.changed, c.moved, c.removed
        )
    };
    Ok(Out {
        text,
        data: json!({ "map": name, "sheet": n, "added": c.added, "changed": c.changed, "moved": c.moved, "removed": c.removed, "attached": attached }),
    }.with_log(ctx, log_id))
}

pub(super) fn patch(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let name = maps::clean_name(args["map"].as_str().unwrap()).map_err(Failure::Invalid)?;
    let ops = args["ops"].as_array().unwrap();
    let n = sheet(args).unwrap_or(1);
    let target = agent::Target { name: &name, sheet: Some(n), rev: args["rev"].as_str(), scope: ctx.map };
    check_target(ctx, &target)?;
    let log_id = agent::patch(
        &ctx.state.paths.root,
        &ctx.state.studio(),
        target,
        ops,
        (&ctx.client.name, ctx.api_model().unwrap_or_default()),
    )
    .map_err(|e| match e {
        agent::PatchError::Rejected(list) => Failure::Rejected(format!(
            "改动单有 {} 条不行，整单没写：\n{}",
            list.len(),
            list.iter()
                .map(|e| format!("第 {} 条 {}：{}", e.index, e.op, e.reason))
                .collect::<Vec<_>>()
                .join("\n")
        )),
        agent::PatchError::Change(e) => change_error(e),
    })?;
    let written = log_id.is_some();
    let text = if written {
        format!("改好了导图「{name}」第 {n} 张画布（{} 条）", ops.len())
    } else {
        format!("导图「{name}」第 {n} 张画布没有改动")
    };
    Ok(Out {
        text,
        data: json!({ "map": name, "sheet": n, "ops": ops.len(), "written": written }),
    }.with_log(ctx, log_id))
}

/// 不带 q 时列候选，每页 100 本。有导图名时同时标挂载状态。
fn attachable_list(args: &Value, attached: Option<&[String]>, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    const PAGE: usize = 100;
    let title = args["title"].as_str().unwrap_or_default().trim().to_lowercase();
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let all = ctx.state.with_db(|c| sources::candidates(c))?;
    let mut page = all.iter().filter(|c| title.is_empty() || c.title.to_lowercase().contains(&title)).skip(offset);
    let mut text = String::from("能挂的原文（key · 书名）；挂上用 pith_map_edit 的 sources 参数：\n");
    let mut listed = Vec::new();
    for c in page.by_ref().take(PAGE) {
        let on = attached.is_some_and(|keys| keys.contains(&c.key));
        let group = if c.group == "library" { "文献库" } else { "Sources" };
        let mark = if on { "（已挂）" } else { "" };
        text.push_str(&format!("- {} · {}（{group}）{mark}\n", c.key, c.title));
        let mut row = json!({ "key": c.key, "title": c.title, "group": c.group });
        if attached.is_some() {
            row["attached"] = on.into();
        }
        listed.push(row);
    }
    if listed.is_empty() {
        text = "这一页没有能挂的原文。".into();
    }
    let mut data = json!({ "hits": [], "sources": listed });
    if page.next().is_some() {
        let next = offset + PAGE;
        text.push_str(&format!("下一页用 offset={next}。"));
        data["next_offset"] = next.into();
    }
    Ok(Out { text, data })
}

pub(super) fn search(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let q = args["q"].as_str().unwrap_or_default().trim();
    let attached = args["map"].as_str()
        .map(|name| agent::attached(&ctx.state.studio(), name, sheet(args)).map_err(read_error))
        .transpose()?;
    if q.is_empty() {
        return attachable_list(args, attached.as_deref(), ctx);
    }
    let attached = attached.ok_or_else(|| Failure::Invalid("带 q 找段落时，请给导图名 map。".into()))?;
    let found = sources::search(
        ctx.state,
        &ctx.state.local,
        &attached,
        q,
        args["limit"].as_u64().unwrap_or(8) as usize,
    )?;
    let mut text = String::new();
    for h in &found.hits {
        text.push_str(&format!(
            "- [{}] {} · {}\n  {}\n",
            h.passage,
            h.title,
            h.at,
            defang(&h.text)
        ));
    }
    let reason = text
        .is_empty()
        .then(|| found.note.unwrap_or_else(|| "挂着的原文里没找到。".into()));
    if let Some(reason) = &reason {
        text.clone_from(reason);
    }
    let hits: Vec<Value> = found.hits.iter().map(|h| json!({ "passage": h.passage, "source": h.source, "title": h.title, "at": h.at, "text": defang(&h.text) })).collect();
    let mut data = json!({ "hits": hits });
    if let Some(reason) = reason {
        data["reason"] = reason.into();
    }
    Ok(Out { text, data })
}
