//! 预览窗（2.0.0 第 8 期，`decisions/0055`、`0058`）：交付卡里的本机网址点开，是 Pith 里的一个窗口（`?window=preview`），
//! 顶上一条（地址、「在浏览器里打开」），下面一个 iframe 开那个地址。只开本机地址（`project::page::local_url`）。
//!
//! 这个窗口的 WKWebView 装上 WebKit 的内容规则（`project::page::RULES`，另外放开 Pith 自己的页面）：iframe 里的页面连外网、
//! 读本机文件都被挡。规则装好了前端才放 iframe 进来（`preview_guard`）。

use crate::AppHandle;
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::project::page::local_url;

pub const LABEL: &str = "preview";

/// 地址放进查询串
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// 预览窗的内容规则：本机地址那一份，再放开 Pith 自己的页面和调用（开发版的页面在 localhost 上，本来就放开）
pub fn rules() -> String {
    let own = r#",
{"trigger":{"url-filter":"^tauri:"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^ipc:"},"action":{"type":"ignore-previous-rules"}},
{"trigger":{"url-filter":"^asset:"},"action":{"type":"ignore-previous-rules"}}
]"#;
    let base = crate::project::page::RULES.trim_end();
    format!("{}{own}", base.strip_suffix(']').unwrap_or(base))
}

/// 打开（或换掉）预览窗里的地址
#[tauri::command]
pub fn preview_open(app: AppHandle, url: String) -> Result<(), String> {
    let url = local_url(&url)?;
    if let Some(w) = app.get_webview_window(LABEL) {
        w.emit("pith:preview", &url).map_err(|e| e.to_string())?;
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App(format!("index.html?window=preview&u={}", encode(&url)).into()))
        .title("预览")
        .inner_size(1100.0, 760.0)
        .min_inner_size(420.0, 320.0)
        .center()
        .build()
        .map_err(|e| format!("开不了预览窗：{e}"))?;
    Ok(())
}

/// 用站主的浏览器打开（也只开本机地址）
#[tauri::command]
pub fn preview_browser(url: String) -> Result<(), String> {
    let url = local_url(&url)?;
    std::process::Command::new("/usr/bin/open").arg(&url).status().map_err(|e| format!("打不开浏览器：{e}"))?;
    Ok(())
}

/// 预览窗的页面问：挡外网的规则装好了吗（装好才放 iframe 进来）。只认预览窗
#[tauri::command]
pub async fn preview_guard(webview: crate::Webview) -> Result<(), String> {
    if webview.label() != LABEL {
        return Err("只在预览窗里用。".into());
    }
    #[cfg(target_os = "macos")]
    {
        mac::guard(&webview).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("只在 macOS 上能预览。".into())
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::Cell;
    use std::sync::mpsc;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::MainThreadMarker;
    use objc2_foundation::{NSError, NSString};
    use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore, WKWebView};

    pub async fn guard(webview: &crate::Webview) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let rules = super::rules();
        webview
            .with_webview(move |pv| {
                // 主线程上：编规则、装到这个 WKWebView 上；编好的回调也在主线程
                let Some(mtm) = MainThreadMarker::new() else {
                    let _ = tx.send(Err("不在主线程上".into()));
                    return;
                };
                let wk = unsafe { &*(pv.inner() as *const WKWebView) };
                let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
                    let _ = tx.send(Err("拿不到内容规则".into()));
                    return;
                };
                let controller = unsafe { wk.configuration().userContentController() };
                let tx = Cell::new(Some(tx));
                let done = RcBlock::new(move |list: *mut WKContentRuleList, _err: *mut NSError| {
                    let r = match unsafe { list.as_ref() } {
                        Some(l) => {
                            unsafe { controller.addContentRuleList(l) };
                            Ok(())
                        }
                        None => Err("挡外网的规则编不出来".to_string()),
                    };
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(r);
                    }
                });
                unsafe {
                    store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(Some(&NSString::from_str("pith-preview")), Some(&NSString::from_str(&rules)), Some(&done))
                };
            })
            .map_err(|e| e.to_string())?;
        tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(10)).map_err(|_| "装挡外网的规则超时".to_string())?)
            .await
            .map_err(|e| e.to_string())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_rules_are_the_local_ones_plus_pith_itself() {
        let v: serde_json::Value = serde_json::from_str(&rules()).unwrap();
        let filters: Vec<&str> = v.as_array().unwrap().iter().map(|r| r["trigger"]["url-filter"].as_str().unwrap()).collect();
        assert_eq!(filters[0], ".*", "先挡一切");
        assert!(v[0]["action"]["type"] == "block");
        for f in ["^tauri:", "^ipc:", "^asset:", "^data:"] {
            assert!(filters.contains(&f), "{f}");
        }
        assert!(!filters.iter().any(|f| f.contains("file")), "本机文件不放开");
        let base: serde_json::Value = serde_json::from_str(crate::project::page::RULES).unwrap();
        assert!(base.as_array().unwrap().iter().all(|r| !r["trigger"]["url-filter"].as_str().unwrap().starts_with("^tauri")), "截图那一份不放开 Pith 的页面");
        assert_eq!(encode("http://localhost:5173/?a=1&b"), "http%3A%2F%2Flocalhost%3A5173%2F%3Fa%3D1%26b");
    }

    #[test]
    fn the_preview_only_opens_local_addresses() {
        for bad in ["https://example.com/", "file:///Users/x/a.html", "http://localhost.evil.com/", "javascript:alert(1)", "http://localhost:pw@evil.com/", "http://[::1]evil.com/", "http://localhost:1430/"] {
            assert!(preview_browser(bad.into()).is_err(), "{bad}");
        }
    }

    #[test]
    fn pages_in_the_preview_cannot_reach_outside() {
        use crate::project::page::allowed;
        let rules = rules();
        for ok in ["http://localhost:5173/", "ws://localhost:5173/", "tauri://localhost/index.html?window=preview", "ipc://localhost/preview_guard", "asset://localhost/a.png"] {
            assert!(allowed(&rules, ok), "{ok}");
        }
        for bad in ["https://example.com/", "http://localhost:pw@evil.com/", "http://[::1]evil.com/", "http://localhost.evil.com/x.js", "wss://evil.com/", "file:///etc/hosts"] {
            assert!(!allowed(&rules, bad), "{bad}");
        }
    }
}
