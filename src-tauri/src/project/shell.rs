//! `bash_run`（2.0.0 第 6 期，`decisions/0055`、`0056`）：项目里跑一条命令。源自 Peck 的 `harness/tools/bash.rs`，照 Pith 改写。
//!
//! 一条命令先过 `risk`：改历史、推送的直接拒；删整个项目、删 `.git`、删快照不拍的文件弹高危卡（允许 / 不要）。
//! 再进沙箱（`sandbox`）跑；只做 `git add`、`git commit` 的那一条能写 `.git`。被沙箱挡了（不是写 `.git`）弹卡问能不能出沙箱跑：
//! 不要 / 允许（这一条）/ 本次会话允许（这段对话以后都直接出沙箱，到 App 退出为止）。出了沙箱硬边界照旧（`sandbox::Mode::Outside`）。
//! 输出遮掉像密钥的，超过 16 KB 的落盘（`spill`）。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde_json::Value;

use super::read::Files;
use super::risk::{self, Kind};
use super::sandbox::{self, Fences, Mode, Ran};
use super::spill;
use crate::harness::AskCard;

pub const DEFAULT_TIMEOUT: u64 = 120;
pub const MAX_TIMEOUT: u64 = 600;

pub const NO: &str = "不要";
pub const YES: &str = "允许";
pub const SESSION: &str = "本次会话允许";

/// 「本次会话允许」出沙箱的对话（App 退出就忘）
static OUTSIDE: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub fn session_allowed(conv: &str) -> bool {
    OUTSIDE
        .lock()
        .ok()
        .and_then(|s| s.as_ref().map(|s| s.contains(conv)))
        .unwrap_or(false)
}

fn allow_session(conv: &str) {
    if let Ok(mut s) = OUTSIDE.lock() {
        s.get_or_insert_with(HashSet::new).insert(conv.to_string());
    }
}

/// 跑命令要的东西
pub struct Shell<'a> {
    pub files: &'a Files,
    pub fences: &'a Fences,
    /// 长输出落在哪（`数据目录/runs/<对话>`）
    pub spill: PathBuf,
    pub conversation: &'a str,
    pub cancel: &'a AtomicBool,
    /// 弹卡等站主：交回点的那一项（没答、问不了是 None）
    pub choose: &'a dyn Fn(&AskCard) -> Option<String>,
    /// 真要改文件之前（拍「之前」的快照）
    pub before_change: &'a dyn Fn(),
}

/// 项目的文件夹 → 沙箱的边界（数据目录、别的项目另给）
pub fn fences(files: &Files, data: &Path, sandbox_home: PathBuf, others: Vec<PathBuf>) -> Fences {
    let mut f = Fences::new(data, &super::home(), sandbox_home);
    for (p, writable) in &files.folders {
        f.readable.push(p.clone());
        // 「工」（2.0.0 第 7 期）：只能写划给它的几块，项目别处都只读
        if *writable && files.only.is_empty() {
            f.writable.push(p.clone())
        } else {
            f.read_only.push(p.clone())
        }
    }
    f.writable.extend(files.only.iter().cloned());
    f.others = others
        .into_iter()
        .filter(|o| {
            !files
                .folders
                .iter()
                .any(|(p, _)| p == o || p.starts_with(o) || o.starts_with(p))
        })
        .collect();
    f
}

/// 命令用的 HOME：系统临时目录里，一个项目一份（装依赖的缓存留在这里）
pub fn sandbox_home(project: &str) -> PathBuf {
    std::env::temp_dir()
        .join("pith-sandbox")
        .join(project)
        .join("home")
}

fn card(header: &str, question: String, options: &[(&str, &str)]) -> AskCard {
    AskCard::confirm(header, &question, options)
}

fn cwd_of(sh: &Shell, input: &Value) -> Result<PathBuf, String> {
    match input
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => Ok(sh.files.root.clone()),
        Some(raw) => {
            let p = sh.files.resolve(raw)?;
            if !p.is_dir() {
                return Err(format!("{raw} 不是文件夹。"));
            }
            Ok(p)
        }
    }
}

fn timeout_of(input: &Value) -> u64 {
    input
        .get("timeout")
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)))
        .unwrap_or(DEFAULT_TIMEOUT)
        .clamp(1, MAX_TIMEOUT)
}

/// 跑一条命令，交回给模型的文字（出错也是一段文字：`Err`）
pub fn bash_run(sh: &Shell, input: &Value) -> Result<String, String> {
    let command = input
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if command.is_empty() {
        return Err("command 是空的。".into());
    }
    let cwd = cwd_of(sh, input)?;
    let timeout = Duration::from_secs(timeout_of(input));
    let roots: Vec<PathBuf> = sh.files.folders.iter().map(|(p, _)| p.clone()).collect();
    let main = sh.files.root.clone();
    let ignored = move |p: &Path| super::undo::ignored(&main, p);
    let risks = risk::assess(
        command,
        &risk::Scope {
            cwd: &cwd,
            folders: &roots,
            ignored: &ignored,
        },
    );
    if let Some(r) = risks.iter().find(|r| r.kind == Kind::History) {
        return Err(format!(
            "这条命令会推送或改 Git 的历史（{}），项目里不让做。提交只能 `git add` 加 `git commit`；推送请站主自己做。",
            r.segment
        ));
    }
    if let Some(r) = risks.iter().find(|r| r.kind == Kind::Wipe) {
        let q = format!(
            "要跑 `{}`：会删掉整个项目、它的 .git，或快照里没有的文件，删了撤销不回来。",
            r.segment
        );
        if (sh.choose)(&card(
            "删除",
            q,
            &[(YES, "照这条命令删"), (NO, "不跑这条命令")],
        ))
        .as_deref()
            != Some(YES)
        {
            return Err(
                "站主没让跑：这条命令会删掉撤销不回来的东西。换个办法，或者请站主自己删。".into(),
            );
        }
    }
    // 「工」（划了范围的）不提交、不出沙箱
    let crew = !sh.files.only.is_empty();
    let commit = !crew && risk::plain_commit(command);
    let outside = !crew && session_allowed(sh.conversation);
    let mode = if outside {
        Mode::Outside
    } else if commit {
        Mode::Commit
    } else {
        Mode::Project
    };
    (sh.before_change)();
    let mut ran = sandbox::run(sh.fences, command, &cwd, mode, timeout, sh.cancel)?;
    let mut note = if outside {
        "（这段对话里站主允许了出沙箱跑。）\n".to_string()
    } else {
        String::new()
    };
    if mode != Mode::Outside && ran.denied() {
        if crew {
            note.push_str("（沙箱挡了：「工」的命令只能写划给你的几块。要写别处、要提交，在报告里说。）\n");
        } else if ran.denied_git() {
            note.push_str(
                "（沙箱挡了写 .git：项目里只能 `git add` 加 `git commit`，单独成一条命令。）\n",
            );
        } else {
            let q = format!(
                "`{}` 在沙箱里被挡了（要写项目文件夹以外的地方）。出沙箱跑吗？Pith 的数据、Zotero、.git、凭据照样碰不到。",
                spill::head(command, 300)
            );
            match (sh.choose)(&card(
                "出沙箱",
                q,
                &[
                    (NO, "不跑"),
                    (YES, "这一条出沙箱跑"),
                    (SESSION, "这段对话里的命令都出沙箱跑"),
                ],
            ))
            .as_deref()
            {
                Some(YES) => {
                    ran =
                        sandbox::run(sh.fences, command, &cwd, Mode::Outside, timeout, sh.cancel)?;
                    note.push_str("（站主允许了这一条出沙箱跑。）\n");
                }
                Some(SESSION) => {
                    allow_session(sh.conversation);
                    ran =
                        sandbox::run(sh.fences, command, &cwd, Mode::Outside, timeout, sh.cancel)?;
                    note.push_str("（站主允许了这段对话里的命令出沙箱跑。）\n");
                }
                _ => note
                    .push_str("（站主没让出沙箱：别再试同样的写法，换个只写项目文件夹的办法。）\n"),
            }
        }
    }
    Ok(shape(sh, command, &cwd, &ran, &note))
}

fn shape(sh: &Shell, command: &str, cwd: &Path, ran: &Ran, note: &str) -> String {
    let status = if ran.cancelled {
        "站主点了停，命令结束了".to_string()
    } else if ran.timed_out {
        format!("超时（{} 秒），命令结束了", ran.duration.as_secs())
    } else {
        match ran.exit_code {
            Some(0) => "退出码 0".into(),
            Some(c) => format!("退出码 {c}"),
            None => "被信号结束".into(),
        }
    };
    let failed = ran.exit_code != Some(0);
    let clean = spill::redact(&ran.output);
    let (body, _) = spill::shape(&sh.spill, "bash", &clean, failed);
    let place = if cwd == sh.files.root {
        String::new()
    } else {
        format!("（在 {}）", sh.files.rel(cwd))
    };
    let body = if body.trim().is_empty() {
        "（没有输出）".to_string()
    } else {
        body
    };
    format!(
        "$ {}{place}\n{note}{status}，{:.1} 秒\n{body}",
        spill::head(command, 2000),
        ran.duration.as_secs_f64()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    struct Fix {
        _data: crate::db::tests::TempDir,
        _proj: crate::db::tests::TempDir,
        _other: crate::db::tests::TempDir,
        _home: crate::db::tests::TempDir,
        data: PathBuf,
        files: Files,
        fences: Fences,
        other: PathBuf,
    }

    fn fix(name: &str) -> Fix {
        let data_dir = crate::db::tests::temp_dir(&format!("{name}-data"));
        let proj = crate::db::tests::temp_dir(&format!("{name}-proj"));
        let other = crate::db::tests::temp_dir(&format!("{name}-other"));
        let data = data_dir.canonicalize().unwrap();
        let root = proj.canonicalize().unwrap();
        let other_root = other.canonicalize().unwrap();
        let home = crate::db::tests::temp_dir(&format!("{name}-home"));
        let files = Files::new(vec![(root, true)]);
        let fences = fences(&files, &data, home.join("home"), vec![other_root.clone()]);
        Fix {
            _data: data_dir,
            _proj: proj,
            _other: other,
            _home: home,
            data,
            files,
            fences,
            other: other_root,
        }
    }

    fn run(f: &Fix, conv: &str, command: &str, answer: Option<&str>) -> Result<String, String> {
        let cancel = AtomicBool::new(false);
        let asked = std::cell::Cell::new(0);
        let choose = |_: &AskCard| {
            asked.set(asked.get() + 1);
            answer.map(str::to_string)
        };
        let sh = Shell {
            files: &f.files,
            fences: &f.fences,
            spill: spill::dir(&f.data, conv),
            conversation: conv,
            cancel: &cancel,
            choose: &choose,
            before_change: &|| {},
        };
        bash_run(
            &sh,
            &serde_json::json!({ "command": command, "timeout": 20 }),
        )
    }

    #[test]
    fn commands_run_in_the_project_and_cannot_write_outside() {
        if !cfg!(target_os = "macos") {
            return;
        }
        let f = fix("sh1");
        let out = run(&f, "c1", "echo hi > made.txt && cat made.txt", None).unwrap();
        assert!(out.contains("退出码 0") && out.contains("hi"), "{out}");
        assert!(f.files.root.join("made.txt").exists());
        let target = f.other.join("x.txt");
        let out = run(
            &f,
            "c1",
            &format!("echo no > '{}'", target.display()),
            Some(NO),
        )
        .unwrap();
        assert!(
            !target.exists() && out.contains("没让出沙箱"),
            "别的项目写不了：{out}"
        );
        let data_file = f.data.join("leak.txt");
        let out = run(
            &f,
            "c1",
            &format!("echo no > '{}'", data_file.display()),
            Some(YES),
        )
        .unwrap();
        assert!(!data_file.exists(), "数据目录出了沙箱也写不了：{out}");
    }

    #[test]
    fn zotero_and_the_rest_of_home_stay_out_of_reach_even_outside() {
        if !cfg!(target_os = "macos") {
            return;
        }
        let f = fix("sh4");
        // 假的家目录（在系统临时目录里）：Zotero 照真的规矩封着
        let fake = crate::db::tests::temp_dir("sh4-home");
        let fake = fake.canonicalize().unwrap();
        std::fs::create_dir_all(fake.join("Zotero")).unwrap();
        std::fs::write(fake.join("Zotero/zotero.sqlite"), "db").unwrap();
        let mut fences = Fences::new(&f.data, &fake, fake.join("sbhome"));
        fences.writable.push(f.files.root.clone());
        fences.readable.push(f.files.root.clone());
        let cancel = AtomicBool::new(false);
        let choose = |_: &AskCard| Some(YES.to_string());
        let sh = Shell {
            files: &f.files,
            fences: &fences,
            spill: spill::dir(&f.data, "c4"),
            conversation: "c4",
            cancel: &cancel,
            choose: &choose,
            before_change: &|| {},
        };
        let z = fake.join("Zotero/zotero.sqlite");
        bash_run(&sh, &serde_json::json!({ "command": format!("echo x > '{}'; cat '{}'", z.display(), z.display()) })).unwrap();
        assert_eq!(
            std::fs::read_to_string(&z).unwrap(),
            "db",
            "Zotero 出了沙箱也写不了"
        );
        // 真的家目录里项目以外的地方：沙箱里写不了
        let probe =
            super::super::home().join(format!(".pith-sandbox-probe-{}", std::process::id()));
        let out = run(
            &f,
            "c4b",
            &format!("echo x > '{}'", probe.display()),
            Some(NO),
        )
        .unwrap();
        let leaked = probe.exists();
        let _ = std::fs::remove_file(&probe);
        assert!(!leaked, "家目录别处写不了：{out}");
    }

    #[test]
    fn plain_commits_work_and_other_git_writes_are_fenced() {
        if !cfg!(target_os = "macos") || !crate::project::undo::available() {
            return;
        }
        let f = fix("sh5");
        let root = &f.files.root;
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .current_dir(root)
                .args(args)
                .output()
                .unwrap()
        };
        git(&["init", "-q"]);
        git(&["config", "user.name", "T"]);
        git(&["config", "user.email", "t@example.invalid"]);
        git(&["config", "commit.gpgsign", "false"]);
        std::fs::write(root.join("a.txt"), "a").unwrap();
        let out = run(&f, "c5", "git add -A && git commit -q -m first", None).unwrap();
        assert!(out.contains("退出码 0"), "{out}");
        assert_eq!(
            String::from_utf8_lossy(&git(&["log", "--format=%s"]).stdout).trim(),
            "first"
        );
        let out = run(&f, "c5", "echo x > .git/hooks/pre-commit", Some(YES)).unwrap();
        assert!(
            !root.join(".git/hooks/pre-commit").exists() && out.contains(".git"),
            "{out}"
        );
        let out = run(&f, "c5", "git config user.name Z", Some(YES)).unwrap();
        assert!(
            String::from_utf8_lossy(&git(&["config", "user.name"]).stdout).trim() == "T",
            "{out}"
        );
        let out = run(&f, "c5", "env", None).unwrap();
        let leaked: Vec<&str> = out
            .lines()
            .filter_map(|l| l.split_once('=').map(|(k, _)| k))
            .filter(|k| *k != "PITH_SANDBOX" && sandbox::looks_secret(k))
            .collect();
        assert!(leaked.is_empty(), "像密钥的变量不进命令：{leaked:?}");
    }

    #[test]
    fn pushes_and_history_are_refused_and_wipes_ask_first() {
        let f = fix("sh2");
        assert!(
            run(&f, "c2", "git push origin main", Some(YES))
                .unwrap_err()
                .contains("推送")
        );
        assert!(
            run(&f, "c2", "git reset --hard HEAD~1", Some(YES))
                .unwrap_err()
                .contains("历史")
        );
        std::fs::write(f.files.root.join("keep.txt"), "k").unwrap();
        assert!(
            run(&f, "c2", "rm -rf *", Some(NO))
                .unwrap_err()
                .contains("没让跑")
        );
        assert!(f.files.root.join("keep.txt").exists());
    }

    #[test]
    fn timeouts_end_the_whole_process_group() {
        if !cfg!(unix) {
            return;
        }
        let f = fix("sh3");
        let cancel = AtomicBool::new(false);
        let choose = |_: &AskCard| None;
        let sh = Shell {
            files: &f.files,
            fences: &f.fences,
            spill: spill::dir(&f.data, "c3"),
            conversation: "c3",
            cancel: &cancel,
            choose: &choose,
            before_change: &|| {},
        };
        let marker = format!("pith-sleep-{}", std::process::id());
        let out = bash_run(&sh, &serde_json::json!({ "command": format!("(sleep 30; echo {marker}) & sleep 30"), "timeout": 1 })).unwrap();
        assert!(out.contains("超时"), "{out}");
        std::thread::sleep(Duration::from_millis(300));
        let ps = std::process::Command::new("/bin/ps")
            .args(["-ax", "-o", "command"])
            .output()
            .unwrap();
        assert!(
            !String::from_utf8_lossy(&ps.stdout).contains(&marker),
            "后台的子进程也结束了"
        );
    }

    #[test]
    fn session_allowance_is_remembered_per_conversation() {
        assert!(!session_allowed("c-x"));
        allow_session("c-x");
        assert!(session_allowed("c-x") && !session_allowed("c-y"));
    }
}
