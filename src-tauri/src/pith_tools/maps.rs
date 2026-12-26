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

/// 小窗只接受这一回从这张画布读出的 rev，画布重排后按实际 id 核对。交回小窗里这张画布现在的样子（小窗外是 None）
fn check_target(ctx: &Ctx<'_>, target: &agent::Target<'_>) -> Result<Option<agent::Sheet>, Failure> {
    let Some(scope) = target.scope else { return Ok(None) };
    let current = agent::read(&ctx.state.studio(), target.name, target.sheet).map_err(read_error)?;
    scope.check_sheet(&current.map, &current.id).map_err(Failure::Rejected)?;
    let revs = scope.revs.lock().unwrap_or_else(|e| e.into_inner());
    if !target.rev.is_some_and(|rev| revs.contains(rev)) {
        return Err(Failure::Invalid("请交回本回从这张画布读到的 rev。".into()));
    }
    drop(revs);
    Ok(Some(current))
}

/// 小窗的联网搜索不存、不编库里的编号：画布上本来没有的 `W..` 编号都不是真的网页段落（撞上库里无关的网页、或成悬空编号），
/// 写图前去掉。`[W3]` 这样写在行里的（转义的 `\[W3]` 不算）
fn w_refs(md: &str) -> std::collections::HashSet<String> {
    ref_spans(md).into_iter().map(|(_, _, r)| r).collect()
}

/// Markdown 里没转义的 `[W..]`：（起点, 终点, 编号）
fn ref_spans(md: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = md[from..].find("[W").map(|i| from + i) {
        from = i + 2;
        let escaped = md[..i].bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1;
        let digits = md[i + 2..].bytes().take_while(u8::is_ascii_digit).count();
        if escaped || digits == 0 || md.as_bytes().get(i + 2 + digits) != Some(&b']') {
            continue;
        }
        out.push((i, i + 3 + digits, md[i + 1..i + 2 + digits].to_string()));
    }
    out
}

/// 去掉 `known` 以外的 `[W..]`（连同前面一个空格），交回去掉以后的和去掉了哪几个
fn strip_new_w(md: &str, known: &std::collections::HashSet<String>) -> (String, Vec<String>) {
    let mut out = String::with_capacity(md.len());
    let mut removed = Vec::new();
    let mut at = 0;
    for (start, end, r) in ref_spans(md) {
        if known.contains(&r) {
            continue;
        }
        let cut = if md[..start].ends_with(' ') { start - 1 } else { start };
        out.push_str(&md[at..cut.max(at)]);
        at = end;
        if !removed.contains(&r) {
            removed.push(r);
        }
    }
    out.push_str(&md[at..]);
    (out, removed)
}

/// 改动单里的编号数组（`refs`）：去掉 `known` 以外的 `W..`
fn strip_new_w_ops(v: &mut Value, known: &std::collections::HashSet<String>, removed: &mut Vec<String>) {
    match v {
        Value::Array(list) if !list.is_empty() && list.iter().all(|x| x.as_str().is_some_and(maps::is_ref)) => {
            list.retain(|x| {
                let r = x.as_str().unwrap_or_default();
                let keep = !r.starts_with('W') || known.contains(r);
                if !keep && !removed.iter().any(|d| d == r) {
                    removed.push(r.to_string());
                }
                keep
            });
        }
        Value::Array(list) => list.iter_mut().for_each(|x| strip_new_w_ops(x, known, removed)),
        Value::Object(map) => map.values_mut().for_each(|x| strip_new_w_ops(x, known, removed)),
        _ => {}
    }
}

/// 交回的话末尾补一句去掉了哪几个
fn dropped_note(removed: &[String]) -> String {
    if removed.is_empty() {
        return String::new();
    }
    let list = removed.iter().map(|r| format!("[{r}]")).collect::<Vec<_>>().join("");
    format!("。去掉了 {list}：小窗搜到的网页不进导图编号，要留出处把网址写进备注")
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
            ctx.cancel(),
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
    let (md, removed) = match check_target(ctx, &target)? {
        Some(current) => strip_new_w(md, &w_refs(&current.markdown)),
        None => (md.to_string(), Vec::new()),
    };
    ctx.go_on()?;
    let (c, attached, log_id) = agent::edit_attaching(data, &studio, target, &md, &keys, who, ctx.cancel()).map_err(wrap)?;
    let text = if log_id.is_none() {
        format!("导图「{name}」第 {n} 张画布没有改动{}", dropped_note(&removed))
    } else {
        let hung = if attached > 0 { format!("，新挂了 {attached} 本原文") } else { String::new() };
        format!(
            "改好了导图「{name}」第 {n} 张画布：新加 {}、改字 {}、挪动 {}、删掉 {}{hung}{}",
            c.added, c.changed, c.moved, c.removed, dropped_note(&removed)
        )
    };
    Ok(Out {
        text,
        data: json!({ "map": name, "sheet": n, "added": c.added, "changed": c.changed, "moved": c.moved, "removed": c.removed, "attached": attached }),
    }.with_log(ctx, log_id))
}

pub(super) fn patch(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let name = maps::clean_name(args["map"].as_str().unwrap()).map_err(Failure::Invalid)?;
    let mut ops = args["ops"].as_array().unwrap().clone();
    let n = sheet(args).unwrap_or(1);
    let target = agent::Target { name: &name, sheet: Some(n), rev: args["rev"].as_str(), scope: ctx.map };
    let mut removed = Vec::new();
    if let Some(current) = check_target(ctx, &target)? {
        let known = w_refs(&current.markdown);
        ops.iter_mut().for_each(|op| strip_new_w_ops(op, &known, &mut removed));
    }
    ctx.go_on()?;
    let log_id = agent::patch(
        &ctx.state.paths.root,
        &ctx.state.studio(),
        target,
        &ops,
        (&ctx.client.name, ctx.api_model().unwrap_or_default()),
        ctx.cancel(),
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
        format!("改好了导图「{name}」第 {n} 张画布（{} 条）{}", ops.len(), dropped_note(&removed))
    } else {
        format!("导图「{name}」第 {n} 张画布没有改动{}", dropped_note(&removed))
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
    // 导图小窗：只在眼前这张画布挂的原文里找（和 pith_read_source 一个口径）；挂原文在画布上做，不列全库
    if let Some(scope) = ctx.map {
        if q.is_empty() {
            return Err(Failure::Rejected("小窗里只在这张画布挂的原文里找，请给 q；挂原文请站主在画布上挂。".into()));
        }
        if let Some(name) = args["map"].as_str() {
            let current = agent::read(&ctx.state.studio(), name, sheet(args)).map_err(read_error)?;
            if current.map != scope.place.map || current.id != scope.place.id {
                return Err(Failure::Rejected("小窗只找眼前这张画布挂的原文。".into()));
            }
        }
    }
    let attached = args["map"].as_str()
        .map(|name| agent::attached(&ctx.state.studio(), name, sheet(args)).map_err(read_error))
        .transpose()?;
    if q.is_empty() {
        return attachable_list(args, attached.as_deref(), ctx);
    }
    let attached = attached.ok_or_else(|| Failure::Invalid("带 q 找段落时，请给导图名 map。".into()))?;
    let found = sources::search(
        ctx.state,
        &ctx.state.local(),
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn only_web_numbers_already_on_the_canvas_are_kept() {
        let known = super::w_refs("- 市场 [W5]\n- 转义 \\[W7]\n");
        assert_eq!(known, ["W5".to_string()].into_iter().collect());
        let (md, removed) = super::strip_new_w("- 市场 [W5] [W1][W2]\n- 分工 [P3] [W1]\n- 转义 \\[W8]\n- [Wx] [W]\n", &known);
        assert_eq!(md, "- 市场 [W5]\n- 分工 [P3]\n- 转义 \\[W8]\n- [Wx] [W]\n");
        assert_eq!(removed, ["W1", "W2"]);
        let mut ops = json!([{ "op": "add", "value": { "title": "W1", "refs": ["P3", "W9", "W5"] } }, { "op": "set", "field": "refs", "value": ["W9"] }]);
        let mut removed = Vec::new();
        super::strip_new_w_ops(&mut ops, &known, &mut removed);
        assert_eq!(ops, json!([{ "op": "add", "value": { "title": "W1", "refs": ["P3", "W5"] } }, { "op": "set", "field": "refs", "value": [] }]));
        assert_eq!(removed, ["W9"]);
    }
}
