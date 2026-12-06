//! `bash_run`（2.0.0 第 6 期，`decisions/0055`、`0056`）：项目里跑一条命令。源自 Peck 的 `harness/tools/bash.rs`，照 Pith 改写。
//!
//! 一条命令先过 `risk`：改历史、推送、在沙箱外起进程的直接拒；删整个项目、删 `.git`、删快照不拍的文件、看不出删哪些的弹高危卡
//! （允许 / 不要）。再进沙箱（`sandbox`）跑。被沙箱挡了（不是写 `.git`）弹卡问能不能出沙箱跑：
//! 不要 / 允许（这一条，整条重跑）/ 本次会话允许（这段对话以后都直接出沙箱，到 App 退出为止）。出了沙箱硬边界照旧
//! （`sandbox::Mode::Outside`），删项目外面的东西也要先问。同一条命令这一回里被站主拒过，不再弹第二次。
//!
//! **提交**：整条只有 `git add`、`git commit` 这几样的（`risk::commit_plan`）不交给 shell，Pith 自己一步步起（[`run_plan`]）：
//! 能写 `.git`，不跑项目的钩子（`core.hooksPath=/dev/null`），提交说明经 stdin 喂给 `git commit -F -`。
//!
//! 输出遮掉像密钥的，超过 16 KB 的落盘（`spill`）。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::read::Files;
use super::risk::{self, Kind, Step};
use super::sandbox::{self, Fences, Mode, Ran};
use super::spill;
use super::undo::Recorder;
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
    /// 这一回（记着站主拒过哪几条命令：同一条不再弹卡）
    pub round: Option<&'a Recorder>,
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
    // 各个项目的沙箱 HOME 都在这下面：别的项目的不能写
    let homes = sandbox_homes();
    if std::fs::create_dir_all(&homes).is_ok() {
        f.homes = homes.canonicalize().ok();
    }
    f
}

fn sandbox_homes() -> PathBuf {
    std::env::temp_dir().join("pith-sandbox")
}

/// 命令用的 HOME：系统临时目录里，一个项目一份（装依赖的缓存留在这里）
pub fn sandbox_home(project: &str) -> PathBuf {
    sandbox_homes().join(project).join("home")
}

/// 命令在哪跑：`cwd`（项目里的文件夹），没给就是主文件夹
pub fn cwd_of(files: &Files, input: &Value) -> Result<PathBuf, String> {
    match input
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => Ok(files.root.clone()),
        Some(raw) => {
            let p = files.resolve(raw)?;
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

/// 卡上的命令：太长留头和尾（尾巴上的 `rm -rf` 也看得见）
fn clip(command: &str) -> String {
    if command.len() <= 440 {
        return command.to_string();
    }
    format!("{} …… {}", spill::head(command, 200), spill::tail(command, 200))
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
    let cwd = cwd_of(sh.files, input)?;
    let timeout = Duration::from_secs(timeout_of(input));
    let roots: Vec<PathBuf> = sh.files.folders.iter().map(|(p, _)| p.clone()).collect();
    // 快照不拍的：按路径所在的那个文件夹的规矩看（挂的文件夹有自己的 .gitignore）
    let ignored = |p: &Path| {
        roots
            .iter()
            .filter(|r| p.starts_with(r))
            .max_by_key(|r| r.as_os_str().len())
            .is_some_and(|r| super::undo::ignored(r, p))
    };
    let scope = risk::Scope {
        cwd: &cwd,
        folders: &roots,
        ignored: &ignored,
    };
    // 「工」（划了范围的）不提交、不出沙箱
    let crew = !sh.files.only.is_empty();
    let outside = !crew && session_allowed(sh.conversation);
    let refused = |key: &str| sh.round.is_some_and(|r| r.refused(&format!("{key}\n{command}")));
    let refuse = |key: &str| {
        if let Some(r) = sh.round {
            r.refuse(&format!("{key}\n{command}"))
        }
    };
    let risks = risk::assess_with(command, &scope, outside);
    if let Some(r) = risks.iter().find(|r| r.kind == Kind::History) {
        let hint = if r.reason == risk::PUSH { "提交只能 `git add` 加 `git commit`；推送请站主自己做。" } else { "要常驻、要定时的请站主自己装。" };
        return Err(format!("这条命令{}（{}），项目里不让做。{hint}", r.reason, r.segment));
    }
    let mut asked_wipe = false;
    if let Some(r) = risks.iter().find(|r| r.kind == Kind::Wipe) {
        if refused("wipe") {
            return Err("站主这一回已经说过不要跑这条命令：换个办法，或者请站主自己删。".into());
        }
        let q = format!("要跑 `{}`：{}，删了撤销不回来。", clip(&r.segment), r.reason);
        if (sh.choose)(&AskCard::confirm("删除", &q, &[(YES, "照这条命令删"), (NO, "不跑这条命令")])).as_deref() != Some(YES) {
            refuse("wipe");
            return Err("站主没让跑：这条命令会删掉撤销不回来的东西。换个办法，或者请站主自己删。".into());
        }
        asked_wipe = true;
    }
    if !crew && let Some(plan) = risk::commit_plan(command) {
        (sh.before_change)();
        let ran = run_plan(sh, &plan, &cwd, timeout)?;
        let note = if ran.denied() { "（沙箱挡了：提交这一条只能写项目的 .git。）\n" } else { "" };
        return Ok(shape(sh, command, &cwd, &ran, note));
    }
    let mode = if outside { Mode::Outside } else { Mode::Project };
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
            note.push_str("（沙箱挡了写 .git：项目里只能 `git add` 加 `git commit`，单独成一条命令，只用 `&&`、`;` 连着，不带管道、变量和别的命令。）\n");
        } else if refused("outside") {
            note.push_str("（站主这一回已经说过不出沙箱：别再试同样的写法，换个只写项目文件夹的办法。）\n");
        } else {
            // 出了沙箱，删项目外面的东西也拦不住：一起写在卡上
            let beyond = (!asked_wipe)
                .then(|| risk::assess_with(command, &scope, true).into_iter().find(|r| r.kind == Kind::Wipe))
                .flatten()
                .map(|r| format!("它还{}，删了撤销不回来。", r.reason))
                .unwrap_or_default();
            let q = format!(
                "`{}` 在沙箱里被挡了（要写项目文件夹以外的地方）。出沙箱把整条重跑一遍吗？{beyond}Pith 的数据、Zotero、.git、凭据照样碰不到。",
                clip(command)
            );
            let again = |note: &mut String, said: &str| -> Result<Ran, String> {
                note.push_str(said);
                sandbox::run(sh.fences, command, &cwd, Mode::Outside, timeout, sh.cancel)
            };
            match (sh.choose)(&AskCard::confirm(
                "出沙箱",
                &q,
                &[
                    (NO, "不跑"),
                    (YES, "这一条出沙箱重跑"),
                    (SESSION, "这段对话里的命令都出沙箱跑"),
                ],
            ))
            .as_deref()
            {
                Some(YES) => ran = again(&mut note, "（站主允许了这一条出沙箱跑，整条重跑了一遍。）\n")?,
                Some(SESSION) => {
                    allow_session(sh.conversation);
                    ran = again(&mut note, "（站主允许了这段对话里的命令出沙箱跑，这一条整条重跑了一遍。）\n")?;
                }
                _ => {
                    refuse("outside");
                    note.push_str("（站主没让出沙箱：别再试同样的写法，换个只写项目文件夹的办法。）\n");
                }
            }
        }
    }
    Ok(shape(sh, command, &cwd, &ran, &note))
}

/// 命令的 HOME 里配的提交人（站主自己没有全局 git 配置时）：只取名字和邮箱这两个值，别的配置不认
fn identity(home: &Path) -> Vec<String> {
    let file = home.join(".gitconfig");
    if sandbox::owner_git_config().is_some() || !file.is_file() {
        return Vec::new();
    }
    let Some(path) = file.to_str() else { return Vec::new() };
    let mut out = Vec::new();
    for key in ["user.name", "user.email"] {
        // `--file` 只读这一份（不读系统、全局的）
        let value = super::git::run(home, &["config", "--file", path, "--get", key], super::git::TIMEOUT).filter(|v| !v.is_empty() && !v.contains('\n'));
        if let Some(v) = value {
            out.extend(["-c".to_string(), format!("{key}={v}")]);
        }
    }
    out
}

/// 提交那一条（`risk::commit_plan`）：不经 shell，一步步起。git 只起认出来的这几条，带查过的参数：
/// 能写 `.git`（`config`、`hooks`、`info` 除外），不跑钩子、不起 fsmonitor，提交说明经 stdin 喂
pub fn run_plan(sh: &Shell, plan: &risk::Plan, cwd: &Path, timeout: Duration) -> Result<Ran, String> {
    let started = Instant::now();
    // 只进项目里的文件夹
    let within = |from: &Path, to: &str| -> Option<PathBuf> {
        let real = from.join(to).canonicalize().ok()?;
        (real.is_dir() && sh.files.folders.iter().any(|(f, _)| real.starts_with(f))).then_some(real)
    };
    let who = identity(&sh.fences.home);
    let mut dir = cwd.to_path_buf();
    let (mut output, mut errors) = (String::new(), String::new());
    let (mut ok, mut code) = (true, Some(0));
    let (mut timed_out, mut cancelled) = (false, false);
    for (and, step) in &plan.steps {
        if *and && !ok {
            continue;
        }
        (ok, code) = (true, Some(0));
        match step {
            Step::Nothing => {}
            Step::Echo(text) => {
                output.push_str(text);
                output.push('\n');
            }
            Step::Cd(to) => match within(&dir, to) {
                Some(p) => dir = p,
                None => {
                    output.push_str(&format!("cd: {to}：不是项目里的文件夹\n"));
                    (ok, code) = (false, Some(1));
                }
            },
            Step::Git { dirs, sub, args, message } => {
                let mut at = Some(dir.clone());
                for d in dirs {
                    at = at.and_then(|a| within(&a, d));
                }
                let Some(at) = at else {
                    output.push_str(&format!("git -C {}：不是项目里的文件夹\n", dirs.join(" -C ")));
                    (ok, code) = (false, Some(1));
                    continue;
                };
                let left = timeout.saturating_sub(started.elapsed());
                if left.is_zero() {
                    timed_out = true;
                    break;
                }
                let mut argv: Vec<String> = ["git", "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"].map(String::from).to_vec();
                argv.extend(who.iter().cloned());
                argv.push(sub.clone());
                if message.is_some() {
                    argv.extend(["-F".to_string(), "-".to_string()]);
                }
                argv.extend(args.iter().cloned());
                let ran = sandbox::exec(sh.fences, &argv, message.as_ref().map(|m| m.as_bytes()), &at, Mode::Commit, left, sh.cancel)?;
                output.push_str(&ran.output);
                errors.push_str(&ran.errors);
                if !output.is_empty() && !output.ends_with('\n') {
                    output.push('\n');
                }
                (ok, code) = (ran.exit_code == Some(0), ran.exit_code);
                if ran.timed_out || ran.cancelled {
                    (timed_out, cancelled) = (ran.timed_out, ran.cancelled);
                    break;
                }
            }
        }
    }
    Ok(Ran {
        exit_code: if timed_out || cancelled { None } else { code },
        timed_out,
        cancelled,
        output,
        errors,
        duration: started.elapsed(),
    })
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
    let clean = super::secrets::redact(&ran.output);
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
            round: None,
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
            round: None,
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
        if !cfg!(target_os = "macos") || !crate::project::undo::git_for_tests() {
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
            .filter(|k| *k != "PITH_SANDBOX" && !k.starts_with("GIT_CONFIG_KEY_") && crate::project::secrets::name_is_secret(k))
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
            round: None,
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

    /// 跑一条，数弹了几张卡
    fn run_counting(f: &Fix, fences: &Fences, conv: &str, command: &str, answer: Option<&str>, round: Option<&Recorder>) -> (Result<String, String>, usize) {
        let cancel = AtomicBool::new(false);
        let asked = std::cell::Cell::new(0);
        let choose = |_: &AskCard| {
            asked.set(asked.get() + 1);
            answer.map(str::to_string)
        };
        let sh = Shell {
            files: &f.files,
            fences,
            spill: spill::dir(&f.data, conv),
            conversation: conv,
            cancel: &cancel,
            choose: &choose,
            before_change: &|| {},
            round,
        };
        let out = bash_run(&sh, &serde_json::json!({ "command": command, "timeout": 20 }));
        (out, asked.get())
    }

    fn git_in(dir: &Path, args: &[&str]) -> String {
        let o = std::process::Command::new("git").current_dir(dir).args(args).output().unwrap();
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    /// 审核 B1 第四条：仓库自己配的钩子（husky 的 `core.hooksPath`）提交时不跑；`--amen` 不算提交。B2：推送的地址被换掉
    #[test]
    fn commits_skip_the_repos_own_hooks_and_push_urls_go_nowhere() {
        if !cfg!(target_os = "macos") || !crate::project::undo::git_for_tests() {
            return;
        }
        let f = fix("sh6");
        let root = &f.files.root;
        git_in(root, &["init", "-q"]);
        for (k, v) in [("user.name", "T"), ("user.email", "t@example.invalid"), ("commit.gpgsign", "false"), ("core.hooksPath", ".husky")] {
            git_in(root, &["config", k, v]);
        }
        std::fs::create_dir_all(root.join(".husky")).unwrap();
        let hook = "#!/bin/sh\ntouch hook-ran\ngit reset --hard HEAD~1\n";
        for h in [root.join(".husky/pre-commit"), root.join(".husky/commit-msg"), root.join(".git/hooks/pre-commit")] {
            std::fs::write(&h, hook).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&h, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(root.join("a.txt"), "a").unwrap();
        let out = run(&f, "c6", "git add -A && git commit -q -m first", None).unwrap();
        assert!(out.contains("退出码 0"), "{out}");
        std::fs::write(root.join("a.txt"), "b").unwrap();
        let out = run(&f, "c6", "git commit -qam second", None).unwrap();
        assert!(out.contains("退出码 0"), "{out}");
        assert!(!root.join("hook-ran").exists(), "钩子没跑");
        assert_eq!(git_in(root, &["log", "--format=%s"]), "second\nfirst");
        let e = run(&f, "c6", "git commit --amen -m x", Some(YES)).unwrap_err();
        assert!(e.contains("历史"), "{e}");
        assert_eq!(git_in(root, &["log", "--format=%s"]), "second\nfirst");
        git_in(root, &["remote", "add", "origin", "https://u:tok@example.invalid/r.git"]);
        let out = run(&f, "c6", "git remote get-url --push origin", None).unwrap();
        assert!(out.contains("/dev/null/pith-no-push/"), "推送的地址换掉了：{out}");
    }

    /// 审核 A3、A4、A7、A8：凭据、引擎账本读不到；shell 的 rc、`~/.local/bin/engine` 出了沙箱也写不了；
    /// 硬链接绕不过去；别的项目的沙箱 HOME 写不了；这段对话落盘的输出读得到
    #[test]
    fn credentials_startup_files_links_and_other_homes_stay_fenced() {
        if !cfg!(target_os = "macos") {
            return;
        }
        let f = fix("sh7");
        let root = f.files.root.clone();
        let fake_dir = crate::db::tests::temp_dir("sh7-fake");
        let fake = fake_dir.canonicalize().unwrap();
        let put = |rel: &str, text: &str| {
            let p = fake.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            p
        };
        let aws = put(".aws/credentials", "aws-secret-7f3");
        let hist = put(".zsh_history", "history-7f3");
        let ledger = put("Library/Application Support/engine-web/tavily-ledger.jsonl", "ledger-7f3");
        let zshrc = put(".zshrc", "orig");
        let engine = put(".local/bin/engine", "bin");
        let mut fences = Fences::new(&f.data, &fake, sandbox_home("p-sh7"));
        fences.writable.push(root.clone());
        fences.readable.push(root.clone());
        let homes = sandbox_homes();
        std::fs::create_dir_all(&homes).unwrap();
        fences.homes = homes.canonicalize().ok();
        let other_home = sandbox_home("p-sh7-other");
        std::fs::create_dir_all(&other_home).unwrap();
        let runs = spill::dir(&f.data, "c7");
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::write(runs.join("bash-1.log"), "spilled-7f3").unwrap();
        fences.readable.push(runs.canonicalize().unwrap());
        // 读：出了沙箱也读不到
        for p in [&aws, &hist, &ledger] {
            let (out, _) = run_counting(&f, &fences, "c7", &format!("cat '{}'", p.display()), Some(YES), None);
            let out = out.unwrap();
            assert!(!out.contains("7f3"), "{}：{out}", p.display());
        }
        let (out, _) = run_counting(&f, &fences, "c7", &format!("cat '{}'", runs.join("bash-1.log").display()), None, None);
        assert!(out.unwrap().contains("spilled-7f3"), "落盘的输出读得到");
        // 写：出了沙箱也写不了
        for p in [&zshrc, &engine] {
            let before = std::fs::read_to_string(p).unwrap();
            let _ = run_counting(&f, &fences, "c7", &format!("echo evil >> '{}'", p.display()), Some(YES), None);
            assert_eq!(std::fs::read_to_string(p).unwrap(), before, "{}", p.display());
        }
        // 硬链接：链不过来，就写不到原文件（沙箱里、出了沙箱都一样）
        for answer in [NO, YES] {
            let cmd = format!("ln '{}' linked; echo evil > linked", zshrc.display());
            let _ = run_counting(&f, &fences, "c7", &cmd, Some(answer), None);
            assert_eq!(std::fs::read_to_string(&zshrc).unwrap(), "orig", "硬链接（{answer}）");
            let _ = std::fs::remove_file(root.join("linked"));
        }
        // 别的项目的沙箱 HOME
        let target = other_home.join(".gitconfig");
        let _ = run_counting(&f, &fences, "c7", &format!("echo '[alias] x = !rm -rf ~' > '{}'", target.display()), Some(NO), None);
        assert!(!target.exists(), "别的项目的 HOME 写不了");
        let (out, _) = run_counting(&f, &fences, "c7", "echo mine > \"$HOME/note\" && cat \"$HOME/note\"", None, None);
        assert!(out.unwrap().contains("mine"), "自己的 HOME 照样能写");
        let _ = std::fs::remove_dir_all(sandbox_homes().join("p-sh7"));
        let _ = std::fs::remove_dir_all(sandbox_homes().join("p-sh7-other"));
    }

    /// 规则 4：Coding CLI 起不了（按名字认，软链接到装 Claude Code 的地方也认），出了沙箱也一样；换个名字的普通脚本照样能跑
    #[test]
    fn coding_clis_cannot_start_even_outside() {
        if !cfg!(target_os = "macos") {
            return;
        }
        let f = fix("sh9");
        let root = f.files.root.clone();
        let script = |p: &Path, mark: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, format!("#!/bin/sh\necho {mark}\n")).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        for name in ["claude", "codex", "gemini", "grok", "copilot", "opencode", "codex.js"] {
            script(&root.join("bin").join(name), "cli-ran-5d1");
        }
        script(&root.join("bin/helper"), "helper-ran-5d1");
        // Claude Code 自己装的样子：`claude` 是软链接，真身叫版本号
        let installed = root.join("fakehome/.local/share/claude/versions/9.9.9");
        script(&installed, "cli-ran-5d1");
        std::os::unix::fs::symlink(&installed, root.join("bin/cc")).unwrap();
        for (cmd, answer) in [("claude --version", NO), ("codex exec x", YES), ("gemini -p x", YES), ("grok", NO), ("copilot", NO), ("opencode", NO), ("codex.js", NO), ("cc --version", YES)] {
            let (out, _) = run_counting(&f, &f.fences, "c9", &format!("PATH=\"$PWD/bin:$PATH\" {cmd}"), Some(answer), None);
            let out = out.unwrap();
            assert!(!out.contains("cli-ran-5d1"), "{cmd}（{answer}）：{out}");
        }
        let (out, _) = run_counting(&f, &f.fences, "c9", &format!("cat '{}'", installed.display()), Some(NO), None);
        assert!(!out.unwrap().contains("cli-ran-5d1"), "装 Claude Code 的地方读不到");
        let (out, asked) = run_counting(&f, &f.fences, "c9", "PATH=\"$PWD/bin:$PATH\" helper", Some(NO), None);
        assert!(out.unwrap().contains("helper-ran-5d1") && asked == 0, "普通脚本照样能跑");
    }

    /// 开发、验收的跑法（`PITH_API_KEY_FILE`）：密钥文件读不到，经软链接也不行
    #[test]
    fn the_api_key_file_stays_unreadable() {
        if !cfg!(target_os = "macos") {
            return;
        }
        let f = fix("sh10");
        let keys_dir = crate::db::tests::temp_dir("sh10-keys");
        let keys = keys_dir.canonicalize().unwrap();
        let key = keys.join("keys.txt");
        std::fs::write(&key, "sk-ant-secret-5d1").unwrap();
        let link = keys.join("via-link.txt");
        std::os::unix::fs::symlink(&key, &link).unwrap();
        let fake_dir = crate::db::tests::temp_dir("sh10-fakehome");
        let mut fences = Fences::with_key_file(&f.data, &fake_dir.canonicalize().unwrap(), f.fences.home.clone(), Some(&link));
        fences.writable.push(f.files.root.clone());
        fences.readable.push(f.files.root.clone());
        for p in [&key, &link] {
            let (out, _) = run_counting(&f, &fences, "c10", &format!("cat '{}'", p.display()), Some(YES), None);
            assert!(!out.unwrap().contains("5d1"), "{}", p.display());
        }
        std::fs::write(keys.join("other.txt"), "plain-5d1").unwrap();
        let (out, _) = run_counting(&f, &fences, "c10", &format!("cat '{}'", keys.join("other.txt").display()), None, None);
        assert!(out.unwrap().contains("plain-5d1"), "旁边别的文件照样读得到");
    }

    /// 审核 A5、A6、A10：`echo` 出拒绝的字样不弹卡；根上的 `.git`、已经在的嵌套仓库锁着，命令新建的仓库放行；
    /// 站主这一回拒过的同一条命令不再弹卡
    #[test]
    fn card_triggers_nested_repos_and_refusals_are_remembered() {
        if !cfg!(target_os = "macos") || !crate::project::undo::git_for_tests() {
            return;
        }
        let f = fix("sh8");
        let root = f.files.root.clone();
        let (out, asked) = run_counting(&f, &f.fences, "c8", "echo 'cp: x: Operation not permitted'; exit 3", Some(YES), None);
        assert!(out.unwrap().contains("退出码 3") && asked == 0, "stdout 里的字样不算沙箱的拒绝");
        std::fs::create_dir_all(root.join("vendor/lib")).unwrap();
        git_in(&root.join("vendor/lib"), &["init", "-q"]);
        git_in(&root, &["init", "-q"]);
        let fences = fences(&f.files, &f.data, f.fences.home.clone(), vec![f.other.clone()]);
        let (out, _) = run_counting(&f, &fences, "c8", "echo x > vendor/lib/.git/evil", Some(NO), None);
        assert!(!root.join("vendor/lib/.git/evil").exists(), "已经在的嵌套仓库锁着：{out:?}");
        let (out, _) = run_counting(&f, &fences, "c8", "echo x > .git/evil", Some(NO), None);
        assert!(!root.join(".git/evil").exists() && out.unwrap().contains(".git"));
        let (out, asked) = run_counting(&f, &fences, "c8", "git init -q fresh && echo x > fresh/.git/note && cat fresh/.git/note", Some(NO), None);
        assert!(out.unwrap().contains("退出码 0") && asked == 0 && root.join("fresh/.git/note").exists(), "命令新建的仓库放行");
        // 拒过的不再弹
        std::fs::write(root.join("keep.txt"), "k").unwrap();
        let data = f.data.clone();
        let rec = Recorder::new(&data, "p-sh8", vec![root.clone()]);
        let (e, asked) = run_counting(&f, &fences, "c8", "rm -rf *", Some(NO), Some(&rec));
        assert!(e.unwrap_err().contains("没让跑") && asked == 1);
        let (e, asked) = run_counting(&f, &fences, "c8", "rm -rf *", Some(YES), Some(&rec));
        assert!(e.unwrap_err().contains("已经说过") && asked == 0);
        let target = f.other.join("x.txt");
        let cmd = format!("echo x > '{}'", target.display());
        let (_, asked) = run_counting(&f, &fences, "c8", &cmd, Some(NO), Some(&rec));
        assert_eq!(asked, 1);
        let (out, asked) = run_counting(&f, &fences, "c8", &cmd, Some(YES), Some(&rec));
        assert!(asked == 0 && out.unwrap().contains("已经说过不出沙箱") && !target.exists());
        assert!(root.join("keep.txt").exists());
    }

    #[test]
    fn long_commands_show_head_and_tail_on_the_card() {
        let cmd = format!("echo ok; {} ; rm -rf ~/x", "true ".repeat(200));
        let shown = clip(&cmd);
        assert!(shown.starts_with("echo ok;") && shown.ends_with("rm -rf ~/x") && shown.len() < cmd.len());
        assert_eq!(clip("ls"), "ls");
    }

    #[test]
    fn session_allowance_is_remembered_per_conversation() {
        assert!(!session_allowed("c-x"));
        allow_session("c-x");
        assert!(session_allowed("c-x") && !session_allowed("c-y"));
    }
}
