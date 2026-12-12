//! 换预设（2.0.0 第 15 期起只换这段对话的，`conversations.preset`）：撤销 = 换回原来的（原来没换过就跟回 Picky 的；之后又换过就不撤）。

use rusqlite::Connection;
use serde_json::{Value, json};

use super::{Doer, Op, change, ops_of, plan_of, text};
use crate::AppState;
use crate::common::Tx;
use crate::harness::perms::Plan;

/// 算计划，在回滚的事务里试一遍
pub(super) fn plan(d: &Doer, input: &Value) -> Result<Plan, String> {
    let p = d.state.with_db(|c| preset_plan(d, c, input))?;
    // 试一遍：真换再回滚
    d.state.with_db(|c| {
        let tx = Tx::begin(c)?;
        for op in ops_of(&p.items)? {
            if let Op::Preset { preset, conversation, .. } = op {
                crate::chat::store::set_preset(&tx, &preset_conv(d, conversation.as_deref())?, Some(&preset))?;
            }
        }
        drop(tx);
        Ok(())
    })?;
    Ok(p)
}

/// 换的是哪段对话（卡上记着的，没记的是这一回的）
pub(super) fn preset_conv(d: &Doer, on_card: Option<&str>) -> Result<String, String> {
    on_card.filter(|u| !u.is_empty()).or(d.conversation).map(str::to_string).ok_or_else(|| "这里换不了预设：只在对话里能换。".to_string())
}

/// 这段对话这一回实际用的预设（id、名字）和这段对话换过的（没换过是 None）
pub(super) fn preset_now(c: &Connection, conv: &str) -> Result<(String, String, Option<String>), String> {
    let v = crate::chat::store::get(c, conv)?;
    let name = crate::gateway::presets::label_in(c, &v.preset_effective);
    Ok((v.preset_effective, name, v.preset))
}

/// 换预设（2.0.0 第 15 期，站主 12-05 定）：和输入框下面那个预设按钮一样，只换这段对话的（`conversations.preset`），
/// 别的对话、Picky 自己的都不动
fn preset_plan(d: &Doer, c: &Connection, input: &Value) -> Result<Plan, String> {
    let want = text(input, "preset");
    if want.is_empty() {
        return Err("preset 要写预设的名字。".into());
    }
    let setup = crate::gateway::presets::load_in(c)?;
    let p = setup.presets.iter().find(|p| p.name == want || p.id == want).ok_or_else(|| {
        let all: Vec<&str> = setup.presets.iter().map(|p| p.name.as_str()).collect();
        format!("没有叫「{want}」的预设（有：{}）。", all.join("、"))
    })?;
    let conv = preset_conv(d, None)?;
    let (using, before, raw) = preset_now(c, &conv)?;
    if using == p.id {
        return Ok(plan_of("chat_preset", Vec::new(), None));
    }
    // 换成的就是 Picky 自己的预设：存空的（跟回 Picky，`store::set_preset` 也这么存；撤销时比的是存下的）
    let to = if crate::chat::store::picky(c)?.model == p.id { String::new() } else { p.id.clone() };
    // 撤销时写回去的：这段对话原来换过的（没换过是空的，撤销时跟回 Picky 的）
    let op = Op::Preset { preset: to, from: raw.unwrap_or_default(), conversation: Some(conv) };
    Ok(plan_of("chat_preset", vec![change(0, "这段对话".into(), "预设", Some(before), Some(p.name.clone()), &op)], None))
}

/// 照计划做
pub(super) fn apply(d: &Doer, ops: &[Op]) -> Result<(Value, String), String> {
    let Op::Preset { preset, from, conversation } = &ops[0] else { return Err("卡上的这一项不是换预设。".into()) };
    let conv = preset_conv(d, conversation.as_deref())?;
    d.state.with_db(|c| crate::chat::store::set_preset(c, &conv, Some(preset)))?;
    Ok((json!({ "kind": "chat", "conversation": conv, "from": from, "to": preset }), "这段对话下一回起用新的预设。".into()))
}

/// 撤销：换回原来的
pub(super) fn undo(state: &AppState, undo: &Value) -> Result<(), String> {
    state.with_db(|c| {
        // 第 14 期换的是项目、全局那一格（没有 conversation）：那两处这一期起不再用，撤不了
        let conv = undo["conversation"].as_str().ok_or("这一步换的是以前的项目、全局的预设，现在不用了，撤不回。")?;
        let (from, to) = (undo["from"].as_str().unwrap_or(""), undo["to"].as_str().unwrap_or(""));
        if crate::chat::store::preset_of(c, conv)?.unwrap_or_default() != to {
            return Err("之后又换过预设，这一步撤不回了。".into());
        }
        // 原来那个预设后来删掉了：跟回 Picky 的（不报错）
        let from = Some(from).filter(|f| crate::gateway::presets::known_ids(c).iter().any(|k| k == f));
        crate::chat::store::set_preset(c, conv, from)
    })
}
