//! 预设（1.3.4，`decisions/0051`）：别处不直接选模型，只选预设。
//!
//! - 一个预设 = 名字 + 一个模型（`catalog` 里站主填的）+ 想不想、想多深 + 一句说明（这个预设适合干什么）。
//! - 「用在哪」（`Slot`）：子代理（查和搜、读、工、审）、联网搜索、导入文献库、概念研究、Word 排版，各选一个预设。
//! - 和站主说话的（2.0.0 第 15 期，站主 12-05 定）：每个角色都有预设（没设的是「日常 · Flash Max」）；输入框下面换的只是这段对话
//!   主角色的（`conversations.preset`，空的跟着角色）。`@` 点名答一句的、`ask_role` 请来的用各自角色的。以前的「对话」「编码」两格
//!   拿掉了，第 16 期拿掉了事实调查的两格，旧设置里这几格的值读的时候跳过（`slots_of`）；原来靠它们的别处用这段对话主角色实际用的预设，没有对话的用「日常」。
//! - 存在设置里：`model.defs`（模型）、`model.presets`、`model.slots`、`model.cny_per_usd`（人民币汇率）。
//!   第一次读（升级上来、新装）时填好推荐的模型、预设和默认（都用「日常 · Flash Max」，子代理和联网搜索用「轻快 · Ember」，
//!   站主 2026-12-01 定的）。以前的「默认模型」「每个模型的思考」「刷新拿到的模型」不再读（`0041` 的做法拿掉了）。
//! - 某一格的预设所在的接口没填密钥：子代理退回主角色这一回用的预设，没有对话的（导入文献库）退回「日常」；
//!   主角色自己的没填就照实报错，让站主去「API 接口」填。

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

/// 一回用到的几个模型：主对话、读的子代理、查和搜的子代理、「工」、「审」
#[derive(Clone, Copy, Debug)]
pub struct Picks {
    pub main: Pick,
    pub sub: Pick,
    /// 「查」「搜」（2.0.0 第 13 期）
    pub find: Pick,
    pub worker: Pick,
    pub review: Pick,
}

/// 用在哪
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    /// 「读」子代理：派去读整章、读很长的东西、写要深想的分析（强一档）。
    /// 2.0.0 第 13 期以前叫「子代理」；存的键照旧是 `subagent`，旧设置照读
    Subagent,
    /// 「查」「搜」子代理（2.0.0 第 13 期）：派去查知识库和文献库、上网搜，默认最便宜的那一档
    Find,
    /// 联网搜索：主角色的模型所在的接口自带搜索就用它（挑那个接口上最便宜的预设来搜）；没有的（DeepSeek）用这个预设的搜索
    Web,
    /// 导入文献库时读 PDF 第一页、认题名作者年份
    Import,
    /// 概念研究：读整章、做概念卡和论证卡
    Concept,
    /// Word 排版：从学校规范里提要求、出排版计划
    Format,
    /// 「审」子代理：对着这一回的改动或草稿挑毛病，默认另一家
    Review,
    /// 「工」子代理：编码时分头改划给它的文件
    Worker,
}

impl Slot {
    pub const ALL: [Slot; 8] = [Slot::Find, Slot::Subagent, Slot::Worker, Slot::Review, Slot::Web, Slot::Import, Slot::Concept, Slot::Format];

    pub fn label(self) -> &'static str {
        match self {
            Slot::Subagent => "读",
            Slot::Find => "查和搜",
            Slot::Web => "联网搜索",
            Slot::Import => "导入文献库",
            Slot::Concept => "概念研究",
            Slot::Format => "Word 排版",
            Slot::Review => "审",
            Slot::Worker => "工",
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

fn preset(id: &str, name: &str, model: &str, effort: &str, note: &str) -> Preset {
    Preset { id: id.into(), name: name.into(), model: model.into(), think: true, effort: Some(effort.into()), note: note.into() }
}

/// 推荐的预设（说明照站主 2026-12-01 写的，和联网查到的数对过，`decisions/0051`）
pub fn recommended_presets() -> Vec<Preset> {
    vec![
        preset(DAILY, "日常 · Flash Max", "deepseek/deepseek-flash", "max", "常驻模型，性价比极高。Pith 的功能先用它测：它答得好，这个功能就算好用。闭卷问事实容易编，要让它查。"),
        preset(EMBER, "轻快 · Ember", "meta/muse-ember-1.0", "low", "极低成本：快速问答、子代理、联网搜索。偏英文；不会的常说不知道（幻觉低是因为常拒答），知识面窄。"),
        preset("terra", "英文 · Terra", "openai/gpt-6.1-terra", "medium", "性价比高的常用模型，偏英文。长于看图、表格表单和自然的写作。"),
        preset("qwen", "研究主力 · Qwen4-Max", "aliyun/qwen4-max", "high", "研究主力，中文强、编程弱：长周期文档审计、可溯源的引文整理、财法和学术；对同一批文献反复追问时缓存读便宜九成五。"),
        preset("step", "长文阅读 · Step-5", "stepfun/step-5", "medium", "便宜的长文阅读。知识准确率比 Qwen4-Max 高，但不会时更爱猜（AA 幻觉率 36%，Qwen 28%）；一次最多写 64K。"),
        preset("hydrogen", "长文献比对 · Hydrogen", "google/gemini-4-hydrogen", "high", "1M 窗口没有长文本加价，表格、扫描件、密集图表和视频很强，幻觉率最低（AA 8.5%）。专吃超长的跨文献比对；短问答别用，话多、烧思考。"),
        preset("neon", "英文研究 · Neon", "google/gemini-4-neon", "high", "Qwen 的英文平替，也是这里第二强的（AA 62）、幻觉率低（14%）。价格是 Hydrogen 的两倍。"),
        preset("fable", "深查 · Fable", "anthropic/claude-fable-5-2", "high", "最强，知识准确率最高。贵：一次带缓存的提问约 $0.6，难题、要深查一次时用。"),
        preset("haiku", "快读 · Haiku", "anthropic/claude-haiku-5-5", "high", "Flash 级里最聪明、最快（AA 36.5，每秒约 246 token），长文读得好：子代理读章节、快问。提示超过 10 万 token 整条按五倍价。"),
        preset("kimi", "长书 · Kimi", "kimi/kimi-k3.1-pro", "high", "长文阅读最强（AA 长文推理 86.3），猜得比 GPT-6.2 Sol 少。慢、输出贵：整本书的概念研究、中文材料。"),
    ]
}

pub const TERRA: &str = "terra";
pub const HAIKU: &str = "haiku";
/// 「导入文献库」那一格从旧默认「日常」改成「快读 · Haiku」做过了（一次；站主以后改回去不再动）
const IMPORT_HAIKU_KEY: &str = "model.slots.import_haiku";
/// 「读」那一格从旧默认「轻快 · Ember」改成「快读 · Haiku」做过了（同上）
const SUBAGENT_HAIKU_KEY: &str = "model.slots.subagent_haiku";

/// 默认：都用「日常 · Flash Max」，「查和搜」和联网搜索用「轻快 · Ember」（站主 2026-12-01 定）；「审」用另一家的「英文 · Terra」（站主 2026-12-03 定）
pub fn recommended_slots() -> BTreeMap<Slot, String> {
    Slot::ALL
        .into_iter()
        .map(|s| {
            let id = match s {
                Slot::Find | Slot::Web => EMBER,
                // 读整章、写分析比查资料强一档（站主 12-06 定）
                Slot::Subagent => HAIKU,
                Slot::Review => TERRA,
                // 读 PDF 第一页认题录：「快读 · Haiku」（站主 12-06 定，`decisions/0070`）
                Slot::Import => HAIKU,
                _ => DAILY,
            };
            (s, id.to_string())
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

/// 1.3.4 起不再读的旧设置（默认模型、每个模型的思考、刷新拿到的模型）：启动时（和整库恢复以后）删掉（2.0.0 第 9 期）
const RETIRED: [&str; 3] = ["model.prefs", "model.thinking", "model.discovered"];

/// 启动时删掉旧设置（一次；以前每次读预设都删一遍，连接只读时整个读取跟着失败）。尽力而为
pub fn on_startup(c: &Connection) {
    for k in RETIRED {
        if let Err(e) = crate::metadata::put_setting(c, k, None) {
            eprintln!("删不掉旧设置 {k}：{e}");
        }
    }
    if let Err(e) = to_haiku_once(c, IMPORT_HAIKU_KEY, "import", DAILY) {
        eprintln!("「导入文献库」改不成快读：{e}");
    }
    if let Err(e) = to_haiku_once(c, SUBAGENT_HAIKU_KEY, "subagent", EMBER) {
        eprintln!("「读」改不成快读：{e}");
    }
}

/// 一格还是旧默认（`from`）的，改成「快读 · Haiku」一次（「导入文献库」：第 17 期；「读」：第 18 期；站主 12-06 定）。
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

/// 存着的「用在哪」：认得的格子照读；2.0.0 第 15 期拿掉的「对话」「编码」两格（`chat`、`coding`）和别的不认得的键跳过，不报错
fn slots_of(json: &str) -> BTreeMap<Slot, String> {
    let raw: BTreeMap<String, String> = serde_json::from_str(json).unwrap_or_default();
    raw.into_iter().filter_map(|(k, v)| serde_json::from_value::<Slot>(serde_json::Value::String(k)).ok().map(|s| (s, v))).collect()
}

/// 主角色用哪个预设（2.0.0 第 15 期，站主 12-05 定）：这段对话换过的 → 角色的 → 「日常」；空的、删掉了的（`known` 里没有）跳过。
/// 「日常」也删了（升级前删的）：用 `known` 的第一个（一个都没有才是「日常」的 id，`pick_of` 再退回推荐的那一份）
pub fn choose(known: &[String], conv: Option<&str>, role: Option<&str>) -> String {
    let has = |id: &str| known.iter().any(|k| k == id);
    [conv, role]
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
        Some(v) => serde_json::from_str::<Vec<Preset>>(&v).unwrap_or_default().into_iter().map(|p| p.id).collect(),
        None => recommended_presets().into_iter().map(|p| p.id).collect(),
    }
}

/// 预设的名字（只读设置；认不得的原样）
pub fn label_in(c: &Connection, id: &str) -> String {
    let all: Vec<Preset> = get(c, PRESETS_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_else(recommended_presets);
    all.into_iter().find(|p| p.id == id).map(|p| p.name).unwrap_or_else(|| id.to_string())
}

/// 读这一套（第一次读时填好推荐的、存下），顺手登记模型
pub fn load_in(c: &Connection) -> Result<Setup, String> {
    let defs: Vec<ModelDef> = match get(c, DEFS_KEY) {
        Some(v) => serde_json::from_str(&v).map_err(|e| format!("设置里的模型清单读不了：{e}"))?,
        None => {
            let tx = crate::common::Tx::begin(c)?;
            put(c, DEFS_KEY, &catalog::recommended())?;
            put(c, PRESETS_KEY, &recommended_presets())?;
            put(c, SLOTS_KEY, &recommended_slots())?;
            tx.commit()?;
            catalog::recommended()
        }
    };
    let presets: Vec<Preset> = get(c, PRESETS_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    let mut slots = get(c, SLOTS_KEY).map(|v| slots_of(&v)).unwrap_or_default();
    // 没选的（升级上来新加的格）、选的预设删掉了的：推荐的那个还在就用它，不然用「日常」，再没有用第一个
    let fallback = Some(DAILY.to_string()).filter(|id| presets.iter().any(|p| &p.id == id)).or_else(|| presets.first().map(|p| p.id.clone()));
    let recommended = recommended_slots();
    for s in Slot::ALL {
        if !slots.get(&s).is_some_and(|id| presets.iter().any(|p| &p.id == id)) {
            let pick = recommended.get(&s).filter(|id| !slots.contains_key(&s) && presets.iter().any(|p| &p.id == *id)).or(fallback.as_ref());
            if let Some(f) = pick {
                slots.insert(s, f.clone());
            }
        }
    }
    let cny_per_usd = get(c, RATE_KEY).and_then(|v| v.parse::<f64>().ok()).filter(|r| (1.0..=20.0).contains(r)).unwrap_or(CNY_PER_USD);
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

    /// 「日常 · Flash Max」（没有对话的、主角色的预设认不得的都用它）；站主删了它就用推荐的那一份
    pub fn daily(&self) -> Pick {
        self.preset(DAILY).and_then(Preset::pick).unwrap_or_else(|| recommended_presets()[0].pick().expect("推荐的预设能找到模型"))
    }

    /// 主角色这一回用的预设 id：对话换过的 → 角色的 → 「日常」（`choose`）
    pub fn main_preset(&self, conv: Option<&str>, role: Option<&str>) -> String {
        choose(&self.presets.iter().map(|p| p.id.clone()).collect::<Vec<_>>(), conv, role)
    }

    /// 这一格的预设，接口没填密钥就退回 `fallback`（子代理退回主角色这一回用的，导入文献库这类没有对话的退回「日常」）
    pub fn pick_ready(&self, slot: Slot, fallback: Pick, ready: impl Fn(Provider) -> bool) -> Pick {
        let p = self.pick(slot);
        if ready(p.model.provider) { p } else { fallback }
    }

    /// 一回用到的几个模型（2.0.0 第 7 期；第 15 期去掉项目和「编码」）：`preset` 是主角色这一回用的预设（`main_preset`，空的用「日常」）；
    /// 「读」「查和搜」「工」「审」那一格没填密钥都退回主模型
    pub fn picks(&self, preset: Option<&str>, ready: impl Fn(Provider) -> bool) -> Picks {
        let main = preset.map(|id| self.pick_of(id)).unwrap_or_else(|| self.daily());
        let sub = self.pick_ready(Slot::Subagent, main, &ready);
        let find = self.pick_ready(Slot::Find, main, &ready);
        let worker = self.pick_ready(Slot::Worker, main, &ready);
        let review = self.pick_ready(Slot::Review, main, &ready);
        Picks { main, sub, find, worker, review }
    }

    /// 某个接口上能用的预设，最便宜的在前（按输入 + 输出单价）：自带搜索挑它
    pub fn cheapest_on(&self, p: Provider) -> Option<Pick> {
        let mut on: Vec<Pick> = self.presets.iter().filter_map(Preset::pick).filter(|x| x.model.provider == p).collect();
        on.sort_by(|a, b| (a.model.price.base.input + a.model.price.base.output).total_cmp(&(b.model.price.base.input + b.model.price.base.output)));
        on.into_iter().next().map(|x| Pick { effort: x.model.efforts.iter().find(|e| **e != "none").copied().filter(|_| x.effort.is_some()), ..x })
    }

    /// 联网搜索用谁：`chat` 这个接口上最便宜的预设、「联网搜索」那一格的预设、别的能用的接口上最便宜的预设
    pub fn searchers(&self, chat: Provider, ready: impl Fn(Provider) -> bool) -> crate::web::Searchers {
        let slot = self.pick(Slot::Web);
        crate::web::Searchers {
            chat: Some(chat),
            own: self.cheapest_on(chat),
            slot: ready(slot.model.provider).then_some(slot),
            others: Provider::ALL.into_iter().filter(|p| *p != chat && crate::web::has_native(*p) && ready(*p)).filter_map(|p| self.cheapest_on(p)).collect(),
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
        if p.effort.as_deref().is_some_and(|e| !def.efforts.iter().any(|x| x == e)) {
            p.effort = None;
        }
        if def.thinking == catalog::Thinking::Always {
            p.think = true;
        }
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

/// 删预设：有地方在用（用在哪、角色）就不删；换过它的对话跟回角色的
pub fn delete_preset(c: &Connection, id: &str) -> Result<Setup, String> {
    let mut s = load_in(c)?;
    let used: Vec<&str> = s.slots.iter().filter(|(_, v)| v.as_str() == id).map(|(k, _)| k.label()).collect();
    if !used.is_empty() {
        return Err(format!("「{}」在用这个预设，先在「用在哪」换成别的。", used.join("」「")));
    }
    // 角色在用的（2.0.0 第 15 期起每个角色都有预设，没设的是「日常」）
    let roles: Vec<String> = crate::chat::store::roles_list(c)?.into_iter().filter(|r| r.model == id).map(|r| r.name).collect();
    if !roles.is_empty() {
        return Err(format!("角色「{}」在用这个预设，先在角色里换成别的。", roles.join("」「")));
    }
    if s.presets.len() <= 1 {
        return Err("至少留一个预设。".into());
    }
    s.presets.retain(|p| p.id != id);
    put(c, PRESETS_KEY, &s.presets)?;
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
    if !(1.0..=20.0).contains(&cny_per_usd) {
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
    fn first_load_seeds_recommended_and_defaults() {
        let c = db();
        crate::metadata::put_setting(&c, "model.prefs", Some("{}")).unwrap();
        let s = load_in(&c).unwrap();
        assert!(crate::metadata::setting(&c, "model.prefs").unwrap().is_some(), "读的时候不删");
        on_startup(&c);
        assert_eq!(crate::metadata::setting(&c, "model.prefs").unwrap(), None, "启动时删掉了");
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
        assert_eq!(s.pick(Slot::Subagent).model.api_model, "claude-haiku-5-5");
        assert_eq!(s.pick(Slot::Format).model.api_model, "deepseek-flash");
        // 子代理的接口没密钥：退回给的那个（主角色这一回用的）
        assert_eq!(s.pick_ready(Slot::Subagent, s.pick_of("qwen"), |p| p != Provider::Anthropic).model.api_model, "qwen4-max");
        // 存下了：再读一样
        assert_eq!(load_in(&c).unwrap(), s);
    }

    /// 「导入文献库」默认「快读 · Haiku」；还是旧默认「日常」的启动时改一次，站主改回去不再动（`decisions/0070`）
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

    /// 「读」比「查和搜」强一档：新装默认「快读 · Haiku」；还是旧默认「轻快 · Ember」的启动时改一次，站主改回去不再动
    #[test]
    fn the_read_slot_moves_from_ember_to_haiku_once() {
        let c = db();
        let s = load_in(&c).unwrap();
        assert_eq!((s.slots[&Slot::Subagent].as_str(), s.slots[&Slot::Find].as_str(), s.slots[&Slot::Web].as_str()), (HAIKU, EMBER, EMBER));
        assert_ne!(s.pick(Slot::Subagent).model.api_model, s.pick(Slot::Find).model.api_model);
        let mut old = recommended_slots();
        old.insert(Slot::Subagent, EMBER.into());
        put(&c, SLOTS_KEY, &old).unwrap();
        on_startup(&c);
        let s = load_in(&c).unwrap();
        assert_eq!((s.slots[&Slot::Subagent].as_str(), s.slots[&Slot::Find].as_str()), (HAIKU, EMBER), "只动「读」那一格");
        set_slot(&c, Slot::Subagent, EMBER).unwrap();
        on_startup(&c);
        assert_eq!(load_in(&c).unwrap().slots[&Slot::Subagent], EMBER, "做过一次，站主改回去不再动");
        // 原来选的不是 Ember 的不动
        let c = db();
        let mut mine = recommended_slots();
        mine.insert(Slot::Subagent, "qwen".into());
        load_in(&c).unwrap();
        put(&c, SLOTS_KEY, &mine).unwrap();
        on_startup(&c);
        assert_eq!(load_in(&c).unwrap().slots[&Slot::Subagent], "qwen");
    }

    #[test]
    fn the_find_slot_defaults_to_the_cheapest_and_old_subagent_keys_still_read() {
        let c = db();
        let s = load_in(&c).unwrap();
        assert_eq!(s.pick(Slot::Find).model.api_model, "muse-ember-1.0", "「查和搜」默认最便宜的那一档");
        assert_eq!((Slot::Subagent.label(), Slot::Find.label()), ("读", "查和搜"));
        // 第 13 期以前存的：只有 subagent（站主换成了 haiku），没有 find
        let mut old = recommended_slots();
        old.remove(&Slot::Find);
        old.insert(Slot::Subagent, "haiku".into());
        let json = serde_json::to_string(&old).unwrap();
        assert!(json.contains("\"subagent\":\"haiku\"") && !json.contains("\"find\""));
        crate::metadata::put_setting(&c, SLOTS_KEY, Some(&json)).unwrap();
        let s = load_in(&c).unwrap();
        assert_eq!(s.pick(Slot::Subagent).model.api_model, "claude-haiku-5-5", "旧键照读");
        assert_eq!(s.pick(Slot::Find).model.api_model, "muse-ember-1.0", "新格子补推荐的");
        let p = s.picks(None, |_| true);
        assert_eq!((p.sub.model.api_model, p.find.model.api_model), ("claude-haiku-5-5", "muse-ember-1.0"));
    }

    #[test]
    fn editing_models_and_presets() {
        let c = db();
        load_in(&c).unwrap();
        // 新模型、用它的新预设
        let mine = ModelDef { provider: Provider::Openrouter, api_model: "moonshotai/kimi-k3.1-pro".into(), label: "Kimi K3.1 Pro".into(), ..catalog::recommended().remove(0) };
        let s = save_def(&c, mine.clone(), None).unwrap();
        assert!(s.defs.iter().any(|d| d.id() == "openrouter/moonshotai/kimi-k3.1-pro"));
        assert!(save_def(&c, mine.clone(), None).unwrap_err().contains("已经有"));
        let s = save_preset(&c, Preset { id: String::new(), name: "中文第二意见".into(), model: mine.id(), think: true, effort: Some("high".into()), note: String::new() }).unwrap();
        let p = s.presets.iter().find(|p| p.name == "中文第二意见").unwrap().clone();
        assert!(!p.id.is_empty());
        // 有预设在用的模型不能删；改名跟着走
        assert!(delete_def(&c, &mine.id()).unwrap_err().contains("中文第二意见"));
        let renamed = ModelDef { api_model: "moonshotai/kimi-k3.2-pro".into(), efforts: vec!["low".into(), "max".into()], default_effort: Some("max".into()), ..mine.clone() };
        let s = save_def(&c, renamed, Some(&mine.id())).unwrap();
        let p2 = s.preset(&p.id).unwrap();
        assert_eq!((p2.model.as_str(), p2.effort.as_deref()), ("openrouter/moonshotai/kimi-k3.2-pro", None), "不认的强度回到默认");
        // 用在哪
        let s = set_slot(&c, Slot::Concept, &p.id).unwrap();
        assert_eq!(s.pick(Slot::Concept).model.api_model, "moonshotai/kimi-k3.2-pro");
        assert!(delete_preset(&c, &p.id).unwrap_err().contains("概念研究"));
        set_slot(&c, Slot::Concept, DAILY).unwrap();
        let s = delete_preset(&c, &p.id).unwrap();
        assert!(s.preset(&p.id).is_none());
        // 关不掉的不能关
        assert!(save_preset(&c, Preset { think: false, ..s.preset(EMBER).unwrap().clone() }).unwrap_err().contains("关不掉"));
    }

    #[test]
    fn role_presets_and_cheapest_search_model() {
        let c = db();
        let s = load_in(&c).unwrap();
        // 主角色：对话换过的 → 角色的 → 「日常」
        assert_eq!(s.main_preset(None, Some("neon")), "neon");
        assert_eq!(s.main_preset(Some("terra"), Some("neon")), "terra");
        assert_eq!(s.main_preset(Some(""), Some("")), DAILY);
        assert_eq!(s.main_preset(Some("删掉了的"), Some("neon")), "neon", "对话换的预设删掉了：跟回角色的");
        assert_eq!(s.main_preset(None, Some("anthropic/claude-opus-5-5")), DAILY, "以前角色里写的模型名不认，用「日常」");
        assert_eq!(s.pick_of(&s.main_preset(None, Some("neon"))).model.api_model, "gemini-4-neon");
        assert_eq!(s.picks(Some("neon"), |_| true).main.model.api_model, "gemini-4-neon");
        assert_eq!(s.picks(None, |_| true).main.model.api_model, "deepseek-flash", "没有对话的用「日常」");
        // 只读设置的那一份和 Setup 的一样
        assert_eq!(choose(&known_ids(&c), Some("x"), Some("step")), s.main_preset(Some("x"), Some("step")));
        // 「日常」删掉了（升级前删的）：退到第一个认得的
        assert_eq!(choose(&["ember".into(), "terra".into()], Some("x"), Some("")), "ember");
        assert_eq!(choose(&[], None, None), DAILY);
        assert_eq!(label_in(&c, "neon"), "英文研究 · Neon");
        // Gemini 上两个预设：搜索挑便宜的 Hydrogen
        assert_eq!(s.cheapest_on(Provider::Google).unwrap().model.api_model, "gemini-4-hydrogen");
        assert!(s.cheapest_on(Provider::Vertex).is_none());
        // 汇率：出界的存不进（存得进的会换掉全局的汇率，别的测试在算人民币的钱，这里不存）
        assert!(set_rate(&c, 0.0).is_err() && set_rate(&c, 25.0).is_err());
    }

    #[test]
    fn review_and_worker_slots_fall_back_to_the_main_preset() {
        let c = db();
        let s = load_in(&c).unwrap();
        // 工用「日常」，审用另一家的 Terra
        assert_eq!(s.of(Slot::Worker).unwrap().id, DAILY);
        assert_eq!(s.of(Slot::Review).unwrap().id, TERRA);
        assert_ne!(s.pick(Slot::Review).model.provider, s.daily().model.provider);
        // 「审」「工」那一家没填密钥：退回主角色这一回用的
        let only_aliyun = |p: Provider| p == Provider::Aliyun;
        let k = s.picks(Some("qwen"), only_aliyun);
        assert_eq!((k.review.model.api_model, k.worker.model.api_model, k.sub.model.api_model), ("qwen4-max", "qwen4-max", "qwen4-max"));
        let all = s.picks(Some("qwen"), |_| true);
        assert_eq!(all.review.model.api_model, "gpt-6.1-terra");
        assert_eq!(all.worker.model.api_model, "deepseek-flash");
        // 升级上来的（存的设置里没有新的三格）：补上推荐的
        let mut old = recommended_slots();
        old.retain(|k, _| !matches!(k, Slot::Review | Slot::Worker));
        put(&c, SLOTS_KEY, &old).unwrap();
        let s = load_in(&c).unwrap();
        assert_eq!(s.of(Slot::Review).unwrap().id, TERRA);
    }

    /// 第 15 期以前存的设置里有「对话」「编码」两格，第 16 期以前有事实调查的两格：读得进来、不报错，别的格子照读，这几格的值不再用
    #[test]
    fn old_chat_and_coding_slots_are_read_and_ignored() {
        let c = db();
        load_in(&c).unwrap();
        let json = r#"{"chat":"qwen","coding":"terra","subagent":"haiku","find":"ember","web":"ember","import":"step","research_work":"daily","concept":"kimi","format":"daily","review":"terra","worker":"daily"}"#;
        crate::metadata::put_setting(&c, SLOTS_KEY, Some(json)).unwrap();
        let s = load_in(&c).unwrap();
        assert_eq!(s.slots.len(), Slot::ALL.len());
        assert_eq!(s.of(Slot::Subagent).unwrap().id, "haiku", "别的格子照读");
        assert_eq!(s.of(Slot::Import).unwrap().id, "step");
        assert_eq!(s.of(Slot::Concept).unwrap().id, "kimi");
        assert_eq!(s.picks(None, |_| true).main.model.api_model, "deepseek-flash", "「对话」那一格的 qwen 不再用");
        // 再存一格：旧的两格不再写回去
        let s = set_slot(&c, Slot::Format, "step").unwrap();
        assert_eq!(s.of(Slot::Format).unwrap().id, "step");
        let saved = crate::metadata::setting(&c, SLOTS_KEY).unwrap().unwrap();
        assert!(!saved.contains("\"chat\"") && !saved.contains("\"coding\"") && !saved.contains("research_"), "{saved}");
        assert!(serde_json::from_value::<Slot>(serde_json::json!("chat")).is_err(), "界面再传「对话」那一格：认不得");
        assert!(serde_json::from_value::<Slot>(serde_json::json!("research_work")).is_err(), "事实调查的格子：认不得");
    }

    #[test]
    fn a_preset_a_role_uses_cannot_be_deleted() {
        let c = db();
        load_in(&c).unwrap();
        assert!(crate::chat::store::roles_list(&c).unwrap().iter().all(|r| r.model == DAILY), "内置角色默认用「日常」");
        crate::chat::store::role_save(&c, &crate::chat::store::Role { model: "kimi".into(), ..crate::chat::store::role_get(&c, "pith").unwrap() }, "2026-12-05T00:00:00Z").unwrap();
        assert!(delete_preset(&c, "kimi").unwrap_err().contains("Picky"));
        crate::chat::store::role_save(&c, &crate::chat::store::Role { uid: String::new(), name: "快问".into(), mark: String::new(), line: String::new(), prompt: String::new(), model: "step".into(), avatar: String::new(), builtin: false, edited: false }, "2026-12-05T00:00:00Z").unwrap();
        assert!(delete_preset(&c, "step").unwrap_err().contains("快问"));
    }
}
