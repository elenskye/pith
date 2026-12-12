//! 项目层的提示（源自 Peck 的 `harness/context.rs`，照 Pith 的分层改写）。
//!
//! - 系统提示的第三块（App 规矩 + 插件、Picky 的提示词之后，也打缓存断点）：项目名、类型、文件夹、项目根的 `CLAUDE.md`
//!   （没有读 `AGENTS.md`；最多 32 KB，超了截断并写明）。同一个项目的对话一样。
//! - 每句话前面的环境（不进系统提示，免得打穿缓存）：主文件夹、git 分支和有没有没提交的（有 `.git` 时）、文件夹不在了。
//!   要跑 git，在库的锁外面拼（`chat::commands::say`）。
//! - 斜杠命令（`/init`）：这一句前面加一段固定的指示，真正动手的是工具，规矩写在工具里。

use std::path::Path;

use super::init::{Kind, Templates};
use super::store::Project;

/// 项目规矩最多读这么多
pub const RULES_MAX: usize = 32 * 1024;

/// 项目根的规矩：`CLAUDE.md`，没有读 `AGENTS.md`。（文件名, 内容；超了截断并写明）
pub fn rules(root: &Path) -> Option<(&'static str, String)> {
    for name in ["CLAUDE.md", "AGENTS.md"] {
        // 软链接指到项目外面的不读（克隆来的仓库、外面的 Agent 都能放一个）
        let Some(real) = super::real_inside(root, &root.join(name)) else { continue };
        let Ok(bytes) = std::fs::read(real) else { continue };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if text.len() <= RULES_MAX {
            return Some((name, text));
        }
        let kept = crate::text::head_bytes(&text, RULES_MAX);
        let more = (text.len() - kept.len()).div_ceil(1024);
        return Some((name, format!("{kept}\n\n（后面还有约 {more} KB，太长截掉了；要看全文请站主打开 {name}。）")));
    }
    None
}

fn kind_label(p: &Project, kinds: &[Kind]) -> String {
    match p.kind.as_deref().and_then(|k| kinds.iter().find(|x| x.id == k)) {
        Some(k) if !k.line.is_empty() => format!("{}，{}", k.name, k.line),
        Some(k) => k.name.clone(),
        None => "没定类型".into(),
    }
}

/// 系统提示的项目层
pub fn system_block(p: &Project, kinds: &[Kind]) -> String {
    let mut s = format!("这段对话属于项目「{}」（{}；英文短名 {}）。", p.name, kind_label(p, kinds), p.slug);
    s.push_str(&format!("\n- 主文件夹：{}（能改）", p.root));
    for f in &p.folders {
        s.push_str(&format!("\n- 挂的文件夹：{}（{}）", f.path, if f.writable { "能改" } else { "只读" }));
    }
    s.push_str("\n\n项目里的规矩、交接、计划都在文件夹里（CLAUDE.md、HANDOFF.md、ROADMAP.md、docs/decisions/、skills/），对话不落在文件夹里。");
    s.push_str("你能读项目里的文件（list_directory、read_file、find_files、search_text、read_notebook；路径写相对主文件夹的，挂的文件夹写完整路径；引擎工具的 file 也能这样写）；改 Word、表格、文字、PDF 的引擎工具交回的文件直接写进项目。这一回改的文件站主在回答下面点「撤销」就回去；站主说「撤销这一回」用 undo_round。只读的文件夹、项目以外的文件不改。");
    match rules(Path::new(&p.root)) {
        Some((name, text)) => s.push_str(&format!("\n\n项目的规矩（主文件夹里的 {name}，照着做；和 Pith 的规矩冲突时照 Pith 的）：\n\n{}", text.trim())),
        None if p.initialized => s.push_str("\n\n主文件夹里没有 CLAUDE.md。"),
        None => {}
    }
    s
}

/// 每句话前面的环境：主文件夹、git
pub fn env_note(p: &Project) -> String {
    let root = Path::new(&p.root);
    if !root.is_dir() {
        return format!("项目「{}」的主文件夹 {} 不在了", p.name, p.root);
    }
    let mut parts = vec![format!("项目「{}」，主文件夹 {}", p.name, p.root)];
    if let Some((branch, dirty)) = git_state(root) {
        parts.push(format!("git 在 {branch}{}", if dirty { "，有没提交的改动" } else { "，没有没提交的改动" }));
    }
    parts.join("；")
}

/// 只跑只读的 git 命令（不写锁）：（分支, 有没有没提交的）
fn git_state(root: &Path) -> Option<(String, bool)> {
    let git = |args: &[&str]| super::git::read(root, args);
    let branch = git(&["symbolic-ref", "--short", "-q", "HEAD"]).filter(|b| !b.is_empty()).or_else(|| git(&["rev-parse", "--short", "HEAD"]).map(|h| format!("{h}（不在分支上）")))?;
    let dirty = git(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
    Some((branch, dirty))
}

/// 斜杠命令（Pith 自己的，不带插件前缀）
pub const COMMANDS: &[&str] = &["init"];

/// 这一句前面加的指示（`command` 是 `init` 这样的名字）
pub fn command_note(command: &str, project: Option<&Project>, t: &Templates, home_default: &Path) -> Option<String> {
    match (command, project) {
        ("init", Some(p)) => Some(format!("（站主用了 /init，但这段对话已经属于项目「{}」了：告诉他不用再起，要另起一个项目就开一段新对话。）", p.name)),
        ("init", None) => Some(init_note(t, home_default)),
        _ => None,
    }
}

fn init_note(t: &Templates, home_default: &Path) -> String {
    let kinds: Vec<String> = t
        .kinds()
        .iter()
        .map(|k| {
            let asks: Vec<String> = k.questions.iter().map(|q| format!("{}（{}）", q.ask, q.key)).collect();
            format!("{}（{}{}）：{}", k.id, k.name, if k.line.is_empty() { String::new() } else { format!("，{}", k.line) }, asks.join("；"))
        })
        .collect();
    format!(
        "（站主用了 /init：要起一个项目。先用 ask_user 给一张卡，一次问完：名字、英文短名（小写字母、数字、横线）、类型、放在哪（不说就是默认位置 {}/<短名>；把已有的文件夹挂成项目就写它的路径），和这种类型要问的几句——把你建议的写法直接写在卡上，让站主点头或改。站主答了再调 project_init。文件夹里已经有东西时 Pith 只挂上、一个文件不加。\n类型和要问的：\n{}）",
        home_default.display(),
        kinds.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;

    #[test]
    fn rules_prefer_claude_md_then_agents_md_and_truncate() {
        let dir = temp_dir("ctx-rules");
        assert!(rules(&dir).is_none());
        std::fs::write(dir.join("AGENTS.md"), "代理的规矩").unwrap();
        assert_eq!(rules(&dir).unwrap(), ("AGENTS.md", "代理的规矩".to_string()));
        std::fs::write(dir.join("CLAUDE.md"), "规".repeat(20_000)).unwrap();
        let (name, text) = rules(&dir).unwrap();
        assert_eq!(name, "CLAUDE.md");
        assert!(text.len() < RULES_MAX + 200 && text.contains("截掉了") && text.starts_with("规规"));
    }

    /// CLAUDE.md 是指到项目外面的软链接：不读进系统提示（换 AGENTS.md）；指到项目里的照读
    #[cfg(unix)]
    #[test]
    fn rules_do_not_follow_links_out_of_the_project() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("ctx-rules-link");
        let root = dir.join("p");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(dir.join("secret.md"), "紫色大象的密码").unwrap();
        symlink(dir.join("secret.md"), root.join("CLAUDE.md")).unwrap();
        assert!(rules(&root).is_none());
        std::fs::write(root.join("AGENTS.md"), "代理的规矩").unwrap();
        assert_eq!(rules(&root).unwrap().0, "AGENTS.md");
        std::fs::remove_file(root.join("CLAUDE.md")).unwrap();
        std::fs::write(root.join("docs/rules.md"), "项目里的规矩").unwrap();
        symlink(root.join("docs/rules.md"), root.join("CLAUDE.md")).unwrap();
        assert_eq!(rules(&root).unwrap(), ("CLAUDE.md", "项目里的规矩".to_string()));
    }
}
