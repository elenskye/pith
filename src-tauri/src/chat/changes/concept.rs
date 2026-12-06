//! 开概念研究：不能撤。报价和真开都走「概念研究」页同一套命令（`start_in_app`）。

use serde_json::{Value, json};

use super::{Doer, Op, Start, Started, change, plan_of, text};
use crate::AppState;
use crate::common::err;
use crate::harness::perms::{self, Plan, Spend};

fn start_of(input: &Value) -> Result<Start, String> {
    let (t, skill, chapter) = (text(input, "text"), text(input, "skill"), text(input, "chapter"));
    if t.is_empty() || skill.is_empty() || chapter.is_empty() {
        return Err("text、skill、chapter 都要写。".into());
    }
    Ok(Start { text: t, skill, chapter })
}

pub(super) fn start_plan(d: &Doer, tool: &str, input: &Value) -> Result<Plan, String> {
    let starter = d.starter.ok_or("这里开不了概念研究（只在 App 里的对话能开）。")?;
    let s = start_of(input)?;
    let spend = concept_spend(d, &starter(&s, false)?);
    let Start { text, skill, chapter } = s;
    let title = d.state.with_db(|c| Ok(crate::concept::store::texts_list(c)?.into_iter().find(|t| t.uid == text).map(|t| t.title))).ok().flatten().unwrap_or_else(|| text.clone());
    let item = change(0, crate::text::short(&title, 60), "概念研究", None, Some(format!("第 {chapter} 章 · {skill}")), &Op::Concept { text, skill, chapter });
    Ok(plan_of(tool, vec![item], Some(spend)))
}

/// 概念研究的报价配上这类活最近 24 小时已花的（账本里用途是 `concept`、`concept_search`）；账读不出当算不出要花多少
fn concept_spend(d: &Doer, q: &Started) -> Spend {
    let day = crate::agent::usage::Ledger::new(&d.state.paths.root).day_total("concept");
    Spend { usd: q.usd.filter(|_| day.is_ok()), over_budget: q.over_budget, day_usd: day.unwrap_or(0.0), what: perms::label("concept_start").into() }
}

/// 照计划做：报价变了的不开
pub(super) fn apply(d: &Doer, plan: &Plan, ops: &[Op]) -> Result<(Value, String), String> {
    let starter = d.starter.ok_or("这里开不了概念研究。")?;
    let s = match &ops[0] {
        Op::Concept { text, skill, chapter } => Start { text: text.clone(), skill: skill.clone(), chapter: chapter.clone() },
        _ => return Err("卡上的这一项不是开概念研究。".into()),
    };
    // 卡出来以后价钱、本月和 24 小时的花费都可能变了：新报价要重新问的不开，让模型重新提
    let fresh = concept_spend(d, &starter(&s, false)?);
    if plan.spend.as_ref().is_none_or(|card| fresh.changed_from(card)) {
        return Err("报价变了，没开。要开请重新调一次 concept_start。".into());
    }
    Ok((Value::Null, starter(&s, true)?.said))
}

fn quote_of(v: &Value, max: &Value, within: &Value) -> Result<Started, String> {
    let missing: Vec<String> = v["missingKeys"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    if !missing.is_empty() {
        return Err(format!("缺密钥（{}），请站主先在设置里填好。", missing.join("、")));
    }
    let mock = v["mock"].as_bool() == Some(true);
    Ok(Started { usd: if mock { Some(0.0) } else { max.as_f64() }, over_budget: !mock && within.as_bool() == Some(false), said: String::new() })
}

/// `ChatEnv::starter`（`run.rs` 造）：用「概念研究」页同一套命令，先报价，`go` 才真开（在后台跑）
pub fn start_in_app(app: &crate::AppHandle, s: &Start, go: bool) -> Result<Started, String> {
    use tauri::Manager;
    let Start { text, skill, chapter } = s;
    let state: tauri::State<AppState> = app.state();
    let (uid, title, keys) = state.with_db(|c| {
        let texts = crate::concept::store::texts_list(c)?;
        let t = texts.iter().find(|t| t.uid == *text || t.title == *text).ok_or_else(|| format!("概念研究里没有「{text}」这本书。"))?;
        let book = crate::concept::store::text_load(c, &t.uid)?;
        let unit = book.chapters().into_iter().find(|u| u.key == *chapter).map(|u| u.index).ok_or_else(|| format!("《{}》里没有编号是 {chapter} 的章。", t.title))?;
        Ok((t.uid.clone(), t.title.clone(), book.body_of(unit).map(|p| p.key.clone()).collect::<Vec<_>>()))
    })?;
    let req = serde_json::from_value(json!({ "textUid": uid, "skill": skill, "entry": "chapter", "unit": chapter, "paragraphs": keys })).map_err(err)?;
    let p = crate::concept::commands::concept_run_prepare(app.state(), app.state(), app.state(), app.state(), Some(req), None)?;
    let v = serde_json::to_value(&p).map_err(err)?;
    let mut q = quote_of(&v, &v["maxUsd"], &v["withinBudget"])?;
    if !go {
        return Ok(q);
    }
    let ticket = v["ticket"].as_u64().ok_or("报价过期了，再来一次。")?;
    crate::concept::commands::concept_run_execute(app.clone(), app.state(), app.state(), app.state(), app.state(), ticket)?;
    q.said = format!("《{title}》第 {chapter} 章的概念研究开始了，在后台跑；做完在那本书的概念研究里看。");
    Ok(q)
}
