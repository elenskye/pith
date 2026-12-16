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
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let all = ctx.state.with_db(|c| sources::candidates(c))?;
    Ok(keys
        .iter()
        .map(|k| {
            (
                k.clone(),
                all.iter()
                    .find(|c| &c.key == k)
                    .map_or_else(|| k.clone(), |c| c.title.clone()),
            )
        })
        .collect())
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

pub(super) fn edit(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let data = &ctx.state.paths.root;
    let md = args["markdown"].as_str().unwrap();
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
        let (name, changes, log_id) = agent::create(
            data,
            &studio,
            args["map"].as_str().unwrap(),
            md,
            args["structure"].as_str(),
            args["palette"].as_str(),
            who,
        )
        .map_err(wrap)?;
        return Ok(Out {
            text: format!("新建了导图「{name}」"),
            data: json!({ "map": name, "sheet": 1, "added": changes.added, "changed": 0, "moved": 0, "removed": 0 }),
        }.with_log(ctx, Some(log_id)));
    }
    let name = maps::clean_name(args["map"].as_str().unwrap()).map_err(Failure::Invalid)?;
    let n = sheet(args).unwrap_or(1);
    let target = agent::Target {
        name: &name,
        sheet: Some(n),
        rev: args["rev"].as_str(),
    };
    let (c, log_id) = agent::edit(data, &studio, target, md, who).map_err(wrap)?;
    let text = if log_id.is_none() {
        format!("导图「{name}」第 {n} 张画布没有改动")
    } else {
        format!(
            "改好了导图「{name}」第 {n} 张画布：新加 {}、改字 {}、挪动 {}、删掉 {}",
            c.added, c.changed, c.moved, c.removed
        )
    };
    Ok(Out {
        text,
        data: json!({ "map": name, "sheet": n, "added": c.added, "changed": c.changed, "moved": c.moved, "removed": c.removed }),
    }.with_log(ctx, log_id))
}

pub(super) fn patch(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let name = maps::clean_name(args["map"].as_str().unwrap()).map_err(Failure::Invalid)?;
    let ops = args["ops"].as_array().unwrap();
    let n = sheet(args).unwrap_or(1);
    let log_id = agent::patch(
        &ctx.state.paths.root,
        &ctx.state.studio(),
        agent::Target {
            name: &name,
            sheet: Some(n),
            rev: args["rev"].as_str(),
        },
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

pub(super) fn search(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let name = maps::clean_name(args["map"].as_str().unwrap()).map_err(Failure::Invalid)?;
    let q = args["q"].as_str().unwrap().trim();
    if q.is_empty() {
        return Err(Failure::Invalid("请给要找的".into()));
    }
    let attached = agent::attached(&ctx.state.studio(), &name, sheet(args)).map_err(read_error)?;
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
