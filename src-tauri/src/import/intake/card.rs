//! 「要你看」：题名年份撞上已有的、联网搜索或读第一页要花钱、认不出题名，给站主的那张卡和站主的回答。

use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

use super::{COMPLETING, Got, IntakeRow, NEEDS_YOU, Next, best_title, job, row, save};
use crate::common::err;
use crate::harness::ask::{Answer, AskCard};
use crate::harness::perms::{ChangeItem, Spend};

/// 「要你看」的那张卡：和改库卡同一个样子（`ChangePanel` 直接画）
pub fn card(c: &Connection, uid: &str) -> Result<AskCard, String> {
    let j = job(c, uid)?;
    if j.status != NEEDS_YOU {
        return Err("这一行不用你看了。".into());
    }
    let ours = best_title(&j.found).unwrap_or_else(|| j.stem());
    let item = |id: &str, target: String, field: &str, before: Option<String>, after: Option<String>| ChangeItem { id: id.into(), target, field: field.into(), before, after, op: Value::Null };
    let mut card = AskCard { kind: crate::harness::perms::CHANGE.into(), tool: "intake".into(), ..Default::default() };
    match j.reason.as_deref() {
        Some("duplicate") => {
            card.title = format!("可能重复 · {}", crate::text::short(&ours, 24));
            for d in &j.found.dup {
                let t: Option<String> = c.query_row("SELECT title FROM items WHERE id = ?1", [d], |r| r.get(0)).optional().map_err(err)?.flatten();
                card.changes.push(item(&format!("merge:{d}"), format!("{}（条目 {d}）", crate::text::short(&t.unwrap_or_default(), 40)), "并进", None, Some(ours.clone())));
            }
            // 一项都不勾（「不要」）= 另起一条
        }
        Some("spend") if j.step == "search" => {
            // 一行一张卡：联网搜和读第一页一起问，金额是两样合计
            let usd = j.found.spend_usd;
            card.title = format!("联网搜、读第一页 · {}", crate::text::short(&j.label, 24));
            card.changes.push(item("search", j.label.clone(), "联网搜、读第一页", None, Some(usd_text(usd))));
            card.spend = Some(Spend { usd, what: "联网搜索补题录、读 PDF 第一页".into(), ..Default::default() });
        }
        Some("spend") => {
            let usd = j.found.spend_usd;
            card.title = format!("读第一页 · {}", crate::text::short(&j.label, 24));
            card.changes.push(item("read", j.label.clone(), "读第一页", None, Some(usd_text(usd))));
            card.spend = Some(Spend { usd, what: "读 PDF 第一页".into(), ..Default::default() });
        }
        _ => {
            // 认不出：一张普通的问题卡（写题名，或「就用文件名」）
            return Ok(AskCard {
                questions: vec![crate::harness::ask::Question {
                    question: format!("「{}」的题名", crate::text::short(&j.label, 40)),
                    header: "题名".into(),
                    multi_select: false,
                    options: vec![crate::harness::ask::Choice { label: USE_FILE_NAME.into(), description: j.stem(), preview: None }],
                }],
                ..Default::default()
            });
        }
    }
    Ok(card)
}

/// 卡上的金额：不到一分钱多写一位
fn usd_text(usd: Option<f64>) -> String {
    match usd {
        Some(u) if u < 0.01 => format!("约 ${u:.3}"),
        Some(u) => format!("约 ${u:.2}"),
        None => "算不出".into(),
    }
}

/// 认不出的卡上那一个选项
pub const USE_FILE_NAME: &str = "就用文件名";

/// 答了「要你看」：勾了就并进那条、一项不勾另起一条；勾了搜（连读）、读一次，不勾不搜不读；写的题名 / 就用文件名。答了接着做
pub fn answer(c: &Connection, uid: &str, a: &Answer, now: &str) -> Result<IntakeRow, String> {
    let mut j = job(c, uid)?;
    if j.status != NEEDS_YOU {
        return Err("这一行不用你看了。".into());
    }
    let step = match j.reason.as_deref() {
        Some("duplicate") => {
            let merge = a.checked.iter().filter_map(|k| k.strip_prefix("merge:")).filter_map(|x| x.parse::<i64>().ok()).find(|x| j.found.dup.contains(x));
            j.found.answer = Some(match merge {
                Some(x) if !a.skipped => format!("merge:{x}"),
                _ => {
                    let dup = j.found.dup.clone();
                    j.found.declined.extend(dup);
                    "new".into()
                }
            });
            "write"
        }
        Some("spend") if j.step == "search" => {
            // 勾了：搜一次、读第一页也同意了（接着搜）；不勾：两样都不做，照不读的走（不搜付费的、不读，用手里有的入库）
            let go = !a.skipped && a.checked.iter().any(|k| k == "search");
            j.found.answer = Some(if go { "search" } else { "noread" }.into());
            "search"
        }
        Some("spend") => {
            let read = !a.skipped && a.checked.iter().any(|k| k == "read");
            j.found.answer = Some(if read { "read" } else { "noread" }.into());
            if read { "model" } else { "write" }
        }
        _ => {
            let first = a.items.first();
            let use_file = first.is_some_and(|p| p.picked.iter().any(|x| x == USE_FILE_NAME));
            let typed = first.map(|p| if p.other.trim().is_empty() { p.note.trim() } else { p.other.trim() }).unwrap_or("").to_string();
            if typed.is_empty() || use_file {
                let stem = j.stem();
                j.found.file.get_or_insert_with(Got::default).fields.insert("title".into(), stem);
            } else {
                j.found.user_title = Some(typed);
            }
            "write"
        }
    };
    j.status = COMPLETING.into();
    save(c, &j, &Next::go(COMPLETING, step), now)?;
    row(c, uid)
}
