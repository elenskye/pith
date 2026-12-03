//! 交接（2.0.0 第 3 期，`decisions/0055`）：`/handoff` 交给外面的 Agent（Claude Code、Codex……），做完 `/takeover` 接回来。
//!
//! - `handoff_write`：程序定编号、写 `tasks/<三位编号>-<短名>/TASK.md`（`defaults/handoff/TASK.md`），原子地换掉 `HANDOFF.md`
//!   （这一回必须读过它、读过以后没变）。交接单只有模型填的五项，不写对话摘要。
//!   挂上的项目：已经有 `HANDOFF.md` 才更新，没有不建；八条规矩直接写进交接单（它没有 Pith 写的 `CLAUDE.md`）。
//! - `takeover_read`：读 `REPORT.md`、交接单原文、`HANDOFF.md`、Git 改了什么（只跑只读的 git）或没有 Git 时改过的文件；
//!   `REPORT.md` 种进项目引用的第一个知识库（没引用就进「暂存箱」），再接一次是更新同一份。别的产出列给站主，点了才种。
//! - Pith 不启动任何 CLI，不读它们的会话记录。

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::read::{Files, Mark};
use super::store::Project;
use crate::common::err;

/// 给外面 Agent 的八条规矩（`decisions/0053`）：三种类型的 `CLAUDE.md` 模板（`{{rules}}`）和挂上项目的交接单都用这一份
pub const RULES: &str = include_str!("../../defaults/handoff/RULES.md");
const TASK: &str = include_str!("../../defaults/handoff/TASK.md");
pub const HANDOFF: &str = "HANDOFF.md";
/// 交回来的东西读多少给模型
const SHOW_MAX: usize = 32 * 1024;
const LIST_MAX: usize = 50;

/// 项目工具交回的：给模型看的文字，和回答下面的一张卡（交出去、接回来）
#[derive(Debug, Default)]
pub struct Said {
    pub text: String,
    pub card: Option<Value>,
    /// 给能看图的模型的图（`read_notebook` 的输出图）
    pub images: Vec<crate::gateway::images::Image>,
}

/// 一张交接单（`project_tasks`）
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub number: i64,
    pub title: String,
    /// `tasks/007-short-name`
    pub dir: String,
    pub base_commit: Option<String>,
    pub handed_at: String,
    pub taken_at: Option<String>,
    pub report_material: Option<String>,
}

fn project_id(c: &Connection, uid: &str) -> Result<i64, String> {
    c.query_row("SELECT id FROM projects WHERE uid = ?1", [uid], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| "这个项目不在了。".into())
}

const TASK_COLUMNS: &str = "number, title, dir, base_commit, handed_at, taken_at, report_material";

fn task_row(r: &rusqlite::Row) -> rusqlite::Result<Task> {
    Ok(Task { number: r.get(0)?, title: r.get(1)?, dir: r.get(2)?, base_commit: r.get(3)?, handed_at: r.get(4)?, taken_at: r.get(5)?, report_material: r.get(6)? })
}

/// 这个项目的交接单（编号从小到大）
pub fn tasks(c: &Connection, project: &str) -> Result<Vec<Task>, String> {
    let id = project_id(c, project)?;
    let mut st = c.prepare(&format!("SELECT {TASK_COLUMNS} FROM project_tasks WHERE project_id = ?1 ORDER BY number")).map_err(err)?;
    st.query_map([id], task_row).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)
}

/// 下一张的编号：库里记的和 `tasks/` 里已有的文件夹（`007-…`）都算，接着排
pub fn next_number(c: &Connection, project: &str, root: &Path) -> Result<i64, String> {
    let id = project_id(c, project)?;
    let in_db: i64 = c.query_row("SELECT COALESCE(MAX(number), 0) FROM project_tasks WHERE project_id = ?1", [id], |r| r.get(0)).map_err(err)?;
    let on_disk = std::fs::read_dir(root.join("tasks"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<i64>().ok()
        })
        .max()
        .unwrap_or(0);
    Ok(in_db.max(on_disk) + 1)
}

/// 只读的 git（不写锁）：成功时交回去掉首尾空白的输出
pub fn git(root: &Path, args: &[&str]) -> Option<String> {
    if !root.join(".git").exists() {
        return None;
    }
    std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn str_of<'a>(input: &'a Value, k: &str) -> &'a str {
    input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("")
}

/// 字符串或字符串数组 → 几行（`numbered`：1. 2. 3.；不然 - ）
fn lines_of(input: &Value, k: &str, numbered: bool) -> String {
    let items: Vec<String> = match input.get(k) {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect(),
        Some(Value::String(s)) if !s.trim().is_empty() => {
            let s = s.trim();
            // 一段话原样；一行一条的照样编号
            if !s.contains('\n') {
                return if numbered { format!("1. {s}") } else { s.to_string() };
            }
            s.lines().map(|l| l.trim().trim_start_matches(['-', '*']).trim().to_string()).filter(|l| !l.is_empty()).collect()
        }
        _ => vec![],
    };
    items.iter().enumerate().map(|(i, s)| if numbered { format!("{}. {s}", i + 1) } else { format!("- {s}") }).collect::<Vec<_>>().join("\n")
}

/// 模型把 read_file 的行号一起抄进来了（大半行是「   12\t…」）
fn has_line_numbers(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let numbered = lines.iter().filter(|l| l.split_once('\t').is_some_and(|(n, _)| !n.trim().is_empty() && n.trim().chars().all(|c| c.is_ascii_digit()))).count();
    lines.len() >= 2 && numbered * 2 > lines.len()
}

/// 原子地写：同一个文件夹里先写临时文件，再改名换上
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("路径不对。")?;
    let tmp = dir.join(format!(".{}.pith-{}", path.file_name().and_then(|n| n.to_str()).unwrap_or("file"), std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| format!("写不进 {}：{e}", dir.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("换不了 {}：{e}", path.display())
    })
}

/// 给外面 Agent 的 `pith` 用法（第 4 期）：写过骨架的项目有 `skills/pith/SKILL.md`，交接单里只提一句
const PITH_SHORT: &str = "## 查站主的知识库\n\n用 `pith` 命令（只读），用法在 `skills/pith/SKILL.md`，或者跑 `pith skill`。报告里用到知识库的话，句子后面写段落编号，如 [P123]。\n";
/// 挂上的项目没有 `skills/pith/`：常用的几条写进交接单
const PITH_LONG: &str = "## 查站主的知识库\n\n这台机器上有 `pith` 命令（只读，只看得到这个项目引用的知识库）：\n\n- `pith kb find \"<问句>\"`：找段落，每段带编号 [P123]；\n- `pith kb read P123`：读这一段和上下文；`pith kb file M12`：原件拿进 `materials/`；\n- 找到值得留的资料：`pith inbox add <文件> --source \"<来源>\"`。\n\n报告里用到知识库的话，句子后面写段落编号，如 [P123]。跑 `pith skill` 看全部用法。\n";

/// `skills/pith/SKILL.md` 没有就写上（`skills/` 得是项目里真的文件夹）。写了是 true
pub fn add_skill(root: &Path) -> bool {
    let skills = root.join("skills");
    let real = std::fs::symlink_metadata(&skills).is_ok_and(|m| m.is_dir());
    let at = skills.join("pith/SKILL.md");
    if !real || std::fs::symlink_metadata(&at).is_ok() {
        return false;
    }
    std::fs::create_dir_all(skills.join("pith")).is_ok() && std::fs::write(&at, crate::cli::SKILL).is_ok()
}

/// `handoff_write`：写交接单、换 `HANDOFF.md`、记一笔
pub fn write(c: &Connection, p: &Project, files: &Files, input: &Value, now: &str) -> Result<Said, String> {
    let title = str_of(input, "title");
    let goal = str_of(input, "goal");
    let deliverables = lines_of(input, "deliverables", false);
    let done = lines_of(input, "done", true);
    let missing: Vec<&str> = [("title", title.is_empty()), ("goal", goal.is_empty()), ("deliverables", deliverables.is_empty()), ("done", done.is_empty())].iter().filter(|(_, m)| *m).map(|(k, _)| *k).collect();
    if !missing.is_empty() {
        return Err(format!("交接单缺 {}。", missing.join("、")));
    }
    let root = files.root.clone();
    // HANDOFF.md：有的话必须这一回读过、读过以后没变；挂上的项目没有就不建
    let new_handoff = input.get("handoff").and_then(Value::as_str).unwrap_or("");
    let handoff_at = root.join(HANDOFF);
    let exists = std::fs::symlink_metadata(&handoff_at).is_ok();
    let handoff = if exists {
        let real = files.resolve(HANDOFF).map_err(|_| "HANDOFF.md 指到项目外面了，不改它。".to_string())?;
        let read = files.read_mark(&real).ok_or("这一回还没读过 HANDOFF.md：先用 read_file 读它，再写交接单。")?;
        if Mark::now(&real).as_ref() != Some(&read) {
            return Err("HANDOFF.md 在你读过以后变了：再读一遍，照现在的样子改。".into());
        }
        if new_handoff.trim().is_empty() {
            return Err("要写新的 HANDOFF.md 全文（handoff）：现状、这张交接单交给了谁、下一步。".into());
        }
        Some(real)
    } else if p.initialized && !new_handoff.trim().is_empty() {
        Some(handoff_at)
    } else {
        None
    };
    if handoff.is_some() && has_line_numbers(new_handoff) {
        return Err("handoff 里带着 read_file 的行号：去掉每行前面的行号再写。".into());
    }

    let number = next_number(c, &p.uid, &root)?;
    let slug = {
        let s = super::init::guess_slug(if str_of(input, "slug").is_empty() { title } else { str_of(input, "slug") });
        let s: String = s.chars().take(40).collect::<String>().trim_end_matches('-').to_string();
        if s.is_empty() { "task".to_string() } else { s }
    };
    let dir = format!("tasks/{number:03}-{slug}");
    let git_project = root.join(".git").exists();
    let mut vars: BTreeMap<String, String> = BTreeMap::new();
    let mut put = |k: &str, v: String| {
        vars.insert(k.into(), v);
    };
    put("number", format!("{number:03}"));
    put("title", title.to_string());
    put("project", p.name.clone());
    put("date", now.get(..10).unwrap_or(now).to_string());
    put("dir", dir.clone());
    put("goal", goal.to_string());
    put("inputs", Some(lines_of(input, "inputs", false)).filter(|s| !s.is_empty()).unwrap_or_else(|| "没有指定；先看 `HANDOFF.md` 和项目里现有的文件。".into()));
    put("deliverables", deliverables);
    put("done", done);
    put("constraints", Some(lines_of(input, "constraints", false)).filter(|s| !s.is_empty()).unwrap_or_else(|| "没有另外的；照项目的规矩。".into()));
    let has_handoff = handoff.is_some() || exists;
    // 写过骨架的项目：`skills/pith/SKILL.md` 没有就补上（第 4 期以前起的项目）
    let skill_added = p.initialized && add_skill(&root);
    if p.initialized {
        put("intro", "先读项目根的 `CLAUDE.md`（规矩，含给外面 Agent 的八条）和 `HANDOFF.md`（现在到哪），再照这张单子做。".into());
        put("extra", format!("\n{PITH_SHORT}"));
    } else {
        put("intro", format!("先读完这张单子（规矩在下面「规矩」一节）{}，再动手。", if has_handoff { "和项目根的 `HANDOFF.md`" } else { "" }));
        // 这类项目没有 skills/pith/：用法写在单子里
        put("extra", format!("\n## 规矩\n\n{}\n\n{PITH_LONG}", RULES.trim_end()));
    }
    put("last", format!("{}{}", if has_handoff { "更新 `HANDOFF.md`" } else { "这个项目没有 `HANDOFF.md`，不用建" }, if git_project { "；提交（提交信息英文一行），不 push。" } else { "。" }));
    let text = super::init::render(TASK, &vars);

    let task_dir = root.join(&dir);
    std::fs::create_dir_all(task_dir.parent().unwrap_or(&root)).map_err(|e| format!("建不了 tasks/：{e}"))?;
    std::fs::create_dir(&task_dir).map_err(|e| format!("建不了 {dir}：{e}"))?;
    if let Err(e) = std::fs::write(task_dir.join("TASK.md"), &text) {
        let _ = std::fs::remove_dir_all(&task_dir);
        return Err(format!("写不进 {dir}/TASK.md：{e}"));
    }
    if let Some(path) = &handoff {
        let body = if new_handoff.ends_with('\n') { new_handoff.to_string() } else { format!("{new_handoff}\n") };
        if let Err(e) = write_atomic(path, &body) {
            let _ = std::fs::remove_dir_all(&task_dir);
            return Err(e);
        }
        if let Ok(real) = path.canonicalize() {
            files.remember(&real, body.as_bytes());
        }
    }
    let base = git(&root, &["rev-parse", "HEAD"]).filter(|h| !h.is_empty());
    c.execute(
        "INSERT INTO project_tasks (project_id, number, title, dir, base_commit, handed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![project_id(c, &p.uid)?, number, title, dir, base, now],
    )
    .map_err(err)?;

    let skill_said = if skill_added { "；补上了 skills/pith/SKILL.md（外面的 Agent 查知识库的用法）" } else { "" };
    let handoff_said = match (&handoff, exists) {
        (Some(_), true) => "HANDOFF.md 换好了",
        (Some(_), false) => "HANDOFF.md 建好了",
        (None, _) => "这个项目没有 HANDOFF.md，没建",
    };
    let text = format!(
        "交接单 {number:03} 写好了：{dir}/TASK.md；{handoff_said}{skill_said}。站主在 Claude Code（或别的 Agent）里打开 {} 让它照 {dir}/TASK.md 做；做完回 Pith 打 /takeover。用一两句告诉站主交了什么，不要复述交接单。",
        root.display()
    );
    let card = json!({ "kind": "handoff", "project": p.uid, "number": number, "title": title, "dir": dir, "path": task_dir.to_string_lossy() });
    Ok(Said {
        text,
        card: Some(card),
        ..Default::default()
    })
}

/// 读一个文件给模型看（太长截断、写明）
fn show(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if text.len() <= SHOW_MAX {
        return Some(text);
    }
    let mut cut = SHOW_MAX;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    Some(format!("{}\n（后面还有 {} KB 没显示；要看用 read_file）", &text[..cut], (text.len() - cut).div_ceil(1024)))
}

fn first_lines(text: &str, n: usize) -> String {
    let total = text.lines().count();
    let mut out = text.lines().take(n).collect::<Vec<_>>().join("\n");
    if total > n {
        let _ = write!(out, "\n（还有 {} 行）", total - n);
    }
    out
}

/// 报告种进哪个库：项目引用的第一个还在的库，不然「暂存箱」（没有就建）
fn report_kb(c: &Connection, p: &Project, now: &str) -> Result<(String, String), String> {
    for uid in &p.kbs {
        if let Some(name) = c.query_row("SELECT name FROM knowledge_bases WHERE uid = ?1", [uid], |r| r.get::<_, String>(0)).optional().map_err(err)? {
            return Ok((uid.clone(), name));
        }
    }
    let uid = crate::kb::store::inbox_ensure(c, now)?;
    Ok((uid, crate::kb::store::INBOX.into()))
}

/// `takeover_read`：把交回来的一起交给模型；`REPORT.md` 种进知识库。交回（给模型看的文字和卡, 种了没有）
pub fn take(c: &Connection, data: &Path, p: &Project, files: &Files, input: &Value, now: &str) -> Result<(Said, bool), String> {
    let root = files.root.clone();
    let all = tasks(c, &p.uid)?;
    let wanted = input.get("number").and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches('0').parse().ok())));
    let task = match wanted {
        Some(n) => all.iter().find(|t| t.number == n).cloned().ok_or_else(|| format!("这个项目没有交接单 {n:03}。"))?,
        None => match all.iter().rev().find(|t| t.taken_at.is_none()) {
            Some(t) => t.clone(),
            None => {
                return Err(match all.last() {
                    Some(t) => format!("没有还没接回的交接单；要再看一张就写它的编号（最近的是 {:03}「{}」）。", t.number, t.title),
                    None => "这个项目还没有交出去过交接单（/handoff）。".into(),
                });
            }
        },
    };
    let task_dir = root.join(&task.dir);
    if !task_dir.is_dir() {
        return Err(format!("{} 不在了（被挪走或删了）。", task.dir));
    }
    let mut text = format!("# 交接单 {:03}「{}」交回来了\n\n交出去的时间：{}。\n", task.number, task.title, task.handed_at);

    let _ = write!(text, "\n## 交接单原文（{}/TASK.md）\n\n{}\n", task.dir, show(&task_dir.join("TASK.md")).unwrap_or_else(|| "（TASK.md 不在了）".into()).trim());
    let report_path = task_dir.join("REPORT.md");
    let report = show(&report_path);
    let _ = write!(text, "\n## REPORT.md\n\n{}\n", report.as_deref().map(str::trim).unwrap_or("（还没有 REPORT.md：外面的 Agent 可能还没做完。）"));
    match show(&root.join(HANDOFF)) {
        Some(h) => {
            let _ = write!(text, "\n## HANDOFF.md（现在的）\n\n{}\n", h.trim());
        }
        None => text.push_str("\n## HANDOFF.md\n\n（没有）\n"),
    }

    // 改了什么：有 Git 看提交和 --stat，没有看交出去以后改过的文件
    if root.join(".git").exists() {
        text.push_str("\n## Git\n\n");
        match task.base_commit.as_deref() {
            Some(base) => {
                let range = format!("{base}..HEAD");
                let log = git(&root, &["log", "--oneline", "--no-decorate", &range]).unwrap_or_default();
                let stat = git(&root, &["diff", "--stat", &range]).unwrap_or_default();
                let _ = write!(text, "交出去时在 {}。\n\n之后的提交：\n{}\n\n改了的文件：\n{}\n", &base[..base.len().min(10)], if log.is_empty() { "（没有新提交）".into() } else { first_lines(&log, LIST_MAX) }, if stat.is_empty() { "（没有）".into() } else { first_lines(&stat, LIST_MAX) });
            }
            None => {
                let log = git(&root, &["log", "--oneline", "--no-decorate", "-20"]).unwrap_or_default();
                let _ = write!(text, "交出去时还没有提交。现在的提交：\n{}\n", if log.is_empty() { "（没有）".into() } else { log });
            }
        }
        let status = git(&root, &["status", "--porcelain"]).unwrap_or_default();
        let _ = write!(text, "\n没提交的：\n{}\n", if status.is_empty() { "（没有）".into() } else { first_lines(&status, LIST_MAX) });
    } else {
        let since: i64 = c.query_row("SELECT CAST(strftime('%s', ?1) AS INTEGER)", [&task.handed_at], |r| r.get(0)).unwrap_or(0);
        let mut changed: Vec<(std::time::SystemTime, String)> = super::read::walker(&root, None)
            .build()
            .flatten()
            .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
            .filter_map(|e| {
                let m = e.metadata().ok()?.modified().ok()?;
                let secs = m.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
                (secs >= since).then(|| (m, files.rel(e.path())))
            })
            .collect();
        changed.sort_by(|a, b| b.0.cmp(&a.0));
        let n = changed.len();
        let mut list = changed.iter().take(LIST_MAX).map(|(_, p)| format!("- {p}")).collect::<Vec<_>>().join("\n");
        if n > LIST_MAX {
            let _ = write!(list, "\n（还有 {} 个）", n - LIST_MAX);
        }
        let _ = write!(text, "\n## 交出去以后改过的文件（这个项目不用 Git）\n\n{}\n", if n == 0 { "（没有）".into() } else { list });
    }

    // 产出：交接单文件夹里 TASK.md、REPORT.md 以外的
    let outputs: Vec<(String, PathBuf)> = super::read::walker(&task_dir, None)
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()) && !(e.depth() == 1 && matches!(e.file_name().to_str(), Some("TASK.md" | "REPORT.md"))))
        .take(LIST_MAX)
        .map(|e| (files.rel(e.path()), e.into_path()))
        .collect();
    if !outputs.is_empty() {
        let _ = write!(text, "\n## 交接单文件夹里交回的文件\n\n{}\n（列在回答下面，站主点「种进来」才进知识库）\n", outputs.iter().map(|(r, _)| format!("- {r}")).collect::<Vec<_>>().join("\n"));
    }

    // REPORT.md 种进知识库；再接一次是更新同一份
    let mut planted = None;
    if report.is_some() {
        let (kb_uid, kb_name) = report_kb(c, p, now)?;
        let read = crate::kb::files::read(&report_path)?;
        crate::kb::files::store_at(data).put(&read.bytes, &read.ext)?;
        let got = crate::kb::files::plant(c, data, &read, &kb_uid, now)?;
        if let Some(e) = &got.error {
            return Err(format!("REPORT.md 没种进知识库：{e}"));
        }
        let material = got.material.as_ref().map(|m| m.uid.clone());
        c.execute(
            "UPDATE project_tasks SET taken_at = ?3, report_material = ?4 WHERE project_id = ?1 AND number = ?2",
            params![project_id(c, &p.uid)?, task.number, now, material],
        )
        .map_err(err)?;
        let how = match got.status.as_str() {
            "new" => "种进了",
            "updated" => "更新了",
            _ => "已经在",
        };
        let _ = write!(text, "\nREPORT.md {how}知识库「{kb_name}」。\n");
        planted = Some(json!({ "status": got.status, "kb": kb_name, "kbUid": kb_uid, "material": material }));
    }
    text.push_str("\n对着「怎样算做完」一条条写：做到了 / 没做到 / 看不出，各附依据（报告里的哪句、哪个提交或文件）。报告说做到、但改动里看不到的，写「看不出」。最后一句说接下来做什么。");
    let card = json!({
        "kind": "takeover",
        "project": p.uid,
        "number": task.number,
        "title": task.title,
        "dir": task.dir,
        "path": task_dir.to_string_lossy(),
        "report": planted,
        "outputs": outputs.iter().map(|(r, p)| json!({ "name": r, "path": p.to_string_lossy() })).collect::<Vec<_>>(),
    });
    let did_plant = planted.is_some();
    Ok((
        Said {
            text,
            card: Some(card),
            ..Default::default()
        },
        did_plant,
    ))
}
