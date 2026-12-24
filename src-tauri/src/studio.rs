//! Studio：站主的文件都在这里（3.0.0，`docs/decisions/data.md`）。数据目录只放库、派生数据和缓存。
//!
//! - 位置：设置 `studio.home`（绝对路径）。没设时正式版（发布构建、数据目录是 `~/Pith`）是 `~/Documents/Studio`，
//!   别的（调试构建、测试、换了数据目录的打包版）是 `<数据目录>/Studio`。
//! - **非正式版任何时候都不解析到 `~/Documents/Studio`**：设置里写着它（或它里面）也当没设。
//! - 库里记的路径一律相对 Studio（`rel`、`abs`），整个文件夹挪走再指过去以后照常。
//! - 骨架：启动时、换位置时只建没有的文件夹，Studio 里别的东西一律不动。
//! - 所有模块只从这里取 Studio 下的位置，不自己拼。

use rusqlite::Connection;
use std::path::{Component, Path, PathBuf};

/// 设置里的 Studio 位置
pub const HOME_KEY: &str = "studio.home";
/// 不再读的旧设置：项目的默认位置（3.0.0 起固定是 `<Studio>/Projects`）、删掉的 Vertex AI 接口
const RETIRED: [&str; 3] = ["project.home", "model.vertex.project", "model.vertex.location"];

/// 骨架：启动时、换位置时确保在
pub const SKELETON: [&str; 18] =
    ["Library", "Sources", "Notes", "Reports", "Decks", "Maps", "WonderLab", "Chats", "Chats/Claude", "Chats/ChatGPT", "Chats/Gemini", "Chats/Muse", "Chats/Pith", "Skills", "Scripts", "CLI", "Projects", "LLM"];

/// 受保护目录：不能当项目文件夹，也不能当入库来源盯着
pub const SEALED: [&str; 5] = ["Library", "Sources", "LLM", "CLI", "Decks"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Studio {
    pub root: PathBuf,
    /// 已打开的数据目录；独立文件操作没有索引库。
    pub(crate) data: Option<PathBuf>,
}

impl Studio {
    pub fn new(root: PathBuf) -> Self {
        Studio { root, data: None }
    }

    /// 文献原件：`Library/<条目号>/<文件名>`（`originals`）
    pub fn library(&self) -> PathBuf {
        self.root.join("Library")
    }
    /// 非学术的原件（网页快照、本机文件）
    pub fn sources(&self) -> PathBuf {
        self.root.join("Sources")
    }
    /// 站主的笔记
    pub fn notes(&self) -> PathBuf {
        self.root.join("Notes")
    }
    /// 封住交稿目录，包括大小写别名和指进去的软链接。
    pub(crate) fn in_decks(&self, path: &Path) -> bool {
        self.in_tree("Decks", path)
    }

    pub(crate) fn in_lab(&self, path: &Path) -> bool {
        self.in_tree("WonderLab", path)
    }

    fn in_tree(&self, tree: &str, path: &Path) -> bool {
        let real = crate::project::roots::real(path);
        let root = crate::project::roots::real(&self.root);
        real.starts_with(crate::project::roots::real(&self.root.join(tree)))
            || real.strip_prefix(root).ok().and_then(|p| p.iter().next()).is_some_and(|n| n.eq_ignore_ascii_case(tree))
    }

    pub(crate) fn check_decks_write(&self, path: &Path) -> Result<(), String> {
        if self.in_decks(path) { Err("Decks 是受保护目录。".into()) } else { Ok(()) }
    }

    /// 站主的技能
    pub fn skills(&self) -> PathBuf {
        self.root.join("Skills")
    }
    /// 会复用的脚本，一个一个文件夹；内置的由 `crate::seeds` 种
    pub fn scripts(&self) -> PathBuf {
        self.root.join("Scripts")
    }
    /// 演示文稿
    pub fn decks(&self) -> PathBuf {
        self.root.join("Decks")
    }
    /// 小实验：`WonderLab/<名>/`（`crate::lab`）
    pub fn lab(&self) -> PathBuf {
        self.root.join("WonderLab")
    }
    /// 新建项目默认放这里
    pub fn projects(&self) -> PathBuf {
        self.root.join("Projects")
    }
    /// 各家的对话：`Chats/<Claude|ChatGPT|Gemini|AGY|Muse|Other|Pith>`
    pub fn chats(&self, client: &str) -> PathBuf {
        self.root.join("Chats").join(client)
    }
    /// 本机模型（向量、重排）：清单 `config/models.json`、启停脚本 `scripts/llmctl.sh`（`crate::local`）
    pub fn llm(&self) -> PathBuf {
        self.root.join("LLM")
    }
    /// 命令行工具：`CLI/<工具>/`，命令路径只加 `CLI/bin`（`crate::cli_tools`）
    pub fn cli(&self) -> PathBuf {
        self.root.join("CLI")
    }
    /// 不能当项目、不能当入库来源的那几个文件夹
    pub fn sealed(&self) -> Vec<PathBuf> {
        SEALED.iter().map(|d| self.root.join(d)).collect()
    }

    /// 库里记的相对路径 → 绝对路径。只认 `/` 分隔、每段都是普通名字的（库可能是从外面恢复来的，别让它指到 Studio 外面）
    pub fn abs(&self, rel: &str) -> Option<PathBuf> {
        // 逐段看原文（`Path::components` 会把 `.` 吃掉）：每段都是普通名字
        let ok = rel.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != ".." && !seg.contains('\\'));
        ok.then(|| self.root.join(rel))
    }

    /// Studio 里的绝对路径 → 库里记的相对路径（`/` 分隔）。不在 Studio 里的交回 None
    pub fn rel(&self, abs: &Path) -> Option<String> {
        let r = abs.strip_prefix(&self.root).ok()?;
        let parts: Vec<String> = r.components().map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        }).collect::<Option<_>>()?;
        (!parts.is_empty()).then(|| parts.join("/"))
    }

    /// 骨架里没有的文件夹建出来；已有的、别的文件和文件夹一律不动。
    /// 骨架里的文件夹逐级须是实际文件夹（不认软链接）：父级不是的，它下面的一概不建；别的照旧建，最后报第一处。
    pub fn ensure(&self) -> Result<(), String> {
        let mut first = None;
        for d in SKELETON {
            if let Err(e) = real_dirs(&self.root, d) {
                first.get_or_insert(e);
            }
        }
        first.map_or(Ok(()), Err)
    }
}

/// `path` 没有就建（只建这一层），有就须是实际文件夹（软链接、文件都不认）。交回是不是这次建的
fn real_dir(path: &Path, label: &str) -> Result<bool, String> {
    use std::io::ErrorKind;
    let bad = || format!("Studio 的 {label} 须是实际文件夹。");
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => Ok(false),
        Ok(_) => Err(bad()),
        Err(e) if e.kind() == ErrorKind::NotFound => match std::fs::create_dir(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && path.symlink_metadata().is_ok_and(|m| m.is_dir()) => Ok(false),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(bad()),
            Err(e) => Err(format!("建不了 Studio 的文件夹 {label}：{e}")),
        },
        Err(e) => Err(format!("建不了 Studio 的文件夹 {label}：{e}")),
    }
}

/// 从 `base` 往下逐级走到 `rel`（`/` 分隔）：每一级没有就建这一层，有就须是实际文件夹；交回最后一级。
/// `base` 本身不查（Studio 根可以是软链接），没有就建
pub(crate) fn real_dirs(base: &Path, rel: &str) -> Result<PathBuf, String> {
    real_dirs_noting(base, rel, &mut Vec::new())
}

/// 同 [`real_dirs`]，这次建的逐级记进 `made`（中途失败时也有，调用方好清掉）
pub(crate) fn real_dirs_noting(base: &Path, rel: &str, made: &mut Vec<PathBuf>) -> Result<PathBuf, String> {
    if !base.is_dir() {
        std::fs::create_dir_all(base).map_err(|e| format!("建不了 Studio：{e}"))?;
    }
    let mut dir = base.to_path_buf();
    let mut label = String::new();
    for part in rel.split('/').filter(|p| !p.is_empty()) {
        if matches!(part, "." | "..") {
            return Err("位置不对。".into());
        }
        if !label.is_empty() {
            label.push('/');
        }
        label.push_str(part);
        dir.push(part);
        if real_dir(&dir, &label)? {
            made.push(dir.clone());
        }
    }
    Ok(dir)
}

/// `dir` 在 `base` 里，从 `base`（含）到 `dir`（含）每一级都是实际文件夹。只查不建
pub(crate) fn real_chain(base: &Path, dir: &Path) -> bool {
    let Ok(rest) = dir.strip_prefix(base) else { return false };
    let mut at = base.to_path_buf();
    if !at.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return false;
    }
    for c in rest.components() {
        let Component::Normal(part) = c else { return false };
        at.push(part);
        if !at.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return false;
        }
    }
    true
}

/// 同一文件夹里给要保留的文件找个不重名的名字：`主干（原来的）.扩展名`、`主干（原来的）2.扩展名`……
fn kept_name(path: &Path, n: u32) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let num = if n == 1 { String::new() } else { n.to_string() };
    path.with_file_name(format!("{stem}（原来的）{num}{ext}"))
}

/// 放过的内置文件记在这里：相对 Studio 的路径 → 放进去的字节的 SHA-256
const PLACED: &str = ".pith/placed.json";

/// 3.5.1 起才记账；之前 Pith 就以只读 0444 放过的内置文件（没有记录、仍是 0444 的当 Pith 的旧版）
const LEGACY: [&str; 5] = [
    "Skills/pith-survey/SKILL.md",
    "Skills/pith-survey/事实调研.dotx",
    "Skills/pith-thesis/SKILL.md",
    "Skills/pith-thesis/毕业论文.dotx",
    "Skills/pith-ppt/templates/Pith 默认.pptx",
];

fn sha_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// 读账；没有、读不了、格式不对都当没有记录
fn read_placed(studio: &Studio) -> std::collections::BTreeMap<String, String> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(studio.root.join(PLACED)).ok()
        .and_then(|file| serde_json::from_reader(file).ok()).unwrap_or_default()
}

/// 记一笔（临时文件 + rename）。调用方持有 Studio 写锁
fn record_placed(studio: &Studio, rel: &str, sha: String) -> Result<(), String> {
    let mut placed = read_placed(studio);
    if placed.get(rel) == Some(&sha) {
        return Ok(());
    }
    placed.insert(rel.into(), sha);
    let dir = real_dirs(&studio.root, ".pith")?;
    let bytes = serde_json::to_vec_pretty(&placed).map_err(crate::common::err)?;
    let tmp = dir.join(format!(".placed-{}.tmp", crate::common::new_uid()?));
    let done = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)
        .and_then(|mut file| std::io::Write::write_all(&mut file, &bytes))
        .and_then(|()| std::fs::rename(&tmp, studio.root.join(PLACED)));
    if let Err(e) = done {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("记不了内置文件：{e}"));
    }
    Ok(())
}

/// 核对内置文件 `<Studio>/<rel>`，原子换回只读的那份，并记账。调用方持有 Studio 写锁。
/// 现有的文件内容不同时：账上记着它（或账上没有这个路径、它是 3.5.1 之前的内置路径且仍是 0444）就是 Pith 放的旧版，直接换；
/// 别的一律先在同一文件夹里另起名字留着，再放内置的。
pub(crate) fn ensure_readonly(studio: &Studio, rel: &str, bytes: &[u8]) -> std::io::Result<()> {
    use std::fs::{self, OpenOptions, Permissions};
    use std::io::{self, ErrorKind, Read, Write};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let path = studio.abs(rel).ok_or_else(|| io::Error::other("内置文件的位置不对。"))?;
    let path = path.as_path();
    let sha = sha_hex(bytes);
    // 记不上账不挡内置文件（下次内容相同时再补）
    let record = || {
        if let Err(e) = record_placed(studio, rel, sha.clone()) {
            eprintln!("{e}");
        }
        Ok(())
    };
    let mut keep = false;
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => {
            let mut file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
            let mut old = Vec::new();
            file.read_to_end(&mut old)?;
            let readonly = meta.permissions().mode() & 0o777 == 0o444;
            if old == bytes && readonly {
                return record();
            }
            if old != bytes {
                keep = !match read_placed(studio).get(rel) {
                    Some(placed) => *placed == sha_hex(&old),
                    None => readonly && LEGACY.contains(&rel),
                };
            }
        }
        Ok(_) => return Err(io::Error::other("原生模板和技能请用实际文件。")),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut kept = None;
    if keep {
        // 硬链接到新名字（重名就换下一个，不覆盖），原名随后被内置的原子换掉，用户那份一直都在。
        for n in 1..=1000 {
            let name = kept_name(path, n);
            match fs::hard_link(path, &name) {
                Ok(()) => {
                    kept = Some(name);
                    break;
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        if kept.is_none() {
            return Err(io::Error::other("留不下原来的文件。"));
        }
    }
    let id = crate::common::new_uid().map_err(io::Error::other)?;
    let temp = path.parent().unwrap().join(format!(".native-{id}.tmp"));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
    if let Err(error) = file.write_all(bytes)
        .and_then(|()| file.set_permissions(Permissions::from_mode(0o444)))
        .and_then(|()| fs::rename(&temp, path))
    {
        let _ = fs::remove_file(&temp);
        if let Some(kept) = kept {
            let _ = fs::remove_file(kept);
        }
        return Err(error);
    }
    record()
}

/// 正式的 Studio（`~/Documents/Studio`）。非正式版永远不解析到它
fn real_studio() -> PathBuf {
    crate::project::home().join("Documents").join("Studio")
}

/// `p` 是正式的 Studio 或在它里面（按路径比，也按真身比：符号链接、/private 这类）
fn touches_real(p: &Path) -> bool {
    let real = real_studio();
    if p.starts_with(&real) {
        return true;
    }
    let (rp, rr) = (crate::project::roots::real(p), crate::project::roots::real(&real));
    rp.starts_with(&rr)
}

/// 这是正式版：发布构建，数据目录是 `~/Pith`（没用 `PITH_DATA_DIR` 换到别处）
pub fn official(data: &Path) -> bool {
    !crate::paths::is_dev() && data == crate::paths::data_dir(&crate::project::home())
}

/// 没设位置时的 Studio
pub fn default_root(data: &Path) -> PathBuf {
    if official(data) {
        return real_studio();
    }
    let root = data.join("Studio");
    // 数据目录本身放在正式 Studio 里时，非正式版也不落进去。
    if touches_real(&root) { std::env::temp_dir().join("Pith Dev Studio") } else { root }
}

/// 现在的 Studio：设置里的位置，没设（或非正式版指到正式的 Studio）时用默认
pub fn resolve(c: &Connection, data: &Path) -> Studio {
    let set = crate::metadata::setting(c, HOME_KEY).ok().flatten().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).map(PathBuf::from).filter(|p| p.is_absolute());
    let root = match set {
        Some(p) if official(data) || !touches_real(&p) => p,
        _ => default_root(data),
    };
    Studio { root, data: Some(data.to_path_buf()) }
}

/// 启动时（数据库打开以后）、整库恢复以后：删掉旧设置，补骨架，把 Studio 里的项目认回来（`project::init::adopt`）。尽力而为
pub fn on_startup(c: &Connection, data: &Path) {
    for k in RETIRED {
        if let Err(e) = crate::metadata::put_setting(c, k, None) {
            eprintln!("删不掉旧设置 {k}：{e}");
        }
    }
    let s = resolve(c, data);
    if let Err(e) = s.ensure() {
        eprintln!("{e}");
    }
    adopt_projects(c, data, &s);
    crate::cli_tools::on_studio(c, data, &s);
    clear_stages(&s);
}

/// 上次写到一半崩了留下的暂存（笔记的 `.pith/.write-…`、导图的 `.import-…`、`.duplicate-…`、提交稿的 `.fork-…`）。
/// 只在写锁空着时清（不等，别人正在写就下次再说）
fn clear_stages(s: &Studio) {
    match crate::notes::WriteGuard::try_take(s) {
        Ok(Some(_guard)) => {
            crate::notes::clear_stale_writes(s, &[]);
            if let Err(e) = crate::maps::package::clear_stages(s) {
                eprintln!("导图的暂存没清掉：{e}");
            }
            if let Err(e) = crate::reports::fork::clear_stages(s) {
                eprintln!("提交稿的暂存没清掉：{e}");
            }
        }
        Ok(None) => {}
        Err(e) => eprintln!("{e}"),
    }
}

/// 启动、换位置时供应内置技能、脚本与模板。种的时候要拿 Studio 写锁，调用者不能持有主库锁。
pub fn seed_resources(c: &Connection, data: &Path) {
    let s = resolve(c, data);
    if let Err(e) = crate::chat::handbook::seed_skills(c, &s) {
        eprintln!("Studio 技能没种好：{e}");
    }
    if let Err(e) = crate::seeds::seed_scripts(c, &s) {
        eprintln!("Studio 脚本没种好：{e}");
    }
    if let Err(e) = crate::decks::templates::ensure(&s) {
        eprintln!("PPT 母版没种好：{e}");
    }
    if let Err(e) = crate::reports::templates::ensure_native(&s) {
        eprintln!("{e}");
    }
}

/// Studio 里库里没有的项目挂回来
fn adopt_projects(c: &Connection, data: &Path, s: &Studio) {
    let fence = crate::project::roots::Fence::new(&crate::project::home(), data, &s.root);
    if let Err(e) = crate::project::init::adopt(c, &fence, s, &crate::text::now_iso()) {
        eprintln!("Studio 里的项目没认回来：{e}");
    }
}

/// 换位置（空：回到默认）：只换指向、在新位置补骨架，不搬文件（站主自己在 Finder 里挪整个文件夹，再来这里指一下）
fn set_location(c: &Connection, data: &Path, raw: Option<&str>) -> Result<Studio, String> {
    let home = crate::project::home();
    let path = match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => Some(crate::project::roots::normalize(r, &home)?),
        None => None,
    };
    if let Some(p) = &path {
        if p.parent().is_none() || *p == crate::project::roots::real(&home) {
            return Err("不能把整个磁盘或家目录当 Studio。".into());
        }
        for (what, base) in crate::project::roots::off_limits(&home) {
            if p.starts_with(&base) || base.starts_with(p) {
                return Err(format!("{what}不能当 Studio，也不能和它套在一起。"));
            }
        }
        let real_data = crate::project::roots::real(data);
        if p.starts_with(&real_data) && !p.starts_with(real_data.join("Studio")) {
            return Err("Pith 的数据目录不能当 Studio。".into());
        }
        if !official(data) && touches_real(p) {
            return Err("开发版不用正式的 Studio。".into());
        }
    }
    let value = path.as_ref().map(|p| p.to_string_lossy().into_owned());
    let s = Studio { root: path.unwrap_or_else(|| default_root(data)), data: Some(data.to_path_buf()) };
    s.ensure()?;
    crate::metadata::put_setting(c, HOME_KEY, value.as_deref())?;
    adopt_projects(c, data, &s);
    // 命令路径里的 `CLI/bin` 跟着换
    crate::cli_tools::on_studio(c, data, &s);
    Ok(s)
}

/// 库里记着有文件的附件个数（测试、核对用）
#[cfg(test)]
pub fn recorded(c: &Connection) -> Result<i64, String> {
    c.query_row("SELECT COUNT(*) FROM attachments WHERE path IS NOT NULL", [], |r| r.get(0)).map_err(crate::common::err)
}

/// 设置页换位置：先换指向，再补内置文件、换本机服务，最后通知盯盘。
pub(crate) fn set_home(state: &crate::AppState, path: Option<&str>) -> Result<Studio, String> {
    let _switch = state.studio_switch.lock().map_err(|_| "Studio 暂不能换位置。")?;
    let s = {
        let _guard = crate::notes::WriteGuard::take(&state.studio())?;
        state.with_db(|c| set_location(c, &state.paths.root, path))?
    };
    // 供应内置文件会拿 Studio 写锁，须在主库锁之外。
    match crate::db::open(&state.paths.library_db) {
        Ok(conn) => seed_resources(&conn, &state.paths.root),
        Err(e) => eprintln!("Studio 内置文件没种好：{e}"),
    }
    crate::pith_tools::mcp::install_wrapper(&s);
    crate::local::switch(state, crate::local::LocalModels::detect(s.llm()));
    state.studio_watch.refresh();
    Ok(s)
}

// ---------------- 命令 ----------------

#[tauri::command(async)]
pub fn studio_home_set(state: tauri::State<crate::AppState>, path: Option<String>) -> Result<String, String> {
    set_home(&state, path.as_deref()).map(|s| s.root.display().to_string())
}

#[tauri::command]
pub fn studio_reveal(app: crate::AppHandle, state: tauri::State<crate::AppState>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let s = state.with_db(|c| Ok(resolve(c, &state.paths.root)))?;
    s.ensure()?;
    app.opener().open_path(s.root.display().to_string(), None::<&str>).map_err(|e| format!("打不开 Studio：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::{memory_db, temp_dir};

    /// 调试构建、测试解析不到正式的 Studio：没设、设成它、设成它里面、经符号链接指过去，都落回 `<数据目录>/Studio`
    #[test]
    fn debug_builds_never_resolve_to_the_real_studio() {
        let dir = temp_dir("studio-guard");
        let data = dir.join("data");
        let c = memory_db();
        assert!(!official(&data) && !official(&crate::project::home().join("Pith")), "调试构建不是正式版");
        assert_eq!(resolve(&c, &data).root, data.join("Studio"));
        let real = real_studio();
        for p in [real.clone(), real.join("Library"), real.join("x/y")] {
            crate::metadata::put_setting(&c, HOME_KEY, Some(&p.to_string_lossy())).unwrap();
            assert_eq!(resolve(&c, &data).root, data.join("Studio"), "{}", p.display());
        }
        #[cfg(unix)]
        {
            let link = dir.join("link");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            crate::metadata::put_setting(&c, HOME_KEY, Some(&link.to_string_lossy())).unwrap();
            assert_eq!(resolve(&c, &data).root, data.join("Studio"), "经符号链接指过去的也不认");
        }
        // 数据目录放在正式的 Studio 里：也不落进去
        assert!(!touches_real(&resolve(&c, &real.join("data")).root));
        // 换位置时就拒绝
        crate::metadata::put_setting(&c, HOME_KEY, None).unwrap();
        assert!(set_location(&c, &data, Some(&real.to_string_lossy())).unwrap_err().contains("开发版"));
        assert!(set_location(&c, &data, Some("~/Documents/Studio/sub")).is_err());
        assert_eq!(resolve(&c, &data).root, data.join("Studio"));
    }

    #[test]
    fn skeleton_fills_in_only_what_is_missing() {
        let dir = temp_dir("studio-skeleton");
        let s = Studio::new(dir.join("Studio"));
        std::fs::create_dir_all(s.root.join("LLM/models")).unwrap();
        std::fs::write(s.root.join("LLM/models/m.bin"), b"model").unwrap();
        std::fs::create_dir_all(s.root.join("站主自己的")).unwrap();
        std::fs::write(s.root.join("站主自己的/a.txt"), b"a").unwrap();
        s.ensure().unwrap();
        for d in SKELETON {
            assert!(s.root.join(d).is_dir(), "{d}");
        }
        assert_eq!(std::fs::read(s.root.join("LLM/models/m.bin")).unwrap(), b"model");
        assert_eq!(std::fs::read(s.root.join("站主自己的/a.txt")).unwrap(), b"a");
        s.ensure().unwrap();
    }

    #[test]
    fn skeleton_folders_must_be_real_folders() {
        let dir = temp_dir("studio-skeleton-symlink");
        let s = Studio::new(dir.join("Studio"));
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir_all(&s.root).unwrap();
        std::os::unix::fs::symlink(&elsewhere, s.library()).unwrap();
        let e = s.ensure().unwrap_err();
        assert!(e.contains("Library") && e.contains("实际文件夹"), "{e}");
        // 别的照旧建好，软链接原样留着
        assert!(s.notes().symlink_metadata().unwrap().is_dir() && s.chats("Pith").is_dir());
        assert!(s.library().symlink_metadata().unwrap().is_symlink());
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
        // 子文件夹（Chats/Claude）是软链接也不认
        std::fs::remove_file(s.library()).unwrap();
        std::fs::remove_dir(s.chats("Claude")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, s.chats("Claude")).unwrap();
        assert!(s.ensure().unwrap_err().contains("Chats/Claude"));
        std::fs::remove_file(s.chats("Claude")).unwrap();
        s.ensure().unwrap();
        // 父级（Chats）是软链接：它下面的一概不建，不跟过去
        std::fs::remove_dir_all(s.root.join("Chats")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, s.root.join("Chats")).unwrap();
        assert!(s.ensure().unwrap_err().contains("Chats"));
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
        assert!(real_dirs(&s.root, "Chats/Pith").is_err());
        assert!(!real_chain(&s.root, &s.chats("Pith")));
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
    }

    /// 记账判断内置文件是不是 Pith 放的：账坏了当没有，放完记新哈希
    #[test]
    fn builtin_files_are_recorded_and_a_broken_record_is_ignored() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("studio-placed");
        let s = Studio::new(dir.join("Studio"));
        s.ensure().unwrap();
        let rel = "Skills/pith-x/新内置.md";
        let path = s.root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::create_dir_all(s.root.join(".pith")).unwrap();
        std::fs::write(s.root.join(PLACED), "{坏了").unwrap();
        ensure_readonly(&s, rel, b"v1").unwrap();
        assert_eq!(read_placed(&s).get(rel), Some(&sha_hex(b"v1")));
        // 记过的旧版（只读）直接换，不留
        ensure_readonly(&s, rel, b"v2").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"v2");
        assert_eq!(read_placed(&s).get(rel), Some(&sha_hex(b"v2")));
        // 记过的旧版就算权限被改成可写，也认得出是 Pith 的
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        ensure_readonly(&s, rel, b"v3").unwrap();
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        // 账上没有、又不在老路径里：只读的也留一份
        std::fs::remove_file(s.root.join(PLACED)).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(&path, b"mine").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
        ensure_readonly(&s, rel, b"v3").unwrap();
        assert_eq!(std::fs::read(path.with_file_name("新内置（原来的）.md")).unwrap(), b"mine");
        assert_eq!(std::fs::read(&path).unwrap(), b"v3");
        // 内容相同、只差权限：改回只读，补上记录
        std::fs::remove_file(s.root.join(PLACED)).unwrap();
        ensure_readonly(&s, rel, b"v3").unwrap();
        assert_eq!(read_placed(&s).get(rel), Some(&sha_hex(b"v3")));
        assert!(LEGACY.iter().all(|l| s.abs(l).is_some()));
    }

    /// 老路径上只读的文件，只有账上没记过它才当 Pith 的旧版：记过又对不上的是用户换的，留一份
    #[test]
    fn a_recorded_builtin_replaced_by_the_user_is_kept_even_when_read_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("studio-placed-legacy");
        let s = Studio::new(dir.join("Studio"));
        s.ensure().unwrap();
        let rel = LEGACY[1];
        let path = s.root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let put = |bytes: &[u8]| {
            let _ = std::fs::remove_file(&path);
            std::fs::write(&path, bytes).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
        };
        put(b"old pith");
        ensure_readonly(&s, rel, b"v1").unwrap();
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1, "没有账的旧版直接换");
        put(b"mine");
        ensure_readonly(&s, rel, b"v2").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"v2");
        assert_eq!(std::fs::read(kept_name(&path, 1)).unwrap(), b"mine");
    }

    /// `.pith` 是软链接时账记不了，写锁也拿不到：内置技能、模板、母版都不放，用户的文件原样留着，链接那头什么都不写
    #[test]
    fn a_linked_record_folder_stops_seeding_and_overwrites_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("studio-placed-symlink");
        let c = memory_db();
        let data = dir.join("data");
        let s = resolve(&c, &data);
        s.ensure().unwrap();
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, s.root.join(".pith")).unwrap();
        for rel in LEGACY {
            let path = s.root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"mine").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
        }
        seed_resources(&c, &data);
        assert!(crate::reports::templates::ensure_native(&s).unwrap_err().contains(".pith"));
        assert!(crate::decks::templates::ensure(&s).unwrap_err().contains(".pith"));
        for rel in LEGACY {
            let path = s.root.join(rel);
            assert_eq!(std::fs::read(&path).unwrap(), b"mine", "{rel}");
            assert!(!kept_name(&path, 1).exists(), "{rel}");
        }
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn moving_the_studio_keeps_relative_paths_working() {
        let dir = temp_dir("studio-move");
        let data = dir.join("data");
        let c = memory_db();
        let a = resolve(&c, &data);
        a.ensure().unwrap();
        let rel = "Library/1/Smith 2020 Title.pdf";
        std::fs::create_dir_all(a.root.join("Library/1")).unwrap();
        std::fs::write(a.abs(rel).unwrap(), b"%PDF").unwrap();
        assert_eq!(a.rel(&a.abs(rel).unwrap()).as_deref(), Some(rel));
        // 站主在 Finder 里把整个文件夹挪走，再来设置里指一下
        let moved = dir.join("elsewhere").join("My Studio");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::rename(&a.root, &moved).unwrap();
        let b = set_location(&c, &data, Some(&moved.to_string_lossy())).unwrap();
        assert_eq!(b.root, crate::project::roots::real(&moved));
        assert_eq!(std::fs::read(b.abs(rel).unwrap()).unwrap(), b"%PDF");
        assert!(b.projects().is_dir() && b.chats("Pith").is_dir());
        // 回到默认
        assert_eq!(set_location(&c, &data, None).unwrap().root, data.join("Studio"));
    }

    #[test]
    fn failed_skeleton_keeps_the_current_studio() {
        let dir = temp_dir("studio-failed-skeleton");
        let data = dir.join("data");
        let c = memory_db();
        let active = dir.join("active");
        let target = set_location(&c, &data, active.to_str()).unwrap();
        let blocked = dir.join("blocked");
        for root in [&blocked, &default_root(&data)] {
            std::fs::create_dir_all(root).unwrap();
            std::fs::write(root.join("Notes"), "这个位置已有文件").unwrap();
        }
        for requested in [blocked.to_str(), None] {
            assert!(set_location(&c, &data, requested).unwrap_err().contains("Notes"));
            assert_eq!(resolve(&c, &data), target);
        }
    }

    #[test]
    fn relative_paths_stay_inside() {
        let s = Studio::new("/S".into());
        for bad in ["", "../x", "/etc/x", "Library/../../x", "Library/./x", "a\\b"] {
            assert!(s.abs(bad).is_none(), "{bad}");
        }
        assert_eq!(s.abs("Library/1/a b.pdf"), Some(PathBuf::from("/S/Library/1/a b.pdf")));
        assert_eq!(s.rel(Path::new("/S/Library/1/a.pdf")).as_deref(), Some("Library/1/a.pdf"));
        assert_eq!(s.rel(Path::new("/T/a.pdf")), None);
        assert_eq!(s.rel(Path::new("/S")), None);
    }

    #[test]
    fn the_old_project_home_setting_is_retired() {
        let dir = temp_dir("studio-retired");
        let c = memory_db();
        crate::metadata::put_setting(&c, "project.home", Some("/x")).unwrap();
        on_startup(&c, &dir.join("data"));
        assert_eq!(crate::metadata::setting(&c, "project.home").unwrap(), None);
        assert!(dir.join("data/Studio/Library").is_dir());
        assert_eq!(recorded(&c).unwrap(), 0);
    }

    #[test]
    fn the_old_vertex_settings_are_retired() {
        let dir = temp_dir("studio-retired-vertex");
        let c = memory_db();
        crate::metadata::put_setting(&c, "model.vertex.project", Some("/x")).unwrap();
        crate::metadata::put_setting(&c, "model.vertex.location", Some("us-central1")).unwrap();
        on_startup(&c, &dir.join("data"));
        assert_eq!(crate::metadata::setting(&c, "model.vertex.project").unwrap(), None);
        assert_eq!(crate::metadata::setting(&c, "model.vertex.location").unwrap(), None);
    }

    /// 启动时清上次没导完的导图暂存、写到一半的笔记暂存（放了一天以上的）；别人正拿着写锁就不清
    #[test]
    fn startup_clears_leftover_stages() {
        let dir = temp_dir("studio-startup-stages");
        let data = dir.join("data");
        let c = memory_db();
        let s = resolve(&c, &data);
        let maps = s.root.join("Maps");
        let pith = s.root.join(".pith");
        std::fs::create_dir_all(&maps).unwrap();
        std::fs::create_dir_all(&pith).unwrap();
        let uid = || crate::common::new_uid().unwrap();
        let import = maps.join(format!(".import-{}.pith-map.tmp", uid()));
        let duplicate = maps.join(format!(".duplicate-{}.pith-map.tmp", uid()));
        let write = pith.join(format!(".write-{}", uid()));
        for d in [&import, &duplicate, &write] {
            std::fs::create_dir_all(d.join("unpacked")).unwrap();
        }
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 24 * 3600);
        std::fs::File::open(&write).unwrap().set_modified(old).unwrap();
        {
            let _held = crate::notes::WriteGuard::take(&s).unwrap();
            on_startup(&c, &data);
            assert!(import.is_dir() && duplicate.is_dir() && write.is_dir(), "写锁有人拿着时不清");
        }
        // 进程里的写锁是全局的：排队等到别的测试写完，放开就试；被抢先了再来一次
        let cleared = (0..200).any(|_| {
            drop(crate::notes::WriteGuard::take(&s).unwrap());
            on_startup(&c, &data);
            !import.exists()
        });
        assert!(cleared && !duplicate.exists() && !write.exists());
    }

    #[test]
    fn ppt_seed_and_template_are_independent() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("studio-ppt-seed");
        let data = dir.join("data");
        let c = memory_db();
        on_startup(&c, &data);
        seed_resources(&c, &data);
        let studio = resolve(&c, &data);
        let pref = studio.skills().join("pith-ppt/偏好.md");
        let template = studio.skills().join("pith-ppt/templates/Pith 默认.pptx");
        assert_eq!(std::fs::read(&pref).unwrap(), include_bytes!("pith_tools/skills/pith-ppt-preferences.md"));
        assert_eq!(std::fs::read(&template).unwrap(), engine_ppt::template::builtin());
        assert_eq!(template.metadata().unwrap().permissions().mode() & 0o777, 0o444);
        let custom = template.with_file_name("自己的.potx");
        std::fs::write(&custom, b"custom").unwrap();
        std::fs::set_permissions(&template, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(&template, b"changed").unwrap();
        std::fs::write(&pref, "我的偏好").unwrap();
        seed_resources(&c, &data);
        assert_eq!(std::fs::read_to_string(&pref).unwrap(), "我的偏好");
        assert_eq!(std::fs::read(&template).unwrap(), engine_ppt::template::builtin());
        assert_eq!(template.metadata().unwrap().permissions().mode() & 0o777, 0o444);
        assert_eq!(std::fs::read(&custom).unwrap(), b"custom");
        std::fs::remove_file(&template).unwrap();
        std::fs::remove_file(&pref).unwrap();
        seed_resources(&c, &data);
        assert!(template.is_file() && !pref.exists());
        assert!(crate::project::undo::before_write(&data, &studio, &studio.decks()).is_err());
        assert!(studio.check_decks_write(&studio.root.join("decks/新稿.pptx")).is_err());
        let rel = "Skills/pith-ppt/templates/自己的.potx";
        assert_eq!(crate::decks::templates::resolve(&studio, rel).unwrap(), custom);
        let link = template.with_file_name("link.pptx");
        std::os::unix::fs::symlink(&custom, &link).unwrap();
        for raw in ["Skills/pith-ppt/templates/link.pptx", "Skills/pith-ppt/templates/../SKILL.md", "Skills/pith-ppt/templates/a/b.pptx"] {
            assert!(crate::decks::templates::resolve(&studio, raw).is_err());
        }
    }

    #[test]
    fn switching_studio_supplies_and_checks_builtin_resources() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("studio-switch-resources");
        let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
        let original = state.studio();
        let old_local = state.local();
        let next = dir.join("Other Studio");
        let custom = next.join("Skills/pith-format/SKILL.md");
        std::fs::create_dir_all(custom.parent().unwrap()).unwrap();
        std::fs::write(&custom, "站主自己的技能").unwrap();
        let studio = set_home(&state, next.to_str()).unwrap();
        assert_eq!(state.studio(), studio);
        assert_eq!(state.local().status().dir, studio.llm().display().to_string());
        assert!(old_local.model(crate::local::Svc::Embedding).is_err());
        assert_eq!(std::fs::read_to_string(&custom).unwrap(), "站主自己的技能");
        for name in ["pith-curate", "pith-scripts", "pith-format", "pith-ppt", "pith-maps", "pith-lab", "pith-forms", "pith-review", "pith-empirical", "pith-lit-review", "pith-dedup", "pith-deai", "pith-thesis", "pith-survey"] {
            assert!(studio.skills().join(name).join("SKILL.md").is_file(), "{name}");
        }
        assert!(studio.scripts().join("text-audit/text_audit.py").is_file());
        let ppt = studio.skills().join("pith-ppt/templates/Pith 默认.pptx");
        let pref = studio.skills().join("pith-ppt/偏好.md");
        assert_eq!(std::fs::read(&pref).unwrap(), include_bytes!("pith_tools/skills/pith-ppt-preferences.md"));
        assert_eq!(std::fs::read(&ppt).unwrap(), engine_ppt::template::builtin());
        for (name, folder, _) in crate::reports::templates::NATIVE {
            let template = studio.skills().join(folder).join(format!("{name}.dotx"));
            assert_eq!(std::fs::read(&template).unwrap(), pith_word::report::templates::native(name).unwrap());
            assert_eq!(template.metadata().unwrap().permissions().mode() & 0o777, 0o444);
        }
        assert!(studio.cli().join("bin/pith-mcp").is_file());
        // 换回旧位置后仍保留自己的技能与偏好，但原生模板会恢复。
        std::fs::remove_file(&custom).unwrap();
        std::fs::write(&pref, "我的偏好").unwrap();
        std::fs::remove_file(&ppt).unwrap();
        let thesis = studio.skills().join("pith-thesis/毕业论文.dotx");
        std::fs::remove_file(&thesis).unwrap();
        assert_eq!(set_home(&state, None).unwrap(), original);
        assert!(original.skills().join("pith-ppt/SKILL.md").is_file());
        set_home(&state, next.to_str()).unwrap();
        assert!(!custom.exists());
        assert_eq!(std::fs::read_to_string(&pref).unwrap(), "我的偏好");
        assert_eq!(std::fs::read(&ppt).unwrap(), engine_ppt::template::builtin());
        assert!(thesis.is_file());
        let saved = state.local();
        let blocked = dir.join("Blocked");
        std::fs::create_dir_all(&blocked).unwrap();
        std::fs::write(blocked.join("Notes"), "文件").unwrap();
        assert!(set_home(&state, blocked.to_str()).is_err());
        assert_eq!(state.studio(), studio);
        assert!(std::sync::Arc::ptr_eq(&saved, &state.local()));
    }

    #[test]
    fn startup_seeds_skills_once_per_studio() {
        let dir = temp_dir("studio-seed-skills");
        let data = dir.join("data");
        let c = memory_db();
        on_startup(&c, &data);
        seed_resources(&c, &data);
        let first = resolve(&c, &data);
        for (name, content) in [
            ("pith-curate", include_str!("pith_tools/skills/pith-curate.md")),
            ("pith-scripts", include_str!("pith_tools/skills/pith-scripts.md")),
            ("pith-format", include_str!("pith_tools/skills/pith-format.md")),
            ("pith-maps", include_str!("pith_tools/skills/pith-maps.md")),
            ("pith-lab", include_str!("pith_tools/skills/pith-lab.md")),
            ("pith-forms", include_str!("pith_tools/skills/pith-forms.md")),
            ("pith-review", include_str!("pith_tools/skills/pith-review.md")),
            ("pith-empirical", include_str!("pith_tools/skills/pith-empirical.md")),
            ("pith-lit-review", include_str!("pith_tools/skills/pith-lit-review.md")),
            ("pith-dedup", include_str!("pith_tools/skills/pith-dedup.md")),
            ("pith-deai", include_str!("pith_tools/skills/pith-deai.md")),
        ] {
            let path = first.skills().join(name).join("SKILL.md");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
            assert!(crate::studio_watch::self_write(&first, first.rel(&path).as_deref().unwrap(), Some(crate::kb::index::sig(content))));
        }
        let mut names: Vec<_> = crate::skills::user_skills(&first.skills()).into_iter().map(|skill| skill.name).collect();
        names.sort();
        assert_eq!(names, ["pith-curate", "pith-deai", "pith-dedup", "pith-empirical", "pith-format", "pith-forms", "pith-lab", "pith-lit-review", "pith-maps", "pith-ppt", "pith-review", "pith-scripts", "pith-survey", "pith-thesis"]);

        let removed = first.skills().join("pith-curate");
        std::fs::remove_dir_all(&removed).unwrap();
        on_startup(&c, &data);
        seed_resources(&c, &data);
        assert!(!removed.exists());

        let next = Studio::new(dir.join("Other Studio"));
        let custom = next.skills().join("pith-format/SKILL.md");
        std::fs::create_dir_all(custom.parent().unwrap()).unwrap();
        std::fs::write(&custom, "站主自己的技能。").unwrap();
        crate::metadata::put_setting(&c, HOME_KEY, next.root.to_str()).unwrap();
        on_startup(&c, &data);
        seed_resources(&c, &data);
        assert_eq!(std::fs::read_to_string(&custom).unwrap(), "站主自己的技能。");
        assert_eq!(
            std::fs::read_to_string(next.skills().join("pith-scripts/SKILL.md")).unwrap(),
            include_str!("pith_tools/skills/pith-scripts.md")
        );
        std::fs::remove_dir_all(custom.parent().unwrap()).unwrap();
        on_startup(&c, &data);
        seed_resources(&c, &data);
        assert!(!custom.exists());
    }
}
