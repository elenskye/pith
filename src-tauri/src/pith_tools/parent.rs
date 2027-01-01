//! 本机客户端报来的名字认不出时，看是谁启动的：沿父进程往上查可执行文件的路径。
//! 只看路径，不看命令行参数（里面可能有密钥）。查进程和判断分开。

use std::path::{Path, PathBuf};

use super::Family;

/// 往上最多查几层
const DEPTH: usize = 12;

/// 启动这个进程的那一家；查不到、认不出是 None
pub(super) fn family() -> Option<Family> {
    family_of(&ancestors())
}

/// 由近到远，第一个认得出的算
fn family_of(paths: &[PathBuf]) -> Option<Family> {
    paths.iter().find_map(|p| of(p))
}

/// 认应用包的名字（`…/ChatGPT.app/…`，从里往外）和可执行文件自己的名字；中间的普通文件夹不认，
/// 免得把放在 `codex/` 文件夹里的脚本当成 Codex。Claude Code 的可执行文件叫版本号，认 `claude/versions/` 这一层
fn of(path: &Path) -> Option<Family> {
    let parts: Vec<&str> = path.iter().filter_map(|p| p.to_str()).collect();
    let (file, dirs) = parts.split_last()?;
    // 命令行程序后面常用横线接着平台：`codex-aarch64-apple-darwin`
    if let Some(family) = product(file).or_else(|| file.split_once('-').filter(|(_, rest)| platform(rest)).and_then(|(own, _)| product(own))) {
        return Some(family);
    }
    if let [.., owner, "versions"] = dirs
        && product(owner) == Some(Family::Claude) && file.starts_with(|c: char| c.is_ascii_digit())
    {
        return Some(Family::Claude);
    }
    dirs.iter().rev().filter_map(|d| d.to_lowercase().strip_suffix(".app").map(str::to_owned)).find_map(|d| product(&d))
}

/// 横线后面全是平台的字才算（`aarch64-apple-darwin`、`darwin-arm64`）；`claude-proxy`、`Muse-Hub` 是别的程序
fn platform(rest: &str) -> bool {
    rest.split('-').all(|w| matches!(w.to_lowercase().as_str(), "aarch64" | "arm64" | "x86_64" | "x64" | "apple" | "darwin" | "macos"))
}

/// 名字整个对上才算，另外只认帮手进程（`Claude Helper (Renderer)`）。`MuseScore`、`Muse Hub` 不算
fn product(name: &str) -> Option<Family> {
    let name = name.to_lowercase();
    let name = name.split_once(" helper").filter(|(_, rest)| rest.is_empty() || rest.starts_with(" (")).map_or(name.as_str(), |(own, _)| own);
    Some(match name {
        "claude" => Family::Claude,
        "chatgpt" | "codex" | "codexcli" => Family::ChatGpt,
        "antigravity" | "agy" => Family::Agy,
        "gemini" => Family::Gemini,
        "muse" => Family::Muse,
        _ => return None,
    })
}

/// 父进程、父进程的父进程……的可执行文件，由近到远。查不了的（别的用户的）到那里为止
#[cfg(all(target_os = "macos", not(test)))]
fn ancestors() -> Vec<PathBuf> {
    chain(std::os::unix::process::parent_id())
}

#[cfg(all(not(target_os = "macos"), not(test)))]
fn ancestors() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(target_os = "macos")]
fn chain(mut pid: u32) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for _ in 0..DEPTH {
        // 1 是 launchd：再往上没有了
        if pid <= 1 {
            break;
        }
        paths.extend(sys::path(pid));
        let Some(up) = sys::parent(pid) else { break };
        pid = up;
    }
    paths
}

#[cfg(target_os = "macos")]
mod sys {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::path::PathBuf;

    pub(super) fn path(pid: u32) -> Option<PathBuf> {
        let pid = i32::try_from(pid).ok()?;
        let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // 缓冲区在调用期间有效，长度照实给；交回写了几个字节，出错是 0 或负数。
        let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
        let n = usize::try_from(n).ok().filter(|n| *n > 0)?;
        buf.truncate(n);
        Some(OsString::from_vec(buf).into())
    }

    pub(super) fn parent(pid: u32) -> Option<u32> {
        let pid = i32::try_from(pid).ok()?;
        // 全零是这个纯数据结构的有效值。
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = size_of::<libc::proc_bsdinfo>() as i32;
        // 结构和 PROC_PIDTBSDINFO 对应，指针在调用期间有效；写满了才算数。
        let n = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
        (n == size).then_some(info.pbi_ppid)
    }
}

// 测试常由 Claude、Codex 启动：真去查的话结果看是谁在跑，所以默认查不到，要测的自己给
#[cfg(test)]
thread_local! {
    pub(super) static LAUNCHED_BY: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn ancestors() -> Vec<PathBuf> {
    LAUNCHED_BY.with(|p| p.borrow().clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by(paths: &[&str]) -> Option<Family> {
        family_of(&paths.iter().map(PathBuf::from).collect::<Vec<_>>())
    }

    #[test]
    fn launchers_are_told_by_app_bundle_or_executable_name() {
        for (path, family) in [
            ("/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex", Family::ChatGpt),
            ("/Applications/ChatGPT.app/Contents/MacOS/ChatGPT", Family::ChatGpt),
            ("/Applications/Codex.app/Contents/Frameworks/Helper", Family::ChatGpt),
            ("/opt/homebrew/bin/codex-aarch64-apple-darwin", Family::ChatGpt),
            ("/x/bin/codex-darwin-arm64", Family::ChatGpt),
            ("/Applications/Claude.app/Contents/Helpers/disclaimer", Family::Claude),
            ("/x/Claude Helper (Renderer).app/Contents/MacOS/Claude Helper (Renderer)", Family::Claude),
            ("/x/ChatGPT Helper.APP/Contents/MacOS/run", Family::ChatGpt),
            ("/Users/x/Library/Application Support/Claude/claude-code/a/claude.app/Contents/MacOS/claude", Family::Claude),
            ("/Users/x/.local/share/claude/versions/2.1.352", Family::Claude),
            ("/Applications/Antigravity.app/Contents/MacOS/Electron", Family::Agy),
            ("/Users/x/Documents/Studio/CLI/bin/agy", Family::Agy),
            ("/Applications/Gemini.app/Contents/MacOS/Gemini", Family::Gemini),
            ("/Applications/Muse.app/Contents/MacOS/Muse", Family::Muse),
        ] {
            assert_eq!(by(&[path]), Some(family), "{path}");
        }
        for path in [
            "/bin/zsh",
            "/Applications/MuseScore 4.app/Contents/MacOS/mscore",
            "/Applications/Muse Hub.app/Contents/MacOS/Muse Hub",
            "/Applications/Muse Hub.app/Contents/Frameworks/Muse Hub Helper.app/Contents/MacOS/Muse Hub Helper",
            "/Applications/Muse-Hub.app/Contents/MacOS/run",
            "/Applications/Muse-Hub.app/Contents/MacOS/Muse-Hub",
            "/usr/local/bin/claude-proxy",
            "/Users/x/Gemini/versions/python3",
            "/Users/x/claude/versions/python3",
            "/Applications/Claude Helpers.app/Contents/MacOS/run",
            "/Users/x/codex/scripts/sync",
            "/Users/x/claude/bin/python3.13",
            "/Users/x/Gemini/versions/old/run",
            "/",
            "",
        ] {
            assert_eq!(by(&[path]), None, "{path}");
        }
    }

    #[test]
    fn nearest_known_launcher_wins() {
        // Codex 里跑的脚本，脚本再起 Pith
        assert_eq!(by(&["/usr/bin/python3", "/bin/zsh", "/x/codex", "/Applications/Claude.app/Contents/MacOS/Claude"]), Some(Family::ChatGpt));
        assert_eq!(by(&["/bin/zsh", "/usr/bin/login", "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal"]), None);
        assert_eq!(by(&[]), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn walks_real_processes_by_executable_path() {
        let exe = std::env::current_exe().unwrap().canonicalize().unwrap();
        let paths = chain(std::process::id());
        assert_eq!(paths[0].canonicalize().unwrap(), exe);
        assert!((2..=DEPTH).contains(&paths.len()), "{paths:?}");
        assert!(paths.iter().all(|p| p.is_absolute()));
        // 没有这个进程
        assert!(chain(i32::MAX as u32).is_empty());
    }
}
