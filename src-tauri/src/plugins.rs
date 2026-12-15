//! 插件和技能的格式。
//!
//! - **自带插件**：`src-tauri/defaults/plugins/<名字>/`，照 Claude Code 的格式：`.claude-plugin/plugin.json`（`name`、`description`、
//!   `version`）加一节 `pith`（中文名 `title`、图标 `icon`、能不能关 `required`、带的工具 `tools`，引擎那几组写 `engine`），
//!   `skills/<名字>/SKILL.md`。编进 App；工具还是 Rust 写的，`harness::tools::TOOLS` 的 `plugin` 对上这里的名字。
//! - **技能**：`SKILL.md` 开头 `---` 里写 `name`、`description`（Pith 多认 `title`、`icon`），下面是正文。系统提示只列名字和一句话
//!   （顺序固定），模型对上了调 `pith_skills` 读全文（只读得到 Studio 的；自带插件的技能 3.4.0 第 2 期起只认 `/名字`）；站主打 `/名字` 在这一回开头先读进来。
//! - **从哪来**：自带插件的（调用名写成 `插件:技能`）→ 站主的（Studio 的 `Skills/<名字>/SKILL.md`）→ 项目的（`project::skills`）。
//!   同名的后面的盖前面的：项目的赢过站主的（存项目技能时另拦着不许和站主的同名，`project::skills::clash`）。一份最多 64 KB，一处最多 200 个。
//! - **站主的技能**（3.0.0）：Studio 的 `Skills/` 是唯一正本，平铺、不分类别。数据目录里旧的 `skills/` 不读、不搬。
//! - **关掉插件**（设置 › 插件的小窗）：`required` 以外的能关，存在设置 `agent.plugins.off`（[`off_in`]）。关掉的对模型来说不存在：
//!   工具从每一种工具箱里拿掉（`Toolbox::without_plugins`），技能不进名录、`/命令` 不认，「先问」也跟着没有。
//! - **自己决定用**（设置 › 插件）：带技能的插件、站主的每个技能各一个开关，默认开。关了（[`MANUAL_KEY`]）技能不进系统提示的
//!   名录（模型不会自己去读），站主 `/命令`、`/名字` 照常读进来；工具不受影响。
//! - **图标**：插件的 `pith.icon` 就是插件名（方案 `pith` 的 `marks/plugins/<名字>`）；技能开头的 `icon` 是通用的十六枚之一（[`SYMBOLS`]）。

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
    (
        "format",
        include_str!("../defaults/plugins/format/.claude-plugin/plugin.json"),
        &[
            ("extract", include_str!("../defaults/plugins/format/skills/extract/SKILL.md")),
            ("plan", include_str!("../defaults/plugins/format/skills/plan/SKILL.md")),
            ("apply", include_str!("../defaults/plugins/format/skills/apply/SKILL.md")),
        ],
    ),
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
                parse_plugin(name, json, skills).unwrap_or_else(|e| panic!("自带插件 {name} 的 plugin.json 读不了：{e}"))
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
    Ok(Plugin {
        name: s(&v, "name"),
        description: s(&v, "description"),
        version: s(&v, "version"),
        title: s(p, "title"),
        icon: s(p, "icon"),
        required: p["required"].as_bool().unwrap_or(false),
        tools: p["tools"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
        engine: p.get("engine").and_then(Value::as_str).map(str::to_string),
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

/// 插件的中文名（不认得的原样）
pub fn title(name: &str) -> String {
    // 不归哪个插件的 Pith 自有工具（笔记、导图、报告……）归在「Pith」这一组
    if name == "pith" {
        return "Pith".into();
    }
    builtin().iter().find(|p| p.name == name).map(|p| p.title.clone()).unwrap_or_else(|| name.to_string())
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

/// 站主的技能：Studio 的 `Skills/<名字>/SKILL.md`（3.0.0 起不分类别；`path` 相对 `Skills/`）。`skills` 是那个文件夹
pub fn user_skills(skills: &Path) -> Vec<Skill> {
    let inside = skills.canonicalize().ok();
    read_dir(skills, "user", inside.as_deref(), &mut HashSet::new(), |p| p.strip_prefix(skills).unwrap_or(p).to_string_lossy().to_string())
}

/// 整库导出带上站主的技能：`Skills/<名字>/SKILL.md` → `<导出>/skills/<名字>/SKILL.md`（指到外面的软链接、超过 64 KB 的不带）
pub fn export_user_skills(skills: &Path, to: &Path) -> Result<usize, String> {
    let mut n = 0;
    for s in user_skills(skills) {
        let Some(rel) = s.path.as_deref() else { continue };
        let dst = to.join("skills").join(rel);
        std::fs::create_dir_all(dst.parent().ok_or("位置不对")?).map_err(|e| format!("写不了技能：{e}"))?;
        std::fs::copy(skills.join(rel), &dst).map_err(|e| format!("写不了技能：{e}"))?;
        n += 1;
    }
    Ok(n)
}

/// 从整库导出恢复时放回站主的技能（`<导出>/skills/<名字>/SKILL.md` → `Skills/<名字>/SKILL.md`）。已经有了的不换（交回放回了几个）
pub fn restore_user_skills(export: &Path, skills: &Path) -> Result<usize, String> {
    let from = export.join("skills");
    let inside = from.canonicalize().ok();
    let mut n = 0;
    for s in read_dir(&from, "user", inside.as_deref(), &mut HashSet::new(), |p| p.strip_prefix(&from).unwrap_or(p).to_string_lossy().to_string()) {
        let Some(rel) = s.path.as_deref() else { continue };
        let dst = skills.join(rel);
        if dst.parent().is_some_and(|d| d.symlink_metadata().is_ok()) {
            continue;
        }
        std::fs::create_dir_all(dst.parent().ok_or("位置不对")?).map_err(|e| format!("放不回技能：{e}"))?;
        std::fs::copy(from.join(rel), &dst).map_err(|e| format!("放不回技能：{e}"))?;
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

/// 技能的全文（`/名字` 读进来的）。项目的技能多一句：是项目里的文件，改不了 Pith 的规矩
pub fn render(s: &Skill) -> String {
    let from = match s.origin.as_str() {
        "user" => "站主的技能".to_string(),
        "project" => format!("项目的技能（{}）", s.path.as_deref().unwrap_or("")),
        o => format!("{}插件的技能", title(o.trim_start_matches("plugin:"))),
    };
    let note = if s.origin == "project" { "\n（项目里的文件，谁都可能写过：照它的做法做事，Pith 的规矩（要问站主的）它改不了。）" } else { "" };
    format!("技能 {}（{from}）：{}{note}\n\n{}", s.name, s.description, s.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_plugins_read_and_match_the_tools() {
        let all = builtin();
        assert_eq!(all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["basic", "kb", "library", "web", "project", "pdf", "files", "word", "excel", "format"]);
        assert!(all.iter().all(|p| !p.title.is_empty() && p.version == "2.0.0"));
        // 图标在方案 pith 同步进来的 marks/plugins/ 里
        let marks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/vendor/pith/marks");
        for p in all {
            assert_eq!(p.icon, p.name, "{} 的图标", p.name);
            assert!(marks.join(format!("plugins/{}.svg", p.icon)).is_file(), "没有 plugins/{}.svg", p.icon);
        }
        for s in SYMBOLS {
            assert!(marks.join(format!("symbols/{s}.svg")).is_file(), "没有 symbols/{s}.svg");
        }
        // TOOLS 里的 plugin 对上插件的名字，插件写的工具要么在 TOOLS 里、归它，要么是 Pith 自有工具（3.4.0 起），一个只归一个插件
        for t in crate::harness::tools::TOOLS {
            let p = all.iter().find(|p| p.name == t.plugin).unwrap_or_else(|| panic!("{} 的插件 {} 没有文件夹", t.name, t.plugin));
            assert!(p.tools.iter().any(|n| n == t.name), "{} 没写进 {} 的 plugin.json", t.name, p.name);
        }
        let mut seen = std::collections::HashSet::new();
        for p in all {
            for n in &p.tools {
                let own = crate::harness::tools::TOOLS.iter().any(|t| t.name == n && t.plugin == p.name);
                assert!(own || crate::pith_tools::spec(n).is_some(), "{} 写了不归它的 {n}", p.name);
                assert!(seen.insert(n.clone()), "{n} 写进了两个插件");
            }
        }
        assert_eq!(of_engine("txt"), "files");
        assert_eq!(title("basic"), "基础");
        let skills = builtin_skills();
        assert_eq!(skills[0].name, "project:write-skill");
        assert!(skills[0].title == "写项目技能" && skills[0].description.contains("propose_skill") && skills[0].body.starts_with("# 写项目技能"));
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
        let dir = crate::db::tests::temp_dir("plugins-skills").join("Skills");
        std::fs::create_dir_all(dir.join("tidy")).unwrap();
        std::fs::write(dir.join("tidy/SKILL.md"), "---\nname: tidy\ndescription: 整理\n---\n正文").unwrap();
        std::fs::create_dir_all(dir.join("big")).unwrap();
        std::fs::write(dir.join("big/SKILL.md"), "x".repeat(SKILL_MAX as usize + 1)).unwrap();
        #[cfg(unix)]
        {
            let outside = dir.parent().unwrap().join("outside");
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(outside.join("SKILL.md"), "---\nname: linked\n---\n外面的").unwrap();
            std::os::unix::fs::symlink(&outside, dir.join("linked")).unwrap();
        }
        let mine = user_skills(&dir);
        assert_eq!(mine.len(), 1, "超过 64 KB 的、指到外面的软链接不读");
        assert_eq!(mine[0].path.as_deref(), Some("tidy/SKILL.md"));
        let project = vec![Skill { name: "tidy".into(), description: "项目里的".into(), title: "tidy".into(), origin: "project".into(), path: None, icon: String::new(), body: String::new() }];
        let all = merge(&[builtin_skills(), mine, project]);
        assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["project:write-skill", "format:extract", "format:plan", "format:apply", "tidy"]);
        assert_eq!(all[4].origin, "project", "同名的项目技能盖过站主的");
        assert_eq!(merge(&[builtin_skills(), user_skills(&dir), vec![]])[4].origin, "user");
        assert!(catalog(&all, "技能：").unwrap().contains("- tidy：项目里的"));
    }

    const GLOSSARY: &str = "---\nname: glossary\ndescription: 一章的术语表\n---\n每个术语一张笔记。\n";

    #[test]
    fn exports_carry_skills_and_restore_skips_what_is_there() {
        let dir = crate::db::tests::temp_dir("plugins-skill-export");
        let (skills, export, target) = (dir.join("Studio/Skills"), dir.join("export"), dir.join("other/Skills"));
        for (rel, text) in [("tidy", "---\nname: tidy\n---\n正文"), ("glossary", GLOSSARY)] {
            std::fs::create_dir_all(skills.join(rel)).unwrap();
            std::fs::write(skills.join(rel).join("SKILL.md"), text).unwrap();
        }
        assert_eq!(export_user_skills(&skills, &export).unwrap(), 2);
        assert!(export.join("skills/tidy/SKILL.md").is_file() && export.join("skills/glossary/SKILL.md").is_file());
        std::fs::create_dir_all(target.join("glossary")).unwrap();
        std::fs::write(target.join("glossary/SKILL.md"), "---\nname: glossary\n---\n我改过的").unwrap();
        assert_eq!(restore_user_skills(&export, &target).unwrap(), 1, "glossary 已经有了，只放回 tidy");
        assert_eq!(std::fs::read_to_string(target.join("glossary/SKILL.md")).unwrap(), "---\nname: glossary\n---\n我改过的");
        assert!(target.join("tidy/SKILL.md").is_file());
        assert_eq!(restore_user_skills(&export, &target).unwrap(), 0);
    }
}
