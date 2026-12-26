//! 给模型看的对话和存下的回答：由存下的消息拼出给模型看的对话（站主那一条用当时发出去的样子 `sent`，Pith 那一条用存下的
//! `transcript`，原样重放、只往后追加，缓存才命中；演示的回答——1.0.x 的 `mock: true`——不放进去），回答写成存下的 body。

use serde_json::{Value, json};

use super::store::{self, Conversation};
use super::{evidence, refs};
use crate::gateway::{Message, Part, Role as Who};
use crate::harness::confront::Rebuttal;
use crate::harness::{Outcome, prompt};
use crate::kb::cite::{self, Cite};

/// 从第几条起还原样发给模型：压缩过的是最后一份摘要盖到的后面
pub(super) fn kept_from(conv: &Conversation) -> usize {
    conv.summaries.last().and_then(|s| conv.messages.iter().position(|m| m.id == s.upto_id)).map_or(0, |i| i + 1)
}

/// 由存下的消息拼出给模型看的对话（看着的那一支）。站主连着说的几句并成一条（几家都认），开头不是站主的去掉。
/// 压缩过的（2.0.0 第 10 期）：盖到的那几回换成最后一份摘要的整块，放在头一条站主的消息里，后面照旧
pub fn history(conv: &Conversation) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::new();
    let from = kept_from(conv);
    if let Some(s) = conv.summaries.last().filter(|_| from > 0) {
        out.push(Message::user(s.block.clone()));
    }
    for m in &conv.messages[from..] {
        if m.author == "you" {
            let text = m.body.get("sent").or_else(|| m.body.get("text")).and_then(Value::as_str).unwrap_or("").trim();
            if text.is_empty() {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.role == Who::User => last.parts.push(Part::Text { text: text.into() }),
                _ => out.push(Message::user(text)),
            }
            if let Some(last) = out.last_mut() {
                last.parts.extend(refs::of_message(m).into_iter().filter_map(|r| r.image.map(|image| Part::Image { image })));
            }
        } else if let Some(turns) = m.body.get("transcript").and_then(|t| serde_json::from_value::<Vec<Message>>(t.clone()).ok()) {
            for t in turns {
                match (out.last_mut(), t.role) {
                    // 上一回停在工具结果（问题卡）、这一回又从站主开始：并成一条
                    (Some(last), Who::User) if last.role == Who::User => last.parts.extend(t.parts),
                    _ => out.push(t),
                }
            }
        } else if !m.body.get("mock").and_then(Value::as_bool).unwrap_or(false) {
            // 技能流程留下的（没有 transcript）：只留文字
            let text = m.body.get("paragraphs").and_then(Value::as_array).map(|ps| ps.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n")).unwrap_or_default();
            if !text.trim().is_empty() {
                out.push(Message { role: Who::Assistant, parts: vec![Part::Text { text }] });
            }
        }
    }
    while out.first().is_some_and(|m| m.role != Who::User) {
        out.remove(0);
    }
    out
}

/// 站主这一句存成什么样：`text` 给人看，`sent` 是发给模型的（带今天几号；项目里的对话带项目的环境；
/// 用了斜杠命令的，前面加一段固定的指示）。`data` 是数据目录（项目默认建在哪要用）
#[cfg(test)]
pub fn you_body(c: &rusqlite::Connection, data: &std::path::Path, conv: &Conversation, text: &str, today: &str, command: Option<&str>) -> Result<Value, String> {
    you_body_with(c, data, conv, text, today, command, None, &[])
}

/// 站主这一句前面放上激活的结果（3.2.0 第 2 期）：一句只做一次，写进 `sent`（界面看的 `text` 不变；重答、接着写都照存下的发，
/// 缓存不变），系统提示不动。Pith 自己的命令（`/init` 这些）、空的不做；什么都没找到、出错了就不放，不挡回答。
/// 最多等 `activate::BUDGET`；站主点了停止（`stop`）就不要这次的结果，什么都不写
pub fn activate_last(state: &crate::AppState, conv: &str, stop: &std::sync::atomic::AtomicBool) {
    use std::sync::atomic::Ordering;
    let last = state.with_db(|c| {
        let conv = store::get(c, conv)?;
        Ok(conv.messages.last().filter(|m| m.author == "you" && m.body.get("activated").is_none()).map(|m| (m.id, m.body.clone())))
    });
    let Ok(Some((id, mut body))) = last else { return };
    let text = body["text"].as_str().unwrap_or("").trim().to_string();
    let command = body["command"].as_str().is_some_and(|c| crate::project::context::COMMANDS.contains(&c));
    body["activated"] = json!(true);
    if !text.is_empty() && !command {
        let today = crate::text::local_day(&crate::text::now_iso());
        let until = std::time::Instant::now() + crate::activate::BUDGET;
        let found = match crate::activate::studio_until(state, until) {
            Some(studio) => crate::activate::activate(state, &studio, &state.local(), &text, crate::activate::LIMIT, &today, until),
            None => Err("库锁到点还没空出来".into()),
        };
        match found {
            Ok(found) => {
                if let Some(block) = crate::activate::render(&found, crate::activate::Reader::Chat) {
                    let sent = body["sent"].as_str().unwrap_or(&text).to_string();
                    body["sent"] = json!(format!("{block}\n\n{sent}"));
                }
            }
            Err(e) => eprintln!("激活没做成：{e}"),
        }
    }
    if stop.load(Ordering::SeqCst) {
        return;
    }
    let saved = state.with_db(|c| {
        let tx = crate::common::Tx::begin(c)?;
        store::set_body(&tx, id, &body, &crate::text::now_iso())?;
        tx.commit()
    });
    if let Err(e) = saved {
        eprintln!("激活的结果存不进：{e}");
    }
}

/// 同上；`env` 是在库的锁外面拼好的项目环境（要跑 git，`project::context::env_note`）。没给就在这里拼（测试）
#[allow(clippy::too_many_arguments)]
pub fn you_body_with(c: &rusqlite::Connection, data: &std::path::Path, conv: &Conversation, text: &str, today: &str, command: Option<&str>, env: Option<&str>, refs: &[refs::Ref]) -> Result<Value, String> {
    let project = match &conv.project {
        Some(p) => crate::project::store::find(c, p)?,
        None => None,
    };
    let env = project.as_ref().map(|p| env.map(str::to_string).unwrap_or_else(|| crate::project::context::env_note(p)));
    let typed = command.map(str::trim).map(|c| c.trim_start_matches('/')).filter(|c| !c.is_empty());
    let command = typed.filter(|c| crate::project::context::COMMANDS.contains(c));
    let command = command.filter(|cname| *cname != "init"
        || super::perms::load_in(c).get("project_init") != Some(&crate::harness::perms::Level::Never));
    let mut note = command.and_then(|cmd| crate::project::context::command_note(cmd, project.as_ref(), &crate::project::init::Templates::builtin(), &crate::project::default_home(c, data)));
    // 技能（2.0.0 第 5 期）：`/名字` 在这一回开头先读进来
    let skill = typed.filter(|name| !crate::project::context::COMMANDS.contains(name)).and_then(|name| crate::skills::user_skills(&crate::studio::resolve(c, data).skills()).into_iter().find(|s| s.name == name));
    if let Some(s) = &skill {
        note = Some(format!("（站主用了 /{}：这一回先照下面这份技能做。）\n{}", s.name, crate::skills::render(s)));
    }
    // 旧对话编辑后重答：3.4.0 以前的 `/format:*`、退役的项目技能现在都没有了。照实告诉模型（排版指去 /pith-format），不静默丢掉
    if let Some(name) = typed.filter(|n| !crate::project::context::COMMANDS.contains(n) && skill.is_none()) {
        note = Some(gone_command(name));
    }
    let command = command.or(skill.as_ref().map(|s| s.name.as_str()));
    // `@` 点名的以前的对话（2.0.0 第 11 期）
    let refs = refs::numbered(conv, refs);
    let note = match (refs::note(&refs), note) {
        (Some(r), Some(n)) => Some(format!("{r}\n{n}")),
        (r, n) => r.or(n),
    };
    let note = [super::attach::note(&refs, |_| true), note].into_iter().flatten().collect::<Vec<_>>().join("\n");
    let mut sent = prompt::user_text(text, today, env.as_deref(), (!note.is_empty()).then_some(note.as_str()));
    // 站主照界面上的号写的 [3]（2.0.3）：附一句它是哪一段原文（表照这一支到现在的）
    if let Some(a) = super::numbers::alias_note(text, &super::numbers::of_conversation(conv)) {
        sent.push_str(&format!("\n\n{a}"));
    }
    let mut body = json!({ "text": text, "sent": sent });
    if !refs.is_empty() {
        body["refs"] = json!(refs);
    }
    if let Some(cmd) = command {
        body["command"] = json!(cmd);
    }
    Ok(body)
}



/// 站主用的 `/名字` 现在没有了（旧对话里的排版命令、退役的项目技能）：给模型的一句
fn gone_command(name: &str) -> String {
    if name.starts_with("format") {
        format!("（站主用了 /{name}：这个排版命令已经没有了，排版改用技能 /pith-format。先告诉站主这一句，再照他这句话的意思做。）")
    } else {
        format!("（站主用了 /{name}：这个命令或技能已经没有了。先告诉站主这一句，再照他这句话的意思做。）")
    }
}

/// 这一回真要发出去的样子（页图：能看图的只带最近几张，看不了图的去掉；和 `harness::run` 一样），估输入用
pub(super) fn sendable(past: &[Message], vision: bool) -> Vec<Message> {
    let mut m = past.to_vec();
    if vision {
        crate::gateway::images::cap(&mut m, crate::gateway::images::MAX_PER_REQUEST);
    } else {
        crate::gateway::images::strip(&mut m);
    }
    m
}

/// 存下一条回答，记进证据账（2.0.0 第 10 期）。`id` 有：写进那一条（停在 ASK 卡上存过的）；没有：新加一条。交回行号
pub fn save_reply(c: &rusqlite::Connection, conv: &str, author: &str, id: Option<i64>, body: &Value, now: &str) -> Result<i64, String> {
    let id = match id {
        Some(id) => {
            store::set_body(c, id, body, now)?;
            id
        }
        None => store::add_message_id(c, conv, author, body, now)?,
    };
    // 账记不上不挡回答（它是派生的，下次打开能补）
    if let Err(e) = evidence::record_message(c, conv, id, &evidence::app_reads, now) {
        eprintln!("证据账没记上：{e}");
    }
    Ok(id)
}

// ---------- 存下的回答 ----------

/// 回答拆成段：空行隔开，围栏代码块（``` 或 ~~~）里的空行不算。前端 `chat/markdown.ts` 的 `paragraphsOf` 是同一个规矩
pub fn paragraphs(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut fence: Option<&str> = None;
    let mut flush = |cur: &mut Vec<&str>| {
        let t = cur.join("\n");
        if !t.trim().is_empty() {
            out.push(t.trim().to_string());
        }
        cur.clear();
    };
    for l in text.split('\n') {
        let t = l.trim();
        let f = ["```", "~~~"].into_iter().find(|f| t.starts_with(f) && t[f.len()..].chars().all(|c| c.is_alphanumeric() || "+#.-_ ".contains(c)));
        if let Some(f) = f {
            fence = match fence {
                None => Some(f),
                Some(open) if open == f => None,
                other => other,
            };
        }
        if fence.is_none() && f.is_none() && t.is_empty() {
            flush(&mut cur);
        } else {
            cur.push(l);
        }
    }
    flush(&mut cur);
    out
}

/// 回答里计算的编号 `[C1]` 换成式子「（21.3 - 13.2 = 8.1）」（`[C1]` 站主点不开、看不懂）。
/// 只改给站主看的段落；发给模型的历史（`transcript`）不动，这段对话里没算过的号原样留着
pub fn show_calcs(body: &mut Value, calcs: &super::calcs::Calcs) {
    let calc = |n: u32| calcs.get(&n).map(|c| format!("（{} = {}）", c.expr, c.value));
    let Some(ps) = body.get_mut("paragraphs").and_then(Value::as_array_mut) else { return };
    for p in ps {
        let Some(old) = p.as_str() else { continue };
        let new = super::calcs::replace_calcs(old, &calc);
        if new != old {
            *p = json!(new.replace(" （", "（").replace("） ", "）"));
        }
    }
}

/// 一回的结果 → 消息的 body（前端照它画：状态行、段落、页边注、问题卡；`transcript` 只给下一回用）。
/// `cites` 是回答里的段落编号查出来的页边注（`numbers::Turn::cites`，号是整段对话连着编的）：正文里的 [P123] 换成 [n]；
/// 反方意见（3.4.0 第 4 期）里的编号也照 `cites` 换（`cites` 要用 [`cite_text`] 查：正文和反方一起）
/// `kept` 是站主这一回照界面上的号写过的（`numbers::Turn::kept`）：模型照写的这几个号是编号；模型自己写的别的
/// 光秃秃的 `[n]`（论文的参考文献号之类）存成 `\[n]`，界面照字面画（3.4.0 正式版验收：以前画成上标，点开是不相干的一段）
pub fn reply_body(o: &Outcome, model_label: &str, cites: &[Cite], kept: &[usize]) -> Value {
    let numbered = |text: &str| cite::number_cites(&cite::escape_bare(text, kept), cites);
    let text = numbered(&o.text);
    let paragraphs = paragraphs(&text);
    let rebuttals: Vec<Rebuttal> = o.rebuttals.iter().map(|r| Rebuttal { text: numbered(&r.text), ..r.clone() }).collect();
    let mut body = json!({
        "steps": o.steps,
        "paragraphs": paragraphs,
        "cites": cites,
        "asks": o.asks,
        "waiting": o.waiting,
        "model": model_label,
        "apiModel": o.model,
        "costUsd": o.cost_usd,
        "tokens": o.tokens,
        "ending": o.ending,
        "note": o.note,
        "transcript": o.turns,
        "plan": o.plan,
        "changes": o.changes,
    });
    if !rebuttals.is_empty() {
        body["rebuttals"] = json!(rebuttals);
    }
    if o.unconfronted {
        body["unconfronted"] = json!(true);
    }
    body
}

/// 要查页边注的字：正文在前、反方意见接着（号照先后编，正文的号小）
pub fn cite_text(o: &Outcome) -> String {
    let mut all = o.text.clone();
    for r in &o.rebuttals {
        all.push_str("\n\n");
        all.push_str(&r.text);
    }
    all
}

/// 给前端的对话：去掉只给模型看的（`sent`、`transcript`）；摘要里的编号换成这一支的号（2.0.3）
pub fn for_ui(mut conv: Conversation, running: bool) -> Conversation {
    let table = super::numbers::of_conversation(&conv);
    for s in &mut conv.summaries {
        s.text = super::numbers::summary_for_ui(&s.text, &table);
    }
    for m in &mut conv.messages {
        if let Some(o) = m.body.as_object_mut() {
            o.remove("sent");
            o.remove("transcript");
            o.remove("apiModel");
            // 改库的那几行：怎么撤只给 Rust（2.0.0 第 14 期）
            if let Some(cs) = o.get_mut("changes").and_then(Value::as_array_mut) {
                for c in cs.iter_mut().filter_map(Value::as_object_mut) {
                    c.remove("undo");
                }
            }
        }
    }
    conv.running = running;
    conv
}
