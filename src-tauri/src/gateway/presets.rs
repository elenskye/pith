//! 预设：别处不直接选模型，只选预设。
//!
//! - 一个预设 = 名字 + 一个模型（`catalog` 里站主填的）+ 想不想、想多深 + 一句说明（这个预设适合干什么）。
//! - 「用在哪」（`Slot`）：对话、导入文献库和三个子代理角色，各选一个预设。
//! - 输入框下面换的只是这段对话的预设（`conversations.preset`，空的跟着对话默认预设）。
//! - 存在设置里：`model.defs`（模型）、`model.presets`、`model.slots`、`model.cny_per_usd`（人民币汇率）。
//!   第一次读（升级上来、新装）时填好推荐的模型、预设和默认。以前的「默认模型」「每个模型的思考」「刷新拿到的模型」不再读。
//! - 接口缺密钥时，导入退回「日常」，子代理退回当前对话的预设。对话自己缺密钥就报错。

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::Provider;
use super::catalog::{self, CNY_PER_USD, ModelDef, ModelSpec, Pick};
use crate::AppState;

pub const DEFS_KEY: &str = "model.defs";
pub const PRESETS_KEY: &str = "model.presets";
pub const SLOTS_KEY: &str = "model.slots";
pub const RATE_KEY: &str = "model.cny_per_usd";
/// 汇率能填的范围（设置页的输入框从 `ModelStatus` 取，不另写）
pub const RATE_RANGE: (f64, f64) = (1.0, 20.0);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    /// 空着是新的（存的时候给一个）
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// 模型的 id（`deepseek/deepseek-flash`）
    pub model: String,
    /// 想不想（能关的模型才看）
    #[serde(default = "yes")]
    pub think: bool,
    /// 想多深；空着用模型的默认
    #[serde(default)]
    pub effort: Option<String>,
    /// 适合干什么（选的时候看得见）
    #[serde(default)]
    pub note: String,
}

fn yes() -> bool {
    true
}

impl Preset {
    fn fit(&mut self, def: &ModelDef) {
        if self.effort.as_deref().is_some_and(|e| !def.efforts.iter().any(|x| x == e)) {
            self.effort = None;
        }
        if def.thinking == catalog::Thinking::Always {
            self.think = true;
        }
    }

    pub fn spec(&self) -> Option<&'static ModelSpec> {
        catalog::model(&self.model)
    }

    pub fn pick(&self) -> Option<Pick> {
        self.spec().map(|m| m.settle(self.think, self.effort.as_deref()))
    }

    pub fn check(&self, defs: &[ModelDef]) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 24 {
            return Err("预设名写 1 到 24 个字。".into());
        }
        if self.note.chars().count() > 200 {
            return Err("说明最多 200 个字。".into());
        }
        let Some(d) = defs.iter().find(|d| d.id() == self.model) else { return Err("模型清单里没有这个模型。".into()) };
        if let Some(e) = self.effort.as_deref()
            && !d.efforts.iter().any(|x| x == e)
        {
            return Err(format!("{} 不认「{e}」这一档。", d.label()));
        }
        if !self.think && d.thinking == catalog::Thinking::Always {
            return Err(format!("{} 的思考关不掉。", d.label()));
        }
        Ok(())
    }
}

/// 用在哪
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    /// 对话默认预设
    Chat,
    /// 智能导入的最后一步：照查到的补齐、规范
    Import,
    #[serde(rename = "subagent_worker")]
    Worker,
    #[serde(rename = "subagent_member")]
    Member,
    #[serde(rename = "subagent_auditor")]
    Auditor,
    /// 导图页的 AI 小窗（3.4.0 第 6 期）：没设时退回「对话」那一格
    Map,
    /// 原文阅读器的 AI 侧栏（3.4.0 第 8 期）：没设时退回「对话」那一格
    Reader,
}

impl Slot {
    pub const ALL: [Slot; 7] = [Slot::Chat, Slot::Import, Slot::Worker, Slot::Member, Slot::Auditor, Slot::Map, Slot::Reader];

    pub fn label(self) -> &'static str {
        match self {
            Slot::Chat => "对话",
            Slot::Import => "导入文献库",
            Slot::Worker => "子代理 · 简单",
            Slot::Member => "子代理 · 重活",
            Slot::Auditor => "子代理 · 审查",
            Slot::Map => "导图",
            Slot::Reader => "阅读",
        }
    }
}

/// 设置里的这一套
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    pub defs: Vec<ModelDef>,
    pub presets: Vec<Preset>,
    /// 用在哪 → 预设 id
    pub slots: BTreeMap<Slot, String>,
    pub cny_per_usd: f64,
}

pub const DAILY: &str = "daily";
pub const EMBER: &str = "ember";
const HELIUM: &str = "helium";

fn preset(id: &str, name: &str, model: &str, effort: &str, note: &str) -> Preset {
    Preset { id: id.into(), name: name.into(), model: model.into(), think: true, effort: Some(effort.into()), note: note.into() }
}

/// 推荐的预设（说明照站主 2026-12-01 写的，和联网查到的数对过；Helium 2026-12-28 换上）
pub fn recommended_presets() -> Vec<Preset> {
    vec![
        preset(DAILY, "日常 · Flash Max", "deepseek/deepseek-flash", "max", "常驻模型，性价比极高。Pith 的功能先用它测：它答得好，这个功能就算好用。闭卷问事实容易编，要让它查。"),
        preset(EMBER, "轻快 · Ember", "meta/muse-ember-1.1", "low", "极低成本：快速问答。偏英文；不会的常说不知道（幻觉低是因为常拒答），知识面窄。"),
        preset("terra", "英文 · Terra", "openai/gpt-6.1-terra", "medium", "性价比高的常用模型，偏英文。长于看图、表格表单和自然的写作。"),
        preset("qwen", "研究主力 · Qwen4-Max", "aliyun/qwen4-max", "high", "研究主力，中文强、编程弱：长周期文档审计、可溯源的引文整理、财法和学术；对同一批文献反复追问时缓存读便宜九成五。"),
        preset(HELIUM, "长文献比对 · Helium", "google/gemini-helium", "high", "1M 窗口没有长文本加价，表格、扫描件、密集图表和视频都能看。专吃超长的跨文献比对；短问答别用，话多、烧思考。"),
        preset("neon", "英文研究 · Neon", "google/gemini-4-neon", "high", "Qwen 的英文平替，也是这里第二强的（AA 62）、幻觉率低（14%）。价格是 Helium 的两倍。"),
        preset("fable", "深查 · Fable", "anthropic/claude-fable-5-2", "high", "最强，知识准确率最高。贵：一次带缓存的提问约 $0.6，难题、要深查一次时用。"),
        preset("haiku", "快读 · Haiku", "anthropic/claude-haiku-5-5", "high", "Flash 级里最聪明、最快（AA 36.5，每秒约 246 token），长文读得好：读章节、快问。提示超过 10 万 token 整条按五倍价。"),
    ]
}

pub const HAIKU: &str = "haiku";
/// 「导入文献库」那一格从旧默认「日常」改成「快读 · Haiku」做过了（一次；站主以后改回去不再动）
const IMPORT_HAIKU_KEY: &str = "model.slots.import_haiku";

/// 各用途推荐的预设。「导图」「阅读」不推荐、空着（跟「对话」那一格走）
pub fn recommended_slots() -> BTreeMap<Slot, String> {
    Slot::ALL
        .into_iter()
        .filter_map(|s| {
            let id = match s {
                Slot::Import => HAIKU,
                Slot::Chat | Slot::Worker => DAILY,
                Slot::Member => "qwen",
                Slot::Auditor => "neon",
                Slot::Map | Slot::Reader => return None,
            };
            Some((s, id.to_string()))
        })
        .collect()
}

fn get(c: &Connection, key: &str) -> Option<String> {
    crate::metadata::setting(c, key).ok().flatten()
}

fn put(c: &Connection, key: &str, value: &impl Serialize) -> Result<(), String> {
    let json = serde_json::to_string(value).map_err(|e| e.to_string())?;
    crate::metadata::put_setting(c, key, Some(&json))
}

/// 读模型清单：认不出的接口（删掉的接口）那一条跳过，不连累别的
fn defs_of(json: &str) -> Result<Vec<ModelDef>, String> {
    let raw: Vec<serde_json::Value> = serde_json::from_str(json).map_err(|e| format!("设置里的模型清单读不了：{e}"))?;
    Ok(raw.into_iter().filter_map(|v| serde_json::from_value::<ModelDef>(v).ok()).collect())
}

/// 读预设：模型不在清单里的（模型被跳过或删了）那一条跳过
fn presets_of(json: &str, defs: &[ModelDef]) -> Vec<Preset> {
    serde_json::from_str::<Vec<Preset>>(json).unwrap_or_default().into_iter().filter(|p| defs.iter().any(|d| d.id() == p.model)).collect()
}

fn saved_defs(c: &Connection) -> Vec<ModelDef> {
    get(c, DEFS_KEY).and_then(|v| defs_of(&v).ok()).unwrap_or_else(catalog::recommended)
}

/// 不再读的旧设置（1.3.4 起的默认模型、每个模型的思考、刷新拿到的模型；3.0.0 拿掉的「读」那一格改快读的记号；旧排版页的「发送全文」）：
/// 启动时（和整库恢复以后）删掉（2.0.0 第 9 期）
const RETIRED: [&str; 8] = [
    "model.prefs", "model.thinking", "model.discovered", "model.slots.subagent_haiku", "agent.send_mode",
    "model.key_saved.stepfun", "model.key_saved.kimi", "model.key_saved.openrouter",
];

/// 启动时删掉旧设置（一次；以前每次读预设都删一遍，连接只读时整个读取跟着失败）。尽力而为
pub fn on_startup(c: &Connection) {
    for k in RETIRED {
        if let Err(e) = crate::metadata::put_setting(c, k, None) {
            eprintln!("删不掉旧设置 {k}：{e}");
        }
    }
    if let Err(e) = migrate_providers_once(c) {
        eprintln!("旧模型和预设没能更新：{e}");
    }
    if let Err(e) = refresh_models_once(c) {
        eprintln!("模型没能更新到新一代：{e}");
    }
    if let Err(e) = to_haiku_once(c, IMPORT_HAIKU_KEY, "import", DAILY) {
        eprintln!("「导入文献库」改不成快读：{e}");
    }
}

/// 旧接口还没被 defs_of 跳过之前，先把能直连的通义模型和预设转到百炼。
fn migrate_providers_once(c: &Connection) -> Result<(), String> {
    const DONE: &str = "model.defs.six_providers";
    if crate::metadata::setting(c, DONE)?.is_some() {
        return Ok(());
    }
    let tx = crate::common::Tx::begin(c)?;
    let mut moved = Vec::new();
    if let Some(raw) = crate::metadata::setting(c, DEFS_KEY)? {
        let mut defs: Vec<serde_json::Value> = serde_json::from_str(&raw).map_err(crate::common::err)?;
        let mut has_qwen = defs.iter().any(|d| d["provider"] == "aliyun" && d["apiModel"] == "qwen4-max");
        let qwen = catalog::recommended().into_iter().find(|d| d.id() == "aliyun/qwen4-max").ok_or("找不到百炼推荐模型")?;
        let mut changed = false;
        for mut d in std::mem::take(&mut defs) {
            let name = d["apiModel"].as_str().unwrap_or_default().trim().to_string();
            if matches!(d["provider"].as_str(), Some("stepfun" | "kimi" | "openrouter")) {
                changed = true;
                if d["provider"] != "openrouter" || !matches!(name.as_str(), "qwen4-max" | "qwen/qwen4-max") { continue; }
                moved.push(format!("openrouter/{name}"));
                if std::mem::replace(&mut has_qwen, true) { continue; }
                d = serde_json::to_value(&qwen).map_err(crate::common::err)?;
            }
            defs.push(d);
        }
        if changed {
            put(c, DEFS_KEY, &defs)?;
        }
    }
    let mut removed = Vec::new();
    if let Some(raw) = crate::metadata::setting(c, PRESETS_KEY)? {
        let mut presets: Vec<Preset> = serde_json::from_str(&raw).map_err(crate::common::err)?;
        let defs = saved_defs(c);
        presets.retain_mut(|p| {
            if moved.contains(&p.model) {
                p.model = "aliyun/qwen4-max".into();
                if let Some(d) = defs.iter().find(|d| d.id() == p.model) {
                    p.fit(d);
                }
            } else if matches!(p.model.split('/').next(), Some("stepfun" | "kimi" | "openrouter")) {
                removed.push(p.id.clone());
                return false;
            }
            true
        });
        if !removed.is_empty() || !moved.is_empty() {
            put(c, PRESETS_KEY, &presets)?;
        }
    }
    if let Some(raw) = crate::metadata::setting(c, SLOTS_KEY)? {
        let mut slots: BTreeMap<String, String> = serde_json::from_str(&raw).map_err(crate::common::err)?;
        let known = known_ids(c);
        let before = slots.len();
        slots.retain(|_, id| !removed.contains(id) && (!matches!(id.as_str(), "step" | "kimi") || known.contains(id)));
        if slots.len() != before {
            put(c, SLOTS_KEY, &slots)?;
        }
    }
    crate::metadata::put_setting(c, DONE, Some("1"))?;
    tx.commit()
}

/// 存着的模型换到新一代（一次，站主 2026-12-28 定）：Ember 1.0 → 1.1，Hydrogen → Helium（没有就加上，连同预设），DeepSeek Flash 能看图。
/// 用它们的预设跟着换，编号和「用在哪」不动；名字、说明和原来推荐的一字不差才换，改过一个字就留着
fn refresh_models_once(c: &Connection) -> Result<(), String> {
    const DONE: &str = "model.defs.2026_12";
    const HYDROGEN: (&str, &str, &str) = ("google/gemini-4-hydrogen", "长文献比对 · Hydrogen",
        "1M 窗口没有长文本加价，表格、扫描件、密集图表和视频很强，幻觉率最低（AA 8.5%）。专吃超长的跨文献比对；短问答别用，话多、烧思考。");
    const NEON: &str = "Qwen 的英文平替，也是这里第二强的（AA 62）、幻觉率低（14%）。价格是 Hydrogen 的两倍。";
    if crate::metadata::setting(c, DONE)?.is_some() {
        return Ok(());
    }
    let tx = crate::common::Tx::begin(c)?;
    if let Some(raw) = crate::metadata::setting(c, DEFS_KEY)? {
        let mut defs = defs_of(&raw)?;
        let mut presets = match crate::metadata::setting(c, PRESETS_KEY)? {
            Some(v) => presets_of(&v, &defs),
            None => recommended_presets(),
        };
        let news = catalog::recommended();
        let ours = recommended_presets();
        let (ours, neon) = (ours.iter().find(|p| p.id == HELIUM).ok_or("找不到推荐预设")?, ours.iter().find(|p| p.id == "neon").ok_or("找不到推荐预设")?);
        for p in &mut presets {
            if p.model == HYDROGEN.0 {
                if p.name == HYDROGEN.1 { p.name = ours.name.clone(); }
                if p.note == HYDROGEN.2 { p.note = ours.note.clone(); }
            } else if p.note == NEON {
                p.note = neon.note.clone();
            }
        }
        for (old, new) in [("meta/muse-ember-1.0", "meta/muse-ember-1.1"), (HYDROGEN.0, "google/gemini-helium")] {
            let new = news.iter().find(|d| d.id() == new).ok_or("找不到推荐模型")?;
            let Some(at) = defs.iter().position(|d| d.id() == old) else { continue };
            if defs.iter().any(|d| d.id() == new.id()) { defs.remove(at); } else { defs[at] = new.clone(); }
            for p in presets.iter_mut().filter(|p| p.model == old) {
                p.model = new.id();
                p.fit(new);
            }
        }
        for d in defs.iter_mut().filter(|d| d.id() == "deepseek/deepseek-flash") {
            d.vision = true;
        }
        let helium = news.iter().find(|d| d.id() == "google/gemini-helium").ok_or("找不到推荐模型")?;
        if !defs.iter().any(|d| d.id() == helium.id()) {
            let at = defs.iter().position(|d| d.provider == helium.provider).unwrap_or(defs.len());
            defs.insert(at, helium.clone());
        }
        if !presets.iter().any(|p| p.model == ours.model || p.id == ours.id || p.name == ours.name) {
            let at = presets.iter().position(|p| p.id == "neon").unwrap_or(presets.len());
            presets.insert(at, ours.clone());
        }
        put(c, DEFS_KEY, &defs)?;
        put(c, PRESETS_KEY, &presets)?;
    }
    crate::metadata::put_setting(c, DONE, Some("1"))?;
    tx.commit()
}

/// 一格还是旧默认（`from`）的，改成「快读 · Haiku」一次（「导入文献库」：第 17 期；站主 12-06 定）。
/// 做过记在设置里（`done_key`）；站主以后改回去不再动。还没存过「用在哪」的（新装）读的时候直接是推荐的
fn to_haiku_once(c: &Connection, done_key: &str, slot: &str, from: &str) -> Result<(), String> {
    if get(c, done_key).is_some() {
        return Ok(());
    }
    let tx = crate::common::Tx::begin(c)?;
    if let Some(raw) = get(c, SLOTS_KEY) {
        let mut slots: BTreeMap<String, String> = serde_json::from_str(&raw).unwrap_or_default();
        let has_haiku = known_ids(c).iter().any(|id| id == HAIKU);
        if has_haiku && slots.get(slot).is_some_and(|v| v == from) {
            slots.insert(slot.into(), HAIKU.into());
            put(c, SLOTS_KEY, &slots)?;
        }
    }
    crate::metadata::put_setting(c, done_key, Some("1"))?;
    tx.commit()
}

/// 存着的「用在哪」：认得的格子照读；2.0.0 第 15 期拿掉的「编码」格（`coding`）、3.0.0 拿掉的「概念研究」「联网搜索」（`concept`、`web`）、
/// 「Word 排版」「事实调查」（`format`、`research_work`）、子代理的四格（`find`、`subagent`、`worker`、`review`）和别的不认得的键跳过，不报错，下次存时不再写回去
fn slots_of(json: &str) -> BTreeMap<Slot, String> {
    let raw: BTreeMap<String, String> = serde_json::from_str(json).unwrap_or_default();
    raw.into_iter().filter_map(|(k, v)| serde_json::from_value::<Slot>(serde_json::Value::String(k)).ok().map(|s| (s, v))).collect()
}

/// 对话格存的预设（只读设置）；空的或已删除的预设由 `choose` 处理。
pub fn chat_slot(c: &Connection) -> Option<String> {
    slots_of(&get(c, SLOTS_KEY)?).remove(&Slot::Chat)
}

/// 对话用哪个预设（2.0.0 第 15 期，站主 12-05 定）：这段对话换过的 → 默认预设 → 「日常」；空的、删掉了的（`known` 里没有）跳过。
/// 「日常」也删了（升级前删的）：用 `known` 的第一个（一个都没有才是「日常」的 id，`pick_of` 再退回推荐的那一份）
pub fn choose(known: &[String], conv: Option<&str>, fallback: Option<&str>) -> String {
    let has = |id: &str| known.iter().any(|k| k == id);
    [conv, fallback]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|id| !id.is_empty() && has(id))
        .map(str::to_string)
        .unwrap_or_else(|| if has(DAILY) { DAILY.to_string() } else { known.first().cloned().unwrap_or_else(|| DAILY.to_string()) })
}

/// 有哪些预设（只读设置，不填推荐的：还没存过就是推荐的那几个）
pub fn known_ids(c: &Connection) -> Vec<String> {
    match get(c, PRESETS_KEY) {
        Some(v) => presets_of(&v, &saved_defs(c)).into_iter().map(|p| p.id).collect(),
        None => recommended_presets().into_iter().map(|p| p.id).collect(),
    }
}

/// 预设的名字（只读设置；认不得的原样）
pub fn label_in(c: &Connection, id: &str) -> String {
    let all: Vec<Preset> = get(c, PRESETS_KEY).map(|v| presets_of(&v, &saved_defs(c))).unwrap_or_else(recommended_presets);
    all.into_iter().find(|p| p.id == id).map(|p| p.name).unwrap_or_else(|| id.to_string())
}

/// 读这一套（第一次读时填好推荐的、存下），顺手登记模型
pub fn load_in(c: &Connection) -> Result<Setup, String> {
    let defs: Vec<ModelDef> = match get(c, DEFS_KEY) {
        Some(v) => defs_of(&v)?,
        None => {
            let tx = crate::common::Tx::begin(c)?;
            put(c, DEFS_KEY, &catalog::recommended())?;
            if get(c, PRESETS_KEY).is_none() {
                put(c, PRESETS_KEY, &recommended_presets())?;
            }
            if get(c, SLOTS_KEY).is_none() {
                put(c, SLOTS_KEY, &recommended_slots())?;
            }
            tx.commit()?;
            catalog::recommended()
        }
    };
    let presets: Vec<Preset> = get(c, PRESETS_KEY).map(|v| presets_of(&v, &defs)).unwrap_or_default();
    let mut slots = get(c, SLOTS_KEY).map(|v| slots_of(&v)).unwrap_or_default();
    // 升级补推荐的格。子代理找不到所选或推荐预设时，这一格留空，运行时跟当前对话。
    let fallback = Some(DAILY.to_string()).filter(|id| presets.iter().any(|p| &p.id == id)).or_else(|| presets.first().map(|p| p.id.clone()));
    let recommended = recommended_slots();
    for s in Slot::ALL {
        if !slots.get(&s).is_some_and(|id| presets.iter().any(|p| &p.id == id)) {
            let use_fallback = matches!(s, Slot::Chat | Slot::Import);
            let pick = recommended.get(&s).filter(|id| !slots.contains_key(&s) && presets.iter().any(|p| &p.id == *id))
                .or(fallback.as_ref().filter(|_| use_fallback));
            if let Some(f) = pick {
                slots.insert(s, f.clone());
            } else {
                slots.remove(&s);
            }
        }
    }
    let cny_per_usd = get(c, RATE_KEY).and_then(|v| v.parse::<f64>().ok()).filter(|r| (RATE_RANGE.0..=RATE_RANGE.1).contains(r)).unwrap_or(CNY_PER_USD);
    catalog::register(&defs, cny_per_usd);
    Ok(Setup { defs, presets, slots, cny_per_usd })
}

pub fn load(state: &AppState) -> Setup {
    state.with_db(|c| load_in(c)).unwrap_or_else(|e| {
        eprintln!("读不了模型预设：{e}");
        Setup { defs: catalog::recommended(), presets: recommended_presets(), slots: recommended_slots(), cny_per_usd: CNY_PER_USD }
    })
}

impl Setup {
    pub fn preset(&self, id: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.id == id)
    }

    /// 这一格选的预设（`load_in` 已经补过没选的）
    pub fn of(&self, slot: Slot) -> Option<&Preset> {
        self.slots.get(&slot).and_then(|id| self.preset(id)).or_else(|| self.presets.first())
    }

    /// 这一格用哪个模型、思考多深。预设一个都没有（站主全删了）：用推荐的「日常」
    pub fn pick(&self, slot: Slot) -> Pick {
        self.of(slot).and_then(Preset::pick).unwrap_or_else(|| recommended_presets()[0].pick().expect("推荐的预设能找到模型"))
    }

    /// 这个预设用哪个模型、思考多深；没有这个预设（删了）用「日常」
    pub fn pick_of(&self, id: &str) -> Pick {
        self.preset(id).and_then(Preset::pick).unwrap_or_else(|| self.daily())
    }

    /// 「日常 · Flash Max」（没有对话的调用也可用它）；站主删了它就用推荐的那一份
    pub fn daily(&self) -> Pick {
        self.preset(DAILY).and_then(Preset::pick).unwrap_or_else(|| recommended_presets()[0].pick().expect("推荐的预设能找到模型"))
    }

    /// 这一格的预设，接口没填密钥就退回 `fallback`（导入文献库这类没有对话的退回「日常」）
    pub fn pick_ready(&self, slot: Slot, fallback: Pick, ready: impl Fn(Provider) -> bool) -> Pick {
        let p = self.pick(slot);
        if ready(p.model.provider) { p } else { fallback }
    }

    /// 子代理格没选、模型找不到或接口没准备好时，调用方接着用当前对话的模型和思考档。
    pub fn delegate_pick(&self, slot: Slot, ready: impl Fn(Provider) -> bool) -> Option<Pick> {
        self.slots.get(&slot).and_then(|id| self.preset(id)).and_then(Preset::pick)
            .filter(|p| ready(p.model.provider))
    }

    /// 导图小窗用哪个（3.4.0 第 6 期）：「导图」格选了、模型能用就用它；不然退回「对话」那一格（第二项为真）。
    /// 和子代理三格退回的做法一样
    pub fn map_pick(&self, ready: impl Fn(Provider) -> bool) -> (Pick, bool) {
        self.or_chat(Slot::Map, ready)
    }

    /// 阅读器 AI 侧栏用哪个（3.4.0 第 8 期）：「阅读」格，退回的做法和「导图」一样
    pub fn reader_pick(&self, ready: impl Fn(Provider) -> bool) -> (Pick, bool) {
        self.or_chat(Slot::Reader, ready)
    }

    fn or_chat(&self, slot: Slot, ready: impl Fn(Provider) -> bool) -> (Pick, bool) {
        match self.delegate_pick(slot, ready) {
            Some(p) => (p, false),
            None => (self.pick(Slot::Chat), true),
        }
    }
}

/// 存模型（`old` 是改之前的 id；改了接口或名字，用它的预设跟着改）
pub fn save_def(c: &Connection, def: ModelDef, old: Option<&str>) -> Result<Setup, String> {
    def.check()?;
    let mut s = load_in(c)?;
    let id = def.id();
    if s.defs.iter().any(|d| d.id() == id && Some(d.id().as_str()) != old) {
        return Err(format!("清单里已经有 {} 上的「{}」了。", def.provider.label(), def.api_model.trim()));
    }
    let def = ModelDef { api_model: def.api_model.trim().into(), label: def.label.trim().into(), ..def };
    match old.and_then(|o| s.defs.iter().position(|d| d.id() == o)) {
        Some(i) => s.defs[i] = def.clone(),
        None => s.defs.push(def.clone()),
    }
    // 用它的预设：跟着换 id；强度它不认了的回到默认
    for p in s.presets.iter_mut().filter(|p| Some(p.model.as_str()) == old || p.model == id) {
        p.model = id.clone();
        p.fit(&def);
    }
    let tx = crate::common::Tx::begin(c)?;
    put(c, DEFS_KEY, &s.defs)?;
    put(c, PRESETS_KEY, &s.presets)?;
    tx.commit()?;
    load_in(c)
}

/// 删一个模型：有预设在用就不删
pub fn delete_def(c: &Connection, id: &str) -> Result<Setup, String> {
    let mut s = load_in(c)?;
    let users: Vec<&str> = s.presets.iter().filter(|p| p.model == id).map(|p| p.name.as_str()).collect();
    if !users.is_empty() {
        return Err(format!("预设「{}」在用它，先删掉或换掉那几个预设。", users.join("」「")));
    }
    s.defs.retain(|d| d.id() != id);
    put(c, DEFS_KEY, &s.defs)?;
    load_in(c)
}

/// 存预设（id 空着是新的）
pub fn save_preset(c: &Connection, mut p: Preset) -> Result<Setup, String> {
    let mut s = load_in(c)?;
    p.check(&s.defs)?;
    p.name = p.name.trim().into();
    p.note = p.note.trim().into();
    if s.presets.iter().any(|x| x.name == p.name && x.id != p.id) {
        return Err(format!("已经有叫「{}」的预设了。", p.name));
    }
    if p.id.is_empty() {
        p.id = crate::common::new_uid()?;
    }
    match s.presets.iter().position(|x| x.id == p.id) {
        Some(i) => s.presets[i] = p,
        None => s.presets.push(p),
    }
    put(c, PRESETS_KEY, &s.presets)?;
    load_in(c)
}

/// 删预设：「用在哪」用着它的格子清掉，照没设时的规矩退回（`load_in`）；切换过的对话跟回默认预设
pub fn delete_preset(c: &Connection, id: &str) -> Result<Setup, String> {
    let mut s = load_in(c)?;
    if s.presets.len() <= 1 {
        return Err("至少留一个预设。".into());
    }
    s.presets.retain(|p| p.id != id);
    s.slots.retain(|_, v| v != id);
    let tx = crate::common::Tx::begin(c)?;
    put(c, PRESETS_KEY, &s.presets)?;
    put(c, SLOTS_KEY, &s.slots)?;
    tx.commit()?;
    load_in(c)
}

pub fn set_slot(c: &Connection, slot: Slot, preset: &str) -> Result<Setup, String> {
    let mut s = load_in(c)?;
    if s.preset(preset).is_none() {
        return Err("没有这个预设。".into());
    }
    s.slots.insert(slot, preset.into());
    put(c, SLOTS_KEY, &s.slots)?;
    load_in(c)
}

pub fn set_rate(c: &Connection, cny_per_usd: f64) -> Result<Setup, String> {
    if !(RATE_RANGE.0..=RATE_RANGE.1).contains(&cny_per_usd) {
        return Err("汇率写 1 到 20 之间的数（1 美元 = 多少元）。".into());
    }
    crate::metadata::put_setting(c, RATE_KEY, Some(&format!("{cny_per_usd}")))?;
    load_in(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        crate::db::tests::memory_db()
    }

    #[test]
    fn delegate_slots_default_and_upgrade_without_replacing_choices() {
        let c = db();
        let check = |s: &Setup| {
            assert_eq!(s.slots[&Slot::Worker], DAILY);
            assert_eq!(s.slots[&Slot::Member], "qwen");
            assert_eq!(s.slots[&Slot::Auditor], "neon");
        };
        check(&load_in(&c).unwrap());
        let old = r#"{"chat":"ember","import":"fable","worker":"terra"}"#;
        crate::metadata::put_setting(&c, SLOTS_KEY, Some(old)).unwrap();
        let upgraded = load_in(&c).unwrap();
        check(&upgraded);
        assert_eq!(upgraded.slots[&Slot::Chat], "ember");
        assert_eq!(upgraded.slots[&Slot::Import], "fable");
        set_slot(&c, Slot::Member, "ember").unwrap();
        assert_eq!(load_in(&c).unwrap().slots[&Slot::Member], "ember");

        let mut old_presets = upgraded.presets;
        old_presets.retain(|p| p.id != "neon");
        put(&c, PRESETS_KEY, &old_presets).unwrap();
        let without_neon = load_in(&c).unwrap();
        assert!(without_neon.delegate_pick(Slot::Auditor, |_| true).is_none());
        assert_eq!(without_neon.slots[&Slot::Member], "ember");
    }

    /// 「导图」格（3.4.0 第 6 期）：没设、设了的预设删了、模型没密钥时退回「对话」那一格；设了就用它
    #[test]
    fn map_slot_falls_back_to_the_chat_slot() {
        let c = db();
        let s = load_in(&c).unwrap();
        assert!(!s.slots.contains_key(&Slot::Map), "新装空着");
        set_slot(&c, Slot::Chat, "fable").unwrap();
        let s = load_in(&c).unwrap();
        let (pick, fallback) = s.map_pick(|_| true);
        assert!(fallback);
        assert_eq!(pick.model.api_model, s.pick(Slot::Chat).model.api_model);
        assert_eq!(pick.model.api_model, s.pick_of("fable").model.api_model);

        let s = set_slot(&c, Slot::Map, "qwen").unwrap();
        let (pick, fallback) = s.map_pick(|_| true);
        assert!(!fallback);
        assert_eq!(pick.model.api_model, "qwen4-max");
        // 模型没密钥：退回对话那格
        let (pick, fallback) = s.map_pick(|p| p != pick.model.provider);
        assert!(fallback);
        assert_eq!(pick.model.api_model, s.pick_of("fable").model.api_model);
        // 选的预设删了：这一格清掉，退回
        let mut presets = s.presets.clone();
        presets.retain(|p| p.id != "qwen");
        put(&c, PRESETS_KEY, &presets).unwrap();
        let s = load_in(&c).unwrap();
        assert!(!s.slots.contains_key(&Slot::Map));
        assert!(s.map_pick(|_| true).1);
        assert_eq!(Slot::Map.label(), "导图");
        assert_eq!(serde_json::to_value(Slot::Map).unwrap(), "map");
    }

    /// 「阅读」格（3.4.0 第 8 期）：新装空着，退回「对话」那一格；设了就用它，不碰「导图」那一格
    #[test]
    fn reader_slot_falls_back_to_the_chat_slot() {
        let c = db();
        let s = load_in(&c).unwrap();
        assert!(!s.slots.contains_key(&Slot::Reader), "新装空着");
        let (pick, fallback) = s.reader_pick(|_| true);
        assert!(fallback);
        assert_eq!(pick.model.api_model, s.pick(Slot::Chat).model.api_model);
        let s = set_slot(&c, Slot::Reader, "haiku").unwrap();
        let (pick, fallback) = s.reader_pick(|_| true);
        assert!(!fallback);
        assert_eq!(pick.model.api_model, s.pick_of("haiku").model.api_model);
        assert!(s.reader_pick(|p| p != pick.model.provider).1, "模型没密钥：退回对话那格");
        assert!(s.map_pick(|_| true).1, "「导图」照旧空着");
        assert_eq!(Slot::Reader.label(), "阅读");
        assert_eq!(serde_json::to_value(Slot::Reader).unwrap(), "reader");
    }

    #[test]
    fn first_load_seeds_recommended_and_defaults() {
        let c = db();
        crate::metadata::put_setting(&c, "model.prefs", Some("{}")).unwrap();
        let s = load_in(&c).unwrap();
        assert!(crate::metadata::setting(&c, "model.prefs").unwrap().is_some(), "读的时候不删");
        crate::metadata::put_setting(&c, "model.slots.subagent_haiku", Some("1")).unwrap();
        on_startup(&c);
        assert_eq!(crate::metadata::setting(&c, "model.prefs").unwrap(), None, "启动时删掉了");
        assert_eq!(crate::metadata::setting(&c, "model.slots.subagent_haiku").unwrap(), None);
        // 读第二遍（推荐的已经存下）不写库：只读的连接也读得了
        c.execute_batch("PRAGMA query_only = 1").unwrap();
        assert_eq!(load_in(&c).unwrap().presets.len(), s.presets.len());
        c.execute_batch("PRAGMA query_only = 0").unwrap();
        assert_eq!(s.defs, catalog::recommended());
        assert_eq!(s.presets.len(), recommended_presets().len());
        for p in &s.presets {
            p.check(&s.defs).unwrap_or_else(|e| panic!("{}：{e}", p.name));
        }
        assert_eq!(s.daily().model.api_model, "deepseek-flash");
        assert_eq!(s.daily().effort, Some("max"));
        assert_eq!(s.pick(Slot::Import).model.api_model, "claude-haiku-5-5");
        assert_eq!(s.pick(Slot::Chat).model.api_model, "deepseek-flash");
        // 这一格的接口没密钥：退回给的那个
        assert_eq!(s.pick_ready(Slot::Import, s.pick_of("qwen"), |p| p != Provider::Anthropic).model.api_model, "qwen4-max");
        // 存下了：再读一样
        assert_eq!(load_in(&c).unwrap(), s);
    }

    /// 「导入文献库」默认「快读 · Haiku」；还是旧默认「日常」的启动时改一次，站主改回去不再动
    #[test]
    fn the_import_slot_moves_from_daily_to_haiku_once() {
        let c = db();
        assert_eq!(recommended_slots()[&Slot::Import], HAIKU);
        let mut old = recommended_slots();
        old.insert(Slot::Import, DAILY.into());
        load_in(&c).unwrap();
        put(&c, SLOTS_KEY, &old).unwrap();
        on_startup(&c);
        assert_eq!(load_in(&c).unwrap().slots[&Slot::Import], HAIKU);
        set_slot(&c, Slot::Import, DAILY).unwrap();
        on_startup(&c);
        assert_eq!(load_in(&c).unwrap().slots[&Slot::Import], DAILY, "做过一次，站主改回去不再动");
        // 原来选的不是「日常」的不动
        let c = db();
        let mut mine = recommended_slots();
        mine.insert(Slot::Import, "qwen".into());
        load_in(&c).unwrap();
        put(&c, SLOTS_KEY, &mine).unwrap();
        on_startup(&c);
        assert_eq!(load_in(&c).unwrap().slots[&Slot::Import], "qwen");
    }

    #[test]
    fn editing_models_and_presets() {
        let c = db();
        load_in(&c).unwrap();
        // 新模型、用它的新预设
        let mine = ModelDef { provider: Provider::Openai, api_model: "custom-v1".into(), label: "自定模型".into(), ..catalog::recommended().remove(0) };
        let s = save_def(&c, mine.clone(), None).unwrap();
        assert!(s.defs.iter().any(|d| d.id() == "openai/custom-v1"));
        assert!(save_def(&c, mine.clone(), None).unwrap_err().contains("已经有"));
        let s = save_preset(&c, Preset { id: String::new(), name: "中文第二意见".into(), model: mine.id(), think: true, effort: Some("high".into()), note: String::new() }).unwrap();
        let p = s.presets.iter().find(|p| p.name == "中文第二意见").unwrap().clone();
        assert!(!p.id.is_empty());
        // 有预设在用的模型不能删；改名跟着走
        assert!(delete_def(&c, &mine.id()).unwrap_err().contains("中文第二意见"));
        let renamed = ModelDef { api_model: "custom-v2".into(), efforts: vec!["low".into(), "max".into()], default_effort: Some("max".into()), ..mine.clone() };
        let s = save_def(&c, renamed, Some(&mine.id())).unwrap();
        let p2 = s.preset(&p.id).unwrap();
        assert_eq!((p2.model.as_str(), p2.effort.as_deref()), ("openai/custom-v2", None), "不认的强度回到默认");
        // 用在哪
        let s = set_slot(&c, Slot::Import, &p.id).unwrap();
        // 只看存下的：按 id 找模型的登记表是全进程一份，并行的测试会换掉它
        assert_eq!(s.preset(&s.slots[&Slot::Import]).unwrap().model, "openai/custom-v2");
        // 用着也删得掉：那一格退回推荐的
        let s = delete_preset(&c, &p.id).unwrap();
        assert!(s.preset(&p.id).is_none());
        assert_eq!(s.slots[&Slot::Import], HAIKU);
        // 关不掉的不能关
        assert!(save_preset(&c, Preset { think: false, ..s.preset(EMBER).unwrap().clone() }).unwrap_err().contains("关不掉"));
    }

    #[test]
    fn the_conversation_preset_then_the_default_then_daily() {
        let c = db();
        let s = load_in(&c).unwrap();
        let known = known_ids(&c);
        // 对话换过的 → 默认预设 → 「日常」
        assert_eq!(choose(&known, None, Some("neon")), "neon");
        assert_eq!(choose(&known, Some("terra"), Some("neon")), "terra");
        assert_eq!(choose(&known, Some(""), Some("")), DAILY);
        assert_eq!(choose(&known, Some("删掉了的"), Some("neon")), "neon", "对话换的预设删掉了：跟回默认预设");
        assert_eq!(choose(&known, None, Some("anthropic/claude-opus-5-5")), DAILY, "以前写的模型名不认，用「日常」");
        assert_eq!(s.pick_of(&choose(&known, None, Some("neon"))).model.api_model, "gemini-4-neon");
        // 「日常」删掉了（升级前删的）：退到第一个认得的
        assert_eq!(choose(&["ember".into(), "terra".into()], Some("x"), Some("")), "ember");
        assert_eq!(choose(&[], None, None), DAILY);
        assert_eq!(label_in(&c, "neon"), "英文研究 · Neon");
        // 汇率：出界的存不进（存得进的会换掉全局的汇率，别的测试在算人民币的钱，这里不存）
        assert!(set_rate(&c, 0.0).is_err() && set_rate(&c, 25.0).is_err());
    }

    /// 旧排版页的「发送全文」设置只会留在升级上来的库里：启动时删掉
    #[test]
    fn retired_send_mode_is_removed_at_startup() {
        let c = db();
        crate::metadata::put_setting(&c, "agent.send_mode", Some("full")).unwrap();
        on_startup(&c);
        assert_eq!(get(&c, "agent.send_mode"), None);
    }

    /// 第 15 期以前存的设置里有「编码」格，第 16 期以前有事实调查的两格，3.0.0 以前有「概念研究」「联网搜索」和子代理的四格：读得进来、不报错，别的格子照读，这几格的值不再用
    #[test]
    fn retired_slots_are_read_and_ignored() {
        let c = db();
        load_in(&c).unwrap();
        let json = r#"{"chat":"qwen","coding":"terra","subagent":"haiku","find":"ember","web":"ember","import":"ember","research_work":"daily","concept":"fable","format":"daily","review":"terra","worker":"daily"}"#;
        crate::metadata::put_setting(&c, SLOTS_KEY, Some(json)).unwrap();
        let s = load_in(&c).unwrap();
        assert_eq!(s.slots.len(), Slot::ALL.len() - 2, "「导图」「阅读」不推荐，空着");
        assert_eq!(s.of(Slot::Import).unwrap().id, "ember", "别的格子照读");
        // 再存一格：旧的几格不再写回去
        let s = set_slot(&c, Slot::Import, "ember").unwrap();
        assert_eq!(s.of(Slot::Import).unwrap().id, "ember");
        let saved = crate::metadata::setting(&c, SLOTS_KEY).unwrap().unwrap();
        for old in ["\"coding\"", "research_", "\"concept\"", "\"web\"", "\"format\"", "\"subagent\"", "\"find\"", "\"review\"", "\"worker\""] {
            assert!(!saved.contains(old), "{saved}");
        }
        assert_eq!(s.of(Slot::Chat).unwrap().id, "qwen");
        assert!(serde_json::from_value::<Slot>(serde_json::json!("format")).is_err(), "排版旧槽：认不得");
        assert!(serde_json::from_value::<Slot>(serde_json::json!("research_work")).is_err(), "事实调查的格子：认不得");
        assert!(serde_json::from_value::<Slot>(serde_json::json!("concept")).is_err(), "概念研究的格子：认不得");
        assert!(serde_json::from_value::<Slot>(serde_json::json!("web")).is_err(), "联网搜索的格子：认不得");
        for k in ["subagent", "find", "review", "worker"] {
            assert!(serde_json::from_value::<Slot>(serde_json::json!(k)).is_err(), "子代理的格子：认不得");
        }
    }

    /// 旧数据里有删掉的接口名：那一条模型和用它的预设跳过，别的照读，不报错
    #[test]
    fn saved_models_with_removed_providers_are_skipped() {
        let c = db();
        let defs = catalog::recommended();
        let mut raw = serde_json::to_value(&defs).unwrap();
        raw.as_array_mut().unwrap().push(serde_json::json!({
            "provider": "vertex",
            "apiModel": "gemini-4-carbon",
            "label": "Gemini 4 Carbon",
            "context": 1_048_576,
            "maxOutput": 65_536,
            "thinking": "always",
            "efforts": ["low", "medium", "high"],
            "defaultEffort": "high",
            "vision": true,
            "currency": "usd",
            "input": 4.0,
            "output": 20.0,
            "cacheRead": 0.2
        }));
        crate::metadata::put_setting(&c, DEFS_KEY, Some(&raw.to_string())).unwrap();
        let mut presets = recommended_presets();
        presets.push(Preset { id: "old-model".into(), name: "旧模型".into(), model: "vertex/gemini-4-carbon".into(), think: true, effort: None, note: String::new() });
        put(&c, PRESETS_KEY, &presets).unwrap();
        let s = load_in(&c).unwrap();
        assert_eq!(s.defs, defs);
        assert!(s.presets.iter().all(|p| p.id != "old-model" && p.model != "vertex/gemini-4-carbon"));
        assert_eq!(s.presets.len(), recommended_presets().len());
        assert!(s.preset(DAILY).is_some());
        assert!(!known_ids(&c).contains(&"old-model".to_string()));
        assert_eq!(label_in(&c, "old-model"), "old-model");
    }

    #[test]
    fn startup_moves_only_matching_models_once_and_preserves_custom_prices() {
        use serde_json::json;
        for existing in [false, true] {
            let c = db();
            let mut defs = catalog::recommended();
            let mut qwen = defs.remove(defs.iter().position(|d| d.id() == "aliyun/qwen4-max").unwrap());
            if existing {
                qwen.input = 123.0;
                defs.push(qwen.clone());
            }
            let mut raw = json!(defs);
            let mut presets = recommended_presets();
            presets.retain(|p| p.id != "qwen");
            for (id, provider, name) in [
                ("mine", "openrouter", "qwen/qwen4-max"), ("short", "openrouter", "qwen4-max"),
                ("other", "openrouter", "other/qwen4-max"), ("step", "stepfun", "qwen4-max"), ("kimi", "kimi", "old"),
            ] {
                let mut d = json!(qwen);
                d["provider"] = json!(provider);
                d["apiModel"] = json!(name);
                raw.as_array_mut().unwrap().push(d);
                presets.push(preset(id, id, &format!("{provider}/{name}"), "medium", "保留"));
                put(&c, &format!("model.key_saved.{provider}"), &true).unwrap();
            }
            put(&c, "model.key_saved.aliyun", &true).unwrap();
            put(&c, DEFS_KEY, &raw).unwrap();
            put(&c, PRESETS_KEY, &presets).unwrap();
            put(&c, SLOTS_KEY, &json!({"chat":"mine","reader":"short","map":"other","import":"step","subagent_worker":"kimi"})).unwrap();
            assert_eq!(load_in(&c).unwrap().defs, defs);
            assert!(!known_ids(&c).contains(&"mine".to_string()));
            on_startup(&c);
            let saved: Vec<ModelDef> = serde_json::from_str(&get(&c, DEFS_KEY).unwrap()).unwrap();
            assert_eq!(saved.iter().filter(|d| d.id() == qwen.id()).collect::<Vec<_>>(), [&qwen]);
            let s = load_in(&c).unwrap();
            for (slot, id) in [(Slot::Chat, "mine"), (Slot::Reader, "short")] {
                let p = s.of(slot).unwrap();
                assert_eq!((p.id.as_str(), p.model.as_str(), p.note.as_str(), &p.effort), (id, "aliyun/qwen4-max", "保留", &None));
            }
            assert_eq!(s.slots[&Slot::Import], HAIKU);
            assert_eq!(s.slots[&Slot::Worker], DAILY);
            assert!(!s.slots.contains_key(&Slot::Map));
            assert_eq!(choose(&known_ids(&c), Some("step"), chat_slot(&c).as_deref()), "mine");
            for id in ["other", "step", "kimi"] {
                assert!(!get(&c, PRESETS_KEY).unwrap().contains(&format!(r#""{id}""#)));
            }
            for key in RETIRED {
                assert_eq!(get(&c, key), None);
            }
            assert_eq!(get(&c, "model.key_saved.aliyun").as_deref(), Some("true"));
            put(&c, DEFS_KEY, &raw).unwrap();
            on_startup(&c);
            assert_eq!(get(&c, DEFS_KEY).unwrap(), raw.to_string(), "已迁移的不再改");
        }
    }

    #[test]
    fn saved_models_move_to_the_new_generation_once() {
        let old = |id: &str, api: &str| ModelDef { api_model: api.into(), label: api.into(), input: 9.0, ..catalog::recommended().into_iter().find(|d| d.id() == id).unwrap() };
        for hydrogen in [false, true] {
            let c = db();
            let mut defs = vec![old("meta/muse-ember-1.1", "muse-ember-1.0"), ModelDef { vision: false, input: 1.0, ..catalog::recommended().into_iter().find(|d| d.id() == "deepseek/deepseek-flash").unwrap() }];
            let mut presets = vec![preset(DAILY, "日常", "deepseek/deepseek-flash", "max", "我的"), preset(EMBER, "轻快 · Ember", "meta/muse-ember-1.0", "low", "价格是 Hydrogen 的两倍。"),
                preset("neon", "英文研究 · Neon", "deepseek/deepseek-flash", "high", "Qwen 的英文平替，也是这里第二强的（AA 62）、幻觉率低（14%）。价格是 Hydrogen 的两倍。")];
            if hydrogen {
                defs.push(old("google/gemini-helium", "gemini-4-hydrogen"));
                presets.push(preset("hydrogen", "长文献比对 · Hydrogen", "google/gemini-4-hydrogen", "high", "我写的"));
            }
            put(&c, DEFS_KEY, &defs).unwrap();
            put(&c, PRESETS_KEY, &presets).unwrap();
            put(&c, SLOTS_KEY, &serde_json::json!({ "chat": "ember", "import": "daily", "map": if hydrogen { "hydrogen" } else { "daily" } })).unwrap();
            on_startup(&c);
            let s = load_in(&c).unwrap();
            let ids: Vec<String> = s.defs.iter().map(ModelDef::id).collect();
            assert_eq!(ids, ["meta/muse-ember-1.1", "deepseek/deepseek-flash", "google/gemini-helium"]);
            assert_eq!((s.defs[0].input, s.defs[0].above.is_none(), s.defs[1].vision, s.defs[1].input), (0.07, true, true, 1.0), "自己填的价不动");
            let ember = s.of(Slot::Chat).unwrap();
            assert_eq!((ember.id.as_str(), ember.model.as_str(), ember.effort.as_deref(), ember.note.as_str()), (EMBER, "meta/muse-ember-1.1", Some("low"), "价格是 Hydrogen 的两倍。"), "自己写的说明不动");
            assert!(s.presets.iter().any(|p| p.id == "neon" && p.note.ends_with("价格是 Helium 的两倍。")));
            let helium: Vec<&Preset> = s.presets.iter().filter(|p| p.model == "google/gemini-helium").collect();
            assert_eq!(helium.len(), 1);
            assert_eq!((helium[0].id.as_str(), helium[0].name.as_str()), (if hydrogen { "hydrogen" } else { HELIUM }, "长文献比对 · Helium"));
            assert_eq!(helium[0].note == "我写的", hydrogen);
            assert_eq!(s.of(Slot::Map).unwrap().id, if hydrogen { "hydrogen" } else { DAILY });
            // 只做一次：删了 Helium 不再加回来
            delete_preset(&c, &helium[0].id).unwrap();
            delete_def(&c, "google/gemini-helium").unwrap();
            on_startup(&c);
            assert!(!load_in(&c).unwrap().defs.iter().any(|d| d.id() == "google/gemini-helium"));
        }
        // 新装的直接是推荐的
        let c = db();
        on_startup(&c);
        assert_eq!(load_in(&c).unwrap().defs, catalog::recommended());
    }

    #[test]
    fn deleting_a_preset_in_use_falls_its_slots_back() {
        let c = db();
        load_in(&c).unwrap();
        assert_eq!(load_in(&c).unwrap().slots[&Slot::Chat], DAILY);
        set_slot(&c, Slot::Chat, "fable").unwrap();
        set_slot(&c, Slot::Map, "fable").unwrap();
        set_slot(&c, Slot::Member, "fable").unwrap();
        let s = delete_preset(&c, "fable").unwrap();
        assert_eq!(s.slots[&Slot::Chat], DAILY, "对话格退回日常");
        assert!(!s.slots.contains_key(&Slot::Map), "导图格清掉，运行时跟对话");
        assert_eq!(s.slots[&Slot::Member], "qwen", "子代理格照没设时退回推荐的");
        // 「日常」也删了：对话格退回第一个
        let s = delete_preset(&c, DAILY).unwrap();
        assert_eq!(s.slots[&Slot::Chat], s.presets[0].id);
        assert!(delete_preset(&c, "ember").is_ok());
    }
}
