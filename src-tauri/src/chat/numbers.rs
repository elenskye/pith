//! 引用编号整段对话连着编（2.0.3，站主 12-07 定）。
//!
//! - 一支对话一张表（`cite::Numbers`）：按这一支从头到尾第一次被引的先后，同一段原文在这一支里永远是同一个号，
//!   后一条回答里新引的接着往下编。重答分出来的另一支沿着自己的祖先算（表只从这一支存下的消息里拼）。
//! - 号在存的时候写死在 body 里（`cites[].n`、`cites[].handle` 和换好的正文），以后打开不重算；表就从存下的 `cites` 拼。
//!   回答、请来的角色那一条、后台任务卡都进表；交付卡存进知识库的正文、调查报告各自从 1 编（拿出去单独看）。
//! - 站主照界面上的号写 `[3]`：发给模型的那一句末尾附一句它是哪一段（`alias_note`）；模型回答里光秃秃的 `[3]`
//!   只有站主这一回那句写过、且在表里时才当成那一段画（`Turn::aliases`），别的原样留着（可能是论文自己的参考文献号）。
//! - 老对话（2.0.3 以前，每条各自从 1 编）：第一次打开时照新规矩重排一遍（`backfill`），重排前先核对能原样还原出存下的
//!   正文，核不上的那条不动、它的号照样占着，后面接着往下编（不撞）。设置里记一笔，只做一次。

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::store::{self, Message};
use crate::common::err;
use crate::kb::cite::{self, Cite, Handle, Numbers};

/// 设置里记「这段对话补过编号了」的键
pub fn mark_key(uid: &str) -> String {
    format!("chat_numbers:{uid}")
}

/// 存下的一条的页边注：（是哪一段, 号）。2.0.3 以前存的没有 `handle`：知识库的块从 `passage` 认，网页认不出
fn noted(body: &Value) -> Vec<(Option<Handle>, usize)> {
    let Some(cs) = body.get("cites").and_then(Value::as_array) else { return Vec::new() };
    cs.iter()
        .filter_map(|x| {
            let n = x.get("n").and_then(Value::as_u64)? as usize;
            let h = x.get("handle").and_then(Value::as_str).and_then(Handle::parse).or_else(|| x.get("passage").and_then(Value::as_i64).map(Handle::P));
            Some((h, n))
        })
        .collect()
}

/// 由这一支存下的消息拼出编号表
pub fn table(messages: &[Message]) -> Numbers {
    let mut t = Numbers::default();
    for m in messages.iter().filter(|m| m.author != "you") {
        for (h, n) in noted(&m.body) {
            t.note(h, n);
        }
    }
    t
}

/// 站主写的光秃秃的 `[n]` 里，表里有的：（号, 那一段）
pub fn aliases_in(text: &str, table: &Numbers) -> Vec<(usize, Handle)> {
    cite::bare(text).into_iter().filter_map(|n| Some((n, table.handle_of(n)?))).collect()
}

/// 发给模型的那一句末尾附的：站主说的 [3] 是哪一段（表里没有的号不管）
pub fn alias_note(text: &str, table: &Numbers) -> Option<String> {
    let a = aliases_in(text, table);
    if a.is_empty() {
        return None;
    }
    let parts: Vec<String> = a.iter().map(|(n, h)| format!("[{n}] 是 [{h}]")).collect();
    Some(format!("（站主说的 {}。）", parts.join("，")))
}

/// 往这段对话里写带编号的消息之前取这一支：没补过编号的老对话先补（补过的只查一次设置），
/// 不然新写的号和之后重排的老号会撞。可以在别人的事务里调（`Tx` 是 SAVEPOINT，能套）
pub fn numbered(c: &Connection, uid: &str) -> Result<store::Conversation, String> {
    backfill(c, uid)?;
    store::get(c, uid)
}

/// 一回要的：这一支到现在的表、站主这一回那句里光秃秃的号
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turn {
    pub table: Numbers,
    pub aliases: Vec<(usize, Handle)>,
}

impl Turn {
    /// `messages` 是这一支（`store::get`）；`skip` 那一条不算（停在 ASK 卡上先存过、这一回要写回去的那条）。
    /// 站主写的号只在他最后那句还没被主角色答过时才认
    pub fn of(messages: &[Message], skip: Option<i64>) -> Turn {
        let ms: Vec<Message> = messages.iter().filter(|m| Some(m.id) != skip).cloned().collect();
        let table = table(&ms);
        // 站主那一句后面主角色已经答过（后台的活做完自己接的一回）：那句里的号不算这一回的
        let last = ms.iter().rposition(|m| m.author == "you");
        let answered = last.is_some_and(|i| ms[i + 1..].iter().any(|m| m.author != super::tasks::AUTHOR && !super::guest::is_guest(&m.body)));
        let said = last.filter(|_| !answered).and_then(|i| ms[i].body.get("text").and_then(Value::as_str)).unwrap_or("");
        let aliases = aliases_in(said, &table);
        Turn { table, aliases }
    }

    /// 从库里取这一支再算（先补老对话的编号，见 [`numbered`]）
    pub fn load(c: &Connection, uid: &str, skip: Option<i64>) -> Result<Turn, String> {
        Ok(Turn::of(&numbered(c, uid)?.messages, skip))
    }

    /// 一段回答里的编号：查库、照表给号（新的接着往下编，记进表）
    pub fn cites(&mut self, c: &Connection, text: &str) -> Result<Vec<Cite>, String> {
        cite::cites_in(c, &cite::handles(&cite::with_aliases(text, &self.aliases)), &mut self.table)
    }

    /// 正在写的正文换成 [n]（和存下时一样：查过库里没有的不给号）
    pub fn live(&self, text: &str, gone: &[Handle]) -> String {
        cite::number_live(text, &self.table, &self.aliases, gone)
    }
}

/// 一段对话这一支的表（右侧浮出栏、摘要给人看的那一份用）
pub fn of_conversation(conv: &store::Conversation) -> Numbers {
    table(&conv.messages)
}

/// 摘要给人看的那一份：表里有的编号换成 [n]，没有的去掉
pub fn summary_for_ui(text: &str, table: &Numbers) -> String {
    cite::number_or_drop(text, |h| table.get(h))
}

// ---------- 老对话补编号 ----------

/// 老对话第一次打开：每条照新规矩重排（所有支，每条沿着自己的祖先算）。交回改了几条
pub fn backfill(c: &Connection, uid: &str) -> Result<usize, String> {
    let key = mark_key(uid);
    if crate::metadata::setting(c, &key)?.is_some() {
        return Ok(0);
    }
    let conv = store::conv_id(c, uid)?;
    let t = store::tree(c, conv)?;
    let links: Vec<(i64, Option<i64>, String)> = t.links().map(|(i, p, a)| (i, p, a.to_string())).collect();
    let tx = crate::common::Tx::begin(c)?;
    let mut tables: std::collections::HashMap<i64, Numbers> = std::collections::HashMap::new();
    let mut changed = 0;
    for (id, parent, author) in links {
        let mut table = parent.and_then(|p| tables.get(&p)).cloned().unwrap_or_default();
        if author != "you" {
            let (_, body) = store::message_body(c, id)?;
            if let Some(new) = renumber(c, &body, &mut table) {
                c.execute("UPDATE messages SET body = ?2 WHERE id = ?1", params![id, new.to_string()]).map_err(err)?;
                changed += 1;
            }
        }
        tables.insert(id, table);
    }
    c.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, '1')", [&key]).map_err(err)?;
    tx.commit()?;
    Ok(changed)
}

/// 一条存下的：照表重排，交回新的 body（不用改、改不了的交回 None，号照样记进表）
fn renumber(c: &Connection, body: &Value, table: &mut Numbers) -> Option<Value> {
    let cites = body.get("cites").and_then(Value::as_array).filter(|cs| !cs.is_empty())?;
    let keep = |table: &mut Numbers| {
        for (h, n) in noted(body) {
            table.note(h, n);
        }
    };
    // 2.0.3 以后存的：号已经是连着编的
    if cites.iter().all(|x| x.get("handle").is_some()) {
        keep(table);
        return None;
    }
    let guest = super::guest::is_guest(body);
    let task = body.get("task").and_then(|t| t.get("report")).and_then(Value::as_str);
    let said = body.get("said").and_then(Value::as_str);
    // 原样的文字（编号还是 [P123]）和存下的样子；回答从 transcript 取，项目里外的工具箱各试一次
    let raws: Vec<String> = match (guest, task, said) {
        (true, _, Some(s)) | (false, Some(_), Some(s)) => vec![s.to_string()],
        (false, None, _) => {
            let turns = super::evidence::turns_of(body);
            if turns.is_empty() {
                vec![]
            } else {
                [false, true].iter().map(|p| crate::harness::answer_text(&turns, &crate::harness::tools::Toolbox::for_chat(*p))).collect()
            }
        }
        _ => vec![],
    };
    let shown_paras: Vec<String> = body.get("paragraphs").and_then(Value::as_array).map(|ps| ps.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let matches = |raw: &str, order: &[Handle]| {
        let old = cite::number(raw, order);
        match task {
            Some(r) if !guest => old == r,
            _ => super::body::paragraphs(&old) == shown_paras,
        }
    };
    let Some((raw, order)) = raws.iter().find_map(|raw| {
        let order = align(c, cites, &cite::handles(raw))?;
        matches(raw, &order).then(|| (raw.clone(), order))
    }) else {
        keep(table);
        return None;
    };
    let mut new_cites = Vec::with_capacity(cites.len());
    let mut map: Vec<(Handle, usize)> = Vec::new();
    for (x, h) in cites.iter().zip(&order) {
        let n = table.assign(*h);
        map.push((*h, n));
        let mut x = x.clone();
        x["n"] = json!(n);
        x["handle"] = json!(h.to_string());
        new_cites.push(x);
    }
    let text = cite::number_by(&raw, |h| map.iter().find(|(x, _)| *x == h).map(|(_, n)| *n));
    let mut out = body.clone();
    out["cites"] = Value::Array(new_cites);
    if task.is_some() && !guest {
        out["task"]["report"] = json!(text);
    } else {
        out["paragraphs"] = json!(super::body::paragraphs(&text));
    }
    Some(out)
}

/// 存下的页边注（老的：按先后从 1 编）对上原文里的编号：库里那时就没有的编号跳过。对不上交回 None。
/// 网页的那一块要还在库里、在页边注记的那一页上、原文也一样，才算对上（老的页边注没记块号）
fn align(c: &Connection, cites: &[Value], hs: &[Handle]) -> Option<Vec<Handle>> {
    let mut out = Vec::with_capacity(cites.len());
    let mut j = 0;
    for (i, x) in cites.iter().enumerate() {
        if x.get("n").and_then(Value::as_u64) != Some(i as u64 + 1) {
            return None;
        }
        let passage = x.get("passage").and_then(Value::as_i64);
        let web = x.get("webPage").and_then(Value::as_i64);
        let text = x.get("text").and_then(Value::as_str);
        loop {
            let h = *hs.get(j)?;
            j += 1;
            let ok = match h {
                Handle::P(p) => passage == Some(p),
                Handle::W(b) => passage.is_none() && web.is_some_and(|page| same_block(c, b, page, text)),
            };
            if ok {
                out.push(h);
                break;
            }
        }
    }
    Some(out)
}

/// 网页的块 `b` 还在、在第 `page` 页上、原文是 `text`（没记原文的不比）。查不了库的算对不上
fn same_block(c: &Connection, b: i64, page: i64, text: Option<&str>) -> bool {
    match crate::web::store::block(c, b) {
        Ok(Some((block, _))) => block.page_id == page && text.is_none_or(|t| t == block.text),
        _ => false,
    }
}
