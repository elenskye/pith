//! 本机模型（3.0.0）：`<Studio>/LLM` 里的向量模型和重排模型，给语义检索用。
//!
//! - 那个文件夹归站主（和柚儿园共用），Pith **只读**清单 `config/models.json`（第 3 版）、只经 `scripts/llmctl.sh` 启动，不改里面任何文件。
//! - 每类用端口上在跑的那一项（清单里同一类的哪一项都行，柚儿园换过模型也照用；不在清单里的报错、退回按词）；
//!   没人起时起清单里的第一项（`llmctl.sh` 把类名当作它的第一个模型）。向量在 `127.0.0.1:8081`
//!   （OpenAI 兼容的 `/v1/embeddings`），重排在 `127.0.0.1:8082`（`/v1/rerank`）；端口是 `llmctl.sh` 定的，清单里没有。
//!   只连本机，不走代理，不花钱。
//! - **启动时起**（`warm`，后台、不挡启动）：先看 `/health`，已经起好的（柚儿园起的、上次留下的）直接用；没起就
//!   `llmctl.sh start <key> --by pith`，最多等 45 秒。用到时（`ensure`）没在跑也照这样起一次。
//!   **退出不停、闲置不停**：两个 App 共用，柚儿园也是退出不停。换 Studio 时经脚本停本次 Pith 起过的旧服务，再起新位置的；
//!   停之前用 `llmctl.sh status` 核对端口上还是这次起的那个进程（`By: pith`、进程号和起完时记下的一样），
//!   中途退了、换成柚儿园起的就不停（`stop` 只认类名，脚本不分是谁起的）。
//! - 三种模式：`Real`；`Mock`（测试和 `PITH_LOCAL_MODELS=mock`：按字和相邻两字散列出向量，不起进程、不连网络）；
//!   `Off`（找不到那个文件夹、清单不是第 3 版或读不懂，或 `PITH_LOCAL_MODELS=off`）：语义检索退回按词检索。
//!   文件夹的位置默认 `<Studio>/LLM`（`studio::Studio::llm`），`PITH_LLM_DIR` 可以另指。

pub mod embed;
pub mod rerank;

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

pub const LLM_DIR_ENV: &str = "PITH_LLM_DIR";
pub const MODE_ENV: &str = "PITH_LOCAL_MODELS";
/// `llmctl.sh start … --by pith`：记下是谁起的（`status` 里的 `By: pith`）
const OWNER: &str = "pith";
const SCRIPT_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
const READY_TIMEOUT: Duration = Duration::from_secs(45);
const MANIFEST_VERSION: i64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Real,
    Mock,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Svc {
    Embedding,
    Rerank,
}

impl Svc {
    pub const ALL: [Svc; 2] = [Svc::Embedding, Svc::Rerank];

    /// llmctl.sh 和清单里的类名
    pub fn arg(self) -> &'static str {
        match self {
            Svc::Embedding => "embedding",
            Svc::Rerank => "rerank",
        }
    }

    /// `llmctl.sh` 定的端口
    pub fn port(self) -> u16 {
        match self {
            Svc::Embedding => 8081,
            Svc::Rerank => 8082,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Svc::Embedding => "向量模型",
            Svc::Rerank => "重排模型",
        }
    }

    fn idx(self) -> usize {
        self as usize
    }
}

/// 清单里的一个向量 / 重排模型
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceModel {
    /// llmctl.sh 的 key，也是接口里的模型名
    pub key: String,
    /// Hugging Face 上的模型 id
    pub id: String,
    pub name: String,
    pub context: i64,
    /// 向量模型：向量的维数
    pub dimension: Option<i64>,
    /// 向量模型：问题怎么写（`{task}` 任务说明、`{text}` 问题）
    pub query: Option<String>,
    /// 向量模型：清单里默认的任务说明
    pub task: Option<String>,
    /// 重排模型：一次请求送几条（清单的 `candidates`）
    pub candidates: Option<i64>,
    /// 重排模型：单条候选、问题最长多少 token（清单的 `documentTokens`、`queryTokens`）
    pub document_tokens: Option<i64>,
    pub query_tokens: Option<i64>,
}

impl ServiceModel {
    /// 检索用的问题按模型的模板写（`task` 空时用清单里的）；存进索引的段落原样送
    pub fn question(&self, task: &str, text: &str) -> String {
        let task = if task.trim().is_empty() { self.task.as_deref().unwrap_or_default() } else { task };
        match &self.query {
            Some(q) => q.replace("{task}", task).replace("{text}", text),
            None => text.into(),
        }
    }

    /// 向量按它分开存（`search.kb_vecs.model`、对齐记下的模型）：key 加维数，换了模型或维数，旧向量不拿来比、重算
    pub fn vec_tag(&self) -> String {
        match self.dimension {
            Some(d) => format!("{}/{d}", self.key),
            None => self.key.clone(),
        }
    }

    fn mock(svc: Svc) -> Self {
        let embedding = svc == Svc::Embedding;
        ServiceModel {
            key: format!("mock-{}", svc.arg()),
            id: format!("mock/{}", svc.arg()),
            name: format!("模拟{}", svc.label()),
            context: 8192,
            dimension: embedding.then_some(embed::MOCK_DIMENSION as i64),
            query: None,
            task: None,
            candidates: None,
            document_tokens: None,
            query_tokens: None,
        }
    }
}

/// 和 llmctl.sh 一样：字母、数字、`._-`，不以 `-`、`.` 开头，不和类名重
fn key_ok(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 80
        && key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !key.starts_with(['-', '.'])
        && !["embedding", "rerank"].contains(&key)
}

/// 读清单里某一类的全部模型（清单的顺序；第一项是没人起时 Pith 起的那个）。哪一项写得不对整份都不认，和 llmctl.sh 一样
pub fn models(manifest: &str, svc: Svc) -> Result<Vec<ServiceModel>, String> {
    let v: Value = serde_json::from_str(manifest).map_err(|_| "本机模型的清单（config/models.json）读不懂。".to_string())?;
    if v["version"].as_i64() != Some(MANIFEST_VERSION) {
        return Err(format!("本机模型的清单不是第 {MANIFEST_VERSION} 版，Pith 不认识。"));
    }
    let list = v[svc.arg()].as_array().filter(|a| !a.is_empty()).ok_or_else(|| format!("本机模型的清单里没有{}。", svc.label()))?;
    let bad = || format!("本机模型的清单里，{}写得不对。", svc.label());
    let mut out: Vec<ServiceModel> = Vec::with_capacity(list.len());
    for m in list {
        let key = m["key"].as_str().unwrap_or_default();
        if !key_ok(key) || out.iter().any(|x| x.key == key) {
            return Err(bad());
        }
        let text = |f: &str| m[f].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let (Some(id), Some(name), Some(context)) = (text("id"), text("name"), m["context"].as_i64()) else { return Err(bad()) };
        let mut model = ServiceModel { key: key.into(), id, name, context, dimension: None, query: None, task: None, candidates: None, document_tokens: None, query_tokens: None };
        match svc {
            Svc::Embedding => {
                let dimension = m["dimension"].as_i64().filter(|d| (1..=65536).contains(d));
                let query = m["query"].as_str().filter(|q| q.contains("{text}"));
                let (Some(dimension), Some(query), Some(task)) = (dimension, query, text("task")) else { return Err(bad()) };
                (model.dimension, model.query, model.task) = (Some(dimension), Some(query.into()), Some(task));
            }
            Svc::Rerank => {
                // 读不到的用 rerank.rs 的默认
                let limit = |f: &str| m[f].as_i64().filter(|n| (1..=1_048_576).contains(n));
                (model.candidates, model.document_tokens, model.query_tokens) = (limit("candidates"), limit("documentTokens"), limit("queryTokens"));
            }
        }
        out.push(model);
    }
    Ok(out)
}

/// 某一类的第一个模型（测试用）
#[cfg(test)]
fn first_model(manifest: &str, svc: Svc) -> Result<ServiceModel, String> {
    models(manifest, svc).map(|mut v| v.remove(0))
}

pub struct LocalModels {
    mode: Mode,
    root: PathBuf,
    root_id: Option<(u64, u64)>,
    /// `Off` 的原因（找不到文件夹、清单有误）
    off: Option<String>,
    /// 两个服务的端口（测试换成假服务的）
    ports: [u16; 2],
    /// 同一类同时只做一次启动，记下这份 LocalModels 起过的服务。
    starting: [Mutex<Option<Owned>>; 2],
    retired: AtomicBool,
    /// 端口上最近一次看到在跑的模型（清单里的 key）：别人起了清单里别的一项，就用那一项
    active: Mutex<[Option<String>; 2]>,
}

/// 给界面看的状态（设置页、提问框）
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalStatus {
    pub mode: Mode,
    pub dir: String,
    pub embedding: Option<ServiceModel>,
    pub rerank: Option<ServiceModel>,
    pub embedding_running: bool,
    pub rerank_running: bool,
    /// 用不了的原因（找不到文件夹、清单有误）
    pub issue: Option<String>,
}

struct ScriptOut {
    code: i32,
    text: String,
}

/// 这份 LocalModels 起过的服务：起的哪一项，`llmctl.sh status` 报的进程号（还没查到是 None）
struct Owned {
    key: String,
    pid: Option<u32>,
}

/// `llmctl.sh status <类>` 的回答里，`key` 是 Pith 起的、在跑时交回进程号。
/// 第一行 `Running: KEY (PID N)`，下面有 `By: pith`；没在跑是 `No managed …` 一行。
fn owned_pid(text: &str, key: &str) -> Option<u32> {
    let (running, pid) = text.lines().next()?.trim().strip_prefix("Running: ")?.split_once(" (PID ")?;
    let pid = pid.strip_suffix(')')?.trim().parse().ok()?;
    let ours = text.lines().any(|line| line.trim() == format!("By: {OWNER}"));
    (running == key && ours).then_some(pid)
}

impl LocalModels {
    pub fn new(mode: Mode, root: PathBuf) -> Self {
        let root_id = std::fs::metadata(&root).ok().map(|m| (m.dev(), m.ino()));
        LocalModels { mode, root, root_id, off: None, ports: [Svc::Embedding.port(), Svc::Rerank.port()], starting: [Mutex::new(None), Mutex::new(None)], retired: AtomicBool::new(false), active: Mutex::new([None, None]) }
    }

    /// 按环境变量：`PITH_LLM_DIR` 另指文件夹（没指就用 `default_root`，一般是 `<Studio>/LLM`），`PITH_LOCAL_MODELS` 选模式
    pub fn detect(default_root: PathBuf) -> Self {
        let root = std::env::var_os(LLM_DIR_ENV).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or(default_root);
        Self::resolve(&std::env::var(MODE_ENV).unwrap_or_default(), root)
    }

    /// 测试默认模拟；别的时候 `llmctl.sh` 在、清单两类都读得懂才用真的，不然是 `Off`
    pub fn resolve(wanted: &str, root: PathBuf) -> Self {
        let mode = match wanted {
            "mock" => Mode::Mock,
            "off" => Mode::Off,
            "real" => Mode::Real,
            _ if cfg!(test) => Mode::Mock,
            _ => Mode::Real,
        };
        let mut m = LocalModels::new(mode, root);
        if mode == Mode::Real {
            let problem = if m.llmctl().is_file() { Svc::ALL.into_iter().find_map(|svc| m.read_model(svc).err()) } else { Some(m.not_found()) };
            if let Some(p) = problem {
                m.mode = Mode::Off;
                m.off = Some(p);
            }
        }
        m
    }

    /// 测试：两个服务换成假服务的端口
    #[cfg(test)]
    fn with_ports(mut self, ports: [u16; 2]) -> Self {
        self.ports = ports;
        self
    }

    pub fn mode(&self) -> Mode {
        if self.retired.load(Ordering::SeqCst) { Mode::Off } else { self.mode }
    }

    fn check_current(&self) -> Result<(), String> {
        if self.retired.load(Ordering::SeqCst) { Err("Studio 已换位置。".into()) } else { Ok(()) }
    }

    pub fn is_mock(&self) -> bool {
        self.mode == Mode::Mock
    }

    /// `http://127.0.0.1:<端口>`
    pub fn url(&self, svc: Svc) -> String {
        format!("http://127.0.0.1:{}", self.ports[svc.idx()])
    }

    fn llmctl(&self) -> PathBuf {
        self.root.join("scripts/llmctl.sh")
    }

    fn not_found(&self) -> String {
        format!("没有找到本机模型（{}）。", self.root.display())
    }

    fn read_models(&self, svc: Svc) -> Result<Vec<ServiceModel>, String> {
        let text = std::fs::read_to_string(self.root.join("config/models.json")).map_err(|_| "读不了本机模型的清单（config/models.json）。".to_string())?;
        models(&text, svc)
    }

    fn read_model(&self, svc: Svc) -> Result<ServiceModel, String> {
        self.read_models(svc).map(|mut v| v.remove(0))
    }

    fn active(&self, svc: Svc) -> Option<String> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())[svc.idx()].clone()
    }

    fn set_active(&self, svc: Svc, key: Option<String>) {
        self.active.lock().unwrap_or_else(|e| e.into_inner())[svc.idx()] = key;
    }

    /// 这一类用哪个模型（不启动、不连服务）：端口上最近看到在跑的那一项，没看到过就是清单的第一项
    pub fn model(&self, svc: Svc) -> Result<ServiceModel, String> {
        self.check_current()?;
        match self.mode {
            Mode::Mock => Ok(ServiceModel::mock(svc)),
            Mode::Off => Err(self.off.clone().unwrap_or_else(|| self.not_found())),
            Mode::Real => {
                let mut list = self.read_models(svc)?;
                let i = self.active(svc).and_then(|k| list.iter().position(|m| m.key == k)).unwrap_or(0);
                Ok(list.swap_remove(i))
            }
        }
    }

    fn agent(timeout: Duration) -> ureq::Agent {
        ureq::Agent::config_builder().proxy(None).timeout_global(Some(timeout)).http_status_as_error(false).max_redirects(0).build().into()
    }

    fn request_before<B>(request: ureq::RequestBuilder<B>, until: Option<Instant>) -> Option<ureq::RequestBuilder<B>> {
        let Some(until) = until else { return Some(request) };
        let left = until.saturating_duration_since(Instant::now());
        (!left.is_zero()).then(|| request.config().timeout_global(Some(left)).build())
    }

    /// 端口上在跑的模型：`/health` 不是 200 → None；`/v1/models` 的第一个是清单里这一类的哪一项就用哪一项
    /// （读不到时当作 `list` 的第一项），不在清单里的报错
    fn serves(&self, svc: Svc, list: &[ServiceModel]) -> Option<Result<ServiceModel, String>> {
        self.serves_until(svc, list, Instant::now() + Duration::from_secs(2))
    }

    fn serves_until(&self, svc: Svc, list: &[ServiceModel], until: Instant) -> Option<Result<ServiceModel, String>> {
        let url = self.url(svc);
        let a = Self::agent(Duration::from_secs(2));
        let ok = Self::request_before(a.get(format!("{url}/health")), Some(until))?.call().map(|r| r.status().as_u16() == 200).unwrap_or(false);
        if !ok {
            return None;
        }
        let alias = Self::request_before(a.get(format!("{url}/v1/models")), Some(until))?.call().ok().and_then(|mut r| r.body_mut().read_to_string().ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["data"][0]["id"].as_str().map(str::to_string));
        if Instant::now() >= until {
            return None;
        }
        let found = match &alias {
            Some(a) => list.iter().find(|m| &m.key == a),
            None => list.first(),
        };
        Some(match found {
            Some(m) => {
                self.set_active(svc, Some(m.key.clone()));
                Ok(m.clone())
            }
            None => Err(format!("{}（127.0.0.1:{}）现在运行的是 {}，清单里没有它。", svc.label(), self.ports[svc.idx()], alias.unwrap_or_default())),
        })
    }

    fn script(&self, args: &[&str]) -> Result<ScriptOut, String> {
        let out = Command::new("/bin/sh").arg(self.llmctl()).args(args).current_dir(&self.root).env("PATH", SCRIPT_PATH).stdin(Stdio::null()).output().map_err(|_| "没能运行本机模型的控制脚本 llmctl.sh。".to_string())?;
        let mut text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let err = String::from_utf8_lossy(&out.stderr);
        if !err.trim().is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(err.trim());
        }
        Ok(ScriptOut { code: out.status.code().unwrap_or(-1), text })
    }

    /// 端口上在跑的是不是 Pith 起的 `key`，是就交回进程号
    fn running_pid(&self, svc: Svc, key: &str) -> Option<u32> {
        self.script(&["status", svc.arg()]).ok().and_then(|out| owned_pid(&out.text, key))
    }

    /// 让这个服务能回答：已经起好的直接用（清单里哪一项都行），没起就起清单的第一项（最多等 45 秒）。返回用的模型
    pub fn ensure(&self, svc: Svc) -> Result<ServiceModel, String> {
        self.check_current()?;
        if self.mode != Mode::Real {
            return self.model(svc);
        }
        let list = self.read_models(svc)?;
        if let Some(r) = self.serves(svc, &list) {
            return r;
        }
        let mut started = self.starting[svc.idx()].lock().map_err(|_| "内部错误".to_string())?;
        self.check_current()?;
        if let Some(r) = self.serves(svc, &list) {
            return r;
        }
        let first = &list[0];
        let out = self.script(&["start", &first.key, "--by", OWNER])?;
        if out.code != 0 {
            let head: String = out.text.chars().take(300).collect();
            return Err(format!("{}没能启动：{head}", svc.label()));
        }
        *started = Some(Owned { key: first.key.clone(), pid: self.running_pid(svc, &first.key) });
        let deadline = Instant::now() + READY_TIMEOUT;
        while Instant::now() < deadline {
            self.check_current()?;
            if let Some(r) = self.serves(svc, &list) {
                // 起完时还没查到进程号的，就绪后再查一次
                if let Some(owned) = started.as_mut().filter(|o| o.pid.is_none()) {
                    owned.pid = self.running_pid(svc, &owned.key);
                }
                return r;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        Err(format!("{}（127.0.0.1:{}）没有在 45 秒内就绪。", svc.label(), self.ports[svc.idx()]))
    }

    /// 换 Studio 时先停下旧句柄，再等正在启动的服务释放启动锁。
    fn retire(&self, next: &LocalModels) {
        self.retired.store(true, Ordering::SeqCst);
        if self.mode != Mode::Real {
            return;
        }
        // Finder 整个挪走了 LLM 文件夹时，用它的新路径关停。
        let script = if !self.llmctl().is_file() && self.root_id.is_some() && self.root_id == next.root_id { next } else { self };
        for svc in Svc::ALL {
            let mut started = self.starting[svc.idx()].lock().unwrap_or_else(|e| e.into_inner());
            let Some(owned) = started.as_ref() else { continue };
            // 只停这次起的那个进程：中途退了、端口上换成别人（柚儿园）起的，或查不到进程号，都不停
            if owned.pid.is_none() || script.running_pid(svc, &owned.key) != owned.pid {
                *started = None;
                continue;
            }
            match script.script(&["stop", svc.arg()]) {
                Ok(out) if out.code == 0 => *started = None,
                Ok(out) => eprintln!("{}没能停止：{}", svc.label(), out.text),
                Err(e) => eprintln!("{}没能停止：{e}", svc.label()),
            }
        }
    }

    /// 只认已经就绪的服务，不等启动。
    pub(crate) fn running_model(&self, svc: Svc) -> Option<ServiceModel> {
        match self.mode() {
            Mode::Real => self.serves(svc, &self.read_models(svc).ok()?)?.ok(),
            Mode::Mock => Some(ServiceModel::mock(svc)),
            Mode::Off => None,
        }
    }

    /// 同上，两次探测共用截止时间，最多等 2 秒。
    pub(crate) fn ready_until(&self, svc: Svc, until: Instant) -> Option<ServiceModel> {
        let now = Instant::now();
        if now >= until {
            return None;
        }
        match self.mode() {
            Mode::Real => self.serves_until(svc, &self.read_models(svc).ok()?, until.min(now + Duration::from_secs(2)))?.ok(),
            Mode::Mock => Some(ServiceModel::mock(svc)),
            Mode::Off => None,
        }
    }

    pub fn status(&self) -> LocalStatus {
        // 先看端口上在跑哪一项，再按它报模型
        let (er, rr) = (self.running_model(Svc::Embedding).is_some(), self.running_model(Svc::Rerank).is_some());
        let (e, r) = (self.model(Svc::Embedding), self.model(Svc::Rerank));
        let issue = match self.mode() {
            Mode::Off => Some(format!("{}语义检索用不了，按词检索照常。", self.off.clone().unwrap_or_else(|| self.not_found()))),
            _ => e.as_ref().err().or(r.as_ref().err()).cloned(),
        };
        LocalStatus { mode: self.mode(), dir: self.root.display().to_string(), embedding_running: er, rerank_running: rr, embedding: e.ok(), rerank: r.ok(), issue }
    }
}

/// 启动时在后台把两个服务都起好（已经起好的不动）；不是 `Real` 什么都不做。交回各自的线程（测试等它们）
pub fn warm(models: &Arc<LocalModels>) -> Vec<JoinHandle<()>> {
    if models.mode() != Mode::Real {
        return Vec::new();
    }
    Svc::ALL
        .into_iter()
        .map(|svc| {
            let m = models.clone();
            std::thread::spawn(move || {
                if let Err(e) = m.ensure(svc) {
                    eprintln!("{e}");
                }
            })
        })
        .collect()
}

/// 换位置时沿用显式指定的 LLM 目录；否则先停旧服务，再让新句柄起服务。
pub(crate) fn switch(state: &crate::AppState, next: LocalModels) -> Vec<JoinHandle<()>> {
    let old = state.local();
    if old.root == next.root && old.mode == next.mode && old.root_id == next.root_id {
        return Vec::new();
    }
    old.retire(&next);
    let next = Arc::new(next);
    *state.local.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
    warm(&next)
}

/// 补向量时，LLM 原本不存在的可再次探测，和其他调用者共用同一个句柄。
pub(crate) fn for_vectors(state: &crate::AppState) -> Arc<LocalModels> {
    let _switch = state.studio_switch.lock().unwrap_or_else(|e| e.into_inner());
    let mut local = state.local.lock().unwrap_or_else(|e| e.into_inner());
    if local.mode == Mode::Off {
        *local = Arc::new(LocalModels::detect(local.root.clone()));
    }
    local.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::server::{FakeServer, Resp};
    use std::path::Path;

    /// 和正式清单同样的写法（第 3 版）
    const MANIFEST: &str = r#"{"version":3,"python":"runtimes/venv/bin/python",
        "embedding":[{"key":"emb-a","id":"org/Emb-A","name":"Emb A","title":"Emb A","quant":"BF16","path":"models/embedding/emb-a","dimension":1024,"context":8192,"query":"Instruct: {task}\nQuery:{text}","task":"Given a web search query, retrieve relevant passages"},
                     {"key":"emb-b","id":"org/Emb-B","name":"B","title":"B","quant":"BF16","path":"models/embedding/emb-b","dimension":768,"context":512,"query":"{text}","task":"t"}],
        "rerank":[{"key":"rr-a","id":"org/RR-A","name":"RR A","title":"RR A","quant":"BF16","path":"models/rerank/rr-a","context":12288,"documentTokens":2048,"queryTokens":2048,"blockSize":125,"candidates":25}]}"#;

    #[test]
    fn manifest_gives_the_first_model_of_a_kind() {
        let e = first_model(MANIFEST, Svc::Embedding).unwrap();
        assert_eq!((e.key.as_str(), e.id.as_str(), e.name.as_str(), e.context, e.dimension), ("emb-a", "org/Emb-A", "Emb A", 8192, Some(1024)));
        assert_eq!(e.question("找段落", "分工"), "Instruct: 找段落\nQuery:分工");
        assert_eq!(e.question("", "分工"), "Instruct: Given a web search query, retrieve relevant passages\nQuery:分工", "没给任务用清单里的");
        assert_eq!(e.vec_tag(), "emb-a/1024");
        let r = first_model(MANIFEST, Svc::Rerank).unwrap();
        assert_eq!((r.key.as_str(), r.dimension, r.question("x", "分工").as_str(), r.vec_tag().as_str()), ("rr-a", None, "分工", "rr-a"));
        assert_eq!((r.candidates, r.document_tokens, r.query_tokens), (Some(25), Some(2048), Some(2048)));
        let all = models(MANIFEST, Svc::Embedding).unwrap();
        assert_eq!(all.iter().map(|m| m.vec_tag()).collect::<Vec<_>>(), ["emb-a/1024", "emb-b/768"], "每一类的全部项都读进来");
        assert_eq!(all[1].question("t2", "分工"), "分工");
    }

    #[test]
    fn broken_manifests_are_refused() {
        assert!(first_model("{", Svc::Embedding).is_err());
        let v2 = r#"{"version":2,"embedding":[{"key":"a","name":"A","context":8192,"query":"{text}"}],"rerank":[{"key":"r","name":"R","context":8192}]}"#;
        assert!(first_model(v2, Svc::Embedding).unwrap_err().contains("第 3 版"));
        assert!(first_model(r#"{"version":3,"embedding":[]}"#, Svc::Embedding).unwrap_err().contains("没有向量模型"));
        let emb = |extra: &str| format!(r#"{{"version":3,"embedding":[{{"id":"o/a","name":"A","context":8192,{extra}}}]}}"#);
        assert!(first_model(&emb(r#""key":"a","dimension":1024,"query":"{text}","task":"t""#), Svc::Embedding).is_ok());
        assert!(first_model(&emb(r#""key":"a b; rm","dimension":1024,"query":"{text}","task":"t""#), Svc::Embedding).is_err());
        assert!(first_model(&emb(r#""key":"-a","dimension":1024,"query":"{text}","task":"t""#), Svc::Embedding).is_err());
        assert!(first_model(&emb(r#""key":"a","query":"{text}","task":"t""#), Svc::Embedding).is_err(), "没有维数");
        assert!(first_model(&emb(r#""key":"a","dimension":1024,"query":"Query:","task":"t""#), Svc::Embedding).is_err(), "模板里没有 {{text}}");
        assert!(first_model(&emb(r#""key":"a","dimension":1024,"query":"{text}","task":"""#), Svc::Embedding).is_err(), "任务说明空");
        assert!(first_model(r#"{"version":3,"rerank":[{"key":"rerank","id":"o/r","name":"R","context":8192}]}"#, Svc::Rerank).is_err());
        let two = |second: &str| format!(r#"{{"version":3,"rerank":[{{"key":"r","id":"o/r","name":"R","context":8192}},{second}]}}"#);
        assert!(first_model(&two(r#"{"key":"r","id":"o/r2","name":"R2","context":8192}"#), Svc::Rerank).is_err(), "key 重了");
        assert!(first_model(&two(r#"{"key":"r2","name":"R2","context":8192}"#), Svc::Rerank).is_err(), "后面的项写错了也不认");
    }

    #[test]
    fn mock_and_off_never_run_anything() {
        let mock = LocalModels::new(Mode::Mock, PathBuf::from("/nonexistent"));
        assert_eq!(mock.ensure(Svc::Embedding).unwrap().key, "mock-embedding");
        assert!(mock.status().embedding_running && mock.status().issue.is_none());
        let off = LocalModels::new(Mode::Off, PathBuf::from("/nonexistent"));
        assert!(off.ensure(Svc::Rerank).is_err());
        let st = off.status();
        assert!(!st.embedding_running && st.issue.unwrap().contains("没有找到本机模型"));
        assert!(warm(&Arc::new(mock)).is_empty() && warm(&Arc::new(off)).is_empty());
    }

    /// 假的 `llmctl.sh`：每次调用记进 `calls.log`；`start <key> --by <谁>` 留下 `up-<key>`，
    /// 并在 `run-<类>` 记下 key、进程号（这次 sh 的 `$$`）和谁起的；`status <类>` 照真脚本的格式报；`stop <类>` 删掉记录
    const FAKE_CTL: &str = r#"echo "$*" >> calls.log
case "$2" in emb-*|embedding) kind=embedding ;; *) kind=rerank ;; esac
case "$1" in
    start) : > "up-$2"; echo "$2 $$ $4" > "run-$kind" ;;
    status) if [ -f "run-$kind" ]; then read key pid by < "run-$kind"; printf 'Running: %s (PID %s)\nBy: %s\n' "$key" "$pid" "$by"; else echo "No managed $kind model is running."; fi ;;
    stop) rm -f "run-$kind" ;;
esac
"#;

    /// 临时目录里的假 `LLM/`（`FAKE_CTL`）
    fn fake_llm(name: &str, manifest: Option<&str>) -> crate::db::tests::TempDir {
        let dir = crate::db::tests::temp_dir(name);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::create_dir_all(dir.join("config")).unwrap();
        std::fs::write(dir.join("scripts/llmctl.sh"), FAKE_CTL).unwrap();
        if let Some(m) = manifest {
            std::fs::write(dir.join("config/models.json"), m).unwrap();
        }
        dir
    }

    /// 启停的调用（`status` 只是核对，另看 `all_calls`）
    fn calls(root: &Path) -> Vec<String> {
        all_calls(root).into_iter().filter(|c| !c.starts_with("status ")).collect()
    }

    fn all_calls(root: &Path) -> Vec<String> {
        std::fs::read_to_string(root.join("calls.log")).unwrap_or_default().lines().map(str::to_string).collect()
    }

    /// 假的服务：`up-<key>` 在就 200（`/health` 和 `/v1/models` 同一份回答，后者的第一个模型是 key），不在就 503
    fn fake_service(root: &Path, key: &str) -> (FakeServer, u16) {
        let (up, body) = (root.join(format!("up-{key}")), format!(r#"{{"data":[{{"id":"{key}"}}]}}"#));
        let s = FakeServer::start(move |_| if up.exists() { Resp::json(200, &body) } else { Resp::json(503, "{}") });
        let port = s.base.rsplit(':').next().unwrap().parse().unwrap();
        (s, port)
    }

    #[test]
    fn 请求截止已到就不发送() {
        let agent = LocalModels::agent(Duration::from_secs(2));
        let request = agent.get("http://127.0.0.1:8081/health");
        assert!(LocalModels::request_before(request, Some(Instant::now())).is_none());
    }

    #[test]
    fn 就绪探测的两个请求共用截止时间() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = fake_llm("local-ready-deadline", Some(MANIFEST));
        let calls = Arc::new(AtomicUsize::new(0));
        let server = FakeServer::start({
            let calls = calls.clone();
            move |_| {
                calls.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(200));
                Resp::json(200, r#"{"data":[{"id":"emb-a"}]}"#)
            }
        });
        let port = server.base.rsplit(':').next().unwrap().parse().unwrap();
        let local = LocalModels::resolve("real", dir.to_path_buf()).with_ports([port, port]);
        let until = Instant::now() + Duration::from_millis(320);
        assert!(local.ready_until(Svc::Embedding, until).is_none());
        assert_eq!(calls.load(Ordering::Relaxed), 2, "第二条探测也开工了，但来不及完成");
    }

    #[test]
    fn 向量超长重试只用剩余时间() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        let server = FakeServer::start({
            let calls = calls.clone();
            move |_| {
                let n = calls.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(200));
                if n == 0 { Resp::json(400, r#"{"error":"too large"}"#) }
                else { Resp::json(200, r#"{"data":[{"embedding":[1]}]}"#) }
            }
        });
        let port = server.base.rsplit(':').next().unwrap().parse().unwrap();
        let local = LocalModels::new(Mode::Real, PathBuf::new()).with_ports([port, port]);
        let mut model = ServiceModel::mock(Svc::Embedding);
        model.dimension = Some(1);
        let until = Instant::now() + Duration::from_millis(320);
        assert!(embed::embed_within(&local, &model, &["文字".into()], None, Some(until)).is_err());
        assert_eq!(calls.load(Ordering::Relaxed), 2, "发了超长后的重试");
        assert!(embed::embed_within(&local, &model, &["文字".into()], None, Some(until)).is_err());
        assert_eq!(calls.load(Ordering::Relaxed), 2, "到点不再发请求");
    }

    #[test]
    fn 重排每一批用剩余时间且超时放弃部分分数() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        let server = FakeServer::start({
            let calls = calls.clone();
            move |_| {
                calls.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(200));
                Resp::json(200, r#"{"results":[{"index":0,"relevance_score":0.5}]}"#)
            }
        });
        let port = server.base.rsplit(':').next().unwrap().parse().unwrap();
        let local = LocalModels::new(Mode::Real, PathBuf::new()).with_ports([port, port]);
        let mut model = ServiceModel::mock(Svc::Rerank);
        model.candidates = Some(1);
        let until = Instant::now() + Duration::from_millis(320);
        assert!(rerank::scores_within(&local, &model, "问题", &["甲".into(), "乙".into(), "丙".into()], Some(until)).is_err());
        assert_eq!(calls.load(Ordering::Relaxed), 2, "到点没有发第三批");
    }

    #[test]
    fn the_folder_and_manifest_decide_the_mode() {
        let ok = fake_llm("local-mode-ok", Some(MANIFEST));
        let m = LocalModels::resolve("real", ok.to_path_buf());
        assert_eq!(m.mode(), Mode::Real);
        assert_eq!((m.model(Svc::Embedding).unwrap().key, m.model(Svc::Rerank).unwrap().key), ("emb-a".to_string(), "rr-a".to_string()));
        assert_eq!(m.url(Svc::Embedding), "http://127.0.0.1:8081");
        assert_eq!(m.url(Svc::Rerank), "http://127.0.0.1:8082");
        for (name, manifest) in [("local-mode-v2", Some(r#"{"version":2,"embedding":[{"key":"a","name":"A","context":8192}],"rerank":[{"key":"r","name":"R","context":8192}]}"#)), ("local-mode-broken", Some("{")), ("local-mode-none", None)] {
            let dir = fake_llm(name, manifest);
            let m = LocalModels::resolve("real", dir.to_path_buf());
            assert_eq!(m.mode(), Mode::Off, "{name}");
            assert!(m.model(Svc::Embedding).is_err() && m.status().issue.is_some(), "{name}");
        }
        let empty = crate::db::tests::temp_dir("local-mode-empty");
        let m = LocalModels::resolve("real", empty.to_path_buf());
        assert_eq!(m.mode(), Mode::Off);
        assert!(m.status().issue.unwrap().contains("没有找到本机模型"));
        assert!(calls(&ok).is_empty(), "看模式不运行脚本");
    }

    #[test]
    fn a_service_not_running_is_started_once() {
        let dir = fake_llm("local-start-once", Some(MANIFEST));
        let (_e, ep) = fake_service(&dir, "emb-a");
        let (_r, rp) = fake_service(&dir, "rr-a");
        let m = LocalModels::resolve("real", dir.to_path_buf()).with_ports([ep, rp]);
        assert_eq!(m.ensure(Svc::Embedding).unwrap().key, "emb-a");
        assert_eq!(calls(&dir), ["start emb-a --by pith"]);
        assert_eq!(m.ensure(Svc::Embedding).unwrap().key, "emb-a");
        assert_eq!(calls(&dir), ["start emb-a --by pith"], "起好了不再起");
        let st = m.status();
        assert!(st.embedding_running && !st.rerank_running);
    }

    #[test]
    fn startup_starts_only_what_is_missing_and_quitting_stops_nothing() {
        let dir = fake_llm("local-warm", Some(MANIFEST));
        // 重排已经起好了（柚儿园起的、上次留下的）
        std::fs::write(dir.join("up-rr-a"), "").unwrap();
        let (_e, ep) = fake_service(&dir, "emb-a");
        let (_r, rp) = fake_service(&dir, "rr-a");
        let m = Arc::new(LocalModels::resolve("real", dir.to_path_buf()).with_ports([ep, rp]));
        for t in warm(&m) {
            t.join().unwrap();
        }
        assert_eq!(calls(&dir), ["start emb-a --by pith"]);
        let st = m.status();
        assert!(st.embedding_running && st.rerank_running);
        // 再开一次 Pith：两个都在跑，什么都不起
        let again = Arc::new(LocalModels::resolve("real", dir.to_path_buf()).with_ports([ep, rp]));
        for t in warm(&again) {
            t.join().unwrap();
        }
        drop((m, again));
        assert_eq!(calls(&dir), ["start emb-a --by pith"], "已起的不再起；退出、闲置都不调 stop");
    }

    #[test]
    fn switching_moved_llm_retires_incomplete_starts_for_both_services() {
        let dir = crate::db::tests::temp_dir("local-switch-moved");
        let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
        let old = fake_llm("local-switch-incomplete", Some(MANIFEST));
        let current = Arc::new(LocalModels::resolve("real", old.to_path_buf()).with_ports([0, 0]));
        *state.local.lock().unwrap() = current.clone();
        let first = warm(&current);
        let until = Instant::now() + Duration::from_secs(5);
        // 两类都起了、也核对过进程号
        while all_calls(&old).len() < 4 {
            assert!(Instant::now() < until, "没有调用两个启动脚本");
            std::thread::sleep(Duration::from_millis(20));
        }
        let moved = dir.join("LLM");
        std::fs::rename(&*old, &moved).unwrap();
        let second = switch(&state, LocalModels::resolve("real", moved.clone()).with_ports([0, 0]));
        for t in first { t.join().unwrap(); }
        let until = Instant::now() + Duration::from_secs(5);
        while calls(&moved).len() < 6 {
            assert!(Instant::now() < until, "没有在新位置再次调用两个启动脚本");
            std::thread::sleep(Duration::from_millis(20));
        }
        switch(&state, LocalModels::resolve("real", dir.join("missing")));
        for t in second { t.join().unwrap(); }
        let calls = calls(&moved);
        assert!(calls[..2].contains(&"start emb-a --by pith".into()));
        assert!(calls[..2].contains(&"start rr-a --by pith".into()));
        assert_eq!(&calls[2..4], ["stop embedding", "stop rerank"]);
        assert!(calls[4..6].contains(&"start emb-a --by pith".into()));
        assert!(calls[4..6].contains(&"start rr-a --by pith".into()));
        assert_eq!(&calls[6..], ["stop embedding", "stop rerank"]);
        assert!(current.ensure(Svc::Embedding).is_err());
        assert_eq!(state.local().mode(), Mode::Off);
    }

    #[test]
    fn switching_local_models_stops_owned_services_before_warming_new_root() {
        let data = crate::db::tests::temp_dir("local-switch");
        let state = crate::AppState::init(crate::paths::DataPaths::new(data.join("data")));
        let old = fake_llm("local-switch-old", Some(MANIFEST));
        let next = fake_llm("local-switch-next", Some(&MANIFEST.replace("emb-a", "emb-next")));
        for dir in [&old, &next] {
            std::fs::write(dir.join("scripts/llmctl.sh"), format!(r#"{FAKE_CTL}
case "$1 $2" in
    "stop embedding") rm -f up-emb-a up-emb-next ;;
    "stop rerank") rm -f up-rr-a ;;
esac
"#)).unwrap();
        }
        let (old_root, next_root) = (old.to_path_buf(), next.to_path_buf());
        let embedding = FakeServer::start(move |_| {
            if old_root.join("up-emb-a").exists() {
                Resp::json(200, r#"{"data":[{"id":"emb-a"}]}"#)
            } else if next_root.join("up-emb-next").exists() {
                Resp::json(200, r#"{"data":[{"id":"emb-next"}]}"#)
            } else {
                Resp::json(503, "{}")
            }
        });
        let ep = embedding.base.rsplit(':').next().unwrap().parse().unwrap();
        // 柚儿园已起的重排直接使用。
        std::fs::write(old.join("up-rr-a"), "").unwrap();
        let (_r, rp) = fake_service(&old, "rr-a");
        let current = Arc::new(LocalModels::resolve("real", old.to_path_buf()).with_ports([ep, rp]));
        *state.local.lock().unwrap() = current.clone();
        for t in warm(&current) { t.join().unwrap(); }
        assert_eq!(calls(&old), ["start emb-a --by pith"]);
        let same = LocalModels::resolve("real", old.to_path_buf()).with_ports([ep, rp]);
        assert!(switch(&state, same).is_empty());
        assert!(Arc::ptr_eq(&current, &state.local()));
        for t in switch(&state, LocalModels::resolve("real", next.to_path_buf()).with_ports([ep, rp])) { t.join().unwrap(); }
        assert_eq!(calls(&old), ["start emb-a --by pith", "stop embedding"]);
        assert_eq!(calls(&next), ["start emb-next --by pith"]);
        assert!(old.join("up-rr-a").exists());
        assert_eq!(state.local().model(Svc::Embedding).unwrap().key, "emb-next");
        assert!(state.local().status().embedding_running);
        assert!(current.ensure(Svc::Embedding).is_err());
        let missing = data.join("empty/LLM");
        assert!(switch(&state, LocalModels::resolve("real", missing.clone())).is_empty());
        assert_eq!(calls(&next), ["start emb-next --by pith", "stop embedding"]);
        assert_eq!(state.local().mode(), Mode::Off);
        assert_eq!(state.local().status().dir, missing.display().to_string());
    }

    #[test]
    fn status_lines_name_the_process_pith_started() {
        assert_eq!(owned_pid("Running: emb-a (PID 42)\nBy: pith\nAPI: http://127.0.0.1:8081/v1", "emb-a"), Some(42));
        assert_eq!(owned_pid("Running: emb-a (PID 42)\nBy: pomelo", "emb-a"), None, "柚儿园起的");
        assert_eq!(owned_pid("Running: emb-b (PID 42)\nBy: pith", "emb-a"), None, "不是起的那一项");
        assert_eq!(owned_pid("No managed embedding model is running (stale PID record).", "emb-a"), None);
        assert_eq!(owned_pid("", "emb-a"), None);
    }

    #[test]
    fn switching_leaves_a_service_another_app_restarted() {
        let data = crate::db::tests::temp_dir("local-switch-foreign");
        let state = crate::AppState::init(crate::paths::DataPaths::new(data.join("data")));
        let old = fake_llm("local-switch-foreign-old", Some(MANIFEST));
        let next = fake_llm("local-switch-foreign-next", Some(MANIFEST));
        let (_e, ep) = fake_service(&old, "emb-a");
        let (_r, rp) = fake_service(&old, "rr-a");
        let current = Arc::new(LocalModels::resolve("real", old.to_path_buf()).with_ports([ep, rp]));
        *state.local.lock().unwrap() = current.clone();
        for t in warm(&current) { t.join().unwrap(); }
        assert_eq!(calls(&old).len(), 2);
        // Pith 起的向量中途退了，同一端口由柚儿园重新起了一个（进程号、By 都换了）
        std::fs::write(old.join("run-embedding"), "emb-a 999999 pomelo\n").unwrap();
        // 重排还是 Pith 这次起的那个
        let next_models = LocalModels::resolve("real", next.to_path_buf()).with_ports([0, 0]);
        let warming = switch(&state, next_models);
        assert_eq!(calls(&old)[2..], ["stop rerank"], "只停 Pith 这次起的");
        assert!(all_calls(&old).contains(&"status embedding".into()) && all_calls(&old).contains(&"status rerank".into()));
        assert!(old.join("run-embedding").exists(), "柚儿园的不动");
        // 进程号对不上（同一个 key、By: pith，但不是这次起的那个进程）也不停
        switch(&state, LocalModels::resolve("real", data.join("missing")));
        for t in warming { t.join().unwrap(); }
        let fresh = fake_llm("local-switch-foreign-pid", Some(MANIFEST));
        let (_e2, ep2) = fake_service(&fresh, "emb-a");
        let (_r2, rp2) = fake_service(&fresh, "rr-a");
        let mine = Arc::new(LocalModels::resolve("real", fresh.to_path_buf()).with_ports([ep2, rp2]));
        *state.local.lock().unwrap() = mine.clone();
        for t in warm(&mine) { t.join().unwrap(); }
        std::fs::write(fresh.join("run-embedding"), "emb-a 999999 pith\n").unwrap();
        switch(&state, LocalModels::resolve("real", data.join("missing-2")));
        assert_eq!(calls(&fresh)[2..], ["stop rerank"]);
    }

    #[test]
    fn another_manifest_model_on_the_port_is_used() {
        let dir = fake_llm("local-second-model", Some(MANIFEST));
        // 柚儿园在设置里选了第二项，已经起好
        std::fs::write(dir.join("up-emb-b"), "").unwrap();
        let (_e, ep) = fake_service(&dir, "emb-b");
        let m = LocalModels::resolve("real", dir.to_path_buf()).with_ports([ep, 9]);
        assert_eq!(m.model(Svc::Embedding).unwrap().key, "emb-a", "没看过端口时是第一项");
        let got = m.ensure(Svc::Embedding).unwrap();
        assert_eq!((got.key.as_str(), got.vec_tag().as_str(), got.question("t", "分工").as_str()), ("emb-b", "emb-b/768", "分工"), "维数、模板都取第二项的");
        assert_eq!(m.model(Svc::Embedding).unwrap().key, "emb-b");
        assert!(m.status().embedding_running);
        assert!(calls(&dir).is_empty(), "不调脚本");
    }

    #[test]
    fn a_model_not_in_the_manifest_is_reported_not_restarted() {
        let dir = fake_llm("local-other-model", Some(MANIFEST));
        std::fs::write(dir.join("up-zzz"), "").unwrap();
        let (_e, ep) = fake_service(&dir, "zzz");
        let m = LocalModels::resolve("real", dir.to_path_buf()).with_ports([ep, 9]);
        assert!(m.ensure(Svc::Embedding).unwrap_err().contains("zzz"));
        assert!(!m.status().embedding_running);
        assert_eq!(m.model(Svc::Embedding).unwrap().key, "emb-a");
        assert!(calls(&dir).is_empty());
    }
}

/// 本机模型的状态（设置 › 检索）
#[tauri::command(async)]
pub fn local_status(state: tauri::State<crate::AppState>) -> LocalStatus {
    state.local().status()
}

/// 启动时：在后台把两个服务起好，不挡启动
pub fn manage(app: &crate::App) {
    use tauri::Manager;
    if let Some(state) = app.try_state::<crate::AppState>() {
        warm(&state.local());
    }
}
