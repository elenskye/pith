//! 本机 MCP：每行一条 JSON-RPC 消息，诊断只写到 stderr。

use std::fs;
use std::io::{self, BufRead, Write};
use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use engine_core::tool::Detail;
use serde_json::{Value, json};

use super::{Client, Ctx, Family, access, call, spec};
use crate::{AppState, Studio, common::err, paths};

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const INSTRUCTIONS: &str = "用 pith_save_note、pith_save_skill、pith_save_chat 把笔记、技能和对话存进 Studio。存笔记前先读「笔记写法」，存完看返回的 similar，核对是否重复或需要合并。引用原文时用 pith_read_source 核对，引用时带上 P 号、页码和段落号。";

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

pub(crate) fn install_wrapper(studio: &Studio) {
    if let Err(e) = std::env::current_exe()
        .map_err(err)
        .and_then(|exe| write_wrapper(studio, &exe))
    {
        eprintln!("没写成 pith-mcp：{e}");
    }
}

fn write_wrapper(studio: &Studio, exe: &Path) -> Result<(), String> {
    let path = wrapper_path(studio)?;
    let dir = path.parent().unwrap();
    let mut script = b"#!/bin/sh\nexec \"".to_vec();
    for &byte in exe.as_os_str().as_bytes() {
        if matches!(byte, b'\\' | b'"' | b'$' | b'`') {
            script.push(b'\\');
        }
        script.push(byte);
    }
    script.extend_from_slice(b"\" --mcp \"$@\"\n");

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

type Listed = Option<(Family, Vec<&'static str>)>;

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
    let listed: Mutex<Listed> = Mutex::default();
    thread::scope(|scope| {
        let (stop, stopped) = mpsc::channel::<()>();
        if let Ok(state) = &state {
            let output = &output;
            let listed = &listed;
            let watcher = thread::Builder::new().name("pith-mcp-tools".into()).spawn_scoped(scope, move || {
                while stopped.recv_timeout(interval) == Err(mpsc::RecvTimeoutError::Timeout) {
                    let mut listed = listed.lock().unwrap();
                    let Some((family, previous)) = listed.as_mut() else { continue };
                    match state.with_db(|c| access::enabled_tools(c, *family)) {
                        Ok(tools) => {
                            let names: Vec<_> = tools.iter().map(|spec| spec.name.as_str()).collect();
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
            let mut listing =
                matches!(method, "tools/list" | "initialize").then(|| listed.lock().unwrap());
            let response = match &state {
                Ok(state) => request(
                    state,
                    &mut client,
                    method,
                    &message["params"],
                    listing.as_deref_mut(),
                ),
                Err(e) => Err((-32000, e.clone())),
            };
            if let Some(id) = id {
                let reply = match response {
                    Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                    Err((code, message)) => error(id, code, &message),
                };
                send(&output, &reply)?;
            }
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

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn request(
    state: &AppState,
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
            let name = params["clientInfo"]["name"].as_str().unwrap_or_default();
            let next = Client::new(name);
            state
                .with_db(|c| access::record_client(c, next.family, name))
                .map_err(db_error)?;
            *client = next;
            *listed.unwrap() = None;
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools":{"listChanged":true}},
                "serverInfo": {"name":"pith","title":"Pith","version":env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS
            }))
        }
        "notifications/initialized" | "notifications/cancelled" | "ping" => Ok(json!({})),
        "tools/list" => {
            let tools = state
                .with_db(|c| access::enabled_tools(c, client.family))
                .map_err(db_error)?;
            *listed.unwrap() = Some((
                client.family,
                tools.iter().map(|spec| spec.name.as_str()).collect(),
            ));
            let tools: Vec<_> = tools.into_iter().map(|spec| {
                let rendered = spec.render(Detail::Full);
                json!({
                    "name": rendered.name,
                    "title": rendered.title,
                    "description": rendered.description,
                    "inputSchema": rendered.params,
                    "annotations": {"readOnlyHint": !access::writes(spec), "openWorldHint": false}
                })
            }).collect();
            Ok(json!({"tools": tools}))
        }
        "tools/call" => {
            let tool = params["name"]
                .as_str()
                .and_then(spec)
                .ok_or((-32602, "找不到这个 Pith 工具。".into()))?;
            let allowed = state
                .with_db(|c| access::allow_call(c, client.family, tool))
                .map_err(db_error)?;
            if !allowed {
                return Ok(tool_error("这家客户端的工具开关已关闭。".into()));
            }
            let empty = json!({});
            let args = params.get("arguments").unwrap_or(&empty);
            let ctx = Ctx {
                state,
                client: Client {
                    name: client.name.clone(),
                    family: client.family,
                },
            };
            Ok(match call(&tool.name, args, &ctx) {
                Ok(out) => json!({
                    "content": [{"type":"text","text":out.text}],
                    "structuredContent": out.data,
                    "isError": false
                }),
                Err(error) => tool_error(format!("{}\n{}", error.message, error.hint)),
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
