//! 项目层的提示（源自 Peck 的 `harness/context.rs`，照 Pith 的分层改写，`decisions/0055`「系统提示怎么分层」）。
//!
//! - 系统提示的第三块（App 规矩 + 插件、角色之后，也打缓存断点）：项目名、类型、文件夹、项目根的 `CLAUDE.md`
//!   （没有读 `AGENTS.md`；最多 32 KB，超了截断并写明）。同一个项目的对话一样。
//! - 每句话前面的环境（不进系统提示，免得打穿缓存）：主文件夹、git 分支和有没有没提交的（有 `.git` 时）、暂存箱有几份、文件夹不在了。
//! - 斜杠命令（`/init`、`/handoff`、`/takeover`）：这一句前面加一段固定的指示，真正动手的是工具，规矩写在工具里。

use std::path::Path;

use super::init::{Kind, Templates};
use super::store::Project;

/// 项目规矩最多读这么多
pub const RULES_MAX: usize = 32 * 1024;

/// 项目根的规矩：`CLAUDE.md`，没有读 `AGENTS.md`。（文件名, 内容；超了截断并写明）
pub fn rules(root: &Path) -> Option<(&'static str, String)> {
    for name in ["CLAUDE.md", "AGENTS.md"] {
        let Ok(bytes) = std::fs::read(root.join(name)) else { continue };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if text.len() <= RULES_MAX {
            return Some((name, text));
        }
        let mut cut = RULES_MAX;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        let more = (text.len() - cut).div_ceil(1024);
        return Some((name, format!("{}\n\n（后面还有约 {more} KB，太长截掉了；要看全文请站主打开 {name}。）", &text[..cut])));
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
    s.push_str("你能读项目里的文件（list_directory、read_file、find_files、search_text；路径写相对主文件夹的，挂的文件夹写完整路径；引擎工具的 file 也能这样写），还不能改。");
    // 第 6 期有了改文件的工具以后，这里只提议重活
    if p.suggest_handoff {
        s.push_str("要改项目文件、要跑命令、要很久的活，先用 ask_user 一张卡提议交给外面的 Agent（选项如「交给 Claude Code」「先在这里说说」）；站主点了再照 /handoff 的做法调 handoff_write。");
    } else {
        s.push_str("要改项目文件的活，说清楚怎么做，交给站主；站主说交接再调 handoff_write。");
    }
    match rules(Path::new(&p.root)) {
        Some((name, text)) => s.push_str(&format!("\n\n项目的规矩（主文件夹里的 {name}，照着做；和 Pith 的规矩冲突时照 Pith 的）：\n\n{}", text.trim())),
        None if p.initialized => s.push_str("\n\n主文件夹里没有 CLAUDE.md。"),
        None => {}
    }
    s
}

/// 每句话前面的环境：主文件夹、git、暂存箱
pub fn env_note(p: &Project) -> String {
    let root = Path::new(&p.root);
    if !root.is_dir() {
        return format!("项目「{}」的主文件夹 {} 不在了", p.name, p.root);
    }
    let mut parts = vec![format!("项目「{}」，主文件夹 {}", p.name, p.root)];
    if let Some((branch, dirty)) = git_state(root) {
        parts.push(format!("git 在 {branch}{}", if dirty { "，有没提交的改动" } else { "，没有没提交的改动" }));
    }
    let n = inbox_count(root);
    if n > 0 {
        parts.push(format!("暂存箱（inbox/）里有 {n} 份"));
    }
    parts.join("；")
}

/// 只跑只读的 git 命令（不写锁）：（分支, 有没有没提交的）
fn git_state(root: &Path) -> Option<(String, bool)> {
    let git = |args: &[&str]| super::handoff::git(root, args);
    let branch = git(&["symbolic-ref", "--short", "-q", "HEAD"]).filter(|b| !b.is_empty()).or_else(|| git(&["rev-parse", "--short", "HEAD"]).map(|h| format!("{h}（不在分支上）")))?;
    let dirty = git(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
    Some((branch, dirty))
}

/// 暂存箱里有几份：`inbox/` 第一层的文件，不算藏起来的、整理过的（`organized/`）、写来源的同名 `.md`
pub fn inbox_count(root: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(root.join("inbox")) else { return 0 };
    let names: Vec<String> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
    names
        .iter()
        .filter(|n| {
            // 「报告.pdf.md」「报告.md」旁边有「报告.pdf」：是写来源的，不算一份
            let Some(stem) = n.strip_suffix(".md") else { return true };
            !names.iter().any(|o| o != *n && (o == stem || Path::new(o).file_stem().is_some_and(|s| s == stem)))
        })
        .count()
}

/// 斜杠命令（Pith 自己的，不带插件前缀）
pub const COMMANDS: &[&str] = &["init", "handoff", "takeover"];

/// 这一句前面加的指示（`command` 是 `init` 这样的名字）
pub fn command_note(command: &str, project: Option<&Project>, t: &Templates, home_default: &Path) -> Option<String> {
    let outside = |what: &str| format!("（站主用了 /{what}，但这段对话不在项目里：告诉他交接要在项目里做，提议用 /init 起一个项目，或把已有的文件夹挂成项目。不要调别的工具。）");
    match (command, project) {
        ("init", Some(p)) => Some(format!("（站主用了 /init，但这段对话已经属于项目「{}」了：告诉他不用再起，要另起一个项目就开一段新对话。）", p.name)),
        ("init", None) => Some(init_note(t, home_default)),
        ("handoff", None) => Some(outside("handoff")),
        ("handoff", Some(_)) => Some(
            "（站主用了 /handoff：把这件活交给外面的 Agent（Claude Code、Codex……）。先用 read_file 读 HANDOFF.md（有的话），要看的项目文件也读一读，再调 handoff_write：目标、用哪些文件和材料、要交回什么、怎样算做完（一条条、能核对）、约束；handoff 写改好的 HANDOFF.md 全文。站主这句没说交什么，就交这段对话前面谈定的活。不写对话摘要。）".into(),
        ),
        ("takeover", None) => Some(outside("takeover")),
        ("takeover", Some(_)) => Some("（站主用了 /takeover：调 takeover_read 接回交接单（站主写了编号就传那个编号），再对着「怎样算做完」一条条写：做到了 / 没做到 / 看不出，各附依据；最后一句说接下来做什么。）".into()),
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

    #[test]
    fn inbox_counts_files_but_not_sidecars_or_organized() {
        let dir = temp_dir("ctx-inbox");
        assert_eq!(inbox_count(&dir), 0);
        let inbox = dir.join("inbox");
        std::fs::create_dir_all(inbox.join("organized/2026-12-03")).unwrap();
        for f in ["报告.pdf", "报告.pdf.md", "数据.csv", "数据.md", "笔记.md", ".DS_Store"] {
            std::fs::write(inbox.join(f), "x").unwrap();
        }
        std::fs::write(inbox.join("organized/2026-12-03/旧.pdf"), "x").unwrap();
        assert_eq!(inbox_count(&dir), 3, "报告.pdf、数据.csv、笔记.md");
    }
}
