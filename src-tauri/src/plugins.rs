//! Studio 的技能文件、名录和「自己用」设置。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

/// 一份 SKILL.md 最长
pub const SKILL_MAX: u64 = 64 * 1024;
/// 一处最多读几个
pub const PER_PLACE: usize = 200;

/// 一个技能
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    /// 调用名
    pub name: String,
    pub description: String,
    /// 中文名（没写就是名字）
    pub title: String,
    /// 相对 Skills/ 的文件路径
    pub path: Option<String>,
    /// 开头写的 `icon`（通用的十六枚之一，[`SYMBOLS`]；没写、认不得是空的）
    pub icon: String,
    #[serde(skip)]
    pub body: String,
}

/// 设置里的键：「自己决定用」关掉的技能（调用名，JSON 数组，默认空）
pub const MANUAL_KEY: &str = "agent.skills.manual";

/// 站主的技能能起的名字（和 [`parse`] 认的一样，不带 `:`）
fn plain_name(n: &str) -> bool {
    !n.is_empty() && !n.contains([':', '/', '\\', ' '])
}

/// 技能名去重，忽略旧插件技能的名字。
fn only_manual(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        if plain_name(n) && !out.contains(n) {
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

/// 开、关「自己用」。
pub fn set_auto_in(c: &rusqlite::Connection, name: &str, auto: bool) -> Result<(), String> {
    if !plain_name(name) {
        return Err(format!("没有叫 {name} 的技能。"));
    }
    let mut manual = manual_in(c);
    manual.retain(|n| n != name);
    if !auto {
        manual.push(name.into());
    }
    let value = if manual.is_empty() { None } else { Some(serde_json::to_string(&manual).map_err(|e| e.to_string())?) };
    crate::metadata::put_setting(c, MANUAL_KEY, value.as_deref())
}

/// 进名录的：去掉「自己决定用」关掉的
pub fn listed(skills: &[Skill], manual: &[String]) -> Vec<Skill> {
    skills.iter().filter(|s| !manual.contains(&s.name)).cloned().collect()
}

/// 给站主的技能挑的通用图标（方案 `pith` 的 `marks/symbols/<名字>`）
pub const SYMBOLS: [&str; 16] = ["lens", "scale", "pen", "chart", "bookmark", "bulb", "talk", "list", "clock", "map", "ruler", "scissors", "mail", "compass", "tube", "flag"];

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
            // 双引号里的 `\\`、`\"` 还原（存技能时这么写）；单引号里的原样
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
pub fn parse(text: &str, dir_name: &str, path: Option<String>) -> Option<Skill> {
    let (meta, body) = front_matter(text);
    let name = meta.get("name").map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| dir_name.to_string());
    if !plain_name(&name) {
        return None;
    }
    let first = || body.split("\n\n").map(str::trim).find(|p| !p.is_empty() && !p.starts_with('#')).map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "));
    let description = meta.get("description").map(|d| d.trim().to_string()).filter(|d| !d.is_empty()).or_else(first).unwrap_or_default();
    let description: String = description.chars().take(300).collect();
    let title = meta.get("title").map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| name.clone());
    let icon = meta.get("icon").map(|i| i.trim()).filter(|i| SYMBOLS.contains(i)).unwrap_or("").to_string();
    Some(Skill { name, description, title, path, icon, body: body.trim().to_string() })
}

/// 一个放技能的文件夹（`<dir>/<名字>/SKILL.md`）：最多 `PER_PLACE` 个、一份最多 64 KB；
/// `inside`：只认真实路径在这个文件夹里的（软链接指到外面的不认）；`seen` 里有的（指到同一份的）不再算。按名字排
fn read_dir(dir: &Path)  -> Vec<Skill> {
    let Ok(inside) = dir.canonicalize() else { return Vec::new() };
    let mut seen = HashSet::new();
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
        if !real.starts_with(&inside) || !seen.insert(real.clone()) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&real) else { continue };
        if !meta.is_file() || meta.len() > SKILL_MAX {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&real) else { continue };
        let dir_name = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if let Some(s) = parse(&text, &dir_name, Some(file.strip_prefix(dir).unwrap_or(&file).to_string_lossy().into_owned())) {
            out.push(s);
        }
    }
    out
}

/// 站主的技能：Studio 的 `Skills/<名字>/SKILL.md`（3.0.0 起不分类别；`path` 相对 `Skills/`）。`skills` 是那个文件夹
pub fn user_skills(skills: &Path) -> Vec<Skill> {
    read_dir(skills)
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
    let mut n = 0;
    for s in read_dir(&from) {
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

pub const CATALOG_MAX: usize = 100;
pub const CATALOG_BYTES: usize = 16 * 1024;

/// 系统提示里的名录（空的没有）。太多、太长的只列前面的，说明还有几个
pub fn catalog(skills: &[Skill], head: &str) -> Option<String> {
    if skills.is_empty() {
        return None;
    }
    let mut out = String::from(head);
    let mut listed = 0;
    for s in skills.iter().take(CATALOG_MAX) {
        let line = format!("\n- {}：{}", s.name, s.description);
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

/// 技能全文，放在使用斜杠命令的消息前。
pub fn render(s: &Skill) -> String {
    format!("技能 {}：{}\n\n{}", s.name, s.description, s.body)
}

/// 新建技能的名字用小写字母、数字和连字符。
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && !name.starts_with('-') && !name.ends_with('-') && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_icons_are_read_from_the_head() {
        let s = parse("---\nname: tidy\nicon: scale\n---\n正文", "x", None).unwrap();
        assert_eq!(s.icon, "scale");
        assert_eq!(parse("---\nname: tidy\nicon: rocket\n---\n正文", "x", None).unwrap().icon, "", "认不得的当没写");
        assert_eq!(parse("---\nname: tidy\n---\n正文", "x", None).unwrap().icon, "");
        assert_eq!(serde_json::to_value(&s).unwrap()["icon"], "scale", "/ 单子跟着拿到");
    }

    #[test]
    fn front_matter_and_fallbacks() {
        let s = parse("---\nname: tidy\ndescription: \"整理表格\"\ntitle: 整理\n---\n\n# 做法\n\n先看表头。\n", "x", None).unwrap();
        assert_eq!((s.name.as_str(), s.description.as_str(), s.title.as_str(), s.body.as_str()), ("tidy", "整理表格", "整理", "# 做法\n\n先看表头。"));
        // 没有开头那一块：名字用文件夹名，说明用正文第一段
        let s = parse("# 标题\n\n合并两张表，\n按学号对齐。\n\n下一段", "merge", None).unwrap();
        assert_eq!((s.name.as_str(), s.description.as_str()), ("merge", "合并两张表， 按学号对齐。"));
        assert!(parse("---\nname: a b\n---\nx", "d", None).is_none());
        // 带引号、转义的一句话读回原样。
        let s = parse("---\nname: q\ndescription: \"说 \\\"好\\\"：a\\\\b # 不是注释\"\n---\nx", "d", None).unwrap();
        assert_eq!(s.description, "说 \"好\"：a\\b # 不是注释");
        assert!(parse("---\nname: project:write-skill\n---\nx", "d", None).is_none());
    }

    #[test]
    fn the_catalog_is_capped() {
        let one = |i: usize| Skill { name: format!("s{i}"), description: "长".repeat(300), title: String::new(), path: None, icon: String::new(), body: String::new() };
        let many: Vec<Skill> = (0..150).map(one).collect();
        let cat = catalog(&many, "技能：").unwrap();
        assert!(cat.len() <= CATALOG_BYTES + 64 && cat.ends_with("个没列。）"), "{}", cat.len());
        let line = cat.lines().nth(1).unwrap();
        assert_eq!(line.chars().filter(|c| *c == '长').count(), 300);
    }

    #[test]
    fn user_skills_stay_inside_the_skill_directory() {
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
