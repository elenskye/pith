//! 本机 MCP：每行一条 JSON-RPC 消息，诊断只写到 stderr。

use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufRead, Write};
use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use engine_core::tool::Detail;
use serde_json::{Value, json};

use super::{Client, Ctx, Family, Origin, access, call, calls, engine, spec};
use crate::{AppState, Studio, common::err, paths};

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const INSTRUCTIONS: &str = "用 pith_save_note、pith_save_chat、pith_save_skill 把笔记、对话摘要和技能存进 Studio；写法在各工具的说明里，整理脉、Scripts 的规矩用 pith_skills 读。存笔记后看返回的 similar，是同一件事就合并（pith_merge_notes），推翻旧的就标取代（pith_supersede）。存的时候没收到结果，用同样的内容再存一次，存过的会认回，不会重复。引原文先用 pith_read_source 核对，带上 P 号、页码和段落号。";

pub(crate) fn instructions() -> String {
    format!("{INSTRUCTIONS}\n引擎工具的文件参数：本机可用绝对路径或 Studio 相对路径，云端只认 Studio 里的文件。\n{}\n{}", engine::WRITE_NOTE, engine::MATHPIX_NOTE)
}

pub fn mcp_main() {
    serve(
        io::stdin().lock(),
        Arc::new(Mutex::new(io::stdout())),
        || {
            let root = paths::resolve_root(
                &crate::project::home(),
                std::env::var_os(paths::DATA_DIR_ENV).map(Into::into),
            );
            AppState::open_for_tools(paths::DataPaths::new(root))
        },
    );
}

pub(crate) fn wrapper_path(studio: &Studio) -> Result<PathBuf, String> {
    std::path::absolute(studio.cli().join("bin/pith-mcp")).map_err(err)
}

/// 给客户端填的命令和参数：直接启动 Pith。Studio 在「文稿」里，Claude 启动那里的脚本会被 macOS 拦。
/// 换了数据目录（测试）仍走脚本：目录写在脚本里。
pub(crate) fn launch(studio: &Studio) -> Result<(PathBuf, Vec<&'static str>), String> {
    if std::env::var_os(paths::DATA_DIR_ENV).is_some_and(|dir| !dir.is_empty()) {
        return Ok((wrapper_path(studio)?, Vec::new()));
    }
    Ok((std::env::current_exe().map_err(err)?, vec!["--mcp"]))
}

pub(crate) fn install_wrapper(studio: &Studio) {
    if let Err(e) = std::env::current_exe()
        .map_err(err)
        .and_then(|exe| write_wrapper(studio, &exe, std::env::var_os(paths::DATA_DIR_ENV).as_deref()))
    {
        eprintln!("没写成 pith-mcp：{e}");
    }
}

fn write_wrapper(studio: &Studio, exe: &Path, data_dir: Option<&OsStr>) -> Result<(), String> {
    let path = wrapper_path(studio)?;
    let dir = path.parent().unwrap();
    let quote = |script: &mut Vec<u8>, value: &OsStr| {
        script.push(b'"');
        for &byte in value.as_bytes() {
            if matches!(byte, b'\\' | b'"' | b'$' | b'`') {
                script.push(b'\\');
            }
            script.push(byte);
        }
        script.push(b'"');
    };
    let mut script = b"#!/bin/sh\nexec ".to_vec();
    if let Some(data_dir) = data_dir.filter(|dir| !dir.is_empty()) {
        script.extend_from_slice(b"env PITH_DATA_DIR=");
        quote(&mut script, data_dir);
        script.push(b' ');
    }
    quote(&mut script, exe.as_os_str());
    script.extend_from_slice(b" --mcp \"$@\"\n");

    if let Ok(meta) = fs::symlink_metadata(&path)
        && meta.is_file()
        && fs::read(&path).is_ok_and(|bytes| bytes == script)
    {
        if meta.permissions().mode() & 0o7777 != 0o755 {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).map_err(err)?;
        }
        return Ok(());
    }

    fs::create_dir_all(dir).map_err(err)?;
    let tmp = dir.join(format!(".pith-mcp-{}", crate::common::new_uid()?));
    let result = fs::write(&tmp, script)
        .and_then(|_| fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)))
        .and_then(|_| fs::rename(&tmp, &path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(err)
}

pub(crate) fn serve<R: BufRead, W: Write + Send>(
    input: R,
    output: Arc<Mutex<W>>,
    open: impl Fn() -> Result<AppState, String>,
) {
    if let Err(e) = serve_at_interval(input, output, open, Duration::from_secs(5)) {
        eprintln!("MCP 标准输入输出出错：{e}");
    }
}

pub(crate) type Listed = Option<(Family, Vec<String>)>;

fn tool_names(state: &AppState, catalogs: &engine::Catalogs, family: Family) -> Result<Vec<String>, String> {
    let tools = state.with_db(|c| access::enabled_tools(c, family))?;
    let mut names: Vec<_> = tools.iter().map(|spec| spec.name.clone()).collect();
    if let Some(catalog) = catalogs.get(family) {
        names.extend(catalog.tools.iter().map(|spec| spec.name.clone()));
    }
    Ok(names)
}

fn serve_at_interval<R: BufRead, W: Write + Send>(
    input: R,
    output: Arc<Mutex<W>>,
    open: impl Fn() -> Result<AppState, String>,
    interval: Duration,
) -> io::Result<()> {
    let state = open();
    if let Err(e) = &state {
        eprintln!("MCP 数据库没打开：{e}");
    }
    let catalogs = state.as_ref().ok().map(engine::Catalogs::new);
    let listed: Mutex<Listed> = Mutex::default();
    thread::scope(|scope| {
        let (stop, stopped) = mpsc::channel::<()>();
        if let (Ok(state), Some(catalogs)) = (&state, &catalogs) {
            let output = &output;
            let listed = &listed;
            let watcher = thread::Builder::new().name("pith-mcp-tools".into()).spawn_scoped(scope, move || {
                while stopped.recv_timeout(interval) == Err(mpsc::RecvTimeoutError::Timeout) {
                    let mut listed = listed.lock().unwrap();
                    let Some((family, previous)) = listed.as_mut() else { continue };
                    match tool_names(state, catalogs, *family) {
                        Ok(names) => {
                            if names != *previous {
                                let message = json!({"jsonrpc":"2.0","method":"notifications/tools/list_changed"});
                                if let Err(e) = send(output, &message) {
                                    eprintln!("MCP 工具变更发不出去：{e}");
                                    break;
                                }
                                *previous = names;
                            }
                        }
                        Err(e) => eprintln!("MCP 工具开关读不了：{e}"),
                    }
                }
            });
            if let Err(e) = watcher {
                eprintln!("起不了 MCP 工具监听：{e}");
            }
        }

        let mut client = Client::new("");
        for line in input.split(b'\n') {
            let Ok(message) = serde_json::from_slice::<Value>(&line?) else {
                send(&output, &error(&Value::Null, -32700, "JSON 格式有误。"))?;
                continue;
            };
            let id = message
                .get("id")
                .filter(|id| id.is_string() || id.is_number() || id.is_null());
            let method = message["method"]
                .as_str()
                .filter(|_| message["jsonrpc"] == "2.0");
            let Some(method) = method.filter(|_| id.is_some() || message.get("id").is_none())
            else {
                send(
                    &output,
                    &error(id.unwrap_or(&Value::Null), -32600, "JSON-RPC 请求有误。"),
                )?;
                continue;
            };
            let Some(id) = id else { continue };
            let mut listing =
                matches!(method, "tools/list" | "initialize").then(|| listed.lock().unwrap());
            let response = match &state {
                Ok(state) => request(
                    state,
                    catalogs.as_ref().unwrap(),
                    Origin::Local,
                    &mut client,
                    method,
                    &message["params"],
                    listing.as_deref_mut(),
                ),
                Err(e) => Err((-32000, e.clone())),
            };
            let reply = match response {
                Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                Err((code, message)) => error(id, code, &message),
            };
            if let Err(e) = send(&output, &reply) {
                if let Ok(state) = &state {
                    calls::event(&state.paths.root, &client, Origin::Local, "reply_lost", Some(&format!("{method}：{e}")));
                }
                return Err(e);
            }
        }
        if let Ok(state) = &state {
            calls::event(&state.paths.root, &client, Origin::Local, "closed", None);
        }
        drop(stop);
        Ok(())
    })
}

fn send<W: Write>(output: &Mutex<W>, value: &Value) -> io::Result<()> {
    let mut writer = output.lock().unwrap();
    serde_json::to_writer(&mut *writer, value)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

pub(super) fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

/// 两个入口共用：办一件，连上和工具调用记进日志
pub(crate) fn request(
    state: &AppState,
    catalogs: &engine::Catalogs,
    origin: Origin,
    client: &mut Client,
    method: &str,
    params: &Value,
    listed: Option<&mut Listed>,
) -> Result<Value, (i32, String)> {
    let since = Instant::now();
    let result = answer(state, catalogs, origin, client, method, params, listed);
    let root = &state.paths.root;
    match method {
        "tools/call" => calls::call(root, client, origin, params["name"].as_str().unwrap_or("?"), since, &result),
        "initialize" => calls::event(root, client, origin, "connected", result.as_ref().err().map(|(_, e)| e.as_str())),
        _ => {}
    }
    result
}

fn answer(
    state: &AppState,
    catalogs: &engine::Catalogs,
    origin: Origin,
    client: &mut Client,
    method: &str,
    params: &Value,
    listed: Option<&mut Listed>,
) -> Result<Value, (i32, String)> {
    let db_error = |e| (-32000, e);
    match method {
        "initialize" => {
            let version = params["protocolVersion"]
                .as_str()
                .filter(|v| VERSIONS.contains(v))
                .unwrap_or(VERSIONS[0]);
            let (next, name) = match origin {
                Origin::Local => {
                    let name = params["clientInfo"]["name"].as_str().unwrap_or_default();
                    (Client::new(name), name)
                }
                // 云端由入口交进已经认好的客户端。
                Origin::Cloud => (client.clone(), client.name.as_str()),
            };
            let names = listed.as_ref()
                .map(|_| tool_names(state, catalogs, next.family)).transpose().map_err(db_error)?;
            state
                .with_db(|c| access::record_client(c, next.family, name))
                .map_err(db_error)?;
            *client = next;
            if let (Some(listed), Some(names)) = (listed, names) {
                *listed = Some((client.family, names));
            }
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools":{"listChanged": origin == Origin::Local}},
                "serverInfo": {"name":"pith","title":"Pith","version":env!("CARGO_PKG_VERSION")},
                "instructions": instructions()
            }))
        }
        "notifications/initialized" | "notifications/cancelled" | "ping" => Ok(json!({})),
        "tools/list" => {
            let tools = state
                .with_db(|c| access::enabled_tools(c, client.family))
                .map_err(db_error)?;
            let mut tools: Vec<_> = tools.into_iter().map(|spec| {
                let rendered = spec.render(Detail::Full);
                json!({
                    "name": rendered.name,
                    "title": rendered.title,
                    "description": rendered.description,
                    "inputSchema": rendered.params,
                    "annotations": access::annotations(spec)
                })
            }).collect();
            if let Some(catalog) = catalogs.get(client.family) {
                tools.extend(catalog.tools.iter().map(engine::listing));
            }
            if let Some(listed) = listed {
                let names = tools
                    .iter()
                    .map(|tool| tool["name"].as_str().unwrap().to_owned())
                    .collect();
                *listed = Some((client.family, names));
            }
            Ok(json!({"tools": tools}))
        }
        "tools/call" => {
            let name = params["name"]
                .as_str()
                .ok_or((-32602, "要写工具名。".into()))?;
            let empty = json!({});
            let args = params.get("arguments").unwrap_or(&empty);
            let ctx = Ctx::outside(state, client.clone(), origin);
            let Some(tool) = spec(name) else {
                return Ok(catalogs.call(name, args, &ctx).unwrap_or_else(tool_error));
            };
            let allowed = state
                .with_db(|c| access::allow_call(c, client.family, tool))
                .map_err(db_error)?;
            if !allowed {
                let message = if name == "pith_deck_readback" { "pith_deck_readback 已关闭。" } else { "这家客户端的工具开关已关闭。" };
                return Ok(tool_error(message.into()));
            }
            Ok(match call(&tool.name, args, &ctx) {
                Ok(out) => json!({
                    "content": [{"type":"text","text":out.text}],
                    "structuredContent": out.data,
                    "isError": false
                }),
                Err(error) => {
                    let mut result = tool_error(super::error_text(&error));
                    if error.details.is_some() {
                        result["structuredContent"] = json!(error);
                    }
                    result
                }
            })
        }
        _ => Err((-32601, "找不到这个 JSON-RPC 方法。".into())),
    }
}

fn tool_error(text: String) -> Value {
    json!({"content":[{"type":"text","text":text}],"isError":true})
}

#[cfg(test)]
mod tests;
