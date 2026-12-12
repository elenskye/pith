//! 对话、Picky 的存取（migration 0010）。
//!
//! - Picky：默认的写在这里（`DEFAULT`），roles 表里只用 uid 为 `pith` 的那一行（启动时补上，`ensure_picky`）。
//! - 对话：消息的 body 是 JSON（前端照它画：你说的话、Pith 的状态行、段落、编号、反问、交付卡）。
//!   点名了技能的对话连着技能的那一次（`link`）。
//! - 知识库在 `crate::kb`（1.1.0 第 3 期从这里挪出去：材料能进多个库、段落块、检索）。

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::common::{err, new_uid};

// ---------- Picky ----------

/// Picky 的 uid（回答这一条的作者也写它；库里 `roles` 只用这一行）
pub const PICKY: &str = "pith";

/// 唯一的角色 Picky（库里 `roles` 那一行；`kb`、`skills` 两列 2.0.0 第 9 期起不读不写）
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Role {
    pub uid: String,
    pub name: String,
    pub mark: String,
    pub line: String,
    pub prompt: String,
    /// Picky 的预设（预设的 id：没设的、认不得的读出来是「日常」，存的时候必填）
    pub model: String,
    /// 头像：Pith 头像库里的一张（`marks/avatars/<键>.svg`）
    pub avatar: String,
}

/// 默认的 Picky：名字、头像字、头像、一句话、提示词
const DEFAULT: (&str, &str, &str, &str, &str) = ("Picky", "P", "picky", "挑剔、追出处 · 默认", "你是 Picky，站主的研究助手，挑剔、追出处。先给结论，再给依据：每个判断都要有出处编号，找不到出处就直说没找到，不编、不凑；站主说得不对、证据不够，直接指出来，不顺着说。该用哪个技能自己挑。");

/// 2.0.0 第 12 期以前默认角色的名字、一句话、提示词：站主改过别的、这几样没动的，跟着换成 Picky 的
const OLD_PITH: (&str, &str, &str) = ("Pith", "研究助手 · 默认", "你是站主的研究助手。什么都能问：先给结论，再给依据和编号；该用哪个技能自己挑。");

fn default_picky() -> Role {
    let (name, mark, avatar, line, prompt) = DEFAULT;
    Role { uid: PICKY.into(), name: name.into(), mark: mark.into(), line: line.into(), prompt: prompt.into(), model: String::new(), avatar: avatar.into() }
}

/// 启动、恢复备份以后：库里没有 Picky 那一行就照默认补上
pub fn ensure_picky(c: &Connection) {
    let d = default_picky();
    let now = crate::text::now_iso();
    if let Err(e) = c.execute(
        "INSERT OR IGNORE INTO roles (uid, name, mark, line, prompt, model, avatar, position, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, 0, ?7, ?7)",
        params![d.uid, d.name, d.mark, d.line, d.prompt, d.avatar, now],
    ) {
        eprintln!("补不上 Picky：{e}");
    }
}

/// Picky：库里那一行（没有就照默认）。预设没设的、删掉了的填「日常」（2.0.0 第 15 期）
pub fn picky(c: &Connection) -> Result<Role, String> {
    let d = default_picky();
    let row = c
        .query_row("SELECT name, mark, line, prompt, model, avatar FROM roles WHERE uid = ?1", [PICKY], |r| {
            Ok(Role { uid: PICKY.into(), name: r.get(0)?, mark: r.get(1)?, line: r.get(2)?, prompt: r.get(3)?, model: r.get(4)?, avatar: r.get(5)? })
        })
        .optional()
        .map_err(err)?;
    let mut r = match row {
        Some(mut r) => {
            for (old, now, was) in [(&mut r.name, &d.name, OLD_PITH.0), (&mut r.line, &d.line, OLD_PITH.1), (&mut r.prompt, &d.prompt, OLD_PITH.2)] {
                if old.trim() == was {
                    *old = now.clone();
                }
            }
            if r.avatar.is_empty() && r.mark == d.mark {
                r.avatar = d.avatar.clone();
            }
            r
        }
        None => d,
    };
    r.model = crate::gateway::presets::choose(&crate::gateway::presets::known_ids(c), None, Some(&r.model));
    Ok(r)
}

/// 改 Picky 的提示词和预设（预设必填，2.0.0 第 15 期）
pub fn picky_save(c: &Connection, prompt: &str, preset: &str, now: &str) -> Result<Role, String> {
    let preset = preset.trim();
    if preset.is_empty() {
        return Err("要挑一个预设。".into());
    }
    if !crate::gateway::presets::known_ids(c).iter().any(|k| k == preset) {
        return Err("没有这个预设。".into());
    }
    ensure_picky(c);
    c.execute("UPDATE roles SET prompt = ?2, model = ?3, updated_at = ?4 WHERE uid = ?1", params![PICKY, prompt.trim(), preset, now]).map_err(err)?;
    picky(c)
}

// ---------- 对话 ----------

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConvSummary {
    pub uid: String,
    /// 属于哪个项目（2.0.0，项目的 uid）
    pub project: Option<String>,
    pub title: String,
    pub skill: Option<String>,
    pub ref_uid: Option<String>,
    pub stage: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    /// 行号（只在 Rust 里用：证据账、压缩盖到哪）
    #[serde(skip)]
    pub id: i64,
    pub position: i64,
    pub author: String,
    pub body: Value,
    pub created_at: String,
    /// 站主这一句重答过（2.0.0 第 10 期）：同一处的几版，看着的是第几版
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variants: Option<Variants>,
}

/// 同一处的几版（站主那一句连同后面的回答一起换）
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Variants {
    /// 看着的是第几版（从 1 起）
    pub index: usize,
    /// 每一版站主那一句的位置（按先后）
    pub positions: Vec<i64>,
}

/// 压过的地方（2.0.0 第 10 期）：盖到哪一条、摘要
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SummaryMark {
    /// 盖到这一条（含）的位置：界面在它后面画一条细线
    pub upto: i64,
    /// 模型写的摘要（编号核过）
    pub text: String,
    /// 压之前、之后估的对话多大（只在 Rust 里用：自动压的判断）
    #[serde(skip)]
    pub tokens_before: i64,
    #[serde(skip)]
    pub tokens_after: i64,
    #[serde(skip)]
    pub created_at: String,
    /// 发给模型的整块（摘要、站主的原话、ASK 的回答、证据账），只在 Rust 里用
    #[serde(skip)]
    pub block: String,
    #[serde(skip)]
    pub upto_id: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub uid: String,
    pub title: String,
    pub kbs: Vec<String>,
    pub skill: Option<String>,
    pub ref_uid: Option<String>,
    /// 属于哪个项目（2.0.0，项目的 uid）
    pub project: Option<String>,
    pub stage: i64,
    pub created_at: String,
    pub updated_at: String,
    pub messages: Vec<Message>,
    /// 正在后台回答（1.1.0）
    pub running: bool,
    /// 等着站主回答的 ASK 卡（2.0.0 第 5 期；正在回答时看 `chat_live` 的那张）
    pub pending: Option<Value>,
    /// 看着的这一支上压过的地方（2.0.0 第 10 期），先后排
    pub summaries: Vec<SummaryMark>,
    /// 这段对话换过的预设（2.0.0 第 15 期，输入框下面换的）：null = 跟着 Picky 的
    pub preset: Option<String>,
    /// 这一回实际用的预设 id：换过的 → Picky 的 → 「日常」（删掉了的跳过）
    pub preset_effective: String,
}

pub(crate) fn conv_id(c: &Connection, uid: &str) -> Result<i64, String> {
    c.query_row("SELECT id FROM conversations WHERE uid = ?1", [uid], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| "这段对话不存在了。".to_string())
}

/// 标题：第一句话，太长截到 40 个字
pub fn title_of(text: &str) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.trim();
    if t.chars().count() > 40 { format!("{}……", t.chars().take(40).collect::<String>()) } else if t.is_empty() { "新对话".into() } else { t.to_string() }
}

/// 换这段对话勾的知识库
pub fn set_kbs(c: &Connection, uid: &str, kbs: &[String]) -> Result<(), String> {
    let n = c.execute("UPDATE conversations SET kbs = ?1 WHERE uid = ?2", params![serde_json::to_string(kbs).map_err(err)?, uid]).map_err(err)?;
    if n == 0 {
        return Err("找不到这段对话".into());
    }
    Ok(())
}

pub fn create(c: &Connection, title: &str, kbs: &[String], skill: Option<&str>, ref_uid: Option<&str>, now: &str) -> Result<String, String> {
    let uid = new_uid()?;
    c.execute(
        "INSERT INTO conversations (uid, title, kbs, skill, ref_uid, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![uid, title_of(title), serde_json::to_string(kbs).map_err(err)?, skill, ref_uid, now],
    )
    .map_err(err)?;
    Ok(uid)
}

pub fn add_message(c: &Connection, uid: &str, author: &str, body: &Value, now: &str) -> Result<(), String> {
    add_message_id(c, uid, author, body, now).map(|_| ())
}

/// 同 `add_message`，交回这条消息的行号（ASK 卡等着时先存一份，答了接着写进它）。接在看着的那一支后面
pub fn add_message_id(c: &Connection, uid: &str, author: &str, body: &Value, now: &str) -> Result<i64, String> {
    let id = conv_id(c, uid)?;
    let parent = tree(c, id)?.leaf().unwrap_or(0);
    insert(c, id, parent, 1, author, body, now)
}

/// 这一条在不在看着的那一支上
pub fn on_path(c: &Connection, uid: &str, message: i64) -> Result<bool, String> {
    Ok(tree(c, conv_id(c, uid)?)?.path().contains(&message))
}

/// 一段对话的全部消息（所有支），按位置排
fn get_all(c: &Connection, id: i64) -> Result<Vec<Message>, String> {
    let mut st = c.prepare("SELECT id, position, author, body, created_at FROM messages WHERE conversation_id = ?1 ORDER BY position").map_err(err)?;
    st.query_map([id], |r| {
        let body: String = r.get(3)?;
        Ok(Message { id: r.get(0)?, position: r.get(1)?, author: r.get(2)?, body: serde_json::from_str(&body).unwrap_or(Value::Null), created_at: r.get(4)?, variants: None })
    })
    .map_err(err)?
    .collect::<Result<Vec<_>, _>>()
    .map_err(err)
}

/// 一条消息的位置（行号 → position）
pub fn position_of(c: &Connection, id: i64) -> Result<i64, String> {
    c.query_row("SELECT position FROM messages WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| "那条消息不在了。".to_string())
}

/// 插一条、它成了看着的那一支的最后一条
fn insert(c: &Connection, id: i64, parent: i64, variant: i64, author: &str, body: &Value, now: &str) -> Result<i64, String> {
    c.execute(
        "INSERT INTO messages (conversation_id, position, author, body, created_at, parent_id, variant)
         VALUES (?1, (SELECT COALESCE(MAX(position), 0) + 1 FROM messages WHERE conversation_id = ?1), ?2, ?3, ?4, ?5, ?6)",
        params![id, author, body.to_string(), now, parent, variant],
    )
    .map_err(err)?;
    let message = c.last_insert_rowid();
    c.execute("UPDATE conversations SET leaf_id = ?2 WHERE id = ?1", params![id, message]).map_err(err)?;
    // 对话越常被照料长得越好：三问以上「生长」，十问以上「常青」
    c.execute(
        "UPDATE conversations SET updated_at = ?2,
           stage = (SELECT CASE WHEN n >= 20 THEN 2 WHEN n >= 6 THEN 1 ELSE 0 END FROM (SELECT COUNT(*) AS n FROM messages WHERE conversation_id = ?1))
         WHERE id = ?1",
        params![id, now],
    )
    .map_err(err)?;
    Ok(message)
}

// ---------- 一支（重答，2.0.0 第 10 期） ----------

/// 一段对话的消息树：每条的上一条（老消息 parent_id 空着：按先后的上一条）、看着的那一支的最后一条
pub(crate) struct Tree {
    /// （行号, 位置, 上一条, 第几版, 作者），按位置排
    rows: Vec<(i64, i64, Option<i64>, i64, String)>,
    leaf: Option<i64>,
}

impl Tree {
    fn parent(&self, id: i64) -> Option<i64> {
        self.rows.iter().find(|r| r.0 == id).and_then(|r| r.2)
    }

    fn children(&self, id: Option<i64>) -> impl Iterator<Item = &(i64, i64, Option<i64>, i64, String)> {
        self.rows.iter().filter(move |r| r.2 == id)
    }

    /// 看着的那一支的最后一条
    pub fn leaf(&self) -> Option<i64> {
        self.leaf
    }

    /// 看着的那一支：从头到 leaf 的行号
    pub fn path(&self) -> Vec<i64> {
        let mut out = Vec::new();
        let mut at = self.leaf;
        while let Some(id) = at {
            if out.contains(&id) {
                break;
            }
            out.push(id);
            at = self.parent(id);
        }
        out.reverse();
        out
    }

    /// 每一条（行号, 上一条, 作者），按位置排（老对话补编号用，2.0.3）
    pub fn links(&self) -> impl Iterator<Item = (i64, Option<i64>, &str)> {
        self.rows.iter().map(|r| (r.0, r.2, r.4.as_str()))
    }

    /// 一条往下走到底：每一步走最新的那一条
    fn deepest(&self, from: i64) -> i64 {
        let mut at = from;
        while let Some(next) = self.children(Some(at)).map(|r| r.0).max() {
            at = next;
        }
        at
    }

    /// 站主这一句的几版（同一个上一条的、站主说的）：（行号, 位置），按先后
    fn siblings(&self, id: i64) -> Vec<(i64, i64)> {
        let parent = self.parent(id);
        self.children(parent).filter(|r| r.4 == "you").map(|r| (r.0, r.1)).collect()
    }
}

pub(crate) fn tree(c: &Connection, conv: i64) -> Result<Tree, String> {
    let mut st = c.prepare("SELECT id, position, parent_id, variant, author FROM messages WHERE conversation_id = ?1 ORDER BY position").map_err(err)?;
    let raw = st
        .query_map([conv], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?)))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    let mut rows = Vec::with_capacity(raw.len());
    let mut prev: Option<i64> = None;
    for (id, pos, parent, variant, author) in raw {
        let parent = match parent {
            Some(0) => None,
            Some(p) => Some(p),
            None => prev,
        };
        rows.push((id, pos, parent, variant, author));
        prev = Some(id);
    }
    let stored: Option<i64> = c.query_row("SELECT leaf_id FROM conversations WHERE id = ?1", [conv], |r| r.get(0)).optional().map_err(err)?.flatten();
    let leaf = stored.filter(|l| rows.iter().any(|r| r.0 == *l)).or_else(|| rows.last().map(|r| r.0));
    Ok(Tree { rows, leaf })
}

/// 重答：站主那一句（`position`）另起一版，接在它原来的上一条后面，成了看着的那一支。交回新的那条的行号
pub fn add_variant(c: &Connection, uid: &str, position: i64, text: &str, body: &Value, now: &str) -> Result<i64, String> {
    let id = conv_id(c, uid)?;
    let t = tree(c, id)?;
    let (target, _) = message_at(c, uid, position)?;
    if !t.path().contains(&target) {
        return Err("那一句不在看着的这一支上了。".into());
    }
    if t.rows.iter().find(|r| r.0 == target).is_none_or(|r| r.4 != "you") {
        return Err("只能重答站主说的那一句。".into());
    }
    if text.trim().is_empty() {
        return Err("这一句是空的。".into());
    }
    let variant = t.siblings(target).iter().filter_map(|(sid, _)| t.rows.iter().find(|r| r.0 == *sid).map(|r| r.3)).max().unwrap_or(1) + 1;
    insert(c, id, t.parent(target).unwrap_or(0), variant, "you", body, now)
}

/// 换着看：站主那一句的另一版（`position`），看那一版往下最新的那一支
pub fn show_variant(c: &Connection, uid: &str, position: i64) -> Result<(), String> {
    let id = conv_id(c, uid)?;
    let t = tree(c, id)?;
    let (target, _) = message_at(c, uid, position)?;
    let leaf = t.deepest(target);
    c.execute("UPDATE conversations SET leaf_id = ?2 WHERE id = ?1", params![id, leaf]).map_err(err)?;
    Ok(())
}

// ---------- 压缩摘要（2.0.0 第 10 期，`chat::compact`） ----------

/// 存一份摘要
#[allow(clippy::too_many_arguments)]
pub fn summary_add(c: &Connection, uid: &str, upto_id: i64, summary: &Value, before: i64, after: i64, cost_usd: f64, model: &str, now: &str) -> Result<(), String> {
    let id = conv_id(c, uid)?;
    c.execute(
        "INSERT INTO chat_summaries (conversation_id, upto_id, summary, tokens_before, tokens_after, cost_usd, model, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id, upto_id, summary.to_string(), before, after, cost_usd, model, now],
    )
    .map_err(err)?;
    Ok(())
}

/// 这一支上的摘要（盖到的那一条在这一支上），按盖到哪排
fn summaries_on(c: &Connection, conv: i64, path: &[(i64, i64)]) -> Result<Vec<SummaryMark>, String> {
    let mut st = c.prepare("SELECT upto_id, summary, tokens_before, tokens_after, created_at FROM chat_summaries WHERE conversation_id = ?1 ORDER BY id").map_err(err)?;
    let rows = st
        .query_map([conv], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?)))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    let mut out: Vec<SummaryMark> = rows
        .into_iter()
        .filter_map(|(upto_id, s, before, after, created_at)| {
            let (_, upto) = *path.iter().find(|(id, _)| *id == upto_id)?;
            let v: Value = serde_json::from_str(&s).unwrap_or(Value::Null);
            let get = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            Some(SummaryMark { upto, text: get("text"), block: get("block"), tokens_before: before, tokens_after: after, created_at, upto_id })
        })
        .collect();
    out.sort_by_key(|m| m.upto);
    Ok(out)
}

/// 一条消息的（作者, body）
pub fn message_body(c: &Connection, id: i64) -> Result<(String, Value), String> {
    c.query_row("SELECT author, body FROM messages WHERE id = ?1", [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .optional()
        .map_err(err)?
        .map(|(a, b)| (a, serde_json::from_str(&b).unwrap_or(Value::Null)))
        .ok_or_else(|| "那条消息不在了。".to_string())
}

/// 换一条消息的 body（ASK 卡答了以后接着写进同一条）
pub fn set_body(c: &Connection, id: i64, body: &Value, now: &str) -> Result<(), String> {
    c.execute("UPDATE messages SET body = ?2 WHERE id = ?1", params![id, body.to_string()]).map_err(err)?;
    c.execute("UPDATE conversations SET updated_at = ?2 WHERE id = (SELECT conversation_id FROM messages WHERE id = ?1)", params![id, now]).map_err(err)?;
    Ok(())
}

/// 一段对话里最近一回改了文件、还没撤销的回答（2.0.0 第 6 期，body 的 `undo`）：（行号, 那一回）
pub fn last_round(
    c: &Connection,
    uid: &str,
) -> Result<Option<(i64, crate::project::undo::Round)>, String> {
    let id = conv_id(c, uid)?;
    let mut st = c.prepare("SELECT id, body FROM messages WHERE conversation_id = ?1 AND body LIKE '%\"undo\"%' ORDER BY position DESC").map_err(err)?;
    let rows = st
        .query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(err)?;
    for row in rows {
        let (id, body) = row.map_err(err)?;
        let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        if let Ok(round) =
            serde_json::from_value::<crate::project::undo::Round>(body["undo"].clone())
            && !round.undone
        {
            return Ok(Some((id, round)));
        }
    }
    Ok(None)
}

/// 一段对话里第几条消息的（行号, body）
pub fn message_at(c: &Connection, uid: &str, position: i64) -> Result<(i64, Value), String> {
    let id = conv_id(c, uid)?;
    c.query_row(
        "SELECT id, body FROM messages WHERE conversation_id = ?1 AND position = ?2",
        params![id, position],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    )
    .optional()
    .map_err(err)?
    .map(|(i, b)| (i, serde_json::from_str(&b).unwrap_or(Value::Null)))
    .ok_or_else(|| "那条消息不在了。".to_string())
}

/// 一回标成撤销过了
pub fn mark_undone(c: &Connection, message: i64, now: &str) -> Result<(), String> {
    let (_, mut body) = message_body(c, message)?;
    if body["undo"].is_object() {
        body["undo"]["undone"] = Value::Bool(true);
        set_body(c, message, &body, now)?;
    }
    Ok(())
}

// ---------- 等着的 ASK 卡（migration 0023） ----------

/// 一段对话里等着的那张卡
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    /// 这一回存成的那条消息（行号）
    pub message: i64,
    pub call_id: String,
    pub card: Value,
    /// 这一批工具的结果（`Vec<Part>`，这张卡那一格是占位）
    pub results: Value,
}

pub fn pending_get(c: &Connection, uid: &str) -> Result<Option<Pending>, String> {
    let id = conv_id(c, uid)?;
    c.query_row("SELECT message_id, call_id, card, results FROM chat_asks WHERE conversation_id = ?1", [id], |r| {
        let (card, results): (String, String) = (r.get(2)?, r.get(3)?);
        Ok(Pending { message: r.get(0)?, call_id: r.get(1)?, card: serde_json::from_str(&card).unwrap_or(Value::Null), results: serde_json::from_str(&results).unwrap_or(Value::Null) })
    })
    .optional()
    .map_err(err)
}

/// 存（换掉这段对话原来等着的那张）
pub fn pending_put(c: &Connection, uid: &str, p: &Pending, now: &str) -> Result<(), String> {
    let id = conv_id(c, uid)?;
    c.execute(
        "INSERT INTO chat_asks (conversation_id, message_id, call_id, card, results, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(conversation_id) DO UPDATE SET message_id = ?2, call_id = ?3, card = ?4, results = ?5, created_at = ?6",
        params![id, p.message, p.call_id, p.card.to_string(), p.results.to_string(), now],
    )
    .map_err(err)?;
    Ok(())
}

pub fn pending_drop(c: &Connection, uid: &str) -> Result<(), String> {
    let id = conv_id(c, uid)?;
    c.execute("DELETE FROM chat_asks WHERE conversation_id = ?1", [id]).map_err(err)?;
    Ok(())
}

pub fn get(c: &Connection, uid: &str) -> Result<Conversation, String> {
    let id = conv_id(c, uid)?;
    #[allow(clippy::type_complexity)]
    let (title, kbs, skill, ref_uid, stage, created_at, updated_at, project, preset): (String, String, Option<String>, Option<String>, i64, String, String, Option<String>, Option<String>) = c
        .query_row(
            "SELECT v.title, v.kbs, v.skill, v.ref_uid, v.stage, v.created_at, v.updated_at, p.uid, v.preset FROM conversations v LEFT JOIN projects p ON p.id = v.project_id WHERE v.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)),
        )
        .map_err(err)?;
    let preset_effective = effective(c, preset.as_deref())?;
    // 看着的那一支（重答过的只走看着的那一版）
    let t = tree(c, id)?;
    let path = t.path();
    let all = get_all(c, id)?;
    let mut messages: Vec<Message> = all.into_iter().filter(|m| path.contains(&m.id)).collect();
    for m in messages.iter_mut().filter(|m| m.author == "you") {
        let sibs = t.siblings(m.id);
        if sibs.len() > 1 {
            let index = sibs.iter().position(|(sid, _)| *sid == m.id).map_or(1, |i| i + 1);
            m.variants = Some(Variants { index, positions: sibs.iter().map(|(_, p)| *p).collect() });
        }
    }
    let on: Vec<(i64, i64)> = messages.iter().map(|m| (m.id, m.position)).collect();
    let summaries = summaries_on(c, id, &on)?;
    Ok(Conversation { uid: uid.into(), title, kbs: serde_json::from_str(&kbs).unwrap_or_default(), skill, ref_uid, project, stage, created_at, updated_at, messages, running: false, pending: pending_get(c, uid)?.map(|p| p.card), summaries, preset, preset_effective })
}

/// 实际用的预设：这段对话换过的 → Picky 的 → 「日常」（`presets::choose`）
fn effective(c: &Connection, preset: Option<&str>) -> Result<String, String> {
    let known = crate::gateway::presets::known_ids(c);
    Ok(crate::gateway::presets::choose(&known, preset, Some(&picky(c)?.model)))
}

/// 换这段对话的预设（2.0.0 第 15 期：输入框下面、`chat_preset` 工具、新对话发第一句前在首页换的）：None 或空的 = 跟回 Picky 的。
/// 换成的就是 Picky 自己的预设：也存 NULL（跟着 Picky，之后改 Picky 的预设它跟着变）
pub fn set_preset(c: &Connection, uid: &str, preset: Option<&str>) -> Result<(), String> {
    let mut preset = preset.map(str::trim).filter(|p| !p.is_empty());
    if let Some(p) = preset {
        if !crate::gateway::presets::known_ids(c).iter().any(|k| k == p) {
            return Err("没有这个预设。".into());
        }
        if picky(c)?.model == p {
            preset = None;
        }
    }
    let n = c.execute("UPDATE conversations SET preset = ?2 WHERE uid = ?1", params![uid, preset]).map_err(err)?;
    if n == 0 {
        return Err("这段对话不存在了。".into());
    }
    Ok(())
}

/// 这段对话换过的预设（没换过是 None）
pub fn preset_of(c: &Connection, uid: &str) -> Result<Option<String>, String> {
    c.query_row("SELECT preset FROM conversations WHERE uid = ?1", [uid], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| "这段对话不存在了。".to_string())
}

/// 对话开始时还没跑技能（先确认计划），跑起来以后连上
pub fn link(c: &Connection, uid: &str, skill: &str, ref_uid: &str, now: &str) -> Result<(), String> {
    let n = c.execute("UPDATE conversations SET skill = ?2, ref_uid = ?3, updated_at = ?4 WHERE uid = ?1", params![uid, skill, ref_uid, now]).map_err(err)?;
    if n == 0 { Err("这段对话不存在了。".into()) } else { Ok(()) }
}

pub fn rename(c: &Connection, uid: &str, title: &str) -> Result<(), String> {
    let n = c.execute("UPDATE conversations SET title = ?2 WHERE uid = ?1", params![uid, title_of(title)]).map_err(err)?;
    if n == 0 { Err("这段对话不存在了。".into()) } else { Ok(()) }
}

pub fn delete(c: &Connection, uid: &str) -> Result<(), String> {
    let tx = crate::common::Tx::begin(c)?;
    // 这段对话的报告留着（知识库里、报告页都打得开），只是不再连着对话（`reports.conversation`、
    // `report_versions.message_id` 不挂外键：指着的消息跟着对话删了，一起置空）
    tx.execute("UPDATE report_versions SET message_id = NULL WHERE message_id IN (SELECT m.id FROM messages m JOIN conversations v ON v.id = m.conversation_id WHERE v.uid = ?1)", [uid]).map_err(err)?;
    tx.execute("UPDATE reports SET conversation = NULL WHERE conversation = ?1", [uid]).map_err(err)?;
    tx.execute("DELETE FROM conversations WHERE uid = ?1", [uid]).map_err(err)?;
    tx.execute("DELETE FROM settings WHERE key = ?1", [super::numbers::mark_key(uid)]).map_err(err)?;
    tx.commit()
}

/// 对话历史：新的在前
pub fn list(c: &Connection) -> Result<Vec<ConvSummary>, String> {
    let mut st = c.prepare("SELECT v.uid, v.title, v.skill, v.ref_uid, v.stage, v.created_at, v.updated_at, p.uid FROM conversations v LEFT JOIN projects p ON p.id = v.project_id").map_err(err)?;
    let mut out = st
        .query_map([], |r| {
            Ok(ConvSummary { uid: r.get(0)?, title: r.get(1)?, skill: r.get(2)?, ref_uid: r.get(3)?, stage: r.get(4)?, created_at: r.get(5)?, updated_at: r.get(6)?, project: r.get(7)? })
        })
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(out)
}
