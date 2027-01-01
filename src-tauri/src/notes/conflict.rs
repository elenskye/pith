//! 改的不是他读到的那一版：现在是哪一版、谁什么时候改的、从他读的那版到现在变了哪几行。
//! 给模型的字段名各工具一样（`kind`、`target`、`rev`、`by`、`at`、`changes`），别处撞上也用这一个。
use std::collections::BTreeSet;
use std::path::Path;

use serde::Serialize;

use super::markdown::{split_head, yaml};
use super::{LogEntry, form, local_minute, log};
use crate::Studio;
use crate::project::undo;

/// 改动最多列几行、一行最多几个字
const LINES: usize = 40;
const WIDTH: usize = 300;
/// 对行的格子最多这么多，再大就整段算换掉
const CELLS: usize = 1_000_000;
/// 头部每次都变的几行，另有 `by`、`at` 说
const NOISE: [&str; 5] = ["updated:", "edits:", "client:", "model:", "families:"];

/// 改稿的读到的是哪一版（[`form::rev`]）
#[derive(Clone, Copy)]
pub(crate) enum Seen<'a> {
    /// 程序自己改的，不核
    Unasked,
    /// 工具交来的：没带、对不上都不写。`drop` 是合并时被并掉的那篇的
    Tool { rev: Option<&'a str>, drop: Option<&'a str> },
}

impl<'a> Seen<'a> {
    pub(crate) fn tool(rev: Option<&'a str>, drop: Option<&'a str>) -> Self {
        Self::Tool { rev: given(rev), drop: given(drop) }
    }
}

/// 工具参数里的 rev：空白的就是没带
pub(crate) fn given(rev: Option<&str>) -> Option<&str> {
    rev.map(str::trim).filter(|rev| !rev.is_empty())
}

#[derive(Debug, Serialize)]
pub(crate) struct Conflict {
    pub(crate) kind: &'static str,
    pub(crate) target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) path: Option<String>,
    /// 现在这一版
    pub(crate) rev: String,
    pub(crate) by: String,
    pub(crate) at: String,
    /// 从他读的那版到现在：`-` 开头是没了的，`+` 开头是新的。没带 rev、找不到那一版是 null
    pub(crate) changes: Option<Vec<String>>,
    /// 不留旧版、比不出变了哪几行的（文献条目）：现在的内容，和要写的差在哪
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) now: Option<serde_json::Value>,
    /// 一次改几样时别的也对不上的
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) also: Vec<Conflict>,
    /// 带了 rev，只是对不上
    #[serde(skip)]
    pub(crate) given: bool,
    /// 为什么没写
    #[serde(skip)]
    pub(crate) why: String,
}

impl Conflict {
    /// 调用方持有写锁。`target` 给人认的编号，`file` 是盘上那份、`text` 是它现在的字；`folder` 是拍快照的文件夹
    pub(crate) fn of(data: &Path, studio: &Studio, folder: &Path, target: &str, file: &Path, text: &str, seen: Option<&str>) -> Self {
        let path = studio.rel(file).unwrap_or_default();
        let entries = log::entries(studio).unwrap_or_default();
        let (by, at) = author(&entries, &path, file, text);
        Self {
            kind: "conflict",
            target: target.into(),
            rev: form::rev(text),
            by,
            at,
            changes: seen.and_then(|seen| earlier(data, studio, folder, &entries, target, &path, seen)).map(|old| changed(&old, text)),
            now: None,
            also: Vec::new(),
            given: seen.is_some(),
            why: if seen.is_some() { format!("{target} 后来又改过，没有写。") } else { "改已有的要带 rev，没有写。".into() },
            path: Some(path),
        }
    }

    /// 没带、对不上的交回冲突；对得上、程序自己改的是 `None`
    pub(super) fn check(data: &Path, studio: &Studio, (target, file, text): (&str, &Path, &str), seen: Option<&str>) -> Option<Self> {
        (seen != Some(form::rev(text).as_str())).then(|| Self::of(data, studio, &studio.notes(), target, file, text, seen))
    }

    /// 核对时还对得上、写的那一刻才发现变了：`read` 是（目标, 文件, 读到的字），变了的都列上。一份都没变是 `None`
    pub(crate) fn raced(data: &Path, studio: &Studio, folder: &Path, reason: &str, read: &[(&str, &Path, &str)]) -> Option<Self> {
        let mut off = read.iter().filter_map(|(target, file, was)| {
            let now = std::fs::read_to_string(file).ok().filter(|now| now != was)?;
            let mut one = Self::of(data, studio, folder, target, file, &now, None);
            (one.changes, one.given, one.why) = (Some(changed(was, &now)), true, reason.to_string());
            Some(one)
        });
        let mut first = off.next()?;
        first.also = off.collect();
        Some(first)
    }

    /// 给模型看的第一段；改了哪几行由调用方另列
    pub(crate) fn message(&self) -> String {
        let mut out = self.why.clone();
        for one in std::iter::once(self).chain(&self.also) {
            out.push_str(&format!("{} 现在的 rev 是 `{}`，{} 改于 {}。", one.target, one.rev, one.by, one.at));
            if one.given && one.changes.is_none() && one.now.is_none() {
                out.push_str("找不到你读的那版，比不出改了哪几行。");
            }
        }
        out
    }
}

/// 现在这版是谁写的：先找日志里写成它的那一条；记过这份、却没有这一版的是在 Pith 外面改的；日志里没有它的看头部
fn author(entries: &[LogEntry], path: &str, file: &Path, text: &str) -> (String, String) {
    let who = |client: &str, model: &str| if model.is_empty() { client.to_string() } else { format!("{client} · {model}") };
    let local = |at: &str| local_minute(at).unwrap_or_else(|_| at.to_string());
    let now = Some(crate::kb::index::sig(text));
    if let Some(entry) = entries.iter().rev().find(|e| e.hashes.get(path) == Some(&now)) {
        let by = match entry.action.as_str() {
            "undo" => "Pith 里的撤回".into(),
            "fill" => "站主".into(),
            _ => who(&entry.client, &entry.model),
        };
        return (by, local(&entry.at));
    }
    if !entries.iter().any(|e| e.hashes.contains_key(path))
        && let Some(fields) = split_head(text).ok().and_then(|(head, _)| yaml(head).ok())
        && let (Some(client), Some(at)) = (fields["client"].as_str(), fields["updated"].as_str())
    {
        return (who(client, fields["model"].as_str().unwrap_or_default()), at.into());
    }
    let at = file.metadata().and_then(|m| m.modified()).map(|t| local(&crate::text::iso_of(t))).unwrap_or_default();
    ("Pith 以外（站主或本机的程序）".into(), at)
}

/// 他手里那一版的原文：从早先拍的快照里按散列找，改过名的连旧名一起找
fn earlier(data: &Path, studio: &Studio, folder: &Path, entries: &[LogEntry], target: &str, path: &str, seen: &str) -> Option<String> {
    let sig = u64::from_str_radix(seen, 16).ok()? as i64;
    let inside = format!("{}/", studio.rel(folder)?);
    let mut names = BTreeSet::from([path]);
    for entry in entries.iter().filter(|e| e.note.as_deref() == Some(target)) {
        names.extend(entry.hashes.iter().filter(|(_, hash)| hash.is_none()).map(|(name, _)| name.as_str()));
    }
    let names: Vec<&str> = names.into_iter().filter_map(|name| name.strip_prefix(&inside)).collect();
    undo::earlier_text(data, folder, &names, sig)
}

/// 两版之间变了哪几行：空行和头部每次都变的不算，太多的只列前面的
fn changed(old: &str, now: &str) -> Vec<String> {
    let lines = |text: &str| -> Vec<String> {
        let (head, body) = split_head(text).unwrap_or(("", text));
        head.lines().filter(|l| !NOISE.iter().any(|key| l.starts_with(key))).chain(body.lines())
            .map(str::trim_end).filter(|l| !l.is_empty()).map(str::to_string).collect()
    };
    let (old, now) = (lines(old), lines(now));
    let front = old.iter().zip(&now).take_while(|(a, b)| a == b).count();
    let back = old[front..].iter().rev().zip(now[front..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[front..old.len() - back], &now[front..now.len() - back]);
    let wide = b.len() + 1;
    // 从后往前算最长的共同几行；太大的不算，整段当换掉
    let fits = (a.len() + 1).saturating_mul(wide) <= CELLS;
    let mut same = vec![0u32; if fits { (a.len() + 1) * wide } else { 0 }];
    if fits {
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                same[i * wide + j] = if a[i] == b[j] { same[(i + 1) * wide + j + 1] + 1 } else { same[(i + 1) * wide + j].max(same[i * wide + j + 1]) };
            }
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() || j < b.len() {
        if fits && i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
        } else if i < a.len() && (!fits || j == b.len() || same[(i + 1) * wide + j] >= same[i * wide + j + 1]) {
            out.push(format!("-{}", crate::text::short(&a[i], WIDTH)));
            i += 1;
        } else {
            out.push(format!("+{}", crate::text::short(&b[j], WIDTH)));
            j += 1;
        }
    }
    if out.len() > LINES {
        let more = out.len() - LINES;
        out.truncate(LINES);
        out.push(format!("…还有 {more} 行"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::changed;

    #[test]
    fn changed_lines_skip_bookkeeping_and_stay_short() {
        let text = |edits: u32, body: &str| format!("---\nclaim: 甲\nupdated: 第 {edits} 次\nedits: {edits}\n---\n\n{body}\n");
        assert_eq!(changed(&text(1, "一\n二\n三"), &text(2, "一\n\n贰\n三\n四")), ["-二", "+贰", "+四"]);
        assert!(changed(&text(1, "一"), &text(2, "一\n")).is_empty());
        // 正文里自己写的 updated 也是正文
        assert_eq!(changed(&text(1, "updated: 周一"), &text(1, "updated: 周二")), ["-updated: 周一", "+updated: 周二"]);
        let many: String = (0..90).map(|n| format!("第 {n} 行\n")).collect();
        let out = changed("", &many);
        assert_eq!((out.len(), out.last().unwrap().as_str()), (41, "…还有 50 行"));
        // 太大的不逐行对，也得出结果
        let big = |tag: &str| (0..1100).map(|n| format!("{tag}{n}\n")).collect::<String>();
        assert!(changed(&big("甲"), &big("乙"))[0].starts_with("-甲"));
    }
}
