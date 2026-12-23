//! 实验进脉和搜索（3.6.0 第 4 期）：`spec.json` 里给人看的字、出处，改名以后旧名字认到谁，`pith_read` 读回的文字版。
//! 只读 `spec.json`，不读 `canvas.js`；没过检查的也尽量取，坏 JSON、超大的由索引跳过。

use std::collections::HashMap;

use serde_json::Value;

use super::spec::{self, Dial, From, Kind, Spec};
use super::{LabError, TREE, check, snap};
use crate::Studio;
use crate::kb::cite::{Handle, defang};
use crate::kb::files::file_id;
use crate::notes::{self, LinkTarget, LogEntry};
use crate::pdf::tools::file_id as pdf_id;

#[cfg(test)]
mod tests;

/// 路径在哪个实验里（`WonderLab/<名>`、`WonderLab/<名>/…`）
pub(crate) fn folder(rel: &str) -> Option<&str> {
    let name = rel.strip_prefix(TREE)?.strip_prefix('/')?.split('/').next()?;
    super::good_name(name).is_ok().then_some(name)
}

/// 进索引的只有 `WonderLab/<名>/spec.json`
pub(crate) fn is_spec(rel: &str) -> bool {
    folder(rel).is_some_and(|name| rel[TREE.len() + 1 + name.len()..] == format!("/{}", check::SPEC))
}

/// 大过这个的不进索引
pub(crate) const MOST: u64 = spec::SPEC_BYTES as u64;

/// 一份 `spec.json` 进索引的东西
pub(crate) struct Words {
    pub id: Option<String>,
    pub title: String,
    /// 目标、参数和预设的名字、步骤、假设、引的原话，一行一条；数值、编号、代码不在里面
    pub body: String,
    /// 出处（`studio_links` 的种类和目标）
    pub links: Vec<(&'static str, String)>,
}

/// 坏 JSON 是 `None`
pub(crate) fn words(text: &str) -> Option<Words> {
    let spec: Value = serde_json::from_str(text).ok().filter(Value::is_object)?;
    let list = |v: &Value, key: &str| v[key].as_array().cloned().unwrap_or_default();
    let mut lines = Vec::new();
    let mut say = |v: &Value| if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) { lines.push(s.to_string()) };
    say(&spec["goal"]);
    for param in list(&spec, "params") {
        say(&param["label"]);
        list(&param, "options").iter().for_each(|o| say(&o["label"]));
    }
    list(&spec, "presets").iter().for_each(|p| say(&p["label"]));
    for step in list(&spec, "steps") {
        say(&step["text"]);
        list(&step, "hints").iter().for_each(&mut say);
    }
    list(&spec, "assumptions").iter().for_each(|a| say(&a["text"]));
    let mut links = Vec::new();
    for anchor in list(&spec, "anchor") {
        say(&anchor["quote"]);
        let number = |key: &str| anchor[key].as_u64().map(|n| n.to_string());
        let link = if let Some(at) = anchor["ref"].as_str().and_then(spec::place) {
            let wiki = notes::wiki_links(&at).next().map(|link| match link.target { LinkTarget::File(t) | LinkTarget::Id(t) => t.to_string() });
            wiki.map_or(("cite", at), |t| ("wiki", t))
        } else if let Some(n) = number("attachment") {
            ("attachment", n)
        } else if let Some(n) = number("file") {
            ("file", n)
        } else {
            continue;
        };
        if !links.contains(&link) {
            links.push(link);
        }
    }
    Some(Words { id: id_of(&spec), title: spec["title"].as_str().unwrap_or_default().trim().into(), body: lines.join("\n"), links })
}

pub(super) fn id_of(spec: &Value) -> Option<String> {
    spec["id"].as_str().filter(|id| crate::common::is_uid(id)).map(str::to_string)
}

/// 日志里实验用过的名字各认到哪个编号，后来的盖掉先前的；`live`：这个编号的实验还在不在。
/// 日志只留两份 4 MiB，再早的旧名就认不出了
pub(crate) fn old_names(log: &[LogEntry], live: impl Fn(&str) -> bool) -> HashMap<&str, &str> {
    let mut out = HashMap::new();
    for entry in log.iter().filter(|e| e.kind == "lab") {
        let Some(id) = entry.note.as_deref().filter(|id| live(id)) else { continue };
        for name in std::iter::once(&entry.path).chain(entry.hashes.keys()).filter_map(|path| folder(path)) {
            out.insert(name, id);
        }
    }
    out
}

/// `pith_read` 收的写法：`WonderLab/<名>`，带不带 `/spec.json` 都行；快照笔记的双链里是实验的编号
pub(crate) fn asked(target: &str) -> Option<&str> {
    let target = target.trim_end_matches('/');
    if crate::common::is_uid(target) {
        return Some(target);
    }
    folder(target).filter(|name| is_spec(target) || target.len() == TREE.len() + 1 + name.len())
}

/// 这个名字（或编号）现在是哪个文件夹：先认现在的名字，再认编号、照日志认旧名。不拿写锁
pub(crate) fn find(studio: &Studio, name: &str) -> Result<Option<String>, LabError> {
    if let Some(name) = super::actual(studio, name)? && super::part(studio, &name, check::SPEC, spec::SPEC_BYTES).is_ok_and(|p| p.is_some()) {
        return Ok(Some(name));
    }
    let labs = super::list(studio)?;
    if let Some(lab) = labs.iter().find(|l| l.id == name) {
        return Ok(Some(lab.name.clone()));
    }
    let log = notes::log::entries(studio)?;
    let names = old_names(&log, |id| labs.iter().any(|l| l.id == id));
    Ok(names.get(name).and_then(|id| labs.iter().find(|l| l.id == *id)).map(|l| l.name.clone()))
}

fn dial(dial: &Dial) -> String {
    match dial {
        Dial::Slider(r) | Dial::Stepper(r) => {
            let shown = |n: f64| spec::with_unit(n, &r.unit);
            format!("{} 到 {}，每档 {}，默认 {}", shown(r.min), shown(r.max), shown(r.step), shown(r.default))
        }
        Dial::Toggle { default } => format!("开关，默认{}", if *default { "开" } else { "关" }),
        Dial::Choice { options, default } => {
            let label = options.iter().find(|o| o.value == *default).map_or(default.as_str(), |o| &o.label);
            format!("{}，默认 {label}", options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>().join("、"))
        }
    }
}

/// 出处写成工具认的样子：`[P12]`、`[[…]]`、`PDF-35 第 14 页`
fn place(anchor: &spec::Anchor) -> String {
    let page = anchor.page.unwrap_or_default();
    match (&anchor.at, anchor.attachment, anchor.file) {
        (Some(at), ..) if Handle::parse(at).is_some() => format!("[{at}]"),
        (Some(at), ..) => at.clone(),
        (_, Some(n), _) => format!("{} 第 {page} 页", pdf_id(n as i64)),
        (_, _, Some(n)) => format!("{} 第 {page} 页", file_id(n as i64)),
        _ => String::new(),
    }
}

/// 文字版：题目、目标、参数、预设、步骤、假设、依据、快照。不拿写锁
pub(crate) fn page(studio: &Studio, name: &str) -> Result<String, LabError> {
    let text = super::part(studio, name, check::SPEC, spec::SPEC_BYTES)?.ok_or(LabError::Missing)?;
    let more = format!("完整的声明和代码用 pith_lab_read 读，name 填 {name}。\n");
    let spec = match spec::parse(&text) {
        Ok(spec) => spec,
        Err(_) => {
            let words = words(&text).ok_or_else(|| LabError::Invalid("spec.json 不是合规的 JSON，用 pith_lab_read 看。".into()))?;
            let title = if words.title.is_empty() { name } else { &words.title };
            return Ok(format!("# {title}\n\n这份声明没过检查。\n\n{}\n\n{more}", defang(&words.body)));
        }
    };
    let snaps = snap::list(studio, &spec).map_err(LabError::Failed)?;
    Ok(written(&spec, &snaps, &more))
}

fn written(spec: &Spec, snaps: &[snap::Snapshot], more: &str) -> String {
    let kind = match spec.kind {
        Kind::Tune => "调参",
        Kind::Steps => "分步",
        Kind::Rounds => "推演",
    };
    let mut out = format!("# {}\n\n小实验（{kind}）。目标：{}\n预期：{}\n", spec.title, spec.goal, spec.intent.expect);
    let mut part = |title: &str, lines: Vec<String>| if !lines.is_empty() {
        out.push_str(&format!("\n## {title}\n\n{}\n", lines.join("\n")));
    };
    part("参数", spec.params.iter().map(|p| format!("- {}：{}", p.label, dial(&p.dial))).collect());
    part("预设", spec.presets.iter().map(|p| format!("- {}：{}", p.label, spec.say(&p.values, None, None))).collect());
    part("步骤", spec.steps.iter().enumerate().map(|(i, s)| {
        let hints = if s.hints.is_empty() { String::new() } else { format!("（提示：{}）", s.hints.join("；")) };
        format!("{}. {}{hints}", i + 1, s.text)
    }).collect());
    part("假设", spec.assumptions.iter().map(|a| {
        let from = if a.from == From::Source { "原文" } else { "简化" };
        format!("- {from}：{}{}", a.text, a.anchor.map(|n| format!("（依据 {n}）")).unwrap_or_default())
    }).collect());
    part("依据", spec.anchor.iter().enumerate().map(|(i, a)| {
        let quote = if a.quote.is_empty() { String::new() } else { format!("「{}」", defang(&a.quote).split_whitespace().collect::<Vec<_>>().join(" ")) };
        format!("{}. {}{quote}", i + 1, place(a))
    }).collect());
    part("快照", snaps.iter().map(|s| format!("- `{}` {}（{}）", s.note, s.claim, spec.say(&spec.values(&s.values, s.step), s.step, s.round))).collect());
    out.push_str(&format!("\n{more}"));
    out
}
