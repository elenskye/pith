//! 真接口：地址、认证、重试、读流。
//!
//! - 可重试的（连不上、408 / 409 / 429 / 5xx / 529）照 2、5、15、30、60 秒重发，有 `retry-after` 听它的（最多 60 秒）；
//!   流开始以后断了不重发（已经在计费），按估计记账、报错。
//! - 读流放在另一条线程里，这边每 0.1 秒看一次「停」：点停立刻返回，读流的线程收到下一行时自己丢掉连接。
//! - 密钥只放在请求头里，不进日志、报错。

use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::catalog::ModelSpec;
use super::vertex::{self, VertexConfig};
use super::{Delta, ErrorKind, GateError, Model, Origin, Provider, Reply, Request, Tokens, Wire, WireStream, anthropic, chat, gemini, openai};

pub const WAITS: [u64; 5] = [2, 5, 15, 30, 60];

fn agent(timeout_recv_body: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(300)))
        .timeout_recv_body(Some(timeout_recv_body))
        .http_status_as_error(false)
        .max_redirects(0)
        .user_agent(crate::metadata::net::APP_UA)
        .tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build()
        .into()
}

pub enum Credential {
    Key(String),
    /// Vertex：gcloud 的 ADC 换来的令牌
    Adc,
}

pub struct HttpModel {
    spec: &'static ModelSpec,
    credential: Credential,
    url: String,
    /// Vertex 的配额项目（`x-goog-user-project`）
    quota_project: Option<String>,
    agent: ureq::Agent,
    /// 测试里把重试的等待缩短
    waits: Vec<u64>,
}

impl HttpModel {
    pub fn new(spec: &'static ModelSpec, credential: Credential, vertex: Option<&VertexConfig>) -> Result<HttpModel, GateError> {
        let url = match spec.provider {
            Provider::Anthropic => anthropic::URL.to_string(),
            Provider::Openai => openai::URL.to_string(),
            Provider::Meta => openai::META_URL.to_string(),
            Provider::Deepseek | Provider::Aliyun | Provider::Stepfun | Provider::Kimi | Provider::Openrouter => chat::url(spec.provider).to_string(),
            Provider::Google => gemini::url(spec.api_model),
            Provider::Vertex => match vertex.filter(|v| v.is_set()) {
                Some(v) => v.gemini_url(spec.api_model),
                None => return Err(GateError::new(ErrorKind::Auth, "还没填 Vertex AI 的项目 ID：在「设置 › API 接口」里填。")),
            },
        };
        let quota_project = (spec.provider == Provider::Vertex).then(|| vertex.map(|v| v.project.trim().to_string()).unwrap_or_default());
        Ok(HttpModel { spec, credential, url, quota_project, agent: agent(Duration::from_secs(BODY_SECS)), waits: WAITS.to_vec() })
    }

    /// 测试用：换成本机假服务的地址、不真等
    #[cfg(test)]
    pub fn at(mut self, url: &str) -> HttpModel {
        self.url = url.into();
        self.waits = vec![0; WAITS.len()];
        self
    }

    pub fn origin(&self) -> Origin {
        Origin { provider: self.spec.provider, model: self.spec.api_model.into() }
    }

    /// 发出去的 body（不发请求）
    pub fn body(&self, req: &Request) -> Value {
        let o = self.origin();
        match self.spec.provider.wire() {
            Wire::Messages => anthropic::encode(req, self.spec, &o),
            Wire::Responses => openai::encode(req, self.spec, &o),
            Wire::Chat => chat::encode(req, self.spec, &o),
            Wire::Gemini => gemini::encode(req, self.spec, &o),
        }
    }

    fn stream(&self, request_id: Option<String>) -> Box<dyn WireStream> {
        let o = self.origin();
        match self.spec.provider.wire() {
            Wire::Messages => Box::new(anthropic::AnthropicStream::new(o, request_id)),
            Wire::Responses => Box::new(openai::ResponsesStream::new(o, request_id)),
            Wire::Chat => Box::new(chat::ChatStream::new(o, request_id)),
            Wire::Gemini => Box::new(gemini::GeminiStream::new(o, request_id)),
        }
    }

    fn headers(&self) -> Result<Vec<(&'static str, String)>, GateError> {
        let mut h = vec![("accept", "text/event-stream".to_string())];
        match (&self.credential, self.spec.provider) {
            (Credential::Key(k), Provider::Anthropic) => {
                h.push(("x-api-key", k.clone()));
                h.push(("anthropic-version", anthropic::API_VERSION.into()));
                let betas: Vec<&str> = [(self.spec.fallback, anthropic::FALLBACK_BETA), (anthropic::binds(self.spec), anthropic::BINDING_BETA)].into_iter().filter_map(|(on, b)| on.then_some(b)).collect();
                if !betas.is_empty() {
                    h.push(("anthropic-beta", betas.join(",")));
                }
            }
            (Credential::Key(k), Provider::Google) => h.push(("x-goog-api-key", k.clone())),
            (Credential::Key(k), _) => h.push(("authorization", format!("Bearer {k}"))),
            (Credential::Adc, _) => {
                h.push(("authorization", format!("Bearer {}", vertex::token().get()?)));
                if let Some(p) = self.quota_project.as_ref().filter(|p| !p.is_empty()) {
                    h.push(("x-goog-user-project", p.clone()));
                }
            }
        }
        Ok(h)
    }

    fn error_message(&self, status: u16, body: &Value) -> String {
        match self.spec.provider {
            Provider::Anthropic => anthropic::error_message(status, body),
            Provider::Openai | Provider::Meta => openai::error_message(self.spec.provider, status, body),
            Provider::Deepseek | Provider::Aliyun | Provider::Stepfun | Provider::Kimi | Provider::Openrouter => chat::error_message(self.spec.provider, status, body),
            Provider::Google => gemini::error_message(status, body, false),
            Provider::Vertex => gemini::error_message(status, body, true),
        }
    }
}

/// 限流、超时、冲突、服务端出错：值得重试
pub fn retryable(status: u16) -> bool {
    matches!(status, 408 | 409 | 429) || status >= 500
}

fn error_kind(status: u16) -> ErrorKind {
    match status {
        401..=403 => ErrorKind::Auth,
        429 | 529 => ErrorKind::Busy,
        s if s >= 500 => ErrorKind::Busy,
        _ => ErrorKind::BadRequest,
    }
}

/// 等一会儿（可以被停）
fn wait(seconds: u64, cancel: &AtomicBool) -> Result<(), GateError> {
    for _ in 0..seconds * 10 {
        if cancel.load(Ordering::SeqCst) {
            return Err(GateError::cancelled());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn read_error_body(resp: &mut ureq::http::Response<ureq::Body>) -> Value {
    let mut text = String::new();
    let _ = resp.body_mut().as_reader().take(256 * 1024).read_to_string(&mut text);
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

/// Google 的错误里带的「多久以后再试」（秒）
pub fn retry_delay(v: &Value) -> Option<u64> {
    let details = v.pointer("/error/details").or_else(|| v.pointer("/0/error/details"))?.as_array()?;
    let d = details.iter().find(|d| d["@type"].as_str().is_some_and(|t| t.ends_with("RetryInfo")))?;
    d["retryDelay"].as_str()?.trim_end_matches('s').parse::<f64>().ok().map(|x| x.ceil() as u64)
}

/// 一次回答最长读多久（1.3.5：以前 30 分钟，Kimi 这类慢的长回答会被截断、白花；现在靠下面「多久没字」断）
const BODY_SECS: u64 = 3 * 60 * 60;
/// 多久一个字（连同心跳行）都没有就断开（1.3.5 审查：以前挂着不回能一直等到 30 分钟）
const IDLE_SECS: u64 = 10 * 60;

/// 中途断了、停了：按估计算已经花掉的。输入按估计；输出按收到的字数和过了多久（每秒约 60 token，
/// 思考只回摘要、不回字的那段也在计费）取大的，不超过这次的输出上限——宁多勿少
fn spent(input_estimate: u64, chars: usize, secs: u64, max_output: u64) -> Tokens {
    let by_chars = chars as u64 * 3 / 2 + 200;
    let by_time = (secs * 60).min(max_output.max(by_chars));
    Tokens { input: input_estimate, output: by_chars.max(by_time), ..Default::default() }
}

impl Model for HttpModel {
    fn spec(&self) -> &'static ModelSpec {
        self.spec
    }

    fn send(&self, req: &Request, on: &mut dyn FnMut(Delta), cancel: &AtomicBool) -> Result<Reply, GateError> {
        let body = self.body(req).to_string();
        let input_estimate = req.input_estimate();
        let who = self.spec.provider.label();
        let mut attempt = 0;
        let resp = loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(GateError::cancelled());
            }
            let mut r = self.agent.post(&self.url).header("content-type", "application/json");
            for (k, v) in self.headers()? {
                r = r.header(k, v);
            }
            let sent = r.send(body.as_str());
            let mut resp = match sent {
                Ok(resp) => resp,
                // 请求已经发出去、等回应等超时了：对方可能已经在算、在计费，不再重发（1.3.5 审查：以前重发五次，可能重复计费）
                Err(ureq::Error::Timeout(ureq::Timeout::RecvResponse)) => {
                    return Err(GateError { kind: ErrorKind::Network, message: format!("{who} 5 分钟没有回应，断开了。请求已经发出，输入按估计记进了用量。"), spent: Some(spent(input_estimate, 0, 0, 0)) });
                }
                Err(e) => {
                    if attempt < self.waits.len() {
                        wait(self.waits[attempt], cancel)?;
                        attempt += 1;
                        continue;
                    }
                    return Err(GateError::new(ErrorKind::Network, format!("连不上 {who}（{e}）。检查网络后再试，这次没有产生费用。")));
                }
            };
            let status = resp.status().as_u16();
            if status == 200 {
                break resp;
            }
            let after = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|s| s.trim().parse::<u64>().ok());
            let v = read_error_body(&mut resp);
            if status == 401 && matches!(self.credential, Credential::Adc) {
                vertex::token().forget();
            }
            // 要等很久的（Google 免费额度一天的上限用完了）不重试，直接说清楚
            let long_wait = retry_delay(&v).is_some_and(|d| d > 90);
            if retryable(status) && attempt < self.waits.len() && !long_wait {
                let w = self.waits[attempt];
                wait(after.map(|a| a.min(60)).filter(|_| w > 0).unwrap_or(w), cancel)?;
                attempt += 1;
                continue;
            }
            return Err(GateError::new(error_kind(status), format!("{}这次没有产生费用。", self.error_message(status, &v))));
        };
        let request_id = ["request-id", "x-request-id"].iter().find_map(|h| resp.headers().get(*h).and_then(|v| v.to_str().ok()).map(String::from));
        let sse = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|s| s.starts_with("text/event-stream"));
        let mut stream = self.stream(request_id);
        if !sse {
            return Err(GateError { kind: ErrorKind::Upstream, message: format!("{who} 没有按流式回答。"), spent: Some(spent(input_estimate, 0, 0, 0)) });
        }
        // 读流的线程：一行一行送过来；这边停了，它在下一行时丢掉连接
        let (tx, rx) = mpsc::sync_channel::<Result<String, String>>(512);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let reader = resp.into_body().into_reader();
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines() {
                if stopping.load(Ordering::SeqCst) {
                    break;
                }
                let msg = line.map_err(|e| e.to_string());
                let failed = msg.is_err();
                if tx.send(msg).is_err() || failed {
                    break;
                }
            }
        });
        let started = Instant::now();
        let max_output = req.max_output_tokens as u64;
        let fail = |stream: &dyn WireStream, kind: ErrorKind, message: String| GateError { kind, message, spent: Some(spent(input_estimate, stream.chars(), started.elapsed().as_secs(), max_output)) };
        let mut last = Instant::now();
        loop {
            if cancel.load(Ordering::SeqCst) {
                stop.store(true, Ordering::SeqCst);
                return Err(fail(stream.as_ref(), ErrorKind::Cancelled, "已停止。已经生成的部分仍会计费，按估计记进了用量。".into()));
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(line)) => {
                    last = Instant::now();
                    let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
                    if data == "[DONE]" {
                        break;
                    }
                    let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
                    for d in stream.feed(&v) {
                        on(d);
                    }
                    if stream.done() {
                        stop.store(true, Ordering::SeqCst);
                        break;
                    }
                }
                Ok(Err(e)) => return Err(fail(stream.as_ref(), ErrorKind::Network, format!("接收回答时连接断了（{e}）。已经生成的部分按估计记进了用量。"))),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if last.elapsed() > Duration::from_secs(IDLE_SECS) {
                        stop.store(true, Ordering::SeqCst);
                        return Err(fail(stream.as_ref(), ErrorKind::Network, format!("{who} {} 分钟没有回一个字，断开了。已经生成的部分按估计记进了用量。", IDLE_SECS / 60)));
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let chars = stream.chars();
        let secs = started.elapsed().as_secs();
        stream.finish().map_err(|m| GateError { kind: ErrorKind::Upstream, message: m, spent: Some(spent(input_estimate, chars, secs, max_output)) })
    }
}
