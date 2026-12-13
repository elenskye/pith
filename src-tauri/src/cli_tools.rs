//! 命令行工具（3.0.0，`docs/brief-3.x.md` 第一节 `Studio/CLI/`）：站主用的 gcloud、Codex CLI 统一放在 Studio 里。
//!
//! - 布局：`CLI/gcloud/google-cloud-sdk/…`（官方包解开的样子）、`CLI/codex/`（`npm install --prefix`）、
//!   `CLI/bin/` 里指向两者的相对软链接（Studio 整个挪走照样指得对）；加进命令路径的只有 `CLI/bin`。
//! - 版本、登录状态只看文件：不运行工具（规则 4：Pith 不启动 Coding CLI）、不读凭据内容。登录信息留在原处。
//! - 联网下载、跑 npm、跑 `gcloud components update` 只在站主点按钮时发生，后台线程里做，进度经 `cli-changed` 给界面；
//!   先装进临时文件夹，成了再换进 `CLI/<工具>/`，失败不留半截。执行器（`Runner`）可替换，测试里全是假的。
//! - 命令路径：正式版在 `~/.zshenv` 里维护一段带头尾标记的块；调试构建、测试、换了数据目录的一律不碰家目录。

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::studio::Studio;

/// 设置：加进命令路径（"0" 是关；没设是开）
pub const PATH_KEY: &str = "cli.path";
/// 进度、装完、失败都发这个，带整份 `CliStatus`
pub const EVENT: &str = "cli-changed";
/// `~/.zshenv` 里那段的头尾
pub const BEGIN: &str = "# >>> Pith CLI >>>";
pub const END: &str = "# <<< Pith CLI <<<";
/// gcloud 官方的 macOS arm64 包（不带版本号的就是最新版；解开是 `google-cloud-sdk/`）
pub const GCLOUD_URL: &str = "https://dl.google.com/dl/cloudsdk/channels/rapid/downloads/google-cloud-cli-darwin-arm.tar.gz";
/// Codex CLI 的 npm 包
pub const CODEX_PACKAGE: &str = "@openai/codex";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Gcloud,
    Codex,
}

impl Tool {
    pub const ALL: [Tool; 2] = [Tool::Gcloud, Tool::Codex];

    fn id(self) -> &'static str {
        match self {
            Tool::Gcloud => "gcloud",
            Tool::Codex => "codex",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Tool::Gcloud => "gcloud",
            Tool::Codex => "Codex",
        }
    }
    /// `CLI/<工具>/`
    fn dir(self, cli: &Path) -> PathBuf {
        cli.join(self.id())
    }
    /// 从 `CLI/` 起的可执行文件
    fn exe_rel(self) -> &'static str {
        match self {
            Tool::Gcloud => "gcloud/google-cloud-sdk/bin/gcloud",
            Tool::Codex => "codex/node_modules/.bin/codex",
        }
    }
    fn exe(self, cli: &Path) -> PathBuf {
        cli.join(self.exe_rel())
    }
    /// 版本：gcloud 读 `VERSION`，Codex 读包的 `package.json`（不运行工具）
    fn version(self, cli: &Path) -> Option<String> {
        let v = match self {
            Tool::Gcloud => std::fs::read_to_string(cli.join("gcloud/google-cloud-sdk/VERSION")).ok()?.trim().to_string(),
            Tool::Codex => {
                let text = std::fs::read_to_string(cli.join("codex/node_modules/@openai/codex/package.json")).ok()?;
                serde_json::from_str::<serde_json::Value>(&text).ok()?["version"].as_str()?.trim().to_string()
            }
        };
        (!v.is_empty() && v.len() <= 40).then_some(v)
    }
    /// 登录了没有：只看这个文件在不在
    fn login_file(self, home: &Path) -> PathBuf {
        match self {
            Tool::Gcloud => home.join(".config/gcloud/application_default_credentials.json"),
            Tool::Codex => home.join(".codex/auth.json"),
        }
    }
}

// ---------------- 状态 ----------------

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolView {
    pub id: Tool,
    pub name: &'static str,
    pub installed: bool,
    pub version: Option<String>,
    /// `CLI/<工具>/`
    pub dir: String,
    pub login: bool,
    pub running: bool,
    /// 下载的进度 0–1；算不出（跑命令时）是 null
    pub progress: Option<f32>,
    /// 上一回没成的原因（下一回开始时清掉）
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliStatus {
    pub tools: Vec<ToolView>,
    /// 加进命令路径
    pub path: bool,
    /// `CLI/bin`
    pub bin: String,
}

#[derive(Clone, Debug, Default)]
struct Job {
    running: bool,
    progress: Option<f32>,
    error: Option<String>,
}

/// 进行中的安装、更新：同一个工具同时只跑一个
#[derive(Default)]
pub struct Jobs(Mutex<HashMap<Tool, Job>>);

impl Jobs {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Tool, Job>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn begin(&self, t: Tool) -> Result<(), String> {
        let mut m = self.lock();
        let j = m.entry(t).or_default();
        if j.running {
            return Err(format!("{} 正在装。", t.name()));
        }
        *j = Job { running: true, progress: None, error: None };
        Ok(())
    }
    fn progress(&self, t: Tool, p: Option<f32>) {
        self.lock().entry(t).or_default().progress = p;
    }
    fn finish(&self, t: Tool, r: Result<(), String>) {
        self.lock().insert(t, Job { running: false, progress: None, error: r.err() });
    }
    fn get(&self, t: Tool) -> Job {
        self.lock().get(&t).cloned().unwrap_or_default()
    }
}

pub fn status(cli: &Path, home: &Path, jobs: &Jobs, path: bool) -> CliStatus {
    let tools = Tool::ALL
        .iter()
        .map(|&t| {
            let j = jobs.get(t);
            let installed = t.exe(cli).is_file();
            ToolView {
                id: t,
                name: t.name(),
                installed,
                version: installed.then(|| t.version(cli)).flatten(),
                dir: t.dir(cli).display().to_string(),
                login: t.login_file(home).is_file(),
                running: j.running,
                progress: j.progress,
                error: j.error,
            }
        })
        .collect();
    CliStatus { tools, path, bin: cli.join("bin").display().to_string() }
}

// ---------------- 执行器 ----------------

/// 联网、解包、跑命令都经它；测试里换成假的（不联网、不真装）
pub trait Runner: Send + Sync {
    /// 下载到 `to`；`progress(已下, 总共)`
    fn download(&self, url: &str, to: &Path, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String>;
    /// 解开 .tar.gz 到 `into`（已存在的空文件夹）
    fn untar(&self, archive: &Path, into: &Path) -> Result<(), String>;
    /// 跑一个命令；`path_first` 放在 PATH 最前面。没成交回原因
    fn run(&self, program: &Path, args: &[OsString], path_first: Option<&Path>) -> Result<(), String>;
    /// 站主终端里的 npm（绝对路径）
    fn find_npm(&self) -> Option<PathBuf>;
}

/// 真的执行器：只在站主点了「安装」「更新」时用
pub struct RealRunner;

/// 跑命令最多等这么久（npm、gcloud 的更新都是联网的）
const RUN_LIMIT: Duration = Duration::from_secs(30 * 60);

fn login_path() -> String {
    crate::gateway::vertex::shell_path().map(str::to_string).unwrap_or_else(|| "/usr/bin:/bin:/usr/sbin:/sbin".into())
}

/// 命令的输出里最后一行有字的（当失败原因），最长 200 个字
fn last_line(text: &str) -> Option<String> {
    let l = text.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    Some(l.chars().take(200).collect())
}

/// 下载用的连接：TLS 一定要指 native-tls（Pith 只编进了它；ureq 默认的 rustls 没编进来，碰到 https 会 panic，
/// 3.0.0 正式版装 gcloud 时后台线程就这样死掉，进度停在 0）
fn download_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_recv_body(Some(Duration::from_secs(60)))
        .user_agent(crate::metadata::net::APP_UA)
        .tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build()
        .into()
}

impl Runner for RealRunner {
    fn download(&self, url: &str, to: &Path, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String> {
        use std::io::{Read, Write};
        let mut resp = download_agent().get(url).call().map_err(|e| format!("下载没成：{e}"))?;
        let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
        let mut reader = resp.body_mut().with_config().limit(1 << 30).reader();
        let mut file = std::fs::File::create(to).map_err(|e| format!("写不了下载的文件：{e}"))?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut got = 0u64;
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("下载断了：{e}"))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| format!("写不了下载的文件：{e}"))?;
            got += n as u64;
            progress(got, total);
        }
        file.flush().map_err(|e| format!("写不了下载的文件：{e}"))?;
        if total.is_some_and(|t| t != got) {
            return Err("下载不完整。".into());
        }
        Ok(())
    }

    fn untar(&self, archive: &Path, into: &Path) -> Result<(), String> {
        let out = std::process::Command::new("/usr/bin/tar").arg("-xzf").arg(archive).arg("-C").arg(into).stdin(std::process::Stdio::null()).output().map_err(|e| format!("解不开：{e}"))?;
        if out.status.success() { Ok(()) } else { Err(format!("解不开：{}", last_line(&String::from_utf8_lossy(&out.stderr)).unwrap_or_default())) }
    }

    fn run(&self, program: &Path, args: &[OsString], path_first: Option<&Path>) -> Result<(), String> {
        let name = program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut path = login_path();
        if let Some(d) = path_first {
            path = format!("{}:{path}", d.display());
        }
        // 输出写进临时文件（管道读不及会卡住），没成时取最后一行
        let log = std::env::temp_dir().join(format!("pith-cli-{}-{name}.log", std::process::id()));
        let file = std::fs::File::create(&log).map_err(|e| format!("跑不了 {name}：{e}"))?;
        let err_file = file.try_clone().map_err(|e| format!("跑不了 {name}：{e}"))?;
        let mut child = std::process::Command::new(program)
            .args(args)
            .env("PATH", path)
            .stdin(std::process::Stdio::null())
            .stdout(file)
            .stderr(err_file)
            .spawn()
            .map_err(|e| format!("跑不了 {name}：{e}"))?;
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if started.elapsed() > RUN_LIMIT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = std::fs::remove_file(&log);
                    return Err(format!("{name} 太久没跑完。"));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(200)),
                Err(e) => return Err(format!("{name} 出错：{e}")),
            }
        };
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        if status.success() { Ok(()) } else { Err(format!("{name} 没成：{}", last_line(&text).unwrap_or_else(|| status.to_string()))) }
    }

    fn find_npm(&self) -> Option<PathBuf> {
        // 站主的 npm 多半是 nvm 装的，只在终端的 PATH 里（App 的 PATH 里没有）
        let mut dirs: Vec<PathBuf> = crate::gateway::vertex::shell_path().map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        dirs.into_iter().map(|d| d.join("npm")).find(|p| p.is_file())
    }
}

// ---------------- 安装、更新 ----------------

/// 先装在这里，成了再换进 `CLI/<工具>/`（和目标在同一个盘上，换进去是一次改名）
fn staging(cli: &Path, t: Tool) -> PathBuf {
    cli.join(format!(".pith-{}-new", t.id()))
}

fn remove_any(p: &Path) {
    if p.symlink_metadata().is_ok() {
        let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
    }
}

/// 装好的 `staged` 换进 `dest`：旧的先挪开，换不进去就挪回来
fn swap_in(staged: &Path, dest: &Path) -> Result<(), String> {
    let old = dest.with_file_name(format!(".pith-{}-old", dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    remove_any(&old);
    let had = dest.symlink_metadata().is_ok();
    if had {
        std::fs::rename(dest, &old).map_err(|e| format!("挪不开旧的：{e}"))?;
    }
    if let Err(e) = std::fs::rename(staged, dest) {
        if had {
            let _ = std::fs::rename(&old, dest);
        }
        return Err(format!("换不进去：{e}"));
    }
    remove_any(&old);
    Ok(())
}

/// 装（没装时）或更新（装了时）一个工具，装好重建 `CLI/bin/`。`progress`：下载的进度，跑命令时是 None
pub fn install(t: Tool, cli: &Path, runner: &dyn Runner, progress: &dyn Fn(Option<f32>)) -> Result<(), String> {
    std::fs::create_dir_all(cli).map_err(|e| format!("建不了 {}：{e}", cli.display()))?;
    let tmp = staging(cli, t);
    remove_any(&tmp);
    let r = match t {
        Tool::Gcloud if t.exe(cli).is_file() => {
            progress(None);
            runner.run(&t.exe(cli), &["components".into(), "update".into(), "--quiet".into()], None)
        }
        Tool::Gcloud => fresh_gcloud(cli, &tmp, runner, progress),
        Tool::Codex => codex(cli, &tmp, runner, progress),
    };
    remove_any(&tmp);
    r?;
    link(cli);
    Ok(())
}

fn fresh_gcloud(cli: &Path, tmp: &Path, runner: &dyn Runner, progress: &dyn Fn(Option<f32>)) -> Result<(), String> {
    let unpacked = tmp.join("gcloud");
    std::fs::create_dir_all(&unpacked).map_err(|e| format!("建不了临时文件夹：{e}"))?;
    let archive = tmp.join("google-cloud-cli.tar.gz");
    progress(Some(0.0));
    let mut last = -1i32;
    runner.download(GCLOUD_URL, &archive, &mut |got, total| {
        if let Some(t) = total.filter(|&t| t > 0) {
            let pct = (got.saturating_mul(100) / t).min(100) as i32;
            if pct != last {
                last = pct;
                progress(Some(pct as f32 / 100.0));
            }
        }
    })?;
    progress(None);
    runner.untar(&archive, &unpacked)?;
    if !unpacked.join("google-cloud-sdk/bin/gcloud").is_file() {
        return Err("包里没有 gcloud。".into());
    }
    swap_in(&unpacked, &Tool::Gcloud.dir(cli))
}

fn codex(cli: &Path, tmp: &Path, runner: &dyn Runner, progress: &dyn Fn(Option<f32>)) -> Result<(), String> {
    progress(None);
    let npm = runner.find_npm().ok_or("没找到 npm")?;
    std::fs::create_dir_all(tmp).map_err(|e| format!("建不了临时文件夹：{e}"))?;
    // npm 要找 node：npm 所在的那个 bin 放在 PATH 最前面
    let args: Vec<OsString> = vec!["install".into(), "--prefix".into(), tmp.as_os_str().to_owned(), format!("{CODEX_PACKAGE}@latest").into(), "--no-fund".into(), "--no-audit".into()];
    runner.run(&npm, &args, npm.parent())?;
    if !tmp.join("node_modules/.bin/codex").is_file() {
        return Err("npm 装完没有 codex。".into());
    }
    swap_in(tmp, &Tool::Codex.dir(cli))
}

/// `CLI/bin/` 里的软链接照现在装了什么重建：装了的指过去（相对路径），没装的拿掉。只动软链接，站主自己放的文件不动
pub fn link(cli: &Path) {
    let bin = cli.join("bin");
    if let Err(e) = std::fs::create_dir_all(&bin) {
        eprintln!("建不了 {}：{e}", bin.display());
        return;
    }
    for t in Tool::ALL {
        let at = bin.join(t.id());
        let target = PathBuf::from("..").join(t.exe_rel());
        let is_link = at.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink());
        if t.exe(cli).is_file() {
            if is_link && std::fs::read_link(&at).is_ok_and(|p| p == target) {
                continue;
            }
            if is_link {
                let _ = std::fs::remove_file(&at);
            } else if at.symlink_metadata().is_ok() {
                continue;
            }
            #[cfg(unix)]
            if let Err(e) = std::os::unix::fs::symlink(&target, &at) {
                eprintln!("建不了 {}：{e}", at.display());
            }
        } else if is_link {
            let _ = std::fs::remove_file(&at);
        }
    }
}

// ---------------- 命令路径（~/.zshenv） ----------------

/// 双引号里的字面量
fn quoted(p: &Path) -> String {
    let mut s = String::from("\"");
    for c in p.to_string_lossy().chars() {
        if matches!(c, '"' | '\\' | '$' | '`') {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('"');
    s
}

/// 那一段：`bin` 不在 PATH 里才放到最前面（子 shell 再读一遍 .zshenv 不会重复）
pub fn block(bin: &Path) -> String {
    let q = quoted(bin);
    format!("{BEGIN}\ncase \":$PATH:\" in\n  *:{q}:*) ;;\n  *) export PATH={q}:\"$PATH\" ;;\nesac\n{END}\n")
}

/// 去掉所有带头尾的段（没有尾的头不算），`block` 有就放在第一段原来的位置，没有段时接在最后。别的字一个不动
pub fn with_block(text: &str, block: Option<&str>) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = String::with_capacity(text.len() + 200);
    let mut at: Option<usize> = None;
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim_end() == BEGIN
            && let Some(k) = lines[i + 1..].iter().position(|l| l.trim_end() == END)
        {
            at.get_or_insert(out.len());
            i += k + 2;
            continue;
        }
        out.push_str(lines[i]);
        i += 1;
    }
    if let Some(b) = block {
        match at {
            Some(p) => out.insert_str(p, b),
            None => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(b);
            }
        }
    }
    out
}

/// `home/.zshenv` 里加上（`bin` 有）或拿掉（None）那一段；没变不写。交回写了没有
pub fn sync_zshenv(home: &Path, bin: Option<&Path>) -> Result<bool, String> {
    let file = home.join(".zshenv");
    let old = match std::fs::read_to_string(&file) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("读不了 ~/.zshenv：{e}")),
    };
    if old.is_none() && bin.is_none() {
        return Ok(false);
    }
    let new = with_block(old.as_deref().unwrap_or(""), bin.map(block).as_deref());
    if old.as_deref() == Some(new.as_str()) {
        return Ok(false);
    }
    std::fs::write(&file, new).map_err(|e| format!("写不了 ~/.zshenv：{e}"))?;
    Ok(true)
}

/// 正式版才动家目录（`home` 是站主的家目录；测试传临时的）
fn sync_for(data: &Path, home: &Path, studio: &Studio, on: bool) -> Result<bool, String> {
    if !crate::studio::official(data) {
        return Ok(false);
    }
    let bin = studio.cli().join("bin");
    sync_zshenv(home, on.then_some(bin.as_path()))
}

pub fn path_on(c: &Connection) -> bool {
    crate::metadata::setting(c, PATH_KEY).ok().flatten().as_deref() != Some("0")
}

/// 现在的 `CLI/bin`（`gateway::vertex::find_gcloud` 先找这里）
static BIN: RwLock<Option<PathBuf>> = RwLock::new(None);

pub fn bin_dir() -> Option<PathBuf> {
    BIN.read().ok()?.clone()
}

/// 启动时、换了 Studio 的位置以后：记下 `CLI/bin`、补软链接、正式版照开关改 `~/.zshenv`。尽力而为
pub fn on_studio(c: &Connection, data: &Path, studio: &Studio) {
    let cli = studio.cli();
    if let Ok(mut b) = BIN.write() {
        *b = Some(cli.join("bin"));
    }
    if cli.is_dir() {
        link(&cli);
    }
    if let Err(e) = sync_for(data, &crate::project::home(), studio, path_on(c)) {
        eprintln!("{e}");
    }
}

// ---------------- 命令 ----------------

pub struct CliState {
    jobs: Jobs,
    runner: Arc<dyn Runner>,
}

impl Default for CliState {
    fn default() -> Self {
        CliState { jobs: Jobs::default(), runner: Arc::new(RealRunner) }
    }
}

pub fn manage(app: &crate::App) {
    use tauri::Manager;
    app.manage(CliState::default());
}

fn current(state: &crate::AppState, cli: &CliState) -> Result<CliStatus, String> {
    let on = state.with_db(|c| Ok(path_on(c)))?;
    Ok(status(&state.studio().cli(), &crate::project::home(), &cli.jobs, on))
}

#[tauri::command]
pub fn cli_status(state: tauri::State<crate::AppState>, cli: tauri::State<CliState>) -> Result<CliStatus, String> {
    current(&state, &cli)
}

/// 装（没装时）或更新（装了时）：后台做，进度、结果经 `cli-changed`
#[tauri::command]
pub fn cli_install(app: crate::AppHandle, state: tauri::State<crate::AppState>, cli: tauri::State<CliState>, tool: Tool) -> Result<CliStatus, String> {
    cli.jobs.begin(tool)?;
    let dir = state.studio().cli();
    let runner = cli.runner.clone();
    std::thread::spawn(move || {
        use tauri::{Emitter, Manager};
        let tell = |app: &crate::AppHandle| {
            let (st, cs) = (app.state::<crate::AppState>(), app.state::<CliState>());
            if let Ok(s) = current(&st, &cs) {
                let _ = app.emit(EVENT, s);
            }
        };
        // 后台线程里出了 panic 也要收尾，不然这个工具一直显示「在装」
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            install(tool, &dir, runner.as_ref(), &|p| {
                app.state::<CliState>().jobs.progress(tool, p);
                tell(&app);
            })
        }))
        .unwrap_or_else(|_| Err("装的时候出错了。".into()));
        app.state::<CliState>().jobs.finish(tool, r);
        tell(&app);
    });
    current(&state, &cli)
}

#[tauri::command]
pub fn cli_path_set(state: tauri::State<crate::AppState>, cli: tauri::State<CliState>, on: bool) -> Result<CliStatus, String> {
    let studio = state.studio();
    state.with_db(|c| crate::metadata::put_setting(c, PATH_KEY, Some(if on { "1" } else { "0" })))?;
    sync_for(&state.paths.root, &crate::project::home(), &studio, on)?;
    current(&state, &cli)
}

/// 在 Finder 里显示这个工具的文件夹（没装时是 `CLI/`）
#[tauri::command]
pub fn cli_reveal(app: crate::AppHandle, state: tauri::State<crate::AppState>, tool: Tool) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let cli = state.studio().cli();
    let dir = tool.dir(&cli);
    let r = if dir.is_dir() {
        app.opener().reveal_item_in_dir(&dir)
    } else {
        std::fs::create_dir_all(&cli).map_err(|e| format!("建不了 {}：{e}", cli.display()))?;
        app.opener().open_path(cli.display().to_string(), None::<&str>)
    };
    r.map_err(|e| format!("无法打开访达：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// 假的执行器：下载写个小文件，解包造出 `google-cloud-sdk/`，npm 造出 `node_modules/`；记下跑过什么。不联网、不真装
    #[derive(Default)]
    struct Fake {
        calls: Mutex<Vec<String>>,
        fail_download: bool,
        empty_tar: bool,
        fail_npm: bool,
        no_npm: bool,
        version: &'static str,
        downloads: AtomicUsize,
    }

    impl Fake {
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Runner for Fake {
        fn download(&self, url: &str, to: &Path, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String> {
            self.calls.lock().unwrap().push(format!("download {url}"));
            self.downloads.fetch_add(1, Ordering::SeqCst);
            for got in [25, 50, 75, 100] {
                progress(got, Some(100));
            }
            if self.fail_download {
                return Err("下载断了：假的".into());
            }
            std::fs::write(to, b"tgz").map_err(|e| e.to_string())
        }
        fn untar(&self, archive: &Path, into: &Path) -> Result<(), String> {
            assert!(archive.is_file());
            self.calls.lock().unwrap().push("untar".into());
            if self.empty_tar {
                return Ok(());
            }
            let sdk = into.join("google-cloud-sdk");
            std::fs::create_dir_all(sdk.join("bin")).unwrap();
            std::fs::write(sdk.join("bin/gcloud"), b"#!/bin/sh\n").unwrap();
            std::fs::write(sdk.join("VERSION"), format!("{}\n", self.version)).unwrap();
            Ok(())
        }
        fn run(&self, program: &Path, args: &[OsString], path_first: Option<&Path>) -> Result<(), String> {
            let line = format!("{} {}", program.file_name().unwrap().to_string_lossy(), args.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" "));
            self.calls.lock().unwrap().push(format!("{line} | {}", path_first.map(|p| p.display().to_string()).unwrap_or_default()));
            if program.ends_with("npm") {
                if self.fail_npm {
                    return Err("npm 没成：ERR! network".into());
                }
                let prefix = PathBuf::from(&args[2]);
                let pkg = prefix.join("node_modules/@openai/codex");
                std::fs::create_dir_all(pkg.join("bin")).unwrap();
                std::fs::write(pkg.join("bin/codex.js"), b"#!/usr/bin/env node\n").unwrap();
                std::fs::write(pkg.join("package.json"), format!(r#"{{"name":"@openai/codex","version":"{}"}}"#, self.version)).unwrap();
                std::fs::create_dir_all(prefix.join("node_modules/.bin")).unwrap();
                std::os::unix::fs::symlink("../@openai/codex/bin/codex.js", prefix.join("node_modules/.bin/codex")).unwrap();
            }
            Ok(())
        }
        fn find_npm(&self) -> Option<PathBuf> {
            (!self.no_npm).then(|| PathBuf::from("/fake/node/bin/npm"))
        }
    }

    fn leftovers(cli: &Path) -> Vec<String> {
        std::fs::read_dir(cli).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(".pith-")).collect()
    }

    #[test]
    fn gcloud_installs_from_the_official_package_then_updates_itself() {
        let dir = temp_dir("cli-gcloud");
        let cli = dir.join("Studio/CLI");
        let home = dir.join("home");
        let fake = Fake { version: "551.0.0", ..Default::default() };
        let seen = Mutex::new(Vec::new());
        install(Tool::Gcloud, &cli, &fake, &|p| seen.lock().unwrap().push(p)).unwrap();
        assert_eq!(fake.calls(), vec![format!("download {GCLOUD_URL}"), "untar".into()]);
        let seen = seen.into_inner().unwrap();
        assert!(seen.contains(&Some(0.5)) && seen.contains(&Some(1.0)) && seen.last() == Some(&None), "{seen:?}");
        let s = status(&cli, &home, &Jobs::default(), true);
        let g = &s.tools[0];
        assert!(g.installed && !g.login);
        assert_eq!(g.version.as_deref(), Some("551.0.0"));
        assert_eq!(std::fs::read_link(cli.join("bin/gcloud")).unwrap(), PathBuf::from("../gcloud/google-cloud-sdk/bin/gcloud"));
        assert!(cli.join("bin/gcloud").is_file(), "软链接指得到");
        assert!(leftovers(&cli).is_empty());
        // 装了以后：跑它自己的更新，不再下载
        let again = Fake::default();
        install(Tool::Gcloud, &cli, &again, &|_| {}).unwrap();
        assert_eq!(again.calls(), vec!["gcloud components update --quiet | ".to_string()]);
        assert_eq!(again.downloads.load(Ordering::SeqCst), 0);
        // 登录只看文件在不在
        std::fs::create_dir_all(home.join(".config/gcloud")).unwrap();
        std::fs::write(home.join(".config/gcloud/application_default_credentials.json"), b"{}").unwrap();
        assert!(status(&cli, &home, &Jobs::default(), true).tools[0].login);
    }

    #[test]
    fn a_failed_install_leaves_nothing_half_done() {
        let dir = temp_dir("cli-fail");
        let cli = dir.join("CLI");
        for fake in [Fake { fail_download: true, ..Default::default() }, Fake { empty_tar: true, ..Default::default() }] {
            assert!(install(Tool::Gcloud, &cli, &fake, &|_| {}).is_err());
            assert!(!cli.join("gcloud").exists() && leftovers(&cli).is_empty());
            assert!(cli.join("bin/gcloud").symlink_metadata().is_err());
        }
        assert_eq!(install(Tool::Codex, &cli, &Fake { no_npm: true, ..Default::default() }, &|_| {}).unwrap_err(), "没找到 npm");
        // 已装的 Codex 更新失败：旧的原样留着
        install(Tool::Codex, &cli, &Fake { version: "0.90.0", ..Default::default() }, &|_| {}).unwrap();
        let e = install(Tool::Codex, &cli, &Fake { fail_npm: true, ..Default::default() }, &|_| {}).unwrap_err();
        assert!(e.contains("network"), "{e}");
        assert_eq!(Tool::Codex.version(&cli).as_deref(), Some("0.90.0"));
        assert!(leftovers(&cli).is_empty());
    }

    #[test]
    fn codex_installs_with_npm_into_its_own_folder() {
        let dir = temp_dir("cli-codex");
        let cli = dir.join("CLI");
        let fake = Fake { version: "0.98.0", ..Default::default() };
        install(Tool::Codex, &cli, &fake, &|_| {}).unwrap();
        let calls = fake.calls();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].starts_with("npm install --prefix ") && calls[0].contains("@openai/codex@latest --no-fund --no-audit | /fake/node/bin"), "{calls:?}");
        assert_eq!(Tool::Codex.version(&cli).as_deref(), Some("0.98.0"));
        assert!(cli.join("bin/codex").is_file());
        assert_eq!(std::fs::read_link(cli.join("bin/codex")).unwrap(), PathBuf::from("../codex/node_modules/.bin/codex"));
        // 更新：装新的进临时文件夹再换进去
        install(Tool::Codex, &cli, &Fake { version: "0.99.1", ..Default::default() }, &|_| {}).unwrap();
        assert_eq!(Tool::Codex.version(&cli).as_deref(), Some("0.99.1"));
        assert!(leftovers(&cli).is_empty());
        let home = dir.join("home");
        assert!(!status(&cli, &home, &Jobs::default(), true).tools[1].login);
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(home.join(".codex/auth.json"), b"{}").unwrap();
        assert!(status(&cli, &home, &Jobs::default(), true).tools[1].login);
    }

    #[test]
    fn links_follow_what_is_installed_and_leave_other_files_alone() {
        let dir = temp_dir("cli-links");
        let cli = dir.join("CLI");
        std::fs::create_dir_all(cli.join("bin")).unwrap();
        std::os::unix::fs::symlink("../gcloud/google-cloud-sdk/bin/gcloud", cli.join("bin/gcloud")).unwrap();
        std::fs::write(cli.join("bin/codex"), b"mine").unwrap();
        std::fs::write(cli.join("bin/other"), b"x").unwrap();
        link(&cli);
        assert!(cli.join("bin/gcloud").symlink_metadata().is_err(), "没装的软链接拿掉");
        assert_eq!(std::fs::read(cli.join("bin/codex")).unwrap(), b"mine");
        assert_eq!(std::fs::read(cli.join("bin/other")).unwrap(), b"x");
        // Studio 整个挪走：相对的软链接照样指得到
        install(Tool::Gcloud, &cli, &Fake::default(), &|_| {}).unwrap();
        let moved = dir.join("moved/CLI");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::rename(&cli, &moved).unwrap();
        assert!(moved.join("bin/gcloud").is_file());
    }

    #[test]
    fn downloads_use_the_tls_that_is_compiled_in() {
        // 默认的 rustls 没编进来：用它连 https 会 panic（3.0.0 装 gcloud 卡在 0 的原因）
        assert_eq!(download_agent().config().tls_config().provider(), ureq::tls::TlsProvider::NativeTls);
    }

    #[test]
    fn one_job_per_tool_at_a_time() {
        let jobs = Jobs::default();
        jobs.begin(Tool::Codex).unwrap();
        assert!(jobs.begin(Tool::Codex).is_err());
        jobs.begin(Tool::Gcloud).unwrap();
        jobs.progress(Tool::Gcloud, Some(0.3));
        let dir = temp_dir("cli-jobs");
        let s = status(&dir.join("CLI"), &dir, &jobs, false);
        assert!(s.tools.iter().all(|t| t.running && !t.installed && t.version.is_none()));
        assert_eq!(s.tools[0].progress, Some(0.3));
        jobs.finish(Tool::Codex, Err("没找到 npm".into()));
        let s = status(&dir.join("CLI"), &dir, &jobs, false);
        assert!(!s.tools[1].running && s.tools[1].error.as_deref() == Some("没找到 npm"));
        // 再开始一回：原因清掉
        jobs.begin(Tool::Codex).unwrap();
        assert!(jobs.get(Tool::Codex).error.is_none());
    }

    #[test]
    fn zshenv_block_is_idempotent_and_leaves_the_rest_alone() {
        let dir = temp_dir("cli-zshenv");
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let file = home.join(".zshenv");
        let bin = dir.join("My Studio/CLI/bin");
        // 文件原来不存在：新建；关掉时不存在就不建
        assert!(!sync_zshenv(&home, None).unwrap() && !file.exists());
        assert!(sync_zshenv(&home, Some(&bin)).unwrap());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), block(&bin));
        assert!(sync_zshenv(&home, None).unwrap());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
        // 已有内容：开两次只有一段，别的一个字不动；关掉以后原样
        let mine = "# 站主的\nexport FOO=1\n\nalias ll='ls -l'\n";
        std::fs::write(&file, mine).unwrap();
        assert!(sync_zshenv(&home, Some(&bin)).unwrap());
        assert!(!sync_zshenv(&home, Some(&bin)).unwrap(), "没变不写");
        let on = std::fs::read_to_string(&file).unwrap();
        assert_eq!(on.matches(BEGIN).count(), 1);
        assert!(on.starts_with(mine) && on.contains("export PATH=\""));
        // Studio 换了位置：块里的路径跟着变，还是一段、还在原处
        let after = format!("{on}export BAR=2\n");
        std::fs::write(&file, &after).unwrap();
        let moved = dir.join("Elsewhere/CLI/bin");
        assert!(sync_zshenv(&home, Some(&moved)).unwrap());
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text, format!("{mine}{}export BAR=2\n", block(&moved)));
        assert!(!text.contains(&bin.display().to_string()));
        assert!(sync_zshenv(&home, None).unwrap());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{mine}export BAR=2\n"));
        // 没有尾的头不算段，不删
        let broken = format!("{BEGIN}\nexport X=1\n");
        assert_eq!(with_block(&broken, None), broken);
        // 路径里的引号、$ 转义
        assert!(block(Path::new("/a \"b\"/$c")).contains(r#""/a \"b\"/\$c""#));
    }

    #[test]
    fn debug_builds_and_tests_never_write_the_home_zshenv() {
        let dir = temp_dir("cli-official");
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let studio = Studio::new(dir.join("Studio"));
        // 调试构建、测试不是正式版（就算数据目录写成 ~/Pith 也不是）
        for data in [dir.join("data"), crate::project::home().join("Pith")] {
            assert!(!sync_for(&data, &home, &studio, true).unwrap());
        }
        assert!(!home.join(".zshenv").exists());
    }

    #[test]
    fn the_switch_defaults_to_on() {
        let c = crate::db::tests::memory_db();
        assert!(path_on(&c));
        crate::metadata::put_setting(&c, PATH_KEY, Some("0")).unwrap();
        assert!(!path_on(&c));
        crate::metadata::put_setting(&c, PATH_KEY, Some("1")).unwrap();
        assert!(path_on(&c));
    }
}
