use serde_json::{Value, json};

use super::{Ctx, Failure, Out};
use crate::reports::{self, Rejected, readback::ReadbackArgs};

pub(super) fn write(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let folder = args["folder"].as_str().unwrap();
    let file = args["file"].as_str().unwrap();
    let studio = ctx.state.studio();
    let scope = reports::data::DataScope::load(ctx.state, ctx.origin)?;
    let (path, log_id) = reports::write(
        &ctx.state.paths.root,
        &studio,
        folder,
        file,
        args["markdown"].as_str().unwrap(),
        args["rev"].as_str(),
        &ctx.client.name,
        &ctx.model(args),
        ctx.cancel(),
    ).map_err(|error| match error {
        Rejected::Invalid => Failure::Invalid("报告文件夹或稿件不是实际的文件。".into()),
        Rejected::Refused(message) => Failure::Invalid(message),
        Rejected::Failed(message) => Failure::Failed(message),
        _ => Failure::Failed("写不了报告稿件。".into()),
    })?;
    let rev = crate::notes::form::rev(args["markdown"].as_str().unwrap());
    let word = reports::word_state::of(&studio, &scope, folder);
    let mut text = format!("已存 `{path}` · rev `{rev}`。");
    if let Some(line) = word.after_write() {
        text.push_str(&format!("\n{line}"));
    }
    Ok(Out { text, data: json!({"path": path, "rev": rev, "word": word}) }.with_log(ctx, log_id))
}

pub(super) fn check(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let scope = reports::data::DataScope::load(ctx.state, ctx.origin)?;
    let (folder, offset) = (args["folder"].as_str().unwrap_or_default(), args["offset"].as_u64().unwrap_or(0) as usize);
    let failed = |error| match error {
        Rejected::Invalid => Failure::Invalid("报告文件夹不合规".into()),
        Rejected::Missing => Failure::Missing,
        Rejected::Failed(message) => Failure::Failed(message),
        _ => Failure::Failed("核对出错。".into()),
    };
    if args["scope"] == "cites" {
        let mut cites = reports::cites::run(ctx.state, &scope, folder, offset).map_err(failed)?;
        while !crate::harness::clear::fits(&cites.text()) && cites.cites.len() > 1 {
            cites.halve();
        }
        return Ok(Out { text: cites.text(), data: json!(cites) });
    }
    let mut checked = reports::check::run(&studio, &scope, folder, offset).map_err(failed)?;
    // 放不进这次对话的单份上限：少列几条
    while !crate::harness::clear::fits(&checked.text()) && checked.findings.len() > 1 {
        checked.halve();
    }
    Ok(Out { text: checked.text(), data: json!(checked) })
}

pub(super) fn typeset(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let folder = args["folder"].as_str().unwrap_or_default();
    let template = args["template"].as_str().unwrap_or_default();
    let studio = ctx.state.studio();
    let model = ctx.api_model().map(str::to_string)
        .or_else(|| args["model"].as_str().map(crate::notes::markdown::model_name))
        .unwrap_or_default();
    // 登记过的项目先从库里取出来：拿着报告锁时不碰库
    let scope = reports::data::DataScope::load(ctx.state, ctx.origin)?;
    let log = |out: &reports::Typeset| reports::log_typeset(&studio, out, &ctx.client.name, &model);
    let (result, log_id) = crate::net::linked(ctx.cancel(), |cancel| reports::typeset_logged(&ctx.state.paths.root, &studio, &scope, folder, template, cancel, log))
        .map_err(|error| match error {
            Rejected::Invalid => Failure::Invalid("报告文件夹或模板名不合规".into()),
            Rejected::Missing => Failure::Missing,
            Rejected::Edited(v) => Failure::Edited(format!("v{v} 站主改过，先读回。")),
            Rejected::Locked(v) => Failure::Locked(format!("先在 Word 里保存并关掉 v{v}。")),
            Rejected::Refused(message) => Failure::Rejected(message),
            Rejected::Problems(problems) => Failure::ReportProblems(problems),
            Rejected::Failed(message) => Failure::Failed(message),
        })?;
    // 记不下日志（撤不了）的已在报告锁里撤回、报了失败
    let mut text = format!("已排版，存为 {}。", result.path);
    let wrong = result.numbers.status == "issues";
    if result.numbers.total > 0 || wrong {
        text.push_str(&format!("\n{}", result.numbers.text(if wrong { "要看的，列在下面" } else { "" })));
    }
    for line in &result.reminders {
        text.push_str(&format!("\n- {line}"));
    }
    Ok(Out { text, data: json!(result) }.with_log(ctx, Some(log_id)))
}

pub(super) fn fork(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let folder = args["folder"].as_str().unwrap_or_default();
    let model = ctx.api_model().map(str::to_string)
        .or_else(|| args["model"].as_str().map(crate::notes::markdown::model_name))
        .unwrap_or_default();
    // 登记过的项目先从库里取出来：拿着报告锁时不碰库
    let scope = reports::data::DataScope::load(ctx.state, ctx.origin)?;
    let forked = crate::net::linked(ctx.cancel(), |cancel| {
        reports::fork::run(&ctx.state.paths.root, &ctx.state.studio(), &scope, folder, &ctx.client.name, &model, cancel)
    }).map_err(|error| match error {
        Rejected::Invalid => Failure::Invalid("报告文件夹不合规".into()),
        Rejected::Missing => Failure::Missing,
        Rejected::Edited(v) => Failure::Edited(format!("v{v} 站主改过，先读回。")),
        Rejected::Locked(v) => Failure::Locked(format!("先在 Word 里保存并关掉 v{v}。")),
        Rejected::Refused(message) => Failure::Rejected(message),
        Rejected::Problems(problems) => Failure::ReportProblems(problems),
        Rejected::Failed(message) => Failure::Failed(message),
    })?;
    let mut text = format!("已建提交稿 {}：{} 章、{} 张图。只改这一份，改完用 pith_report_check 对照。", forked.path, forked.chapters, forked.pictures);
    for line in &forked.notices {
        text.push_str(&format!("\n- {line}"));
    }
    let log_id = forked.log_id.clone();
    Ok(Out { text, data: json!(forked) }.with_log(ctx, Some(log_id)))
}

pub(super) fn round(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let model = ctx.api_model().map(str::to_string)
        .or_else(|| args["model"].as_str().map(crate::notes::markdown::model_name))
        .unwrap_or_default();
    let ask = reports::round::Ask {
        folder: args["folder"].as_str().unwrap_or_default(),
        platform: args["platform"].as_str().unwrap_or_default(),
        version: args["version"].as_u64(),
        date: args["date"].as_str(),
        again: args["again"].as_bool().unwrap_or(false),
        edited: args["edited"].as_bool().unwrap_or(false),
    };
    // 登记过的项目先从库里取出来：拿着报告锁时不碰库
    let scope = reports::data::DataScope::load(ctx.state, ctx.origin)?;
    let opened = crate::net::linked(ctx.cancel(), |cancel| {
        reports::round::run(&ctx.state.paths.root, &ctx.state.studio(), &scope, &ask, &ctx.client.name, &model, cancel)
    }).map_err(|error| match error {
        Rejected::Invalid => Failure::Invalid("报告文件夹不合规".into()),
        Rejected::Missing => Failure::Missing,
        Rejected::Refused(message) => Failure::Rejected(message),
        Rejected::Failed(message) => Failure::Failed(message),
        Rejected::Problems(problems) => Failure::ReportProblems(problems),
        Rejected::Edited(_) | Rejected::Locked(_) => Failure::Failed("开不了这一轮。".into()),
    })?;
    let mut text = format!(
        "已开 {}，存了 v{} 的 {} 章。接着把报告原件放进去，跑 text_audit.py 的 report 和 locate，得出标出的段再改。",
        opened.path, opened.version, opened.chapters,
    );
    for line in &opened.notices {
        text.push_str(&format!("\n- {line}"));
    }
    let log_id = opened.log_id.clone();
    Ok(Out { text, data: json!(opened) }.with_log(ctx, Some(log_id)))
}

pub(super) fn bibtex(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let model = ctx.api_model().map(str::to_string)
        .or_else(|| args["model"].as_str().map(crate::notes::markdown::model_name))
        .unwrap_or_default();
    let written = reports::bibtex::run(ctx.state, args["folder"].as_str().unwrap_or_default(), &ctx.client.name, &model, ctx.cancel()).map_err(|error| match error {
        Rejected::Invalid => Failure::Invalid("报告文件夹不合规".into()),
        Rejected::Missing => Failure::Missing,
        Rejected::Problems(problems) => Failure::ReportProblems(problems),
        Rejected::Refused(message) => Failure::Rejected(message),
        Rejected::Failed(message) => Failure::Failed(message),
        Rejected::Edited(_) | Rejected::Locked(_) => Failure::Failed("写不了 .bib。".into()),
    })?;
    // 放不进这次对话的单份上限：少列几条，全的在结构化数据里
    let mut most = 100;
    while !crate::harness::clear::fits(&written.text(most)) && most > 1 {
        most /= 2;
    }
    let log_id = written.log_id.clone();
    Ok(Out { text: written.text(most), data: json!(written) }.with_log(ctx, log_id))
}

pub(super) fn readback(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let folder = args["folder"].as_str().unwrap_or_default();
    let mut req = ReadbackArgs {
        version: args.get("version").and_then(Value::as_u64),
        limit: args.get("limit").and_then(Value::as_u64).map(|n| n as usize),
        after: args.get("after").filter(|v| !v.is_null()).cloned(),
    };
    // 登记过的项目先从库里取出来：拿着报告锁时不碰库
    let scope = reports::data::DataScope::load(ctx.state, ctx.origin)?;
    // 放不进这次对话的单份上限：每节少列几条再读（引擎默认每节 300 条）
    let out = loop {
        match crate::net::linked(ctx.cancel(), |cancel| reports::readback::read(&ctx.state.studio(), &scope, folder, &req, cancel, || ctx.deliver_readback())) {
            Err(Rejected::Refused(m)) if m == crate::decks::readback::TOO_LONG && req.limit.unwrap_or(300) > 1 => req.limit = Some(req.limit.unwrap_or(300) / 2),
            other => break other,
        }
    }
        .map_err(|error| match error {
            Rejected::Invalid => Failure::Invalid("报告文件夹或读回参数不合规".into()),
            Rejected::Missing => Failure::Missing,
            Rejected::Refused(message) => Failure::Rejected(message),
            Rejected::Edited(v) => Failure::Rejected(format!("v{v} 站主改过。")),
            Rejected::Locked(v) => Failure::Rejected(format!("Word 正开着 v{v}。")),
            Rejected::Problems(_) => Failure::Failed("读回出错。".into()),
            Rejected::Failed(message) => Failure::Failed(message),
        })?;
    Ok(Out { text: out.text, data: out.data })
}

pub(super) fn templates(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    use std::{fmt::Write, path::Path};

    let studio = ctx.state.studio();
    match args["action"].as_str().unwrap_or("list") {
        "list" => {
            let templates = reports::templates::list(&studio);
            let mut text = String::from("| 模板名 | 原生/派生 | 版本 | 派生自 | 状态 |\n| --- | --- | --- | --- | --- |\n");
            for info in &templates {
                let kind = if info.native { "原生" } else { "派生" };
                let version = info.version.map_or("—".into(), |v| v.to_string());
                let base = match (&info.base, info.base_version) {
                    (Some(base), Some(version)) => format!("{base} 第 {version} 版"),
                    (Some(base), None) => base.clone(),
                    (None, _) => "—".into(),
                };
                let status = match (info.broken, info.outdated) {
                    (true, true) => "坏文件、过期",
                    (true, false) => "坏文件",
                    (false, true) => "过期",
                    (false, false) => "—",
                };
                let name = info.name.replace('|', "\\|").replace(['\r', '\n'], " ");
                let base = base.replace('|', "\\|").replace(['\r', '\n'], " ");
                let _ = writeln!(text, "| {name} | {kind} | {version} | {base} | {status} |");
            }
            Ok(Out { text, data: json!({ "templates": templates }) })
        }
        "derive" => {
            let (Some(base), Some(name), Some(source)) = (
                args["base"].as_str(), args["name"].as_str(), args["source"].as_str(),
            ) else {
                return Err(Failure::Invalid("派生须填写 base、name 和 source".into()));
            };
            let info = reports::templates::derive(&studio, base, name, Path::new(source)).map_err(Failure::Rejected)?;
            let path = format!("Skills/{}/{}.dotx", info.folder, info.name);
            Ok(Out { text: format!("已登记派生模板 `{path}`。"), data: json!({ "path": path, "template": info }) })
        }
        _ => Err(Failure::Invalid("action 须为 list 或 derive".into())),
    }
}
