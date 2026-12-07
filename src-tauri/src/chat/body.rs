//! 给模型看的对话和存下的回答：由存下的消息拼出给模型看的对话（站主那一条用当时发出去的样子 `sent`，Pith 那一条用存下的
//! `transcript`，原样重放、只往后追加，缓存才命中；演示的回答——1.0.x 的 `mock: true`——不放进去），回答写成存下的 body。

use serde_json::{Value, json};

use super::store::{self, Conversation};
use super::{evidence, guest, refs};
use crate::gateway::{Message, Part, Role as Who};
use crate::harness::{Outcome, prompt};
use crate::kb::cite::{self, Cite};

/// 由存下的消息拼出给模型看的对话（看着的那一支）。站主连着说的几句并成一条（几家都认），开头不是站主的去掉。
/// 压缩过的（2.0.0 第 10 期）：盖到的那几回换成最后一份摘要的整块，放在头一条站主的消息里，后面照旧
pub fn history(conv: &Conversation) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::new();
    let mut from = 0;
    if let Some(s) = conv.summaries.last()
        && let Some(i) = conv.messages.iter().position(|m| m.id == s.upto_id)
    {
        out.push(Message::user(s.block.clone()));
        from = i + 1;
    }
    for m in &conv.messages[from..] {
        if guest::is_guest(&m.body) {
            continue;
        }
        if m.author == "you" || m.author == super::tasks::AUTHOR {
            // 后台的活交回的（2.0.0 第 13 期）：算站主那一侧
            let task = (m.author == super::tasks::AUTHOR).then(|| super::tasks::history_text(&m.body));
            let text = match &task {
                Some(t) => t.as_str(),
                None => m.body.get("sent").or_else(|| m.body.get("text")).and_then(Value::as_str).unwrap_or("").trim(),
            };
            if text.is_empty() {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.role == Who::User => last.parts.push(Part::Text { text: text.into() }),
                _ => out.push(Message::user(text)),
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

/// 站主这一句存成什么样：`text` 给人看，`sent` 是发给模型的（带今天几号、勾了哪些知识库、`@` 请了谁；项目里的对话带项目的环境；
/// 用了斜杠命令的，前面加一段固定的指示）。`data` 是数据目录（项目默认建在哪要用）
#[cfg(test)]
pub fn you_body(c: &rusqlite::Connection, data: &std::path::Path, conv: &Conversation, text: &str, role: &str, today: &str, command: Option<&str>) -> Result<Value, String> {
    you_body_with(c, data, conv, text, role, today, command, None, &[])
}

/// 同上；`env` 是在库的锁外面拼好的项目环境（要跑 git、数暂存箱，`project::context::env_note`）。没给就在这里拼（测试）
#[allow(clippy::too_many_arguments)]
pub fn you_body_with(c: &rusqlite::Connection, data: &std::path::Path, conv: &Conversation, text: &str, role: &str, today: &str, command: Option<&str>, env: Option<&str>, refs: &[refs::Ref]) -> Result<Value, String> {
    let kbs = crate::kb::store::kbs_list(c)?;
    let names: Vec<String> = conv.kbs.iter().filter_map(|u| kbs.iter().find(|k| &k.uid == u).map(|k| k.name.clone())).collect();
    let asked = (role != conv.role).then(|| store::role_get(c, role).ok()).flatten();
    let project = match &conv.project {
        Some(p) => crate::project::store::find(c, p)?,
        None => None,
    };
    let env = project.as_ref().map(|p| env.map(str::to_string).unwrap_or_else(|| crate::project::context::env_note(p)));
    let typed = command.map(str::trim).map(|c| c.trim_start_matches('/')).filter(|c| !c.is_empty());
    // 关掉的插件的斜杠命令不认，也不当普通的话发
    let off = crate::plugins::off_in(c);
    if let Some(title) = typed.and_then(|t| crate::plugins::command_off(t, &off)) {
        return Err(format!("「{title}」关着。"));
    }
    let command = typed.filter(|c| crate::project::context::COMMANDS.contains(c));
    // 插件的斜杠命令（`/research` → `research:survey`，2.0.0 第 16 期）
    let by_command = typed.and_then(crate::plugins::by_command);
    let typed = by_command.as_deref().or(typed);
    let mut note = command.and_then(|cmd| crate::project::context::command_note(cmd, project.as_ref(), &crate::project::init::Templates::builtin(), &crate::project::default_home(c, data)));
    // 技能（2.0.0 第 5 期）：`/名字` 在这一回开头先读进来
    let skill = typed.filter(|_| command.is_none()).and_then(|name| skills_on(data, project.as_ref(), &off).into_iter().find(|s| s.name == name));
    if let Some(s) = &skill {
        note = Some(format!("（站主用了 /{}：这一回先照下面这份技能做。）\n{}", s.name, crate::plugins::render(s)));
    }
    let command = command.or(skill.as_ref().map(|s| s.name.as_str()));
    // `@` 点名的以前的对话、调查报告（2.0.0 第 11 期）
    let refs = refs::clean(refs);
    let note = match (refs::note(&refs), note) {
        (Some(r), Some(n)) => Some(format!("{r}\n{n}")),
        (r, n) => r.or(n),
    };
    let mut sent = prompt::user_text(text, today, &names, asked.as_ref(), env.as_deref(), note.as_deref());
    // 站主照界面上的号写的 [3]（2.0.3）：附一句它是哪一段原文（表照这一支到现在的）
    if let Some(a) = super::numbers::alias_note(text, &super::numbers::of_conversation(conv)) {
        sent.push_str(&format!("\n\n{a}"));
    }
    let mut body = json!({ "text": text, "role": role, "sent": sent });
    if !refs.is_empty() {
        body["refs"] = json!(refs);
    }
    if let Some(cmd) = command {
        body["command"] = json!(cmd);
    }
    Ok(body)
}

/// 这段对话能用的技能：自带插件的 → 站主的 → 项目的（同名的后面的盖前面的）。插件都开着时的那份（测试用）
#[cfg(test)]
pub fn skills_for(data: &std::path::Path, project: Option<&crate::project::store::Project>) -> Vec<crate::plugins::Skill> {
    skills_on(data, project, &[])
}

/// 同上，关掉的插件带的不算（`plugins::off_in`）
pub fn skills_on(data: &std::path::Path, project: Option<&crate::project::store::Project>, off: &[String]) -> Vec<crate::plugins::Skill> {
    let mine = project.filter(|p| !p.missing).map(|p| crate::project::skills::scan(std::path::Path::new(&p.root))).unwrap_or_default();
    let builtin: Vec<crate::plugins::Skill> = crate::plugins::builtin_skills().into_iter().filter(|s| crate::plugins::skill_on(s, off)).collect();
    crate::plugins::merge(&[builtin, crate::plugins::user_skills(data), mine])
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
    // 报告卡（2.0.0 第 16 期）：这一版（和同一回里的前几版）记在这条回答上
    if let (Some(uid), Some(v)) = (body["report"]["uid"].as_str(), body["report"]["version"].as_i64()) {
        crate::report::store::link_message(c, uid, v, id)?;
    }
    Ok(id)
}

// ---------- 存下的回答 ----------

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "note" => "笔记",
        "concept" => "概念卡",
        "excerpt" => "摘抄",
        "page" => "网页",
        _ => "存下的回答",
    }
}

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
pub fn show_calcs(body: &mut Value, calcs: &crate::report::Calcs) {
    let calc = |n: u32| calcs.get(&n).map(|c| format!("（{} = {}）", c.expr, c.value));
    let Some(ps) = body.get_mut("paragraphs").and_then(Value::as_array_mut) else { return };
    for p in ps {
        let Some(old) = p.as_str() else { continue };
        let new = crate::report::refs::replace_calcs(old, &calc);
        if new != old {
            *p = json!(new.replace(" （", "（").replace("） ", "）"));
        }
    }
}

/// 一回的结果 → 消息的 body（前端照它画：状态行、段落、页边注、问题卡、交付卡；`transcript` 只给下一回用）。
/// `cites` 是回答里的段落编号查出来的页边注（`numbers::Turn::cites`，号是整段对话连着编的）：正文里的 [P123] 换成 [n]；
/// 交付卡存进知识库的正文也换好（那一份自己从 1 编），后面附上出处
pub fn reply_body(o: &Outcome, model_label: &str, kb: Option<(&str, &str)>, cites: &[Cite]) -> Value {
    let text = cite::number_cites(&o.text, cites);
    let paragraphs = paragraphs(&text);
    let delivery = o.delivery.as_ref().map(|d| {
        let body = if d.body.trim().is_empty() { &o.text } else { &d.body };
        json!({
            "kind": d.kind,
            "title": d.title,
            "desc": d.desc,
            "meta": format!("{} • {model_label}", kind_label(&d.kind)),
            "kb": kb.map(|(uid, name)| json!({ "uid": uid, "name": name })),
            "body": cite::with_sources(body, cites),
            "url": (!d.url.is_empty()).then_some(&d.url),
        })
    });
    json!({
        "steps": o.steps,
        "paragraphs": paragraphs,
        "cites": cites,
        "asks": o.asks,
        "waiting": o.waiting,
        "delivery": delivery,
        "model": model_label,
        "costUsd": o.cost_usd,
        "tokens": o.tokens,
        "ending": o.ending,
        "note": o.note,
        "transcript": o.turns,
        "task": o.task,
        "skill": o.skill,
        "board": o.board,
        "plan": o.plan,
        "changes": o.changes,
        "report": o.report,
    })
}

/// 给前端的对话：去掉只给模型看的（`sent`、`transcript`）；摘要里的编号换成这一支的号（2.0.3）
pub fn for_ui(mut conv: Conversation, running: bool) -> Conversation {
    let table = super::numbers::of_conversation(&conv);
    for s in &mut conv.summaries {
        s.text = super::numbers::summary_for_ui(&s.text, &table);
    }
    for m in &mut conv.messages {
        let task = m.author == super::tasks::AUTHOR;
        if let Some(o) = m.body.as_object_mut() {
            o.remove("sent");
            o.remove("transcript");
            // 改库的那几行：怎么撤只给 Rust（2.0.0 第 14 期）
            if let Some(cs) = o.get_mut("changes").and_then(Value::as_array_mut) {
                for c in cs.iter_mut().filter_map(Value::as_object_mut) {
                    c.remove("undo");
                }
            }
            if task {
                o.remove("said");
            }
        }
    }
    conv.running = running;
    conv
}
