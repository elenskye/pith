//! 项目文件写回、快照以及 Office 改动确认。

use std::sync::atomic::Ordering;

use serde_json::{Value, json};

use super::ChatEnv;
use crate::chat::{opened, perms, store};
use crate::chat::run::held;
use crate::harness::{self, AskCard, Step};

impl ChatEnv<'_> {
    /// 改文件之前先拿这个项目的笔：同一个项目同时只让一回改文件，别的对话拿着就等（2.0.0 第 7 期）
    pub(super) fn hold(&self) -> Result<(), String> {
        let (Some(p), Some(conv)) = (self.project.as_ref(), self.conversation.as_deref()) else { return Ok(()) };
        let mut pen = held(&self.pen);
        if pen.is_some() {
            return Ok(());
        }
        let waiting = |other: &str| {
            if let Some(g) = &self.gate
                && let Ok(mut v) = g.view.lock()
            {
                v.steps.push(Step::new("bg", format!("等「{other}」改完这个项目的文件")));
            }
        };
        *pen = Some(crate::project::workers::take(&p.uid, conv, &self.title, self.cancel, &waiting)?);
        Ok(())
    }

    /// `read_notebook`、撤销（`project::act`）；撤销要问站主的弹卡（`choose`）。
    /// 普通对话（没有项目）只有撤销，撤的是写进 Studio 的那几行，项目文件那一半没有
    pub(super) fn act(&self, name: &str, input: &Value, vision: bool, files: &crate::project::read::Files, interactive: bool) -> Result<crate::project::act::Said, String> {
        let conv = self.conversation.as_deref().ok_or(if self.project.is_some() { "这段对话不在项目里。" } else { "这里撤销不了。" })?;
        let _write = if name == "undo_round" {
            let write = held(&self.file_write);
            if self.cancel.load(Ordering::SeqCst) {
                return Err("已停止。".into());
            }
            self.hold()?;
            Some(write)
        } else { None };
        let none = crate::project::undo::Recorder::new(&self.state.paths.root, self.project.as_ref().map_or(conv, |p| p.uid.as_str()), Vec::new());
        let files_too = self.project.is_some();
        let last = || self.state.with_db(|c| store::last_step_of(c, conv, files_too));
        let mark = |id: i64| self.state.with_db(|c| store::mark_undone(c, id, &crate::text::now_iso()));
        let undo_change = |change: &str| perms::undo_change(self.state, conv, change);
        let choose = |card: &AskCard| self.choose(card);
        let act = crate::project::act::Act {
            files,
            data: &self.state.paths.root,
            recorder: self.undo.as_ref().unwrap_or(&none),
            choose: interactive.then_some(&choose),
            images: &self.state.paths.chat_images,
            last_step: &last,
            mark_undone: &mark,
            undo_change: &undo_change,
        };
        crate::project::act::call(&act, name, input, vision)
    }

    /// Word 正开着 `open` 这份时的 Word 写工具（`super::opened`）：先预览出改动卡，站主勾了、Word 里关了这份才真写。
    /// 问不了站主的不写；卡出来以后这份被存过的，重新预览、重新出卡
    pub(super) fn engine_shown(&self, caller: &crate::engines::Caller, f: &crate::project::read::Files, name: &str, input: &Value, vision: bool, open: &std::path::Path) -> Result<crate::engines::Said, String> {
        let stop = || self.cancel.load(Ordering::SeqCst);
        let confirm = |card: &AskCard| self.confirm(card) && crate::engines::has(name);
        let label = open.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let no = || format!("{label} 在 Word 里开着，站主没要这次的修改，文件没改。别换个法子再改，要改先问清楚他要什么。");
        let Some(g) = &self.gate else { return Err(format!("{label} 在 Word 里开着，改之前要给站主看，这里问不了站主，没改。")) };
        let mut look = input.clone();
        look["check_only"] = json!(true);
        loop {
            let was = std::fs::read(open).ok();
            let seen = caller.call(name, &look, vision, &stop, Some(&confirm))?;
            let mut card = opened::card(name, &label, &seen.data, &seen.text);
            loop {
                let a = g.decide(&card, self.cancel).ok_or_else(no)?;
                let checked: Vec<String> = if a.skipped { Vec::new() } else { card.changes.iter().filter(|c| a.checked.contains(&c.id)).map(|c| c.id.clone()).collect() };
                let real = opened::narrow(&card, input, &checked).ok_or_else(no)?;
                if !crate::engines::has(name) {
                    return Err(harness::perms::disabled(name));
                }
                // Word 里还开着：先不写，等站主关了再点
                if opened::open_in_office(open) {
                    card.title = opened::CLOSE_FIRST.into();
                    // 再出的卡保住站主勾过的
                    card.checked = checked.clone();
                    continue;
                }
                // 卡出来以后这份被存过：照现在的样子重新预览
                if std::fs::read(open).ok() != was {
                    break;
                }
                let mut said = caller.call(name, &real, vision, &stop, Some(&confirm))?;
                attachment_kept(f, input, &said)?;
                // 站主刚在改动卡上点过头：只拍快照，不再问撤不撤得回
                let (placed, artifacts) = crate::project::write::place(f, &said.outputs, said.source.as_deref(), said.save_as.as_deref(), &|_| {
                    if !crate::engines::has(name) {
                        return Err(harness::perms::disabled(name));
                    }
                    self.studio_kept(f)?;
                    self.before_change();
                    Ok(())
                })?;
                said.text = format!("{}\n{}\n\n{}", opened::said_of(&card, &checked), said.text.trim_end(), self.noted(placed));
                said.artifacts = artifacts;
                said.outputs.clear();
                return Ok(said);
            }
        }
    }

    /// 拍快照时出的状况（哪个文件夹没拍成、哪些嵌套仓库不在快照里）接在写进项目的那句后面，只说一次
    pub(super) fn noted(&self, placed: String) -> String {
        let notes = self.undo.as_ref().map(|u| u.take_notes()).unwrap_or_default();
        if notes.is_empty() { placed } else { format!("{placed}\n（快照：{}）", notes.join("")) }
    }

    /// 改文件之前拍「之前」的快照
    pub(super) fn before_change(&self) {
        if let Some(u) = &self.undo {
            u.ensure();
        }
    }

    /// 引擎写回项目之前（[`crate::project::write::place`]）：拍快照，再看这一回的快照盖不盖得住要换掉的那几份
    /// （被忽略的、没有 git 时没有记录器的盖不住）。盖不住就是撤不回的改动（规则 4）：子代理不写；
    /// 主对话照不能撤的写工具（`harness::perms`：只给 Ask）先出改动卡，站主勾了才写
    pub(super) fn before_write(&self, f: &crate::project::read::Files, replaced: &[std::path::PathBuf], tool: &str, interactive: bool) -> Result<(), String> {
        self.studio_kept(f)?;
        self.before_change();
        let bare: Vec<String> = replaced.iter().filter(|p| !self.undo.as_ref().is_some_and(|u| u.covers(p))).map(|p| f.rel(p)).collect();
        if bare.is_empty() {
            return Ok(());
        }
        let names = bare.join("、");
        if !interactive {
            return Err(format!("{names} 不在快照里，这次改动撤不回来，要站主确认，子代理做不了；写进交回的建议，由主模型来问。文件没改。"));
        }
        let no = || format!("{names} 不在快照里，改了撤不回来，站主没要这次的修改，文件没改。别换个法子再改，要改先问清楚他要什么。");
        let Some(g) = &self.gate else { return Err(format!("{names} 不在快照里，改了撤不回来，这里问不了站主，没改。")) };
        let changes = bare
            .iter()
            .enumerate()
            .map(|(i, n)| harness::perms::ChangeItem { id: (i + 1).to_string(), target: n.clone(), field: "撤不回".into(), ..Default::default() })
            .collect();
        let card = AskCard { kind: harness::perms::CHANGE.into(), tool: tool.into(), title: format!("{} · 撤不回", crate::text::short(&bare[0], 24)), changes, whole: true, ..Default::default() };
        let a = g.decide(&card, self.cancel).ok_or_else(no)?;
        if a.skipped || a.checked.is_empty() {
            return Err(no());
        }
        if !crate::engines::has(tool) {
            return Err(harness::perms::disabled(tool));
        }
        self.studio_kept(f)
    }

    /// 项目写回提交前：Studio 还是这一回开始时那一个（项目的边界、封着的 `Decks/` 都按它判过）
    pub(super) fn studio_kept(&self, f: &crate::project::read::Files) -> Result<(), String> {
        match &f.studio {
            Some(s) if self.state.studio() != *s => Err("Studio 换了位置，重新来一次。".into()),
            _ => Ok(()),
        }
    }
}

/// 经 `ATT-n` 调的写工具会换掉原件（没写 save_as，或 save_as 就写着原件）：原件在项目能改的地方就退回（附件只读），说清它在项目里的路径。
/// 原件在项目外的照旧另存进主文件夹（`project::write::place`）
pub(crate) fn attachment_kept(f: &crate::project::read::Files, input: &Value, said: &crate::engines::Said) -> Result<(), String> {
    let Some(id) = input.get("file").and_then(Value::as_str).map(str::trim).filter(|id| id.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("ATT-"))) else { return Ok(()) };
    let Some(src) = said.source.as_deref().filter(|_| said.outputs.len() == 1) else { return Ok(()) };
    let ext = |p: &std::path::Path| p.extension().map(|e| e.to_string_lossy().to_lowercase());
    let onto = match said.save_as.as_deref() {
        Some(raw) => f.resolve_write(raw).is_ok_and(|p| p == src),
        None => ext(src) == ext(std::path::Path::new(&said.outputs[0].filename)),
    };
    if src.is_file() && onto
        && f.resolve_write(&src.to_string_lossy()).is_ok_and(|p| p == src)
    {
        return Err(format!("{id} 只读；它是项目里的 `{}`，要改用这个路径。", f.rel(src)));
    }
    Ok(())
}
