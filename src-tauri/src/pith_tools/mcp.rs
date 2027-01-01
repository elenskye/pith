//! 本机 MCP：每行一条 JSON-RPC 消息，诊断只写到 stderr。

use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufRead, Write};
use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use engine_core::tool::{Detail, ToolSpec};
use serde_json::{Value, json};

use super::connection::{self, Connection};
use super::inflight::{Inflight, Running};
use super::{Client, Ctx, Family, Origin, access, call, calls, engine, spec};
use crate::{AppState, Studio, common::err, paths};

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
pub(super) const CANCELLED: &str = "notifications/cancelled";
const INSTRUCTIONS: &str = "用 pith_save_note、pith_save_chat、pith_save_skill 把笔记、对话摘要和技能存进 Studio；写法在各工具的说明里，整理脉、Scripts 的规矩用 pith_skills 读。存笔记后看返回的 similar，是同一件事就合并（pith_merge_notes），推翻旧的就标取代（pith_supersede）。改已有的笔记、续接别家存的对话要带 rev（pith_read 或上次存完给的），撞上别人的改动会退回。存的时候没收到结果，用同样的内容再存一次，存过的会认回，不会重复。引原文先用 pith_read_source 核对：书和论文带上 P 号、页码和段落号，网页带上 W 号和网址。";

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
    let own = state.with_db(|c| access::enabled_tools(c, family))?;
    Ok(names_of(&own, catalogs.get(family).as_deref()))
}

/// 开着的工具名，和 `tools/list` 同一个顺序
fn names_of(own: &[&ToolSpec], catalog: Option<&engine::Catalog>) -> Vec<String> {
    own.iter().copied().chain(catalog.into_iter().flat_map(|c| &c.tools)).map(|spec| spec.name.clone()).collect()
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

        // 读和办分在两个线程：办着一件的时候还收得到取消。回话全由办的那个线程按来的先后发
        let table = Inflight::default();
        let (jobs, queue) = mpsc::channel::<Job>();
        let (state, catalogs, listed) = (&state, catalogs.as_ref(), &listed);
        let worker = {
            let output = output.clone();
            thread::Builder::new().name("pith-mcp-calls".into()).spawn_scoped(scope, move || {
                work(queue, &output, state, catalogs, listed)
            })?
        };
        let read = read(input, &jobs, &table);
        // 输入完了，排着的照样办完
        drop(jobs);
        let worked = worker.join().unwrap_or_else(|_| Err(io::Error::other("办事的线程出错退出了")));
        drop(stop);
        let client = worked?;
        read?;
        if let Ok(state) = state {
            calls::event(&state.paths.root, &client, Origin::Local, "closed", None);
        }
        Ok(())
    })
}

enum Job {
    /// 不用办、直接回的（看不懂的请求）
    Reply(Value),
    Call { id: Value, method: String, params: Value, running: Option<Running> },
}

/// 逐行读到输入结束。办的那边已经退了（回话送不出去）就不读了
fn read(input: impl BufRead, jobs: &mpsc::Sender<Job>, table: &Inflight) -> io::Result<()> {
    for line in input.split(b'\n') {
        let line = line?;
        // 空行不是消息
        if line.trim_ascii().is_empty() {
            continue;
        }
        let Some(job) = job(&line, table) else { continue };
        if jobs.send(job).is_err() {
            break;
        }
    }
    Ok(())
}

/// 一行消息变成一件要办的；通知不排队，取消当场照做
fn job(line: &[u8], table: &Inflight) -> Option<Job> {
    let Ok(mut message) = serde_json::from_slice::<Value>(line) else {
        return Some(Job::Reply(error(&Value::Null, -32700, "JSON 格式有误。")));
    };
    let id = message
        .get("id")
        .filter(|id| id.is_string() || id.is_number() || id.is_null())
        .cloned();
    let method = message["method"]
        .as_str()
        .filter(|_| message["jsonrpc"] == "2.0")
        .filter(|_| id.is_some() || message.get("id").is_none())
        .map(str::to_string);
    let Some(method) = method else {
        return Some(Job::Reply(error(&id.unwrap_or(Value::Null), -32600, "JSON-RPC 请求有误。")));
    };
    let Some(id) = id else {
        if method == CANCELLED {
            table.cancel("", None, &message["params"]["requestId"]);
        }
        return None;
    };
    // 只有调工具的能取消：连接（initialize）照规范不许，别的都是一眨眼的事
    let running = (method == "tools/call").then(|| table.enter("", None, &id));
    Some(Job::Call { id, method, params: message["params"].take(), running })
}

/// 按来的先后一件件办、回话。交回认出来的客户端
fn work<W: Write>(
    queue: mpsc::Receiver<Job>,
    output: &Mutex<W>,
    state: &Result<AppState, String>,
    catalogs: Option<&engine::Catalogs>,
    listed: &Mutex<Listed>,
) -> io::Result<Client> {
    let mut client = Client::new("");
    for job in queue {
        let (id, method, params, running) = match job {
            Job::Reply(reply) => {
                send(output, &reply)?;
                continue;
            }
            Job::Call { id, method, params, running } => (id, method, params, running),
        };
        let mut listing =
            matches!(method.as_str(), "tools/list" | "initialize").then(|| listed.lock().unwrap());
        let response = match (state, catalogs) {
            (Ok(state), Some(catalogs)) => {
                let done = catch_unwind(AssertUnwindSafe(|| {
                    request(state, catalogs, Origin::Local, &mut client, &method, &params, listing.as_deref_mut(), running.as_ref())
                }));
                // 出错退出的不回话，客户端会一直等
                done.unwrap_or_else(|_| Err((-32603, "Pith 内部出错。".into())))
            }
            (Err(e), _) => Err((-32000, e.clone())),
            (Ok(_), None) => Err((-32603, "Pith 内部出错。".into())),
        };
        // 取消了的照规范不再回话；已经写成的算数
        if running.is_some_and(|r| r.settle()) {
            continue;
        }
        let reply = match response {
            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Err((code, message)) => error(&id, code, &message),
        };
        if let Err(e) = send(output, &reply) {
            if let Ok(state) = state {
                calls::event(&state.paths.root, &client, Origin::Local, "reply_lost", Some(&format!("{method}：{e}")));
            }
            return Err(e);
        }
    }
    Ok(client)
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

/// 两个入口共用：办一件，连上和工具调用记进日志。`running` 是登记着的这一次，客户端照它取消
#[allow(clippy::too_many_arguments)]
pub(crate) fn request(
    state: &AppState,
    catalogs: &engine::Catalogs,
    origin: Origin,
    client: &mut Client,
    method: &str,
    params: &Value,
    listed: Option<&mut Listed>,
    running: Option<&Running>,
) -> Result<Value, (i32, String)> {
    let since = Instant::now();
    let result = answer(state, catalogs, origin, client, method, params, listed, running);
    let root = &state.paths.root;
    match method {
        "tools/call" => calls::call(root, client, origin, params["name"].as_str().unwrap_or("?"), since, &result, running.is_some_and(Running::settle)),
        "initialize" => calls::event(root, client, origin, "connected", result.as_ref().err().map(|(_, e)| e.as_str())),
        _ => {}
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn answer(
    state: &AppState,
    catalogs: &engine::Catalogs,
    origin: Origin,
    client: &mut Client,
    method: &str,
    params: &Value,
    listed: Option<&mut Listed>,
    running: Option<&Running>,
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
                    (Client::local(name), name)
                }
                // 云端由入口交进已经认好的客户端。
                Origin::Cloud => (client.clone(), client.name.as_str()),
            };
            let own = state.with_db(|c| {
                let own = access::enabled_tools(c, next.family)?;
                access::record_client(c, next.family, name)?;
                Ok(own)
            }).map_err(db_error)?;
            let catalog = catalogs.get(next.family);
            let connection = Connection::new(&own, catalog.as_deref(), &next, origin);
            *client = next;
            if let Some(listed) = listed {
                *listed = Some((client.family, names_of(&own, catalog.as_deref())));
            }
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools":{"listChanged": origin == Origin::Local}},
                "serverInfo": {"name":"pith","title":"Pith","version":env!("CARGO_PKG_VERSION")},
                "instructions": format!("{}\n\n{}", instructions(), connection.text()),
                "_meta": { connection::META: connection.meta() }
            }))
        }
        "notifications/initialized" | CANCELLED | "ping" => Ok(json!({})),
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
            let ctx = Ctx { stop: running, ..Ctx::outside(state, client.clone(), origin) };
            // 排队时就取消了的：不办，也不算调过一次
            if ctx.go_on().is_err() {
                return Ok(tool_error(super::error_text(&super::cancelled())));
            }
            #[cfg(test)]
            if let Some(out) = tests::stuck(name, &ctx) {
                return Ok(out);
            }
            let Some(tool) = spec(name) else {
                return Ok(catalogs.call(name, args, &ctx).unwrap_or_else(tool_error));
            };
            let allowed = state
                .with_db(|c| access::allow_call(c, client.family, tool))
                .map_err(db_error)?;
            if !allowed {
                return Ok(tool_error(connection::not_enabled(&connection::pith_off(tool), client, origin)));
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
pub(super) mod tests;
