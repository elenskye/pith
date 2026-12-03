//! 插件和技能的格式（2.0.0 第 5 期，`decisions/0047`「插件格式」、`0055` 第 5 期）。
//!
//! - **自带插件**：`src-tauri/defaults/plugins/<名字>/`，照 Claude Code 的格式：`.claude-plugin/plugin.json`（`name`、`description`、
//!   `version`）加一节 `pith`（中文名 `title`、图标 `icon`、能不能关 `required`、带的工具 `tools`，引擎那几组写 `engine`），
//!   `skills/<名字>/SKILL.md`。编进 App；工具还是 Rust 写的，`harness::tools::TOOLS` 的 `plugin` 对上这里的名字。
//! - **技能**：`SKILL.md` 开头 `---` 里写 `name`、`description`（Pith 多认 `title`、`icon`），下面是正文。系统提示只列名字和一句话
//!   （顺序固定），模型对上了调 `load_skill` 读全文；站主打 `/名字` 在这一回开头先读进来。
//! - **从哪来**：自带插件的（调用名写成 `插件:技能`）→ 站主的（`数据目录/skills/<名字>/SKILL.md`）→ 项目的（`project::skills`）。
//!   同名的后面的盖前面的。一份最多 64 KB，一处最多 200 个。
//! - 这一期没有插件库的界面，也不能在 Pith 里写站主的技能（`0053`）。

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
static BUILTIN: &[(&str, &str, &[(&str, &str)])] = &[
    ("basic", include_str!("../defaults/plugins/basic/.claude-plugin/plugin.json"), &[]),
    ("kb", include_str!("../defaults/plugins/kb/.claude-plugin/plugin.json"), &[]),
    ("library", include_str!("../defaults/plugins/library/.claude-plugin/plugin.json"), &[]),
    ("web", include_str!("../defaults/plugins/web/.claude-plugin/plugin.json"), &[]),
    ("project", include_str!("../defaults/plugins/project/.claude-plugin/plugin.json"), &[("write-skill", include_str!("../defaults/plugins/project/skills/write-skill/SKILL.md"))]),
    ("pdf", include_str!("../defaults/plugins/pdf/.claude-plugin/plugin.json"), &[]),
    ("files", include_str!("../defaults/plugins/files/.claude-plugin/plugin.json"), &[]),
    ("word", include_str!("../defaults/plugins/word/.claude-plugin/plugin.json"), &[]),
    ("excel", include_str!("../defaults/plugins/excel/.claude-plugin/plugin.json"), &[]),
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
                let v: Value = serde_json::from_str(json).unwrap_or_else(|e| panic!("自带插件 {name} 的 plugin.json 读不了：{e}"));
                let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                let p = &v["pith"];
                Plugin {
                    name: s(&v, "name"),
                    description: s(&v, "description"),
                    version: s(&v, "version"),
                    title: s(p, "title"),
                    icon: s(p, "icon"),
                    required: p["required"].as_bool().unwrap_or(false),
                    tools: p["tools"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
                    engine: p.get("engine").and_then(Value::as_str).map(str::to_string),
                    skills: skills.iter().filter_map(|(skill, text)| parse(text, skill, &format!("plugin:{name}"), None).map(|mut k| {
                        k.name = format!("{name}:{}", k.name);
                        k
                    })).collect(),
                }
            })
            .collect()
    })
}

/// 插件的中文名（不认得的原样）
pub fn title(name: &str) -> String {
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
            let v = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).or_else(|| v.strip_prefix('\'').and_then(|v| v.strip_suffix('\''))).unwrap_or(v);
            meta.insert(k.trim().to_string(), v.to_string());
        }
    }
    let body = &rest[end + 4..];
    let body = body.split_once('\n').map(|(_, b)| b).unwrap_or("");
    (meta, body)
}

/// 读一份 SKILL.md。`dir_name` 是它所在的文件夹名（开头没写 `name` 时用它）；没有一句话说明的用正文第一段
pub fn parse(text: &str, dir_name: &str, origin: &str, path: Option<String>) -> Option<Skill> {
    let (meta, body) = front_matter(text);
    let name = meta.get("name").map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| dir_name.to_string());
    if name.is_empty() || name.contains(['/', '\\', ' ']) {
        return None;
    }
    let first = || body.split("\n\n").map(str::trim).find(|p| !p.is_empty() && !p.starts_with('#')).map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "));
    let description = meta.get("description").map(|d| d.trim().to_string()).filter(|d| !d.is_empty()).or_else(first).unwrap_or_default();
    let description: String = description.chars().take(300).collect();
    let title = meta.get("title").map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| name.clone());
    Some(Skill { name, description, title, origin: origin.into(), path, body: body.trim().to_string() })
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

/// 站主的技能：`数据目录/skills/<名字>/SKILL.md`
pub fn user_skills(data: &Path) -> Vec<Skill> {
    let dir = data.join("skills");
    let inside = dir.canonicalize().ok();
    read_dir(&dir, "user", inside.as_deref(), &mut HashSet::new(), |p| p.strip_prefix(data).unwrap_or(p).to_string_lossy().to_string())
}

/// 整库导出带上站主的技能：`数据目录/skills/<名字>/SKILL.md` → `<导出>/skills/<名字>/SKILL.md`（软链接、超过 64 KB 的不带）
pub fn export_user_skills(data: &Path, to: &Path) -> Result<usize, String> {
    let mut n = 0;
    for s in user_skills(data) {
        let Some(rel) = s.path.as_deref() else { continue };
        let from = data.join(rel);
        let dst = to.join(rel);
        std::fs::create_dir_all(dst.parent().ok_or("位置不对")?).map_err(|e| format!("写不了技能：{e}"))?;
        std::fs::copy(&from, &dst).map_err(|e| format!("写不了技能：{e}"))?;
        n += 1;
    }
    Ok(n)
}

/// 从整库导出恢复时放回站主的技能：同名的已经有了不换（交回放回了几个）
pub fn restore_user_skills(export: &Path, data: &Path) -> Result<usize, String> {
    let mut n = 0;
    for s in read_dir(&export.join("skills"), "user", export.canonicalize().ok().as_deref(), &mut HashSet::new(), |p| p.strip_prefix(export).unwrap_or(p).to_string_lossy().to_string()) {
        let Some(rel) = s.path.as_deref() else { continue };
        let dst = data.join(rel);
        if dst.exists() {
            continue;
        }
        std::fs::create_dir_all(dst.parent().ok_or("位置不对")?).map_err(|e| format!("放不回技能：{e}"))?;
        std::fs::copy(export.join(rel), &dst).map_err(|e| format!("放不回技能：{e}"))?;
        n += 1;
    }
    Ok(n)
}

/// 合起来：自带 → 站主的 → 项目的，同名的后面的盖前面的（留在前面的位置）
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

/// 系统提示里的名录（空的没有）
pub fn catalog(skills: &[Skill], head: &str) -> Option<String> {
    if skills.is_empty() {
        return None;
    }
    let lines: Vec<String> = skills.iter().map(|s| format!("- {}：{}", s.name, s.description)).collect();
    Some(format!("{head}\n{}", lines.join("\n")))
}

/// `load_skill` 交回的：全文
pub fn render(s: &Skill) -> String {
    let from = match s.origin.as_str() {
        "user" => "站主的技能".to_string(),
        "project" => format!("项目的技能（{}）", s.path.as_deref().unwrap_or("")),
        o => format!("{}插件的技能", title(o.trim_start_matches("plugin:"))),
    };
    format!("技能 {}（{from}）：{}\n\n{}", s.name, s.description, s.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_plugins_read_and_match_the_tools() {
        let all = builtin();
        assert_eq!(all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["basic", "kb", "library", "web", "project", "pdf", "files", "word", "excel"]);
        assert!(all.iter().all(|p| !p.title.is_empty() && !p.icon.is_empty() && p.version == "2.0.0"));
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
    }

    #[test]
    fn front_matter_and_fallbacks() {
        let s = parse("---\nname: tidy\ndescription: \"整理表格\"\ntitle: 整理\n---\n\n# 做法\n\n先看表头。\n", "x", "user", None).unwrap();
        assert_eq!((s.name.as_str(), s.description.as_str(), s.title.as_str(), s.body.as_str()), ("tidy", "整理表格", "整理", "# 做法\n\n先看表头。"));
        // 没有开头那一块：名字用文件夹名，说明用正文第一段
        let s = parse("# 标题\n\n合并两张表，\n按学号对齐。\n\n下一段", "merge", "project", None).unwrap();
        assert_eq!((s.name.as_str(), s.description.as_str()), ("merge", "合并两张表， 按学号对齐。"));
        assert!(parse("---\nname: a b\n---\nx", "d", "user", None).is_none());
    }

    #[test]
    fn user_skills_and_merge() {
        let dir = std::env::temp_dir().join(format!("pith-skills-{}", crate::common::new_uid().unwrap()));
        std::fs::create_dir_all(dir.join("skills/tidy")).unwrap();
        std::fs::write(dir.join("skills/tidy/SKILL.md"), "---\nname: tidy\ndescription: 整理\n---\n正文").unwrap();
        std::fs::create_dir_all(dir.join("skills/big")).unwrap();
        std::fs::write(dir.join("skills/big/SKILL.md"), "x".repeat(SKILL_MAX as usize + 1)).unwrap();
        let mine = user_skills(&dir);
        assert_eq!(mine.len(), 1, "超过 64 KB 的不读");
        assert_eq!(mine[0].path.as_deref(), Some("skills/tidy/SKILL.md"));
        let project = vec![Skill { name: "tidy".into(), description: "项目里的".into(), title: "tidy".into(), origin: "project".into(), path: None, body: String::new() }];
        let all = merge(&[builtin_skills(), mine, project]);
        assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["project:write-skill", "tidy"]);
        assert_eq!(all[1].origin, "project", "同名的项目技能盖过站主的");
        assert_eq!(catalog(&all, "技能：").unwrap(), format!("技能：\n- project:write-skill：{}\n- tidy：项目里的", all[0].description));
        let _ = std::fs::remove_dir_all(dir);
    }
}
