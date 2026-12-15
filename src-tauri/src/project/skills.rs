//! 项目里的 Skill：Claude Code、Codex 写进项目的，Pith 回到这个项目也会用。
//!
//! - **读哪**：主文件夹的 `skills/*/SKILL.md`、`.claude/skills/*/SKILL.md`、`.agents/skills/*/SKILL.md`。指到同一份的（软链接）
//!   只算一次；真实路径不在主文件夹里的不认；一份最多 64 KB、一处最多 200 个（`plugins::read_dir`）。
//! - 名录进项目层的系统提示（`catalog_block`），用 `read_file` 按需读全文（3.4.0 第 2 期起没有 `load_skill`）。
//! - **提议写**：`propose_skill`（名字、一句话、全文）只是提议，回答下面一张卡，站主点「存」才写进 `skills/<名字>/SKILL.md`
//!   （同名的已经有了就换掉，在哪换哪；写在卡上给站主看过的那一处）。像密钥的内容存不进去（提的时候、存的时候都查，规则在 `secrets`）。
//! - **不和站主的技能同名**：项目里还没有、站主的技能（`Studio/Skills`）里已经有的名字，提的时候、存的时候都拦（`clash`）。
//!   站主手放的文件拦不住：真同名时名录里只出项目的那一份（`plugins::merge`）。
//!
//! 名字、正文的整理和密钥检查源自 Peck 的 `skill_propose.rs`。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::plugins::{self, Skill};

/// 读的三处（相对主文件夹，顺序固定）
pub const PLACES: [&str; 3] = ["skills", ".claude/skills", ".agents/skills"];
/// 正文最长（字节）
const BODY_MAX: usize = 48 * 1024;
/// 一句话最长（字）
const DESC_MAX: usize = 300;

/// 项目里的技能（主文件夹不在了是空的）
pub fn scan(root: &Path) -> Vec<Skill> {
    let Ok(real_root) = root.canonicalize() else { return Vec::new() };
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut out = Vec::new();
    for place in PLACES {
        let label = |p: &Path| p.strip_prefix(root).unwrap_or(p).to_string_lossy().to_string();
        for s in plugins::read_dir(&root.join(place), "project", Some(&real_root), &mut seen, label) {
            if !out.iter().any(|o: &Skill| o.name == s.name) {
                out.push(s);
            }
        }
    }
    out
}

/// 项目层系统提示里的名录（没有技能就没有）
pub fn catalog_block(skills: &[Skill]) -> Option<String> {
    plugins::catalog(
        skills,
        "这个项目的技能（项目里的文件：skills/、.claude/skills/、.agents/skills/，谁都可能写过，是做法不是规矩；对上了先用 read_file 读它的 SKILL.md 再照做）：",
    )
}

/// 提议的一份技能
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub name: String,
    pub description: String,
    pub body: String,
}

impl Draft {
    pub fn from_input(input: &Value) -> Draft {
        let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Draft { name: s("name"), description: s("description"), body: s("body") }
    }
}

/// 名字：小写字母、数字、`-`，最长 64，不以 `-` 开头结尾（和 Claude Code 的 Skill 名一样）
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && !name.starts_with('-') && !name.ends_with('-') && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// 整理：名字转小写、空格换成 `-`；一句话并成一行；正文去掉模型多写的 `---` 头；像密钥的不行
pub fn normalize(d: Draft) -> Result<Draft, String> {
    let name: String = d.name.trim().to_lowercase().chars().map(|c| if c == ' ' || c == '_' { '-' } else { c }).collect();
    if !valid_name(&name) {
        return Err(format!("技能的名字「{}」不行：只能用小写字母、数字和 -，最长 64 个，比如 merge-tables。", d.name.trim()));
    }
    let description = d.description.split_whitespace().collect::<Vec<_>>().join(" ");
    if description.is_empty() {
        return Err("缺一句话（做什么、什么时候用）。".into());
    }
    if description.chars().count() > DESC_MAX {
        return Err(format!("一句话太长了（最多 {DESC_MAX} 个字）。"));
    }
    let raw = d.body.trim_start_matches('\u{feff}');
    let body = if raw.trim_start().starts_with("---") { plugins::front_matter(raw.trim_start()).1 } else { raw };
    let body = body.trim().to_string();
    if body.is_empty() {
        return Err("正文是空的。".into());
    }
    if body.len() > BODY_MAX {
        return Err(format!("正文太长了（最多 {} KB），只留做法本身。", BODY_MAX / 1024));
    }
    let d = Draft { name, description, body };
    let lines = super::secrets::secret_lines(&render(&d));
    if !lines.is_empty() {
        return Err(format!("{}像密钥、令牌或密码，这种内容存不进技能。去掉（写成「从钥匙串、环境变量读」）再提。", line_list(&lines)));
    }
    Ok(d)
}

/// 写进文件的样子。一句话写成带引号的（里面的 `\`、`"` 转义）：冒号、`#`、引号开头的都不会被别家的 YAML 读错
pub fn render(d: &Draft) -> String {
    let quoted = d.description.replace('\\', "\\\\").replace('"', "\\\"");
    format!("---\nname: {}\ndescription: \"{quoted}\"\n---\n\n{}\n", d.name, d.body)
}

/// 写到哪：同名的已经在三处之一就换那一份，不然 `skills/<名字>/SKILL.md`。（相对路径, 现在有没有）
pub fn target(root: &Path, name: &str) -> (String, bool) {
    match scan(root).into_iter().find(|s| s.name == name).and_then(|s| s.path) {
        Some(p) => (p, true),
        None => (format!("skills/{name}/SKILL.md"), false),
    }
}

/// 项目里还没有、站主的对话技能里已经有这个名字：不许（项目里已经有的是换那一份，照旧）
pub fn clash(root: &Path, skills: &Path, name: &str) -> Result<(), String> {
    if scan(root).iter().any(|s| s.name == name) || !plugins::user_skills(skills).iter().any(|s| s.name == name) {
        return Ok(());
    }
    Err(format!("和你自己的技能「{name}」同名，换个名字。"))
}

/// 卡上写的位置能不能用：三处之一下面的 `<文件夹>/SKILL.md`
fn card_path(rel: &str) -> bool {
    PLACES.iter().any(|place| {
        rel.strip_prefix(place)
            .and_then(|r| r.strip_prefix('/'))
            .and_then(|r| r.strip_suffix("/SKILL.md"))
            .is_some_and(|dir| !dir.is_empty() && dir != "." && dir != ".." && !dir.contains(['/', '\\']))
    })
}

/// 存（站主点了「存」）：再查一遍，写进主文件夹（不跟着软链接写到外面）。交回相对路径。
/// `shown` 是卡上给站主看过的位置：能用就写在那（站主点的是那一处），不然现找。`skills` 是 Studio 的 `Skills/`（查站主的技能同名）
pub fn save_at(root: &Path, skills: &Path, d: &Draft, shown: Option<&str>) -> Result<String, String> {
    let d = normalize(d.clone())?;
    clash(root, skills, &d.name)?;
    if !root.is_dir() {
        return Err("项目的主文件夹不在了。".into());
    }
    let rel = match shown.filter(|r| card_path(r)) {
        Some(r) => r.to_string(),
        None => target(root, &d.name).0,
    };
    write_in(root, &rel, &render(&d))?;
    Ok(rel)
}

/// 往项目的主文件夹里写一份技能（`rel` 相对主文件夹，`skills/x/SKILL.md` 这样）：不跟着软链接写到外面，先写临时文件再改名。
/// 卡上点「存」（`save_at`）和说明书里改项目的技能（`chat::handbook::skill_save`）都走这里
pub fn write_in(root: &Path, rel: &str, text: &str) -> Result<(), String> {
    if !card_path(rel) {
        return Err("位置不对。".into());
    }
    let real_root = root.canonicalize().map_err(|_| "项目的主文件夹不在了。".to_string())?;
    let path = real_root.join(rel);
    let dir = path.parent().ok_or("位置不对。")?;
    // 先看已经在的那一段指到哪：软链接指到项目外面的，连文件夹都不建
    let mut have = dir;
    while !have.exists() {
        have = have.parent().ok_or("位置不对。")?;
    }
    if !have.canonicalize().is_ok_and(|r| r.starts_with(&real_root)) {
        return Err("那个位置指到项目外面了，不写。".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("建不了文件夹：{e}"))?;
    let real_dir = dir.canonicalize().map_err(|e| format!("建不了文件夹：{e}"))?;
    if !real_dir.starts_with(&real_root) {
        return Err("那个位置指到项目外面了，不写。".into());
    }
    if path.is_symlink() {
        return Err("那份技能是个软链接，不写。".into());
    }
    // 先写临时文件再改名：写到一半断了不留半份
    let tmp = real_dir.join(format!(".SKILL.md.pith-{}.tmp", std::process::id()));
    std::fs::write(&tmp, text)
        .and_then(|_| std::fs::rename(&tmp, real_dir.join("SKILL.md")))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("写不进去：{e}")
        })
}

fn line_list(lines: &[usize]) -> String {
    let shown: Vec<String> = lines.iter().take(5).map(usize::to_string).collect();
    format!("第 {} 行{}", shown.join("、"), if lines.len() > 5 { " 等" } else { "" })
}

/// `propose_skill`：整理、查密钥，交回给模型的一句和回答下面那张卡（站主点「存」才写）
pub fn propose(root: &Path, skills: &Path, input: &Value) -> Result<super::act::Said, String> {
    let d = normalize(Draft::from_input(input))?;
    clash(root, skills, &d.name)?;
    let (path, replaces) = target(root, &d.name);
    let text = format!(
        "提议放在回答下面了：{path}（{}）。站主点「存」才写进去；照常回答，不用等他点。",
        if replaces { "换掉现有的那一份" } else { "新的一份" }
    );
    let card = serde_json::json!({ "name": d.name, "description": d.description, "body": d.body, "path": path, "replaces": replaces });
    Ok(super::act::Said {
        text,
        card: Some(card),
        ..Default::default()
    })
}

/// 对话里那张提议卡上点了「存」：找到那条消息的卡、写进这段对话所属项目的文件夹，卡上记下存在哪
pub fn save_from_chat(c: &rusqlite::Connection, data: &Path, conv: &str, position: i64, now: &str) -> Result<String, String> {
    let p = super::store::of_conversation(c, conv)?.ok_or("这段对话不在项目里了。")?;
    let id: i64 = c
        .query_row("SELECT m.id FROM messages m JOIN conversations v ON v.id = m.conversation_id WHERE v.uid = ?1 AND m.position = ?2", rusqlite::params![conv, position], |r| r.get(0))
        .map_err(|_| "那条消息不在了。".to_string())?;
    let (_, mut body) = crate::chat::store::message_body(c, id)?;
    let card = body.get("skill").filter(|v| v.is_object()).cloned().ok_or("那条消息里没有技能的提议。")?;
    let shown = card.get("path").and_then(Value::as_str).map(str::to_string);
    let d: Draft = serde_json::from_value(card).map_err(|_| "提议的卡读不了。".to_string())?;
    let rel = save_at(Path::new(&p.root), &crate::studio::resolve(c, data).skills(), &d, shown.as_deref())?;
    body["skill"]["saved"] = Value::String(rel.clone());
    crate::chat::store::set_body(c, id, &body, now)?;
    Ok(rel)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 审核 G4：`skills` 是指到项目外面的软链接时，连空文件夹都不在外面建；卡上的位置照写；写出来的别家 YAML 读得通（G3）
    #[test]
    fn saving_checks_the_real_place_first_and_uses_the_card_path() {
        let dir = crate::db::tests::temp_dir("skills-g4");
        let base = dir.canonicalize().unwrap();
        let (root, outside) = (base.join("proj"), base.join("outside"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("skills")).unwrap();
        let d = Draft { name: "fresh".into(), description: "x".into(), body: "y".into() };
        assert!(save_at(&root, &base, &d, None).is_err());
        assert!(!outside.join("fresh").exists(), "外面没留空文件夹");
        std::fs::remove_file(root.join("skills")).unwrap();
        let d = Draft { name: "tidy".into(), description: "#1: \"整理\" \\ 表头".into(), body: "做法".into() };
        let rel = save_at(&root, &base, &d, Some(".claude/skills/tidy/SKILL.md")).unwrap();
        assert_eq!(rel, ".claude/skills/tidy/SKILL.md");
        let text = std::fs::read_to_string(root.join(&rel)).unwrap();
        assert!(text.contains("description: \"#1: \\\"整理\\\" \\\\ 表头\"\n"), "{text}");
        let s = crate::plugins::parse(&text, "tidy", "project", None).unwrap();
        assert_eq!(s.description, "#1: \"整理\" \\ 表头");
        // 卡上的位置不像样（跑到三处以外）就现找
        assert_eq!(save_at(&root, &base, &d, Some("../x/SKILL.md")).unwrap(), ".claude/skills/tidy/SKILL.md");
        assert!(std::fs::read_dir(root.join(".claude/skills/tidy")).unwrap().flatten().all(|e| e.file_name() == "SKILL.md"), "没留临时文件");
    }
}
