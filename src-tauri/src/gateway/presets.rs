//! 预设（1.3.4，`decisions/0051`）：别处不直接选模型，只选预设。
//!
//! - 一个预设 = 名字 + 一个模型（`catalog` 里站主填的）+ 想不想、想多深 + 一句说明（这个预设适合干什么）。
//! - 「用在哪」（`Slot`）：对话、子代理、联网搜索、导入文献库、事实调查两步、概念研究、Word 排版，各选一个预设。
//!   角色可以指定自己的预设；输入框下面换的是「对话」那一格。
//! - 存在设置里：`model.defs`（模型）、`model.presets`、`model.slots`、`model.cny_per_usd`（人民币汇率）。
//!   第一次读（升级上来、新装）时填好推荐的模型、预设和默认（对话等都用「日常 · Flash Max」，子代理和联网搜索用「轻快 · Ember」，
//!   站主 2026-12-01 定的）。以前的「默认模型」「每个模型的思考」「刷新拿到的模型」不再读（`0041` 的做法拿掉了）。
//! - 某一格的预设所在的接口没填密钥：子代理、联网搜索退回对话的预设；对话自己的没填就照实报错，让站主去「API 接口」填。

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

/// 用在哪
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Chat,
    Subagent,
    Web,
    Import,
    ResearchPlan,
    ResearchWork,
    Concept,
    Format,
}

impl Slot {
    pub const ALL: [Slot; 8] = [Slot::Chat, Slot::Subagent, Slot::Web, Slot::Import, Slot::ResearchPlan, Slot::ResearchWork, Slot::Concept, Slot::Format];

    pub fn label(self) -> &'static str {
        match self {
            Slot::Chat => "对话",
            Slot::Subagent => "子代理",
            Slot::Web => "联网搜索",
            Slot::Import => "导入文献库",
            Slot::ResearchPlan => "事实调查 · 计划和结论",
            Slot::ResearchWork => "事实调查 · 读网页摘证据",
            Slot::Concept => "概念研究",
            Slot::Format => "Word 排版",
        }
    }

    /// 设置里那一行的说明
    pub fn hint(self) -> &'static str {
        match self {
            Slot::Chat => "首页和对话里回答你的；输入框下面也能换。角色可以另指定",
            Slot::Subagent => "读整章、写长东西时派出去的",
            Slot::Web => "对话的模型所在的接口自带搜索就用它（挑那个接口上最便宜的预设来搜）；没有的（DeepSeek）用这个预设的搜索",
            Slot::Import => "导入文献库时读 PDF 第一页、认题名作者年份",
            Slot::ResearchPlan => "拆子问题、定计划、写结论",
            Slot::ResearchWork => "读取回的网页、摘证据",
            Slot::Concept => "读整章、做概念卡和论证卡",
            Slot::Format => "从学校规范里提要求、出排版计划",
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

/// 默认：都用「日常 · Flash Max」，子代理和联网搜索用「轻快 · Ember」（站主 2026-12-01 定）
pub fn recommended_slots() -> BTreeMap<Slot, String> {
    Slot::ALL.into_iter().map(|s| (s, if matches!(s, Slot::Subagent | Slot::Web) { EMBER } else { DAILY }.to_string())).collect()
}

fn get(c: &Connection, key: &str) -> Option<String> {
    crate::metadata::setting(c, key).ok().flatten()
}

fn put(c: &Connection, key: &str, value: &impl Serialize) -> Result<(), String> {
    let json = serde_json::to_string(value).map_err(|e| e.to_string())?;
    crate::metadata::put_setting(c, key, Some(&json))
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
    let mut slots: BTreeMap<Slot, String> = get(c, SLOTS_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    // 没选的、选的预设删掉了的：用对话那一格的，再没有用第一个
    let fallback = slots.get(&Slot::Chat).filter(|id| presets.iter().any(|p| &p.id == *id)).cloned().or_else(|| presets.first().map(|p| p.id.clone()));
    for s in Slot::ALL {
        if !slots.get(&s).is_some_and(|id| presets.iter().any(|p| &p.id == id))
            && let Some(f) = &fallback
        {
            slots.insert(s, f.clone());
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

    /// 这一格的预设，接口没填密钥就退回对话那一格的（子代理、联网搜索、旧流程用）
    pub fn pick_ready(&self, slot: Slot, ready: impl Fn(Provider) -> bool) -> Pick {
        let p = self.pick(slot);
        if slot == Slot::Chat || ready(p.model.provider) { p } else { self.pick(Slot::Chat) }
    }

    /// 角色指定了预设就用它，不然用「对话」那一格的
    pub fn chat_pick(&self, role_preset: Option<&str>) -> Pick {
        role_preset.and_then(|id| self.preset(id)).and_then(Preset::pick).unwrap_or_else(|| self.pick(Slot::Chat))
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

/// 删预设：有地方在用（用在哪、角色）就不删
pub fn delete_preset(c: &Connection, id: &str) -> Result<Setup, String> {
    let mut s = load_in(c)?;
    let used: Vec<&str> = s.slots.iter().filter(|(_, v)| v.as_str() == id).map(|(k, _)| k.label()).collect();
    if !used.is_empty() {
        return Err(format!("「{}」在用这个预设，先在「用在哪」换成别的。", used.join("」「")));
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
        let s = load_in(&c).unwrap();
        assert_eq!(s.defs, catalog::recommended());
        assert_eq!(s.presets.len(), recommended_presets().len());
        for p in &s.presets {
            p.check(&s.defs).unwrap_or_else(|e| panic!("{}：{e}", p.name));
        }
        assert_eq!(s.pick(Slot::Chat).model.api_model, "deepseek-flash");
        assert_eq!(s.pick(Slot::Chat).effort, Some("max"));
        assert_eq!(s.pick(Slot::Subagent).model.api_model, "muse-ember-1.0");
        assert_eq!(s.pick(Slot::Format).model.api_model, "deepseek-flash");
        // 子代理的接口没密钥：退回对话的
        assert_eq!(s.pick_ready(Slot::Subagent, |p| p != Provider::Meta).model.api_model, "deepseek-flash");
        // 存下了：再读一样
        assert_eq!(load_in(&c).unwrap(), s);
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
        assert_eq!(s.chat_pick(Some("neon")).model.api_model, "gemini-4-neon");
        assert_eq!(s.chat_pick(Some("anthropic/claude-opus-5-5")).model.api_model, "deepseek-flash", "以前角色里写的模型名不认，用对话的");
        // Gemini 上两个预设：搜索挑便宜的 Hydrogen
        assert_eq!(s.cheapest_on(Provider::Google).unwrap().model.api_model, "gemini-4-hydrogen");
        assert!(s.cheapest_on(Provider::Vertex).is_none());
        // 汇率：出界的存不进（存得进的会换掉全局的汇率，别的测试在算人民币的钱，这里不存）
        assert!(set_rate(&c, 0.0).is_err() && set_rate(&c, 25.0).is_err());
    }
}
