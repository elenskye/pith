//! 小实验的两个工具（3.6.0）：读、写。格式和检查都在 `crate::lab`。

use serde_json::{Value, json};

use super::{Ctx, Failure, Out};
use crate::kb::cite::{self, Handle};
use crate::lab::{self, Draft, LabError, Refused};

fn refused(error: Refused) -> Failure {
    match error {
        Refused::Busy => Failure::Locked("别的实验还在检查，等一会再交。".into()),
        Refused::Outdated => Failure::Locked("Pith 更新过，这个连接还是旧的：重开客户端再交。".into()),
        Refused::Stopped => Failure::Rejected("停了。".into()),
        Refused::Failed(e) => Failure::Failed(e),
    }
}

pub(super) fn failure(error: LabError) -> Failure {
    match error {
        LabError::Missing => Failure::Missing,
        LabError::Invalid(e) => Failure::Invalid(e),
        LabError::Taken(name) => Failure::Rejected(format!("已经有实验「{name}」：要改它，先用 pith_lab_read 读出 rev 再交；要新建，换个名字。")),
        LabError::Stale => Failure::Stale,
        LabError::NotPassed { tries, report } => Failure::LabProblems { tries, problems: report.problems },
        LabError::Check(e) => refused(e),
        LabError::Failed(e) => Failure::Failed(e),
    }
}

fn lines(title: &str, list: impl IntoIterator<Item = String>) -> String {
    let list: String = list.into_iter().map(|s| format!("\n- {s}")).collect();
    if list.is_empty() { String::new() } else { format!("\n{title}：{list}") }
}

pub(super) fn read(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let Some(name) = args["name"].as_str() else {
        let labs = lab::list(&studio).map_err(failure)?;
        let text = if labs.is_empty() {
            "Studio 里还没有实验。".to_string()
        } else {
            labs.iter().map(|l| format!("- {} · {} · {}\n", l.name, l.title, l.kind)).collect()
        };
        return Ok(Out { text, data: json!({ "labs": labs }) });
    };
    let opened = lab::read(&ctx.state.paths.root, &studio, name, ctx.cancel()).map_err(failure)?;
    let mut data = json!({ "name": opened.name, "rev": opened.rev, "spec": opened.spec, "canvas": opened.canvas });
    let checked = match opened.report {
        Ok(report) => {
            let passed = report.problems.is_empty();
            data["check"] = if passed { "passed" } else { "failed" }.into();
            data["passed"] = passed.into();
            data["problems"] = json!(report.problems);
            data["notices"] = json!(report.notices);
            let state = if passed { "检查：过了" } else { "检查：没过" };
            let said = report.problems.iter().map(|p| {
                let line = if p.line > 0 { format!(":{}", p.line) } else { String::new() };
                format!("{}{line}：{}", p.file, p.message)
            });
            format!("{state}{}{}", lines("问题", said), lines("留意", report.notices))
        }
        // 没查成不挡着读
        Err(Refused::Stopped) => return Err(refused(Refused::Stopped)),
        Err(e) => {
            let why = match refused(e) {
                Failure::Locked(s) | Failure::Rejected(s) => s,
                Failure::Failed(s) => {
                    eprintln!("实验没查成：{s}");
                    "检查器没跑起来。".into()
                }
                _ => String::new(),
            };
            data["check"] = "unchecked".into();
            data["reason"] = why.as_str().into();
            format!("检查：没查成，{why}")
        }
    };
    let part = |file: &str, lang: &str, text: &Option<String>| match text {
        Some(text) => format!("\n\n{file}\n````{lang}\n{}\n````", text.trim_end()),
        None => String::new(),
    };
    let text = format!(
        "rev {}（改的时候放进参数 rev）\n实验「{}」\n{checked}{}{}",
        opened.rev, opened.name, part("spec.json", "json", &opened.spec), part("canvas.js", "js", &opened.canvas)
    );
    Ok(Out { text, data })
}

/// 写着的出处库里没有：不挡，只说一声
fn lost(ctx: &Ctx<'_>, spec: &lab::spec::Spec) -> Result<Vec<String>, Failure> {
    use rusqlite::OptionalExtension;
    let mut out = Vec::new();
    ctx.state.with_db(|c| {
        for (i, anchor) in spec.anchor.iter().enumerate() {
            let (found, shown) = if let Some(at) = &anchor.at {
                let Some(handle) = Handle::parse(at) else { continue };
                (cite::exists(c, handle)?, at.clone())
            } else if let Some(id) = anchor.attachment {
                let row = c.query_row("SELECT 1 FROM attachments WHERE id = ?1", [id as i64], |_| Ok(())).optional().map_err(crate::common::err)?;
                (row.is_some(), format!("附件 {id}"))
            } else if let Some(id) = anchor.file {
                (crate::kb::files::file(c, id as i64)?.is_some(), format!("本机文件 {id}"))
            } else {
                continue;
            };
            if !found {
                out.push(format!("第 {} 条出处 {shown} 库里没有", i + 1));
            }
        }
        Ok(())
    })?;
    Ok(out)
}

pub(super) fn write(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let draft = Draft {
        name: args["name"].as_str().unwrap(),
        spec: args.get("spec"),
        canvas: args["canvas"].as_str(),
        rev: args["rev"].as_str(),
    };
    if draft.spec.is_none() && draft.canvas.is_none() {
        return Err(Failure::Invalid("spec、canvas 至少交一份".into()));
    }
    let model = ctx.model(args);
    let done = lab::write(&ctx.state.paths.root, || ctx.state.studio(), &draft, (&ctx.client.name, &model), ctx.cancel()).map_err(failure)?;
    let mut notices = done.notices;
    // 已经写好了，出处没核成不算失败
    match lost(ctx, &done.spec) {
        Ok(list) => notices.extend(list),
        Err(_) => eprintln!("实验的出处没核成"),
    }
    let what = match (done.created, done.changed.as_slice()) {
        (true, _) => "新建了".to_string(),
        (_, []) => "没有变化，".to_string(),
        (_, files) => format!("改了 {}，", files.join("、")),
    };
    let text = format!("{what}实验「{}」（{}），检查过了。rev {}{}", done.name, done.spec.title, done.rev, lines("留意", notices.clone()));
    let path = format!("WonderLab/{}/spec.json", done.name);
    let mut data = json!({ "name": done.name, "title": done.spec.title, "id": done.id, "rev": done.rev, "created": done.created, "changed": done.changed, "notices": notices });
    if done.log_id.is_some() {
        data["path"] = path.into();
    }
    Ok(Out { text, data }.with_log(ctx, done.log_id))
}
