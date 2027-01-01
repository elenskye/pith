//! 开发版的模拟模型的「脑子」：不联网、不花钱，照真模型的样子走一遍循环——先查（问题里有算式先算，再查原文、文献库）、
//! 最后写回答，回答里引用原文里找到的前两段（`[P123]`，程序换成 [1]），说清楚这是模拟的。
//! 站主用了 `/init`：先一张带规矩预览的 ASK 卡问类型，答了同一回调 `project_init`（默认位置、短名带时刻），再说一句起好了。
//! 说「撤销……」：`undo_round`（普通对话里先加载）→ 说一句。
//! 「把这几篇打上『就业』放进新集合」（第 14 期）：翻文献库取头三条 → `pith_library_tag` → `pith_library_collect`（集合名就是那个标签）→ 说一句；
//! 照站主设的权限，直接做的回答里留一行，要问的出改库卡。
//! 话里有「补全」（第 17 期）：`pith_library_complete`（不写条目号 = 最近入库的那一批）→ 说一句。
//! 问题里有网址：先 `pith_web_fetch` 取回那一页，回答里引它的一段。
//! 对话附件（3.5.0）：带图的一句说收到了哪几张；问附件里「…什么」用附件说明里的读工具读最近附的那一份，回答带读到的开头。
//! 演示稿（3.5.0）：「做一份《名字》…汇报」→ 存大纲 → `ppt_create`（带 deck）→ `ppt_chart` → 交稿；「把第 N 页的标题改成『…』」→
//! `pith_decks` → `ppt_edit` 最新一版，被闸门退回就 `pith_deck_readback` 读完再改 → 交稿。
//! 阅读器的 AI 侧栏：读 `<reading>` 里眼前这一页的第一段（`pith_read_source`），回答引它的编号。
//! 正式版、`PITH_REAL_MODEL=1` 用不到它。

use serde_json::json;

use crate::gateway::mock::{Brain, Turn};
use crate::gateway::{Message, Part, Request, Role};

/// 这一问（最后一条带文字的站主消息；去掉开头那一行上下文）
#[cfg(test)]
pub(crate) fn question_of(req: &Request) -> String {
    question(req)
}

fn question(req: &Request) -> String {
    let text = req.messages.iter().rev().filter(|m| m.role == Role::User).map(Message::text).find(|t| !t.trim().is_empty()).unwrap_or_default();
    // 前面激活的那一块（`<脉>…</脉>`）不算站主问的
    let text = match (text.find("<脉>"), text.find("</脉>")) {
        (Some(a), Some(b)) if a < b => format!("{}{}", &text[..a], &text[b + "</脉>".len()..]).trim_start().to_string(),
        _ => text,
    };
    text.split_once("\n\n").map(|(_, q)| q.to_string()).unwrap_or(text).trim().to_string()
}

/// 这一问以后已经调过哪些工具、拿到什么
fn since_question(req: &Request) -> Vec<(String, String)> {
    let start = req.messages.iter().rposition(|m| m.role == Role::User && !m.text().trim().is_empty()).unwrap_or(0);
    let mut names = std::collections::HashMap::new();
    let mut out = Vec::new();
    for m in &req.messages[start..] {
        for p in &m.parts {
            match p {
                Part::ToolCall { call_id, name, .. } => {
                    names.insert(call_id.clone(), name.clone());
                }
                Part::ToolResult { call_id, output, .. } => out.push((names.get(call_id).cloned().unwrap_or_default(), output.clone())),
                _ => {}
            }
        }
    }
    out
}

fn arithmetic(q: &str) -> Option<String> {
    let expr: String = q.chars().filter(|c| c.is_ascii_digit() || "+-*/().% ×÷".contains(*c)).collect();
    let expr = expr.trim().to_string();
    (expr.chars().any(|c| c.is_ascii_digit()) && expr.chars().any(|c| "+-*/×÷".contains(c))).then_some(expr)
}

/// `/init` 那一句前面的指示（`project::context::command_note`）
const INIT_MARK: &str = "站主用了 /init：要起一个项目";
const INIT_KINDS: [(&str, &str); 2] = [("work", "Work"), ("research", "Research")];

/// `/init`：这一句带着指示 → 问题卡；上一句带着、这一句是回答 → project_init；调过了 → 说一句
fn init_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    if !req.tools.iter().any(|t| t.name == "project_init") {
        return None;
    }
    let users: Vec<String> = req.messages.iter().filter(|m| m.role == Role::User).map(Message::text).filter(|t| !t.trim().is_empty()).collect();
    let last = users.last()?;
    if let Some((_, out)) = done.iter().find(|(n, _)| n == "project_init") {
        return Some(Turn::text(format!("（模拟）{out}\n\n以后在左栏这个项目的组里开新对话，就是在这个项目里问。")));
    }
    // 问过了：站主的回答作为 ask_user 的结果回来（2.0.0 第 5 期起同一回接着写）；旧的路子是下一句话
    let answered = done.iter().find(|(n, _)| n == "ask_user").map(|(_, out)| out.clone());
    if last.contains(INIT_MARK) && answered.is_none() {
        let options: Vec<serde_json::Value> = INIT_KINDS.iter().enumerate().map(|(i, (_, name))| json!({
            "label": format!("{name} 项目「演示」{}", if i == 0 { "（推荐）" } else { "" }),
            "description": "放在默认位置，英文短名带上现在的时刻",
            "preview": format!("# CLAUDE.md — 演示\n\n演示是一个 {name} 项目。")
        })).collect();
        return Some(Turn {
            text: "起项目之前先定几件事。".into(),
            calls: vec![("ask_user".into(), json!({ "questions": [
                { "question": "起一个什么样的项目？（模拟：名字是「演示」）", "header": "类型", "multiSelect": false, "options": options },
            ] }))],
            ..Default::default()
        });
    }
    let last = match &answered {
        Some(a) if a.contains("跳过") => return Some(Turn::text("（模拟）好，你直接说要起什么样的项目。")),
        Some(a) => a.clone(),
        None if users.len() >= 2 && users[users.len() - 2].contains(INIT_MARK) => last.clone(),
        None => return None,
    };
    let kind = INIT_KINDS.iter().find(|(_, name)| last.contains(name)).map(|(id, _)| *id).unwrap_or("work");
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() % 100_000).unwrap_or(0);
    Some(Turn::call("project_init", json!({ "name": "演示", "slug": format!("demo-{kind}-{stamp}"), "kind": kind })))
}

/// 站主说「撤销……」：`undo_round` → 说一句
fn undo_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    if !(question(req).contains("撤销") && req.tools.iter().any(|t| t.name == "undo_round")) {
        return None;
    }
    Some(match done.iter().rev().find(|(n, _)| n == "undo_round") {
        None => Turn::call("undo_round", json!({})),
        Some((_, r)) => Turn::text(format!("（模拟）{r}")),
    })
}

/// 站主说「清单」「分几步」「五步」（第 11 期）：列三项的清单，找原文、查文献库、读原文前后，一项一项勾掉，最后全勾上再写回答
fn plan_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let q = question(req);
    if !(["清单", "分几步", "五步", "一步步"].iter().any(|w| q.contains(w)) && req.tools.iter().any(|t| t.name == "update_plan")) {
        return None;
    }
    let has = |name: &str| done.iter().any(|(n, _)| n == name);
    let items = ["找原文", "在文献库里找条目", "读原文的前后文"];
    let plan = |doing: usize| json!({ "items": items.iter().enumerate().map(|(i, c)| json!({ "content": c, "status": if i < doing { "completed" } else if i == doing { "in_progress" } else { "pending" } })).collect::<Vec<_>>() });
    let call = |doing: usize, name: &str, input: serde_json::Value| Turn { calls: vec![("update_plan".into(), plan(doing)), (name.into(), input)], ..Default::default() };
    Some(if !has("pith_search") {
        Turn { text: "这件事分三步，我先列个清单。".into(), ..call(0, "pith_search", json!({ "q": q, "limit": 4 })) }
    } else if !has("pith_library_search") {
        call(1, "pith_library_search", json!({ "q": crate::text::short(&q, 24) }))
    } else if !has("pith_read_source") {
        let kb = done.iter().find(|(n, _)| n == "pith_search").map(|(_, r)| r.clone()).unwrap_or_default();
        let first = crate::kb::cite::handles(&kb).into_iter().find(|h| matches!(h, crate::kb::cite::Handle::P(_))).map_or_else(|| "P1".into(), |h| h.to_string());
        call(2, "pith_read_source", json!({ "passage": first }))
    } else if !done.iter().any(|(n, r)| n == "update_plan" && r.contains("都做完了")) {
        Turn::call("update_plan", plan(3))
    } else {
        let kb = done.iter().find(|(n, _)| n == "pith_search").map(|(_, r)| r.clone()).unwrap_or_default();
        let cited: Vec<String> = crate::kb::cite::handles(&kb).into_iter().take(1).map(|h| format!("[{h}]")).collect();
        Turn::text(format!("（模拟）三步都做完了：找到了原文{}，文献库查过，前后文也读了。", cited.join("")))
    })
}

/// 站主 `@` 了以前的对话（第 11 期）：先 `conversation_read`，再说一句读到了什么
fn ref_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let last = req.messages.iter().rev().filter(|m| m.role == Role::User).map(Message::text).find(|t| !t.trim().is_empty()).unwrap_or_default();
    let (_, rest) = last.split_once("uid: ")?;
    let uid: String = rest.chars().take_while(|c| !"）) ，、".contains(*c)).collect();
    if uid.is_empty() || !req.tools.iter().any(|t| t.name == "conversation_read") {
        return None;
    }
    Some(match done.iter().find(|(n, _)| n == "conversation_read") {
        None => Turn { text: "我先读一下你点名的那一段。".into(), calls: vec![("conversation_read".into(), json!({ "uid": uid }))], ..Default::default() },
        Some((_, r)) => {
            let first = r.lines().find(|l| l.starts_with("1. ")).map(|l| l.trim_start_matches("1. ").to_string()).unwrap_or_default();
            let cited: Vec<String> = crate::kb::cite::handles(r).into_iter().take(1).map(|h| format!("[{h}]")).collect();
            Turn::text(format!("（模拟）读了那一段：你当时问的是「{first}」{}。接着这个往下说。", if cited.is_empty() { String::new() } else { format!("，引过的原文还在 {}", cited.join("")) }))
        }
    })
}

/// 引号里的那个词：『就业』「就业」“就业”
fn quoted(q: &str) -> Option<String> {
    for (a, b) in [('『', '』'), ('「', '」'), ('“', '”')] {
        if let Some((_, r)) = q.split_once(a)
            && let Some((t, _)) = r.split_once(b)
            && !t.trim().is_empty()
        {
            return Some(t.trim().to_string());
        }
    }
    None
}

/// 整理文献库（第 14 期）：「打上『x』」加标签，句子里有「集合」再放进叫 x 的集合
fn tidy_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let q = question(req);
    let can = |n: &str| req.tools.iter().any(|t| t.name == n);
    let authors = q.contains("作者改成") && quoted(&q).is_some();
    let available = if authors { can("pith_library_update") } else { q.contains("打上") && can("pith_library_tag") };
    if !can("pith_library_search") || !available {
        return None;
    }
    let tag = quoted(&q).unwrap_or_else(|| "待读".into());
    let got = |n: &str| done.iter().find(|(x, _)| x == n).map(|(_, r)| r.clone());
    let Some(found) = got("pith_library_search") else {
        return Some(Turn { text: "我先看看是哪几篇。".into(), calls: vec![("pith_library_search".into(), json!({ "q": "", "limit": 3 }))], ..Default::default() });
    };
    let items: Vec<i64> = found.lines().filter_map(|l| l.strip_prefix("[条目 ").and_then(|r| r.split_once(']')).and_then(|(n, _)| n.trim().parse().ok())).take(3).collect();
    if items.is_empty() {
        return Some(Turn::text("（模拟）文献库里还没有条目，没什么可整理的。"));
    }
    if authors {
        if let Some(result) = got("pith_library_update") { return Some(Turn::text(result)); }
        // 换作者要带读到的 rev
        let read: Vec<String> = done.iter().filter(|(n, _)| n == "pith_library_item").map(|(_, r)| r.clone()).collect();
        if can("pith_library_item") && read.is_empty() {
            return Some(Turn { calls: items.iter().map(|id| ("pith_library_item".into(), json!({ "id": id }))).collect(), ..Default::default() });
        }
        let rev = |id: &i64| read.iter().find(|r| r.contains(&format!("[条目 {id}]"))).and_then(|r| r.lines().find_map(|l| l.strip_prefix("rev=")));
        let changes: Vec<_> = items.iter().map(|id| json!({"id":id,"field":"creators","creators":[{"name":tag}],"rev":rev(id).unwrap_or_default()})).collect();
        return Some(Turn { calls: vec![("pith_library_update".into(), json!({"changes":changes}))], ..Default::default() });
    }
    let Some(tagged) = got("pith_library_tag") else {
        return Some(Turn { text: format!("给这 {} 篇打上「{tag}」。", items.len()), calls: vec![("pith_library_tag".into(), json!({ "items": items, "add": [tag] }))], ..Default::default() });
    };
    let collect = q.contains("集合") && can("pith_library_collect");
    let collected = got("pith_library_collect");
    if collect && collected.is_none() {
        return Some(Turn { text: format!("再放进集合「{tag}」。"), calls: vec![("pith_library_collect".into(), json!({ "collection": tag, "add": items }))], ..Default::default() });
    }
    let first = |r: &str| r.lines().next().unwrap_or("").trim().to_string();
    let mut said = vec![format!("标签：{}", first(&tagged))];
    if let Some(c) = collected {
        said.push(format!("集合：{}", first(&c)));
    }
    Some(Turn::text(format!("（模拟）整理好了。{}", said.join("；"))))
}

/// 补全（第 17 期）：「补全」→ `pith_library_complete`（最近入库的那一批）→ 照它交回的说一句
fn complete_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    if !(question(req).contains("补全") && req.tools.iter().any(|t| t.name == "pith_library_complete")) {
        return None;
    }
    let Some((_, r)) = done.iter().find(|(n, _)| n == "pith_library_complete") else {
        return Some(Turn { text: "我看看最近入库的那一批缺什么。".into(), calls: vec![("pith_library_complete".into(), json!({ "items": [] }))], ..Default::default() });
    };
    Some(Turn::text(format!("（模拟）补全：{}", r.lines().next().unwrap_or("").trim())))
}

/// 对话附件（3.5.0）：这一句带了图片 → 说收到了哪几张（图片进了请求）；对话里附过文件、问「…什么」→ 用附件说明里写的
/// 读工具读最近附的那一份（PDF 读问的那一页），回答带读到的开头
fn attach_turn(req: &Request, q: &str, done: &[(String, String)]) -> Option<Turn> {
    let users: Vec<&Message> = req.messages.iter().filter(|m| m.role == Role::User && !m.text().trim().is_empty()).collect();
    let last = users.last()?;
    let pictures: Vec<String> = last.parts.iter().filter_map(|p| match p {
        Part::Image { image } if image.label.starts_with("附件") => Some(image.label.clone()),
        _ => None,
    }).collect();
    if !pictures.is_empty() {
        return Some(Turn::text(format!("（模拟）收到 {} 张图：{}。模拟模型看不了图。", pictures.len(), pictures.join("、"))));
    }
    // 附件说明：ATT-n「名字」（pdf 文档，用 pdf_read，file 写 ATT-n。）；录音是（录音，file 写 ATT-n：audio_info …）
    let (tool, file) = users.iter().rev().find_map(|m| {
        let text = m.text();
        let at = text.rfind("，file 写 ")?;
        let (before, after) = (&text[..at], &text[at + "，file 写 ".len()..]);
        let file = after.split(['。', '：']).next()?.trim().to_string();
        let tool = if before.ends_with("录音") { "audio_info" } else { before.rsplit_once("文档，用 ")?.1.trim() };
        Some((tool.to_string(), file))
    })?;
    if !(q.contains("什么") && req.tools.iter().any(|t| t.name == tool)) {
        return None;
    }
    if let Some((_, out)) = done.iter().rev().find(|(n, _)| *n == tool) {
        return Some(Turn::text(format!("（模拟）读了 {file}：{}", out.chars().take(600).collect::<String>())));
    }
    let page = q.split_once('第').and_then(|(_, r)| r.split_once('页')).and_then(|(n, _)| n.trim().parse::<u32>().ok()).unwrap_or(1);
    let input = if tool == "pdf_read" { json!({ "file": file, "pages": [page], "images": false }) } else { json!({ "file": file }) };
    Some(Turn { text: format!("我先读一下 {file}。"), calls: vec![(tool, input)], ..Default::default() })
}

/// 模拟的演示稿每页的标题（第 4 页放表格、第 5 页放图表）
const DECK_TITLES: [&str; 8] = [
    "", "三个断面覆盖高中低潮位", "观测方法：三个断面、每月两次", "样品数量", "粒径从高潮位往低潮位变细", "有机质跟着粒径走", "还要补冬季的样", "谢谢",
];

/// 工具交回的草稿引用：「草稿引用：`Decks/<名>/草稿-rN.pptx`」
fn draft_ref(out: &str) -> Option<String> {
    let (_, rest) = out.rsplit_once("草稿引用：`")?;
    rest.split_once('`').map(|(r, _)| r.to_string())
}

/// 做演示稿（3.5.0）：「做一份《名字》…汇报」→ 存大纲 → `ppt_create`（带 deck）→ 要图表就 `ppt_chart` → 说「交稿」就交
fn deck_make_turn(req: &Request, q: &str, done: &[(String, String)]) -> Option<Turn> {
    let can = |n: &str| req.tools.iter().any(|t| t.name == n);
    if !(q.contains("做一份") && q.contains("汇报") && can("ppt_create")) {
        return None;
    }
    let name = q.split_once('《').and_then(|(_, r)| r.split_once('》')).map(|(n, _)| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "演示汇报".into());
    let has = |n: &str| done.iter().any(|(x, _)| x == n);
    if !has("pith_deck_write") && can("pith_deck_write") {
        let outline: String = DECK_TITLES.iter().enumerate().map(|(i, t)| format!("{}. {}\n", i + 1, if i == 0 { name.as_str() } else { t })).collect();
        return Some(Turn { text: "先把大纲存下。".into(), calls: vec![("pith_deck_write".into(), json!({ "deck": name, "file": "大纲.md", "markdown": format!("# {name}\n\n{outline}") }))], ..Default::default() });
    }
    if !has("ppt_create") {
        let body = |t: &str| json!({ "layout": "标题和内容", "fill": [{ "slot": "标题", "text": t }, { "slot": "内容", "text": "（模拟）要点一\n（模拟）要点二" }] });
        let pages = vec![
            json!({ "layout": "封面", "fill": [{ "slot": "标题", "text": name }, { "slot": "副标题", "text": "开发版的模拟稿" }] }),
            body(DECK_TITLES[1]),
            body(DECK_TITLES[2]),
            json!({ "layout": "仅标题", "fill": [{ "slot": "标题", "text": DECK_TITLES[3] }],
                "objects": [{ "box": [7, 25, 86, 50], "table": { "rows": [["潮位", "样品数"], ["高", "12"], ["中", "12"], ["低", "12"]] } }] }),
            json!({ "layout": "图表", "fill": [{ "slot": "标题", "text": DECK_TITLES[4] }, { "slot": "来源", "text": "单位 μm；模拟数据" }] }),
            body(DECK_TITLES[5]),
            body(DECK_TITLES[6]),
            json!({ "layout": "结束", "fill": [{ "slot": "标题", "text": DECK_TITLES[7] }] }),
        ];
        return Some(Turn { text: "照默认模板一次写完八页。".into(), calls: vec![("ppt_create".into(), json!({ "deck": name, "name": format!("{name}.pptx"), "pages": pages }))], ..Default::default() });
    }
    // 最新的草稿引用：照先后，每次改草稿交回新的
    let latest = done.iter().filter_map(|(_, out)| draft_ref(out)).next_back();
    let Some(latest) = latest else {
        let why = done.iter().rev().find(|(n, _)| n == "ppt_create").map(|(_, o)| o.lines().next().unwrap_or("").to_string()).unwrap_or_default();
        return Some(Turn::text(format!("（模拟）没做成：{why}")));
    };
    if q.contains("图表") && !has("ppt_chart") && can("ppt_chart") {
        let chart = json!({ "type": "column", "data": [["", "中值粒径"], ["高潮位", "62"], ["中潮位", "48"], ["低潮位", "31"]] });
        return Some(Turn { text: "第 5 页加图表。".into(), calls: vec![("ppt_chart".into(), json!({ "file": latest, "edits": [{ "action": "add", "page": 5, "area": "图表", "chart": chart }] }))], ..Default::default() });
    }
    if q.contains("交稿") && !has("pith_deck_publish") && can("pith_deck_publish") {
        return Some(Turn::call("pith_deck_publish", json!({ "draft": latest })));
    }
    let said = done.iter().rev().find(|(n, _)| n == "pith_deck_publish").map(|(_, o)| o.clone()).unwrap_or_else(|| format!("草稿在 `{latest}`。"));
    Some(Turn::text(format!("（模拟）八页做好了。{said}")))
}

/// 改演示稿（3.5.0）：「把第 N 页的标题改成『…』」→ `pith_decks` 找最新一版 → `ppt_edit`；被闸门退回（站主改过）就
/// `pith_deck_readback` 读到没有没读完的节，再改一次 → 说「交稿」就交
fn deck_edit_turn(req: &Request, q: &str, done: &[(String, String)]) -> Option<Turn> {
    let can = |n: &str| req.tools.iter().any(|t| t.name == n);
    if !(q.contains("改成") && q.contains('页') && can("ppt_edit") && can("pith_decks")) {
        return None;
    }
    let Some((_, listed)) = done.iter().find(|(n, _)| n == "pith_decks") else {
        return Some(Turn { text: "我先看看有哪些稿。".into(), calls: vec![("pith_decks".into(), json!({}))], ..Default::default() });
    };
    let decks: serde_json::Value = serde_json::from_str(listed).unwrap_or_default();
    let found = decks["decks"].as_array().into_iter().flatten().find_map(|d| Some((d["name"].as_str()?.to_string(), d["latest"].as_u64()?)));
    let Some((name, latest)) = found else { return Some(Turn::text("（模拟）Decks 里还没有交过的稿。")) };
    let page = q.split_once('第').and_then(|(_, r)| r.split_once('页')).and_then(|(n, _)| n.trim().parse::<usize>().ok()).unwrap_or(1);
    let title = quoted(q).unwrap_or_else(|| "新标题".into());
    let before = DECK_TITLES.get(page.wrapping_sub(1)).copied().filter(|t| !t.is_empty()).unwrap_or(name.as_str());
    let edit = json!({ "file": format!("Decks/{name}/{name}-v{latest}.pptx"), "edits": [{ "action": "replace_text", "page": page, "expect": before, "text": title }] });
    let at = |tool: &str| done.iter().rposition(|(n, _)| n == tool);
    let Some(edited) = at("ppt_edit") else {
        return Some(Turn { text: format!("改第 {page} 页的标题。"), calls: vec![("ppt_edit".into(), edit)], ..Default::default() });
    };
    let out = &done[edited].1;
    if out.contains("pith_deck_readback") {
        let read = done[edited..].iter().rev().find(|(n, _)| n == "pith_deck_readback").map(|(_, o)| o.clone());
        let next = match &read {
            None => Some(json!({ "deck": name })),
            // 「尚未读完的节：\n- 节：游标」：接着读下一节
            Some(r) => r.split_once("尚未读完的节：").and_then(|(_, rest)| rest.lines().find_map(|l| l.trim().strip_prefix("- ")?.split_once('：').map(|(_, c)| c.trim().to_string())))
                .map(|after| json!({ "deck": name, "after": after })),
        };
        return Some(match next {
            Some(args) => Turn { text: "站主改过，先读回。".into(), calls: vec![("pith_deck_readback".into(), args)], ..Default::default() },
            None => Turn { text: "读完了，站主的改动留着，在它上面改。".into(), calls: vec![("ppt_edit".into(), edit)], ..Default::default() },
        });
    }
    let Some(reference) = draft_ref(out) else { return Some(Turn::text(format!("（模拟）没改成：{}", out.lines().next().unwrap_or("")))) };
    let published = done[edited..].iter().find(|(n, _)| n == "pith_deck_publish");
    match published {
        None if q.contains("交稿") && can("pith_deck_publish") => Some(Turn::call("pith_deck_publish", json!({ "draft": reference }))),
        Some((_, o)) => Some(Turn::text(format!("（模拟）第 {page} 页的标题改好了。{o}"))),
        None => Some(Turn::text(format!("（模拟）第 {page} 页的标题改好了，草稿在 `{reference}`。"))),
    }
}

/// 导图小窗（3.4.0 第 6 期，`maps::ai`）：先读图、在挂的原文里找；初始化在图上加一枝（挂上找到的编号），点评只说不改
fn map_turn(req: &Request, q: &str, done: &[(String, String)]) -> Option<Turn> {
    let system = &req.system.first()?.text;
    let (_, canvas) = system.split_once("<canvas>\n")?;
    let (canvas, _) = canvas.split_once("\n</canvas>")?;
    let canvas: serde_json::Value = serde_json::from_str(canvas).ok()?;
    let map = canvas["map"].as_str()?;
    let sheet = canvas["sheet"].as_u64()?;
    let has = |name: &str| done.iter().any(|(n, _)| n == name);
    let got = |name: &str| done.iter().find(|(n, _)| n == name).map(|(_, r)| r.clone()).unwrap_or_default();
    if !has("pith_map_read") {
        return Some(Turn { text: "我先读一下这张图。".into(), calls: vec![("pith_map_read".into(), json!({ "map": map, "sheet": sheet }))], ..Default::default() });
    }
    if !has("pith_map_search") {
        let words: String = q.chars().filter(|c| !"？?。，,！!「」".contains(*c)).take(16).collect();
        return Some(Turn { text: "我在挂的原文里找找。".into(), calls: vec![("pith_map_search".into(), json!({ "map": map, "sheet": sheet, "q": words }))], ..Default::default() });
    }
    let refs: Vec<String> = crate::kb::cite::handles(&got("pith_map_search")).into_iter().take(2).map(|h| format!("[{h}]")).collect();
    let init = q.starts_with("初始化这张导图");
    if init && !has("pith_map_edit") && req.tools.iter().any(|t| t.name == "pith_map_edit") {
        let read = got("pith_map_read");
        let rev = read.lines().next()?.trim_start_matches("rev ").split('（').next()?.to_string();
        let markdown = read.split_once("\n\n").map(|(_, md)| md.to_string())?;
        let mut markdown = markdown.trim_end().to_string();
        markdown.push_str(&format!("\n- 初版（模拟） {}\n", refs.first().cloned().unwrap_or_default()));
        return Some(Turn { text: "我照写法写初版。".into(), calls: vec![("pith_map_edit".into(), json!({ "map": map, "sheet": sheet, "rev": rev, "markdown": markdown }))], ..Default::default() });
    }
    let line = if refs.is_empty() { "挂的原文里没找到相关的段落。".to_string() } else { format!("挂的原文里最相关的是这几段{}。", refs.join("")) };
    let what = if init { "加了一枝「初版（模拟）」。" } else if q.contains("点评") { "只看了图，没有改。" } else { "" };
    Some(Turn::text(format!("这是开发版的模拟回答，没有联网、不花钱。{what}{line}")))
}

/// 原文阅读器的 AI 侧栏（3.4.0 第 8 期，`reader::ai`）：读眼前这一页的第一段（`pith_read_source`），回答引它的编号
fn reader_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    if !req.system.first()?.text.contains("你在 Pith 的原文阅读器里") {
        return None;
    }
    let text = req.messages.iter().rev().filter(|m| m.role == Role::User).map(Message::text).find(|t| !t.trim().is_empty())?;
    let (_, reading) = text.rsplit_once("<reading>\n")?;
    let (reading, _) = reading.split_once("\n</reading>")?;
    let reading: serde_json::Value = serde_json::from_str(reading).ok()?;
    let first = reading["passages"].as_array().and_then(|l| l.first()).and_then(|p| p["id"].as_str()).map(str::to_string);
    let Some(first) = first else {
        return Some(Turn::text("这是开发版的模拟回答，没有联网、不花钱。眼前这一页没有读出字。"));
    };
    if !done.iter().any(|(n, _)| n == "pith_read_source") {
        return Some(Turn { text: "我先读一下眼前这一段。".into(), calls: vec![("pith_read_source".into(), json!({ "passage": first, "around": 1 }))], ..Default::default() });
    }
    let selected = if reading["selection"].is_string() { "选中的那句也看了。" } else { "" };
    Some(Turn::text(format!("这是开发版的模拟回答，没有联网、不花钱。眼前这一页从这一段讲起 [{first}]。{selected}")))
}

pub fn brain() -> Brain {
    Box::new(|req: &Request| {
        // 压缩（2.0.0 第 10 期）：照四节写一份摘要，引对话里出现过的头两个编号
        if req.system.iter().any(|b| b.text.contains(super::prompt::COMPACT_MARK)) {
            let all = req.messages.iter().map(Message::text).collect::<Vec<_>>().join("\n");
            let refs: Vec<String> = crate::kb::cite::handles(&all).into_iter().take(2).map(|h| format!("[{h}]")).collect();
            return Turn::text(format!("## 目标\n（模拟）接着站主的问题往下做。\n## 定了什么\n照站主的原话。\n## 查到什么\n读过的要点 {}\n## 还没做的\n接着回答最新的一问。", refs.join(" ")));
        }
        let q = question(req);
        let done = since_question(req);
        if req.no_tools {
            return Turn::text("（模拟）先写到这里。");
        }
        // 开发模型也走一次真实的加载流程：文献整理和补全按需给工具。
        if let Some(loader) = req.tools.iter().find(|t| t.name == "load_tools") {
            let needed: Vec<&str> = if q.contains("补全") {
                vec!["pith_library_complete"]
            } else if q.contains("作者改成") {
                vec!["pith_library_item", "pith_library_update"]
            } else if q.contains("打上") {
                if q.contains("集合") { vec!["pith_library_tag", "pith_library_collect"] } else { vec!["pith_library_tag"] }
            } else if q.contains("做一份") && q.contains("汇报") {
                vec!["pith_deck_write", "ppt_create", "ppt_chart", "pith_deck_publish"]
            } else if q.contains("改成") && q.contains('页') {
                vec!["pith_decks", "ppt_edit", "pith_deck_readback", "pith_deck_publish"]
            } else if q.contains("撤销") {
                vec!["undo_round"]
            } else {
                Vec::new()
            };
            let names: Vec<_> = needed.into_iter().filter(|name| {
                !req.tools.iter().any(|t| t.name == *name) && loader.description.lines().any(|l| l.starts_with(&format!("{name}：")))
            }).collect();
            if !names.is_empty() && !done.iter().any(|(n, _)| n == "load_tools") {
                return Turn::call("load_tools", json!({"names": names}));
            }
        }
        if let Some(t) = map_turn(req, &q, &done)
            .or_else(|| reader_turn(req, &done))
            .or_else(|| init_turn(req, &done))
            .or_else(|| ref_turn(req, &done))
            .or_else(|| plan_turn(req, &done))
            .or_else(|| undo_turn(req, &done))
            .or_else(|| attach_turn(req, &q, &done))
            .or_else(|| deck_make_turn(req, &q, &done))
            .or_else(|| deck_edit_turn(req, &q, &done))
            .or_else(|| tidy_turn(req, &done))
            .or_else(|| complete_turn(req, &done))
        {
            return t;
        }
        let has = |name: &str| done.iter().any(|(n, _)| n == name);
        if let Some(expr) = arithmetic(&q).filter(|_| !has("calculate")) {
            return Turn { text: "我先算一下。".into(), calls: vec![("calculate".into(), json!({ "expression": expr }))], ..Default::default() };
        }
        // 问题里有网址：先取回那一页
        let url = q.split(|c: char| c.is_whitespace() || "，。！？「」（）".contains(c)).find(|w| w.starts_with("http://") || w.starts_with("https://"));
        if let Some(url) = url.filter(|_| !has("pith_web_fetch") && req.tools.iter().any(|t| t.name == "pith_web_fetch")) {
            return Turn { text: "我先读一下这一页。".into(), calls: vec![("pith_web_fetch".into(), json!({ "url": url }))], ..Default::default() };
        }
        if !has("pith_search") {
            return Turn { text: "我先在原文里找找。".into(), reasoning: "先看看原文里有没有相关的段落。".into(), calls: vec![("pith_search".into(), json!({ "q": q, "limit": 4 }))], ..Default::default() };
        }
        if !has("pith_library_search") {
            // 有英文词就拿英文词搜（文献以英文为主），没有就拿整句
            let latin: Vec<&str> = q.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| w.len() >= 3).collect();
            let query: String = if latin.is_empty() { q.chars().filter(|c| !"？?。，,！!".contains(*c)).take(24).collect() } else { latin.join(" ") };
            return Turn { text: "我先在文献库里找找。".into(), reasoning: "先看看文献库里有没有相关的条目。".into(), calls: vec![("pith_library_search".into(), json!({ "q": query }))], ..Default::default() };
        }
        let found = done.iter().find(|(n, _)| n == "pith_library_search").map(|(_, r)| r.lines().next().unwrap_or("").to_string()).unwrap_or_default();
        let calc = done.iter().find(|(n, _)| n == "calculate").map(|(_, r)| format!("算出来 {r}。")).unwrap_or_default();
        let kb = done.iter().find(|(n, _)| n == "pith_search").map(|(_, r)| r.clone()).unwrap_or_default();
        let cited: Vec<String> = crate::kb::cite::handles(&kb).into_iter().take(2).map(|id| format!("[{id}]")).collect();
        let web = done.iter().find(|(n, _)| n == "pith_web_fetch").map(|(_, r)| r.clone()).unwrap_or_default();
        let web_line = match crate::kb::cite::handles(&web).first() {
            Some(h) => format!("取回的那一页里有一段 [{h}]。"),
            None => String::new(),
        };
        let kb_line = if cited.is_empty() { "原文里没找到相关的段落。".to_string() } else { format!("原文里最相关的是这几段{}，点编号能看原文。", cited.join("")) };
        Turn::text(format!(
            "这是开发版的模拟回答：没有联网、不花钱，问题本身没有被回答。正式版（或设了 PITH_REAL_MODEL=1）这里是真的模型在答。\n\n刚才照真回答的样子走了一遍：{calc}{web_line}{kb_line}在文献库里也查了一下——{found}"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_out_arithmetic_and_the_question() {
        assert_eq!(arithmetic("算一下 (120-100)/100 是多少").as_deref(), Some("(120-100)/100"));
        assert_eq!(arithmetic("1776 年的国富论"), None);
        let req = Request { messages: vec![Message::user("（今天是 2026-11-26。）\n\n斯密怎么说分工？")], ..Default::default() };
        assert_eq!(question(&req), "斯密怎么说分工？");
    }

    /// 附件：读最近附的那一份（PDF 读问的那一页），读完照结果答；草稿引用从工具结果里认
    #[test]
    fn attachments_and_deck_references() {
        let tool = |name: &str| crate::gateway::ToolSpec { name: name.into(), description: String::new(), input_schema: json!({}) };
        let first = Message::user("（今天是 2026-12-21。）\n（站主附了：ATT-1「a.pdf」（pdf 文档，用 pdf_read，file 写 ATT-1。））\n\n第 2 页讲了什么？");
        let req = Request { messages: vec![first.clone()], tools: vec![tool("pdf_read"), tool("word_read")], ..Default::default() };
        let t = attach_turn(&req, &question(&req), &[]).unwrap();
        assert_eq!(t.calls, vec![("pdf_read".to_string(), json!({ "file": "ATT-1", "pages": [2], "images": false }))]);
        let second = Message::user("（今天是 2026-12-21。）\n（站主附了：ATT-2「b.docx」（word 文档，用 word_read，file 写 ATT-2。））\n\n写了什么？");
        let req = Request { messages: vec![first, second, Message::user("（今天是 2026-12-21。）\n\n现在写了什么？")], ..req };
        assert_eq!(attach_turn(&req, &question(&req), &[]).unwrap().calls[0].1["file"], "ATT-2");
        let done = [("word_read".to_string(), "暗号是 X-1。".to_string())];
        assert!(attach_turn(&req, &question(&req), &done).unwrap().text.contains("X-1"));
        assert!(attach_turn(&Request { messages: vec![Message::user("（今天）\n\n讲了什么？")], ..Default::default() }, "讲了什么？", &[]).is_none());
        let third = Message::user("（今天是 2026-12-21。）\n（站主附了：ATT-3「c.m4a」（录音，file 写 ATT-3：audio_info 看有没有转好的稿，有就 audio_read 读，没有先 audio_transcribe 转。））\n\n这段录音讲了什么？");
        let req = Request { messages: vec![Message::user("（站主附了：ATT-1「a.pdf」（pdf 文档，用 pdf_read，file 写 ATT-1。））\n\n写了什么？"), third], tools: vec![tool("pdf_read"), tool("audio_info")], ..Default::default() };
        let t = attach_turn(&req, &question(&req), &[]).unwrap();
        assert_eq!((t.calls[0].0.as_str(), &t.calls[0].1["file"]), ("audio_info", &json!("ATT-3")));
        assert_eq!(draft_ref("好了\n\n草稿引用：`Decks/汇报/草稿-r2.pptx`（底稿 v1）。").as_deref(), Some("Decks/汇报/草稿-r2.pptx"));
    }
}
