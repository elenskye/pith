//! 云端 MCP 的 OAuth：限时登记、PKCE S256、浏览器配对和轮换令牌。
//! 只保存登记和授权，等待、授权码、访问令牌留在内存。

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tauri::Url;

use super::super::{Client as ToolClient, Family};
use crate::gateway::images;

const WINDOW: Duration = Duration::from_secs(120);
const WAIT: Duration = Duration::from_secs(300);
const CODE_LIFE: Duration = Duration::from_secs(300);
const ACCESS_LIFE: Duration = Duration::from_secs(3600);
const CLIENTS: usize = 20;
const REGISTERS: u8 = 3;
const PER_MINUTE: usize = 30;
/// `/token` 认不出的请求（格式不对、没发过的授权码和刷新令牌）每分钟最多几次：另一只更紧的桶，不占正常客户端的
const BAD_PER_MINUTE: usize = 10;
const IDLE: i64 = 30 * 86_400;
const LIFE: i64 = 90 * 86_400;
pub(super) const COOKIE: &str = "pith_wait";

pub(super) fn ticket() -> u64 {
    static TICKET: AtomicU64 = AtomicU64::new(0);
    TICKET.fetch_add(1, Ordering::Relaxed) + 1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Client {
    id: String,
    name: String,
    redirect_uris: Vec<String>,
    at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Grant {
    pub id: String,
    client_id: String,
    pub name: String,
    pub family: Family,
    refresh: String,
    prev: String,
    at: i64,
    pub used: i64,
}

impl Grant {
    pub(super) fn live(&self, now: i64) -> bool {
        now.saturating_sub(self.used) < IDLE && now.saturating_sub(self.at) < LIFE
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Saved {
    clients: Vec<Client>,
    pub grants: Vec<Grant>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pair {
    pub code: String,
    pub until: i64,
    /// 一共等多少秒（界面的倒计时条只从这里取）
    pub seconds: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Ask {
    pub id: String,
    pub name: String,
    pub family: Family,
    pub pair: String,
}

pub(super) struct Waiting {
    pub id: String,
    pub pair: String,
    pub cookie: String,
    pub ask: Option<Ask>,
}

struct Code {
    client_id: String,
    redirect_uri: String,
    redirect_required: bool,
    challenge: String,
    name: String,
    family: Family,
}

struct Pending {
    ask: Ask,
    code: Code,
    state: Option<String>,
    until: Instant,
    cookie: String,
    decision: Option<bool>,
}

struct Access {
    grant: String,
    until: Instant,
}

struct Window {
    pair: Pair,
    until: Instant,
    registers: u8,
}

pub(super) struct Auth {
    pub saved: Saved,
    pub dirty: bool,
    pub closed: bool,
    auto: bool,
    window: Option<Window>,
    /// 限流分三只桶：登记和发起授权一只，换令牌、刷新一只（登记被刷满不挡已连上的刷新），
    /// `/token` 认不出的请求另一只（乱发的、乱猜的不挤正常客户端的刷新）
    hits: VecDeque<Instant>,
    token_hits: VecDeque<Instant>,
    bad_token_hits: VecDeque<Instant>,
    pending: HashMap<String, Pending>,
    codes: HashMap<String, (Instant, Code)>,
    access: HashMap<String, Access>,
}

pub(super) use crate::import::intake::now_secs as now;

pub(super) fn random() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("取不到系统随机数");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn pair_code() -> String {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).expect("取不到系统随机数");
    format!("{:04}", u32::from_le_bytes(bytes) % 10_000)
}

fn hash(s: &str) -> String {
    zotero_import::util::sha256_hex(s.as_bytes())
}

fn s256(verifier: &str) -> String {
    images::encode(&Sha256::digest(verifier))
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

pub(super) fn form(s: &str) -> HashMap<String, String> {
    let mut url = Url::parse("http://localhost").unwrap();
    url.set_query(Some(s));
    url.query_pairs().into_owned().collect()
}

fn callback(uri: &str, auto: bool) -> Option<Family> {
    // 看原始 authority，URL 解析会省去显式的默认端口。
    if uri.contains(['#', '\\']) || uri.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = uri.split_once("://")?;
    let authority = rest.split(['/', '?']).next()?.to_ascii_lowercase();
    Url::parse(uri).ok()?;
    match (scheme, authority.as_str()) {
        ("https", "claude.ai" | "claude.com") => Some(Family::Claude),
        ("https", "chatgpt.com") => Some(Family::ChatGpt),
        ("https", "agent.meta.ai") => Some(Family::Muse),
        ("https", host) if google(host, &rest[authority.len()..]) => Some(Family::Gemini),
        ("http", local)
            if auto
                && local.strip_prefix("127.0.0.1:").is_some_and(|port| {
                    port.bytes().all(|b| b.is_ascii_digit())
                        && port.parse::<u16>().is_ok_and(|p| p > 0)
                }) =>
        {
            Some(Family::Other)
        }
        _ => None,
    }
}

/// Google 的回跳是各家服务共用的主机，只认官方列的三个主机和 `/r/<编号>`、`/a/<编号>`
/// （developers.google.com/connected-apps/mcp/oauth）；编号里不许有别的符号，免得拼出别的路径。
fn google(host: &str, path: &str) -> bool {
    matches!(
        host,
        "oauth-redirect.googleusercontent.com"
            | "oauth-redirect-sandbox.googleusercontent.com"
            | "oauth-redirect-test.googleusercontent.com"
    ) && path
        .strip_prefix("/r/")
        .or_else(|| path.strip_prefix("/a/"))
        .is_some_and(|id| {
            !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        })
}

fn full(hits: &mut VecDeque<Instant>) -> bool {
    full_at(hits, PER_MINUTE)
}

fn full_at(hits: &mut VecDeque<Instant>, per_minute: usize) -> bool {
    let t = Instant::now();
    while hits
        .front()
        .is_some_and(|h| t.duration_since(*h) >= Duration::from_secs(60))
    {
        hits.pop_front();
    }
    if hits.len() >= per_minute {
        return true;
    }
    hits.push_back(t);
    false
}

fn failure(status: u16, error: &str) -> (u16, Value) {
    (status, json!({ "error": error }))
}

impl Auth {
    pub(super) fn new(saved: Saved, auto: bool) -> Self {
        Self {
            saved,
            auto,
            dirty: false,
            closed: false,
            window: None,
            hits: VecDeque::new(),
            token_hits: VecDeque::new(),
            bad_token_hits: VecDeque::new(),
            pending: HashMap::new(),
            codes: HashMap::new(),
            access: HashMap::new(),
        }
    }

    pub(super) fn resource_metadata(base: &str) -> Value {
        json!({
            "resource": format!("{base}/mcp"), "authorization_servers": [base],
            "bearer_methods_supported": ["header"], "resource_name": "Pith",
        })
    }

    pub(super) fn server_metadata(base: &str) -> Value {
        json!({
            "issuer": base,
            "authorization_endpoint": format!("{base}/authorize"),
            "token_endpoint": format!("{base}/token"),
            "registration_endpoint": format!("{base}/register"),
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
        })
    }

    pub(super) fn open(&mut self) -> Result<Pair, String> {
        if let Some(w) = &self.window {
            return Ok(w.pair.clone());
        }
        if self.pending.values().any(|p| p.decision.is_none()) {
            return Err("待确认".into());
        }
        let pair = Pair {
            code: pair_code(),
            until: now() + WINDOW.as_secs() as i64,
            seconds: WINDOW.as_secs() as i64,
        };
        self.window = Some(Window {
            pair: pair.clone(),
            until: Instant::now() + WINDOW,
            registers: 0,
        });
        Ok(pair)
    }

    pub(super) fn pair(&self) -> Option<Pair> {
        self.window.as_ref().map(|w| w.pair.clone())
    }

    fn limited(&mut self) -> bool {
        full(&mut self.hits)
    }

    pub(super) fn register(&mut self, body: &[u8]) -> (u16, Value) {
        if self.limited() {
            return failure(429, "slow_down");
        }
        if !self.auto {
            match self.window.as_mut() {
                Some(w) if w.registers < REGISTERS => w.registers += 1,
                _ => return failure(403, "access_denied"),
            }
        }
        let Ok(v) = serde_json::from_slice::<Value>(body) else {
            return failure(400, "invalid_client_metadata");
        };
        let Some(uris) = v["redirect_uris"].as_array().filter(|a| !a.is_empty()) else {
            return failure(400, "invalid_redirect_uri");
        };
        let Some(uris): Option<Vec<String>> = uris
            .iter()
            .map(|u| {
                let uri = u.as_str()?;
                callback(uri, self.auto)?;
                Some(uri.to_owned())
            })
            .collect()
        else {
            return failure(400, "invalid_redirect_uri");
        };
        // Gemini 登记时可能要带密钥的方式：照样按公开客户端登记，回 `none`、不发密钥（RFC 7591 允许服务端改）
        let gemini = uris.iter().all(|u| callback(u, self.auto) == Some(Family::Gemini));
        if v.get("token_endpoint_auth_method").is_some_and(|m| {
            m != "none" && !(gemini && (m == "client_secret_basic" || m == "client_secret_post"))
        }) {
            return failure(400, "invalid_client_metadata");
        }
        if self.saved.clients.len() >= CLIENTS {
            let Some(i) = self.saved.clients.iter().position(|c| {
                !self.saved.grants.iter().any(|g| g.client_id == c.id)
                    && !self.pending.values().any(|p| p.code.client_id == c.id)
                    && !self.codes.values().any(|(_, code)| code.client_id == c.id)
            }) else {
                return failure(400, "invalid_client_metadata");
            };
            self.saved.clients.remove(i);
        }
        let name: String = v["client_name"]
            .as_str()
            .unwrap_or("")
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(60)
            .collect();
        let client = Client {
            id: random(),
            name: if name.is_empty() {
                callback(&uris[0], self.auto).unwrap().label().into()
            } else {
                name
            },
            redirect_uris: uris,
            at: now(),
        };
        let reply = json!({
            "client_id": client.id, "client_id_issued_at": client.at,
            "client_name": client.name, "redirect_uris": client.redirect_uris,
            "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        });
        self.saved.clients.push(client);
        self.dirty = true;
        (201, reply)
    }

    pub(super) fn authorize(&mut self, query: &str) -> Result<Waiting, (u16, &'static str)> {
        if self.limited() {
            return Err((429, "太频繁"));
        }
        if !self.auto && self.window.is_none() {
            return Err((403, "未开放"));
        }
        let q = form(query);
        let get = |k: &str| q.get(k).map_or("", String::as_str);
        let client = self
            .saved
            .clients
            .iter()
            .find(|c| c.id == get("client_id"))
            .ok_or((400, "客户端无效"))?;
        let redirect_required = q.contains_key("redirect_uri");
        let redirect = match q.get("redirect_uri") {
            None if client.redirect_uris.len() == 1 => &client.redirect_uris[0],
            Some(uri) if client.redirect_uris.contains(uri) => uri,
            _ => return Err((400, "回调无效")),
        };
        let family = callback(redirect, self.auto).ok_or((400, "回调无效"))?;
        let challenge = get("code_challenge");
        if get("response_type") != "code"
            || get("code_challenge_method") != "S256"
            || challenge.len() != 43
            || !challenge
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return Err((400, "PKCE 无效"));
        }

        let id = random();
        let cookie = random();
        let pair = self.window.take().map_or_else(pair_code, |w| w.pair.code);
        let ask = Ask {
            id: id.clone(),
            name: client.name.clone(),
            family,
            pair: pair.clone(),
        };
        self.pending.insert(
            id.clone(),
            Pending {
                ask: ask.clone(),
                code: Code {
                    client_id: client.id.clone(),
                    redirect_uri: redirect.clone(),
                    redirect_required,
                    challenge: challenge.to_owned(),
                    name: client.name.clone(),
                    family,
                },
                state: q.get("state").cloned(),
                until: Instant::now() + WAIT,
                cookie: hash(&cookie),
                decision: self.auto.then_some(true),
            },
        );
        Ok(Waiting {
            id,
            pair,
            cookie,
            ask: (!self.auto).then_some(ask),
        })
    }

    pub(super) fn answer(&mut self, id: &str, allow: bool) -> bool {
        let Some(p) = self.pending.get_mut(id).filter(|p| p.decision.is_none()) else {
            return false;
        };
        p.decision = Some(allow);
        true
    }

    pub(super) fn status(&mut self, id: &str, cookie: Option<&str>) -> Value {
        let Some(p) = self
            .pending
            .get(id)
            .filter(|p| cookie.is_some_and(|c| hash(c) == p.cookie))
        else {
            return json!({ "state": "gone" });
        };
        let Some(allow) = p.decision else {
            return json!({ "state": "wait" });
        };
        let p = self.pending.remove(id).unwrap();
        let mut to = Url::parse(&p.code.redirect_uri).unwrap();
        if allow {
            let code = random();
            to.query_pairs_mut().append_pair("code", &code);
            self.codes
                .insert(hash(&code), (Instant::now() + CODE_LIFE, p.code));
        } else {
            to.query_pairs_mut().append_pair("error", "access_denied");
        }
        if let Some(state) = p.state {
            to.query_pairs_mut().append_pair("state", &state);
        }
        json!({ "state": "go", "to": to.as_str() })
    }

    pub(super) fn asks(&self) -> Vec<Ask> {
        self.pending
            .values()
            .filter(|p| p.decision.is_none())
            .map(|p| p.ask.clone())
            .collect()
    }

    pub(super) fn token(&mut self, body: &[u8]) -> (u16, Value) {
        let p = form(&String::from_utf8_lossy(body));
        let get = |k: &str| p.get(k).map_or("", String::as_str);
        // 先认：是发过的授权码、刷新令牌才扣正常的桶；认不出的走更紧的另一只（仍限流，挡乱猜）
        let known = match get("grant_type") {
            "authorization_code" => self.codes.contains_key(&hash(get("code"))),
            "refresh_token" => {
                let h = hash(get("refresh_token"));
                self.saved.grants.iter().any(|g| g.refresh == h || g.prev == h)
            }
            _ => false,
        };
        let limited = if known { full(&mut self.token_hits) } else { full_at(&mut self.bad_token_hits, BAD_PER_MINUTE) };
        if limited {
            return failure(429, "slow_down");
        }
        match get("grant_type") {
            "authorization_code" => {
                let hashed = hash(get("code"));
                let Some((_, code)) = self.codes.get(&hashed) else {
                    return failure(400, "invalid_grant");
                };
                let verifier = get("code_verifier");
                if code.client_id != get("client_id")
                    || (code.redirect_required || p.contains_key("redirect_uri"))
                        && code.redirect_uri != get("redirect_uri")
                    || !(43..=128).contains(&verifier.len())
                    || !verifier
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
                    || s256(verifier) != code.challenge
                {
                    return failure(400, "invalid_grant");
                }
                let (_, code) = self.codes.remove(&hashed).unwrap();
                let refresh = random();
                let id = random();
                let now = now();
                self.saved.grants.push(Grant {
                    id: id.clone(),
                    client_id: code.client_id,
                    name: code.name,
                    family: code.family,
                    refresh: hash(&refresh),
                    prev: String::new(),
                    at: now,
                    used: now,
                });
                self.dirty = true;
                (200, self.issue(id, refresh))
            }
            "refresh_token" => {
                let h = hash(get("refresh_token"));
                let client_id = get("client_id");
                let Some(g) = self
                    .saved
                    .grants
                    .iter_mut()
                    .find(|g| g.refresh == h || g.prev == h)
                else {
                    return failure(400, "invalid_grant");
                };
                let id = g.id.clone();
                if g.prev == h {
                    self.revoke(&id);
                    return failure(400, "invalid_grant");
                }
                if !client_id.is_empty() && g.client_id != client_id {
                    return failure(400, "invalid_grant");
                }
                // Google 要求刷新时交回同一枚；别家一次一换
                let refresh = if g.family == Family::Gemini {
                    get("refresh_token").to_owned()
                } else {
                    let refresh = random();
                    g.prev = std::mem::replace(&mut g.refresh, hash(&refresh));
                    refresh
                };
                g.used = now();
                self.dirty = true;
                self.access.retain(|_, a| a.grant != id);
                (200, self.issue(id, refresh))
            }
            _ => failure(400, "unsupported_grant_type"),
        }
    }

    fn issue(&mut self, grant: String, refresh: String) -> Value {
        let access = random();
        self.access.insert(
            hash(&access),
            Access {
                grant,
                until: Instant::now() + ACCESS_LIFE,
            },
        );
        json!({ "access_token": access, "token_type": "Bearer", "expires_in": ACCESS_LIFE.as_secs(), "refresh_token": refresh })
    }

    /// 直接给一家授权，交回令牌
    #[cfg(test)]
    pub(super) fn trust(&mut self, id: &str, name: &str) -> String {
        self.saved.grants.push(Grant {
            id: id.into(), client_id: id.into(), name: name.into(), family: Family::Claude,
            refresh: String::new(), prev: String::new(), at: now(), used: now(),
        });
        self.issue(id.into(), String::new())["access_token"].as_str().unwrap().into()
    }

    pub(super) fn check(&mut self, token: &str) -> Option<(String, ToolClient)> {
        let a = self.access.get(&hash(token))?;
        let g = self.saved.grants.iter_mut().find(|g| g.id == a.grant)?;
        let now = now();
        // 「最后用」一小时记一次：每个请求都写会每次碰主库
        if g.used + 3600 <= now {
            g.used = now;
            self.dirty = true;
        }
        Some((
            g.id.clone(),
            ToolClient {
                name: g.name.clone(),
                family: g.family,
            },
        ))
    }

    pub(super) fn revoke(&mut self, id: &str) {
        let before = self.saved.grants.len();
        self.saved.grants.retain(|g| g.id != id);
        self.access.retain(|_, a| a.grant != id);
        self.dirty |= self.saved.grants.len() != before;
    }

    pub(super) fn expire(&mut self) {
        let t = Instant::now();
        if self.window.as_ref().is_some_and(|w| w.until <= t) {
            self.window = None;
        }
        self.pending.retain(|_, p| p.until > t);
        self.codes.retain(|_, (until, _)| *until > t);
        self.access.retain(|_, a| a.until > t);

        let now = now();
        let before = self.saved.grants.len();
        self.saved.grants.retain(|g| g.live(now));
        if self.saved.grants.len() != before {
            self.access
                .retain(|_, a| self.saved.grants.iter().any(|g| g.id == a.grant));
            self.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests;
