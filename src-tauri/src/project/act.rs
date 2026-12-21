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

/// 「撤销这一回」要撤的：这段对话里最近一条还有没撤的改动的回答
#[derive(Clone, Debug)]
pub struct Step {
    /// 那条回答（消息的行号）
    pub message: i64,
    /// 项目文件那一回（没撤过的）
    pub round: Option<Round>,
    /// Pith 工具写进 Studio 的那几行（`changes[].id`，没撤过的）
    pub studio: Vec<String>,
}

pub struct Act<'a> {
    pub files: &'a Files,
    /// 数据目录（快照在这里）
    pub data: &'a Path,
    pub recorder: &'a Recorder,
    /// 弹卡等站主：交回点的那一项；`None` 表示无交互（子代理）
    pub choose: Option<Choose<'a>>,
    /// 对话里的图存在哪（`数据目录/chat-images`）
    pub images: &'a Path,
    /// 这段对话里最近一条还有没撤的改动的回答
    pub last_step: &'a dyn Fn() -> Result<Option<Step>, String>,
    /// 项目文件那一回标成撤销过了
    pub mark_undone: &'a dyn Fn(i64) -> Result<(), String>,
    /// 撤回答下面的一行（Studio 的改动走 Studio 日志），撤完那一行标成撤过
    pub undo_change: &'a dyn Fn(&str) -> Result<(), String>,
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
    // 项目文件先撤（可能要问站主）；没撤成就整步不做，Studio 那几行也不动
    let mut said = Vec::new();
    let mut artifacts = Vec::new();
    let mut expired = 0;
    while let Some(step) = (a.last_step)()? {
        if let Some(round) = &step.round {
            let (n, notes) = undo_project(a, round)?;
            (a.mark_undone)(step.message)?;
            let names: Vec<String> = round.files.iter().map(|c| c.path.clone()).collect();
            said.push(format!("撤销了那一回改的 {n} 个文件：{}。{}这次撤销也算在这一回里，还能再撤销。", list(&names), notes.join("")));
            artifacts.extend(names.into_iter().map(|path| format!("撤销 · {path}")));
        }
        let mut done = 0;
        let mut pending: Vec<_> = step.studio.iter().rev().collect();
        let failed = loop {
            let mut failed = Vec::new();
            let mut retry = Vec::new();
            let before = done;
            for change in pending {
                match (a.undo_change)(change) {
                    Ok(()) => done += 1,
                    Err(e) if e == crate::notes::log::MISSING_LOG => expired += 1,
                    Err(e) => {
                        retry.push(change);
                        failed.push(e);
                    }
                }
            }
            if retry.is_empty() || done == before { break failed; }
            pending = retry;
        };
        if done > 0 {
            said.push(format!("撤了那一回 Pith 工具写进 Studio 的 {done} 步。"));
        }
        if !failed.is_empty() {
            let text = format!("Studio 里有 {} 步没撤成：{}", failed.len(), failed.join("；"));
            if said.is_empty() {
                return Err(text);
            }
            said.push(text);
        }
        if !said.is_empty() {
            break;
        }
        // 这一回只剩已轮转的日志，继续找上一回。
    }
    if expired > 0 {
        said.push(format!("有 {expired} 步 Studio 日志已过期，撤不了。"));
    }
    if said.is_empty() {
        return Err("这段对话里没有能撤销的改动（没改过文件，或者都撤销过了）。".into());
    }
    Ok(Said { text: said.join(""), artifacts, ..Default::default() })
}

/// 撤项目文件那一回：后来又改过的问站主。交回（撤了几个文件, 给人看的说明）
fn undo_project(a: &Act, round: &Round) -> Result<(usize, Vec<String>), String> {
    a.recorder.ensure();
    let (done, notes) = super::undo::undo_noting(a.data, a.files.studio.as_ref(), round, false)?;
    match done {
        Undone::Done(n) => Ok((n, notes)),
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
            match super::undo::undo_noting(a.data, a.files.studio.as_ref(), round, true)? {
                (Undone::Done(n), more) => Ok((n, more)),
                (Undone::Conflict(_), _) => Err("撤销没做成。".into()),
            }
        }
    }
}
