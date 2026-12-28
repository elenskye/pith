//! 写的工具和它们的权限：文献库、知识库、换预设这些会改东西的工具，
//! 每个一档——Never（模型看不到）、Ask（出改库卡，站主勾了才做）、Auto（直接做，回答里留一行、能撤）。
//!
//! **只在这一处查**：`Toolbox::run_one` 碰到权限管的工具（[`managed`]：`pith_library_*`、`chat_preset`）只交给 [`call`]；
//! 真改库只有 `Env::change_apply` 一条路，只由这里的 [`execute`] 调。
//! - 先 `Env::change_plan`：算出要改的每一项（改的是谁、改哪、原来的、改成的），在回滚的事务里试一遍；试不过不出卡，原因交回模型；
//! - Ask：计划放进改库卡（ASK 闸门里的一种，`kind = change`），站主勾了哪几项就只做哪几项、整张卡算撤销的一步；
//!   确认时用卡上存的那份计划去做，不再问模型（[`settle`]）；
//! - Auto：直接做，一次调用算一步；
//! - 花钱的门槛是另一处（[`Spend`]）：Auto 也绕不过，确认了改库卡也照样再问一次花钱。
//!
//! 不给模型的：密钥、导入导出（按编号、网址加条目的 `pith_library_add` 除外）、备份恢复、清空回收站、删知识库、永久删除——这里根本没有这些工具。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::ask::{Answer, AskCard};
use super::tools::{ToolOut, Toolbox, short};
use super::{Ctx, Step};
use crate::import::intake::add;

/// 一档
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// 不给模型
    Never,
    /// 出改库卡，站主勾了才做
    Ask,
    /// 直接做，回答里留一行、能撤
    Auto,
}

/// 能否通过对应的日志或快照撤销。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undo {
    Library,
    Chat,
    Studio,
    None,
}

/// 卡的种类
pub const CHANGE: &str = "change";

/// 默认档（站主 12-05 定）：能撤的 Auto，不能撤的 Ask
pub fn default_level(undo: Undo) -> Level {
    if undo == Undo::None { Level::Ask } else { Level::Auto }
}

/// 这一档对这个工具能不能用：不能撤的不能 Auto
pub fn allowed(undo: Undo, level: Level) -> bool {
    !(undo == Undo::None && level == Level::Auto)
}

/// 设置里存的：工具名 → 档（没存的取默认）
pub type Saved = BTreeMap<String, Level>;

/// 3.4.0 以前的工具名换成现在的（设置里存的档、卡上和回答里存的那一行都可能还是旧名）
pub fn canonical(name: &str) -> &str {
    match name {
        "library_update" => "pith_library_update",
        "library_tag" => "pith_library_tag",
        "library_collect" => "pith_library_collect",
        "library_merge" => "pith_library_merge",
        "library_trash" => "pith_library_trash",
        "library_complete" => "pith_library_complete",
        "format_spec" => "pith_format_spec",
        "format_plan" => "pith_format_plan",
        "format_apply" => "pith_format_apply",
        other => other,
    }
}

/// 只有对话的两件写工具和清单里会写的 Pith 工具受权限管理。
pub fn managed(name: &str) -> Option<Undo> {
    let name = canonical(name);
    match name {
        "chat_preset" => Some(Undo::Chat),
        "project_init" => Some(Undo::None),
        // 只读 Word 改动；内部留底更新仍按清单的写入工具串行。
        "pith_report_readback" | "pith_deck_readback" => None,
        n if crate::pith_tools::LIBRARY_WRITES.contains(&n) => Some(Undo::Library),
        "pith_save_note" | "pith_save_skill" | "pith_save_chat" | "pith_merge_notes"
        | "pith_supersede" | "pith_map_edit" | "pith_map_patch" | "pith_lab_write" | "pith_report_write" | "pith_report_bibtex" | "pith_report_fork" | "pith_report_round"
        // 排版只新建一版 Word，记 Studio 日志；Word 没动过才撤得掉（`reports::undo_typeset`）
        | "pith_report_typeset" | "deck_draft" | "pith_deck_write" | "pith_deck_publish" | "pith_deck_style" => Some(Undo::Studio),
        n => crate::pith_tools::spec(n).filter(|s| crate::pith_tools::access::writes(s)).map(|_| Undo::None),
    }
}

/// 没存档时，Pith 对话默认省去供外部客户端存摘要的工具。
pub fn level_of(saved: &Saved, name: &str, undo: Undo) -> Level {
    let name = canonical(name);
    saved.get(name).copied().filter(|l| allowed(undo, *l)).unwrap_or_else(|| {
        if name == "pith_save_chat" { Level::Never } else { default_level(undo) }
    })
}

/// 子代理只看得到 Auto 的写工具。受项目快照保护的写工具沿用项目权限。
pub(super) fn offered(saved: &Saved, name: &str, delegated: bool) -> bool {
    managed(name).is_none_or(|undo| match level_of(saved, name, undo) {
        Level::Auto => true,
        Level::Ask => !delegated,
        Level::Never => false,
    })
}

/// 在会写的工具里，只读动作直接执行。Never 仍从清单拿掉整件工具。
pub(super) fn reads_only(name: &str, input: &Value) -> bool {
    let action = input["action"].as_str().map(str::trim);
    match name {
        "pith_format_spec" => matches!(action, Some("list" | "get" | "read")),
        "pith_format_plan" => action == Some("read"),
        "pith_report_templates" | "pith_deck_style" => matches!(action, None | Some("list")),
        _ => false,
    }
}

/// 几个字的中文名（权限表、改库卡用；旧名也认）
pub fn label(name: &str) -> &'static str {
    match canonical(name) {
        "pith_library_update" => "改条目",
        "pith_library_tag" => "加减标签",
        "pith_library_collect" => "放进集合",
        "pith_library_merge" => "合并重复",
        "pith_library_trash" => "移进回收站",
        "pith_library_complete" => "补全条目",
        "chat_preset" => "换预设",
        "deck_draft" => "改演示草稿",
        "undo_round" => "撤销这一回",
        "project_init" => "起项目",
        "pith_format_spec" => "排版规范",
        "pith_format_plan" => "排版计划",
        "pith_format_apply" => "应用排版",
        n => crate::pith_tools::spec(n).map_or("", |s| s.title.as_str()),
    }
}

/// 改库卡上的一项
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeItem {
    pub id: String,
    /// 改的是谁：条目标题、集合名、材料名
    pub target: String,
    /// 改哪：标签、集合、标题、阶段、库……
    pub field: String,
    /// 原来的（卡上删除线）
    pub before: Option<String>,
    /// 改成的（卡上加粗）
    pub after: Option<String>,
    /// 真做的时候照它做（程序自己的写法，界面不用）：卡上显示的和真做的是同一份
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub op: Value,
}

/// 花钱（和 agent-engine「花钱的规矩」一样）：一次预计超过 $3、算不出要花多少，或这一类活最近 24 小时已花的加上这一次超过 $20，
/// 先问站主；另外会超过这个月的上限也问（Pith 自己的月上限）。门槛只在这里
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spend {
    /// 最多花多少；算不出是 None
    pub usd: Option<f64>,
    /// 会超过这个月的上限
    #[serde(default)]
    pub over_budget: bool,
    /// 这一类活最近 24 小时已花的（调用的一方从账里取）
    #[serde(default)]
    pub day_usd: f64,
    /// 花在哪（几个字）
    pub what: String,
}

/// 一次超过这么多先问
pub const SPEND_ASK_USD: f64 = 3.0;
/// 24 小时合计超过这么多先问
pub const SPEND_DAY_USD: f64 = 20.0;

impl Spend {
    pub fn asks(&self) -> bool {
        self.over_budget || self.usd.is_none_or(|u| u > SPEND_ASK_USD || self.day_usd + u > SPEND_DAY_USD)
    }

    fn card(&self, title: &str) -> AskCard {
        let how = match self.usd {
            Some(u) => {
                let mut s = format!("最多约 ${u:.2}");
                if self.day_usd + u > SPEND_DAY_USD {
                    s.push_str(&format!("，24 小时内已花 ${:.2}", self.day_usd));
                }
                if self.over_budget {
                    s.push_str("，会超过这个月的上限");
                }
                s
            }
            None => "算不出要花多少".into(),
        };
        AskCard::spend("花钱", &format!("{title}：{}", self.what), &how)
    }
}

/// 一次调用算出来的计划
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub tool: String,
    /// 几个字，如「加标签 · 3 条」
    pub title: String,
    pub items: Vec<ChangeItem>,
    pub spend: Option<Spend>,
    /// 加文献：没法加的那几条和原因（`intake::add::Line`；不上卡，跟着结果交回模型）
    pub rest: Vec<Value>,
}

impl Plan {
    /// 改库卡
    pub fn card(&self) -> AskCard {
        AskCard { kind: CHANGE.into(), tool: self.tool.clone(), title: self.title.clone(), changes: self.items.clone(), spend: self.spend.clone(), rest: self.rest.clone(), ..Default::default() }
    }

    /// 卡上存的那一份
    pub fn of_card(card: &AskCard) -> Plan {
        Plan { tool: card.tool.clone(), title: card.title.clone(), items: card.changes.clone(), spend: card.spend.clone(), rest: card.rest.clone() }
    }
}

/// 回答里的一行（Auto 做的、卡确认后做的）：「改了 3 条 · 撤销」
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub tool: String,
    pub summary: String,
    #[serde(default)]
    pub undone: bool,
    /// 能不能撤（不能撤的界面上没有「撤销」）
    #[serde(default = "yes")]
    pub undoable: bool,
    /// 写成的是一个实验：界面上画成点得开的卡
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lab: Option<Lab>,
    /// 怎么撤（程序自己的写法，给界面前去掉）
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub undo: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lab {
    /// 改了名也认得
    pub id: String,
    pub name: String,
    pub title: String,
}

fn yes() -> bool {
    true
}

impl Row {
    /// 给界面的样子（去掉怎么撤）
    pub fn shown(&self) -> Row {
        Row { undo: Value::Null, ..self.clone() }
    }
}

/// 做完的
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    pub row: Row,
    /// 交回模型的（短而准：改了哪几条）
    pub said: String,
    pub artifacts: Vec<String>,
    /// 真做了的那几项（卡出来以后又改过、跳过的不在里面）
    pub items: Vec<ChangeItem>,
    /// 加文献：给的每一项最后怎么样了，照给的先后
    pub results: Vec<add::Line>,
}

/// 写的工具的一次调用（`Toolbox::run_one` 只把它们交到这里）
pub fn call(ctx: &Ctx, toolbox: &Toolbox, name: &str, input: &Value) -> ToolOut {
    let level = match toolbox.level(name) {
        Some(l) if l != Level::Never => l,
        _ => return ToolOut::error(format!("没有叫 {name} 的工具。")),
    };
    // Pith 自有的写工具先照清单核参数、补默认值（和 MCP 同一份清单）
    let prepared;
    let shared = crate::pith_tools::spec(name).is_some();
    let input = if shared {
        match crate::pith_tools::prepare(name, input, &super::writer_model(ctx)) {
            Ok(v) => {
                prepared = v;
                &prepared
            }
            Err(e) => return ToolOut::error(format!("没改：{}", crate::pith_tools::error_text(&e))),
        }
    } else {
        input
    };
    // 存规范已有逐条确认的卡，直接复用。
    if name == "pith_format_spec" && input["action"].as_str().is_some_and(|s| s.trim() == "save")
        && input["requirements"].as_array().is_some_and(|items| items.iter().any(|i| i["certainty"] == "inferred"))
    {
        return match ctx.env.pith(name, input, !toolbox.delegated, &super::writer_model(ctx)) {
            Ok(out) => ToolOut::ok(out.text, Step::new("save", label(name))),
            Err(e) => ToolOut::error(crate::pith_tools::error_text(&e)),
        };
    }
    let planned = if shared && managed(name) != Some(Undo::Library) {
        let target = match name {
            "pith_save_note" => input["markdown"].as_str()
                .and_then(|md| crate::notes::markdown::split_head(md).ok())
                .and_then(|(head, _)| crate::notes::markdown::yaml(head).ok())
                .and_then(|fields| fields["claim"].as_str().or_else(|| fields["title"].as_str()).map(str::to_string)),
            "pith_deck_write" => Some(input["deck"].as_str().unwrap().trim_start_matches("Decks/").into()),
            "pith_deck_publish" if input["action"] == "import" => input["deck"].as_str().map(str::to_string),
            "pith_deck_publish" => input["draft"].as_str().and_then(|s| crate::decks::split_ref(s).ok()).map(|(name, _)| name.into()),
            "pith_report_write" => Some(format!("{}/{}", input["folder"].as_str().unwrap(), input["file"].as_str().unwrap())),
            // 卡上写要排的那份论文，不写计划的编号
            "pith_format_apply" => input["plan"].as_str().and_then(|id| ctx.env.format_plan_thesis(id.trim()))
                .or_else(|| input["thesis"].as_str().and_then(|id| ctx.env.attachment_title(id.trim()))),
            "pith_format_plan" => input["thesis"].as_str().and_then(|id| ctx.env.attachment_title(id.trim())),
            _ => None,
        }.unwrap_or_else(|| {
            ["name", "map", "id", "keep", "new", "title", "folder", "plan", "thesis"]
                .into_iter().find_map(|key| input[key].as_str()).unwrap_or_else(|| label(name)).into()
        });
        let field = match (name, input["action"].as_str()) {
            ("pith_deck_publish", Some("import")) => "导入",
            ("pith_deck_publish", Some("discard")) => "丢草稿",
            ("pith_deck_publish", _) => "交稿",
            ("pith_deck_write", _) if input["file"] == "大纲.md" => "写大纲",
            ("pith_deck_write", _) => "写设计说明",
            (_, action) => match action {
                Some("save") => "保存",
                Some("set") => "修改",
                Some("delete") => "删除",
                Some("plan") => "生成计划",
                Some("derive") => "派生模板",
                _ => label(name),
            },
        };
        let title = if matches!(name, "pith_deck_write" | "pith_deck_publish") { format!("{field} · {target}") } else { label(name).into() };
        let after = if name == "pith_deck_publish" && input["action"] == "import" {
            let Some(source) = ctx.env.deck_source_name(input["file"].as_str().unwrap_or_default()) else {
                return ToolOut::error("来源须为可读的外部 .pptx 文件。");
            };
            Some(source)
        } else { None };
        Ok(Plan { tool: name.into(), title, items: vec![ChangeItem {
            id: "1".into(), target: short(&target, 80), field: field.into(), op: input.clone(),
            after,
            ..Default::default()
        }], ..Default::default() })
    } else {
        ctx.env.change_plan(name, input)
    };
    let plan = match planned {
        Ok(p) => p,
        Err(e) => return ToolOut::error(format!("没改：{e}")),
    };
    if name == "pith_library_add" && input["dry_run"] == true {
        return ToolOut::ok(add::preview(&plan).0, Step::new("lib", "预览加文献"));
    }
    if plan.items.is_empty() && !plan.rest.is_empty() {
        return ToolOut::ok(format!("一条都没加：\n{}", add::left_text(&add::outcome(&plan, Vec::new()))), Step::new("lib", format!("{}：没加", label(name))));
    }
    if plan.items.is_empty() {
        return ToolOut::ok("不用改：要的样子已经是这样了。", Step::new("lib", format!("{}：不用改", label(name))));
    }
    match level {
        Level::Ask => {
            let mut r = ToolOut::ok(super::ask::PLACEHOLDER, Step::new("ask", short(&plan.title, 24)));
            // 卡上记着发出这次调用的模型：重开 App 以后才答的也照它记
            r.ask = Some(AskCard { model: super::writer_model(ctx), ..plan.card() });
            r
        }
        _ => match execute(ctx, &plan, &[], !toolbox.delegated) {
            Ok((said, row, artifacts)) => {
                let step = row.as_ref().map_or_else(|| label(name).into(), |r| r.summary.clone());
                let mut r = ToolOut::ok(said, Step::new("save", step));
                r.change = row;
                r.artifacts = artifacts;
                r
            }
            Err(e) => ToolOut::error(format!("没做成：{e}")),
        },
    }
}

/// 照计划做（`checked` 空 = 全部）：先过花钱的门槛（和档无关，Auto 也要过），再交给 `Env::change_apply`。
/// 真改库只有这一处
fn execute(ctx: &Ctx, plan: &Plan, checked: &[String], interactive: bool) -> Result<(String, Option<Row>, Vec<String>), String> {
    if let Some(s) = plan.spend.as_ref().filter(|s| s.asks()) {
        if !interactive {
            return Err("这一步要站主确认花钱，子代理做不了；写进交回的建议，由主模型来问。".into());
        }
        if !ctx.env.spend_ok(&s.card(&plan.title)) {
            return Err("站主没答应花这笔钱，没做。".into());
        }
        if !checked.is_empty() && !ctx.env.change_enabled(canonical(&plan.tool))? {
            return Err(disabled(&plan.tool));
        }
    }
    let name = canonical(&plan.tool);
    if name == "project_init" {
        let item = plan.items.first().ok_or("卡上没有改动。")?;
        let req = serde_json::from_value(item.op.clone()).map_err(crate::common::err)?;
        let id = crate::common::new_uid()?;
        let said = ctx.env.project_init(&req)?;
        let row = Row { id, tool: name.into(), summary: plan.title.clone(), undoable: false, ..Default::default() };
        return Ok((said, Some(row), Vec::new()));
    }
    if crate::pith_tools::spec(name).is_some() && managed(name) != Some(Undo::Library) {
        let item = plan.items.first().ok_or("卡上没有改动。")?;
        let id = crate::common::new_uid()?;
        let out = ctx.env.pith(name, &item.op, interactive, &super::writer_model(ctx)).map_err(|e| crate::pith_tools::error_text(&e))?;
        let undo = out.data["log_id"].as_str().map_or(Value::Null, |entry| json!({ "kind": "studio", "entry": entry }));
        if managed(name) == Some(Undo::Studio) && undo.is_null() {
            return Ok((out.text, None, Vec::new()));
        }
        let mut artifacts = Vec::new();
        if !undo.is_null() {
            match (out.data["id"].as_str(), out.data["path"].as_str(), out.data["map"].as_str()) {
                (Some(id), Some(path), _) => artifacts.push(format!("{id} · {path}")),
                (_, Some(path), _) => artifacts.push(path.into()),
                (_, _, Some(map)) => artifacts.push(format!("导图「{map}」第 {} 张画布", out.data["sheet"])),
                _ => {}
            }
            if let Some(paths) = out.data["changed"].as_array() {
                artifacts.extend(paths.iter().filter_map(Value::as_str).map(str::to_string));
            }
        }
        let lab = (name == "pith_lab_write").then(|| {
            let text = |key: &str| out.data[key].as_str().unwrap_or_default().to_string();
            Lab { id: text("id"), name: text("name"), title: text("title") }
        });
        let row = Row { id, tool: name.into(), summary: if matches!(name, "pith_deck_write" | "pith_deck_publish") { plan.title.clone() } else { label(name).into() }, undoable: !undo.is_null(), lab, undo, undone: false };
        return Ok((out.text, Some(row), artifacts));
    }
    let Applied { row, said, artifacts, items, .. } = ctx.env.change_apply(plan, checked)?;
    // 一项都没做成的（要加的都已经在库里了）没有可撤的，回答里不留那一行
    Ok((said, (!items.is_empty()).then_some(row), artifacts))
}

pub(crate) fn disabled(name: &str) -> String {
    let title = label(name);
    let title = if title.is_empty() { name } else { title };
    format!("卡出来以后站主把「{title}」关了，这张卡作废。")
}

/// 只做站主勾选的改动。确认时发现工具已关，就作废这张卡。
pub fn settle(ctx: &Ctx, toolbox: &Toolbox, card: &AskCard, a: &Answer) -> (String, bool, Option<Row>) {
    let plan = Plan::of_card(card);
    let checked: Vec<String> = if a.skipped { Vec::new() } else { plan.items.iter().filter(|i| a.checked.contains(&i.id)).map(|i| i.id.clone()).collect() };
    let unchanged = if managed(&plan.tool) == Some(Undo::Library) { "库没改。" } else { "" };
    let name = canonical(&plan.tool);
    if checked.is_empty() {
        let rest = if name == "pith_library_add" { format!("\n{}", add::left_text(&add::outcome(&plan, Vec::new()))) } else { String::new() };
        return (format!("站主没要这张卡上的改动。{unchanged}别换个法子再改，要改先问清楚他要什么。{rest}"), false, None);
    }
    match ctx.env.change_enabled(name) {
        Ok(true) if toolbox.level(name).is_some_and(|l| l != Level::Never) => {}
        Ok(_) => return (format!("{}没做。{unchanged}别换个法子再改。", disabled(name)), true, None),
        Err(e) => return (format!("读不了当前工具设置：{e}。{unchanged}"), true, None),
    }
    let _replied = (!card.model.is_empty()).then(|| super::Replied::set(&card.model));
    match execute(ctx, &plan, &checked, true) {
        Ok((said, row, _)) => {
            let part = if checked.len() < plan.items.len() { format!("站主只勾了 {} 项（共 {} 项），只做了这几项。", checked.len(), plan.items.len()) } else { "站主确认了。".to_string() };
            (format!("{part}{said}"), false, row)
        }
        Err(e) => (format!("站主确认了，但没做成：{e}"), true, None),
    }
}

/// 卡的结果写成什么（停在卡上、App 重开以后接着开的一回先用它占位，真做完再换）
pub fn pending_text(a: &Answer) -> String {
    if a.skipped || a.checked.is_empty() { "站主没要这张卡上的改动。".into() } else { format!("站主勾了 {} 项。", a.checked.len()) }
}

/// 回答里的那一行的字：「加标签 · 改了 3 条」
pub fn summary(tool: &str, n: usize) -> String {
    let did = if canonical(tool) == "pith_library_add" { "加了" } else { "改了" };
    format!("{} · {did} {n} 条", label(tool))
}
