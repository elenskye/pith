//! 文献库的几项：一次在一个 session 里做完，压进第 9 期的 ⌘Z（`crate::undoable_kept`）；那一行的「撤销」撤的就是这一步
//! （不必是栈顶，`edit::undo::revert`）；changeset 也存进那一行，App 重开以后照样撤得回。

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

use super::{Doer, Op, change, ints, ops_of, plan_of, strs, text, write_tx};
use crate::AppState;
use crate::common::{Tx, err};
use crate::edit::{self, Target};
use crate::harness::perms::{self, ChangeItem, Plan};
use crate::import::intake::add;
use crate::notes::Conflict;
use crate::search::DocRef;

/// 算不出计划的原因
pub(crate) enum Refused {
    Why(String),
    /// 他读过以后条目又变了（或没说读的是哪一版）：现在的样子、和他要写的差在哪
    Conflict(Box<Conflict>),
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self::Why(why)
    }
}

impl From<Refused> for String {
    fn from(r: Refused) -> Self {
        match r {
            Refused::Why(why) => why,
            Refused::Conflict(conflict) => format!("{}\n{REREAD}{}", conflict.message(), crate::pith_tools::conflict_text(&json!(conflict))),
        }
    }
}

/// 冲突以后怎么办（清单里 `conflict` 的 hint 同义）
const REREAD: &str = "这一批都没写。用 pith_library_item 读现在的，还要改就带上它给的 rev 重交。";

/// 算计划，在回滚的事务里试一遍
pub(crate) fn plan(d: &Doer, tool: &str, input: &Value, cloud: bool) -> Result<Plan, Refused> {
    let p = match tool {
        "pith_library_complete" => complete_plan(d, input)?,
        "pith_library_add" => add_plan(d, input, cloud)?,
        _ => {
            let (p, clashes) = d.state.with_db(|c| library_plan(c, tool, input))?;
            if let Some(conflict) = together(clashes) {
                return Err(Refused::Conflict(conflict));
            }
            p
        }
    };
    // 试一遍：真做一次再回滚
    d.state.with_db(|c| {
        let tx = Tx::begin(c)?;
        run_library(&tx, &ops_of(&p.items)?)?;
        drop(tx);
        Ok(())
    })?;
    Ok(p)
}

/// 条目的标题（找不到、在回收站里的说清楚）
pub(super) fn item_head(c: &Connection, id: i64) -> Result<(String, bool), String> {
    let (title, deleted): (Option<String>, Option<String>) =
        c.query_row("SELECT title, deleted_at FROM items WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(err)?.ok_or_else(|| format!("文献库里没有条目 {id}。"))?;
    let t = title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "（没有标题）".into());
    Ok((format!("{}（条目 {id}）", crate::text::short(&t, 40)), deleted.is_some()))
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
pub(super) fn field_value(c: &Connection, id: i64, field: &str) -> Result<Option<String>, String> {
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

/// 补全（2.0.0 第 17 期）：`import::complete` 算提议（联网在库锁外），每项一个勾
fn complete_plan(d: &Doer, input: &Value) -> Result<Plan, String> {
    use crate::import::complete::Proposed;
    let (proposals, checked) = crate::import::complete::plan_checked(d.state, &ints(input, "items"), &|| d.cancel.load(std::sync::atomic::Ordering::SeqCst))?;
    let mut items = Vec::new();
    for p in proposals {
        let target = d.state.with_db(|c| live_item(c, p.item))?;
        let label = if p.field == edit::CREATORS { "作者".to_string() } else { field_label(&p.field) };
        let op = match p.value {
            Proposed::Field(value) => Op::Field { item: p.item, field: p.field, value, by: Some(p.by) },
            Proposed::Creators(creators) => Op::Creators { item: p.item, creators, by: p.by, previous: None },
        };
        let n = items.len();
        items.push(change(n, target, &label, p.before, p.after, &op));
    }
    if items.is_empty() {
        // 说清查了哪几条、各是什么结果：模型好照实告诉站主，不用猜（2.0.3）
        let stopped = d.cancel.load(std::sync::atomic::Ordering::SeqCst);
        return Err(crate::import::complete::nothing_to_add(&checked, stopped));
    }
    Ok(plan_of("pith_library_complete", items, None))
}

/// 加文献（`import::intake::add`）：当场查好（联网在库锁外），要建的每篇一个勾，建不了的带着原因放在 `rest`
fn add_plan(d: &Doer, input: &Value, cloud: bool) -> Result<Plan, String> {
    let ids: Vec<String> = input["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    let records = input["records"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut rows = Vec::new();
    for r in records {
        if d.cancel.load(std::sync::atomic::Ordering::SeqCst) { return Err(add::STOPPED.into()); }
        rows.extend(add::expand(r).into_iter().map(|g| (r, g)));
    }
    if !(1..=add::MAX_IDS).contains(&(ids.len() + rows.len())) {
        return Err("ids 和 records 展开后合计要有 1 到 10 条。".into());
    }
    let settings = d.state.with_db(|c| crate::metadata::settings_get(c))?;
    let offline = settings.enabled != Some(true);
    let disabled = "联网补全没打开，查不了：请站主在「设置 › 文献库」里打开「联网补全」。";
    if offline && rows.is_empty() { return Err(disabled.into()); }
    let http = crate::import::intake::http_for(d.state, &mut None);
    let openalex = crate::AppOpenAlex::of(d.state);
    let own = std::cell::OnceCell::new();
    let page = |url: &str| {
        let web = match d.web {
            Some(web) => web(),
            None => own.get_or_init(|| crate::web::outside(d.state)),
        };
        crate::web::page_meta(web, d.state, url, d.conversation, d.cancel)
    };
    let net = add::Net { http: http.as_ref(), openalex: Some(&openalex), email: settings.email.as_deref(), page: &page, cancel: d.cancel };
    let allow = input["allow_duplicate"].as_bool().unwrap_or(false);
    let (mut news, mut rest) = if offline {
        (Vec::new(), ids.iter().enumerate().map(|(n, input)| add::Line { n, input: input.clone(), status: "offline".into(), note: disabled.into(), ..Default::default() }).collect())
    } else {
        add::find(d.state, &ids, allow, who(d), &net, &mut crate::metadata::net::Pacer::default())?
    };
    for (index, (r, parsed)) in rows.into_iter().enumerate() {
        if d.cancel.load(std::sync::atomic::Ordering::SeqCst) { return Err(add::STOPPED.into()); }
        let n = ids.len() + index;
        let mut new = add::New { n, input: text(r, "title"), kind: "record".into(), found: Default::default(), urls: Vec::new(), allow_duplicate: allow, by: who(d).into(), original: None, warnings: Vec::new() };
        if let Err(e) = parsed.and_then(|g| new.record(&d.state.studio(), cloud, r, g)) {
            rest.push(add::Line { n, input: new.input, warnings: new.warnings, status: "invalid".into(), note: format!("第 {} 条：{e}", n + 1), ..Default::default() });
        } else if let Some(hit) = d.state.with_db(|c| add::check_record(c, &new, &news))? {
            rest.push(hit);
        } else {
            news.push(new);
        }
    }
    let items = news
        .into_iter()
        .enumerate()
        .map(|(n, new)| change(n, crate::text::short(&new.title(), 80), "新条目", None, Some(new.head()), &Op::Add { add: Box::new(new) }))
        .collect();
    let rest = rest.iter().map(|l| serde_json::to_value(l).map_err(err)).collect::<Result<_, _>>()?;
    Ok(Plan { rest, ..plan_of("pith_library_add", items, None) })
}

/// 对话里改的写「对话」，MCP 里改的写调用方（「Claude」）
fn who<'a>(d: &Doer<'a>) -> &'a str {
    if d.conversation.is_some() { "对话" } else { d.caller.unwrap_or("MCP") }
}

/// 条目 `id` 的 `field` 没写成：交来的 `seen` 不是现在的 `rev`。`now`：现在的内容（`shown` 是写成的字），`differs`：和要写的差在哪
fn clash(c: &Connection, (id, field): (i64, &str), seen: Option<&str>, rev: String, mut now: Value, shown: &str, differs: String) -> Result<Conflict, String> {
    let at: String = c.query_row("SELECT updated_at FROM items WHERE id = ?1", [id], |r| r.get(0)).map_err(err)?;
    // 改字段时来源和更新时间是同一刻记的；对不上的是别的改动，说不出是谁
    let by = c.query_row("SELECT source, detail FROM field_sources WHERE item_id = ?1 AND at = ?2 ORDER BY field LIMIT 1", rusqlite::params![id, at], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    }).optional().map_err(err)?.map_or_else(|| "不知道是谁".to_string(), |(source, detail)| match source.as_str() {
        edit::By::USER => "站主".into(),
        edit::By::MODEL => "模型".into(),
        edit::By::LOOKUP => detail.map_or_else(|| "联网补全".into(), |d| format!("联网补全（{d}）")),
        edit::By::FILE => "PDF 自带的题录".into(),
        _ => "导入".into(),
    });
    let target = format!("条目 {id}");
    let why = if seen.is_some() { "后来又改过，没有写" } else { "要带 rev，没有写" };
    now["field"] = field.into();
    now["shown"] = shown.into();
    now["differs"] = differs.into();
    Ok(Conflict {
        kind: "conflict",
        why: format!("{target} 的 {field} {why}。"),
        target,
        path: None,
        rev,
        by,
        at: crate::notes::local_minute(&at).unwrap_or(at),
        changes: None,
        now: Some(now),
        also: Vec::new(),
        given: seen.is_some(),
    })
}

/// 一批里几样都对不上：第一样在最外层，别的进 `also`，原因合在一起说
fn together(mut all: Vec<Conflict>) -> Option<Box<Conflict>> {
    let why = all.iter().map(|x| x.why.as_str()).collect::<String>();
    let also = all.split_off(all.len().min(1));
    all.pop().map(|first| Box::new(Conflict { why, also, ..first }))
}

fn library_plan(c: &Connection, tool: &str, input: &Value) -> Result<(Plan, Vec<Conflict>), String> {
    let mut items = Vec::new();
    let mut clashes = Vec::new();
    let mut push = |target: String, field: &str, before: Option<String>, after: Option<String>, op: Op| {
        let n = items.len();
        items.push(change(n, target, field, before, after, &op));
    };
    match tool {
        "pith_library_update" => {
            let changes = input["changes"].as_array().filter(|a| !a.is_empty()).ok_or("changes 要写至少一项。")?;
            if changes.len() > 50 { return Err("changes 最多 50 项。".into()); }
            let mut groups = BTreeSet::new();
            for (index, ch) in changes.iter().enumerate() {
                let n = index + 1;
                let id = ch["id"].as_i64().ok_or("changes 每项要有条目号 id。")?;
                let field = text(ch, "field");
                if field.is_empty() {
                    return Err(format!("条目 {id} 那一项没写 field。"));
                }
                let t = live_item(c, id)?;
                let seen = Some(text(ch, "rev")).filter(|r| !r.is_empty());
                if field == "creators" {
                    if !groups.insert(id) { return Err(format!("第 {n} 项重复替换条目 {id} 的作者。")); }
                    let d = crate::library::item_get(c, id)?;
                    let ty = changes.iter().rev().find(|x| x["id"] == id && text(x, "field") == "itemType")
                        .and_then(|x| x["value"].as_str()).map(str::trim).unwrap_or(&d.item_type);
                    let creators = add::creators(&ch["creators"], ty).map_err(|e| format!("第 {n} 项：{e}"))?;
                    let old: Vec<_> = d.creators.into_iter().map(|x| edit::CreatorInput { role: x.role, family: x.family, given: x.given, literal: x.literal }).collect();
                    if creators != old {
                        let rev = crate::library::item_rev(c, id)?;
                        if seen.as_ref() != Some(&rev) {
                            let now = json!({ "creators": creators_json(add::shown(&old)), "creators_total": old.len() });
                            let shown = add::brief(&old).unwrap_or_else(|| "没有作者".into());
                            clashes.push(clash(c, (id, &field), seen.as_deref(), rev, now, &shown, add::difference(&old, &creators))?);
                            continue;
                        }
                        let before = add::names(&old);
                        let mut after = add::names(&creators);
                        if before == after && let Some(name) = &mut after {
                            name.push_str("（改分栏）");
                        }
                        push(t, "作者", before, after, Op::Creators { item: id, creators, by: "agent".into(), previous: Some(old) });
                    }
                    continue;
                }
                let value = ch["value"].as_str().ok_or_else(|| format!("第 {n} 项缺少字符串 value。"))?.trim().to_string();
                let before = field_value(c, id, &field)?;
                let after = Some(value.clone()).filter(|v| !v.is_empty());
                if before.as_deref().map(str::trim) == after.as_deref() {
                    continue;
                }
                if let Some(seen) = &seen {
                    let rev = crate::library::item_rev(c, id)?;
                    if *seen != rev {
                        let (old, new) = (before.as_deref().unwrap_or("空着"), after.as_deref().unwrap_or("清空"));
                        let old = crate::text::short(old, 300);
                        let changes = format!("{old} → {}", crate::text::short(new, 300));
                        clashes.push(clash(c, (id, &field), Some(seen), rev, json!({ "value": before.as_deref().map(|b| crate::text::short(b, 300)) }), &old, changes)?);
                        continue;
                    }
                }
                push(t, &field_label(&field), before, after, Op::Field { item: id, field, value, by: None });
            }
        }
        "pith_library_tag" => {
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
        "pith_library_collect" => {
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
        "pith_library_merge" => {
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
        "pith_library_trash" => {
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
    Ok((plan_of(tool, items, None), clashes))
}

/// 作者写成工具认的样子：整名用 `name`
pub(crate) fn creators_json(group: &[edit::CreatorInput]) -> Vec<Value> {
    group.iter().map(|p| {
        let mut v = json!({ "role": p.role });
        for (k, s) in [("family", &p.family), ("given", &p.given), ("name", &p.literal)] {
            if let Some(s) = s { v[k] = s.clone().into(); }
        }
        v
    }).collect()
}

/// 照计划做：核旧值、筛掉卡出来以后又改过的、写入在同一个写事务里。交回（每项做没做, 怎么撤, 加文献时每项的结果）
pub(super) fn apply(d: &Doer, plan: &Plan, chosen: &[ChangeItem], ops: &[Op]) -> Result<(Vec<bool>, Value, Vec<add::Line>), String> {
    // 云端 MCP 和窗口共用这一摞，本机 MCP 记进表、App 收进来
    let who = who(d);
    let label = format!("{who} · {}", perms::label(&plan.tool));
    // 等锁和核旧值期间都可能点停。
    let adding = perms::canonical(&plan.tool) == "pith_library_add";
    let stopped = || if d.cancel.load(std::sync::atomic::Ordering::SeqCst) { Err(add::STOPPED.to_string()) } else { Ok(()) };
    let studio = d.state.studio();
    let mut placed = Vec::new();
    let result = crate::undoable_kept(d.state, &label, who, |c| {
        if d.caller.is_none() && !crate::chat::perms::change_enabled(c, perms::canonical(&plan.tool))? {
            return Err(perms::disabled(&plan.tool));
        }
        let (fresh, refs, got) = write_tx(c, |c| {
            stopped()?;
            // 写之前核：写了以后会撞上这一批自己的
            let (mut fresh, mut got) = if adding {
                let news: Vec<&add::New> = ops.iter().filter_map(|o| if let Op::Add { add } = o { Some(&**add) } else { None }).collect();
                add::recheck(c, plan, &news)?
            } else {
                (super::fresh(d, c, chosen, ops)?, Vec::new())
            };
            let mut refs = Vec::new();
            for (op, keep) in ops.iter().zip(&mut fresh) {
                if !*keep { continue; }
                stopped()?;
                let Op::Add { add } = op else { continue };
                let Some(file) = &add.original else {
                    let (item, more) = add::put(c, add)?;
                    got.push(add.line(Some(item)));
                    refs.extend(more);
                    continue;
                };
                let tx = Tx::begin(c)?;
                let (item, more) = add::put(&tx, add)?;
                let attached = crate::pith_tools::library::original(&studio, &file.file, file.cloud).and_then(|path| {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let (staged, ext) = edit::attachment_stage_checked(&tx, &studio, &path, &name, Some(&file.sha))?;
                    edit::attachment_add_stored(&tx, &studio, Some(item), staged, &ext, &name, &name)
                });
                match attached {
                    Ok((_, attached, saved)) => {
                        placed.push(saved);
                        tx.commit()?;
                        refs.extend(more);
                        refs.extend(attached);
                        got.push(add.line(Some(item)));
                    }
                    Err(note) => {
                        *keep = false;
                        got.push(add::Line { status: "invalid".into(), note, ..add.line(None) });
                    }
                }
            }
            if !adding {
                let live: Vec<Op> = ops.iter().zip(&fresh).filter(|(_, f)| **f).map(|(o, _)| o.clone()).collect();
                refs.extend(run_library(c, &live)?);
            }
            stopped()?;
            Ok((fresh, refs, got))
        })?;
        Ok(((fresh, refs.clone(), got), refs))
    });
    let ((fresh, refs, got), kept) = result.inspect_err(|_| {
        for file in placed { file.undo(&studio); }
    })?;
    let undo = match kept {
        Some((step, bytes)) => json!({ "kind": "library", "step": step, "changeset": zotero_import::util::hex(&bytes), "refs": refs_json(&refs), "stableIds": true }),
        None => Value::Null,
    };
    Ok((fresh, undo, got))
}

/// 这个集合还在（没进回收站，上面一层也没有）
pub(super) fn coll_alive(c: &Connection, id: i64) -> Result<bool, String> {
    c.query_row(
        "WITH RECURSIVE up(id, parent, gone) AS (SELECT id, parent_id, deleted_at IS NOT NULL FROM collections WHERE id = ?1
           UNION ALL SELECT x.id, x.parent_id, x.deleted_at IS NOT NULL FROM collections x JOIN up u ON x.id = u.parent)
         SELECT COUNT(*) > 0 AND MAX(gone) = 0 FROM up",
        [id],
        |r| r.get(0),
    )
    .map_err(err)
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

/// 文献库的几项（在调用方的事务里）：交回要更新索引的文档。加文献只在试写时走这里，不复制文件
fn run_library(c: &Connection, ops: &[Op]) -> Result<Vec<DocRef>, String> {
    let mut created: Option<i64> = None;
    let mut refs = Vec::new();
    for op in ops {
        match op {
            Op::Field { item, field, value, by } => {
                let by = by.as_deref().map(crate::import::complete::by_of).unwrap_or_else(|| edit::By::of(edit::By::MODEL, Some("agent")));
                refs.extend(edit::items_set_field_by(c, &[*item], field, value.trim(), &by)?)
            }
            Op::Creators { item, creators, by, .. } => {
                // 卡上可能只勾了作者，按实际要生效的类型再核一次。
                let source = if by == "agent" {
                    let ty = ops.iter().rev().find_map(|op| match op {
                        Op::Field { item: i, field, value, .. } if i == item && field == "itemType" => Some(value.clone()),
                        _ => None,
                    }).or(field_value(c, *item, "itemType")?).unwrap_or_default();
                    add::validate_creators(creators, &ty)?;
                    edit::By::of(edit::By::MODEL, Some("agent"))
                } else { crate::import::complete::by_of(by) };
                let patch = edit::ItemPatch { creators: Some(creators.clone()), ..Default::default() };
                refs.extend(edit::item_update_by(c, *item, &patch, &source)?)
            }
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
            Op::Add { add } => refs.extend(add::put(c, add)?.1),
            _ => return Err("卡上的这一项不是文献库的改动。".into()),
        }
    }
    Ok(refs)
}

/// 撤销：照存下的 changeset 撤回那一步
pub(super) fn undo(state: &AppState, undo: &Value) -> Result<(), String> {
    let step = undo["step"].as_str().unwrap_or("");
    let bytes = unhex(undo["changeset"].as_str().unwrap_or("")).ok_or("这一步没有记下改了什么，撤不回。")?;
    let refs = refs_of(&undo["refs"]);
    crate::revert_step(state, step, &bytes, refs).map(|_| ())
}

// ---------- changeset 存进消息 ----------

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.is_empty() || !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}
