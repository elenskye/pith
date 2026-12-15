use engine_word::Cancel;
use serde_json::{Value, json};

use super::{Ctx, Failure, Out};
use crate::reports::{self, Rejected};

pub(super) fn typeset(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let folder = args["folder"].as_str().unwrap_or_default();
    let template = args["template"].as_str().unwrap_or_default();
    let result = reports::typeset(&ctx.state.studio(), folder, template, &Cancel::new())
        .map_err(|error| match error {
            Rejected::Invalid => Failure::Invalid("报告文件夹或模板名不合规".into()),
            Rejected::Missing => Failure::Missing,
            Rejected::Problems(problems) => Failure::ReportProblems(problems),
            Rejected::Failed(message) => Failure::Failed(message),
        })?;
    Ok(Out { text: format!("已排版，存为 {}。", result.path), data: json!(result) })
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
