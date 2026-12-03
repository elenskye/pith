//! 项目里的 Skill（2.0.0 第 5 期，`decisions/0055`）：Claude Code、Codex 写进项目的，Pith 回到这个项目也会用。
//!
//! - **读哪**：主文件夹的 `skills/*/SKILL.md`、`.claude/skills/*/SKILL.md`、`.agents/skills/*/SKILL.md`。指到同一份的（软链接）
//!   只算一次；真实路径不在主文件夹里的不认；一份最多 64 KB、一处最多 200 个（`plugins::read_dir`）。
//! - 名录进项目层的系统提示（`catalog_block`），`load_skill` 按需读全文。
//! - **提议写**：`propose_skill`（名字、一句话、全文）只是提议，回答下面一张卡，站主点「存」才写进 `skills/<名字>/SKILL.md`
//!   （同名的已经有了就换掉，在哪换哪）。像密钥的内容存不进去（提的时候、存的时候都查）。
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
    plugins::catalog(skills, "这个项目的技能（项目里的 skills/、.claude/skills/、.agents/skills/；对上了先用 load_skill 读全文再照做）：")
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
    let lines = secret_lines(&render(&d));
    if !lines.is_empty() {
        return Err(format!("{}像密钥、令牌或密码，这种内容存不进技能。去掉（写成「从钥匙串、环境变量读」）再提。", line_list(&lines)));
    }
    Ok(d)
}

/// 写进文件的样子
pub fn render(d: &Draft) -> String {
    format!("---\nname: {}\ndescription: {}\n---\n\n{}\n", d.name, d.description, d.body)
}

/// 写到哪：同名的已经在三处之一就换那一份，不然 `skills/<名字>/SKILL.md`。（相对路径, 现在有没有）
pub fn target(root: &Path, name: &str) -> (String, bool) {
    match scan(root).into_iter().find(|s| s.name == name).and_then(|s| s.path) {
        Some(p) => (p, true),
        None => (format!("skills/{name}/SKILL.md"), false),
    }
}

/// 存（站主点了「存」）：再查一遍，写进主文件夹（不跟着软链接写到外面）。交回相对路径
pub fn save(root: &Path, d: &Draft) -> Result<String, String> {
    let d = normalize(d.clone())?;
    let real_root = root.canonicalize().map_err(|_| "项目的主文件夹不在了。".to_string())?;
    let (rel, _) = target(root, &d.name);
    let path = root.join(&rel);
    let dir = path.parent().ok_or("位置不对。")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("建不了文件夹：{e}"))?;
    let real_dir = dir.canonicalize().map_err(|e| format!("建不了文件夹：{e}"))?;
    if !real_dir.starts_with(&real_root) {
        return Err("那个位置指到项目外面了，不写。".into());
    }
    if path.is_symlink() {
        return Err("那份技能是个软链接，不写。".into());
    }
    std::fs::write(real_dir.join("SKILL.md"), render(&d)).map_err(|e| format!("写不进去：{e}"))?;
    Ok(rel)
}

// ---------- 像不像密钥（源自 Peck） ----------

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+')
}

fn secret_in(line: &str) -> bool {
    if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
        return true;
    }
    const PREFIXES: [&str; 17] = ["sk-", "sk_live_", "sk_test_", "rk_live_", "pk_live_", "ghp_", "gho_", "ghs_", "ghu_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "xoxa-", "AKIA", "ASIA", "AIza"];
    let tokens: Vec<&str> = line.split(|c: char| !token_char(c)).filter(|t| !t.is_empty()).collect();
    for t in &tokens {
        for p in PREFIXES {
            if let Some(rest) = t.strip_prefix(p)
                && rest.len() >= 16
                && rest.chars().any(|c| c.is_ascii_digit())
            {
                return true;
            }
        }
        // 32 个字符以上、大小写字母和数字都有好几个的长串：多半是随机生成的密钥
        if t.len() >= 32 {
            let upper = t.chars().filter(char::is_ascii_uppercase).count();
            let lower = t.chars().filter(char::is_ascii_lowercase).count();
            let digit = t.chars().filter(char::is_ascii_digit).count();
            if upper >= 3 && lower >= 3 && digit >= 3 && t.matches('_').count() <= 1 {
                return true;
            }
        }
    }
    // `api_key = …`、`password: …` 后面跟着像真值的（不是 <占位>、${变量}）
    let lower = line.to_ascii_lowercase();
    for key in ["api_key", "apikey", "api-key", "secret", "token", "password", "passwd", "access_key", "private_key"] {
        let Some(at) = lower.find(key) else { continue };
        let rest = &line[at + key.len()..];
        let Some(sep) = rest.find(['=', ':']) else { continue };
        if rest[..sep].chars().any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' ' | '"' | '\''))) {
            continue;
        }
        let value = rest[sep + 1..].trim().trim_matches(['"', '\'', '`']);
        let value: String = value.chars().take_while(|c| token_char(*c) || matches!(c, '.' | '/')).collect();
        let placeholder = value.contains("xxx") || value.contains("***") || value.starts_with("your") || value.starts_with('$') || value.is_empty();
        if !placeholder && value.len() >= 12 && value.chars().any(|c| c.is_ascii_digit()) && value.chars().any(|c| c.is_ascii_alphabetic()) {
            return true;
        }
    }
    false
}

/// 哪几行像带着密钥（行号从 1 起）
pub fn secret_lines(text: &str) -> Vec<usize> {
    text.lines().enumerate().filter(|(_, l)| secret_in(l)).map(|(i, _)| i + 1).collect()
}

fn line_list(lines: &[usize]) -> String {
    let shown: Vec<String> = lines.iter().take(5).map(usize::to_string).collect();
    format!("第 {} 行{}", shown.join("、"), if lines.len() > 5 { " 等" } else { "" })
}

/// `propose_skill`：整理、查密钥，交回给模型的一句和回答下面那张卡（站主点「存」才写）
pub fn propose(root: &Path, input: &Value) -> Result<super::handoff::Said, String> {
    let d = normalize(Draft::from_input(input))?;
    let (path, replaces) = target(root, &d.name);
    let text = format!(
        "提议放在回答下面了：{path}（{}）。站主点「存」才写进去；照常回答，不用等他点。",
        if replaces { "换掉现有的那一份" } else { "新的一份" }
    );
    let card = serde_json::json!({ "name": d.name, "description": d.description, "body": d.body, "path": path, "replaces": replaces });
    Ok(super::handoff::Said {
        text,
        card: Some(card),
        ..Default::default()
    })
}

/// 对话里那张提议卡上点了「存」：找到那条消息的卡、写进这段对话所属项目的文件夹，卡上记下存在哪
pub fn save_from_chat(c: &rusqlite::Connection, conv: &str, position: i64, now: &str) -> Result<String, String> {
    let p = super::store::of_conversation(c, conv)?.ok_or("这段对话不在项目里了。")?;
    let id: i64 = c
        .query_row("SELECT m.id FROM messages m JOIN conversations v ON v.id = m.conversation_id WHERE v.uid = ?1 AND m.position = ?2", rusqlite::params![conv, position], |r| r.get(0))
        .map_err(|_| "那条消息不在了。".to_string())?;
    let (_, mut body) = crate::chat::store::message_body(c, id)?;
    let card = body.get("skill").filter(|v| v.is_object()).cloned().ok_or("那条消息里没有技能的提议。")?;
    let d: Draft = serde_json::from_value(card).map_err(|_| "提议的卡读不了。".to_string())?;
    let rel = save(Path::new(&p.root), &d)?;
    body["skill"]["saved"] = Value::String(rel.clone());
    crate::chat::store::set_body(c, id, &body, now)?;
    Ok(rel)
}
