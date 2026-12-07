//! 插件和技能的格式（2.0.0 第 5 期，`decisions/0047`「插件格式」、`0055` 第 5 期）。
//!
//! - **自带插件**：`src-tauri/defaults/plugins/<名字>/`，照 Claude Code 的格式：`.claude-plugin/plugin.json`（`name`、`description`、
//!   `version`）加一节 `pith`（中文名 `title`、图标 `icon`、能不能关 `required`、带的工具 `tools`，引擎那几组写 `engine`），
//!   `skills/<名字>/SKILL.md`。编进 App；工具还是 Rust 写的，`harness::tools::TOOLS` 的 `plugin` 对上这里的名字。
//! - **技能**：`SKILL.md` 开头 `---` 里写 `name`、`description`（Pith 多认 `title`、`icon`），下面是正文。系统提示只列名字和一句话
//!   （顺序固定），模型对上了调 `load_skill` 读全文；站主打 `/名字` 在这一回开头先读进来。
//! - **从哪来**：自带插件的（调用名写成 `插件:技能`）→ 站主的（`数据目录/skills/chat/<名字>/SKILL.md`）→ 项目的（`project::skills`）。
//!   同名的后面的盖前面的：项目的赢过站主的（存项目技能时另拦着不许和站主的同名，`project::skills::clash`）。一份最多 64 KB，一处最多 200 个。
//! - **站主的技能按类别分文件夹**（`CLASSES`）：`数据目录/skills/<类别>/<名字>/SKILL.md`，对话读 `chat`、概念研究读 `concept`，
//!   各读各的。以前平铺在 `skills/<名字>/` 的，启动时 `sort_skills` 分进去一次。
//! - **关掉插件**（设置 › Agent 的插件卡）：`required` 以外的能关，存在设置 `agent.plugins.off`（[`off_in`]）。关掉的对模型来说不存在：
//!   工具从每一种工具箱里拿掉（`Toolbox::without_plugins`），技能不进名录、`load_skill` 读不到、`/命令` 不认，「先问」也跟着没有。
//! - **自己决定用**（设置 › 插件，`0047`）：带技能的插件、站主的每个技能各一个开关，默认开。关了（[`MANUAL_KEY`]）技能不进系统提示的
//!   名录（模型不会自己去读），站主 `/命令`、`/名字` 照常读进来；工具不受影响。
//! - **图标**：插件的 `pith.icon` 就是插件名（方案 `pith` 的 `marks/plugins/<名字>`）；技能开头的 `icon` 是通用的十六枚之一（[`SYMBOLS`]）。
//! - **流程图**（`pith.flow`，`0047`「插件库」）：手写的节点，三种：`{"step": "小标题", "skill": "技能"}`（指这个插件某个 SKILL.md 里的
//!   一个小标题；`skill` 不写是第一个技能）、`{"branch": "问的字", "yes": [...], "no": [...]}`（两支，走完在后面汇合；一支以 `back` 结尾
//!   就不汇合）、`{"back": "小标题"}`（回到图里的那一步）。[`flow_problems`] 核：首尾是步骤、回指的步骤在图里、小标题在技能里真有。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Serialize;
use serde_json::Value;

/// 一份 SKILL.md 最长
pub const SKILL_MAX: u64 = 64 * 1024;
/// 一处最多读几个
pub const PER_PLACE: usize = 200;

/// 自带插件：（名字, plugin.json, [(技能名, SKILL.md)]）
type Builtin = (&'static str, &'static str, &'static [(&'static str, &'static str)]);
static BUILTIN: &[Builtin] = &[
    ("basic", include_str!("../defaults/plugins/basic/.claude-plugin/plugin.json"), &[]),
    ("kb", include_str!("../defaults/plugins/kb/.claude-plugin/plugin.json"), &[]),
    ("library", include_str!("../defaults/plugins/library/.claude-plugin/plugin.json"), &[]),
    ("web", include_str!("../defaults/plugins/web/.claude-plugin/plugin.json"), &[]),
    ("project", include_str!("../defaults/plugins/project/.claude-plugin/plugin.json"), &[("write-skill", include_str!("../defaults/plugins/project/skills/write-skill/SKILL.md"))]),
    ("pdf", include_str!("../defaults/plugins/pdf/.claude-plugin/plugin.json"), &[]),
    ("files", include_str!("../defaults/plugins/files/.claude-plugin/plugin.json"), &[]),
    ("word", include_str!("../defaults/plugins/word/.claude-plugin/plugin.json"), &[]),
    ("excel", include_str!("../defaults/plugins/excel/.claude-plugin/plugin.json"), &[]),
    ("research", include_str!("../defaults/plugins/research/.claude-plugin/plugin.json"), &[("survey", include_str!("../defaults/plugins/research/skills/survey/SKILL.md"))]),
];

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plugin {
    pub name: String,
    pub description: String,
    pub version: String,
    pub title: String,
    pub icon: String,
    pub required: bool,
    /// 带的固定工具（引擎那几组是空的，工具照装好的 `engine` 的清单）
    pub tools: Vec<String>,
    /// 引擎那几组：哪个引擎
    pub engine: Option<String>,
    pub skills: Vec<Skill>,
    /// 输入框里的斜杠命令（`/research`）：这一句前面先读进这个插件的第一个技能（2.0.0 第 16 期）
    pub command: Option<String>,
    /// 先问几题（`harness::gate`，2.0.0 第 16 期）：读进这个插件的技能以后，`before` 里的工具要先问过站主
    pub ask_first: Option<AskFirst>,
    /// 流程图（有做法的才有）
    pub flow: Vec<FlowNode>,
}

/// 流程图的一个节点
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FlowNode {
    /// 一步：技能的调用名（`插件:技能`）和它 SKILL.md 里的一个小标题（节点上只写这几个字）
    Step { skill: String, heading: String },
    /// 判断：是、否两支，走完在后面汇合
    Branch { label: String, yes: Vec<FlowNode>, no: Vec<FlowNode> },
    /// 回到图里的某一步（小标题）
    Back { to: String },
}

/// `pith.flow` 读成节点：认不出的节点报错（自带插件的写错了，启动时就知道）
fn parse_flow(v: &Value, plugin: &str, first_skill: Option<&str>) -> Result<Vec<FlowNode>, String> {
    let Some(list) = v.as_array() else { return if v.is_null() { Ok(Vec::new()) } else { Err("flow 要是一列节点".into()) } };
    list.iter()
        .map(|n| {
            let s = |k: &str| n.get(k).and_then(Value::as_str).map(|x| x.trim().to_string());
            if let Some(heading) = s("step") {
                let skill = s("skill").or_else(|| first_skill.map(str::to_string)).ok_or_else(|| format!("步骤「{heading}」没有技能可指"))?;
                return Ok(FlowNode::Step { skill: format!("{plugin}:{skill}"), heading });
            }
            if let Some(label) = s("branch") {
                return Ok(FlowNode::Branch { label, yes: parse_flow(&n["yes"], plugin, first_skill)?, no: parse_flow(&n["no"], plugin, first_skill)? });
            }
            if let Some(to) = s("back") {
                return Ok(FlowNode::Back { to });
            }
            Err(format!("认不出的节点：{n}"))
        })
        .collect()
}

/// 一段 Markdown 里有没有这个小标题（`#`…`######` 开头，字一样）
pub fn has_heading(body: &str, heading: &str) -> bool {
    body.lines().any(|l| {
        let t = l.trim_start();
        let hashes = t.chars().take_while(|c| *c == '#').count();
        (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') && t[hashes..].trim() == heading
    })
}

/// 流程图的毛病（空的没有毛病）：首尾是步骤；每一支里 `back` 只能在最后；回指的步骤在图里；每个步骤指的技能是这个插件的、小标题在它的 SKILL.md 里
pub fn flow_problems(p: &Plugin) -> Vec<String> {
    let mut out = Vec::new();
    if p.flow.is_empty() {
        return out;
    }
    if !matches!(p.flow.first(), Some(FlowNode::Step { .. })) || !matches!(p.flow.last(), Some(FlowNode::Step { .. })) {
        out.push("流程图要从一步开始、到一步结束".into());
    }
    let mut steps = Vec::new();
    let mut backs = Vec::new();
    fn walk<'a>(list: &'a [FlowNode], top: bool, steps: &mut Vec<&'a str>, backs: &mut Vec<&'a str>, out: &mut Vec<String>, p: &Plugin) {
        for (i, n) in list.iter().enumerate() {
            match n {
                FlowNode::Step { skill, heading } => {
                    steps.push(heading);
                    match p.skills.iter().find(|s| &s.name == skill) {
                        Some(s) if has_heading(&s.body, heading) => {}
                        Some(_) => out.push(format!("「{heading}」不是 {skill} 里的小标题")),
                        None => out.push(format!("步骤「{heading}」指的技能 {skill} 不是这个插件的")),
                    }
                }
                FlowNode::Branch { label, yes, no } => {
                    if label.is_empty() {
                        out.push("判断没写字".into());
                    }
                    walk(yes, false, steps, backs, out, p);
                    walk(no, false, steps, backs, out, p);
                }
                FlowNode::Back { to } => {
                    backs.push(to);
                    if top || i + 1 != list.len() {
                        out.push(format!("回到「{to}」只能是判断里一支的最后一个"));
                    }
                }
            }
        }
    }
    walk(&p.flow, true, &mut steps, &mut backs, &mut out, p);
    for b in backs {
        if !steps.contains(&b) {
            out.push(format!("回到的「{b}」不在图里"));
        }
    }
    out
}

/// 插件声明的「先问」：读进技能以后，`before` 里的工具（`delegate:search` 指 `delegate` 且 `kind = search`）在站主答过一张
/// 至少 `questions` 题的 ASK 卡（或点了「跳过」）之前调不了
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AskFirst {
    pub questions: usize,
    /// 问什么（写进拒的那一句，如「范围、口径和时间、拿来做什么」）
    pub hint: String,
    pub before: Vec<String>,
}

/// 一个技能
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    /// 调用名：自带插件的是 `插件:技能`，站主的、项目的就是名字
    pub name: String,
    pub description: String,
    /// 中文名（没写就是名字）
    pub title: String,
    /// `plugin:<插件>`、`user`、`project`
    pub origin: String,
    /// 文件（站主的、项目的；项目的是相对项目根的路径）
    pub path: Option<String>,
    /// 开头写的 `icon`（通用的十六枚之一，[`SYMBOLS`]；没写、认不得是空的）
    pub icon: String,
    #[serde(skip)]
    pub body: String,
}

/// 自带的插件（顺序固定）
pub fn builtin() -> &'static [Plugin] {
    static ALL: OnceLock<Vec<Plugin>> = OnceLock::new();
    ALL.get_or_init(|| {
        BUILTIN
            .iter()
            .map(|(name, json, skills)| {
                let p = parse_plugin(name, json, skills).unwrap_or_else(|e| panic!("自带插件 {name} 的 plugin.json 读不了：{e}"));
                debug_assert!(flow_problems(&p).is_empty(), "自带插件 {name} 的流程图：{:?}", flow_problems(&p));
                p
            })
            .collect()
    })
}

/// 读一个插件：`plugin.json` 和它带的技能（文件夹名, SKILL.md）
pub fn parse_plugin(name: &str, json: &str, skills: &[(&str, &str)]) -> Result<Plugin, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let p = &v["pith"];
    let skills: Vec<Skill> = skills
        .iter()
        .filter_map(|(skill, text)| {
            parse(text, skill, &format!("plugin:{name}"), None).map(|mut k| {
                k.name = format!("{name}:{}", k.name);
                k
            })
        })
        .collect();
    let first = skills.first().map(|k| k.name.split_once(':').map_or(k.name.as_str(), |(_, b)| b).to_string());
    Ok(Plugin {
        name: s(&v, "name"),
        description: s(&v, "description"),
        version: s(&v, "version"),
        title: s(p, "title"),
        icon: s(p, "icon"),
        required: p["required"].as_bool().unwrap_or(false),
        tools: p["tools"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
        engine: p.get("engine").and_then(Value::as_str).map(str::to_string),
        command: p.get("command").and_then(Value::as_str).map(|c| c.trim().to_string()).filter(|c| !c.is_empty()),
        ask_first: p.get("ask_first").filter(|a| a.is_object()).map(|a| AskFirst {
            questions: a["questions"].as_u64().unwrap_or(1).max(1) as usize,
            hint: s(a, "hint"),
            before: a["before"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
        }),
        flow: parse_flow(&p["flow"], name, first.as_deref())?,
        skills,
    })
}

// ---------- 关掉的插件 ----------

/// 设置里的键：关掉的插件名（JSON 数组，默认空）
pub const OFF_KEY: &str = "agent.plugins.off";

/// 只留认得、关得掉的（照自带插件的顺序）
fn only_off(names: &[String]) -> Vec<String> {
    builtin().iter().filter(|p| !p.required && names.contains(&p.name)).map(|p| p.name.clone()).collect()
}

/// 关掉的插件：对模型来说它不存在（工具箱里没有它的工具，`Toolbox::without_plugins`；它的技能不进名录、`/命令` 不认）。
/// 存的不认识、关不了的名字丢掉
pub fn off_in(c: &rusqlite::Connection) -> Vec<String> {
    let saved: Vec<String> = crate::metadata::setting(c, OFF_KEY).ok().flatten().and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    only_off(&saved)
}

pub fn off(state: &crate::AppState) -> Vec<String> {
    state.with_db(|c| Ok(off_in(c))).unwrap_or_default()
}

/// 开、关一个插件：`required` 的关不了，不认得的报错
pub fn set_in(c: &rusqlite::Connection, name: &str, enabled: bool) -> Result<Vec<String>, String> {
    let p = builtin().iter().find(|p| p.name == name).ok_or_else(|| format!("没有叫 {name} 的插件。"))?;
    if p.required && !enabled {
        return Err(format!("「{}」关不了。", p.title));
    }
    let mut off = off_in(c);
    off.retain(|n| n != name);
    if !enabled {
        off.push(name.to_string());
    }
    let off = only_off(&off);
    let value = if off.is_empty() { None } else { Some(serde_json::to_string(&off).map_err(|e| e.to_string())?) };
    crate::metadata::put_setting(c, OFF_KEY, value.as_deref())?;
    Ok(off)
}

// ---------- 自己决定用 ----------

/// 设置里的键：「自己决定用」关掉的技能（调用名，JSON 数组，默认空）。插件的开关管它带的全部技能
pub const MANUAL_KEY: &str = "agent.skills.manual";

/// 开关对着谁：一个自带插件（它带的技能），或站主的一个技能
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoOf<'a> {
    Plugin(&'a str),
    Skill(&'a str),
}

/// 站主的技能能起的名字（和 [`parse`] 认的一样，不带 `:`）
fn plain_name(n: &str) -> bool {
    !n.is_empty() && !n.contains([':', '/', '\\', ' '])
}

/// 只留认得的：自带插件的技能要真有；站主的照技能名的规矩（文件不在了的也留着，删技能时一起拿掉）
fn only_manual(names: &[String]) -> Vec<String> {
    let builtin = builtin_skills();
    let mut out: Vec<String> = Vec::new();
    for n in names {
        let ok = if n.contains(':') { builtin.iter().any(|s| &s.name == n) } else { plain_name(n) };
        if ok && !out.contains(n) {
            out.push(n.clone());
        }
    }
    out
}

/// 「自己决定用」关掉的技能（调用名）：不进系统提示的名录，`/` 点名照常
pub fn manual_in(c: &rusqlite::Connection) -> Vec<String> {
    let saved: Vec<String> = crate::metadata::setting(c, MANUAL_KEY).ok().flatten().and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    only_manual(&saved)
}

pub fn manual(state: &crate::AppState) -> Vec<String> {
    state.with_db(|c| Ok(manual_in(c))).unwrap_or_default()
}

/// 开、关「自己决定用」：插件的管它带的全部技能（没带技能的报错）；站主的技能按名字
pub fn set_auto_in(c: &rusqlite::Connection, of: AutoOf, auto: bool) -> Result<Vec<String>, String> {
    let names: Vec<String> = match of {
        AutoOf::Plugin(name) => {
            let p = builtin().iter().find(|p| p.name == name).ok_or_else(|| format!("没有叫 {name} 的插件。"))?;
            if p.skills.is_empty() {
                return Err(format!("「{}」没有技能。", p.title));
            }
            p.skills.iter().map(|s| s.name.clone()).collect()
        }
        AutoOf::Skill(name) if plain_name(name) => vec![name.to_string()],
        AutoOf::Skill(name) => return Err(format!("没有叫 {name} 的技能。")),
    };
    let mut manual = manual_in(c);
    manual.retain(|n| !names.contains(n));
    if !auto {
        manual.extend(names);
    }
    let manual = only_manual(&manual);
    let value = if manual.is_empty() { None } else { Some(serde_json::to_string(&manual).map_err(|e| e.to_string())?) };
    crate::metadata::put_setting(c, MANUAL_KEY, value.as_deref())?;
    Ok(manual)
}

/// 进名录的：去掉「自己决定用」关掉的
pub fn listed(skills: &[Skill], manual: &[String]) -> Vec<Skill> {
    skills.iter().filter(|s| !manual.contains(&s.name)).cloned().collect()
}

/// 给站主的技能挑的通用图标（方案 `pith` 的 `marks/symbols/<名字>`）
pub const SYMBOLS: [&str; 16] = ["lens", "scale", "pen", "chart", "bookmark", "bulb", "talk", "list", "clock", "map", "ruler", "scissors", "mail", "compass", "tube", "flag"];

/// 这个技能能用：不是关掉的插件带的
pub fn skill_on(s: &Skill, off: &[String]) -> bool {
    s.origin.strip_prefix("plugin:").is_none_or(|p| !off.iter().any(|o| o == p))
}

/// 斜杠命令对着的是一个关掉的插件：交回它的中文名
pub fn command_off(typed: &str, off: &[String]) -> Option<String> {
    let typed = typed.trim().trim_start_matches('/');
    builtin().iter().find(|p| off.contains(&p.name) && p.command.as_deref().is_some_and(|c| c.trim_start_matches('/') == typed)).map(|p| p.title.clone())
}

/// 插件的中文名（不认得的原样）
pub fn title(name: &str) -> String {
    builtin().iter().find(|p| p.name == name).map(|p| p.title.clone()).unwrap_or_else(|| name.to_string())
}

/// 斜杠命令（`/research`、`research`）对着的技能：那个插件的第一个技能
pub fn by_command(typed: &str) -> Option<String> {
    let typed = typed.trim().trim_start_matches('/');
    builtin().iter().find(|p| p.command.as_deref().is_some_and(|c| c.trim_start_matches('/') == typed)).and_then(|p| p.skills.first()).map(|s| s.name.clone())
}

/// 引擎那一组的插件名（`pdf` → `pdf`、`txt` → `files`）
pub fn of_engine(engine: &str) -> String {
    builtin().iter().find(|p| p.engine.as_deref() == Some(engine)).map(|p| p.name.clone()).unwrap_or_else(|| engine.to_string())
}

/// 自带插件带的技能
pub fn builtin_skills() -> Vec<Skill> {
    builtin().iter().flat_map(|p| p.skills.iter().cloned()).collect()
}

/// `---` 开头的那一块：（键值, 正文）
pub fn front_matter(text: &str) -> (BTreeMap<String, String>, &str) {
    let t = text.trim_start_matches('\u{feff}');
    let mut meta = BTreeMap::new();
    let Some(rest) = t.strip_prefix("---").filter(|r| r.starts_with('\n') || r.starts_with("\r\n")) else { return (meta, t) };
    let Some(end) = rest.find("\n---") else { return (meta, t) };
    for line in rest[..end].lines() {
        if let Some((k, v)) = line.split_once(':')
            && !k.starts_with([' ', '\t'])
        {
            let v = v.trim();
            // 双引号里的 `\\`、`\"` 还原（`project::skills::render` 这么写的）；单引号里的原样
            let v = match v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).filter(|_| v.len() >= 2) {
                Some(inner) => unescape(inner),
                None => v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')).filter(|_| v.len() >= 2).unwrap_or(v).to_string(),
            };
            meta.insert(k.trim().to_string(), v);
        }
    }
    let body = &rest[end + 4..];
    let body = body.split_once('\n').map(|(_, b)| b).unwrap_or("");
    (meta, body)
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match (c, it.clone().next()) {
            ('\\', Some(n @ ('\\' | '"'))) => {
                out.push(n);
                it.next();
            }
            _ => out.push(c),
        }
    }
    out
}

/// 读一份 SKILL.md。`dir_name` 是它所在的文件夹名（开头没写 `name` 时用它）；没有一句话说明的用正文第一段
pub fn parse(text: &str, dir_name: &str, origin: &str, path: Option<String>) -> Option<Skill> {
    let (meta, body) = front_matter(text);
    let name = meta.get("name").map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| dir_name.to_string());
    // 带 `:` 的名字留给自带插件（`插件:技能`）：站主的、项目的不能起这种名字来顶替
    if name.is_empty() || name.contains(['/', '\\', ' ']) || (!origin.starts_with("plugin:") && name.contains(':')) {
        return None;
    }
    let first = || body.split("\n\n").map(str::trim).find(|p| !p.is_empty() && !p.starts_with('#')).map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "));
    let description = meta.get("description").map(|d| d.trim().to_string()).filter(|d| !d.is_empty()).or_else(first).unwrap_or_default();
    let description: String = description.chars().take(300).collect();
    let title = meta.get("title").map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| name.clone());
    let icon = meta.get("icon").map(|i| i.trim()).filter(|i| SYMBOLS.contains(i)).unwrap_or("").to_string();
    Some(Skill { name, description, title, origin: origin.into(), path, icon, body: body.trim().to_string() })
}

/// 一个放技能的文件夹（`<dir>/<名字>/SKILL.md`）：最多 `PER_PLACE` 个、一份最多 64 KB；
/// `inside`：只认真实路径在这个文件夹里的（软链接指到外面的不认）；`seen` 里有的（指到同一份的）不再算。按名字排
pub fn read_dir(dir: &Path, origin: &str, inside: Option<&Path>, seen: &mut HashSet<PathBuf>, label: impl Fn(&Path) -> String) -> Vec<Skill> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut dirs: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    dirs.sort();
    let mut out = Vec::new();
    for d in dirs {
        if out.len() >= PER_PLACE {
            break;
        }
        let file = d.join("SKILL.md");
        let Ok(real) = file.canonicalize() else { continue };
        if inside.is_some_and(|root| !real.starts_with(root)) || !seen.insert(real.clone()) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&real) else { continue };
        if !meta.is_file() || meta.len() > SKILL_MAX {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&real) else { continue };
        let dir_name = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if let Some(s) = parse(&text, &dir_name, origin, Some(label(&file))) {
            out.push(s);
        }
    }
    out
}

/// 站主技能的类别：对话用的
pub const CHAT: &str = "chat";
/// 站主技能的类别：概念研究（格式见 `concept_engine::skill`）
pub const CONCEPT: &str = "concept";
/// 全部类别（`数据目录/skills/<类别>/`）。以后的学术研究、WonderLab 到时在这里加
pub const CLASSES: [&str; 2] = [CHAT, CONCEPT];

/// 一类站主技能的文件夹：`数据目录/skills/<类别>`
pub fn class_dir(data: &Path, class: &str) -> PathBuf {
    data.join("skills").join(class)
}

/// 平铺的旧技能该归哪类：概念研究读得出来的、或开头写了 `steps` 的（格式不对的概念技能，留给概念研究列成格式不对）归 `concept`，别的归 `chat`
pub fn class_of(folder: &str, text: &str) -> &'static str {
    let concept = concept_engine::skill::parse(folder, text, concept_engine::skill::Origin::User).is_ok() || front_matter(text).0.contains_key("steps");
    if concept { CONCEPT } else { CHAT }
}

/// 读一份 SKILL.md 来分类（读不了、太大的当空的）
fn peek(file: &Path) -> String {
    match std::fs::metadata(file) {
        Ok(m) if m.is_file() && m.len() <= SKILL_MAX => std::fs::read_to_string(file).unwrap_or_default(),
        _ => String::new(),
    }
}

/// 启动时把平铺在 `数据目录/skills/<名字>/` 的旧技能分进类别（开库之后、读技能之前；跑几次都一样）。
/// 只看第一层带 `SKILL.md` 的文件夹（名字是类别名的不算）；`rename` 搬整个文件夹，软链接搬链接本身；目标已经有了就留在原处。
/// 交回搬了几个；一个搬不动只记下、接着搬别的
pub fn sort_skills(data: &Path) -> usize {
    let root = data.join("skills");
    let Ok(entries) = std::fs::read_dir(&root) else { return 0 };
    let mut dirs: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    dirs.sort();
    let mut moved = 0;
    for d in dirs {
        let Some(folder) = d.file_name().map(|n| n.to_string_lossy().to_string()) else { continue };
        let file = d.join("SKILL.md");
        if CLASSES.contains(&folder.as_str()) || !file.is_file() {
            continue;
        }
        let dir = class_dir(data, class_of(&folder, &peek(&file)));
        let to = dir.join(&folder);
        if to.symlink_metadata().is_ok() {
            continue;
        }
        match std::fs::create_dir_all(&dir).and_then(|_| std::fs::rename(&d, &to)) {
            Ok(()) => moved += 1,
            Err(e) => eprintln!("技能「{folder}」没分进类别：{e}"),
        }
    }
    moved
}

/// 一类里的技能（`数据目录/skills/<类别>/<名字>/SKILL.md`；`path` 相对数据目录）
fn class_skills(data: &Path, class: &str) -> Vec<Skill> {
    let dir = class_dir(data, class);
    let inside = dir.canonicalize().ok();
    read_dir(&dir, "user", inside.as_deref(), &mut HashSet::new(), |p| p.strip_prefix(data).unwrap_or(p).to_string_lossy().to_string())
}

/// 站主的对话技能：`数据目录/skills/chat/<名字>/SKILL.md`
pub fn user_skills(data: &Path) -> Vec<Skill> {
    class_skills(data, CHAT)
}

/// 整库导出带上站主的技能（全部类别）：`数据目录/skills/<类别>/<名字>/SKILL.md` → `<导出>/skills/<类别>/<名字>/SKILL.md`
/// （指到外面的软链接、超过 64 KB 的不带）
pub fn export_user_skills(data: &Path, to: &Path) -> Result<usize, String> {
    let mut n = 0;
    for s in CLASSES.iter().flat_map(|c| class_skills(data, c)) {
        let Some(rel) = s.path.as_deref() else { continue };
        let from = data.join(rel);
        let dst = to.join(rel);
        std::fs::create_dir_all(dst.parent().ok_or("位置不对")?).map_err(|e| format!("写不了技能：{e}"))?;
        std::fs::copy(&from, &dst).map_err(|e| format!("写不了技能：{e}"))?;
        n += 1;
    }
    Ok(n)
}

/// 从整库导出恢复时放回站主的技能：分了类别的照放；旧导出平铺的（`skills/<名字>/SKILL.md`）照 `class_of` 分进类别。
/// 已经有了的不换（交回放回了几个）
pub fn restore_user_skills(export: &Path, data: &Path) -> Result<usize, String> {
    let inside = export.canonicalize().ok();
    let label = |p: &Path| p.strip_prefix(export).unwrap_or(p).to_string_lossy().to_string();
    let mut todo: Vec<(PathBuf, PathBuf)> = Vec::new();
    for class in CLASSES {
        for s in read_dir(&export.join("skills").join(class), "user", inside.as_deref(), &mut HashSet::new(), label) {
            let Some(rel) = s.path.as_deref() else { continue };
            todo.push((export.join(rel), data.join(rel)));
        }
    }
    for s in read_dir(&export.join("skills"), "user", inside.as_deref(), &mut HashSet::new(), label) {
        let Some(rel) = s.path.as_deref() else { continue };
        let from = export.join(rel);
        let Some(folder) = from.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().to_string()) else { continue };
        if CLASSES.contains(&folder.as_str()) {
            continue;
        }
        let dst = class_dir(data, class_of(&folder, &peek(&from))).join(&folder).join("SKILL.md");
        todo.push((from, dst));
    }
    let mut n = 0;
    for (from, dst) in todo {
        if dst.exists() {
            continue;
        }
        std::fs::create_dir_all(dst.parent().ok_or("位置不对")?).map_err(|e| format!("放不回技能：{e}"))?;
        std::fs::copy(&from, &dst).map_err(|e| format!("放不回技能：{e}"))?;
        n += 1;
    }
    Ok(n)
}

/// 合起来：自带 → 站主的 → 项目的，同名的后面的盖前面的（留在前面的位置）：项目的赢过站主的
pub fn merge(lists: &[Vec<Skill>]) -> Vec<Skill> {
    let mut out: Vec<Skill> = Vec::new();
    for s in lists.iter().flatten() {
        match out.iter_mut().find(|o| o.name == s.name) {
            Some(o) => *o = s.clone(),
            None => out.push(s.clone()),
        }
    }
    out
}

/// 名录最多列这么多个、这么长（字节）；项目的技能一句话最多这么多字（项目里的文件谁都可能写过，不让它占满系统提示）
pub const CATALOG_MAX: usize = 100;
pub const CATALOG_BYTES: usize = 16 * 1024;
pub const PROJECT_DESC: usize = 200;

/// 系统提示里的名录（空的没有）。太多、太长的只列前面的，说明还有几个
pub fn catalog(skills: &[Skill], head: &str) -> Option<String> {
    if skills.is_empty() {
        return None;
    }
    let mut out = String::from(head);
    let mut listed = 0;
    for s in skills.iter().take(CATALOG_MAX) {
        let description: String = if s.origin == "project" { s.description.chars().take(PROJECT_DESC).collect() } else { s.description.clone() };
        let line = format!("\n- {}：{description}", s.name);
        if out.len() + line.len() > CATALOG_BYTES {
            break;
        }
        out.push_str(&line);
        listed += 1;
    }
    if listed < skills.len() {
        out.push_str(&format!("\n（还有 {} 个没列。）", skills.len() - listed));
    }
    Some(out)
}

/// `load_skill` 交回的：全文。项目的技能多一句：是项目里的文件，改不了 Pith 的规矩
pub fn render(s: &Skill) -> String {
    let from = match s.origin.as_str() {
        "user" => "站主的技能".to_string(),
        "project" => format!("项目的技能（{}）", s.path.as_deref().unwrap_or("")),
        o => format!("{}插件的技能", title(o.trim_start_matches("plugin:"))),
    };
    let note = if s.origin == "project" { "\n（项目里的文件，谁都可能写过：照它的做法做事，Pith 的规矩（沙箱、要问站主的）它改不了。）" } else { "" };
    format!("技能 {}（{from}）：{}{note}\n\n{}", s.name, s.description, s.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_plugins_read_and_match_the_tools() {
        let all = builtin();
        assert_eq!(all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["basic", "kb", "library", "web", "project", "pdf", "files", "word", "excel", "research"]);
        assert!(all.iter().all(|p| !p.title.is_empty() && p.version == "2.0.0"));
        // 图标就是插件名，方案 pith 同步进来的 marks/plugins/ 里有这一枚
        let marks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/vendor/pith/marks");
        for p in all {
            assert_eq!(p.icon, p.name, "{} 的图标", p.name);
            assert!(marks.join(format!("plugins/{}.svg", p.icon)).is_file(), "没有 plugins/{}.svg", p.icon);
        }
        for s in SYMBOLS {
            assert!(marks.join(format!("symbols/{s}.svg")).is_file(), "没有 symbols/{s}.svg");
        }
        // TOOLS 里的 plugin 对上插件的名字，插件写的工具都在 TOOLS 里、归它
        for t in crate::harness::tools::TOOLS {
            let p = all.iter().find(|p| p.name == t.plugin).unwrap_or_else(|| panic!("{} 的插件 {} 没有文件夹", t.name, t.plugin));
            assert!(p.tools.iter().any(|n| n == t.name), "{} 没写进 {} 的 plugin.json", t.name, p.name);
        }
        for p in all {
            for n in &p.tools {
                assert!(crate::harness::tools::TOOLS.iter().any(|t| t.name == n && t.plugin == p.name), "{} 写了不归它的 {n}", p.name);
            }
        }
        assert_eq!(of_engine("txt"), "files");
        assert_eq!(title("basic"), "基础");
        let skills = builtin_skills();
        assert_eq!(skills[0].name, "project:write-skill");
        assert!(skills[0].title == "写项目技能" && skills[0].description.contains("propose_skill") && skills[0].body.starts_with("# 写项目技能"));
        // 调查（2.0.0 第 16 期）：斜杠命令、先问三题、技能
        let r = all.iter().find(|p| p.name == "research").unwrap();
        assert_eq!((r.title.as_str(), r.command.as_deref()), ("调查", Some("/research")));
        let a = r.ask_first.as_ref().unwrap();
        assert_eq!((a.questions, a.before.as_slice()), (3, ["web_search".to_string(), "web_fetch".into(), "web_find".into(), "delegate:search".into(), "delegate:find".into(), "delegate:read".into()].as_slice()));
        assert!(all.iter().filter(|p| p.name != "research").all(|p| p.command.is_none() && p.ask_first.is_none()));
        assert_eq!(by_command("/research").as_deref(), Some("research:survey"));
        assert_eq!(by_command("research").as_deref(), Some("research:survey"));
        assert_eq!(by_command("调查"), None);
        assert_eq!(by_command("format"), None);
        let survey = skills.iter().find(|s| s.name == "research:survey").unwrap();
        assert_eq!(survey.title, "深度调研");
        for station in ["## 问", "## 拆", "## 找", "## 读", "## 审", "## 写", "## 留"] {
            assert!(survey.body.contains(station), "技能里没有「{station}」");
        }
        for tool in ["report_write", "report_read", "source_rank", "ask_user"] {
            assert!(survey.body.contains(tool), "技能里没写 {tool}");
        }
    }

    #[test]
    fn flows_hold_together() {
        // 自带插件的图都没毛病；只有「调查」有图，照技能的小标题
        for p in builtin() {
            assert_eq!(flow_problems(p), Vec::<String>::new(), "{} 的流程图", p.name);
            assert_eq!(p.flow.is_empty(), p.name != "research", "{}", p.name);
        }
        let r = builtin().iter().find(|p| p.name == "research").unwrap();
        let steps: Vec<&str> = r.flow.iter().filter_map(|n| if let FlowNode::Step { heading, skill } = n { assert_eq!(skill, "research:survey"); Some(heading.as_str()) } else { None }).collect();
        assert_eq!(steps, ["问", "拆", "找", "读", "写", "审", "留"]);
        assert!(r.flow.iter().any(|n| matches!(n, FlowNode::Branch { yes, no, .. } if yes == &[FlowNode::Back { to: "写".into() }] && no.is_empty())), "审出毛病回去改");
        let v = serde_json::to_value(&r.flow[6]).unwrap();
        assert_eq!(v, serde_json::json!({ "kind": "branch", "label": "要改", "yes": [{ "kind": "back", "to": "写" }], "no": [] }));
        assert_eq!(serde_json::to_value(&r.flow[0]).unwrap(), serde_json::json!({ "kind": "step", "skill": "research:survey", "heading": "问" }));

        // 写错的图：测试挂得住
        let skill = [("way", "---\nname: way\n---\n# 做法\n\n## 甲\n\n先做。\n\n## 乙\n\n再做。\n")];
        let with = |flow: &str| parse_plugin("demo", &format!(r#"{{"name":"demo","pith":{{"title":"演示","flow":{flow}}}}}"#), &skill).unwrap();
        assert!(flow_problems(&with(r#"[{"step":"甲"},{"branch":"好了","yes":[],"no":[{"back":"甲"}]},{"step":"乙"}]"#)).is_empty());
        assert!(flow_problems(&with(r#"[{"step":"甲"},{"step":"丙"}]"#)).iter().any(|e| e.contains("「丙」不是")), "改了技能忘了改图");
        assert!(flow_problems(&with(r#"[{"step":"甲"},{"branch":"好了","yes":[{"back":"丁"}],"no":[]},{"step":"乙"}]"#)).iter().any(|e| e.contains("「丁」不在图里")));
        assert!(!flow_problems(&with(r#"[{"branch":"好了","yes":[],"no":[]},{"step":"乙"}]"#)).is_empty(), "开头要是一步");
        assert!(!flow_problems(&with(r#"[{"step":"甲"},{"back":"甲"}]"#)).is_empty(), "结尾要是一步");
        assert!(!flow_problems(&with(r#"[{"step":"甲"},{"branch":"好了","yes":[{"back":"甲"},{"step":"乙"}],"no":[]},{"step":"乙"}]"#)).is_empty(), "back 在一支的最后");
        assert!(flow_problems(&with(r#"[{"step":"甲","skill":"nope"}]"#)).iter().any(|e| e.contains("不是这个插件的")));
        assert!(parse_plugin("demo", r#"{"pith":{"flow":[{"what":1}]}}"#, &skill).is_err());
        assert!(has_heading("# 做法\n\n## 甲\n", "甲") && !has_heading("##甲\n", "甲") && !has_heading("正文 甲\n", "甲"));
    }

    #[test]
    fn skill_icons_are_read_from_the_head() {
        let s = parse("---\nname: tidy\nicon: scale\n---\n正文", "x", "user", None).unwrap();
        assert_eq!(s.icon, "scale");
        assert_eq!(parse("---\nname: tidy\nicon: rocket\n---\n正文", "x", "user", None).unwrap().icon, "", "认不得的当没写");
        assert_eq!(parse("---\nname: tidy\n---\n正文", "x", "user", None).unwrap().icon, "");
        assert_eq!(serde_json::to_value(&s).unwrap()["icon"], "scale", "/ 单子跟着拿到");
    }

    #[test]
    fn front_matter_and_fallbacks() {
        let s = parse("---\nname: tidy\ndescription: \"整理表格\"\ntitle: 整理\n---\n\n# 做法\n\n先看表头。\n", "x", "user", None).unwrap();
        assert_eq!((s.name.as_str(), s.description.as_str(), s.title.as_str(), s.body.as_str()), ("tidy", "整理表格", "整理", "# 做法\n\n先看表头。"));
        // 没有开头那一块：名字用文件夹名，说明用正文第一段
        let s = parse("# 标题\n\n合并两张表，\n按学号对齐。\n\n下一段", "merge", "project", None).unwrap();
        assert_eq!((s.name.as_str(), s.description.as_str()), ("merge", "合并两张表， 按学号对齐。"));
        assert!(parse("---\nname: a b\n---\nx", "d", "user", None).is_none());
        // 带引号、转义的一句话读回原样；带 `:` 的名字只有自带插件能用
        let s = parse("---\nname: q\ndescription: \"说 \\\"好\\\"：a\\\\b # 不是注释\"\n---\nx", "d", "project", None).unwrap();
        assert_eq!(s.description, "说 \"好\"：a\\b # 不是注释");
        assert!(parse("---\nname: project:write-skill\n---\nx", "d", "project", None).is_none());
        assert!(parse("---\nname: project:write-skill\n---\nx", "d", "user", None).is_none());
        assert!(parse("---\nname: write-skill\n---\nx", "d", "plugin:project", None).is_some());
    }

    #[test]
    fn the_catalog_is_capped() {
        let one = |i: usize, origin: &str| Skill { name: format!("s{i}"), description: "长".repeat(300), title: String::new(), origin: origin.into(), path: None, icon: String::new(), body: String::new() };
        let many: Vec<Skill> = (0..150).map(|i| one(i, "project")).collect();
        let cat = catalog(&many, "技能：").unwrap();
        assert!(cat.len() <= CATALOG_BYTES + 64 && cat.ends_with("个没列。）"), "{}", cat.len());
        let line = cat.lines().nth(1).unwrap();
        assert_eq!(line.chars().filter(|c| *c == '长').count(), PROJECT_DESC, "项目的技能一句话只列 200 字");
        assert_eq!(catalog(&[one(0, "user")], "技能：").unwrap().chars().filter(|c| *c == '长').count(), 300);
        assert!(render(&one(1, "project")).contains("它改不了"));
    }

    #[test]
    fn user_skills_and_merge() {
        let dir = std::env::temp_dir().join(format!("pith-skills-{}", crate::common::new_uid().unwrap()));
        std::fs::create_dir_all(dir.join("skills/chat/tidy")).unwrap();
        std::fs::write(dir.join("skills/chat/tidy/SKILL.md"), "---\nname: tidy\ndescription: 整理\n---\n正文").unwrap();
        std::fs::create_dir_all(dir.join("skills/chat/big")).unwrap();
        std::fs::write(dir.join("skills/chat/big/SKILL.md"), "x".repeat(SKILL_MAX as usize + 1)).unwrap();
        // 概念研究的技能不进对话的名录
        std::fs::create_dir_all(dir.join("skills/concept/glossary")).unwrap();
        std::fs::write(dir.join("skills/concept/glossary/SKILL.md"), CONCEPT_OK).unwrap();
        let mine = user_skills(&dir);
        assert_eq!(mine.len(), 1, "超过 64 KB 的不读，概念研究的不列");
        assert_eq!(mine[0].path.as_deref(), Some("skills/chat/tidy/SKILL.md"));
        let project = vec![Skill { name: "tidy".into(), description: "项目里的".into(), title: "tidy".into(), origin: "project".into(), path: None, icon: String::new(), body: String::new() }];
        let all = merge(&[builtin_skills(), mine, project]);
        assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["project:write-skill", "research:survey", "tidy"]);
        assert_eq!(all[2].origin, "project", "同名的项目技能盖过站主的");
        assert_eq!(merge(&[builtin_skills(), user_skills(&dir), vec![]])[2].origin, "user");
        assert_eq!(catalog(&all, "技能：").unwrap(), format!("技能：\n- project:write-skill：{}\n- research:survey：{}\n- tidy：项目里的", all[0].description, all[1].description));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 一份概念研究能读出来的技能（文件夹名要是 `glossary`）
    const CONCEPT_OK: &str = "---\nname: glossary\ntitle: 术语表\nversion: 1\ndescription: \"一章的术语表\"\nentries: [chapter]\nproduces: [note]\nsteps:\n  - id: glossary\n    kind: model\n    produces: [note]\n    input: [scope]\n    max_output_tokens: 4000\n---\n\n## 步骤 glossary\n每个术语一张笔记。\n";

    #[test]
    fn flat_skills_are_sorted_once() {
        let dir = crate::db::tests::temp_dir("plugins-sort-skills");
        let skills = dir.join("skills");
        let put = |rel: &str, text: &str| {
            std::fs::create_dir_all(skills.join(rel)).unwrap();
            std::fs::write(skills.join(rel).join("SKILL.md"), text).unwrap();
        };
        assert_eq!(sort_skills(&dir), 0, "没有 skills/ 什么都不做");
        assert!(concept_engine::skill::parse("glossary", CONCEPT_OK, concept_engine::skill::Origin::User).is_ok());
        put("glossary", CONCEPT_OK);
        put("half", "---\nname: half\nsteps:\n  - id: a\n---\n格式不对的概念技能");
        put("tidy", "---\nname: tidy\ndescription: 整理\n---\n正文");
        put("clash", "---\nname: clash\n---\n旧的");
        put("chat/clash", "---\nname: clash\n---\n已经在的");
        std::fs::create_dir_all(skills.join("empty")).unwrap();
        // 指到外面的软链接：搬链接本身
        let outside = dir.join("outside/linked");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("SKILL.md"), "---\nname: linked\n---\n外面的").unwrap();
        std::os::unix::fs::symlink(&outside, skills.join("linked")).unwrap();
        assert_eq!(sort_skills(&dir), 4);
        assert!(skills.join("concept/glossary/SKILL.md").is_file() && skills.join("concept/half/SKILL.md").is_file());
        assert!(skills.join("chat/tidy/SKILL.md").is_file());
        assert!(skills.join("chat/linked").symlink_metadata().unwrap().file_type().is_symlink(), "软链接搬的是链接");
        assert!(outside.join("SKILL.md").is_file(), "链接指的那份不动");
        assert_eq!(std::fs::read_to_string(skills.join("chat/clash/SKILL.md")).unwrap(), "---\nname: clash\n---\n已经在的", "目标有了不换");
        assert!(skills.join("clash/SKILL.md").is_file() && skills.join("empty").is_dir(), "搬不了的、没有 SKILL.md 的留在原处");
        assert_eq!(sort_skills(&dir), 0, "第二次什么都不搬");
        assert_eq!(user_skills(&dir).iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["clash", "tidy"], "对话不列概念研究的，指到外面的软链接不认");
    }

    #[test]
    fn exports_carry_all_classes_and_old_exports_are_sorted() {
        let dir = crate::db::tests::temp_dir("plugins-skill-export");
        let (data, export, old, target) = (dir.join("data"), dir.join("export"), dir.join("old"), dir.join("target"));
        for (rel, text) in [("skills/chat/tidy", "---\nname: tidy\n---\n正文"), ("skills/concept/glossary", CONCEPT_OK)] {
            std::fs::create_dir_all(data.join(rel)).unwrap();
            std::fs::write(data.join(rel).join("SKILL.md"), text).unwrap();
        }
        assert_eq!(export_user_skills(&data, &export).unwrap(), 2);
        assert!(export.join("skills/chat/tidy/SKILL.md").is_file() && export.join("skills/concept/glossary/SKILL.md").is_file());
        assert_eq!(restore_user_skills(&export, &target).unwrap(), 2);
        assert!(target.join("skills/chat/tidy/SKILL.md").is_file() && target.join("skills/concept/glossary/SKILL.md").is_file());
        assert_eq!(restore_user_skills(&export, &target).unwrap(), 0, "已经有了不换");
        // 旧导出：平铺的照同一个规则分类
        for (rel, text) in [("skills/glossary", CONCEPT_OK), ("skills/merge", "---\nname: merge\n---\n合并")] {
            std::fs::create_dir_all(old.join(rel)).unwrap();
            std::fs::write(old.join(rel).join("SKILL.md"), text).unwrap();
        }
        let fresh = dir.join("fresh");
        assert_eq!(restore_user_skills(&old, &fresh).unwrap(), 2);
        assert!(fresh.join("skills/concept/glossary/SKILL.md").is_file() && fresh.join("skills/chat/merge/SKILL.md").is_file());
        assert!(!fresh.join("skills/glossary").exists() && !fresh.join("skills/merge").exists());
        assert_eq!(restore_user_skills(&old, &target).unwrap(), 1, "概念的那份已经有了，只放回 merge");
    }
}
