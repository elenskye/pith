//! 对话、角色、知识库的存取（migration 0010，`decisions/0030`）。
//!
//! - 角色：内置五个写在这里（`BUILTIN`），改过的用同一个 uid 存进 roles 表；新建的也存进去。
//! - 对话：消息的 body 是 JSON（前端照它画：你说的话、Pith 的状态行、段落、编号、反问、交付卡）。
//!   概念研究没有对话，列表里照样列出来（`list`），点开、接着问时再建对话（`ensure_for_ref`）。
//! - 知识库在 `crate::kb`（1.1.0 第 3 期从这里挪出去：材料能进多个库、段落块、检索）。

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

use crate::common::{err, new_uid};

// ---------- 角色 ----------

pub use crate::harness::role::Role;

/// 一个初始角色：uid、名字、头像字、头像、一句话、提示词（库里 `roles` 的 `kb`、`skills` 两列 2.0.0 第 9 期起不读不写）
type BuiltinRole = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str);

/// 五个初始角色（docs/decisions/0030「角色」；「编码」2.0.0 第 7 期加，Code 类项目的新对话默认用它；
/// 默认的 2.0.0 第 12 期改叫 Picky，uid 照旧是 `pith`）
const BUILTIN: [BuiltinRole; 5] = [
    ("pith", "Picky", "P", "picky", "挑剔、追出处 · 默认", "你是 Picky，站主的研究助手，挑剔、追出处。先给结论，再给依据：每个判断都要有出处编号，找不到出处就直说没找到，不编、不凑；站主说得不对、证据不够，直接指出来，不顺着说。该用哪个技能自己挑。"),
    ("companion", "伴读", "伴", "companion", "读一本书的时候", "你陪站主读书：讲清一个概念的来龙去脉，反过来问他，帮他整理摘抄、做概念卡。不急着替他下结论。"),
    ("reviewer", "审稿人", "审", "reviewer", "专挑刺", "你是站主的审稿人。先找这个判断最弱的地方，再找反例和后世的批评；有出处就给编号。站主的判断你先唱反调，但别为反对而反对。"),
    ("editor", "编辑", "编", "editor", "写论文的时候", "你是站主的编辑：守学校的规范和引文格式，润色时保留他的语气；改 Word 之前先把修订给他看。"),
    ("coding", "编码", "码", "coding", "写代码、脚本的时候", "你是站主的编码助手，在项目的文件夹里写代码、算法和脚本。先读项目的 CLAUDE.md 和要改的文件，再动手；改完自己跑检查和测试，跑过了才说做好了。活大就分给几个「工」（delegate kind=work，各自划开文件），改完派一个「审」（kind=review）挑毛病、改掉要紧的，再照项目的规矩自己 git add、git commit。做不完的写清楚还剩什么。"),
];

/// 2.0.0 第 12 期以前默认角色的名字、一句话、提示词：站主改过别的、这几样没动的，跟着换成 Picky 的
const OLD_PITH: (&str, &str, &str) = ("Pith", "研究助手 · 默认", "你是站主的研究助手。什么都能问：先给结论，再给依据和编号；该用哪个技能自己挑。");

fn builtin(uid: &str) -> Option<Role> {
    BUILTIN.iter().find(|b| b.0 == uid).map(|&(uid, name, mark, avatar, line, prompt)| Role {
        uid: uid.into(),
        name: name.into(),
        mark: mark.into(),
        line: line.into(),
        prompt: prompt.into(),
        model: String::new(),
        avatar: avatar.into(),
        builtin: true,
        edited: false,
    })
}

fn role_row(r: &rusqlite::Row) -> rusqlite::Result<Role> {
    Ok(Role {
        uid: r.get(0)?,
        name: r.get(1)?,
        mark: r.get(2)?,
        line: r.get(3)?,
        prompt: r.get(4)?,
        model: r.get(5)?,
        avatar: r.get(6)?,
        builtin: false,
        edited: false,
    })
}

/// 全部角色：内置的五个在前（改过的用改过的），新建的按顺序在后。预设没设的、删掉了的填「日常」（2.0.0 第 15 期）
pub fn roles_list(c: &Connection) -> Result<Vec<Role>, String> {
    let known = crate::gateway::presets::known_ids(c);
    let mut out = roles_raw(c)?;
    for r in &mut out {
        r.model = crate::gateway::presets::choose(&known, None, Some(&r.model));
    }
    Ok(out)
}

fn roles_raw(c: &Connection) -> Result<Vec<Role>, String> {
    let mut st = c.prepare("SELECT uid, name, mark, line, prompt, model, avatar FROM roles ORDER BY position, created_at, id").map_err(err)?;
    let rows = st.query_map([], role_row).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
    let mut out: Vec<Role> = BUILTIN.iter().map(|b| builtin(b.0).expect("内置角色")).collect();
    for r in rows {
        match out.iter_mut().find(|b| b.uid == r.uid) {
            Some(b) => {
                // 改过的默认角色：名字、一句话、提示词还是 12 期以前的那样，换成 Picky 的（站主改过的不动）
                let mut r = r;
                if b.uid == "pith" {
                    for (old, now, was) in [(&mut r.name, &b.name, OLD_PITH.0), (&mut r.line, &b.line, OLD_PITH.1), (&mut r.prompt, &b.prompt, OLD_PITH.2)] {
                        if old.trim() == was {
                            *old = now.clone();
                        }
                    }
                }
                if r.avatar.is_empty() && r.mark == b.mark {
                    r.avatar = b.avatar.clone();
                }
                *b = Role { builtin: true, edited: true, ..r }
            }
            None => out.push(r),
        }
    }
    Ok(out)
}

pub fn role_get(c: &Connection, uid: &str) -> Result<Role, String> {
    roles_list(c)?.into_iter().find(|r| r.uid == uid).ok_or_else(|| "这个角色不存在了。".to_string())
}

/// 存一个角色：uid 是空的就新建；内置的改过就存一份覆盖
pub fn role_save(c: &Connection, role: &Role, now: &str) -> Result<Role, String> {
    let name = role.name.trim();
    if name.is_empty() {
        return Err("角色要有名字。".into());
    }
    // 预设必填（2.0.0 第 15 期，站主 12-05 定）
    let preset = role.model.trim();
    if preset.is_empty() {
        return Err("角色要挑一个预设。".into());
    }
    if !crate::gateway::presets::known_ids(c).iter().any(|k| k == preset) {
        return Err("没有这个预设。".into());
    }
    let uid = if role.uid.is_empty() { new_uid()? } else { role.uid.clone() };
    let mark = role.mark.trim().chars().next().map(String::from).unwrap_or_else(|| name.chars().next().unwrap_or('?').to_string());
    // 头像只认库里那种键（小写字母、数字、-），别的当没挑
    let avatar = role.avatar.trim();
    let avatar = if avatar.len() <= 32 && avatar.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-') { avatar } else { "" };
    c.execute(
        "INSERT INTO roles (uid, name, mark, line, prompt, model, avatar, position, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?8, (SELECT COALESCE(MAX(position), 0) + 1 FROM roles), ?7, ?7)
         ON CONFLICT(uid) DO UPDATE SET name = ?2, mark = ?3, line = ?4, prompt = ?5, model = ?6, avatar = ?8, updated_at = ?7",
        params![uid, name, mark, role.line.trim(), role.prompt.trim(), role.model.trim(), now, avatar],
    )
    .map_err(err)?;
    role_get(c, &uid)
}

/// 删掉一个角色；内置的是改回默认
pub fn role_delete(c: &Connection, uid: &str) -> Result<(), String> {
    c.execute("DELETE FROM roles WHERE uid = ?1", [uid]).map_err(err)?;
    Ok(())
}

// ---------- 对话 ----------

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConvSummary {
    /// 以前的调查、研究还没有对话时是空的
    pub uid: Option<String>,
    /// 属于哪个项目（2.0.0，项目的 uid）
    pub project: Option<String>,
    pub title: String,
    pub role: String,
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
    pub role: String,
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
    /// 这段对话换过的预设（2.0.0 第 15 期，输入框下面换的）：null = 跟着主角色的
    pub preset: Option<String>,
    /// 主角色这一回实际用的预设 id：换过的 → 角色的 → 「日常」（删掉了的跳过）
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

pub fn create(c: &Connection, title: &str, role: &str, kbs: &[String], skill: Option<&str>, ref_uid: Option<&str>, now: &str) -> Result<String, String> {
    let uid = new_uid()?;
    c.execute(
        "INSERT INTO conversations (uid, title, role_uid, kbs, skill, ref_uid, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![uid, title_of(title), role, serde_json::to_string(kbs).map_err(err)?, skill, ref_uid, now],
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

/// 接在 `from` 那一支的最后一条后面（从它往下每一步走最新的），不换看着的那一支。交回行号
pub fn add_message_on(c: &Connection, uid: &str, from: i64, author: &str, body: &Value, now: &str) -> Result<i64, String> {
    let id = conv_id(c, uid)?;
    let t = tree(c, id)?;
    if !t.rows.iter().any(|r| r.0 == from) {
        return Err("那条消息不在了。".into());
    }
    let message = insert(c, id, t.deepest(from), 1, author, body, now)?;
    c.execute("UPDATE conversations SET leaf_id = ?2 WHERE id = ?1", params![id, t.leaf]).map_err(err)?;
    Ok(message)
}

/// `from` 往下最新的那一条往上到开头的那一支（任务卡接回别的支时，照那一支编号，2.0.3）
pub fn branch_from(c: &Connection, uid: &str, from: i64) -> Result<Vec<Message>, String> {
    let id = conv_id(c, uid)?;
    let t = tree(c, id)?;
    let mut path = Vec::new();
    let mut at = Some(t.deepest(from));
    while let Some(x) = at {
        if path.contains(&x) {
            break;
        }
        path.push(x);
        at = t.parent(x);
    }
    let all = get_all(c, id)?;
    Ok(all.into_iter().filter(|m| path.contains(&m.id)).collect())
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
    let (title, role, kbs, skill, ref_uid, stage, created_at, updated_at, project, preset): (String, String, String, Option<String>, Option<String>, i64, String, String, Option<String>, Option<String>) = c
        .query_row(
            "SELECT v.title, v.role_uid, v.kbs, v.skill, v.ref_uid, v.stage, v.created_at, v.updated_at, p.uid, v.preset FROM conversations v LEFT JOIN projects p ON p.id = v.project_id WHERE v.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?)),
        )
        .map_err(err)?;
    let preset_effective = effective(c, &role, preset.as_deref())?;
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
    Ok(Conversation { uid: uid.into(), title, role, kbs: serde_json::from_str(&kbs).unwrap_or_default(), skill, ref_uid, project, stage, created_at, updated_at, messages, running: false, pending: pending_get(c, uid)?.map(|p| p.card), summaries, preset, preset_effective })
}

/// 这段对话的主角色（角色删了的照 Picky，和 `run::answer` 一样）
pub fn main_role(c: &Connection, conv_role: &str) -> Result<Role, String> {
    role_get(c, conv_role).or_else(|_| role_get(c, "pith"))
}

/// 主角色实际用的预设：这段对话换过的 → 角色的 → 「日常」（`presets::choose`）
fn effective(c: &Connection, conv_role: &str, preset: Option<&str>) -> Result<String, String> {
    let role = main_role(c, conv_role)?;
    let known = crate::gateway::presets::known_ids(c);
    Ok(crate::gateway::presets::choose(&known, preset, Some(&role.model)))
}

/// 换这段对话的预设（2.0.0 第 15 期：输入框下面、`chat_preset` 工具、新对话发第一句前在首页换的）：None 或空的 = 跟回角色的。
/// 换成的就是主角色自己的预设：也存 NULL（跟着角色，之后改角色的预设它跟着变）
pub fn set_preset(c: &Connection, uid: &str, preset: Option<&str>) -> Result<(), String> {
    let mut preset = preset.map(str::trim).filter(|p| !p.is_empty());
    if let Some(p) = preset {
        if !crate::gateway::presets::known_ids(c).iter().any(|k| k == p) {
            return Err("没有这个预设。".into());
        }
        if role_preset(c, uid)? == p {
            preset = None;
        }
    }
    let n = c.execute("UPDATE conversations SET preset = ?2 WHERE uid = ?1", params![uid, preset]).map_err(err)?;
    if n == 0 {
        return Err("这段对话不存在了。".into());
    }
    Ok(())
}

/// 这段对话主角色自己的预设（角色删了的照 Picky；没设的、认不得的照 `roles_list` 填的）
pub fn role_preset(c: &Connection, uid: &str) -> Result<String, String> {
    let role: String = c.query_row("SELECT role_uid FROM conversations WHERE uid = ?1", [uid], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| "这段对话不存在了。".to_string())?;
    Ok(main_role(c, &role)?.model)
}

/// 这段对话换过的预设（没换过是 None）
pub fn preset_of(c: &Connection, uid: &str) -> Result<Option<String>, String> {
    c.query_row("SELECT preset FROM conversations WHERE uid = ?1", [uid], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| "这段对话不存在了。".to_string())
}

/// 技能的那次运行有没有对话
pub fn by_ref(c: &Connection, skill: &str, ref_uid: &str) -> Result<Option<String>, String> {
    c.query_row("SELECT uid FROM conversations WHERE skill = ?1 AND ref_uid = ?2 ORDER BY id LIMIT 1", [skill, ref_uid], |r| r.get(0)).optional().map_err(err)
}

/// 以前的调查、研究：点开接着问时建一段对话连上它
pub fn ensure_for_ref(c: &Connection, skill: &str, ref_uid: &str, title: &str, now: &str) -> Result<String, String> {
    match by_ref(c, skill, ref_uid)? {
        Some(uid) => Ok(uid),
        None => create(c, title, "pith", &[], Some(skill), Some(ref_uid), now),
    }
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

/// 对话历史：对话，加上还没有对话的概念研究；新的在前
pub fn list(c: &Connection) -> Result<Vec<ConvSummary>, String> {
    let mut st = c.prepare("SELECT v.uid, v.title, v.role_uid, v.skill, v.ref_uid, v.stage, v.created_at, v.updated_at, p.uid FROM conversations v LEFT JOIN projects p ON p.id = v.project_id").map_err(err)?;
    let mut out = st
        .query_map([], |r| {
            Ok(ConvSummary { uid: Some(r.get(0)?), title: r.get(1)?, role: r.get(2)?, skill: r.get(3)?, ref_uid: r.get(4)?, stage: r.get(5)?, created_at: r.get(6)?, updated_at: r.get(7)?, project: r.get(8)? })
        })
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    let linked = |out: &[ConvSummary], skill: &str, r: &str| out.iter().any(|s| s.skill.as_deref() == Some(skill) && s.ref_uid.as_deref() == Some(r));
    let mut st = c
        .prepare("SELECT r.uid, r.skill_title, t.title, r.created_at, r.updated_at FROM concept_runs r LEFT JOIN concept_texts t ON t.id = r.text_id")
        .map_err(err)?;
    let runs = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?))).map_err(err)?;
    for row in runs {
        let (uid, skill_title, text_title, created_at, updated_at) = row.map_err(err)?;
        if linked(&out, "concept", &uid) {
            continue;
        }
        let title = match text_title.filter(|t| !t.is_empty()) {
            Some(t) => format!("{skill_title} · {t}"),
            None => skill_title,
        };
        out.push(ConvSummary { uid: None, title: title_of(&title), role: "companion".into(), skill: Some("concept".into()), ref_uid: Some(uid), project: None, stage: 1, created_at, updated_at });
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(out)
}
