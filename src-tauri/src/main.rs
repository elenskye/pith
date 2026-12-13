// 正式构建不弹终端窗口（仅 Windows 有意义，保留 Tauri 惯例）
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--mcp") {
        return pith_lib::mcp_main();
    }
    pith_lib::run()
}
