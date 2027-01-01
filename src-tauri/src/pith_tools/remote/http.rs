//! MCP 的 HTTP 入口。先查 Host 和 Origin，再按授权认家，共用本机 MCP 的工具分派。

use std::collections::VecDeque;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::super::inflight::Inflight;
use super::super::{Client, Origin, calls, engine, mcp};
use super::oauth::{self, Ask, Auth};
use super::{Saver, lock};
use crate::AppState;

const SESSIONS: usize = 32;
const WORKERS: usize = 8;
const BODY_MAX: u64 = 1 << 20;
/// 配过对的客户端调工具：两万位作者的名单有两三兆
const CALL_MAX: u64 = 8 << 20;
const SESSION: &str = "Mcp-Session-Id";
const RESOURCE: &str = "/.well-known/oauth-protected-resource";
const SERVER: &str = "/.well-known/oauth-authorization-server";
const OPENID: &str = "/.well-known/openid-configuration";

struct Req {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Req {
    fn headers(&self, name: &str) -> impl Iterator<Item = &str> {
        self.headers
            .iter()
            .filter(move |(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers(name).next()
    }

    fn token(&self) -> Option<&str> {
        let (scheme, token) = self.header("Authorization")?.split_once(' ')?;
        scheme.eq_ignore_ascii_case("Bearer").then(|| token.trim())
    }
}

#[derive(Debug)]
struct Reply {
    status: u16,
    body: String,
    content_type: Option<&'static str>,
    headers: Vec<(&'static str, String)>,
    rpc: String,
    ask: Option<Ask>,
}

impl Reply {
    fn empty(status: u16) -> Self {
        Self {
            status,
            body: String::new(),
            content_type: None,
            headers: vec![],
            rpc: String::new(),
            ask: None,
        }
    }

    fn json(status: u16, value: Value) -> Self {
        Self {
            body: value.to_string(),
            content_type: Some("application/json"),
            ..Self::empty(status)
        }
    }

    fn page(status: u16, body: String) -> Self {
        Self {
            body,
            content_type: Some("text/html; charset=utf-8"),
            ..Self::empty(status)
        }
        .header("Cache-Control", "no-store".into())
        .header("Referrer-Policy", "no-referrer".into())
        .header("X-Frame-Options", "DENY".into())
    }

    fn header(mut self, k: &'static str, v: String) -> Self {
        self.headers.push((k, v));
        self
    }
}

pub(super) struct Http {
    auth: Mutex<Auth>,
    saver: Arc<Mutex<Saver>>,
    sessions: Mutex<VecDeque<(String, String)>>,
    catalogs: engine::Catalogs,
    /// 各家正在办的调用（按授权、会话号、请求 id 认）
    inflight: Inflight,
    host: Mutex<String>,
    port: u16,
    pub active: AtomicBool,
}

impl Http {
    pub(super) fn new(
        state: &AppState,
        auth: Auth,
        saver: Arc<Mutex<Saver>>,
        host: String,
        port: u16,
    ) -> Self {
        Self {
            auth: Mutex::new(auth),
            saver,
            sessions: Mutex::default(),
            catalogs: engine::Catalogs::new(state),
            inflight: Inflight::default(),
            host: Mutex::new(host),
            port,
            active: AtomicBool::new(true),
        }
    }

    // 写入成功之后再把登记或令牌交给客户端；停服务也等这一段写完。
    pub(super) fn auth<T>(
        &self,
        state: &AppState,
        change: impl FnOnce(&mut Auth) -> T,
    ) -> Result<T, String> {
        let mut auth = lock(&self.auth);
        if auth.closed {
            return Err("云端已关闭".into());
        }
        auth.expire();
        let out = change(&mut auth);
        if auth.dirty {
            lock(&self.saver).save(state, oauth::ticket(), &auth.saved)?;
            auth.dirty = false;
        }
        Ok(out)
    }

    pub(super) fn close(&self, state: &AppState) {
        self.active.store(false, Ordering::Release);
        let mut a = lock(&self.auth);
        a.closed = true;
        if a.dirty
            && let Err(e) = lock(&self.saver).save(state, oauth::ticket(), &a.saved)
        {
            eprintln!("云端授权没存上：{e}");
        }
    }

    pub(super) fn set_host(&self, host: String) {
        *lock(&self.host) = host;
    }

    fn base(&self, req: &Req) -> Option<String> {
        let mut hosts = req.headers("Host");
        let host = hosts.next()?.trim().to_ascii_lowercase();
        if hosts.next().is_some() {
            return None;
        }
        let local = host == format!("127.0.0.1:{}", self.port)
            || host == format!("localhost:{}", self.port);
        if !local && host != *lock(&self.host) {
            return None;
        }
        let base = format!("{}://{host}", if local { "http" } else { "https" });
        let mut origins = req.headers("Origin");
        if origins.next().is_some_and(|o| {
            !o.trim().split_once("://").is_some_and(|(scheme, name)| {
                (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
                    && name.eq_ignore_ascii_case(&host)
            })
        }) || origins.next().is_some()
        {
            return None;
        }
        Some(base)
    }

    /// 这个请求最多收多大：没授权的照旧 1 MB
    fn room(&self, state: &AppState, req: &Req) -> u64 {
        let path = req.url.split('?').next().unwrap_or_default();
        let known = matches!(path, "/mcp" | "/") && req.token().is_some_and(|t| matches!(self.auth(state, |a| a.check(t).is_some()), Ok(true)));
        if known { CALL_MAX } else { BODY_MAX }
    }

    fn route(&self, state: &AppState, req: &Req, base: &str) -> Result<Reply, String> {
        let (path, query) = req.url.split_once('?').unwrap_or((&req.url, ""));
        let get = req.method == "GET";
        let post = req.method == "POST";
        let reply = match path {
            RESOURCE | "/.well-known/oauth-protected-resource/mcp" if get => {
                Reply::json(200, Auth::resource_metadata(base))
            }
            SERVER | OPENID if get => Reply::json(200, Auth::server_metadata(base)),
            "/register" if post => {
                let (status, data) = self.auth(state, |a| a.register(&req.body))?;
                Reply::json(status, data).header("Cache-Control", "no-store".into())
            }
            "/authorize" if get => match self.auth(state, |a| a.authorize(query))? {
                Ok(w) => {
                    let secure = if base.starts_with("https:") {
                        "; Secure"
                    } else {
                        ""
                    };
                    let cookie = format!(
                        "{}={}; Path=/authorize; Max-Age=300; HttpOnly; SameSite=Lax{secure}",
                        oauth::COOKIE,
                        w.cookie
                    );
                    Reply {
                        ask: w.ask,
                        ..Reply::page(200, wait_page(&w.id, &w.pair)).header("Set-Cookie", cookie)
                    }
                }
                Err((status, message)) => Reply::page(
                    status,
                    format!(
                        "<!doctype html><meta charset=utf-8><title>Pith</title><p>{message}</p>"
                    ),
                ),
            },
            "/authorize/status" if get => {
                let fields = oauth::form(query);
                let id = fields.get("id").map_or("", String::as_str);
                let cookie = req.header("Cookie").and_then(|value| {
                    value
                        .split(';')
                        .filter_map(|pair| pair.trim().split_once('='))
                        .find(|(key, _)| *key == oauth::COOKIE)
                        .map(|(_, value)| value)
                });
                let data = self.auth(state, |a| a.status(id, cookie))?;
                Reply::json(200, data).header("Cache-Control", "no-store".into())
            }
            "/token" if post => {
                let (status, data) = self.auth(state, |a| a.token(&req.body))?;
                Reply::json(status, data).header("Cache-Control", "no-store".into())
            }
            "/mcp" | "/" => {
                let token = req.token();
                let authorized = match token {
                    Some(t) => self
                        .auth(state, |a| a.check(t))?
                        .map(|(grant, client)| (t, grant, client)),
                    None => None,
                };
                match authorized {
                    Some((token, grant, client)) => self.mcp(state, req, token, &grant, client),
                    None => {
                        let error = if token.is_some() {
                            ", error=\"invalid_token\""
                        } else {
                            ""
                        };
                        Reply::json(401, json!({ "error": "unauthorized" })).header(
                            "WWW-Authenticate",
                            format!("Bearer resource_metadata=\"{base}{RESOURCE}\"{error}"),
                        )
                    }
                }
            }
            _ => Reply::empty(404),
        };
        Ok(reply)
    }

    fn mcp(
        &self,
        state: &AppState,
        req: &Req,
        token: &str,
        grant: &str,
        mut client: Client,
    ) -> Reply {
        let session = req.header(SESSION);
        {
            let mut sessions = lock(&self.sessions);
            if let Some(id) = session {
                let Some(i) = sessions.iter().position(|(sid, g)| sid == id && g == grant) else {
                    return Reply::empty(404);
                };
                if req.method == "DELETE" {
                    sessions.remove(i);
                    return Reply::empty(200);
                }
            } else if req.method == "DELETE" {
                return Reply::empty(404);
            }
        }
        if req.method != "POST" {
            return Reply::empty(405).header("Allow", "POST, DELETE".into());
        }
        let parsed: Value = match serde_json::from_slice(&req.body) {
            Ok(parsed) => parsed,
            Err(_) => return Reply::json(400, mcp::error(&Value::Null, -32700, "JSON 格式有误。")),
        };
        let batch = parsed.is_array();
        let messages = match &parsed {
            Value::Array(messages) if messages.is_empty() => {
                return Reply::json(400, mcp::error(&Value::Null, -32600, "JSON-RPC 请求有误。"));
            }
            Value::Array(messages) => messages.as_slice(),
            _ => std::slice::from_ref(&parsed),
        };
        let readback = messages.iter().any(|m| m["method"] == "tools/call" && m["params"]["name"] == "pith_deck_readback");
        let sound = |m: &Value| m["jsonrpc"] == "2.0" && m.get("id").is_none_or(|id| id.is_string() || id.is_number() || id.is_null());
        // 一批里要办的先都登记上，排在后面的也取消得了；办完一件拿掉一件，不挡别处同一个 id 的取消
        let running: Vec<_> = messages
            .iter()
            .map(|m| m.get("id").filter(|_| m["method"] == "tools/call" && sound(m)).map(|id| self.inflight.enter(grant, session, id)))
            .collect();
        // 无 id 的会话共享无状态分派，调用身份每次都取自令牌。
        let mut initialized = false;
        let mut responses = Vec::new();
        let mut rpc = Vec::new();
        for (message, running) in messages.iter().zip(running) {
            let (id, valid) = (message.get("id"), sound(message));
            let method = message["method"].as_str();
            if let Some(method) = method {
                let name = message["params"]["name"].as_str().unwrap_or("?");
                rpc.push(if method == "tools/call" {
                    format!("{method}({name})")
                } else {
                    method.into()
                });
            }
            match (valid, method, id) {
                (true, Some(method), Some(id)) => {
                    if method == "tools/call"
                        && (!matches!(self.auth(state, |a| a.check(token)), Ok(Some((ref current, _))) if current == grant)
                            || !self.active.load(Ordering::Acquire))
                    {
                        responses.push(mcp::error(id, -32000, "云端已关闭或授权已失效。"));
                        continue;
                    }
                    let params = &message["params"];
                    let name = params["name"].as_str().unwrap_or("");
                    if readback && method == "tools/call" && crate::decks::after_readback(name, &params["arguments"], crate::decks::WRITES.contains(&name)) {
                        responses.push(json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":crate::decks::READBACK_ALONE}],"isError":true}}));
                        continue;
                    }
                    let result = mcp::request(
                        state,
                        &self.catalogs,
                        Origin::Cloud,
                        &mut client,
                        method,
                        params,
                        None,
                        running.as_ref(),
                    );
                    // 取消了的照规范不回话（整个请求只有它就回 202）；已经写成的算数
                    if running.as_ref().is_some_and(|r| r.settle()) {
                        continue;
                    }
                    responses.push(match result {
                        Ok(result) => {
                            initialized |= method == "initialize";
                            json!({"jsonrpc":"2.0","id":id,"result":result})
                        }
                        Err((code, text)) => mcp::error(id, code, &text),
                    });
                }
                (true, Some(mcp::CANCELLED), None) => self.inflight.cancel(grant, session, &message["params"]["requestId"]),
                (true, Some(_), None) => {}
                (true, None, Some(_))
                    if message.get("result").is_some() || message.get("error").is_some() => {}
                _ => responses.push(mcp::error(&Value::Null, -32600, "JSON-RPC 请求有误。")),
            }
        }
        let mut reply = if responses.is_empty() {
            Reply::empty(202)
        } else if batch {
            Reply::json(200, Value::Array(responses))
        } else {
            Reply::json(200, responses.remove(0))
        };
        reply.rpc = rpc.join(" ");
        if initialized {
            let id = oauth::random();
            let mut sessions = lock(&self.sessions);
            if sessions.len() == SESSIONS {
                sessions.pop_front();
            }
            sessions.push_back((id.clone(), grant.into()));
            reply = reply.header(SESSION, id);
        }
        reply
    }

    pub(super) fn handle(
        &self,
        state: &AppState,
        mut raw: tiny_http::Request,
        log: bool,
    ) -> Option<Ask> {
        let mut req = Req {
            method: raw.method().as_str().into(),
            url: raw.url().into(),
            headers: raw
                .headers()
                .iter()
                .map(|h| (h.field.as_str().as_str().into(), h.value.as_str().into()))
                .collect(),
            body: Vec::new(),
        };
        let mut reply = if let Some(base) = self.base(&req) {
            let room = self.room(state, &req);
            if !self.active.load(Ordering::Acquire) {
                Reply::empty(503)
            } else if raw.body_length().is_some_and(|n| n as u64 > room) {
                Reply::empty(413)
            } else {
                match raw
                    .as_reader()
                    .take(room + 1)
                    .read_to_end(&mut req.body)
                {
                    Err(_) => Reply::empty(400),
                    Ok(n) if n as u64 > room => Reply::empty(413),
                    Ok(_) => self.route(state, &req, &base).unwrap_or_else(|e| {
                        if !log {
                            eprintln!("云端授权没存上：{e}");
                        }
                        Reply::empty(503)
                    }),
                }
            }
        } else {
            Reply::empty(403)
        };
        let ask = reply.ask.take();
        if reply.status >= 400 {
            let path = req.url.split('?').next().unwrap_or_default();
            calls::refused(&state.paths.root, &req.method, path, reply.status, req.header("Authorization").is_some());
        }
        let rpc = reply.rpc.clone();
        if let Err(e) = respond(raw, reply, log) && !rpc.is_empty() {
            calls::lost(&state.paths.root, &rpc, &e.to_string());
        }
        ask
    }
}

fn wait_page(id: &str, pair: &str) -> String {
    format!(
        r#"<!doctype html><html lang="zh"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Pith</title>
<style>body{{font:1rem system-ui;display:grid;place-items:center;min-height:90vh;margin:0;color-scheme:light dark}}main{{text-align:center}}p{{font:600 3rem ui-monospace,monospace;letter-spacing:.25em}}</style></head>
<body><main><h1>Pith</h1><p id="pair">{pair}</p></main>
<script>const id="{id}";async function poll(){{try{{const r=await fetch("/authorize/status?id="+id,{{cache:"no-store"}});const s=await r.json();if(s.state==="go"){{location.replace(s.to);return}}if(s.state==="gone"){{document.getElementById("pair").textContent="已过期";return}}}}catch{{}}setTimeout(poll,1500)}}poll()</script></body></html>"#
    )
}

fn respond(raw: tiny_http::Request, reply: Reply, log: bool) -> std::io::Result<()> {
    if log {
        let path = raw.url().split('?').next().unwrap_or("");
        eprintln!(
            "{} {} {} {}",
            raw.method().as_str().escape_default(),
            path.escape_default(),
            reply.status,
            reply.rpc.escape_default()
        );
    }
    let mut response =
        tiny_http::Response::from_data(reply.body.into_bytes()).with_status_code(reply.status);
    for (key, value) in reply
        .headers
        .iter()
        .map(|(k, v)| (*k, v.as_str()))
        .chain(reply.content_type.map(|t| ("Content-Type", t)))
    {
        if let Ok(header) = tiny_http::Header::from_bytes(key, value) {
            response.add_header(header);
        }
    }
    raw.respond(response)
}

#[derive(Default)]
pub(super) struct Workers {
    count: AtomicUsize,
}

struct Slot(Arc<Workers>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.count.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) fn serve(
    server: &tiny_http::Server,
    http: &Arc<Http>,
    workers: &Arc<Workers>,
    log: bool,
    handle: impl Fn(tiny_http::Request) + Clone + Send + 'static,
) {
    for raw in server.incoming_requests() {
        if !http.active.load(Ordering::Acquire) {
            break;
        }
        if workers.count.fetch_add(1, Ordering::Relaxed) >= WORKERS {
            workers.count.fetch_sub(1, Ordering::Relaxed);
            let _ = respond(raw, Reply::empty(503), log);
            continue;
        }
        let slot = Slot(workers.clone());
        let handle = handle.clone();
        std::thread::spawn(move || {
            let _slot = slot;
            handle(raw);
        });
    }
}

#[cfg(test)]
mod tests;
