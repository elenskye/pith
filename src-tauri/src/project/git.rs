//! 跑 git 的一个入口（接回、每句话前面的环境、`git init` 都走这里）。
//!
//! - 限时：大仓库、坏仓库不让整个 App 跟着等；到时间就结束它，当没拿到。
//! - 不让仓库自己的配置替我们执行东西：挂上的文件夹可能是解压来的、克隆来的，`.git/config` 里的 `core.fsmonitor`、
//!   钩子都当没有（要比改动的命令自己带 `--no-ext-diff`）；不写锁（`GIT_OPTIONAL_LOCKS=0`）、不问密码。

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 一条命令最多等多久
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// 每条命令前面都带的：仓库配置里能执行程序的几样关掉
const SAFE: [&str; 4] = ["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null"];

/// 跑一条（限时）。成功时交回去掉首尾空白的输出；失败、超时、没装 git 都是 None
pub fn run(root: &Path, args: &[&str], timeout: Duration) -> Option<String> {
    let mut child = Command::new("git")
        .args(SAFE)
        .args(args)
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    // 超时的不等读完（它的子进程可能还拿着管道）
    status.filter(|s| s.success())?;
    let bytes = reader.join().ok()?;
    Some(String::from_utf8_lossy(&bytes).trim().to_string())
}

/// 只读的命令：这个文件夹自己是仓库（有 `.git`）才跑
pub fn read(root: &Path, args: &[&str]) -> Option<String> {
    if !root.join(".git").exists() {
        return None;
    }
    run(root, args, TIMEOUT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;

    #[test]
    fn repo_config_cannot_run_programs_and_slow_commands_time_out() {
        if run(Path::new("."), &["--version"], TIMEOUT).is_none() {
            return;
        }
        let dir = temp_dir("git-safe");
        assert!(read(&dir, &["status", "--porcelain"]).is_none(), "不是仓库不跑");
        run(&dir, &["init", "-q"], TIMEOUT).unwrap();
        // 仓库配置里的 fsmonitor 是一个会留下记号的脚本：status 不能执行它
        let hook = dir.join("fsmon.sh");
        let mark = dir.join("ran");
        std::fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", mark.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let cfg = dir.join(".git/config");
        let mut text = std::fs::read_to_string(&cfg).unwrap();
        text.push_str(&format!("[core]\n\tfsmonitor = {}\n", hook.display()));
        std::fs::write(&cfg, text).unwrap();
        assert!(read(&dir, &["status", "--porcelain"]).is_some());
        assert!(!mark.exists(), "仓库配置里的 fsmonitor 被执行了");
        // 超时：结束它，当没拿到
        let t = Instant::now();
        assert!(run(&dir, &["-c", "alias.nap=!sleep 5", "nap"], Duration::from_millis(200)).is_none());
        assert!(t.elapsed() < Duration::from_secs(3));
    }
}
