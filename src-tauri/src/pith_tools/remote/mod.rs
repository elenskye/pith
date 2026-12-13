//! 云端 MCP 随 App 起停。只有正式版和正式数据目录会启动 Pith 的命名隧道。

mod http;
mod oauth;

use std::io::{BufRead, BufReader, Read};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager};

use self::http::Http;
use self::oauth::{Ask, Auth, Grant, Pair, Saved};
use super::Family;
use crate::{AppHandle, AppState, common::err, metadata, paths};

const ON: &str = "mcp.remote.on";
const HOST: &str = "mcp.remote.host";
const AUTH: &str = "mcp.remote.auth";
const DEFAULT_HOST: &str = "mcp-pith.elenskye.com";
const REAL_PORT: u16 = 8775;
const DEV_PORT: u16 = 8776;
const TRIAL_ADDR: &str = "127.0.0.1:8777";
const TUNNEL: &str = "pith";
const PID_FILE: &str = "mcp-tunnel.pid";
const CLOUDFLARED: [&str; 2] = [
    "/opt/homebrew/bin/cloudflared",
    "/usr/local/bin/cloudflared",
];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Saver(u64);

impl Saver {
    fn save(&mut self, state: &AppState, ticket: u64, saved: &Saved) -> Result<(), String> {
        if ticket > self.0 {
            let json = serde_json::to_string(saved).map_err(err)?;
            state.with_db(|c| metadata::put_setting(c, AUTH, Some(&json)))?;
            self.0 = ticket;
        }
        Ok(())
    }
}

fn load_auth(state: &AppState) -> Result<Saved, String> {
    state.with_db(|c| {
        metadata::setting(c, AUTH)?.map_or_else(
            || Ok(Saved::default()),
            |s| serde_json::from_str(&s).map_err(err),
        )
    })
}

fn prefs(state: &AppState) -> Result<(bool, String), String> {
    state.with_db(|c| {
        let on = metadata::setting(c, ON)?.is_none_or(|v| v == "1");
        let host = metadata::setting(c, HOST)?.unwrap_or_else(|| DEFAULT_HOST.into());
        Ok((on, host))
    })
}

fn named_tunnel(dev: bool, override_dir: bool) -> bool {
    !dev && !override_dir
}

fn clean_host(s: &str) -> Option<String> {
    let s = s.trim().to_ascii_lowercase();
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(&s);
    let s = s.strip_suffix('/').unwrap_or(s);
    let labels: Vec<_> = s.split('.').collect();
    let tld = labels.last()?;
    // 常见的两段公共后缀上也要有自己的子域名。
    let suffix = if tld.len() == 2
        && labels.len() >= 2
        && ["ac", "co", "com", "edu", "gov", "net", "org"].contains(&labels[labels.len() - 2])
    {
        2
    } else {
        1
    };
    let valid = s.len() <= 253
        && labels.len() >= suffix + 2
        && labels[0] != "www"
        && tld.len() >= 2
        && tld.bytes().all(|b| b.is_ascii_alphabetic())
        && labels.iter().all(|p| {
            !p.is_empty()
                && p.len() <= 63
                && !p.starts_with('-')
                && !p.ends_with('-')
                && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    valid.then(|| s.to_owned())
}

#[derive(Clone)]
enum Status {
    Off,
    Starting,
    On,
    Failed(String),
}

struct Tunnel {
    stop: mpsc::Sender<()>,
    thread: JoinHandle<()>,
    status: Arc<Mutex<Status>>,
}

impl Tunnel {
    fn start(root: PathBuf, host: String, port: u16) -> Self {
        let (stop, stopped) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::Starting));
        let progress = status.clone();
        let thread = thread::spawn(move || keep_tunnel(&root, &host, port, &stopped, &progress));
        Self {
            stop,
            thread,
            status,
        }
    }

    fn stop(self) {
        drop(self.stop);
        let _ = self.thread.join();
    }
}

struct Running {
    server: Arc<tiny_http::Server>,
    http: Arc<Http>,
    thread: JoinHandle<()>,
    tunnel: Option<Tunnel>,
}

#[derive(Default)]
struct Control {
    running: Option<Running>,
    error: Option<String>,
}

pub(crate) struct Remote {
    control: Mutex<Control>,
    saver: Arc<Mutex<Saver>>,
    workers: Arc<http::Workers>,
    root: PathBuf,
    real: bool,
    port: u16,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GrantView {
    id: String,
    name: String,
    family: Family,
    used: i64,
}

impl From<Grant> for GrantView {
    fn from(g: Grant) -> Self {
        Self {
            id: g.id,
            name: g.name,
            family: g.family,
            used: g.used,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    on: bool,
    host: String,
    url: String,
    state: &'static str,
    error: Option<String>,
    grants: Vec<GrantView>,
    pair: Option<Pair>,
}

impl Remote {
    fn new(root: PathBuf, dev: bool, override_dir: bool) -> Self {
        let official = named_tunnel(dev, override_dir);
        Self {
            control: Mutex::default(),
            saver: Arc::default(),
            workers: Arc::default(),
            root,
            real: official && !cfg!(test),
            port: if official { REAL_PORT } else { DEV_PORT },
        }
    }

    fn start(&self, c: &mut Control, app: &AppHandle, host: String) -> Result<(), String> {
        if c.running.is_some() {
            return Ok(());
        }
        let state = app.state::<AppState>();
        let saved = load_auth(&state)?;
        let server = match tiny_http::Server::http((Ipv4Addr::LOCALHOST, self.port)) {
            Ok(s) => Arc::new(s),
            Err(e) => {
                let e = format!("端口 {} 开不了：{e}", self.port);
                c.error = Some(e.clone());
                return Err(e);
            }
        };
        let http = Arc::new(Http::new(
            &state,
            Auth::new(saved, false),
            self.saver.clone(),
            host.clone(),
            self.port,
        ));
        let thread = {
            let (server, http, workers, app) = (
                server.clone(),
                http.clone(),
                self.workers.clone(),
                app.clone(),
            );
            thread::spawn(move || {
                let handler = http.clone();
                http::serve(&server, &http, &workers, false, move |raw| {
                    if let Some(ask) = handler.handle(&app.state::<AppState>(), raw, false) {
                        let handle = app.clone();
                        let http = handler.clone();
                        let _ = app.run_on_main_thread(move || {
                            if http.active.load(Ordering::Acquire) {
                                crate::window::show(&handle);
                                let _ = handle.emit("mcp-ask", ask);
                            }
                        });
                    }
                });
            })
        };
        let tunnel = self
            .real
            .then(|| Tunnel::start(self.root.clone(), host, self.port));
        c.running = Some(Running {
            server,
            http,
            thread,
            tunnel,
        });
        c.error = None;
        Ok(())
    }

    fn stop(&self, c: &mut Control, state: &AppState) {
        if let Some(r) = c.running.take() {
            r.http.close(state);
            if let Some(tunnel) = r.tunnel {
                tunnel.stop();
            }
            r.server.unblock();
            let _ = r.thread.join();
        }
        c.error = None;
    }
}

pub(crate) fn start_if_on(app: &AppHandle, root: PathBuf) {
    let remote = Remote::new(
        root,
        paths::is_dev(),
        std::env::var_os(paths::DATA_DIR_ENV).is_some(),
    );
    if remote.real {
        stop_leftover(&remote.root, remote.port);
    }
    let result = prefs(&app.state::<AppState>()).and_then(|(on, host)| {
        if on {
            remote.start(&mut lock(&remote.control), app, host)?;
        }
        Ok(())
    });
    if let Err(e) = result {
        lock(&remote.control).error = Some(e.clone());
        eprintln!("云端 MCP 没开起来：{e}");
    }
    app.manage(remote);
}

pub(crate) fn stop(app: &AppHandle) {
    if let Some(remote) = app.try_state::<Remote>() {
        remote.stop(&mut lock(&remote.control), &app.state::<AppState>());
    }
}

#[tauri::command]
pub(crate) fn mcp_remote_view(app: AppHandle) -> Result<View, String> {
    let remote = app.state::<Remote>();
    let state = app.state::<AppState>();
    let c = lock(&remote.control);
    let (on, host) = prefs(&state)?;
    let ((grants, pair), status) = match &c.running {
        Some(r) => {
            let data = r
                .http
                .auth(&state, |a| (a.saved.grants.clone(), a.pair()))?;
            let status = r
                .tunnel
                .as_ref()
                .map_or(Status::On, |t| lock(&t.status).clone());
            (data, status)
        }
        None => {
            let mut saved = load_auth(&state)?;
            saved.grants.retain(|g| g.live(oauth::now()));
            (
                (saved.grants, None),
                c.error.clone().map_or(Status::Off, Status::Failed),
            )
        }
    };
    let (status, error) = match status {
        Status::Off => ("off", None),
        Status::Starting => ("starting", None),
        Status::On => ("on", None),
        Status::Failed(e) => ("failed", Some(e)),
    };
    Ok(View {
        on,
        url: format!("https://{host}/mcp"),
        host,
        state: status,
        error,
        grants: grants.into_iter().map(GrantView::from).collect(),
        pair,
    })
}

#[tauri::command]
pub(crate) async fn mcp_remote_set(app: AppHandle, on: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let remote = app.state::<Remote>();
        let state = app.state::<AppState>();
        let mut c = lock(&remote.control);
        state.with_db(|c| metadata::put_setting(c, ON, Some(if on { "1" } else { "0" })))?;
        if on {
            let (_, host) = prefs(&state)?;
            remote.start(&mut c, &app, host)?;
        } else {
            remote.stop(&mut c, &state);
        }
        Ok(())
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub(crate) async fn mcp_remote_host(app: AppHandle, host: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let host = clean_host(&host).ok_or("要子域名")?;
        let remote = app.state::<Remote>();
        let state = app.state::<AppState>();
        let mut c = lock(&remote.control);
        let (_, old) = prefs(&state)?;
        if old != host {
            state.with_db(|c| metadata::put_setting(c, HOST, Some(&host)))?;
            if let Some(r) = c.running.as_mut() {
                r.http.set_host(host.clone());
                if let Some(tunnel) = r.tunnel.take() {
                    tunnel.stop();
                    r.tunnel = Some(Tunnel::start(
                        remote.root.clone(),
                        host.clone(),
                        remote.port,
                    ));
                }
            }
        }
        Ok(host)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub(crate) fn mcp_remote_pair(app: AppHandle) -> Result<Pair, String> {
    let remote = app.state::<Remote>();
    let c = lock(&remote.control);
    let r = c.running.as_ref().ok_or("云端已关闭")?;
    r.http.auth(&app.state::<AppState>(), Auth::open)?
}

#[tauri::command]
pub(crate) fn mcp_remote_asks(app: AppHandle) -> Result<Vec<Ask>, String> {
    let remote = app.state::<Remote>();
    let c = lock(&remote.control);
    c.running.as_ref().map_or_else(
        || Ok(vec![]),
        |r| r.http.auth(&app.state::<AppState>(), |a| a.asks()),
    )
}

#[tauri::command]
pub(crate) fn mcp_remote_answer(app: AppHandle, id: String, allow: bool) -> Result<(), String> {
    let remote = app.state::<Remote>();
    let c = lock(&remote.control);
    let r = c.running.as_ref().ok_or("云端已关闭")?;
    r.http
        .auth(&app.state::<AppState>(), |a| a.answer(&id, allow))?
        .then_some(())
        .ok_or_else(|| "已过期".into())
}

#[tauri::command]
pub(crate) fn mcp_remote_revoke(app: AppHandle, id: String) -> Result<(), String> {
    let remote = app.state::<Remote>();
    let state = app.state::<AppState>();
    let c = lock(&remote.control);
    match &c.running {
        Some(r) => r.http.auth(&state, |a| a.revoke(&id)),
        None => {
            let mut saver = lock(&remote.saver);
            let mut saved = load_auth(&state)?;
            saved.grants.retain(|g| g.id != id);
            saver.save(&state, oauth::ticket(), &saved)
        }
    }
}

pub fn mcp_http_main(addr: Option<&str>) -> Result<(), String> {
    let root = std::env::var_os(paths::DATA_DIR_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or("--mcp-http 要设置 PITH_DATA_DIR")?;
    let addr: SocketAddrV4 = addr
        .unwrap_or(TRIAL_ADDR)
        .parse()
        .map_err(|_| "地址要用 127.0.0.1:端口")?;
    if !addr.ip().eq(&Ipv4Addr::LOCALHOST) {
        return Err("地址要用 127.0.0.1:端口".into());
    }
    let root = root.canonicalize().map_err(err)?;
    if root.starts_with(crate::project::home().join("Pith")) {
        return Err("--mcp-http 要用临时数据目录".into());
    }
    let state = Arc::new(AppState::open_for_tools(paths::DataPaths::new(root))?);
    let server = tiny_http::Server::http(addr).map_err(err)?;
    let at = server.server_addr().to_ip().expect("监听本机 TCP");
    let (_, host) = prefs(&state)?;
    let auth = Auth::new(load_auth(&state)?, true);
    let http = Arc::new(Http::new(&state, auth, Arc::default(), host, at.port()));
    let handler = http.clone();
    eprintln!("Pith MCP http://{at}/mcp");
    http::serve(&server, &http, &Arc::default(), true, move |raw| {
        handler.handle(&state, raw, true);
    });
    Ok(())
}

fn retry_after(last: u64) -> u64 {
    if last == 0 { 5 } else { (last * 2).min(300) }
}

fn origin_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

fn run_args(url: &str) -> [&str; 6] {
    ["tunnel", "--no-autoupdate", "run", "--url", url, TUNNEL]
}

fn stop_leftover(root: &Path, port: u16) {
    let file = root.join(PID_FILE);
    let Some(pid) = std::fs::read_to_string(&file)
        .ok()
        .and_then(|p| p.trim().parse::<u32>().ok())
        .filter(|p| *p > 1)
    else {
        return;
    };
    let pid = pid.to_string();
    let url = origin_url(port);
    if Command::new("/bin/ps")
        .args(["-ww", "-p", &pid, "-o", "command="])
        .output()
        .is_ok_and(|out| {
            let command = String::from_utf8_lossy(&out.stdout);
            let mut args = command.split_whitespace();
            args.next().is_some_and(|bin| CLOUDFLARED.contains(&bin)) && args.eq(run_args(&url))
        })
    {
        let _ = Command::new("/bin/kill").args(["-KILL", &pid]).status();
    }
    let _ = std::fs::remove_file(file);
}

#[derive(Deserialize)]
struct ListedTunnel {
    id: String,
    name: String,
}

fn tunnel_id(output: &[u8]) -> Result<Option<String>, String> {
    let rows: Vec<ListedTunnel> =
        serde_json::from_slice(output).map_err(|e| format!("隧道清单读不了：{e}"))?;
    Ok(rows
        .into_iter()
        .find(|row| row.name == TUNNEL)
        .map(|row| row.id))
}

fn existing_route(message: &str, host: &str, id: &str) -> bool {
    let message = message.to_ascii_lowercase();
    let id = id.to_ascii_lowercase();
    let target = format!("{id}.cfargotunnel.com");
    let words = || message.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-')));
    (message.contains("already exists") || message.contains("already configured"))
        && words().any(|w| w.trim_end_matches('.') == host)
        && (words().any(|w| w.trim_end_matches('.') == target)
            || message.contains("already configured to route to your tunnel")
                && message
                    .split_whitespace()
                    .any(|w| w.strip_prefix("tunnelid=") == Some(&id)))
}

struct Process {
    ok: bool,
    out: Vec<u8>,
    message: String,
    connected: bool,
}

// 起停共用同一个线程。关闭时可以打断 list、create、route、run 和重试等待。
fn cloud_command(
    bin: &str,
    args: &[&str],
    stopped: &mpsc::Receiver<()>,
    running: Option<(&Path, &Mutex<Status>)>,
) -> Result<Process, String> {
    if stopped.try_recv() != Err(mpsc::TryRecvError::Empty) {
        return Err("隧道已关闭".into());
    }
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(err)?;
    let pid_file = running.map(|(root, _)| root.join(PID_FILE));
    if let Some(file) = &pid_file {
        let _ = std::fs::write(file, child.id().to_string());
    }
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let result = thread::scope(|scope| {
        let output = scope.spawn(move || {
            let mut bytes = Vec::new();
            BufReader::new(stdout)
                .read_to_end(&mut bytes)
                .map_err(err)?;
            Ok::<_, String>(bytes)
        });
        let registered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = registered.clone();
        let log = scope.spawn(move || {
            let mut lines = Vec::new();
            let mut active = std::collections::HashSet::new();
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Some((_, status)) = running {
                    let index = line
                        .split_whitespace()
                        .find_map(|w| w.strip_prefix("connIndex="))
                        .map(str::to_owned);
                    if line.contains("Registered tunnel connection") {
                        active.insert(index);
                        seen.store(true, Ordering::Relaxed);
                        *lock(status) = Status::On;
                    } else if line.contains("Connection terminated")
                        || line.contains("Unregistered tunnel connection")
                    {
                        active.remove(&index);
                        if active.is_empty() {
                            *lock(status) = Status::Starting;
                        }
                    }
                }
                if !line.trim().is_empty() && !line.contains("is outdated") {
                    if running.is_some() {
                        lines.clear();
                    }
                    lines.push(line);
                }
            }
            lines.join("\n")
        });
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => {}
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(err(e));
                }
            }
            let stopped = stopped.recv_timeout(Duration::from_millis(150))
                != Err(mpsc::RecvTimeoutError::Timeout);
            let timed_out = (running.is_none() || !registered.load(Ordering::Relaxed))
                && start.elapsed() >= Duration::from_secs(60);
            let disconnected = registered.load(Ordering::Relaxed)
                && running.is_some_and(|(_, status)| matches!(*lock(status), Status::Starting));
            if stopped || timed_out || disconnected {
                let _ = child.kill();
                let ended = child.wait().map_err(err);
                if disconnected && !stopped {
                    break ended;
                }
                break Err(if stopped {
                    "隧道已关闭"
                } else {
                    "隧道连接超时"
                }
                .into());
            }
        };
        Ok(Process {
            ok: status?.success(),
            out: output.join().unwrap()?,
            message: log.join().unwrap(),
            connected: registered.load(Ordering::Relaxed),
        })
    });
    if let Some(file) = pid_file {
        let _ = std::fs::remove_file(file);
    }
    result
}

fn keep_tunnel(
    root: &Path,
    host: &str,
    port: u16,
    stopped: &mpsc::Receiver<()>,
    status: &Mutex<Status>,
) {
    let mut wait = 0;
    loop {
        *lock(status) = Status::Starting;
        let run = || {
            let bin = CLOUDFLARED
                .into_iter()
                .find(|p| Path::new(p).is_file())
                .ok_or("没装 cloudflared")?;
            let setup = |args: &[&str]| cloud_command(bin, args, stopped, None);
            let list = setup(&["tunnel", "list", "--output", "json"])?;
            if !list.ok {
                return Err(format!("隧道查不了：{}", list.message));
            }
            let id = match tunnel_id(&list.out)? {
                Some(id) => id,
                None => {
                    let created = setup(&["tunnel", "create", TUNNEL])?;
                    if !created.ok {
                        return Err(format!("隧道建不了：{}", created.message));
                    }
                    let list = setup(&["tunnel", "list", "--output", "json"])?;
                    if !list.ok {
                        return Err(format!("隧道查不了：{}", list.message));
                    }
                    tunnel_id(&list.out)?.ok_or("找不到 pith 隧道")?
                }
            };
            let route = setup(&["tunnel", "route", "dns", TUNNEL, host])?;
            let details = format!("{}\n{}", String::from_utf8_lossy(&route.out), route.message);
            if !route.ok && !existing_route(&details, host, &id) {
                return Err(format!("域名接不上：{}", details.trim()));
            }
            cloud_command(
                bin,
                &run_args(&origin_url(port)),
                stopped,
                Some((root, status)),
            )
        };
        let error = match run() {
            Ok(p) => {
                if p.connected {
                    wait = 0;
                }
                if p.message.is_empty() {
                    "隧道已断开".into()
                } else {
                    format!("隧道已断开：{}", p.message)
                }
            }
            Err(e) => e,
        };
        *lock(status) = Status::Failed(error.lines().collect::<Vec<_>>().join(" "));
        wait = retry_after(wait);
        if stopped.recv_timeout(Duration::from_secs(wait)) != Err(mpsc::RecvTimeoutError::Timeout) {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
