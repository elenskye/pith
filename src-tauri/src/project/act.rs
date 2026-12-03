//! 项目里改文件、跑命令、撤销的工具按名字调（2.0.0 第 6 期）：App 的对话（`chat::run::ChatEnv`）和测试用同一份。
//! 要改文件的先拍「之前」的快照（`undo::Recorder::ensure`）；要问站主的弹「只在这一回里等」的卡（`choose`）。

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use serde_json::Value;

use super::handoff::Said;
use super::read::Files;
use super::undo::{Recorder, Round, Undone};
use crate::harness::AskCard;

/// 这几个名字归这里
pub const NAMES: [&str; 8] = [
    "read_notebook",
    "write_file",
    "write_patch",
    "apply_patch",
    "bash_run",
    "bash_background",
    "page_screenshot",
    "undo_round",
];

/// 不改文件的（不用拿项目的笔、不拍快照）
pub const READS: [&str; 2] = ["read_notebook", "page_screenshot"];

pub struct Act<'a> {
    pub files: &'a Files,
    /// 数据目录（快照、落盘的输出在这里）
    pub data: &'a Path,
    pub project: &'a str,
    pub conversation: &'a str,
    pub recorder: &'a Recorder,
    pub cancel: &'a AtomicBool,
    /// 弹卡等站主：交回点的那一项
    pub choose: &'a dyn Fn(&AskCard) -> Option<String>,
    /// 别的项目的文件夹（沙箱挡写）
    pub others: &'a dyn Fn() -> Vec<PathBuf>,
    /// 对话里的图存在哪（`数据目录/chat-images`）
    pub images: &'a Path,
    /// 这段对话里最近一回还没撤销的改动：（消息的行号, 那一回）
    pub last_round: &'a dyn Fn() -> Result<Option<(i64, Round)>, String>,
    /// 那一回标成撤销过了
    pub mark_undone: &'a dyn Fn(i64) -> Result<(), String>,
}

pub fn call(a: &Act, name: &str, input: &Value, vision: bool) -> Result<Said, String> {
    let before = || a.recorder.ensure();
    let text = |t: String| Said {
        text: t,
        ..Default::default()
    };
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
        "write_file" => super::write::write_file(a.files, input, &before).map(text),
        "write_patch" => super::write::write_patch(a.files, input, &before).map(text),
        "apply_patch" => super::v4a::apply_patch(a.files, input, &before).map(text),
        "bash_run" => {
            let fences = super::shell::fences(
                a.files,
                a.data,
                super::shell::sandbox_home(a.project),
                (a.others)(),
            );
            let sh = super::shell::Shell {
                files: a.files,
                fences: &fences,
                spill: super::spill::dir(a.data, a.conversation),
                conversation: a.conversation,
                cancel: a.cancel,
                choose: a.choose,
                before_change: &before,
            };
            super::shell::bash_run(&sh, input).map(text)
        }
        "bash_background" => {
            let fences = super::shell::fences(
                a.files,
                a.data,
                super::shell::sandbox_home(a.project),
                (a.others)(),
            );
            let c = super::background::Ctx {
                files: a.files,
                fences: &fences,
                project: a.project,
                conversation: a.conversation,
                outside: super::shell::session_allowed(a.conversation),
                log_dir: super::spill::dir(a.data, a.conversation),
                cancel: a.cancel,
                before_change: &before,
            };
            super::background::call(&c, input).map(text)
        }
        "page_screenshot" => {
            if !vision {
                return Err("这个模型看不了图，截了也看不到：换一个能看图的预设再截，或者让站主自己在预览窗里看。".into());
            }
            let shot = super::page::screenshot(input, &super::spill::dir(a.data, a.conversation))?;
            let image = crate::gateway::images::save(a.images, shot.png, "image/png", &format!("{} 的截图", shot.url))?;
            Ok(Said {
                text: format!("截了 {}（{}×{}），图在下面。", shot.url, shot.width, shot.height),
                images: vec![image],
                ..Default::default()
            })
        }
        "undo_round" => undo_round(a).map(text),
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

fn undo_round(a: &Act) -> Result<String, String> {
    let Some((id, round)) = (a.last_round)()? else {
        return Err("这段对话里没有能撤销的改动（没改过文件，或者都撤销过了）。".into());
    };
    a.recorder.ensure();
    let n = match super::undo::undo(a.data, &round, false)? {
        Undone::Done(n) => n,
        Undone::Conflict(changed) => {
            let q = format!(
                "撤销那一回：这几个文件后来又被改过（{}），撤销会把后来的改动也一起丢掉。",
                list(&changed)
            );
            if (a.choose)(&AskCard::confirm(
                "撤销",
                &q,
                &[("允许", "照样撤销"), ("不要", "不撤销")],
            ))
            .as_deref()
                != Some("允许")
            {
                return Err(format!("站主没让撤销：{} 后来又改过。", list(&changed)));
            }
            match super::undo::undo(a.data, &round, true)? {
                Undone::Done(n) => n,
                Undone::Conflict(_) => return Err("撤销没做成。".into()),
            }
        }
    };
    (a.mark_undone)(id)?;
    let names: Vec<String> = round.files.iter().map(|c| c.path.clone()).collect();
    Ok(format!(
        "撤销了那一回改的 {n} 个文件：{}。这次撤销也算在这一回里，还能再撤销。",
        list(&names)
    ))
}
