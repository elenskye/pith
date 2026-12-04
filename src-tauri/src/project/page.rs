//! 截本机网页（2.0.0 第 8 期，`decisions/0055`、`0058`）：`page_screenshot`。源自 Peck 的 `harness/tools/page.rs`，照 Pith 改。
//!
//! 截 App 的窗口要屏幕录制权限、起无头 Chrome 会碰钥匙串：这里经 `osascript -l JavaScript`（不加依赖）开一个放在屏幕外的
//! WKWebView 截图（`page.js`）。只开本机地址；页面里再连别处（外网、本机文件）都被 WebKit 的内容规则（[`RULES`]）挡掉，
//! 预览窗用同一份规则。不跑模型给的脚本。图给能看图的模型。

use serde_json::Value;

/// WebKit 的内容规则：先挡一切，再放开本机地址（http、https，dev server 热更新用的 ws、wss）和页面自己用的几种（data、blob、about）。
/// 预览窗另外放开 Pith 自己的页面（`tauri:`、`ipc:`、`asset:`），见 `preview.rs`。
///
/// 主机名后面只能是端口（一串数字）再跟 `/`：`http://localhost:x@evil.com/`、`http://[::1]evil.com/` 这类不算本机。
/// WebKit 的规则不认 `|`，所以一个主机一条；WebKit 里 http 的地址都带路径，结尾的 `/` 一定在
pub const RULES: &str = r#"[
{"trigger":{"url-filter":".*"},"action":{"type":"block"}},
{"trigger":{"url-filter":"^https?://localhost(:[0-9]+)?/"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^https?://127\\.0\\.0\\.1(:[0-9]+)?/"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^https?://\\[::1\\](:[0-9]+)?/"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^wss?://localhost(:[0-9]+)?/"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^wss?://127\\.0\\.0\\.1(:[0-9]+)?/"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^wss?://\\[::1\\](:[0-9]+)?/"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^data:"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^blob:"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^about:"},"action":{"type":"ignore-previous-rules"}}
]"#;

const JXA: &str = include_str!("page.js");

/// 开发版的 Pith 自己的页面在这个端口上（`tauri.conf.json` 的 `devUrl`）
const DEV_PORT: u16 = 1430;

/// 主机和端口，照字面拆：主机后面只能是 `:一串数字`（`[::1]evil.com`、`localhost:80x` 都不认）
fn host_port(authority: &str) -> Option<(String, Option<u16>)> {
    let (host, after) = match authority.strip_prefix('[') {
        Some(rest) => {
            let (h, after) = rest.split_once(']')?;
            (format!("[{h}]"), after)
        }
        None => {
            let h = authority.split(':').next().unwrap_or("");
            (h.to_lowercase(), &authority[h.len()..])
        }
    };
    let port = match after {
        "" => None,
        p => {
            let digits = p.strip_prefix(':')?;
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(digits.parse().ok()?)
        }
    };
    Some((host, port))
}

/// 能开的地址：本机的 http(s)（localhost、127.0.0.1、[::1]、0.0.0.0 当 127.0.0.1）。别的交回为什么不行
pub fn local_url(raw: &str) -> Result<String, String> {
    local_url_in(raw, cfg!(debug_assertions))
}

/// `dev`：开发版。它自己的页面也在本机的一个端口上，不当别人的页面开（预览窗里放开了 Pith 的调用）
fn local_url_in(raw: &str, dev: bool) -> Result<String, String> {
    let url = raw.trim();
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .ok_or("只开本机的网页（http://localhost:端口/…）。")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err("地址里不能带用户名、密码。".into());
    }
    const NOT_LOCAL: &str = "只开本机的网页（localhost、127.0.0.1）；外面的网站用 web_fetch 读。";
    let (host, port) = host_port(authority).ok_or(NOT_LOCAL)?;
    if !matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]" | "0.0.0.0") {
        return Err(NOT_LOCAL.into());
    }
    // 反斜杠在浏览器里当斜杠用，主机名会和这里看到的不一样
    if url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return Err("地址里不能有空白、反斜杠。".into());
    }
    if dev && port == Some(DEV_PORT) {
        return Err("这是 Pith 自己的页面，不在这里开。".into());
    }
    Ok(url.replacen("0.0.0.0", "127.0.0.1", 1))
}

/// 截出来的
pub struct Shot {
    pub url: String,
    pub png: Vec<u8>,
    pub width: u64,
    pub height: u64,
}

/// 截一张。`dir` 放截图的文件（这段对话落盘的输出那里）
pub fn screenshot(input: &Value, dir: &std::path::Path) -> Result<Shot, String> {
    let url = local_url(input.get("url").and_then(Value::as_str).ok_or("缺 url。")?)?;
    let num = |k: &str| input.get(k).and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)));
    let width = num("width").unwrap_or(1280).clamp(320, 1568);
    let height = num("height").unwrap_or(800).clamp(240, 1568);
    let look = match input.get("color_scheme").and_then(Value::as_str).map(str::trim) {
        Some("dark") => "dark",
        Some("light") => "light",
        _ => "",
    };
    let wait = num("wait_ms").unwrap_or(300).min(10_000);
    std::fs::create_dir_all(dir).map_err(|e| format!("存不了截图：{e}"))?;
    let path = dir.join(format!("page-{}.png", crate::common::new_uid()?));
    let out = run_jxa(&[&url, &path.to_string_lossy(), &width.to_string(), &height.to_string(), look, &wait.to_string(), RULES])?;
    let v: Value = serde_json::from_str(out.trim()).map_err(|_| format!("截网页的结果看不懂：{}", super::spill::head(out.trim(), 300)))?;
    if let Some(e) = v.get("error").and_then(Value::as_str) {
        return Err(format!("截不了 {url}：{e}"));
    }
    let png = std::fs::read(&path).map_err(|e| format!("读不了截图：{e}"))?;
    let _ = std::fs::remove_file(&path);
    Ok(Shot { url: v.get("url").and_then(Value::as_str).unwrap_or(&url).to_string(), png, width, height })
}

#[cfg(target_os = "macos")]
fn run_jxa(args: &[&str]) -> Result<String, String> {
    use std::time::{Duration, Instant};
    let mut child = std::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", JXA])
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("截网页起不来：{e}"))?;
    // 规则 10 秒、加载 20 秒、等最多 10 秒、截图 10 秒，再留一点
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("截网页超时了。".into());
            }
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("截网页出错了：{}", super::spill::head(String::from_utf8_lossy(&out.stderr).trim(), 300)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(not(target_os = "macos"))]
fn run_jxa(_args: &[&str]) -> Result<String, String> {
    let _ = JXA;
    Err("只有 Mac 上能截网页。".into())
}

/// 照 WebKit 的办法过一遍规则：一条条往下，最后对上的那条说了算（挡，还是把前面的都放开）
#[cfg(test)]
pub fn allowed(rules: &str, url: &str) -> bool {
    let list: Value = serde_json::from_str(rules).unwrap();
    let mut blocked = false;
    for r in list.as_array().unwrap() {
        if regex::Regex::new(r["trigger"]["url-filter"].as_str().unwrap()).unwrap().is_match(url) {
            blocked = r["action"]["type"] == "block";
        }
    }
    !blocked
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn only_local_pages() {
        for ok in ["http://localhost:1431/?mock", "http://127.0.0.1:5173", "http://LOCALHOST/", "https://localhost:8443/a", "http://[::1]:3000/", "http://0.0.0.0:8000/"] {
            assert!(local_url(ok).is_ok(), "{ok}");
        }
        assert_eq!(local_url("http://0.0.0.0:8000/").unwrap(), "http://127.0.0.1:8000/");
        for bad in [
            "https://example.com",
            "file:///etc/passwd",
            "localhost:1430",
            "http://localhost.evil.com/",
            "http://192.168.1.2:80",
            "http://evil.com@localhost:80/",
            "http://localhost@evil.com/",
            "javascript:alert(1)",
            "http://app.localhost:3000/",
            "http://localhost:pw@evil.com/",
            "http://[::1]evil.com/",
            "http://[::1]:80.evil.com/",
            "http://localhost:80evil.com/",
            "http://localhost:/",
            "http://localhost\\@evil.com/",
            "http://127.0.0.1.evil.com/",
        ] {
            assert!(local_url(bad).is_err(), "{bad}");
        }
        // 开发版的 Pith 自己的页面不开；正式版里这个端口是别人的
        for own in ["http://localhost:1430/", "http://127.0.0.1:1430/?mock", "http://[::1]:1430"] {
            assert!(local_url_in(own, true).is_err(), "{own}");
            assert!(local_url_in(own, false).is_ok(), "{own}");
        }
    }

    #[test]
    fn the_rules_let_only_real_local_addresses_through() {
        for ok in ["http://localhost/", "http://localhost:5173/a?b", "https://127.0.0.1:8443/", "http://[::1]:3000/x", "ws://localhost:5173/", "wss://127.0.0.1:1/hmr", "data:text/plain,a", "blob:http://localhost:1/x", "about:blank"] {
            assert!(allowed(RULES, ok), "{ok}");
        }
        for bad in [
            "https://example.com/",
            "http://localhost:pw@evil.com/",
            "http://localhost@evil.com/",
            "http://localhost.evil.com/",
            "http://127.0.0.1.evil.com/",
            "http://[::1]evil.com/",
            "http://[::1]:80.evil.com/",
            "ws://localhost.evil.com/",
            "ftp://localhost/",
            "file:///etc/hosts",
            "tauri://localhost/",
            "ipc://localhost/x",
        ] {
            assert!(!allowed(RULES, bad), "{bad}");
        }
    }

    /// 起一个本机的小服务：页面引一张「localhost.」（也指到本机，但不在放开的单子里，当外网看）的图、一张开头像本机、
    /// 实际主机是「localhost.」的（`127.0.0.1:1@` 是用户名、密码）、一个本机文件；
    /// 截图要成，被挡的那张一次都没到这个服务（到了就是没挡住），onerror 走本机的 /probe 说明页面的脚本照跑
    #[test]
    #[cfg(target_os = "macos")]
    fn takes_a_real_screenshot_and_blocks_everything_but_local() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(8) {
                let mut s = stream;
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_string();
                log.lock().unwrap().push(line.clone());
                let body = if line.contains("/probe") || line.contains("/leak") {
                    "ok".to_string()
                } else {
                    format!("<html><body style='background:#234'><h1>pith-page</h1><img src='http://localhost.:{port}/leak' onerror=\"fetch('http://127.0.0.1:{port}/probe?blocked')\"><img src='http://127.0.0.1:1@localhost.:{port}/leak-userinfo'><img src='file:///etc/hosts'></body></html>")
                };
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        let dir = crate::db::tests::temp_dir("page-shot");
        let shot = screenshot(&serde_json::json!({ "url": format!("http://127.0.0.1:{port}/"), "width": 400, "height": 300, "wait_ms": 800 }), &dir).unwrap();
        assert!(shot.png.starts_with(&[0x89, b'P', b'N', b'G']), "是 PNG");
        assert_eq!((shot.width, shot.height), (400, 300));
        let seen = seen.lock().unwrap().clone();
        assert!(seen.iter().any(|l| l.contains("/probe?blocked")), "被挡的图走了 onerror：{seen:?}");
        assert!(!seen.iter().any(|l| l.contains("/leak")), "不在单子里的地址一次都没连上：{seen:?}");
    }
}
