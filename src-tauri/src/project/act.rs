//! 项目里 `read_notebook`、`undo_round` 按名字调：App 的对话（`chat::env::ChatEnv`）和测试用同一份。
//! 撤销要问站主的弹「只在这一回里等」的卡（`choose`）。

use std::path::Path;

use serde_json::Value;

use super::read::Files;
use super::undo::{Recorder, Round, Undone};
use crate::harness::AskCard;

/// 这几个名字归这里
pub const NAMES: [&str; 2] = ["read_notebook", "undo_round"];

/// 项目里的工具交回的：给模型看的文字、回答下面的卡、给能看图的模型的图（`read_notebook` 的输出图）
#[derive(Debug, Default)]
pub struct Said {
    pub text: String,
    pub images: Vec<crate::gateway::images::Image>,
    pub artifacts: Vec<String>,
}

pub type Choose<'a> = &'a dyn Fn(&AskCard) -> Option<String>;

pub struct Act<'a> {
    pub files: &'a Files,
    /// 数据目录（快照在这里）
    pub data: &'a Path,
    pub recorder: &'a Recorder,
    /// 弹卡等站主：交回点的那一项；`None` 表示无交互（子代理）
    pub choose: Option<Choose<'a>>,
    /// 对话里的图存在哪（`数据目录/chat-images`）
    pub images: &'a Path,
    /// 这段对话里最近一回还没撤销的改动：（消息的行号, 那一回）
    pub last_round: &'a dyn Fn() -> Result<Option<(i64, Round)>, String>,
    /// 那一回标成撤销过了
    pub mark_undone: &'a dyn Fn(i64) -> Result<(), String>,
}

pub fn call(a: &Act, name: &str, input: &Value, vision: bool) -> Result<Said, String> {
    match name {
        "read_notebook" => {
            let (t, pictures) = super::notebook::read_notebook(a.files, input, vision)?;
            let rel = input
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("Notebook");
            let mut images = Vec::new();
            for (i, (mt, bytes)) in pictures.into_iter().enumerate() {
                images.push(crate::gateway::images::save(
                    a.images,
                    bytes,
                    &mt,
                    &format!("{rel} 的第 {} 张输出图", i + 1),
                )?);
            }
            Ok(Said {
                text: t,
                images,
                ..Default::default()
            })
        }
        "undo_round" => undo_round(a),
        _ => Err(format!("没有叫 {name} 的工具。")),
    }
}

fn list(files: &[String]) -> String {
    let shown: Vec<&str> = files.iter().take(8).map(String::as_str).collect();
    let more = if files.len() > shown.len() {
        format!(" 等 {} 个", files.len())
    } else {
        String::new()
    };
    format!("{}{more}", shown.join("、"))
}

fn undo_round(a: &Act) -> Result<Said, String> {
    let Some((id, round)) = (a.last_round)()? else {
        return Err("这段对话里没有能撤销的改动（没改过文件，或者都撤销过了）。".into());
    };
    a.recorder.ensure();
    let (done, mut notes) = super::undo::undo_noting(a.data, &round, false)?;
    let n = match done {
        Undone::Done(n) => n,
        Undone::Conflict(changed) => {
            let Some(choose) = a.choose else {
                return Err(format!(
                    "{} 后来又改过，撤销这一步要站主确认，子代理做不了；写进交回的建议，由主模型来问。",
                    list(&changed)
                ));
            };
            let q = format!(
                "撤销那一回：这几个文件后来又被改过（{}），撤销会把后来的改动也一起丢掉。",
                list(&changed)
            );
            if choose(&AskCard::confirm(
                "撤销",
                &q,
                &[("允许", "照样撤销"), ("不要", "不撤销")],
            ))
            .as_deref()
                != Some("允许")
            {
                return Err(format!("站主没让撤销：{} 后来又改过。", list(&changed)));
            }
            let (done, more) = super::undo::undo_noting(a.data, &round, true)?;
            notes = more;
            match done {
                Undone::Done(n) => n,
                Undone::Conflict(_) => return Err("撤销没做成。".into()),
            }
        }
    };
    (a.mark_undone)(id)?;
    let names: Vec<String> = round.files.iter().map(|c| c.path.clone()).collect();
    Ok(Said {
        text: format!("撤销了那一回改的 {n} 个文件：{}。{}这次撤销也算在这一回里，还能再撤销。", list(&names), notes.join("")),
        artifacts: names.into_iter().map(|path| format!("撤销 · {path}")).collect(),
        ..Default::default()
    })
}
