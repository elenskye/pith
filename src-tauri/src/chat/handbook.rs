//! Agent 说明书：设置 ›「Agent」那一页的数据。
//!
//! 都从真的清单取，不另抄一份：
//! - 研究的循环五站（问 拆 找 读 留）：每站靠什么，写工具名（`LOOP`），名字从清单取；
//! - 技能三处：自带插件的（只看，`plugins::builtin_skills`）、站主的（`Studio/Skills/`，能改，存和删之前拍快照）、各项目的（`project::skills::scan`，能改）；
//! - 插件（`plugins::builtin`）：中文名、图标、能不能关、开着没有、「自己决定用」、它的工具（引擎那几组照装好的 `engine`，
//!   每个标只读 / 会写 / 花钱）、带的技能；设置 › 插件那一页也用这一份。工具和权限照旧走 `agent_permissions`。
//!
//! 能改的：站主的和项目的技能（`skill_save`，新建也是它；`skill_delete` 删站主的）、开关插件（`plugin_set`）、
//! 「自己决定用」（`plugin_auto`、`skill_auto`）、提示词库（`prompt_*`）、
//! 预设（设置 › 模型预设）。自带插件的技能只看，要改先 `skill_copy` 成站主的。

use std::path::Path;

use rusqlite::Connection;
use serde::Serialize;
use tauri::State;

use crate::AppState;
use crate::harness::tools::TOOLS;
use crate::plugins::{self, Skill};
use crate::project::undo;
use crate::studio::Studio;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Handbook {
    #[serde(rename = "loop")]
    pub stations: Vec<Station>,
    pub plugins: Vec<PluginCard>,
    pub skills: Vec<SkillCard>,
}

/// 一个插件
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCard {
    pub name: String,
    pub title: String,
    /// `plugin.json` 的 `pith.icon`
    pub icon: String,
    /// 关不了
    pub required: bool,
    pub enabled: bool,
    /// 它的工具（引擎那几组：装好的 `engine` 清单里给模型的）
    pub tools: Vec<ToolRef>,
    /// 带的技能（调用名，`插件:技能`）
    pub skills: Vec<String>,
    /// 「自己决定用」开着（带的技能都没关；没带技能的是 true）
    pub auto: bool,
}

/// 插件的一个工具
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRef {
    pub name: String,
    pub plugin: String,
    /// read（只读）、write（会写：改库、改文件、出新文件）、paid（花钱：付费的服务）
    pub effect: &'static str,
}

/// 一个工具的影响：固定的照 `TOOLS`（`writes`），Pith 自有工具照它的清单（改东西、按次计费），引擎的照装好的清单（`writes`、按次计费的）
fn effect_of(name: &str, engine: &crate::engines::Catalog) -> &'static str {
    if let Some(t) = TOOLS.iter().find(|t| t.name == name) {
        return if t.writes.is_some() { "write" } else { "read" };
    }
    if let Some(s) = crate::pith_tools::spec(name) {
        return if crate::pith_tools::access::writes(s) {
            "write"
        } else if crate::pith_tools::access::paid(s) {
            "paid"
        } else {
            "read"
        };
    }
    match engine.tools.iter().find(|t| t.name() == name) {
        Some(t) if t.writes => "write",
        Some(t) if !t.read_only => "paid",
        _ => "read",
    }
}

fn tool_ref(name: String, plugin: String, engine: &crate::engines::Catalog) -> ToolRef {
    let effect = effect_of(&name, engine);
    ToolRef { name, plugin, effect }
}

/// 一站靠的一样东西
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Use {
    /// tool / feature
    pub kind: String,
    pub id: String,
    pub label: String,
}

/// 研究的循环的一站
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Station {
    pub id: String,
    pub name: String,
    pub uses: Vec<Use>,
}

/// 一个技能
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillCard {
    /// 调用名（自带插件的是 `插件:技能`）
    pub name: String,
    pub title: String,
    pub description: String,
    /// builtin / user / project
    pub origin: String,
    /// 项目的：哪个项目（uid）、叫什么
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    /// 自带插件的：哪个插件
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    pub editable: bool,
    /// 开头写的图标（通用的十六枚之一；没写是空的，界面给默认的）
    pub icon: String,
    /// 「自己决定用」开着（自带的跟着它的插件）
    pub auto: bool,
    /// 正文（不带 `---` 头）
    pub body: String,
}

/// 一站：（id, 名字, [(种类, id)]）
type Stop = (&'static str, &'static str, &'static [(&'static str, &'static str)]);

/// 研究的循环五站：每站靠什么。tool 写 `TOOLS` 或 Pith 自有工具的名字，feature 是 App 的一块（`engine` 引擎的读工具）。
/// 「读」那一站另加装好的 `engine` 里读的工具（`*_read`）。「留」那一站等保存的工具接上再列
const LOOP: [Stop; 5] = [
    ("ask", "问", &[("tool", "ask_user")]),
    ("split", "拆", &[("tool", "update_plan")]),
    ("find", "找", &[("tool", "pith_search"), ("tool", "pith_library_search")]),
    ("read", "读", &[("tool", "pith_read_source"), ("feature", "engine")]),
    ("keep", "留", &[]),
];

fn feature_label(id: &str) -> &'static str {
    match id {
        "engine" => "engine",
        _ => "",
    }
}

fn skill_card(s: &Skill, origin: &str, project: Option<(&str, &str)>, manual: &[String]) -> SkillCard {
    SkillCard {
        name: s.name.clone(),
        title: s.title.clone(),
        description: s.description.clone(),
        origin: origin.into(),
        project: project.map(|p| p.0.to_string()),
        project_name: project.map(|p| p.1.to_string()),
        plugin: s.origin.strip_prefix("plugin:").map(str::to_string),
        editable: origin != "builtin" && !(origin == "user" && is_native_skill(&s.name)),
        icon: s.icon.clone(),
        auto: !manual.contains(&s.name),
        body: s.body.clone(),
    }
}

/// 自带的插件（顺序固定）：固定的工具照 `TOOLS`，Pith 自有工具照 `plugin.json` 写的，引擎那几组照装好的 `engine` 清单
fn plugin_cards(off: &[String], manual: &[String]) -> Vec<PluginCard> {
    let engine = crate::engines::catalog();
    plugins::builtin()
        .iter()
        .map(|p| {
            let fixed = TOOLS.iter().filter(|t| t.plugin == p.name).map(|t| tool_ref(t.name.into(), p.name.clone(), &engine));
            let pith = p.tools.iter().filter(|n| crate::pith_tools::spec(n).is_some()).map(|n| tool_ref(n.clone(), p.name.clone(), &engine));
            let from_engine = engine.tools.iter().filter(|t| t.plugin == p.name && !TOOLS.iter().any(|f| f.name == t.name())).map(|t| tool_ref(t.name().into(), p.name.clone(), &engine));
            PluginCard {
                name: p.name.clone(),
                title: p.title.clone(),
                icon: p.icon.clone(),
                required: p.required,
                enabled: !off.contains(&p.name),
                tools: fixed.chain(pith).chain(from_engine).collect(),
                skills: p.skills.iter().map(|s| s.name.clone()).collect(),
                auto: p.skills.iter().all(|s| !manual.contains(&s.name)),
            }
        })
        .collect()
}

/// 库里的那几样（在库的锁里取）：五站、自带的和站主的技能；项目（扫项目的文件夹在锁外面）
fn from_db(c: &Connection, data: &Path) -> Result<(Handbook, Vec<crate::project::store::Project>), String> {
    let off = plugins::off_in(c);
    let manual = plugins::manual_in(c);
    let engine = crate::engines::catalog();
    let engine_reads: Vec<String> = engine.tools.iter().filter(|t| t.read_only && t.name().ends_with("_read")).map(|t| t.name().to_string()).collect();
    let stations = LOOP
        .iter()
        .map(|(id, name, uses)| {
            let mut out = Vec::new();
            for (kind, what) in uses.iter() {
                let label = match *kind {
                    "tool" => (TOOLS.iter().any(|t| t.name == *what) || crate::pith_tools::spec(what).is_some()).then(|| what.to_string()),
                    _ => Some(feature_label(what).to_string()),
                };
                // 清单里没有了的不列（说明书和实际用的是同一份）
                let Some(label) = label else { continue };
                if *what == "engine" && *kind == "feature" {
                    // 装好的 engine 里读的工具：有就一个个列，没装就列一块「engine」
                    if !engine_reads.is_empty() {
                        out.extend(engine_reads.iter().map(|n| Use { kind: "tool".into(), id: n.clone(), label: n.clone() }));
                        continue;
                    }
                }
                out.push(Use { kind: (*kind).into(), id: (*what).into(), label });
            }
            Station { id: (*id).into(), name: (*name).into(), uses: out }
        })
        .collect();
    let plugins = plugin_cards(&off, &manual);
    let mut skills: Vec<SkillCard> = plugins::builtin_skills().iter().map(|s| skill_card(s, "builtin", None, &manual)).collect();
    skills.extend(crate::chat::body::studio_skills(&crate::studio::resolve(c, data).skills()).iter().map(|s| skill_card(s, "user", None, &manual)));
    let projects = crate::project::store::list(c)?;
    Ok((Handbook { stations, plugins, skills }, projects))
}

/// 整本说明书
pub fn build(state: &AppState) -> Result<Handbook, String> {
    let (mut hb, projects) = state.with_db(|c| from_db(c, &state.paths.root))?;
    for p in projects.iter().filter(|p| !p.missing) {
        let found = crate::project::skills::scan(Path::new(&p.root));
        hb.skills.extend(found.iter().map(|s| skill_card(s, "project", Some((&p.uid, &p.name)), &[])));
    }
    Ok(hb)
}

// ---------- 改技能 ----------

/// `---` 那一块（连同结尾那一行），没有是空的
fn head_of(text: &str) -> &str {
    let t = text.trim_start_matches('\u{feff}');
    let Some(rest) = t.strip_prefix("---").filter(|r| r.starts_with('\n') || r.starts_with("\r\n")) else { return "" };
    let Some(end) = rest.find("\n---") else { return "" };
    let after = &rest[end + 4..];
    let line = after.find('\n').map_or(after.len(), |i| i + 1);
    &t[..3 + end + 4 + line]
}

/// 改过的全文：`body` 带 `---` 头的当整份；不带的接在原来的 `---` 头后面（名字、一句话照旧）
fn compose(old: &str, name: &str, body: &str) -> String {
    let b = body.trim_start_matches('\u{feff}');
    if b.trim_start().starts_with("---") {
        return format!("{}\n", b.trim());
    }
    let head = head_of(old);
    let head = if head.is_empty() { format!("---\nname: {name}\n---\n") } else { head.trim_end().to_string() + "\n" };
    format!("{head}\n{}\n", b.trim())
}

/// 改站主的技能之前拍一份 `Skills/`（能撤，`undo::before_write`），改完记下这一回。拍不成不挡着改
fn snapped<T>(data: &Path, studio: &Studio, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let shot = undo::before_write(data, studio, &studio.skills()).unwrap_or_else(|e| {
        eprintln!("技能没拍成快照：{e}");
        None
    });
    let out = f();
    if let Some(s) = shot {
        s.finish();
    }
    out
}

fn is_native_skill(folder: &str) -> bool {
    crate::reports::templates::native_skill(folder) || crate::format::is_native_skill(folder)
}

/// 写一份站主的技能（Studio 的 `Skills/<文件夹>/SKILL.md`）：不写软链接，不写到文件夹外面；先写临时文件再改名
fn write_user(studio: &Studio, folder: &str, text: &str) -> Result<(), String> {
    if is_native_skill(folder) {
        return Err("原生模板的技能改不了。".into());
    }
    if folder.is_empty() || folder.contains(['/', '\\']) || folder == "." || folder == ".." {
        return Err("位置不对。".into());
    }
    let class = studio.skills();
    std::fs::create_dir_all(&class).map_err(|e| format!("建不了文件夹：{e}"))?;
    let real_class = class.canonicalize().map_err(|e| format!("建不了文件夹：{e}"))?;
    let dir = real_class.join(folder);
    if dir.is_symlink() || dir.join("SKILL.md").is_symlink() {
        return Err("那份技能是个软链接，不写。".into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了文件夹：{e}"))?;
    if !dir.canonicalize().is_ok_and(|d| d.starts_with(&real_class)) {
        return Err("那个位置指到外面了，不写。".into());
    }
    let tmp = dir.join(format!(".SKILL.md.pith-{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, dir.join("SKILL.md"))).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("写不进去：{e}")
    })?;
    crate::studio_watch::wrote(studio, &format!("Skills/{folder}/SKILL.md"), Some(crate::kb::index::sig(text)));
    Ok(())
}

/// 每个 Studio 只种一次，站主既有的技能照原样留着。
pub fn seed_skills(c: &Connection, studio: &Studio) -> Result<(), String> {
    use std::io::ErrorKind;

    const KEY: &str = "skills_seeded";
    let skills = [
        (
            "pith-curate",
            include_str!("../pith_tools/skills/pith-curate.md"),
        ),
        (
            "pith-scripts",
            include_str!("../pith_tools/skills/pith-scripts.md"),
        ),
        ("pith-maps", include_str!("../pith_tools/skills/pith-maps.md")),
        (
            "pith-review",
            include_str!("../pith_tools/skills/pith-review.md"),
        ),
    ]
    .map(|(name, content)| (name, content, format!("{}|{name}", studio.root.display())));
    let read_seeded = || -> Result<Vec<String>, String> {
        match crate::metadata::setting(c, KEY)? {
            Some(value) => serde_json::from_str(&value).map_err(crate::common::err),
            None => Ok(Vec::new()),
        }
    };
    let mut seeded = read_seeded()?;
    if skills.iter().all(|(_, _, key)| seeded.contains(key)) {
        return Ok(());
    }
    let _guard = crate::notes::WriteGuard::take(studio)?;
    seeded = read_seeded()?;
    let class = studio.skills();
    if !class.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("技能目录请用实际文件夹。".into());
    }
    for (name, content, key) in skills {
        if seeded.contains(&key) {
            continue;
        }
        match class.join(name).symlink_metadata() {
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => write_user(studio, name, content)?,
            Err(e) => return Err(crate::common::err(e)),
        }
        seeded.push(key);
        let value = serde_json::to_string(&seeded).map_err(crate::common::err)?;
        crate::metadata::put_setting(c, KEY, Some(&value))?;
    }
    Ok(())
}

/// 改过的全文先读一遍：读得出、名字没变、正文不空、不超长
fn check(text: &str, name: &str, origin: &str) -> Result<(), String> {
    if text.len() as u64 > plugins::SKILL_MAX {
        return Err(format!("太长了（最多 {} KB）。", plugins::SKILL_MAX / 1024));
    }
    match plugins::parse(text, name, origin, None) {
        Some(s) if s.name == name && s.body.trim().is_empty() => Err("技能是空的。".into()),
        Some(s) if s.name == name => Ok(()),
        Some(_) => Err("名字不能改：要另起一个就复制一份。".into()),
        None => Err("读不出这份技能：开头 --- 里的 name 不对。".into()),
    }
}

/// 自带插件的技能复制一份成站主的对话技能：名字去掉插件前缀，重名的加 -2、-3……；交回复制出来的那一份
pub fn copy_in(data: &Path, studio: &Studio, name: &str) -> Result<SkillCard, String> {
    let _guard = crate::notes::WriteGuard::take(studio)?;
    let all = plugins::builtin_skills();
    let s = all.iter().find(|s| s.name == name.trim()).ok_or("没有这个自带的技能。")?;
    let base = s.name.rsplit(':').next().unwrap_or(&s.name).to_string();
    let class = studio.skills();
    let mine = plugins::user_skills(&class);
    let taken = |n: &str| mine.iter().any(|m| m.name == n) || class.join(n).symlink_metadata().is_ok();
    let new = std::iter::once(base.clone()).chain((2..1000).map(|i| format!("{base}-{i}"))).find(|n| !taken(n)).ok_or("重名的太多了。")?;
    let quoted = s.description.replace('\\', "\\\\").replace('"', "\\\"");
    let title = s.title.replace('\n', " ");
    let text = format!("---\nname: {new}\ndescription: \"{quoted}\"\ntitle: {title}\n---\n\n{}\n", s.body.trim());
    snapped(data, studio, || write_user(studio, &new, &text))?;
    plugins::user_skills(&class).iter().find(|m| m.name == new).map(|m| skill_card(m, "user", None, &[])).ok_or_else(|| "复制了，但读不回来。".into())
}

/// 新建的技能的 `---` 头：名字、一句话（正文第一段，和「复制一份」出来的一样写在头里）
fn new_head(name: &str, body: &str) -> String {
    let description = plugins::parse(body, name, "user", None).map(|s| s.description).unwrap_or_default();
    let quoted = description.replace('\\', "\\\\").replace('"', "\\\"");
    format!("---\nname: {name}\ndescription: \"{quoted}\"\n---\n")
}

/// 改站主的技能：有就换正文（`---` 头照旧），没有就新建一份（名字照项目技能的规矩；同名的文件夹已经在了不盖）
pub fn save_user(data: &Path, studio: &Studio, name: &str, body: &str) -> Result<(), String> {
    let _guard = crate::notes::WriteGuard::take(studio)?;
    save_user_inner(data, studio, name, body)
}

// 调用方持有写锁，查找旧技能和写回一起进行。
fn save_user_inner(data: &Path, studio: &Studio, name: &str, body: &str) -> Result<(), String> {
    let (folder, text) = user_edit(studio, name, body)?;
    snapped(data, studio, || write_user(studio, &folder, &text))
}

fn user_edit(studio: &Studio, name: &str, body: &str) -> Result<(String, String), String> {
    let name = name.trim();
    if is_native_skill(name) {
        return Err("原生模板的技能改不了。".into());
    }
    if plugins::builtin_skills().iter().any(|s| s.name == name) || name.contains(':') {
        return Err("自带的技能改不了：先复制一份。".into());
    }
    let class = studio.skills();
    let (folder, old) = match plugins::user_skills(&class).into_iter().find(|s| s.name == name) {
        Some(s) => {
            let rel = s.path.ok_or("找不到这份技能的文件。")?;
            let file = class.join(&rel);
            let folder = file.parent().and_then(Path::file_name).map(|f| f.to_string_lossy().to_string()).ok_or("位置不对。")?;
            (folder, std::fs::read_to_string(&file).map_err(|e| format!("读不了：{e}"))?)
        }
        None if crate::project::skills::valid_name(name) => {
            if class.join(name).symlink_metadata().is_ok() {
                return Err(format!("已经有一份叫「{name}」的技能。"));
            }
            (name.to_string(), new_head(name, body))
        }
        None => return Err(format!("技能的名字「{name}」不行：只能用小写字母、数字和 -，最长 64 个。")),
    };
    let text = compose(&old, name, body);
    check(&text, name, "user")?;
    Ok((folder, text))
}

/// 工具保存走同一套技能校验，快照和日志一起记。
pub(crate) fn save_user_logged(data: &Path, studio: &Studio, name: &str, body: &str, client: &str) -> Result<String, crate::notes::EditError> {
    use crate::notes::{self, EditError, LogEntry, Write};
    use crate::studio_index::current;

    let (head, _) = notes::markdown::split_head(body).map_err(EditError::Rejected)?;
    let fields = notes::markdown::yaml(head).map_err(EditError::Rejected)?;
    if fields["name"].as_str() != Some(name) {
        return Err(EditError::Rejected("SKILL.md 的 YAML 头部须填写相同的 name。".into()));
    }
    let _guard = notes::WriteGuard::take(studio)?;
    if !current(studio, "Skills").map_err(crate::common::err)?.is_some_and(|(_, m)| m.is_dir()) {
        return Err("技能目录请用实际文件夹。".into());
    }
    let folder = format!("Skills/{name}");
    let requested = format!("{folder}/SKILL.md");
    let validate_location = |folder: &str, path: &str| {
        // 缺文件可以新建，软链接或同名的其他文件拒绝写入。
        for rel in [folder, path] {
            let abs = studio.abs(rel).filter(|_| crate::studio_index::visible(rel)).ok_or("技能位置有误。")?;
            match std::fs::symlink_metadata(abs) {
                Ok(m) if if rel == folder { m.is_dir() } else { m.is_file() } => {}
                Ok(_) => return Err(EditError::Rejected("请把技能放在实际文件夹和文件里。".into())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(crate::common::err(e).into()),
            }
        }
        Ok(())
    };
    validate_location(&folder, &requested)?;
    let (folder, text) = user_edit(studio, name, body).map_err(|reason| {
        if reason.starts_with("读不了：") { EditError::Failed(reason) } else { EditError::Rejected(reason) }
    })?;
    let folder = format!("Skills/{folder}");
    let path = format!("{folder}/SKILL.md");
    validate_location(&folder, &path)?;
    let target = studio.abs(&path).ok_or("技能位置有误。")?;
    let old = match std::fs::read_to_string(&target) {
        Ok(old) if old == text => return Ok(path),
        Ok(_) => Some(target.clone()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(crate::common::err(e).into()),
    };
    let entry = LogEntry { id: crate::common::new_uid()?, at: crate::text::now_iso(),
        action: if old.is_some() { "update" } else { "save" }.into(), kind: "skill".into(), path: path.clone(),
        note: None, title: name.into(), client: client.into(), model: String::new(), deleted: false, round: None, undoes: None, hashes: Default::default() };
    let _ = notes::commit_files(data, studio, &studio.skills(), &[Write { old, target, text: Some(text) }], entry, true)?;
    Ok(path)
}

/// 新建一份站主的技能（说明书里的「＋」）：名字照项目技能的规矩整理（小写、空格和 `_` 换成 `-`）再校验；
/// 已经有同名的报错（不当成改那一份）。交回新的那一张
pub fn create_user(data: &Path, studio: &Studio, name: &str, body: &str) -> Result<SkillCard, String> {
    let _guard = crate::notes::WriteGuard::take(studio)?;
    let name: String = name.trim().to_lowercase().chars().map(|c| if c == ' ' || c == '_' { '-' } else { c }).collect();
    if is_native_skill(&name) {
        return Err("原生模板的技能改不了。".into());
    }
    if plugins::user_skills(&studio.skills()).iter().any(|s| s.name == name) {
        return Err(format!("已经有一份叫「{name}」的技能。"));
    }
    save_user_inner(data, studio, &name, body)?;
    plugins::user_skills(&studio.skills()).iter().find(|s| s.name == name).map(|s| skill_card(s, "user", None, &[])).ok_or_else(|| "存了，但读不回来。".into())
}

/// 换站主的一个技能的图标（`---` 头里的 `icon`；空的拿掉，界面给默认的）。正文、别的头照旧
pub fn set_icon(data: &Path, studio: &Studio, name: &str, icon: &str) -> Result<(), String> {
    if is_native_skill(name.trim()) {
        return Err("原生模板的技能改不了。".into());
    }
    let icon = icon.trim();
    if !icon.is_empty() && !plugins::SYMBOLS.contains(&icon) {
        return Err(format!("没有「{icon}」这个图标。"));
    }
    let _guard = crate::notes::WriteGuard::take(studio)?;
    let s = plugins::user_skills(&studio.skills()).into_iter().find(|s| s.name == name.trim()).ok_or("这份技能不在了。")?;
    let rel = s.path.ok_or("找不到这份技能的文件。")?;
    let file = studio.skills().join(&rel);
    let folder = file.parent().and_then(Path::file_name).map(|f| f.to_string_lossy().to_string()).ok_or("位置不对。")?;
    let old = std::fs::read_to_string(&file).map_err(|e| format!("读不了：{e}"))?;
    // 没有 `---` 头（或头没闭合，读的时候整份都是正文）：拿掉图标就不用动；换图标在最前面补一个只有 icon 的头，原来的字原样留在后面
    let head = head_of(&old);
    if head.is_empty() && icon.is_empty() {
        return Ok(());
    }
    let rest = &old.trim_start_matches('\u{feff}')[head.len()..];
    let mut lines: Vec<&str> = if head.is_empty() { vec!["---", "---"] } else { head.trim_end().lines().collect() };
    lines.retain(|l| !l.starts_with("icon:"));
    let line = format!("icon: {icon}");
    if !icon.is_empty() {
        let at = lines.len() - 1;
        lines.insert(at, &line);
    }
    let text = format!("{}\n{}", lines.join("\n"), if head.is_empty() { format!("\n{rest}") } else { rest.to_string() });
    check(&text, &s.name, "user")?;
    snapped(data, studio, || write_user(studio, &folder, &text))
}

/// 删站主的一个技能：整个文件夹（软链接只删链接）；「自己决定用」里记着的一起拿掉
pub fn delete_user(state: &AppState, name: &str) -> Result<(), String> {
    if is_native_skill(name.trim()) {
        return Err("原生模板的技能改不了。".into());
    }
    let studio = state.studio();
    let _guard = crate::notes::WriteGuard::take(&studio)?;
    let class = studio.skills();
    let s = plugins::user_skills(&class).into_iter().find(|s| s.name == name.trim()).ok_or("这份技能不在了。")?;
    let rel = s.path.ok_or("找不到这份技能的文件。")?;
    let dir = class.join(&rel).parent().map(Path::to_path_buf).ok_or("位置不对。")?;
    if dir.parent() != Some(class.as_path()) {
        return Err("位置不对。".into());
    }
    // 设置先拿掉（拿不掉就什么都不删）；文件删不了再把设置放回去，两边都和删之前一样
    state.with_db(|c| {
        let manual = plugins::manual_in(c).contains(&s.name);
        plugins::set_auto_in(c, plugins::AutoOf::Skill(&s.name), true)?;
        let gone = snapped(&state.paths.root, &studio, || (if dir.is_symlink() { std::fs::remove_file(&dir) } else { std::fs::remove_dir_all(&dir) }).map_err(|e| e.to_string()));
        if let Err(e) = gone {
            if manual {
                let _ = plugins::set_auto_in(c, plugins::AutoOf::Skill(&s.name), false);
            }
            return Err(format!("删不了：{e}"));
        }
        Ok(())
    })
}

/// 改项目的技能：只改项目里已经有的那一份（写在它原来的位置，照项目工具的规矩：不出主文件夹、不写软链接、像密钥的存不进）
pub fn save_project(root: &Path, name: &str, body: &str) -> Result<(), String> {
    let name = name.trim();
    let s = crate::project::skills::scan(root).into_iter().find(|s| s.name == name).ok_or("项目里没有这个技能。")?;
    let rel = s.path.ok_or("找不到这份技能的文件。")?;
    let old = std::fs::read_to_string(root.join(&rel)).map_err(|e| format!("读不了：{e}"))?;
    let text = compose(&old, name, body);
    check(&text, name, "project")?;
    let lines = crate::project::secrets::secret_lines(&text);
    if !lines.is_empty() {
        return Err("里面有像密钥、令牌或密码的内容，存不进技能。".into());
    }
    crate::project::skills::write_in(root, &rel, &text)
}

// ---------- 命令 ----------

#[tauri::command]
pub fn agent_handbook(state: State<AppState>) -> Result<Handbook, String> {
    build(&state)
}

/// 开、关一个插件（`required` 的关不了）：下一句就照新的来（工具箱每一回现组）。交回整本说明书
#[tauri::command]
pub fn plugin_set(state: State<AppState>, name: String, enabled: bool) -> Result<Handbook, String> {
    state.with_db(|c| plugins::set_in(c, &name, enabled))?;
    build(&state)
}

/// 自带的技能复制一份成站主的（对话技能）
#[tauri::command(async)]
pub fn skill_copy(state: State<AppState>, name: String) -> Result<SkillCard, String> {
    copy_in(&state.paths.root, &state.studio(), &name)
}

/// 改技能：`origin` 是 user（站主的）或 project（项目的，`project` 写项目的 uid）；自带的报错。
/// `body` 是正文（不带 `---` 头；带了就当整份）。`create`：新建一份站主的（同名的已经有了报错，不改它）。
/// `icon`：站主的技能换图标（通用的十六枚之一，空的拿掉；不给不动）
#[tauri::command(async)]
pub fn skill_save(state: State<AppState>, origin: String, name: String, body: String, project: Option<String>, create: Option<bool>, icon: Option<String>) -> Result<(), String> {
    let (data, studio) = (&state.paths.root, state.studio());
    let icon_of = |name: &str| icon.as_deref().map_or(Ok(()), |i| set_icon(data, &studio, name, i));
    match origin.as_str() {
        "user" if create == Some(true) => create_user(data, &studio, &name, &body).and_then(|made| icon_of(&made.name)),
        "user" => save_user(data, &studio, &name, &body).and_then(|_| icon_of(&name)),
        "project" => {
            let uid = project.filter(|p| !p.is_empty()).ok_or("改项目的技能要说是哪个项目。")?;
            let p = state.with_db(|c| crate::project::store::get(c, &uid))?;
            if p.missing {
                return Err("项目的主文件夹不在了。".into());
            }
            // 同一个项目的对话正在改文件就不写（不等）
            let _pen = crate::project::workers::try_take(&p.uid, "agent-handbook", "说明书").map_err(|o| crate::project::workers::busy(&o))?;
            save_project(Path::new(&p.root), &name, &body)
        }
        "builtin" => Err("自带的技能改不了：先复制一份。".into()),
        o => Err(format!("不认识「{o}」这种技能。")),
    }
}

/// 换站主的一个技能的图标（通用的十六枚之一，空的拿掉）：只动 `---` 头里的 icon，正文照硬盘上的。交回整本说明书
#[tauri::command(async)]
pub fn skill_icon(state: State<AppState>, name: String, icon: String) -> Result<Handbook, String> {
    set_icon(&state.paths.root, &state.studio(), &name, &icon)?;
    build(&state)
}

/// 删站主的一个技能（自带的、项目的不在这里删）
#[tauri::command(async)]
pub fn skill_delete(state: State<AppState>, name: String) -> Result<Handbook, String> {
    delete_user(&state, &name)?;
    build(&state)
}

/// 撤销最近一回站主的技能的改动（存、删、换图标；Studio 的 `Skills/` 改之前拍过快照）。之后又被改过的交回来问站主，`force` 才照样撤销
#[tauri::command(async)]
pub fn skills_undo(state: State<AppState>, force: bool) -> Result<crate::project::commands::UndoReply, String> {
    let studio = state.studio();
    let _guard = crate::notes::WriteGuard::take(&studio)?;
    Ok(match undo::undo_last(&state.paths.root, &studio.skills(), force)? {
        undo::Undone::Conflict(changed) => crate::project::commands::UndoReply { done: false, count: 0, changed },
        undo::Undone::Done(count) => crate::project::commands::UndoReply { done: true, count, changed: Vec::new() },
    })
}

/// 带技能的插件「自己决定用」开、关（关了它的技能不进名录，`/命令` 照常）：下一句就照新的来。交回整本说明书
#[tauri::command]
pub fn plugin_auto(state: State<AppState>, name: String, auto: bool) -> Result<Handbook, String> {
    state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Plugin(&name), auto))?;
    build(&state)
}

/// 站主的一个技能「自己决定用」开、关
#[tauri::command]
pub fn skill_auto(state: State<AppState>, name: String, auto: bool) -> Result<Handbook, String> {
    state.with_db(|c| plugins::set_auto_in(c, plugins::AutoOf::Skill(&name), auto))?;
    build(&state)
}
