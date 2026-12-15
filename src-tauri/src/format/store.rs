//! 排版规范与计划的存储、原生 `pith-format` 技能维护、旧数据一次性迁移。
//!
//! - 规范存在 `Studio/Skills/pith-format/规范/<名>.json`：经 `WriteGuard` 加锁、临时文件改名原子落盘，
//!   读回时重新 `assemble` 和校验，外面手改坏的标「损坏」不用。
//! - `Studio/Skills/pith-format/SKILL.md`：原生技能，0444 只读，被改就恢复，不跟软链接。
//! - 计划存在 `数据目录/format/plans/<编号>.json`：只给本次排版用，不进 Studio。
//! - 旧数据搬家：启动时把 `数据目录/format/<ULID>/ruleset.json` 转进 `Studio/Skills/pith-format/规范/`，
//!   搬完在旧目录留 `.migrated` 标记，下次不再搬；旧的运行记录不搬。

use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Studio;
use crate::notes::WriteGuard;

use super::extract::{self, Assembled, Certainty, DocMeta, Handling, Requirement};
use super::planner::Draft;

pub const SKILL_FOLDER: &str = "pith-format";
pub const SPECS_DIR_NAME: &str = "规范";
const LEGACY_MIGRATED_MARKER: &str = ".migrated";
const SKILL_MD: &str = include_str!("../pith_tools/skills/pith-format.md");

/// 是不是原生排版技能（`chat/handbook.rs` 和 `pith_save_skill` 据此拦截修改和删除）
pub fn is_native_skill(folder: &str) -> bool {
    folder == SKILL_FOLDER
}

/// 规范名规则（照派生模板）：不能空、不含首尾空白、不以 `.` 开头、不含 `/` `\`、不含控制字符、限 60 字
pub fn validate_spec_name(name: &str) -> Result<String, String> {
    if name.is_empty()
        || name != name.trim()
        || name.chars().count() > 60
        || name.starts_with('.')
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
    {
        return Err("规范名须为 1–60 字，不含首尾空白、斜杠和控制字符，也不能以点开头。".into());
    }
    Ok(name.to_string())
}

/// 种入并恢复 `Studio/Skills/pith-format/SKILL.md`（0444 只读，不跟软链接）
pub fn ensure_native_skill(studio: &Studio) -> Result<(), String> {
    if !studio.root.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err("Studio 请用实际文件夹。".into());
    }
    let _guard = WriteGuard::take(studio)?;
    ensure_native_skill_locked(studio).map_err(|e| format!("存不了原生排版技能：{e}"))
}

fn ensure_dir_no_symlink(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists && path.symlink_metadata()?.is_dir() => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(io::Error::other("请用实际文件夹，不要用软链接。")),
        Err(e) => Err(e),
    }
}

fn ensure_native_skill_locked(studio: &Studio) -> io::Result<()> {
    let root = studio.skills();
    let dir = root.join(SKILL_FOLDER);
    ensure_dir_no_symlink(&root)?;
    ensure_dir_no_symlink(&dir)?;
    let path = dir.join("SKILL.md");
    let bytes = SKILL_MD.as_bytes();
    let readonly = Permissions::from_mode(0o444);
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => {
            let mut file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&path)?;
            let mut old = Vec::new();
            file.read_to_end(&mut old)?;
            if old != bytes {
                file.set_permissions(Permissions::from_mode(0o644))?;
                let written = OpenOptions::new()
                    .write(true)
                    .truncate(true)
                    .custom_flags(libc::O_NOFOLLOW)
                    .open(&path)
                    .and_then(|mut f| f.write_all(bytes));
                let locked = file.set_permissions(readonly);
                written.and(locked)?;
            } else if meta.permissions().mode() & 0o777 != 0o444 {
                file.set_permissions(readonly)?;
            }
            Ok(())
        }
        Ok(_) => Err(io::Error::other("原生排版技能请用实际文件。")),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let mut file = OpenOptions::new().write(true).create_new(true).open(&path)?;
            let written = file.write_all(bytes);
            let locked = file.set_permissions(readonly);
            written.and(locked)
        }
        Err(e) => Err(e),
    }
}

/// 逐段检查 `Studio/Skills/pith-format/规范` 都是实际文件夹（不跟软链接）
fn specs_dir(studio: &Studio, create: bool) -> Result<Option<PathBuf>, String> {
    if !studio.root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("Studio 请用实际文件夹。".into());
    }
    let root = studio.skills();
    let skill_dir = root.join(SKILL_FOLDER);
    let specs = skill_dir.join(SPECS_DIR_NAME);
    if create {
        ensure_dir_no_symlink(&root).map_err(|e| format!("建不了技能目录：{e}"))?;
        ensure_dir_no_symlink(&skill_dir).map_err(|e| format!("建不了排版技能目录：{e}"))?;
        ensure_dir_no_symlink(&specs).map_err(|e| format!("建不了规范目录：{e}"))?;
        return Ok(Some(specs));
    }
    for dir in [&root, &skill_dir, &specs] {
        match dir.symlink_metadata() {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err("规范目录含软链接或同名文件。".into()),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("读不了规范目录：{e}")),
        }
    }
    Ok(Some(specs))
}

// ---------- 规范数据结构与读写 ----------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSpec {
    pub name: String,
    pub saved_at: String,
    pub docs: Vec<DocMeta>,
    pub requirements: Vec<Requirement>,
    #[serde(default)]
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SpecEntry {
    pub name: String,
    pub saved_at: Option<String>,
    pub docs: Vec<String>,
    pub requirements: usize,
    pub auto_enabled: usize,
    pub inferred_disabled: usize,
    pub broken: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug)]
pub enum SpecLoadError {
    NotFound(String),
    Broken(String),
    Failed(String),
}

impl std::fmt::Display for SpecLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpecLoadError::NotFound(s) | SpecLoadError::Broken(s) | SpecLoadError::Failed(s) => f.write_str(s),
        }
    }
}

/// 读一个规范文件并重新合成、校验（不跟软链接）
fn read_spec_file(path: &Path) -> Result<(SavedSpec, Assembled), String> {
    let meta = path.symlink_metadata().map_err(|e| format!("读不了规范文件：{e}"))?;
    if !meta.is_file() {
        return Err("规范须是实际文件，不能是软链接或文件夹。".into());
    }
    let mut file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).map_err(|e| format!("打不开规范文件：{e}"))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| format!("读不了规范文件：{e}"))?;
    let spec: SavedSpec = serde_json::from_slice(&bytes).map_err(|e| format!("JSON 格式损坏：{e}"))?;
    validate_spec_name(&spec.name).map_err(|e| format!("规范名不合规：{e}"))?;
    if spec.requirements.is_empty() {
        return Err("要求清单为空。".into());
    }
    // 校验所有已启用的自动设置都读得懂
    for r in spec.requirements.iter().filter(|r| r.enabled && r.handling == Handling::Auto) {
        for s in &r.settings {
            if let Err(e) = extract::parse_setting(&s.target, &s.prop, &s.value) {
                return Err(format!("{} 的设置「{} · {} = {}」损坏：{e}", r.id, s.target, s.prop, s.value));
            }
        }
    }
    let assembled = extract::assemble(&spec.name, &spec.requirements);
    if let Err(e) = assembled.spec.validate() {
        return Err(format!("合成后的规范校验不过：{e}"));
    }
    Ok((spec, assembled))
}

/// 存一份规范（加 `WriteGuard`，临时文件改名原子写）
pub fn save_spec(studio: &Studio, spec: &SavedSpec) -> Result<PathBuf, String> {
    validate_spec_name(&spec.name)?;
    let _guard = WriteGuard::take(studio)?;
    save_spec_locked(studio, spec)
}

fn save_spec_locked(studio: &Studio, spec: &SavedSpec) -> Result<PathBuf, String> {
    ensure_native_skill_locked(studio).map_err(|e| format!("存不了原生排版技能：{e}"))?;
    let dir = specs_dir(studio, true)?.expect("create=true 必有目录");
    let target = dir.join(format!("{}.json", spec.name));
    if let Ok(meta) = target.symlink_metadata()
        && !meta.is_file()
    {
        return Err("目标规范路径是软链接或文件夹，拒绝写入。".into());
    }
    let bytes = serde_json::to_vec_pretty(spec).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".pith-spec-{}.tmp", crate::common::new_uid()?));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|e| format!("写不了临时文件：{e}"))?;
    let res = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("写不了规范：{e}"));
    }
    if let Err(e) = fs::rename(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("存不了规范：{e}"));
    }
    Ok(target)
}

/// 列出全部规范；损坏的也列出来并标 `broken: true`
pub fn list_specs(studio: &Studio) -> Result<Vec<SpecEntry>, String> {
    if let Err(e) = ensure_native_skill(studio) {
        eprintln!("{e}");
    }
    let Some(dir) = specs_dir(studio, false)? else { return Ok(Vec::new()) };
    let rd = fs::read_dir(&dir).map_err(|e| format!("读不了规范目录：{e}"))?;
    let mut entries = Vec::new();
    for item in rd.flatten() {
        let path = item.path();
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if file_name.starts_with('.') {
            continue;
        }
        let Some(stem) = file_name.strip_suffix(".json") else { continue };
        match read_spec_file(&path) {
            Ok((spec, _)) => {
                let auto_enabled = spec.requirements.iter().filter(|r| r.handling == Handling::Auto && r.enabled).count();
                let inferred_disabled = spec.requirements.iter().filter(|r| r.certainty == Certainty::Inferred && !r.enabled).count();
                entries.push(SpecEntry {
                    name: spec.name,
                    saved_at: Some(spec.saved_at),
                    docs: spec.docs.into_iter().map(|d| d.name).collect(),
                    requirements: spec.requirements.len(),
                    auto_enabled,
                    inferred_disabled,
                    broken: false,
                    error: None,
                });
            }
            Err(e) => {
                entries.push(SpecEntry {
                    name: stem.to_string(),
                    saved_at: None,
                    docs: Vec::new(),
                    requirements: 0,
                    auto_enabled: 0,
                    inferred_disabled: 0,
                    broken: true,
                    error: Some(e),
                });
            }
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

/// 读取一份规范（不存在或损坏分别报错）
pub fn load_spec(studio: &Studio, name: &str) -> Result<(SavedSpec, Assembled), SpecLoadError> {
    let name = validate_spec_name(name).map_err(SpecLoadError::Failed)?;
    let dir = match specs_dir(studio, false).map_err(SpecLoadError::Failed)? {
        Some(d) => d,
        None => return Err(SpecLoadError::NotFound(format!("找不到规范「{name}」。"))),
    };
    let path = dir.join(format!("{name}.json"));
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => read_spec_file(&path).map_err(|e| SpecLoadError::Broken(format!("规范「{name}」已损坏：{e}"))),
        Ok(_) => Err(SpecLoadError::Broken(format!("规范「{name}」不是实际文件。"))),
        Err(e) if e.kind() == ErrorKind::NotFound => Err(SpecLoadError::NotFound(format!("找不到规范「{name}」。"))),
        Err(e) => Err(SpecLoadError::Failed(format!("读不了规范「{name}」：{e}"))),
    }
}

/// 删掉一份规范
pub fn delete_spec(studio: &Studio, name: &str) -> Result<(), SpecLoadError> {
    let name = validate_spec_name(name).map_err(SpecLoadError::Failed)?;
    let _guard = WriteGuard::take(studio).map_err(SpecLoadError::Failed)?;
    let dir = match specs_dir(studio, false).map_err(SpecLoadError::Failed)? {
        Some(d) => d,
        None => return Err(SpecLoadError::NotFound(format!("找不到规范「{name}」。"))),
    };
    let path = dir.join(format!("{name}.json"));
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => fs::remove_file(&path).map_err(|e| SpecLoadError::Failed(format!("删不了规范「{name}」：{e}"))),
        Ok(_) => Err(SpecLoadError::Failed(format!("规范「{name}」不是实际文件，拒绝删除。"))),
        Err(e) if e.kind() == ErrorKind::NotFound => Err(SpecLoadError::NotFound(format!("找不到规范「{name}」。"))),
        Err(e) => Err(SpecLoadError::Failed(format!("删不了规范「{name}」：{e}"))),
    }
}

// ---------- 计划存储（数据目录 format/plans/<ULID>.json） ----------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedPlan {
    pub id: String,
    pub created_at: String,
    pub spec_name: String,
    pub thesis_path: String,
    /// MCP 传来的相对 Studio 路径（MCP `apply` 时重新核对软链接并按相对路径交回）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thesis_rel: Option<String>,
    pub thesis_name: String,
    pub thesis_sha256: String,
    pub draft: Draft,
}

/// ULID（26 位 Crockford Base32）
pub fn check_plan_id(id: &str) -> Result<(), String> {
    if id.len() == 26 && id.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase()) {
        Ok(())
    } else {
        Err("计划编号不对。".into())
    }
}

fn plans_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("format").join("plans")
}

pub fn save_plan(data_dir: &Path, plan: &SavedPlan) -> Result<(), String> {
    check_plan_id(&plan.id)?;
    let dir = plans_dir(data_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("建不了计划目录：{e}"))?;
    let target = dir.join(format!("{}.json", plan.id));
    let tmp = dir.join(format!(".{}.tmp", plan.id));
    let bytes = serde_json::to_vec_pretty(plan).map_err(|e| e.to_string())?;
    fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, &target)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("存不了排版计划：{e}")
    })
}

pub fn load_plan(data_dir: &Path, id: &str) -> Result<SavedPlan, SpecLoadError> {
    check_plan_id(id).map_err(SpecLoadError::Failed)?;
    let path = plans_dir(data_dir).join(format!("{id}.json"));
    let bytes = fs::read(&path).map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            SpecLoadError::NotFound(format!("找不到编号 {id} 的排版计划。"))
        } else {
            SpecLoadError::Failed(format!("读不了排版计划：{e}"))
        }
    })?;
    serde_json::from_slice(&bytes).map_err(|e| SpecLoadError::Broken(format!("排版计划损坏：{e}")))
}

// ---------- 旧数据一次性迁移（数据目录 format/<ULID>/ruleset.json → Studio 规范/） ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyDoc {
    label: String,
    name: String,
    chars: usize,
    #[serde(default)]
    sha256: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyRuleset {
    id: String,
    name: String,
    created_at: String,
    #[serde(default)]
    docs: Vec<LegacyDoc>,
    #[serde(default)]
    requirements: Vec<Requirement>,
    #[serde(default)]
    problems: Vec<String>,
}

fn sanitize_legacy_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if c == '/' || c == '\\' { '-' } else { c })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.').trim();
    if trimmed.is_empty() {
        return "规范".into();
    }
    trimmed.chars().take(60).collect::<String>().trim().to_string()
}

fn unique_spec_name(dir: &Path, base: &str) -> String {
    let base = sanitize_legacy_name(base);
    if !dir.join(format!("{base}.json")).exists() {
        return base;
    }
    for n in 2..1000 {
        let suffix = format!("-{n}");
        let max_base = 60usize.saturating_sub(suffix.chars().count());
        let head: String = base.chars().take(max_base).collect::<String>().trim_end().to_string();
        let candidate = format!("{head}{suffix}");
        if !dir.join(format!("{candidate}.json")).exists() {
            return candidate;
        }
    }
    format!("{}-{}", base.chars().take(50).collect::<String>(), std::process::id())
}

/// 启动时搬一次旧版 `数据目录/format/` 里的规范进 Studio；搬完留 `.migrated` 标记，下次不再搬。
/// 旧的运行记录（`runs/`）不搬；单条搬不了只记日志，不挡启动。返回搬成功的条数。
pub fn migrate_legacy_rulesets(data_dir: &Path, studio: &Studio) -> Result<usize, String> {
    let legacy_root = data_dir.join("format");
    if !legacy_root.is_dir() {
        return Ok(0);
    }
    let marker = legacy_root.join(LEGACY_MIGRATED_MARKER);
    if marker.exists() {
        return Ok(0);
    }
    let Ok(rd) = fs::read_dir(&legacy_root) else { return Ok(0) };
    let mut ids: Vec<String> = rd
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(String::from))
        .filter(|n| check_plan_id(n).is_ok())
        .collect();
    // 新的在前：同名的最新的留原名，较早的加 -2
    ids.sort_by(|a, b| b.cmp(a));

    let mut migrated = 0usize;
    if !ids.is_empty() {
        let _guard = WriteGuard::take(studio)?;
        ensure_native_skill_locked(studio).map_err(|e| format!("搬旧规范前种不了原生技能：{e}"))?;
        let dir = specs_dir(studio, true)?.expect("create=true 必有目录");
        for id in ids {
            let path = legacy_root.join(&id).join("ruleset.json");
            if !path.is_file() {
                continue;
            }
            let bytes = match fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("搬旧排版规范 {id} 失败（读不了）：{e}");
                    continue;
                }
            };
            let rs: LegacyRuleset = match serde_json::from_slice(&bytes) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("搬旧排版规范 {id} 失败（格式不对）：{e}");
                    continue;
                }
            };
            if rs.requirements.is_empty() {
                eprintln!("搬旧排版规范 {} 跳过（要求清单为空）", rs.id);
                continue;
            }
            let name = unique_spec_name(&dir, &rs.name);
            let saved = SavedSpec {
                name,
                saved_at: rs.created_at,
                docs: rs.docs.into_iter().map(|d| DocMeta { label: d.label, name: d.name, chars: d.chars, sha256: d.sha256 }).collect(),
                requirements: rs.requirements,
                problems: rs.problems,
            };
            if let Err(e) = save_spec_locked(studio, &saved) {
                eprintln!("搬旧排版规范 {} 失败：{e}", rs.id);
                continue;
            }
            migrated += 1;
        }
    }
    if let Err(e) = fs::write(&marker, format!("migrated={migrated} at={}\n", crate::text::now_iso())) {
        eprintln!("写不了旧排版规范迁移标记：{e}");
    }
    Ok(migrated)
}
