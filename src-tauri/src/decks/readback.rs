//! 按节连续读回，所有未读完的游标随记录保存。
use std::collections::BTreeMap;
use engine_core::call::{Ctx, Files, LocalHost, ToolError};

use super::{record::{self, Reading}, *};

#[derive(Debug, Default)]
pub(crate) struct ReadbackArgs {
    pub(crate) version: Option<u64>,
    pub(crate) limit: Option<usize>,
    pub(crate) after: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct ReadbackOut {
    pub(crate) text: String,
    pub(crate) data: Value,
}

struct MemFiles { original: Vec<u8>, user: Vec<u8> }

impl Files for MemFiles {
    fn read(&self, path: &str) -> Result<Vec<u8>, ToolError> {
        match path {
            "original.pptx" => Ok(self.original.clone()),
            "file.pptx" => Ok(self.user.clone()),
            _ => Err(ToolError::of("not_found")),
        }
    }
}

/// 读回放不进这次对话的单份上限（每节只列 1 条也放不下）：没记读完
pub(crate) const TOO_LONG: &str = "读回结果太长，这个模型一次收不下，没记读完：换上下文大的模型再读。";

#[cfg(test)]
pub(crate) fn run(studio: &Studio, deck: &str, args: &ReadbackArgs, cancel: &Cancel) -> Result<ReadbackOut, Rejected> {
    read(studio, deck, args, cancel, || !cancel.is_cancelled())
}

pub(crate) fn read(
    studio: &Studio, deck: &str, args: &ReadbackArgs, cancel: &Cancel, deliver: impl FnOnce() -> bool,
) -> Result<ReadbackOut, Rejected> {
    if args.version == Some(0) || args.limit == Some(0) { return Err(Rejected::Invalid); }
    let name = name_arg(deck)?;
    let _guard = DeckGuard::take(studio, name, Some(cancel))?;
    let (name, dir, _) = folder(studio, name, false)?;
    let mut state = DeckState::new(&dir)?;
    let (mut record, mut notices) = record::load(studio, &dir, &name, None, false)?;
    state.refresh()?;
    let (version, file) = version_file(&dir, &name, args.version)?.ok_or(Rejected::Missing)?;
    let path = dir.join(&file);
    let user = read_file(&path)?.ok_or(Rejected::Missing)?;
    let user_sha = sha(&user);
    let (original, original_notices) = gate::original(&dir, &name, &mut record, (version, &file), &user, cancel, Some(&state))?;
    notices.extend(original_notices);
    let original_sha = sha(&original);
    if let Some(v) = record.get_mut(version)
        && v.reading.as_ref().is_some_and(|r| r.original_sha != original_sha || r.user_sha != user_sha)
    {
        v.reading = None;
    }
    state.save(&record)?;
    let entry = record.get_mut(version).unwrap();
    let mut next = BTreeMap::new();
    let mut tool_args = json!({"original": "original.pptx", "file": "file.pptx"});
    if let Some(limit) = args.limit { tool_args["limit"] = json!(limit); }
    let mut section = None;
    if let Some(after) = &args.after {
        let reading = entry.reading.as_ref().filter(|r| r.original_sha == original_sha && r.user_sha == user_sha)
            .ok_or_else(|| Rejected::Refused("稿件或续取位置已变，请从头读回。".into()))?;
        next = reading.next.clone();
        let key = next.iter().find(|(_, cursor)| *cursor == after).map(|(key, _)| key.clone())
            .ok_or_else(|| Rejected::Refused("请用 data.next 里的续取位置。".into()))?;
        next.remove(&key);
        section = Some(key);
        tool_args["after"] = json!(after);
    }
    let host = LocalHost::default();
    let mem = MemFiles { original, user };
    let ctx = Ctx { files: &mem, ..host.ctx(cancel) };
    let mut out = engine_ppt::tools::call("ppt_readback", &tool_args, &ctx).map_err(|e| {
        if matches!(e.kind.as_str(), "bad_args" | "invalid_args") { Rejected::Invalid }
        else { Rejected::Refused(format!("{} {} 在 PowerPoint 里修好存一遍，或另起一份新稿。", e.message, e.hint)) }
    })?;
    #[cfg(test)]
    super::tests::readback_override(&mut out.data);
    let following: BTreeMap<String, String> = serde_json::from_value(out.data["next"].clone())
        .map_err(|_| Rejected::Failed("读回的 data.next 格式有误。".into()))?;
    if following.iter().any(|(k, cursor)| section.as_ref().is_some_and(|s| s != k)
        || !engine_ppt::readback::SECTIONS.iter().any(|(s, _)| s == k)
        || !cursor.starts_with(&format!("{k}:"))) {
        return Err(Rejected::Failed("读回的 data.next 格式有误。".into()));
    }
    next.extend(following);
    if next.is_empty() {
        entry.reading = None;
        if out.data["same_content"] == true { entry.same_as = Some(user_sha); }
        else { entry.read_back = Some(user_sha); }
    } else {
        entry.reading = Some(Reading { original_sha, user_sha, next: next.clone() });
    }
    let mut text = String::new();
    let incomplete: Vec<String> = serde_json::from_value(out.data["incomplete"].clone())
        .map_err(|_| Rejected::Failed("读回的 incomplete 格式有误。".into()))?;
    if !incomplete.is_empty() {
        text.push_str(&format!("以下地方没读全，先告诉站主：{}\n", incomplete.join("、")));
    }
    text.push_str(&format!("【v{version} · {file}】\n"));
    if crate::chat::opened::open_in_office(&path) { text.push_str("正开着，存的可能不是最新的。\n"); }
    for notice in notices { text.push_str(&format!("{notice}\n")); }
    text.push_str(&out.text);
    if !next.is_empty() {
        text.push_str("\n\n尚未读完的节：");
        for (key, cursor) in &next { text.push_str(&format!("\n- {key}：{cursor}")); }
    }
    if next.is_empty() {
        for v in &mut record.versions {
            if v.missed_base == Some(version) { v.missed_base = None; }
        }
    }
    if !crate::harness::clear::fits(&text) { return Err(Rejected::Refused(TOO_LONG.into())); }
    out.data["next"] = json!(next);
    out.data["version"] = json!(version);
    out.data["file"] = json!(format!("Decks/{name}/{file}"));
    if !deliver() {
        return Err(Rejected::Failed("已取消。".into()));
    }
    state.save(&record)?;
    Ok(ReadbackOut { text, data: out.data })
}
