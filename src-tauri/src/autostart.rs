//! 开机自启由 LaunchAgent 文件决定。开发和测试只写数据目录。

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use tauri::{Manager, State};

use crate::{AppHandle, AppState};

fn plist_path(base: &Path, identifier: &str) -> PathBuf {
    base.join("LaunchAgents").join(format!("{identifier}.autostart.plist"))
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        .replace('"', "&quot;").replace('\'', "&apos;").replace('\r', "&#13;")
}

fn escaped_path(exe: &Path) -> io::Result<String> {
    exe.to_str().map(escape_xml).ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "程序路径不是 UTF-8"))
}

/// 有程序路径就写入，没有就删除。
fn set(base: &Path, identifier: &str, exe: Option<&Path>) -> io::Result<bool> {
    let path = plist_path(base, identifier);
    let Some(exe) = exe else {
        return match fs::remove_file(path) {
            Ok(()) => Ok(false),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        };
    };
    let exe = escaped_path(exe)?;
    let identifier = escape_xml(identifier);
    let xml = format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{identifier}.autostart</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe}</string>
        <string>--hidden</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>AssociatedBundleIdentifiers</key>
    <array>
        <string>{identifier}</string>
    </array>
</dict>
</plist>
"#);
    fs::create_dir_all(base.join("LaunchAgents"))?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    if let Err(e) = fs::write(&tmp, xml).and_then(|_| fs::rename(&tmp, &path)) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(true)
}

/// 只检查已开启的自启项。App 挪过位置时换掉旧路径。
pub fn refresh(base: &Path, identifier: &str, exe: &Path) -> io::Result<()> {
    let xml = match fs::read_to_string(plist_path(base, identifier)) {
        Ok(xml) => xml,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let saved = xml.split_once("<key>ProgramArguments</key>")
        .and_then(|(_, rest)| rest.trim_start().strip_prefix("<array>"))
        .and_then(|rest| rest.trim_start().strip_prefix("<string>"))
        .and_then(|rest| rest.split_once("</string>"))
        .map(|(arg, _)| arg);
    if saved != Some(escaped_path(exe)?.as_str()) {
        set(base, identifier, Some(exe))?;
    }
    Ok(())
}

fn base(app: &AppHandle, state: &AppState) -> tauri::Result<PathBuf> {
    if crate::agent::official() {
        Ok(app.path().home_dir()?.join("Library"))
    } else {
        Ok(state.paths.root.clone())
    }
}

#[tauri::command]
pub fn autostart_status(app: AppHandle, state: State<AppState>) -> Result<bool, String> {
    let base = base(&app, &state).map_err(|e| e.to_string())?;
    plist_path(&base, &app.config().identifier).try_exists().map_err(|e| format!("读不了开机自启状态：{e}"))
}

#[tauri::command]
pub fn autostart_set(app: AppHandle, state: State<AppState>, on: bool) -> Result<bool, String> {
    let base = base(&app, &state).map_err(|e| e.to_string())?;
    let exe = on.then(std::env::current_exe).transpose().map_err(|e| format!("找不到程序路径：{e}"))?;
    set(&base, &app.config().identifier, exe.as_deref()).map_err(|e| format!("改不了开机自启：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;

    const ID: &str = "com.elenskye.pith";

    #[test]
    fn autostart_toggle_uses_the_launch_agent_file() {
        let base = temp_dir("autostart-toggle");
        let path = base.join("LaunchAgents/com.elenskye.pith.autostart.plist");
        assert_eq!(path, plist_path(&base, ID));
        assert!(!path.exists());
        assert!(set(&base, ID, Some(Path::new("/Applications/Pith & <研究> \"'\".app/Contents/MacOS/Pith"))).unwrap());
        let xml = fs::read_to_string(&path).unwrap();
        assert!(xml.contains("<key>Label</key>\n    <string>com.elenskye.pith.autostart</string>"));
        assert!(xml.contains("<string>/Applications/Pith &amp; &lt;研究&gt; &quot;&apos;&quot;.app/Contents/MacOS/Pith</string>\n        <string>--hidden</string>"));
        assert!(xml.contains("<key>RunAtLoad</key>\n    <true/>"));
        assert!(xml.contains("<key>AssociatedBundleIdentifiers</key>\n    <array>\n        <string>com.elenskye.pith</string>"));
        assert!(!set(&base, ID, None).unwrap());
        assert!(!path.exists());
        assert!(!set(&base, ID, None).unwrap());
    }

    #[test]
    fn autostart_refresh_only_rewrites_an_enabled_entry_with_an_old_path() {
        let base = temp_dir("autostart-refresh");
        let path = plist_path(&base, ID);
        let old = Path::new("/Applications/Pith & Co.app/Contents/MacOS/Pith");
        let new = Path::new("/Users/x/Applications/Pith.app/Contents/MacOS/Pith");
        refresh(&base, ID, old).unwrap();
        assert!(!path.exists());
        set(&base, ID, Some(old)).unwrap();
        let xml = fs::read_to_string(&path).unwrap() + "\n";
        fs::write(&path, &xml).unwrap();
        refresh(&base, ID, old).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), xml);
        refresh(&base, ID, new).unwrap();
        let xml = fs::read_to_string(&path).unwrap();
        assert!(xml.contains("<string>/Users/x/Applications/Pith.app/Contents/MacOS/Pith</string>"));
        assert!(!xml.contains("&amp; Co"));
    }
}
