//! 知识库的几项：撤销 = 从那个库里移出（原来就在别的库里的放回去，新种的这一份材料删掉；原件——网页快照、本机文件——不动）、阶段改回。

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::{Doer, Op, change, ints, ops_of, plan_of, stage_name, text};
use crate::AppState;
use crate::common::{Tx, err};
use crate::harness::perms::Plan;

/// 算计划，在回滚的事务里试一遍
pub(super) fn plan(d: &Doer, tool: &str, input: &Value) -> Result<Plan, String> {
    let p = d.state.with_db(|c| kb_plan(d, c, tool, input))?;
    // 试一遍：放进、改阶段真做再回滚；文件读出来看认不认得；网址不取（要联网、可能花钱，真做时才取），只看库在不在。
    // 种文件不在这里试种：种的时候图、书的对照要写到磁盘上（事务管不到），只在真做时种
    let ops = ops_of(&p.items)?;
    let ready = prepare_kb(d, &ops, false)?;
    let only_check: Vec<Ready> = ops.iter().zip(ready).map(|(o, r)| if matches!(o, Op::KbFile { .. }) { Ready::Nothing } else { r }).collect();
    let checks: Vec<Op> = ops.iter().map(|o| match o {
        Op::KbFile { kb, .. } => Op::KbUrl { kb: kb.clone(), url: String::new() },
        o => o.clone(),
    }).collect();
    d.state.with_db(|c| {
        let tx = Tx::begin(c)?;
        run_kb_in(&tx, &d.state.paths.root, &checks, &only_check, &crate::text::now_iso())?;
        drop(tx);
        Ok(())
    })?;
    Ok(p)
}

/// 知识库：名字（或 uid）→ uid、名字。「暂存箱」删掉了也认（真做时再建）
fn kb_named(c: &Connection, name: &str) -> Result<(String, String), String> {
    let name = name.trim();
    let kbs = crate::kb::store::kbs_list(c)?;
    if let Some(k) = kbs.iter().find(|k| k.name == name || k.uid == name) {
        return Ok((k.uid.clone(), k.name.clone()));
    }
    if name == crate::kb::store::INBOX {
        return Ok((String::new(), name.into()));
    }
    let all: Vec<&str> = kbs.iter().map(|k| k.name.as_str()).collect();
    Err(format!("没有叫「{name}」的知识库（有：{}）。", if all.is_empty() { "还没有".to_string() } else { all.join("、") }))
}

/// 材料号 → （uid, 标题, 阶段, 在哪几个库）
fn material_of(c: &Connection, id: i64) -> Result<(String, String, i64, Vec<String>), String> {
    let uid: String = c.query_row("SELECT uid FROM kb_materials WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| format!("知识库里没有材料 {id}。"))?;
    let m = crate::kb::store::material_get(c, &uid)?;
    Ok((uid, format!("{}（材料 {id}）", crate::text::short(&m.title, 40)), m.stage, m.kbs))
}

fn kb_plan(d: &Doer, c: &Connection, tool: &str, input: &Value) -> Result<Plan, String> {
    let mut items = Vec::new();
    match tool {
        "kb_add" => {
            let (kb, kb_name) = kb_named(c, &text(input, "kb"))?;
            let (url, path) = (text(input, "url"), text(input, "path"));
            match (url.is_empty(), path.is_empty()) {
                (false, true) => {
                    if !(url.starts_with("https://") || url.starts_with("http://")) {
                        return Err("url 只收 http(s) 的网址。".into());
                    }
                    items.push(change(0, crate::text::short(&url, 80), "知识库", None, Some(kb_name), &Op::KbUrl { kb, url }));
                }
                (true, false) => {
                    let files = d.files.ok_or("path 只在项目里的对话能用；网址写在 url。")?;
                    let real = files.resolve(&path)?;
                    if !real.is_file() {
                        return Err(format!("{path} 不是一个文件。"));
                    }
                    let name = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if crate::kb::files::Format::of(&name).is_none() {
                        return Err(format!("{name} 这种文件知识库收不了。"));
                    }
                    items.push(change(0, files.rel(&real), "知识库", None, Some(kb_name), &Op::KbFile { kb, path: real.to_string_lossy().into_owned() }));
                }
                _ => return Err("url、path 写一样（一次一份）。".into()),
            }
        }
        "kb_place" => {
            let (kb, kb_name) = kb_named(c, &text(input, "kb"))?;
            let ids = ints(input, "materials");
            if ids.is_empty() {
                return Err("materials 要写至少一个材料号。".into());
            }
            for id in ids {
                let (uid, t, _, kbs) = material_of(c, id)?;
                if !kb.is_empty() && kbs.contains(&kb) {
                    continue;
                }
                let n = items.len();
                items.push(change(n, t, "知识库", None, Some(kb_name.clone()), &Op::KbPlace { material: uid, kb: kb.clone() }));
            }
        }
        "kb_stage" => {
            let to = input["stage"].as_i64().filter(|s| (0..=2).contains(s)).ok_or("stage 写 0、1、2。")?;
            let ids = ints(input, "materials");
            if ids.is_empty() {
                return Err("materials 要写至少一个材料号。".into());
            }
            for id in ids {
                let (uid, t, from, _) = material_of(c, id)?;
                if from == to {
                    continue;
                }
                let n = items.len();
                items.push(change(n, t, "阶段", Some(stage_name(from)), Some(stage_name(to)), &Op::KbStage { material: uid, from, to }));
            }
        }
        _ => unreachable!(),
    }
    Ok(plan_of(tool, items, None))
}

/// 照计划做
pub(super) fn apply(d: &Doer, ops: &[Op]) -> Result<(Value, String), String> {
    let ready = prepare_kb(d, ops, true)?;
    let now = crate::text::now_iso();
    let steps = d.state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let s = run_kb_in(&tx, &d.state.paths.root, ops, &ready, &now)?;
        tx.commit()?;
        Ok(s)
    })?;
    (d.planted)();
    Ok(if steps.is_empty() { (Value::Null, "已经在那个库里了，没改。".into()) } else { (json!({ "kind": "kb", "steps": steps }), String::new()) })
}

/// 放进一个库之前记下的：撤销时知道是新种的、还是原来在暂存箱里
struct KbBefore {
    max: i64,
    inbox: Option<(i64, String)>,
    in_inbox: BTreeSet<i64>,
    in_kb: BTreeSet<i64>,
}

fn members(c: &Connection, kb: i64) -> Result<BTreeSet<i64>, String> {
    let mut st = c.prepare("SELECT material_id FROM kb_members WHERE kb_id = ?1").map_err(err)?;
    st.query_map([kb], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

fn kb_row(c: &Connection, uid: &str) -> Result<i64, String> {
    c.query_row("SELECT id FROM knowledge_bases WHERE uid = ?1", [uid], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| "这个知识库不在了。".to_string())
}

fn kb_before(c: &Connection, kb: &str) -> Result<KbBefore, String> {
    let max: i64 = c.query_row("SELECT COALESCE(MAX(id), 0) FROM kb_materials", [], |r| r.get(0)).map_err(err)?;
    let inbox = match crate::kb::store::inbox_id(c)? {
        Some(id) => Some((id, c.query_row("SELECT uid FROM knowledge_bases WHERE id = ?1", [id], |r| r.get(0)).map_err(err)?)),
        None => None,
    };
    let in_inbox = match &inbox {
        Some((id, _)) => members(c, *id)?,
        None => BTreeSet::new(),
    };
    Ok(KbBefore { max, inbox, in_inbox, in_kb: members(c, kb_row(c, kb)?)? })
}

/// 放进去以后：撤销这一步怎么做（本来就在这个库里的不用撤）
fn unlink_step(c: &Connection, b: &KbBefore, kb: &str, uid: &str) -> Result<Option<Value>, String> {
    let id: i64 = c.query_row("SELECT id FROM kb_materials WHERE uid = ?1", [uid], |r| r.get(0)).map_err(err)?;
    if b.in_kb.contains(&id) {
        return Ok(None);
    }
    let restore = b.inbox.as_ref().filter(|(i, _)| b.in_inbox.contains(&id) && kb_row(c, kb).ok() != Some(*i)).map(|(_, u)| u.clone());
    Ok(Some(json!({ "op": "unlink", "material": uid, "kb": kb, "fresh": id > b.max, "restore": restore })))
}

fn kb_uid(c: &Connection, kb: &str) -> Result<String, String> {
    if kb.is_empty() { crate::kb::store::inbox_ensure(c, &crate::text::now_iso()) } else { Ok(kb.to_string()) }
}

/// 知识库的几项在库的锁外面先备好的：网址取回的那一页、读好的文件
enum Ready {
    Page(i64),
    File(Box<crate::kb::files::Read>),
    Nothing,
}

/// 先备好（取网页、读文件都在库的锁和事务外面）。`real = false` 是试一遍：网址不取（要联网、可能花钱），
/// 文件读出来看认不认得，不存进文件库
fn prepare_kb(d: &Doer, ops: &[Op], real: bool) -> Result<Vec<Ready>, String> {
    let mut out = Vec::new();
    let mut backed = false;
    for op in ops {
        out.push(match op {
            Op::KbUrl { url, .. } if real => {
                // 这段对话取回过的用那一份；没有就取回
                let known: Option<i64> = match d.conversation {
                    Some(conv) => d.state.with_db(|c| {
                        c.query_row(
                            "SELECT w.id FROM web_pages w JOIN conversations v ON v.id = w.conversation_id WHERE v.uid = ?1 AND (w.url = ?2 OR w.final_url = ?2) ORDER BY w.id DESC LIMIT 1",
                            params![conv, url],
                            |r| r.get(0),
                        )
                        .optional()
                        .map_err(err)
                    })?,
                    None => None,
                };
                Ready::Page(match known {
                    Some(p) => p,
                    None => (d.fetch)(url)?,
                })
            }
            Op::KbFile { path, .. } => {
                let r = crate::kb::files::read(std::path::Path::new(path))?;
                if real {
                    crate::kb::files::store_at(&d.state.paths.root).put(&r.bytes, &r.ext)?;
                    // 书（EPUB）照解析成文本的规矩先做一份「导入前」备份（要在事务外面）
                    if r.book.is_some() && !backed {
                        d.state.with_db(|c| crate::import::backup_before(c, &d.state.paths.backups))?;
                        backed = true;
                    }
                }
                Ready::File(Box::new(r))
            }
            _ => Ready::Nothing,
        });
    }
    Ok(out)
}

/// 知识库的几项（在调用方的事务里，一批要么都做、要么都不做）：交回撤销的几步。试一遍时网址那一项只看库在不在
fn run_kb_in(c: &Connection, root: &std::path::Path, ops: &[Op], ready: &[Ready], now: &str) -> Result<Vec<Value>, String> {
    let mut steps = Vec::new();
    for (op, r) in ops.iter().zip(ready) {
        match (op, r) {
            (Op::KbUrl { kb, .. }, Ready::Page(page)) => {
                let kb = kb_uid(c, kb)?;
                let b = kb_before(c, &kb)?;
                let (m, _) = crate::kb::store::plant_web(c, *page, &kb, now)?;
                steps.extend(unlink_step(c, &b, &kb, &m.uid)?);
            }
            (Op::KbUrl { kb, .. }, _) => {
                kb_row(c, &kb_uid(c, kb)?)?;
            }
            (Op::KbFile { kb, .. }, Ready::File(read)) => {
                let kb = kb_uid(c, kb)?;
                let b = kb_before(c, &kb)?;
                let p = crate::kb::files::plant(c, root, read, &kb, now)?;
                let m = p.material.ok_or_else(|| p.error.unwrap_or_else(|| "没种进去。".into()))?;
                steps.extend(unlink_step(c, &b, &kb, &m.uid)?);
            }
            (Op::KbPlace { material, kb }, _) => {
                let kb = kb_uid(c, kb)?;
                let b = kb_before(c, &kb)?;
                crate::kb::store::material_link(c, material, &kb, now)?;
                steps.extend(unlink_step(c, &b, &kb, material)?);
            }
            (Op::KbStage { material, from, to }, _) => {
                let m = crate::kb::store::material_get(c, material)?;
                crate::kb::store::material_update(c, material, &m.title, &m.body, *to, now)?;
                steps.push(json!({ "op": "stage", "material": material, "from": from, "to": to }));
            }
            _ => return Err("卡上的这一项不是知识库的改动。".into()),
        }
    }
    Ok(steps)
}

/// 撤销：倒着撤每一步
pub(super) fn undo(state: &AppState, undo: &Value) -> Result<(), String> {
    state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let steps = undo["steps"].as_array().cloned().unwrap_or_default();
        for s in steps.iter().rev() {
            kb_undo(&tx, s)?;
        }
        tx.commit()
    })
}

fn kb_undo(c: &Connection, s: &Value) -> Result<(), String> {
    let material = s["material"].as_str().unwrap_or("");
    let exists: bool = c.query_row("SELECT COUNT(*) FROM kb_materials WHERE uid = ?1", [material], |r| r.get::<_, i64>(0)).map_err(err)? > 0;
    match s["op"].as_str() {
        // 报告移出知识库（哪个库都不要了；报告本身留着）
        Some("drop") => {
            if exists {
                crate::kb::store::material_remove(c, material, None)?;
            }
            Ok(())
        }
        Some("stage") => {
            if !exists {
                return Err("那份材料不在了，撤不回。".into());
            }
            let m = crate::kb::store::material_get(c, material)?;
            if Some(m.stage) != s["to"].as_i64() {
                return Err("之后又改过阶段，这一步撤不回了。".into());
            }
            crate::kb::store::material_update(c, material, &m.title, &m.body, s["from"].as_i64().unwrap_or(0), &crate::text::now_iso()).map(|_| ())
        }
        Some("unlink") => {
            if !exists {
                return Ok(());
            }
            let kb = s["kb"].as_str().unwrap_or("");
            let kb_alive = c.query_row("SELECT COUNT(*) FROM knowledge_bases WHERE uid = ?1", [kb], |r| r.get::<_, i64>(0)).map_err(err)? > 0;
            if s["fresh"].as_bool() == Some(true) {
                // 这一步新种的：只从这个库里移出；后来又放进了别的库的留着，哪个库都没有了才删这份材料（原件——网页快照、本机文件——不动）
                if kb_alive {
                    return crate::kb::store::material_remove(c, material, Some(kb));
                }
                let left: i64 = c.query_row("SELECT COUNT(*) FROM kb_members b JOIN kb_materials m ON m.id = b.material_id WHERE m.uid = ?1", [material], |r| r.get(0)).map_err(err)?;
                return if left == 0 { crate::kb::store::material_remove(c, material, None) } else { Ok(()) };
            }
            let now = crate::text::now_iso();
            if let Some(inbox) = s["restore"].as_str()
                && c.query_row("SELECT COUNT(*) FROM knowledge_bases WHERE uid = ?1", [inbox], |r| r.get::<_, i64>(0)).map_err(err)? > 0
            {
                crate::kb::store::material_link(c, material, inbox, &now)?;
            }
            // 移出以后哪个库都没有它了：放回暂存箱，不删
            let others: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM kb_members b JOIN kb_materials m ON m.id = b.material_id JOIN knowledge_bases k ON k.id = b.kb_id WHERE m.uid = ?1 AND k.uid != ?2",
                    params![material, kb],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if others == 0 {
                let inbox = crate::kb::store::inbox_ensure(c, &now)?;
                if inbox == kb {
                    return Ok(());
                }
                crate::kb::store::material_link(c, material, &inbox, &now)?;
            }
            if !kb_alive {
                return Ok(());
            }
            crate::kb::store::material_remove(c, material, Some(kb))
        }
        _ => Err("这一步不能撤销。".into()),
    }
}
