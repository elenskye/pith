//! 证据账：一段对话读过、引过的原文，一段记一笔。
//!
//! - 从回答里存下的工具结果来（`transcript`）：结果里带 `[P123]`、`[W45]` 的记编号（知识库、网页快照、文献库 PDF 的块，
//!   技能交回的不算，见 `echoes`）；没编号的读原文工具（项目里的 `read_file`、`engine` 的读和找）记资料、位置、原话前 200 字。
//! - 模型在回答里写过的编号标 `cited`。
//! - 派生的：回答存下时记（`record`），老对话第一次打开时从存下的工具结果补（`backfill`）；删对话连带删。
//! - 谁用：压缩（`compact`：摘要块里原样列出、核摘要里的编号）、`@` 旧对话（`ledger_text`）；
//!   右侧浮出栏只认看着的这一支读过的（`on_branch`，重答丢掉的那一支读的不算）。

use std::collections::HashMap;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::common::err;
use crate::gateway::{Message, Part, Role};
use crate::kb::cite::{self, Handle};

/// 原话最多留几个字
pub const QUOTE_CHARS: usize = 200;

/// 账上的一笔
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// `P123` / `W45`；没编号的：`资料#位置`
    pub key: String,
    pub handle: Option<String>,
    pub source: String,
    pub locator: String,
    pub quote: String,
    pub tool: String,
    pub cited: bool,
}

/// 哪些工具读的是原文（没编号的也记一笔）
pub type Reads<'a> = &'a dyn Fn(&str) -> bool;

/// App 里：项目里读文件，`engine` 里不出新文件的（读、找、看）
pub fn app_reads(name: &str) -> bool {
    name == "read_file" || crate::engines::catalog().get(name).is_some_and(|t| !t.writes)
}

/// 没编号的那一笔：资料是哪个参数（先到先得）
const SOURCE_KEYS: [&str; 5] = ["file", "path", "url", "id", "uid"];
/// 位置：这几个参数照写
const LOCATOR_KEYS: [&str; 14] = ["pages", "page", "start_line", "end_line", "offset", "limit", "from", "to", "sheet", "range", "rows", "chapter", "unit", "query"];

fn source_of(input: &Value) -> String {
    SOURCE_KEYS.iter().find_map(|k| input.get(*k).and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string())))).unwrap_or_default().trim().to_string()
}

fn locator_of(input: &Value) -> String {
    LOCATOR_KEYS
        .iter()
        .filter_map(|k| {
            let v = input.get(*k)?;
            let s = match v {
                Value::String(s) => s.trim().to_string(),
                Value::Number(n) => n.to_string(),
                Value::Array(a) => a.iter().map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string())).collect::<Vec<_>>().join(","),
                _ => return None,
            };
            (!s.is_empty()).then(|| format!("{k}={}", s.chars().take(60).collect::<String>()))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 原话的前几个字（空白并成一个）
pub fn quote_of(text: &str, n: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect()
}

/// 模型写过的编号（这几回模型写的字里，和反方意见里：界面上反方块的编号一样能点开）
pub fn cited_in(turns: &[Message]) -> Vec<Handle> {
    let mut out = Vec::new();
    let texts = turns.iter().filter(|m| m.role == Role::Assistant).flat_map(|m| &m.parts).filter_map(|p| match p {
        Part::Text { text } => Some(text.clone()),
        _ => None,
    });
    let rebuttals = crate::harness::confront::rebuttals_in(turns).into_iter().map(|r| r.text);
    for text in texts.chain(rebuttals) {
        for h in cite::handles(&text) {
            if !out.contains(&h) {
                out.push(h);
            }
        }
    }
    out
}

/// 结果里的编号是模型自己写的字带回来的，不算读过原文（2.0.0 第 16 期）：技能的全文（示范的编号）、
/// Studio 里的笔记和对话摘要（各家模型写的，`pith_read`）。`load_skill` 是 3.4.0 以前存下的对话里的旧名
pub fn echoes(name: &str) -> bool {
    matches!(name, "pith_skills" | "pith_read" | "load_skill")
}

/// 一次工具结果真交回了原文的编号（证据账、报告的核对、清掉的旧结果共用）：模型自己的字带回来的没有（[`echoes`]）；
/// 别的只认每段打头的编号（`cite::leading`），材料、网页正文里本来就有的编号写法不算
pub fn delivered(name: &str, output: &str) -> Vec<Handle> {
    if name == "delegate" {
        // 只认证据字段，摘要和产出里的编号是模型写的字。末尾可能另有循环提醒。
        #[derive(Deserialize)]
        struct Handoff {
            #[serde(rename = "原文")]
            quotes: Vec<String>,
        }
        return Handoff::deserialize(&mut serde_json::Deserializer::from_str(output))
            .map(|out| cite::leading(&out.quotes.join("\n"))).unwrap_or_default();
    }
    if echoes(name) { Vec::new() } else { cite::leading(output) }
}

pub(crate) const DELEGATE_QUOTES: &str = "原文";

fn tool_results(turns: &[Message]) -> impl Iterator<Item = (&str, &Value, &str)> {
    let mut calls: HashMap<&str, (&str, &Value)> = HashMap::new();
    turns.iter().flat_map(|m| &m.parts).filter_map(move |p| match p {
        Part::ToolCall { call_id, name, input, .. } => {
            calls.insert(call_id, (name, input));
            None
        }
        Part::ToolResult { call_id, output, is_error: false, .. } => {
            let &(name, input) = calls.get(call_id.as_str())?;
            Some((name, input, output.as_str()))
        }
        _ => None,
    })
}

/// 子代理交回的短引文，按第一次读到的编号列出。
pub(crate) fn delegate_quotes(turns: &[Message]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut quotes = Vec::new();
    for (name, _, output) in tool_results(turns) {
        // 只有这些工具会在实际交回的原文前加 P/W 编号。项目文件和旧对话也可能原样含有这种字样。
        if !matches!(name, "pith_search" | "pith_read_source" | "pith_web_search" | "pith_web_fetch" | "pith_web_find" | "pith_web_paper" | "pith_web_citations" | "pith_web_paper_pdf" | "pith_web_crawl") {
            continue;
        }
        let mut lines = output.lines().peekable();
        while let Some(line) = lines.next() {
            for handle in delivered(name, line) {
                if !seen.insert(handle) {
                    continue;
                }
                let inline = line.split_once(']').map_or("", |(_, rest)| rest).trim_start_matches([' ', '：', ':']);
                let quote = if matches!(name, "pith_search" | "pith_read_source")
                    && matches!(handle, Handle::P(_)) && line.trim_start().starts_with('[')
                {
                    lines.peek().copied().filter(|next| !next.trim().is_empty() && !next.starts_with('#') && cite::leading(next).is_empty())
                        .unwrap_or(inline)
                } else {
                    inline
                };
                quotes.push(format!("[{handle}] {}", quote_of(quote, 70)));
            }
        }
    }
    quotes
}

/// 从一回（或几回）的对话里扫出账：按第一次出现的先后、不重复
pub fn scan(turns: &[Message], reads: Reads) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let cited = cited_in(turns);
    for (name, input, output) in tool_results(turns) {
        if echoes(name) {
            continue;
        }
        let hs = delivered(name, output);
        if !hs.is_empty() {
            for h in hs {
                let key = h.to_string();
                if !out.iter().any(|e| e.key == key) {
                    out.push(Entry { key: key.clone(), handle: Some(key), source: String::new(), locator: String::new(), quote: String::new(), tool: name.into(), cited: cited.contains(&h) });
                }
            }
        } else if reads(name) {
            let source = source_of(input);
            if source.is_empty() {
                continue;
            }
            let locator = locator_of(input);
            let key = if locator.is_empty() { source.clone() } else { format!("{source}#{locator}") };
            if !out.iter().any(|e| e.key == key) {
                out.push(Entry { key, handle: None, source, locator, quote: quote_of(output, QUOTE_CHARS), tool: name.into(), cited: false });
            }
        }
    }
    out
}

/// 一回存下的 body 里的对话
pub fn turns_of(body: &Value) -> Vec<Message> {
    body.get("transcript").and_then(|t| serde_json::from_value(t.clone()).ok()).unwrap_or_default()
}

/// 记一回：没记过的记上（第一次读到是这一回），这一回写过的编号标上引过
pub fn record(c: &Connection, conv: i64, message: i64, turns: &[Message], reads: Reads, now: &str) -> Result<(), String> {
    for e in scan(turns, reads) {
        c.execute(
            "INSERT INTO chat_evidence (conversation_id, message_id, key, handle, source, locator, quote, tool, cited, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) ON CONFLICT(conversation_id, key) DO NOTHING",
            params![conv, message, e.key, e.handle, e.source, e.locator, e.quote, e.tool, e.cited, now],
        )
        .map_err(err)?;
    }
    // 引过的（也可能是压缩摘要里带过来的、早先读到的）
    for h in cited_in(turns) {
        c.execute("UPDATE chat_evidence SET cited = 1 WHERE conversation_id = ?1 AND key = ?2", params![conv, h.to_string()]).map_err(err)?;
    }
    Ok(())
}

/// 存下的一条回答记进账（对话的 uid、消息的行号）
pub fn record_message(c: &Connection, uid: &str, message: i64, reads: Reads, now: &str) -> Result<(), String> {
    let conv = super::store::conv_id(c, uid)?;
    let (author, body) = super::store::message_body(c, message)?;
    if author == "you" {
        return Ok(());
    }
    record(c, conv, message, &turns_of(&body), reads, now)
}

/// 老对话（第 10 期以前的）：账是空的就从存下的工具结果补一遍。交回补了几笔
pub fn backfill(c: &Connection, uid: &str, reads: Reads, now: &str) -> Result<usize, String> {
    let conv = super::store::conv_id(c, uid)?;
    let has: i64 = c.query_row("SELECT COUNT(*) FROM chat_evidence WHERE conversation_id = ?1", [conv], |r| r.get(0)).map_err(err)?;
    if has > 0 {
        return Ok(0);
    }
    let mut st = c.prepare("SELECT id, body FROM messages WHERE conversation_id = ?1 AND author <> 'you' AND body LIKE '%\"transcript\"%' ORDER BY position").map_err(err)?;
    let rows = st.query_map([conv], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
    for (id, body) in rows {
        let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        record(c, conv, id, &turns_of(&body), reads, now)?;
    }
    c.query_row("SELECT COUNT(*) FROM chat_evidence WHERE conversation_id = ?1", [conv], |r| r.get::<_, i64>(0)).map(|n| n as usize).map_err(err)
}

/// 看着的这一支读过、引过的（右侧浮出栏用）：照压缩的做法，从这一支存下的工具结果现扫，
/// 重答丢掉的那一支读的、引的都不算
pub fn on_branch(c: &Connection, uid: &str, reads: Reads) -> Result<Vec<Entry>, String> {
    let conv = super::store::get(c, uid)?;
    let turns: Vec<Message> = conv.messages.iter().filter(|m| m.author != "you").flat_map(|m| turns_of(&m.body)).collect();
    Ok(scan(&turns, reads))
}

/// 一段对话的账（库里的，所有支：先读到的在前）。程序里都按这一支现扫（`on_branch`），测试看库里记了什么
#[cfg(test)]
pub fn list(c: &Connection, uid: &str) -> Result<Vec<Entry>, String> {
    let conv = super::store::conv_id(c, uid)?;
    let mut st = c.prepare("SELECT key, handle, source, locator, quote, tool, cited FROM chat_evidence WHERE conversation_id = ?1 ORDER BY id").map_err(err)?;
    st.query_map([conv], |r| Ok(Entry { key: r.get(0)?, handle: r.get(1)?, source: r.get(2)?, locator: r.get(3)?, quote: r.get(4)?, tool: r.get(5)?, cited: r.get::<_, i64>(6)? != 0 }))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)
}

/// 给模型看的账里，引过的每一笔原话抄几个字
const LEDGER_QUOTE: usize = 120;

/// 证据账写成给模型看的几行：引过的带出处、位置和原话开头；只读过的按出处列编号；没编号的写资料、位置、原话开头
/// （压缩的摘要块、`@` 旧对话共用）
pub fn ledger_text(c: &rusqlite::Connection, ledger: &[Entry]) -> Result<String, String> {
    let known: Vec<&String> = ledger.iter().filter_map(|e| e.handle.as_ref()).collect();
    let hs: Vec<Handle> = cite::handles(&known.iter().map(|k| format!("[{k}]")).collect::<String>());
    let cites = cite::cites(c, &hs)?;
    let mut cited = String::new();
    let mut seen: Vec<(String, Vec<String>)> = Vec::new();
    let mut loose = String::new();
    for e in ledger {
        match &e.handle {
            Some(h) => {
                let found = cites.iter().find(|x| x.key.map(|k| k.to_string()).as_deref() == Some(h));
                let src = found.map(|x| x.src.clone()).unwrap_or_default();
                if e.cited {
                    let (loc, quote) = found.map(|x| (x.loc.clone(), quote_of(&x.text, LEDGER_QUOTE))).unwrap_or_default();
                    cited.push_str(&format!("- [{h}] {src} {loc}：「{quote}」\n"));
                } else {
                    match seen.iter_mut().find(|(s, _)| *s == src) {
                        Some((_, v)) => v.push(h.clone()),
                        None => seen.push((src, vec![h.clone()])),
                    }
                }
            }
            None => loose.push_str(&format!("- {} {}：「{}」\n", e.source, e.locator, quote_of(&e.quote, LEDGER_QUOTE))),
        }
    }
    let mut out = cited;
    for (src, hs) in seen {
        out.push_str(&format!("- {}：{}\n", if src.is_empty() { "（出处不明）" } else { &src }, hs.iter().map(|h| format!("[{h}]")).collect::<Vec<_>>().join(" ")));
    }
    out.push_str(&loose);
    Ok(out)
}

/// 这段对话用到的资料里的一份（右侧浮出栏的下半，2.0.0 第 13 期）
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SourceGroup {
    /// 资料名：书名、网页标题、PDF 标题
    pub source: String,
    /// 和回答 body 的 `cites` 同一个样子
    pub cites: Vec<cite::Cite>,
}

/// 账里引过的（`cited`，看着的这一支的），按资料分组；先引到的资料在前，组里照读到的先后。
/// 号是这一支对话里连着编的那个（2.0.3）；回答里没出现过的（只在过程话里引过）是 0
pub fn sources(c: &Connection, uid: &str) -> Result<Vec<SourceGroup>, String> {
    let ledger = on_branch(c, uid, &|_| false)?;
    let hs: Vec<Handle> = ledger.iter().filter(|e| e.cited).filter_map(|e| e.handle.as_ref()).flat_map(|h| cite::handles(&format!("[{h}]"))).collect();
    let table = super::numbers::of_conversation(&super::store::get(c, uid)?);
    let mut out: Vec<SourceGroup> = Vec::new();
    for mut x in cite::cites(c, &hs)? {
        x.n = x.key.and_then(|h| table.get(h)).unwrap_or(0);
        match out.iter_mut().find(|g| g.source == x.src) {
            Some(g) => g.cites.push(x),
            None => out.push(SourceGroup { source: x.src.clone(), cites: vec![x] }),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::gateway::{Message, Part, Role};

    /// 反方意见里引的编号（主模型正文没再提）也算引过：右栏「用到的资料」照样列出、压缩时有原话
    #[test]
    fn a_handle_cited_only_in_a_rebuttal_counts_as_cited() {
        let handoff = json!({ "摘要": "反方：样本太小 [P2]。", "原文": ["[P2] 样本只有十户"], "结束": "做完", "用量": { "模型": "neon" } });
        let turns = vec![
            Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: "a".into(), name: "delegate".into(), input: json!({ "role": "auditor", "task": "审", "title": "审" }), signature: None }] },
            Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "a".into(), output: format!("{handoff:#}"), is_error: false, loaded: Vec::new(), images: vec![] }] },
            Message { role: Role::Assistant, parts: vec![Part::Text { text: "推荐 A [P1]。".into() }] },
        ];
        let cited = super::cited_in(&turns);
        assert!(cited.contains(&super::Handle::P(1)) && cited.contains(&super::Handle::P(2)), "{cited:?}");
        let ledger = super::scan(&turns, &|_| false);
        let p2 = ledger.iter().find(|e| e.key == "P2").expect("auditor 读到的记进账");
        assert!(p2.cited, "{ledger:?}");
        // worker 交回的摘要不算反方，里面的编号不算引过
        let mut worker = turns.clone();
        if let Part::ToolCall { input, .. } = &mut worker[0].parts[0] {
            input["role"] = "worker".into();
        }
        assert!(!super::scan(&worker, &|_| false).iter().find(|e| e.key == "P2").unwrap().cited);
    }
}
