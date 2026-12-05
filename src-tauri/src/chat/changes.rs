//! 写的工具在 App 里怎么做（2.0.0 第 14 期，`decisions/0061`「三」）：算计划（每一项改的是谁、改哪、原来的、改成的，
//! 在回滚的事务里试一遍）、照计划做（只做勾了的，一次算撤销的一步）、撤销回答里的那一行。
//!
//! 权限、花钱的门槛不在这里：`harness::perms` 只那一处查，这里的 [`apply`] 只由它（经 `Env::change_apply`）调。
//! - 文献库：一次在一个 session 里做完，压进第 9 期的 ⌘Z（`crate::undoable_kept`）；那一行的「撤销」撤的就是这一步
//!   （不必是栈顶，`edit::undo::revert`）；changeset 也存进那一行，App 重开以后照样撤得回。
//! - 知识库：撤销 = 从那个库里移出（原来就在别的库里的放回去，新种的这一份材料删掉；原件——网页快照、本机文件——不动）、阶段改回。
//! - 换预设：撤销 = 换回原来的（之后又换过就不撤）。
//! - 开调查、开概念研究：不能撤。

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::common::{Tx, err};
use crate::edit::{self, Target};
use crate::harness::perms::{self, Applied, ChangeItem, Plan, Row, Spend};
use crate::search::DocRef;

/// 一项改动怎么做（存在卡上的每一项里：卡上显示的和真做的是同一份）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    Field { item: i64, field: String, value: String },
    TagAdd { item: i64, tag: String },
    TagRemove { item: i64, tag: String },
    /// 新建集合（同一张卡上放进它的几项认它）
    CollCreate { name: String, parent: Option<i64> },
    /// 放进集合：`coll` 空着是这张卡上新建的那一个
    CollAdd { coll: Option<i64>, name: String, item: i64 },
    CollRemove { coll: i64, item: i64 },
    Merge { master: i64, other: i64 },
    Trash { item: i64 },
    /// 种网址：`kb` 空着是暂存箱（真做时才建）
    KbUrl { kb: String, url: String },
    KbFile { kb: String, path: String },
    KbPlace { material: String, kb: String },
    KbStage { material: String, from: i64, to: i64 },
    Research { question: String },
    Concept { text: String, skill: String, chapter: String },
    /// 换预设：`project` 有是项目记住的，不然是 `slot` 那一格
    Preset { preset: String, from: String, project: Option<String>, slot: Option<String> },
}

/// 开调查、开概念研究（App 里才有：要 `AppHandle`，`run.rs` 造）
#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    Research { question: String },
    Concept { text: String, skill: String, chapter: String },
}

/// 报价或开了以后
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Started {
    /// 最多花多少；算不出是 None
    pub usd: Option<f64>,
    pub over_budget: bool,
    /// 开了以后交回模型的一句
    pub said: String,
}

/// `go = false` 只报价（顺带查缺不缺密钥、书和技能在不在）；`true` 真开
pub type Starter<'a> = dyn Fn(&Start, bool) -> Result<Started, String> + Send + Sync + 'a;

/// 做的时候要的（`ChatEnv` 给）
pub struct Doer<'a> {
    pub state: &'a AppState,
    pub conversation: Option<&'a str>,
    pub project: Option<&'a crate::project::store::Project>,
    pub files: Option<&'a crate::project::read::Files>,
    /// 取回一页（交回页号）
    pub fetch: &'a dyn Fn(&str) -> Result<i64, String>,
    pub starter: Option<&'a Starter<'a>>,
    /// 种进知识库以后在后台补向量
    pub planted: &'a dyn Fn(),
}

const STAGES: [&str; 3] = ["发芽", "生长", "常青"];

fn stage_name(s: i64) -> String {
    STAGES.get(s as usize).map(|s| s.to_string()).unwrap_or_else(|| s.to_string())
}

fn cut(s: &str, n: usize) -> String {
    crate::harness::tools::short(s, n)
}

fn change(n: usize, target: String, field: &str, before: Option<String>, after: Option<String>, op: &Op) -> ChangeItem {
    ChangeItem { id: (n + 1).to_string(), target, field: field.into(), before, after, op: serde_json::to_value(op).unwrap_or(Value::Null) }
}

fn plan_of(tool: &str, items: Vec<ChangeItem>, spend: Option<Spend>) -> Plan {
    let title = format!("{} · {} 项", perms::label(tool), items.len());
    Plan { tool: tool.into(), title, items, spend }
}

fn ops_of(items: &[ChangeItem]) -> Result<Vec<Op>, String> {
    items.iter().map(|i| serde_json::from_value(i.op.clone()).map_err(|_| "卡上的这一项读不出来了。".to_string())).collect()
}

fn ints(input: &Value, key: &str) -> Vec<i64> {
    let mut seen = BTreeSet::new();
    input[key].as_array().into_iter().flatten().filter_map(Value::as_i64).filter(|i| seen.insert(*i)).collect()
}

fn strs(input: &Value, key: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    input[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && seen.insert(s.clone())).collect()
}

fn text(input: &Value, key: &str) -> String {
    input[key].as_str().map(str::trim).unwrap_or("").to_string()
}

// ---------- 算计划 ----------

/// 算出要改的每一项，在回滚的事务里试一遍：试不过交回原因（什么都不改）
pub fn plan(d: &Doer, tool: &str, input: &Value) -> Result<Plan, String> {
    let p = match tool {
        "library_update" | "library_tag" | "library_collect" | "library_merge" | "library_trash" => {
            let p = d.state.with_db(|c| library_plan(c, tool, input))?;
            // 试一遍：真做一次再回滚
            d.state.with_db(|c| {
                let tx = Tx::begin(c)?;
                run_library(&tx, &ops_of(&p.items)?)?;
                drop(tx);
                Ok(())
            })?;
            p
        }
        "kb_add" | "kb_place" | "kb_stage" => {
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
            p
        }
        "research_start" | "concept_start" => start_plan(d, tool, input)?,
        "chat_preset" => {
            let p = d.state.with_db(|c| preset_plan(d, c, input))?;
            // 试一遍：真换再回滚
            d.state.with_db(|c| {
                let tx = Tx::begin(c)?;
                for op in ops_of(&p.items)? {
                    if let Op::Preset { preset, project, slot, .. } = op {
                        set_preset(&tx, project.as_deref(), slot.as_deref(), &preset)?;
                    }
                }
                drop(tx);
                Ok(())
            })?;
            p
        }
        _ => return Err(format!("{tool} 不是改库的工具。")),
    };
    Ok(p)
}

/// 条目的标题（找不到、在回收站里的说清楚）
fn item_head(c: &Connection, id: i64) -> Result<(String, bool), String> {
    let (title, deleted): (Option<String>, Option<String>) =
        c.query_row("SELECT title, deleted_at FROM items WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(err)?.ok_or_else(|| format!("文献库里没有条目 {id}。"))?;
    let t = title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "（没有标题）".into());
    Ok((format!("{}（条目 {id}）", cut(&t, 40)), deleted.is_some()))
}

fn live_item(c: &Connection, id: i64) -> Result<String, String> {
    let (t, deleted) = item_head(c, id)?;
    if deleted {
        return Err(format!("条目 {id} 在回收站里，先请站主拿回来再改。"));
    }
    Ok(t)
}

fn field_label(f: &str) -> String {
    match f {
        "title" => "标题".into(),
        "date" => "日期".into(),
        "container" => "期刊 / 书名".into(),
        "abstractNote" => "摘要".into(),
        "itemType" => "类型".into(),
        "language" => "语言".into(),
        "publisher" => "出版社".into(),
        "place" => "出版地".into(),
        "volume" => "卷".into(),
        "issue" => "期".into(),
        "pages" => "页码".into(),
        o => o.into(),
    }
}

/// 字段现在的值（给人看的：日期是原文）
fn field_value(c: &Connection, id: i64, field: &str) -> Result<Option<String>, String> {
    let ty: String = c.query_row("SELECT item_type FROM items WHERE id = ?1", [id], |r| r.get(0)).map_err(err)?;
    if field == "itemType" {
        return Ok(Some(ty));
    }
    let f = crate::fields::load(c, id)?;
    let real = match field {
        "title" => crate::fields::title_field(&f),
        "date" => crate::fields::date_field(&f),
        "container" => match crate::fields::container_field(&ty, &f) {
            Some(x) => x,
            None => return Ok(None),
        },
        o => o,
    };
    Ok(f.get(real).map(|v| if crate::fields::DATE_FIELDS.contains(&real) { crate::text::split_multipart(v).1 } else { v.clone() }).filter(|v| !v.trim().is_empty()))
}

/// 没在回收站里、叫这个名字的集合
fn collection_named(c: &Connection, name: &str) -> Result<Option<i64>, String> {
    c.query_row(
        "WITH RECURSIVE live(id) AS (SELECT id FROM collections WHERE parent_id IS NULL AND deleted_at IS NULL
           UNION ALL SELECT x.id FROM collections x JOIN live l ON x.parent_id = l.id WHERE x.deleted_at IS NULL)
         SELECT id FROM collections WHERE name = ?1 AND id IN live ORDER BY id LIMIT 1",
        [name],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)
}

fn library_plan(c: &Connection, tool: &str, input: &Value) -> Result<Plan, String> {
    let mut items = Vec::new();
    let mut push = |target: String, field: &str, before: Option<String>, after: Option<String>, op: Op| {
        let n = items.len();
        items.push(change(n, target, field, before, after, &op));
    };
    match tool {
        "library_update" => {
            let changes = input["changes"].as_array().filter(|a| !a.is_empty()).ok_or("changes 要写至少一项。")?;
            for ch in changes.iter().take(50) {
                let id = ch["id"].as_i64().ok_or("changes 每项要有条目号 id。")?;
                let field = text(ch, "field");
                if field.is_empty() {
                    return Err(format!("条目 {id} 那一项没写 field。"));
                }
                let value = ch["value"].as_str().unwrap_or("").trim().to_string();
                let t = live_item(c, id)?;
                let before = field_value(c, id, &field)?;
                let after = Some(value.clone()).filter(|v| !v.is_empty());
                if before.as_deref().map(str::trim) == after.as_deref() {
                    continue;
                }
                push(t, &field_label(&field), before, after, Op::Field { item: id, field, value });
            }
        }
        "library_tag" => {
            let ids = ints(input, "items");
            let (add, remove) = (strs(input, "add"), strs(input, "remove"));
            if ids.is_empty() {
                return Err("items 要写至少一个条目号。".into());
            }
            if add.is_empty() && remove.is_empty() {
                return Err("add、remove 至少写一样。".into());
            }
            for id in ids {
                let t = live_item(c, id)?;
                let has = crate::library::item_get(c, id)?.tags;
                for tag in &add {
                    if !has.contains(tag) {
                        push(t.clone(), "标签", None, Some(tag.clone()), Op::TagAdd { item: id, tag: tag.clone() });
                    }
                }
                for tag in &remove {
                    if has.contains(tag) {
                        push(t.clone(), "标签", Some(tag.clone()), None, Op::TagRemove { item: id, tag: tag.clone() });
                    }
                }
            }
        }
        "library_collect" => {
            let name = text(input, "collection");
            if name.is_empty() {
                return Err("collection 要写集合的名字。".into());
            }
            let (add, remove) = (ints(input, "add"), ints(input, "remove"));
            let coll = collection_named(c, &name)?;
            if coll.is_none() {
                if !remove.is_empty() {
                    return Err(format!("文献库里没有叫「{name}」的集合，拿不出来。"));
                }
                let parent = match text(input, "parent") {
                    p if p.is_empty() => None,
                    p => Some(collection_named(c, &p)?.ok_or_else(|| format!("文献库里没有叫「{p}」的集合（parent）。"))?),
                };
                push(name.clone(), "新集合", None, Some(name.clone()), Op::CollCreate { name: name.clone(), parent });
            }
            for id in add {
                let t = live_item(c, id)?;
                let inside = coll.is_some_and(|k| crate::library::item_get(c, id).map(|d| d.collections.iter().any(|x| x.id == k)).unwrap_or(false));
                if !inside {
                    push(t, "集合", None, Some(name.clone()), Op::CollAdd { coll, name: name.clone(), item: id });
                }
            }
            if let Some(k) = coll {
                for id in remove {
                    let t = item_head(c, id)?.0;
                    if crate::library::item_get(c, id)?.collections.iter().any(|x| x.id == k) {
                        push(t, "集合", Some(name.clone()), None, Op::CollRemove { coll: k, item: id });
                    }
                }
            }
            // 只建一个空集合也算一项；建了又什么都不放也照做（站主要的可能就是一个空集合）
        }
        "library_merge" => {
            let master = input["master"].as_i64().ok_or("master 要写留下的那一条。")?;
            let others: Vec<i64> = ints(input, "others").into_iter().filter(|o| *o != master).collect();
            if others.is_empty() {
                return Err("others 要写至少一条和 master 不同的条目。".into());
            }
            let m = live_item(c, master)?;
            for o in others {
                let t = live_item(c, o)?;
                push(t, "并进", None, Some(m.clone()), Op::Merge { master, other: o });
            }
        }
        "library_trash" => {
            let ids = ints(input, "items");
            if ids.is_empty() {
                return Err("items 要写至少一个条目号。".into());
            }
            for id in ids {
                let (t, deleted) = item_head(c, id)?;
                if !deleted {
                    push(t, "回收站", None, Some("移进回收站".into()), Op::Trash { item: id });
                }
            }
        }
        _ => unreachable!(),
    }
    Ok(plan_of(tool, items, None))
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
    Ok((uid, format!("{}（材料 {id}）", cut(&m.title, 40)), m.stage, m.kbs))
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
                    items.push(change(0, cut(&url, 80), "知识库", None, Some(kb_name), &Op::KbUrl { kb, url }));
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

fn start_of(tool: &str, input: &Value) -> Result<Start, String> {
    Ok(match tool {
        "research_start" => {
            let question = text(input, "question");
            if question.is_empty() {
                return Err("question 要写要调查的问题。".into());
            }
            Start::Research { question }
        }
        _ => {
            let (t, skill, chapter) = (text(input, "text"), text(input, "skill"), text(input, "chapter"));
            if t.is_empty() || skill.is_empty() || chapter.is_empty() {
                return Err("text、skill、chapter 都要写。".into());
            }
            Start::Concept { text: t, skill, chapter }
        }
    })
}

fn start_plan(d: &Doer, tool: &str, input: &Value) -> Result<Plan, String> {
    let starter = d.starter.ok_or("这里开不了调查和概念研究（只在 App 里的对话能开）。")?;
    let s = start_of(tool, input)?;
    let quote = starter(&s, false)?;
    let spend = Spend { usd: quote.usd, over_budget: quote.over_budget, what: perms::label(tool).into() };
    let item = match s {
        Start::Research { question } => change(0, cut(&question, 80), "调查", None, Some("开始调查".into()), &Op::Research { question }),
        Start::Concept { text, skill, chapter } => {
            let title = d.state.with_db(|c| Ok(crate::concept::store::texts_list(c)?.into_iter().find(|t| t.uid == text).map(|t| t.title))).ok().flatten().unwrap_or_else(|| text.clone());
            change(0, cut(&title, 60), "概念研究", None, Some(format!("第 {chapter} 章 · {skill}")), &Op::Concept { text, skill, chapter })
        }
    };
    Ok(plan_of(tool, vec![item], Some(spend)))
}

/// 换预设换的是哪一格（和输入框下面那个预设按钮换的同一格）：项目里的对话是项目的预设；不然是「对话」那一格
/// （编码角色「编码」那一格），全局的，别的对话也跟着换
struct PresetAt {
    project: Option<(String, String, Option<String>)>,
    slot: crate::gateway::presets::Slot,
}

fn preset_at(d: &Doer, c: &Connection) -> Result<PresetAt, String> {
    let (role, coding) = match d.conversation {
        Some(uid) => {
            let conv = crate::chat::store::get(c, uid)?;
            let role = crate::chat::store::role_get(c, &conv.role).ok();
            (role.as_ref().map(|r| (r.name.clone(), r.model.trim().to_string())), conv.role == "coding")
        }
        None => (None, false),
    };
    // 角色自带预设：这一回起用的是角色的，换哪一格都不生效
    if let Some((name, model)) = role.filter(|(_, m)| !m.is_empty()) {
        let setup = crate::gateway::presets::load_in(c)?;
        let p = setup.preset(&model).map(|p| p.name.clone()).unwrap_or(model);
        return Err(format!("这段对话的角色「{name}」自带预设「{p}」，换了也不生效；要换请站主在角色设置里改。"));
    }
    let slot = if coding { crate::gateway::presets::Slot::Coding } else { crate::gateway::presets::Slot::Chat };
    Ok(PresetAt { project: d.project.map(|p| (p.uid.clone(), p.name.clone(), p.preset.clone().filter(|x| !x.is_empty()))), slot })
}

impl PresetAt {
    /// 这段对话真在用的预设 id（项目记住的 → 那一格）
    fn using(&self, setup: &crate::gateway::presets::Setup) -> String {
        self.project.as_ref().and_then(|(_, _, p)| p.clone().filter(|p| setup.preset(p).is_some())).or_else(|| setup.of(self.slot).map(|x| x.id.clone())).unwrap_or_default()
    }
}

fn slot_key(s: crate::gateway::presets::Slot) -> String {
    serde_json::to_value(s).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

fn preset_plan(d: &Doer, c: &Connection, input: &Value) -> Result<Plan, String> {
    let want = text(input, "preset");
    if want.is_empty() {
        return Err("preset 要写预设的名字。".into());
    }
    let setup = crate::gateway::presets::load_in(c)?;
    let p = setup.presets.iter().find(|p| p.name == want || p.id == want).ok_or_else(|| {
        let all: Vec<&str> = setup.presets.iter().map(|p| p.name.as_str()).collect();
        format!("没有叫「{want}」的预设（有：{}）。", all.join("、"))
    })?;
    let at = preset_at(d, c)?;
    let using = at.using(&setup);
    if using == p.id {
        return Ok(plan_of("chat_preset", Vec::new(), None));
    }
    let before = setup.preset(&using).map(|x| x.name.clone());
    // 撤销时写回去的：项目记住的原样（没记是空的，撤销时清掉）；那一格原来选的
    let (target, from) = match &at.project {
        Some((_, name, raw)) => (format!("项目「{name}」的预设"), raw.clone().unwrap_or_default()),
        None if at.slot == crate::gateway::presets::Slot::Coding => ("「编码」那一格（全局的，别的编码对话也跟着换）".into(), using.clone()),
        None => ("「对话」那一格（全局的，别的对话也跟着换）".into(), using.clone()),
    };
    let op = Op::Preset { preset: p.id.clone(), from, project: at.project.as_ref().map(|(u, ..)| u.clone()), slot: Some(slot_key(at.slot)) };
    Ok(plan_of("chat_preset", vec![change(0, target, "预设", before, Some(p.name.clone()), &op)], None))
}

// ---------- 照计划做 ----------

/// 卡出来以后又改过的那一项（照卡上的「原来的」比现在的）：不做
fn stale(d: &Doer, c: &Connection, item: &ChangeItem, op: &Op) -> Result<bool, String> {
    let now = match op {
        Op::Field { item: id, field, .. } => field_value(c, *id, field)?,
        Op::KbStage { material, .. } => Some(stage_name(crate::kb::store::material_get(c, material)?.stage)),
        Op::Preset { .. } => {
            let setup = crate::gateway::presets::load_in(c)?;
            let id = preset_at(d, c)?.using(&setup);
            setup.preset(&id).map(|p| p.name.clone())
        }
        _ => return Ok(false),
    };
    Ok(now.as_deref().map(str::trim) != item.before.as_deref().map(str::trim))
}

/// 照计划做：`checked` 空 = 全部。一次算撤销的一步
pub fn apply(d: &Doer, plan: &Plan, checked: &[String]) -> Result<Applied, String> {
    let mut chosen: Vec<ChangeItem> = plan.items.iter().filter(|i| checked.is_empty() || checked.contains(&i.id)).cloned().collect();
    if chosen.is_empty() {
        return Err("一项都没勾。".into());
    }
    let mut notes = Vec::new();
    // 勾了放进新集合、没勾建那个集合：一起建（不然放不进去）
    let needs_new = ops_of(&chosen)?.iter().any(|o| matches!(o, Op::CollAdd { coll: None, .. }));
    let has_new = ops_of(&chosen)?.iter().any(|o| matches!(o, Op::CollCreate { .. }));
    if needs_new && !has_new
        && let Some(create) = plan.items.iter().find(|i| matches!(serde_json::from_value::<Op>(i.op.clone()), Ok(Op::CollCreate { .. })))
    {
        notes.push(format!("放进「{}」要先建这个集合，一起建了。", create.target));
        chosen.insert(0, create.clone());
    }
    // 卡出来以后又改过的那几项不做
    let ops = ops_of(&chosen)?;
    let gone: Vec<bool> = d.state.with_db(|c| chosen.iter().zip(&ops).map(|(i, o)| stale(d, c, i, o)).collect())?;
    let skipped: Vec<String> = chosen.iter().zip(&gone).filter(|(_, g)| **g).map(|(i, _)| format!("{}（{}）", i.target, i.field)).collect();
    let (chosen, ops): (Vec<ChangeItem>, Vec<Op>) = chosen.into_iter().zip(ops).zip(gone).filter(|(_, g)| !g).map(|(p, _)| p).unzip();
    if chosen.is_empty() {
        return Err(format!("卡上的这几项在卡出来以后又改过，都没做：{}。要改先重新看一遍现在的样子。", skipped.join("、")));
    }
    if !skipped.is_empty() {
        notes.push(format!("这几项在卡出来以后又改过，没做：{}。", skipped.join("、")));
    }
    let row_id = crate::common::new_uid()?;
    let (undo, said): (Value, String) = match plan.tool.as_str() {
        "library_update" | "library_tag" | "library_collect" | "library_merge" | "library_trash" => {
            let label = format!("对话 · {}", perms::label(&plan.tool));
            let (refs, kept) = crate::undoable_kept(d.state, &label, |c| {
                let tx = Tx::begin(c)?;
                let refs = run_library(&tx, &ops)?;
                tx.commit()?;
                Ok((refs.clone(), refs))
            })?;
            let undo = match kept {
                Some((step, bytes)) => json!({ "kind": "library", "step": step, "changeset": hex(&bytes), "refs": refs_json(&refs) }),
                None => Value::Null,
            };
            (undo, String::new())
        }
        "kb_add" | "kb_place" | "kb_stage" => {
            let ready = prepare_kb(d, &ops, true)?;
            let now = crate::text::now_iso();
            let steps = d.state.with_db(|c| {
                let tx = Tx::begin(c)?;
                let s = run_kb_in(&tx, &d.state.paths.root, &ops, &ready, &now)?;
                tx.commit()?;
                Ok(s)
            })?;
            (d.planted)();
            if steps.is_empty() { (Value::Null, "已经在那个库里了，没改。".into()) } else { (json!({ "kind": "kb", "steps": steps }), String::new()) }
        }
        "research_start" | "concept_start" => {
            let starter = d.starter.ok_or("这里开不了调查和概念研究。")?;
            let s = match &ops[0] {
                Op::Research { question } => Start::Research { question: question.clone() },
                Op::Concept { text, skill, chapter } => Start::Concept { text: text.clone(), skill: skill.clone(), chapter: chapter.clone() },
                _ => return Err("卡上的这一项不是开调查。".into()),
            };
            (Value::Null, starter(&s, true)?.said)
        }
        "chat_preset" => {
            let Op::Preset { preset, from, project, slot } = &ops[0] else { return Err("卡上的这一项不是换预设。".into()) };
            d.state.with_db(|c| set_preset(c, project.as_deref(), slot.as_deref(), preset))?;
            (json!({ "kind": "chat", "project": project, "slot": slot, "from": from, "to": preset }), "下一回起用新的预设。".into())
        }
        t => return Err(format!("{t} 不是改库的工具。")),
    };
    let undoable = !undo.is_null();
    let summary = match plan.tool.as_str() {
        "research_start" | "concept_start" => format!("{} · 开始了", perms::label(&plan.tool)),
        t if !undoable && t.starts_with("kb_") => format!("{} · 已经在了", perms::label(t)),
        t => perms::summary(t, chosen.len()),
    };
    let row = Row { id: row_id, tool: plan.tool.clone(), summary, undone: false, undoable, undo };
    let mut lines = vec![format!("{}：做了 {} 项。", perms::label(&plan.tool), chosen.len())];
    for i in chosen.iter().take(20) {
        let ch = match (&i.before, &i.after) {
            (Some(b), Some(a)) => format!("{b} → {a}"),
            (None, Some(a)) => format!("+ {a}"),
            (Some(b), None) => format!("- {b}"),
            (None, None) => String::new(),
        };
        lines.push(format!("- {}：{} {ch}", i.target, i.field));
    }
    if chosen.len() > 20 {
        lines.push(format!("……另 {} 项", chosen.len() - 20));
    }
    lines.extend(notes);
    if !said.is_empty() {
        lines.push(said);
    }
    Ok(Applied { row, said: lines.join("\n") })
}

/// 要更新索引的文档存进那一行（App 重开以后撤销，照它更新 search.db；合并的被并掉那几条也在里面）
fn refs_json(refs: &[DocRef]) -> Value {
    use crate::search::DocKind;
    let mut seen = BTreeSet::new();
    json!(refs
        .iter()
        .filter(|r| seen.insert(**r))
        .map(|r| json!([match r.kind {
            DocKind::Item => "item",
            DocKind::Attachment => "attachment",
            DocKind::Note => "note",
        }, r.id]))
        .collect::<Vec<_>>())
}

fn refs_of(v: &Value) -> Vec<DocRef> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let id = r[1].as_i64()?;
            Some(match r[0].as_str()? {
                "item" => DocRef::item(id),
                "attachment" => DocRef::attachment(id),
                "note" => DocRef::note(id),
                _ => return None,
            })
        })
        .collect()
}

/// 文献库的几项（在调用方的事务里）：交回要更新索引的文档
fn run_library(c: &Connection, ops: &[Op]) -> Result<Vec<DocRef>, String> {
    let mut created: Option<i64> = None;
    let mut refs = Vec::new();
    for op in ops {
        match op {
            Op::Field { item, field, value } => refs.extend(edit::items_set_field(c, &[*item], field, value.trim())?),
            Op::TagAdd { item, tag } => refs.extend(edit::tags_add(c, &[Target::item(*item)], tag)?),
            Op::TagRemove { item, tag } => refs.extend(edit::tags_remove(c, &[Target::item(*item)], tag)?),
            Op::CollCreate { name, parent } => created = Some(edit::collection_create(c, name, *parent)?),
            Op::CollAdd { coll, name, item } => {
                let id = coll.or(created).ok_or_else(|| format!("集合「{name}」还没建（建集合那一项没勾）。"))?;
                edit::collection_add(c, id, &[Target::item(*item)])?;
                refs.push(DocRef::item(*item));
            }
            Op::CollRemove { coll, item } => {
                edit::collection_remove(c, *coll, &[Target::item(*item)])?;
                refs.push(DocRef::item(*item));
            }
            Op::Merge { master, other } => refs.extend(edit::items_merge(c, *master, &[*other])?),
            Op::Trash { item } => refs.extend(edit::trash(c, &[Target::item(*item)])?),
            _ => return Err("卡上的这一项不是文献库的改动。".into()),
        }
    }
    Ok(refs)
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
                    // 书（EPUB）照概念研究的规矩先做一份「导入前」备份（要在事务外面）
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

fn set_preset(c: &Connection, project: Option<&str>, slot: Option<&str>, preset: &str) -> Result<(), String> {
    match project {
        Some(uid) => {
            if !preset.is_empty() && crate::gateway::presets::load_in(c)?.preset(preset).is_none() {
                return Err("没有这个预设。".into());
            }
            let patch = crate::project::store::Patch { preset: Some(preset.into()), ..Default::default() };
            crate::project::store::update(c, uid, &patch, &crate::text::now_iso()).map(|_| ())
        }
        None => {
            let slot: crate::gateway::presets::Slot = serde_json::from_value(json!(slot.unwrap_or("chat"))).map_err(|_| "不认识的那一格。".to_string())?;
            crate::gateway::presets::set_slot(c, slot, preset).map(|_| ())
        }
    }
}

// ---------- 撤销回答里的那一行 ----------

/// 撤销一行（`chat_change_undo`）：冲突（之后别处又改过）整步不做，交回一句短错
pub fn undo(state: &AppState, undo: &Value) -> Result<(), String> {
    match undo["kind"].as_str() {
        Some("library") => {
            let step = undo["step"].as_str().unwrap_or("");
            let bytes = unhex(undo["changeset"].as_str().unwrap_or("")).ok_or("这一步没有记下改了什么，撤不回。")?;
            let refs = refs_of(&undo["refs"]);
            crate::revert_step(state, step, &bytes, refs).map(|_| ())
        }
        Some("kb") => state.with_db(|c| {
            let tx = Tx::begin(c)?;
            let steps = undo["steps"].as_array().cloned().unwrap_or_default();
            for s in steps.iter().rev() {
                kb_undo(&tx, s)?;
            }
            tx.commit()
        }),
        Some("chat") => state.with_db(|c| {
            let (project, slot) = (undo["project"].as_str(), undo["slot"].as_str());
            let (from, to) = (undo["from"].as_str().unwrap_or(""), undo["to"].as_str().unwrap_or(""));
            let now = match project {
                Some(uid) => crate::project::store::find(c, uid)?.ok_or("这个项目不在了。")?.preset.unwrap_or_default(),
                None => {
                    let slot: crate::gateway::presets::Slot = serde_json::from_value(json!(slot.unwrap_or("chat"))).map_err(|_| "不认识的那一格。".to_string())?;
                    crate::gateway::presets::load_in(c)?.of(slot).map(|p| p.id.clone()).unwrap_or_default()
                }
            };
            if now != to {
                return Err("之后又换过预设，这一步撤不回了。".into());
            }
            if from.is_empty() && project.is_none() {
                return Err("原来那一格没有预设，撤不回。".into());
            }
            set_preset(c, project, slot, from)
        }),
        _ => Err("这一步不能撤销。".into()),
    }
}

fn kb_undo(c: &Connection, s: &Value) -> Result<(), String> {
    let material = s["material"].as_str().unwrap_or("");
    let exists: bool = c.query_row("SELECT COUNT(*) FROM kb_materials WHERE uid = ?1", [material], |r| r.get::<_, i64>(0)).map_err(err)? > 0;
    match s["op"].as_str() {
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

// ---------- changeset 存进消息 ----------

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.is_empty() || !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

// ---------- App 里开调查、开概念研究 ----------

fn quote_of(v: &Value, max: &Value, within: &Value) -> Result<Started, String> {
    let missing: Vec<String> = v["missingKeys"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    if !missing.is_empty() {
        return Err(format!("缺密钥（{}），请站主先在设置里填好。", missing.join("、")));
    }
    let mock = v["mock"].as_bool() == Some(true);
    Ok(Started { usd: if mock { Some(0.0) } else { max.as_f64() }, over_budget: !mock && within.as_bool() == Some(false), said: String::new() })
}

/// `ChatEnv::starter`（`run.rs` 造）：用「调查」「概念研究」页同一套命令，先报价，`go` 才真开（在后台跑）
pub fn start_in_app(app: &tauri::AppHandle, s: &Start, go: bool) -> Result<Started, String> {
    use tauri::Manager;
    match s {
        Start::Research { question } => {
            let p = crate::research::commands::research_plan_prepare(app.state(), app.state(), app.state(), question.clone())?;
            let v = serde_json::to_value(&p).map_err(err)?;
            let mut q = quote_of(&v, &v["estimate"]["maxUsd"], &v["estimate"]["withinBudget"])?;
            if !go {
                return Ok(q);
            }
            let ticket = v["ticket"].as_u64().ok_or("报价过期了，再来一次。")?;
            let app = app.clone();
            std::thread::spawn(move || {
                if let Err(e) = crate::research::commands::research_plan_run(app.clone(), app.state(), app.state(), app.state(), ticket) {
                    eprintln!("对话里开的调查没开成：{e}");
                }
            });
            q.said = "调查开始了：程序先把问题拆成子问题，站主在「调查」页里看计划、确认，再出报告。".into();
            Ok(q)
        }
        Start::Concept { text, skill, chapter } => {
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
    }
}
