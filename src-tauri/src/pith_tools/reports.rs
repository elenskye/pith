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
