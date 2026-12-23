// 正式构建不弹终端窗口（仅 Windows 有意义，保留 Tauri 惯例）
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("--mcp") => pith_lib::mcp_main(),
        // 实验的检查器：只算，不开窗口、不碰数据（`lab::check`）
        Some("--lab-check") => pith_lib::lab_check_main(),
        Some("--mcp-http") => {
            let addr = args.next();
            let result = match addr.as_deref() {
                Some(addr) => addr
                    .to_str()
                    .ok_or_else(|| "地址无效".into())
                    .and_then(|addr| pith_lib::mcp_http_main(Some(addr))),
                None => pith_lib::mcp_http_main(None),
            };
            if let Err(e) = result {
                eprintln!("{e}");
                std::process::exit(2);
            }
        }
        _ => pith_lib::run(),
    }
}
